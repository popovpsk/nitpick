use std::{
    collections::{BTreeSet, HashMap},
    ops::Range,
    rc::Rc,
};

use gpui::{ElementId, Hsla, SharedString};

use super::{DiffLinePosition, DiffLineRange, DiffSide};

#[derive(Clone, Debug)]
pub struct DiffAnnotation {
    id: ElementId,
    path: SharedString,
    position: Option<DiffLinePosition>,
}

impl DiffAnnotation {
    pub fn line(id: impl Into<ElementId>, position: DiffLinePosition) -> Self {
        Self {
            id: id.into(),
            path: position.path().clone(),
            position: Some(position),
        }
    }

    pub fn file(id: impl Into<ElementId>, path: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            path: path.into(),
            position: None,
        }
    }

    pub fn id(&self) -> &ElementId {
        &self.id
    }

    pub fn path(&self) -> &SharedString {
        &self.path
    }

    pub fn position(&self) -> Option<&DiffLinePosition> {
        self.position.as_ref()
    }
}

#[derive(Clone, Debug)]
pub struct DiffDecoration {
    range: DiffLineRange,
    background: Option<Hsla>,
}

impl DiffDecoration {
    pub fn new(range: DiffLineRange) -> Self {
        Self {
            range,
            background: None,
        }
    }

    pub fn with_background(mut self, background: impl Into<Hsla>) -> Self {
        self.background = Some(background.into());
        self
    }

    pub fn range(&self) -> &DiffLineRange {
        &self.range
    }

    pub fn background(&self) -> Option<Hsla> {
        self.background
    }
}

#[derive(Clone, Debug)]
pub struct DiffSpanHighlight {
    position: DiffLinePosition,
    span: Range<usize>,
    background: Option<Hsla>,
    foreground: Option<Hsla>,
    underlined: bool,
}

impl DiffSpanHighlight {
    pub fn new(position: DiffLinePosition, span: Range<usize>) -> Self {
        Self {
            position,
            span,
            background: None,
            foreground: None,
            underlined: false,
        }
    }

    pub fn with_underline(mut self) -> Self {
        self.underlined = true;
        self
    }

    pub fn with_background(mut self, background: impl Into<Hsla>) -> Self {
        self.background = Some(background.into());
        self
    }

    pub fn with_foreground(mut self, foreground: impl Into<Hsla>) -> Self {
        self.foreground = Some(foreground.into());
        self
    }

    pub fn position(&self) -> &DiffLinePosition {
        &self.position
    }

    pub fn span(&self) -> Range<usize> {
        self.span.clone()
    }

    pub fn background(&self) -> Option<Hsla> {
        self.background
    }

    pub fn foreground(&self) -> Option<Hsla> {
        self.foreground
    }

    pub(crate) fn is_underlined(&self) -> bool {
        self.underlined
    }
}

#[derive(Clone, Debug)]
pub struct DiffGutterMarker {
    id: ElementId,
    position: DiffLinePosition,
    label: SharedString,
}

impl DiffGutterMarker {
    pub fn new(id: impl Into<ElementId>, position: DiffLinePosition) -> Self {
        Self {
            id: id.into(),
            position,
            label: SharedString::default(),
        }
    }

    pub fn with_label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self
    }

    pub fn id(&self) -> &ElementId {
        &self.id
    }

    pub fn position(&self) -> &DiffLinePosition {
        &self.position
    }

    pub fn label(&self) -> &SharedString {
        &self.label
    }
}

#[derive(Default)]
struct AnnotationsInner {
    items: Vec<DiffAnnotation>,
    lines: HashMap<DiffLinePosition, Vec<usize>>,
    files: HashMap<SharedString, Vec<usize>>,
}

#[derive(Clone)]
pub struct DiffAnnotations(Rc<AnnotationsInner>);

impl Default for DiffAnnotations {
    fn default() -> Self {
        thread_local! {
            static EMPTY: DiffAnnotations = DiffAnnotations(Rc::new(AnnotationsInner::default()));
        }
        EMPTY.with(Clone::clone)
    }
}

impl FromIterator<DiffAnnotation> for DiffAnnotations {
    fn from_iter<T: IntoIterator<Item = DiffAnnotation>>(iter: T) -> Self {
        Self::new(iter)
    }
}

