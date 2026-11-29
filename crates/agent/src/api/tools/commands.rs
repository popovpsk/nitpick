use std::path::{Path, PathBuf};
use std::time::SystemTime;

use globset::GlobBuilder;

use super::search::{
    self, Dialect, Filter, Found, PatternSpec, Shape, Text, hits, lines, read_text,
};
use super::{Out, Place};

pub const BUILTINS: [&str; 22] = [
    "basename", "cat", "dirname", "echo", "egrep", "false", "fgrep", "find", "grep", "head", "ls",
    "nl", "pwd", "rg", "sed", "sort", "tail", "tree", "true", "uniq", "wc", "which",
];

const MAX_FIND_ENTRIES: usize = 20_000;
const MAX_INPUT_BYTES: usize = 32 * 1024 * 1024;
const MAX_OUT_BYTES: usize = 8 * 1024 * 1024;
const CUT: &str = "(output cut: too large; narrow the command)";

pub fn run(name: &str, args: &[String], place: &Place, stdin: Option<&[u8]>) -> Out {
    let result = match name {
        "cat" => cat(args, place, stdin),
        "head" => head_tail(args, place, stdin, true),
        "tail" => head_tail(args, place, stdin, false),
        "nl" => nl(args, place, stdin),
        "wc" => wc(args, place, stdin),
        "sed" => sed(args, place, stdin),
        "sort" => sort(args, place, stdin),
        "uniq" => uniq(args, place, stdin),
        "echo" => Ok(echo(args)),
        "pwd" => Ok(Out::text(format!("{}\n", place.cwd.display()))),
        "basename" => Ok(Out::text(
            args.iter()
                .filter(|arg| !arg.starts_with('-'))
                .map(|arg| {
                    let trimmed = arg.trim_end_matches('/');
                    format!("{}\n", trimmed.rsplit('/').next().unwrap_or(trimmed))
                })
                .collect(),
        )),
        "dirname" => Ok(Out::text(
            args.iter()
                .filter(|arg| !arg.starts_with('-'))
                .map(|arg| {
                    let trimmed = arg.trim_end_matches('/');
                    match trimmed.rsplit_once('/') {
                        Some(("", _)) => "/\n".to_owned(),
                        Some((dir, _)) => format!("{dir}\n"),
                        None => ".\n".to_owned(),
                    }
                })
                .collect(),
        )),
        "true" => Ok(Out::text(String::new())),
        "false" => Ok(Out {
            stdout: Vec::new(),
            stderr: String::new(),
            status: 1,
        }),
        "which" => Ok(which(args)),
        "ls" => ls(args, place),
        "tree" => tree(args, place),
        "find" => find(args, place),
        "grep" => grep(args, place, stdin, Dialect::Basic),
        "egrep" => grep(args, place, stdin, Dialect::Extended),
        "fgrep" => grep(args, place, stdin, Dialect::Fixed),
        "rg" => rg(args, place, stdin),
        other => Err(format!("{other}: command not available")),
    };
    result.unwrap_or_else(|message| Out::error(format!("{name}: {message}")))
}

struct Spec {
    short_flags: &'static str,
    short_values: &'static str,
    long_flags: &'static [&'static str],
    long_values: &'static [&'static str],
    long_optional: &'static [&'static str],
}

#[derive(Default)]
struct Parsed {
    flags: Vec<(String, Option<String>)>,
    operands: Vec<String>,
}

impl Parsed {
    fn has(&self, names: &[&str]) -> bool {
        self.flags
            .iter()
            .any(|(name, _)| names.contains(&name.as_str()))
    }

    fn count(&self, names: &[&str]) -> usize {
        self.flags
            .iter()
            .filter(|(name, _)| names.contains(&name.as_str()))
            .count()
    }

    fn values(&self, names: &[&str]) -> Vec<String> {
        self.flags
            .iter()
            .filter(|(name, _)| names.contains(&name.as_str()))
            .filter_map(|(_, value)| value.clone())
            .collect()
    }

    fn last(&self, names: &[&str]) -> Option<String> {
        self.values(names).pop()
    }

    fn number(&self, names: &[&str]) -> Result<Option<usize>, String> {
        match self.last(names) {
            Some(value) => value
                .trim()
                .parse::<usize>()
                .map(Some)
                .map_err(|_| format!("invalid number: {value}")),
            None => Ok(None),
        }
    }
}

fn getopt(args: &[String], spec: &Spec) -> Result<Parsed, String> {
    let mut parsed = Parsed::default();
    let mut index = 0;
    let mut options = true;
    while index < args.len() {
        let arg = &args[index];
        index += 1;
        if !options || arg == "-" || !arg.starts_with('-') {
            parsed.operands.push(arg.clone());
            continue;
        }
        if arg == "--" {
            options = false;
            continue;
        }
        if let Some(long) = arg.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value.to_owned())),
                None => (long, None),
            };
            if spec.long_values.contains(&name) {
                let value = match inline {
                    Some(value) => value,
                    None => {
                        let value = args
                            .get(index)
                            .ok_or_else(|| format!("option --{name} needs a value"))?;
                        index += 1;
                        value.clone()
                    }
                };
                parsed.flags.push((name.to_owned(), Some(value)));
            } else if spec.long_flags.contains(&name) || spec.long_optional.contains(&name) {
                parsed.flags.push((name.to_owned(), inline));
            } else {
                return Err(format!("unsupported option --{name}"));
            }
            continue;
        }
        let chars: Vec<char> = arg[1..].chars().collect();
        let mut position = 0;
        while position < chars.len() {
            let flag = chars[position];
            position += 1;
            if spec.short_values.contains(flag) {
                let rest: String = chars[position..].iter().collect();
                let value = if rest.is_empty() {
                    let value = args
                        .get(index)
                        .ok_or_else(|| format!("option -{flag} needs a value"))?;
                    index += 1;
                    value.clone()
                } else {
                    rest
                };
                parsed.flags.push((flag.to_string(), Some(value)));
                break;
            } else if spec.short_flags.contains(flag) {
                parsed.flags.push((flag.to_string(), None));
            } else {
                return Err(format!("unsupported option -{flag}"));
            }
        }
    }
    Ok(parsed)
}

