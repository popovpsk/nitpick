use std::{collections::HashMap, ops::Range};

use gpui::{HighlightStyle, SharedString};
use gpui_base::input::HighlightStyleResolver;
use similar::{ChangeTag, TextDiff};
use tree_sitter::Parser;

use super::{
    DiffFile, DiffSide,
    document::{LinePair, SourceLine},
    highlight::{ScopeSpan, detected_language, highlight_and_scopes_with_parser, language_name},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DiffInlineUnit {
    #[default]
    Word,
    Character,
}

const MIN_INLINE_SIMILARITY: f32 = 0.25;
const MAX_SCOPE_HEADER_CHARS: usize = 120;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EnclosingScope {
    pub(crate) start_line: usize,
    pub(crate) end_line: usize,
    pub(crate) header_line: usize,
    pub(crate) header: SharedString,
    pub(crate) callable: bool,
    reach: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PresentationOptions {
    pub inline_unit: Option<DiffInlineUnit>,
    pub inline_max_line_length: usize,
    pub syntax_max_line_length: usize,
}

#[derive(Default)]
struct SyntaxLineSpans {
    starts: Vec<u32>,
    spans: Vec<(Range<u32>, u16)>,
}

impl SyntaxLineSpans {
    fn from_lines(per_line: Vec<Vec<(Range<u32>, u16)>>) -> Self {
        if per_line.iter().all(Vec::is_empty) {
            return Self::default();
        }
        let total_spans: usize = per_line.iter().map(Vec::len).sum();
        let mut starts = Vec::with_capacity(per_line.len() + 1);
        let mut spans = Vec::with_capacity(total_spans);
        starts.push(0);
        for line in per_line {
            spans.extend(line);
            starts.push(spans.len() as u32);
        }
        Self { starts, spans }
    }

    fn line(&self, ix: usize) -> &[(Range<u32>, u16)] {
        match (self.starts.get(ix), self.starts.get(ix + 1)) {
            (Some(&start), Some(&end)) => &self.spans[start as usize..end as usize],
            _ => &[],
        }
    }
}

#[derive(Default)]
struct SparseInlineSpans {
    lines: Vec<u32>,
    starts: Vec<u32>,
    spans: Vec<Range<u32>>,
}

impl SparseInlineSpans {
    fn push_line(&mut self, ix: usize, runs: Vec<Range<u32>>) {
        if runs.is_empty() {
            return;
        }
        let Ok(line_ix) = u32::try_from(ix) else {
            return;
        };
        if self.starts.is_empty() {
            self.starts.push(0);
        }
        debug_assert!(self.lines.last().is_none_or(|&prev| prev < line_ix));
        self.lines.push(line_ix);
        self.spans.extend(runs);
        self.starts.push(self.spans.len() as u32);
    }

    fn line(&self, ix: usize) -> &[Range<u32>] {
        if self.lines.is_empty() {
            return &[];
        }
        let Ok(line_ix) = u32::try_from(ix) else {
            return &[];
        };
        let Ok(pos) = self.lines.binary_search(&line_ix) else {
            return &[];
        };
        &self.spans[self.starts[pos] as usize..self.starts[pos + 1] as usize]
    }
}

#[derive(Default)]
pub(crate) struct FilePresentation {
    names: Vec<SharedString>,
    syntax: [SyntaxLineSpans; 2],
    inline: [SparseInlineSpans; 2],
    enclosing: [Vec<EnclosingScope>; 2],
}

impl FilePresentation {
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn prepare(file: &DiffFile, options: PresentationOptions) -> Self {
        let mut parser = Parser::new();
        Self::prepare_with_parser(file, options, &mut parser)
    }

    pub(crate) fn prepare_with_parser(
        file: &DiffFile,
        options: PresentationOptions,
        parser: &mut Parser,
    ) -> Self {
        let mut presentation = Self::default();
        let mut name_ixs = HashMap::<SharedString, u16>::new();
        for side in [DiffSide::Original, DiffSide::Modified] {
            let (syntax, enclosing) = syntax_spans_and_scopes(
                file,
                side,
                options.syntax_max_line_length,
                parser,
                &mut presentation.names,
                &mut name_ixs,
            );
            presentation.syntax[side as usize] = syntax;
            presentation.enclosing[side as usize] = enclosing;
        }
        if let Some(unit) = options.inline_unit {
            presentation.inline = inline_changes(file, unit, options.inline_max_line_length);
        }
        presentation
    }

    pub(crate) fn enclosing_for_line(
        &self,
        side: DiffSide,
        line_ix: usize,
    ) -> Option<&EnclosingScope> {
        let scopes = &self.enclosing[side as usize];
        let started = scopes.partition_point(|scope| scope.start_line < line_ix);
        let mut container = None;
        for scope in scopes[..started].iter().rev() {
            if scope.reach < line_ix {
                break;
            }
            if scope.end_line < line_ix || scope.header_line >= line_ix {
                continue;
            }
            if scope.callable {
                return Some(scope);
            }
            container.get_or_insert(scope);
        }
        container
    }

    pub(crate) fn fold_scope(
        &self,
        document: &DiffFile,
        fold: Range<usize>,
        hunk: Range<usize>,
    ) -> Option<(DiffSide, &EnclosingScope)> {
        if fold.end >= hunk.end {
            return None;
        }
        let pairs = document.pairs();
        let below = *pairs.get(fold.end)?;
        let above = fold
            .start
            .checked_sub(1)
            .filter(|&ix| ix >= hunk.start)
            .and_then(|ix| pairs.get(ix).copied());
        let line = |pair: LinePair, side: DiffSide| match side {
            DiffSide::Original => pair.original(),
            DiffSide::Modified => pair.modified(),
        };
        let sides = [DiffSide::Modified, DiffSide::Original];
        let side = sides
            .into_iter()
            .find(|&side| {
                line(below, side).is_some() && above.is_none_or(|above| line(above, side).is_some())
            })
            .or_else(|| sides.into_iter().find(|&side| line(below, side).is_some()))?;
        let scope = self.enclosing_for_line(side, line(below, side)?)?;
        let entered_above = above
            .and_then(|above| line(above, side))
            .is_some_and(|above| {
                above == scope.header_line
                    || self
                        .enclosing_for_line(side, above)
                        .is_some_and(|outer| std::ptr::eq(outer, scope))
            });
        (!entered_above).then_some((side, scope))
    }

    #[cfg(test)]
    pub(crate) fn capture_names(&self) -> &[SharedString] {
        &self.names
    }

    pub(crate) fn resolve_styles(
        &self,
        theme: &dyn HighlightStyleResolver,
    ) -> Vec<Option<HighlightStyle>> {
        self.names
            .iter()
            .map(|name| theme.style(name.as_str()))
            .collect()
    }

    pub(crate) fn syntax_highlights_resolved(
        &self,
        line: &SourceLine,
        side: DiffSide,
        ix: usize,
        resolved: &[Option<HighlightStyle>],
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        self.syntax[side as usize]
            .line(ix)
            .iter()
            .filter_map(|(range, name)| {
                let style = resolved.get(*name as usize).copied().flatten()?;
                Some((
                    line.display_range(range.start as usize..range.end as usize),
                    style,
                ))
            })
            .collect()
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn syntax_highlights(
        &self,
        line: &SourceLine,
        side: DiffSide,
        ix: usize,
        theme: &dyn HighlightStyleResolver,
    ) -> Vec<(Range<usize>, HighlightStyle)> {
        self.syntax[side as usize]
            .line(ix)
            .iter()
            .filter_map(|(range, name)| {
                let style = theme.style(self.names[*name as usize].as_str())?;
                Some((
                    line.display_range(range.start as usize..range.end as usize),
                    style,
                ))
            })
            .collect()
    }

    pub(crate) fn inline_changes<'a>(
        &'a self,
        line: &'a SourceLine,
        side: DiffSide,
        ix: usize,
    ) -> impl Iterator<Item = Range<usize>> + 'a {
        self.inline[side as usize]
            .line(ix)
            .iter()
            .map(|range| line.display_range(range.start as usize..range.end as usize))
    }
}

fn syntax_spans_and_scopes(
    file: &DiffFile,
    side: DiffSide,
    max_line_length: usize,
    parser: &mut Parser,
    names: &mut Vec<SharedString>,
    name_ixs: &mut HashMap<SharedString, u16>,
) -> (SyntaxLineSpans, Vec<EnclosingScope>) {
    let lines = file.lines(side);
    if lines.is_empty() {
        return (SyntaxLineSpans::default(), Vec::new());
    }
    let language = match (file.language_override(), file.side_path(side)) {
        (Some(language), _) => Some(language.clone()),
        (None, Some(path)) => Some(detected_language(path)),
        (None, None) => None,
    };
    let use_ts = language
        .as_ref()
        .is_some_and(|lang| lang.as_str() != "text" && language_name(lang).as_str() != "text");
    let mut per_line: Vec<Vec<(Range<u32>, u16)>> = if use_ts {
        (0..lines.len()).map(|_| Vec::new()).collect()
    } else {
        Vec::new()
    };
    let mut scopes = Vec::new();
    let source = file.source(side);
    let mut process_range = |range: Range<usize>| {
        if range.is_empty() {
            return;
        }
        let hunk_lines = &lines[range.clone()];
        if use_ts && let Some(language) = language.as_ref() {
            let base = lines[range.start].source().start;
            let text = &source[base..lines[range.end - 1].source().end];
            let mut raw_scopes = Vec::<ScopeSpan>::new();
            let parsed = highlight_and_scopes_with_parser(
                parser,
                language,
                text,
                |capture, name| {
                    let capture = capture.start + base..capture.end + base;
                    let first =
                        hunk_lines.partition_point(|line| line.source().end <= capture.start);
                    let mut interned = None;
                    for (offset, line) in hunk_lines[first..].iter().enumerate() {
                        let line_start = line.source().start;
                        if line_start >= capture.end {
                            break;
                        }
                        if line.content_end() - line_start > max_line_length {
                            continue;
                        }
                        let start = capture.start.max(line_start);
                        let end = capture.end.min(line.content_end());
                        if start < end
                            && let Ok(rel_start) = u32::try_from(start - line_start)
                            && let Ok(rel_end) = u32::try_from(end - line_start)
                        {
                            let name_ix = match interned {
                                Some(ix) => ix,
                                None => {
                                    let ix = if let Some(&ix) = name_ixs.get(name) {
                                        ix
                                    } else {
                                        let Ok(ix) = u16::try_from(names.len()) else {
                                            return;
                                        };
                                        names.push(name.clone());
                                        name_ixs.insert(name.clone(), ix);
                                        ix
                                    };
                                    interned = Some(ix);
                                    ix
                                }
                            };
                            per_line[range.start + first + offset]
                                .push((rel_start..rel_end, name_ix));
                        }
                    }
                },
                &mut raw_scopes,
            );
            if parsed {
                for span in raw_scopes {
                    let start_byte = span.range.start + base;
                    let end_byte = span.range.end.saturating_sub(1) + base;
                    let header_byte = span.header_byte + base;
                    let start_offset =
                        hunk_lines.partition_point(|line| line.source().end <= start_byte);
                    let end_offset =
                        hunk_lines.partition_point(|line| line.source().end <= end_byte);
                    let header_offset =
                        hunk_lines.partition_point(|line| line.source().end <= header_byte);
                    let start_line = range.start + start_offset;
                    let end_line = (range.start + end_offset).min(range.end - 1);
                    let header_line = (range.start + header_offset).clamp(start_line, end_line);
                    if start_line < end_line
                        && let Some(header) = format_scope_header(lines[header_line].text())
                    {
                        scopes.push(EnclosingScope {
                            start_line,
                            end_line,
                            header_line,
                            header,
                            callable: span.callable,
                            reach: end_line,
                        });
                    }
                }
                return;
            }
        }
        collect_fallback_scopes(lines, range, &mut scopes);
    };
    if file.hunks().is_empty() {
        process_range(0..lines.len());
    } else {
        for hunk in file.hunks() {
            process_range(hunk.lines(side));
        }
    }
    normalize_scopes(&mut scopes);
    (SyntaxLineSpans::from_lines(per_line), scopes)
}

fn format_scope_header(raw: &str) -> Option<SharedString> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(trimmed.len().min(MAX_SCOPE_HEADER_CHARS));
    let mut chars = 0usize;
    let mut prev_ws = false;
    for ch in trimmed.chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                if chars >= MAX_SCOPE_HEADER_CHARS {
                    out.push('…');
                    break;
                }
                out.push(' ');
                chars += 1;
                prev_ws = true;
            }
            continue;
        }
        prev_ws = false;
        if chars >= MAX_SCOPE_HEADER_CHARS {
            out.push('…');
            break;
        }
        out.push(ch);
        chars += 1;
    }
    if out.ends_with('(') {
        out.push_str("…)");
    } else if out.ends_with('[') {
        out.push_str("…]");
    }
    (!out.is_empty()).then(|| SharedString::from(out))
}