impl DiffAnnotations {
    pub fn new(annotations: impl IntoIterator<Item = DiffAnnotation>) -> Self {
        let items: Vec<DiffAnnotation> = annotations.into_iter().collect();
        if items.is_empty() {
            return Self::default();
        }
        let mut lines: HashMap<DiffLinePosition, Vec<usize>> = HashMap::new();
        let mut files: HashMap<SharedString, Vec<usize>> = HashMap::new();
        for (ix, annotation) in items.iter().enumerate() {
            match &annotation.position {
                Some(position) => lines.entry(position.clone()).or_default().push(ix),
                None => files.entry(annotation.path.clone()).or_default().push(ix),
            }
        }
        Self(Rc::new(AnnotationsInner {
            items,
            lines,
            files,
        }))
    }

    pub fn is_empty(&self) -> bool {
        self.0.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.items.len()
    }

    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub fn items(&self) -> &[DiffAnnotation] {
        &self.0.items
    }

    pub fn line_indices(&self, position: &DiffLinePosition) -> &[usize] {
        self.0.lines.get(position).map_or(&[], Vec::as_slice)
    }

    pub fn file_indices(&self, path: &str) -> &[usize] {
        self.0.files.get(path).map_or(&[], Vec::as_slice)
    }

    pub fn at_line(&self, position: &DiffLinePosition) -> impl Iterator<Item = &DiffAnnotation> {
        self.line_indices(position)
            .iter()
            .map(|&ix| &self.0.items[ix])
    }

    pub fn at_file(&self, path: &str) -> impl Iterator<Item = &DiffAnnotation> {
        self.file_indices(path).iter().map(|&ix| &self.0.items[ix])
    }
}

#[derive(Clone, Copy)]
struct DecorationSpan {
    start: usize,
    end: usize,
    decoration_ix: usize,
}

#[derive(Default)]
struct DecorationsInner {
    items: Vec<DiffDecoration>,
    files: HashMap<SharedString, [Vec<DecorationSpan>; 2]>,
}

#[derive(Clone)]
pub struct DiffDecorations(Rc<DecorationsInner>);

impl Default for DiffDecorations {
    fn default() -> Self {
        thread_local! {
            static EMPTY: DiffDecorations = DiffDecorations(Rc::new(DecorationsInner::default()));
        }
        EMPTY.with(Clone::clone)
    }
}

impl FromIterator<DiffDecoration> for DiffDecorations {
    fn from_iter<T: IntoIterator<Item = DiffDecoration>>(iter: T) -> Self {
        Self::new(iter)
    }
}

type SideIntervals = [Vec<DecorationSpan>; 2];

impl DiffDecorations {
    pub fn new(decorations: impl IntoIterator<Item = DiffDecoration>) -> Self {
        let items: Vec<DiffDecoration> = decorations.into_iter().collect();
        if items.is_empty() {
            return Self::default();
        }
        let mut grouped: HashMap<SharedString, SideIntervals> = HashMap::new();
        for (decoration_ix, decoration) in items.iter().enumerate() {
            let range = &decoration.range;
            let sides = grouped.entry(range.path().clone()).or_default();
            if range.is_single_side() {
                let start = range.start().min(range.end());
                let end = range.start().max(range.end());
                sides[range.side() as usize].push(DecorationSpan {
                    start,
                    end,
                    decoration_ix,
                });
            } else {
                sides[range.side() as usize].push(DecorationSpan {
                    start: range.start(),
                    end: usize::MAX,
                    decoration_ix,
                });
                sides[range.end_side() as usize].push(DecorationSpan {
                    start: 1,
                    end: range.end(),
                    decoration_ix,
                });
            }
        }
        let files = grouped
            .into_iter()
            .map(|(path, [original, modified])| {
                (
                    path,
                    [build_side_spans(original), build_side_spans(modified)],
                )
            })
            .collect();
        Self(Rc::new(DecorationsInner { items, files }))
    }

    pub fn is_empty(&self) -> bool {
        self.0.items.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.items.len()
    }

    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub fn at(&self, path: &str, side: DiffSide, line: usize) -> Option<&DiffDecoration> {
        let spans = &self.0.files.get(path)?[side as usize];
        let ix = spans.partition_point(|span| span.start <= line);
        let span = ix.checked_sub(1).map(|i| &spans[i])?;
        (line <= span.end).then(|| &self.0.items[span.decoration_ix])
    }

    pub fn at_position(&self, position: &DiffLinePosition) -> Option<&DiffDecoration> {
        self.at(position.path(), position.side(), position.line())
    }
}

