use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    num::NonZeroU32,
    ops::Range,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    App, AppContext as _, Context, ElementId, EventEmitter, FocusHandle, Focusable, HighlightStyle,
    ListAlignment, ListOffset, ListState, Pixels, ScrollHandle, SharedString, Size, Subscription,
    Task, Window, WindowId, point, px,
};
use gpui_base::{TextSelection, TextSelectionContentKey, TextSelectionEvent, TextSelectionHandle};
use gpui_component::highlighter::HighlightTheme;
use tree_sitter::Parser;

use super::{
    DiffAnnotations, DiffFile, DiffInlineUnit, DiffLinePosition, DiffLineRange, DiffMode, DiffSide,
    overview::{HEIGHT_EPSILON, OverviewCache, RowHeights, inject_row_hints},
    presentation::{FilePresentation, PresentationOptions},
    selection::SelectionGeometry,
};

const WHOLE_FOLD_MAX_LINES: usize = 40;
const SCOPED_DEFAULT_CONTEXT: usize = 3;
const ENCLOSING_WINDOW_LINES: usize = 10;
const JUMP_TARGET_FRACTION: f32 = 1.0 / 3.0;
const JUMP_TOP_ROWS: f32 = 2.0;
const JUMP_BOTTOM_ROWS: f32 = 1.0;
const JUMP_SETTLE_FRAMES: u8 = 3;
const FLASH_HOLD: Duration = Duration::from_millis(400);
const FLASH_FADE: Duration = Duration::from_millis(1200);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct JumpView {
    pub(crate) top: (usize, f32),
    pub(crate) viewport: f32,
    pub(crate) top_inset: f32,
    pub(crate) bottom_inset: f32,
    pub(crate) settled: bool,
}

#[derive(Clone, Debug)]
struct PendingJump {
    position: DiffLinePosition,
    anchor: ListOffset,
    keep: bool,
    frames: u8,
}

#[derive(Clone, Debug)]
struct HeldLine {
    position: DiffLinePosition,
    anchor: ListOffset,
}

