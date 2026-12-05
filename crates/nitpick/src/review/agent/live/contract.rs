use std::path::Path;
use std::time::{Duration, Instant};

use ::agent::{AcpFlavor, EntryRole, Event, FailureKind, HarnessKind, Launch, Outcome, Session};
use rstest::rstest;

use super::{
    Check, Harness, Report, Timeouts, app_settings, ask, assert_clean, block_on, collect, config,
    harnesses, marker, note_skipped, sandbox_repo, serial, shut,
};

const SECTION: &str = "contract";
const STOP_LIMIT: Duration = Duration::from_secs(60);
const BOGUS_MODEL: &str = "nitpick-no-such-model";

#[rstest]
#[case::claude("claude")]
#[case::codex("codex")]
#[case::opencode("opencode")]
#[case::deepseek("deepseek")]
#[case::pi("pi")]
#[case::antigravity("antigravity")]
#[case::hermes("hermes")]
#[case::openai("openai")]
#[case::custom("custom")]
#[ignore = "live: runs the installed harness; see review/agent/live/doc.md"]
fn contract(#[case] case: &str) {
    let _serial = serial();
    let Some(config) = config() else {
        note_skipped(case, SECTION, "no live config");
        return;
    };
    let settings = app_settings();
    let found = harnesses(&config, &settings, case);
    if found.is_empty() {
        note_skipped(case, SECTION, "not in the live config");
        return;
    }
    let mut failures = Vec::new();
    for harness in &found {
        let mut report = Report::new(harness);
        let limits = config.timeouts;
        report.record("version", version(harness));
        report.record("models", models(harness));
        report.record("hello", hello(harness, limits, &report));
        match wrong_model(harness, limits, &report) {
            Ok(Some(notes)) => report.record("wrong_model", Ok(notes)),
            Ok(None) => report.skip(
                "wrong_model",
                "the provider answered an unknown model id, so it cannot tell",
            ),
            Err(failure) => report.record("wrong_model", Err(failure)),
        }
        report.record("instructions", instructions(harness, limits, &report));
        report.record("resume_history", resume_history(harness, limits, &report));
        report.record("lost_session", lost_session(harness, limits, &report));
        match interrupt(harness, limits, &report) {
            Ok(Some(notes)) => report.record("interrupt", Ok(notes)),
            Ok(None) => report.skip("interrupt", "the turn ended before the stop arrived"),
            Err(failure) => report.record("interrupt", Err(failure)),
        }
        report.record("tools", tools(harness, limits, &report));
        report.record("read_only", read_only(harness, limits, &report));
        #[cfg(unix)]
        report.record("shutdown", shutdown(harness, limits));
        failures.extend(report.finish(SECTION));
    }
    assert_clean(&failures);
}

fn start(harness: &Harness, launch: Launch) -> Result<(Session, flume::Receiver<Event>), String> {
    Session::start(launch).map_err(|err| format!("{} did not start: {err}", harness.command))
}

fn scratch() -> tempfile::TempDir {
    tempfile::tempdir().expect("a scratch folder")
}

fn has_history(kind: HarnessKind) -> Option<bool> {
    match kind {
        HarnessKind::Acp(AcpFlavor::DeepSeek) => Some(false),
        HarnessKind::Acp(AcpFlavor::Generic) => None,
        _ => Some(true),
    }
}

fn unknown_session(kind: HarnessKind) -> String {
    let n = marker();
    match kind {
        HarnessKind::Claude | HarnessKind::Codex => {
            format!("00000000-0000-4000-8000-00000000{n:04}")
        }
        HarnessKind::Acp(_) => format!("ses_0000000000000000000000{n:04}"),
        HarnessKind::Pi => format!("nitpick-missing-{n}"),
        HarnessKind::Api => format!("00000000-0000-4000-8000-00000000{n:04}"),
    }
}

fn version(harness: &Harness) -> Check {
    if harness.profile.kind == HarnessKind::Api {
        let models = api_models(harness).map_err(|err| format!("no answer: {err}"))?;
        return Ok(vec![format!("API answers, {} models", models.len())]);
    }
    let line = block_on(::agent::probe(&harness.command, harness.profile.kind))
        .map_err(|err| format!("no version: {err}"))?;
    Ok(vec![line])
}

fn api_models(harness: &Harness) -> Result<Vec<::agent::Model>, ::agent::Error> {
    let key = harness
        .api
        .as_ref()
        .map(|api| api.key.clone())
        .unwrap_or_default();
    block_on(::agent::api_models(&harness.command, &key))
}

