use std::path::{Path, PathBuf};
use std::time::SystemTime;

use globset::{Glob, GlobBuilder, GlobSet, GlobSetBuilder};
use regex::{Regex, RegexBuilder};

pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_BRACE_PATTERNS: usize = 256;
const MAX_BRACE_GROUPS: usize = 32;
pub const MAX_WALK_FILES: usize = 200_000;
const BINARY_PROBE: usize = 8192;
const MAX_LINE_CHARS: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialect {
    Rust,
    Extended,
    Basic,
    Fixed,
}

#[derive(Debug, Clone)]
pub struct PatternSpec {
    pub patterns: Vec<String>,
    pub dialect: Dialect,
    pub ignore_case: bool,
    pub smart_case: bool,
    pub word: bool,
    pub line: bool,
    pub multiline: bool,
}

impl PatternSpec {
    pub fn new(pattern: &str, dialect: Dialect) -> Self {
        Self {
            patterns: vec![pattern.to_owned()],
            dialect,
            ignore_case: false,
            smart_case: false,
            word: false,
            line: false,
            multiline: false,
        }
    }

    pub fn compile(&self) -> Result<Regex, String> {
        if self.patterns.is_empty() {
            return Err("no pattern given".to_owned());
        }
        let parts: Vec<String> = self
            .patterns
            .iter()
            .map(|pattern| match self.dialect {
                Dialect::Rust | Dialect::Extended => pattern.clone(),
                Dialect::Basic => basic_to_rust(pattern),
                Dialect::Fixed => regex::escape(pattern),
            })
            .map(|part| {
                if self.word {
                    format!(r"\b(?:{part})\b")
                } else if self.line {
                    format!("^(?:{part})$")
                } else {
                    format!("(?:{part})")
                }
            })
            .collect();
        let insensitive = self.ignore_case
            || (self.smart_case
                && !self
                    .patterns
                    .iter()
                    .any(|pattern| pattern.chars().any(char::is_uppercase)));
        RegexBuilder::new(&parts.join("|"))
            .case_insensitive(insensitive)
            .multi_line(true)
            .dot_matches_new_line(self.multiline)
            .size_limit(32 * 1024 * 1024)
            .build()
            .map_err(|error| format!("regex parse error: {error}"))
    }
}

pub fn basic_to_rust(pattern: &str) -> String {
    let mut out = String::new();
    let mut chars = pattern.chars().peekable();
    let mut in_class = false;
    while let Some(c) = chars.next() {
        if in_class {
            out.push(c);
            if c == ']' {
                in_class = false;
            }
            continue;
        }
        match c {
            '[' => {
                in_class = true;
                out.push('[');
                if chars.peek() == Some(&'^') {
                    out.push(chars.next().unwrap_or('^'));
                }
                if chars.peek() == Some(&']') {
                    out.push(chars.next().unwrap_or(']'));
                }
            }
            '\\' => match chars.next() {
                Some(next @ ('(' | ')' | '|' | '{' | '}' | '+' | '?')) => out.push(next),
                Some('<' | '>') => out.push_str(r"\b"),
                Some(next) => {
                    out.push('\\');
                    out.push(next);
                }
                None => out.push_str(r"\\"),
            },
            '(' | ')' | '|' | '{' | '}' | '+' | '?' => {
                out.push('\\');
                out.push(c);
            }
            other => out.push(other),
        }
    }
    out
}

pub fn type_extensions(name: &str) -> Option<&'static [&'static str]> {
    Some(match name {
        "rust" | "rs" => &["rs"],
        "js" => &["js", "mjs", "cjs", "jsx", "vue"],
        "ts" | "typescript" => &["ts", "tsx", "mts", "cts"],
        "py" | "python" => &["py", "pyi"],
        "go" => &["go"],
        "java" => &["java"],
        "kotlin" | "kt" => &["kt", "kts"],
        "scala" => &["scala", "sc"],
        "swift" => &["swift"],
        "c" => &["c", "h"],
        "cpp" => &["cpp", "cc", "cxx", "c++", "hpp", "hh", "hxx", "h", "inl"],
        "cs" | "csharp" => &["cs"],
        "rb" | "ruby" => &["rb", "rake", "gemspec"],
        "php" => &["php"],
        "lua" => &["lua"],
        "dart" => &["dart"],
        "elixir" | "ex" => &["ex", "exs"],
        "erlang" => &["erl", "hrl"],
        "haskell" | "hs" => &["hs", "lhs"],
        "ocaml" => &["ml", "mli"],
        "zig" => &["zig"],
        "sh" | "shell" => &["sh", "bash", "zsh", "fish"],
        "ps" | "powershell" => &["ps1", "psm1"],
        "sql" => &["sql"],
        "html" => &["html", "htm"],
        "css" => &["css", "scss", "sass", "less"],
        "md" | "markdown" => &["md", "markdown", "mdx"],
        "json" => &["json", "jsonc", "json5"],
        "yaml" | "yml" => &["yaml", "yml"],
        "toml" => &["toml"],
        "xml" => &["xml", "xsd", "xsl"],
        "proto" | "protobuf" => &["proto"],
        "svelte" => &["svelte"],
        "vue" => &["vue"],
        "graphql" => &["graphql", "gql"],
        "tf" | "terraform" => &["tf", "tfvars"],
        "txt" => &["txt"],
        _ => return None,
    })
}

