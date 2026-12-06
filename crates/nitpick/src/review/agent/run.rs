use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use ::agent::{Error, Event, Launch, Outcome, Session, brief, prompt};
use app_db::AgentSession;
use gpui::{App, AppContext as _, AsyncApp, Context, SharedString, Task, WeakEntity, Window};
use review_core::overview;

use super::claims::{self, Claim};
use super::context::{self, ReviewContext, Workdir};
use super::links;
use super::logic::{self, OverviewCandidate, OverviewState, Request, Resume, ReviewResolution};
use super::messages::{Kind, Message, Role};
use super::{Activity, AgentEvent, AgentPanel, Bound, Live, Lookup, Phase, Turn};
use crate::localization::{self, tr};
use crate::recent::now;
use crate::review::overview::StoredContext;
use crate::settings_store::{app_dir, settings};

const FLUSH: Duration = Duration::from_millis(16);
const SCRATCH_TTL: Duration = Duration::from_secs(24 * 60 * 60);

static SCRATCH_COUNTER: AtomicU64 = AtomicU64::new(0);

struct Parts {
    session: Session,
    receiver: flume::Receiver<Event>,
    resume: Option<Resume>,
    instructions: String,
    scratch: PathBuf,
}

type Started = logic::Guard<Parts>;

fn dispose_parts(parts: Parts) {
    retire(parts.session, parts.scratch, None);
}

pub(in crate::review) fn init(cx: &mut App) {
    ::agent::process::prewarm();
    if let Some(db) = crate::db::db(cx) {
        let pruned = db.prune_agent(now());
        let overviews = db.prune_overviews(now());
        cx.background_spawn(async move {
            if let Err(err) = pruned.await {
                log::debug!("assistant history: {err}");
            }
            if let Err(err) = overviews.await {
                log::debug!("stored overviews: {err}");
            }
        })
        .detach();
    }
    cx.background_spawn(async { sweep_scratch(&scratch_root()) })
        .detach();
}

fn scratch_root() -> PathBuf {
    app_dir(dirs::data_dir()).join("agent")
}

fn api_store() -> PathBuf {
    app_dir(dirs::data_dir()).join("assistant-api")
}

fn scratch_dir() -> PathBuf {
    let counter = SCRATCH_COUNTER.fetch_add(1, Ordering::Relaxed);
    scratch_root().join(format!("{:x}-{}-{counter}", now(), std::process::id()))
}

fn sweep_scratch(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let stale = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .is_some_and(|age| age > SCRATCH_TTL);
        if stale && let Err(err) = std::fs::remove_dir_all(entry.path()) {
            log::debug!("{}: {err}", entry.path().display());
        }
    }
}

pub(super) fn retire(session: Session, scratch: PathBuf, claim: Option<Claim>) {
    let done = session.shutdown();
    net_runtime::handle().spawn(async move {
        done.await;
        drop(session);
        drop(claim);
        let removed = net_runtime::unblock(move || std::fs::remove_dir_all(&scratch)).await;
        if let Err(err) = removed
            && err.kind() != std::io::ErrorKind::NotFound
        {
            log::debug!("assistant scratch folder: {err}");
        }
    });
}

async fn pump(
    this: WeakEntity<AgentPanel>,
    cx: &mut AsyncApp,
    receiver: flume::Receiver<Event>,
    generation: u64,
) {
    let mut closed = true;
    while let Ok(first) = receiver.recv_async().await {
        if logic::is_frame_paced(&first) {
            cx.background_executor().timer(FLUSH).await;
        }
        let mut batch = vec![first];
        while batch.len() < logic::MAX_BATCH
            && let Ok(next) = receiver.try_recv()
        {
            batch.push(next);
        }
        let batch = logic::coalesce(batch);
        let alive = this.update(cx, |this, cx| this.apply_events(generation, batch, cx));
        if !matches!(alive, Ok(true)) {
            closed = false;
            break;
        }
    }
    if closed {
        let _ = this.update(cx, |this, cx| {
            this.apply_events(generation, vec![Event::Exited(None)], cx)
        });
    }
}

impl AgentPanel {
    pub(in crate::review) fn set_review(
        &mut self,
        context: Rc<ReviewContext>,
        cx: &mut Context<Self>,
    ) {
        let same = self
            .context
            .as_ref()
            .is_some_and(|old| old.repo == context.repo && old.key == context.key);
        let head_changed = self
            .context
            .as_ref()
            .is_some_and(|old| old.head != context.head);
        let stored_changed = self
            .context
            .as_ref()
            .is_some_and(|old| old.stored != context.stored);
        if !same {
            self.end_process(cx);
            self.settings_used = false;
            self.settings_notice = None;
        }
        let settled = context.stored.is_some() && context.card.is_some();
        if settled && (stored_changed || self.written.is_some()) && !self.overview_running() {
            self.draft = None;
            self.written = None;
        }
        if stored_changed {
            self.forget_card_state();
        }
        self.context = Some(context);
        self.rebuild_card();
        if !same {
            self.reset_conversation(cx);
            self.apply_pending_settings(cx);
        } else if head_changed || stored_changed {
            self.evaluate(cx);
        }
        cx.notify();
    }

    fn retire_live(&mut self) {
        self.generation += 1;
        self.live = None;
    }

    pub(super) fn end_process(&mut self, cx: &mut Context<Self>) {
        self.operation += 1;
        self.starting = None;
        if std::mem::take(&mut self.restoring) && self.messages.is_empty() {
            self.resumable = true;
        }
        self._dispatch = Task::ready(());
        if let Some(turn) = self.turn.take() {
            if matches!(turn.request, Request::Review { .. }) {
                self.finish_review(&turn, false, false, cx);
            } else {
                self.finish_overview(&turn, false, cx);
                self.finish_assistant(turn.assistant, cx);
            }
        }
        self.retire_live();
        if self.phase != Phase::Idle {
            self.set_phase(Phase::Idle, cx);
        }
    }