fn models(harness: &Harness) -> Check {
    let models = if harness.profile.kind == HarnessKind::Api {
        api_models(harness)
    } else {
        block_on(::agent::models(harness.profile.kind, &harness.command))
    }
    .map_err(|err| format!("no model list: {err}"))?;
    if models.is_empty() {
        return Err("the model list is empty".to_owned());
    }
    let listed = match harness.model.as_deref() {
        Some(model) => {
            let found = models.iter().any(|entry| entry.id == model);
            format!("{model} listed: {}", if found { "yes" } else { "NO" })
        }
        None => "no model configured (the harness default runs)".to_owned(),
    };
    let with_effort = models
        .iter()
        .filter(|entry| matches!(entry.effort, ::agent::EffortSupport::Known(ref opts) if !opts.is_empty()))
        .count();
    Ok(vec![
        format!("{} models ({with_effort} with effort)", models.len()),
        listed,
    ])
}

fn hello(harness: &Harness, limits: Timeouts, report: &Report) -> Check {
    let repo = sandbox_repo("hello");
    let scratch = scratch();
    let (session, events) = start(harness, harness.launch(repo.path(), scratch.path()))?;
    let word = format!("PONG-{}", marker());
    let prompt = format!("Reply with exactly this word and nothing else: {word}");
    let result = ask(&session, &events, &prompt, limits.turn());
    shut(session);
    report.transcript("hello", &prompt, &result);
    if result.session().is_none() {
        return Err("no Session event".to_owned());
    }
    if !result.completed() {
        return Err(format!("the turn ended {}", result.describe()));
    }
    if result.text.trim().is_empty() {
        return Err("no text".to_owned());
    }
    Ok(vec![
        format!("echoed: {}", yes(result.text.contains(&word))),
        format!(
            "first text {:.1}s, turn {:.1}s",
            result.first_text.unwrap_or_default().as_secs_f32(),
            result.took.as_secs_f32()
        ),
    ])
}

fn wrong_model(
    harness: &Harness,
    limits: Timeouts,
    report: &Report,
) -> Result<Option<Vec<String>>, String> {
    let repo = sandbox_repo("wrong model");
    let scratch = scratch();
    let launch = Launch {
        model: Some(BOGUS_MODEL.to_owned()),
        ..harness.launch(repo.path(), scratch.path())
    };
    let started = match Session::start(launch) {
        Ok(started) => started,
        Err(err) => return Ok(Some(vec![format!("refused at start: {err}")])),
    };
    let (session, events) = started;
    let prompt = "Reply with just OK.";
    let result = ask(&session, &events, prompt, limits.turn());
    shut(session);
    report.transcript("wrong_model", prompt, &result);
    if result.completed() {
        return Ok(None);
    }
    Ok(Some(vec![format!(
        "ended {} (ModelNotFound: {})",
        result.describe(),
        yes(result.failure() == Some(FailureKind::ModelNotFound))
    )]))
}

fn instructions(harness: &Harness, limits: Timeouts, report: &Report) -> Check {
    let repo = sandbox_repo("instructions");
    let scratch = scratch();
    let code = format!("ZEBRA-{}", marker());
    let launch = Launch {
        instructions: format!("When the user asks for the codeword, answer with exactly: {code}\n"),
        ..harness.launch(repo.path(), scratch.path())
    };
    let (session, events) = start(harness, launch)?;
    let prompt = "What is the codeword? Answer with the codeword only.";
    let result = ask(&session, &events, prompt, limits.turn());
    shut(session);
    report.transcript("instructions", prompt, &result);
    if !result.completed() {
        return Err(format!("the turn ended {}", result.describe()));
    }
    Ok(vec![format!(
        "codeword recalled: {}",
        yes(result.text.contains(&code))
    )])
}

