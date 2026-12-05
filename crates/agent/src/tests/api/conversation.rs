use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::api::{self, Limits};
use crate::process::Environment;
use crate::registry::Registry;
use crate::{
    ApiAccess, Entry, EntryRole, Event, FailureKind, HarnessKind, Launch, Outcome, Session,
};

use super::{block, git_repo};

const WAIT: Duration = Duration::from_secs(30);

#[derive(Clone)]
enum Answer {
    Stream(Vec<Value>),
    Stall(Vec<Value>),
    Json(u16, String),
}

struct Seen {
    path: String,
    authorization: Option<String>,
    body: Value,
}

struct Server {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    fn bodies(&self) -> Vec<Value> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|seen| seen.body.clone())
            .collect()
    }

    fn paths(&self) -> Vec<String> {
        self.seen
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|seen| seen.path.clone())
            .collect()
    }
}

fn serve(answers: Vec<Answer>) -> Server {
    let listener = block(TcpListener::bind("127.0.0.1:0")).unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let queue = Arc::new(Mutex::new(VecDeque::from(answers)));
    let recorded = Arc::clone(&seen);
    net_runtime::handle().spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (recorded, queue) = (Arc::clone(&recorded), Arc::clone(&queue));
            tokio::spawn(async move { answer(stream, recorded, queue).await });
        }
    });
    Server { url, seen }
}

async fn answer(
    mut stream: TcpStream,
    seen: Arc<Mutex<Vec<Seen>>>,
    queue: Arc<Mutex<VecDeque<Answer>>>,
) {
    let mut bytes = Vec::new();
    let mut buffer = [0u8; 4096];
    let head_end = loop {
        let Ok(read) = stream.read(&mut buffer).await else {
            return;
        };
        if read == 0 {
            return;
        }
        bytes.extend_from_slice(&buffer[..read]);
        if let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            break end + 4;
        }
    };
    let head = String::from_utf8_lossy(&bytes[..head_end]).into_owned();
    let header = |name: &str| {
        head.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case(name)
                .then(|| value.trim().to_owned())
        })
    };
    let length: usize = header("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    while bytes.len() < head_end + length {
        let Ok(read) = stream.read(&mut buffer).await else {
            return;
        };
        if read == 0 {
            break;
        }
        bytes.extend_from_slice(&buffer[..read]);
    }
    let body = serde_json::from_slice(&bytes[head_end..]).unwrap_or(Value::Null);
    let path = head
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    seen.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(Seen {
            path,
            authorization: header("authorization"),
            body,
        });
    let next = queue
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .pop_front();
    let next = next.unwrap_or_else(|| {
        Answer::Json(
            500,
            r#"{"error":{"message":"no scripted answer"}}"#.to_owned(),
        )
    });
    match next {
        Answer::Json(status, body) => {
            let text = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(text.as_bytes()).await;
        }
        Answer::Stream(chunks) => {
            let _ = stream.write_all(SSE_HEAD.as_bytes()).await;
            for chunk in chunks {
                let _ = stream
                    .write_all(format!("data: {chunk}\n\n").as_bytes())
                    .await;
                let _ = stream.flush().await;
            }
            let _ = stream.write_all(b"data: [DONE]\n\n").await;
        }
        Answer::Stall(chunks) => {
            let _ = stream.write_all(SSE_HEAD.as_bytes()).await;
            for chunk in chunks {
                let _ = stream
                    .write_all(format!("data: {chunk}\n\n").as_bytes())
                    .await;
            }
            let _ = stream.flush().await;
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    }
    let _ = stream.shutdown().await;
}

const SSE_HEAD: &str =
    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";

fn text(content: &str) -> Value {
    json!({"choices": [{"delta": {"content": content}}]})
}

fn call(id: &str, name: &str, arguments: &str) -> Value {
    json!({"choices": [{"delta": {"tool_calls": [
        {"index": 0, "id": id, "type": "function", "function": {"name": name, "arguments": arguments}}
    ]}, "finish_reason": "tool_calls"}]})
}

fn launch(server: &Server, store: &Path, cwd: &Path, model: Option<&str>) -> Launch {
    Launch {
        kind: HarnessKind::Api,
        command: server.url.clone(),
        cwd: cwd.to_path_buf(),
        model: model.map(str::to_owned),
        effort: None,
        resume: None,
        history: false,
        instructions: "Be helpful.".to_owned(),
        scratch: PathBuf::new(),
        api: Some(ApiAccess {
            key: "sk-test".to_owned(),
            store: store.to_path_buf(),
        }),
    }
}

