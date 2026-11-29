use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextEdit {
    pub range: Range<usize>,
    pub text: String,
    pub selection: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Inline {
    Bold,
    Italic,
    Code,
    Strikethrough,
}

impl Inline {
    fn marker(self) -> &'static str {
        match self {
            Inline::Bold => "**",
            Inline::Italic => "_",
            Inline::Code => "`",
            Inline::Strikethrough => "~~",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinePrefix {
    Quote,
    Bullet,
    Numbered,
    Task,
}

pub fn toggle_inline(text: &str, selection: Range<usize>, style: Inline) -> TextEdit {
    let selection = clamp(text, selection);
    if style == Inline::Code && text[selection.clone()].contains('\n') {
        return code_block(text, selection);
    }
    let marker = style.marker();
    let m = marker.len();
    let inner = trimmed(text, selection.clone());
    if inner.is_empty() {
        let at = selection.end;
        return TextEdit {
            range: at..at,
            text: format!("{marker}{marker}"),
            selection: at + m..at + m,
        };
    }
    let selected = &text[inner.clone()];
    if text[..inner.start].ends_with(marker) && text[inner.end..].starts_with(marker) {
        return TextEdit {
            range: inner.start - m..inner.end + m,
            text: selected.to_string(),
            selection: inner.start - m..inner.end - m,
        };
    }
    if selected.len() >= 2 * m && selected.starts_with(marker) && selected.ends_with(marker) {
        let unwrapped = &selected[m..selected.len() - m];
        return TextEdit {
            range: inner.clone(),
            text: unwrapped.to_string(),
            selection: inner.start..inner.start + unwrapped.len(),
        };
    }
    TextEdit {
        range: inner.clone(),
        text: format!("{marker}{selected}{marker}"),
        selection: inner.start + m..inner.end + m,
    }
}

pub fn code_block(text: &str, selection: Range<usize>) -> TextEdit {
    let selection = clamp(text, selection);
    if selection.is_empty() {
        let at = selection.start;
        let lead = if at_line_start(text, at) { "" } else { "\n" };
        let trail = if at_line_end(text, at) { "" } else { "\n" };
        let opening = format!("{lead}```\n");
        return TextEdit {
            range: at..at,
            text: format!("{opening}\n```{trail}"),
            selection: at + opening.len()..at + opening.len(),
        };
    }
    let lines = line_span(text, selection);
    let body = &text[lines.clone()];
    TextEdit {
        range: lines.clone(),
        text: format!("```\n{body}\n```"),
        selection: lines.start + 4..lines.start + 4 + body.len(),
    }
}

pub fn link(text: &str, selection: Range<usize>) -> TextEdit {
    let selection = clamp(text, selection);
    let inner = trimmed(text, selection.clone());
    let selected = &text[inner.clone()];
    if inner.is_empty() {
        let at = selection.end;
        return TextEdit {
            range: at..at,
            text: "[](url)".to_string(),
            selection: at + 1..at + 1,
        };
    }
    if is_url(selected) {
        return TextEdit {
            range: inner.clone(),
            text: format!("[]({selected})"),
            selection: inner.start + 1..inner.start + 1,
        };
    }
    let url = inner.start + selected.len() + 3;
    TextEdit {
        range: inner.clone(),
        text: format!("[{selected}](url)"),
        selection: url..url + 3,
    }
}

pub fn toggle_line_prefix(text: &str, selection: Range<usize>, kind: LinePrefix) -> TextEdit {
    let selection = clamp(text, selection);
    let span = line_span(text, selection.clone());
    let lines: Vec<&str> = text[span.clone()].split('\n').collect();
    let counted = |line: &str| kind == LinePrefix::Quote || !line.trim().is_empty();
    let remove = lines
        .iter()
        .filter(|line| counted(line))
        .all(|line| prefix_len(line, kind).is_some());
    let mut number = 0;
    let mut cursor_shift: isize = 0;
    let mut offset = span.start;
    let mut out = Vec::with_capacity(lines.len());
    for line in &lines {
        let line_end = offset + line.len();
        let shift = if !counted(line) {
            out.push(line.to_string());
            0
        } else if remove {
            let cut = prefix_len(line, kind).unwrap_or(0);
            out.push(line[cut..].to_string());
            -(cut as isize)
        } else {
            number += 1;
            let prefix = match kind {
                LinePrefix::Quote if line.is_empty() => ">".to_string(),
                LinePrefix::Quote => "> ".to_string(),
                LinePrefix::Bullet => "- ".to_string(),
                LinePrefix::Numbered => format!("{number}. "),
                LinePrefix::Task => "- [ ] ".to_string(),
            };
            out.push(format!("{prefix}{line}"));
            prefix.len() as isize
        };
        if (offset..=line_end).contains(&selection.start) {
            cursor_shift = shift;
        }
        offset = line_end + 1;
    }
    let replaced = out.join("\n");
    let selection = if selection.is_empty() {
        let line_start = line_start(text, selection.start);
        let at = (selection.start as isize + cursor_shift).max(line_start as isize) as usize;
        at..at
    } else {
        span.start..span.start + replaced.len()
    };
    TextEdit {
        range: span,
        text: replaced,
        selection,
    }
}

pub fn suggestion(text: &str, selection: Range<usize>, lines: &str) -> TextEdit {
    let selection = clamp(text, selection);
    let lead = if at_line_start(text, selection.start) {
        ""
    } else {
        "\n"
    };
    let trail = if at_line_end(text, selection.end) {
        ""
    } else {
        "\n"
    };
    let fence = "`".repeat(longest_backtick_run(lines).max(2) + 1);
    let opening = format!("{lead}{fence}suggestion\n");
    let body_start = selection.start + opening.len();
    TextEdit {
        range: selection,
        text: format!("{opening}{lines}\n{fence}{trail}"),
        selection: body_start..body_start + lines.len(),
    }
}

fn longest_backtick_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

fn prefix_len(line: &str, kind: LinePrefix) -> Option<usize> {
    match kind {
        LinePrefix::Quote => line
            .strip_prefix("> ")
            .map(|_| 2)
            .or_else(|| line.strip_prefix('>').map(|_| 1)),
        LinePrefix::Bullet => ["- ", "* ", "+ "]
            .iter()
            .find(|p| line.starts_with(**p) && !line[2..].starts_with("[ ] "))
            .map(|p| p.len()),
        LinePrefix::Numbered => {
            let digits = line.bytes().take_while(u8::is_ascii_digit).count();
            (digits > 0 && line[digits..].starts_with(". ")).then_some(digits + 2)
        }
        LinePrefix::Task => ["- [ ] ", "- [x] ", "- [X] "]
            .iter()
            .find(|p| line.starts_with(**p))
            .map(|p| p.len()),
    }
}

fn clamp(text: &str, selection: Range<usize>) -> Range<usize> {
    let floor = |mut at: usize| {
        at = at.min(text.len());
        while !text.is_char_boundary(at) {
            at -= 1;
        }
        at
    };
    let start = floor(selection.start.min(selection.end));
    let end = floor(selection.start.max(selection.end));
    start..end
}

fn trimmed(text: &str, selection: Range<usize>) -> Range<usize> {
    let selected = &text[selection.clone()];
    let start = selection.start + (selected.len() - selected.trim_start().len());
    let end = selection.end - (selected.len() - selected.trim_end().len());
    start..end.max(start)
}

fn line_start(text: &str, at: usize) -> usize {
    text[..at].rfind('\n').map_or(0, |ix| ix + 1)
}

fn line_end(text: &str, at: usize) -> usize {
    text[at..].find('\n').map_or(text.len(), |ix| at + ix)
}

fn line_span(text: &str, selection: Range<usize>) -> Range<usize> {
    let last = if selection.end > selection.start && at_line_start(text, selection.end) {
        selection.end - 1
    } else {
        selection.end
    };
    line_start(text, selection.start)..line_end(text, last)
}

fn at_line_start(text: &str, at: usize) -> bool {
    at == 0 || text[..at].ends_with('\n')
}

fn at_line_end(text: &str, at: usize) -> bool {
    at == text.len() || text[at..].starts_with('\n')
}

fn is_url(text: &str) -> bool {
    (text.starts_with("https://") || text.starts_with("http://"))
        && !text.contains(char::is_whitespace)
}
