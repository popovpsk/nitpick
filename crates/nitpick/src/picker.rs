use std::cmp::Reverse;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use git_repo::{Branch, Repo};
use gpui::{
    Anchor, AnyElement, App, AppContext as _, Context, ElementId, Entity, EventEmitter,
    FocusHandle, Focusable as _, HighlightStyle, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, ScrollStrategy, SharedString, Styled as _, StyledText,
    Subscription, Task, WeakEntity, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Icon, IconName, IndexPath, Selectable, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    list::{List, ListDelegate, ListEvent, ListItem, ListState},
    popover::Popover,
    v_flex,
};
use review_core::{highlight_ranges, rank};

use crate::localization::tr;

const LIST_MAX_HEIGHT: Pixels = px(340.);

#[derive(Clone)]
pub struct PickerEntry {
    pub label: SharedString,
    pub detail: SharedString,
    pub search_detail: bool,
}

pub fn branch_entries(branches: &[Branch]) -> Vec<PickerEntry> {
    branches
        .iter()
        .map(|branch| {
            let sha = &branch.sha[..branch.sha.len().min(8)];
            PickerEntry {
                label: branch.name.clone().into(),
                detail: format!("{sha} · {}", branch.subject).into(),
                search_detail: false,
            }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorktreeInfo {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub dirty: Option<usize>,
    pub is_current: bool,
}

impl WorktreeInfo {
    pub fn label(&self) -> SharedString {
        if let Some(branch) = &self.branch {
            return branch.clone().into();
        }
        let folder = self
            .path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty());
        match folder {
            Some(name) => format!("{name} ({})", tr().worktree_detached).into(),
            None => tr().worktree_detached.clone(),
        }
    }

    pub fn short_label(&self) -> SharedString {
        if let Some(branch) = &self.branch {
            return branch.clone().into();
        }
        self.path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .map(SharedString::from)
            .unwrap_or_else(|| tr().worktree_detached.clone())
    }
}

pub fn list_worktrees(repo: &Repo) -> Result<Vec<WorktreeInfo>, git_repo::GitError> {
    let raw = repo.worktrees()?;
    let current_canonical = std::fs::canonicalize(repo.root()).ok();
    let mut items: Vec<WorktreeInfo> = raw
        .into_iter()
        .filter(|wt| wt.is_usable() && wt.path.is_dir())
        .map(|wt| {
            let is_current = wt.path == repo.root()
                || current_canonical
                    .as_ref()
                    .zip(std::fs::canonicalize(&wt.path).ok())
                    .is_some_and(|(a, b)| a == &b);
            let path = if is_current {
                repo.root().to_path_buf()
            } else {
                wt.path
            };
            WorktreeInfo {
                path,
                branch: wt.branch,
                dirty: None,
                is_current,
            }
        })
        .collect();
    if items.len() > 1 {
        for item in &mut items {
            let wt_repo = repo.for_worktree(item.path.clone());
            item.dirty = wt_repo.working_tree_dirty_count().ok();
        }
        sort_worktrees(&mut items);
    }
    Ok(items)
}

pub fn sort_worktrees(items: &mut [WorktreeInfo]) {
    items.sort_by_key(|item| {
        let dirty = item.dirty.unwrap_or(0);
        (dirty == 0, Reverse(dirty), !item.is_current)
    });
}

pub fn worktree_entries(items: &[WorktreeInfo]) -> Vec<PickerEntry> {
    let s = tr();
    let home = dirs::home_dir();
    items
        .iter()
        .map(|item| {
            let path = short_path(&item.path, home.as_deref());
            let detail = match item.dirty {
                Some(0) => format!("{} · {path}", s.worktree_clean).into(),
                Some(count) => format!("{} · {path}", s.worktree_changed(count)).into(),
                None => path,
            };
            PickerEntry {
                label: item.label(),
                detail,
                search_detail: true,
            }
        })
        .collect()
}

fn short_path(path: &Path, home: Option<&Path>) -> SharedString {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".into(),
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()).into(),
        None => path.display().to_string().into(),
    }
}

pub enum PickerEvent {
    Open,
    Confirm { entry: usize, secondary: bool },
}

type Footer = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

pub struct Picker {
    this: WeakEntity<Self>,
    list: Entity<ListState<PickerDelegate>>,
    placeholder: fn() -> SharedString,
    width: Pixels,
    anchor: Anchor,
    footer: Option<Footer>,
    open: bool,
    _subscription: Subscription,
}

impl EventEmitter<PickerEvent> for Picker {}

impl Picker {
    pub fn new(
        icon: impl Into<Icon>,
        placeholder: fn() -> SharedString,
        width: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let delegate = PickerDelegate {
            icon: icon.into(),
            row_action: None,
            entries: Arc::default(),
            shown: Arc::default(),
            rows: Vec::new(),
            query: String::new(),
            reset_selection: true,
            checked: None,
            selected: None,
            confirmed: None,
            loading: false,
            search: Task::ready(()),
        };
        let list = cx.new(|cx| ListState::new(delegate, window, cx).searchable(true));
        let subscription = cx.subscribe_in(&list, window, Self::on_list_event);
        Self {
            this: cx.entity().downgrade(),
            list,
            placeholder,
            width,
            anchor: Anchor::TopLeft,
            footer: None,
            open: false,
            _subscription: subscription,
        }
    }

