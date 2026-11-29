use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use super::commands::{self, BUILTINS};
use super::search::{self, path_matcher};
use super::{Out, Place, git};
use crate::process::Environment;

const MAX_GLOB_MATCHES: usize = 2000;
const MAX_GLOB_VISITS: usize = 50_000;
const MAX_STAGE_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub text: String,
    pub glob: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stderr {
    Keep,
    Null,
    Merge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    pub words: Vec<Word>,
    pub stderr: Stderr,
    pub stdout_null: bool,
}

impl Stage {
    fn new() -> Self {
        Self {
            words: Vec::new(),
            stderr: Stderr::Keep,
            stdout_null: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Join {
    Then,
    And,
    Or,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    pub pipelines: Vec<(Join, Vec<Stage>)>,
}

const NO_EXPANSION: &str =
    "variables and command substitution are not available in this read-only shell";
const NO_REDIRECT: &str = "redirection to or from files is not available in this read-only shell (only 2>/dev/null, 2>&1 and >/dev/null)";

struct Parser {
    chars: Vec<char>,
    at: usize,
    word: Option<Word>,
    stage: Stage,
    stages: Vec<Stage>,
    pipelines: Vec<(Join, Vec<Stage>)>,
    join: Join,
}

pub fn parse(command: &str) -> Result<Script, String> {
    let mut parser = Parser {
        chars: command.chars().collect(),
        at: 0,
        word: None,
        stage: Stage::new(),
        stages: Vec::new(),
        pipelines: Vec::new(),
        join: Join::Then,
    };
    parser.run()?;
    if parser.pipelines.is_empty() {
        return Err("empty command".to_owned());
    }
    Ok(Script {
        pipelines: parser.pipelines,
    })
}

fn variable_start(c: Option<char>) -> bool {
    c.is_some_and(|c| {
        c.is_ascii_alphanumeric()
            || matches!(c, '_' | '{' | '(' | '@' | '*' | '#' | '?' | '!' | '$' | '-')
    })
}

impl Parser {
    fn peek(&self, offset: usize) -> Option<char> {
        self.chars.get(self.at + offset).copied()
    }

    fn push(&mut self, c: char, glob: bool) {
        let word = self.word.get_or_insert_with(|| Word {
            text: String::new(),
            glob: false,
        });
        word.text.push(c);
        word.glob |= glob;
    }

    fn start_word(&mut self) {
        self.word.get_or_insert_with(|| Word {
            text: String::new(),
            glob: false,
        });
    }

    fn end_word(&mut self) {
        if let Some(word) = self.word.take() {
            self.stage.words.push(word);
        }
    }

    fn end_stage(&mut self, required: bool) -> Result<(), String> {
        self.end_word();
        let stage = std::mem::replace(&mut self.stage, Stage::new());
        if stage.words.is_empty() {
            if required || !self.stages.is_empty() {
                return Err("syntax error: a command is missing".to_owned());
            }
            return Ok(());
        }
        self.stages.push(stage);
        Ok(())
    }

    fn end_pipeline(&mut self, next: Join) -> Result<(), String> {
        let explicit = next != Join::Then;
        self.end_stage(false)?;
        if self.stages.is_empty() {
            if explicit || self.join != Join::Then {
                return Err("syntax error: a command is missing".to_owned());
            }
        } else {
            let stages = std::mem::take(&mut self.stages);
            self.pipelines.push((self.join, stages));
        }
        if explicit && self.pipelines.is_empty() {
            return Err("syntax error: a command is missing".to_owned());
        }
        self.join = next;
        Ok(())
    }

    fn run(&mut self) -> Result<(), String> {
        while let Some(c) = self.peek(0) {
            match c {
                ' ' | '\t' => {
                    self.end_word();
                    self.at += 1;
                }
                '\n' | ';' => {
                    self.end_pipeline(Join::Then)?;
                    self.at += 1;
                }
                '#' if self.word.is_none() => {
                    while self.peek(0).is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                '\'' => {
                    self.start_word();
                    self.at += 1;
                    loop {
                        match self.peek(0) {
                            Some('\'') => {
                                self.at += 1;
                                break;
                            }
                            Some(inner) => {
                                self.push(inner, false);
                                self.at += 1;
                            }
                            None => return Err("unterminated single quote".to_owned()),
                        }
                    }
                }
                '"' => {
                    self.start_word();
                    self.at += 1;
                    loop {
                        match self.peek(0) {
                            Some('"') => {
                                self.at += 1;
                                break;
                            }
                            Some('\\') => match self.peek(1) {
                                Some(next @ ('"' | '\\' | '$' | '`')) => {
                                    self.push(next, false);
                                    self.at += 2;
                                }
                                Some('\n') => self.at += 2,
                                _ => {
                                    self.push('\\', false);
                                    self.at += 1;
                                }
                            },
                            Some('$') if variable_start(self.peek(1)) => {
                                return Err(NO_EXPANSION.to_owned());
                            }
                            Some('`') => return Err(NO_EXPANSION.to_owned()),
                            Some(inner) => {
                                self.push(inner, false);
                                self.at += 1;
                            }
                            None => return Err("unterminated double quote".to_owned()),
                        }
                    }
                }
                '\\' => match self.peek(1) {
                    Some('\n') => self.at += 2,
                    Some(next) => {
                        self.push(next, false);
                        self.at += 2;
                    }
                    None => {
                        self.push('\\', false);
                        self.at += 1;
                    }
                },
                '|' => {
                    if self.peek(1) == Some('|') {
                        self.end_pipeline(Join::Or)?;
                        self.at += 2;
                    } else {
                        self.end_stage(true)?;
                        self.at += 1;
                    }
                }
                '&' => match self.peek(1) {
                    Some('&') => {
                        self.end_pipeline(Join::And)?;
                        self.at += 2;
                    }
                    Some('>') => {
                        self.end_word();
                        self.at += 2;
                        let target = self.target()?;
                        if target != "/dev/null" {
                            return Err(NO_REDIRECT.to_owned());
                        }
                        self.stage.stdout_null = true;
                        self.stage.stderr = Stderr::Null;
                    }
                    _ => {
                        return Err(
                            "background jobs (&) are not available in this read-only shell"
                                .to_owned(),
                        );
                    }
                },
                '>' | '<' => self.redirect()?,
                '$' if variable_start(self.peek(1)) => return Err(NO_EXPANSION.to_owned()),
                '`' => return Err(NO_EXPANSION.to_owned()),
                '(' | ')' => {
                    return Err(
                        "subshells are not available; write the command without parentheses (escape find's \\( \\))"
                            .to_owned(),
                    );
                }
                '*' | '?' | '[' => {
                    self.push(c, true);
                    self.at += 1;
                }
                other => {
                    self.push(other, false);
                    self.at += 1;
                }
            }
        }
        self.end_pipeline(Join::Then)
    }

    fn redirect(&mut self) -> Result<(), String> {
        let c = self.peek(0).unwrap_or('>');
        if c == '<' {
            return Err(NO_REDIRECT.to_owned());
        }
        let descriptor = match &self.word {
            Some(word) if word.text == "1" || word.text == "2" => {
                let fd = word.text.clone();
                self.word = None;
                fd
            }
            _ => {
                self.end_word();
                "1".to_owned()
            }
        };
        self.at += 1;
        if self.peek(0) == Some('>') {
            return Err(NO_REDIRECT.to_owned());
        }
        if self.peek(0) == Some('&') {
            let target = self.peek(1);
            self.at += 2;
            return match (descriptor.as_str(), target) {
                ("2", Some('1')) => {
                    self.stage.stderr = Stderr::Merge;
                    Ok(())
                }
                ("1", Some('2')) => Ok(()),
                _ => Err(NO_REDIRECT.to_owned()),
            };
        }
        let target = self.target()?;
        if target != "/dev/null" {
            return Err(NO_REDIRECT.to_owned());
        }
        if descriptor == "2" {
            self.stage.stderr = Stderr::Null;
        } else {
            self.stage.stdout_null = true;
        }
        Ok(())
    }

    fn target(&mut self) -> Result<String, String> {
        while matches!(self.peek(0), Some(' ' | '\t')) {
            self.at += 1;
        }
        let mut target = String::new();
        while let Some(c) = self.peek(0) {
            if c.is_whitespace() || matches!(c, '|' | '&' | ';' | '<' | '>') {
                break;
            }
            target.push(c);
            self.at += 1;
        }
        if target.is_empty() {
            return Err("syntax error: a redirection target is missing".to_owned());
        }
        Ok(target)
    }
}

fn is_assignment(word: &Word) -> bool {
    let Some((name, _)) = word.text.split_once('=') else {
        return false;
    };
    !name.is_empty()
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

async fn expanded(words: &[Word], cwd: &Path) -> Vec<String> {
    if !words.iter().any(|word| word.glob) {
        return words.iter().map(|word| word.text.clone()).collect();
    }
    let (words, cwd) = (words.to_vec(), cwd.to_path_buf());
    net_runtime::unblock(move || expand(&words, &cwd)).await
}

fn expand(words: &[Word], cwd: &Path) -> Vec<String> {
    let mut out = Vec::new();
    for word in words {
        if !word.glob || Path::new(&word.text).is_absolute() || word.text.contains("..") {
            out.push(word.text.clone());
            continue;
        }
        let matches = glob_matches(&word.text, cwd);
        if matches.is_empty() {
            out.push(word.text.clone());
        } else {
            out.extend(matches);
        }
    }
    out
}

fn glob_matches(pattern: &str, cwd: &Path) -> Vec<String> {
    let trimmed = pattern.trim_start_matches("./");
    let Ok(matcher) = path_matcher(trimmed) else {
        return Vec::new();
    };
    let depth = trimmed.split('/').count();
    let mut visited = 0usize;
    let hidden = trimmed.starts_with('.') || trimmed.contains("/.");
    let mut found: Vec<String> = Vec::new();
    let walker = walkdir::WalkDir::new(cwd)
        .min_depth(1)
        .max_depth(depth)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            let name = entry.file_name().to_string_lossy();
            name != ".git" && (hidden || !name.starts_with('.'))
        });
    for entry in walker.flatten() {
        visited += 1;
        if visited > MAX_GLOB_VISITS {
            break;
        }
        let Ok(relative) = entry.path().strip_prefix(cwd) else {
            continue;
        };
        let relative = search::slashes(relative);
        if matcher.is_match(&relative) {
            let shown = if pattern.starts_with("./") {
                format!("./{relative}")
            } else {
                relative
            };
            found.push(shown);
            if found.len() >= MAX_GLOB_MATCHES {
                break;
            }
        }
    }
    found
}

pub struct Context<'a> {
    pub root: &'a Path,
    pub run_in: &'a Path,
    pub env: &'a Environment,
    pub git_timeout: Duration,
    pub stop: &'a Arc<AtomicBool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finished {
    pub output: String,
    pub status: i32,
}

pub async fn execute(script: Script, context: &Context<'_>) -> Finished {
    let mut cwd: PathBuf = context.root.to_path_buf();
    let mut output = String::new();
    let mut status = 0;
    for (join, stages) in script.pipelines {
        match join {
            Join::And if status != 0 => continue,
            Join::Or if status == 0 => continue,
            _ => {}
        }
        if let Some(first) = stages[0].words.first()
            && is_assignment(first)
        {
            output.push_str("environment assignments are not available in this read-only shell\n");
            status = 2;
            continue;
        }
        if stages.len() == 1 && stages[0].words[0].text == "cd" {
            let words = expanded(&stages[0].words[1..], &cwd).await;
            let place = Place {
                root: context.root.to_path_buf(),
                cwd: cwd.clone(),
                stop: Arc::clone(context.stop),
            };
            match words.first() {
                None => {
                    cwd = context.root.to_path_buf();
                    status = 0;
                }
                Some(dir) => match place.resolve(dir) {
                    Ok(path) if path.is_dir() => {
                        cwd = path;
                        status = 0;
                    }
                    Ok(_) => {
                        output.push_str(&format!("cd: {dir}: Not a directory\n"));
                        status = 1;
                    }
                    Err(message) => {
                        output.push_str(&format!("cd: {message}\n"));
                        status = 1;
                    }
                },
            }
            continue;
        }
        let mut input: Option<Vec<u8>> = None;
        let mut errors = String::new();
        let count = stages.len();
        for (index, stage) in stages.into_iter().enumerate() {
            let words = expanded(&stage.words, &cwd).await;
            let Some(name) = words.first().cloned() else {
                continue;
            };
            let args = words[1..].to_vec();
            let mut out = if name == "git" {
                git::run(
                    context.root,
                    context.run_in,
                    &cwd,
                    context.env,
                    &args,
                    context.git_timeout,
                )
                .await
            } else if name == "cd" {
                Out::error("cd: use it as its own command, as in `cd src && ls`".to_owned())
            } else if BUILTINS.contains(&name.as_str()) {
                let place = Place {
                    root: context.root.to_path_buf(),
                    cwd: cwd.clone(),
                    stop: Arc::clone(context.stop),
                };
                let stdin = input.take();
                net_runtime::unblock(move || {
                    super::guarded(
                        || commands::run(&name, &args, &place, stdin.as_deref()),
                        || Out::error(format!("{name}: failed inside nitpick")),
                    )
                })
                .await
            } else {
                Out::error(format!(
                    "{name}: command not available in this read-only shell. Available: git (reading commands), {}",
                    BUILTINS.join(", ")
                ))
            };
            out.stdout.truncate(MAX_STAGE_BYTES);
            match stage.stderr {
                Stderr::Keep => errors.push_str(&out.stderr),
                Stderr::Merge => out.stdout.extend_from_slice(out.stderr.as_bytes()),
                Stderr::Null => {}
            }
            if stage.stdout_null {
                out.stdout.clear();
            }
            status = out.status;
            if index + 1 == count {
                output.push_str(&String::from_utf8_lossy(&out.stdout));
            } else {
                input = Some(out.stdout);
            }
        }
        output.push_str(&errors);
    }
    Finished { output, status }
}