fn numeric_shorthand(args: &[String]) -> Vec<String> {
    args.iter()
        .flat_map(|arg| {
            let digits = arg
                .strip_prefix('-')
                .filter(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()));
            match digits {
                Some(number) => vec!["-n".to_owned(), number.to_owned()],
                None => vec![arg.clone()],
            }
        })
        .collect()
}

struct Input {
    name: Option<String>,
    text: String,
}

fn inputs(operands: &[String], place: &Place, stdin: Option<&[u8]>) -> Result<Vec<Input>, String> {
    if operands.is_empty() || operands == ["-"] {
        let bytes = stdin.unwrap_or_default();
        return Ok(vec![Input {
            name: None,
            text: String::from_utf8_lossy(bytes).into_owned(),
        }]);
    }
    let mut out = Vec::new();
    let mut total = 0usize;
    for operand in operands {
        let path = place.resolve(operand)?;
        if path.is_dir() {
            return Err(format!("{operand}: Is a directory"));
        }
        match read_text(&path) {
            Text::Lines(text) => {
                total = total.saturating_add(text.len());
                if total > MAX_INPUT_BYTES {
                    return Err(
                        "the files are too large to read at once; read parts with sed -n or head"
                            .to_owned(),
                    );
                }
                out.push(Input {
                    name: Some(operand.clone()),
                    text,
                });
            }
            Text::Binary => return Err(format!("{operand}: binary file")),
            Text::Unreadable(error) => return Err(format!("{operand}: {error}")),
        }
    }
    Ok(out)
}

fn joined(lines: &[String]) -> String {
    let mut text = lines.join("\n");
    if !lines.is_empty() {
        text.push('\n');
    }
    text
}

fn cat(args: &[String], place: &Place, stdin: Option<&[u8]>) -> Result<Out, String> {
    let parsed = getopt(
        args,
        &Spec {
            short_flags: "nbsuv",
            short_values: "",
            long_flags: &["number"],
            long_values: &[],
            long_optional: &[],
        },
    )?;
    let number = parsed.has(&["n", "b", "number"]);
    let mut out = Vec::new();
    let mut counter = 0;
    for input in inputs(&parsed.operands, place, stdin)? {
        for line in lines(&input.text) {
            counter += 1;
            out.push(if number {
                format!("{counter:>6}\t{line}")
            } else {
                line.to_owned()
            });
        }
    }
    Ok(Out::text(joined(&out)))
}

fn head_tail(
    args: &[String],
    place: &Place,
    stdin: Option<&[u8]>,
    head: bool,
) -> Result<Out, String> {
    let args = numeric_shorthand(args);
    let parsed = getopt(
        &args,
        &Spec {
            short_flags: "qv",
            short_values: "nc",
            long_flags: &["quiet", "silent"],
            long_values: &["lines", "bytes"],
            long_optional: &[],
        },
    )?;
    if !head
        && args
            .iter()
            .any(|arg| arg == "-f" || arg == "-F" || arg == "--follow")
    {
        return Err("following a file is not available".to_owned());
    }
    if parsed.has(&["c", "bytes"]) {
        return Err("-c is not available; use -n".to_owned());
    }
    let count = parsed
        .last(&["n", "lines"])
        .unwrap_or_else(|| "10".to_owned());
    let all = inputs(&parsed.operands, place, stdin)?;
    let headers = all.len() > 1 && !parsed.has(&["q", "quiet", "silent"]);
    let mut out: Vec<String> = Vec::new();
    for (position, input) in all.iter().enumerate() {
        if headers {
            if position > 0 {
                out.push(String::new());
            }
            out.push(format!("==> {} <==", input.name.as_deref().unwrap_or("-")));
        }
        let text = lines(&input.text);
        let chosen: &[&str] = if head {
            match count.strip_prefix('-') {
                Some(skip) => {
                    let skip: usize = skip
                        .parse()
                        .map_err(|_| format!("invalid number: {count}"))?;
                    &text[..text.len().saturating_sub(skip)]
                }
                None => {
                    let take: usize = count
                        .parse()
                        .map_err(|_| format!("invalid number: {count}"))?;
                    &text[..take.min(text.len())]
                }
            }
        } else {
            match count.strip_prefix('+') {
                Some(from) => {
                    let from: usize = from
                        .parse()
                        .map_err(|_| format!("invalid number: {count}"))?;
                    &text[from.saturating_sub(1).min(text.len())..]
                }
                None => {
                    let take: usize = count
                        .trim_start_matches('-')
                        .parse()
                        .map_err(|_| format!("invalid number: {count}"))?;
                    &text[text.len().saturating_sub(take)..]
                }
            }
        };
        out.extend(chosen.iter().map(|line| (*line).to_owned()));
    }
    Ok(Out::text(joined(&out)))
}

fn nl(args: &[String], place: &Place, stdin: Option<&[u8]>) -> Result<Out, String> {
    let parsed = getopt(
        args,
        &Spec {
            short_flags: "",
            short_values: "bwsnv",
            long_flags: &[],
            long_values: &["body-numbering", "number-width", "number-separator"],
            long_optional: &[],
        },
    )?;
    let all_lines = parsed
        .last(&["b", "body-numbering"])
        .is_some_and(|value| value == "a");
    let width = parsed
        .number(&["w", "number-width"])?
        .unwrap_or(6)
        .clamp(1, 20);
    let separator = parsed
        .last(&["s", "number-separator"])
        .unwrap_or_else(|| "\t".to_owned());
    let mut out = Vec::new();
    let mut counter = parsed.number(&["v"])?.unwrap_or(1);
    for input in inputs(&parsed.operands, place, stdin)? {
        for line in lines(&input.text) {
            if all_lines || !line.is_empty() {
                out.push(format!("{counter:>width$}{separator}{line}"));
                counter += 1;
            } else {
                out.push(line.to_owned());
            }
        }
    }
    Ok(Out::text(joined(&out)))
}