fn fallback_scope_kind(line: &str) -> Option<bool> {
    if line.is_empty() || line.starts_with(char::is_whitespace) {
        return None;
    }
    let callable_prefixes = [
        "fn ",
        "pub fn ",
        "pub(crate) fn ",
        "pub(super) fn ",
        "async fn ",
        "pub async fn ",
        "func ",
        "def ",
        "async def ",
        "function ",
        "async function ",
        "export function ",
        "export async function ",
        "export default function ",
        "sub ",
        "proc ",
    ];
    if callable_prefixes.iter().any(|p| line.starts_with(p)) {
        return Some(true);
    }
    let container_prefixes = [
        "impl ",
        "impl<",
        "trait ",
        "pub trait ",
        "struct ",
        "pub struct ",
        "enum ",
        "pub enum ",
        "mod ",
        "pub mod ",
        "export class ",
        "abstract class ",
        "interface ",
        "export interface ",
        "namespace ",
    ];
    if container_prefixes.iter().any(|p| line.starts_with(p)) {
        return Some(false);
    }
    None
}

fn collect_fallback_scopes(
    lines: &[SourceLine],
    range: Range<usize>,
    out: &mut Vec<EnclosingScope>,
) {
    let mut markers: Vec<(usize, bool, SharedString)> = Vec::new();
    for (offset, line) in lines[range.clone()].iter().enumerate() {
        let text = line.text();
        if let Some(callable) = fallback_scope_kind(text)
            && let Some(header) = format_scope_header(text)
        {
            markers.push((range.start + offset, callable, header));
        }
    }
    for (ix, (start_line, callable, header)) in markers.iter().enumerate() {
        let end_line = markers
            .get(ix + 1)
            .map_or(range.end.saturating_sub(1), |(next, _, _)| {
                next.saturating_sub(1)
            });
        if *start_line < end_line {
            out.push(EnclosingScope {
                start_line: *start_line,
                end_line,
                header_line: *start_line,
                header: header.clone(),
                callable: *callable,
                reach: end_line,
            });
        }
    }
}

