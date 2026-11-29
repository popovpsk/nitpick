pub mod commands;
pub mod git;
pub mod search;
pub mod shell;

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::{Value, json};

use self::search::{Dialect, Filter, PatternSpec, Shape, Text};
use crate::process::Environment;

pub const MAX_OUTPUT_CHARS: usize = 40_000;
pub const READ_LINES: usize = 2000;
pub const GREP_LIMIT: usize = 250;
const GREP_ENTRIES: usize = 20_000;
pub const GLOB_LIMIT: usize = 100;
pub const BASH_TIMEOUT: Duration = Duration::from_secs(120);
pub const BASH_MAX_TIMEOUT: Duration = Duration::from_secs(600);
const TITLE_CHARS: usize = 120;

pub fn schemas() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": "Bash",
                "description": "Executes a command in a read-only shell at the repository root and returns its output.\n\n- Available: git with its reading commands (log, show, diff, blame, grep, status, ls-files, ls-tree, rev-parse, merge-base, …), rg, grep, find, ls, tree, cat, head, tail, sed -n, nl, wc, sort, uniq, echo, pwd. Join them with |, &&, || and ;. `2>/dev/null` and `2>&1` work; writing files, variables, command substitution and other programs do not.\n- Nothing can modify the repository, and every path stays inside it.\n- Prefer Grep, Glob and Read for searching and reading; use Bash for git and for quick pipelines such as `git log --oneline -20` or `rg -n pattern src | head -50`.\n- `cd dir && …` works within one command; every call starts at the repository root.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "command": {"type": "string", "description": "The command to execute"},
                        "timeout": {"type": "number", "description": "Optional timeout in milliseconds (max 600000)"},
                        "description": {"type": "string", "description": "Clear, concise description of what this command does in active voice"}
                    },
                    "required": ["command"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "Read",
                "description": "Reads a file of the repository.\n\n- `file_path` may be absolute or relative to the repository root.\n- Reads up to 2000 lines by default; a file too large for one read must be read in parts with `offset` and `limit`.\n- When you already know which part of the file you need, only read that part. This can be important for larger files.\n- Results are returned using cat -n format, with line numbers starting at 1.\n- Reading a directory is an error: use Glob or `ls`.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "file_path": {"type": "string", "description": "The path to the file to read"},
                        "offset": {"type": "integer", "description": "The line number to start reading from. Only provide if the file is too large to read at once"},
                        "limit": {"type": "integer", "description": "The number of lines to read. Only provide if the file is too large to read at once."}
                    },
                    "required": ["file_path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "Grep",
                "description": "Content search with ripgrep semantics. Prefer this over reading whole files.\n\n- Full regex syntax (e.g. \"log.*Error\", \"function\\\\s+\\\\w+\"). Ripgrep, not grep: escape literal braces (`interface\\\\{\\\\}`).\n- Filter with `glob` (e.g. \"**/*.tsx\") or `type` (e.g. \"js\", \"py\", \"rust\").\n- `output_mode`: \"content\" (matching lines), \"files_with_matches\" (paths only, default), or \"count\".\n- `multiline: true` for patterns that span lines.\n- Files ignored by .gitignore and hidden files are skipped.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pattern": {"type": "string", "description": "The regular expression pattern to search for in file contents"},
                        "path": {"type": "string", "description": "File or directory to search in (rg PATH). Defaults to the repository root."},
                        "glob": {"type": "string", "description": "Glob pattern to filter files (e.g. \"*.js\", \"*.{ts,tsx}\") - maps to rg --glob"},
                        "output_mode": {"type": "string", "enum": ["content", "files_with_matches", "count"], "description": "Output mode: \"content\" shows matching lines (supports -A/-B/-C context, -n line numbers, head_limit), \"files_with_matches\" shows file paths (supports head_limit), \"count\" shows match counts (supports head_limit). Defaults to \"files_with_matches\"."},
                        "-B": {"type": "number", "description": "Number of lines to show before each match (rg -B). Requires output_mode: \"content\", ignored otherwise."},
                        "-A": {"type": "number", "description": "Number of lines to show after each match (rg -A). Requires output_mode: \"content\", ignored otherwise."},
                        "-C": {"type": "number", "description": "Alias for context."},
                        "context": {"type": "number", "description": "Number of lines to show before and after each match (rg -C). Requires output_mode: \"content\", ignored otherwise."},
                        "-n": {"type": "boolean", "description": "Show line numbers in output (rg -n). Requires output_mode: \"content\", ignored otherwise. Defaults to true."},
                        "-i": {"type": "boolean", "description": "Case insensitive search (rg -i)"},
                        "-o": {"type": "boolean", "description": "Print only the matched parts of each matching line (rg -o). Requires output_mode: \"content\"."},
                        "type": {"type": "string", "description": "File type to search (rg --type). Common types: js, py, rust, go, java, etc."},
                        "head_limit": {"type": "number", "description": "Limit output to first N lines/entries, equivalent to \"| head -N\". Works across all output modes. Defaults to 250; 0 means unlimited."},
                        "offset": {"type": "number", "description": "Skip first N lines/entries before applying head_limit. Defaults to 0."},
                        "multiline": {"type": "boolean", "description": "Enable multiline mode where . matches newlines and patterns can span lines (rg -U --multiline-dotall). Default: false."}
                    },
                    "required": ["pattern"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "Glob",
                "description": "Fast file pattern matching. Supports glob patterns like \"**/*.js\" or \"src/**/*.ts\". Returns matching file paths sorted by modification time.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "pattern": {"type": "string", "description": "The glob pattern to match files against"},
                        "path": {"type": "string", "description": "The directory to search in. If not specified, the repository root is used."}
                    },
                    "required": ["pattern"]
                }
            }
        }
    ])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Out {
    pub stdout: Vec<u8>,
    pub stderr: String,
    pub status: i32,
}

