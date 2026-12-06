use std::path::{Path, PathBuf};

use forge::{ForgeKind, RequestSort};
use git_repo::{Branch, BranchKind, Repo};
use gpui::{
    Anchor, AppContext as _, Context, ElementId, Entity, EventEmitter, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    StyleRefinement, Styled as _, Subscription, Task, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    spinner::Spinner,
    tag::Tag,
    tooltip::Tooltip,
    v_flex,
};
use review_core::fuzzy_match;
use ui_resources::Icons;

use super::ShowSettings;
use crate::localization::tr;
use crate::picker::{
    Picker, PickerEvent, WorktreeInfo, branch_entries, list_worktrees, worktree_entries,
};
use crate::review::ReviewSource;
use crate::review::avatars::{self, Face};
use crate::settings_store::{SettingsStore, settings, update_settings};

pub enum StartEvent {
    Open(ReviewSource),
    OpenSettings,
}

impl EventEmitter<StartEvent> for StartView {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Target,
    Source,
}

struct BranchField {
    name: Option<SharedString>,
    hint: Option<SharedString>,
    picker: Entity<Picker>,
}

pub struct StartView {
    repo: Repo,
    branches: Vec<Branch>,
    loading_branches: bool,
    target: BranchField,
    source: BranchField,
    worktrees: Vec<WorktreeInfo>,
    selected_worktree: Option<PathBuf>,
    worktree_trigger: Option<(SharedString, Option<SharedString>)>,
    worktree_picker: Entity<Picker>,
    search: Entity<InputState>,
    search_text: String,
    sort: RequestSort,
    lang: ui_resources::i18n::Lang,
    forge_project: Option<(ForgeKind, String)>,
    forge_key: u64,
    merge_requests: Vec<MrRow>,
    visible_rows: Vec<usize>,
    direct_target: Option<DirectTarget>,
    loaded_at: i64,
    mr_state: MrListState,
    _branches_task: Task<()>,
    _worktrees_task: Task<()>,
    _mrs_task: Task<()>,
    _subscriptions: Vec<Subscription>,
}

const MAX_FACES: usize = 4;