#[derive(Clone, Copy, Debug)]
struct LineFlash {
    file: usize,
    side: DiffSide,
    ix: usize,
    started: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffScopeKind {
    OtherGroup,
    Viewed,
    Mixed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffFileScope {
    runs: Vec<usize>,
    run_labels: HashMap<usize, SharedString>,
    hidden_kind: DiffScopeKind,
}

impl DiffFileScope {
    pub fn new(mut runs: Vec<usize>, hidden_kind: DiffScopeKind) -> Self {
        runs.sort_unstable();
        runs.dedup();
        Self {
            runs,
            run_labels: HashMap::new(),
            hidden_kind,
        }
    }

    pub fn with_run_labels(mut self, run_labels: HashMap<usize, SharedString>) -> Self {
        self.run_labels = run_labels;
        self
    }

    pub fn contains_run(&self, run: usize) -> bool {
        self.runs.binary_search(&run).is_ok()
    }

    pub fn hidden_kind(&self) -> DiffScopeKind {
        self.hidden_kind
    }

    pub fn run_label(&self, run: usize) -> Option<&SharedString> {
        self.run_labels.get(&run)
    }

    fn in_scope_runs(&self, runs: Range<usize>) -> usize {
        self.runs.partition_point(|&run| run < runs.end)
            - self.runs.partition_point(|&run| run < runs.start)
    }

    pub(crate) fn count_hidden_runs_in(&self, document: &DiffFile, pairs: Range<usize>) -> usize {
        let runs = document.change_runs_in(pairs);
        runs.len() - self.in_scope_runs(runs)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum RowChange {
    Unchanged,
    Changed,
    Muted,
}

impl RowChange {
    pub(crate) fn is_changed(self) -> bool {
        !matches!(self, Self::Unchanged)
    }

    pub(crate) fn is_active(self) -> bool {
        matches!(self, Self::Changed)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DisplayRow {
    File(u32),
    Notice(u32),
    Hunk {
        file: u32,
        hunk: u32,
    },
    Fold {
        file: u32,
        start: u32,
        end: u32,
        lines: u32,
    },
    Code {
        file: u32,
        original: Option<NonZeroU32>,
        modified: Option<NonZeroU32>,
        change: RowChange,
    },
}

fn encode_opt(ix: Option<usize>) -> Option<NonZeroU32> {
    ix.and_then(|value| {
        u32::try_from(value)
            .ok()?
            .checked_add(1)
            .and_then(NonZeroU32::new)
    })
}

fn decode_opt(ix: Option<NonZeroU32>) -> Option<usize> {
    ix.map(|value| (value.get() - 1) as usize)
}

impl DisplayRow {
    pub(crate) fn file_row(file: usize) -> Self {
        Self::File(u32::try_from(file).unwrap_or(u32::MAX))
    }

    pub(crate) fn notice_row(file: usize) -> Self {
        Self::Notice(u32::try_from(file).unwrap_or(u32::MAX))
    }

    pub(crate) fn hunk(file: usize, hunk: usize) -> Self {
        Self::Hunk {
            file: u32::try_from(file).unwrap_or(u32::MAX),
            hunk: u32::try_from(hunk).unwrap_or(u32::MAX),
        }
    }

    pub(crate) fn fold(file: usize, pairs: Range<usize>, lines: usize) -> Self {
        Self::Fold {
            file: u32::try_from(file).unwrap_or(u32::MAX),
            start: u32::try_from(pairs.start).unwrap_or(u32::MAX),
            end: u32::try_from(pairs.end).unwrap_or(u32::MAX),
            lines: u32::try_from(lines).unwrap_or(u32::MAX),
        }
    }

    pub(crate) fn code(
        file: usize,
        original: Option<usize>,
        modified: Option<usize>,
        change: RowChange,
    ) -> Self {
        Self::Code {
            file: u32::try_from(file).unwrap_or(u32::MAX),
            original: encode_opt(original),
            modified: encode_opt(modified),
            change,
        }
    }

    pub(crate) fn file(&self) -> usize {
        match self {
            Self::File(file) | Self::Notice(file) => *file as usize,
            Self::Hunk { file, .. } | Self::Fold { file, .. } | Self::Code { file, .. } => {
                *file as usize
            }
        }
    }

    pub(crate) fn original(&self) -> Option<usize> {
        match self {
            Self::Code { original, .. } => decode_opt(*original),
            _ => None,
        }
    }

    pub(crate) fn modified(&self) -> Option<usize> {
        match self {
            Self::Code { modified, .. } => decode_opt(*modified),
            _ => None,
        }
    }

    pub(crate) fn fold_pairs(&self) -> Option<Range<usize>> {
        match self {
            Self::Fold { start, end, .. } => Some(*start as usize..*end as usize),
            _ => None,
        }
    }

    pub(crate) fn fold_lines(&self) -> usize {
        match self {
            Self::Fold { lines, .. } => *lines as usize,
            _ => 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FoldExpansion {
    Up,
    Down,
    All,
}

#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum DiffEvent {
    SelectionStarted(DiffLineRange),
    SelectionChanged(Option<DiffLineRange>),
    SelectionEnded(DiffLineRange),
    FileExpanded(SharedString),
    FileCollapsed(SharedString),
    FoldsChanged,
}

const MAX_ESTIMATED_WRAPS: u64 = 8;
const MAX_CARD_ROWS: f32 = 6.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct WrapLayout {
    pub(crate) soft_wrap: bool,
    pub(crate) char_width: f32,
    pub(crate) reserved: f32,
    pub(crate) split_ratio: f32,
}

pub(crate) fn row_visual_lines(files: &[DiffFile], row: &DisplayRow, cols: [f32; 2]) -> u64 {
    if !matches!(row, DisplayRow::Code { .. }) {
        return 1;
    }
    let file = &files[row.file()];
    let wraps = |side: DiffSide, ix: Option<usize>, cols: f32| -> u64 {
        ix.and_then(|ix| file.lines(side).get(ix))
            .map_or(1, |line| {
                (f64::from(line.cells()) / f64::from(cols.max(1.0))).ceil() as u64
            })
            .clamp(1, MAX_ESTIMATED_WRAPS)
    };
    wraps(DiffSide::Original, row.original(), cols[0]).max(wraps(
        DiffSide::Modified,
        row.modified(),
        cols[1],
    ))
}

pub(crate) fn mean_visual_lines(files: &[DiffFile], rows: &[DisplayRow], cols: [f32; 2]) -> f32 {
    if rows.is_empty() {
        return 1.0;
    }
    let total: u64 = rows
        .iter()
        .map(|row| row_visual_lines(files, row, cols))
        .sum();
    total as f32 / rows.len() as f32
}

pub(crate) fn annotation_row_counts(
    cards: impl IntoIterator<Item = (usize, Option<DiffSide>)>,
    split: bool,
) -> Vec<(usize, u32)> {
    let mut cards: Vec<(usize, u8)> = cards
        .into_iter()
        .map(|(row, side)| {
            let lane = match side {
                Some(DiffSide::Original) => 0,
                Some(DiffSide::Modified) => 1,
                None => 2,
            };
            (row, lane)
        })
        .collect();
    cards.sort_unstable();
    let mut counts: Vec<(usize, u32)> = Vec::new();
    let mut ix = 0;
    while ix < cards.len() {
        let row = cards[ix].0;
        let mut lanes = [0u32; 3];
        while ix < cards.len() && cards[ix].0 == row {
            lanes[usize::from(cards[ix].1)] += 1;
            ix += 1;
        }
        let sides = if split {
            lanes[0].max(lanes[1])
        } else {
            lanes[0] + lanes[1]
        };
        counts.push((row, sides + lanes[2]));
    }
    counts
}

pub(crate) fn annotation_card_height(
    measured: f32,
    line_height: f32,
    known: Option<f32>,
    row_height: f32,
) -> Option<f32> {
    let card = measured - line_height;
    (card >= row_height * 0.5
        && card <= row_height * MAX_CARD_ROWS
        && known.is_none_or(|known| card < known - HEIGHT_EPSILON))
    .then_some(card)
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LayoutKey {
    rem: Pixels,
    font_size: Pixels,
    font_family: SharedString,
    mode: DiffMode,
    line_number: bool,
    marker_lane: bool,
    slot_width: Pixels,
    soft_wrap: bool,
    split_ratio: Option<f32>,
}

impl LayoutKey {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        rem: Pixels,
        font_size: Pixels,
        font_family: SharedString,
        mode: DiffMode,
        line_number: bool,
        marker_lane: bool,
        slot_width: Pixels,
        soft_wrap: bool,
        split_ratio: Option<f32>,
    ) -> Self {
        Self {
            rem,
            font_size,
            font_family,
            mode,
            line_number,
            marker_lane,
            slot_width,
            soft_wrap,
            split_ratio,
        }
    }
}

#[derive(Default)]
pub(crate) struct FileRows {
    pub(crate) original: Vec<Option<usize>>,
    pub(crate) modified: Vec<Option<usize>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum SelectedLines {
    Side {
        file: usize,
        side: DiffSide,
        lines: Range<usize>,
    },
    Patch {
        file: usize,
        patch: Range<usize>,
    },
}

impl SelectedLines {
    pub(crate) fn contains(
        &self,
        files: &[DiffFile],
        file: usize,
        side: DiffSide,
        ix: usize,
    ) -> bool {
        match self {
            Self::Side {
                file: selected,
                side: selected_side,
                lines,
            } => {
                *selected == file
                    && *selected_side == side
                    && lines.contains(&files[file].line_number(side, ix))
            }
            Self::Patch {
                file: selected,
                patch,
            } => *selected == file && patch.contains(&files[file].patch_ix(side, ix)),
        }
    }
}

pub(crate) type ResolvedFileStyles = Arc<Vec<Option<HighlightStyle>>>;
pub(crate) type ResolvedStylesList = Rc<Vec<Option<ResolvedFileStyles>>>;

pub struct DiffState {
    files: Rc<Vec<DiffFile>>,
    scopes: Rc<Vec<Option<DiffFileScope>>>,
    digits: usize,
    file_ixs: HashMap<SharedString, usize>,
    mode: DiffMode,
    context_lines: Option<usize>,
    expansion_lines: usize,
    min_collapsed_lines: usize,
    expanded: Vec<Vec<Range<usize>>>,
    collapsed: HashSet<SharedString>,
    file_rows: Vec<FileRows>,
    header_rows: Vec<usize>,
    rows: Rc<Vec<DisplayRow>>,
    rows_generation: u64,
    row_heights: RowHeights,
    wrap_layout: WrapLayout,
    annotation_rows: Vec<(usize, u32)>,
    visible_rows: Vec<(usize, f32)>,
    annotations_rendered: bool,
    annotation_hints_pending: bool,
    card_height: Option<f32>,
    card_font: Option<(Pixels, Pixels, SharedString)>,
    overview_cache: Rc<RefCell<OverviewCache>>,
    change_rows: Vec<usize>,
    list: ListState,
    horizontal_scroll: ScrollHandle,
    focus: FocusHandle,
    selection: TextSelectionHandle,
    geometry: Rc<RefCell<SelectionGeometry>>,
    selected_lines: Option<DiffLineRange>,
    selection_anchor: Option<DiffLinePosition>,
    selection_cursor: Option<DiffLinePosition>,
    selecting: bool,
    presentation_options: PresentationOptions,
    presentations: Rc<Vec<Option<Arc<FilePresentation>>>>,
    resolved_theme: Option<Arc<HighlightTheme>>,
    resolved_styles: ResolvedStylesList,
    needs_style_resolve: bool,
    viewport: Size<Pixels>,
    layout: Option<LayoutKey>,
    content_width: Pixels,
    row_height: Option<Pixels>,
    rows_settled: bool,
    jump_inset: f32,
    pending_jump: Option<PendingJump>,
    held_line: Option<HeldLine>,
    hinted_width: Option<Pixels>,
    last_annotations: DiffAnnotations,
    window: Option<WindowId>,
    presentation_generation: usize,
    preparing: Option<usize>,
    _presentation: Task<()>,
    flash: Option<LineFlash>,
    _flash: Task<()>,
    _selection_subscription: Subscription,
}

impl EventEmitter<DiffEvent> for DiffState {}

impl Focusable for DiffState {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl DiffState {
    pub fn new(files: impl IntoIterator<Item = DiffFile>, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle().tab_stop(true);
        let selection = TextSelectionHandle::new("", cx);
        let geometry = Rc::new(RefCell::new(SelectionGeometry::default()));
        let weak = cx.entity().downgrade();
        selection.resolve_content_key_with(
            {
                let weak = weak.clone();
                let geometry = geometry.clone();
                move |point, cx| {
                    let state = weak.upgrade()?;
                    let snapshot = state.read(cx).selection.snapshot(cx);
                    let entity = Some(state.read(cx).selection.entity_id());
                    let snapshot =
                        snapshot.filter(|snapshot| snapshot.anchor().entity_id() == entity);
                    let side = snapshot
                        .and_then(|snapshot| snapshot.anchor().content_key())
                        .map(|key| decode_key(key.value()).1);
                    geometry
                        .borrow()
                        .key_at(point, side)
                        .map(TextSelectionContentKey::new)
                        .or_else(|| {
                            snapshot
                                .filter(|snapshot| snapshot.cursor().entity_id() == entity)
                                .and_then(|snapshot| snapshot.cursor().content_key())
                        })
                }
            },
            cx,
        );
        selection.copy_with(
            {
                let weak = weak.clone();
                move |cx| {
                    weak.upgrade()
                        .map_or_else(String::new, |state| state.read(cx).selected_text(cx))
                }
            },
            cx,
        );
        selection.focus_with(
            {
                let focus = focus.clone();
                move |window, cx| window.focus(&focus, cx)
            },
            cx,
        );
        let _selection_subscription = selection.subscribe(
            move |event, cx| {
                let _ = weak.update(cx, |state, cx| {
                    match event {
                        TextSelectionEvent::SelectionChanged(snapshot)
                            if !state.selection.has_local_selection(cx) && snapshot.is_some() =>
                        {
                            let changed = state.selected_lines.take().is_some();
                            state.selection_anchor = None;
                            state.selection_cursor = None;
                            if changed {
                                cx.emit(DiffEvent::SelectionChanged(None));
                            }
                        }
                        TextSelectionEvent::Cleared
                            if !state.selection.has_local_selection(cx)
                                && state.selected_lines.take().is_some() =>
                        {
                            cx.emit(DiffEvent::SelectionChanged(None));
                        }
                        _ => {}
                    }
                    cx.notify();
                });
            },
            cx,
        );
        let files: Vec<DiffFile> = files.into_iter().collect();
        let scopes = Rc::new(vec![None; files.len()]);
        let digits = max_line_digits(&files);
        let expanded = vec![Vec::new(); files.len()];
        let presentations = Rc::new(vec![None; files.len()]);
        let resolved_styles = Rc::new(vec![None; files.len()]);
        let file_ixs = file_ixs(&files);
        let mut state = Self {
            files: Rc::new(files),
            scopes,
            digits,
            file_ixs,
            mode: DiffMode::Unified,
            context_lines: Some(3),
            expansion_lines: 20,
            min_collapsed_lines: 2,
            expanded,
            collapsed: HashSet::new(),
            file_rows: Vec::new(),
            header_rows: Vec::new(),
            rows: Rc::default(),
            rows_generation: 0,
            row_heights: RowHeights::default(),
            wrap_layout: WrapLayout::default(),
            annotation_rows: Vec::new(),
            visible_rows: Vec::new(),
            annotations_rendered: false,
            annotation_hints_pending: false,
            card_height: None,
            card_font: None,
            overview_cache: Rc::new(RefCell::new(OverviewCache::default())),
            change_rows: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(0.)),
            horizontal_scroll: ScrollHandle::new(),
            focus,
            selection,
            geometry,
            selected_lines: None,
            selection_anchor: None,
            selection_cursor: None,
            selecting: false,
            presentation_options: PresentationOptions {
                inline_unit: Some(DiffInlineUnit::Word),
                inline_max_line_length: 1000,
                syntax_max_line_length: 1000,
            },
            presentations,
            resolved_theme: None,
            resolved_styles,
            needs_style_resolve: false,
            viewport: Size::default(),
            layout: None,
            content_width: px(0.),
            row_height: None,
            rows_settled: false,
            jump_inset: 0.0,
            pending_jump: None,
            held_line: None,
            hinted_width: None,
            last_annotations: DiffAnnotations::default(),
            window: None,
            presentation_generation: 0,
            preparing: None,
            _presentation: Task::ready(()),
            flash: None,
            _flash: Task::ready(()),
            _selection_subscription,
        };
        state.rebuild(true);
        state
    }

    pub fn with_mode(mut self, mode: DiffMode) -> Self {
        self.mode = mode;
        self.rebuild(true);
        self
    }

    pub fn with_context_lines(mut self, lines: Option<usize>) -> Self {
        self.context_lines = lines;
        self.rebuild(true);
        self
    }

    pub fn with_expansion_lines(mut self, lines: usize) -> Self {
        self.expansion_lines = lines.max(1);
        self
    }

    pub fn with_min_collapsed_lines(mut self, lines: usize) -> Self {
        self.min_collapsed_lines = lines.max(1);
        self.rebuild(true);
        self
    }

    pub fn with_inline_unit(mut self, unit: Option<DiffInlineUnit>) -> Self {
        self.presentation_options.inline_unit = unit;
        self.reset_presentation();
        self
    }

    pub fn with_inline_max_line_length(mut self, length: usize) -> Self {
        self.presentation_options.inline_max_line_length = length;
        self.reset_presentation();
        self
    }

    pub fn with_syntax_max_line_length(mut self, length: usize) -> Self {
        self.presentation_options.syntax_max_line_length = length;
        self.reset_presentation();
        self
    }

    pub fn set_expansion_lines(&mut self, lines: usize, cx: &mut Context<Self>) {
        let lines = lines.max(1);
        if self.expansion_lines == lines {
            return;
        }
        self.expansion_lines = lines;
        cx.notify();
    }

    pub fn set_min_collapsed_lines(&mut self, lines: usize, cx: &mut Context<Self>) {
        let lines = lines.max(1);
        if self.min_collapsed_lines == lines {
            return;
        }
        self.min_collapsed_lines = lines;
        self.rebuild_at_anchor();
        cx.notify();
    }

    pub fn set_inline_unit(&mut self, unit: Option<DiffInlineUnit>, cx: &mut Context<Self>) {
        if self.presentation_options.inline_unit == unit {
            return;
        }
        self.presentation_options.inline_unit = unit;
        self.reset_presentation();
        self.ensure_presentation(cx);
        cx.notify();
    }

    pub fn set_inline_max_line_length(&mut self, length: usize, cx: &mut Context<Self>) {
        if self.presentation_options.inline_max_line_length == length {
            return;
        }
        self.presentation_options.inline_max_line_length = length;
        self.reset_presentation();
        self.ensure_presentation(cx);
        cx.notify();
    }

    pub fn set_syntax_max_line_length(&mut self, length: usize, cx: &mut Context<Self>) {
        if self.presentation_options.syntax_max_line_length == length {
            return;
        }
        self.presentation_options.syntax_max_line_length = length;
        self.reset_presentation();
        self.ensure_presentation(cx);
        cx.notify();
    }

    pub fn files(&self) -> &[DiffFile] {
        &self.files
    }

    pub fn mode(&self) -> DiffMode {
        self.mode
    }

    pub fn context_lines(&self) -> Option<usize> {
        self.context_lines
    }

    pub fn expansion_lines(&self) -> usize {
        self.expansion_lines
    }

    pub fn min_collapsed_lines(&self) -> usize {
        self.min_collapsed_lines
    }

    pub fn inline_unit(&self) -> Option<DiffInlineUnit> {
        self.presentation_options.inline_unit
    }

    pub fn inline_max_line_length(&self) -> usize {
        self.presentation_options.inline_max_line_length
    }

    pub fn syntax_max_line_length(&self) -> usize {
        self.presentation_options.syntax_max_line_length
    }

    pub fn selected_lines(&self) -> Option<DiffLineRange> {
        self.selected_lines.clone()
    }

    pub fn selected_source_range(&self, cx: &App) -> Option<DiffLineRange> {
        let (file, side, range) = super::selection::selected_source_range(&self.selection, cx)?;
        self.source_range_to_line_range(file, side, range)
    }

    pub fn is_file_collapsed(&self, path: &str) -> bool {
        self.collapsed.contains(path)
    }

    pub fn has_expanded_folds(&self) -> bool {
        self.expanded.iter().any(|ranges| !ranges.is_empty())
    }

    pub fn is_line_in_scope(&self, position: &DiffLinePosition) -> bool {
        is_line_in_scope_in_files(&self.files, &self.file_ixs, &self.scopes, position)
    }

    pub fn file_scope(&self, file: usize) -> Option<&DiffFileScope> {
        self.scopes.get(file).and_then(Option::as_ref)
    }

    pub(crate) fn digits(&self) -> usize {
        self.digits
    }

    pub(crate) fn files_rc(&self) -> Rc<Vec<DiffFile>> {
        self.files.clone()
    }

    pub(crate) fn scopes_rc(&self) -> Rc<Vec<Option<DiffFileScope>>> {
        self.scopes.clone()
    }

    pub(crate) fn scopes(&self) -> &[Option<DiffFileScope>] {
        &self.scopes
    }

    pub(crate) fn presentations_rc(&self) -> Rc<Vec<Option<Arc<FilePresentation>>>> {
        self.presentations.clone()
    }

    pub(crate) fn resolved_styles_rc(&self) -> ResolvedStylesList {
        self.resolved_styles.clone()
    }

    pub(crate) fn rows(&self) -> &Rc<Vec<DisplayRow>> {
        &self.rows
    }

    pub(crate) fn rows_generation(&self) -> u64 {
        self.rows_generation
    }

    pub(crate) fn row_heights(&self) -> &RowHeights {
        &self.row_heights
    }

    fn collect_visible_rows(&mut self) {
        let mut visible = std::mem::take(&mut self.visible_rows);
        visible.clear();
        let count = self.row_heights.len().min(self.list.item_count());
        let bottom = self.list.viewport_bounds().bottom();
        let mut ix = self.list.logical_scroll_top().item_ix;
        while ix < count {
            let Some(bounds) = self.list.bounds_for_item(ix) else {
                break;
            };
            if bounds.top() >= bottom {
                break;
            }
            visible.push((ix, f32::from(bounds.size.height)));
            ix += 1;
        }
        self.visible_rows = visible;
    }

    pub(crate) fn record_row_heights(&mut self, apply_pending: bool) -> bool {
        self.rows_settled = true;
        self.collect_visible_rows();
        let visible = std::mem::take(&mut self.visible_rows);
        let cols = self.wrap_cols();
        let row_height = self.row_height.map(f32::from);
        let mut learned = false;
        for &(ix, height) in &visible {
            self.row_heights.record(ix, height);
            if let Some(row_height) = row_height
                && self.annotation_count(ix) == 1
            {
                let lines = row_visual_lines(&self.files, &self.rows[ix], cols);
                if let Some(card) = annotation_card_height(
                    height,
                    row_height * lines as f32,
                    self.card_height,
                    row_height,
                ) {
                    self.card_height = Some(card);
                    learned = true;
                }
            }
        }
        self.visible_rows = visible;
        if learned {
            self.annotation_hints_pending = true;
        }
        if apply_pending && self.annotation_hints_pending {
            self.annotation_hints_pending = false;
            self.apply_annotation_hints(&[]);
            return true;
        }
        false
    }

    fn annotation_count(&self, row: usize) -> u32 {
        self.annotation_rows
            .binary_search_by_key(&row, |&(row, _)| row)
            .map_or(0, |ix| self.annotation_rows[ix].1)
    }

    fn collect_annotation_rows(&mut self) {
        self.annotation_rows = if self.annotations_rendered {
            let cards = self
                .last_annotations
                .items()
                .iter()
                .filter_map(|annotation| match annotation.position() {
                    Some(position) => self
                        .source_row(position)
                        .filter(|&row| matches!(self.rows.get(row), Some(DisplayRow::Code { .. })))
                        .map(|row| (row, Some(position.side()))),
                    None => self
                        .file_ix(annotation.path())
                        .and_then(|file| self.header_rows.get(file).copied())
                        .map(|row| (row, None)),
                });
            annotation_row_counts(cards, self.mode == DiffMode::Split)
        } else {
            Vec::new()
        };
    }

    fn apply_annotation_hints(&mut self, cleared: &[usize]) {
        let Some(row_height) = self.row_height else {
            return;
        };
        if self.hinted_width != Some(self.list.viewport_bounds().size.width)
            || self.rows.len() != self.list.item_count()
        {
            return;
        }
        let row_height = f32::from(row_height);
        let card = self.card_height.unwrap_or(row_height * 3.0);
        let cols = self.wrap_cols();
        let anchor = self.list.logical_scroll_top().item_ix;
        let mut groups: Vec<(f32, Vec<usize>)> = Vec::new();
        let targets = self.annotation_rows.iter().copied().chain(
            cleared
                .iter()
                .filter(|&&row| self.annotation_count(row) == 0)
                .map(|&row| (row, 0)),
        );
        for (row, count) in targets {
            if row == anchor || row >= self.rows.len() || self.row_heights.is_measured(row) {
                continue;
            }
            let lines = row_visual_lines(&self.files, &self.rows[row], cols);
            let hint = row_height * lines as f32 + card * count as f32;
            if (self.row_heights.height(row) - hint).abs() < HEIGHT_EPSILON {
                continue;
            }
            match groups
                .iter_mut()
                .find(|(value, _)| (*value - hint).abs() < HEIGHT_EPSILON)
            {
                Some((_, rows)) => rows.push(row),
                None => groups.push((hint, vec![row])),
            }
        }
        inject_row_hints(&self.list, &mut self.row_heights, &groups);
    }

    pub(crate) fn file_rows(&self) -> &[FileRows] {
        &self.file_rows
    }

    pub(crate) fn header_rows(&self) -> &[usize] {
        &self.header_rows
    }

    pub(crate) fn file_ixs(&self) -> &HashMap<SharedString, usize> {
        &self.file_ixs
    }

    pub(crate) fn collapsed(&self) -> &HashSet<SharedString> {
        &self.collapsed
    }

    pub(crate) fn overview_cache(&self) -> &Rc<RefCell<OverviewCache>> {
        &self.overview_cache
    }

    pub(crate) fn list(&self) -> &ListState {
        &self.list
    }

    pub(crate) fn horizontal_scroll(&self) -> &ScrollHandle {
        &self.horizontal_scroll
    }

    pub(crate) fn selection(&self) -> &TextSelectionHandle {
        &self.selection
    }

    pub(crate) fn geometry(&self) -> &Rc<RefCell<SelectionGeometry>> {
        &self.geometry
    }

    pub(crate) fn viewport(&self) -> Size<Pixels> {
        self.viewport
    }

    pub(crate) fn content_width(&self) -> Pixels {
        self.content_width
    }

    pub(crate) fn set_content_width(&mut self, width: Pixels) {
        self.content_width = width;
    }

    pub(crate) fn record_paint(&mut self, viewport: Size<Pixels>, painted_width: Pixels) -> bool {
        let wider = f32::from(painted_width) - f32::from(self.content_width) >= 0.5;
        if wider {
            self.content_width = painted_width;
        }
        let resized = (f32::from(viewport.width) - f32::from(self.viewport.width)).abs() >= 0.5
            || (f32::from(viewport.height) - f32::from(self.viewport.height)).abs() >= 0.5;
        if resized {
            self.viewport = viewport;
        }
        wider || resized
    }

    pub fn set_files(&mut self, files: impl IntoIterator<Item = DiffFile>, cx: &mut Context<Self>) {
        self.set_files_with_scopes(files.into_iter().map(|file| (file, None)), cx);
    }

    pub fn set_files_with_scopes(
        &mut self,
        files: impl IntoIterator<Item = (DiffFile, Option<DiffFileScope>)>,
        cx: &mut Context<Self>,
    ) {
        if let Some(window) = self.window
            && self.selection_is_local(cx)
        {
            TextSelection::clear_for_window(window, cx);
        }
        let mut new_files = Vec::new();
        let mut new_scopes = Vec::new();
        for (file, scope) in files {
            new_files.push(file);
            new_scopes.push(scope);
        }
        let mut preserved_presentations = vec![None; new_files.len()];
        let mut preserved_styles = vec![None; new_files.len()];
        let mut all_presentations_ready = true;
        for (new_ix, file) in new_files.iter().enumerate() {
            let matched = self
                .file_ixs
                .get(file.path())
                .copied()
                .filter(|&old_ix| self.files[old_ix].ptr_eq(file));
            if let Some(old_ix) = matched
                && let Some(pres) = self.presentations.get(old_ix).and_then(Option::as_ref)
            {
                preserved_presentations[new_ix] = Some(pres.clone());
                preserved_styles[new_ix] = self
                    .resolved_styles
                    .get(old_ix)
                    .and_then(Option::as_ref)
                    .cloned();
            } else {
                all_presentations_ready = false;
            }
        }
        self.digits = max_line_digits(&new_files);
        self.file_ixs = file_ixs(&new_files);
        self.files = Rc::new(new_files);
        self.scopes = Rc::new(new_scopes);
        self.collapsed
            .retain(|path| self.file_ixs.contains_key(path));
        let had_expanded = self.has_expanded_folds();
        self.expanded = vec![Vec::new(); self.files.len()];
        self.presentations = Rc::new(preserved_presentations);
        self.resolved_styles = Rc::new(preserved_styles);
        self.needs_style_resolve = self
            .presentations
            .iter()
            .zip(self.resolved_styles.iter())
            .any(|(pres, style)| pres.is_some() && style.is_none());
        self.presentation_generation += 1;
        self.preparing = None;
        self._presentation = Task::ready(());
        self.flash = None;
        self._flash = Task::ready(());
        self.pending_jump = None;
        self.held_line = None;
        self.layout = None;
        self.last_annotations = DiffAnnotations::default();
        self.selection.set_local_selection(false, cx);
        self.selection.set_fallback_copy_text("", cx);
        self.selected_lines = None;
        self.selection_anchor = None;
        self.selection_cursor = None;
        self.selecting = false;
        self.geometry.borrow_mut().clear();
        self.rebuild(true);
        self.horizontal_scroll.set_offset(point(px(0.), px(0.)));
        if !all_presentations_ready {
            self.ensure_presentation(cx);
        }
        if had_expanded {
            cx.emit(DiffEvent::FoldsChanged);
        }
        cx.notify();
    }

    pub fn set_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        if self.mode == mode {
            return;
        }
        self.held_line = None;
        self.mode = mode;
        let top = self.list.logical_scroll_top();
        let at_top = top.item_ix == 0 && top.offset_in_item <= px(0.);
        self.rebuild_at_anchor();
        if at_top {
            self.list.scroll_to(ListOffset {
                item_ix: 0,
                offset_in_item: px(0.),
            });
        }
        self.horizontal_scroll.set_offset(point(px(0.), px(0.)));
        cx.notify();
    }

    pub fn set_context_lines(&mut self, lines: Option<usize>, cx: &mut Context<Self>) {
        if self.context_lines == lines {
            return;
        }
        self.held_line = None;
        let had_expanded = self.has_expanded_folds();
        self.context_lines = lines;
        self.expanded.iter_mut().for_each(Vec::clear);
        self.rebuild_at_anchor();
        if had_expanded {
            cx.emit(DiffEvent::FoldsChanged);
        }
        cx.notify();
    }

    pub fn expand_unchanged(&mut self, cx: &mut Context<Self>) {
        self.held_line = None;
        let had_expanded = self.has_expanded_folds();
        for (expanded, file) in self.expanded.iter_mut().zip(self.files.iter()) {
            expanded.clear();
            if !file.pairs().is_empty() {
                expanded.push(0..file.pairs().len());
            }
        }
        self.rebuild_at_anchor();
        if self.has_expanded_folds() != had_expanded {
            cx.emit(DiffEvent::FoldsChanged);
        }
        cx.notify();
    }

    pub fn collapse_unchanged(&mut self, cx: &mut Context<Self>) {
        self.held_line = None;
        let had_expanded = self.has_expanded_folds();
        self.expanded.iter_mut().for_each(Vec::clear);
        self.rebuild_at_anchor();
        if had_expanded {
            cx.emit(DiffEvent::FoldsChanged);
        }
        cx.notify();
    }

    pub fn set_files_collapsed(
        &mut self,
        paths: impl IntoIterator<Item = SharedString>,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        for path in paths {
            let Some(ix) = self.file_ix(&path) else {
                continue;
            };
            let path = self.files[ix].path().clone();
            changed |= if collapsed {
                self.collapsed.insert(path)
            } else {
                self.collapsed.remove(&path)
            };
        }
        if changed {
            self.held_line = None;
            self.rebuild_at_anchor();
            cx.notify();
        }
    }

    pub fn set_all_files_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        let paths: Vec<SharedString> = self.files.iter().map(|file| file.path().clone()).collect();
        self.set_files_collapsed(paths, collapsed, cx);
    }

    pub fn set_file_collapsed(&mut self, path: &str, collapsed: bool, cx: &mut Context<Self>) {
        let Some(file) = self.file_ix(path) else {
            return;
        };
        let path = self.files[file].path().clone();
        let changed = if collapsed {
            self.collapsed.insert(path)
        } else {
            self.collapsed.remove(&path)
        };
        if changed {
            self.held_line = None;
            self.rebuild_at_anchor();
            cx.notify();
        }
    }

    pub fn set_selected_lines(&mut self, range: Option<DiffLineRange>, cx: &mut Context<Self>) {
        let range = range.and_then(|range| self.clip_range(&range));
        if self.selected_lines == range {
            return;
        }
        self.selection_anchor = range.as_ref().map(DiffLineRange::start_position);
        self.selection_cursor = range.as_ref().map(DiffLineRange::end_position);
        self.selection.set_local_selection(range.is_some(), cx);
        self.selected_lines = range;
        cx.notify();
    }

    pub fn selected_text(&self, cx: &App) -> String {
        if self.selection.has_local_selection(cx)
            && let Some(selected) = self.selected_span()
        {
            return match selected {
                SelectedLines::Side { file, side, lines } => {
                    self.files[file].text_for_lines(side, lines.start, lines.end - 1)
                }
                SelectedLines::Patch { file, patch } => {
                    let file = &self.files[file];
                    let mut text = String::new();
                    for line in &file.patch_lines()[patch] {
                        let (side, ix) = match line.line(DiffSide::Modified) {
                            Some(ix) => (DiffSide::Modified, ix),
                            None => (
                                DiffSide::Original,
                                line.line(DiffSide::Original).unwrap_or(0),
                            ),
                        };
                        if !text.is_empty() && !text.ends_with('\n') {
                            text.push('\n');
                        }
                        text.push_str(&file.source(side)[file.lines(side)[ix].source()]);
                    }
                    text
                }
            };
        }
        let Some((file, side, range)) =
            super::selection::selected_source_range(&self.selection, cx)
        else {
            return String::new();
        };
        self.files
            .get(file)
            .and_then(|file| file.source(side).get(range))
            .unwrap_or("")
            .to_owned()
    }

    pub fn scroll_to_line(&mut self, position: DiffLinePosition, cx: &mut Context<Self>) {
        self.go_to_line(position, None, cx);
    }

    pub fn jump_to_line(&mut self, position: DiffLinePosition, cx: &mut Context<Self>) {
        self.go_to_line(position.clone(), Some(position), cx);
    }

    fn go_to_line(
        &mut self,
        position: DiffLinePosition,
        flash: Option<DiffLinePosition>,
        cx: &mut Context<Self>,
    ) {
        if self.line_index(&position).is_none() {
            return;
        }
        let uncollapsed = self.collapsed.remove(position.path().as_str());
        if uncollapsed {
            self.rebuild_at_anchor();
        }
        let had_expanded = self.has_expanded_folds();
        if self.expand_line(&position).is_some() {
            match flash {
                Some(flash) => {
                    if flash != position {
                        self.expand_line(&flash);
                    }
                    self.reveal_near(&flash);
                    self.flash_line(&flash, cx);
                }
                None => self.reveal_line(&position),
            }
            if self.has_expanded_folds() != had_expanded {
                cx.emit(DiffEvent::FoldsChanged);
            }
            cx.notify();
        } else if uncollapsed {
            cx.notify();
        }
    }

    pub(crate) fn line_flash(&self, reduce_motion: bool) -> Option<(usize, DiffSide, usize, f32)> {
        let flash = self.flash?;
        let alpha = flash_alpha(flash.started.elapsed(), reduce_motion)?;
        Some((flash.file, flash.side, flash.ix, alpha))
    }

    pub(crate) fn set_jump_inset(&mut self, inset: Pixels) {
        self.jump_inset = f32::from(inset).max(0.0);
    }

    pub(crate) fn held_row(&mut self) -> Option<usize> {
        let held = self.held_line.take()?;
        if self.jump_inset <= 0.0 || self.list.logical_scroll_top() != held.anchor {
            return None;
        }
        let row = self.source_row(&held.position)?;
        self.held_line = Some(held);
        Some(row)
    }

    pub(crate) fn keep_held_line(&mut self, row: usize) {
        let in_place = self.list.bounds_for_item(row).is_some_and(|bounds| {
            let y = f32::from(bounds.top() - self.list.viewport_bounds().top());
            let gap = y - self.jump_inset;
            gap.abs() < 1.0 || (gap > 0.0 && self.shows_the_end())
        });
        let anchor = self.list.logical_scroll_top();
        self.held_line = self
            .held_line
            .take()
            .filter(|_| in_place)
            .map(|held| HeldLine { anchor, ..held });
    }

    pub(crate) fn settle_jump(&mut self) -> bool {
        let Some(mut jump) = self.pending_jump.take() else {
            return false;
        };
        if self.list.logical_scroll_top() != jump.anchor {
            return false;
        }
        let Some(row) = self.source_row(&jump.position) else {
            return false;
        };
        let view = JumpView {
            settled: false,
            ..self.jump_view()
        };
        jump.frames = jump.frames.saturating_sub(1);
        if view.viewport <= 0.0 {
            if jump.frames > 0 {
                self.pending_jump = Some(jump);
            }
            return false;
        }
        let height = |ix| self.row_heights.height(ix);
        let Some(goal) = jump_goal(height, row, view) else {
            return false;
        };
        if let Some(bounds) = self.list.bounds_for_item(row) {
            let y = f32::from(bounds.top() - self.list.viewport_bounds().top());
            let shown = y >= view.top_inset
                && y + f32::from(bounds.size.height) <= view.viewport - view.bottom_inset;
            let line = self.row_height.map_or(1.0, f32::from);
            if shown && (jump.keep || (y - goal).abs() < line) {
                return false;
            }
        }
        let (item_ix, offset) = place_at(height, row, goal);
        let anchor = ListOffset {
            item_ix,
            offset_in_item: px(offset),
        };
        self.list.scroll_to(anchor);
        if jump.frames > 0 {
            self.pending_jump = Some(PendingJump {
                anchor,
                keep: false,
                ..jump
            });
        }
        true
    }

    pub(crate) fn flash_fading(&self) -> bool {
        self.flash
            .is_some_and(|flash| flash.started.elapsed() > FLASH_HOLD)
    }

    fn flash_line(&mut self, position: &DiffLinePosition, cx: &mut Context<Self>) {
        let (Some(file), Some(ix)) = (self.file_ix(position.path()), self.line_index(position))
        else {
            return;
        };
        self.flash = Some(LineFlash {
            file,
            side: position.side(),
            ix,
            started: Instant::now(),
        });
        self._flash = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FLASH_HOLD).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                return;
            }
            cx.background_executor().timer(FLASH_FADE).await;
            let _ = this.update(cx, |state, cx| {
                state.flash = None;
                cx.notify();
            });
        });
    }

    pub fn has_line(&self, position: &DiffLinePosition) -> bool {
        has_line_in_files(&self.files, &self.file_ixs, position)
    }

    pub fn scroll_to_file(&mut self, path: &str, cx: &mut Context<Self>) {
        let Some(item_ix) = self
            .file_ix(path)
            .and_then(|file| self.header_rows.get(file).copied())
        else {
            return;
        };
        self.held_line = None;
        self.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(0.),
        });
        cx.notify();
    }

    pub fn next_change(&mut self, cx: &mut Context<Self>) {
        self.move_change(true, cx);
    }

    pub fn previous_change(&mut self, cx: &mut Context<Self>) {
        self.move_change(false, cx);
    }

    pub(crate) fn expand_fold(
        &mut self,
        file: usize,
        pairs: Range<usize>,
        expansion: FoldExpansion,
        cx: &mut Context<Self>,
    ) {
        self.held_line = None;
        let had_expanded = self.has_expanded_folds();
        let revealed = expand_fold_range(pairs, expansion, self.expansion_lines);
        if let Some(expanded) = self.expanded.get_mut(file) {
            expanded.push(revealed);
            self.rebuild_at_anchor();
            if !had_expanded {
                cx.emit(DiffEvent::FoldsChanged);
            }
            cx.notify();
        }
    }

    pub(crate) fn reveal_enclosing_header(
        &mut self,
        file: usize,
        pairs: Range<usize>,
        side: DiffSide,
        target_pair: usize,
        header_pair: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(document) = self.files.get(file) else {
            return;
        };
        let position_of = |pair_ix: usize| {
            let pair = document.pairs().get(pair_ix)?;
            let on_side = match side {
                DiffSide::Original => pair.original(),
                DiffSide::Modified => pair.modified(),
            };
            let (side, ix) = on_side
                .map(|ix| (side, ix))
                .or_else(|| pair.modified().map(|ix| (DiffSide::Modified, ix)))
                .or_else(|| pair.original().map(|ix| (DiffSide::Original, ix)))?;
            Some(self.position(file, side, ix))
        };
        let (Some(target), Some(header)) = (position_of(target_pair), position_of(header_pair))
        else {
            return;
        };
        let Some(revealed) = enclosing_reveal_range(pairs, target_pair, header_pair) else {
            self.go_to_line(target, Some(header), cx);
            return;
        };
        let had_expanded = self.has_expanded_folds();
        let Some(expanded) = self.expanded.get_mut(file) else {
            return;
        };
        expanded.push(revealed);
        self.rebuild_at_anchor();
        self.reveal_near(&header);
        self.flash_line(&header, cx);
        if !had_expanded {
            cx.emit(DiffEvent::FoldsChanged);
        }
        cx.notify();
    }

    pub(crate) fn toggle_file_collapsed(&mut self, file: usize, cx: &mut Context<Self>) {
        let path = self.files[file].path().clone();
        let collapsed = !self.collapsed.contains(&path);
        self.set_file_collapsed(&path, collapsed, cx);
        cx.emit(if collapsed {
            DiffEvent::FileCollapsed(path)
        } else {
            DiffEvent::FileExpanded(path)
        });
    }

    pub(crate) fn begin_line_selection(
        &mut self,
        position: DiffLinePosition,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.line_index(&position).is_none() {
            return;
        }
        let anchor = self
            .selection_anchor
            .clone()
            .filter(|anchor| extend && self.can_extend(anchor, &position))
            .unwrap_or_else(|| position.clone());
        TextSelection::clear(window, cx);
        window.focus(&self.focus, cx);
        self.selecting = true;
        cx.emit(DiffEvent::SelectionStarted(range_between(
            &anchor, &position,
        )));
        self.select_user_range(anchor, position, cx);
    }

    pub(crate) fn drag_line_selection(
        &mut self,
        position: DiffLinePosition,
        cx: &mut Context<Self>,
    ) {
        let Some(anchor) = self.selection_anchor.clone() else {
            return;
        };
        if !self.selecting
            || !self.can_extend(&anchor, &position)
            || self.selection_cursor.as_ref() == Some(&position)
            || self.line_index(&position).is_none()
        {
            return;
        }
        self.select_user_range(anchor, position, cx);
    }

    fn can_extend(&self, anchor: &DiffLinePosition, position: &DiffLinePosition) -> bool {
        anchor.path() == position.path()
            && (anchor.side() == position.side() || self.mode == DiffMode::Unified)
    }

    pub(crate) fn end_line_selection(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.selecting) {
            return;
        }
        if let Some(range) = self.selected_lines.clone() {
            cx.emit(DiffEvent::SelectionEnded(range));
        }
    }

