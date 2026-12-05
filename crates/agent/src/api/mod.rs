pub mod store;
pub mod tools;
pub mod wire;

use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use crate::catalog::Model;
use crate::process::Environment;
use crate::registry::Registry;
use crate::session::{self, Channels, Command, Session};
use crate::{Error, Event, Failure, FailureKind, Launch, Outcome};

use self::store::Stored;
use self::tools::Tools;
use self::wire::{Decoder, Delta, Reply};

pub const DEFAULT_URL: &str = "https://api.openai.com/v1";
pub const KEY_VARIABLE: &str = "OPENAI_API_KEY";

pub const TOOLS_NOTE: &str = "\
- In this session your tools are Bash and Read. Bash is a read-only shell: git with its reading
  commands, rg, grep, find, ls, tree, cat, head, tail, sed -n, nl, wc, sort, uniq and echo, joined
  with |, && and ;. Nothing can write files, and every path stays inside the repository.
- Search before you read: rg -n finds the lines (rg -l the files), then Read with offset and limit
  shows only the part you need. Avoid reading whole large files.
";

const STOPPED_TOOL: &str = "The user stopped the answer before this ran.";
const NOT_RESPONDING: &str = "The assistant is not responding.";

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub connect: Duration,
    pub idle: Duration,
    pub models: Duration,
    pub tool: Duration,
    pub rounds: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(15),
            idle: Duration::from_secs(600),
            models: Duration::from_secs(10),
            tool: Duration::from_secs(60),
            rounds: 100,
        }
    }
}

pub fn start_in(
    registry: Arc<Registry>,
    env: Environment,
    launch: Launch,
    limits: Limits,
) -> Result<(Session, flume::Receiver<Event>), Error> {
    if !launch.scratch.as_os_str().is_empty() {
        std::fs::create_dir_all(&launch.scratch)?;
    }
    let key = resolve_key(
        launch.api.as_ref().map(|api| api.key.as_str()),
        &launch.command,
        &env,
    );
    let http = match Http::new(&launch.command, key, limits) {
        Ok(http) => http,
        Err(failure) => return Ok(session::refused(failure)),
    };
    Ok(session::start_task(registry, move |channels| {
        Box::pin(async move { converse(launch, env, http, limits, channels).await })
    }))
}

pub const OPENAI_HOST: &str = "api.openai.com";

pub fn resolve_key(given: Option<&str>, command: &str, env: &Environment) -> Option<String> {
    let given = given
        .map(str::trim)
        .filter(|key| !key.is_empty())
        .map(str::to_owned);
    if given.is_some() {
        return given;
    }
    let openai = reqwest::Url::parse(base_url(command))
        .ok()
        .is_some_and(|url| url.scheme() == "https" && url.host_str() == Some(OPENAI_HOST));
    if !openai {
        return None;
    }
    env.get(KEY_VARIABLE)
        .map(|value| value.to_string_lossy().trim().to_owned())
        .filter(|key| !key.is_empty())
}

pub fn base_url(command: &str) -> &str {
    let command = command.trim();
    if command.is_empty() {
        DEFAULT_URL
    } else {
        command
    }
}

pub struct Http {
    client: reqwest::Client,
    base: String,
    key: Option<String>,
    limits: Limits,
}

impl Http {
    pub fn new(command: &str, key: Option<String>, limits: Limits) -> Result<Self, Failure> {
        let base = base_url(command).trim_end_matches('/').to_owned();
        let url = reqwest::Url::parse(&base)
            .ok()
            .filter(|url| matches!(url.scheme(), "http" | "https") && url.host().is_some())
            .ok_or_else(|| other(format!("`{base}` is not an http(s) address of an API.")))?;
        let client = http_client::builder("nitpick")
            .map_err(|error| other(format!("Cannot set up HTTP: {error}")))?
            .connect_timeout(limits.connect)
            .read_timeout(limits.idle)
            .redirect(http_client::same_host_redirects(&url))
            .build()
            .map_err(|error| other(format!("Cannot set up HTTP: {error}")))?;
        Ok(Self {
            client,
            base,
            key,
            limits,
        })
    }

    fn authorized(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.key {
            Some(key) => request.bearer_auth(key),
            None => request,
        }
    }

    async fn chat(&self, body: &Value) -> Result<reqwest::Response, Failure> {
        let request = self
            .client
            .post(wire::endpoint(&self.base, "chat/completions"))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .header(
                reqwest::header::ACCEPT,
                "text/event-stream, application/json",
            )
            .body(body.to_string());
        self.authorized(request)
            .send()
            .await
            .map_err(|error| transport(&error))
    }