fn server_page_limit(kind: ForgeKind) -> usize {
    match kind {
        ForgeKind::GitLab => 100,
        ForgeKind::GitHub => 300,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DirectKind {
    Url,
    ExplicitRef,
    BareNumber,
}

struct DirectTarget {
    kind: DirectKind,
    source: ReviewSource,
    action_label: SharedString,
    show_action: bool,
}

struct MrRow {
    iid: u64,
    reference: String,
    title: SharedString,
    title_lower: String,
    source_branch: String,
    target_branch: String,
    author_name: String,
    author_username: String,
    people_search: Vec<String>,
    base_subtitle: String,
    subtitle: SharedString,
    created_at: Option<i64>,
    updated_at: Option<i64>,
    draft: bool,
    author: Face,
    people: Vec<Face>,
    people_tooltip: Option<SharedString>,
    comments: Option<SharedString>,
    source: ReviewSource,
}

impl MrRow {
    fn new(request: &forge::Request, project: &str, now: i64, sort: RequestSort) -> Self {
        let reference = request.reference();
        let base_subtitle = format!(
            "{} · {} · {} → {}",
            reference, request.author.name, request.source_branch, request.target_branch
        );
        let created_at = request
            .created_at
            .as_deref()
            .and_then(review_core::parse_timestamp);
        let updated_at = request
            .updated_at
            .as_deref()
            .and_then(review_core::parse_timestamp);
        let mut people: Vec<&forge::User> = Vec::new();
        for user in request.reviewers.iter().chain(&request.assignees) {
            if user.username != request.author.username
                && !people.iter().any(|p| p.username == user.username)
            {
                people.push(user);
            }
        }
        let people_search: Vec<String> = people
            .iter()
            .flat_map(|user| [user.name.to_lowercase(), user.username.to_lowercase()])
            .collect();
        let people_tooltip = (!people.is_empty()).then(|| {
            let names: Vec<&str> = people.iter().map(|user| user.name.as_str()).collect();
            SharedString::from(names.join(", "))
        });
        let mut row = Self {
            iid: request.number,
            reference: reference.to_lowercase(),
            title: request.title.clone().into(),
            title_lower: request.title.to_lowercase(),
            source_branch: request.source_branch.to_lowercase(),
            target_branch: request.target_branch.to_lowercase(),
            author_name: request.author.name.to_lowercase(),
            author_username: request.author.username.to_lowercase(),
            people_search,
            base_subtitle,
            subtitle: SharedString::default(),
            created_at,
            updated_at,
            draft: request.draft,
            author: Face::of(&request.author),
            people: people
                .iter()
                .take(MAX_FACES)
                .map(|user| Face::of(user))
                .collect(),
            people_tooltip,
            comments: request
                .comments
                .filter(|&count| count > 0)
                .map(|count| count.to_string().into()),
            source: ReviewSource::MergeRequest {
                forge: request.kind,
                project: project.to_string(),
                number: request.number,
            },
        };
        row.refresh_subtitle(now, sort);
        row
    }

    fn sort_timestamp(&self, sort: RequestSort) -> Option<i64> {
        match sort {
            RequestSort::Created => self.created_at.or(self.updated_at),
            RequestSort::Updated => self.updated_at.or(self.created_at),
        }
    }

    fn refresh_subtitle(&mut self, now: i64, sort: RequestSort) {
        let mut subtitle = self.base_subtitle.clone();
        if let Some(ts) = self.sort_timestamp(sort) {
            subtitle.push_str(" · ");
            subtitle.push_str(&tr().relative_time(now - ts));
        }
        self.subtitle = subtitle.into();
    }
}

enum MrListState {
    Unconfigured(ForgeKind),
    NoRemote,
    Loading,
    Loaded,
    Failed(SharedString),
}

impl StartView {
    pub fn new(repo: Repo, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let s = tr();
        let new_picker = |window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| {
                Picker::new(
                    Icons::GitBranch,
                    || tr().search_branches.clone(),
                    px(420.),
                    window,
                    cx,
                )
            })
        };
        let target = new_picker(window, cx);
        let source = new_picker(window, cx);
        let worktree_picker = cx.new(|cx| {
            Picker::new(
                Icons::GitBranch,
                || tr().search_worktrees.clone(),
                px(440.),
                window,
                cx,
            )
        });
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(s.search_requests.clone()));
        let sort = settings(cx).request_sort;
        let subscriptions = vec![
            cx.subscribe_in(
                &search,
                window,
                |this, input, event: &InputEvent, window, cx| match event {
                    InputEvent::Change => {
                        this.search_text = input.read(cx).value().trim().to_string();
                        this.rebuild_visible_rows(cx);
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        this.open_from_search(window, cx);
                    }
                    _ => {}
                },
            ),
            cx.subscribe(&target, |this, _, event: &PickerEvent, cx| {
                this.on_pick(Side::Target, event, cx)
            }),
            cx.subscribe(&source, |this, _, event: &PickerEvent, cx| {
                this.on_pick(Side::Source, event, cx)
            }),
            cx.subscribe_in(
                &worktree_picker,
                window,
                |this, _, event: &PickerEvent, window, cx| this.on_worktree_pick(event, window, cx),
            ),
            cx.observe(&target, |_, _, cx| cx.notify()),
            cx.observe(&source, |_, _, cx| cx.notify()),
            cx.observe(&worktree_picker, |_, _, cx| cx.notify()),
            cx.observe_global_in::<SettingsStore>(window, |this, window, cx| {
                let active_lang = ui_resources::i18n::active();
                if active_lang != this.lang {
                    this.lang = active_lang;
                    this.refresh_locale(window, cx);
                }
                if forge_key(cx) != this.forge_key {
                    this.load_merge_requests(true, cx);
                    return;
                }
                let next_sort = settings(cx).request_sort;
                if next_sort != this.sort {
                    this.apply_sort(next_sort, cx);
                }
            }),
        ];
        let mut this = Self {
            repo,
            branches: Vec::new(),
            loading_branches: true,
            target: BranchField {
                name: None,
                hint: None,
                picker: target,
            },
            source: BranchField {
                name: None,
                hint: None,
                picker: source,
            },
            worktrees: Vec::new(),
            selected_worktree: None,
            worktree_trigger: None,
            worktree_picker,
            search,
            search_text: String::new(),
            sort,
            lang: ui_resources::i18n::active(),
            forge_project: None,
            forge_key: 0,
            merge_requests: Vec::new(),
            visible_rows: Vec::new(),
            direct_target: None,
            loaded_at: 0,
            mr_state: MrListState::Loading,
            _branches_task: Task::ready(()),
            _worktrees_task: Task::ready(()),
            _mrs_task: Task::ready(()),
            _subscriptions: subscriptions,
        };
        this.load_branches(window, cx);
        this.load_worktrees(window, cx);
        this.load_merge_requests(true, cx);
        this
    }

    pub fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_branches(window, cx);
        self.load_worktrees(window, cx);
        self.load_merge_requests(true, cx);
    }

    fn load_branches(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let repo = self.repo.clone();
        self.loading_branches = true;
        self.set_pickers_loading(true, cx);
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let branches = repo.branches()?;
                    let current = repo.current_branch()?;
                    let default = repo.default_target(&branches);
                    anyhow::Ok((branches, current, default))
                })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.loading_branches = false;
                match result {
                    Ok((branches, current, default)) => {
                        this.install_branches(branches, current, default, window, cx)
                    }
                    Err(err) => {
                        log::warn!("branches: {err}");
                        this.set_pickers_loading(false, cx);
                    }
                }
                cx.notify();
            });
        });
        self._branches_task = task;
    }

    fn load_worktrees(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let repo = self.repo.clone();
        let task = cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { list_worktrees(&repo) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(items) => this.install_worktrees(items, window, cx),
                Err(err) => log::warn!("worktrees: {err}"),
            });
        });
        self._worktrees_task = task;
    }

    fn refresh_locale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let placeholder = tr().search_requests.clone();
        self.search.update(cx, |input, cx| {
            input.set_placeholder(placeholder, window, cx)
        });
        for row in &mut self.merge_requests {
            row.refresh_subtitle(self.loaded_at, self.sort);
        }
        self.rebuild_visible_rows(cx);
        if self.worktrees.len() > 1 {
            let active = self.active_worktree_path();
            let checked = self.worktrees.iter().position(|item| item.path == active);
            let entries = worktree_entries(&self.worktrees);
            self.worktree_picker.update(cx, |picker, cx| {
                picker.set_entries(entries, checked, window, cx)
            });
            self.sync_worktree_trigger();
        }
        cx.notify();
    }

    fn install_worktrees(
        &mut self,
        items: Vec<WorktreeInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(selected) = &self.selected_worktree
            && !items.iter().any(|item| &item.path == selected)
        {
            self.selected_worktree = None;
        }
        let active = self.active_worktree_path();
        let checked = items.iter().position(|item| item.path == active);
        let entries = worktree_entries(&items);
        self.worktrees = items;
        self.sync_worktree_trigger();
        self.worktree_picker.update(cx, |picker, cx| {
            picker.set_entries(entries, checked, window, cx)
        });
        cx.notify();
    }

    fn active_worktree_path(&self) -> &Path {
        self.selected_worktree
            .as_deref()
            .unwrap_or_else(|| self.repo.root())
    }

    fn sync_worktree_trigger(&mut self) {
        let active = self.active_worktree_path();
        self.worktree_trigger = self
            .worktrees
            .iter()
            .find(|item| item.path == active)
            .or_else(|| self.worktrees.iter().find(|item| item.is_current))
            .or_else(|| self.worktrees.first())
            .map(|selected| {
                let badge = selected
                    .dirty
                    .filter(|&count| count > 0)
                    .map(|count| SharedString::from(count.to_string()));
                (selected.short_label(), badge)
            });
    }

    pub fn select_worktree(&mut self, path: Option<&Path>, cx: &mut Context<Self>) {
        self.selected_worktree = path.map(Path::to_path_buf);
        let active = self.active_worktree_path().to_path_buf();
        let checked = self.worktrees.iter().position(|item| item.path == active);
        self.sync_worktree_trigger();
        self.worktree_picker
            .update(cx, |picker, cx| picker.set_checked(checked, cx));
        cx.notify();
    }

    fn on_worktree_pick(
        &mut self,
        event: &PickerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PickerEvent::Open => self.load_worktrees(window, cx),
            PickerEvent::Confirm { entry, .. } => {
                let Some(chosen) = self.worktrees.get(*entry) else {
                    return;
                };
                let worktree = (!chosen.is_current).then(|| chosen.path.clone());
                self.selected_worktree = worktree.clone();
                self.sync_worktree_trigger();
                self.worktree_picker
                    .update(cx, |picker, cx| picker.set_checked(Some(*entry), cx));
                cx.emit(StartEvent::Open(ReviewSource::WorkingTree { worktree }));
            }
        }
    }

    fn open_selected_worktree(&mut self, cx: &mut Context<Self>) {
        let worktree = self
            .selected_worktree
            .as_ref()
            .filter(|path| path.as_path() != self.repo.root())
            .cloned();
        cx.emit(StartEvent::Open(ReviewSource::WorkingTree { worktree }));
    }

    fn install_branches(
        &mut self,
        branches: Vec<Branch>,
        current: Option<String>,
        default: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let known = |name: Option<&str>| {
            name.filter(|name| branches.iter().any(|b| b.name == *name))
                .map(|name| SharedString::from(name.to_string()))
        };
        let target = known(self.target.name.as_deref()).or_else(|| known(default.as_deref()));
        let source = known(self.source.name.as_deref())
            .or_else(|| known(current.as_deref()).filter(|s| Some(s) != target.as_ref()));
        let entries = branch_entries(&branches);
        self.branches = branches;
        self.target.name = target;
        self.source.name = source;
        for picker in [&self.target.picker, &self.source.picker] {
            let entries = entries.clone();
            picker.update(cx, |picker, cx| {
                picker.set_entries(entries, None, window, cx)
            });
        }
        self.sync_selection(cx);
    }

    fn set_pickers_loading(&mut self, loading: bool, cx: &mut Context<Self>) {
        for picker in [&self.target.picker, &self.source.picker] {
            picker.update(cx, |picker, cx| {
                let loading = loading && picker.is_empty(cx);
                picker.set_loading(loading, cx);
            });
        }
    }

    pub fn close_pickers(&mut self, cx: &mut Context<Self>) {
        for picker in [
            &self.target.picker,
            &self.source.picker,
            &self.worktree_picker,
        ] {
            picker.update(cx, |picker, cx| picker.close(cx));
        }
    }

    pub fn select_branches(&mut self, target: &str, source: &str, cx: &mut Context<Self>) {
        self.target.name = Some(SharedString::from(target.to_string()));
        self.source.name = Some(SharedString::from(source.to_string()));
        self.sync_selection(cx);
    }

    fn on_pick(&mut self, side: Side, event: &PickerEvent, cx: &mut Context<Self>) {
        let PickerEvent::Confirm { entry, .. } = event else {
            return;
        };
        let Some(branch) = self.branches.get(*entry) else {
            return;
        };
        let name = Some(SharedString::from(branch.name.clone()));
        match side {
            Side::Target => self.target.name = name,
            Side::Source => self.source.name = name,
        }
        self.sync_selection(cx);
    }

    fn sync_selection(&mut self, cx: &mut Context<Self>) {
        for field in [&mut self.target, &mut self.source] {
            let index = field
                .name
                .as_deref()
                .and_then(|name| self.branches.iter().position(|b| b.name == name));
            field.hint = index.map(|ix| branch_hint(&self.branches[ix]));
            field
                .picker
                .update(cx, |picker, cx| picker.set_checked(index, cx));
        }
        cx.notify();
    }

    fn apply_sort(&mut self, sort: RequestSort, cx: &mut Context<Self>) {
        self.sort = sort;
        match self.mr_state {
            MrListState::Loaded => {
                for row in &mut self.merge_requests {
                    row.refresh_subtitle(self.loaded_at, sort);
                }
                sort_mr_rows(&mut self.merge_requests, sort);
                self.rebuild_visible_rows(cx);
                cx.notify();
                if self.merge_requests.len() >= server_page_limit(self.forge_kind()) {
                    self.load_merge_requests(false, cx);
                }
            }
            MrListState::Loading => self.load_merge_requests(true, cx),
            _ => cx.notify(),
        }
    }

    fn load_merge_requests(&mut self, show_spinner: bool, cx: &mut Context<Self>) {
        self.forge_key = forge_key(cx);
        self.sort = settings(cx).request_sort;
        let sort = self.sort;
        let forges = settings(cx).forge_hosts();
        let connected: Vec<(ForgeKind, String)> = forges
            .iter()
            .filter(|(kind, _)| settings(cx).forge_configured(*kind))
            .cloned()
            .collect();
        let any_ready = !connected.is_empty();
        if show_spinner || !matches!(self.mr_state, MrListState::Loaded) {
            self.mr_state = MrListState::Loading;
        }
        cx.notify();
        let repo = self.repo.clone();
        let task = cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move {
                    crate::review::model::forge_remote(&repo, &connected, None)
                        .or_else(|| crate::review::model::forge_remote(&repo, &forges, None))
                })
                .await;
            let Some(found) = found else {
                let _ = this.update(cx, |this, cx| {
                    this.forge_project = None;
                    this.merge_requests.clear();
                    this.mr_state = if any_ready {
                        MrListState::NoRemote
                    } else {
                        MrListState::Unconfigured(ForgeKind::GitLab)
                    };
                    this.rebuild_visible_rows(cx);
                    cx.notify();
                });
                return;
            };
            let client = this
                .update(cx, |this, cx| {
                    this.forge_project = Some((found.kind, found.project.clone()));
                    let client = settings(cx).forge_client(found.kind);
                    if client.is_none() {
                        this.merge_requests.clear();
                        this.mr_state = MrListState::Unconfigured(found.kind);
                    }
                    this.rebuild_visible_rows(cx);
                    cx.notify();
                    client
                })
                .ok()
                .flatten();
            let Some(client) = client else {
                return;
            };
            let project = found.project;
            let query_project = project.clone();
            let result =
                net_runtime::spawn(async move { client.open_requests(&query_project, sort).await })
                    .await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(list) => {
                        let now = std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(0, |elapsed| elapsed.as_secs() as i64);
                        this.loaded_at = now;
                        let active_sort = this.sort;
                        this.merge_requests = list
                            .iter()
                            .map(|request| MrRow::new(request, &project, now, active_sort))
                            .collect();
                        sort_mr_rows(&mut this.merge_requests, active_sort);
                        let urls: Vec<SharedString> = this
                            .merge_requests
                            .iter()
                            .flat_map(|row| {
                                std::iter::once(&row.author)
                                    .chain(&row.people)
                                    .filter_map(|face| face.avatar.clone())
                            })
                            .collect();
                        avatars::request(urls, cx);
                        this.mr_state = MrListState::Loaded;
                        this.rebuild_visible_rows(cx);
                    }
                    Err(err) => {
                        this.merge_requests.clear();
                        this.mr_state = MrListState::Failed(err.to_string().into());
                        this.rebuild_visible_rows(cx);
                    }
                }
                cx.notify();
            });
        });
        self._mrs_task = task;
    }

    fn rebuild_visible_rows(&mut self, cx: &gpui::App) {
        let gitlab_base = settings(cx).forge_url(ForgeKind::GitLab);
        let github_base = settings(cx).forge_url(ForgeKind::GitHub);
        let parsed = parse_direct_target(
            &self.search_text,
            &gitlab_base,
            &github_base,
            self.forge_project.as_ref(),
        );
        self.visible_rows =
            filter_mr_rows(&self.merge_requests, &self.search_text, parsed.as_ref());
        let loaded = matches!(self.mr_state, MrListState::Loaded);
        self.direct_target = parsed.map(|mut target| {
            let in_list = loaded
                && self
                    .visible_rows
                    .iter()
                    .any(|&ix| self.merge_requests[ix].source == target.source);
            target.show_action = match target.kind {
                DirectKind::Url | DirectKind::ExplicitRef => !in_list,
                DirectKind::BareNumber => !loaded || self.visible_rows.is_empty(),
            };
            target
        });
    }

    fn forge_kind(&self) -> ForgeKind {
        self.forge_project
            .as_ref()
            .map_or(ForgeKind::GitLab, |(kind, _)| *kind)
    }

    fn compare(&mut self, cx: &mut Context<Self>) {
        if let (Some(target), Some(source)) = (&self.target.name, &self.source.name)
            && target != source
        {
            cx.emit(StartEvent::Open(ReviewSource::Branches {
                target: target.to_string(),
                source: source.to_string(),
            }));
        }
    }

    fn swap(&mut self, cx: &mut Context<Self>) {
        std::mem::swap(&mut self.target.name, &mut self.source.name);
        self.sync_selection(cx);
    }

    fn open_from_search(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if let Some(source) = resolve_enter_target(
            &self.search_text,
            matches!(self.mr_state, MrListState::Loaded),
            &self.merge_requests,
            &self.visible_rows,
            self.direct_target.as_ref(),
        ) {
            cx.emit(StartEvent::Open(source));
        }
    }

    fn render_sort_button(&self) -> gpui::AnyElement {
        let s = tr();
        let current = self.sort;
        let choices = [RequestSort::Created, RequestSort::Updated];
        Button::new("mr-sort")
            .ghost()
            .xsmall()
            .icon(Icon::new(Icons::ArrowDownUp))
            .label(sort_label(current))
            .tooltip(s.request_sort.clone())
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                choices.iter().fold(menu, |menu, &choice| {
                    menu.item(
                        PopupMenuItem::new(sort_label(choice))
                            .checked(choice == current)
                            .on_click(move |_, _, cx| {
                                if choice != current {
                                    update_settings(cx, |s| s.request_sort = choice);
                                }
                            }),
                    )
                })
            })
            .into_any_element()
    }

    fn render_direct_action(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let target = self
            .direct_target
            .as_ref()
            .filter(|target| target.show_action)?;
        let theme = cx.theme();
        let source = target.source.clone();
        let label = target.action_label.clone();
        Some(
            h_flex()
                .id("mr-direct-open")
                .gap_2()
                .px_2()
                .py_1p5()
                .items_center()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary.opacity(0.4))
                .cursor_pointer()
                .hover(|style| style.bg(theme.list_hover))
                .child(
                    Icon::new(Icons::GitPullRequest)
                        .small()
                        .text_color(theme.primary),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .font_semibold()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(label),
                )
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("↵"),
                )
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(StartEvent::Open(source.clone()))))
                .into_any_element(),
        )
    }

    fn render_mr_list(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let s = tr();
        let direct_action = self.render_direct_action(cx);
        let has_direct = direct_action.is_some();
        let show_controls = matches!(self.mr_state, MrListState::Loaded);
        let theme = cx.theme();
        let body = match &self.mr_state {
            MrListState::Unconfigured(kind) => v_flex()
                .gap_2()
                .items_start()
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(match kind {
                            ForgeKind::GitLab => s.gitlab_not_configured.clone(),
                            ForgeKind::GitHub => s.github_not_configured.clone(),
                        }),
                )
                .child(
                    Button::new("open-settings")
                        .outline()
                        .small()
                        .icon(IconName::Settings)
                        .label(s.settings.clone())
                        .tooltip_with_action(s.settings.clone(), &ShowSettings, Some("Workspace"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(StartEvent::OpenSettings))),
                )
                .into_any_element(),
            MrListState::NoRemote => div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(s.no_forge_remote.clone())
                .into_any_element(),
            MrListState::Loading => h_flex()
                .gap_2()
                .child(Spinner::new().small())
                .into_any_element(),
            MrListState::Failed(message) => h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .text_color(theme.danger)
                        .child(message.clone()),
                )
                .child(
                    Button::new("mr-retry")
                        .small()
                        .outline()
                        .icon(IconName::RefreshCw)
                        .label(s.retry.clone())
                        .on_click(cx.listener(|this, _, _, cx| this.load_merge_requests(true, cx))),
                )
                .into_any_element(),
            MrListState::Loaded => {
                let mut list = v_flex().gap_1();
                for &ix in &self.visible_rows {
                    let mr = &self.merge_requests[ix];
                    let source = mr.source.clone();
                    list = list.child(
                        h_flex()
                            .id(("mr-row", mr.iid))
                            .gap_2()
                            .px_2()
                            .py_1p5()
                            .rounded(theme.radius)
                            .cursor_pointer()
                            .hover(|style| style.bg(theme.list_hover))
                            .child(mr.author.render(px(24.), cx))
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        h_flex()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .font_semibold()
                                                    .overflow_hidden()
                                                    .text_ellipsis()
                                                    .whitespace_nowrap()
                                                    .child(mr.title.clone()),
                                            )
                                            .when(mr.draft, |el| {
                                                el.child(
                                                    Tag::secondary()
                                                        .small()
                                                        .child(tr().request_draft.clone()),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .whitespace_nowrap()
                                            .child(mr.subtitle.clone()),
                                    ),
                            )
                            .when(!mr.people.is_empty(), |el| {
                                let tooltip = mr.people_tooltip.clone().unwrap_or_default();
                                el.child(
                                    h_flex()
                                        .id(("mr-people", mr.iid))
                                        .flex_none()
                                        .children(mr.people.iter().enumerate().map(|(ix, face)| {
                                            div()
                                                .when(ix > 0, |el| el.ml(px(-6.)))
                                                .rounded_full()
                                                .border_2()
                                                .border_color(theme.background)
                                                .child(face.render(px(20.), cx))
                                        }))
                                        .tooltip(move |window, cx| {
                                            Tooltip::new(tooltip.clone()).build(window, cx)
                                        }),
                                )
                            })
                            .when_some(mr.comments.clone(), |el, comments| {
                                el.child(
                                    h_flex()
                                        .flex_none()
                                        .gap_0p5()
                                        .text_xs()
                                        .text_color(theme.muted_foreground)
                                        .child(Icon::new(Icons::MessageSquare).xsmall())
                                        .child(comments),
                                )
                            })
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(StartEvent::Open(source.clone()))
                            })),
                    );
                }
                if self.visible_rows.is_empty() && !has_direct {
                    let empty = if self.merge_requests.is_empty() {
                        match self.forge_kind() {
                            ForgeKind::GitLab => s.no_mrs.clone(),
                            ForgeKind::GitHub => s.no_prs.clone(),
                        }
                    } else {
                        s.no_matching_requests.clone()
                    };
                    list = list.child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(empty),
                    );
                }
                list.into_any_element()
            }
        };
        let muted = theme.muted_foreground;
        v_flex()
            .gap_2p5()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Input::new(&self.search)
                            .small()
                            .cleanable(true)
                            .prefix(Icon::new(IconName::Search).small().text_color(muted))
                            .flex_1(),
                    )
                    .when(show_controls, |el| {
                        el.child(
                            h_flex()
                                .gap_1()
                                .items_center()
                                .child(self.render_sort_button())
                                .child(
                                    Button::new("mr-refresh")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::RefreshCw)
                                        .tooltip(s.refresh.clone())
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.load_merge_requests(true, cx)
                                        })),
                                ),
                        )
                    }),
            )
            .children(direct_action)
            .child(body)
            .into_any_element()
    }

    fn render_worktree_picker(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        if self.worktrees.len() <= 1 {
            return None;
        }
        let theme = cx.theme();
        let (name, dirty_badge) = self.worktree_trigger.clone()?;
        let trigger = Button::new("worktree-select")
            .outline()
            .max_w(px(240.))
            .child(
                h_flex()
                    .min_w_0()
                    .gap_1p5()
                    .items_center()
                    .child(
                        Icon::new(Icons::GitBranch)
                            .small()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .child(name),
                    )
                    .when_some(dirty_badge, |el, count| {
                        el.child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(count),
                        )
                    })
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .small()
                            .text_color(theme.muted_foreground),
                    ),
            );
        Some(
            self.worktree_picker
                .read(cx)
                .popover("start-worktree-picker", trigger, cx)
                .into_any_element(),
        )
    }
}