fn normalize_scopes(scopes: &mut Vec<EnclosingScope>) {
    scopes.sort_by(|a, b| {
        a.start_line
            .cmp(&b.start_line)
            .then_with(|| b.end_line.cmp(&a.end_line))
            .then_with(|| b.callable.cmp(&a.callable))
    });
    scopes.dedup_by(|later, earlier| {
        later.start_line == earlier.start_line && later.end_line == earlier.end_line
    });
    let mut reach = 0;
    for scope in scopes.iter_mut() {
        reach = reach.max(scope.end_line);
        scope.reach = reach;
    }
}

fn inline_changes(
    file: &DiffFile,
    unit: DiffInlineUnit,
    max_line_length: usize,
) -> [SparseInlineSpans; 2] {
    let mut sides = [SparseInlineSpans::default(), SparseInlineSpans::default()];
    for pair in file.pairs() {
        let (true, Some(old_ix), Some(new_ix)) =
            (pair.is_changed(), pair.original(), pair.modified())
        else {
            continue;
        };
        let old = file.lines(DiffSide::Original)[old_ix].text();
        let new = file.lines(DiffSide::Modified)[new_ix].text();
        if old.len() > max_line_length || new.len() > max_line_length || old == new {
            continue;
        }
        let (old_runs, new_runs) = changed_runs(old, new, unit);
        sides[0].push_line(old_ix, old_runs);
        sides[1].push_line(new_ix, new_runs);
    }
    sides
}

