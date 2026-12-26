use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use git_repo::Repo;
use gpui::{
    AnyElement, AppContext as _, Context, ElementId, Entity, Hsla, InteractiveElement as _,
    IntoElement, ListAlignment, ListOffset, ListState, ParentElement as _, Rgba, SharedString,
    Styled as _, Task, div, list, prelude::FluentBuilder as _, px, relative,
};
use gpui_component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    spinner::Spinner,
    v_flex,
};
use review_core::md_diff::{MdDiff, Row, RowKind};
use review_core::{FileStatus, Side};
use ui_resources::Icons;

use super::comments::remote_markdown;
use super::find_bar::FindHitStyle;
use super::image_preview::read_regular_file;
use super::model::ReviewFile;
use super::{ReviewSource, ReviewView};
use crate::localization::tr;
use crate::settings_store::{settings, update_settings};

gpui::actions!(review, [ToggleRenderedMarkdown]);

const MAX_MARKDOWN_BYTES: u64 = 2 * 1024 * 1024;
const FOLD_CONTEXT: usize = 2;
const FOLD_MIN: usize = 3;
const EXTENSIONS: [&str; 5] = ["md", "markdown", "mdown", "mkd", "mkdn"];
const OLD_HIT: u8 = 1;
const NEW_HIT: u8 = 2;
const OLD_CURRENT: u8 = 4;
const NEW_CURRENT: u8 = 8;

enum Source {
    Blob(String),
    Disk(PathBuf),
    Empty,
}

enum Loaded {
    Idle,
    Loading,
    Ready(Arc<MdDiff>),
    TooLarge,
    Failed,
}

#[derive(Clone)]
enum Item {
    Row(usize),
    Fold {
        run: usize,
        first: usize,
        count: usize,
        label: SharedString,
    },
}

struct RowText {
    old: Option<SharedString>,
    new: Option<SharedString>,
}

pub(super) struct MarkdownView {
    enabled: bool,
    code_for: Option<SharedString>,
    key: Option<(SharedString, String)>,
    generation: u64,
    loaded: Loaded,
    list: ListState,
    items: Rc<Vec<Item>>,
    texts: Rc<Vec<RowText>>,
    expanded: HashSet<usize>,
    cursor: Option<usize>,
    comments_label: Option<(usize, SharedString)>,
    old_rows: Vec<Option<usize>>,
    new_rows: Vec<Option<usize>>,
    found: Rc<Vec<u8>>,
    _task: Task<()>,
}

impl MarkdownView {
    pub(super) fn new(enabled: bool) -> Self {
        Self {
            enabled,
            code_for: None,
            key: None,
            generation: 0,
            loaded: Loaded::Idle,
            list: ListState::new(0, ListAlignment::Top, px(400.)),
            items: Rc::default(),
            texts: Rc::default(),
            expanded: HashSet::new(),
            cursor: None,
            comments_label: None,
            old_rows: Vec::new(),
            new_rows: Vec::new(),
            found: Rc::default(),
            _task: Task::ready(()),
        }
    }

    fn forget(&mut self) {
        self.key = None;
        self.generation += 1;
        self.loaded = Loaded::Idle;
        self.items = Rc::default();
        self.texts = Rc::default();
        self.expanded.clear();
        self.cursor = None;
        self.old_rows.clear();
        self.new_rows.clear();
        self.found = Rc::default();
        self.list.reset(0);
        self._task = Task::ready(());
    }

    fn diff(&self) -> Option<&Arc<MdDiff>> {
        match &self.loaded {
            Loaded::Ready(diff) => Some(diff),
            _ => None,
        }
    }

    fn rebuild_items(&mut self) {
        let Some(diff) = self.diff() else {
            return;
        };
        self.items = Rc::new(build_items(&diff.rows, &self.expanded));
    }
}

pub fn is_markdown(path: &str) -> bool {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|m| e.eq_ignore_ascii_case(m)))
}