#[derive(Debug, Default, Clone)]
pub struct Filter {
    pub(crate) globs: Vec<(GlobSet, bool, bool)>,
    pub(crate) types: Vec<&'static [&'static str]>,
    pub(crate) not_types: Vec<&'static [&'static str]>,
    pub hidden: bool,
    pub no_ignore: bool,
}

impl Filter {
    pub fn glob(&mut self, pattern: &str) -> Result<(), String> {
        let (negated, pattern) = match pattern.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, pattern),
        };
        let mut builder = GlobSetBuilder::new();
        for part in expand_braces(pattern)? {
            builder.add(glob(&part)?);
        }
        let set = builder.build().map_err(|error| error.to_string())?;
        self.globs.push((set, negated, pattern.contains('/')));
        Ok(())
    }

    pub fn file_type(&mut self, name: &str, negated: bool) -> Result<(), String> {
        let extensions =
            type_extensions(name).ok_or_else(|| format!("unrecognized file type: {name}"))?;
        if negated {
            self.not_types.push(extensions);
        } else {
            self.types.push(extensions);
        }
        Ok(())
    }

    pub fn accepts(&self, relative: &str) -> bool {
        let name = relative.rsplit('/').next().unwrap_or(relative);
        let extension = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
        if !self.types.is_empty()
            && !self
                .types
                .iter()
                .any(|list| list.iter().any(|ext| ext.eq_ignore_ascii_case(extension)))
        {
            return false;
        }
        if self
            .not_types
            .iter()
            .any(|list| list.iter().any(|ext| ext.eq_ignore_ascii_case(extension)))
        {
            return false;
        }
        let positives: Vec<&(GlobSet, bool, bool)> = self
            .globs
            .iter()
            .filter(|(_, negated, _)| !negated)
            .collect();
        let hit = |(set, _, pathy): &(GlobSet, bool, bool)| {
            if *pathy {
                set.is_match(relative)
            } else {
                set.is_match(name) || set.is_match(relative)
            }
        };
        if !positives.is_empty() && !positives.iter().any(|entry| hit(entry)) {
            return false;
        }
        !self
            .globs
            .iter()
            .filter(|(_, negated, _)| *negated)
            .any(hit)
    }
}

fn glob(pattern: &str) -> Result<Glob, String> {
    GlobBuilder::new(pattern)
        .literal_separator(pattern.contains('/'))
        .build()
        .map_err(|error| format!("invalid glob `{pattern}`: {error}"))
}

pub fn expand_braces(pattern: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    if pattern.matches('{').count() <= MAX_BRACE_GROUPS && expand_into(pattern, &mut out) {
        Ok(out)
    } else {
        Err(format!(
            "`{pattern}` expands to more than {MAX_BRACE_PATTERNS} patterns"
        ))
    }
}

fn expand_into(pattern: &str, out: &mut Vec<String>) -> bool {
    let expanded = pattern.find('{').and_then(|open| {
        let close = open + pattern[open..].find('}')?;
        let body = &pattern[open + 1..close];
        body.contains(',')
            .then(|| (&pattern[..open], body, &pattern[close + 1..]))
    });
    let Some((head, body, tail)) = expanded else {
        if out.len() >= MAX_BRACE_PATTERNS {
            return false;
        }
        out.push(pattern.to_owned());
        return true;
    };
    body.split(',')
        .all(|choice| expand_into(&format!("{head}{choice}{tail}"), out))
}

pub fn path_matcher(pattern: &str) -> Result<GlobSet, String> {
    let mut builder = GlobSetBuilder::new();
    for part in expand_braces(pattern)? {
        builder.add(
            GlobBuilder::new(&part)
                .literal_separator(true)
                .build()
                .map_err(|error| format!("invalid glob `{part}`: {error}"))?,
        );
    }
    builder.build().map_err(|error| error.to_string())
}

#[derive(Debug, Clone)]
pub struct Found {
    pub path: PathBuf,
    pub shown: String,
    pub relative: String,
}

pub fn walk(
    start: &Path,
    shown_prefix: Option<&str>,
    filter: &Filter,
    stop: &std::sync::atomic::AtomicBool,
) -> Vec<Found> {
    let mut found = Vec::new();
    let walker = ignore::WalkBuilder::new(start)
        .hidden(!filter.hidden)
        .git_ignore(!filter.no_ignore)
        .git_global(!filter.no_ignore)
        .git_exclude(!filter.no_ignore)
        .ignore(!filter.no_ignore)
        .parents(!filter.no_ignore)
        .filter_entry(|entry| entry.file_name() != ".git")
        .sort_by_file_path(|a, b| a.cmp(b))
        .build();
    for entry in walker.flatten() {
        if stop.load(std::sync::atomic::Ordering::Relaxed) || found.len() >= MAX_WALK_FILES {
            break;
        }
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }
        let Ok(relative) = entry.path().strip_prefix(start) else {
            continue;
        };
        let relative = slashes(relative);
        if relative.is_empty() || !filter.accepts(&relative) {
            continue;
        }
        let shown = match shown_prefix {
            Some(prefix) => format!("{}/{relative}", prefix.trim_end_matches('/')),
            None => relative.clone(),
        };
        found.push(Found {
            path: entry.path().to_path_buf(),
            shown,
            relative,
        });
    }
    found
}

