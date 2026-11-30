use ::agent::prompt::{self, Attachment, CommentNote, CommentThread, Selection};
use gpui::{Context, Window};
use gpui_component::WindowExt as _;
use review_core::diff_link::DiffLink;
use review_core::{LineKind, Side};

use super::AgentPanel;
use super::context::thread_position;
use crate::review::DiscussionView;
use crate::review::comments::opens_in_browser;

const SCHEME: &str = "diff:";
const MAX_SELECTION_CHARS: usize = 20_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LinkKind {
    Diff,
    Browser,
    Ignored,
}

pub(super) fn classify(url: &str) -> LinkKind {
    if url
        .get(..SCHEME.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(SCHEME))
    {
        LinkKind::Diff
    } else if opens_in_browser(url) {
        LinkKind::Browser
    } else {
        LinkKind::Ignored
    }
}

pub(super) fn resolve_file<'a>(
    files: impl IntoIterator<Item = (&'a str, Option<&'a str>)> + Clone,
    path: &str,
) -> Option<usize> {
    review_core::overview::match_files(files, path)
        .first()
        .copied()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::review) struct Target {
    pub file: usize,
    pub scroll: Option<(Side, u32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::review) enum LinkPlan {
    Open(Target),
    NotInReview,
}

pub(in crate::review) fn plan_link<'a>(
    link: &DiffLink,
    files: impl IntoIterator<Item = (&'a str, Option<&'a str>)> + Clone,
    locate: impl FnOnce(usize) -> Option<LineKind>,
) -> LinkPlan {
    let Some(file) = resolve_file(files, &link.path) else {
        return LinkPlan::NotInReview;
    };
    let scroll = link.range.and_then(|(side, _, _)| {
        let kind = locate(file)?;
        let line = match side {
            Side::New => kind.new_line(),
            Side::Old => kind.old_line(),
        }?;
        Some((side, line))
    });
    LinkPlan::Open(Target { file, scroll })
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(in crate::review) struct SideText {
    pub(in crate::review) text: String,
    pub(in crate::review) numbers: Vec<u32>,
}

impl SideText {
    fn push(&mut self, number: u32, line: &str) {
        if !self.numbers.is_empty() {
            self.text.push('\n');
        }
        self.text.push_str(line);
        self.numbers.push(number);
    }
}

fn hunk_start(line: &str) -> Option<(u32, u32, u32, u32)> {
    let rest = line.strip_prefix("@@ -")?;
    let (ranges, _) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let parse = |range: &str| -> Option<(u32, u32)> {
        match range.split_once(',') {
            Some((start, count)) => Some((start.parse().ok()?, count.parse().ok()?)),
            None => Some((range.parse().ok()?, 1)),
        }
    };
    let (old_start, old_count) = parse(old)?;
    let (new_start, new_count) = parse(new)?;
    Some((old_start, old_count, new_start, new_count))
}

pub(in crate::review) fn patch_sides(section: &str) -> (SideText, SideText) {
    let mut old = SideText::default();
    let mut new = SideText::default();
    let mut lines = section.split('\n').map(|line| line.trim_end_matches('\r'));
    while let Some(line) = lines.next() {
        let Some((old_start, old_count, new_start, new_count)) = hunk_start(line) else {
            continue;
        };
        let (mut old_no, mut old_left) = (old_start, old_count);
        let (mut new_no, mut new_left) = (new_start, new_count);
        while old_left > 0 || new_left > 0 {
            let Some(line) = lines.next() else {
                break;
            };
            match line.as_bytes().first() {
                Some(b'-') if old_left > 0 => {
                    old.push(old_no, &line[1..]);
                    old_no += 1;
                    old_left -= 1;
                }
                Some(b'+') if new_left > 0 => {
                    new.push(new_no, &line[1..]);
                    new_no += 1;
                    new_left -= 1;
                }
                Some(b'\\') => {}
                Some(b' ') | None if old_left > 0 && new_left > 0 => {
                    let text = line.get(1..).unwrap_or("");
                    old.push(old_no, text);
                    new.push(new_no, text);
                    old_no += 1;
                    new_no += 1;
                    old_left -= 1;
                    new_left -= 1;
                }
                _ => break,
            }
        }
    }
    (old, new)
}

const MAX_CANDIDATES: usize = 1_000_000;

fn candidates(side: Side, shown: &SideText, text: &str) -> Vec<(Side, u32, u32)> {
    let breaks = text.matches('\n').count();
    let mut found = Vec::new();
    let (mut counted_to, mut first) = (0, 0);
    for (offset, _) in shown.text.match_indices(text).take(MAX_CANDIDATES) {
        first += shown.text[counted_to..offset].matches('\n').count();
        counted_to = offset;
        let (Some(&first_no), Some(&last_no)) =
            (shown.numbers.get(first), shown.numbers.get(first + breaks))
        else {
            continue;
        };
        found.push((side, first_no, last_no));
    }
    found
}

pub(in crate::review) fn locate_selection(
    old: &SideText,
    new: &SideText,
    text: &str,
    hovered: Option<(Side, u32)>,
) -> Option<(Side, u32, u32)> {
    let text = text.replace("\r\n", "\n");
    let text = text.trim_matches('\n');
    if text.is_empty() {
        return None;
    }
    let mut found = candidates(Side::New, new, text);
    found.extend(candidates(Side::Old, old, text));
    match hovered {
        Some((side, line)) => found.into_iter().min_by_key(|&(found_side, first, last)| {
            let distance = if line < first {
                first - line
            } else {
                line.saturating_sub(last)
            };
            (found_side != side, distance)
        }),
        None => found.into_iter().next(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::review) struct AskInputs {
    pub gutter: Option<(usize, Side, u32, Side, u32)>,
    pub has_text: bool,
    pub text_file: Option<usize>,
    pub commit_view: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::review) enum AskPlan {
    OpenOnly,
    Refuse,
    Attach {
        file: usize,
        range: Option<(Side, u32, u32)>,
    },
    Locate {
        file: usize,
    },
}

pub(in crate::review) fn plan_ask(inputs: &AskInputs) -> AskPlan {
    if let Some((file, side, start, end_side, end)) = inputs.gutter {
        if inputs.commit_view {
            return AskPlan::Refuse;
        }
        let range = selection_span(side, start, end_side, end);
        return AskPlan::Attach {
            file,
            range: Some(range),
        };
    }
    let Some(file) = inputs.text_file.filter(|_| inputs.has_text) else {
        return AskPlan::OpenOnly;
    };
    if inputs.commit_view {
        AskPlan::Refuse
    } else {
        AskPlan::Locate { file }
    }
}

pub(in crate::review) fn selection_span(
    side: Side,
    start: u32,
    end_side: Side,
    end: u32,
) -> (Side, u32, u32) {
    if side == end_side {
        (side, start.min(end), start.max(end))
    } else {
        (end_side, end, end)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::review) struct PendingSelection {
    pub path: String,
    pub range: Option<(Side, u32, u32)>,
    pub text: String,
    pub marker: String,
    pub agent: String,
}

impl PendingSelection {
    pub(in crate::review) fn new(
        path: String,
        range: Option<(Side, u32, u32)>,
        text: &str,
    ) -> Self {
        let text = match text.char_indices().nth(MAX_SELECTION_CHARS) {
            Some((end, _)) => text[..end].to_owned(),
            None => text.to_owned(),
        };
        let selection = Selection {
            path: &path,
            range,
            text: &text,
        };
        let marker = prompt::selection_link(&selection);
        let agent = prompt::agent_selection_link(&selection);
        Self {
            path,
            range,
            text,
            marker,
            agent,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::review) struct PendingComment {
    pub thread: CommentThread,
    pub marker: String,
    pub agent: String,
}

impl PendingComment {
    pub(in crate::review) fn new(discussion: &DiscussionView) -> Self {
        let thread = CommentThread {
            id: discussion.id.clone(),
            resolved: discussion.resolved,
            position: discussion.position.as_ref().and_then(|position| {
                thread_position(
                    position.old_path.as_deref(),
                    position.new_path.as_deref(),
                    position.old_line,
                    position.new_line,
                )
            }),
            notes: discussion
                .notes
                .iter()
                .map(|note| CommentNote {
                    author: note.author.to_string(),
                    username: note.username.to_string(),
                    created_at: note.created_at.to_string(),
                    body: note.body.to_string(),
                })
                .collect(),
        };
        let marker = prompt::comment_marker(&thread);
        let agent = prompt::agent_comment_marker(&thread);
        Self {
            thread,
            marker,
            agent,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::review) enum Pending {
    Selection(PendingSelection),
    Comment(PendingComment),
}

impl Pending {
    pub(super) fn marker(&self) -> &str {
        match self {
            Pending::Selection(selection) => &selection.marker,
            Pending::Comment(comment) => &comment.marker,
        }
    }

    fn agent(&self) -> &str {
        match self {
            Pending::Selection(selection) => &selection.agent,
            Pending::Comment(comment) => &comment.agent,
        }
    }

    fn same_source(&self, other: &Pending) -> bool {
        match (self, other) {
            (Pending::Selection(a), Pending::Selection(b)) => {
                a.path == b.path && a.range == b.range && a.text == b.text
            }
            (Pending::Comment(a), Pending::Comment(b)) => a.thread.id == b.thread.id,
            _ => false,
        }
    }

    fn keep_markers_of(&mut self, old: &Pending) {
        let (marker, agent) = (old.marker().to_owned(), old.agent().to_owned());
        self.set_markers(marker, agent);
    }

    fn number(&mut self, n: usize) {
        let marker = numbered(self.marker(), n);
        let agent = numbered(self.agent(), n);
        self.set_markers(marker, agent);
    }

    fn set_markers(&mut self, marker: String, agent: String) {
        match self {
            Pending::Selection(selection) => {
                selection.marker = marker;
                selection.agent = agent;
            }
            Pending::Comment(comment) => {
                comment.marker = marker;
                comment.agent = agent;
            }
        }
    }

    fn attachment(&self) -> Attachment<'_> {
        match self {
            Pending::Selection(selection) => Attachment::Selection(
                &selection.agent,
                Selection {
                    path: &selection.path,
                    range: selection.range,
                    text: &selection.text,
                },
            ),
            Pending::Comment(comment) => Attachment::Comment(&comment.agent, &comment.thread),
        }
    }
}

pub(super) fn numbered(marker: &str, n: usize) -> String {
    let mut escaped = false;
    for (at, c) in marker.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            ']' => return format!("{} #{n}{}", &marker[..at], &marker[at..]),
            _ => {}
        }
    }
    format!("{marker} #{n}")
}

pub(super) fn attach(pending: &mut Vec<Pending>, input: &str, mut new: Pending) -> Option<String> {
    if let Some(old) = pending.iter_mut().find(|old| old.same_source(&new)) {
        new.keep_markers_of(old);
        *old = new;
        return (!input.contains(old.marker())).then(|| old.marker().to_owned());
    }
    let base = new.clone();
    let mut n = 1;
    while pending.iter().any(|old| old.marker() == new.marker()) {
        n += 1;
        new = base.clone();
        new.number(n);
    }
    let marker = new.marker().to_owned();
    pending.push(new);
    Some(marker)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Question {
    pub shown: String,
    pub prompt: String,
}

pub(super) fn compose_question(input: &str, pending: &[Pending]) -> Question {
    let shown = input.trim().to_owned();
    let mut question = String::with_capacity(shown.len());
    let mut used: Vec<&Pending> = Vec::new();
    let mut rest = shown.as_str();
    while let Some(c) = rest.chars().next() {
        let hit = pending
            .iter()
            .filter(|pending| rest.starts_with(pending.marker()))
            .max_by_key(|pending| pending.marker().len());
        match hit {
            Some(pending) => {
                question.push_str(pending.agent());
                rest = &rest[pending.marker().len()..];
                if !used.iter().any(|seen| std::ptr::eq(*seen, pending)) {
                    used.push(pending);
                }
            }
            None => {
                question.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    if used.is_empty() {
        return Question {
            prompt: shown.clone(),
            shown,
        };
    }
    let attachments: Vec<Attachment<'_>> =
        used.iter().map(|pending| pending.attachment()).collect();
    let prompt = prompt::question_with(&question, &attachments);
    Question { shown, prompt }
}

pub(super) fn input_with_marker(current: &str, marker: &str) -> String {
    let mut value = current.to_owned();
    if !value.is_empty() && !value.ends_with(char::is_whitespace) {
        value.push(' ');
    }
    value.push_str(marker);
    value.push(' ');
    value
}

impl AgentPanel {
    pub(in crate::review) fn ask(
        &mut self,
        pending: Option<Pending>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_sheet(cx) {
            window.close_sheet(cx);
        }
        self.open(cx);
        if let Some(pending) = pending {
            let current = self.input.read(cx).value().to_string();
            if let Some(marker) = attach(&mut self.pending, &current, pending) {
                let value = input_with_marker(&current, &marker);
                let end = value.len();
                self.input.update(cx, |input, cx| {
                    input.replace_all(value, window, cx);
                    input.set_selected_range(end..end, cx);
                });
            }
        }
        self.input.update(cx, |input, cx| input.focus(window, cx));
        cx.defer_in(window, |this, window, cx| {
            this.input.update(cx, |input, cx| input.focus(window, cx));
        });
        cx.notify();
    }
}