fn build_items(rows: &[Row], expanded: &HashSet<usize>) -> Vec<Item> {
    if rows.iter().all(|row| row.kind == RowKind::Same) {
        return (0..rows.len()).map(Item::Row).collect();
    }
    let mut items = Vec::with_capacity(rows.len());
    let mut ix = 0;
    while ix < rows.len() {
        if rows[ix].kind != RowKind::Same {
            items.push(Item::Row(ix));
            ix += 1;
            continue;
        }
        let start = ix;
        while ix < rows.len() && rows[ix].kind == RowKind::Same {
            ix += 1;
        }
        let end = ix;
        let lead = if start == 0 { 0 } else { FOLD_CONTEXT };
        let trail = if end == rows.len() { 0 } else { FOLD_CONTEXT };
        let hidden = (end - start).saturating_sub(lead + trail);
        if hidden >= FOLD_MIN && !expanded.contains(&start) {
            items.extend((start..start + lead).map(Item::Row));
            items.push(Item::Fold {
                run: start,
                first: start + lead,
                count: hidden,
                label: tr().md_unchanged(hidden).into(),
            });
            items.extend((end - trail..end).map(Item::Row));
        } else {
            items.extend((start..end).map(Item::Row));
        }
    }
    items
}

fn hex(color: Hsla) -> String {
    let rgba = Rgba::from(color);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        byte(rgba.r),
        byte(rgba.g),
        byte(rgba.b),
        byte(rgba.a)
    )
}

fn row_texts(diff: &MdDiff, removed: Hsla, added: Hsla) -> Vec<RowText> {
    let old_open = format!("<mark color=\"{}\">", hex(removed));
    let new_open = format!("<mark color=\"{}\">", hex(added));
    diff.rows
        .iter()
        .map(|row| RowText {
            old: row.old.map(|block| {
                diff.old
                    .render_text(block, &row.old_marks, &old_open, "</mark>")
                    .into()
            }),
            new: row.new.map(|block| {
                diff.new
                    .render_text(block, &row.new_marks, &new_open, "</mark>")
                    .into()
            }),
        })
        .collect()
}

fn sources(file: &ReviewFile, repo: &Repo, source: &ReviewSource) -> (Source, Source) {
    let old = match file.status {
        FileStatus::Added => Source::Empty,
        _ => Source::Blob(file.old_blob.clone()),
    };
    let new = match (file.status, source) {
        (FileStatus::Deleted, _) => Source::Empty,
        (_, ReviewSource::WorkingTree { worktree }) => {
            let root = worktree.as_deref().unwrap_or_else(|| repo.root());
            Source::Disk(root.join(file.new_path.as_ref()))
        }
        _ => Source::Blob(file.new_blob.clone()),
    };
    (old, new)
}

enum Read {
    Text(String),
    TooLarge,
}

fn read(repo: &Repo, source: &Source) -> anyhow::Result<Read> {
    let bytes = match source {
        Source::Empty => return Ok(Read::Text(String::new())),
        Source::Blob(id) => {
            if repo.blob_size(id)? > MAX_MARKDOWN_BYTES {
                return Ok(Read::TooLarge);
            }
            repo.blob(id)?
        }
        Source::Disk(path) => read_regular_file(path, MAX_MARKDOWN_BYTES)?,
    };
    if bytes.len() as u64 > MAX_MARKDOWN_BYTES {
        return Ok(Read::TooLarge);
    }
    Ok(Read::Text(String::from_utf8_lossy(&bytes).into_owned()))
}

fn load(repo: &Repo, old: &Source, new: &Source) -> anyhow::Result<Option<MdDiff>> {
    let (Read::Text(old), Read::Text(new)) = (read(repo, old)?, read(repo, new)?) else {
        return Ok(None);
    };
    Ok(Some(review_core::md_diff::diff(&old, &new)))
}