    pub(crate) fn keyboard_select(
        &mut self,
        direction: isize,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((file, side)) = self.active_side(cx) else {
            return;
        };
        let count = self.files[file].lines_count(side);
        let ix = self
            .selection_cursor
            .as_ref()
            .filter(|position| {
                position.side() == side && self.file_ix(position.path()) == Some(file)
            })
            .and_then(|position| self.line_index(position))
            .map(|ix| ix.saturating_add_signed(direction).min(count - 1))
            .unwrap_or(0);
        let position = self.position(file, side, ix);
        let anchor = self
            .selection_anchor
            .clone()
            .filter(|anchor| extend && anchor.path() == position.path())
            .unwrap_or_else(|| position.clone());
        TextSelection::clear(window, cx);
        window.focus(&self.focus, cx);
        let range = self.select_user_range(anchor, position.clone(), cx);
        cx.emit(DiffEvent::SelectionEnded(range));
        let had_expanded = self.has_expanded_folds();
        if let Some(row) = self.expand_line(&position) {
            self.list.scroll_to_reveal_item(row);
            if self.has_expanded_folds() != had_expanded {
                cx.emit(DiffEvent::FoldsChanged);
            }
        }
    }

    pub(crate) fn select_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((file, side)) = self.active_side(cx) else {
            return;
        };
        let count = self.files[file].lines_count(side);
        TextSelection::clear(window, cx);
        window.focus(&self.focus, cx);
        let range = self.select_user_range(
            self.position(file, side, 0),
            self.position(file, side, count - 1),
            cx,
        );
        cx.emit(DiffEvent::SelectionEnded(range));
    }

    pub(crate) fn selected_span(&self) -> Option<SelectedLines> {
        let range = self.selected_lines.as_ref()?;
        selected_span_for(&self.files, &self.file_ixs, range)
    }

    pub(crate) fn set_window(&mut self, window: WindowId) {
        self.window = Some(window);
    }

    pub(crate) fn layout_changed(&self, key: &LayoutKey) -> bool {
        self.layout.as_ref() != Some(key)
    }

    pub(crate) fn wrap_layout(&self) -> WrapLayout {
        self.wrap_layout
    }

    pub(crate) fn set_wrap_layout(&mut self, wrap: WrapLayout) {
        self.wrap_layout = wrap;
    }

    pub(crate) fn update_layout(&mut self, key: LayoutKey, row_height: Pixels) -> bool {
        if self.layout.as_ref() == Some(&key) {
            return false;
        }
        if self.layout.is_some() {
            self.list.remeasure();
        }
        let font = (key.rem, key.font_size, key.font_family.clone());
        if self.card_font.as_ref() != Some(&font) {
            self.card_font = Some(font);
            self.card_height = None;
        }
        self.layout = Some(key);
        let height_changed = self
            .row_height
            .is_none_or(|prev| (f32::from(prev) - f32::from(row_height)).abs() >= 0.5);
        if height_changed {
            self.row_height = Some(row_height);
            if self.hinted_width.is_some() {
                self.apply_row_height_hint();
            }
        }
        true
    }

    pub(crate) fn sync_resolved_styles(&mut self, theme: &Arc<HighlightTheme>) {
        let theme_changed = self
            .resolved_theme
            .as_ref()
            .is_none_or(|cached| !Arc::ptr_eq(cached, theme));
        if !theme_changed && !self.needs_style_resolve {
            return;
        }
        let resolver = theme.as_ref();
        if theme_changed {
            self.resolved_theme = Some(theme.clone());
            let styles = self
                .presentations
                .iter()
                .map(|pres| pres.as_ref().map(|p| Arc::new(p.resolve_styles(resolver))))
                .collect();
            self.resolved_styles = Rc::new(styles);
        } else {
            let resolved = Rc::make_mut(&mut self.resolved_styles);
            if resolved.len() != self.presentations.len() {
                resolved.resize_with(self.presentations.len(), || None);
            }
            for (slot, pres) in resolved.iter_mut().zip(self.presentations.iter()) {
                if slot.is_none()
                    && let Some(p) = pres.as_ref()
                {
                    *slot = Some(Arc::new(p.resolve_styles(resolver)));
                }
            }
        }
        self.needs_style_resolve = false;
    }

    pub(crate) fn sync_annotations(&mut self, annotations: &DiffAnnotations, rendered: bool) {
        if rendered != self.annotations_rendered {
            self.annotations_rendered = rendered;
            self.collect_annotation_rows();
            self.apply_annotation_hints(&[]);
        }
        if annotations.ptr_eq(&self.last_annotations) {
            return;
        }
        let prev_items = self.last_annotations.items();
        let next_items = annotations.items();
        if prev_items.len() == next_items.len()
            && prev_items.iter().zip(next_items).all(|(a, b)| {
                a.id() == b.id() && a.path() == b.path() && a.position() == b.position()
            })
        {
            self.last_annotations = annotations.clone();
            return;
        }
        let prev_set: HashSet<(Option<&DiffLinePosition>, &SharedString, &ElementId)> = prev_items
            .iter()
            .map(|a| (a.position(), a.path(), a.id()))
            .collect();
        let next_set: HashSet<(Option<&DiffLinePosition>, &SharedString, &ElementId)> = next_items
            .iter()
            .map(|a| (a.position(), a.path(), a.id()))
            .collect();
        let mut rows: Vec<usize> = prev_set
            .symmetric_difference(&next_set)
            .filter_map(|(position, path, _)| match position {
                Some(position) => self.source_row(position),
                None => self
                    .file_ix(path)
                    .and_then(|file| self.header_rows.get(file).copied()),
            })
            .collect();
        rows.sort_unstable();
        rows.dedup();
        for &row in &rows {
            self.list.remeasure_items(row..row + 1);
            self.row_heights.unmeasure(row);
        }
        self.last_annotations = annotations.clone();
        self.collect_annotation_rows();
        self.apply_annotation_hints(&rows);
    }

    pub(crate) fn position(&self, file: usize, side: DiffSide, ix: usize) -> DiffLinePosition {
        let document = &self.files[file];
        DiffLinePosition::new(
            document.path().clone(),
            side,
            document.line_number(side, ix),
        )
    }

    fn file_ix(&self, path: &str) -> Option<usize> {
        self.file_ixs.get(path).copied()
    }

    fn line_index(&self, position: &DiffLinePosition) -> Option<usize> {
        line_index_in_files(&self.files, &self.file_ixs, position)
    }

    fn source_range_to_line_range(
        &self,
        file: usize,
        side: DiffSide,
        range: Range<usize>,
    ) -> Option<DiffLineRange> {
        source_range_to_line_range_in(&self.files, file, side, range)
    }

    fn clip_range(&self, range: &DiffLineRange) -> Option<DiffLineRange> {
        clip_diff_range(&self.files, &self.file_ixs, range)
    }

    fn selection_is_local(&self, cx: &App) -> bool {
        let entity = Some(self.selection.entity_id());
        self.selection
            .snapshot(cx)
            .is_some_and(|snapshot| snapshot.anchor().entity_id() == entity)
    }

    fn active_side(&self, cx: &App) -> Option<(usize, DiffSide)> {
        let (file, side) = self
            .selection_cursor
            .as_ref()
            .and_then(|cursor| Some((self.file_ix(cursor.path())?, Some(cursor.side()))))
            .filter(|_| self.selected_lines.is_some())
            .or_else(|| {
                super::selection::selected_source_range(&self.selection, cx)
                    .map(|(file, side, _)| (file, Some(side)))
            })
            .or_else(|| {
                let top = self.list.logical_scroll_top().item_ix;
                self.rows.get(top).map(|row| (row.file(), None))
            })?;
        let document = self.files.get(file)?;
        let side = side.unwrap_or(if document.lines_count(DiffSide::Modified) > 0 {
            DiffSide::Modified
        } else {
            DiffSide::Original
        });
        (document.lines_count(side) > 0).then_some((file, side))
    }

    fn expand_line(&mut self, position: &DiffLinePosition) -> Option<usize> {
        let row = self.source_row(position)?;
        if let Some(DisplayRow::Fold {
            file, start, end, ..
        }) = self.rows.get(row)
        {
            let (file, start, end) = (*file as usize, *start as usize, *end as usize);
            let revealed = if let Some(ix) = self.line_index(position)
                && let Some(pair) = self.files[file].line_pair(position.side(), ix)
                && (start..end).contains(&pair)
            {
                expand_line_range(start..end, pair, self.expansion_lines)
            } else {
                start..end
            };
            self.expanded[file].push(revealed);
            self.rebuild_at_anchor();
        }
        self.source_row(position)
    }

    fn select_user_range(
        &mut self,
        anchor: DiffLinePosition,
        cursor: DiffLinePosition,
        cx: &mut Context<Self>,
    ) -> DiffLineRange {
        let range = range_between(&anchor, &cursor);
        let changed = self.selected_lines.as_ref() != Some(&range);
        self.selected_lines = Some(range.clone());
        self.selection_anchor = Some(anchor);
        self.selection_cursor = Some(cursor);
        self.selection.set_local_selection(true, cx);
        if changed {
            cx.emit(DiffEvent::SelectionChanged(Some(range.clone())));
        }
        cx.notify();
        range
    }

    fn shows_the_end(&self) -> bool {
        let bottom = self.list.viewport_bounds().bottom() + px(0.5);
        let last = self.list.item_count().checked_sub(1);
        last.and_then(|last| self.list.bounds_for_item(last))
            .is_some_and(|last| last.bottom() <= bottom)
    }

    fn move_change(&mut self, forward: bool, cx: &mut Context<Self>) {
        let top = self.list.logical_scroll_top().item_ix;
        let groups = &self.change_rows;
        let target = if forward {
            let at_end = self.shows_the_end();
            groups
                .get(groups.partition_point(|ix| *ix <= top))
                .copied()
                .filter(|_| !at_end)
                .or(groups.first().copied())
        } else {
            groups
                .partition_point(|ix| *ix < top)
                .checked_sub(1)
                .and_then(|ix| groups.get(ix))
                .copied()
                .or(groups.last().copied())
        };
        if let Some(ix) = target {
            self.held_line = None;
            self.list.scroll_to(ListOffset {
                item_ix: ix,
                offset_in_item: px(0.),
            });
            cx.notify();
        }
    }

    fn row_position(&self, ix: usize) -> Option<DiffLinePosition> {
        let row = self.rows.get(ix)?;
        let file = row.file();
        let pair_position = |original: Option<usize>, modified: Option<usize>| {
            modified
                .map(|ix| self.position(file, DiffSide::Modified, ix))
                .or_else(|| original.map(|ix| self.position(file, DiffSide::Original, ix)))
        };
        match row {
            DisplayRow::Code {
                original, modified, ..
            } => pair_position(decode_opt(*original), decode_opt(*modified)),
            DisplayRow::Fold { start, .. } => self.files[file]
                .pairs()
                .get(*start as usize)
                .and_then(|pair| pair_position(pair.original(), pair.modified())),
            DisplayRow::File(_) | DisplayRow::Notice(_) | DisplayRow::Hunk { .. } => self
                .rows
                .get(ix + 1)
                .filter(|next| next.file() == file)
                .and_then(|_| self.row_position(ix + 1)),
        }
    }

    pub(crate) fn source_row(&self, position: &DiffLinePosition) -> Option<usize> {
        source_row_for(&self.file_rows, &self.files, &self.file_ixs, position)
    }

    fn reveal_line(&mut self, position: &DiffLinePosition) {
        self.pending_jump = None;
        self.held_line = None;
        let Some(item_ix) = self.source_row(position) else {
            return;
        };
        let anchor = ListOffset {
            item_ix,
            offset_in_item: px(0.),
        };
        self.list.scroll_to(anchor);
        self.held_line = Some(HeldLine {
            position: position.clone(),
            anchor,
        });
    }

    fn jump_view(&self) -> JumpView {
        let top = self.list.logical_scroll_top();
        let line = self.row_height.map_or(0.0, f32::from);
        JumpView {
            top: (top.item_ix, f32::from(top.offset_in_item)),
            viewport: f32::from(self.list.viewport_bounds().size.height),
            top_inset: self.jump_inset + line * JUMP_TOP_ROWS,
            bottom_inset: line * JUMP_BOTTOM_ROWS,
            settled: self.rows_settled,
        }
    }

    fn reveal_near(&mut self, position: &DiffLinePosition) {
        self.pending_jump = None;
        self.held_line = None;
        let Some(row) = self.source_row(position) else {
            return;
        };
        let height = |ix| self.row_heights.height(ix);
        let goal = jump_goal(height, row, self.jump_view());
        let anchor = match goal {
            Some(goal) => {
                let (item_ix, offset) = place_at(height, row, goal);
                let anchor = ListOffset {
                    item_ix,
                    offset_in_item: px(offset),
                };
                self.list.scroll_to(anchor);
                anchor
            }
            None => self.list.logical_scroll_top(),
        };
        self.pending_jump = Some(PendingJump {
            position: position.clone(),
            anchor,
            keep: goal.is_none(),
            frames: JUMP_SETTLE_FRAMES,
        });
    }

    fn rebuild_at_anchor(&mut self) {
        let top = self.list.logical_scroll_top();
        let top_kind = self.rows.get(top.item_ix).map(std::mem::discriminant);
        let anchor = self.row_position(top.item_ix);
        let lead = anchor
            .as_ref()
            .and_then(|anchor| self.source_row(anchor))
            .map_or(0, |row| row.saturating_sub(top.item_ix));
        self.rebuild(false);
        let Some(row) = anchor.and_then(|anchor| self.source_row(&anchor)) else {
            return;
        };
        let item_ix = row
            .checked_sub(lead)
            .filter(|&ix| {
                self.rows[ix..row].iter().all(|row| {
                    matches!(
                        row,
                        DisplayRow::File(_) | DisplayRow::Notice(_) | DisplayRow::Hunk { .. }
                    )
                })
            })
            .unwrap_or(row);
        let offset = if self.rows.get(item_ix).map(std::mem::discriminant) == top_kind {
            f32::from(top.offset_in_item).min((self.row_heights.height(item_ix) - 1.0).max(0.0))
        } else {
            0.0
        };
        self.list.scroll_to(ListOffset {
            item_ix,
            offset_in_item: px(offset),
        });
    }

    fn rebuild(&mut self, reset: bool) {
        let rows = self.project_rows();
        self.file_rows = source_rows(&self.files, &rows);
        self.change_rows = changed_groups(&rows);
        self.header_rows = rows
            .iter()
            .enumerate()
            .filter_map(|(ix, row)| matches!(row, DisplayRow::File(_)).then_some(ix))
            .collect();
        let hint = self.estimated_row_height(&rows);
        if let Some(height) = hint {
            self.row_heights.set_hint(f32::from(height));
        }
        if reset {
            self.rows_settled = false;
            if let Some(height) = hint {
                self.list.reset_with_uniform_height(rows.len(), height);
            } else {
                self.list.reset(rows.len());
            }
            self.row_heights.reset(rows.len());
        } else {
            let (remove_range, new_count) = splice_bounds(&self.rows, &rows);
            self.row_heights.splice(remove_range.clone(), new_count);
            self.list.splice(remove_range, new_count);
            if new_count > 0
                && let Some(height) = hint
            {
                let _ = self.list.clone().with_uniform_item_height(height);
            }
        }
        if self.row_heights.len() != rows.len() {
            self.row_heights.reset(rows.len());
        }
        self.rows = Rc::new(rows);
        self.rows_generation = self.rows_generation.wrapping_add(1);
        self.collect_annotation_rows();
        self.apply_annotation_hints(&[]);
    }

    fn project_rows(&self) -> Vec<DisplayRow> {
        project_rows_for_scoped(
            &self.files,
            &self.scopes,
            self.mode,
            self.context_lines,
            self.min_collapsed_lines,
            &self.collapsed,
            &self.expanded,
        )
    }

    pub(crate) fn keep_row_height_hint(&mut self) -> bool {
        let width = self.list.viewport_bounds().size.width;
        if width <= px(0.) || self.row_height.is_none() || self.hinted_width == Some(width) {
            return false;
        }
        self.hinted_width = Some(width);
        self.collect_visible_rows();
        self.apply_row_height_hint();
        self.row_heights.forget();
        for &(ix, height) in &self.visible_rows {
            self.row_heights.record(ix, height);
        }
        self.annotation_hints_pending = true;
        true
    }

    fn apply_row_height_hint(&mut self) {
        let Some(height) = self.estimated_row_height(&self.rows) else {
            return;
        };
        self.row_heights.set_hint(f32::from(height));
        let _ = self.list.clone().with_uniform_item_height(height);
    }

    fn estimated_row_height(&self, rows: &[DisplayRow]) -> Option<Pixels> {
        let row_height = self.row_height?;
        let cols = self.wrap_cols();
        if cols.iter().all(|cols| cols.is_infinite()) {
            return Some(row_height);
        }
        Some(row_height * mean_visual_lines(&self.files, rows, cols))
    }

    fn wrap_cols(&self) -> [f32; 2] {
        let wrap = self.wrap_layout;
        let width = f32::from(self.list.viewport_bounds().size.width);
        let width = if width > 0.0 {
            width
        } else {
            f32::from(self.viewport.width)
        };
        if !wrap.soft_wrap || wrap.char_width <= 0.0 || width <= 0.0 {
            return [f32::INFINITY; 2];
        }
        let cols = |side_width: f32| ((side_width - wrap.reserved) / wrap.char_width).floor();
        if self.mode == DiffMode::Split {
            [
                cols(width * wrap.split_ratio),
                cols(width * (1.0 - wrap.split_ratio)),
            ]
        } else {
            [cols(width); 2]
        }
    }

    fn reset_presentation(&mut self) {
        self.presentations = Rc::new(vec![None; self.files.len()]);
        self.resolved_styles = Rc::new(vec![None; self.files.len()]);
        self.needs_style_resolve = false;
        self.presentation_generation += 1;
        self.preparing = None;
        self._presentation = Task::ready(());
    }

    pub(crate) fn ensure_presentation(&mut self, cx: &mut Context<Self>) {
        let generation = self.presentation_generation;
        if self.preparing == Some(generation) {
            return;
        }
        let pending = self
            .presentations
            .iter()
            .enumerate()
            .filter(|(_, presentation)| presentation.is_none())
            .map(|(ix, _)| (ix, self.files[ix].clone()))
            .collect::<Vec<_>>();
        if pending.is_empty() {
            return;
        }
        let options = self.presentation_options;
        self.preparing = Some(generation);
        self._presentation = cx.spawn(async move |this, cx| {
            const BATCH_MAX_FILES: usize = 8;
            const BATCH_INTERVAL: Duration = Duration::from_millis(50);
            let mut pos = 0usize;
            let mut pending_opt = Some(pending);
            let mut parser = Some(Parser::new());
            let mut first = true;
            while let Some(pending_vec) = pending_opt.take() {
                if pos >= pending_vec.len() {
                    break;
                }
                let mut moved_parser = parser.take();
                let (results, next_pos, returned_pending, returned_parser) = cx
                    .background_spawn(async move {
                        let p = moved_parser.get_or_insert_with(Parser::new);
                        let started = Instant::now();
                        let mut results = Vec::new();
                        let mut cur = pos;
                        while cur < pending_vec.len() {
                            let (ix, ref file) = pending_vec[cur];
                            results.push((
                                ix,
                                FilePresentation::prepare_with_parser(file, options, p),
                            ));
                            cur += 1;
                            if first
                                || results.len() >= BATCH_MAX_FILES
                                || started.elapsed() >= BATCH_INTERVAL
                            {
                                break;
                            }
                        }
                        (results, cur, pending_vec, moved_parser)
                    })
                    .await;
                pending_opt = Some(returned_pending);
                parser = returned_parser;
                pos = next_pos;
                first = false;
                let current = this.update(cx, |state, cx| {
                    if state.presentation_generation != generation {
                        return false;
                    }
                    let presentations = Rc::make_mut(&mut state.presentations);
                    for (ix, presentation) in results {
                        if let Some(slot) = presentations.get_mut(ix) {
                            *slot = Some(Arc::new(presentation));
                        }
                    }
                    state.needs_style_resolve = true;
                    cx.notify();
                    true
                });
                if !matches!(current, Ok(true)) {
                    return;
                }
            }
        });
    }
}

