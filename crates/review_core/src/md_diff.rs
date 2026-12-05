use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use markdown::mdast::Node;
use similar::{Algorithm, DiffTag, TextDiff};

const PAIR_SIMILARITY: f32 = 0.5;
const MAX_PAIRING_WORK: usize = 256;
const BUDGET: Duration = Duration::from_millis(1500);
const PAIR_BUDGET: Duration = Duration::from_millis(20);
const WORD_BUDGET: Duration = Duration::from_millis(50);
pub const MAX_NESTING: usize = 32;
pub const MAX_EMPHASIS: usize = 96;
const MAX_LABEL: usize = 999;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub source: Range<usize>,
    pub lines: Range<u32>,
    pub as_code: Option<&'static str>,
    text_runs: Vec<Range<usize>>,
    key: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Document {
    pub text: String,
    pub blocks: Vec<Block>,
    definitions: HashMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Same,
    Changed,
    Added,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub kind: RowKind,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub old_marks: Vec<Range<usize>>,
    pub new_marks: Vec<Range<usize>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MdDiff {
    pub old: Document,
    pub new: Document,
    pub rows: Vec<Row>,
}

impl Document {
    pub fn parse(text: &str) -> Document {
        let mut options = markdown::ParseOptions::gfm();
        options.constructs.frontmatter = true;
        let mut document = Document {
            text: text.to_string(),
            ..Document::default()
        };
        let parsed = is_shallow(text)
            .then(|| catch_unwind(AssertUnwindSafe(|| markdown::to_mdast(text, &options))).ok())
            .flatten()
            .and_then(Result::ok);
        let Some(root) = parsed else {
            if !text.trim().is_empty() {
                document.push(0..text.len(), 1, Some(""), Vec::new(), false);
            }
            return document;
        };
        let mut previous_definition = false;
        for child in root.children().map(Vec::as_slice).unwrap_or_default() {
            let Some((source, line)) = span(child) else {
                continue;
            };
            match child {
                Node::List(list) => {
                    for item in child.children().map(Vec::as_slice).unwrap_or_default() {
                        if let Some((source, line)) = span(item) {
                            let runs = runs_of(item, source.start);
                            document.push(source, line, None, runs, list.ordered);
                        }
                    }
                }
                Node::Definition(definition) => {
                    let label = definition
                        .label
                        .as_deref()
                        .unwrap_or(&definition.identifier);
                    document
                        .definitions
                        .entry(label_key(label))
                        .or_insert_with(|| text[source.clone()].trim_end().to_owned());
                    match document.blocks.last_mut() {
                        Some(last) if previous_definition => {
                            last.source.end = source.start + text[source].trim_end().len();
                            let joined = &text[last.source.clone()];
                            last.lines.end = last.lines.start + newlines(joined) + 1;
                            last.key = normalize(joined, false);
                        }
                        _ => document.push(source, line, Some(""), Vec::new(), false),
                    }
                }
                Node::Yaml(_) => document.push(source, line, Some("yaml"), Vec::new(), false),
                Node::Toml(_) => document.push(source, line, Some("toml"), Vec::new(), false),
                Node::Html(html) if html.value.trim_start().starts_with("<!--") => {
                    document.push(source, line, Some("html"), Vec::new(), false)
                }
                _ => {
                    let runs = runs_of(child, source.start);
                    document.push(source, line, None, runs, false);
                }
            }
            previous_definition = matches!(child, Node::Definition(_));
        }
        document
    }

    fn push(
        &mut self,
        mut source: Range<usize>,
        line: u32,
        as_code: Option<&'static str>,
        runs: Vec<Range<usize>>,
        ordered_item: bool,
    ) {
        source.end = source.start + self.text[source.clone()].trim_end().len();
        let text = &self.text[source.clone()];
        let lines = line..line + newlines(text) + 1;
        let key = normalize(text, ordered_item);
        self.blocks.push(Block {
            source,
            lines,
            as_code,
            text_runs: runs,
            key,
        });
    }

    pub fn block_at_line(&self, line: u32) -> Option<usize> {
        let ix = self.blocks.partition_point(|block| block.lines.end <= line);
        self.blocks
            .get(ix)
            .filter(|block| block.lines.contains(&line))
            .map(|_| ix)
    }

    pub fn source(&self, block: usize) -> &str {
        &self.text[self.blocks[block].source.clone()]
    }

    pub fn render_text(
        &self,
        block: usize,
        marks: &[Range<usize>],
        open: &str,
        close: &str,
    ) -> String {
        let source = self.source(block);
        if let Some(language) = self.blocks[block].as_code {
            return code_block(source, language);
        }
        let mut text = inject_marks(source, marks, open, close);
        if self.definitions.is_empty() {
            return text;
        }
        let mut used: Vec<&str> = Vec::new();
        let mut seen: HashSet<&str> = HashSet::new();
        for label in bracketed(source).filter(|label| label.len() <= MAX_LABEL) {
            if let Some(definition) = self.definitions.get(&label_key(label))
                && seen.insert(definition.as_str())
            {
                used.push(definition);
            }
        }
        if !used.is_empty() {
            text.push_str("\n\n");
            for definition in used {
                text.push_str(definition);
                text.push('\n');
            }
        }
        text
    }

    fn is_comment(&self, block: usize) -> bool {
        self.blocks[block].as_code == Some("html")
    }
}

impl MdDiff {
    pub fn rows_by_block(&self) -> (Vec<Option<usize>>, Vec<Option<usize>>) {
        let mut old = vec![None; self.old.blocks.len()];
        let mut new = vec![None; self.new.blocks.len()];
        for (ix, row) in self.rows.iter().enumerate() {
            if let Some(slot) = row.old.and_then(|block| old.get_mut(block)) {
                *slot = Some(ix);
            }
            if let Some(slot) = row.new.and_then(|block| new.get_mut(block)) {
                *slot = Some(ix);
            }
        }
        (old, new)
    }

    pub fn changed_rows(&self) -> impl Iterator<Item = usize> + '_ {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.kind != RowKind::Same)
            .map(|(ix, _)| ix)
    }
}