fn wc(args: &[String], place: &Place, stdin: Option<&[u8]>) -> Result<Out, String> {
    let parsed = getopt(
        args,
        &Spec {
            short_flags: "lwcmL",
            short_values: "",
            long_flags: &["lines", "words", "bytes", "chars"],
            long_values: &[],
            long_optional: &[],
        },
    )?;
    let mut wanted: Vec<char> = Vec::new();
    for (flag, letter) in [
        (&["l", "lines"][..], 'l'),
        (&["w", "words"][..], 'w'),
        (&["c", "bytes"][..], 'c'),
        (&["m", "chars"][..], 'm'),
    ] {
        if parsed.has(flag) {
            wanted.push(letter);
        }
    }
    if wanted.is_empty() {
        wanted = vec!['l', 'w', 'c'];
    }
    let mut out = Vec::new();
    let mut total = [0usize; 4];
    let all = inputs(&parsed.operands, place, stdin)?;
    for input in &all {
        let counts = [
            input.text.matches('\n').count(),
            input.text.split_whitespace().count(),
            input.text.len(),
            input.text.chars().count(),
        ];
        for (slot, value) in total.iter_mut().zip(counts) {
            *slot += value;
        }
        out.push(wc_line(&wanted, counts, input.name.as_deref()));
    }
    if all.len() > 1 {
        out.push(wc_line(&wanted, total, Some("total")));
    }
    Ok(Out::text(joined(&out)))
}

fn wc_line(wanted: &[char], counts: [usize; 4], name: Option<&str>) -> String {
    let mut line: String = wanted
        .iter()
        .map(|letter| {
            let value = match letter {
                'l' => counts[0],
                'w' => counts[1],
                'c' => counts[2],
                _ => counts[3],
            };
            format!("{value:>8}")
        })
        .collect();
    if let Some(name) = name {
        line.push(' ');
        line.push_str(name);
    }
    line
}

#[derive(Debug, Clone)]
enum Address {
    Line(usize),
    Last,
    Pattern(regex::Regex),
}

#[derive(Debug, Clone)]
enum Range {
    Any,
    One(Address),
    Two(Address, Address),
    Plus(Address, usize),
}

#[derive(Debug, Clone)]
struct SedCommand {
    range: Range,
    action: char,
    active: bool,
    until: Option<usize>,
}

fn sed(args: &[String], place: &Place, stdin: Option<&[u8]>) -> Result<Out, String> {
    if args
        .iter()
        .any(|arg| arg == "-i" || arg.starts_with("-i") || arg.starts_with("--in-place"))
    {
        return Err("-i would change files; this shell only reads".to_owned());
    }
    let parsed = getopt(
        args,
        &Spec {
            short_flags: "nEr",
            short_values: "e",
            long_flags: &["quiet", "silent", "regexp-extended"],
            long_values: &["expression"],
            long_optional: &[],
        },
    )?;
    let quiet = parsed.has(&["n", "quiet", "silent"]);
    let extended = parsed.has(&["E", "r", "regexp-extended"]);
    let mut operands = parsed.operands.clone();
    let mut scripts = parsed.values(&["e", "expression"]);
    if scripts.is_empty() {
        if operands.is_empty() {
            return Err("no script".to_owned());
        }
        scripts.push(operands.remove(0));
    }
    let mut commands = Vec::new();
    for script in &scripts {
        for part in script
            .split([';', '\n'])
            .map(str::trim)
            .filter(|part| !part.is_empty())
        {
            commands.push(sed_command(part, extended)?);
        }
    }
    let mut out = Vec::new();
    let mut bytes = 0usize;
    'inputs: for input in inputs(&operands, place, stdin)? {
        let text = lines(&input.text);
        let last = text.len();
        for (index, line) in text.iter().enumerate() {
            if bytes > MAX_OUT_BYTES || place.stopped() {
                out.push(CUT.to_owned());
                break 'inputs;
            }
            bytes = bytes.saturating_add(line.len().saturating_mul(commands.len() + 1));
            let number = index + 1;
            let mut deleted = false;
            let mut quit = false;
            for command in &mut commands {
                if !sed_selects(command, number, last, line) {
                    continue;
                }
                match command.action {
                    'p' => out.push((*line).to_owned()),
                    '=' => out.push(number.to_string()),
                    'd' => {
                        deleted = true;
                        break;
                    }
                    'q' => {
                        quit = true;
                        break;
                    }
                    _ => {}
                }
            }
            if !quiet && !deleted {
                out.push((*line).to_owned());
            }
            if quit {
                break 'inputs;
            }
        }
    }
    Ok(Out::text(joined(&out)))
}

fn sed_command(part: &str, extended: bool) -> Result<SedCommand, String> {
    let (first, rest) = sed_address(part, extended)?;
    let (range, rest) = match (first, rest.strip_prefix(',')) {
        (None, _) => (Range::Any, rest),
        (Some(first), Some(after)) => {
            if let Some(plus) = after.strip_prefix('+') {
                let digits: String = plus.chars().take_while(char::is_ascii_digit).collect();
                let count = digits
                    .parse()
                    .map_err(|_| format!("bad address in `{part}`"))?;
                (Range::Plus(first, count), &plus[digits.len()..])
            } else {
                let (second, rest) = sed_address(after, extended)?;
                let second = second.ok_or_else(|| format!("bad address in `{part}`"))?;
                (Range::Two(first, second), rest)
            }
        }
        (Some(first), None) => (Range::One(first), rest),
    };
    let action = rest.trim();
    let action = action
        .strip_prefix('{')
        .and_then(|inner| inner.strip_suffix('}'))
        .map_or(action, str::trim);
    match action {
        "p" | "d" | "q" | "=" => Ok(SedCommand {
            range,
            action: action.chars().next().unwrap_or('p'),
            active: false,
            until: None,
        }),
        _ => Err(format!(
            "`{part}`: only the p, d, q and = commands are available (for example sed -n '10,40p' file)"
        )),
    }
}