pub(crate) fn expand_fold_range(
    pairs: Range<usize>,
    expansion: FoldExpansion,
    expansion_lines: usize,
) -> Range<usize> {
    match expansion {
        FoldExpansion::All => pairs,
        FoldExpansion::Up => pairs.end.saturating_sub(expansion_lines).max(pairs.start)..pairs.end,
        FoldExpansion::Down => pairs.start..(pairs.start + expansion_lines).min(pairs.end),
    }
}

pub(crate) fn expand_line_range(
    fold: Range<usize>,
    target_pair: usize,
    expansion_lines: usize,
) -> Range<usize> {
    if fold.len() <= WHOLE_FOLD_MAX_LINES.max(expansion_lines) {
        fold
    } else {
        target_pair.saturating_sub(expansion_lines).max(fold.start)
            ..(target_pair + expansion_lines + 1).min(fold.end)
    }
}

pub(crate) fn enclosing_reveal_range(
    fold: Range<usize>,
    target_pair: usize,
    header_pair: usize,
) -> Option<Range<usize>> {
    if !fold.contains(&target_pair) {
        return None;
    }
    if fold.end.saturating_sub(target_pair) <= WHOLE_FOLD_MAX_LINES {
        Some(target_pair..fold.end)
    } else {
        let end = (target_pair + ENCLOSING_WINDOW_LINES).max(header_pair + 1);
        Some(target_pair..end.min(fold.end))
    }
}

