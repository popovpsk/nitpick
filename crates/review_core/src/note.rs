use std::cmp::Reverse;
use std::fmt::Write as _;

use crate::line_map::Side;

const REACH: usize = 3;
const MAX_CHARS: usize = 400;

type Lines<'a, 'b> = &'a [(u32, &'b str)];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteAnchor {
    pub side: Side,
    pub line: u32,
    pub code: String,
    pub above: Vec<String>,
    pub below: Vec<String>,
}

pub struct CopiedNote<'a> {
    pub path: &'a str,
    pub line: u32,
    pub side: Side,
    pub found: bool,
    pub code: &'a str,
    pub body: &'a str,
}

fn clip(text: &str) -> &str {
    let text = text.trim();
    match text.char_indices().nth(MAX_CHARS) {
        Some((end, _)) => &text[..end],
        None => text,
    }
}

fn telling(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

fn window<'a, 'b>(lines: Lines<'a, 'b>, ix: usize) -> (Lines<'a, 'b>, Lines<'a, 'b>) {
    let below = ix + 1;
    (
        &lines[ix.saturating_sub(REACH)..ix],
        &lines[below..(below + REACH).min(lines.len())],
    )
}

fn shared(wanted: &[String], lines: &[(u32, &str)]) -> usize {
    wanted
        .iter()
        .filter(|text| telling(text) && lines.iter().any(|(_, line)| clip(line) == **text))
        .count()
}

impl NoteAnchor {
    pub fn capture(lines: &[(u32, &str)], side: Side, line: u32) -> Option<NoteAnchor> {
        let ix = lines.iter().position(|&(number, _)| number == line)?;
        let (above, below) = window(lines, ix);
        let texts = |lines: &[(u32, &str)]| {
            lines
                .iter()
                .map(|(_, text)| clip(text).to_string())
                .collect()
        };
        Some(NoteAnchor {
            side,
            line,
            code: clip(lines[ix].1).to_string(),
            above: texts(above),
            below: texts(below),
        })
    }

    pub fn locate(&self, lines: &[(u32, &str)]) -> Option<u32> {
        let neighbours = self.above.iter().chain(&self.below);
        let neighbours = neighbours.filter(|text| telling(text)).count();
        lines
            .iter()
            .enumerate()
            .filter(|(_, (_, text))| clip(text) == self.code)
            .map(|(ix, &(number, _))| {
                let (above, below) = window(lines, ix);
                let score = shared(&self.above, above) + shared(&self.below, below);
                (score, number)
            })
            .filter(|&(score, number)| {
                if neighbours == 0 {
                    telling(&self.code) || number == self.line
                } else {
                    score * 2 > neighbours
                }
            })
            .max_by_key(|&(score, number)| {
                (score, Reverse(number.abs_diff(self.line)), Reverse(number))
            })
            .map(|(_, number)| number)
    }
}

pub fn format_notes<'a>(subject: &str, notes: impl IntoIterator<Item = CopiedNote<'a>>) -> String {
    let mut out = format!("Review notes on {subject}\n");
    for note in notes {
        let removed = match note.side {
            Side::Old => " (removed line, old numbering)",
            Side::New => "",
        };
        let lost = if note.found {
            ""
        } else {
            " (line number from when the note was written, not found in the current diff)"
        };
        let _ = writeln!(out, "\n## {}:{}{removed}{lost}", note.path, note.line);
        if !note.code.is_empty() {
            let _ = writeln!(out, "> {}", note.code);
        }
        let _ = writeln!(out, "\n{}", note.body.trim());
    }
    out.trim_end().to_owned()
}

#[cfg(test)]
#[path = "note_tests.rs"]
mod tests;