    pub async fn models(&self) -> Result<Vec<Model>, Failure> {
        let request = self
            .client
            .get(wire::endpoint(&self.base, "models"))
            .timeout(self.limits.models);
        let response = self
            .authorized(request)
            .send()
            .await
            .map_err(|error| transport(&error))?;
        let status = response.status();
        let body = response.text().await.map_err(|error| transport(&error))?;
        if !status.is_success() {
            return Err(wire::classify_text(status.as_u16(), &body));
        }
        wire::models(&body).map_err(other)
    }
}

fn transport(error: &reqwest::Error) -> Failure {
    if error.is_timeout() {
        return other(NOT_RESPONDING.to_owned());
    }
    let mut message = error.to_string();
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        message.push_str(": ");
        message.push_str(&cause.to_string());
        source = cause.source();
    }
    other(format!("Cannot reach the API: {message}"))
}

fn other(message: String) -> Failure {
    Failure {
        kind: FailureKind::Other,
        message,
    }
}

enum Waited<T> {
    Done(T),
    Interrupted,
    Shutdown,
}

struct Inbox {
    commands: flume::Receiver<Command>,
    events: flume::Sender<Event>,
    queue: VecDeque<String>,
}

impl Inbox {
    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }

    fn cancel_oldest(&mut self) {
        if self.queue.pop_front().is_some() {
            self.emit(Event::TurnFinished(Outcome::Cancelled));
        }
    }

    fn drain(&mut self) -> bool {
        while let Ok(command) = self.commands.try_recv() {
            match command {
                Command::Prompt(text) => self.queue.push_back(text),
                Command::Interrupt => self.cancel_oldest(),
                Command::Shutdown => return false,
            }
        }
        true
    }

    async fn wait<T>(&mut self, turn: bool, future: impl Future<Output = T>) -> Waited<T> {
        let mut future = std::pin::pin!(future);
        loop {
            tokio::select! {
                value = &mut future => return Waited::Done(value),
                command = self.commands.recv_async() => match command {
                    Ok(Command::Prompt(text)) => self.queue.push_back(text),
                    Ok(Command::Interrupt) if turn => return Waited::Interrupted,
                    Ok(Command::Interrupt) => self.cancel_oldest(),
                    Ok(Command::Shutdown) | Err(_) => return Waited::Shutdown,
                },
            }
        }
    }

    fn fail_queued(&mut self, failure: &Failure, at_least_one: bool) {
        let mut answered = 0;
        while self.queue.pop_front().is_some() {
            self.emit(Event::TurnFinished(Outcome::Failed(failure.clone())));
            answered += 1;
        }
        if answered == 0 && at_least_one {
            self.emit(Event::TurnFinished(Outcome::Failed(failure.clone())));
        }
    }
}

enum Flow {
    Go,
    Shutdown,
}

enum Streamed {
    Reply(Reply),
    Interrupted(String),
    Shutdown(String),
}

struct Conversation {
    id: String,
    stored: Stored,
    effort: Option<String>,
    store: Option<PathBuf>,
    http: Http,
    tools: Tools,
    schemas: Value,
    limits: Limits,
    inbox: Inbox,
    tool_seq: u64,
}