pub(crate) fn changed_runs(
    old: &str,
    new: &str,
    unit: DiffInlineUnit,
) -> (Vec<Range<u32>>, Vec<Range<u32>>) {
    let diff = match unit {
        DiffInlineUnit::Word => TextDiff::from_unicode_words(old, new),
        DiffInlineUnit::Character => TextDiff::from_graphemes(old, new),
    };
    if diff.ratio() < MIN_INLINE_SIMILARITY {
        return (Vec::new(), Vec::new());
    }
    let (mut old_runs, mut new_runs) = (Vec::new(), Vec::new());
    let (mut old_offset, mut new_offset) = (0usize, 0usize);
    for change in diff.iter_all_changes() {
        let len = change.value().len();
        match change.tag() {
            ChangeTag::Equal => {
                old_offset += len;
                new_offset += len;
            }
            ChangeTag::Delete => {
                push_run(&mut old_runs, old_offset..old_offset + len, old, unit);
                old_offset += len;
            }
            ChangeTag::Insert => {
                push_run(&mut new_runs, new_offset..new_offset + len, new, unit);
                new_offset += len;
            }
        }
    }
    (old_runs, new_runs)
}

fn push_run(runs: &mut Vec<Range<u32>>, range: Range<usize>, text: &str, unit: DiffInlineUnit) {
    if let Some(last) = runs.last_mut() {
        let gap = &text[last.end as usize..range.start];
        if gap.is_empty() || unit == DiffInlineUnit::Word && gap.trim().is_empty() {
            last.end = range.end as u32;
            return;
        }
    }
    runs.push(range.start as u32..range.end as u32);
}