#[cfg(test)]
pub(crate) fn jump_scroll(
    height: impl Fn(usize) -> f32,
    row: usize,
    view: JumpView,
) -> Option<(usize, f32)> {
    let goal = jump_goal(&height, row, view)?;
    Some(place_at(&height, row, goal))
}

pub(crate) fn jump_goal(height: impl Fn(usize) -> f32, row: usize, view: JumpView) -> Option<f32> {
    let JumpView {
        top,
        viewport,
        top_inset,
        bottom_inset,
        settled,
    } = view;
    if viewport <= 0.0 {
        return Some(0.0);
    }
    if settled && row >= top.0 {
        let mut y = -top.1;
        let mut ix = top.0;
        while ix < row && y <= viewport {
            y += height(ix);
            ix += 1;
        }
        if ix == row && y >= top_inset && y + height(row) <= viewport - bottom_inset {
            return None;
        }
    }
    let third = viewport * JUMP_TARGET_FRACTION;
    let fits = viewport - bottom_inset - height(row);
    Some(third.max(top_inset).min(fits.max(top_inset)).max(0.0))
}

pub(crate) fn place_at(
    mut height: impl FnMut(usize) -> f32,
    row: usize,
    goal: f32,
) -> (usize, f32) {
    if goal <= 0.0 {
        return (row, 0.0);
    }
    let mut above = 0.0;
    for ix in (0..row).rev() {
        let row_height = height(ix);
        if above + row_height >= goal {
            return (ix, above + row_height - goal);
        }
        above += row_height;
    }
    (0, 0.0)
}