impl Render for StartView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = tr();
        let mr_list = self.render_mr_list(cx);
        let worktree_picker = self.render_worktree_picker(cx);
        let theme = cx.theme();
        let can_compare = matches!(
            (&self.target.name, &self.source.name),
            (Some(t), Some(s)) if t != s
        );
        let card = |title: SharedString, icon: Icon| {
            v_flex()
                .w_full()
                .max_w(px(760.))
                .gap_3()
                .p_4()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.background)
                .child(
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(icon.text_color(theme.primary))
                        .child(div().font_semibold().child(title)),
                )
        };
        let branch_field = |label: SharedString, field: &BranchField, id: &'static str| {
            let (name, color) = match &field.name {
                Some(name) => (name.clone(), theme.foreground),
                None => (s.choose_branch.clone(), theme.muted_foreground),
            };
            let trigger = Button::new(id).outline().w_full().child(
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::new(Icons::GitBranch)
                            .small()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .text_color(color)
                            .child(name),
                    )
                    .child(
                        Icon::new(IconName::ChevronDown)
                            .small()
                            .text_color(theme.muted_foreground),
                    ),
            );
            let picker = field
                .picker
                .read(cx)
                .popover(ElementId::from((id, 1usize)), trigger, cx)
                .trigger_style(StyleRefinement::default().w_full());
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(label),
                )
                .child(picker)
                .child(
                    div()
                        .h(px(16.))
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .children(field.hint.clone()),
                )
        };
        let compare = card(s.compare_branches.clone(), Icon::new(Icons::GitCompare))
            .child(
                h_flex()
                    .gap_2()
                    .items_start()
                    .child(branch_field(
                        s.target_branch.clone(),
                        &self.target,
                        "target-branch",
                    ))
                    .child(
                        div().pt(px(20.)).child(
                            Button::new("swap-branches")
                                .ghost()
                                .small()
                                .icon(IconName::ArrowLeft)
                                .tooltip(s.swap.clone())
                                .on_click(cx.listener(|this, _, _, cx| this.swap(cx))),
                        ),
                    )
                    .child(branch_field(
                        s.source_branch.clone(),
                        &self.source,
                        "source-branch",
                    )),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .when(self.loading_branches, |el| el.child(Spinner::new().small()))
                    .child(
                        Button::new("compare")
                            .outline()
                            .icon(Icon::new(Icons::GitCompare))
                            .label(s.compare.clone())
                            .tooltip(s.compare_tooltip.clone())
                            .disabled(!can_compare)
                            .on_click(cx.listener(|this, _, _, cx| this.compare(cx))),
                    ),
            );
        let local = h_flex()
            .w_full()
            .max_w(px(760.))
            .gap_3()
            .px_4()
            .py_3()
            .items_center()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.background)
            .child(Icon::new(Icons::FilePen).text_color(theme.primary))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().font_semibold().child(s.uncommitted_changes.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(s.uncommitted_changes_desc.clone()),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_2()
                    .items_center()
                    .children(worktree_picker)
                    .child(
                        Button::new("review-uncommitted")
                            .outline()
                            .label(s.open.clone())
                            .on_click(
                                cx.listener(|this, _, _, cx| this.open_selected_worktree(cx)),
                            ),
                    ),
            );
        let requests_title = match self.forge_kind() {
            ForgeKind::GitLab => s.merge_requests.clone(),
            ForgeKind::GitHub => s.pull_requests.clone(),
        };
        let mrs = card(requests_title, Icon::new(Icons::GitPullRequest)).child(mr_list);
        div()
            .id("start-scroll")
            .size_full()
            .overflow_y_scroll()
            .bg(theme.muted.opacity(0.3))
            .child(
                v_flex()
                    .w_full()
                    .items_center()
                    .gap_4()
                    .p_6()
                    .child(compare)
                    .child(local)
                    .child(mrs),
            )
    }
}

