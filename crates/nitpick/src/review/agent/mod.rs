mod card;
mod claims;
mod context;
mod links;
mod logic;
mod messages;
mod panel;
mod run;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use ::agent::process::{Environment, Invocation};
use ::agent::{EffortSupport, HarnessKind, Session};
use gpui::{
    Anchor, App, AppContext as _, Context, Entity, EventEmitter, SharedString, Subscription, Task,
    Window, px,
};
use gpui_component::input::{InputEvent, TextareaState};
use gpui_component::message_scroller::MessageScrollerState;
use review_core::overview::{Format, Overview};
use ui_resources::Icons;

use crate::agent_models::{self, Choice, ModelCache};
use crate::agent_profiles::{Profile, set_override};
use crate::impact_labels::ImpactStyles;
use crate::localization::tr;
use crate::picker::{Picker, PickerEntry, PickerEvent};
use crate::review::overview::StoredContext;
use crate::settings_store::{SettingsStore, clamp_agent_panel_width, settings, update_settings};

pub(super) use context::{ReviewContext, from_view, review_head, review_key};
pub(super) use links::{
    AskInputs, AskPlan, LinkPlan, Pending, PendingComment, PendingSelection, locate_selection,
    patch_sides, plan_ask, plan_link,
};
pub(super) use messages::guard_links;
pub(super) use panel::frame;
pub(super) use run::init;

use logic::{OverviewState, Request};
use messages::{Kind, Message};

pub(super) const SLIDE: Duration = Duration::from_millis(200);
const WIDTH_SAVE_DELAY: Duration = Duration::from_millis(400);
const MODEL_PICKER_WIDTH: f32 = 300.;

static WIDTH_GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Phase {
    Idle,
    Starting,
    Running,
    Ready,
    Failed(SharedString),
}