impl ReviewView {
    fn markdown_file(&self) -> Option<&ReviewFile> {
        let file = self.review.as_ref()?.files.get(self.current_file?)?;
        (!file.binary && is_markdown(&file.path)).then_some(file)
    }

    pub(super) fn shows_markdown_file(&self) -> bool {
        self.markdown_file().is_some()
    }

    pub(super) fn markdown_active(&self) -> bool {
        !self.feed_mode_active
            && self.markdown.enabled
            && self
                .markdown_file()
                .is_some_and(|file| self.markdown.code_for.as_ref() != Some(&file.path))
    }

    pub fn toggle_rendered_markdown(&mut self, cx: &mut Context<Self>) {
        if self.markdown.enabled && self.markdown.code_for.take().is_some() {
            self.request_markdown(cx);
            cx.notify();
            return;
        }
        update_settings(cx, |s| s.markdown_rendered = !s.markdown_rendered);
    }

    pub(super) fn show_markdown_code(&mut self, cx: &mut Context<Self>) {
        if !self.markdown_active() {
            return;
        }
        self.markdown.code_for = self.markdown_file().map(|file| file.path.clone());
        self.request_markdown(cx);
        cx.notify();
    }

    pub(super) fn leave_markdown_file(&mut self) {
        self.markdown.code_for = None;
    }

    pub(super) fn sync_markdown_setting(&mut self, cx: &mut Context<Self>) {
        let enabled = settings(cx).markdown_rendered;
        if enabled == self.markdown.enabled {
            return;
        }
        self.markdown.enabled = enabled;
        self.markdown.code_for = None;
        self.request_markdown(cx);
        cx.notify();
    }