fn sed_address(text: &str, extended: bool) -> Result<(Option<Address>, &str), String> {
    if let Some(rest) = text.strip_prefix('$') {
        return Ok((Some(Address::Last), rest));
    }
    let digits: String = text.chars().take_while(char::is_ascii_digit).collect();
    if !digits.is_empty() {
        let number = digits.parse().map_err(|_| "bad line number".to_owned())?;
        return Ok((Some(Address::Line(number)), &text[digits.len()..]));
    }
    if let Some(rest) = text.strip_prefix('/') {
        let end = rest.find('/').ok_or("unterminated address regex")?;
        let pattern = &rest[..end];
        let spec = PatternSpec::new(
            pattern,
            if extended {
                Dialect::Extended
            } else {
                Dialect::Basic
            },
        );
        return Ok((Some(Address::Pattern(spec.compile()?)), &rest[end + 1..]));
    }
    Ok((None, text))
}

fn address_hits(address: &Address, number: usize, last: usize, line: &str) -> bool {
    match address {
        Address::Line(target) => number == *target,
        Address::Last => number == last,
        Address::Pattern(regex) => regex.is_match(line),
    }
}

fn sed_selects(command: &mut SedCommand, number: usize, last: usize, line: &str) -> bool {
    match &command.range {
        Range::Any => true,
        Range::One(address) => address_hits(address, number, last, line),
        Range::Plus(start, count) => {
            if command.active {
                if command.until.is_some_and(|until| number >= until) {
                    command.active = false;
                }
                return true;
            }
            if address_hits(start, number, last, line) {
                command.active = *count > 0;
                command.until = Some(number.saturating_add(*count));
                return true;
            }
            false
        }
        Range::Two(start, end) => {
            if command.active {
                let done = match end {
                    Address::Line(target) => number >= *target,
                    other => address_hits(other, number, last, line),
                };
                if done {
                    command.active = false;
                }
                return true;
            }
            if address_hits(start, number, last, line) {
                command.active = match end {
                    Address::Line(target) => *target > number,
                    _ => true,
                };
                return true;
            }
            false
        }
    }
}

fn sort(args: &[String], place: &Place, stdin: Option<&[u8]>) -> Result<Out, String> {
    let parsed = getopt(
        args,
        &Spec {
            short_flags: "rnufVh",
            short_values: "kt",
            long_flags: &["reverse", "numeric-sort", "unique", "ignore-case"],
            long_values: &["key", "field-separator"],
            long_optional: &[],
        },
    )?;
    if parsed.has(&["k", "key", "t", "field-separator"]) {
        return Err("-k and -t are not available".to_owned());
    }
    let mut all: Vec<String> = Vec::new();
    for input in inputs(&parsed.operands, place, stdin)? {
        all.extend(lines(&input.text).into_iter().map(str::to_owned));
    }
    let numeric = parsed.has(&["n", "numeric-sort", "h"]);
    let fold = parsed.has(&["f", "ignore-case"]);
    let key = |line: &String| -> f64 {
        line.trim_start()
            .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
            .next()
            .and_then(|number| number.parse().ok())
            .unwrap_or(0.0)
    };
    all.sort_by(|a, b| {
        if numeric {
            key(a)
                .partial_cmp(&key(b))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(a.cmp(b))
        } else if fold {
            a.to_lowercase().cmp(&b.to_lowercase())
        } else {
            a.cmp(b)
        }
    });
    if parsed.has(&["u", "unique"]) {
        all.dedup();
    }
    if parsed.has(&["r", "reverse"]) {
        all.reverse();
    }
    Ok(Out::text(joined(&all)))
}

fn uniq(args: &[String], place: &Place, stdin: Option<&[u8]>) -> Result<Out, String> {
    let parsed = getopt(
        args,
        &Spec {
            short_flags: "cdui",
            short_values: "",
            long_flags: &["count", "repeated", "unique", "ignore-case"],
            long_values: &[],
            long_optional: &[],
        },
    )?;
    let text = inputs(&parsed.operands, place, stdin)?
        .into_iter()
        .map(|input| input.text)
        .collect::<String>();
    let fold = parsed.has(&["i", "ignore-case"]);
    let mut groups: Vec<(String, usize)> = Vec::new();
    for line in lines(&text) {
        let same = groups.last().is_some_and(|(last, _)| {
            if fold {
                last.eq_ignore_ascii_case(line)
            } else {
                last == line
            }
        });
        if same {
            if let Some(group) = groups.last_mut() {
                group.1 += 1;
            }
        } else {
            groups.push((line.to_owned(), 1));
        }
    }
    let out: Vec<String> = groups
        .into_iter()
        .filter(|(_, count)| {
            (!parsed.has(&["d", "repeated"]) || *count > 1)
                && (!parsed.has(&["u", "unique"]) || *count == 1)
        })
        .map(|(line, count)| {
            if parsed.has(&["c", "count"]) {
                format!("{count:>7} {line}")
            } else {
                line
            }
        })
        .collect();
    Ok(Out::text(joined(&out)))
}

fn echo(args: &[String]) -> Out {
    let mut words: &[String] = args;
    let mut newline = true;
    while let Some(first) = words.first() {
        match first.as_str() {
            "-n" => newline = false,
            "-e" | "-E" => {}
            _ => break,
        }
        words = &words[1..];
    }
    let mut text = words.join(" ");
    if newline {
        text.push('\n');
    }
    Out::text(text)
}

fn which(args: &[String]) -> Out {
    let mut out = String::new();
    let mut status = 0;
    for name in args.iter().filter(|arg| !arg.starts_with('-')) {
        if BUILTINS.contains(&name.as_str()) || name == "git" {
            out.push_str(&format!("{name}: available in this read-only shell\n"));
        } else {
            status = 1;
        }
    }
    Out {
        stdout: out.into_bytes(),
        stderr: String::new(),
        status,
    }
}