fn build_side_spans(intervals: Vec<DecorationSpan>) -> Vec<DecorationSpan> {
    if intervals.is_empty() || intervals.windows(2).all(|w| w[0].end < w[1].start) {
        return intervals;
    }
    let mut events = Vec::with_capacity(intervals.len() * 2);
    for span in intervals {
        events.push((span.start, false, false, span.decoration_ix));
        events.push((span.end, true, true, span.decoration_ix));
    }
    events.sort_unstable();
    let mut active = BTreeSet::new();
    let mut spans: Vec<DecorationSpan> = Vec::new();
    let mut prev_cursor: Option<(usize, bool)> = None;
    let mut ix = 0;
    while ix < events.len() {
        let (line, after, _, _) = events[ix];
        if let (Some((prev_line, prev_after)), Some(&winner)) = (prev_cursor, active.last())
            && let Some(start) = if prev_after {
                prev_line.checked_add(1)
            } else {
                Some(prev_line)
            }
            && let Some(end) = if after {
                Some(line)
            } else {
                line.checked_sub(1)
            }
            && start <= end
        {
            if let Some(last) = spans.last_mut()
                && last.decoration_ix == winner
                && last.end.checked_add(1) == Some(start)
            {
                last.end = end;
            } else {
                spans.push(DecorationSpan {
                    start,
                    end,
                    decoration_ix: winner,
                });
            }
        }
        while ix < events.len() && events[ix].0 == line && events[ix].1 == after {
            let (_, _, is_remove, dec_ix) = events[ix];
            if is_remove {
                active.remove(&dec_ix);
            } else {
                active.insert(dec_ix);
            }
            ix += 1;
        }
        prev_cursor = Some((line, after));
    }
    spans
}

#[derive(Default)]
struct SpanHighlightsInner {
    lines: HashMap<DiffLinePosition, Vec<DiffSpanHighlight>>,
    count: usize,
}

#[derive(Clone)]
pub struct DiffSpanHighlights(Rc<SpanHighlightsInner>);

impl Default for DiffSpanHighlights {
    fn default() -> Self {
        thread_local! {
            static EMPTY: DiffSpanHighlights = DiffSpanHighlights(Rc::new(SpanHighlightsInner::default()));
        }
        EMPTY.with(Clone::clone)
    }
}

impl FromIterator<DiffSpanHighlight> for DiffSpanHighlights {
    fn from_iter<T: IntoIterator<Item = DiffSpanHighlight>>(iter: T) -> Self {
        Self::new(iter)
    }
}

impl DiffSpanHighlights {
    pub fn new(highlights: impl IntoIterator<Item = DiffSpanHighlight>) -> Self {
        let mut lines: HashMap<DiffLinePosition, Vec<DiffSpanHighlight>> = HashMap::new();
        let mut count = 0usize;
        for highlight in highlights {
            lines
                .entry(highlight.position.clone())
                .or_default()
                .push(highlight);
            count += 1;
        }
        if count == 0 {
            return Self::default();
        }
        Self(Rc::new(SpanHighlightsInner { lines, count }))
    }

    pub fn is_empty(&self) -> bool {
        self.0.count == 0
    }

    pub fn len(&self) -> usize {
        self.0.count
    }

    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub fn at(&self, position: &DiffLinePosition) -> Option<&[DiffSpanHighlight]> {
        self.0.lines.get(position).map(Vec::as_slice)
    }
}

#[derive(Default)]
struct GutterMarkersInner {
    lines: HashMap<DiffLinePosition, DiffGutterMarker>,
}

#[derive(Clone)]
pub struct DiffGutterMarkers(Rc<GutterMarkersInner>);

impl Default for DiffGutterMarkers {
    fn default() -> Self {
        thread_local! {
            static EMPTY: DiffGutterMarkers = DiffGutterMarkers(Rc::new(GutterMarkersInner::default()));
        }
        EMPTY.with(Clone::clone)
    }
}

impl FromIterator<DiffGutterMarker> for DiffGutterMarkers {
    fn from_iter<T: IntoIterator<Item = DiffGutterMarker>>(iter: T) -> Self {
        Self::new(iter)
    }
}

impl DiffGutterMarkers {
    pub fn new(markers: impl IntoIterator<Item = DiffGutterMarker>) -> Self {
        let mut lines: HashMap<DiffLinePosition, DiffGutterMarker> = HashMap::new();
        for marker in markers {
            lines.entry(marker.position.clone()).or_insert(marker);
        }
        if lines.is_empty() {
            return Self::default();
        }
        Self(Rc::new(GutterMarkersInner { lines }))
    }

    pub fn is_empty(&self) -> bool {
        self.0.lines.is_empty()
    }

    pub fn len(&self) -> usize {
        self.0.lines.len()
    }

    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub fn at(&self, position: &DiffLinePosition) -> Option<&DiffGutterMarker> {
        self.0.lines.get(position)
    }
}