    pub(super) fn request_markdown(&mut self, cx: &mut Context<Self>) {
        if !self.markdown_active() {
            if self.markdown.key.is_some() {
                self.markdown.forget();
            }
            return;
        }
        let Some(file) = self.markdown_file() else {
            return;
        };
        let key = (file.path.clone(), file.fingerprint.clone());
        if self.markdown.key.as_ref() == Some(&key) {
            return;
        }
        let (old, new) = sources(file, &self.repo, &self.source);
        self.markdown.forget();
        self.markdown.key = Some(key);
        self.markdown.loaded = Loaded::Loading;
        let generation = self.markdown.generation;
        let repo = self.repo.clone();
        self.markdown._task = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { load(&repo, &old, &new) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.markdown.generation != generation {
                    return;
                }
                this.markdown.loaded = match result {
                    Ok(Some(diff)) => Loaded::Ready(Arc::new(diff)),
                    Ok(None) => Loaded::TooLarge,
                    Err(err) => {
                        log::warn!("rendered markdown: {err:#}");
                        Loaded::Failed
                    }
                };
                if let Some(diff) = this.markdown.diff().cloned() {
                    (this.markdown.old_rows, this.markdown.new_rows) = diff.rows_by_block();
                }
                this.restyle_markdown(cx);
                this.markdown.rebuild_items();
                this.markdown.list.reset(this.markdown.items.len());
                this.sync_markdown_find();
                cx.notify();
            });
        });
    }

    pub(super) fn restyle_markdown(&mut self, cx: &mut Context<Self>) {
        let Some(diff) = self.markdown.diff().cloned() else {
            return;
        };
        let theme = cx.theme();
        self.markdown.texts = Rc::new(row_texts(
            &diff,
            theme.danger.opacity(0.3),
            theme.success.opacity(0.3),
        ));
        cx.notify();
    }

    fn expand_markdown_fold(&mut self, run: usize, cx: &mut Context<Self>) {
        let Some(at) = self
            .markdown
            .items
            .iter()
            .position(|item| matches!(item, Item::Fold { run: r, .. } if *r == run))
        else {
            return;
        };
        let Item::Fold { count, .. } = self.markdown.items[at] else {
            return;
        };
        self.markdown.expanded.insert(run);
        self.markdown.rebuild_items();
        self.markdown.list.splice(at..at + 1, count);
        cx.notify();
    }

    pub(super) fn sync_markdown_find(&mut self) {
        let Some(diff) = self.markdown.diff().cloned() else {
            return;
        };
        let path = self.markdown_file().map(|file| file.path.clone());
        let found = self
            .find
            .as_ref()
            .and_then(|find| find.found_lines())
            .filter(|found| Some(&found.path) == path.as_ref());
        let mut flags = vec![0u8; diff.rows.len()];
        if let Some(found) = found {
            let mut mark = |lines: &[u32], old: bool, flag: u8| {
                let (document, rows) = if old {
                    (&diff.old, &self.markdown.old_rows)
                } else {
                    (&diff.new, &self.markdown.new_rows)
                };
                for &line in lines {
                    let row = document
                        .block_at_line(line)
                        .and_then(|block| rows.get(block).copied().flatten());
                    if let Some(slot) = row.and_then(|row| flags.get_mut(row)) {
                        *slot |= flag;
                    }
                }
            };
            mark(&found.old, true, OLD_HIT);
            mark(&found.new, false, NEW_HIT);
            mark(&found.current_old, true, OLD_CURRENT);
            mark(&found.current_new, false, NEW_CURRENT);
        }
        self.markdown.found = Rc::new(flags);
    }

    pub(super) fn reveal_markdown_find(&mut self, cx: &mut Context<Self>) {
        let Some(diff) = self.markdown.diff().cloned() else {
            return;
        };
        let Some((_, side, line)) = self.find.as_ref().and_then(|find| find.current_line()) else {
            return;
        };
        let (document, rows) = match side {
            Side::Old => (&diff.old, &self.markdown.old_rows),
            Side::New => (&diff.new, &self.markdown.new_rows),
        };
        let Some(row) = document
            .block_at_line(line)
            .and_then(|block| rows.get(block).copied().flatten())
        else {
            return;
        };
        let fold = self.markdown.items.iter().find_map(|item| match item {
            Item::Fold {
                run, first, count, ..
            } if (*first..first + count).contains(&row) => Some(*run),
            _ => None,
        });
        if let Some(run) = fold {
            self.expand_markdown_fold(run, cx);
        }
        if let Some(ix) = self
            .markdown
            .items
            .iter()
            .position(|item| matches!(item, Item::Row(r) if *r == row))
        {
            self.markdown.list.scroll_to_reveal_item(ix);
            cx.notify();
        }
    }

    pub(super) fn markdown_step(&mut self, forward: bool) -> bool {
        let diff = match &self.markdown.loaded {
            Loaded::Ready(diff) => diff.clone(),
            Loaded::Idle | Loaded::Loading => return true,
            Loaded::TooLarge | Loaded::Failed => return false,
        };
        let items = &self.markdown.items;
        let changed = |ix: usize| match items[ix] {
            Item::Row(row) => diff.rows[row].kind != RowKind::Same,
            Item::Fold { .. } => false,
        };
        let starts: Vec<usize> = (0..items.len())
            .filter(|&ix| changed(ix) && (ix == 0 || !changed(ix - 1)))
            .collect();
        let target = if forward {
            Some(self.markdown.cursor.map_or(0, |k| k + 1)).filter(|&k| k < starts.len())
        } else {
            self.markdown.cursor.and_then(|k| k.checked_sub(1))
        };
        let Some(k) = target else {
            return false;
        };
        self.markdown.cursor = Some(k);
        self.markdown.list.scroll_to(ListOffset {
            item_ix: starts[k],
            offset_in_item: px(0.),
        });
        true
    }

    pub(super) fn render_markdown_toggle(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.shows_markdown_file() {
            return None;
        }
        Some(
            Button::new("toggle-rendered-markdown")
                .ghost()
                .small()
                .icon(Icon::new(Icons::BookOpen))
                .selected(self.markdown_active())
                .tooltip_with_action(
                    tr().md_rendered.clone(),
                    &ToggleRenderedMarkdown,
                    Some("Review"),
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_rendered_markdown(cx)))
                .into_any_element(),
        )
    }

    pub(super) fn render_markdown(
        &mut self,
        split: bool,
        ratio: f32,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.markdown_active() {
            return None;
        }
        let s = tr();
        let theme = cx.theme();
        let message = |text: SharedString| {
            v_flex()
                .size_full()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(text)
                .into_any_element()
        };
        let diff = match &self.markdown.loaded {
            Loaded::Idle | Loaded::Loading => {
                return Some(
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .child(Spinner::new())
                        .into_any_element(),
                );
            }
            Loaded::TooLarge => return Some(message(s.md_too_large.clone())),
            Loaded::Failed => return Some(message(s.md_failed.clone())),
            Loaded::Ready(diff) => diff.clone(),
        };
        let colors = Colors {
            border: theme.border,
            muted: theme.muted,
            muted_foreground: theme.muted_foreground,
            removed: theme.danger,
            added: theme.success,
            hit: FindHitStyle::regular(theme.warning, theme.is_dark()).decoration,
            current: FindHitStyle::current(theme.warning, theme.is_dark()).decoration,
        };
        let unchanged = diff.rows.iter().all(|row| row.kind == RowKind::Same);
        let comments = self.markdown_file().map_or(0, |file| {
            self.by_file.get(&file.path).map_or(0, Vec::len)
                + self.drafts.by_file.get(&file.path).map_or(0, Vec::len)
        });
        if comments == 0 {
            self.markdown.comments_label = None;
        } else if self.markdown.comments_label.as_ref().map(|(n, _)| *n) != Some(comments) {
            self.markdown.comments_label = Some((comments, s.md_comments(comments).into()));
        }
        let comments_label = self
            .markdown
            .comments_label
            .as_ref()
            .map(|(_, l)| l.clone());
        let notice = (unchanged || comments > 0).then(|| {
            h_flex()
                .gap_3()
                .px_4()
                .py_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .border_b_1()
                .border_color(theme.border)
                .when(unchanged, |el| el.child(s.md_no_changes.clone()))
                .when(comments > 0, |el| {
                    el.child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .child(Icon::new(Icons::MessageSquare).xsmall())
                            .children(comments_label),
                    )
                    .child(
                        Button::new("md-show-code")
                            .ghost()
                            .xsmall()
                            .label(s.md_show_code.clone())
                            .on_click(cx.listener(|this, _, _, cx| this.show_markdown_code(cx))),
                    )
                })
        });
        let items = self.markdown.items.clone();
        let texts = self.markdown.texts.clone();
        let found = self.markdown.found.clone();
        let view = cx.entity();
        let body = list(self.markdown.list.clone(), move |ix, _, _| {
            let Some(item) = items.get(ix) else {
                return div().into_any_element();
            };
            match item {
                Item::Fold { run, label, .. } => render_fold(&view, *run, label, &colors),
                Item::Row(row) => {
                    let row = *row;
                    let (Some(entry), Some(text)) = (diff.rows.get(row), texts.get(row)) else {
                        return div().into_any_element();
                    };
                    let kind = entry.kind;
                    let flags = found.get(row).copied().unwrap_or(0);
                    if split {
                        render_split_row(row, kind, text, flags, ratio, &colors)
                    } else {
                        render_unified_row(row, kind, text, flags, &colors)
                    }
                }
            }
        })
        .size_full();
        Some(
            v_flex()
                .size_full()
                .children(notice)
                .child(div().flex_1().min_h_0().child(body))
                .into_any_element(),
        )
    }
}