impl Phase {
    pub(super) fn is_busy(&self) -> bool {
        matches!(self, Phase::Starting | Phase::Running)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lookup {
    Checking,
    Found,
    Missing,
}

pub(super) enum AgentEvent {
    OpenSettings,
    OverviewWritten {
        head: String,
        text: String,
        blocks: bool,
    },
    OpenBlock(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Activity {
    Working,
    Thinking,
    Tool(SharedString),
    Notice(SharedString),
}

struct Turn {
    request: Request,
    no_blocks: bool,
    retried: bool,
    carried_brief: bool,
    carried_instructions: bool,
    sent: HashMap<String, u64>,
    head: String,
    assistant: Option<u64>,
    review_text: String,
    tools: Vec<(String, SharedString)>,
    activity: Activity,
}

struct Live {
    session: Session,
    cwd: PathBuf,
    scratch: PathBuf,
    brief_delivered: bool,
    brief_head: String,
    moved_from: Option<String>,
    instructions: String,
    instructions_due: Option<String>,
    claim: Option<claims::Claim>,
    _pump: Task<()>,
}

struct Bound {
    claim: claims::Claim,
    brief_delivered: bool,
    brief_head: String,
    instructions: String,
}

impl Drop for Live {
    fn drop(&mut self) {
        run::retire(
            self.session.clone(),
            std::mem::take(&mut self.scratch),
            self.claim.take(),
        );
    }
}

pub(super) struct AgentPanel {
    open: bool,
    closing: bool,
    toggles: usize,
    width: f32,
    phase: Phase,
    unread: bool,
    profile: Profile,
    profile_name: SharedString,
    command: String,
    model: Option<String>,
    effort: Option<String>,
    effort_support: EffortSupport,
    model_label: SharedString,
    model_tooltip: SharedString,
    effort_label: Option<(SharedString, bool)>,
    effort_choices: Vec<Choice>,
    model_choices: Vec<Choice>,
    model_picker: Entity<Picker>,
    models_loading: bool,
    models_generation: u64,
    api_key: String,
    instructions: String,
    format: Format,
    styles: ImpactStyles,
    lookup: Lookup,
    missing_hint: SharedString,
    lookup_generation: u64,
    context: Option<Rc<ReviewContext>>,
    loaded: bool,
    load_generation: u64,
    messages: Vec<Message>,
    next_message: u64,
    overview: OverviewState,
    auto_attempted: Option<String>,
    stale: bool,
    scroll: Entity<MessageScrollerState>,
    rows: usize,
    input: Entity<TextareaState>,
    pending: Vec<Pending>,
    draft: Option<Rc<Overview>>,
    written: Option<Rc<StoredContext>>,
    card: Option<Rc<card::CardView>>,
    card_collapsed: bool,
    card_why: HashSet<usize>,
    card_full: HashSet<usize>,
    card_gist: bool,
    card_hidden: bool,
    live: Option<Live>,
    generation: u64,
    operation: u64,
    turn: Option<Turn>,
    starting: Option<(Kind, String)>,
    seen: HashMap<String, u64>,
    owner: u64,
    bound: Option<Bound>,
    resumable: bool,
    restoring: bool,
    settings_used: bool,
    settings_notice: Option<u64>,
    settings_notice_agent: bool,
    settings_pending: bool,
    _close: Task<()>,
    _lookup: Task<()>,
    _load: Task<()>,
    _dispatch: Task<()>,
    _models: Task<()>,
    _settings: Subscription,
    _model_cache: Subscription,
    _model_picker: Subscription,
    _model_picker_observe: Subscription,
    _input: Subscription,
}

impl EventEmitter<AgentEvent> for AgentPanel {}

impl AgentPanel {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let agent = &settings(cx).agent;
        let profile = agent.active_profile();
        let command = agent.command(&profile);
        let model = agent.model(&profile);
        let effort = agent.effort(&profile);
        let api_key = agent.api_key.trim().to_string();
        let instructions = agent.instructions.trim().to_string();
        let format = agent.overview_format();
        let styles = agent.impact_styles();
        let width = clamp_agent_panel_width(agent.panel_width).round();
        let placeholder = tr().assistant_input_placeholder.clone();
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 8)
                .placeholder(placeholder)
                .submit_on_enter(true)
        });
        let submit = cx.subscribe_in(&input, window, |this, _, event: &InputEvent, window, cx| {
            if let InputEvent::PressEnter { shift: false, .. } = event {
                this.submit_input(window, cx);
            }
        });
        let panel_weak = cx.entity().downgrade();
        let model_picker = cx.new(|cx| {
            Picker::new(
                Icons::Sparkles,
                || tr().assistant_model_search.clone(),
                px(MODEL_PICKER_WIDTH),
                window,
                cx,
            )
            .with_anchor(Anchor::BottomLeft)
            .with_footer(panel::model_picker_footer(panel_weak))
        });
        let model_picker_sub =
            cx.subscribe_in(&model_picker, window, |this, _, event, window, cx| {
                this.on_model_picker(event, window, cx);
            });
        let model_picker_observe = cx.observe(&model_picker, |_, _, cx| cx.notify());
        let scroll = cx.new(|cx| MessageScrollerState::new(0, cx));
        let mut this = Self {
            open: false,
            closing: false,
            toggles: 0,
            width,
            phase: Phase::Idle,
            unread: false,
            profile_name: profile.name.clone().into(),
            profile,
            missing_hint: tr().assistant_missing_hint(&command).into(),
            command,
            model,
            effort,
            effort_support: EffortSupport::Unknown,
            model_label: SharedString::default(),
            model_tooltip: SharedString::default(),
            effort_label: None,
            effort_choices: Vec::new(),
            model_choices: Vec::new(),
            model_picker,
            models_loading: false,
            models_generation: 0,
            api_key,
            instructions,
            format,
            styles,
            lookup: Lookup::Checking,
            lookup_generation: 0,
            context: None,
            loaded: false,
            load_generation: 0,
            messages: Vec::new(),
            next_message: 0,
            overview: OverviewState::None,
            auto_attempted: None,
            stale: false,
            scroll,
            rows: 0,
            input,
            pending: Vec::new(),
            draft: None,
            written: None,
            card: None,
            card_collapsed: false,
            card_why: HashSet::new(),
            card_full: HashSet::new(),
            card_gist: false,
            card_hidden: false,
            live: None,
            generation: 0,
            operation: 0,
            turn: None,
            starting: None,
            seen: HashMap::new(),
            owner: claims::next_owner(),
            bound: None,
            resumable: false,
            restoring: false,
            settings_used: false,
            settings_notice: None,
            settings_notice_agent: false,
            settings_pending: false,
            _close: Task::ready(()),
            _lookup: Task::ready(()),
            _load: Task::ready(()),
            _dispatch: Task::ready(()),
            _models: Task::ready(()),
            _settings: cx.observe_global::<SettingsStore>(|this, cx| this.apply_settings(cx)),
            _model_cache: cx.observe_global::<ModelCache>(|this, cx| {
                this.sync_model_labels(cx);
                cx.notify();
            }),
            _model_picker: model_picker_sub,
            _model_picker_observe: model_picker_observe,
            _input: submit,
        };
        this.sync_model_labels(cx);
        this
    }