fn sort_label(sort: RequestSort) -> SharedString {
    let s = tr();
    match sort {
        RequestSort::Created => s.sort_created.clone(),
        RequestSort::Updated => s.sort_updated.clone(),
    }
}

fn sort_mr_rows(rows: &mut [MrRow], sort: RequestSort) {
    rows.sort_by(|a, b| {
        b.sort_timestamp(sort)
            .cmp(&a.sort_timestamp(sort))
            .then_with(|| b.iid.cmp(&a.iid))
    });
}

fn parse_direct_target(
    text: &str,
    gitlab_base: &str,
    github_base: &str,
    forge_project: Option<&(ForgeKind, String)>,
) -> Option<DirectTarget> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(url) = forge::parse_request_url(trimmed, gitlab_base, github_base) {
        let same_project = forge_project
            .is_some_and(|(kind, project)| *kind == url.kind && project == &url.project);
        let reference = url.kind.reference(url.number);
        let label: SharedString = if same_project {
            reference.into()
        } else {
            format!("{} {reference}", url.project).into()
        };
        let action_label: SharedString = tr().open_request(&label).into();
        return Some(DirectTarget {
            kind: DirectKind::Url,
            source: ReviewSource::MergeRequest {
                forge: url.kind,
                project: url.project,
                number: url.number,
            },
            action_label,
            show_action: false,
        });
    }
    let number = forge::parse_reference(trimmed)?;
    let (forge, project) = forge_project?;
    let kind = if trimmed.starts_with('!') || trimmed.starts_with('#') {
        DirectKind::ExplicitRef
    } else {
        DirectKind::BareNumber
    };
    let label = forge.reference(number);
    let action_label: SharedString = tr().open_request(&label).into();
    Some(DirectTarget {
        kind,
        source: ReviewSource::MergeRequest {
            forge: *forge,
            project: project.clone(),
            number,
        },
        action_label,
        show_action: false,
    })
}