#[cfg(test)]
mod tests {
    use gpui_component::highlighter::{GrammarConfig, HighlightTheme, LanguageRegistry};

    use super::*;

    const OPTIONS: PresentationOptions = PresentationOptions {
        inline_unit: Some(DiffInlineUnit::Word),
        inline_max_line_length: 1000,
        syntax_max_line_length: 1000,
    };

    #[test]
    fn language_detection_uses_filename() {
        for (name, language) in [
            ("src/main.RS", "rust"),
            ("src/components/App.jsx", "javascript"),
            ("C:\\src\\lib.hpp", "cpp"),
            ("build/CMakeLists.txt", "cmake"),
            ("build/Makefile", "make"),
            ("src/App.vue", "vue"),
            ("directory.rs/README", "text"),
            ("ts", "text"),
            ("notes.unknown", "text"),
        ] {
            assert_eq!(detected_language(name).as_str(), language);
        }
        let file = DiffFile::parse("--- a/notes\n+++ b/notes\n@@ -1 +1 @@\n-a\n+b\n")
            .unwrap()
            .remove(0);
        assert_eq!(file.language().as_str(), "text");
        assert_eq!(file.with_language("rust").language().as_str(), "rust");
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn inline_changes_merge_words_across_whitespace_and_skip_unrelated_lines() {
        let (old, new) = changed_runs(
            "let total = price * count;",
            "let total = cost * quantity;",
            DiffInlineUnit::Word,
        );
        assert_eq!(old, [12..17, 20..25]);
        assert_eq!(new, [12..16, 19..27]);
        let (old, new) = changed_runs("old value here", "new value here", DiffInlineUnit::Word);
        assert_eq!((old, new), (vec![0..3], vec![0..3]));
        let (old, new) = changed_runs("a b c", "a x y c", DiffInlineUnit::Word);
        assert_eq!(new, [2..5]);
        assert!(old.is_empty() || old == [2..3]);
        let (old, new) = changed_runs("colour", "color", DiffInlineUnit::Character);
        assert_eq!((old, new), (vec![4..5], vec![]));
        let (old, new) = changed_runs("alpha", "zzzzzzzzz", DiffInlineUnit::Word);
        assert!(old.is_empty() && new.is_empty());
    }

    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn inline_changes_cover_paired_lines_only_and_stay_sparse() {
        let file = DiffFile::parse(
            "--- a/a.txt\n+++ b/a.txt\n@@ -1,2 +1,3 @@\n-let total = price * count;\n same\n+let total = cost * count;\n+added\n",
        )
        .unwrap()
        .remove(0);
        let presentation = FilePresentation::prepare(&file, OPTIONS);
        let ranges = |side, ix| {
            let line = &file.lines(side)[ix];
            presentation
                .inline_changes(line, side, ix)
                .collect::<Vec<_>>()
        };
        assert!(ranges(DiffSide::Original, 0).is_empty());
        assert!(presentation.inline[0].lines.is_empty());
        assert!(presentation.inline[1].lines.is_empty());

        let file = DiffFile::parse(
            "--- a/a.txt\n+++ b/a.txt\n@@ -1 +1,2 @@\n-let total = price * count;\n+let total = cost * count;\n+added\n",
        )
        .unwrap()
        .remove(0);
        let presentation = FilePresentation::prepare(&file, OPTIONS);
        let ranges = |side, ix| {
            let line = &file.lines(side)[ix];
            presentation
                .inline_changes(line, side, ix)
                .collect::<Vec<_>>()
        };
        assert_eq!(ranges(DiffSide::Original, 0), [12..17]);
        assert_eq!(ranges(DiffSide::Modified, 0), [12..16]);
        assert!(ranges(DiffSide::Modified, 1).is_empty());
        assert_eq!(presentation.inline[0].lines, [0]);
        assert_eq!(presentation.inline[1].lines, [0]);

        let off = PresentationOptions {
            inline_unit: None,
            ..OPTIONS
        };
        let presentation = FilePresentation::prepare(&file, off);
        assert_eq!(
            presentation
                .inline_changes(&file.lines(DiffSide::Original)[0], DiffSide::Original, 0)
                .count(),
            0
        );
    }

    #[test]
    fn syntax_is_parsed_per_hunk_respects_limits_and_resolves_theme_styles() {
        let file = DiffFile::parse(
            "--- a/a.json\n+++ b/a.json\n@@ -1,2 +1,2 @@\n-{\"a\": 1}\n+{\"a\": 2}\n \"open\n@@ -10,2 +10,2 @@\n close\"\n-{\"old\": true}\n+{\"new\": false}\n",
        )
        .unwrap()
        .remove(0);
        let presentation = FilePresentation::prepare(&file, OPTIONS);
        let names = |presentation: &FilePresentation, side: DiffSide, ix: usize| {
            presentation.syntax[side as usize]
                .line(ix)
                .iter()
                .map(|(_, name_ix)| presentation.names[*name_ix as usize].to_string())
                .collect::<Vec<_>>()
        };
        assert!(
            names(&presentation, DiffSide::Modified, 0)
                .iter()
                .any(|n| n == "property")
        );
        assert!(
            names(&presentation, DiffSide::Modified, 0)
                .iter()
                .any(|n| n == "number")
        );
        assert!(
            names(&presentation, DiffSide::Modified, 3)
                .iter()
                .any(|n| n == "boolean")
        );
        assert!(
            !names(&presentation, DiffSide::Modified, 1)
                .iter()
                .any(|n| n == "property")
        );
        assert!(std::mem::size_of::<(Range<u32>, u16)>() == 12);

        let theme = HighlightTheme::default_dark();
        let resolved = presentation.resolve_styles(theme.as_ref());
        assert_eq!(resolved.len(), presentation.capture_names().len());
        let line = &file.lines(DiffSide::Modified)[0];
        assert_eq!(
            presentation.syntax_highlights_resolved(line, DiffSide::Modified, 0, &resolved),
            presentation.syntax_highlights(line, DiffSide::Modified, 0, theme.as_ref())
        );

        let short = PresentationOptions {
            syntax_max_line_length: 4,
            ..OPTIONS
        };
        let presentation = FilePresentation::prepare(&file, short);
        assert!(names(&presentation, DiffSide::Modified, 0).is_empty());

        let as_text = file.with_language("text");
        let presentation = FilePresentation::prepare(&as_text, OPTIONS);
        assert!(names(&presentation, DiffSide::Modified, 0).is_empty());
        assert!(
            presentation.syntax[DiffSide::Modified as usize]
                .starts
                .is_empty()
        );
    }

    #[test]
    fn file_presentation_captures_native_injections_per_hunk() {
        let grammar = LanguageRegistry::singleton()
            .language("json")
            .unwrap()
            .language
            .unwrap();
        let lang = "__test_pres_inj__";
        LanguageRegistry::singleton().register(
            lang,
            &GrammarConfig::new(
                lang,
                grammar,
                vec!["json".into()],
                "(pair key: (string) @property)\n",
                r#"((pair
                      key: (string) @_k
                      value: (string (string_content) @injection.content))
                    (#eq? @_k "\"sub\"")
                    (#set! injection.language "json"))"#,
                "",
            ),
        );

        let file = DiffFile::parse(
            "--- a/a.json\n+++ b/a.json\n@@ -1 +1 @@\n-{\"sub\": \"1\"}\n+{\"sub\": \"2\"}\n",
        )
        .unwrap()
        .remove(0)
        .with_language(lang);
        let presentation = FilePresentation::prepare(&file, OPTIONS);
        let modified_names: Vec<_> = presentation.syntax[DiffSide::Modified as usize]
            .line(0)
            .iter()
            .map(|(_, ix)| presentation.names[*ix as usize].as_str())
            .collect();
        assert!(modified_names.contains(&"property"));
        assert!(modified_names.contains(&"number"));
    }

    fn scoped(path: &str, source: &str, from: &str, to: &str) -> FilePresentation {
        let changed = source.replace(from, to);
        let file = super::super::document::fixture::modified(path, source, &changed);
        FilePresentation::prepare(&file, OPTIONS)
    }

    fn enclosing(presentation: &FilePresentation, line: usize) -> Option<(usize, bool, &str)> {
        presentation
            .enclosing_for_line(DiffSide::Modified, line)
            .map(|scope| (scope.start_line, scope.callable, scope.header.as_ref()))
    }

    #[test]
    fn a_wrapped_go_signature_is_headed_by_its_first_line() {
        let source = concat!(
            "package service\n",
            "\n",
            "func (r *RouteService) Update(\n",
            "    ctx context.Context,\n",
            ") (resultErr error) {\n",
            "    if err != nil {\n",
            "        return err\n",
            "    }\n",
            "    return nil\n",
            "}\n",
        );
        let presentation = scoped("route.go", source, "return nil", "return resultErr");
        assert_eq!(
            enclosing(&presentation, 8),
            Some((2, true, "func (r *RouteService) Update(…)"))
        );
        assert_eq!(enclosing(&presentation, 2), None);
    }

    #[test]
    fn a_rust_line_is_headed_by_its_function_or_else_its_impl() {
        let source = concat!(
            "struct Service {\n",
            "    id: usize,\n",
            "}\n",
            "impl Service {\n",
            "    const LIMIT: usize = 10;\n",
            "    pub fn run(&self) {\n",
            "        let x = 1;\n",
            "        let y = x + 1;\n",
            "    }\n",
            "    const AFTER: usize = 1;\n",
            "}\n",
        );
        let presentation = scoped("lib.rs", source, "x + 1", "x + 2");
        assert_eq!(
            enclosing(&presentation, 7),
            Some((5, true, "pub fn run(&self) {"))
        );
        assert_eq!(
            enclosing(&presentation, 4),
            Some((3, false, "impl Service {"))
        );
        assert_eq!(
            enclosing(&presentation, 9),
            Some((3, false, "impl Service {"))
        );
    }

    #[test]
    fn a_typescript_arrow_function_is_headed_by_its_declaration() {
        let source = concat!(
            "export const handleClick = (id: string) => {\n",
            "  const value = id.trim();\n",
            "  return value;\n",
            "};\n",
        );
        let presentation = scoped(
            "app.ts",
            source,
            "return value;",
            "return value.toUpperCase();",
        );
        assert_eq!(
            enclosing(&presentation, 2),
            Some((0, true, "export const handleClick = (id: string) => {"))
        );
    }

    #[test]
    fn a_file_without_a_grammar_falls_back_to_declaration_keywords() {
        let source = concat!(
            "func topLevel(a, b)\n",
            "    step 1\n",
            "    step 2\n",
            "end\n",
        );
        let presentation = scoped("script.custom", source, "step 2", "step 3");
        assert_eq!(
            enclosing(&presentation, 2),
            Some((0, true, "func topLevel(a, b)"))
        );
    }

    #[test]
    fn a_comment_in_a_file_without_a_grammar_is_not_a_header() {
        let source = concat!("# database config\n", "host=localhost\n", "port=5432\n");
        let presentation = scoped("app.conf", source, "5432", "5433");
        assert_eq!(enclosing(&presentation, 2), None);
    }

    #[test]
    fn top_level_python_code_has_no_header() {
        let source = concat!(
            "#!/usr/bin/env python3\n",
            "LIMIT = 10\n",
            "class Runner:\n",
            "    def execute(self, x):\n",
            "        return x + 1\n",
            "RETRIES = 3\n",
            "print(LIMIT)\n",
        );
        let presentation = scoped("app.py", source, "x + 1", "x + 2");
        assert_eq!(enclosing(&presentation, 1), None);
        assert_eq!(enclosing(&presentation, 5), None);
        assert_eq!(enclosing(&presentation, 6), None);
        assert_eq!(
            enclosing(&presentation, 4),
            Some((3, true, "def execute(self, x):"))
        );
    }

    #[test]
    fn an_annotated_java_method_is_headed_by_its_signature() {
        let source = concat!(
            "class Worker {\n",
            "    @Override\n",
            "    public void run() {\n",
            "        int count = 1;\n",
            "        count += 1;\n",
            "    }\n",
            "}\n",
        );
        let presentation = scoped("Worker.java", source, "count += 1;", "count += 2;");
        assert_eq!(
            enclosing(&presentation, 4),
            Some((1, true, "public void run() {"))
        );
        assert_eq!(
            enclosing(&presentation, 2),
            Some((0, false, "class Worker {"))
        );
        assert_eq!(
            enclosing(&presentation, 1),
            Some((0, false, "class Worker {"))
        );
    }

    #[test]
    fn an_annotated_kotlin_function_is_headed_by_its_signature() {
        let source = concat!(
            "class Screen {\n",
            "    @Composable\n",
            "    fun Content() {\n",
            "        println(1)\n",
            "        println(2)\n",
            "    }\n",
            "}\n",
        );
        let presentation = scoped("Screen.kt", source, "println(2)", "println(3)");
        assert_eq!(
            enclosing(&presentation, 4),
            Some((1, true, "fun Content() {"))
        );
        assert_eq!(
            enclosing(&presentation, 2),
            Some((0, false, "class Screen {"))
        );
    }

    #[test]
    fn a_fold_names_a_block_only_where_the_code_below_enters_it() {
        let source = concat!(
            "struct S;\n",
            "impl S {\n",
            "    fn a(&self) {\n",
            "        one();\n",
            "        two();\n",
            "        three();\n",
            "        four();\n",
            "    }\n",
            "    fn b(&self) {\n",
            "        five();\n",
            "        six();\n",
            "    }\n",
            "}\n",
        );
        let presentation = scoped("lib.rs", source, "six();", "seven();");
        let file = super::super::document::fixture::modified(
            "lib.rs",
            source,
            &source.replace("six();", "seven();"),
        );
        let hunk = 0..file.pairs().len();
        let header = |fold: Range<usize>| {
            presentation
                .fold_scope(&file, fold, hunk.clone())
                .map(|(_, scope)| scope.header.as_ref())
        };
        assert_eq!(header(4..6), None);
        assert_eq!(header(3..6), None);
        assert_eq!(header(9..12), None);
        assert_eq!(header(4..9), Some("fn b(&self) {"));
        assert_eq!(header(0..4), Some("fn a(&self) {"));
        assert_eq!(header(10..13), None);
    }
}