    pub(super) fn is_busy(&self) -> bool {
        self.phase.is_busy()
    }

    pub(super) fn has_unread(&self) -> bool {
        self.unread && !self.open
    }

    pub(super) fn toggle(&mut self, cx: &mut Context<Self>) {
        if self.open {
            self.close(cx);
        } else {
            self.open(cx);
        }
    }

    pub(super) fn open(&mut self, cx: &mut Context<Self>) {
        if self.open || !settings(cx).agent.enabled {
            return;
        }
        self.open = true;
        self.closing = false;
        self.toggles += 1;
        self.unread = false;
        self._close = Task::ready(());
        self.start_lookup(cx);
        self.maybe_restore(cx);
        cx.notify();
    }

    pub(super) fn close(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        self.closing = true;
        self.toggles += 1;
        self.model_picker.update(cx, |picker, cx| picker.close(cx));
        self._close = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SLIDE).await;
            let _ = this.update(cx, |this, cx| {
                this.closing = false;
                cx.notify();
            });
        });
        cx.notify();
    }

    pub(super) fn resize(&mut self, width: f32, cx: &mut Context<Self>) {
        let width = clamp_agent_panel_width(width).round();
        if (width - self.width).abs() < 0.5 {
            return;
        }
        self.width = width;
        let generation = WIDTH_GENERATION.fetch_add(1, Ordering::Relaxed) + 1;
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(WIDTH_SAVE_DELAY).await;
            if WIDTH_GENERATION.load(Ordering::Relaxed) == generation {
                cx.update(|cx| update_settings(cx, |s| s.agent.panel_width = width));
            }
        })
        .detach();
        cx.notify();
    }

    pub(super) fn can_send(&self) -> bool {
        self.context.is_some()
            && self.loaded
            && !self.phase.is_busy()
            && self.lookup != Lookup::Missing
            && !self.command.trim().is_empty()
    }

    pub(super) fn can_request_overview(&self) -> bool {
        self.can_send()
    }

    pub(super) fn is_missing(&self) -> bool {
        self.lookup == Lookup::Missing
    }

    pub(super) fn missing_hint(&self) -> SharedString {
        self.missing_hint.clone()
    }

    pub(super) fn ensure_lookup(&mut self, cx: &mut Context<Self>) {
        if self.lookup_generation == 0 {
            self.start_lookup(cx);
        }
    }

    pub(super) fn set_phase(&mut self, phase: Phase, cx: &mut Context<Self>) {
        self.unread = unread_after(self.unread, self.open, &phase);
        if phase.is_busy() {
            self.model_picker.update(cx, |picker, cx| picker.close(cx));
        }
        self.phase = phase;
        self.sync_rows(cx);
        cx.notify();
    }

    pub(super) fn start_lookup(&mut self, cx: &mut Context<Self>) {
        self.lookup_generation += 1;
        let generation = self.lookup_generation;
        let command = self.command.clone();
        if self.profile.kind == HarnessKind::Api {
            self.lookup = Lookup::Found;
            self._lookup = Task::ready(());
            cx.notify();
            return;
        }
        self.lookup = Lookup::Checking;
        self._lookup = cx.spawn(async move |this, cx| {
            let found = net_runtime::unblock(move || locate(&command)).await;
            let _ = this.update(cx, |this, cx| {
                if this.lookup_generation != generation {
                    return;
                }
                this.lookup = found;
                if found == Lookup::Missing {
                    log::warn!("the assistant's command `{}` was not found", this.command);
                }
                cx.notify();
            });
        });
        cx.notify();
    }

    pub(super) fn effective_effort(&self) -> Option<String> {
        agent_models::effective_effort(self.effort.as_deref(), &self.effort_support)
    }

    pub(super) fn select_profile(&mut self, id: String, cx: &mut Context<Self>) {
        if self.is_busy() || self.profile.id == id {
            return;
        }
        update_settings(cx, move |s| s.agent.active = id);
    }

    pub(super) fn select_effort(&mut self, value: String, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let id = self.profile.id.clone();
        update_settings(cx, move |s| set_override(&mut s.agent.efforts, &id, &value));
    }

    pub(super) fn open_settings_from_picker(&mut self, cx: &mut Context<Self>) {
        self.model_picker.update(cx, |picker, cx| picker.close(cx));
        cx.emit(AgentEvent::OpenSettings);
    }

    fn cached_models(&self, cx: &App) -> Vec<::agent::Model> {
        cx.try_global::<ModelCache>()
            .and_then(|cache| cache.get(self.profile.kind, &self.command))
            .cloned()
            .unwrap_or_default()
    }

    pub(super) fn sync_model_labels(&mut self, cx: &App) {
        let s = tr();
        let models = self.cached_models(cx);
        let support = match cx.try_global::<ModelCache>() {
            Some(cache) => {
                cache.resolve_effort(self.profile.kind, &self.command, self.model.as_deref())
            }
            None => agent_models::resolve_effort_support(
                self.profile.kind,
                &models,
                self.model.as_deref(),
                None,
            ),
        };
        let label = agent_models::display_model_name(
            &models,
            self.model.as_deref(),
            s.assistant_model_short_default.as_ref(),
        );
        let tooltip = match self.model.as_deref() {
            Some(id) if id != label => format!("{} · {label} ({id})", self.profile.name),
            Some(id) => format!("{} · {id}", self.profile.name),
            None if label != s.assistant_model_short_default.as_ref() => {
                format!(
                    "{} · {} ({label})",
                    self.profile.name, s.assistant_model_default
                )
            }
            None => format!("{} · {}", self.profile.name, s.assistant_model_default),
        };
        let default_effort_label = if self.profile.kind == HarnessKind::Api {
            s.assistant_effort_api_off.as_ref()
        } else {
            s.assistant_effort_default.as_ref()
        };
        self.effort_choices = agent_models::effort_choices(&support, default_effort_label);
        self.effort_label = agent_models::display_effort_button(
            self.profile.kind,
            &support,
            self.effort.as_deref(),
            s.assistant_effort_default.as_ref(),
            s.assistant_effort_api_off_short.as_ref(),
        )
        .map(|(text, overridden)| (SharedString::from(text), overridden));
        self.effort_support = support;
        self.model_label = label.into();
        self.model_tooltip = tooltip.into();
    }

    fn sync_model_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = tr();
        let models = self.cached_models(cx);
        let stored = self.model.as_deref().unwrap_or("");
        let choices = agent_models::choices(
            &models,
            stored,
            s.assistant_model_default.as_ref(),
            s.assistant_model_custom.as_ref(),
        );
        let checked = agent_models::position(&choices, stored);
        let entries: Vec<PickerEntry> = choices
            .iter()
            .map(|choice| PickerEntry {
                label: choice.title.clone().into(),
                detail: choice.description.clone().unwrap_or_default().into(),
                search_detail: true,
            })
            .collect();
        self.model_choices = choices;
        self.model_picker.update(cx, |picker, cx| {
            picker.set_entries(entries, Some(checked), window, cx);
        });
    }

    fn on_model_picker(
        &mut self,
        event: &PickerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PickerEvent::Open => {
                if self.is_busy() {
                    self.model_picker.update(cx, |picker, cx| picker.close(cx));
                    return;
                }
                self.sync_model_picker(window, cx);
                let has_cached = cx
                    .try_global::<ModelCache>()
                    .and_then(|cache| cache.get(self.profile.kind, &self.command))
                    .is_some_and(|list| !list.is_empty());
                if !has_cached {
                    self.refresh_models(false, window, cx);
                }
            }
            PickerEvent::Confirm { entry, .. } => {
                if self.is_busy() {
                    return;
                }
                let Some(choice) = self.model_choices.get(*entry) else {
                    return;
                };
                let value = choice.value.clone();
                let id = self.profile.id.clone();
                update_settings(cx, move |s| set_override(&mut s.agent.models, &id, &value));
            }
        }
    }

    pub(super) fn refresh_models(
        &mut self,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.models_loading && !force {
            return;
        }
        let kind = self.profile.kind;
        let command = self.command.clone();
        let api_key = self.api_key.clone();
        self.models_generation += 1;
        let generation = self.models_generation;
        self.models_loading = true;
        self.model_picker
            .update(cx, |picker, cx| picker.set_loading(true, cx));
        self._models = cx.spawn_in(window, async move |this, cx| {
            let result = if kind == HarnessKind::Api {
                ::agent::api_models(&command, &api_key).await
            } else {
                ::agent::models(kind, &command).await
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.models_generation != generation {
                    return;
                }
                this.models_loading = false;
                match result {
                    Ok(models) => {
                        agent_models::put_models(cx, kind, &command, models);
                    }
                    Err(err) => {
                        log::debug!("the model list of `{command}`: {err}");
                    }
                }
                this.sync_model_labels(cx);
                this.sync_model_picker(window, cx);
                cx.notify();
            });
        });
        cx.notify();
    }

    fn launching(&self) -> logic::Launching {
        logic::Launching::new(
            &self.profile.id,
            &self.command,
            self.model.as_deref(),
            self.effective_effort().as_deref(),
            &self.instructions,
            &self.format,
        )
    }

    fn model_summary(&self) -> String {
        match &self.effort_label {
            Some((effort, true)) => format!("{} · {effort}", self.model_label),
            _ => self.model_label.to_string(),
        }
    }

    pub(super) fn apply_pending_settings(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.settings_pending) {
            self.apply_settings(cx);
        }
    }

    fn apply_settings(&mut self, cx: &mut Context<Self>) {
        let enabled = settings(cx).agent.enabled;
        if !enabled {
            self.close(cx);
        }
        let before = self.launching();
        let agent = &settings(cx).agent;
        let profile = agent.active_profile();
        let command = agent.command(&profile);
        let model = agent.model(&profile);
        let effort = agent.effort(&profile);
        let api_key = agent.api_key.trim().to_string();
        let instructions = agent.instructions.trim().to_string();
        let format = agent.overview_format();
        let styles = agent.impact_styles();
        let key_changed = profile.kind == HarnessKind::Api && api_key != self.api_key;
        let next_support = match cx.try_global::<ModelCache>() {
            Some(cache) => cache.resolve_effort(profile.kind, &command, model.as_deref()),
            None => agent_models::resolve_effort_support(profile.kind, &[], model.as_deref(), None),
        };
        let next_effort = agent_models::effective_effort(effort.as_deref(), &next_support);
        let after = logic::Launching::new(
            &profile.id,
            &command,
            model.as_deref(),
            next_effort.as_deref(),
            &instructions,
            &format,
        );
        if (before != after || key_changed) && self.phase.is_busy() {
            self.settings_pending = true;
            self.styles = styles;
            self.rebuild_card();
            cx.notify();
            return;
        }
        self.settings_pending = false;
        let catalog_changed =
            profile.kind != self.profile.kind || command != self.command || key_changed;
        self.profile_name = profile.name.clone().into();
        self.profile = profile;
        self.command = command;
        self.model = model;
        self.effort = effort;
        self.api_key = api_key;
        self.instructions = instructions;
        self.format = format;
        self.styles = styles;
        self.missing_hint = tr().assistant_missing_hint(&self.command).into();
        if catalog_changed {
            self.models_generation += 1;
            self.models_loading = false;
            self._models = Task::ready(());
            self.model_picker.update(cx, |picker, cx| picker.close(cx));
        }
        self.sync_model_labels(cx);
        self.rebuild_card();
        if before != after || key_changed {
            let used = self.settings_used || self.live.is_some() || self.phase.is_busy();
            let last_is_notice = self.settings_notice.is_some()
                && self.messages.last().map(|message| message.id) == self.settings_notice;
            let notice = logic::settings_notice(used, !self.messages.is_empty(), last_is_notice);
            self.settings_used = false;
            self.end_process(cx);
            if before.profile != after.profile {
                self.bound = None;
                self.resumable = false;
                self.load_stored(!self.loaded, cx);
            }
            self.auto_attempted = None;
            let notice_text = if before.profile != after.profile {
                tr().assistant_notice_agent(&self.profile.name)
            } else if logic::only_model_or_effort_changed(&before, &after) && !key_changed {
                tr().assistant_notice_model(&self.model_summary())
            } else {
                tr().assistant_notice_settings.to_string()
            };
            if notice {
                self.add_notice(notice_text, cx);
                self.settings_notice = self.messages.last().map(|message| message.id);
                self.settings_notice_agent = before.profile != after.profile;
            } else if last_is_notice
                && (before.profile != after.profile || !self.settings_notice_agent)
                && let Some(id) = self.settings_notice
            {
                self.settings_notice_agent = before.profile != after.profile;
                self.replace_notice(id, notice_text, cx);
            }
            self.start_lookup(cx);
            self.maybe_restore(cx);
        }
        cx.notify();
    }
}

pub(super) fn unread_after(unread: bool, open: bool, phase: &Phase) -> bool {
    match phase {
        Phase::Ready => unread || !open,
        phase if phase.is_busy() => false,
        _ => unread,
    }
}

pub(super) fn locate(command: &str) -> Lookup {
    locate_in(command, Environment::current())
}

pub(super) fn locate_in(command: &str, env: Environment) -> Lookup {
    match Invocation::resolve_in(command, Vec::new(), &[], env, Path::new(".")) {
        Ok(invocation) if invocation.program.is_file() => Lookup::Found,
        _ => Lookup::Missing,
    }
}

#[cfg(test)]
mod live;
#[cfg(test)]
mod tests;
