use std::{
    collections::{HashMap, HashSet},
    ops::Range,
    rc::Rc,
};

use gpui::{Hsla, ListState, SharedString, px};

use super::{
    DiffFile, DiffLinePosition, DiffLineRange,
    state::{
        DiffFileScope, DiffState, DisplayRow, FileRows, RowChange, clip_diff_range,
        is_line_in_scope_in_files, is_range_in_scope_in_files, source_row_for,
    },
};

pub const SCROLLBAR_TRACK_WIDTH: f32 = 16.0;
pub(crate) const TRACK_PADDING_Y: f32 = 4.0;

const BG_X: f32 = 2.0;
const BG_WIDTH: f32 = 3.0;
const DIVIDER_X: f32 = 1.0;
const DIVIDER_WIDTH: f32 = 14.0;
const FG_X: f32 = 7.0;
const FG_WIDTH: f32 = 7.0;
const WIDE_X: f32 = 5.0;
const WIDE_WIDTH: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffOverviewLane {
    Background,
    Divider,
    Foreground,
    Wide,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiffOverviewTarget {
    Line(DiffLinePosition),
    Range(DiffLineRange),
    File(SharedString),
    FileHeader(SharedString),
}

#[derive(Clone, Debug)]
pub struct DiffOverviewMarker {
    target: DiffOverviewTarget,
    lane: DiffOverviewLane,
    color: Hsla,
    priority: u8,
    min_height: f32,
}

impl DiffOverviewMarker {
    pub fn line(position: DiffLinePosition, color: impl Into<Hsla>) -> Self {
        Self {
            target: DiffOverviewTarget::Line(position),
            lane: DiffOverviewLane::Foreground,
            color: color.into(),
            priority: 50,
            min_height: 2.0,
        }
    }

    pub fn range(range: DiffLineRange, color: impl Into<Hsla>) -> Self {
        Self {
            target: DiffOverviewTarget::Range(range),
            lane: DiffOverviewLane::Foreground,
            color: color.into(),
            priority: 50,
            min_height: 2.0,
        }
    }

    pub fn file(path: impl Into<SharedString>, color: impl Into<Hsla>) -> Self {
        Self {
            target: DiffOverviewTarget::File(path.into()),
            lane: DiffOverviewLane::Background,
            color: color.into(),
            priority: 10,
            min_height: 1.0,
        }
    }

    pub fn file_header(path: impl Into<SharedString>, color: impl Into<Hsla>) -> Self {
        Self {
            target: DiffOverviewTarget::FileHeader(path.into()),
            lane: DiffOverviewLane::Divider,
            color: color.into(),
            priority: 10,
            min_height: 1.0,
        }
    }

    pub fn with_lane(mut self, lane: DiffOverviewLane) -> Self {
        self.lane = lane;
        self
    }

    pub fn with_priority(mut self, priority: u8) -> Self {
        self.priority = priority;
        self
    }

    pub fn with_min_height(mut self, min_height: f32) -> Self {
        self.min_height = if min_height.is_finite() {
            min_height.max(1.0)
        } else {
            1.0
        };
        self
    }

    pub fn target(&self) -> &DiffOverviewTarget {
        &self.target
    }

    pub fn lane(&self) -> DiffOverviewLane {
        self.lane
    }

    pub fn color(&self) -> Hsla {
        self.color
    }

    pub fn priority(&self) -> u8 {
        self.priority
    }

    pub fn min_height(&self) -> f32 {
        self.min_height
    }
}

#[derive(Clone)]
pub struct DiffOverviewMarkers(Rc<Vec<DiffOverviewMarker>>);

impl Default for DiffOverviewMarkers {
    fn default() -> Self {
        thread_local! {
            static EMPTY: DiffOverviewMarkers = DiffOverviewMarkers(Rc::new(Vec::new()));
        }
        EMPTY.with(Clone::clone)
    }
}

impl FromIterator<DiffOverviewMarker> for DiffOverviewMarkers {
    fn from_iter<T: IntoIterator<Item = DiffOverviewMarker>>(iter: T) -> Self {
        Self::new(iter)
    }
}

impl DiffOverviewMarkers {
    pub fn new(markers: impl IntoIterator<Item = DiffOverviewMarker>) -> Self {
        let items: Vec<DiffOverviewMarker> = markers.into_iter().collect();
        if items.is_empty() {
            return Self::default();
        }
        Self(Rc::new(items))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub fn items(&self) -> &[DiffOverviewMarker] {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OverviewChangeColors {
    pub(crate) added: Hsla,
    pub(crate) removed: Hsla,
    pub(crate) modified: Hsla,
}

impl OverviewChangeColors {
    fn as_array(self) -> [Hsla; 3] {
        [self.added, self.removed, self.modified]
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct OverviewRect {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) color: Hsla,
}

pub(crate) const HEIGHT_EPSILON: f32 = 0.5;

#[derive(Clone, Copy, Debug, PartialEq)]
enum RowHeight {
    Unknown,
    Hint(f32),
    Measured(f32),
}

#[derive(Default)]
pub(crate) struct RowHeights {
    heights: Vec<RowHeight>,
    hint: f32,
    generation: u64,
}

impl RowHeights {
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn len(&self) -> usize {
        self.heights.len()
    }

    pub(crate) fn height(&self, ix: usize) -> f32 {
        match self.heights.get(ix) {
            Some(RowHeight::Hint(height) | RowHeight::Measured(height)) => *height,
            Some(RowHeight::Unknown) | None => self.hint,
        }
    }

    pub(crate) fn is_measured(&self, ix: usize) -> bool {
        matches!(self.heights.get(ix), Some(RowHeight::Measured(_)))
    }

    fn bump(&mut self) {
        self.generation = self.generation.wrapping_add(1);
    }

    pub(crate) fn reset(&mut self, len: usize) {
        self.heights.clear();
        self.heights.resize(len, RowHeight::Unknown);
        self.bump();
    }

    pub(crate) fn splice(&mut self, range: Range<usize>, count: usize) {
        let end = range.end.min(self.heights.len());
        let start = range.start.min(end);
        self.heights
            .splice(start..end, std::iter::repeat_n(RowHeight::Unknown, count));
        self.bump();
    }

    pub(crate) fn forget(&mut self) {
        if self
            .heights
            .iter()
            .any(|height| *height != RowHeight::Unknown)
        {
            self.heights.fill(RowHeight::Unknown);
            self.bump();
        }
    }

    pub(crate) fn set_hint(&mut self, hint: f32) {
        let hint = if hint.is_finite() { hint.max(0.0) } else { 0.0 };
        if hint == self.hint {
            return;
        }
        if self.hint > 0.0 {
            let old = self.hint;
            for height in self
                .heights
                .iter_mut()
                .filter(|height| **height == RowHeight::Unknown)
            {
                *height = RowHeight::Hint(old);
            }
        }
        self.hint = hint;
        self.bump();
    }

    pub(crate) fn set_row_hint(&mut self, ix: usize, hint: f32) {
        if !hint.is_finite() || hint < 0.0 || self.is_measured(ix) || ix >= self.heights.len() {
            return;
        }
        let changed = (self.height(ix) - hint).abs() >= HEIGHT_EPSILON;
        self.heights[ix] = RowHeight::Hint(hint);
        if changed {
            self.bump();
        }
    }

    pub(crate) fn unmeasure(&mut self, ix: usize) {
        if let Some(height) = self.heights.get_mut(ix)
            && let RowHeight::Measured(value) = *height
        {
            *height = RowHeight::Hint(value);
        }
    }

    pub(crate) fn record(&mut self, ix: usize, height: f32) -> bool {
        if !height.is_finite() || height < 0.0 || ix >= self.heights.len() {
            return false;
        }
        let changed = (self.height(ix) - height).abs() >= HEIGHT_EPSILON;
        let slot = &mut self.heights[ix];
        if changed || !matches!(slot, RowHeight::Measured(_)) {
            *slot = RowHeight::Measured(height);
        }
        if changed {
            self.bump();
        }
        changed
    }
}

pub(crate) fn inject_row_hints(
    list: &ListState,
    heights: &mut RowHeights,
    groups: &[(f32, Vec<usize>)],
) {
    for (hint, rows) in groups {
        for &row in rows {
            list.splice(row..row + 1, 1);
            heights.set_row_hint(row, *hint);
        }
        let _ = list.clone().with_uniform_item_height(px(*hint));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct OverviewCacheKey {
    rows_generation: u64,
    heights_generation: u64,
    header_visible: bool,
    overview_changes: bool,
    track_height_px: u32,
    change_colors: Option<[Hsla; 3]>,
}

#[derive(Default)]
pub(crate) struct OverviewScratch {
    tops: Vec<f64>,
    background: Vec<Option<BgBin>>,
    dividers: Vec<Option<(u8, Hsla)>>,
    foreground: Vec<Option<(u8, bool, Hsla)>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ResolveKey {
    rows_generation: u64,
    header_visible: bool,
    overview_changes: bool,
}

#[derive(Default)]
struct ResolvedTargets {
    changes: Vec<(usize, ChangeKind)>,
    background: Vec<(usize, Range<usize>)>,
    dividers: Vec<(usize, usize)>,
    foreground: Vec<(usize, Range<usize>)>,
}

#[derive(Default)]
pub(crate) struct OverviewCache {
    key: Option<OverviewCacheKey>,
    resolve_key: Option<ResolveKey>,
    markers: DiffOverviewMarkers,
    targets: ResolvedTargets,
    rects: Vec<OverviewRect>,
    scratch: OverviewScratch,
}

impl OverviewCache {
    pub(crate) fn sync(
        &mut self,
        state: &DiffState,
        header_visible: bool,
        overview_changes: bool,
        bounds_height: f32,
        change_colors: Option<OverviewChangeColors>,
        markers: &DiffOverviewMarkers,
    ) {
        let input = ProjectionInput {
            files: state.files(),
            scopes: state.scopes(),
            file_ixs: state.file_ixs(),
            file_rows: state.file_rows(),
            header_rows: state.header_rows(),
            rows: state.rows(),
            collapsed: state.collapsed(),
            row_heights: state.row_heights(),
        };
        self.sync_parts(
            &input,
            state.rows_generation(),
            header_visible,
            overview_changes,
            bounds_height,
            change_colors,
            markers,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_parts(
        &mut self,
        input: &ProjectionInput<'_>,
        rows_generation: u64,
        header_visible: bool,
        overview_changes: bool,
        bounds_height: f32,
        change_colors: Option<OverviewChangeColors>,
        markers: &DiffOverviewMarkers,
    ) -> bool {
        let track_height = track_height_for(bounds_height);
        let key = OverviewCacheKey {
            rows_generation,
            heights_generation: input.row_heights.generation(),
            header_visible,
            overview_changes,
            track_height_px: track_height.ceil() as u32,
            change_colors: overview_changes
                .then_some(change_colors)
                .flatten()
                .map(OverviewChangeColors::as_array),
        };
        let resolve_key = ResolveKey {
            rows_generation,
            header_visible,
            overview_changes,
        };
        let resolved = self.resolve_key == Some(resolve_key) && self.markers.ptr_eq(markers);
        if resolved && self.key.as_ref() == Some(&key) {
            return false;
        }
        if !resolved {
            resolve_targets(
                &mut self.targets,
                input,
                header_visible,
                overview_changes,
                markers.items(),
            );
            self.resolve_key = Some(resolve_key);
            self.markers = markers.clone();
        }
        project_targets(
            &mut self.rects,
            &mut self.scratch,
            input.rows.len(),
            input.row_heights,
            &self.targets,
            markers.items(),
            overview_changes.then_some(change_colors).flatten(),
            bounds_height,
        );
        self.key = Some(key);
        true
    }

    pub(crate) fn rects(&self) -> &[OverviewRect] {
        &self.rects
    }
}

pub(crate) struct ProjectionInput<'a> {
    pub(crate) files: &'a [DiffFile],
    pub(crate) scopes: &'a [Option<DiffFileScope>],
    pub(crate) file_ixs: &'a HashMap<SharedString, usize>,
    pub(crate) file_rows: &'a [FileRows],
    pub(crate) header_rows: &'a [usize],
    pub(crate) rows: &'a [DisplayRow],
    pub(crate) collapsed: &'a HashSet<SharedString>,
    pub(crate) row_heights: &'a RowHeights,
}

struct Projection<'a> {
    tops: &'a [f64],
    total: f64,
    track_height: f64,
    bins: usize,
}

impl Projection<'_> {
    fn floor_y(&self, row: usize) -> usize {
        ((self.tops[row] * self.track_height) / self.total).floor() as usize
    }

    fn bin(&self, row: usize) -> usize {
        self.floor_y(row).min(self.bins - 1)
    }

    fn bins_for(&self, range: Range<usize>) -> (usize, usize) {
        let y0 = self.bin(range.start);
        let y_last = self.bin(range.end - 1);
        let end_floor = if range.end + 1 >= self.tops.len() {
            self.bins
        } else {
            self.floor_y(range.end)
        };
        (y0, end_floor.max(y_last + 1).min(self.bins))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChangeKind {
    Added,
    Removed,
    Modified,
}

#[derive(Clone, Copy)]
struct BgBin {
    priority: u8,
    color: Hsla,
    change: Option<ChangeKind>,
}

pub(crate) fn effective_first_row(rows: &[DisplayRow], header_visible: bool) -> usize {
    if !header_visible && rows.len() > 1 && matches!(rows[0], DisplayRow::File(_)) {
        1
    } else {
        0
    }
}

pub(crate) fn resolve_target(
    target: &DiffOverviewTarget,
    input: &ProjectionInput<'_>,
    first_row: usize,
) -> Option<Range<usize>> {
    match target {
        DiffOverviewTarget::Line(pos) => {
            if let Some(row) = source_row_for(input.file_rows, input.files, input.file_ixs, pos) {
                return (row >= first_row).then_some(row..row + 1);
            }
            if is_line_in_scope_in_files(input.files, input.file_ixs, input.scopes, pos) {
                collapsed_header_range(pos.path(), input, first_row)
            } else {
                None
            }
        }
        DiffOverviewTarget::Range(range) => {
            let direct = source_row_for(
                input.file_rows,
                input.files,
                input.file_ixs,
                &range.start_position(),
            )
            .zip(source_row_for(
                input.file_rows,
                input.files,
                input.file_ixs,
                &range.end_position(),
            ));
            let (a, b) = if let Some(pair) = direct {
                pair
            } else {
                let clipped = clip_diff_range(input.files, input.file_ixs, range)?;
                let start = source_row_for(
                    input.file_rows,
                    input.files,
                    input.file_ixs,
                    &clipped.start_position(),
                );
                let end = source_row_for(
                    input.file_rows,
                    input.files,
                    input.file_ixs,
                    &clipped.end_position(),
                );
                match (start, end) {
                    (Some(a), Some(b)) => (a, b),
                    (Some(a), None) | (None, Some(a)) => (a, a),
                    (None, None) => {
                        if is_range_in_scope_in_files(
                            input.files,
                            input.file_ixs,
                            input.scopes,
                            &clipped,
                        ) {
                            return collapsed_header_range(range.path(), input, first_row);
                        }
                        return None;
                    }
                }
            };
            let start = a.min(b).max(first_row);
            let end = a.max(b) + 1;
            (start < end).then_some(start..end)
        }
        DiffOverviewTarget::File(path) => {
            let file_ix = input.file_ixs.get(path).copied()?;
            let start = input.header_rows.get(file_ix).copied()?.max(first_row);
            let end = input
                .header_rows
                .get(file_ix + 1)
                .copied()
                .unwrap_or(input.rows.len());
            (start < end).then_some(start..end)
        }
        DiffOverviewTarget::FileHeader(path) => {
            let file_ix = input.file_ixs.get(path).copied()?;
            let row = input.header_rows.get(file_ix).copied()?;
            (row >= first_row).then_some(row..row + 1)
        }
    }
}

fn collapsed_header_range(
    path: &SharedString,
    input: &ProjectionInput<'_>,
    first_row: usize,
) -> Option<Range<usize>> {
    let file_ix = input.file_ixs.get(path).copied()?;
    if !input.collapsed.contains(path) {
        return None;
    }
    let row = input.header_rows.get(file_ix).copied()?;
    (row >= first_row).then_some(row..row + 1)
}

fn track_height_for(bounds_height: f32) -> f32 {
    if bounds_height.is_finite() {
        (bounds_height - 2.0 * TRACK_PADDING_Y).max(0.0)
    } else {
        0.0
    }
}

#[cfg(test)]
pub(crate) fn compute_overview_rects(
    input: &ProjectionInput<'_>,
    header_visible: bool,
    change_colors: Option<OverviewChangeColors>,
    markers: &[DiffOverviewMarker],
    bounds_height: f32,
) -> Vec<OverviewRect> {
    let mut targets = ResolvedTargets::default();
    resolve_targets(
        &mut targets,
        input,
        header_visible,
        change_colors.is_some(),
        markers,
    );
    let mut rects = Vec::new();
    project_targets(
        &mut rects,
        &mut OverviewScratch::default(),
        input.rows.len(),
        input.row_heights,
        &targets,
        markers,
        change_colors,
        bounds_height,
    );
    rects
}

fn resolve_targets(
    targets: &mut ResolvedTargets,
    input: &ProjectionInput<'_>,
    header_visible: bool,
    overview_changes: bool,
    markers: &[DiffOverviewMarker],
) {
    targets.changes.clear();
    targets.background.clear();
    targets.dividers.clear();
    targets.foreground.clear();
    if input.rows.is_empty() {
        return;
    }
    let first_row = effective_first_row(input.rows, header_visible);
    if overview_changes {
        for (row_ix, row) in input.rows.iter().enumerate().skip(first_row) {
            let DisplayRow::Code {
                original,
                modified,
                change: RowChange::Changed,
                ..
            } = row
            else {
                continue;
            };
            let kind = match (original.is_some(), modified.is_some()) {
                (false, true) => ChangeKind::Added,
                (true, false) => ChangeKind::Removed,
                (true, true) => ChangeKind::Modified,
                (false, false) => continue,
            };
            targets.changes.push((row_ix, kind));
        }
    }
    for (ix, marker) in markers.iter().enumerate() {
        let Some(rows) = resolve_target(&marker.target, input, first_row) else {
            continue;
        };
        match marker.lane {
            DiffOverviewLane::Background => targets.background.push((ix, rows)),
            DiffOverviewLane::Divider => targets.dividers.push((ix, rows.start)),
            DiffOverviewLane::Foreground | DiffOverviewLane::Wide => {
                targets.foreground.push((ix, rows))
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn project_targets(
    rects: &mut Vec<OverviewRect>,
    scratch: &mut OverviewScratch,
    row_count: usize,
    row_heights: &RowHeights,
    targets: &ResolvedTargets,
    markers: &[DiffOverviewMarker],
    change_colors: Option<OverviewChangeColors>,
    bounds_height: f32,
) {
    rects.clear();
    if row_count == 0 {
        return;
    }
    let track_height = track_height_for(bounds_height);
    let bins = track_height.ceil() as usize;
    if bins == 0 {
        return;
    }

    let OverviewScratch {
        tops,
        background,
        dividers,
        foreground,
    } = scratch;
    tops.clear();
    tops.reserve(row_count + 1);
    let mut y = 0.0f64;
    tops.push(y);
    for ix in 0..row_count {
        y += f64::from(row_heights.height(ix));
        tops.push(y);
    }
    if !y.is_finite() || y <= 0.0 {
        return;
    }
    let proj = Projection {
        tops,
        total: y,
        track_height: f64::from(track_height),
        bins,
    };

    let change_colors = change_colors.filter(|_| !targets.changes.is_empty());
    if change_colors.is_some() || !targets.background.is_empty() {
        background.clear();
        background.resize(bins, None);
        if let Some(colors) = change_colors {
            fill_change_bins(background, &targets.changes, &proj, colors);
        }
        fill_background_marker_bins(background, &targets.background, markers, &proj);
        coalesce_bins(background, rects, |bin| Some((BG_X, BG_WIDTH, bin.color)));
    }

    if !targets.dividers.is_empty() {
        dividers.clear();
        dividers.resize(bins, None);
        fill_dividers(dividers, &targets.dividers, markers, &proj);
        coalesce_bins(dividers, rects, |&(_, color)| {
            Some((DIVIDER_X, DIVIDER_WIDTH, color))
        });
    }

    if !targets.foreground.is_empty() {
        foreground.clear();
        foreground.resize(bins, None);
        fill_foreground_bins(foreground, &targets.foreground, markers, &proj);
        coalesce_bins(foreground, rects, |&(_, is_wide, color)| {
            let (x, width) = if is_wide {
                (WIDE_X, WIDE_WIDTH)
            } else {
                (FG_X, FG_WIDTH)
            };
            Some((x, width, color))
        });
    }
}

fn fill_change_bins(
    bg_bins: &mut [Option<BgBin>],
    changes: &[(usize, ChangeKind)],
    proj: &Projection<'_>,
    colors: OverviewChangeColors,
) {
    for &(row, kind) in changes {
        let (y0, y1) = proj.bins_for(row..row + 1);
        for bin in &mut bg_bins[y0..y1] {
            match bin {
                None => {
                    *bin = Some(change_bin(kind, colors));
                }
                Some(existing) => {
                    let upgrade = matches!(
                        (existing.change, kind),
                        (Some(ChangeKind::Added), ChangeKind::Removed)
                            | (Some(ChangeKind::Removed), ChangeKind::Added)
                            | (
                                Some(ChangeKind::Added | ChangeKind::Removed),
                                ChangeKind::Modified
                            )
                    );
                    if upgrade {
                        *existing = change_bin(ChangeKind::Modified, colors);
                    }
                }
            }
        }
    }
}

fn change_bin(kind: ChangeKind, colors: OverviewChangeColors) -> BgBin {
    match kind {
        ChangeKind::Added => BgBin {
            priority: 2,
            color: colors.added,
            change: Some(ChangeKind::Added),
        },
        ChangeKind::Removed => BgBin {
            priority: 2,
            color: colors.removed,
            change: Some(ChangeKind::Removed),
        },
        ChangeKind::Modified => BgBin {
            priority: 3,
            color: colors.modified,
            change: Some(ChangeKind::Modified),
        },
    }
}

fn fill_background_marker_bins(
    bg_bins: &mut [Option<BgBin>],
    targets: &[(usize, Range<usize>)],
    markers: &[DiffOverviewMarker],
    proj: &Projection<'_>,
) {
    let bins = bg_bins.len();
    for (ix, rows) in targets {
        let marker = &markers[*ix];
        let (y0, y1) = proj.bins_for(rows.clone());
        let (y0, y1) = expand_bins(y0, y1, marker.min_height, bins);
        for slot in &mut bg_bins[y0..y1] {
            if slot.is_none_or(|existing| marker.priority >= existing.priority) {
                *slot = Some(BgBin {
                    priority: marker.priority,
                    color: marker.color,
                    change: None,
                });
            }
        }
    }
}

fn fill_dividers(
    div_bins: &mut [Option<(u8, Hsla)>],
    targets: &[(usize, usize)],
    markers: &[DiffOverviewMarker],
    proj: &Projection<'_>,
) {
    for &(ix, row) in targets {
        let marker = &markers[ix];
        let y = proj.bin(row);
        if div_bins[y].is_none_or(|(priority, _)| marker.priority >= priority) {
            div_bins[y] = Some((marker.priority, marker.color));
        }
    }
}

fn fill_foreground_bins(
    fg_bins: &mut [Option<(u8, bool, Hsla)>],
    targets: &[(usize, Range<usize>)],
    markers: &[DiffOverviewMarker],
    proj: &Projection<'_>,
) {
    let bins = fg_bins.len();
    for (ix, rows) in targets {
        let marker = &markers[*ix];
        let (y0, y1) = proj.bins_for(rows.clone());
        let (y0, y1) = expand_bins(y0, y1, marker.min_height, bins);
        let is_wide = marker.lane == DiffOverviewLane::Wide;
        for slot in &mut fg_bins[y0..y1] {
            if slot.is_none_or(|(priority, wide, _)| (marker.priority, is_wide) >= (priority, wide))
            {
                *slot = Some((marker.priority, is_wide, marker.color));
            }
        }
    }
}

fn coalesce_bins<T>(
    bins: &[Option<T>],
    rects: &mut Vec<OverviewRect>,
    extract: impl Fn(&T) -> Option<(f32, f32, Hsla)>,
) {
    let mut active: Option<(usize, f32, f32, Hsla)> = None;
    for (y, slot) in bins.iter().enumerate() {
        let next = slot.as_ref().and_then(&extract);
        match (active, next) {
            (Some((start_y, ax, aw, acolor)), Some((nx, nw, ncolor)))
                if ax == nx && aw == nw && acolor == ncolor =>
            {
                active = Some((start_y, ax, aw, acolor));
            }
            (Some((start_y, ax, aw, acolor)), next) => {
                rects.push(OverviewRect {
                    x: ax,
                    y: start_y as f32,
                    width: aw,
                    height: (y - start_y) as f32,
                    color: acolor,
                });
                active = next.map(|(nx, nw, ncolor)| (y, nx, nw, ncolor));
            }
            (None, Some((nx, nw, ncolor))) => {
                active = Some((y, nx, nw, ncolor));
            }
            (None, None) => {}
        }
    }
    if let Some((start_y, ax, aw, acolor)) = active {
        rects.push(OverviewRect {
            x: ax,
            y: start_y as f32,
            width: aw,
            height: (bins.len() - start_y) as f32,
            color: acolor,
        });
    }
}

fn expand_bins(y0: usize, y1: usize, min_height: f32, bins: usize) -> (usize, usize) {
    let target = (min_height.ceil() as usize).min(bins);
    let span = y1.saturating_sub(y0);
    if span >= target {
        return (y0, y1);
    }
    let deficit = target - span;
    let before = deficit / 2;
    let mut start = y0.saturating_sub(before);
    let mut end = start + target;
    if end > bins {
        end = bins;
        start = end.saturating_sub(target);
    }
    (start, end)
}