fn limits() -> Limits {
    Limits {
        idle: Duration::from_secs(20),
        tool: Duration::from_secs(20),
        ..Limits::default()
    }
}

#[test]
fn reasoning_effort_is_sent_only_when_configured() {
    let dir = tempfile::tempdir().unwrap();
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).unwrap();
    let store = dir.path().join("store");
    let server = serve(vec![
        Answer::Stream(vec![text("ok")]),
        Answer::Stream(vec![text("ok2")]),
    ]);

    let (session, events) = start(launch(&server, &store, &repo, Some("gpt-5")));
    session.prompt("hi".into());
    until(&events, turn_end);
    block(session.shutdown());

    let mut with_effort = launch(&server, &store, &repo, Some("gpt-5"));
    with_effort.effort = Some("high".into());
    let (session, events) = start(with_effort);
    session.prompt("deep".into());
    until(&events, turn_end);
    block(session.shutdown());

    let bodies = server.bodies();
    assert!(bodies[0].get("reasoning_effort").is_none());
    assert_eq!(bodies[1]["reasoning_effort"], "high");
}

fn start(launch: Launch) -> (Session, flume::Receiver<Event>) {
    api::start_in(
        Arc::new(Registry::default()),
        Environment::from_process(),
        launch,
        limits(),
    )
    .unwrap()
}

fn until(events: &flume::Receiver<Event>, last: impl Fn(&Event) -> bool) -> Vec<Event> {
    let mut seen = Vec::new();
    loop {
        let event = events
            .recv_timeout(WAIT)
            .unwrap_or_else(|_| panic!("no event in {WAIT:?} after {seen:?}"));
        let done = last(&event);
        seen.push(event);
        if done {
            return seen;
        }
    }
}

fn turn_end(event: &Event) -> bool {
    matches!(event, Event::TurnFinished(_))
}

fn session_id(events: &[Event]) -> String {
    events
        .iter()
        .find_map(|event| match event {
            Event::Session { id } => Some(id.clone()),
            _ => None,
        })
        .expect("a Session event")
}

#[test]
fn an_answer_streams_as_text_and_is_saved() {
    let server = serve(vec![Answer::Stream(vec![text("Hel"), text("lo")])]);
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("store");
    let (session, events) = start(launch(&server, &store, dir.path(), Some("m")));
    session.prompt("Hi".to_owned());
    let seen = until(&events, turn_end);
    let id = session_id(&seen);
    assert_eq!(
        &seen[1..],
        [
            Event::Text("Hel".to_owned()),
            Event::Text("lo".to_owned()),
            Event::TurnFinished(Outcome::Completed),
        ]
    );
    let body = &server.bodies()[0];
    assert_eq!(body["model"], "m");
    assert_eq!(body["stream"], true);
    assert_eq!(body["tools"].as_array().map(Vec::len), Some(2));
    assert_eq!(body["messages"][0]["role"], "system");
    assert!(
        body["messages"][0]["content"]
            .as_str()
            .unwrap()
            .starts_with("Be helpful.\n\n- In this session your tools are Bash and Read.")
    );
    assert_eq!(
        body["messages"][1],
        json!({"role": "user", "content": "Hi"})
    );
    let seen = server.seen.lock().unwrap_or_else(PoisonError::into_inner);
    assert_eq!(seen[0].path, "/v1/chat/completions");
    assert_eq!(seen[0].authorization.as_deref(), Some("Bearer sk-test"));
    drop(seen);
    let stored = crate::api::store::load(&store, &id).unwrap().unwrap();
    assert_eq!(stored.model, "m");
    assert_eq!(
        stored.messages.last(),
        Some(&json!({"role": "assistant", "content": "Hello"}))
    );
    block(session.shutdown());
    assert_eq!(
        until(&events, |event| matches!(event, Event::Exited(_))),
        [Event::Exited(None)]
    );
}

