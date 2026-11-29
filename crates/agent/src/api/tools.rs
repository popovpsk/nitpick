use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::AsyncReadExt;

use crate::process::{Environment, Grace, Invocation, Process, split_words};

pub const MAX_OUTPUT_CHARS: usize = 40_000;
const MAX_FILE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_GIT_BYTES: u64 = 4 * 1024 * 1024;
const DEFAULT_LINES: usize = 400;
const MAX_LINES: usize = 2000;
const MAX_ENTRIES: usize = 1000;
const TITLE_CHARS: usize = 120;

pub const GIT_COMMANDS: [&str; 20] = [
    "annotate",
    "blame",
    "cat-file",
    "describe",
    "diff",
    "diff-tree",
    "for-each-ref",
    "grep",
    "log",
    "ls-files",
    "ls-tree",
    "merge-base",
    "name-rev",
    "range-diff",
    "rev-list",
    "rev-parse",
    "shortlog",
    "show",
    "show-ref",
    "status",
];

const GIT_FORBIDDEN: [&str; 10] = [
    "--output",
    "--no-index",
    "--contents",
    "--ext-diff",
    "--open-files-in-pager",
    "--ignore-revs-file",
    "--orderfile",
    "--exclude-from",
    "--pathspec-from-file",
    "--file",
];

const SHORT_FORBIDDEN: [(&str, char); 5] = [
    ("", 'O'),
    ("blame", 'S'),
    ("annotate", 'S'),
    ("grep", 'f'),
    ("ls-files", 'X'),
];

pub fn schemas() -> Value {
    json!([
        {
            "type": "function",
            "function": {
                "name": "read_file",
                "description": "Read a text file of the repository. Lines come numbered as `<number>\\t<text>`. Reads up to 400 lines from `offset` unless `limit` says otherwise (at most 2000).",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "Path relative to the repository root"},
                        "offset": {"type": "integer", "description": "First line to read, from 1"},
                        "limit": {"type": "integer", "description": "Number of lines to read"}
                    },
                    "required": ["path"]
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "list_dir",
                "description": "List one folder of the repository: files, then folders with a trailing `/`.",
                "parameters": {
                    "type": "object",
                    "properties": {
                        "path": {"type": "string", "description": "Folder relative to the repository root; empty or `.` for the root"}
                    }
                }
            }
        },
        {
            "type": "function",
            "function": {
                "name": "git",
                "description": format!(
                    "Run one read-only git command in the repository and get its output. `args` are the words after `git`, e.g. [\"log\", \"--oneline\", \"-20\"], [\"diff\", \"<base>...<head>\", \"--stat\"], [\"show\", \"<commit>:<path>\"], [\"grep\", \"-n\", \"<pattern>\"] to search. Allowed commands: {}. No shell, no pipes, nothing that writes.",
                    GIT_COMMANDS.join(", ")
                ),
                "parameters": {
                    "type": "object",
                    "properties": {
                        "args": {"type": "array", "items": {"type": "string"}, "description": "Arguments after `git`"}
                    },
                    "required": ["args"]
                }
            }
        }
    ])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ran {
    pub output: String,
    pub failed: bool,
}

impl Ran {
    fn ok(output: String) -> Self {
        Self {
            output,
            failed: false,
        }
    }

    fn failed(output: impl Into<String>) -> Self {
        Self {
            output: output.into(),
            failed: true,
        }
    }
}

pub struct Tools {
    root: PathBuf,
    cwd: PathBuf,
    env: Environment,
    timeout: Duration,
}

impl Tools {
    pub fn new(cwd: &Path, env: Environment, timeout: Duration) -> Self {
        let root = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
        Self {
            root,
            cwd: cwd.to_path_buf(),
            env,
            timeout,
        }
    }

    pub async fn run(&self, name: &str, arguments: &str) -> Ran {
        let arguments = match parse_arguments(arguments) {
            Ok(arguments) => arguments,
            Err(message) => return Ran::failed(message),
        };
        match name {
            "read_file" => self.read_file(&arguments).await,
            "list_dir" => self.list_dir(&arguments).await,
            "git" => match git_args(&arguments).and_then(|args| {
                self.check_paths(&args)?;
                Ok(args)
            }) {
                Ok(args) => self.git(args).await,
                Err(message) => Ran::failed(message),
            },
            other => Ran::failed(format!(
                "There is no tool `{other}`. The tools are read_file, list_dir and git."
            )),
        }
    }