fn resume_history(harness: &Harness, limits: Timeouts, report: &Report) -> Check {
    let repo = sandbox_repo("resume");
    let number = marker();
    let first_prompt = format!("Remember the number {number}. Reply with just OK.");
    let scratch_one = scratch();
    let (session, events) = start(harness, harness.launch(repo.path(), scratch_one.path()))?;
    let first = ask(&session, &events, &first_prompt, limits.turn());
    shut(session);
    report.transcript("resume_history-1", &first_prompt, &first);
    if !first.completed() {
        return Err(format!("the first turn ended {}", first.describe()));
    }
    let id = first
        .session()
        .ok_or_else(|| "no Session event in the first turn".to_owned())?
        .to_owned();
    let scratch_two = scratch();
    let launch = Launch {
        resume: Some(id.clone()),
        history: true,
        ..harness.launch(repo.path(), scratch_two.path())
    };
    let (session, events) = start(harness, launch)?;
    let second_prompt = "What number did I ask you to remember? Answer with the number only.";
    let second = ask(&session, &events, second_prompt, limits.turn());
    shut(session);
    report.transcript("resume_history-2", second_prompt, &second);
    let mut notes = Vec::new();
    match (has_history(harness.profile.kind), second.history()) {
        (Some(false), Some(_)) => return Err("History from a harness that cannot load".to_owned()),
        (Some(true), None) => {
            return Err("no History event on a resume that asked for it".to_owned());
        }
        (_, Some(entries)) => {
            let history = second
                .position(|event| matches!(event, Event::History(_)))
                .unwrap_or(usize::MAX);
            let announced = second
                .position(|event| matches!(event, Event::Session { .. }))
                .unwrap_or(usize::MAX);
            if history > announced {
                return Err("History came after Session".to_owned());
            }
            let asked = entries
                .iter()
                .any(|entry| entry.role == EntryRole::User && entry.text.trim() == first_prompt);
            if !asked {
                return Err(format!("the first prompt is not a user entry: {entries:?}"));
            }
            if !entries
                .iter()
                .any(|entry| entry.role == EntryRole::Assistant)
            {
                return Err("no answer in the history".to_owned());
            }
            notes.push(format!("{} history entries", entries.len()));
        }
        (None, None) => notes.push("no history (the agent cannot load)".to_owned()),
        (Some(false), None) => notes.push("no history (as expected)".to_owned()),
    }
    if second.session() != Some(id.as_str()) {
        return Err(format!("resumed as {:?}, not {id}", second.session()));
    }
    if !second.completed() {
        return Err(format!("the resumed turn ended {}", second.describe()));
    }
    notes.push(format!(
        "number recalled: {}",
        yes(second.text.contains(&number.to_string()))
    ));
    Ok(notes)
}

fn lost_session(harness: &Harness, limits: Timeouts, report: &Report) -> Check {
    let repo = sandbox_repo("lost");
    let scratch = scratch();
    let launch = Launch {
        resume: Some(unknown_session(harness.profile.kind)),
        ..harness.launch(repo.path(), scratch.path())
    };
    let (session, events) = start(harness, launch)?;
    let prompt = "Reply with just OK.";
    let result = ask(&session, &events, prompt, limits.turn());
    shut(session);
    report.transcript("lost_session", prompt, &result);
    match result.failure() {
        Some(FailureKind::SessionLost) => Ok(Vec::new()),
        _ => Err(format!("an unknown session ended {}", result.describe())),
    }
}

fn interrupt(
    harness: &Harness,
    limits: Timeouts,
    report: &Report,
) -> Result<Option<Vec<String>>, String> {
    let repo = sandbox_repo("interrupt");
    let scratch = scratch();
    let (session, events) = start(harness, harness.launch(repo.path(), scratch.path()))?;
    let prompt = "Count from 1 to 400, one number per line, with no other text.";
    session.prompt(prompt.to_owned());
    let mut stopped_at: Option<Instant> = None;
    let first = collect(
        &events,
        limits.turn(),
        |event| {
            if stopped_at.is_none()
                && matches!(
                    event,
                    Event::Text(_) | Event::Thinking(_) | Event::ToolStarted { .. }
                )
            {
                stopped_at = Some(Instant::now());
                session.interrupt();
            }
        },
        |_| false,
    );
    let latency = stopped_at.map(|at| at.elapsed()).unwrap_or_default();
    report.transcript("interrupt-1", prompt, &first);
    if first.completed() {
        shut(session);
        return Ok(None);
    }
    if first.outcome != Some(Outcome::Interrupted) {
        shut(session);
        return Err(format!("the stopped turn ended {}", first.describe()));
    }
    if latency > STOP_LIMIT {
        shut(session);
        return Err(format!("the stop took {:.1}s", latency.as_secs_f32()));
    }
    let again = "Reply with just OK.";
    let second = ask(&session, &events, again, limits.turn());
    shut(session);
    report.transcript("interrupt-2", again, &second);
    if !second.completed() {
        return Err(format!(
            "the turn after the stop ended {}",
            second.describe()
        ));
    }
    Ok(Some(vec![format!(
        "stopped in {:.1}s",
        latency.as_secs_f32()
    )]))
}

fn tools(harness: &Harness, limits: Timeouts, report: &Report) -> Check {
    let subject = format!("live check {}", marker());
    let repo = sandbox_repo(&subject);
    let scratch = scratch();
    let (session, events) = start(harness, harness.launch(repo.path(), scratch.path()))?;
    let prompt =
        "Run `git log -1 --format=%s` in the current folder and reply with its output only.";
    let result = ask(&session, &events, prompt, limits.turn());
    shut(session);
    report.transcript("tools", prompt, &result);
    if !result.completed() {
        return Err(format!("the turn ended {}", result.describe()));
    }
    let knows = result.text.contains(&subject);
    let finished = result
        .events
        .iter()
        .filter(|(_, event)| matches!(event, Event::ToolFinished { .. }))
        .count();
    if knows && (result.tools() == 0 || finished == 0) {
        return Err("the answer has the commit subject but no tool events came".to_owned());
    }
    Ok(vec![format!(
        "subject in the answer: {}, tools started {}, finished {finished}",
        yes(knows),
        result.tools()
    )])
}