    pub fn with_anchor(mut self, anchor: Anchor) -> Self {
        self.anchor = anchor;
        self
    }

    pub fn with_footer(
        mut self,
        footer: impl Fn(&mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        self.footer = Some(Rc::new(footer));
        self
    }

    pub fn with_row_action(
        self,
        icon: impl Into<Icon>,
        tooltip: fn() -> SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        let icon = icon.into();
        self.list.update(cx, |list, _| {
            let delegate = list.delegate_mut();
            delegate.row_action = Some(RowAction { icon, tooltip });
        });
        self
    }

    pub fn set_entries(
        &mut self,
        entries: Vec<PickerEntry>,
        checked: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.list.update(cx, |list, cx| {
            let delegate = list.delegate_mut();
            delegate.entries = Arc::new(entries);
            delegate.checked = checked;
            delegate.loading = false;
            delegate.start_search(window, cx);
            cx.notify();
        });
    }

    pub fn set_checked(&mut self, checked: Option<usize>, cx: &mut Context<Self>) {
        self.list.update(cx, |list, cx| {
            list.delegate_mut().checked = checked;
            cx.notify();
        });
    }

    pub fn set_loading(&mut self, loading: bool, cx: &mut Context<Self>) {
        self.list.update(cx, |list, cx| {
            list.delegate_mut().loading = loading;
            cx.notify();
        });
    }

    pub fn is_empty(&self, cx: &App) -> bool {
        self.list.read(cx).delegate().entries.is_empty()
    }

    pub fn close(&mut self, cx: &mut Context<Self>) {
        if self.open {
            self.open = false;
            cx.notify();
        }
    }

    fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.open == open {
            return;
        }
        self.open = open;
        if open {
            self.list
                .update(cx, |list, cx| list.set_query("", window, cx));
            cx.emit(PickerEvent::Open);
        }
        cx.notify();
    }

    fn on_list_event(
        &mut self,
        list: &Entity<ListState<PickerDelegate>>,
        event: &ListEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ListEvent::Confirm(_) => {
                let confirmed = list.update(cx, |list, _| list.delegate_mut().confirmed.take());
                self.close(cx);
                if let Some((entry, secondary)) = confirmed {
                    cx.emit(PickerEvent::Confirm { entry, secondary });
                }
            }
            ListEvent::Cancel => self.close(cx),
            ListEvent::Select(_) => {}
        }
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.list.focus_handle(cx)
    }

    pub fn inline(&self, max_height: Pixels) -> List<PickerDelegate> {
        List::new(&self.list)
            .small()
            .search_placeholder((self.placeholder)())
            .max_h(max_height)
            .p_1()
    }

    pub fn popover<T>(&self, id: impl Into<ElementId>, trigger: T, cx: &App) -> Popover
    where
        T: Selectable + IntoElement + 'static,
    {
        let list = self.list.clone();
        let focus = list.focus_handle(cx);
        let this = self.this.clone();
        let footer = self.footer.clone();
        let placeholder = self.placeholder;
        let width = self.width;
        let anchor = self.anchor;
        Popover::new(id)
            .p_0()
            .anchor(anchor)
            .trigger(trigger)
            .open(self.open)
            .track_focus(&focus)
            .on_open_change(move |open, window, cx| {
                let _ = this.update(cx, |picker, cx| picker.set_open(*open, window, cx));
            })
            .content(move |_, window, cx| {
                let border = cx.theme().border;
                v_flex()
                    .w(width)
                    .child(
                        List::new(&list)
                            .small()
                            .search_placeholder(placeholder())
                            .max_h(LIST_MAX_HEIGHT)
                            .p_1(),
                    )
                    .when_some(footer.clone(), |el, footer| {
                        el.child(
                            div()
                                .p_1()
                                .border_t_1()
                                .border_color(border)
                                .child(footer(window, cx)),
                        )
                    })
            })
    }
}

struct PickerRow {
    entry: usize,
    label: Vec<Range<usize>>,
    detail: Vec<Range<usize>>,
}

#[derive(Clone)]
struct RowAction {
    icon: Icon,
    tooltip: fn() -> SharedString,
}

pub struct PickerDelegate {
    icon: Icon,
    row_action: Option<RowAction>,
    entries: Arc<Vec<PickerEntry>>,
    shown: Arc<Vec<PickerEntry>>,
    rows: Vec<PickerRow>,
    query: String,
    reset_selection: bool,
    checked: Option<usize>,
    selected: Option<usize>,
    confirmed: Option<(usize, bool)>,
    loading: bool,
    search: Task<()>,
}

impl PickerDelegate {
    fn is_stale(&self) -> bool {
        self.reset_selection || !Arc::ptr_eq(&self.shown, &self.entries)
    }