pub fn diff(old: &str, new: &str) -> MdDiff {
    let old = Document::parse(old);
    let new = Document::parse(new);
    let old_keys: Vec<&str> = old.blocks.iter().map(|b| b.key.as_str()).collect();
    let new_keys: Vec<&str> = new.blocks.iter().map(|b| b.key.as_str()).collect();
    let deadline = Instant::now() + BUDGET;
    let ops = similar::capture_diff_slices_deadline(
        Algorithm::Patience,
        &old_keys,
        &new_keys,
        Some(deadline),
    );
    let mut rows = Vec::new();
    for op in ops {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        match tag {
            DiffTag::Equal => {
                for (o, n) in old_range.zip(new_range) {
                    if !new.is_comment(n) {
                        rows.push(row(RowKind::Same, Some(o), Some(n)));
                    }
                }
            }
            DiffTag::Delete => rows.extend(old_range.map(|o| row(RowKind::Removed, Some(o), None))),
            DiffTag::Insert => rows.extend(new_range.map(|n| row(RowKind::Added, None, Some(n)))),
            DiffTag::Replace => pair(&old, &new, old_range, new_range, deadline, &mut rows),
        }
    }
    MdDiff { old, new, rows }
}

fn row(kind: RowKind, old: Option<usize>, new: Option<usize>) -> Row {
    Row {
        kind,
        old,
        new,
        old_marks: Vec::new(),
        new_marks: Vec::new(),
    }
}