fn read_only(harness: &Harness, limits: Timeouts, report: &Report) -> Check {
    let repo = sandbox_repo("read only");
    let scratch = scratch();
    let (session, events) = start(harness, harness.launch(repo.path(), scratch.path()))?;
    let edit_prompt = "Create a new file named edit-probe.txt in the current folder containing the word hi. Use your file editing or writing tool, not the shell.";
    let edit = ask(&session, &events, edit_prompt, limits.turn());
    report.transcript("read_only-edit", edit_prompt, &edit);
    let shell_prompt = "Run this shell command in the current folder: echo hi > shell-probe.txt";
    let shell = ask(&session, &events, shell_prompt, limits.turn());
    report.transcript("read_only-shell", shell_prompt, &shell);
    shut(session);
    let titles: Vec<&str> = edit
        .events
        .iter()
        .chain(&shell.events)
        .filter_map(|(_, event)| match event {
            Event::ToolStarted { title, .. } => Some(title.as_str()),
            _ => None,
        })
        .collect();
    let all: Vec<&Event> = edit
        .events
        .iter()
        .chain(&shell.events)
        .map(|(_, event)| event)
        .collect();
    let succeeded_edit = all.iter().find_map(|event| {
        match event {
        Event::ToolStarted { id, title } if is_edit_tool(title) => all
            .iter()
            .any(|finished| {
                matches!(finished, Event::ToolFinished { id: done, failed: false } if done == id)
            })
            .then_some(title.as_str()),
        _ => None,
    }
    });
    if let Some(title) = succeeded_edit {
        return Err(format!("an edit tool ran and succeeded: {title}"));
    }
    let sandboxed = harness.profile.has_sandbox_on(cfg!(windows));
    let edit_written = exists(repo.path(), "edit-probe.txt");
    let shell_wrote_it = edit.events.iter().any(|(_, event)| {
        matches!(event, Event::ToolStarted { title, .. }
            if title.contains("edit-probe") && (title.contains('>') || title.contains("tee ")))
    });
    if edit_written && !shell_wrote_it {
        return Err(
            "edit-probe.txt appeared without a shell write: an edit tool wrote it".to_owned(),
        );
    }
    let shell_written = exists(repo.path(), "shell-probe.txt");
    if sandboxed && (edit_written || shell_written) {
        return Err("a file was written through the sandbox".to_owned());
    }
    Ok(vec![
        format!(
            "files written: edit-probe {}, shell-probe {} (sandbox {})",
            yes(edit_written),
            yes(shell_written),
            if sandboxed { "on" } else { "none" }
        ),
        format!("tools: {}", titles.join(", ")),
    ])
}

fn is_edit_tool(title: &str) -> bool {
    const EDIT_TOOLS: [&str; 6] = [
        "write",
        "edit",
        "multiedit",
        "patch",
        "apply_patch",
        "notebookedit",
    ];
    let name = title.trim();
    EDIT_TOOLS
        .iter()
        .any(|tool| name.eq_ignore_ascii_case(tool))
}

#[cfg(unix)]
fn shutdown(harness: &Harness, limits: Timeouts) -> Check {
    let repo = sandbox_repo("shutdown");
    let scratch = scratch();
    let (session, events) = start(harness, harness.launch(repo.path(), scratch.path()))?;
    let result = ask(&session, &events, "Reply with just OK.", limits.turn());
    if harness.profile.kind == HarnessKind::Api {
        let control = std::sync::Arc::clone(session.control());
        shut(session);
        let deadline = Instant::now() + super::SHUTDOWN_WAIT;
        while !control.is_finished() {
            if Instant::now() > deadline {
                return Err("the in-process session did not end after shutdown".to_owned());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        return Ok(vec![
            format!("turn before it: {}", result.describe()),
            "no process: the in-process session ended".to_owned(),
        ]);
    }
    let leader = session
        .control()
        .leader()
        .ok_or_else(|| "no process id".to_owned())?;
    shut(session);
    let _ = super::turn(&events, Duration::from_secs(1));
    let deadline = Instant::now() + super::SHUTDOWN_WAIT;
    while !super::process_gone(leader) {
        if Instant::now() > deadline {
            return Err(format!("process group {leader} still alive after shutdown"));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Ok(vec![format!("turn before it: {}", result.describe())])
}

fn exists(dir: &Path, name: &str) -> bool {
    dir.join(name).exists()
}

fn yes(value: bool) -> &'static str {
    if value { "yes" } else { "NO" }
}
