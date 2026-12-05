mod contract;
mod review;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ::agent::{ApiAccess, Entry, Event, FailureKind, HarnessKind, Launch, Outcome, Session};
use serde::Deserialize;

use crate::agent_profiles::Profile;
use crate::settings_store::{CustomAgent, Settings, app_dir};

const CONFIG_VAR: &str = "NITPICK_LIVE";
const CONFIG_FILE: &str = "live.json";
const CUSTOM_CASE: &str = "custom";
#[cfg(unix)]
const SHUTDOWN_WAIT: Duration = Duration::from_secs(20);

const STOP_WAIT: Duration = Duration::from_secs(60);

static SERIAL: Mutex<()> = Mutex::new(());
static RUN_DIR: OnceLock<PathBuf> = OnceLock::new();

#[derive(Deserialize)]
struct Config {
    #[serde(default)]
    harnesses: Vec<HarnessEntry>,
    mr: Option<MrEntry>,
    #[serde(default)]
    language: String,
    #[serde(default)]
    timeouts: Timeouts,
}

#[derive(Deserialize)]
struct HarnessEntry {
    profile: String,
    command: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    key: Option<String>,
}

#[derive(Deserialize)]
struct MrEntry {
    forge: String,
    project: String,
    number: u64,
    repo: PathBuf,
}

#[derive(Deserialize, Clone, Copy)]
#[serde(default)]
struct Timeouts {
    turn: u64,
    overview: u64,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            turn: 300,
            overview: 1200,
        }
    }
}

impl Timeouts {
    fn turn(self) -> Duration {
        Duration::from_secs(self.turn)
    }

    fn overview(self) -> Duration {
        Duration::from_secs(self.overview)
    }
}

struct Harness {
    profile: Profile,
    command: String,
    model: Option<String>,
    effort: Option<String>,
    api: Option<ApiAccess>,
}

impl Harness {
    fn label(&self) -> String {
        self.profile.id.replace(':', "-")
    }

    fn launch(&self, cwd: &Path, scratch: &Path) -> Launch {
        Launch {
            kind: self.profile.kind,
            command: self.command.clone(),
            cwd: cwd.to_path_buf(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            resume: None,
            history: false,
            instructions: String::new(),
            scratch: scratch.to_path_buf(),
            api: self.api.clone(),
        }
    }
}

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

fn config() -> Option<Config> {
    let path = std::env::var_os(CONFIG_VAR)
        .map(PathBuf::from)
        .unwrap_or_else(|| app_dir(dirs::config_dir()).join(CONFIG_FILE));
    let text = std::fs::read_to_string(&path).ok()?;
    match serde_json::from_str(&text) {
        Ok(config) => Some(config),
        Err(err) => panic!("{}: {err}", path.display()),
    }
}

fn app_settings() -> Settings {
    let dir = app_dir(dirs::config_dir());
    secret_store::init(&dir);
    std::fs::read_to_string(dir.join("settings.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn harnesses(config: &Config, settings: &Settings, case: &str) -> Vec<Harness> {
    let mut agents = settings.agent.clone();
    let wanted: Vec<&HarnessEntry> = config
        .harnesses
        .iter()
        .filter(|entry| match case {
            CUSTOM_CASE => entry
                .profile
                .starts_with(crate::agent_profiles::CUSTOM_PREFIX),
            _ => entry.profile == case,
        })
        .collect();
    for entry in &wanted {
        if let (Some(name), Some(command)) = (
            entry
                .profile
                .strip_prefix(crate::agent_profiles::CUSTOM_PREFIX),
            entry.command.as_deref(),
        ) && agents.profile(&entry.profile).is_none()
        {
            agents.custom.push(CustomAgent {
                name: name.to_owned(),
                command: command.to_owned(),
            });
        }
    }
    wanted
        .into_iter()
        .map(|entry| {
            let profile = agents
                .profile(&entry.profile)
                .unwrap_or_else(|| panic!("{}: no such nitpick profile", entry.profile));
            let api = (profile.kind == HarnessKind::Api).then(|| ApiAccess {
                key: entry
                    .key
                    .clone()
                    .unwrap_or_else(|| agents.api_key.trim().to_owned()),
                store: run_dir()
                    .join(profile.id.replace(':', "-"))
                    .join("sessions"),
            });
            Harness {
                command: entry
                    .command
                    .clone()
                    .unwrap_or_else(|| agents.command(&profile)),
                model: entry.model.clone().or_else(|| agents.model(&profile)),
                effort: entry.effort.clone().or_else(|| agents.effort(&profile)),
                api,
                profile,
            }
        })
        .collect()
}

fn run_dir() -> &'static Path {
    RUN_DIR.get_or_init(|| {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|time| time.as_secs())
            .unwrap_or_default();
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/live")
            .join(stamp.to_string())
    })
}

fn marker() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| time.subsec_nanos())
        .unwrap_or_default();
    1000 + nanos % 9000
}