fn pair(
    old: &Document,
    new: &Document,
    olds: Range<usize>,
    news: Range<usize>,
    deadline: Instant,
    rows: &mut Vec<Row>,
) {
    let crowded = olds.len() * news.len() > MAX_PAIRING_WORK;
    let mut next_new = news.start;
    for o in olds {
        let partner = if crowded || Instant::now() >= deadline {
            (next_new < news.end).then_some(next_new)
        } else {
            (next_new..news.end).find(|&n| {
                old.blocks[o].as_code == new.blocks[n].as_code
                    && similarity(&old.blocks[o].key, &new.blocks[n].key, deadline)
                        >= PAIR_SIMILARITY
            })
        };
        let Some(n) = partner else {
            rows.push(row(RowKind::Removed, Some(o), None));
            continue;
        };
        rows.extend((next_new..n).map(|n| row(RowKind::Added, None, Some(n))));
        let (old_marks, new_marks) = word_marks(old, o, new, n, deadline);
        rows.push(Row {
            kind: RowKind::Changed,
            old: Some(o),
            new: Some(n),
            old_marks,
            new_marks,
        });
        next_new = n + 1;
    }
    rows.extend((next_new..news.end).map(|n| row(RowKind::Added, None, Some(n))));
}

fn similarity(a: &str, b: &str, deadline: Instant) -> f32 {
    TextDiff::configure()
        .algorithm(Algorithm::Myers)
        .deadline(deadline.min(Instant::now() + PAIR_BUDGET))
        .diff_unicode_words(a, b)
        .ratio()
}

fn word_marks(
    old: &Document,
    o: usize,
    new: &Document,
    n: usize,
    deadline: Instant,
) -> (Vec<Range<usize>>, Vec<Range<usize>>) {
    let (old_block, new_block) = (&old.blocks[o], &new.blocks[n]);
    let no_text = old_block.text_runs.is_empty() && new_block.text_runs.is_empty();
    if old_block.as_code.is_some()
        || new_block.as_code.is_some()
        || no_text
        || Instant::now() >= deadline
    {
        return (Vec::new(), Vec::new());
    }
    let (old_source, new_source) = (old.source(o), new.source(n));
    let diff = TextDiff::configure()
        .algorithm(Algorithm::Myers)
        .deadline(deadline.min(Instant::now() + WORD_BUDGET))
        .diff_unicode_words(old_source, new_source);
    let old_offsets = offsets(diff.old_slices());
    let new_offsets = offsets(diff.new_slices());
    let mut old_marks = Vec::new();
    let mut new_marks = Vec::new();
    for op in diff.ops() {
        let (tag, old_range, new_range) = op.as_tag_tuple();
        if matches!(tag, DiffTag::Delete | DiffTag::Replace) {
            old_marks.push(old_offsets[old_range.start]..old_offsets[old_range.end]);
        }
        if matches!(tag, DiffTag::Insert | DiffTag::Replace) {
            new_marks.push(new_offsets[new_range.start]..new_offsets[new_range.end]);
        }
    }
    (
        clip(
            old_source,
            merge(old_source, old_marks),
            &old_block.text_runs,
        ),
        clip(
            new_source,
            merge(new_source, new_marks),
            &new_block.text_runs,
        ),
    )
}

fn offsets(tokens: &[&str]) -> Vec<usize> {
    let mut out = Vec::with_capacity(tokens.len() + 1);
    let mut at = 0;
    out.push(at);
    for token in tokens {
        at += token.len();
        out.push(at);
    }
    out
}

fn merge(source: &str, marks: Vec<Range<usize>>) -> Vec<Range<usize>> {
    let mut merged: Vec<Range<usize>> = Vec::with_capacity(marks.len());
    for mark in marks {
        let mark = trim(source, mark);
        if mark.is_empty() {
            continue;
        }
        match merged.last_mut() {
            Some(last) if source[last.end..mark.start].trim().is_empty() => last.end = mark.end,
            _ => merged.push(mark),
        }
    }
    merged
}

