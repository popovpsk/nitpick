mod agent;
pub(crate) mod avatars;
mod blame;
mod branch_picker;
pub mod comment_editor;
mod comment_list;
mod comments;
mod commit_picker;
mod diff_panel;
mod feed;
mod file_actions;
mod file_search;
mod find_bar;
mod find_match;
mod image_preview;
mod local_notes;
mod md_view;
pub mod model;
mod note_actions;
mod outgoing;
mod overview;
mod pending;
mod push_watch;
mod remote_images;
mod scope;
mod tree_panel;
mod viewed;
mod worktree_picker;

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::anyhow;
use forge::ForgeKind;
use git_repo::{PullOutcome, Repo};
use gpui::{
    AnyWindowHandle, App, AppContext as _, AsyncApp, ClipboardItem, Context, ElementId, Entity,
    EventEmitter, FocusHandle, Focusable, Hsla, ListAlignment, ListState, Pixels, SharedString,
    Subscription, Task, UniformListScrollHandle, Window, actions, px,
};
use gpui_component::{
    ActiveTheme as _, Theme, WindowExt as _,
    input::{InputEvent, TextareaState},
    notification::Notification,
};
use review_core::{
    DiffLink, FileStatus, FileTree, HideRules, LineKind, MovedBlock, Progress, SectionRow, Side,
    TreeShape, diff_link,
};
use ui_components::diff::{
    DiffAnnotation, DiffAnnotations, DiffDecoration, DiffDecorations, DiffEvent, DiffGutterMarker,
    DiffGutterMarkers, DiffLinePosition, DiffLineRange, DiffMode, DiffOverviewLane,
    DiffOverviewMarker, DiffOverviewMarkers, DiffSide, DiffState,
};

use crate::localization::tr;
use crate::settings_store::{
    CommentSort, DiffLayout, DiffViewMode, SPLIT_RATIO_RANGE, SettingsStore, TREE_WIDTH_RANGE,
    TreeMode, settings, update_settings,
};
pub use avatars::init as init_avatars;
pub use blame::ToggleBlame;
pub use file_actions::{CopyPath, HostOs, OpenInEditor, editor_presets};
pub use md_view::ToggleRenderedMarkdown;
pub use model::{LoadedReview, MrContext, ReviewSource};
pub use pending::confirm_discard_comment;
pub use remote_images::init as init_remote_images;
use viewed::SharedViewed;

pub fn init_agent(cx: &mut App) {
    agent::init(cx);
}

actions!(
    review,
    [
        NextFile,
        PreviousFile,
        NextChange,
        PreviousChange,
        ToggleViewed,
        CollapseAll,
        ExpandAll,
        SelectNext,
        SelectPrevious,
        CollapseSelected,
        ExpandSelected,
        OpenSelected,
        FocusTree,
        FocusDiff,
        Refresh,
        ToggleTree,
        ToggleBlocks,
        ToggleAllFiles,
        FindFile,
        FindInFile,
        AddComment,
        ToggleAgent,
        AskAgent,
    ]
);

#[derive(Clone, Debug, PartialEq, gpui::Action)]
#[action(namespace = review, no_json)]
pub struct OpenDiffLink {
    pub url: String,
}

pub(super) const COMMENT_MARKER: &str = "comment-line";
const COMMENT_LANE: &str = "comment-lane";
pub(super) const MOVED_FROM_MARKER: &str = "moved-from";
pub(super) const MOVED_TO_MARKER: &str = "moved-to";
const HOVER_SWAP_WINDOW: Duration = Duration::from_millis(2);
const TREE_SLIDE: Duration = Duration::from_millis(200);
const TREE_WIDTH_SAVE_DELAY: Duration = Duration::from_millis(400);
const SPLIT_RATIO_SAVE_DELAY: Duration = Duration::from_millis(400);
const AUTO_MARK_DWELL: Duration = Duration::from_millis(500);
const CROSS_HINT_TIMEOUT: Duration = Duration::from_millis(3000);

static TREE_WIDTH_GENERATION: AtomicU64 = AtomicU64::new(0);
static SPLIT_RATIO_GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Clone)]
pub struct TreeRow {
    pub node: usize,
    pub depth: usize,
    pub is_dir: bool,
    pub expanded: bool,
    pub name: SharedString,
    pub path: SharedString,
    pub detail: Option<SharedString>,
    pub muted: bool,
    pub file: Option<usize>,
    pub status: FileStatus,
    pub progress: Progress,
    pub progress_label: Option<SharedString>,
    pub comments: usize,
    pub comments_label: Option<SharedString>,
    pub partial: bool,
    pub found: bool,
    pub section: usize,
    pub heading: Option<overview::BlockHeading>,
}