impl Out {
    pub fn text(text: String) -> Self {
        Self {
            stdout: text.into_bytes(),
            stderr: String::new(),
            status: 0,
        }
    }

    pub fn error(message: String) -> Self {
        let mut stderr = message;
        if !stderr.ends_with('\n') {
            stderr.push('\n');
        }
        Self {
            stdout: Vec::new(),
            stderr,
            status: 2,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Place {
    pub root: PathBuf,
    pub cwd: PathBuf,
    pub stop: Arc<AtomicBool>,
}

pub struct StopOnDrop(pub Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

pub fn guarded<T>(work: impl FnOnce() -> T, failed: impl FnOnce() -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| failed())
}

impl Place {
    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn resolve(&self, arg: &str) -> Result<PathBuf, String> {
        let given = Path::new(arg.trim());
        let joined = if given.is_absolute() {
            given.to_path_buf()
        } else {
            self.cwd.join(given)
        };
        let resolved = std::fs::canonicalize(&joined)
            .map_err(|_| format!("{arg}: No such file or directory"))?;
        let Ok(relative) = resolved.strip_prefix(&self.root) else {
            return Err(format!(
                "{arg}: outside the repository; only its files can be read"
            ));
        };
        if relative
            .components()
            .any(|component| component == Component::Normal(".git".as_ref()))
        {
            return Err(format!("{arg}: a .git folder is not readable; use git"));
        }
        if self.stopped() {
            return Err("stopped".to_owned());
        }
        Ok(resolved)
    }

    pub fn shown(&self, path: &Path) -> String {
        path.strip_prefix(&self.root)
            .map(search::slashes)
            .unwrap_or_else(|_| search::slashes(path))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub output: String,
    pub failed: bool,
}

impl Ran {
    fn ok(output: String) -> Self {
        Self {
            output: cap(output),
            failed: false,
        }
    }

    fn failed(output: impl Into<String>) -> Self {
        Self {
            output: cap(output.into()),
            failed: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Bash,
    Read,
    Grep,
    Glob,
    List,
}

pub fn tool_of(name: &str) -> Option<Tool> {
    let lower = name.trim().to_ascii_lowercase();
    let lower = lower.rsplit(['.', ':']).next().unwrap_or(&lower).to_owned();
    Some(match lower.as_str() {
        "bash" | "shell" | "exec_command" | "run_shell_command" | "terminal" | "exec"
        | "execute_command" | "run_command" | "git" => Tool::Bash,
        "read" | "read_file" | "view" | "open_file" | "cat" => Tool::Read,
        "grep" | "search" | "search_files" | "grep_files" | "rg" | "find_in_files" => Tool::Grep,
        "glob" | "find_files" | "file_search" => Tool::Glob,
        "list_dir" | "ls" | "list_files" | "list" | "list_directory" => Tool::List,
        _ => return None,
    })
}

pub struct Tools {
    place: Place,
    run_in: PathBuf,
    env: Environment,
    timeout: Duration,
}

impl Tools {
    pub fn new(cwd: &Path, env: Environment, timeout: Duration) -> Self {
        let root = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
        Self {
            place: Place {
                root: root.clone(),
                cwd: root,
                stop: Arc::default(),
            },
            run_in: cwd.to_path_buf(),
            env,
            timeout,
        }
    }

    pub async fn run(&self, name: &str, arguments: &str) -> Ran {
        let arguments = match parse_arguments(arguments) {
            Ok(arguments) => arguments,
            Err(message) => return Ran::failed(message),
        };
        let Some(tool) = tool_of(name) else {
            return Ran::failed(format!(
                "There is no tool `{name}`. The tools are Bash, Read, Grep and Glob."
            ));
        };
        let stop = Arc::new(AtomicBool::new(false));
        let _stop = StopOnDrop(Arc::clone(&stop));
        let place = Place {
            stop,
            ..self.place.clone()
        };
        let internal = || Ran::failed("The tool failed inside nitpick.");
        match tool {
            Tool::Bash => self.bash(name, &arguments, &place).await,
            Tool::List => {
                let path = path_argument(&arguments).unwrap_or_else(|| ".".to_owned());
                let command = json!({"command": format!("ls -p {}", quote(&path))});
                self.bash("Bash", &command, &place).await
            }
            Tool::Read => {
                net_runtime::unblock(move || guarded(|| read(&place, &arguments), internal)).await
            }
            Tool::Grep => {
                net_runtime::unblock(move || guarded(|| grep(&place, &arguments), internal)).await
            }
            Tool::Glob => {
                net_runtime::unblock(move || guarded(|| glob(&place, &arguments), internal)).await
            }
        }
    }

    async fn bash(&self, name: &str, arguments: &Value, place: &Place) -> Ran {
        let Some(command) = command_of(name, arguments) else {
            return Ran::failed("`command` is required: the command line to run.");
        };
        let script = match shell::parse(&command) {
            Ok(script) => script,
            Err(message) => return Ran::failed(message),
        };
        let limit = number(arguments, "timeout")
            .map(|ms| Duration::from_millis(ms as u64).min(BASH_MAX_TIMEOUT))
            .unwrap_or(BASH_TIMEOUT)
            .max(Duration::from_secs(1));
        let context = shell::Context {
            root: &self.place.root,
            run_in: &self.run_in,
            env: &self.env,
            git_timeout: self.timeout.max(limit),
            stop: &place.stop,
        };
        let finished = match tokio::time::timeout(limit, shell::execute(script, &context)).await {
            Ok(finished) => finished,
            Err(_) => {
                return Ran::failed(format!(
                    "The command did not finish in {} s.",
                    limit.as_secs()
                ));
            }
        };
        let mut output = finished.output;
        if output.trim().is_empty() && finished.status == 0 {
            output = "(no output)".to_owned();
        }
        if finished.status != 0 {
            if !output.is_empty() && !output.ends_with('\n') {
                output.push('\n');
            }
            output.push_str(&format!("Exit code {}", finished.status));
        }
        if finished.status == 0 {
            Ran::ok(output)
        } else {
            Ran::failed(output)
        }
    }
}

fn command_of(name: &str, arguments: &Value) -> Option<String> {
    let value = ["command", "cmd", "script"]
        .iter()
        .find_map(|key| arguments.get(*key))
        .cloned()
        .or_else(|| {
            (name.eq_ignore_ascii_case("git"))
                .then(|| arguments.get("args").cloned())
                .flatten()
                .map(|args| match args {
                    Value::Array(items) => {
                        let mut words = vec![Value::String("git".to_owned())];
                        words.extend(items);
                        Value::Array(words)
                    }
                    Value::String(text) => Value::String(format!("git {text}")),
                    other => other,
                })
        })?;
    match value {
        Value::String(text) => Some(text),
        Value::Array(items) => {
            let words: Vec<String> = items
                .iter()
                .map(|item| match item {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                })
                .collect();
            if words.len() == 3
                && matches!(
                    words[0].as_str(),
                    "bash" | "sh" | "zsh" | "/bin/bash" | "/bin/sh"
                )
                && matches!(words[1].as_str(), "-c" | "-lc")
            {
                return Some(words[2].clone());
            }
            Some(
                words
                    .iter()
                    .map(|word| quote(word))
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        }
        _ => None,
    }
}

fn quote(word: &str) -> String {
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./:=,+@%".contains(c))
    {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

fn path_argument(arguments: &Value) -> Option<String> {
    ["file_path", "path", "filePath", "file", "filename"]
        .iter()
        .find_map(|key| arguments.get(*key).and_then(Value::as_str))
        .map(str::to_owned)
        .filter(|path| !path.trim().is_empty() && path != "undefined" && path != "null")
}

pub fn read(place: &Place, arguments: &Value) -> Ran {
    let Some(path) = path_argument(arguments) else {
        return Ran::failed("`file_path` is required.");
    };
    let resolved = match place.resolve(&path) {
        Ok(resolved) => resolved,
        Err(message) => return Ran::failed(message),
    };
    if resolved.is_dir() {
        return Ran::failed(format!(
            "EISDIR: `{path}` is a directory. List it with Glob or `ls`."
        ));
    }
    let text = match search::read_text(&resolved) {
        Text::Lines(text) => text,
        Text::Binary => return Ran::failed(format!("`{path}` is a binary file.")),
        Text::Unreadable(error) => return Ran::failed(format!("Cannot read `{path}`: {error}")),
    };
    let lines = search::lines(&text);
    if lines.is_empty() {
        return Ran::ok(format!("(`{path}` exists but is empty)"));
    }
    let ranged = arguments.get("offset").is_some() || arguments.get("limit").is_some();
    let offset = number(arguments, "offset").unwrap_or(1).max(1);
    let limit = number(arguments, "limit").unwrap_or(READ_LINES).max(1);
    if offset > lines.len() {
        return Ran::failed(format!(
            "`{path}` has {} lines; offset {offset} is past the end.",
            lines.len()
        ));
    }
    let last = offset.saturating_add(limit - 1).min(lines.len());
    let mut out = String::new();
    for (index, line) in lines[offset - 1..last].iter().enumerate() {
        let entry = format!("{}\t{}\n", offset + index, search::clip_line(line));
        if out.len() + entry.len() > MAX_OUTPUT_CHARS {
            if !ranged {
                return Ran::failed(format!(
                    "File content ({} lines, {} characters) exceeds the maximum for one read. Read part of it with offset and limit, or search for what you need with Grep.",
                    lines.len(),
                    text.chars().count()
                ));
            }
            let next = offset + index;
            out.push_str(&format!(
                "(output cut; continue reading with offset {next})\n"
            ));
            return Ran::ok(out);
        }
        out.push_str(&entry);
    }
    if last < lines.len() {
        out.push_str(&format!(
            "({} more lines; continue reading with offset {})\n",
            lines.len() - last,
            last + 1
        ));
    }
    Ran::ok(out)
}

fn directory(place: &Place, arguments: &Value) -> Result<PathBuf, String> {
    match path_argument(arguments) {
        Some(path) => {
            let resolved = place.resolve(&path)?;
            if resolved.is_dir() {
                Ok(resolved)
            } else {
                Err(format!("`{path}` is not a directory."))
            }
        }
        None => Ok(place.root.clone()),
    }
}

pub fn glob(place: &Place, arguments: &Value) -> Ran {
    let Some(pattern) = arguments
        .get("pattern")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|pattern| !pattern.is_empty())
    else {
        return Ran::failed("`pattern` is required.");
    };
    let dir = match directory(place, arguments) {
        Ok(dir) => dir,
        Err(message) => return Ran::failed(message),
    };
    let pattern = pattern.trim_start_matches("./");
    let mut filter = Filter::default();
    if let Err(message) = filter.glob(pattern) {
        return Ran::failed(message);
    }
    let mut found: Vec<(std::time::SystemTime, String)> =
        search::walk(&dir, None, &filter, &place.stop)
            .into_iter()
            .map(|found| (search::modified(&found.path), place.shown(&found.path)))
            .collect();
    if found.is_empty() {
        return Ran::ok("No files found".to_owned());
    }
    found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let total = found.len();
    let mut out: Vec<String> = found
        .into_iter()
        .take(GLOB_LIMIT)
        .map(|(_, shown)| shown)
        .collect();
    if total > GLOB_LIMIT {
        out.push(format!(
            "(Results are truncated: {GLOB_LIMIT} of {total}. Consider using a more specific path or pattern.)"
        ));
    }
    Ran::ok(out.join("\n"))
}

pub fn grep(place: &Place, arguments: &Value) -> Ran {
    let Some(pattern) = arguments
        .get("pattern")
        .and_then(Value::as_str)
        .filter(|pattern| !pattern.is_empty())
    else {
        return Ran::failed("`pattern` is required.");
    };
    let mut spec = PatternSpec::new(pattern, Dialect::Rust);
    spec.ignore_case = flag(arguments, &["-i", "i", "ignore_case", "caseInsensitive"]);
    spec.multiline = flag(arguments, &["multiline", "-U"]);
    if arguments.get("caseSensitive").and_then(Value::as_bool) == Some(false) {
        spec.ignore_case = true;
    }
    if flag(arguments, &["literal", "fixed_strings", "-F"]) {
        spec.dialect = Dialect::Fixed;
    }
    let regex = match spec.compile() {
        Ok(regex) => regex,
        Err(message) => return Ran::failed(message),
    };
    let mut filter = Filter::default();
    for key in ["glob", "include"] {
        if let Some(glob) = arguments.get(key).and_then(Value::as_str)
            && !glob.trim().is_empty()
            && let Err(message) = filter.glob(glob.trim())
        {
            return Ran::failed(message);
        }
    }
    if let Some(kind) = arguments.get("type").and_then(Value::as_str)
        && !kind.trim().is_empty()
        && let Err(message) = filter.file_type(kind.trim(), false)
    {
        return Ran::failed(message);
    }
    let mode = arguments
        .get("output_mode")
        .and_then(Value::as_str)
        .unwrap_or("files_with_matches");
    let mut single = false;
    let files: Vec<PathBuf> = match path_argument(arguments) {
        Some(path) => match place.resolve(&path) {
            Ok(resolved) if resolved.is_dir() => {
                search::walk(&resolved, None, &filter, &place.stop)
                    .into_iter()
                    .map(|found| found.path)
                    .collect()
            }
            Ok(resolved) => {
                single = true;
                vec![resolved]
            }
            Err(message) => return Ran::failed(message),
        },
        None => search::walk(&place.root, None, &filter, &place.stop)
            .into_iter()
            .map(|found| found.path)
            .collect(),
    };
    let context = number(arguments, "context").or_else(|| number(arguments, "-C"));
    let shape = Shape {
        name: !single,
        numbers: arguments.get("-n").and_then(Value::as_bool).unwrap_or(true),
        before: number(arguments, "-B").or(context).unwrap_or(0),
        after: number(arguments, "-A").or(context).unwrap_or(0),
        only_matching: flag(arguments, &["-o"]),
    };
    let mut entries: Vec<String> = Vec::new();
    let mut matched_files: Vec<(std::time::SystemTime, String)> = Vec::new();
    let mut total_hits = 0usize;
    for path in files {
        if place.stopped() || entries.len() + matched_files.len() > GREP_ENTRIES {
            break;
        }
        let Text::Lines(text) = search::read_text(&path) else {
            continue;
        };
        let lines = search::lines(&text);
        let found = search::hits(&text, &lines, &regex, false, spec.multiline);
        if found.is_empty() {
            continue;
        }
        let shown = place.shown(&path);
        total_hits += found.len();
        match mode {
            "content" => {
                if !entries.is_empty() && (shape.before > 0 || shape.after > 0) {
                    entries.push("--".to_owned());
                }
                search::render(&shown, &lines, &found, shape, &mut entries);
            }
            "count" => entries.push(format!("{shown}:{}", found.len())),
            _ => matched_files.push((search::modified(&path), shown)),
        }
    }
    if mode != "content" && mode != "count" {
        matched_files.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        entries = matched_files.into_iter().map(|(_, shown)| shown).collect();
    }
    if entries.is_empty() {
        return Ran::ok(match mode {
            "content" | "count" => "No matches found".to_owned(),
            _ => "No files found".to_owned(),
        });
    }
    let total = entries.len();
    let skip = number(arguments, "offset").unwrap_or(0).min(total);
    let limit = match number(arguments, "head_limit") {
        Some(0) => usize::MAX,
        Some(limit) => limit,
        None => GREP_LIMIT,
    };
    let page: Vec<String> = entries.into_iter().skip(skip).take(limit).collect();
    let shown_to = skip + page.len();
    let mut out = match mode {
        "content" => page.join("\n"),
        "count" => format!(
            "{}\n\nFound {total_hits} total occurrences across {total} files.",
            page.join("\n")
        ),
        _ => format!("Found {total} files\n{}", page.join("\n")),
    };
    if shown_to < total {
        out.push_str(&format!(
            "\n(showing {}-{shown_to} of {total}; use offset {shown_to} for more, or narrow the search)",
            skip + 1
        ));
    }
    Ran::ok(out)
}

fn flag(arguments: &Value, keys: &[&str]) -> bool {
    keys.iter()
        .any(|key| arguments.get(*key).and_then(Value::as_bool) == Some(true))
}

pub fn parse_arguments(text: &str) -> Result<Value, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(json!({}));
    }
    match serde_json::from_str::<Value>(text) {
        Ok(value @ Value::Object(_)) => Ok(value),
        Ok(_) => Err("The arguments must be a JSON object.".to_owned()),
        Err(error) => Err(format!("The arguments are not valid JSON: {error}")),
    }
}

fn number(arguments: &Value, key: &str) -> Option<usize> {
    match arguments.get(key)? {
        Value::Number(number) => number
            .as_u64()
            .or_else(|| {
                number
                    .as_f64()
                    .filter(|value| *value >= 0.0)
                    .map(|value| value as u64)
            })
            .map(|value| value as usize),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

pub fn title(name: &str, arguments: &str) -> String {
    let parsed = parse_arguments(arguments).unwrap_or(Value::Null);
    let text = match tool_of(name) {
        Some(Tool::Bash) => command_of(name, &parsed).unwrap_or_else(|| "Bash".to_owned()),
        Some(Tool::Read) => {
            let path = path_argument(&parsed).unwrap_or_else(|| "?".to_owned());
            match number(&parsed, "offset") {
                Some(offset) => format!("Read {path}:{offset}"),
                None => format!("Read {path}"),
            }
        }
        Some(Tool::Grep) => {
            let pattern = parsed.get("pattern").and_then(Value::as_str).unwrap_or("?");
            match path_argument(&parsed) {
                Some(path) => format!("Grep {pattern} in {path}"),
                None => format!("Grep {pattern}"),
            }
        }
        Some(Tool::Glob) => format!(
            "Glob {}",
            parsed.get("pattern").and_then(Value::as_str).unwrap_or("?")
        ),
        Some(Tool::List) => format!(
            "ls {}",
            path_argument(&parsed).unwrap_or_else(|| ".".to_owned())
        ),
        None => name.to_owned(),
    };
    let line = text.lines().next().unwrap_or_default().trim().to_owned();
    match line.char_indices().nth(TITLE_CHARS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

pub fn cap(mut text: String) -> String {
    if let Some((end, _)) = text.char_indices().nth(MAX_OUTPUT_CHARS) {
        let left = text[end..].chars().count();
        text.truncate(end);
        text.push_str(&format!(
            "\n(output cut: {left} more characters; narrow the command)"
        ));
    }
    text
}
