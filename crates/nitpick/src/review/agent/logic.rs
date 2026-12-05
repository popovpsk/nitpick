use std::collections::{HashMap, HashSet};

use ::agent::brief::{self, Brief, Thread};
use ::agent::shown::{ShownKind, shown};
use ::agent::{Entry, EntryRole, Event, Failure, FailureKind, Outcome, prompt};
use app_db::AgentSession;
use review_core::overview;
use ui_resources::i18n::Strings;

use super::messages::{Kind, Role};
use crate::agent_profiles::LoginHint;

pub(super) const MAX_MESSAGE_CHARS: usize = 500;
pub(super) const MAX_BATCH: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum OverviewState {
    None,
    Current,
    Outdated { stored: String },
}

pub(super) fn overview_state(
    stored: Option<&str>,
    window: Option<&str>,
    head: &str,
) -> OverviewState {
    match stored.or(window) {
        None => OverviewState::None,
        Some(stored) if stored == head => OverviewState::Current,
        Some(stored) => OverviewState::Outdated {
            stored: stored.to_owned(),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LoadAction {
    Nothing,
    Overview,
    Update,
}

pub(super) fn load_action(
    state: &OverviewState,
    auto: bool,
    local: bool,
    resumable: bool,
) -> LoadAction {
    match state {
        OverviewState::None | OverviewState::Outdated { .. } if resumable => LoadAction::Nothing,
        OverviewState::None if auto => LoadAction::Overview,
        OverviewState::Outdated { .. } if auto && !local => LoadAction::Update,
        _ => LoadAction::Nothing,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OverviewCandidate {
    pub head: String,
    pub text: String,
    pub no_blocks: bool,
    pub assistant: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Request {
    Overview,
    Update {
        old_head: String,
        previous: Option<String>,
        delta: Vec<brief::File>,
    },
    Review {
        prompt: String,
        candidate: OverviewCandidate,
    },
    Chat {
        prompt: String,
    },
}

impl Request {
    pub(super) fn kind(&self) -> Kind {
        match self {
            Request::Overview | Request::Update { .. } | Request::Review { .. } => Kind::Overview,
            Request::Chat { .. } => Kind::Chat,
        }
    }

    pub(super) fn for_overview_button(state: &OverviewState, previous: Option<&str>) -> Request {
        match state {
            OverviewState::Outdated { stored } => Request::Update {
                old_head: stored.clone(),
                previous: previous.map(str::to_owned),
                delta: Vec::new(),
            },
            _ => Request::Overview,
        }
    }
}

pub(super) fn compose(
    request: &Request,
    brief: &Brief,
    local: bool,
    head: &str,
    brief_included: bool,
    seen: &HashMap<String, u64>,
    moved_from: Option<&str>,
) -> String {
    match request {
        Request::Overview => prompt::with_brief(brief, &prompt::overview_task(no_blocks(brief))),
        Request::Update {
            old_head,
            previous,
            delta,
        } => {
            let previous = previous.as_deref();
            let task = if local {
                prompt::local_update_task(previous, no_blocks(brief))
            } else {
                prompt::update_task(old_head, head, previous, delta, no_blocks(brief))
            };
            prompt::with_brief(brief, &task)
        }
        Request::Review { prompt, .. } => prompt.clone(),
        Request::Chat { prompt: text } => compose_chat(
            brief,
            text,
            brief_included,
            seen,
            moved_from.map(|old| (old, head)),
        ),
    }
}

pub(super) fn compose_chat(
    brief: &Brief,
    text: &str,
    brief_included: bool,
    seen: &HashMap<String, u64>,
    moved: Option<(&str, &str)>,
) -> String {
    if brief_included {
        return match moved {
            Some((old, new)) => prompt::with_brief(brief, &prompt::head_moved(old, new, text)),
            None => prompt::with_brief(brief, text),
        };
    }
    let changed = unseen_threads(brief, seen);
    prompt::with_new_comments(&changed, text)
}

pub(super) fn no_blocks(brief: &Brief) -> bool {
    let hidden: HashSet<&str> = brief.hidden.iter().map(String::as_str).collect();
    overview::fits_one_block(
        brief
            .files
            .iter()
            .filter(|file| {
                file.status != brief::Status::Deleted && !hidden.contains(file.path.as_str())
            })
            .map(|file| file.added.unwrap_or(0) + file.removed.unwrap_or(0)),
    )
}

pub(super) fn written_blocks(
    text: &str,
    no_blocks: bool,
    format: &overview::Format,
) -> Option<(bool, usize)> {
    let parsed = overview::parse(text, format, true)?;
    Some((!no_blocks && parsed.has_blocks(), parsed.blocks.len()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ReviewResolution {
    KeepFirst,
    UseRevised {
        text: String,
        blocks: bool,
        count: usize,
    },
}

pub(super) fn resolve_review(
    reply: &str,
    completed: bool,
    no_blocks: bool,
    format: &overview::Format,
) -> ReviewResolution {
    if !completed || overview::is_ok(reply) {
        return ReviewResolution::KeepFirst;
    }
    match written_blocks(reply, no_blocks, format) {
        Some((blocks, count)) => ReviewResolution::UseRevised {
            text: reply.to_owned(),
            blocks,
            count,
        },
        None => ReviewResolution::KeepFirst,
    }
}

pub(super) fn unseen_threads(brief: &Brief, seen: &HashMap<String, u64>) -> Vec<Thread> {
    brief::changed_since(&brief.threads, seen)
        .into_iter()
        .cloned()
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Problem {
    NotLoggedIn,
    UsageLimit,
    ContextTooLong,
    ModelNotFound,
    Other(String),
}

pub(super) fn classify(failure: &Failure) -> Problem {
    match failure.kind {
        FailureKind::NotLoggedIn => Problem::NotLoggedIn,
        FailureKind::UsageLimit => Problem::UsageLimit,
        FailureKind::ContextTooLong => Problem::ContextTooLong,
        FailureKind::ModelNotFound => Problem::ModelNotFound,
        FailureKind::SessionLost | FailureKind::Other => Problem::Other(failure.message.clone()),
    }
}

pub(super) fn problem_text(problem: &Problem, login: Option<LoginHint>, s: &Strings) -> String {
    match problem {
        Problem::NotLoggedIn => match login {
            Some(LoginHint::Command(command)) => s.assistant_login_command(command),
            Some(LoginHint::EnvVar(name)) => s.assistant_login_env(name),
            Some(LoginHint::ApiKey) => s.assistant_login_api_key.to_string(),
            None => s.assistant_login_generic.to_string(),
        },
        Problem::UsageLimit => s.assistant_usage_limit.to_string(),
        Problem::ContextTooLong => s.assistant_context_too_long.to_string(),
        Problem::ModelNotFound => s.assistant_model_not_found.to_string(),
        Problem::Other(message) => {
            let detail = limit_text(message);
            if detail.is_empty() {
                s.assistant_failed_plain.to_string()
            } else {
                s.assistant_failed(&detail)
            }
        }
    }
}

pub(super) fn exit_text(reason: Option<&str>, s: &Strings) -> String {
    let detail = reason.map(limit_text).unwrap_or_default();
    if detail.is_empty() {
        s.assistant_exited_plain.to_string()
    } else {
        s.assistant_exited(&detail)
    }
}

pub(super) fn limit_text(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(MAX_MESSAGE_CHARS) {
        None => text.to_owned(),
        Some((cut, _)) => format!("{}\u{2026}", text[..cut].trim_end()),
    }
}

pub(super) fn coalesce(events: Vec<Event>) -> Vec<Event> {
    let mut out: Vec<Event> = Vec::with_capacity(events.len());
    for event in events {
        match (out.last_mut(), event) {
            (Some(Event::Text(last)), Event::Text(next)) => last.push_str(&next),
            (Some(Event::Thinking(last)), Event::Thinking(next)) => last.push_str(&next),
            (_, event) => out.push(event),
        }
    }
    out
}

pub(super) fn is_frame_paced(event: &Event) -> bool {
    matches!(event, Event::Text(_) | Event::Thinking(_))
}

pub(super) fn answered(outcome: &Outcome) -> bool {
    match outcome {
        Outcome::Completed | Outcome::Interrupted => true,
        Outcome::Cancelled | Outcome::Failed(_) => false,
    }
}

pub(super) fn auto_attempted_after(
    current: Option<&str>,
    kind: Kind,
    turn_head: &str,
    outcome: &Outcome,
) -> Option<String> {
    let stopped_overview = matches!(outcome, Outcome::Cancelled) && kind == Kind::Overview;
    if stopped_overview {
        Some(turn_head.to_owned())
    } else {
        current.map(str::to_owned)
    }
}

pub(super) fn must_start(live: bool, started_now: bool) -> bool {
    !live && !started_now
}

pub(super) fn brief_delivered(was: bool, carried: bool, outcome: &Outcome) -> bool {
    was || (carried && answered(outcome))
}

pub(super) fn goes_out_at_once(chat: bool, live_brief_delivered: Option<bool>) -> bool {
    chat && live_brief_delivered == Some(true)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Resume {
    pub id: String,
    pub brief_delivered: bool,
    pub brief_head: String,
    pub instructions: String,
}

pub(super) fn resumed_brief(resume: Option<&Resume>, head: &str) -> (bool, Option<String>) {
    let Some(resume) = resume else {
        return (false, None);
    };
    let current = resume.brief_delivered && resume.brief_head == head;
    let moved = (resume.brief_delivered && !current && !resume.brief_head.is_empty())
        .then(|| resume.brief_head.clone());
    (current, moved)
}

pub(super) fn hand_over<T>(slot: &mut Option<T>, current: u64, started_for: u64, value: T) -> bool {
    if current != started_for {
        return false;
    }
    *slot = Some(value);
    true
}

pub(super) fn clearable(stored: Option<&AgentSession>, owner: u64) -> Option<String> {
    stored
        .filter(|session| !super::claims::is_held_by_other(&session.id, owner))
        .map(|session| session.id.clone())
}

pub(super) fn adopt<C>(
    stored: Option<AgentSession>,
    claim: impl FnOnce(&str) -> Option<C>,
) -> Option<(Resume, C)> {
    let stored = stored?;
    let claim = claim(&stored.id)?;
    Some((
        Resume {
            id: stored.id,
            brief_delivered: stored.brief_delivered,
            brief_head: stored.brief_head,
            instructions: stored.instructions,
        },
        claim,
    ))
}

pub(super) fn instructions_due(resume: Option<&Resume>, current: &str) -> bool {
    resume.is_some_and(|resume| resume.instructions != current)
}

pub(super) fn with_updated_instructions(due: Option<&str>, text: String) -> String {
    match due {
        Some(instructions) => prompt::updated_instructions(instructions, &text),
        None => text,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Launching {
    pub profile: String,
    pub command: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub instructions: String,
    pub format: overview::Format,
}

impl Launching {
    pub(super) fn new(
        profile: &str,
        command: &str,
        model: Option<&str>,
        effort: Option<&str>,
        instructions: &str,
        format: &overview::Format,
    ) -> Self {
        Self {
            format: format.prompted(),
            profile: profile.trim().to_owned(),
            command: command.trim().to_owned(),
            model: model
                .map(str::trim)
                .filter(|model| !model.is_empty())
                .map(str::to_owned),
            effort: effort
                .map(str::trim)
                .filter(|effort| !effort.is_empty())
                .map(str::to_owned),
            instructions: instructions.trim().to_owned(),
        }
    }
}

pub(super) fn only_model_or_effort_changed(before: &Launching, after: &Launching) -> bool {
    before.profile == after.profile
        && before.command == after.command
        && before.instructions == after.instructions
        && before.format == after.format
        && (before.model != after.model || before.effort != after.effort)
}

pub(super) fn settings_notice(used: bool, has_messages: bool, last_is_notice: bool) -> bool {
    used && has_messages && !last_is_notice
}

pub(super) struct Guard<T> {
    value: Option<T>,
    dispose: fn(T),
}

impl<T> Guard<T> {
    pub(super) fn new(value: T, dispose: fn(T)) -> Self {
        Self {
            value: Some(value),
            dispose,
        }
    }

    pub(super) fn take(&mut self) -> Option<T> {
        self.value.take()
    }
}

impl<T> Drop for Guard<T> {
    fn drop(&mut self) {
        if let Some(value) = self.value.take() {
            (self.dispose)(value);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Restored {
    pub role: Role,
    pub kind: Kind,
    pub head: String,
    pub text: String,
    pub blocks: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ExpectedAnswer {
    Chat,
    Overview,
    Review,
}

pub(super) fn restored(entries: &[Entry], fallback_head: &str) -> Vec<Restored> {
    let mut out: Vec<Restored> = Vec::new();
    let mut head = fallback_head.to_owned();
    let mut expected = ExpectedAnswer::Chat;
    for entry in entries {
        match entry.role {
            EntryRole::User => {
                let decoded = shown(&entry.text);
                if let Some(brief_head) = decoded.head {
                    head = brief_head;
                }
                expected = match decoded.kind {
                    ShownKind::Overview | ShownKind::Update => ExpectedAnswer::Overview,
                    ShownKind::Review => ExpectedAnswer::Review,
                    ShownKind::Chat => ExpectedAnswer::Chat,
                };
                if decoded.kind == ShownKind::Chat && !decoded.text.trim().is_empty() {
                    out.push(Restored {
                        role: Role::User,
                        kind: Kind::Chat,
                        head: head.clone(),
                        text: decoded.text,
                        blocks: None,
                    });
                }
            }
            EntryRole::Assistant => {
                if entry.text.trim().is_empty() {
                    continue;
                }
                match expected {
                    ExpectedAnswer::Review => {
                        if overview::is_ok(&entry.text) {
                            continue;
                        }
                        if let Some((_, count)) =
                            written_blocks(&entry.text, false, &overview::Format::default())
                        {
                            if let Some(last) = out.last_mut().filter(|row| {
                                row.role == Role::Assistant && row.kind == Kind::Overview
                            }) {
                                last.text = entry.text.clone();
                                last.blocks = Some(count);
                            } else {
                                out.push(Restored {
                                    role: Role::Assistant,
                                    kind: Kind::Overview,
                                    head: head.clone(),
                                    text: entry.text.clone(),
                                    blocks: Some(count),
                                });
                            }
                        }
                    }
                    ExpectedAnswer::Overview => {
                        let blocks =
                            written_blocks(&entry.text, false, &overview::Format::default())
                                .map(|(_, count)| count);
                        out.push(Restored {
                            role: Role::Assistant,
                            kind: Kind::Overview,
                            head: head.clone(),
                            text: entry.text.clone(),
                            blocks,
                        });
                    }
                    ExpectedAnswer::Chat => {
                        out.push(Restored {
                            role: Role::Assistant,
                            kind: Kind::Chat,
                            head: head.clone(),
                            text: entry.text.clone(),
                            blocks: None,
                        });
                    }
                }
            }
        }
    }
    out
}