pub(crate) fn flash_alpha(elapsed: Duration, reduce_motion: bool) -> Option<f32> {
    if elapsed >= FLASH_HOLD + FLASH_FADE {
        return None;
    }
    if reduce_motion || elapsed <= FLASH_HOLD {
        return Some(1.0);
    }
    let t = (elapsed - FLASH_HOLD).as_secs_f32() / FLASH_FADE.as_secs_f32();
    Some(1.0 - t * t)
}

pub(crate) fn line_index_in_files(
    files: &[DiffFile],
    file_ixs: &HashMap<SharedString, usize>,
    position: &DiffLinePosition,
) -> Option<usize> {
    let file = file_ixs.get(position.path()).copied()?;
    files[file].line_index(position.side(), position.line())
}

pub(crate) fn has_line_in_files(
    files: &[DiffFile],
    file_ixs: &HashMap<SharedString, usize>,
    position: &DiffLinePosition,
) -> bool {
    line_index_in_files(files, file_ixs, position).is_some()
}

pub(crate) fn source_row_for(
    file_rows: &[FileRows],
    files: &[DiffFile],
    file_ixs: &HashMap<SharedString, usize>,
    position: &DiffLinePosition,
) -> Option<usize> {
    let file = file_ixs.get(position.path()).copied()?;
    let rows = file_rows.get(file)?;
    let side_rows = match position.side() {
        DiffSide::Original => &rows.original,
        DiffSide::Modified => &rows.modified,
    };
    side_rows
        .get(files[file].line_index(position.side(), position.line())?)
        .copied()
        .flatten()
}