    fn reset_conversation(&mut self, cx: &mut Context<Self>) {
        self.messages.clear();
        self.rows = 0;
        self.scroll.update(cx, |scroll, cx| scroll.reset(0, cx));
        self.loaded = false;
        self.overview = OverviewState::None;
        self.auto_attempted = None;
        self.stale = false;
        self.seen.clear();
        self.bound = None;
        self.resumable = false;
        self.settings_notice = None;
        self.draft = None;
        self.written = None;
        self.card_collapsed = false;
        self.card_hidden = false;
        self.forget_card_state();
        self.rebuild_card();
        self.load_stored(true, cx);
    }

    pub(super) fn load_stored(&mut self, evaluate: bool, cx: &mut Context<Self>) {
        self.load_generation += 1;
        let generation = self.load_generation;
        let Some(context) = self.context.clone() else {
            return;
        };
        let Some(db) = crate::db::db(cx) else {
            self.install_stored(generation, None, evaluate, cx);
            return;
        };
        let load = db.agent_session(&context.repo, &context.key, &self.profile.id);
        self._load = cx.spawn(async move |this, cx| {
            let stored = load.await.unwrap_or_else(|err| {
                log::warn!("loading the assistant's session: {err}");
                None
            });
            let _ = this.update(cx, |this, cx| {
                this.install_stored(generation, stored, evaluate, cx)
            });
        });
    }

    fn install_stored(
        &mut self,
        generation: u64,
        stored: Option<AgentSession>,
        evaluate: bool,
        cx: &mut Context<Self>,
    ) {
        if generation != self.load_generation {
            return;
        }
        self.resumable = self.bound.is_none()
            && stored
                .as_ref()
                .is_some_and(|stored| !claims::is_held(&stored.id));
        self.loaded = true;
        if evaluate {
            self.evaluate(cx);
        }
        self.maybe_restore(cx);
        cx.notify();
    }

    pub(super) fn maybe_restore(&mut self, cx: &mut Context<Self>) {
        let wanted = self.open
            && self.context.is_some()
            && self.resumable
            && self.loaded
            && self.messages.is_empty()
            && self.live.is_none()
            && !self.phase.is_busy()
            && self.lookup != Lookup::Missing
            && !self.command.trim().is_empty()
            && settings(cx).agent.enabled;
        if wanted {
            self.restoring = true;
            self.launch(None, false, cx);
        }
    }

    fn refresh_overview(&mut self) {
        let Some(context) = &self.context else {
            self.overview = OverviewState::None;
            return;
        };
        let latest = self
            .messages
            .iter()
            .rev()
            .find(|message| message.role == Role::Assistant && message.kind == Kind::Overview)
            .map(|message| message.head.as_str());
        let stored = self
            .written
            .as_ref()
            .or(context.stored.as_ref())
            .map(|stored| stored.head.as_str());
        self.overview = logic::overview_state(stored, latest, &context.head);
    }

    fn previous_overview(&self) -> Option<String> {
        if let Some(stored) = self
            .written
            .as_ref()
            .or_else(|| self.context.as_ref()?.stored.as_ref())
        {
            return Some(stored.text.clone());
        }
        self.messages
            .iter()
            .rev()
            .find(|message| {
                message.role == Role::Assistant
                    && message.kind == Kind::Overview
                    && message.marker.is_some()
            })
            .map(|message| message.text.clone())
    }

    fn evaluate(&mut self, cx: &mut Context<Self>) {
        self.refresh_overview();
        let Some(context) = self.context.clone() else {
            return;
        };
        if !self.loaded {
            return;
        }
        if self.phase.is_busy() {
            self.stale = true;
            return;
        }
        if self.auto_attempted.as_deref() == Some(context.head.as_str()) {
            return;
        }
        let agent = &settings(cx).agent;
        let auto = agent.enabled && agent.auto_overview;
        let resumable = self.resumable && self.messages.is_empty();
        let request = match logic::load_action(&self.overview, auto, context.local, resumable) {
            logic::LoadAction::Nothing => return,
            logic::LoadAction::Overview => Request::Overview,
            logic::LoadAction::Update => {
                Request::for_overview_button(&self.overview, self.previous_overview().as_deref())
            }
        };
        self.auto_attempted = Some(context.head.clone());
        if self.lookup != Lookup::Missing {
            self.dispatch(request, false, cx);
        }
    }

    pub(in crate::review) fn request_overview(&mut self, cx: &mut Context<Self>) {
        if !self.can_request_overview() {
            return;
        }
        let previous = self.previous_overview();
        let request = Request::for_overview_button(&self.overview, previous.as_deref());
        self.dispatch(request, false, cx);
    }

    pub(in crate::review) fn rebuild_overview(&mut self, cx: &mut Context<Self>) {
        if !self.can_request_overview() {
            return;
        }
        self.dispatch(Request::Overview, false, cx);
    }

