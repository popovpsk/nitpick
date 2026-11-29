use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use tokio::io::AsyncReadExt;

use crate::process::{Environment, Grace, Invocation, Process};

use super::Out;

const MAX_GIT_BYTES: u64 = 4 * 1024 * 1024;

pub const GIT_COMMANDS: [&str; 19] = [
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
    "rev-list",
    "rev-parse",
    "shortlog",
    "show",
    "show-ref",
    "status",
];

const GIT_FORBIDDEN: [&str; 15] = [
    "--textconv",
    "--filters",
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
    "--submodule",
    "--remerge-diff",
    "--diff-merges",
];

const COMMAND_FORBIDDEN: [(&str, &str); 1] = [("status", "--verbose")];

const SHORT_FORBIDDEN: [(&str, char); 6] = [
    ("", 'O'),
    ("blame", 'S'),
    ("annotate", 'S'),
    ("grep", 'f'),
    ("ls-files", 'X'),
    ("status", 'v'),
];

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
        && (GIT_FORBIDDEN.iter().any(|option| option.starts_with(name))
            || COMMAND_FORBIDDEN
                .iter()
                .any(|(only, option)| *only == command && option.starts_with(name)))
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
        if !c.is_ascii_alphanumeric() {
            return false;
        }
    }
    false
}

pub fn path_escape(root: &Path, arg: &str) -> Option<&'static str> {
    let given = Path::new(arg);
    let joined = if given.is_absolute() {
        given.to_path_buf()
    } else {
        root.join(given)
    };
    if std::fs::symlink_metadata(&joined).is_ok() {
        return match std::fs::canonicalize(&joined) {
            Ok(resolved) => outside(root, &resolved),
            Err(_) => Some("cannot be resolved"),
        };
    }
    if arg.contains(':') {
        return None;
    }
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
    outside(root, &normal)
}

pub fn outside(root: &Path, path: &Path) -> Option<&'static str> {
    let Ok(relative) = path.strip_prefix(root) else {
        return Some("is outside the repository");
    };
    if relative
        .components()
        .any(|component| component == Component::Normal(".git".as_ref()))
    {
        return Some("is inside a .git folder");
    }
    None
}

pub fn prepare(root: &Path, cwd: &Path, args: &[String]) -> Result<(PathBuf, Vec<String>), String> {
    let mut cwd = cwd.to_path_buf();
    let mut rest: &[String] = args;
    loop {
        match rest.first().map(String::as_str) {
            Some("--no-pager") | Some("-P") => rest = &rest[1..],
            Some("-C") => {
                let dir = rest.get(1).ok_or("git: -C needs a folder")?;
                let joined = cwd.join(dir);
                if let Some(reason) = path_escape(root, &joined.to_string_lossy()) {
                    return Err(format!("git -C `{dir}` {reason}"));
                }
                cwd = std::fs::canonicalize(&joined)
                    .map_err(|error| format!("git -C `{dir}`: {error}"))?;
                rest = &rest[2..];
            }
            Some(option) if option.starts_with('-') => {
                return Err(format!(
                    "`git {option}` is not available: only a git command such as log, show or diff can come first"
                ));
            }
            _ => break,
        }
    }
    let rest = rest.to_vec();
    check_git(&rest)?;
    let mut options = true;
    for arg in &rest[1..] {
        if options && arg == "--" {
            options = false;
            continue;
        }
        if options && arg.starts_with('-') {
            continue;
        }
        let candidate = if Path::new(arg).is_absolute() {
            arg.clone()
        } else {
            cwd.join(arg).to_string_lossy().into_owned()
        };
        if let Some(reason) = path_escape(root, &candidate) {
            return Err(format!(
                "`{arg}` {reason}; only the repository can be read."
            ));
        }
    }
    Ok((cwd, rest))
}

pub async fn run(
    root: &Path,
    run_in: &Path,
    cwd: &Path,
    env: &Environment,
    args: &[String],
    timeout: Duration,
) -> Out {
    let (cwd, args) = match prepare(root, cwd, args) {
        Ok(prepared) => prepared,
        Err(message) => return Out::error(message),
    };
    let relative = cwd.strip_prefix(root).unwrap_or(Path::new(""));
    let dir = run_in.join(relative);
    let mut full: Vec<String> = [
        "--no-pager",
        "-c",
        "safe.bareRepository=explicit",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "color.ui=false",
        "-c",
        "diff.submodule=log",
        "-c",
        "log.diffMerges=first-parent",
        "-c",
        "gpg.program=false",
        "-c",
        "gpg.ssh.program=false",
        "-c",
        "gpg.x509.program=false",
    ]
    .map(str::to_owned)
    .to_vec();
    let mut args = args.into_iter();
    let command = args.next().unwrap_or_default();
    let guards: &[&str] = match command.as_str() {
        "diff" | "log" | "show" | "diff-tree" => &["--no-ext-diff", "--no-textconv"],
        "blame" | "annotate" => &["--no-textconv"],
        _ => &[],
    };
    full.push(command);
    full.extend(guards.iter().map(|guard| (*guard).to_owned()));
    full.extend(args);
    let vars = [
        ("GIT_PAGER", "cat"),
        ("PAGER", "cat"),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_OPTIONAL_LOCKS", "0"),
        ("GIT_NO_LAZY_FETCH", "1"),
    ]
    .map(|(key, value)| (key.to_owned(), value.to_owned()));
    let invocation = match Invocation::resolve_in("git", full, &vars, env.clone(), &dir) {
        Ok(invocation) => invocation,
        Err(error) => return Out::error(format!("git: {error}")),
    };
    let (mut process, pipes) = match Process::spawn(&invocation) {
        Ok(spawned) => spawned,
        Err(error) => return Out::error(format!("git: {error}")),
    };
    drop(pipes.stdin);
    let mut bytes = Vec::new();
    let read = tokio::time::timeout(
        timeout,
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
        return Out::error(format!("git did not finish in {} s", timeout.as_secs()));
    }
    let filled = bytes.len() as u64 >= MAX_GIT_BYTES;
    let status = if filled {
        0
    } else {
        exit.status.and_then(|status| status.code()).unwrap_or(1)
    };
    Out {
        stdout: bytes,
        stderr: if status == 0 {
            String::new()
        } else {
            exit.stderr
        },
        status,
    }
}