fn ls(args: &[String], place: &Place) -> Result<Out, String> {
    let parsed = getopt(
        args,
        &Spec {
            short_flags: "aAl1RhtrFdGSp",
            short_values: "",
            long_flags: &["all", "almost-all", "recursive", "human-readable"],
            long_optional: &["color"],
            long_values: &[],
        },
    )?;
    let hidden = parsed.has(&["a", "A", "all", "almost-all"]);
    let long = parsed.has(&["l"]);
    let mark = parsed.has(&["F", "p"]);
    let by_time = parsed.has(&["t"]);
    let reverse = parsed.has(&["r"]);
    let recursive = parsed.has(&["R", "recursive"]);
    let operands = if parsed.operands.is_empty() {
        vec![".".to_owned()]
    } else {
        parsed.operands.clone()
    };
    let mut out: Vec<String> = Vec::new();
    let mut status = 0;
    let headers = operands.len() > 1 || recursive;
    let mut queue: Vec<(String, PathBuf)> = Vec::new();
    for operand in &operands {
        match place.resolve(operand) {
            Ok(path) if path.is_dir() && !parsed.has(&["d"]) => {
                queue.push((operand.clone(), path));
            }
            Ok(path) => out.push(entry_line(&path, operand, long, mark)),
            Err(message) => {
                status = 2;
                out.push(format!("ls: {message}"));
            }
        }
    }
    let mut first = true;
    while !queue.is_empty() {
        let (shown, dir) = queue.remove(0);
        let mut entries: Vec<(String, PathBuf, SystemTime)> = std::fs::read_dir(&dir)
            .map_err(|error| format!("{shown}: {error}"))?
            .flatten()
            .map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = entry.path();
                let time = std::fs::symlink_metadata(&path)
                    .and_then(|meta| meta.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                (name, path, time)
            })
            .filter(|(name, _, _)| hidden || !name.starts_with('.'))
            .collect();
        if by_time {
            entries.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(&b.0)));
        } else {
            entries.sort_by(|a, b| a.0.cmp(&b.0));
        }
        if reverse {
            entries.reverse();
        }
        if headers {
            if !first {
                out.push(String::new());
            }
            out.push(format!("{shown}:"));
        }
        first = false;
        let mut subdirs = Vec::new();
        for (name, path, _) in &entries {
            out.push(entry_line(path, name, long, mark));
            let real_dir = std::fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir());
            if recursive && real_dir && name != ".git" {
                subdirs.push((
                    format!("{}/{name}", shown.trim_end_matches('/')),
                    path.clone(),
                ));
            }
        }
        if recursive {
            for (index, sub) in subdirs.into_iter().enumerate() {
                queue.insert(index, sub);
            }
        }
        if out.len() > MAX_FIND_ENTRIES || place.stopped() {
            out.push("(listing cut)".to_owned());
            break;
        }
    }
    Ok(Out {
        stdout: joined(&out).into_bytes(),
        stderr: String::new(),
        status,
    })
}

fn entry_line(path: &Path, name: &str, long: bool, mark: bool) -> String {
    let meta = std::fs::symlink_metadata(path).ok();
    let dir = meta.as_ref().is_some_and(|meta| meta.is_dir());
    let shown = if mark && dir {
        format!("{name}/")
    } else {
        name.to_owned()
    };
    if !long {
        return shown;
    }
    let size = meta.as_ref().map(|meta| meta.len()).unwrap_or(0);
    let kind = if dir {
        'd'
    } else if meta
        .as_ref()
        .is_some_and(|meta| meta.file_type().is_symlink())
    {
        'l'
    } else {
        '-'
    };
    format!("{kind} {size:>10}  {shown}")
}

fn tree(args: &[String], place: &Place) -> Result<Out, String> {
    let parsed = getopt(
        args,
        &Spec {
            short_flags: "adfF",
            short_values: "LI",
            long_flags: &["dirsfirst"],
            long_values: &[],
            long_optional: &[],
        },
    )?;
    let depth = parsed.number(&["L"])?.unwrap_or(usize::MAX);
    let dirs_only = parsed.has(&["d"]);
    let root_name = parsed
        .operands
        .first()
        .cloned()
        .unwrap_or_else(|| ".".to_owned());
    let root = place.resolve(&root_name)?;
    let filter = Filter {
        hidden: parsed.has(&["a"]),
        ..Filter::default()
    };
    let mut out = vec![root_name.clone()];
    let walker = ignore::WalkBuilder::new(&root)
        .hidden(!filter.hidden)
        .max_depth(Some(depth))
        .filter_entry(|entry| entry.file_name() != ".git")
        .sort_by_file_path(|a, b| a.cmp(b))
        .build();
    for entry in walker.flatten().skip(1) {
        let is_dir = entry.file_type().is_some_and(|kind| kind.is_dir());
        if dirs_only && !is_dir {
            continue;
        }
        let indent = "    ".repeat(entry.depth().saturating_sub(1));
        let name = entry.file_name().to_string_lossy();
        out.push(format!("{indent}{name}{}", if is_dir { "/" } else { "" }));
        if out.len() > MAX_FIND_ENTRIES || place.stopped() {
            out.push("(listing cut)".to_owned());
            break;
        }
    }
    Ok(Out::text(joined(&out)))
}

#[derive(Debug, Clone)]
enum Expr {
    Name(globset::GlobMatcher),
    Path(globset::GlobMatcher),
    Type(char),
    Empty,
    True,
    False,
    Prune,
    Not(Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
}

struct FindParse<'a> {
    tokens: &'a [String],
    position: usize,
    max_depth: Option<usize>,
    min_depth: usize,
    terms: usize,
}

const MAX_FIND_TERMS: usize = 256;

const FIND_FORBIDDEN: [&str; 11] = [
    "-exec", "-execdir", "-ok", "-okdir", "-delete", "-fprint", "-fprint0", "-fprintf", "-fls",
    "-printf", "-print0",
];