pub(crate) fn source_range_to_line_range_in(
    files: &[DiffFile],
    file: usize,
    side: DiffSide,
    range: Range<usize>,
) -> Option<DiffLineRange> {
    let document = files.get(file)?;
    let lines = document.lines(side);
    if lines.is_empty() || range.is_empty() {
        return None;
    }
    let start_ix = lines.partition_point(|line| line.source().end <= range.start);
    let end_ix = lines
        .partition_point(|line| line.source().start < range.end)
        .checked_sub(1)?;
    if start_ix > end_ix || end_ix >= lines.len() {
        return None;
    }
    Some(DiffLineRange::new(
        document.path().clone(),
        side,
        document.line_number(side, start_ix),
        document.line_number(side, end_ix),
    ))
}

pub(crate) fn clip_diff_range(
    files: &[DiffFile],
    file_ixs: &HashMap<SharedString, usize>,
    range: &DiffLineRange,
) -> Option<DiffLineRange> {
    let file = &files[file_ixs.get(range.path()).copied()?];
    let first_at_or_after = |side: DiffSide, line: usize| {
        let lines = file.lines(side);
        lines
            .get(lines.partition_point(|source| source.line_number() < line))
            .map(|source| source.line_number())
    };
    let last_at_or_before = |side: DiffSide, line: usize| {
        let lines = file.lines(side);
        lines
            .partition_point(|source| source.line_number() <= line)
            .checked_sub(1)
            .map(|ix| lines[ix].line_number())
    };
    if range.is_single_side() {
        let (start, end) = (
            range.start().min(range.end()),
            range.start().max(range.end()),
        );
        let start = first_at_or_after(range.side(), start)?;
        let end = last_at_or_before(range.side(), end)?;
        return (start <= end)
            .then(|| DiffLineRange::new(range.path().clone(), range.side(), start, end));
    }
    let start = first_at_or_after(range.side(), range.start())
        .or_else(|| last_at_or_before(range.side(), range.start()))?;
    let end = last_at_or_before(range.end_side(), range.end())
        .or_else(|| first_at_or_after(range.end_side(), range.end()))?;
    Some(
        DiffLineRange::new(range.path().clone(), range.side(), start, end)
            .with_end_side(range.end_side()),
    )
}

pub(crate) fn selected_span_for(
    files: &[DiffFile],
    file_ixs: &HashMap<SharedString, usize>,
    range: &DiffLineRange,
) -> Option<SelectedLines> {
    let file = file_ixs.get(range.path()).copied()?;
    if range.is_single_side() {
        let (start, end) = (
            range.start().min(range.end()),
            range.start().max(range.end()),
        );
        return Some(SelectedLines::Side {
            file,
            side: range.side(),
            lines: start..end + 1,
        });
    }
    let document = &files[file];
    let start = document.patch_ix(
        range.side(),
        document.line_index(range.side(), range.start())?,
    );
    let end = document.patch_ix(
        range.end_side(),
        document.line_index(range.end_side(), range.end())?,
    );
    Some(SelectedLines::Patch {
        file,
        patch: start.min(end)..start.max(end) + 1,
    })
}

pub(crate) fn splice_bounds(old: &[DisplayRow], new: &[DisplayRow]) -> (Range<usize>, usize) {
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(old.len().min(new.len()) - prefix)
        .take_while(|(a, b)| a == b)
        .count();
    let new_count = new.len() - prefix - suffix;
    (prefix..old.len() - suffix, new_count)
}

#[cfg(test)]
pub(crate) fn project_rows_for(
    files: &[DiffFile],
    mode: DiffMode,
    context_lines: Option<usize>,
    min_collapsed_lines: usize,
    collapsed: &HashSet<SharedString>,
    expanded: &[Vec<Range<usize>>],
) -> Vec<DisplayRow> {
    project_rows_for_scoped(
        files,
        &[],
        mode,
        context_lines,
        min_collapsed_lines,
        collapsed,
        expanded,
    )
}

pub(crate) fn project_rows_for_scoped(
    files: &[DiffFile],
    scopes: &[Option<DiffFileScope>],
    mode: DiffMode,
    context_lines: Option<usize>,
    min_collapsed_lines: usize,
    collapsed: &HashSet<SharedString>,
    expanded: &[Vec<Range<usize>>],
) -> Vec<DisplayRow> {
    let mut rows = Vec::new();
    for (ix, file) in files.iter().enumerate() {
        rows.push(DisplayRow::file_row(ix));
        if collapsed.contains(file.path()) {
            continue;
        }
        if file.pairs().is_empty() {
            rows.push(DisplayRow::notice_row(ix));
        } else {
            let file_expanded = expanded.get(ix).map_or(&[][..], Vec::as_slice);
            let file_scope = scopes.get(ix).and_then(Option::as_ref);
            project_file(
                &mut rows,
                ix,
                file,
                file_scope,
                mode,
                context_lines,
                min_collapsed_lines,
                file_expanded,
            );
        }
    }
    rows
}

fn hunk_has_in_scope_run(document: &DiffFile, scope: &DiffFileScope, pair_ix: usize) -> bool {
    let Some(hunk) = document
        .hunks()
        .iter()
        .find(|hunk| hunk.pairs().contains(&pair_ix))
    else {
        return true;
    };
    scope.in_scope_runs(document.change_runs_in(hunk.pairs())) > 0
}

pub(crate) fn is_line_in_scope_in_files(
    files: &[DiffFile],
    file_ixs: &HashMap<SharedString, usize>,
    scopes: &[Option<DiffFileScope>],
    position: &DiffLinePosition,
) -> bool {
    let Some(&file_ix) = file_ixs.get(position.path()) else {
        return false;
    };
    let document = &files[file_ix];
    let Some(line_ix) = document.line_index(position.side(), position.line()) else {
        return false;
    };
    let Some(scope) = scopes.get(file_ix).and_then(Option::as_ref) else {
        return true;
    };
    let Some(pair_ix) = document.line_pair(position.side(), line_ix) else {
        return true;
    };
    if document.hunks().len() > 1 && !hunk_has_in_scope_run(document, scope, pair_ix) {
        return false;
    }
    match document.pair_run(pair_ix) {
        Some(run) => scope.contains_run(run),
        None => true,
    }
}