impl TreeRow {
    fn with_labels(mut self) -> Self {
        self.progress_label = self
            .progress
            .is_partial()
            .then(|| format!("{}/{}", self.progress.viewed, self.progress.total).into());
        self.comments_label = (self.comments > 0).then(|| self.comments.to_string().into());
        self
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CrossHint {
    PressForNextFile,
    PressForPreviousFile,
    NoNextFile,
    NoPreviousFile,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct TreeView {
    shape: TreeShape,
    show_hidden: bool,
    blocks: bool,
    links: bool,
}

#[derive(Clone)]
pub struct HiddenFile {
    pub ix: usize,
    pub path: SharedString,
    pub rule: SharedString,
    pub matched: Vec<std::ops::Range<usize>>,
}

pub enum LoadState {
    Loading,
    Failed(SharedString),
    Ready,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PullSide {
    Target,
    Source,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Busy {
    Pulling(PullSide),
    Refreshing,
}

#[derive(Clone)]
pub enum ComposerTarget {
    Line(DiffLinePosition),
    Reply(String),
    General,
}

pub struct Composer {
    pub target: ComposerTarget,
    pub input: Entity<TextareaState>,
    pub editor: Entity<comment_editor::CommentEditor>,
    pub resolve: bool,
    pub send_hint: SharedString,
    pub review_hint: SharedString,
    note: Option<local_notes::OpenNote>,
    _submit: Subscription,
}

#[derive(Clone)]
pub struct NoteView {
    pub id: u64,
    pub author: SharedString,
    pub username: SharedString,
    pub created_at: SharedString,
    pub avatar: Option<SharedString>,
    pub initials: SharedString,
    pub tint: usize,
    pub long: bool,
    pub own: bool,
    pub meta: SharedString,
    pub body: SharedString,
}

#[derive(Clone)]
pub struct DiscussionView {
    pub id: String,
    pub notes: Vec<NoteView>,
    pub can_reply: bool,
    pub resolve_id: Option<String>,
    pub resolved: bool,
    pub position: Option<forge::Position>,
    pub location: Option<SharedString>,
    pub preview: SharedString,
    pub replies: Option<SharedString>,
    pub created: i64,
    pub active: i64,
}

fn nearest_unviewed(after: &[usize], before: &[usize], viewed: &[bool]) -> Option<usize> {
    after
        .iter()
        .chain(before.iter().rev())
        .copied()
        .find(|&f| !viewed[f])
}

fn note_time<Tz: chrono::TimeZone>(created_at: &str, zone: &Tz) -> String
where
    Tz::Offset: std::fmt::Display,
{
    match chrono::DateTime::parse_from_rfc3339(created_at.trim()) {
        Ok(at) => at.with_timezone(zone).format("%Y-%m-%d %H:%M").to_string(),
        Err(_) => created_at.get(..16).unwrap_or(created_at).replace('T', " "),
    }
}

const LONG_NOTE_LINES: usize = 10;
const WRAP_CHARS: usize = 90;

fn is_long(body: &str) -> bool {
    body.lines()
        .map(|line| line.chars().count().div_ceil(WRAP_CHARS).max(1))
        .sum::<usize>()
        > LONG_NOTE_LINES
}

impl DiscussionView {
    fn from_forge(discussion: &forge::Discussion, me: Option<&str>, open: bool) -> Option<Self> {
        let times: Vec<i64> = discussion
            .notes
            .iter()
            .filter(|n| !n.system)
            .filter_map(|n| review_core::parse_timestamp(&n.created_at))
            .collect();
        let notes: Vec<NoteView> = discussion
            .notes
            .iter()
            .filter(|n| !n.system)
            .map(|note| {
                let time = note_time(&note.created_at, &chrono::Local);
                NoteView {
                    id: note.id,
                    author: note.author.name.clone().into(),
                    username: note.author.username.clone().into(),
                    created_at: note.created_at.clone().into(),
                    avatar: note.author.avatar_url.clone().map(SharedString::from),
                    initials: review_core::blame::initials(&note.author.name).into(),
                    tint: review_core::blame::tint_index(&note.author.username, blame::TINT_COUNT),
                    long: is_long(&note.body),
                    own: open && me.is_some_and(|me| me == note.author.username),
                    meta: format!("@{} · {time}", note.author.username).into(),
                    body: note.body.clone().into(),
                }
            })
            .collect();
        if notes.is_empty() {
            return None;
        }
        let position = discussion.position.clone();
        let location = position
            .as_ref()
            .and_then(|p| p.new_path.clone().or_else(|| p.old_path.clone()))
            .map(SharedString::from);
        let preview = comment_list::preview(&notes[0].body);
        let replies = (notes.len() > 1).then(|| SharedString::from((notes.len() - 1).to_string()));
        Some(Self {
            id: discussion.id.clone(),
            notes,
            can_reply: open && discussion.can_reply,
            resolve_id: discussion.resolve_id.clone().filter(|_| open),
            resolved: discussion.resolved,
            position,
            location,
            preview,
            replies,
            created: times.iter().copied().min().unwrap_or_default(),
            active: times.iter().copied().max().unwrap_or_default(),
        })
    }
}

#[derive(Clone)]
pub(super) struct AskCapture {
    gutter: Option<DiffLineRange>,
    source: Option<DiffLineRange>,
    text: String,
}

#[derive(Default)]
struct GutterMarkersCache {
    markers: DiffGutterMarkers,
    blame: Option<Rc<blame::BlameMarks>>,
    split_mode: bool,
    moved: Rc<Vec<DiffGutterMarker>>,
    comment_marker: Option<DiffLinePosition>,
    comment_lane: Option<SharedString>,
}

struct OverviewMarkersCache {
    markers: DiffOverviewMarkers,
    dirty: bool,
    all_files: bool,
    feed_loading: bool,
    current_file: Option<usize>,
}

impl Default for OverviewMarkersCache {
    fn default() -> Self {
        Self {
            markers: DiffOverviewMarkers::default(),
            dirty: true,
            all_files: false,
            feed_loading: false,
            current_file: None,
        }
    }
}

#[derive(Clone, Copy)]
struct OverviewColors {
    divider: Hsla,
    viewed_file: Hsla,
    partial_file: Hsla,
    unviewed_file: Hsla,
    failed_outbox: Hsla,
    open_composer: Hsla,
    pending_draft: Hsla,
    unresolved_discussion: Hsla,
    resolved_discussion: Hsla,
}

impl OverviewColors {
    fn from_theme(theme: &Theme) -> Self {
        Self {
            divider: theme.border.opacity(0.75),
            viewed_file: theme.success.opacity(0.32),
            partial_file: theme.blue.opacity(0.50),
            unviewed_file: theme.muted_foreground.opacity(0.18),
            failed_outbox: theme.danger,
            open_composer: theme.primary,
            pending_draft: theme.cyan.opacity(0.90),
            unresolved_discussion: theme.blue.opacity(0.85),
            resolved_discussion: theme.muted_foreground.opacity(0.35),
        }
    }
}

struct OverviewFile<'a> {
    path: &'a SharedString,
    viewed: Option<scope::ViewedState>,
}

struct OverviewContext<'a> {
    discussions: &'a [DiscussionView],
    by_file: &'a HashMap<SharedString, Vec<usize>>,
    drafts: &'a pending::Drafts,
    composer: Option<&'a ComposerTarget>,
    find_markers: &'a [DiffOverviewMarker],
    single_commit: bool,
    colors: &'a OverviewColors,
}

fn discussion_line_position(
    path: &SharedString,
    discussion: &DiscussionView,
) -> Option<DiffLinePosition> {
    let pos = discussion.position.as_ref()?;
    match (pos.new_line, pos.old_line) {
        (Some(line), _) => Some(DiffLinePosition::new(
            path.clone(),
            DiffSide::Modified,
            line as usize,
        )),
        (None, Some(line)) => Some(DiffLinePosition::new(
            path.clone(),
            DiffSide::Original,
            line as usize,
        )),
        (None, None) => None,
    }
}

fn resolve_overview_target(
    target: &ComposerTarget,
    visible_paths: &HashSet<&SharedString>,
    discussion_positions: &HashMap<&str, DiffLinePosition>,
) -> Option<DiffLinePosition> {
    match target {
        ComposerTarget::Line(position) => visible_paths
            .contains(position.path())
            .then(|| position.clone()),
        ComposerTarget::Reply(discussion_id) => {
            discussion_positions.get(discussion_id.as_str()).cloned()
        }
        ComposerTarget::General => None,
    }
}

#[cfg(test)]
fn build_overview_markers<'a>(
    ctx: &OverviewContext<'a>,
    files: impl IntoIterator<Item = OverviewFile<'a>>,
    outbox: impl IntoIterator<Item = (&'a ComposerTarget, bool)>,
) -> DiffOverviewMarkers {
    build_overview_markers_scoped(ctx, files, outbox, |_| true)
}

fn build_overview_markers_scoped<'a>(
    ctx: &OverviewContext<'a>,
    files: impl IntoIterator<Item = OverviewFile<'a>>,
    outbox: impl IntoIterator<Item = (&'a ComposerTarget, bool)>,
    in_scope: impl Fn(&DiffLinePosition) -> bool,
) -> DiffOverviewMarkers {
    let mut markers = Vec::new();
    let mut visible_paths: HashSet<&SharedString> = HashSet::new();
    let mut discussion_positions: HashMap<&str, DiffLinePosition> = HashMap::new();

    for (ix, file) in files.into_iter().enumerate() {
        visible_paths.insert(file.path);
        if let Some(state) = file.viewed {
            if ix > 0 {
                markers.push(DiffOverviewMarker::file_header(
                    file.path.clone(),
                    ctx.colors.divider,
                ));
            }
            let bg_color = match state {
                scope::ViewedState::Viewed => ctx.colors.viewed_file,
                scope::ViewedState::Partial => ctx.colors.partial_file,
                scope::ViewedState::Unviewed => ctx.colors.unviewed_file,
            };
            markers.push(DiffOverviewMarker::file(file.path.clone(), bg_color));
        }

        if let Some(list) = ctx.by_file.get(file.path) {
            for &disc_ix in list {
                let Some(discussion) = ctx.discussions.get(disc_ix) else {
                    continue;
                };
                let Some(position) = discussion_line_position(file.path, discussion) else {
                    continue;
                };
                if !in_scope(&position) {
                    continue;
                }
                discussion_positions.insert(discussion.id.as_str(), position.clone());
                let (color, priority, min_height) = if discussion.resolved {
                    (ctx.colors.resolved_discussion, 20, 2.0)
                } else {
                    (ctx.colors.unresolved_discussion, 50, 3.0)
                };
                markers.push(
                    DiffOverviewMarker::line(position.clone(), color)
                        .with_lane(DiffOverviewLane::Foreground)
                        .with_priority(priority)
                        .with_min_height(min_height),
                );
                if !ctx.drafts.replies_to(&discussion.id).is_empty() {
                    markers.push(
                        DiffOverviewMarker::line(position, ctx.colors.pending_draft)
                            .with_lane(DiffOverviewLane::Foreground)
                            .with_priority(70)
                            .with_min_height(3.0),
                    );
                }
            }
        }

        if let Some(list) = ctx.drafts.by_file.get(file.path) {
            for &draft_ix in list {
                if let Some(position) = ctx
                    .drafts
                    .list
                    .get(draft_ix)
                    .and_then(|draft| draft.placed.clone())
                    .filter(&in_scope)
                {
                    markers.push(
                        DiffOverviewMarker::line(position, ctx.colors.pending_draft)
                            .with_lane(DiffOverviewLane::Foreground)
                            .with_priority(70)
                            .with_min_height(3.0),
                    );
                }
            }
        }
    }

    if !ctx.single_commit {
        for (target, failed) in outbox {
            if let Some(position) =
                resolve_overview_target(target, &visible_paths, &discussion_positions)
                    .filter(&in_scope)
            {
                let (color, priority) = if failed {
                    (ctx.colors.failed_outbox, 90)
                } else {
                    (ctx.colors.pending_draft, 70)
                };
                markers.push(
                    DiffOverviewMarker::line(position, color)
                        .with_lane(DiffOverviewLane::Foreground)
                        .with_priority(priority)
                        .with_min_height(3.0),
                );
            }
        }
        if let Some(target) = ctx.composer
            && let Some(position) =
                resolve_overview_target(target, &visible_paths, &discussion_positions)
                    .filter(&in_scope)
        {
            markers.push(
                DiffOverviewMarker::line(position, ctx.colors.open_composer)
                    .with_lane(DiffOverviewLane::Foreground)
                    .with_priority(80)
                    .with_min_height(3.0),
            );
        }
    }

    markers.extend(ctx.find_markers.iter().cloned());
    DiffOverviewMarkers::new(markers)
}

pub enum ReviewEvent {
    Changed,
    Open(ReviewSource),
    OpenAssistantSettings,
    EditHiddenFiles,
}

impl EventEmitter<ReviewEvent> for ReviewView {}

pub struct ReviewView {
    repo: Repo,
    source: ReviewSource,
    load_state: LoadState,
    review: Option<Rc<LoadedReview>>,
    mr: Option<MrContext>,
    discussions: Rc<Vec<DiscussionView>>,
    by_file: HashMap<SharedString, Vec<usize>>,
    general: Vec<usize>,
    general_only: Rc<Vec<usize>>,
    code_threads: Rc<Vec<comment_list::CodeThread>>,
    comments_tab: comment_list::CommentsTab,
    comments_tab_chosen: bool,
    comment_sort: CommentSort,
    comment_tab_labels: (SharedString, SharedString),
    description: Option<SharedString>,
    code_section_labels: (SharedString, SharedString),
    expanded_notes: HashSet<u64>,
    thread_collapse: HashMap<String, bool>,
    me: Option<String>,
    editing: Option<note_actions::NoteEdit>,
    note_busy: bool,
    approval: Option<note_actions::ApprovalView>,
    approval_busy: bool,
    _approval: Task<()>,
    drafts: pending::Drafts,
    local_notes: local_notes::LocalNotes,
    resolving: HashSet<String>,
    push_watch: push_watch::PushWatch,
    _push_watch: Task<()>,
    _push_check: Task<()>,
    _pending: Task<()>,
    discussions_loading: bool,
    viewed: Vec<bool>,
    tree: Arc<FileTree>,
    hidden: Rc<Vec<HiddenFile>>,
    hidden_mask: Vec<bool>,
    nav_order: Vec<usize>,
    nav_generation: u64,
    tree_view: TreeView,
    hide_patterns: (Vec<String>, Vec<String>),
    viewed_store: Entity<SharedViewed>,
    loaded_whitespace: bool,
    window_handle: AnyWindowHandle,
    collapsed: HashSet<String>,
    rows: Rc<Vec<TreeRow>>,
    selected_row: Option<usize>,
    current_file: Option<usize>,
    annotations: DiffAnnotations,
    diff_decorations: DiffDecorations,
    gutter_cache: GutterMarkersCache,
    overview_cache: OverviewMarkersCache,
    moved_enabled: bool,
    moved_blocks: Option<Rc<Vec<MovedBlock>>>,
    moved_generation: u64,
    moved_markers: Rc<Vec<DiffGutterMarker>>,
    moved_decorations: Rc<Vec<DiffDecoration>>,
    hovered_moved: Option<usize>,
    moved_task: Option<Task<()>>,
    diff: Entity<DiffState>,
    tree_focus: FocusHandle,
    tree_scroll: UniformListScrollHandle,
    tree_list: ListState,
    composer: Option<Composer>,
    outbox: outgoing::Outbox,
    images: remote_images::ImageBase,
    kept_unviewed: HashSet<(SharedString, String)>,
    hovered_line: Option<DiffLinePosition>,
    line_entered_at: Option<Instant>,
    gutter_gesture: bool,
    comment_marker: Option<DiffGutterMarker>,
    change_cursor: Option<usize>,
    change_scrolled: bool,
    cross_hint: Option<CrossHint>,
    _cross_hint_clear: Task<()>,
    shown_at: Option<Instant>,
    installed_whitespace: bool,
    tree_visible: bool,
    tree_closing: bool,
    tree_toggles: usize,
    tree_width: f32,
    split_ratio: f32,
    split_width: f32,
    split_drag: Option<(Pixels, f32)>,
    file_label: Option<diff_panel::FileLabel>,
    header_text: Option<diff_panel::HeaderText>,
    file_search: Option<file_search::FileSearch>,
    find: Option<find_bar::FindBar>,
    find_case: bool,
    find_files: Rc<Vec<usize>>,
    install_generation: u64,
    runs_viewed: Vec<Vec<bool>>,
    unviewed_only: bool,
    whole_file: bool,
    shown_runs: Option<Vec<usize>>,
    pending_link: Option<DiffLink>,
    search_opens: usize,
    busy: Option<Busy>,
    _tree_close: Task<()>,
    branch_pickers: branch_picker::BranchPickers,
    commit: Option<String>,
    commit_picker: commit_picker::CommitPicker,
    worktree_picker: worktree_picker::WorktreePicker,
    blame: blame::BlameState,
    image_preview: image_preview::ImagePreview,
    markdown: md_view::MarkdownView,
    feed: feed::FeedState,
    feed_mode_active: bool,
    feed_collapse_viewed: bool,
    agent: Entity<agent::AgentPanel>,
    overview: overview::ReviewOverview,
    web: file_actions::WebLink,
    _load: Task<()>,
    _discussions: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl ReviewView {
    pub fn new(
        repo: Repo,
        source: ReviewSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mode = match settings(cx).diff_layout {
            DiffLayout::Split => DiffMode::Split,
            DiffLayout::Unified => DiffMode::Unified,
        };
        let context = context_lines(cx);
        let expansion = settings(cx).fold_expand_lines as usize;
        let diff = cx.new(|cx| {
            DiffState::new([], cx)
                .with_mode(mode)
                .with_context_lines(context)
                .with_expansion_lines(expansion)
        });
        let subscription = cx.subscribe_in(
            &diff,
            window,
            |this, _, event: &DiffEvent, window, cx| match event {
                DiffEvent::FileCollapsed(path) => {
                    this.feed_handle_collapse_event(path, true, cx);
                }
                DiffEvent::FileExpanded(path) => {
                    this.feed_handle_collapse_event(path, false, cx);
                }
                DiffEvent::SelectionStarted(_) => {
                    this.gutter_gesture = true;
                }
                DiffEvent::SelectionEnded(range) if std::mem::take(&mut this.gutter_gesture) => {
                    this.open_line_composer(range, window, cx);
                }
                DiffEvent::FoldsChanged => {
                    cx.notify();
                }
                _ => {}
            },
        );
        let viewed_store = viewed::shared_for(repo.root(), cx);
        let viewed_sync = cx.observe(&viewed_store, |this, _, cx| this.sync_viewed(cx));
        let settings_sync = cx.observe_global::<SettingsStore>(|this, cx| this.apply_settings(cx));
        let theme_sync = cx.observe_global::<Theme>(|this, cx| {
            this.restyle_markdown(cx);
            this.rebuild_moved_decorations(cx);
            this.refresh_find_view(cx);
            this.invalidate_overview_markers();
        });
        let activation = cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.check_for_push(cx);
            }
            if window.is_window_active()
                && this.source.is_working_tree()
                && this.busy.is_none()
                && this.review.is_some()
            {
                this.reload(cx);
                this.load_worktree_choices(window, cx);
            }
        });
        let agent = cx.new(|cx| agent::AgentPanel::new(window, cx));
        let agent_events = cx.subscribe_in(
            &agent,
            window,
            |this, _, event: &agent::AgentEvent, window, cx| match event {
                agent::AgentEvent::OpenSettings => cx.emit(ReviewEvent::OpenAssistantSettings),
                agent::AgentEvent::OverviewWritten { head, text, blocks } => {
                    this.overview_written(head.clone(), text.clone(), *blocks, cx)
                }
                agent::AgentEvent::OpenBlock(block) => this.open_block(*block, window, cx),
            },
        );
        let agent_sync = cx.observe(&agent, |_, _, cx| cx.notify());
        let branch_pickers = branch_picker::BranchPickers::new(window, cx);
        let commit_picker = commit_picker::CommitPicker::new(window, cx);
        let worktree_picker = worktree_picker::WorktreePicker::new(window, cx);
        let mut this = Self {
            repo,
            source,
            load_state: LoadState::Loading,
            review: None,
            mr: None,
            discussions: Rc::default(),
            by_file: HashMap::new(),
            general: Vec::new(),
            general_only: Rc::default(),
            code_threads: Rc::default(),
            comments_tab: comment_list::CommentsTab::default(),
            comments_tab_chosen: false,
            comment_sort: settings(cx).comment_sort,
            comment_tab_labels: (SharedString::default(), SharedString::default()),
            description: None,
            code_section_labels: (SharedString::default(), SharedString::default()),
            expanded_notes: HashSet::new(),
            thread_collapse: HashMap::new(),
            me: None,
            editing: None,
            note_busy: false,
            approval: None,
            approval_busy: false,
            _approval: Task::ready(()),
            drafts: pending::Drafts::default(),
            local_notes: local_notes::LocalNotes::default(),
            resolving: HashSet::new(),
            push_watch: push_watch::PushWatch::default(),
            _push_watch: Task::ready(()),
            _push_check: Task::ready(()),
            _pending: Task::ready(()),
            discussions_loading: false,
            viewed: Vec::new(),
            tree: Arc::default(),
            hidden: Rc::default(),
            hidden_mask: Vec::new(),
            nav_order: Vec::new(),
            nav_generation: 0,
            tree_view: TreeView::default(),
            hide_patterns: (Vec::new(), Vec::new()),
            viewed_store,
            loaded_whitespace: settings(cx).ignore_whitespace,
            window_handle: window.window_handle(),
            collapsed: HashSet::new(),
            rows: Rc::default(),
            selected_row: None,
            current_file: None,
            annotations: DiffAnnotations::default(),
            diff_decorations: DiffDecorations::default(),
            gutter_cache: GutterMarkersCache::default(),
            overview_cache: OverviewMarkersCache::default(),
            moved_enabled: settings(cx).show_moved_code,
            moved_blocks: None,
            moved_generation: 0,
            moved_markers: Rc::default(),
            moved_decorations: Rc::default(),
            hovered_moved: None,
            moved_task: None,
            diff,
            tree_focus: cx.focus_handle(),
            tree_scroll: UniformListScrollHandle::new(),
            tree_list: ListState::new(0, ListAlignment::Top, px(200.)).measure_all(),
            composer: None,
            outbox: outgoing::Outbox::default(),
            images: remote_images::ImageBase::default(),
            kept_unviewed: HashSet::new(),
            hovered_line: None,
            line_entered_at: None,
            gutter_gesture: false,
            comment_marker: None,
            change_cursor: None,
            change_scrolled: false,
            cross_hint: None,
            _cross_hint_clear: Task::ready(()),
            shown_at: None,
            installed_whitespace: settings(cx).ignore_whitespace,
            tree_visible: true,
            tree_closing: false,
            tree_toggles: 0,
            tree_width: settings(cx)
                .tree_width
                .clamp(TREE_WIDTH_RANGE.0, TREE_WIDTH_RANGE.1),
            split_ratio: settings(cx)
                .split_ratio
                .clamp(SPLIT_RATIO_RANGE.0, SPLIT_RATIO_RANGE.1),
            split_width: 0.,
            split_drag: None,
            file_label: None,
            header_text: None,
            file_search: None,
            find: None,
            find_case: false,
            find_files: Rc::default(),
            install_generation: 0,
            runs_viewed: Vec::new(),
            unviewed_only: false,
            whole_file: false,
            shown_runs: None,
            pending_link: None,
            search_opens: 0,
            busy: None,
            _tree_close: Task::ready(()),
            branch_pickers,
            commit: None,
            commit_picker,
            worktree_picker,
            blame: blame::BlameState::new(cx),
            image_preview: image_preview::ImagePreview::new(cx),
            markdown: md_view::MarkdownView::new(settings(cx).markdown_rendered),
            feed: feed::FeedState::default(),
            feed_mode_active: settings(cx).diff_view_mode == DiffViewMode::AllFiles,
            feed_collapse_viewed: settings(cx).collapse_viewed_files,
            agent,
            overview: overview::ReviewOverview::default(),
            web: file_actions::WebLink::default(),
            _load: Task::ready(()),
            _discussions: Task::ready(()),
            _subscriptions: vec![
                subscription,
                viewed_sync,
                settings_sync,
                theme_sync,
                activation,
                agent_events,
                agent_sync,
            ],
        };
        this.feed.sync_viewed_labels(
            &tr().viewed_short,
            crate::keymap::shown_key("review.toggle_viewed", cx),
        );
        this.load_overview(cx);
        this.load(cx);
        this.load_worktree_choices(window, cx);
        this.start_push_watch(window, cx);
        this
    }

    pub fn source(&self) -> &ReviewSource {
        &self.source
    }

    pub(super) fn working_tree_root(&self) -> &std::path::Path {
        self.source
            .worktree_path()
            .unwrap_or_else(|| self.repo.root())
    }

    pub(super) fn working_tree_repo(&self) -> Repo {
        match self.source.worktree_path() {
            Some(path) => self.repo.for_worktree(path.to_path_buf()),
            None => self.repo.clone(),
        }
    }

    pub(super) fn worktree_display_name(&self) -> Option<SharedString> {
        let branch = self
            .review
            .as_ref()
            .map(|review| review.target.as_str())
            .filter(|target| !target.is_empty() && *target != "HEAD");
        if let Some(branch) = branch {
            return Some(branch.to_string().into());
        }
        self.working_tree_root()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .map(SharedString::from)
    }

    pub fn title(&self) -> SharedString {
        match (&self.source, &self.mr) {
            (_, Some(mr)) => format!("{} {}", mr.request.reference(), mr.request.title).into(),
            (ReviewSource::WorkingTree { worktree: Some(_) }, None) => {
                if let Some(name) = self.worktree_display_name() {
                    format!("{} · {name}", tr().uncommitted_changes).into()
                } else {
                    self.source.label()
                }
            }
            (source, None) => source.label(),
        }
    }

    pub fn progress(&self) -> (usize, usize) {
        let order = &self.nav_order;
        (
            order
                .iter()
                .filter(|&&f| self.viewed.get(f).copied().unwrap_or(false))
                .count(),
            order.len(),
        )
    }

    fn changes_progress(&self) -> (usize, usize) {
        let mut viewed = 0;
        let mut total = 0;
        for &file in &self.nav_order {
            let marks = self.runs_viewed.get(file).map(Vec::as_slice).unwrap_or(&[]);
            if marks.is_empty() {
                total += 1;
                if self.viewed.get(file).copied().unwrap_or(false) {
                    viewed += 1;
                }
            } else {
                total += marks.len();
                viewed += marks.iter().filter(|&&mark| mark).count();
            }
        }
        (viewed, total)
    }

    fn progress_summary(&self, cx: &App) -> diff_panel::ProgressSummary {
        let files = self.progress();
        let changes = self.changes_progress();
        let blocks = self.blocks_progress(cx);
        let show_blocks = self.block_mode() && blocks.is_some();
        diff_panel::ProgressSummary {
            files,
            changes,
            blocks,
            show_blocks,
        }
    }

    pub fn repo_root(&self) -> &std::path::Path {
        self.repo.root()
    }

    pub fn tree_node(&self, section: usize, node: usize) -> Option<&review_core::Node> {
        self.section_tree(section).nodes().get(node)
    }

    pub fn hidden_files(&self) -> Rc<Vec<HiddenFile>> {
        self.hidden.clone()
    }

    fn apply_hide_rules(&mut self, cx: &mut Context<Self>) -> bool {
        let current = settings(cx);
        let patterns = (
            current.hidden_files.clone(),
            current.repo_hidden(self.repo.root()).to_vec(),
        );
        let Some(review) = self.review.clone() else {
            self.hide_patterns = patterns;
            return false;
        };
        let (rules, errors) = HideRules::new(&patterns.0, &patterns.1);
        for error in &errors {
            log::warn!(
                "hidden files pattern {:?}: {}",
                error.pattern,
                error.message
            );
        }
        self.hide_patterns = patterns;
        let hidden: Vec<HiddenFile> = if rules.is_empty() {
            Vec::new()
        } else {
            review
                .files
                .iter()
                .enumerate()
                .filter_map(|(ix, file)| {
                    let rule = rules.matching_rule(&file.path)?;
                    Some(HiddenFile {
                        ix,
                        path: file.path.clone(),
                        matched: review_core::hidden::matched_ranges(&rule, &file.path),
                        rule: rule.into(),
                    })
                })
                .collect()
        };
        let changed = hidden
            .iter()
            .map(|h| h.ix)
            .ne(self.hidden.iter().map(|h| h.ix));
        let mut mask = vec![false; review.files.len()];
        for file in &hidden {
            mask[file.ix] = true;
        }
        self.hidden_mask = mask;
        self.hidden = Rc::new(hidden);
        self.rebuild_tree(cx);
        changed
    }

    fn tree_view(cx: &App) -> TreeView {
        let current = settings(cx);
        TreeView {
            shape: TreeShape {
                flat: current.tree_mode == TreeMode::List,
                compact: current.compact_folders,
            },
            show_hidden: current.show_hidden_files,
            blocks: current.blocks_enabled(),
            links: current.blocks_enabled() && current.tree_links,
        }
    }

    fn rebuild_tree(&mut self, cx: &mut Context<Self>) {
        let Some(review) = self.review.clone() else {
            return;
        };
        let view = Self::tree_view(cx);
        self.tree_view = view;
        let mask = &self.hidden_mask;
        let no_hidden = !mask.iter().any(|h| *h);
        self.tree = if view.shape == TreeShape::default() && (no_hidden || view.show_hidden) {
            review.tree.clone()
        } else {
            Arc::new(FileTree::build_shaped(
                &model::tree_files(&review.files),
                |ix| view.show_hidden || !mask.get(ix).copied().unwrap_or(false),
                view.shape,
            ))
        };
        self.nav_generation += 1;
        self.nav_order = self
            .tree
            .file_order()
            .iter()
            .copied()
            .filter(|&f| self.is_tracked(f))
            .collect();
        self.rebuild_sections(cx);
        self.rank_file_search(cx);
    }

    pub fn is_tracked(&self, file: usize) -> bool {
        !self.hidden_mask.get(file).copied().unwrap_or(false)
    }

    pub fn nav_len(&self) -> usize {
        self.nav_order.len()
    }

    pub fn nav_position(&self, file: usize) -> Option<usize> {
        self.nav_order.iter().position(|&f| f == file)
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let repo = self.repo.clone();
        let source = self.source.clone();
        let commit = self.commit.clone();
        let client = match &source {
            ReviewSource::MergeRequest { forge, .. } => settings(cx).forge_client(*forge),
            _ => None,
        };
        let ignore_whitespace = settings(cx).ignore_whitespace;
        let detect_moved = settings(cx).show_moved_code;
        self.loaded_whitespace = ignore_whitespace;
        if self.review.is_none() {
            self.load_state = LoadState::Loading;
        }
        self._load = cx.spawn(async move |this, cx| {
            let result = load_review(
                repo,
                source,
                commit,
                client,
                ignore_whitespace,
                detect_moved,
                cx,
            )
            .await;
            let _ = this.update(cx, |this, cx| this.install(result, ignore_whitespace, cx));
        });
        self.load_notes(cx);
        cx.notify();
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.busy = Some(Busy::Refreshing);
        self.load(cx);
    }

    fn install(
        &mut self,
        result: anyhow::Result<(LoadedReview, Option<MrContext>)>,
        whitespace: bool,
        cx: &mut Context<Self>,
    ) {
        if self.busy == Some(Busy::Refreshing) {
            self.busy = None;
        }
        match result {
            Ok((review, mr)) => {
                let same_shape = |old: &LoadedReview| {
                    self.installed_whitespace == whitespace
                        && old.context_limited == review.context_limited
                };
                let switched = self
                    .review
                    .as_deref()
                    .is_some_and(|old| old.commit_sha() != review.commit_sha());
                let unchanged = self.mr.is_none()
                    && mr.is_none()
                    && !switched
                    && self.review.as_deref().is_some_and(|old| {
                        same_shape(old)
                            && old.base_sha == review.base_sha
                            && old.head_sha == review.head_sha
                            && old.merge_base_sha == review.merge_base_sha
                            && old.commits == review.commits
                            && old.files.len() == review.files.len()
                            && old.files.iter().zip(&review.files).all(|(a, b)| {
                                a.path == b.path
                                    && a.fingerprint == b.fingerprint
                                    && a.status == b.status
                            })
                    });
                if unchanged {
                    if self.moved_enabled && self.moved_blocks.is_none() {
                        if let Some(blocks) = review.moved {
                            self.moved_task = None;
                            self.moved_blocks = Some(Rc::new(blocks));
                            self.moved_generation += 1;
                            self.rebuild_moved(cx);
                        } else {
                            self.request_moved(cx);
                        }
                    }
                    self.retry_failed_blame(cx);
                    self.resume_pending_link(cx);
                    cx.notify();
                    return;
                }
                let previous = self.current_file.filter(|_| !switched).and_then(|ix| {
                    let old = self.review.as_deref()?;
                    let file = &old.files[ix];
                    same_shape(old).then(|| (file.path.clone(), file.fingerprint.clone()))
                });
                let kept_path = self
                    .current_file
                    .filter(|_| !switched)
                    .and_then(|ix| self.review.as_ref().map(|r| r.files[ix].path.clone()));
                let (viewed, runs_viewed) =
                    scope::viewed_state(&review, self.viewed_store.read(cx).store());
                self.viewed = viewed;
                self.runs_viewed = runs_viewed;
                self.commit = review.commit_sha().map(str::to_string);
                self.commit_picker.set_review(&review);
                let review = Rc::new(review);
                let old_review = self.review.replace(review.clone());
                self.invalidate_overview_markers();
                self.install_generation += 1;
                self.moved_task = None;
                self.hovered_moved = None;
                self.moved_blocks = review.moved.clone().map(Rc::new);
                self.moved_generation += 1;
                self.overview.layout = match (self.overview.layout.take(), old_review) {
                    (Some(layout), Some(old)) if review.commit.is_none() => Some(Rc::new(
                        overview::remap_layout(&layout, &old.files, &review.files),
                    )),
                    _ => None,
                };
                self.find_files = Rc::default();
                self.current_file = None;
                self.apply_hide_rules(cx);
                self.installed_whitespace = whitespace;
                self.description = mr
                    .as_ref()
                    .and_then(|mr| mr.request.description.clone())
                    .map(SharedString::from);
                self.images = mr
                    .as_ref()
                    .map(|ctx| {
                        remote_images::ImageBase::forge(
                            ctx.kind(),
                            ctx.client.base_url(),
                            &ctx.project,
                        )
                    })
                    .unwrap_or_default();
                self.mr = mr;
                self.leave_diff(cx);
                self.note_request_loaded();
                self.refresh_web(cx);
                self.load_state = LoadState::Ready;
                self.index_discussions();
                self.index_drafts();
                self.follow_open_note(cx);
                self.rebuild_rows();
                let same_file = previous.and_then(|(path, fingerprint)| {
                    let ix = review.file_index(&path)?;
                    (review.files[ix].fingerprint == fingerprint).then_some(ix)
                });
                if self.all_files_mode(cx) {
                    self.feed.reset();
                    let target = same_file
                        .map(|ix| (self.current_section(), ix))
                        .or_else(|| {
                            kept_path
                                .and_then(|path| review.file_index(&path))
                                .map(|ix| (None, ix))
                        })
                        .or_else(|| self.first_unviewed())
                        .or_else(|| self.nav_order.first().map(|&ix| (None, ix)));
                    if let Some((section, ix)) = target {
                        let resolved_section = self.section_for(ix, section);
                        if self.block_mode()
                            && let Some(section) = resolved_section
                        {
                            self.overview.current = Some(self.overview.sections[section].key);
                        }
                        if self.tree.file_node(ix).is_none()
                            && (!self.block_mode() || resolved_section.is_none())
                        {
                            self.feed.set_extra_file(Some(ix));
                        }
                        self.current_file = Some(ix);
                        self.install_feed(Some(feed::PendingScroll::File(ix)), true, cx);
                    } else {
                        self.diff.update(cx, |state, cx| state.set_files([], cx));
                        self.rebuild_moved(cx);
                    }
                } else if let Some(ix) = same_file {
                    self.current_file = Some(ix);
                    self.selected_row = match self.current_section() {
                        Some(section) => self
                            .rows
                            .iter()
                            .position(|r| r.file == Some(ix) && r.section == section)
                            .or_else(|| {
                                self.rows
                                    .iter()
                                    .position(|r| r.section == section && r.heading.is_some())
                            }),
                        None => self.rows.iter().position(|r| r.file == Some(ix)),
                    };
                    self.sync_scope(cx);
                    self.rebuild_annotations();
                    self.rebuild_moved(cx);
                } else {
                    let target = kept_path
                        .and_then(|path| review.file_index(&path))
                        .map(|ix| (None, ix))
                        .or_else(|| self.first_unviewed())
                        .or_else(|| self.nav_order.first().map(|&ix| (None, ix)));
                    match target {
                        Some((section, ix)) => self.open_entry(section, ix, cx),
                        None => {
                            self.diff.update(cx, |state, cx| state.set_files([], cx));
                            self.rebuild_moved(cx);
                        }
                    }
                }
                if self.moved_enabled && self.moved_blocks.is_none() {
                    self.request_moved(cx);
                }
                if self.mr.is_some() {
                    self.load_discussions(cx);
                }
                self.request_blame(cx);
                self.request_markdown(cx);
                self.sync_find(cx);
                self.sync_find_index(cx);
                self.request_layout(cx);
                if self.overview.loaded {
                    self.load_overview(cx);
                }
                self.sync_agent(cx);
                self.resume_pending_link(cx);
            }
            Err(err) => {
                log::warn!("review load failed: {err:#}");
                self.pending_link = None;
                self.overview.pending = None;
                let message: SharedString = format!("{err:#}").into();
                self.commit = self
                    .review
                    .as_deref()
                    .and_then(LoadedReview::commit_sha)
                    .map(str::to_string);
                if self.review.is_some() {
                    self.notify(Notification::error(message), cx);
                } else {
                    self.load_state = LoadState::Failed(message);
                }
            }
        }
        cx.emit(ReviewEvent::Changed);
        cx.notify();
    }

    fn notify(&self, notification: Notification, cx: &mut Context<Self>) {
        let handle = self.window_handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                window.push_notification(notification, cx)
            });
        });
    }

    fn sync_agent(&mut self, cx: &mut Context<Self>) {
        if let Some(context) = agent::from_view(self) {
            let context = Rc::new(context);
            let blocks = settings(cx).blocks_enabled();
            self.agent.update(cx, |panel, cx| {
                panel.set_review(context, cx);
                if blocks {
                    panel.ensure_lookup(cx);
                }
            });
        }
    }

    pub(super) fn set_blocks(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if !settings(cx).agent.enabled {
            return;
        }
        if enabled {
            self.agent.update(cx, |panel, cx| panel.ensure_lookup(cx));
        }
        if settings(cx).tree_blocks != enabled {
            update_settings(cx, |s| s.tree_blocks = enabled);
        }
    }

    pub(super) fn toggle_blocks(&mut self, cx: &mut Context<Self>) {
        let next = !settings(cx).tree_blocks;
        self.set_blocks(next, cx);
    }

    pub(super) fn request_overview(&mut self, cx: &mut Context<Self>) {
        if !settings(cx).agent.enabled {
            return;
        }
        self.agent
            .update(cx, |panel, cx| panel.request_overview(cx));
    }

    pub(super) fn rebuild_overview(&mut self, cx: &mut Context<Self>) {
        if !settings(cx).agent.enabled {
            return;
        }
        self.agent
            .update(cx, |panel, cx| panel.rebuild_overview(cx));
    }

    pub(super) fn stop_overview(&mut self, cx: &mut Context<Self>) {
        self.agent.update(cx, |panel, cx| panel.interrupt(cx));
    }

    fn sync_viewed(&mut self, cx: &mut Context<Self>) {
        let Some(review) = self.review.clone() else {
            return;
        };
        if review.files.len() != self.viewed.len() {
            return;
        }
        let prev_viewed = self.viewed.clone();
        let prev_runs = self.runs_viewed.clone();
        let changed = self.refresh_viewed(cx);
        let pending = self.overview.fold_viewed_pending && self.viewed_store.read(cx).is_loaded();
        let folded = if pending {
            self.overview.fold_viewed_pending = false;
            settings(cx).collapse_viewed_folders && self.fold_completed_overview()
        } else {
            false
        };
        if changed || folded {
            if changed && self.all_files_mode(cx) {
                let files: Vec<usize> = self
                    .feed
                    .entries()
                    .iter()
                    .map(|e| e.file)
                    .filter(|&f| {
                        prev_viewed.get(f) != self.viewed.get(f)
                            || prev_runs.get(f) != self.runs_viewed.get(f)
                    })
                    .collect();
                if !files.is_empty() {
                    self.feed_sync_viewed_collapse(&files, true, cx);
                }
            }
            self.rebuild_rows();
            self.sync_agent(cx);
            cx.emit(ReviewEvent::Changed);
            cx.notify();
        }
    }

    fn diff_mode(&self, cx: &App) -> DiffMode {
        if self.all_files_mode(cx) {
            return match settings(cx).diff_layout {
                DiffLayout::Split => DiffMode::Split,
                DiffLayout::Unified => DiffMode::Unified,
            };
        }
        let whole_file = self
            .current_file
            .and_then(|f| self.review.as_ref()?.files.get(f))
            .is_some_and(|f| matches!(f.status, FileStatus::Added | FileStatus::Deleted));
        match settings(cx).diff_layout {
            DiffLayout::Split if !whole_file => DiffMode::Split,
            _ => DiffMode::Unified,
        }
    }

    fn sync_diff_mode(&mut self, cx: &mut Context<Self>) {
        let mode = self.diff_mode(cx);
        if self.diff.read(cx).mode() != mode {
            self.diff.update(cx, |state, cx| state.set_mode(mode, cx));
        }
    }

    fn apply_settings(&mut self, cx: &mut Context<Self>) {
        let whitespace = settings(cx).ignore_whitespace;
        let show_moved = settings(cx).show_moved_code;
        if show_moved != self.moved_enabled {
            self.moved_enabled = show_moved;
            self.hovered_moved = None;
            self.moved_generation += 1;
            if show_moved {
                if self.moved_blocks.is_none() && self.review.is_some() {
                    self.request_moved(cx);
                }
                self.rebuild_moved(cx);
            } else {
                self.moved_task = None;
                self.clear_moved();
            }
        }
        self.sync_markdown_setting(cx);
        self.sync_diff_view_mode(cx);
        self.feed.sync_viewed_labels(
            &tr().viewed_short,
            crate::keymap::shown_key("review.toggle_viewed", cx),
        );
        if settings(cx).comment_sort != self.comment_sort {
            self.comment_sort = settings(cx).comment_sort;
            self.index_discussions();
            cx.notify();
        }
        self.sync_diff_mode(cx);
        let expansion = settings(cx).fold_expand_lines as usize;
        if self.diff.read(cx).expansion_lines() != expansion {
            self.diff
                .update(cx, |state, cx| state.set_expansion_lines(expansion, cx));
        }
        let context = context_lines(cx);
        if self.diff.read(cx).context_lines() != context {
            self.diff
                .update(cx, |state, cx| state.set_context_lines(context, cx));
            self.relayout_blame(cx);
            if let Some(find) = self.find.as_mut() {
                find.forget_text();
            }
            self.sync_find(cx);
        }
        self.refresh_find_view(cx);
        self.sync_overview_format(cx);
        let patterns_changed = settings(cx).hidden_files != self.hide_patterns.0
            || settings(cx).repo_hidden(self.repo.root()) != self.hide_patterns.1.as_slice();
        let view = Self::tree_view(cx);
        if !patterns_changed && view != self.tree_view {
            let same_rows = view
                == TreeView {
                    links: view.links,
                    ..self.tree_view
                };
            self.rebuild_tree(cx);
            self.sync_scope(cx);
            self.rebuild_rows();
            if !same_rows && let Some(row) = self.selected_row {
                self.reveal_tree_row(row, gpui::ScrollStrategy::Center, cx);
            }
            cx.emit(ReviewEvent::Changed);
        }
        if patterns_changed && self.apply_hide_rules(cx) {
            self.request_layout(cx);
            self.rebuild_rows();
            self.sync_agent(cx);
            let current_hidden = self.current_file.is_some_and(|f| !self.is_tracked(f));
            if self.all_files_mode(cx) {
                self.feed.clear_extra_file();
                let target = if current_hidden || self.current_file.is_none() {
                    self.current_file
                        .and_then(|f| self.next_unviewed_after(f))
                        .or_else(|| {
                            self.current_file
                                .and_then(|f| self.visible_neighbour(f, true))
                        })
                        .or_else(|| self.first_unviewed().map(|(_, f)| f))
                        .or_else(|| self.nav_order.first().copied())
                } else {
                    self.current_file
                };
                self.current_file = target;
                self.install_feed(target.map(feed::PendingScroll::File), true, cx);
            } else if current_hidden || self.current_file.is_none() {
                let next = self
                    .current_file
                    .and_then(|f| self.next_unviewed_after(f))
                    .or_else(|| {
                        self.current_file
                            .and_then(|f| self.visible_neighbour(f, true))
                    })
                    .map(|ix| (None, ix))
                    .or_else(|| self.first_unviewed())
                    .or_else(|| self.nav_order.first().map(|&ix| (None, ix)));
                self.current_file = None;
                match next {
                    Some((section, ix)) => self.open_entry(section, ix, cx),
                    None => {
                        self.diff.update(cx, |state, cx| state.set_files([], cx));
                        self.rebuild_moved(cx);
                    }
                }
            }
            cx.emit(ReviewEvent::Changed);
        }
        if self.block_mode() {
            self.rebuild_rows();
        }
        if whitespace != self.loaded_whitespace && self.review.is_some() {
            self.reload(cx);
        }
        cx.notify();
    }

    fn first_unviewed(&self) -> Option<(Option<usize>, usize)> {
        self.review.as_ref()?;
        if self.block_mode() {
            return self
                .first_unviewed_entry()
                .map(|(section, file)| (Some(section), file));
        }
        self.nav_order
            .iter()
            .copied()
            .find(|&ix| !self.viewed[ix])
            .map(|ix| (None, ix))
    }

    fn open_entry(&mut self, section: Option<usize>, file: usize, cx: &mut Context<Self>) {
        match section {
            Some(section) => self.show_entry(section, file, cx),
            None => self.show_file(file, cx),
        }
    }

    fn rebuild_rows(&mut self) {
        let Some(review) = self.review.clone() else {
            self.rows = Rc::default();
            return;
        };
        let mask = &self.hidden_mask;
        let tracked = |f: usize| !mask.get(f).copied().unwrap_or(false);
        let rows: Vec<TreeRow> = if self.block_mode() {
            let trees: Vec<&FileTree> = self
                .overview
                .sections
                .iter()
                .map(|section| &*section.tree)
                .collect();
            let progress: Vec<Vec<Progress>> = trees
                .iter()
                .enumerate()
                .map(|(section, tree)| {
                    tree.progress_tracked(&self.section_viewed(section), tracked)
                })
                .collect();
            let sections = &self.overview.sections;
            review_core::section_rows(
                &trees,
                |section| self.overview.collapsed.contains(&sections[section].key),
                |section, path| self.section_folded(section, path),
            )
            .into_iter()
            .map(|row| match row {
                SectionRow::Header { section, expanded } => {
                    self.heading_row(&review, section, expanded, &progress[section])
                }
                SectionRow::Node { section, row } => {
                    self.tree_row(&review, trees[section], &progress[section], row, section, 1)
                }
            })
            .collect()
        } else {
            let progress = self.tree.progress_tracked(&self.viewed, tracked);
            self.tree
                .rows(&self.collapsed)
                .into_iter()
                .map(|row| self.tree_row(&review, &self.tree, &progress, row, 0, 0))
                .collect()
        };
        let selected = self
            .selected_row
            .and_then(|r| self.rows.get(r))
            .map(|r| (r.section, r.path.clone(), r.heading.is_some()));
        let section = self.current_section();
        self.selected_row = self
            .current_file
            .and_then(|current| {
                rows.iter()
                    .position(|r| r.file == Some(current) && section.is_none_or(|s| r.section == s))
            })
            .or_else(|| {
                let (section, path, heading) = selected?;
                rows.iter().position(|r| {
                    r.section == section && r.path == path && r.heading.is_some() == heading
                })
            })
            .or_else(|| match section {
                Some(section) => rows
                    .iter()
                    .position(|r| r.section == section && r.heading.is_some()),
                None => {
                    let current = self.current_file?;
                    rows.iter().position(|r| r.file == Some(current))
                }
            });
        let old = std::mem::replace(&mut self.rows, Rc::new(rows));
        self.sync_tree_list(&old);
    }

    fn sync_tree_list(&self, old: &[TreeRow]) {
        let new = self.rows.as_slice();
        if self.tree_list.item_count() != old.len() {
            self.tree_list.reset(new.len());
            return;
        }
        let same = |a: &TreeRow, b: &TreeRow| {
            a.section == b.section
                && a.heading.is_some() == b.heading.is_some()
                && a.node == b.node
                && a.path == b.path
        };
        let prefix = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
        let room = old.len().min(new.len()) - prefix;
        let suffix = old
            .iter()
            .rev()
            .zip(new.iter().rev())
            .take(room)
            .take_while(|(a, b)| same(a, b))
            .count();
        if prefix + suffix == old.len() && old.len() == new.len() {
            return;
        }
        let inserted = new.len() - prefix - suffix;
        self.tree_list.splice(prefix..old.len() - suffix, inserted);
        self.tree_list.remeasure_items(prefix..prefix + inserted);
    }

    pub(super) fn reveal_tree_row(
        &self,
        row: usize,
        strategy: gpui::ScrollStrategy,
        cx: &mut Context<Self>,
    ) {
        if !self.block_mode() {
            self.tree_scroll.scroll_to_item(row, strategy);
            return;
        }
        let apply = move |list: &gpui::ListState| match strategy {
            gpui::ScrollStrategy::Top => list.scroll_to(gpui::ListOffset {
                item_ix: row,
                offset_in_item: px(0.),
            }),
            _ => list.scroll_to_reveal_item(row),
        };
        apply(&self.tree_list);
        let list = self.tree_list.clone();
        let handle = self.window_handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, _| {
                window.on_next_frame(move |window, _| {
                    window.on_next_frame(move |window, _| {
                        if row < list.item_count() {
                            apply(&list);
                            window.refresh();
                        }
                    });
                });
            });
        });
    }

    fn file_comments(&self, review: &LoadedReview, files: &[usize]) -> usize {
        files
            .iter()
            .filter_map(|&f| self.by_file.get(&review.files[f].path))
            .map(Vec::len)
            .sum()
    }

    fn files_found(&self, files: &[usize]) -> bool {
        files
            .iter()
            .any(|&f| self.find_files.get(f).is_some_and(|&n| n > 0))
    }

    fn heading_row(
        &self,
        review: &LoadedReview,
        section: usize,
        expanded: bool,
        progress: &[Progress],
    ) -> TreeRow {
        let heading = self.heading(section);
        let files = self.section_tree(section).file_order();
        TreeRow {
            node: 0,
            depth: 0,
            is_dir: false,
            expanded,
            name: heading
                .as_ref()
                .map(|heading| heading.title.clone())
                .unwrap_or_default(),
            path: SharedString::default(),
            detail: None,
            muted: false,
            file: None,
            status: FileStatus::Modified,
            progress: self.section_progress(section, progress),
            progress_label: None,
            comments: if expanded || self.by_file.is_empty() {
                0
            } else {
                self.file_comments(review, files)
            },
            comments_label: None,
            partial: false,
            found: !expanded && !self.find_files.is_empty() && self.files_found(files),
            section,
            heading,
        }
        .with_labels()
    }

    fn tree_row(
        &self,
        review: &LoadedReview,
        tree: &FileTree,
        progress: &[Progress],
        row: review_core::Row,
        section: usize,
        indent: usize,
    ) -> TreeRow {
        let mask = &self.hidden_mask;
        let flat = self.tree_view.shape.flat;
        let node = tree.node(row.node);
        let file = node.file();
        TreeRow {
            node: row.node,
            depth: row.depth + indent,
            is_dir: node.is_dir(),
            expanded: row.expanded,
            name: node.name.clone().into(),
            path: node.path.clone().into(),
            detail: flat
                .then(|| node.path.rsplit_once('/').map(|(dir, _)| dir))
                .flatten()
                .map(|dir| SharedString::from(dir.to_string())),
            muted: match file {
                Some(f) => mask.get(f).copied().unwrap_or(false),
                None => progress[row.node].total == 0,
            },
            file,
            status: file.map_or(FileStatus::Modified, |f| review.files[f].status),
            progress: match file {
                Some(f) if mask.get(f).copied().unwrap_or(false) => Progress {
                    viewed: usize::from(self.viewed.get(f).copied().unwrap_or(false)),
                    total: 1,
                },
                _ => progress[row.node],
            },
            progress_label: None,
            comments: match file {
                Some(f) => self.by_file.get(&review.files[f].path).map_or(0, Vec::len),
                None if !row.expanded && !self.by_file.is_empty() => {
                    self.file_comments(review, &tree.files_under(row.node))
                }
                None => 0,
            },
            comments_label: None,
            partial: file.is_some_and(|f| {
                let runs = self.entry_runs(self.block_mode().then_some(section), f);
                self.scope_state(f, runs) == scope::ViewedState::Partial
            }),
            found: match file {
                Some(f) => self.find_files.get(f).is_some_and(|&n| n > 0),
                None if !row.expanded && !self.find_files.is_empty() => {
                    self.files_found(&tree.files_under(row.node))
                }
                None => false,
            },
            section,
            heading: None,
        }
        .with_labels()
    }

    pub fn show_file(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.show_file_in(ix, None, cx);
    }

    fn show_file_in(&mut self, ix: usize, section: Option<usize>, cx: &mut Context<Self>) {
        if self.all_files_mode(cx) {
            self.feed_show_file(ix, section, cx);
            return;
        }
        let Some(review) = self.review.clone() else {
            return;
        };
        if ix >= review.files.len() {
            return;
        }
        let from = self.current_section();
        let target = self.section_for(ix, section);
        let entry_changed = self.current_file != Some(ix) || (self.block_mode() && from != target);
        if entry_changed {
            if let Some(left) = self.current_file
                && settings(cx).auto_mark_viewed
            {
                self.auto_mark(left, from, cx);
            }
            self.shown_at = Some(Instant::now());
        }
        if self.block_mode()
            && let Some(target) = target
        {
            self.overview.current = Some(self.overview.sections[target].key);
        }
        if self.current_file != Some(ix) {
            self.change_cursor = None;
            self.change_scrolled = false;
            self.cross_hint = None;
            self.current_file = Some(ix);
            self.leave_markdown_file();
            self.install_content(ix, cx);
            if settings(cx).show_whole_file && !self.shown_changes(ix).is_empty() {
                self.scroll_to_change(ix, 0, cx);
            }
            self.request_blame(cx);
            self.sync_find(cx);
            self.request_image_preview(cx);
            self.request_markdown(cx);
        } else {
            self.sync_scope(cx);
        }
        if self.block_mode() {
            if let Some(target) = target
                && self.reveal_in_section(target, ix)
            {
                self.rebuild_rows();
            }
        } else if let Some(node) = self.tree.file_node(ix) {
            let mut changed = false;
            for ancestor in self.tree.ancestors(node) {
                changed |= self.collapsed.remove(&ancestor.path);
            }
            if changed {
                self.rebuild_rows();
            }
        }
        self.selected_row = self
            .rows
            .iter()
            .position(|r| r.file == Some(ix) && target.is_none_or(|t| r.section == t))
            .or_else(|| self.rows.iter().position(|r| r.file == Some(ix)));
        if let Some(row) = self.selected_row {
            self.reveal_tree_row(row, gpui::ScrollStrategy::Center, cx);
        }
        self.rebuild_annotations();
        self.rebuild_moved(cx);
        cx.emit(ReviewEvent::Changed);
        cx.notify();
    }

    pub(super) fn auto_mark(&mut self, left: usize, from: Option<usize>, cx: &mut Context<Self>) {
        if self.review.is_none() {
            return;
        }
        let dwelled = self
            .shown_at
            .is_some_and(|at| at.elapsed() >= AUTO_MARK_DWELL);
        let tracked = self.is_tracked(left);
        let runs = if self.whole_file {
            None
        } else {
            self.entry_runs(from, left).map(<[usize]>::to_vec)
        };
        let unviewed = self.scope_state(left, runs.as_deref()) != scope::ViewedState::Viewed;
        let kept = self.is_kept_unviewed(left, runs.as_deref());
        log::debug!(
            "auto-mark {left} (block {from:?}): dwelled {dwelled}, tracked {tracked}, unviewed {unviewed}, kept unviewed {kept}"
        );
        if dwelled && tracked && unviewed && !kept {
            self.mark_with_collapse(&[(left, runs)], true, false, cx);
        }
    }

    pub fn step_change(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.review.is_none() {
            return;
        }
        let Some(current) = self.current_file else {
            self.step_file(if forward { 1 } else { -1 }, cx);
            return;
        };
        if self.markdown_active() {
            if !self.markdown_step(forward) {
                self.cross_file(forward, cx);
            }
            cx.notify();
            return;
        }
        let count = self.shown_changes(current).len();
        let target = if forward {
            Some(self.change_cursor.map_or(0, |k| k + 1)).filter(|&k| k < count)
        } else if self.change_scrolled {
            Some(self.change_cursor.unwrap_or(0)).filter(|&k| k < count)
        } else {
            self.change_cursor.and_then(|k| k.checked_sub(1))
        };
        match target {
            Some(k) => self.scroll_to_change(current, k, cx),
            None => self.cross_file(forward, cx),
        }
    }

    fn cross_file(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.review.is_none() {
            return;
        }
        let Some(current) = self.current_file else {
            return;
        };
        let entry = if self.block_mode() {
            self.neighbour_entry(forward)
        } else {
            self.visible_neighbour(current, forward)
                .map(|file| (usize::MAX, file))
        };
        let Some((section, next)) = entry else {
            self.show_cross_hint(
                if forward {
                    CrossHint::NoNextFile
                } else {
                    CrossHint::NoPreviousFile
                },
                cx,
            );
            return;
        };
        let armed = if forward {
            CrossHint::PressForNextFile
        } else {
            CrossHint::PressForPreviousFile
        };
        if self.cross_hint != Some(armed) {
            self.show_cross_hint(armed, cx);
            return;
        }
        self.show_file_in(next, Some(section), cx);
        if self.feed_mode_active && self.feed.is_loading() {
            let run = self
                .wanted_for(next)
                .and_then(|runs| {
                    if forward {
                        runs.first().copied()
                    } else {
                        runs.last().copied()
                    }
                })
                .or_else(|| {
                    self.entry_runs(Some(section), next).and_then(|runs| {
                        if forward {
                            runs.first().copied()
                        } else {
                            runs.last().copied()
                        }
                    })
                })
                .or_else(|| {
                    let total = self.review.as_ref()?.files.get(next)?.changes.len();
                    if total == 0 {
                        None
                    } else if forward {
                        Some(0)
                    } else {
                        Some(total - 1)
                    }
                });
            if let Some(run) = run {
                self.feed_set_pending_run(next, run);
            }
            return;
        }
        let count = self.shown_changes(next).len();
        let unscoped = if self.feed_mode_active {
            self.feed.runs_for(next).is_none()
        } else {
            self.shown_runs.is_none()
        };
        let runs = self
            .entry_runs(Some(section), next)
            .filter(|_| unscoped && !self.markdown_active());
        let target = match runs {
            Some(runs) if forward => runs.first().copied(),
            Some(runs) => runs.last().copied(),
            None if count == 0 => None,
            None if forward => Some(0),
            None => Some(count - 1),
        };
        if let Some(change) = target.filter(|&change| change < count) {
            self.scroll_to_change(next, change, cx);
        }
    }

    fn scroll_to_change(&mut self, file: usize, change: usize, cx: &mut Context<Self>) {
        let Some(review) = self.review.clone() else {
            return;
        };
        let Some(target) = self.shown_changes(file).get(change).copied() else {
            return;
        };
        let (side, line) = match target.anchor {
            LineKind::Context { new, .. } | LineKind::Added { new } => (DiffSide::Modified, new),
            LineKind::Removed { old } => (DiffSide::Original, old),
        };
        let position = DiffLinePosition::new(review.files[file].path.clone(), side, line as usize);
        if self.all_files_mode(cx) {
            self.feed_reveal_line(file, position, feed::LineReveal::Scroll, cx);
        } else {
            self.diff
                .update(cx, |state, cx| state.scroll_to_line(position, cx));
        }
        self.change_cursor = Some(change);
        self.change_scrolled = false;
        self.cross_hint = None;
        cx.notify();
    }

    fn show_cross_hint(&mut self, hint: CrossHint, cx: &mut Context<Self>) {
        self.cross_hint = Some(hint);
        self._cross_hint_clear = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CROSS_HINT_TIMEOUT).await;
            let _ = this.update(cx, |this, cx| {
                if this.cross_hint == Some(hint) {
                    this.cross_hint = None;
                    cx.notify();
                }
            });
        });
        cx.notify();
    }

    pub fn note_manual_scroll(&mut self, cx: &mut Context<Self>) {
        self.change_scrolled = true;
        if self.cross_hint.take().is_some() {
            cx.notify();
        }
    }

    fn step_file(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.block_mode() {
            if let Some((section, file)) = self.neighbour_entry(delta > 0) {
                self.show_entry(section, file, cx);
            }
            return;
        }
        let order = &self.nav_order;
        let target = match self.current_file {
            Some(current) => self.visible_neighbour(current, delta > 0),
            None if delta > 0 => order.first().copied(),
            None => order.last().copied(),
        };
        if let Some(ix) = target {
            self.show_file(ix, cx);
        }
    }

    fn visible_neighbour(&self, from: usize, forward: bool) -> Option<usize> {
        let order = &self.nav_order;
        if let Some(pos) = order.iter().position(|&f| f == from) {
            return if forward {
                order.get(pos + 1).copied()
            } else {
                pos.checked_sub(1).map(|p| order[p])
            };
        }
        let review = self.review.as_ref()?;
        let sorted;
        let all: &[usize] = if self.tree.file_node(from).is_some() {
            self.tree.file_order()
        } else if self.tree_view.shape.flat {
            sorted = {
                let mut ixs: Vec<usize> = (0..review.files.len()).collect();
                ixs.sort_by(|&a, &b| {
                    let (a, b) = (&review.files[a].path, &review.files[b].path);
                    (a.to_lowercase(), a).cmp(&(b.to_lowercase(), b))
                });
                ixs
            };
            &sorted
        } else {
            review.tree.file_order()
        };
        let pos = all.iter().position(|&f| f == from)?;
        let visible = |f: &&usize| self.is_tracked(**f) && self.tree.file_node(**f).is_some();
        if forward {
            all[pos + 1..].iter().find(visible).copied()
        } else {
            all[..pos].iter().rev().find(visible).copied()
        }
    }

    pub fn set_viewed(&mut self, files: &[usize], viewed: bool, cx: &mut Context<Self>) {
        let items: Vec<(usize, Option<Vec<usize>>)> = files.iter().map(|&f| (f, None)).collect();
        self.mark(&items, viewed, cx);
    }

    pub(super) fn after_marking(
        &mut self,
        files: &[usize],
        viewed: bool,
        sync_collapse: bool,
        cx: &mut Context<Self>,
    ) {
        let selected = self
            .selected_row
            .and_then(|row| self.rows.get(row))
            .map(|row| (row.section, row.node, row.heading.is_some()));
        let folded =
            viewed && settings(cx).collapse_viewed_folders && self.collapse_finished_folders(files);
        if sync_collapse {
            self.feed_sync_viewed_collapse(files, true, cx);
        }
        self.rebuild_rows();
        if folded {
            self.selected_row = selected
                .and_then(|(section, node, heading)| self.visible_row_of(section, node, heading));
        }
        self.sync_agent(cx);
        cx.emit(ReviewEvent::Changed);
        cx.notify();
    }

    fn collapse_finished_folders(&mut self, files: &[usize]) -> bool {
        if self.block_mode() {
            return self.fold_finished_sections(files);
        }
        let mask = &self.hidden_mask;
        let progress = self
            .tree
            .progress_tracked(&self.viewed, |f| !mask.get(f).copied().unwrap_or(false));
        let folders = self.tree.completed_folders(files, &progress);
        let folded = !folders.is_empty();
        self.collapsed.extend(folders);
        folded
    }

    fn visible_row_of(&self, section: usize, node: usize, heading: bool) -> Option<usize> {
        let header = || {
            self.rows
                .iter()
                .position(|r| r.section == section && r.heading.is_some())
        };
        if heading {
            return header();
        }
        let in_section = |r: &&TreeRow| r.section == section && r.heading.is_none();
        self.rows
            .iter()
            .position(|r| in_section(&r) && r.node == node)
            .or_else(|| {
                let shown = self
                    .section_tree(section)
                    .ancestors(node)
                    .filter(|a| self.section_folded(section, &a.path))
                    .last()?;
                self.rows
                    .iter()
                    .position(|r| in_section(&r) && r.path.as_ref() == shown.path)
            })
            .or_else(header)
    }

    pub fn viewed_count(&self) -> usize {
        self.nav_order
            .iter()
            .filter(|&&f| self.viewed.get(f).copied().unwrap_or(false) || self.file_partial(f))
            .count()
    }

    pub fn reset_progress(&mut self, cx: &mut Context<Self>) {
        let Some(review) = self.review.clone() else {
            return;
        };
        let files: Vec<usize> = self
            .nav_order
            .iter()
            .copied()
            .filter(|&f| self.viewed[f] || self.file_partial(f))
            .collect();
        if files.is_empty() {
            return;
        }
        self.set_viewed(&files, false, cx);
        let paths: HashSet<&SharedString> =
            files.iter().map(|&ix| &review.files[ix].path).collect();
        self.kept_unviewed.retain(|(path, _)| !paths.contains(path));
        self.shown_at = Some(Instant::now());
    }

    fn next_unviewed_after(&self, ix: usize) -> Option<usize> {
        let order = &self.nav_order;
        let (after, before) = match order.iter().position(|&x| x == ix) {
            Some(pos) => (&order[pos + 1..], &order[..pos]),
            None => match self.visible_neighbour(ix, true) {
                Some(next) => {
                    let pos = order.iter().position(|&x| x == next)?;
                    (&order[pos..], &order[..pos])
                }
                None => (&order[..], &order[..0]),
            },
        };
        nearest_unviewed(after, before, &self.viewed)
    }

    pub fn toggle_row_viewed(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(row).cloned() else {
            return;
        };
        if row.heading.is_some() {
            self.set_section_viewed(row.section, !row.progress.is_complete(), cx);
        } else if let Some(file) = row.file {
            let runs = self
                .entry_runs(self.block_mode().then_some(row.section), file)
                .map(<[usize]>::to_vec);
            let current = self.block_mode() && self.current_section() == Some(row.section);
            self.toggle_scope_viewed(file, runs, current || !self.block_mode(), cx);
        } else if self.review.is_some() {
            let mut files = self.section_tree(row.section).files_under(row.node);
            files.retain(|&f| self.is_tracked(f));
            let section = self.block_mode().then_some(row.section);
            let items: Vec<(usize, Option<Vec<usize>>)> = files
                .into_iter()
                .map(|f| (f, self.entry_runs(section, f).map(<[usize]>::to_vec)))
                .collect();
            self.mark(&items, !row.progress.is_complete(), cx);
        }
    }

    pub fn toggle_dir(&mut self, row: usize, cx: &mut Context<Self>) {
        let Some(row) = self.rows.get(row).cloned() else {
            return;
        };
        if row.heading.is_some() {
            self.toggle_section(row.section, cx);
            return;
        }
        if !row.is_dir {
            return;
        }
        let path = self.section_tree(row.section).node(row.node).path.clone();
        let folded = match self.overview.sections.get(row.section) {
            Some(section) => self.overview.folded.entry(section.key).or_default(),
            None => &mut self.collapsed,
        };
        if !folded.remove(&path) {
            folded.insert(path);
        }
        self.rebuild_rows();
        self.selected_row = self
            .rows
            .iter()
            .position(|r| r.section == row.section && r.heading.is_none() && r.node == row.node);
        cx.notify();
    }

    pub fn collapse_all(&mut self, cx: &mut Context<Self>) {
        if self.block_mode() {
            self.collapse_sections(true);
        } else {
            self.collapsed = self.tree.dir_paths().map(str::to_string).collect();
        }
        self.rebuild_rows();
        let section = self.current_section();
        self.selected_row = self
            .current_file
            .and_then(|f| self.rows.iter().position(|r| r.file == Some(f)))
            .or_else(|| {
                let section = section?;
                self.rows
                    .iter()
                    .position(|r| r.section == section && r.heading.is_some())
            });
        cx.notify();
    }

    pub fn expand_all(&mut self, cx: &mut Context<Self>) {
        if self.block_mode() {
            self.collapse_sections(false);
        } else {
            self.collapsed.clear();
        }
        self.rebuild_rows();
        if let Some(current) = self.current_file {
            let section = self.current_section();
            self.selected_row = self
                .rows
                .iter()
                .position(|r| r.file == Some(current) && section.is_none_or(|s| r.section == s));
        }
        cx.notify();
    }

    pub fn click_row(&mut self, row: usize, cx: &mut Context<Self>) {
        self.selected_row = Some(row);
        match self
            .rows
            .get(row)
            .map(|r| (r.is_dir || r.heading.is_some(), r.file, r.section))
        {
            Some((true, _, _)) => self.toggle_dir(row, cx),
            Some((false, Some(file), section)) => self.open_row_file(section, file, cx),
            _ => {}
        }
        cx.notify();
    }

    fn open_row_file(&mut self, section: usize, file: usize, cx: &mut Context<Self>) {
        if self.block_mode() {
            self.show_entry(section, file, cx);
        } else {
            self.show_file(file, cx);
        }
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let row = self
            .selected_row
            .map_or(0, |r| r as isize + delta)
            .clamp(0, self.rows.len() as isize - 1) as usize;
        self.selected_row = Some(row);
        self.reveal_tree_row(row, gpui::ScrollStrategy::Nearest, cx);
        if let Some(file) = self.rows[row].file {
            let section = self.rows[row].section;
            self.open_row_file(section, file, cx);
        }
        cx.notify();
    }

    pub fn set_layout(&mut self, layout: DiffLayout, cx: &mut Context<Self>) {
        update_settings(cx, |s| s.diff_layout = layout);
        self.sync_diff_mode(cx);
    }

    pub fn pull(&mut self, side: PullSide, window: &mut Window, cx: &mut Context<Self>) {
        let ReviewSource::Branches { target, source } = &self.source else {
            return;
        };
        if self.busy.is_some() {
            return;
        }
        let branch = match side {
            PullSide::Target => target.clone(),
            PullSide::Source => source.clone(),
        };
        let repo = self.repo.clone();
        self.busy = Some(Busy::Pulling(side));
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let pulled = branch.clone();
            let result = net_runtime::spawn(async move { repo.pull(&pulled).await }).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.busy = None;
                let s = tr();
                match result {
                    Ok(PullOutcome::UpToDate) => {
                        window
                            .push_notification(Notification::info(s.pull_up_to_date(&branch)), cx);
                    }
                    Ok(PullOutcome::Updated { .. }) => {
                        window
                            .push_notification(Notification::success(s.pull_updated(&branch)), cx);
                        this.reload(cx);
                    }
                    Err(err) => {
                        log::warn!("pull {branch}: {err}");
                        window.push_notification(
                            Notification::error(err.to_string()).title(s.pull_failed(&branch)),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.reload(cx);
    }

    fn load_discussions(&mut self, cx: &mut Context<Self>) {
        let Some(ctx) = self.mr.clone() else {
            return;
        };
        self.discussions_loading = true;
        self.outbox.discussion_loads += 1;
        let load = self.outbox.discussion_loads;
        self.load_approval(cx);
        self.load_pending(cx);
        let known_me = self.me.clone();
        self._discussions = cx.spawn(async move |this, cx| {
            let result = net_runtime::spawn(async move {
                let me = match known_me {
                    Some(me) => Some(me),
                    None => ctx
                        .client
                        .current_user()
                        .await
                        .inspect_err(|err| log::warn!("current user: {err}"))
                        .ok()
                        .map(|user| user.username),
                };
                let discussions = ctx
                    .client
                    .discussions(&ctx.project, ctx.request.number)
                    .await;
                discussions.map(|list| (list, me))
            })
            .await;
            let _ = this.update(cx, |this, cx| {
                this.discussions_loading = false;
                match result {
                    Ok((discussions, me)) => {
                        this.outbox.prune(outgoing::Reload::Discussions(load));
                        if me.is_some() {
                            this.me = me;
                        }
                        let edited = this.editing.as_ref().map(|e| e.note_id);
                        if edited.is_some_and(|id| {
                            !discussions
                                .iter()
                                .flat_map(|d| &d.notes)
                                .any(|n| n.id == id)
                        }) {
                            this.editing = None;
                        }
                        let me = this.me.clone();
                        let open = this.request_open();
                        this.discussions = Rc::new(
                            discussions
                                .iter()
                                .filter_map(|d| DiscussionView::from_forge(d, me.as_deref(), open))
                                .collect(),
                        );
                        let urls: Vec<SharedString> = this
                            .discussions
                            .iter()
                            .flat_map(|d| d.notes.iter().filter_map(|n| n.avatar.clone()))
                            .collect();
                        avatars::request(urls, cx);
                        this.index_discussions();
                        this.index_drafts();
                        this.rebuild_rows();
                        this.rebuild_annotations();
                        this.sync_agent(cx);
                    }
                    Err(err) => {
                        log::warn!("discussions: {err}");
                        this.notify(
                            Notification::error(err.to_string())
                                .title(tr().comments_failed.clone()),
                            cx,
                        );
                    }
                }
                cx.emit(ReviewEvent::Changed);
                cx.notify();
            });
        });
    }

    fn index_discussions(&mut self) {
        self.by_file.clear();
        self.general.clear();
        let (Some(review), Some(ctx)) = (self.review.as_ref(), self.mr.as_ref()) else {
            self.code_threads = Rc::default();
            self.general_only = Rc::default();
            return;
        };
        let can_place = review.comments_aligned && review.commit.is_none();
        for (ix, discussion) in self.discussions.iter().enumerate() {
            let placed = discussion.position.as_ref().and_then(|pos| {
                if !can_place
                    || pos.head_sha.as_deref() != Some(ctx.refs.head_sha.as_str())
                    || (pos.new_line.is_none() && pos.old_line.is_none())
                {
                    return None;
                }
                let path = pos.new_path.as_deref().or(pos.old_path.as_deref())?;
                review
                    .files
                    .iter()
                    .find(|f| f.new_path.as_ref() == path || f.old_path.as_ref() == path)
                    .map(|f| f.path.clone())
            });
            match placed {
                Some(path) => self.by_file.entry(path).or_default().push(ix),
                None => self.general.push(ix),
            }
        }
        let files = comment_list::FilePaths::of(review);
        self.code_threads = Rc::new(comment_list::build_code_threads(
            &self.discussions,
            &files,
            review.tree.file_order(),
            &self.by_file,
            Some(ctx.refs.head_sha.as_str()),
            self.comment_sort,
        ));
        self.general_only = Rc::new(comment_list::general_threads(
            &self.discussions,
            self.comment_sort,
        ));
        let s = tr();
        let resolved = self.code_threads.iter().filter(|t| t.resolved).count();
        let open = self.code_threads.len() - resolved;
        self.code_section_labels = (
            format!("{} · {open}", s.comments_active).into(),
            format!("{} · {resolved}", s.comments_resolved).into(),
        );
        self.comment_tab_labels = (
            format!("{} · {}", s.comments_code, self.code_threads.len()).into(),
            format!("{} · {}", s.comments_general, self.general_only.len()).into(),
        );
    }

    pub fn reveal_discussion(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(thread) = self
            .code_threads
            .iter()
            .find(|thread| thread.discussion == ix)
            .cloned()
        else {
            return;
        };
        let Some(file) = thread.file else {
            return;
        };
        if self.tree.file_node(file).is_none() {
            return;
        }
        let position = thread
            .placed
            .then(|| {
                let discussion = self.discussions.get(ix)?;
                let path = &self.review.as_ref()?.files.get(file)?.path;
                discussion_line_position(path, discussion)
            })
            .flatten();
        match position {
            Some(position) => self.reveal_line(file, position, cx),
            None if self.current_file != Some(file) || self.all_files_mode(cx) => {
                self.show_file(file, cx)
            }
            None => {}
        }
        self.focus_diff(window, cx);
        cx.notify();
    }

    pub fn open_diff_link(&mut self, url: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = diff_link::parse(url) else {
            return;
        };
        self.go_to_link(link, window, cx);
    }

    fn go_to_link(&mut self, link: DiffLink, window: &mut Window, cx: &mut Context<Self>) {
        if self.review.is_none() {
            return;
        }
        if self.commit.is_some() || self.pending_link.is_some() {
            let leaving = self.commit.is_some();
            self.pending_link = Some(link);
            if leaving {
                self.show_all_changes(cx);
            }
            return;
        }
        self.navigate_to(&link, window, cx);
    }

    pub(super) fn resume_pending_link(&mut self, cx: &mut Context<Self>) {
        if self.overview.resolving
            && self.overview.layout.is_none()
            && settings(cx).blocks_enabled()
        {
            return;
        }
        let Some(link) = self.pending_link.take() else {
            return;
        };
        if self.commit.is_some() || self.review.as_ref().is_some_and(|r| r.commit.is_some()) {
            return;
        }
        let view = cx.entity();
        let handle = self.window_handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                view.update(cx, |this, cx| this.navigate_to(&link, window, cx))
            });
        });
    }

    fn navigate_to(&mut self, link: &DiffLink, window: &mut Window, cx: &mut Context<Self>) {
        let Some(review) = self.review.clone() else {
            return;
        };
        let plan = agent::plan_link(
            link,
            review
                .files
                .iter()
                .map(|file| (file.path.as_str(), Some(file.old_path.as_str()))),
            |file| link.locate(review.files[file].shown_map()),
        );
        let target = match plan {
            agent::LinkPlan::Open(target) => target,
            agent::LinkPlan::NotInReview => {
                let message = tr().assistant_link_missing(&link.path);
                self.notify(Notification::warning(message), cx);
                return;
            }
        };
        self.open_target(target.file, target.scroll, window, cx);
    }

    pub fn jump_to_moved(
        &mut self,
        ix: usize,
        to_destination: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(&block) = self.moved_blocks().get(ix) else {
            return;
        };
        if self.hovered_moved.take().is_some() {
            self.rebuild_moved_decorations(cx);
        }
        let (span, side) = if to_destination {
            (block.to, Side::New)
        } else {
            (block.from, Side::Old)
        };
        self.open_target(span.file, Some((side, span.start)), window, cx);
    }

    fn open_target(
        &mut self,
        file: usize,
        scroll: Option<(Side, u32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = self.review.clone() else {
            return;
        };
        if file >= review.files.len() {
            return;
        }
        if self.all_files_mode(cx) {
            self.focus_diff(window, cx);
            if let Some((side, line)) = scroll {
                let path = review.files[file].path.clone();
                let side = match side {
                    Side::New => DiffSide::Modified,
                    Side::Old => DiffSide::Original,
                };
                let position = DiffLinePosition::new(path, side, line as usize);
                self.feed_reveal_line(file, position, feed::LineReveal::Jump, cx);
            } else {
                self.feed_show_file(file, None, cx);
            }
            cx.notify();
            return;
        }
        if self.current_file != Some(file) {
            self.show_file(file, cx);
        }
        if scroll.is_some() {
            self.show_markdown_code(cx);
        }
        self.focus_diff(window, cx);
        if let Some((side, line)) = scroll {
            let path = review.files[file].path.clone();
            let side = match side {
                Side::New => DiffSide::Modified,
                Side::Old => DiffSide::Original,
            };
            let position = DiffLinePosition::new(path, side, line as usize);
            self.widen_for(&position, cx);
            self.change_cursor = None;
            self.diff
                .update(cx, |state, cx| state.jump_to_line(position, cx));
        }
        cx.notify();
    }

    pub fn ask_agent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let capture = self.capture_selection(cx);
        self.ask_with(capture, window, cx);
    }

    pub(super) fn capture_selection(&self, cx: &App) -> AskCapture {
        let diff = self.diff.read(cx);
        let gutter = diff.selected_lines();
        let text = diff.selected_text(cx);
        let source = (gutter.is_none() && !text.is_empty())
            .then(|| diff.selected_source_range(cx))
            .flatten();
        AskCapture {
            gutter,
            source,
            text,
        }
    }

    pub(super) fn ask_with(
        &mut self,
        capture: AskCapture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !settings(cx).agent.enabled || !matches!(self.load_state, LoadState::Ready) {
            return;
        }
        let side_of = |side: DiffSide| match side {
            DiffSide::Modified => Side::New,
            DiffSide::Original => Side::Old,
        };
        let Some(review) = self.review.clone() else {
            log::debug!("ask the assistant: no review is open");
            self.agent
                .update(cx, |panel, cx| panel.ask(None, window, cx));
            return;
        };
        let resolve_range = |range: Option<&DiffLineRange>| {
            let range = range?;
            let file = review.file_index(range.path().as_str())?;
            Some((
                file,
                side_of(range.side()),
                u32::try_from(range.start()).ok()?,
                side_of(range.end_side()),
                u32::try_from(range.end()).ok()?,
            ))
        };
        let inputs = agent::AskInputs {
            gutter: resolve_range(capture.gutter.as_ref()),
            source: resolve_range(capture.source.as_ref()),
            has_text: !capture.text.trim().is_empty(),
            commit_view: self.commit.is_some(),
        };
        match agent::plan_ask(&inputs) {
            agent::AskPlan::OpenOnly => {
                log::debug!("ask the assistant: nothing is selected, opening the panel only");
                self.agent
                    .update(cx, |panel, cx| panel.ask(None, window, cx));
            }
            agent::AskPlan::Refuse => {
                log::debug!("ask the assistant: refused in the single-commit view");
                self.notify(
                    Notification::info(tr().assistant_ask_commit_view.clone()),
                    cx,
                );
                self.agent
                    .update(cx, |panel, cx| panel.ask(None, window, cx));
            }
            agent::AskPlan::Attach { file, range } => {
                log::debug!(
                    "ask the assistant: attaching file {file} with range {range:?} from the selection"
                );
                self.attach_selection(file, range, &capture.text, window, cx);
            }
        }
    }

    fn attach_selection(
        &mut self,
        file: usize,
        range: (Side, u32, u32),
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self
            .review
            .as_ref()
            .and_then(|review| review.files.get(file))
            .map(|shown| shown.path.to_string())
        else {
            self.agent
                .update(cx, |panel, cx| panel.ask(None, window, cx));
            return;
        };
        let selection = agent::PendingSelection::new(path, Some(range), text);
        self.agent.update(cx, |panel, cx| {
            panel.ask(Some(agent::Pending::Selection(selection)), window, cx)
        });
    }

    pub fn ask_about_thread(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !settings(cx).agent.enabled || !matches!(self.load_state, LoadState::Ready) {
            return;
        }
        let Some(discussion) = self.discussions.get(ix) else {
            return;
        };
        let comment = agent::PendingComment::new(discussion);
        self.agent.update(cx, |panel, cx| {
            panel.ask(Some(agent::Pending::Comment(comment)), window, cx)
        });
    }

    pub fn copy_thread(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(discussion) = self.discussions.get(ix) else {
            return;
        };
        let request_ref = self.mr.as_ref().map(|mr| mr.request.reference());
        let current_head = self
            .mr
            .as_ref()
            .map(|mr| mr.refs.head_sha.as_str())
            .or_else(|| self.review.as_ref().map(|review| review.head_sha.as_str()));
        let text =
            comments::format_thread_for_copy(discussion, request_ref.as_deref(), current_head);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.notify(Notification::info(tr().thread_copied.clone()), cx);
    }

    pub fn thread_collapsed(&self, discussion: &DiscussionView) -> bool {
        let replying = matches!(
            self.composer.as_ref().map(|c| &c.target),
            Some(ComposerTarget::Reply(id)) if *id == discussion.id
        );
        let editing = self
            .editing
            .as_ref()
            .is_some_and(|e| e.discussion_id == discussion.id);
        if replying || editing {
            return false;
        }
        self.thread_collapse
            .get(&discussion.id)
            .copied()
            .unwrap_or(discussion.resolved)
    }

    pub fn toggle_thread(&mut self, id: &str, cx: &mut Context<Self>) {
        let collapsed = self
            .discussions
            .iter()
            .find(|d| d.id == id)
            .is_some_and(|d| self.thread_collapsed(d));
        self.thread_collapse.insert(id.to_string(), !collapsed);
        cx.notify();
    }

    pub fn toggle_note(&mut self, id: u64, cx: &mut Context<Self>) {
        if !self.expanded_notes.remove(&id) {
            self.expanded_notes.insert(id);
        }
        cx.notify();
    }

    fn visible_diff_files(&self) -> Vec<usize> {
        if self.feed_mode_active {
            self.feed_annotation_files()
        } else {
            self.current_file.into_iter().collect()
        }
    }

    fn visible_file_paths(&self, review: &LoadedReview) -> HashMap<usize, SharedString> {
        let files = self.visible_diff_files();
        let mut file_paths = HashMap::with_capacity(files.len());
        for file in files {
            if let Some(shown) = review.files.get(file) {
                file_paths.insert(file, shown.path.clone());
            }
        }
        file_paths
    }

    pub(super) fn moved_blocks(&self) -> &[MovedBlock] {
        if !self.moved_enabled {
            return &[];
        }
        self.moved_blocks.as_deref().map_or(&[], Vec::as_slice)
    }

    pub(super) fn hovered_moved(&self) -> Option<usize> {
        self.hovered_moved
    }

    fn clear_moved(&mut self) {
        self.moved_markers = Rc::default();
        if !self.moved_decorations.is_empty() {
            self.moved_decorations = Rc::default();
            self.rebuild_diff_decorations();
        }
    }

    pub(super) fn rebuild_diff_decorations(&mut self) {
        let find_decorations: &[DiffDecoration] = self
            .find
            .as_ref()
            .map_or(&[], find_bar::FindBar::decorations);
        self.diff_decorations = if self.moved_decorations.is_empty() && find_decorations.is_empty()
        {
            DiffDecorations::default()
        } else {
            DiffDecorations::new(
                self.moved_decorations
                    .iter()
                    .chain(find_decorations.iter())
                    .cloned(),
            )
        };
    }

    pub(super) fn sync_gutter_markers(&mut self, cx: &App) {
        let all_files = self.all_files_mode(cx);
        let split_mode = self.diff.read(cx).mode() == DiffMode::Split;
        let can_comment = self.can_comment_lines();
        let blame = self.blame_marks();
        let comment_marker = self.comment_marker.as_ref().filter(|_| can_comment);
        let comment_lane = if !can_comment {
            None
        } else if all_files {
            self.feed.entries().first().map(|entry| &entry.path)
        } else {
            self.current_file
                .and_then(|file| self.review.as_ref()?.files.get(file))
                .map(|file| &file.path)
        };
        let same_blame = match (self.gutter_cache.blame.as_ref(), blame) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        let same_moved = Rc::ptr_eq(&self.gutter_cache.moved, &self.moved_markers)
            || (self.gutter_cache.moved.is_empty() && self.moved_markers.is_empty());
        if same_blame
            && self.gutter_cache.split_mode == split_mode
            && same_moved
            && self.gutter_cache.comment_marker.as_ref()
                == comment_marker.map(DiffGutterMarker::position)
            && self.gutter_cache.comment_lane.as_ref() == comment_lane
        {
            return;
        }
        let blame_markers = blame.map(|marks| marks.markers(split_mode)).unwrap_or(&[]);
        let next_markers = if blame_markers.is_empty()
            && self.moved_markers.is_empty()
            && comment_marker.is_none()
            && comment_lane.is_none()
        {
            DiffGutterMarkers::default()
        } else {
            let lane_marker = comment_lane.map(|path| {
                DiffGutterMarker::new(
                    COMMENT_LANE,
                    DiffLinePosition::new(path.clone(), DiffSide::Modified, 0),
                )
            });
            DiffGutterMarkers::new(
                blame_markers
                    .iter()
                    .cloned()
                    .chain(self.moved_markers.iter().cloned())
                    .chain(comment_marker.cloned())
                    .chain(lane_marker),
            )
        };
        let blame = blame.cloned();
        let comment_marker = comment_marker.map(|m| m.position().clone());
        let comment_lane = comment_lane.cloned();
        self.gutter_cache.markers = next_markers;
        self.gutter_cache.blame = blame;
        self.gutter_cache.split_mode = split_mode;
        self.gutter_cache.moved = self.moved_markers.clone();
        self.gutter_cache.comment_marker = comment_marker;
        self.gutter_cache.comment_lane = comment_lane;
    }

    pub(super) fn invalidate_overview_markers(&mut self) {
        self.overview_cache.dirty = true;
    }

    pub(super) fn sync_overview_markers(&mut self, cx: &App) {
        let all_files = self.all_files_mode(cx);
        let feed_loading = all_files && self.feed.is_loading();
        let current_file = (!all_files).then_some(self.current_file).flatten();
        if !self.overview_cache.dirty
            && self.overview_cache.all_files == all_files
            && self.overview_cache.feed_loading == feed_loading
            && self.overview_cache.current_file == current_file
        {
            return;
        }
        let markers = match self.review.as_ref() {
            Some(review) if !(all_files && feed_loading) => {
                let colors = OverviewColors::from_theme(cx.theme());
                let ctx = OverviewContext {
                    discussions: &self.discussions,
                    by_file: &self.by_file,
                    drafts: &self.drafts,
                    composer: self.composer.as_ref().map(|c| &c.target),
                    find_markers: self
                        .find
                        .as_ref()
                        .map_or(&[][..], find_bar::FindBar::overview_markers),
                    single_commit: review.commit.is_some(),
                    colors: &colors,
                };
                let diff = self.diff.read(cx);
                let in_scope = |pos: &DiffLinePosition| diff.is_line_in_scope(pos);
                if all_files {
                    build_overview_markers_scoped(
                        &ctx,
                        self.feed.entries().iter().map(|entry| OverviewFile {
                            path: &entry.path,
                            viewed: Some(self.scope_state(entry.file, entry.scope_runs())),
                        }),
                        self.outbox.overview_entries(),
                        in_scope,
                    )
                } else {
                    let file = self
                        .current_file
                        .and_then(|ix| review.files.get(ix))
                        .map(|file| OverviewFile {
                            path: &file.path,
                            viewed: None,
                        });
                    build_overview_markers_scoped(
                        &ctx,
                        file,
                        self.outbox.overview_entries(),
                        in_scope,
                    )
                }
            }
            _ => DiffOverviewMarkers::default(),
        };
        self.overview_cache.markers = markers;
        self.overview_cache.dirty = false;
        self.overview_cache.all_files = all_files;
        self.overview_cache.feed_loading = feed_loading;
        self.overview_cache.current_file = current_file;
    }

    fn request_moved(&mut self, cx: &mut Context<Self>) {
        if !self.moved_enabled || self.moved_blocks.is_some() || self.moved_task.is_some() {
            return;
        }
        let Some(review) = self.review.as_ref() else {
            return;
        };
        let generation = self.install_generation;
        let patch = review.patch.clone();
        let ranges: Vec<(std::ops::Range<usize>, bool)> = review
            .files
            .iter()
            .map(|file| (file.patch.clone(), file.binary))
            .collect();
        self.moved_task = Some(cx.spawn(async move |this, cx| {
            let blocks = cx
                .background_spawn(async move { model::detect_moved(&patch, &ranges) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.install_generation != generation {
                    return;
                }
                this.moved_task = None;
                if !this.moved_enabled {
                    return;
                }
                this.moved_blocks = Some(Rc::new(blocks));
                this.moved_generation += 1;
                this.rebuild_moved(cx);
                cx.notify();
            });
        }));
    }

    pub(super) fn rebuild_moved(&mut self, cx: &App) {
        self.hovered_moved = None;
        if !self.moved_enabled {
            self.clear_moved();
            return;
        }
        let Some(review) = self.review.as_ref() else {
            self.clear_moved();
            return;
        };
        let blocks = self.moved_blocks();
        if blocks.is_empty() {
            self.clear_moved();
            return;
        }
        let file_paths = self.visible_file_paths(review);
        let diff = self.diff.read(cx);
        let mut markers = Vec::new();
        for (ix, block) in blocks.iter().enumerate() {
            if let Some(path) = file_paths.get(&block.from.file) {
                let pos = DiffLinePosition::new(
                    path.clone(),
                    DiffSide::Original,
                    block.from.start as usize,
                );
                if diff.is_line_in_scope(&pos) {
                    markers.push(DiffGutterMarker::new((MOVED_FROM_MARKER, ix), pos));
                }
            }
            if let Some(path) = file_paths.get(&block.to.file) {
                let pos = DiffLinePosition::new(
                    path.clone(),
                    DiffSide::Modified,
                    block.to.start as usize,
                );
                if diff.is_line_in_scope(&pos) {
                    markers.push(DiffGutterMarker::new((MOVED_TO_MARKER, ix), pos));
                }
            }
        }
        self.moved_markers = Rc::new(markers);
        self.rebuild_moved_decorations(cx);
    }

    fn rebuild_moved_decorations(&mut self, cx: &App) {
        let decorations = self.collect_moved_decorations(cx);
        if self.moved_decorations.is_empty() && decorations.is_empty() {
            return;
        }
        self.moved_decorations = if decorations.is_empty() {
            Rc::default()
        } else {
            Rc::new(decorations)
        };
        self.rebuild_diff_decorations();
    }

    fn collect_moved_decorations(&self, cx: &App) -> Vec<DiffDecoration> {
        if !self.moved_enabled {
            return Vec::new();
        }
        let Some(review) = self.review.as_ref() else {
            return Vec::new();
        };
        let blocks = self.moved_blocks();
        if blocks.is_empty() {
            return Vec::new();
        }
        let file_paths = self.visible_file_paths(review);
        if file_paths.is_empty() {
            return Vec::new();
        }
        let diff = self.diff.read(cx);
        let theme = cx.theme();
        let base = theme.blue.opacity(0.14);
        let hover = theme.blue.opacity(0.24);
        let mut decorations = Vec::new();
        for (ix, block) in blocks.iter().enumerate() {
            let color = if self.hovered_moved == Some(ix) {
                hover
            } else {
                base
            };
            if let Some(path) = file_paths.get(&block.from.file) {
                let pos = DiffLinePosition::new(
                    path.clone(),
                    DiffSide::Original,
                    block.from.start as usize,
                );
                if diff.is_line_in_scope(&pos) {
                    decorations.push(
                        DiffDecoration::new(DiffLineRange::new(
                            path.clone(),
                            DiffSide::Original,
                            block.from.start as usize,
                            block.from.end as usize,
                        ))
                        .with_background(color),
                    );
                }
            }
            if let Some(path) = file_paths.get(&block.to.file) {
                let pos = DiffLinePosition::new(
                    path.clone(),
                    DiffSide::Modified,
                    block.to.start as usize,
                );
                if diff.is_line_in_scope(&pos) {
                    decorations.push(
                        DiffDecoration::new(DiffLineRange::new(
                            path.clone(),
                            DiffSide::Modified,
                            block.to.start as usize,
                            block.to.end as usize,
                        ))
                        .with_background(color),
                    );
                }
            }
        }
        decorations
    }

    pub(super) fn clear_hovered_moved(&mut self, cx: &App) -> bool {
        if self.hovered_moved.take().is_some() {
            self.rebuild_moved_decorations(cx);
            true
        } else {
            false
        }
    }

    pub(super) fn set_hovered_moved(&mut self, ix: usize, hovered: bool, cx: &App) -> bool {
        let next = if hovered {
            Some(ix)
        } else if self.hovered_moved == Some(ix) {
            None
        } else {
            return false;
        };
        if next == self.hovered_moved {
            return false;
        }
        self.hovered_moved = next;
        self.rebuild_moved_decorations(cx);
        true
    }

    fn rebuild_annotations(&mut self) {
        let mut placed: Vec<(ElementId, DiffLinePosition)> = Vec::new();
        if let Some(review) = self.review.as_ref() {
            let files = self.visible_diff_files();
            let mut paths: HashSet<SharedString> = HashSet::with_capacity(files.len());
            for &file in &files {
                let Some(shown) = review.files.get(file) else {
                    continue;
                };
                let path = shown.path.clone();
                paths.insert(path.clone());
                if let Some(list) = self.by_file.get(&path) {
                    for &ix in list {
                        if let Some(position) =
                            discussion_line_position(&path, &self.discussions[ix])
                        {
                            placed.push((ElementId::from(("discussion", ix)), position));
                        }
                    }
                }
                if let Some(list) = self.drafts.by_file.get(&path) {
                    for &ix in list {
                        if let Some(position) = self.drafts.list[ix].placed.clone() {
                            placed.push((ElementId::from(("pending-draft", ix)), position));
                        }
                    }
                }
            }
            if review.commit.is_none() {
                for (id, position) in self.outbox.lines() {
                    if paths.contains(position.path()) {
                        placed.push((ElementId::from(("outgoing", id as usize)), position.clone()));
                    }
                }
            }
            if let Some(Composer {
                target: ComposerTarget::Line(position),
                ..
            }) = &self.composer
                && review.commit.is_none()
                && paths.contains(position.path())
            {
                placed.push((ElementId::from(("draft", 0usize)), position.clone()));
            }
        }
        self.annotations = DiffAnnotations::new(
            placed
                .into_iter()
                .map(|(id, position)| DiffAnnotation::line(id, position)),
        );
        self.invalidate_overview_markers();
    }

    pub(super) fn request_open(&self) -> bool {
        self.mr
            .as_ref()
            .is_some_and(|ctx| ctx.request.state == forge::RequestState::Open)
    }

    pub(super) fn can_comment_lines(&self) -> bool {
        let notes = self.takes_notes();
        (notes || self.request_open())
            && self
                .review
                .as_ref()
                .is_some_and(|r| (notes || r.comments_aligned) && r.commit.is_none())
    }

    pub(super) fn set_hovered_line(
        &mut self,
        position: Option<&DiffLinePosition>,
        cx: &App,
    ) -> bool {
        let Some(position) = position else {
            let entered_just_now = self
                .line_entered_at
                .is_some_and(|at| at.elapsed() < HOVER_SWAP_WINDOW);
            return !entered_just_now && self.leave_diff(cx);
        };
        self.line_entered_at = Some(Instant::now());
        if self.hovered_line.as_ref() == Some(position) {
            return false;
        }
        self.hovered_line = Some(position.clone());
        let next = (self.can_comment_lines() && self.line_commentable(position))
            .then(|| DiffGutterMarker::new(COMMENT_MARKER, position.clone()));
        let marker_changed = self.comment_marker.as_ref().map(DiffGutterMarker::position)
            != next.as_ref().map(DiffGutterMarker::position);
        self.comment_marker = next;
        marker_changed
    }

    pub(super) fn leave_diff(&mut self, cx: &App) -> bool {
        self.hovered_line = None;
        let comment_cleared = self.comment_marker.take().is_some();
        let moved_cleared = self.hovered_moved.take().is_some();
        if moved_cleared {
            self.rebuild_moved_decorations(cx);
        }
        comment_cleared || moved_cleared
    }

    pub(super) fn comment_here(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.markdown_active() {
            return;
        }
        let range = self.diff.read(cx).selected_lines().or_else(|| {
            self.hovered_line.as_ref().map(|position| {
                DiffLineRange::new(
                    position.path().clone(),
                    position.side(),
                    position.line(),
                    position.line(),
                )
            })
        });
        if let Some(range) = range {
            self.open_line_composer(&range, window, cx);
        }
    }

    pub fn open_line_composer(
        &mut self,
        range: &DiffLineRange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_comment_lines() {
            return;
        }
        let side = range.end_side();
        let position = DiffLinePosition::new(range.path().clone(), side, range.end());
        if !self.line_commentable(&position) {
            window.push_notification(
                Notification::info(tr().comment_line_far_from_change.clone()),
                cx,
            );
            return;
        }
        self.diff
            .update(cx, |diff, cx| diff.set_selected_lines(None, cx));
        self.open_composer(ComposerTarget::Line(position), window, cx);
    }

    pub fn open_composer(
        &mut self,
        target: ComposerTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let notes = self.takes_notes();
        if !notes && !self.request_open() {
            return;
        }
        if self.composer_has_text(cx) {
            self.reveal_composer(window, cx);
            return;
        }
        let note = match &target {
            ComposerTarget::Line(position) if notes => self.open_note(position),
            _ => None,
        };
        if notes && note.is_none() {
            window.push_notification(
                Notification::error(tr().comment_line_unavailable.clone()),
                cx,
            );
            return;
        }
        let placeholder = if notes {
            tr().note_placeholder.clone()
        } else {
            tr().comment_placeholder.clone()
        };
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(3, 16)
                .placeholder(placeholder)
        });
        input.update(cx, |state, cx| state.focus(window, cx));
        let submit = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter {
                secondary: true, ..
            } = event
            {
                this.submit_primary(window, cx);
            }
        });
        let suggestion = self.suggestion_for(&target).filter(|_| !notes);
        let editor = {
            let input = input.clone();
            let images = self.images.clone();
            cx.new(|cx| comment_editor::CommentEditor::new(input, suggestion, images, cx))
        };
        let enter = crate::keymap::chord("secondary-enter", cx);
        self.composer = Some(Composer {
            target,
            input,
            editor,
            resolve: false,
            send_hint: if notes {
                tr().note_hint(&enter).into()
            } else {
                tr().send_hint(&enter).into()
            },
            review_hint: tr().review_hint(&enter).into(),
            note,
            _submit: submit,
        });
        self.rebuild_annotations();
        cx.notify();
    }

    fn suggestion_for(&self, target: &ComposerTarget) -> Option<SharedString> {
        let ComposerTarget::Line(position) = target else {
            return None;
        };
        let review = self.review.as_ref().filter(|r| r.commit.is_none())?;
        let file = &review.files[review.file_index(position.path())?];
        let side = match position.side() {
            DiffSide::Original => Side::Old,
            _ => Side::New,
        };
        let line = file
            .shown_map()
            .locate(side, position.line() as u32)?
            .new_line()?;
        let section = review.patch.get(file.patch.clone())?;
        review_core::new_side_line(section, line).map(|text| SharedString::from(text.to_string()))
    }

    pub fn cancel_composer(&mut self, cx: &mut Context<Self>) {
        self.composer = None;
        self.rebuild_annotations();
        cx.notify();
    }

    pub fn submit_composer(
        &mut self,
        to_review: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.takes_notes() {
            self.save_note(cx);
            return;
        }
        if !self.request_open() {
            return;
        }
        let (Some(composer), Some(ctx), Some(review)) = (
            self.composer.as_ref(),
            self.mr.as_ref(),
            self.review.clone(),
        ) else {
            return;
        };
        let body = composer.input.read(cx).value().trim().to_string();
        if body.is_empty() {
            return;
        }
        let request = match &composer.target {
            ComposerTarget::Reply(id) => PostRequest::Reply(id.clone()),
            ComposerTarget::General => PostRequest::New(None),
            ComposerTarget::Line(_) if review.commit.is_some() => {
                window.push_notification(
                    Notification::error(tr().comment_line_unavailable.clone()),
                    cx,
                );
                return;
            }
            ComposerTarget::Line(position) => {
                let Some(file) = review.file_index(position.path()) else {
                    return;
                };
                let file = &review.files[file];
                let side = match position.side() {
                    DiffSide::Original => Side::Old,
                    _ => Side::New,
                };
                let Some(kind) =
                    file.line_map
                        .locate(side, position.line() as u32)
                        .filter(|&kind| {
                            ctx.kind()
                                .comment_context()
                                .is_none_or(|context| file.line_map.near_change(kind, context))
                        })
                else {
                    window.push_notification(
                        Notification::error(tr().comment_line_unavailable.clone()),
                        cx,
                    );
                    return;
                };
                PostRequest::New(Some(forge::NewPosition {
                    base_sha: ctx.refs.base_sha.clone(),
                    start_sha: ctx.refs.start_sha.clone(),
                    head_sha: ctx.refs.head_sha.clone(),
                    old_path: file.old_path.to_string(),
                    new_path: file.new_path.to_string(),
                    old_line: kind.old_line(),
                    new_line: kind.new_line(),
                }))
            }
        };
        let outgoing = outgoing::Outgoing::new(
            body,
            composer.target.clone(),
            request,
            to_review,
            composer.resolve,
        );
        self.composer = None;
        self.queue_outgoing(outgoing, window, cx);
    }

    pub fn set_resolved(
        &mut self,
        resolve_id: String,
        resolved: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ctx) = self.mr.clone() else {
            return;
        };
        if !self.resolving.insert(resolve_id.clone()) {
            return;
        }
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let id = resolve_id.clone();
            let result = net_runtime::spawn(async move {
                ctx.client
                    .set_resolved(&ctx.project, ctx.request.number, &id, resolved)
                    .await
            })
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.resolving.remove(&resolve_id);
                match result {
                    Ok(_) => this.load_discussions(cx),
                    Err(err) => window.push_notification(
                        Notification::error(err.to_string()).title(tr().resolve_failed.clone()),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn discussions(&self) -> Rc<Vec<DiscussionView>> {
        self.discussions.clone()
    }

    pub fn toggle_tree(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tree_visible
            && (self.tree_focus.contains_focused(window, cx)
                || self.file_search_focused(window, cx))
        {
            self.focus_diff(window, cx);
        }
        self.tree_visible = !self.tree_visible;
        self.tree_toggles += 1;
        self.tree_closing = !self.tree_visible;
        self._tree_close = if self.tree_closing {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(TREE_SLIDE).await;
                let _ = this.update(cx, |this, cx| {
                    this.tree_closing = false;
                    this.overview.hovered = None;
                    cx.notify();
                });
            })
        } else {
            Task::ready(())
        };
        cx.notify();
    }

    pub fn toggle_agent(&mut self, cx: &mut Context<Self>) {
        if settings(cx).agent.enabled && matches!(self.load_state, LoadState::Ready) {
            self.agent.update(cx, |panel, cx| panel.toggle(cx));
        }
    }

    pub fn resize_split(&mut self, ratio: f32, cx: &mut Context<Self>) {
        let (min, max) = SPLIT_RATIO_RANGE;
        let ratio = (ratio.clamp(min, max) * 1000.).round() / 1000.;
        if (ratio - self.split_ratio).abs() < 0.001 {
            return;
        }
        self.split_ratio = ratio;
        self.feed.suppress_next_scroll();
        let generation = SPLIT_RATIO_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(SPLIT_RATIO_SAVE_DELAY).await;
            if SPLIT_RATIO_GENERATION.load(Ordering::Relaxed) == generation {
                cx.update(|cx| update_settings(cx, |s| s.split_ratio = ratio));
            }
        })
        .detach();
        cx.notify();
    }

    pub fn resize_tree(&mut self, width: f32, cx: &mut Context<Self>) {
        let (min, max) = TREE_WIDTH_RANGE;
        let width = width.clamp(min, max).round();
        if (width - self.tree_width).abs() < 0.5 {
            return;
        }
        self.tree_width = width;
        let generation = TREE_WIDTH_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(TREE_WIDTH_SAVE_DELAY).await;
            if TREE_WIDTH_GENERATION.load(Ordering::Relaxed) == generation {
                cx.update(|cx| update_settings(cx, |s| s.tree_width = width));
            }
        })
        .detach();
        cx.notify();
    }

    pub fn comments_count(&self) -> usize {
        self.code_threads.len() + self.general_only.len()
    }

    pub fn has_mr(&self) -> bool {
        self.mr.is_some()
    }

    fn line_commentable(&self, position: &DiffLinePosition) -> bool {
        let Some(context) = self
            .mr
            .as_ref()
            .and_then(|ctx| ctx.kind().comment_context())
        else {
            return true;
        };
        let Some(file) = self
            .review
            .as_ref()
            .and_then(|review| review.files.get(review.file_index(position.path())?))
        else {
            return false;
        };
        let side = match position.side() {
            DiffSide::Original => Side::Old,
            _ => Side::New,
        };
        file.line_map
            .locate(side, position.line() as u32)
            .is_some_and(|kind| file.line_map.near_change(kind, context))
    }

    pub fn focus_tree(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.tree_focus, cx);
    }

    pub fn focus_main(&self, window: &mut Window, cx: &mut App) {
        if self.tree_visible {
            self.focus_tree(window, cx);
        } else {
            self.focus_diff(window, cx);
        }
    }

    fn focus_diff(&self, window: &mut Window, cx: &mut App) {
        let handle = self.diff.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }
}