    async fn read_file(&self, arguments: &Value) -> Ran {
        let Some(path) = arguments.get("path").and_then(Value::as_str) else {
            return Ran::failed("`path` is required.");
        };
        let resolved = match self.inside(path) {
            Ok(resolved) => resolved,
            Err(message) => return Ran::failed(message),
        };
        let offset = number(arguments, "offset").unwrap_or(1).max(1);
        let limit = number(arguments, "limit")
            .unwrap_or(DEFAULT_LINES)
            .clamp(1, MAX_LINES);
        let file = match tokio::fs::File::open(&resolved).await {
            Ok(file) => file,
            Err(error) => return Ran::failed(format!("Cannot open `{path}`: {error}")),
        };
        let mut bytes = Vec::new();
        if let Err(error) = file.take(MAX_FILE_BYTES).read_to_end(&mut bytes).await {
            return Ran::failed(format!("Cannot read `{path}`: {error}"));
        }
        if bytes.iter().take(8192).any(|byte| *byte == 0) {
            return Ran::failed(format!("`{path}` is a binary file."));
        }
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        if lines.is_empty() {
            return Ran::ok(format!("`{path}` is empty."));
        }
        if offset > lines.len() {
            return Ran::failed(format!(
                "`{path}` has {} lines; offset {offset} is past the end.",
                lines.len()
            ));
        }
        let last = (offset + limit - 1).min(lines.len());
        let mut out = String::new();
        for (index, line) in lines[offset - 1..last].iter().enumerate() {
            out.push_str(&format!("{}\t{line}\n", offset + index));
        }
        if last < lines.len() {
            out.push_str(&format!(
                "({} more lines; read on with offset {})\n",
                lines.len() - last,
                last + 1
            ));
        }
        Ran::ok(cap(out))
    }

    async fn list_dir(&self, arguments: &Value) -> Ran {
        let path = arguments.get("path").and_then(Value::as_str).unwrap_or(".");
        let resolved = match self.inside(if path.trim().is_empty() { "." } else { path }) {
            Ok(resolved) => resolved,
            Err(message) => return Ran::failed(message),
        };
        let mut reader = match tokio::fs::read_dir(&resolved).await {
            Ok(reader) => reader,
            Err(error) => return Ran::failed(format!("Cannot list `{path}`: {error}")),
        };
        let (mut files, mut folders) = (Vec::new(), Vec::new());
        let mut more = 0usize;
        loop {
            let entry = match reader.next_entry().await {
                Ok(Some(entry)) => entry,
                Ok(None) => break,
                Err(error) => return Ran::failed(format!("Cannot list `{path}`: {error}")),
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".git" {
                continue;
            }
            if files.len() + folders.len() >= MAX_ENTRIES {
                more += 1;
                continue;
            }
            let folder = entry
                .file_type()
                .await
                .map(|kind| kind.is_dir())
                .unwrap_or(false);
            if folder {
                folders.push(format!("{name}/"));
            } else {
                files.push(name);
            }
        }
        files.sort();
        folders.sort();
        let mut out = files.join("\n");
        if !folders.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&folders.join("\n"));
        }
        if out.is_empty() {
            out = format!("`{path}` is empty.");
        }
        if more > 0 {
            out.push_str(&format!("\n({more} more entries not listed)"));
        }
        Ran::ok(out)
    }

    async fn git(&self, args: Vec<String>) -> Ran {
        let mut full = vec![
            "--no-pager".to_owned(),
            "-c".to_owned(),
            "core.fsmonitor=false".to_owned(),
        ];
        full.extend(args);
        let env = [
            ("GIT_PAGER", "cat"),
            ("PAGER", "cat"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_OPTIONAL_LOCKS", "0"),
        ]
        .map(|(key, value)| (key.to_owned(), value.to_owned()));
        let invocation =
            match Invocation::resolve_in("git", full, &env, self.env.clone(), &self.cwd) {
                Ok(invocation) => invocation,
                Err(error) => return Ran::failed(format!("Cannot run git: {error}")),
            };
        let (mut process, pipes) = match Process::spawn(&invocation) {
            Ok(spawned) => spawned,
            Err(error) => return Ran::failed(format!("Cannot run git: {error}")),
        };
        drop(pipes.stdin);
        let mut bytes = Vec::new();
        let read = tokio::time::timeout(
            self.timeout,
            pipes.stdout.take(MAX_GIT_BYTES).read_to_end(&mut bytes),
        )
        .await;
        let exit = process
            .shutdown(Grace {
                stdin: Duration::from_secs(2),
                term: Duration::from_millis(500),
            })
            .await;
        if read.is_err() {
            return Ran::failed(format!(
                "git did not finish in {} s.",
                self.timeout.as_secs()
            ));
        }
        let stdout = String::from_utf8_lossy(&bytes).into_owned();
        let filled = bytes.len() as u64 >= MAX_GIT_BYTES;
        let succeeded = filled || exit.status.is_some_and(|status| status.success());
        if succeeded {
            let out = if stdout.trim().is_empty() {
                "(no output)".to_owned()
            } else {
                stdout
            };
            return Ran::ok(cap(out));
        }
        let status = exit
            .status
            .and_then(|status| status.code())
            .map_or_else(|| "failed".to_owned(), |code| format!("exited with {code}"));
        let mut out = format!("git {status}");
        if !exit.stderr.is_empty() {
            out.push_str(":\n");
            out.push_str(&exit.stderr);
        }
        if !stdout.trim().is_empty() {
            out.push('\n');
            out.push_str(&stdout);
        }
        Ran::failed(cap(out))
    }

    fn check_paths(&self, args: &[String]) -> Result<(), String> {
        let mut options = true;
        for arg in &args[1..] {
            if options && arg == "--" {
                options = false;
                continue;
            }
            if options && arg.starts_with('-') {
                continue;
            }
            if let Some(reason) = path_escape(&self.root, arg) {
                return Err(format!(
                    "`{arg}` {reason}; only the repository can be read."
                ));
            }
        }
        Ok(())
    }

    fn inside(&self, path: &str) -> Result<PathBuf, String> {
        let given = Path::new(path.trim());
        let joined = if given.is_absolute() {
            given.to_path_buf()
        } else {
            self.root.join(given)
        };
        let resolved = std::fs::canonicalize(&joined)
            .map_err(|error| format!("Cannot find `{path}`: {error}"))?;
        if !resolved.starts_with(&self.root) {
            return Err(format!(
                "`{path}` is outside the repository; only its files can be read."
            ));
        }
        if resolved
            .strip_prefix(&self.root)
            .ok()
            .and_then(|relative| relative.components().next())
            .is_some_and(|first| first == Component::Normal(".git".as_ref()))
        {
            return Err("The `.git` folder is not readable; use the git tool.".to_owned());
        }
        Ok(resolved)
    }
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

pub fn git_args(arguments: &Value) -> Result<Vec<String>, String> {
    let mut args: Vec<String> = match arguments.get("args") {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::String(text) => text.clone(),
                other => other.to_string(),
            })
            .collect(),
        Some(Value::String(line)) => split_words(line),
        _ => return Err("`args` is required: the words after `git`.".to_owned()),
    };
    if args.first().is_some_and(|first| first == "git") {
        args.remove(0);
    }
    check_git(&args)?;
    Ok(args)
}