#[test]
fn a_tool_call_runs_and_its_output_goes_back_to_the_model() {
    let repo = git_repo();
    let server = serve(vec![
        Answer::Stream(vec![
            text("Looking."),
            call("c1", "git", r#"{"args":["log","--format=%s"]}"#),
        ]),
        Answer::Stream(vec![text("Found it.")]),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let (session, events) = start(launch(&server, dir.path(), repo.path(), Some("m")));
    session.prompt("What is the last commit?".to_owned());
    let seen = until(&events, turn_end);
    assert_eq!(
        &seen[1..],
        [
            Event::Text("Looking.".to_owned()),
            Event::ToolStarted {
                id: "tool-1".to_owned(),
                title: "git log --format=%s".to_owned(),
            },
            Event::ToolFinished {
                id: "tool-1".to_owned(),
                failed: false,
            },
            Event::Text("\n\nFound it.".to_owned()),
            Event::TurnFinished(Outcome::Completed),
        ]
    );
    let second = &server.bodies()[1]["messages"];
    let messages = second.as_array().unwrap();
    assert_eq!(messages[2]["tool_calls"][0]["id"], "c1");
    assert_eq!(
        messages[3],
        json!({"role": "tool", "tool_call_id": "c1", "content": "first subject\n"})
    );
}

#[test]
fn a_refused_key_fails_the_turn_and_drops_its_prompt() {
    let server = serve(vec![
        Answer::Json(
            401,
            r#"{"error":{"message":"Incorrect API key provided","code":"invalid_api_key"}}"#
                .to_owned(),
        ),
        Answer::Stream(vec![text("ok")]),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let (session, events) = start(launch(&server, dir.path(), dir.path(), Some("m")));
    session.prompt("first".to_owned());
    let seen = until(&events, turn_end);
    let Some(Event::TurnFinished(Outcome::Failed(failure))) = seen.last() else {
        panic!("{seen:?}");
    };
    assert_eq!(failure.kind, FailureKind::NotLoggedIn);
    session.prompt("second".to_owned());
    until(&events, turn_end);
    let messages = server.bodies()[1]["messages"].clone();
    assert_eq!(messages.as_array().map(Vec::len), Some(2));
    assert_eq!(messages[1]["content"], "second");
}

#[test]
fn a_resumed_session_sends_its_history_first_and_goes_on() {
    let server = serve(vec![
        Answer::Stream(vec![text("Hello")]),
        Answer::Stream(vec![text("Again")]),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let (session, events) = start(launch(&server, dir.path(), dir.path(), Some("m")));
    session.prompt("Hi".to_owned());
    let id = session_id(&until(&events, turn_end));
    block(session.shutdown());
    let resumed = Launch {
        resume: Some(id.clone()),
        history: true,
        ..launch(&server, dir.path(), dir.path(), None)
    };
    let (session, events) = start(resumed);
    let opened = until(&events, |event| matches!(event, Event::Session { .. }));
    assert_eq!(
        opened,
        [
            Event::History(vec![
                Entry {
                    role: EntryRole::User,
                    text: "Hi".to_owned(),
                },
                Entry {
                    role: EntryRole::Assistant,
                    text: "Hello".to_owned(),
                },
            ]),
            Event::Session { id },
        ]
    );
    session.prompt("More".to_owned());
    until(&events, turn_end);
    let body = &server.bodies()[1];
    assert_eq!(body["model"], "m");
    assert_eq!(body["messages"].as_array().map(Vec::len), Some(4));
}

#[test]
fn an_unknown_session_is_lost_without_a_session_event() {
    let server = serve(Vec::new());
    let dir = tempfile::tempdir().unwrap();
    let resumed = Launch {
        resume: Some("00000000-0000-4000-8000-000000000000".to_owned()),
        history: true,
        ..launch(&server, dir.path(), dir.path(), Some("m"))
    };
    let (_session, events) = start(resumed);
    let seen = until(&events, |event| matches!(event, Event::Exited(_)));
    let Event::TurnFinished(Outcome::Failed(failure)) = &seen[0] else {
        panic!("{seen:?}");
    };
    assert_eq!(failure.kind, FailureKind::SessionLost);
    assert!(matches!(seen[1], Event::Exited(Some(_))));
    assert!(server.paths().is_empty());
}

#[test]
fn a_stop_during_the_answer_keeps_the_partial_text() {
    let server = serve(vec![
        Answer::Stall(vec![text("Part")]),
        Answer::Stream(vec![text("Next")]),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let (session, events) = start(launch(&server, dir.path(), dir.path(), Some("m")));
    session.prompt("Long".to_owned());
    let first = until(&events, |event| matches!(event, Event::Text(_)));
    let id = session_id(&first);
    session.interrupt();
    assert_eq!(
        until(&events, turn_end),
        [Event::TurnFinished(Outcome::Interrupted)]
    );
    session.prompt("Go on".to_owned());
    until(&events, turn_end);
    let messages = server.bodies()[1]["messages"].clone();
    assert_eq!(messages[2], json!({"role": "assistant", "content": "Part"}));
    assert_eq!(messages[3]["content"], "Go on");
    let stored = crate::api::store::load(dir.path(), &id).unwrap().unwrap();
    assert_eq!(stored.messages.len(), 5);
}

#[test]
fn without_a_model_the_only_one_listed_is_used() {
    let server = serve(vec![
        Answer::Json(200, r#"{"data":[{"id":"only"}]}"#.to_owned()),
        Answer::Stream(vec![text("ok")]),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let (session, events) = start(launch(&server, dir.path(), dir.path(), None));
    session.prompt("Hi".to_owned());
    until(&events, turn_end);
    assert_eq!(server.paths(), ["/v1/models", "/v1/chat/completions"]);
    assert_eq!(server.bodies()[1]["model"], "only");
}

#[test]
fn without_a_model_and_several_listed_the_prompt_fails() {
    let server = serve(vec![Answer::Json(
        200,
        r#"{"data":[{"id":"a"},{"id":"b"}]}"#.to_owned(),
    )]);
    let dir = tempfile::tempdir().unwrap();
    let (session, events) = start(launch(&server, dir.path(), dir.path(), None));
    session.prompt("Hi".to_owned());
    let seen = until(&events, turn_end);
    let Some(Event::TurnFinished(Outcome::Failed(failure))) = seen.last() else {
        panic!("{seen:?}");
    };
    assert_eq!(failure.kind, FailureKind::ModelNotFound);
}

#[test]
fn an_address_that_is_not_http_is_refused_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let server = Server {
        url: "ftp://example.com/v1".to_owned(),
        seen: Arc::default(),
    };
    let (_session, events) = start(launch(&server, dir.path(), dir.path(), Some("m")));
    let seen = until(&events, |event| matches!(event, Event::Exited(_)));
    let Event::TurnFinished(Outcome::Failed(failure)) = &seen[0] else {
        panic!("{seen:?}");
    };
    assert_eq!(failure.kind, FailureKind::Other);
    assert!(failure.message.contains("ftp://example.com/v1"));
}

#[test]
fn a_stop_before_any_answer_drops_the_prompt() {
    let server = serve(vec![
        Answer::Stall(Vec::new()),
        Answer::Stream(vec![text("ok")]),
    ]);
    let dir = tempfile::tempdir().unwrap();
    let (session, events) = start(launch(&server, dir.path(), dir.path(), Some("m")));
    until(&events, |event| matches!(event, Event::Session { .. }));
    session.prompt("first".to_owned());
    while server.paths().is_empty() {
        std::thread::sleep(Duration::from_millis(20));
    }
    session.interrupt();
    assert_eq!(
        until(&events, turn_end),
        [Event::TurnFinished(Outcome::Interrupted)]
    );
    session.prompt("second".to_owned());
    until(&events, turn_end);
    let messages = server.bodies()[1]["messages"].clone();
    assert_eq!(messages.as_array().map(Vec::len), Some(2));
    assert_eq!(messages[1]["content"], "second");
}

#[test]
fn the_environment_key_goes_only_to_openai() {
    let env = Environment::merge(
        Vec::new(),
        &[("OPENAI_API_KEY".to_owned(), "sk-env".to_owned())],
        None,
    );
    assert_eq!(
        api::resolve_key(None, "https://api.openai.com/v1", &env).as_deref(),
        Some("sk-env")
    );
    assert_eq!(api::resolve_key(None, "", &env).as_deref(), Some("sk-env"));
    assert_eq!(
        api::resolve_key(None, "http://192.168.1.5:8080/v1", &env),
        None
    );
    assert_eq!(
        api::resolve_key(None, "https://openrouter.ai/api/v1", &env),
        None
    );
    assert_eq!(
        api::resolve_key(Some(" sk-own "), "http://192.168.1.5:8080/v1", &env).as_deref(),
        Some("sk-own")
    );
}