pub fn slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

pub fn modified(path: &Path) -> SystemTime {
    std::fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

pub enum Text {
    Lines(String),
    Binary,
    Unreadable(String),
}

pub fn read_text(path: &Path) -> Text {
    use std::io::Read;
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) => return Text::Unreadable(error.to_string()),
    };
    let mut bytes = Vec::new();
    if let Err(error) = file.take(MAX_FILE_BYTES + 1).read_to_end(&mut bytes) {
        return Text::Unreadable(error.to_string());
    }
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Text::Unreadable(format!(
            "the file is over {} MiB",
            MAX_FILE_BYTES / (1024 * 1024)
        ));
    }
    text_of(bytes)
}

pub fn text_of(bytes: Vec<u8>) -> Text {
    if bytes.iter().take(BINARY_PROBE).any(|byte| *byte == 0) {
        return Text::Binary;
    }
    Text::Lines(match String::from_utf8(bytes) {
        Ok(text) => text,
        Err(error) => String::from_utf8_lossy(error.as_bytes()).into_owned(),
    })
}

pub fn lines(text: &str) -> Vec<&str> {
    text.lines()
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

pub fn clip_line(line: &str) -> String {
    match line.char_indices().nth(MAX_LINE_CHARS) {
        Some((end, _)) => format!("{}… [line cut]", &line[..end]),
        None => line.to_owned(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub line: usize,
    pub spans: Vec<(usize, usize)>,
}

pub fn hits(text: &str, lines: &[&str], regex: &Regex, invert: bool, multiline: bool) -> Vec<Hit> {
    if multiline && !invert {
        let starts = line_starts(text);
        let mut found: Vec<Hit> = Vec::new();
        for m in regex.find_iter(text) {
            if m.start() == m.end() {
                continue;
            }
            let first = starts.partition_point(|start| *start <= m.start()) - 1;
            let last = starts.partition_point(|start| *start < m.end()) - 1;
            for line in first..=last.min(lines.len().saturating_sub(1)) {
                if found.last().is_none_or(|hit| hit.line < line) {
                    found.push(Hit {
                        line,
                        spans: Vec::new(),
                    });
                }
            }
        }
        return found;
    }
    lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| {
            let spans: Vec<(usize, usize)> = regex
                .find_iter(line)
                .filter(|m| m.start() != m.end())
                .map(|m| (m.start(), m.end()))
                .collect();
            let matched = !spans.is_empty() || regex.is_match(line);
            (matched != invert).then_some(Hit {
                line: index,
                spans: if invert { Vec::new() } else { spans },
            })
        })
        .collect()
}

fn line_starts(text: &str) -> Vec<usize> {
    let mut starts = vec![0];
    starts.extend(
        text.char_indices()
            .filter(|(_, c)| *c == '\n')
            .map(|(index, _)| index + 1),
    );
    starts
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Shape {
    pub name: bool,
    pub numbers: bool,
    pub before: usize,
    pub after: usize,
    pub only_matching: bool,
}

pub fn render(shown: &str, lines: &[&str], hits: &[Hit], shape: Shape, out: &mut Vec<String>) {
    let prefix = |index: usize, separator: char| {
        let mut text = String::new();
        if shape.name {
            text.push_str(shown);
            text.push(separator);
        }
        if shape.numbers {
            text.push_str(&(index + 1).to_string());
            text.push(separator);
        }
        text
    };
    if shape.only_matching {
        for hit in hits {
            for (start, end) in &hit.spans {
                let line = lines[hit.line];
                out.push(format!("{}{}", prefix(hit.line, ':'), &line[*start..*end]));
            }
        }
        return;
    }
    let context = shape.before > 0 || shape.after > 0;
    let mut last_printed: Option<usize> = None;
    let matched: std::collections::BTreeSet<usize> = hits.iter().map(|hit| hit.line).collect();
    for hit in hits {
        let from = hit.line.saturating_sub(shape.before);
        let to = hit
            .line
            .saturating_add(shape.after)
            .min(lines.len().saturating_sub(1));
        let from = match last_printed {
            Some(last) if last >= from => last + 1,
            Some(last) => {
                if context && from > last + 1 {
                    out.push("--".to_owned());
                }
                from
            }
            None => from,
        };
        for (index, line) in lines.iter().enumerate().take(to + 1).skip(from) {
            let separator = if matched.contains(&index) { ':' } else { '-' };
            out.push(format!("{}{}", prefix(index, separator), clip_line(line)));
            last_printed = Some(index);
        }
    }
}