fn resolve_enter_target(
    search_text: &str,
    loaded: bool,
    rows: &[MrRow],
    visible_rows: &[usize],
    direct: Option<&DirectTarget>,
) -> Option<ReviewSource> {
    if let Some(target) = direct {
        match target.kind {
            DirectKind::Url | DirectKind::ExplicitRef => return Some(target.source.clone()),
            DirectKind::BareNumber => {
                if loaded && let Some(&ix) = visible_rows.first() {
                    return Some(rows[ix].source.clone());
                }
                return Some(target.source.clone());
            }
        }
    }
    if !search_text.is_empty()
        && loaded
        && let Some(&ix) = visible_rows.first()
    {
        return Some(rows[ix].source.clone());
    }
    None
}

fn filter_mr_rows(rows: &[MrRow], query: &str, direct: Option<&DirectTarget>) -> Vec<usize> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return (0..rows.len()).collect();
    }
    if let Some(target) = direct
        && target.kind == DirectKind::Url
    {
        return rows
            .iter()
            .position(|row| row.source == target.source)
            .into_iter()
            .collect();
    }
    let tokens: Vec<String> = trimmed.split_whitespace().map(str::to_lowercase).collect();
    let mut scored: Vec<(i32, usize)> = rows
        .iter()
        .enumerate()
        .filter_map(|(ix, row)| score_mr_row(row, &tokens).map(|score| (score, ix)))
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    scored.into_iter().map(|(_, ix)| ix).collect()
}