fn block_on<F: std::future::Future>(future: F) -> F::Output {
    net_runtime::handle().block_on(future)
}

fn shut(session: Session) {
    block_on(session.shutdown());
}

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=Live", "-c", "user.email=live@example.com"])
        .args(args)
        .current_dir(dir)
        .output()
        .map(|output| output.status.success());
    assert!(matches!(status, Ok(true)), "git {args:?} failed");
}

fn sandbox_repo(subject: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a temp folder");
    git(dir.path(), &["init", "-q"]);
    std::fs::write(dir.path().join("README.md"), "live check\n").expect("a file");
    git(dir.path(), &["add", "."]);
    git(dir.path(), &["commit", "-q", "-m", subject]);
    dir
}

#[derive(Default)]
struct Turn {
    events: Vec<(Duration, Event)>,
    text: String,
    outcome: Option<Outcome>,
    exited: Option<Option<String>>,
    first_text: Option<Duration>,
    took: Duration,
}

impl Turn {
    fn completed(&self) -> bool {
        self.outcome == Some(Outcome::Completed)
    }

    fn session(&self) -> Option<&str> {
        self.events.iter().find_map(|(_, event)| match event {
            Event::Session { id } => Some(id.as_str()),
            _ => None,
        })
    }

    fn history(&self) -> Option<&[Entry]> {
        self.events.iter().find_map(|(_, event)| match event {
            Event::History(entries) => Some(entries.as_slice()),
            _ => None,
        })
    }

    fn position(&self, wanted: impl Fn(&Event) -> bool) -> Option<usize> {
        self.events.iter().position(|(_, event)| wanted(event))
    }

    fn tools(&self) -> usize {
        self.events
            .iter()
            .filter(|(_, event)| matches!(event, Event::ToolStarted { .. }))
            .count()
    }

    fn failure(&self) -> Option<FailureKind> {
        match &self.outcome {
            Some(Outcome::Failed(failure)) => Some(failure.kind),
            _ => None,
        }
    }

    fn describe(&self) -> String {
        match (&self.outcome, &self.exited) {
            (Some(outcome), _) => format!("{outcome:?}"),
            (None, Some(reason)) => format!("exited: {reason:?}"),
            (None, None) => "no end within the limit".to_owned(),
        }
    }
}

fn collect(
    events: &flume::Receiver<Event>,
    limit: Duration,
    mut on_event: impl FnMut(&Event),
    stop: impl Fn(&Event) -> bool,
) -> Turn {
    let started = Instant::now();
    let mut turn = Turn::default();
    while let Some(left) = limit.checked_sub(started.elapsed()) {
        let Ok(event) = events.recv_timeout(left) else {
            break;
        };
        let at = started.elapsed();
        on_event(&event);
        match &event {
            Event::Text(text) => {
                turn.first_text.get_or_insert(at);
                turn.text.push_str(text);
            }
            Event::TurnFinished(outcome) => turn.outcome = Some(outcome.clone()),
            Event::Exited(reason) => turn.exited = Some(reason.clone()),
            _ => {}
        }
        let done = stop(&event) || matches!(event, Event::TurnFinished(_) | Event::Exited(_));
        turn.events.push((at, event));
        if done {
            break;
        }
    }
    turn.took = started.elapsed();
    turn
}

fn turn(events: &flume::Receiver<Event>, limit: Duration) -> Turn {
    collect(events, limit, |_| {}, |_| false)
}