async fn converse(
    launch: Launch,
    env: Environment,
    http: Http,
    limits: Limits,
    channels: Channels,
) -> Option<String> {
    let mut inbox = Inbox {
        commands: channels.commands,
        events: channels.events,
        queue: VecDeque::new(),
    };
    let store = launch
        .api
        .as_ref()
        .map(|api| api.store.clone())
        .filter(|path| !path.as_os_str().is_empty());
    if let Some(store) = store.clone() {
        let _ = net_runtime::unblock(move || store::prune(&store, store::KEEP, SystemTime::now()))
            .await;
    }
    let (id, mut stored) = match &launch.resume {
        Some(id) => {
            let loaded = match store.clone() {
                Some(store) => {
                    let id = id.clone();
                    net_runtime::unblock(move || store::load(&store, &id)).await
                }
                None => Ok(None),
            };
            match loaded {
                Ok(Some(stored)) => (id.clone(), stored),
                Ok(None) => {
                    let failure = Failure {
                        kind: FailureKind::SessionLost,
                        message: "The saved conversation was not found.".to_owned(),
                    };
                    if !inbox.drain() {
                        return None;
                    }
                    inbox.fail_queued(&failure, true);
                    return Some(failure.message);
                }
                Err(error) => {
                    let failure = Failure {
                        kind: FailureKind::SessionLost,
                        message: format!("Cannot read the saved conversation: {error}"),
                    };
                    if !inbox.drain() {
                        return None;
                    }
                    inbox.fail_queued(&failure, true);
                    return Some(failure.message);
                }
            }
        }
        None => {
            let mut messages = Vec::new();
            let system = system_text(&launch.instructions);
            if !system.is_empty() {
                messages.push(json!({"role": "system", "content": system}));
            }
            let stored = Stored {
                version: store::VERSION,
                model: String::new(),
                messages,
            };
            (uuid::Uuid::new_v4().to_string(), stored)
        }
    };
    if launch.history && launch.resume.is_some() {
        inbox.emit(Event::History(store::history(&stored.messages)));
    }
    let chosen = launch
        .model
        .as_deref()
        .map(str::trim)
        .filter(|model| !model.is_empty())
        .or_else(|| Some(stored.model.trim()).filter(|model| !model.is_empty()))
        .map(str::to_owned);
    let model = match chosen {
        Some(model) => model,
        None => match inbox.wait(false, http.models()).await {
            Waited::Done(Ok(models)) if models.len() == 1 => models[0].id.clone(),
            Waited::Done(Ok(models)) => {
                let failure = Failure {
                    kind: FailureKind::ModelNotFound,
                    message: format!(
                        "No model is chosen for this assistant, and the API offers {}. Choose one in the settings.",
                        models.len()
                    ),
                };
                if !inbox.drain() {
                    return None;
                }
                inbox.fail_queued(&failure, true);
                return Some(failure.message);
            }
            Waited::Done(Err(failure)) => {
                if !inbox.drain() {
                    return None;
                }
                inbox.fail_queued(&failure, true);
                return Some(failure.message);
            }
            Waited::Interrupted | Waited::Shutdown => return None,
        },
    };
    stored.model = model;
    let effort = launch
        .effort
        .as_deref()
        .map(str::trim)
        .filter(|effort| !effort.is_empty())
        .map(str::to_owned);
    let mut conversation = Conversation {
        id,
        stored,
        effort,
        store,
        http,
        tools: Tools::new(&launch.cwd, env, limits.tool),
        schemas: tools::schemas(),
        limits,
        inbox,
        tool_seq: 0,
    };
    conversation.save().await;
    conversation.inbox.emit(Event::Session {
        id: conversation.id.clone(),
    });
    conversation.run().await
}

pub fn system_text(instructions: &str) -> String {
    let instructions = instructions.trim_end();
    if instructions.is_empty() {
        return String::new();
    }
    format!("{instructions}\n\n{TOOLS_NOTE}")
}

impl Conversation {
    async fn run(&mut self) -> Option<String> {
        loop {
            if !self.inbox.drain() {
                return None;
            }
            if let Some(text) = self.inbox.queue.pop_front() {
                match self.turn(text).await {
                    Flow::Go => continue,
                    Flow::Shutdown => return None,
                }
            }
            match self.inbox.commands.recv_async().await {
                Ok(Command::Prompt(text)) => self.inbox.queue.push_back(text),
                Ok(Command::Interrupt) => self.inbox.cancel_oldest(),
                Ok(Command::Shutdown) | Err(_) => return None,
            }
        }
    }

    async fn save(&self) {
        let Some(store) = self.store.clone() else {
            return;
        };
        let (id, stored) = (self.id.clone(), self.stored.clone());
        let saved = net_runtime::unblock(move || store::save(&store, &id, &stored)).await;
        if let Err(error) = saved {
            log::warn!("saving the assistant's conversation: {error}");
        }
    }

    async fn finish(&mut self, outcome: Outcome) -> Flow {
        self.save().await;
        self.inbox.emit(Event::TurnFinished(outcome));
        Flow::Go
    }