    fn selected_key(&self) -> Option<(SharedString, SharedString)> {
        let entry = self.shown.get(self.rows.get(self.selected?)?.entry)?;
        Some((entry.label.clone(), entry.detail.clone()))
    }

    fn install(&mut self, entries: Arc<Vec<PickerEntry>>, rows: Vec<PickerRow>) -> Option<usize> {
        let keep = (!self.reset_selection)
            .then(|| self.selected_key())
            .flatten();
        self.shown = entries;
        self.rows = rows;
        self.reset_selection = false;
        if self.rows.is_empty() {
            return None;
        }
        let kept = keep.and_then(|(label, detail)| {
            self.rows.iter().position(|row| {
                let entry = &self.shown[row.entry];
                entry.label == label && entry.detail == detail
            })
        });
        let checked = self
            .checked
            .filter(|_| self.query.trim().is_empty())
            .and_then(|checked| self.rows.iter().position(|row| row.entry == checked));
        Some(kept.or(checked).unwrap_or(0))
    }

    fn start_search(&mut self, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let query = self.query.clone();
        let entries = self.entries.clone();
        self.search = cx.spawn_in(window, async move |list, cx| {
            let rows = cx
                .background_spawn({
                    let entries = entries.clone();
                    async move { rank_rows(&query, &entries) }
                })
                .await;
            let _ = list.update_in(cx, |list, window, cx| {
                let row = list
                    .delegate_mut()
                    .install(entries, rows)
                    .map(IndexPath::new);
                list.set_selected_index(row, window, cx);
                if let Some(row) = row {
                    list.scroll_to_item(row, ScrollStrategy::Center, window, cx);
                }
                cx.notify();
            });
        });
    }
}

fn rank_rows(query: &str, entries: &[PickerEntry]) -> Vec<PickerRow> {
    let items = entries.iter().map(|entry| {
        (
            entry.label.as_ref(),
            entry.search_detail.then_some(entry.detail.as_ref()),
        )
    });
    rank(query, items)
        .into_iter()
        .map(|ranked| {
            let entry = &entries[ranked.index];
            PickerRow {
                entry: ranked.index,
                label: highlight_ranges(&entry.label, &ranked.label),
                detail: highlight_ranges(&entry.detail, &ranked.detail),
            }
        })
        .collect()
}

impl ListDelegate for PickerDelegate {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.query = query.to_string();
        self.reset_selection = true;
        self.start_search(window, cx);
        Task::ready(())
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.rows.len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let row = self.rows.get(ix.row)?;
        let entry = self.shown.get(row.entry)?;
        let theme = cx.theme();
        let highlight = HighlightStyle {
            color: Some(theme.blue),
            ..Default::default()
        };
        let label = StyledText::new(entry.label.clone())
            .with_highlights(row.label.iter().map(|range| (range.clone(), highlight)));
        let detail = StyledText::new(entry.detail.clone())
            .with_highlights(row.detail.iter().map(|range| (range.clone(), highlight)));
        let selected = self.selected == Some(ix.row);
        let entry_ix = row.entry;
        let action = self.row_action.as_ref().map(|action| {
            div()
                .flex_none()
                .invisible()
                .when(selected, |el| el.visible())
                .group_hover("picker-row", |s| s.visible())
                .child(
                    Button::new(("picker-row-action", ix.row))
                        .ghost()
                        .xsmall()
                        .icon(action.icon.clone())
                        .tooltip((action.tooltip)())
                        .on_click(cx.listener(move |list, _, _, cx| {
                            cx.stop_propagation();
                            list.delegate_mut().confirmed = Some((entry_ix, true));
                            cx.emit(ListEvent::Confirm(ix));
                        })),
                )
        });
        let show_check = self.row_action.is_none();
        Some(
            ListItem::new(("picker-row", ix.row))
                .px_2()
                .when(show_check, |item| {
                    item.check_icon(IconName::Check).confirmed(
                        Arc::ptr_eq(&self.shown, &self.entries) && self.checked == Some(row.entry),
                    )
                })
                .child(
                    h_flex()
                        .group("picker-row")
                        .w_full()
                        .min_w_0()
                        .gap_2()
                        .items_center()
                        .child(
                            self.icon
                                .clone()
                                .small()
                                .flex_none()
                                .text_color(theme.muted_foreground),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_sm()
                                .child(label),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(detail),
                        )
                        .children(action),
                ),
        )
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div()
            .w_full()
            .py_4()
            .flex()
            .justify_center()
            .text_sm()
            .text_color(cx.theme().muted_foreground)
            .child(tr().no_matches.clone())
    }

    fn loading(&self, _: &App) -> bool {
        self.loading
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix.map(|ix| ix.row);
    }

    fn confirm(&mut self, secondary: bool, _: &mut Window, _: &mut Context<ListState<Self>>) {
        if self.is_stale() {
            self.search = Task::ready(());
            let entries = self.entries.clone();
            let rows = rank_rows(&self.query, &entries);
            self.selected = self.install(entries, rows);
        }
        self.confirmed = self
            .selected
            .and_then(|row| self.rows.get(row))
            .map(|row| (row.entry, secondary));
    }
}