fn ask(session: &Session, events: &flume::Receiver<Event>, text: &str, limit: Duration) -> Turn {
    session.prompt(text.to_owned());
    let asked = turn(events, limit);
    if asked.outcome.is_none() && asked.exited.is_none() {
        session.interrupt();
        let _ = turn(events, STOP_WAIT);
    }
    asked
}

#[derive(Clone, PartialEq, Eq)]
enum Status {
    Pass,
    Fail(String),
    Skip(String),
}

struct Row {
    check: &'static str,
    status: Status,
    notes: Vec<String>,
}

struct Report {
    label: String,
    rows: Vec<Row>,
}

type Check = Result<Vec<String>, String>;

impl Report {
    fn new(harness: &Harness) -> Self {
        Self {
            label: harness.label(),
            rows: Vec::new(),
        }
    }

    fn record(&mut self, check: &'static str, result: Check) {
        let (status, notes) = match result {
            Ok(notes) => (Status::Pass, notes),
            Err(failure) => (Status::Fail(failure), Vec::new()),
        };
        self.rows.push(Row {
            check,
            status,
            notes,
        });
    }

    fn skip(&mut self, check: &'static str, reason: &str) {
        self.rows.push(Row {
            check,
            status: Status::Skip(reason.to_owned()),
            notes: Vec::new(),
        });
    }

    fn transcript(&self, check: &str, prompt: &str, turn: &Turn) {
        let mut text = format!(
            "# {} / {check}\n\n## Prompt\n\n{prompt}\n\n## Events\n\n",
            self.label
        );
        for (at, event) in &turn.events {
            match event {
                Event::Text(_) | Event::Thinking(_) => {}
                event => {
                    let _ = writeln!(text, "- {:>7.1}s {event:?}", at.as_secs_f32());
                }
            }
        }
        let _ = write!(
            text,
            "\n## Answer ({:.1}s, {})\n\n{}\n",
            turn.took.as_secs_f32(),
            turn.describe(),
            turn.text
        );
        let dir = run_dir().join(&self.label);
        if std::fs::create_dir_all(&dir).is_ok() {
            let _ = std::fs::write(dir.join(format!("{check}.md")), text);
        }
    }

    fn summary(&self, section: &str) -> String {
        let mut text = format!(
            "## {} · {section}\n\n| check | result | notes |\n|---|---|---|\n",
            self.label
        );
        for row in &self.rows {
            let result = match &row.status {
                Status::Pass => "pass".to_owned(),
                Status::Fail(failure) => format!("**FAIL** {failure}"),
                Status::Skip(reason) => format!("skipped: {reason}"),
            };
            let _ = writeln!(
                text,
                "| {} | {} | {} |",
                row.check,
                result.replace('|', "/").replace('\n', " "),
                row.notes.join("; ").replace('|', "/").replace('\n', " ")
            );
        }
        text
    }

    fn finish(self, section: &str) -> Vec<String> {
        let summary = self.summary(section);
        let path = run_dir().join("summary.md");
        if std::fs::create_dir_all(run_dir()).is_ok() {
            let previous = std::fs::read_to_string(&path).unwrap_or_default();
            let _ = std::fs::write(&path, format!("{previous}{summary}\n"));
        }
        self.rows
            .into_iter()
            .filter_map(|row| match row.status {
                Status::Fail(failure) => Some(format!("{} {}: {failure}", self.label, row.check)),
                _ => None,
            })
            .collect()
    }
}

fn note_skipped(case: &str, section: &str, reason: &str) {
    let path = run_dir().join("summary.md");
    if std::fs::create_dir_all(run_dir()).is_ok() {
        let previous = std::fs::read_to_string(&path).unwrap_or_default();
        let _ = std::fs::write(
            &path,
            format!("{previous}## {case} · {section}\n\nskipped: {reason}\n\n"),
        );
    }
}

fn assert_clean(failures: &[String]) {
    assert!(
        failures.is_empty(),
        "live checks failed (report: {}):\n{}",
        run_dir().display(),
        failures.join("\n")
    );
}

#[cfg(unix)]
fn process_gone(pid: u32) -> bool {
    let alive = |target: String| {
        Command::new("kill")
            .args(["-0", "--", &target])
            .output()
            .is_ok_and(|output| output.status.success())
    };
    !alive(pid.to_string()) && !alive(format!("-{pid}"))
}