    async fn turn(&mut self, text: String) -> Flow {
        let checkpoint = self.stored.messages.len();
        self.stored
            .messages
            .push(json!({"role": "user", "content": text}));
        let mut texted = false;
        for _ in 0..self.limits.rounds {
            let reply = match self.stream(&mut texted).await {
                Ok(Streamed::Reply(reply)) => reply,
                Ok(Streamed::Interrupted(partial)) => {
                    self.keep_partial(partial, checkpoint);
                    return self.finish(Outcome::Interrupted).await;
                }
                Ok(Streamed::Shutdown(partial)) => {
                    self.keep_partial(partial, checkpoint);
                    self.save().await;
                    return Flow::Shutdown;
                }
                Err(failure) => {
                    self.stored.messages.truncate(checkpoint);
                    return self.finish(Outcome::Failed(failure)).await;
                }
            };
            self.stored.messages.push(reply.message());
            if reply.calls.is_empty() {
                return self.finish(Outcome::Completed).await;
            }
            for (index, call) in reply.calls.iter().enumerate() {
                self.tool_seq += 1;
                let event_id = format!("tool-{}", self.tool_seq);
                self.inbox.emit(Event::ToolStarted {
                    id: event_id.clone(),
                    title: tools::title(&call.name, &call.arguments),
                });
                let waited = self
                    .inbox
                    .wait(true, self.tools.run(&call.name, &call.arguments))
                    .await;
                match waited {
                    Waited::Done(ran) => {
                        self.stored.messages.push(json!({
                            "role": "tool",
                            "tool_call_id": call.id,
                            "content": ran.output,
                        }));
                        self.inbox.emit(Event::ToolFinished {
                            id: event_id,
                            failed: ran.failed,
                        });
                    }
                    stopped @ (Waited::Interrupted | Waited::Shutdown) => {
                        self.inbox.emit(Event::ToolFinished {
                            id: event_id,
                            failed: true,
                        });
                        for rest in &reply.calls[index..] {
                            self.stored.messages.push(json!({
                                "role": "tool",
                                "tool_call_id": rest.id,
                                "content": STOPPED_TOOL,
                            }));
                        }
                        if matches!(stopped, Waited::Shutdown) {
                            self.save().await;
                            return Flow::Shutdown;
                        }
                        return self.finish(Outcome::Interrupted).await;
                    }
                }
            }
        }
        self.inbox.emit(Event::Notice(format!(
            "The assistant stopped after {} rounds of tool calls in one answer.",
            self.limits.rounds
        )));
        self.finish(Outcome::Completed).await
    }

    fn keep_partial(&mut self, partial: String, checkpoint: usize) {
        if !partial.trim().is_empty() {
            self.stored
                .messages
                .push(json!({"role": "assistant", "content": partial}));
        } else if self.stored.messages.len() == checkpoint + 1 {
            self.stored.messages.truncate(checkpoint);
        }
    }

    async fn stream(&mut self, texted: &mut bool) -> Result<Streamed, Failure> {
        let body = wire::request_body(
            &self.stored.model,
            &self.stored.messages,
            &self.schemas,
            self.effort.as_deref(),
        );
        let response = match self.inbox.wait(true, self.http.chat(&body)).await {
            Waited::Done(response) => response?,
            Waited::Interrupted => return Ok(Streamed::Interrupted(String::new())),
            Waited::Shutdown => return Ok(Streamed::Shutdown(String::new())),
        };
        let status = response.status();
        let streaming = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.contains("text/event-stream"));
        if !status.is_success() || !streaming {
            let body = match self.inbox.wait(true, response.text()).await {
                Waited::Done(body) => body.map_err(|error| transport(&error))?,
                Waited::Interrupted => return Ok(Streamed::Interrupted(String::new())),
                Waited::Shutdown => return Ok(Streamed::Shutdown(String::new())),
            };
            if !status.is_success() {
                return Err(wire::classify_text(status.as_u16(), &body));
            }
            let (reply, thinking) = wire::whole_reply(&body)?;
            if let Some(thinking) = thinking {
                self.inbox.emit(Event::Thinking(thinking));
            }
            let mut separate = *texted;
            self.emit_text(&reply.text, &mut separate, texted);
            return Ok(Streamed::Reply(reply));
        }
        let mut response = response;
        let mut decoder = Decoder::default();
        let mut separate = *texted;
        loop {
            let chunk = match self.inbox.wait(true, response.chunk()).await {
                Waited::Done(chunk) => chunk.map_err(|error| transport(&error))?,
                Waited::Interrupted => {
                    return Ok(Streamed::Interrupted(decoder.text().to_owned()));
                }
                Waited::Shutdown => return Ok(Streamed::Shutdown(decoder.text().to_owned())),
            };
            let Some(bytes) = chunk else {
                break;
            };
            for delta in decoder.push(&bytes)? {
                match delta {
                    Delta::Thinking(text) => self.inbox.emit(Event::Thinking(text)),
                    Delta::Text(text) => self.emit_text(&text, &mut separate, texted),
                }
            }
        }
        Ok(Streamed::Reply(decoder.finish()?))
    }

    fn emit_text(&self, text: &str, separate: &mut bool, texted: &mut bool) {
        if text.is_empty() {
            return;
        }
        let text = if std::mem::take(separate) {
            format!("\n\n{text}")
        } else {
            text.to_owned()
        };
        *texted = true;
        self.inbox.emit(Event::Text(text));
    }
}