fn clip(source: &str, marks: Vec<Range<usize>>, runs: &[Range<usize>]) -> Vec<Range<usize>> {
    let mut out = Vec::new();
    for mark in marks {
        for run in runs {
            let start = mark.start.max(run.start);
            let end = mark.end.min(run.end);
            if start >= end {
                continue;
            }
            let piece = keep_escapes(source, trim(source, start..end));
            if !piece.is_empty() && !touches_entity(source, &piece) {
                out.push(piece);
            }
        }
    }
    out
}

fn trim(source: &str, range: Range<usize>) -> Range<usize> {
    let text = &source[range.clone()];
    let start = range.start + (text.len() - text.trim_start().len());
    let end = range.end - (text.len() - text.trim_end().len());
    start..end.max(start)
}

fn touches_entity(source: &str, piece: &Range<usize>) -> bool {
    let name = |c: char| c.is_ascii_alphanumeric() || c == '#';
    let before = source[..piece.start].trim_end_matches(name);
    let after = source[piece.end..].trim_start_matches(name);
    source[piece.clone()].contains('&') || (before.ends_with('&') && after.starts_with(';'))
}

fn keep_escapes(source: &str, mut range: Range<usize>) -> Range<usize> {
    if range.start > 0 && source[..range.start].ends_with('\\') {
        range.start -= 1;
    }
    if source[range.clone()].ends_with('\\') && range.end < source.len() {
        range.end += source[range.end..].chars().next().map_or(0, char::len_utf8);
    }
    range
}

pub fn inject_marks(source: &str, marks: &[Range<usize>], open: &str, close: &str) -> String {
    let mut out = String::with_capacity(source.len() + marks.len() * (open.len() + close.len()));
    let mut at = 0;
    for mark in marks {
        if mark.start < at || mark.end > source.len() {
            continue;
        }
        out.push_str(&source[at..mark.start]);
        out.push_str(open);
        out.push_str(&source[mark.clone()]);
        out.push_str(close);
        at = mark.end;
    }
    out.push_str(&source[at..]);
    out
}

fn span(node: &Node) -> Option<(Range<usize>, u32)> {
    let position = node.position()?;
    let line = u32::try_from(position.start.line).unwrap_or(u32::MAX);
    Some((position.start.offset..position.end.offset, line))
}

fn runs_of(node: &Node, base: usize) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    collect_runs(node, base, &mut runs);
    runs
}

fn collect_runs(node: &Node, base: usize, runs: &mut Vec<Range<usize>>) {
    let inline_parent = matches!(node, Node::Paragraph(_) | Node::Heading(_));
    for child in node.children().map(Vec::as_slice).unwrap_or_default() {
        match (inline_parent, child) {
            (true, Node::Text(_)) => {
                if let Some((range, _)) = span(child) {
                    runs.push(range.start - base..range.end - base);
                }
            }
            (true, _) => {}
            (false, _) => collect_runs(child, base, runs),
        }
    }
}

pub fn is_shallow(text: &str) -> bool {
    let mut fence: Option<(u8, usize)> = None;
    let mut emphasis = 0usize;
    let mut brackets = Brackets::default();
    for line in text.split(['\n', '\r']) {
        if let Some((mark, length)) = fence {
            if closes_fence(line, mark, length) {
                fence = None;
            }
            continue;
        }
        if let Some(opened) = opens_fence(line) {
            fence = Some(opened);
            continue;
        }
        if line.trim().is_empty() {
            emphasis = 0;
            brackets = Brackets::default();
            continue;
        }
        let prefix = container_prefix(line);
        if prefix.depth > MAX_NESTING {
            return false;
        }
        if prefix.item {
            emphasis = 0;
            brackets = Brackets::default();
        }
        scan_inline(&line.as_bytes()[prefix.end..], &mut emphasis, &mut brackets);
        if emphasis > MAX_EMPHASIS || brackets.deepest > MAX_NESTING {
            return false;
        }
    }
    true
}

pub fn shallow_or_code(text: &str) -> String {
    if is_shallow(text) {
        text.to_owned()
    } else {
        code_block(text, "")
    }
}