#[derive(Clone, Copy)]
struct Colors {
    border: Hsla,
    muted: Hsla,
    muted_foreground: Hsla,
    removed: Hsla,
    added: Hsla,
    hit: Hsla,
    current: Hsla,
}

impl Colors {
    fn find(&self, flags: u8, hit: u8, current: u8) -> Option<Hsla> {
        if flags & current != 0 {
            Some(self.current)
        } else if flags & hit != 0 {
            Some(self.hit)
        } else {
            None
        }
    }
}

fn block(
    id: &'static str,
    row: usize,
    text: &SharedString,
    bar: Option<Hsla>,
    find: Option<Hsla>,
) -> gpui::Div {
    div()
        .min_w_0()
        .px_4()
        .py_1()
        .map(|el| match bar {
            Some(bar) => el.border_l_4().border_color(bar).bg(bar.opacity(0.07)),
            None => el.ml_1(),
        })
        .when_some(find, |el, find| el.bg(find))
        .child(
            remote_markdown(
                ElementId::NamedInteger(id.into(), row as u64),
                text.clone(),
                &Default::default(),
            )
            .selectable(true),
        )
}

fn empty_side(colors: &Colors) -> gpui::Div {
    div().size_full().bg(colors.muted.opacity(0.35))
}

fn render_split_row(
    row: usize,
    kind: RowKind,
    text: &RowText,
    flags: u8,
    ratio: f32,
    colors: &Colors,
) -> AnyElement {
    let old_find = colors.find(flags, OLD_HIT, OLD_CURRENT);
    let new_find = colors.find(flags, NEW_HIT, NEW_CURRENT);
    let (old_bar, new_bar) = match kind {
        RowKind::Same => (None, None),
        RowKind::Changed => (Some(colors.removed), Some(colors.added)),
        RowKind::Added => (None, Some(colors.added)),
        RowKind::Removed => (Some(colors.removed), None),
    };
    let old = match &text.old {
        Some(text) => block("md-old", row, text, old_bar, old_find),
        None => empty_side(colors),
    };
    let new = match &text.new {
        Some(text) => block("md-new", row, text, new_bar, new_find),
        None => empty_side(colors),
    };
    h_flex()
        .w_full()
        .items_stretch()
        .child(div().flex_none().w(relative(ratio)).min_w_0().child(old))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .border_l_1()
                .border_color(colors.border)
                .child(new),
        )
        .into_any_element()
}