fn score_mr_row(row: &MrRow, tokens: &[String]) -> Option<i32> {
    let mut total = 0;
    for token in tokens {
        let best = score_token(row, token)?;
        total += best;
    }
    Some(total)
}

fn score_token(row: &MrRow, token: &str) -> Option<i32> {
    let mut best: Option<i32> = None;
    let mut consider = |candidate: Option<i32>| {
        if let Some(score) = candidate {
            best = Some(best.map_or(score, |prev| prev.max(score)));
        }
    };
    let digits = token
        .strip_prefix('!')
        .or_else(|| token.strip_prefix('#'))
        .unwrap_or(token);
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
        let iid_str = row.iid.to_string();
        if iid_str == digits || row.reference == token {
            consider(Some(5000));
        } else if iid_str.starts_with(digits) {
            consider(Some(2500));
        }
    }
    consider(match_field(token, &row.title_lower, 120));
    consider(match_field(token, &row.source_branch, 80));
    consider(match_field(token, &row.target_branch, 50));
    consider(match_field(token, &row.author_name, 70));
    consider(match_field(token, &row.author_username, 70));
    for person in &row.people_search {
        consider(match_field(token, person, 40));
    }
    best
}

fn match_field(token: &str, field: &str, weight: i32) -> Option<i32> {
    if let Some(pos) = field.find(token) {
        let boundary = pos == 0
            || field[..pos]
                .chars()
                .next_back()
                .is_some_and(|c| !c.is_alphanumeric());
        let bonus = if pos == 0 {
            300
        } else if boundary {
            200
        } else {
            100
        };
        return Some(weight * 10 + bonus + (token.len() as i32 * 8));
    }
    fuzzy_match(token, field).map(|matched| weight * 2 + matched.score.clamp(0, 400))
}