pub fn check_git(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first() else {
        return Err("`args` is empty: name a git command.".to_owned());
    };
    if !GIT_COMMANDS.contains(&command.as_str()) {
        return Err(format!(
            "`git {command}` is not allowed. Allowed: {}.",
            GIT_COMMANDS.join(", ")
        ));
    }
    for arg in &args[1..] {
        if arg == "--" {
            break;
        }
        if let Some(option) = forbidden(command, arg) {
            return Err(format!(
                "`{option}` is not allowed here: it writes or reaches outside the repository."
            ));
        }
    }
    Ok(())
}

fn forbidden<'a>(command: &str, arg: &'a str) -> Option<&'a str> {
    let name = arg.split('=').next().unwrap_or(arg);
    if name.len() > 2
        && name.starts_with("--")
        && GIT_FORBIDDEN.iter().any(|option| option.starts_with(name))
    {
        return Some(name);
    }
    if let Some(flags) = arg.strip_prefix('-')
        && !flags.starts_with('-')
        && SHORT_FORBIDDEN
            .iter()
            .any(|(only, flag)| (only.is_empty() || *only == command) && short_has(flags, *flag))
    {
        return Some(arg);
    }
    None
}

fn short_has(flags: &str, flag: char) -> bool {
    for c in flags.chars() {
        if c == flag {
            return true;
        }
        if !c.is_ascii_alphabetic() {
            return false;
        }
    }
    false
}

pub fn path_escape(root: &Path, arg: &str) -> Option<&'static str> {
    let given = Path::new(arg);
    if !given.is_absolute() && arg.contains(':') {
        return None;
    }
    let joined = if given.is_absolute() {
        given.to_path_buf()
    } else {
        root.join(given)
    };
    let mut normal = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::ParentDir => {
                if !normal.pop() {
                    return Some("is outside the repository");
                }
            }
            Component::CurDir => {}
            other => normal.push(other),
        }
    }
    let resolved = std::fs::canonicalize(&normal).unwrap_or(normal);
    let Ok(relative) = resolved.strip_prefix(root) else {
        return Some("is outside the repository");
    };
    if relative
        .components()
        .next()
        .is_some_and(|first| first == Component::Normal(".git".as_ref()))
    {
        return Some("is inside the .git folder");
    }
    None
}

pub fn title(name: &str, arguments: &str) -> String {
    let parsed = parse_arguments(arguments).unwrap_or(Value::Null);
    let text = match name {
        "read_file" => {
            let path = parsed.get("path").and_then(Value::as_str).unwrap_or("?");
            match number(&parsed, "offset") {
                Some(offset) => format!("read {path}:{offset}"),
                None => format!("read {path}"),
            }
        }
        "list_dir" => {
            let path = parsed
                .get("path")
                .and_then(Value::as_str)
                .filter(|path| !path.trim().is_empty())
                .unwrap_or(".");
            format!("list {path}")
        }
        "git" => match git_args(&parsed) {
            Ok(args) => format!("git {}", args.join(" ")),
            Err(_) => "git".to_owned(),
        },
        other => other.to_owned(),
    };
    let line = text.lines().next().unwrap_or_default().trim().to_owned();
    match line.char_indices().nth(TITLE_CHARS) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line,
    }
}

fn number(arguments: &Value, key: &str) -> Option<usize> {
    match arguments.get(key)? {
        Value::Number(number) => number.as_u64().map(|value| value as usize),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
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