fn render_unified_row(
    row: usize,
    kind: RowKind,
    text: &RowText,
    flags: u8,
    colors: &Colors,
) -> AnyElement {
    let old_find = colors.find(flags, OLD_HIT, OLD_CURRENT);
    let new_find = colors.find(flags, NEW_HIT, NEW_CURRENT);
    let old = text
        .old
        .as_ref()
        .filter(|_| matches!(kind, RowKind::Changed | RowKind::Removed))
        .map(|text| block("md-old", row, text, Some(colors.removed), old_find).opacity(0.75));
    let new = text.new.as_ref().map(|text| {
        let bar = (kind != RowKind::Same).then_some(colors.added);
        block("md-new", row, text, bar, new_find)
    });
    v_flex()
        .w_full()
        .children(old)
        .children(new)
        .into_any_element()
}

fn render_fold(
    view: &Entity<ReviewView>,
    run: usize,
    label: &SharedString,
    colors: &Colors,
) -> AnyElement {
    let view = view.clone();
    h_flex()
        .id(ElementId::NamedInteger("md-fold".into(), run as u64))
        .w_full()
        .justify_center()
        .py_0p5()
        .my_1()
        .bg(colors.muted.opacity(0.5))
        .text_color(colors.muted_foreground)
        .child(
            Button::new(ElementId::NamedInteger("md-fold-button".into(), run as u64))
                .ghost()
                .xsmall()
                .icon(Icon::new(Icons::ChevronsUpDown))
                .label(label.clone())
                .on_click(move |_, _, cx| {
                    view.update(cx, |this, cx| this.expand_markdown_fold(run, cx))
                }),
        )
        .into_any_element()
}