    pub(super) fn submit_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_string();
        if text.is_empty() || !self.can_send() {
            return;
        }
        let question = links::compose_question(&text, &self.pending);
        self.pending.clear();
        self.input.update(cx, |input, cx| input.clean(window, cx));
        self.send_chat(question.shown, question.prompt, cx);
    }

    pub(super) fn send_chat(&mut self, shown: String, prompt: String, cx: &mut Context<Self>) {
        if !self.can_send() || shown.trim().is_empty() {
            return;
        }
        let Some(head) = self.context.as_ref().map(|context| context.head.clone()) else {
            return;
        };
        self.push_message(Role::User, Kind::Chat, head, shown, cx);
        self.dispatch(Request::Chat { prompt }, false, cx);
    }

    pub(in crate::review) fn interrupt(&mut self, cx: &mut Context<Self>) {
        match self.phase {
            Phase::Starting => {
                self.operation += 1;
                self._dispatch = Task::ready(());
                if std::mem::take(&mut self.restoring) {
                    self.retire_live();
                    if self.messages.is_empty() {
                        self.resumable = true;
                    }
                }
                if let Some((kind, head)) = self.starting.take() {
                    self.auto_attempted = logic::auto_attempted_after(
                        self.auto_attempted.as_deref(),
                        kind,
                        &head,
                        &Outcome::Cancelled,
                    );
                }
                self.set_phase(Phase::Idle, cx);
                self.after_turn(cx);
            }
            Phase::Running => {
                if let Some(live) = &self.live {
                    live.session.interrupt();
                }
            }
            _ => {}
        }
    }

    pub(super) fn clear_conversation(&mut self, cx: &mut Context<Self>) {
        self.end_process(cx);
        self.load_generation += 1;
        self.bound = None;
        self.resumable = false;
        if let Some(context) = self.context.clone()
            && let Some(db) = crate::db::db(cx)
        {
            let profiles: Vec<String> = settings(cx)
                .agent
                .profiles()
                .iter()
                .map(|profile| profile.id.clone())
                .collect();
            let (repo, key) = (context.repo.clone(), context.key.clone());
            let owner = self.owner;
            cx.background_spawn(async move {
                for profile in profiles {
                    let stored = db
                        .agent_session(&repo, &key, &profile)
                        .await
                        .unwrap_or_else(|err| {
                            log::warn!("loading the assistant's session: {err}");
                            None
                        });
                    let Some(id) = logic::clearable(stored.as_ref(), owner) else {
                        continue;
                    };
                    let cleared = db.clear_agent_session(&repo, &key, &profile, Some(&id));
                    if let Err(err) = cleared.await {
                        log::warn!("clearing the assistant's sessions: {err}");
                    }
                }
            })
            .detach();
            self.auto_attempted = Some(context.head.clone());
        }
        self.messages.clear();
        self.rows = 0;
        self.scroll.update(cx, |scroll, cx| scroll.reset(0, cx));
        self.overview = OverviewState::None;
        self.seen.clear();
        self.settings_notice = None;
        self.stale = false;
        self.draft = None;
        self.rebuild_card();
        self.refresh_overview();
        self.apply_pending_settings(cx);
        cx.notify();
    }

    fn dispatch(&mut self, request: Request, retried: bool, cx: &mut Context<Self>) {
        self.launch(Some(request), retried, cx);
    }

    fn launch(&mut self, request: Option<Request>, retried: bool, cx: &mut Context<Self>) {
        let Some(context) = self.context.clone() else {
            return;
        };
        self.operation += 1;
        self.settings_used = true;
        let operation = self.operation;
        let chat = matches!(request, Some(Request::Chat { .. }));
        let live_delivered = self.live.as_ref().map(|live| live.brief_delivered);
        if logic::goes_out_at_once(chat, live_delivered)
            && let Some(request) = request
        {
            self.send_now(request, retried, None, cx);
            return;
        }
        let history = request.is_none();
        let kind = self.profile.kind;
        let command = self.command.clone();
        let model = self.model.clone();
        let effort = self.effective_effort();
        let api = (kind == ::agent::HarnessKind::Api).then(|| ::agent::ApiAccess {
            key: self.api_key.clone(),
            store: api_store(),
        });
        let profile_id = self.profile.id.clone();
        let language = context::language_name(localization::resolve(cx));
        let user_instructions = self.instructions.clone();
        let format = self.format.clone();
        let owner = self.owner;
        let own = self.bound.as_ref().map(|bound| Resume {
            id: bound.claim.id().to_owned(),
            brief_delivered: bound.brief_delivered,
            brief_head: bound.brief_head.clone(),
            instructions: bound.instructions.clone(),
        });
        let fixed_cwd = self.live.as_ref().map(|live| live.cwd.clone());
        let need_start = self.live.is_none();
        let scratch = scratch_dir();
        let db = crate::db::db(cx);
        self.starting = request
            .as_ref()
            .map(|request| (request.kind(), context.head.clone()));
        self.set_phase(Phase::Starting, cx);
        self._dispatch = cx.spawn(async move |this, cx| {
            let plan = context.workdir.clone();
            let mut request = request;
            let captured_head = context.head.clone();
            let delta_inputs = match &request {
                Some(Request::Update {
                    old_head, previous, ..
                }) if !context.local => Some((
                    old_head.clone(),
                    captured_head.clone(),
                    context.brief.clone(),
                    previous.clone(),
                    format.clone(),
                )),
                _ => None,
            };
            let (workdir, delta) = cx
                .background_spawn(async move {
                    let workdir = context::resolve_workdir(&plan, fixed_cwd.as_deref());
                    let delta = delta_inputs
                        .map(|(old, new, brief, previous, format)| {
                            context::update_delta(
                                &plan.repo,
                                &old,
                                &new,
                                &brief,
                                previous.as_deref(),
                                &format,
                            )
                        })
                        .unwrap_or_default();
                    (workdir, delta)
                })
                .await;
            if let Some(Request::Update { delta: target, .. }) = &mut request {
                *target = delta;
            }
            let started = if need_start {
                let resume = match own {
                    Some(own) => Some(own),
                    None => {
                        let stored = match &db {
                            Some(db) => db
                                .agent_session(&context.repo, &context.key, &profile_id)
                                .await
                                .unwrap_or_else(|err| {
                                    log::warn!("loading the assistant's session: {err}");
                                    None
                                }),
                            None => None,
                        };
                        match logic::adopt(stored, |id| Claim::acquire(id, owner)) {
                            Some((resume, claim)) => {
                                let adopted = resume.clone();
                                let kept = this.update(cx, |this, _| {
                                    let bound = Bound {
                                        claim,
                                        brief_delivered: adopted.brief_delivered,
                                        brief_head: adopted.brief_head,
                                        instructions: adopted.instructions,
                                    };
                                    logic::hand_over(
                                        &mut this.bound,
                                        this.operation,
                                        operation,
                                        bound,
                                    )
                                });
                                if matches!(kept, Ok(true)) {
                                    let _ = this.update(cx, |this, _| this.resumable = false);
                                    Some(resume)
                                } else {
                                    None
                                }
                            }
                            None => None,
                        }
                    }
                };
                if history && resume.is_none() {
                    let _ = this.update(cx, |this, cx| this.restore_unavailable(operation, cx));
                    return;
                }
                let instructions = prompt::instructions(
                    language,
                    workdir.disk_matches_head,
                    &user_instructions,
                    &format,
                );
                let launch = Launch {
                    kind,
                    command,
                    cwd: workdir.cwd.clone(),
                    model,
                    effort,
                    resume: resume.as_ref().map(|resume| resume.id.clone()),
                    history,
                    instructions: instructions.clone(),
                    scratch: scratch.clone(),
                    api,
                };
                let started = net_runtime::unblock(move || {
                    Session::start(launch).map(|(session, receiver)| {
                        Started::new(
                            Parts {
                                session,
                                receiver,
                                resume,
                                instructions,
                                scratch,
                            },
                            dispose_parts,
                        )
                    })
                })
                .await;
                Some(started)
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| {
                this.dispatched(
                    operation,
                    request,
                    captured_head,
                    retried,
                    workdir,
                    started,
                    cx,
                )
            });
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatched(
        &mut self,
        operation: u64,
        mut request: Option<Request>,
        captured_head: String,
        retried: bool,
        workdir: Workdir,
        started: Option<Result<Started, Error>>,
        cx: &mut Context<Self>,
    ) {
        if operation != self.operation {
            return;
        }
        self.starting = None;
        if let Some(Request::Update { delta, .. }) = &mut request
            && self
                .context
                .as_ref()
                .is_some_and(|context| context.head != captured_head)
        {
            delta.clear();
        }
        if logic::must_start(self.live.is_some(), started.is_some()) {
            self.launch(request, retried, cx);
            return;
        }
        if let Some(started) = started {
            match started {
                Ok(mut started) => {
                    if let Some(parts) = started.take() {
                        self.install_live(parts, workdir.cwd.clone(), cx);
                    }
                }
                Err(err) => {
                    self.start_failed(err, cx);
                    return;
                }
            }
        }
        if let Some(request) = request {
            self.send_now(request, retried, Some(workdir.disk_matches_head), cx);
        }
    }

    fn start_failed(&mut self, err: Error, cx: &mut Context<Self>) {
        log::warn!("starting the assistant: {err}");
        if std::mem::take(&mut self.restoring) && self.messages.is_empty() {
            self.resumable = true;
        }
        match err {
            Error::NotFound(_) => {
                self.lookup = Lookup::Missing;
                self.set_phase(Phase::Idle, cx);
            }
            Error::Unsupported => {
                let text = tr().assistant_unsupported.clone();
                self.set_phase(Phase::Failed(text), cx);
            }
            err => {
                let text = tr().assistant_start_failed(&logic::limit_text(&err.to_string()));
                self.set_phase(Phase::Failed(text.into()), cx);
            }
        }
        self.apply_pending_settings(cx);
    }

    fn install_live(&mut self, parts: Parts, cwd: PathBuf, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        let Parts {
            session,
            receiver,
            resume,
            instructions,
            scratch,
        } = parts;
        let fingerprint = prompt::instructions_fingerprint(&instructions);
        let due = logic::instructions_due(resume.as_ref(), &fingerprint);
        let head = self
            .context
            .as_ref()
            .map(|context| context.head.clone())
            .unwrap_or_default();
        let (brief_delivered, moved_from) = logic::resumed_brief(resume.as_ref(), &head);
        let brief_head = if brief_delivered { head } else { String::new() };
        let pump = cx.spawn(async move |this, cx| pump(this, cx, receiver, generation).await);
        self.live = Some(Live {
            session,
            cwd,
            scratch,
            brief_delivered,
            brief_head,
            moved_from,
            instructions_due: due.then_some(instructions),
            instructions: fingerprint,
            claim: self.bound.as_ref().map(|bound| bound.claim.clone()),
            _pump: pump,
        });
    }

    fn send_now(
        &mut self,
        request: Request,
        retried: bool,
        disk_matches: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        let (Some(context), Some(live)) = (self.context.clone(), self.live.as_ref()) else {
            self.set_phase(Phase::Idle, cx);
            self.apply_pending_settings(cx);
            return;
        };
        let is_review = matches!(request, Request::Review { .. });
        let included = !live.brief_delivered;
        let needs_brief = !is_review
            && (included || matches!(request, Request::Overview | Request::Update { .. }));
        let due = live.instructions_due.clone();
        let moved_from = live.moved_from.clone();
        let text = match disk_matches {
            Some(disk) if needs_brief => {
                let mut brief = context.brief.clone();
                brief.disk_matches_head = disk;
                logic::compose(
                    &request,
                    &brief,
                    context.local,
                    &context.head,
                    included,
                    &self.seen,
                    moved_from.as_deref(),
                )
            }
            _ => logic::compose(
                &request,
                &context.brief,
                context.local,
                &context.head,
                included,
                &self.seen,
                moved_from.as_deref(),
            ),
        };
        let text = logic::with_updated_instructions(due.as_deref(), text);
        if let Some(live) = self.live.as_ref() {
            live.session.prompt(text);
        }
        let no_blocks = matches!(request, Request::Overview | Request::Update { .. })
            && logic::no_blocks(&context.brief);
        if matches!(request, Request::Overview | Request::Update { .. }) {
            self.draft = None;
            self.forget_card_state();
            self.rebuild_card();
        }
        let sent = if is_review {
            self.seen.clone()
        } else {
            brief::fingerprints(&context.brief.threads)
        };
        self.turn = Some(Turn {
            request,
            no_blocks,
            retried,
            carried_brief: needs_brief,
            carried_instructions: due.is_some(),
            sent,
            head: context.head.clone(),
            assistant: None,
            review_text: String::new(),
            tools: Vec::new(),
            activity: Activity::Working,
        });
        self.set_phase(Phase::Running, cx);
    }

    pub(super) fn apply_events(
        &mut self,
        generation: u64,
        events: Vec<Event>,
        cx: &mut Context<Self>,
    ) -> bool {
        if generation != self.generation {
            return false;
        }
        let mut alive = true;
        for event in events {
            if generation != self.generation || !self.apply_event(event, cx) {
                alive = false;
                break;
            }
        }
        cx.notify();
        alive
    }

    fn apply_event(&mut self, event: Event, cx: &mut Context<Self>) -> bool {
        match event {
            Event::History(entries) => self.on_history(&entries, cx),
            Event::Session { id } => {
                self.remember_session(id, cx);
                if self.restoring {
                    self.finish_restore(cx);
                }
            }
            Event::EffortOptions { model, support } => {
                let kind = self.profile.kind;
                let command = self.command.clone();
                if self.model.is_none() {
                    crate::agent_models::put_live_effort(cx, kind, &command, None, support.clone());
                }
                let model = model.or_else(|| self.model.clone());
                crate::agent_models::put_live_effort(cx, kind, &command, model, support);
            }
            Event::Text(text) => self.on_text(text, cx),
            Event::Thinking(_) => {
                if let Some(turn) = self.turn.as_mut()
                    && turn.tools.is_empty()
                {
                    turn.activity = Activity::Thinking;
                }
            }
            Event::ToolStarted { id, title } => {
                if let Some(turn) = self.turn.as_mut() {
                    let title: SharedString = title.into();
                    turn.tools.push((id, title.clone()));
                    turn.activity = Activity::Tool(title);
                }
            }
            Event::ToolFinished { id, .. } => {
                if let Some(turn) = self.turn.as_mut() {
                    turn.tools.retain(|(tool, _)| *tool != id);
                    turn.activity = match turn.tools.last() {
                        Some((_, title)) => Activity::Tool(title.clone()),
                        None => Activity::Working,
                    };
                }
            }
            Event::Notice(text) => {
                if let Some(turn) = self.turn.as_mut() {
                    turn.activity = Activity::Notice(text.into());
                }
            }
            Event::TurnFinished(outcome) => return self.on_turn_finished(outcome, cx),
            Event::Exited(reason) => {
                self.on_exited(reason, cx);
                return false;
            }
        }
        true
    }

    fn remember_session(&mut self, id: String, cx: &mut Context<Self>) {
        if self
            .bound
            .as_ref()
            .is_some_and(|bound| bound.claim.id() == id)
        {
            return;
        }
        self.bound = None;
        let Some(claim) = Claim::acquire(&id, self.owner) else {
            log::warn!("the assistant's session is already held by another window");
            return;
        };
        let (brief_delivered, brief_head, instructions) = match &self.live {
            Some(live) => (
                live.brief_delivered,
                live.brief_head.clone(),
                live.instructions.clone(),
            ),
            None => (false, String::new(), String::new()),
        };
        if let Some(live) = self.live.as_mut() {
            live.claim = Some(claim.clone());
        }
        self.bound = Some(Bound {
            claim,
            brief_delivered,
            brief_head: brief_head.clone(),
            instructions: instructions.clone(),
        });
        self.resumable = false;
        let (Some(context), Some(db)) = (self.context.as_ref(), crate::db::db(cx)) else {
            return;
        };
        let session = AgentSession {
            id,
            brief_delivered,
            brief_head,
            instructions,
        };
        let write = db.set_agent_session(
            &context.repo,
            &context.key,
            &self.profile.id,
            session,
            now(),
        );
        cx.background_spawn(async move {
            if let Err(err) = write.await {
                log::warn!("saving the assistant's session: {err}");
            }
        })
        .detach();
    }

    fn on_history(&mut self, entries: &[::agent::Entry], cx: &mut Context<Self>) {
        if !self.restoring {
            return;
        }
        if self.messages.is_empty() {
            let fallback = match (&self.bound, &self.context) {
                (Some(bound), _) if !bound.brief_head.is_empty() => bound.brief_head.clone(),
                (_, Some(context)) => context.head.clone(),
                _ => String::new(),
            };
            let restored = logic::restored(entries, &fallback);
            let start = self.messages.len();
            for message in restored {
                let id = self.next_message;
                self.next_message += 1;
                let marker = message
                    .blocks
                    .map(|blocks| SharedString::from(tr().overview_marker(blocks)));
                self.messages.push(
                    Message::new(id, message.role, message.kind, message.head, message.text)
                        .with_marker(marker),
                );
            }
            let count = self.messages.len() - start;
            if count > 0 {
                self.scroll
                    .update(cx, |scroll, cx| scroll.splice(start..start, count, cx));
                self.rows += count;
            }
        }
        self.finish_restore(cx);
    }

    fn finish_restore(&mut self, cx: &mut Context<Self>) {
        self.restoring = false;
        self.resumable = self.messages.is_empty();
        self.set_phase(Phase::Idle, cx);
        self.refresh_overview();
        if self.overview == OverviewState::None && !self.messages.is_empty() {
            self.auto_attempted = self.context.as_ref().map(|context| context.head.clone());
        }
        self.apply_pending_settings(cx);
        self.evaluate(cx);
    }

    fn restore_unavailable(&mut self, operation: u64, cx: &mut Context<Self>) {
        if operation != self.operation {
            return;
        }
        self.starting = None;
        self.restoring = false;
        self.resumable = false;
        self.set_phase(Phase::Idle, cx);
        self.apply_pending_settings(cx);
        self.evaluate(cx);
    }

    fn save_session_state(&self, cx: &mut Context<Self>) {
        let (Some(bound), Some(context), Some(db)) = (
            self.bound.as_ref(),
            self.context.as_ref(),
            crate::db::db(cx),
        ) else {
            return;
        };
        let session = AgentSession {
            id: bound.claim.id().to_owned(),
            brief_delivered: bound.brief_delivered,
            brief_head: bound.brief_head.clone(),
            instructions: bound.instructions.clone(),
        };
        let write = db.update_agent_session(
            &context.repo,
            &context.key,
            &self.profile.id,
            session,
            now(),
        );
        cx.background_spawn(async move {
            if let Err(err) = write.await {
                log::warn!("saving the assistant's session: {err}");
            }
        })
        .detach();
    }

    fn clear_session_id(&mut self, cx: &mut Context<Self>) {
        let id = self.bound.take().map(|bound| bound.claim.id().to_owned());
        self.resumable = false;
        let (Some(id), Some(context), Some(db)) = (id, self.context.as_ref(), crate::db::db(cx))
        else {
            return;
        };
        let write =
            db.clear_agent_session(&context.repo, &context.key, &self.profile.id, Some(&id));
        cx.background_spawn(async move {
            if let Err(err) = write.await {
                log::warn!("clearing the assistant's session: {err}");
            }
        })
        .detach();
    }

    fn on_text(&mut self, text: String, cx: &mut Context<Self>) {
        if let Some(turn) = self.turn.as_mut()
            && matches!(turn.request, Request::Review { .. })
        {
            turn.review_text.push_str(&text);
            let parsed = overview::parse(&turn.review_text, &self.format, false);
            if parsed.is_some() && parsed.as_ref() != self.draft.as_deref() {
                self.draft = parsed.map(Rc::new);
                self.rebuild_card();
            }
            return;
        }
        let Some(turn) = self.turn.as_ref() else {
            return;
        };
        let existing = turn.assistant.and_then(|id| self.index_of(id));
        let ix = match existing {
            Some(ix) => ix,
            None => {
                let (kind, head) = (turn.request.kind(), turn.head.clone());
                let ix = self.push_message(Role::Assistant, kind, head, String::new(), cx);
                if kind == Kind::Overview {
                    self.messages[ix].marker = Some(tr().overview_writing.clone());
                }
                let id = self.messages[ix].id;
                if let Some(turn) = self.turn.as_mut() {
                    turn.assistant = Some(id);
                }
                ix
            }
        };
        self.messages[ix].append(&text, cx);
        if self.messages[ix].kind == Kind::Overview && self.messages[ix].role == Role::Assistant {
            let parsed = overview::parse(&self.messages[ix].text, &self.format, false);
            if parsed.as_ref() != self.draft.as_deref() {
                self.draft = parsed.map(Rc::new);
                self.rebuild_card();
            }
        }
        self.scroll
            .update(cx, |scroll, cx| scroll.remeasure_items(ix..ix + 1, cx));
    }

    fn try_start_review(&mut self, turn: &Turn, cx: &mut Context<Self>) -> bool {
        if turn.no_blocks || self.live.is_none() {
            return false;
        }
        let is_update = match turn.request {
            Request::Overview => false,
            Request::Update { .. } => true,
            _ => return false,
        };
        let Some(context) = self.context.clone() else {
            return false;
        };
        if context.head != turn.head {
            return false;
        }
        let Some(assistant_id) = turn.assistant else {
            return false;
        };
        let Some(ix) = self.index_of(assistant_id) else {
            return false;
        };
        let text = self.messages[ix].text.clone();
        let Some(parsed) = overview::parse(&text, &self.format, true) else {
            return false;
        };
        let audit = overview::audit(&parsed, &context.overview_files);
        let review_prompt =
            prompt::review_task(&parsed, &audit, &context.overview_files, is_update);
        self.messages[ix].marker = Some(tr().overview_checking.clone());
        self.draft = Some(Rc::new(parsed));
        self.scroll
            .update(cx, |scroll, cx| scroll.remeasure_items(ix..ix + 1, cx));
        let candidate = OverviewCandidate {
            head: turn.head.clone(),
            text,
            no_blocks: turn.no_blocks,
            assistant: assistant_id,
        };
        self.send_now(
            Request::Review {
                prompt: review_prompt,
                candidate,
            },
            false,
            None,
            cx,
        );
        self.rebuild_card();
        true
    }

    fn finish_review(
        &mut self,
        turn: &Turn,
        completed: bool,
        commit: bool,
        cx: &mut Context<Self>,
    ) {
        let Request::Review { candidate, .. } = &turn.request else {
            return;
        };
        let (final_text, blocks, count) = match logic::resolve_review(
            &turn.review_text,
            completed,
            candidate.no_blocks,
            &self.format,
        ) {
            ReviewResolution::UseRevised {
                text,
                blocks,
                count,
            } => (text, blocks, count),
            ReviewResolution::KeepFirst => {
                let Some((blocks, count)) =
                    logic::written_blocks(&candidate.text, candidate.no_blocks, &self.format)
                else {
                    return;
                };
                (candidate.text.clone(), blocks, count)
            }
        };
        if let Some(ix) = self.index_of(candidate.assistant) {
            self.messages[ix].text = final_text.clone();
            self.messages[ix].marker = Some(tr().overview_marker(count).into());
            self.scroll
                .update(cx, |scroll, cx| scroll.remeasure_items(ix..ix + 1, cx));
        }
        self.draft = overview::parse(&final_text, &self.format, true).map(Rc::new);
        if commit {
            self.written = Some(Rc::new(StoredContext {
                head: candidate.head.clone(),
                text: final_text.clone(),
            }));
            cx.emit(AgentEvent::OverviewWritten {
                head: candidate.head.clone(),
                text: final_text,
                blocks,
            });
        }
        self.rebuild_card();
    }

    fn finish_overview(&mut self, turn: &Turn, completed: bool, cx: &mut Context<Self>) {
        if !matches!(turn.request, Request::Overview | Request::Update { .. }) {
            return;
        }
        let Some(ix) = turn.assistant.and_then(|id| self.index_of(id)) else {
            return;
        };
        let text = self.messages[ix].text.clone();
        match logic::written_blocks(&text, turn.no_blocks, &self.format) {
            Some((blocks, count)) => {
                self.messages[ix].marker = Some(tr().overview_marker(count).into());
                self.draft = overview::parse(&text, &self.format, true).map(Rc::new);
                if completed {
                    self.written = Some(Rc::new(StoredContext {
                        head: turn.head.clone(),
                        text: text.clone(),
                    }));
                    cx.emit(AgentEvent::OverviewWritten {
                        head: turn.head.clone(),
                        text,
                        blocks,
                    });
                }
            }
            None => {
                self.messages[ix].marker = None;
                self.draft = None;
            }
        }
        self.rebuild_card();
        self.scroll
            .update(cx, |scroll, cx| scroll.remeasure_items(ix..ix + 1, cx));
    }

    fn on_turn_finished(&mut self, outcome: Outcome, cx: &mut Context<Self>) -> bool {
        if self.turn.is_none() && std::mem::take(&mut self.restoring) {
            if let Outcome::Failed(failure) = &outcome
                && failure.kind == ::agent::FailureKind::SessionLost
            {
                log::info!("the earlier assistant session is gone: {}", failure.message);
                self.clear_session_id(cx);
                self.retire_live();
                self.set_phase(Phase::Idle, cx);
                self.apply_pending_settings(cx);
                self.evaluate(cx);
                return false;
            }
            self.resumable = self.messages.is_empty();
        }
        let turn = self.turn.take();
        if let Some(turn) = &turn {
            if logic::answered(&outcome) {
                self.seen = turn.sent.clone();
            }
            self.auto_attempted = logic::auto_attempted_after(
                self.auto_attempted.as_deref(),
                turn.request.kind(),
                &turn.head,
                &outcome,
            );
            self.record_delivery(
                turn.carried_brief,
                turn.carried_instructions,
                &turn.head,
                &outcome,
                cx,
            );
            if matches!(turn.request, Request::Review { .. }) {
                self.finish_review(turn, matches!(outcome, Outcome::Completed), true, cx);
            } else if matches!(outcome, Outcome::Completed) && self.try_start_review(turn, cx) {
                return true;
            } else {
                self.finish_overview(turn, matches!(outcome, Outcome::Completed), cx);
                self.finish_assistant(turn.assistant, cx);
            }
        }
        match outcome {
            Outcome::Completed => {
                self.set_phase(Phase::Ready, cx);
                self.after_turn(cx);
            }
            Outcome::Interrupted => {
                if !matches!(
                    turn.as_ref().map(|turn| &turn.request),
                    Some(Request::Review { .. })
                ) {
                    self.add_notice(tr().assistant_notice_stopped.to_string(), cx);
                }
                self.set_phase(Phase::Ready, cx);
                self.after_turn(cx);
            }
            Outcome::Cancelled => {
                self.set_phase(Phase::Idle, cx);
                self.after_turn(cx);
            }
            Outcome::Failed(failure) => {
                log::warn!(
                    "the assistant's turn failed ({:?}): {}",
                    failure.kind,
                    failure.message
                );
                if failure.kind == ::agent::FailureKind::SessionLost {
                    return self.recover_lost_session(turn, failure.message, cx);
                }
                let problem = logic::classify(&failure);
                let text = logic::problem_text(&problem, self.profile.login_hint(), tr());
                self.set_phase(Phase::Failed(text.into()), cx);
                self.after_turn(cx);
            }
        }
        true
    }

    fn record_delivery(
        &mut self,
        carried_brief: bool,
        carried_instructions: bool,
        head: &str,
        outcome: &Outcome,
        cx: &mut Context<Self>,
    ) {
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let answered = logic::answered(outcome);
        let brief_sent = carried_brief && answered;
        let instructions_sent = carried_instructions && answered;
        live.brief_delivered = logic::brief_delivered(live.brief_delivered, carried_brief, outcome);
        if brief_sent {
            live.brief_head = head.to_owned();
            live.moved_from = None;
        }
        if instructions_sent {
            live.instructions_due = None;
        }
        if !(brief_sent || instructions_sent) {
            return;
        }
        let (delivered, brief_head, fingerprint) = (
            live.brief_delivered,
            live.brief_head.clone(),
            live.instructions.clone(),
        );
        if let Some(bound) = self.bound.as_mut() {
            bound.brief_delivered = delivered;
            bound.brief_head = brief_head;
            if instructions_sent {
                bound.instructions = fingerprint;
            }
            self.save_session_state(cx);
        }
    }

    fn recover_lost_session(
        &mut self,
        turn: Option<Turn>,
        message: String,
        cx: &mut Context<Self>,
    ) -> bool {
        self.clear_session_id(cx);
        self.retire_live();
        if matches!(
            turn.as_ref().map(|turn| &turn.request),
            Some(Request::Review { .. })
        ) {
            self.set_phase(Phase::Ready, cx);
            self.after_turn(cx);
            return false;
        }
        if turn.is_some() {
            self.add_notice(tr().assistant_notice_lost.to_string(), cx);
        }
        match turn {
            Some(turn) if !turn.retried => self.dispatch(turn.request, true, cx),
            _ => {
                let problem = logic::Problem::Other(message);
                let text = logic::problem_text(&problem, self.profile.login_hint(), tr());
                self.set_phase(Phase::Failed(text.into()), cx);
                self.apply_pending_settings(cx);
            }
        }
        false
    }

    fn on_exited(&mut self, reason: Option<String>, cx: &mut Context<Self>) {
        self.retire_live();
        if std::mem::take(&mut self.restoring) {
            log::warn!("the assistant stopped while loading the conversation: {reason:?}");
            self.resumable = self.messages.is_empty();
            let text = logic::exit_text(reason.as_deref(), tr());
            self.set_phase(Phase::Failed(text.into()), cx);
            self.apply_pending_settings(cx);
            return;
        }
        let turn = self.turn.take();
        if let Some(turn) = turn {
            if matches!(turn.request, Request::Review { .. }) {
                self.finish_review(&turn, false, true, cx);
            } else {
                self.finish_overview(&turn, false, cx);
                self.finish_assistant(turn.assistant, cx);
            }
            log::warn!("the assistant stopped during a turn: {reason:?}");
            let text = logic::exit_text(reason.as_deref(), tr());
            self.set_phase(Phase::Failed(text.into()), cx);
            self.after_turn(cx);
        } else {
            if let Some(reason) = reason {
                log::warn!("the assistant stopped: {reason}");
            }
            self.apply_pending_settings(cx);
        }
    }

    fn after_turn(&mut self, cx: &mut Context<Self>) {
        self.apply_pending_settings(cx);
        if std::mem::take(&mut self.stale) {
            self.evaluate(cx);
        } else {
            self.refresh_overview();
        }
    }

    fn finish_assistant(&mut self, id: Option<u64>, cx: &mut Context<Self>) {
        let Some(ix) = id.and_then(|id| self.index_of(id)) else {
            return;
        };
        if self.messages[ix].text.trim().is_empty() {
            self.remove_message(ix, cx);
        }
    }

    pub(super) fn add_notice(&mut self, text: String, cx: &mut Context<Self>) {
        let Some(head) = self.context.as_ref().map(|context| context.head.clone()) else {
            return;
        };
        self.push_message(Role::Notice, Kind::Chat, head, text, cx);
    }

    pub(super) fn replace_notice(&mut self, id: u64, text: String, cx: &mut Context<Self>) {
        let Some(ix) = self.index_of(id) else {
            return;
        };
        self.messages[ix].set_notice(text);
        self.scroll
            .update(cx, |scroll, cx| scroll.remeasure_items(ix..ix + 1, cx));
        cx.notify();
    }

    fn push_message(
        &mut self,
        role: Role,
        kind: Kind,
        head: String,
        text: String,
        cx: &mut Context<Self>,
    ) -> usize {
        let id = self.next_message;
        self.next_message += 1;
        self.messages.push(Message::new(id, role, kind, head, text));
        let ix = self.messages.len() - 1;
        self.scroll
            .update(cx, |scroll, cx| scroll.splice(ix..ix, 1, cx));
        self.rows += 1;
        cx.notify();
        ix
    }

    fn remove_message(&mut self, ix: usize, cx: &mut Context<Self>) {
        self.messages.remove(ix);
        self.scroll
            .update(cx, |scroll, cx| scroll.splice(ix..ix + 1, 0, cx));
        self.rows -= 1;
    }

    pub(super) fn index_of(&self, id: u64) -> Option<usize> {
        self.messages.iter().rposition(|message| message.id == id)
    }

    pub(super) fn sync_rows(&mut self, cx: &mut Context<Self>) {
        let desired = self.messages.len() + usize::from(self.phase.is_busy());
        let rows = self.rows;
        if desired > rows {
            self.scroll
                .update(cx, |scroll, cx| scroll.append(desired - rows, cx));
        } else if desired < rows {
            self.scroll
                .update(cx, |scroll, cx| scroll.splice(desired..rows, 0, cx));
        }
        self.rows = desired;
    }

    pub(super) fn row_changed(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(ix) = self.index_of(id) {
            self.scroll
                .update(cx, |scroll, cx| scroll.remeasure_items(ix..ix + 1, cx));
        }
    }
}