fn branch_hint(branch: &Branch) -> SharedString {
    let remote = tr().remote_prefix.clone();
    let kind = match branch.kind {
        BranchKind::Local => "",
        BranchKind::Remote => remote.as_ref(),
    };
    let subject: String = branch.subject.chars().take(60).collect();
    format!(
        "{kind}{} · {subject}",
        &branch.sha[..branch.sha.len().min(8)]
    )
    .into()
}

fn forge_key(cx: &gpui::App) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let current = settings(cx);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for kind in [ForgeKind::GitLab, ForgeKind::GitHub] {
        current.forge_url(kind).hash(&mut hasher);
        current.forge_token(kind).hash(&mut hasher);
    }
    hasher.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(
        iid: u64,
        title: &str,
        source: &str,
        author: &str,
        reviewer: Option<&str>,
        created_at: Option<i64>,
        updated_at: Option<i64>,
    ) -> MrRow {
        let mut people_search = Vec::new();
        if let Some(r) = reviewer {
            people_search.push(r.to_lowercase());
        }
        MrRow {
            iid,
            reference: format!("!{iid}"),
            title: title.to_string().into(),
            title_lower: title.to_lowercase(),
            source_branch: source.to_lowercase(),
            target_branch: "master".into(),
            author_name: author.to_lowercase(),
            author_username: author.to_lowercase(),
            people_search,
            base_subtitle: String::new(),
            subtitle: SharedString::default(),
            created_at,
            updated_at,
            draft: false,
            author: Face::of(&forge::User::default()),
            people: Vec::new(),
            people_tooltip: None,
            comments: None,
            source: ReviewSource::MergeRequest {
                forge: ForgeKind::GitLab,
                project: "team/app".into(),
                number: iid,
            },
        }
    }

    #[test]
    fn sorts_by_created_or_updated_descending() {
        let mut rows = vec![
            row(
                1,
                "Older created, newer updated",
                "a",
                "alice",
                None,
                Some(100),
                Some(500),
            ),
            row(
                2,
                "Newer created, older updated",
                "b",
                "bob",
                None,
                Some(300),
                Some(300),
            ),
        ];
        sort_mr_rows(&mut rows, RequestSort::Created);
        assert_eq!(rows.iter().map(|r| r.iid).collect::<Vec<_>>(), vec![2, 1]);
        sort_mr_rows(&mut rows, RequestSort::Updated);
        assert_eq!(rows.iter().map(|r| r.iid).collect::<Vec<_>>(), vec![1, 2]);
    }

    #[test]
    fn filter_supports_multi_token_fuzzy_and_direct_reference() {
        let rows = vec![
            row(
                28,
                "[ORD-10963] Компонент таблицы возвратов",
                "release/ORD-10963",
                "deploy",
                Some("leonid"),
                Some(200),
                Some(200),
            ),
            row(
                42,
                "Fix login timeout",
                "fix/auth-login",
                "alice",
                Some("bob"),
                Some(100),
                Some(300),
            ),
        ];
        assert_eq!(filter_mr_rows(&rows, "", None), vec![0, 1]);
        assert_eq!(filter_mr_rows(&rows, "deploy возврат", None), vec![0]);
        assert_eq!(filter_mr_rows(&rows, "ord10963", None), vec![0]);
        assert_eq!(filter_mr_rows(&rows, "leonid", None), vec![0]);
        assert_eq!(filter_mr_rows(&rows, "bob login", None), vec![1]);
        assert!(filter_mr_rows(&rows, "deploy login", None).is_empty());

        let direct = parse_direct_target(
            "https://gitlab.example/team/app/-/merge_requests/28",
            "https://gitlab.example",
            "https://github.com",
            Some(&(ForgeKind::GitLab, "team/app".into())),
        )
        .unwrap();
        assert!(direct.action_label.contains("!28"));
        assert_eq!(
            filter_mr_rows(
                &rows,
                "https://gitlab.example/team/app/-/merge_requests/28",
                Some(&direct)
            ),
            vec![0]
        );

        let other = parse_direct_target(
            "https://gitlab.example/other/repo/-/merge_requests/99",
            "https://gitlab.example",
            "https://github.com",
            Some(&(ForgeKind::GitLab, "team/app".into())),
        )
        .unwrap();
        assert!(other.action_label.contains("other/repo !99"));
        assert!(
            filter_mr_rows(
                &rows,
                "https://gitlab.example/other/repo/-/merge_requests/99",
                Some(&other)
            )
            .is_empty()
        );

        let by_ref = parse_direct_target(
            "!42",
            "https://gitlab.example",
            "https://github.com",
            Some(&(ForgeKind::GitLab, "team/app".into())),
        )
        .unwrap();
        assert_eq!(filter_mr_rows(&rows, "!42", Some(&by_ref)), vec![1]);

        let ticket = parse_direct_target(
            "10963",
            "https://gitlab.example",
            "https://github.com",
            Some(&(ForgeKind::GitLab, "team/app".into())),
        )
        .unwrap();
        let ticket_rows = filter_mr_rows(&rows, "10963", Some(&ticket));
        assert_eq!(ticket_rows, vec![0]);
        assert_eq!(
            resolve_enter_target("10963", true, &rows, &ticket_rows, Some(&ticket)),
            Some(rows[0].source.clone())
        );

        let explicit = parse_direct_target(
            "!10963",
            "https://gitlab.example",
            "https://github.com",
            Some(&(ForgeKind::GitLab, "team/app".into())),
        )
        .unwrap();
        assert_eq!(
            resolve_enter_target("!10963", true, &rows, &ticket_rows, Some(&explicit)),
            Some(explicit.source.clone())
        );

        let exact = match_field("ord10963", "ord10963 exact", 120).unwrap();
        let fuzzy = match_field("ord10963", "[ord-10963]", 120).unwrap();
        assert!(exact > fuzzy);
    }
}