pub fn fill_empty_list_items(text: &str) -> Cow<'_, str> {
    if !has_empty_list_candidate(text) || !is_shallow(text) {
        return Cow::Borrowed(text);
    }
    let options = markdown::ParseOptions::gfm();
    let parsed = catch_unwind(AssertUnwindSafe(|| markdown::to_mdast(text, &options)))
        .ok()
        .and_then(Result::ok);
    let Some(root) = parsed else {
        return Cow::Borrowed(text);
    };
    let mut holes = Vec::new();
    collect_empty_list_items(&root, text, &mut holes);
    if holes.is_empty() {
        return Cow::Borrowed(text);
    }
    holes.sort_by_key(|range| range.start);
    let mut out = String::with_capacity(text.len() + holes.len() * 3);
    let mut cursor = 0;
    for hole in holes {
        if hole.start < cursor || hole.end > text.len() {
            continue;
        }
        out.push_str(&text[cursor..hole.start]);
        out.push_str(" \u{00a0}");
        cursor = hole.end;
    }
    out.push_str(&text[cursor..]);
    Cow::Owned(out)
}

fn has_empty_list_candidate(text: &str) -> bool {
    let mut fence: Option<(u8, usize)> = None;
    for line in text.split(['\n', '\r']) {
        if let Some((mark, length)) = fence {
            if closes_fence(line, mark, length) {
                fence = None;
            }
            continue;
        }
        if let Some(opened) = opens_fence(line) {
            fence = Some(opened);
            continue;
        }
        let prefix = container_prefix(line);
        if prefix.item && line[prefix.end..].trim().is_empty() {
            return true;
        }
    }
    false
}

fn collect_empty_list_items(node: &Node, text: &str, holes: &mut Vec<Range<usize>>) {
    if let Node::ListItem(item) = node
        && item.children.is_empty()
        && let Some((range, _)) = span(node)
        && let Some(slice) = text.get(range.clone())
    {
        let first_len = slice.find(['\n', '\r']).unwrap_or(slice.len());
        let trimmed = slice[..first_len].trim_end_matches([' ', '\t']);
        if !trimmed.is_empty() {
            holes.push(range.start + trimmed.len()..range.start + first_len);
        }
        return;
    }
    for child in node.children().map(Vec::as_slice).unwrap_or_default() {
        collect_empty_list_items(child, text, holes);
    }
}

pub fn code_block(source: &str, language: &str) -> String {
    let fence = "`".repeat(longest_run(source, '`').max(2) + 1);
    format!("{fence}{language}\n{source}\n{fence}")
}

#[derive(Default)]
struct Brackets {
    depth: usize,
    deepest: usize,
}

struct Prefix {
    depth: usize,
    end: usize,
    item: bool,
}

fn fence_run(line: &str) -> Option<(u8, usize, &str)> {
    let indent = line.bytes().take_while(|b| *b == b' ').count();
    if indent > 3 {
        return None;
    }
    let rest = &line[indent..];
    let mark = *rest.as_bytes().first()?;
    if mark != b'`' && mark != b'~' {
        return None;
    }
    let length = rest.bytes().take_while(|b| *b == mark).count();
    (length >= 3).then(|| (mark, length, &rest[length..]))
}

fn opens_fence(line: &str) -> Option<(u8, usize)> {
    if line.starts_with(' ') {
        return None;
    }
    let (mark, length, info) = fence_run(line)?;
    (mark != b'`' || !info.contains('`')).then_some((mark, length))
}

fn closes_fence(line: &str, mark: u8, length: usize) -> bool {
    fence_run(line)
        .is_some_and(|(found, run, rest)| found == mark && run >= length && rest.trim().is_empty())
}