pub(crate) fn is_range_in_scope_in_files(
    files: &[DiffFile],
    file_ixs: &HashMap<SharedString, usize>,
    scopes: &[Option<DiffFileScope>],
    range: &DiffLineRange,
) -> bool {
    let Some(&file_ix) = file_ixs.get(range.path()) else {
        return false;
    };
    let Some(scope) = scopes.get(file_ix).and_then(Option::as_ref) else {
        return true;
    };
    let document = &files[file_ix];
    let start_pair = document
        .line_index(range.side(), range.start())
        .and_then(|ix| document.line_pair(range.side(), ix));
    let end_pair = document
        .line_index(range.end_side(), range.end())
        .and_then(|ix| document.line_pair(range.end_side(), ix));
    let (Some(a), Some(b)) = (start_pair, end_pair) else {
        return false;
    };
    let (lo, hi) = (a.min(b), a.max(b));
    let multi_hunk = document.hunks().len() > 1;
    (lo..=hi).any(|pair_ix| {
        if multi_hunk && !hunk_has_in_scope_run(document, scope, pair_ix) {
            return false;
        }
        match document.pair_run(pair_ix) {
            Some(run) => scope.contains_run(run),
            None => true,
        }
    })
}

pub(crate) fn max_line_digits(files: &[DiffFile]) -> usize {
    files
        .iter()
        .map(DiffFile::line_number_digits)
        .max()
        .unwrap_or(1)
}

pub(crate) fn range_between(anchor: &DiffLinePosition, cursor: &DiffLinePosition) -> DiffLineRange {
    if anchor.side() == cursor.side() {
        DiffLineRange::new(
            cursor.path().clone(),
            cursor.side(),
            anchor.line().min(cursor.line()),
            anchor.line().max(cursor.line()),
        )
    } else {
        DiffLineRange::new(
            cursor.path().clone(),
            anchor.side(),
            anchor.line(),
            cursor.line(),
        )
        .with_end_side(cursor.side())
    }
}

pub(crate) fn file_ixs(files: &[DiffFile]) -> HashMap<SharedString, usize> {
    let mut ixs = HashMap::with_capacity(files.len());
    for (ix, file) in files.iter().enumerate() {
        ixs.entry(file.path().clone()).or_insert(ix);
    }
    ixs
}

pub(crate) fn source_rows(files: &[DiffFile], rows: &[DisplayRow]) -> Vec<FileRows> {
    let mut file_rows = files
        .iter()
        .map(|file| FileRows {
            original: vec![None; file.lines_count(DiffSide::Original)],
            modified: vec![None; file.lines_count(DiffSide::Modified)],
        })
        .collect::<Vec<_>>();
    for (row_ix, row) in rows.iter().enumerate() {
        let mut map = |file: usize, original: Option<usize>, modified: Option<usize>| {
            if let Some(line) = original {
                file_rows[file].original[line] = Some(row_ix);
            }
            if let Some(line) = modified {
                file_rows[file].modified[line] = Some(row_ix);
            }
        };
        match row {
            DisplayRow::Code {
                file,
                original,
                modified,
                ..
            } => map(*file as usize, decode_opt(*original), decode_opt(*modified)),
            DisplayRow::Fold {
                file, start, end, ..
            } => {
                for pair in &files[*file as usize].pairs()[*start as usize..*end as usize] {
                    map(*file as usize, pair.original(), pair.modified());
                }
            }
            DisplayRow::File(_) | DisplayRow::Notice(_) | DisplayRow::Hunk { .. } => {}
        }
    }
    file_rows
}

pub(crate) fn changed_groups(rows: &[DisplayRow]) -> Vec<usize> {
    let changed = |row: &DisplayRow| {
        matches!(
            row,
            DisplayRow::Code {
                change: RowChange::Changed,
                ..
            }
        )
    };
    rows.iter()
        .enumerate()
        .filter_map(|(ix, row)| {
            (changed(row)
                && (ix == 0 || !changed(&rows[ix - 1]) || rows[ix - 1].file() != row.file()))
            .then_some(ix)
        })
        .collect()
}

const SIDE_BIT: u64 = 1 << 40;
const OFFSET_MASK: u64 = SIDE_BIT - 1;

pub(crate) fn encode_key(file: usize, side: DiffSide, offset: usize) -> u64 {
    ((file as u64) << 41)
        | if side == DiffSide::Modified {
            SIDE_BIT
        } else {
            0
        }
        | (offset as u64 & OFFSET_MASK)
}

pub(crate) fn decode_key(key: u64) -> (usize, DiffSide, usize) {
    (
        (key >> 41) as usize,
        if key & SIDE_BIT == 0 {
            DiffSide::Original
        } else {
            DiffSide::Modified
        },
        (key & OFFSET_MASK) as usize,
    )
}

fn starts_file(document: &DiffFile, pair_ix: usize) -> bool {
    let pair = &document.pairs()[pair_ix];
    [
        (DiffSide::Original, pair.original()),
        (DiffSide::Modified, pair.modified()),
    ]
    .into_iter()
    .any(|(side, ix)| ix.is_some_and(|ix| document.line_number(side, ix) == 1))
}

fn hunk_ends(document: &DiffFile) -> Vec<usize> {
    let pairs = document.pairs();
    let mut hunk_end = vec![pairs.len(); pairs.len()];
    for hunk in document.hunks() {
        hunk_end[hunk.pairs()].fill(hunk.pairs().end);
    }
    hunk_end
}

fn pair_change(document: &DiffFile, scope: Option<&DiffFileScope>, pair_ix: usize) -> RowChange {
    if !document.pairs()[pair_ix].is_changed() {
        return RowChange::Unchanged;
    }
    let Some(scope) = scope else {
        return RowChange::Changed;
    };
    match document.pair_run(pair_ix) {
        Some(run) if scope.contains_run(run) => RowChange::Changed,
        Some(_) => RowChange::Muted,
        None => RowChange::Changed,
    }
}

fn visible_pairs(
    document: &DiffFile,
    scope: Option<&DiffFileScope>,
    context: Option<usize>,
    min_collapsed_lines: usize,
    expanded: &[Range<usize>],
) -> Vec<bool> {
    let pairs = document.pairs();
    let hunks = document.hunks();
    let mut hunk_end = vec![pairs.len(); pairs.len()];
    let mut hunk_start = vec![0; pairs.len()];
    for hunk in hunks {
        hunk_start[hunk.pairs()].fill(hunk.pairs().start);
        hunk_end[hunk.pairs()].fill(hunk.pairs().end);
    }
    let mut boundaries = vec![0isize; pairs.len() + 1];
    let effective_context = if scope.is_some() {
        Some(context.unwrap_or(SCOPED_DEFAULT_CONTEXT))
    } else {
        context
    };
    if let Some(context) = effective_context {
        let mut ix = 0;
        while ix < pairs.len() {
            if !pairs[ix].is_changed() {
                ix += 1;
                continue;
            }
            let start = ix;
            while ix < pairs.len() && ix < hunk_end[start] && pairs[ix].is_changed() {
                ix += 1;
            }
            if scope.is_some() && pair_change(document, scope, start) != RowChange::Changed {
                continue;
            }
            let mut ctx_start = start;
            let mut left = context;
            while left > 0 && ctx_start > hunk_start[start] {
                if scope.is_some() && pairs[ctx_start - 1].is_changed() {
                    break;
                }
                ctx_start -= 1;
                left -= 1;
            }
            let mut ctx_end = ix;
            let mut right = context;
            while right > 0 && ctx_end < hunk_end[start] {
                if scope.is_some() && pairs[ctx_end].is_changed() {
                    break;
                }
                ctx_end += 1;
                right -= 1;
            }
            boundaries[ctx_start] += 1;
            boundaries[ctx_end] -= 1;
        }
    } else {
        boundaries[0] += 1;
        boundaries[pairs.len()] -= 1;
    }
    for range in expanded {
        let start = range.start.min(pairs.len());
        let end = range.end.min(pairs.len());
        if start < end {
            boundaries[start] += 1;
            boundaries[end] -= 1;
        }
    }
    let mut active = 0;
    let mut visible = boundaries[..pairs.len()]
        .iter()
        .map(|boundary| {
            active += boundary;
            active > 0
        })
        .collect::<Vec<_>>();
    let mut ix = 0;
    while ix < pairs.len() {
        if visible[ix] {
            ix += 1;
            continue;
        }
        let start = ix;
        while ix < pairs.len() && ix < hunk_end[start] && !visible[ix] {
            ix += 1;
        }
        let has_hidden_change = scope.is_some()
            && pairs[start..ix]
                .iter()
                .any(super::document::LinePair::is_changed);
        if ix - start < min_collapsed_lines && !has_hidden_change {
            visible[start..ix].fill(true);
        }
    }
    visible
}

fn unified_lines(pairs: &[super::document::LinePair]) -> usize {
    pairs
        .iter()
        .map(|pair| {
            if pair.is_changed() && pair.original().is_some() && pair.modified().is_some() {
                2
            } else {
                1
            }
        })
        .sum()
}

#[allow(clippy::too_many_arguments)]
fn project_file(
    rows: &mut Vec<DisplayRow>,
    file: usize,
    document: &DiffFile,
    scope: Option<&DiffFileScope>,
    mode: DiffMode,
    context: Option<usize>,
    min_collapsed_lines: usize,
    expanded: &[Range<usize>],
) {
    let pairs = document.pairs();
    let hunks = document.hunks();
    let hunk_end = hunk_ends(document);
    let visible = visible_pairs(document, scope, context, min_collapsed_lines, expanded);
    let skip_empty_hunks = scope.is_some() && hunks.len() > 1;
    let mut hunk_ix = 0;
    let mut ix = 0;
    while ix < pairs.len() {
        let mut skipped = false;
        while let Some(hunk) = hunks.get(hunk_ix) {
            if hunk.pairs().start != ix {
                break;
            }
            let hunk_range = hunk.pairs();
            if skip_empty_hunks && !visible[hunk_range.clone()].iter().any(|&v| v) {
                ix = hunk_range.end;
                hunk_ix += 1;
                skipped = true;
                break;
            }
            if ix > 0 || !starts_file(document, ix) {
                rows.push(DisplayRow::hunk(file, hunk_ix));
            }
            hunk_ix += 1;
        }
        if skipped {
            continue;
        }
        if !visible[ix] {
            let start = ix;
            while ix < pairs.len() && ix < hunk_end[start] && !visible[ix] {
                ix += 1;
            }
            let lines = if scope.is_some() && mode == DiffMode::Unified {
                unified_lines(&pairs[start..ix])
            } else {
                ix - start
            };
            rows.push(DisplayRow::fold(file, start..ix, lines));
        } else if mode == DiffMode::Unified && pairs[ix].is_changed() {
            let start = ix;
            let change = pair_change(document, scope, start);
            while ix < pairs.len() && ix < hunk_end[start] && visible[ix] && pairs[ix].is_changed()
            {
                ix += 1;
            }
            for pair in &pairs[start..ix] {
                if let Some(original) = pair.original() {
                    rows.push(DisplayRow::code(file, Some(original), None, change));
                }
            }
            for pair in &pairs[start..ix] {
                if let Some(modified) = pair.modified() {
                    rows.push(DisplayRow::code(file, None, Some(modified), change));
                }
            }
        } else {
            let pair = pairs[ix];
            let change = pair_change(document, scope, ix);
            rows.push(DisplayRow::code(
                file,
                pair.original(),
                pair.modified(),
                change,
            ));
            ix += 1;
        }
    }
}