impl FindParse<'_> {
    fn peek(&self) -> Option<&str> {
        self.tokens.get(self.position).map(String::as_str)
    }

    fn next(&mut self) -> Option<String> {
        let token = self.tokens.get(self.position).cloned();
        self.position += 1;
        token
    }

    fn or(&mut self) -> Result<Expr, String> {
        let mut left = self.and()?;
        while matches!(self.peek(), Some("-o" | "-or")) {
            self.position += 1;
            let right = self.and()?;
            left = Expr::Or(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Expr, String> {
        let mut left = self.unary()?;
        loop {
            match self.peek() {
                Some("-a" | "-and") => {
                    self.position += 1;
                }
                Some(")" | "-o" | "-or") | None => break,
                Some(_) => {}
            }
            let right = self.unary()?;
            left = Expr::And(Box::new(left), Box::new(right));
        }
        Ok(left)
    }

    fn unary(&mut self) -> Result<Expr, String> {
        self.terms += 1;
        if self.terms > MAX_FIND_TERMS {
            return Err(format!(
                "the expression is longer than {MAX_FIND_TERMS} terms"
            ));
        }
        match self.peek() {
            Some("!" | "-not") => {
                self.position += 1;
                Ok(Expr::Not(Box::new(self.unary()?)))
            }
            Some("(") => {
                self.position += 1;
                let inner = self.or()?;
                if self.next().as_deref() != Some(")") {
                    return Err("missing `)`".to_owned());
                }
                Ok(inner)
            }
            _ => self.primary(),
        }
    }

    fn value(&mut self, option: &str) -> Result<String, String> {
        self.next().ok_or_else(|| format!("{option} needs a value"))
    }

    fn primary(&mut self) -> Result<Expr, String> {
        let token = self.next().ok_or("expression expected")?;
        if FIND_FORBIDDEN.contains(&token.as_str()) {
            return Err(format!("{token} is not available: this shell only lists"));
        }
        match token.as_str() {
            "-name" | "-iname" | "-path" | "-ipath" | "-wholename" | "-iwholename" => {
                let pattern = self.value(&token)?;
                let matcher = GlobBuilder::new(&pattern)
                    .case_insensitive(token.starts_with("-i"))
                    .literal_separator(false)
                    .build()
                    .map_err(|error| format!("{token} `{pattern}`: {error}"))?
                    .compile_matcher();
                Ok(if token.contains("name") && !token.contains("whole") {
                    Expr::Name(matcher)
                } else {
                    Expr::Path(matcher)
                })
            }
            "-type" => {
                let kind = self.value("-type")?;
                match kind.as_str() {
                    "f" | "d" | "l" => Ok(Expr::Type(kind.chars().next().unwrap_or('f'))),
                    other => Err(format!("-type {other} is not available (f, d or l)")),
                }
            }
            "-maxdepth" => {
                let value = self.value("-maxdepth")?;
                self.max_depth = Some(value.parse().map_err(|_| "bad -maxdepth")?);
                Ok(Expr::True)
            }
            "-mindepth" => {
                let value = self.value("-mindepth")?;
                self.min_depth = value.parse().map_err(|_| "bad -mindepth")?;
                Ok(Expr::True)
            }
            "-empty" => Ok(Expr::Empty),
            "-print" | "-true" => Ok(Expr::True),
            "-false" => Ok(Expr::False),
            "-prune" => Ok(Expr::Prune),
            other => Err(format!("{other} is not available here")),
        }
    }
}

struct Visit<'a> {
    name: &'a str,
    shown: &'a str,
    kind: char,
    empty: bool,
}

fn eval(expr: &Expr, visit: &Visit, prune: &mut bool) -> bool {
    match expr {
        Expr::Name(matcher) => matcher.is_match(visit.name),
        Expr::Path(matcher) => matcher.is_match(visit.shown),
        Expr::Type(kind) => *kind == visit.kind,
        Expr::Empty => visit.empty,
        Expr::True => true,
        Expr::False => false,
        Expr::Prune => {
            *prune = true;
            true
        }
        Expr::Not(inner) => !eval(inner, visit, prune),
        Expr::And(left, right) => eval(left, visit, prune) && eval(right, visit, prune),
        Expr::Or(left, right) => eval(left, visit, prune) || eval(right, visit, prune),
    }
}

fn find(args: &[String], place: &Place) -> Result<Out, String> {
    let split = args
        .iter()
        .position(|arg| arg.starts_with('-') || arg == "(" || arg == "!")
        .unwrap_or(args.len());
    let roots: Vec<String> = if split == 0 {
        vec![".".to_owned()]
    } else {
        args[..split].to_vec()
    };
    let mut parse = FindParse {
        tokens: &args[split..],
        position: 0,
        max_depth: None,
        min_depth: 0,
        terms: 0,
    };
    let expr = if args[split..].is_empty() {
        Expr::True
    } else {
        parse.or()?
    };
    if parse.position < parse.tokens.len() {
        return Err(format!("unexpected `{}`", parse.tokens[parse.position]));
    }
    let mut out = Vec::new();
    for root_name in &roots {
        let root = place.resolve(root_name)?;
        let mut walker = walkdir::WalkDir::new(&root)
            .follow_links(false)
            .sort_by_file_name()
            .min_depth(parse.min_depth);
        if let Some(depth) = parse.max_depth {
            walker = walker.max_depth(depth);
        }
        let mut entries = walker.into_iter();
        while let Some(entry) = entries.next() {
            let Ok(entry) = entry else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".git" && entry.depth() > 0 {
                if entry.file_type().is_dir() {
                    entries.skip_current_dir();
                }
                continue;
            }
            let relative = entry.path().strip_prefix(&root).unwrap_or(entry.path());
            let shown = if relative.as_os_str().is_empty() {
                root_name.clone()
            } else {
                format!(
                    "{}/{}",
                    root_name.trim_end_matches('/'),
                    search::slashes(relative)
                )
            };
            let kind = if entry.file_type().is_dir() {
                'd'
            } else if entry.file_type().is_symlink() {
                'l'
            } else {
                'f'
            };
            let empty = if kind == 'd' {
                std::fs::read_dir(entry.path()).is_ok_and(|mut dir| dir.next().is_none())
            } else {
                entry.metadata().is_ok_and(|meta| meta.len() == 0)
            };
            let display_name = if entry.depth() == 0 {
                root_name.rsplit('/').next().unwrap_or(root_name).to_owned()
            } else {
                name.clone()
            };
            let mut prune = false;
            let visit = Visit {
                name: &display_name,
                shown: &shown,
                kind,
                empty,
            };
            if eval(&expr, &visit, &mut prune) && !prune {
                out.push(shown);
            }
            if prune && kind == 'd' {
                entries.skip_current_dir();
            }
            if out.len() >= MAX_FIND_ENTRIES || place.stopped() {
                out.push("(listing cut)".to_owned());
                return Ok(Out::text(joined(&out)));
            }
        }
    }
    Ok(Out::text(joined(&out)))
}

enum Source {
    File(PathBuf),
    Given(Text),
}

type Targets = Vec<(Option<String>, Source)>;

struct Search {
    spec: PatternSpec,
    invert: bool,
    count: bool,
    files_with: bool,
    files_without: bool,
    quiet: bool,
    max_count: Option<usize>,
    shape: Shape,
    force_name: Option<bool>,
}

fn search_inputs(
    search: &Search,
    targets: Targets,
    multiple: bool,
    place: &Place,
) -> Result<Out, String> {
    let regex = search.spec.compile()?;
    let mut out: Vec<String> = Vec::new();
    let mut bytes = 0usize;
    let mut any = false;
    for (shown, source) in targets {
        if bytes > MAX_OUT_BYTES || place.stopped() {
            out.push(CUT.to_owned());
            break;
        }
        let text = match source {
            Source::File(path) => read_text(&path),
            Source::Given(text) => text,
        };
        let Text::Lines(text) = text else {
            continue;
        };
        let file_lines = lines(&text);
        let mut found = hits(
            &text,
            &file_lines,
            &regex,
            search.invert,
            search.spec.multiline,
        );
        if let Some(max) = search.max_count {
            found.truncate(max);
        }
        let name = shown
            .clone()
            .unwrap_or_else(|| "(standard input)".to_owned());
        if search.files_without {
            if found.is_empty() {
                out.push(name);
            } else {
                any = true;
            }
            continue;
        }
        if found.is_empty() {
            continue;
        }
        any = true;
        if search.quiet {
            break;
        }
        let with_name = search.force_name.unwrap_or(multiple) && shown.is_some();
        if search.files_with {
            out.push(name);
        } else if search.count {
            if with_name {
                out.push(format!("{name}:{}", found.len()));
            } else {
                out.push(found.len().to_string());
            }
        } else {
            let shape = Shape {
                name: with_name,
                ..search.shape
            };
            let before = out.len();
            search::render(&name, &file_lines, &found, shape, &mut out);
            bytes = bytes.saturating_add(out[before..].iter().map(String::len).sum::<usize>());
            continue;
        }
        bytes = bytes.saturating_add(out.last().map_or(0, String::len));
    }
    if search.quiet {
        out.clear();
    }
    Ok(Out {
        stdout: joined(&out).into_bytes(),
        stderr: String::new(),
        status: if any || (search.files_without && !out.is_empty()) {
            0
        } else {
            1
        },
    })
}

fn collect(
    operands: &[String],
    place: &Place,
    filter: &Filter,
    recursive: bool,
    tool: &str,
) -> Result<(Targets, bool), String> {
    let mut targets = Vec::new();
    let mut walked = false;
    for operand in operands {
        let path = place.resolve(operand)?;
        if path.is_dir() {
            if !recursive {
                return Err(format!("{operand}: Is a directory (use -r)"));
            }
            walked = true;
            let prefix = if operand == "." && tool == "rg-default" {
                None
            } else {
                Some(operand.as_str())
            };
            for Found { path, shown, .. } in search::walk(&path, prefix, filter, &place.stop) {
                targets.push((Some(shown), Source::File(path)));
            }
        } else {
            targets.push((Some(operand.clone()), Source::File(path)));
        }
    }
    Ok((targets, walked))
}

fn grep(
    args: &[String],
    place: &Place,
    stdin: Option<&[u8]>,
    dialect: Dialect,
) -> Result<Out, String> {
    let parsed = getopt(
        args,
        &Spec {
            short_flags: "rRnilLcvwxEFPohHsqIZUaz",
            short_values: "eABCmf",
            long_flags: &[
                "recursive",
                "line-number",
                "ignore-case",
                "files-with-matches",
                "files-without-match",
                "count",
                "invert-match",
                "word-regexp",
                "line-regexp",
                "extended-regexp",
                "fixed-strings",
                "perl-regexp",
                "only-matching",
                "no-filename",
                "with-filename",
                "quiet",
                "silent",
                "no-messages",
                "text",
            ],
            long_values: &[
                "regexp",
                "after-context",
                "before-context",
                "context",
                "max-count",
                "include",
                "exclude",
                "exclude-dir",
                "binary-files",
            ],
            long_optional: &["color", "colour"],
        },
    )?;
    if parsed.has(&["f"]) {
        return Err("-f is not available; pass the patterns with -e".to_owned());
    }
    let mut operands = parsed.operands.clone();
    let mut patterns = parsed.values(&["e", "regexp"]);
    if patterns.is_empty() {
        if operands.is_empty() {
            return Err("no pattern given".to_owned());
        }
        patterns.push(operands.remove(0));
    }
    let dialect = if parsed.has(&["E", "extended-regexp"]) {
        Dialect::Extended
    } else if parsed.has(&["F", "fixed-strings"]) {
        Dialect::Fixed
    } else if parsed.has(&["P", "perl-regexp"]) {
        Dialect::Rust
    } else {
        dialect
    };
    let context = parsed.number(&["C", "context"])?.unwrap_or(0);
    let search = Search {
        spec: PatternSpec {
            patterns,
            dialect,
            ignore_case: parsed.has(&["i", "ignore-case"]),
            smart_case: false,
            word: parsed.has(&["w", "word-regexp"]),
            line: parsed.has(&["x", "line-regexp"]),
            multiline: false,
        },
        invert: parsed.has(&["v", "invert-match"]),
        count: parsed.has(&["c", "count"]),
        files_with: parsed.has(&["l", "files-with-matches"]),
        files_without: parsed.has(&["L", "files-without-match"]),
        quiet: parsed.has(&["q", "quiet", "silent"]),
        max_count: parsed.number(&["m", "max-count"])?,
        shape: Shape {
            name: false,
            numbers: parsed.has(&["n", "line-number"]),
            before: parsed.number(&["B", "before-context"])?.unwrap_or(context),
            after: parsed.number(&["A", "after-context"])?.unwrap_or(context),
            only_matching: parsed.has(&["o", "only-matching"]),
        },
        force_name: if parsed.has(&["h", "no-filename"]) {
            Some(false)
        } else if parsed.has(&["H", "with-filename"]) {
            Some(true)
        } else {
            None
        },
    };
    let recursive = parsed.has(&["r", "R", "recursive"]);
    let mut filter = Filter {
        hidden: true,
        ..Filter::default()
    };
    for include in parsed.values(&["include"]) {
        filter.glob(&include)?;
    }
    for exclude in parsed.values(&["exclude"]) {
        filter.glob(&format!("!{exclude}"))?;
    }
    for exclude in parsed.values(&["exclude-dir"]) {
        let dir = exclude.trim_end_matches('/');
        filter.glob(&format!("!{dir}/**"))?;
        filter.glob(&format!("!**/{dir}/**"))?;
    }
    if operands.is_empty() {
        if recursive {
            operands.push(".".to_owned());
        } else {
            let text = search::text_of(stdin.unwrap_or_default().to_vec());
            return search_inputs(&search, vec![(None, Source::Given(text))], false, place);
        }
    }
    let (targets, walked) = collect(&operands, place, &filter, recursive, "grep")?;
    let multiple = walked || targets.len() > 1;
    search_inputs(&search, targets, multiple, place)
}

fn rg(args: &[String], place: &Place, stdin: Option<&[u8]>) -> Result<Out, String> {
    if args.iter().any(|arg| arg.starts_with("--pre")) {
        return Err("--pre runs a program and is not available".to_owned());
    }
    let parsed = getopt(
        args,
        &Spec {
            short_flags: "nNiSswxFvlcoUuLIHh.",
            short_values: "eABCmgtTMEj",
            long_flags: &[
                "files",
                "hidden",
                "no-ignore",
                "line-number",
                "no-line-number",
                "ignore-case",
                "smart-case",
                "case-sensitive",
                "word-regexp",
                "line-regexp",
                "fixed-strings",
                "invert-match",
                "files-with-matches",
                "files-without-match",
                "count",
                "only-matching",
                "multiline",
                "multiline-dotall",
                "heading",
                "no-heading",
                "with-filename",
                "no-filename",
                "follow",
                "no-messages",
                "vimgrep",
                "trim",
                "no-config",
                "pcre2",
            ],
            long_values: &[
                "regexp",
                "after-context",
                "before-context",
                "context",
                "max-count",
                "glob",
                "iglob",
                "type",
                "type-not",
                "max-columns",
                "max-filesize",
                "sort",
                "sortr",
                "threads",
                "encoding",
                "max-depth",
            ],
            long_optional: &["color", "colour"],
        },
    )?;
    let mut filter = Filter {
        hidden: parsed.has(&["hidden", "."]),
        no_ignore: parsed.has(&["no-ignore"]),
        ..Filter::default()
    };
    let unrestricted = parsed.count(&["u"]);
    if unrestricted >= 1 {
        filter.no_ignore = true;
    }
    if unrestricted >= 2 {
        filter.hidden = true;
    }
    for glob in parsed.values(&["g", "glob", "iglob"]) {
        filter.glob(&glob)?;
    }
    for kind in parsed.values(&["t", "type"]) {
        filter.file_type(&kind, false)?;
    }
    for kind in parsed.values(&["T", "type-not"]) {
        filter.file_type(&kind, true)?;
    }
    let mut operands = parsed.operands.clone();
    if parsed.has(&["files"]) {
        let roots = if operands.is_empty() {
            vec![".".to_owned()]
        } else {
            operands
        };
        let mut out = Vec::new();
        for root in &roots {
            let path = place.resolve(root)?;
            let prefix = (root != ".").then_some(root.as_str());
            if path.is_dir() {
                out.extend(
                    search::walk(&path, prefix, &filter, &place.stop)
                        .into_iter()
                        .map(|found| found.shown),
                );
            } else {
                out.push(root.clone());
            }
        }
        let status = if out.is_empty() { 1 } else { 0 };
        return Ok(Out {
            stdout: joined(&out).into_bytes(),
            stderr: String::new(),
            status,
        });
    }
    let mut patterns = parsed.values(&["e", "regexp"]);
    if patterns.is_empty() {
        if operands.is_empty() {
            return Err("no pattern given".to_owned());
        }
        patterns.push(operands.remove(0));
    }
    let context = parsed.number(&["C", "context"])?.unwrap_or(0);
    let vimgrep = parsed.has(&["vimgrep"]);
    let search = Search {
        spec: PatternSpec {
            patterns,
            dialect: if parsed.has(&["F", "fixed-strings"]) {
                Dialect::Fixed
            } else {
                Dialect::Rust
            },
            ignore_case: parsed.has(&["i", "ignore-case"]),
            smart_case: parsed.has(&["S", "smart-case"]),
            word: parsed.has(&["w", "word-regexp"]),
            line: parsed.has(&["x", "line-regexp"]),
            multiline: parsed.has(&["U", "multiline"]),
        },
        invert: parsed.has(&["v", "invert-match"]),
        count: parsed.has(&["c", "count"]),
        files_with: parsed.has(&["l", "files-with-matches"]),
        files_without: parsed.has(&["files-without-match"]),
        quiet: false,
        max_count: parsed.number(&["m", "max-count"])?,
        shape: Shape {
            name: false,
            numbers: (parsed.has(&["n", "line-number"]) || vimgrep)
                && !parsed.has(&["N", "no-line-number"]),
            before: parsed.number(&["B", "before-context"])?.unwrap_or(context),
            after: parsed.number(&["A", "after-context"])?.unwrap_or(context),
            only_matching: parsed.has(&["o", "only-matching"]),
        },
        force_name: if parsed.has(&["I", "h", "no-filename"]) {
            Some(false)
        } else if parsed.has(&["H", "with-filename"]) {
            Some(true)
        } else {
            None
        },
    };
    if operands.is_empty() {
        if let Some(bytes) = stdin {
            let text = search::text_of(bytes.to_vec());
            return search_inputs(&search, vec![(None, Source::Given(text))], false, place);
        }
        operands.push(".".to_owned());
        let (targets, _) = collect(&operands, place, &filter, true, "rg-default")?;
        return search_inputs(&search, targets, true, place);
    }
    let (targets, walked) = collect(&operands, place, &filter, true, "rg")?;
    let multiple = walked || targets.len() > 1;
    search_inputs(&search, targets, multiple, place)
}
