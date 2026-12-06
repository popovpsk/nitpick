const PROBE_RATIO: f32 = 0.10;
const PROBE_MIN: f32 = 40.0;
const PROBE_MAX: f32 = 64.0;
const HYSTERESIS: f32 = 16.0;
const JUMP_RELEASE_SCROLL: f32 = 24.0;
const HEADER_VISIBLE_TOP_SLACK: f32 = -4.0;
const HEADER_VISIBLE_BOTTOM_MARGIN: f32 = 8.0;
const COLLAPSE_ROOM_FOR_NEXT: f32 = 72.0;
const NEXT_VISIBLE_BOTTOM_MARGIN: f32 = 24.0;
const FAR_EDGE: f32 = 1_000_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedItem {
    pub file: usize,
    pub collapsed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeaderRect {
    pub index: usize,
    pub top: f32,
    pub bottom: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeedViewport {
    pub height: f32,
}

impl FeedViewport {
    pub fn reading_line(self) -> f32 {
        if !self.height.is_finite() || self.height <= 0.0 {
            return 0.0;
        }
        (self.height * PROBE_RATIO).clamp(PROBE_MIN.min(self.height * 0.5), PROBE_MAX)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollapseAnchor {
    KeepPosition,
    AnchorCollapsedHeader(usize),
    ScrollToFile(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StickyHeader {
    pub index: usize,
    pub top: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct JumpTarget {
    index: usize,
    scroll_travel: f32,
    scroll_dir: i8,
    seen_in_spans: bool,
    just_jumped: bool,
}

#[derive(Debug, Clone, Copy)]
struct FileSpan {
    index: usize,
    top: f32,
    bottom: f32,
    collapsed: bool,
}

#[derive(Debug, Default, Clone)]
pub struct FeedFocus {
    active: Option<usize>,
    jump_target: Option<JumpTarget>,
    last_top_header: Option<usize>,
    last_scroll_dir: i8,
    last_headers: Vec<HeaderRect>,
    prev_headers: Vec<HeaderRect>,
    scratch_spans: Vec<FileSpan>,
    last_frame_delta: f32,
    last_viewport_height: f32,
    suppress_scroll_delta: bool,
}

impl FeedFocus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset(&mut self) {
        self.active = None;
        self.jump_target = None;
        self.last_top_header = None;
        self.last_scroll_dir = 0;
        self.last_headers.clear();
        self.prev_headers.clear();
        self.scratch_spans.clear();
        self.last_frame_delta = 0.0;
        self.last_viewport_height = 0.0;
        self.suppress_scroll_delta = false;
    }

    pub fn suppress_next_scroll(&mut self) {
        self.suppress_scroll_delta = true;
    }

    pub fn active(&self) -> Option<usize> {
        self.active
    }

    pub fn is_pinned(&self) -> bool {
        self.jump_target.is_some()
    }

    pub fn last_frame_delta(&self) -> f32 {
        self.last_frame_delta
    }

    pub fn pin(&mut self, index: usize) {
        self.active = Some(index);
        self.jump_target = Some(JumpTarget {
            index,
            scroll_travel: 0.0,
            scroll_dir: 0,
            seen_in_spans: false,
            just_jumped: true,
        });
    }

    pub fn note_user_scroll(&mut self, delta_y: f32) {
        if !delta_y.is_finite() || delta_y == 0.0 {
            return;
        }
        let dir = if delta_y > 0.0 { 1 } else { -1 };
        self.last_scroll_dir = dir;
        if let Some(target) = &mut self.jump_target {
            if target.scroll_dir != 0 && target.scroll_dir != dir {
                target.scroll_travel = delta_y.abs();
            } else {
                target.scroll_travel += delta_y.abs();
            }
            target.scroll_dir = dir;
        }
    }

    pub fn note_line_hover(&mut self, index: usize, items: &[FeedItem]) -> Option<usize> {
        let item = items.get(index)?;
        if !self.last_headers.is_empty() || self.jump_target.is_some() || item.collapsed {
            return self.active;
        }
        self.active = Some(index);
        self.active
    }

    pub fn sync_frame(
        &mut self,
        items: &[FeedItem],
        headers: &[HeaderRect],
        viewport: FeedViewport,
    ) -> Option<usize> {
        self.last_frame_delta = 0.0;
        if items.is_empty() {
            self.reset();
            return None;
        }
        if self.active.is_some_and(|ix| ix >= items.len()) {
            self.active = None;
        }
        if self
            .jump_target
            .is_some_and(|target| target.index >= items.len())
        {
            self.jump_target = None;
        }

        std::mem::swap(&mut self.prev_headers, &mut self.last_headers);
        self.last_headers.clear();
        self.last_headers.extend(
            headers
                .iter()
                .copied()
                .filter(|h| h.index < items.len() && h.top.is_finite() && h.bottom.is_finite()),
        );
        self.last_headers.reverse();
        self.last_headers.sort_by_key(|h| h.index);
        self.last_headers.dedup_by_key(|h| h.index);

        let just_jumped = self
            .jump_target
            .as_mut()
            .is_some_and(|target| std::mem::take(&mut target.just_jumped));

        let height_changed = self.last_viewport_height > 0.0
            && (self.last_viewport_height - viewport.height).abs() >= 0.5;
        self.last_viewport_height = viewport.height;
        let suppress = std::mem::take(&mut self.suppress_scroll_delta) || height_changed;

        if !just_jumped
            && !suppress
            && let Some(delta_y) = measure_scroll_delta(&self.prev_headers, &self.last_headers)
        {
            self.last_frame_delta = delta_y;
            self.note_user_scroll(delta_y);
        }

        if self.last_headers.is_empty() {
            if let Some(target) = self.jump_target {
                self.active = Some(target.index);
                if !just_jumped || target.scroll_travel >= JUMP_RELEASE_SCROLL {
                    self.jump_target = None;
                }
                return self.active;
            }
            if !self.prev_headers.is_empty() && self.last_scroll_dir != 0 {
                let inferred = if self.last_scroll_dir > 0 {
                    self.prev_headers.last().and_then(|h| {
                        (h.index..items.len())
                            .find(|&i| !items[i].collapsed)
                            .or_else(|| {
                                self.prev_headers
                                    .iter()
                                    .rev()
                                    .map(|h| h.index)
                                    .find(|&i| !items[i].collapsed)
                            })
                    })
                } else {
                    let first = self.prev_headers[0].index;
                    (0..first).rev().find(|&i| !items[i].collapsed)
                };
                if let Some(ix) = inferred {
                    self.active = Some(ix);
                    return self.active;
                }
            }
            if let Some(active) = self.active
                && !items[active].collapsed
            {
                return Some(active);
            }
            if let Some(top) = self.last_top_header.filter(|&ix| ix < items.len()) {
                let inferred = if self.last_scroll_dir < 0 {
                    (0..top).rev().find(|&i| !items[i].collapsed)
                } else {
                    (top..items.len()).find(|&i| !items[i].collapsed)
                };
                if let Some(ix) = inferred {
                    self.active = Some(ix);
                    return self.active;
                }
            }
            return self.active;
        }

        self.last_top_header = Some(self.last_headers[0].index);
        reconstruct_spans(
            items,
            &self.last_headers,
            viewport.height,
            &mut self.scratch_spans,
        );
        let probe = viewport.reading_line();

        if let Some(mut target) = self.jump_target {
            if jump_still_active(&mut target, &self.scratch_spans, probe, viewport.height) {
                self.jump_target = Some(target);
                self.active = Some(target.index);
                return self.active;
            }
            self.jump_target = None;
        }

        let picked = pick_from_spans(&self.scratch_spans, self.active, probe, viewport.height);
        if picked.is_some() {
            self.active = picked;
        }
        self.active
    }

    pub fn sticky_header(&self, items: &[FeedItem], sticky_height: f32) -> Option<StickyHeader> {
        if items.is_empty() || !sticky_height.is_finite() || sticky_height <= 0.0 {
            return None;
        }
        let Some(&first) = self.last_headers.first() else {
            return self
                .active
                .filter(|&ix| ix < items.len() && !items[ix].collapsed)
                .map(|index| StickyHeader { index, top: 0.0 });
        };
        if first.top > 0.5 {
            let prev = first.index.checked_sub(1)?;
            if items[prev].collapsed {
                return None;
            }
            return Some(StickyHeader {
                index: prev,
                top: (first.top - sticky_height).min(0.0),
            });
        }
        if first.top < -0.5 {
            if items[first.index].collapsed {
                return None;
            }
            let top = match self.last_headers.get(1) {
                Some(second) if second.top < sticky_height => (second.top - sticky_height).min(0.0),
                _ => 0.0,
            };
            return Some(StickyHeader {
                index: first.index,
                top,
            });
        }
        None
    }

    pub fn plan_collapse(
        &self,
        collapsed_index: usize,
        next_index: Option<usize>,
        viewport: FeedViewport,
    ) -> CollapseAnchor {
        let collapsed_header = self.header_rect(collapsed_index);
        let header_visible = collapsed_header.is_some_and(|h| {
            h.top >= HEADER_VISIBLE_TOP_SLACK
                && h.top < viewport.height - HEADER_VISIBLE_BOTTOM_MARGIN
        });
        let Some(next) = next_index else {
            return if header_visible {
                CollapseAnchor::KeepPosition
            } else {
                CollapseAnchor::AnchorCollapsedHeader(collapsed_index)
            };
        };
        if next == collapsed_index + 1 {
            let room_for_next = collapsed_header.is_some_and(|h| {
                h.top >= HEADER_VISIBLE_TOP_SLACK
                    && h.bottom < viewport.height - COLLAPSE_ROOM_FOR_NEXT
            });
            return if room_for_next {
                CollapseAnchor::KeepPosition
            } else {
                CollapseAnchor::AnchorCollapsedHeader(collapsed_index)
            };
        }
        let next_visible = next > collapsed_index
            && self.header_rect(next).is_some_and(|h| {
                h.top >= 0.0 && h.top < viewport.height - NEXT_VISIBLE_BOTTOM_MARGIN
            });
        if header_visible && next_visible {
            CollapseAnchor::KeepPosition
        } else {
            CollapseAnchor::ScrollToFile(next)
        }
    }

    fn header_rect(&self, index: usize) -> Option<HeaderRect> {
        self.last_headers.iter().copied().find(|h| h.index == index)
    }
}

fn measure_scroll_delta(prev: &[HeaderRect], curr: &[HeaderRect]) -> Option<f32> {
    if prev.is_empty() || curr.is_empty() {
        return None;
    }
    let mut i = 0;
    let mut j = 0;
    while i < prev.len() && j < curr.len() {
        match prev[i].index.cmp(&curr[j].index) {
            std::cmp::Ordering::Less => i += 1,
            std::cmp::Ordering::Greater => j += 1,
            std::cmp::Ordering::Equal => {
                let delta = prev[i].top - curr[j].top;
                if delta.abs() > 0.25 {
                    return Some(delta);
                }
                i += 1;
                j += 1;
            }
        }
    }
    None
}

fn reconstruct_spans(
    items: &[FeedItem],
    headers: &[HeaderRect],
    viewport_height: f32,
    spans: &mut Vec<FileSpan>,
) {
    spans.clear();
    let first = headers[0];
    if first.index > 0 && first.top > 0.0 {
        let prev = first.index - 1;
        spans.push(FileSpan {
            index: prev,
            top: -FAR_EDGE,
            bottom: first.top,
            collapsed: items[prev].collapsed,
        });
    }
    for (i, &header) in headers.iter().enumerate() {
        let collapsed = items[header.index].collapsed;
        let bottom = match headers.get(i + 1) {
            Some(next) => next.top.max(header.bottom),
            None if collapsed => header.bottom,
            None => (viewport_height + FAR_EDGE).max(header.bottom),
        };
        spans.push(FileSpan {
            index: header.index,
            top: header.top,
            bottom,
            collapsed,
        });
    }
}

fn jump_still_active(
    target: &mut JumpTarget,
    spans: &[FileSpan],
    probe: f32,
    viewport_height: f32,
) -> bool {
    let visible_span = spans
        .iter()
        .find(|s| s.index == target.index && s.bottom > 0.0 && s.top < viewport_height);
    let Some(span) = visible_span else {
        return if target.seen_in_spans {
            false
        } else {
            target.scroll_travel < JUMP_RELEASE_SCROLL
        };
    };
    if span.top <= probe + HYSTERESIS && span.bottom >= probe - HYSTERESIS {
        return false;
    }
    target.seen_in_spans = true;
    target.scroll_travel < JUMP_RELEASE_SCROLL
}

fn pick_from_spans(
    spans: &[FileSpan],
    current: Option<usize>,
    probe: f32,
    viewport_height: f32,
) -> Option<usize> {
    let has_expanded = spans
        .iter()
        .any(|s| !s.collapsed && s.bottom > 0.0 && s.top < viewport_height);
    let eligible = |s: &&FileSpan| {
        s.bottom > 0.0 && s.top < viewport_height && (!has_expanded || !s.collapsed)
    };
    if let Some(cur) = current
        && let Some(span) = spans.iter().filter(eligible).find(|s| s.index == cur)
        && span.top <= probe + HYSTERESIS
        && span.bottom >= probe - HYSTERESIS
    {
        return Some(cur);
    }
    if let Some(span) = spans
        .iter()
        .filter(eligible)
        .find(|s| s.top <= probe && probe < s.bottom)
    {
        return Some(span.index);
    }
    spans
        .iter()
        .filter(eligible)
        .min_by(|a, b| {
            let da = distance_to_probe(**a, probe);
            let db = distance_to_probe(**b, probe);
            da.total_cmp(&db).then_with(|| {
                let a_below = a.top >= probe;
                let b_below = b.top >= probe;
                b_below.cmp(&a_below).then_with(|| a.index.cmp(&b.index))
            })
        })
        .map(|s| s.index)
}

fn distance_to_probe(span: FileSpan, probe: f32) -> f32 {
    if probe < span.top {
        span.top - probe
    } else if probe > span.bottom {
        probe - span.bottom
    } else {
        0.0
    }
}