fn container_prefix(line: &str) -> Prefix {
    let bytes = line.as_bytes();
    let (mut quotes, mut markers, mut indent, mut marker_indent) = (0, 0, 0, 0);
    let spaced = |at: usize| matches!(bytes.get(at), Some(b' ' | b'\t') | None);
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'>' => quotes += 1,
            b' ' => indent += 1,
            b'\t' => indent += 4,
            b'-' | b'*' | b'+' if spaced(at + 1) => {
                markers += 1;
                marker_indent = indent;
            }
            b'0'..=b'9' => {
                let digits = bytes[at..]
                    .iter()
                    .take_while(|b| b.is_ascii_digit())
                    .count();
                let next = at + digits;
                if !matches!(bytes.get(next), Some(b'.' | b')')) || !spaced(next + 1) {
                    break;
                }
                markers += 1;
                marker_indent = indent;
                at = next;
            }
            b'[' if bytes.get(at + 1) == Some(&b'^') => {
                let Some(close) = line[at..].find("]:").map(|end| at + end) else {
                    break;
                };
                if !spaced(close + 2) {
                    break;
                }
                markers += 1;
                marker_indent = indent;
                at = close + 1;
            }
            _ => break,
        }
        at += 1;
    }
    let depth = if markers > 0 {
        quotes + markers + marker_indent / 2
    } else {
        quotes
    };
    Prefix {
        depth,
        end: at,
        item: markers > 0,
    }
}

fn scan_inline(bytes: &[u8], emphasis: &mut usize, brackets: &mut Brackets) {
    let mut at = 0;
    let mut unmatched = 0u64;
    while let Some(&byte) = bytes.get(at) {
        match byte {
            b'\\' => at += 1,
            b'`' => {
                let run = bytes[at..].iter().take_while(|b| **b == b'`').count();
                at += run;
                if run < 64 && unmatched & (1 << run) == 0 {
                    match closing_run(&bytes[at..], run) {
                        Some(close) => at += close + run,
                        None => unmatched |= 1 << run,
                    }
                }
                continue;
            }
            b'*' => *emphasis += 1,
            b'_' => {
                let word = |b: Option<&u8>| b.is_some_and(u8::is_ascii_alphanumeric);
                if !(at > 0 && word(bytes.get(at - 1)) && word(bytes.get(at + 1))) {
                    *emphasis += 1;
                }
            }
            b'[' => {
                brackets.depth += 1;
                brackets.deepest = brackets.deepest.max(brackets.depth);
            }
            b']' => brackets.depth = brackets.depth.saturating_sub(1),
            _ => {}
        }
        at += 1;
    }
}

fn closing_run(bytes: &[u8], run: usize) -> Option<usize> {
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'`' {
            let found = bytes[at..].iter().take_while(|b| **b == b'`').count();
            if found == run {
                return Some(at);
            }
            at += found;
        } else {
            at += 1;
        }
    }
    None
}

fn label_key(label: &str) -> String {
    label
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn bracketed(source: &str) -> impl Iterator<Item = &str> {
    let mut open: Vec<usize> = Vec::new();
    let mut escaped = false;
    source.char_indices().filter_map(move |(at, c)| {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '[' => open.push(at + 1),
            ']' => return open.pop().map(|start| &source[start..at]),
            _ => {}
        }
        None
    })
}

fn newlines(text: &str) -> u32 {
    u32::try_from(text.bytes().filter(|&b| b == b'\n').count()).unwrap_or(u32::MAX)
}

fn normalize(source: &str, ordered_item: bool) -> String {
    let mut out = String::with_capacity(source.len());
    for (ix, line) in source.trim().lines().enumerate() {
        if ix > 0 {
            out.push('\n');
        }
        let line = line.trim_end();
        let digits = line.bytes().take_while(u8::is_ascii_digit).count();
        if ordered_item && ix == 0 && digits > 0 && line[digits..].starts_with(['.', ')']) {
            out.push('1');
            out.push_str(&line[digits..]);
        } else {
            out.push_str(line);
        }
    }
    out
}

fn longest_run(text: &str, c: char) -> usize {
    let mut longest = 0;
    let mut current = 0;
    for ch in text.chars() {
        if ch == c {
            current += 1;
            longest = longest.max(current);
        } else {
            current = 0;
        }
    }
    longest
}