const FOLD_CONTEXT: usize = 3;

fn context_lines(cx: &App) -> Option<usize> {
    (!settings(cx).show_whole_file).then_some(FOLD_CONTEXT)
}

#[derive(Clone)]
pub(super) enum PostRequest {
    Reply(String),
    New(Option<forge::NewPosition>),
}

impl Focusable for ReviewView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.tree_focus.clone()
    }
}

async fn load_review(
    repo: Repo,
    source: ReviewSource,
    commit: Option<String>,
    client: Option<forge::Client>,
    ignore_whitespace: bool,
    detect_moved: bool,
    cx: &mut AsyncApp,
) -> anyhow::Result<(LoadedReview, Option<MrContext>)> {
    match source {
        ReviewSource::Branches { target, source } => {
            let review = cx
                .background_spawn(async move {
                    let comparison = repo.compare(&target, &source)?;
                    model::build(
                        &repo,
                        comparison,
                        commit.as_deref(),
                        ignore_whitespace,
                        detect_moved,
                    )
                })
                .await?;
            Ok((review, None))
        }
        ReviewSource::WorkingTree { worktree } => {
            let review = cx
                .background_spawn(async move {
                    let wt_repo = match worktree {
                        Some(path) => {
                            let opened = Repo::open(&path)?;
                            let same = opened.root() == path
                                || std::fs::canonicalize(opened.root())
                                    .ok()
                                    .zip(std::fs::canonicalize(&path).ok())
                                    .is_some_and(|(a, b)| a == b);
                            if !same {
                                return Err(git_repo::GitError::NotARepository(path).into());
                            }
                            opened
                        }
                        None => repo,
                    };
                    model::build_working_tree(&wt_repo, ignore_whitespace, detect_moved)
                })
                .await?;
            Ok((review, None))
        }
        ReviewSource::MergeRequest {
            forge: kind,
            project,
            number,
        } => {
            let (not_configured, no_remote) = match kind {
                ForgeKind::GitLab => (&tr().gitlab_not_configured, &tr().no_remote_for_mr),
                ForgeKind::GitHub => (&tr().github_not_configured, &tr().no_remote_for_pr),
            };
            let no_remote = no_remote.to_string();
            let client = client.ok_or_else(|| anyhow!(not_configured.to_string()))?;
            let request = {
                let client = client.clone();
                let project = project.clone();
                net_runtime::spawn(async move { client.request(&project, number).await }).await?
            };
            let diff_refs = request.diff_refs.clone().ok_or_else(|| {
                anyhow!(match kind {
                    ForgeKind::GitLab => tr().mr_not_ready.to_string(),
                    ForgeKind::GitHub => tr().pr_not_ready.to_string(),
                })
            })?;
            let missing_remote = {
                let repo = repo.clone();
                let needed = diff_refs.needed_commits().map(str::to_string);
                let forges = vec![(kind, client.base_url().to_string())];
                let project = project.clone();
                cx.background_spawn(async move {
                    if needed.iter().all(|sha| repo.has_commit(sha)) {
                        Ok(None)
                    } else {
                        model::forge_remote(&repo, &forges, Some(&project))
                            .map(|found| found.remote)
                            .or_else(|| repo.upstream_remote())
                            .map(Some)
                            .ok_or_else(|| anyhow!(no_remote))
                    }
                })
                .await?
            };
            if let Some(remote) = missing_remote {
                let specs = request.refspecs();
                let fetch_repo = repo.clone();
                net_runtime::spawn(async move { fetch_repo.fetch(&remote, &specs).await }).await?;
            }
            let (review, refs) = {
                let repo = repo.clone();
                let request = request.clone();
                cx.background_spawn(async move {
                    let refs = model::resolve_mr_refs(&repo, &diff_refs)?;
                    let comparison = model::comparison_for_mr(&request, &refs);
                    let review = model::build(
                        &repo,
                        comparison,
                        commit.as_deref(),
                        ignore_whitespace,
                        detect_moved,
                    )?;
                    anyhow::Ok((review, refs))
                })
                .await?
            };
            Ok((
                review,
                Some(MrContext {
                    client,
                    project,
                    request,
                    refs,
                }),
            ))
        }
    }
}

#[cfg(test)]
mod fixture;

#[cfg(test)]
#[path = "review_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "scope_tests.rs"]
mod scope_tests;
