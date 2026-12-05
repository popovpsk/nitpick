use serde_json::{Value, json};

use crate::catalog::{EffortSupport, Model};
use crate::{Failure, FailureKind};

const MESSAGE_CHARS: usize = 400;

pub fn endpoint(base: &str, path: &str) -> String {
    format!("{}/{path}", base.trim().trim_end_matches('/'))
}

pub fn request_body(model: &str, messages: &[Value], tools: &Value, effort: Option<&str>) -> Value {
    let mut body = json!({
        "model": model,
        "messages": messages,
        "tools": tools,
        "stream": true,
    });
    if let Some(effort) = effort.map(str::trim).filter(|effort| !effort.is_empty()) {
        body["reasoning_effort"] = Value::String(effort.to_owned());
    }
    body
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Call {
    pub id: String,
    pub name: String,
    pub arguments: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Reply {
    pub text: String,
    pub calls: Vec<Call>,
    pub finish: Option<String>,
    pub reasoning: String,
}

impl Reply {
    pub fn message(&self) -> Value {
        if self.calls.is_empty() {
            return json!({"role": "assistant", "content": self.text});
        }
        let calls: Vec<Value> = self
            .calls
            .iter()
            .map(|call| {
                json!({
                    "id": call.id,
                    "type": "function",
                    "function": {"name": call.name, "arguments": call.arguments},
                })
            })
            .collect();
        let content = if self.text.is_empty() {
            Value::Null
        } else {
            Value::String(self.text.clone())
        };
        let mut message = json!({"role": "assistant", "content": content, "tool_calls": calls});
        if !self.reasoning.is_empty() {
            message["reasoning_content"] = Value::String(self.reasoning.clone());
        }
        message
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delta {
    Text(String),
    Thinking(String),
}

#[derive(Debug, Default)]
pub struct Decoder {
    pending: Vec<u8>,
    reply: Reply,
    done: bool,
}

impl Decoder {
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<Delta>, Failure> {
        self.pending.extend_from_slice(bytes);
        let mut deltas = Vec::new();
        while let Some(end) = self.pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            self.line(&String::from_utf8_lossy(&line), &mut deltas)?;
        }
        Ok(deltas)
    }

    pub fn text(&self) -> &str {
        &self.reply.text
    }

    pub fn finish(mut self) -> Result<Reply, Failure> {
        if !self.pending.is_empty() {
            let line = String::from_utf8_lossy(&std::mem::take(&mut self.pending)).into_owned();
            self.line(&line, &mut Vec::new())?;
        }
        for (index, call) in self.reply.calls.iter_mut().enumerate() {
            if call.id.is_empty() {
                call.id = format!("call_{index}");
            }
        }
        self.reply.calls.retain(|call| !call.name.is_empty());
        Ok(self.reply)
    }

    fn line(&mut self, line: &str, deltas: &mut Vec<Delta>) -> Result<(), Failure> {
        let line = line.trim_end_matches(['\r', '\n']);
        let Some(data) = line.strip_prefix("data:") else {
            return Ok(());
        };
        let data = data.trim();
        if data == "[DONE]" {
            self.done = true;
            return Ok(());
        }
        if self.done || data.is_empty() {
            return Ok(());
        }
        let Ok(chunk) = serde_json::from_str::<Value>(data) else {
            log::debug!("a stream line that is not JSON: {}", cut(data, 200));
            return Ok(());
        };
        if chunk.get("error").is_some_and(|error| !error.is_null()) {
            return Err(classify(None, &chunk));
        }
        let Some(choice) = chunk.pointer("/choices/0") else {
            return Ok(());
        };
        if let Some(reason) = choice.get("finish_reason").and_then(Value::as_str) {
            self.reply.finish = Some(reason.to_owned());
        }
        let Some(delta) = choice.get("delta") else {
            return Ok(());
        };
        for key in ["reasoning_content", "reasoning"] {
            if let Some(text) = delta.get(key).and_then(Value::as_str)
                && !text.is_empty()
            {
                if key == "reasoning_content" {
                    self.reply.reasoning.push_str(text);
                }
                deltas.push(Delta::Thinking(text.to_owned()));
                break;
            }
        }
        if let Some(text) = delta.get("content").and_then(Value::as_str)
            && !text.is_empty()
        {
            self.reply.text.push_str(text);
            deltas.push(Delta::Text(text.to_owned()));
        }
        if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
            for (position, call) in calls.iter().enumerate() {
                self.call_delta(position, call);
            }
        }
        Ok(())
    }

    fn call_delta(&mut self, position: usize, delta: &Value) {
        let index = delta
            .get("index")
            .and_then(Value::as_u64)
            .map_or(position, |index| index as usize);
        if index > 255 {
            return;
        }
        if self.reply.calls.len() <= index {
            self.reply.calls.resize_with(index + 1, Call::default);
        }
        let call = &mut self.reply.calls[index];
        if let Some(id) = delta.get("id").and_then(Value::as_str)
            && !id.is_empty()
            && call.id.is_empty()
        {
            call.id = id.to_owned();
        }
        if let Some(function) = delta.get("function") {
            if let Some(name) = function.get("name").and_then(Value::as_str)
                && call.name.is_empty()
            {
                call.name = name.to_owned();
            }
            match function.get("arguments") {
                Some(Value::String(part)) => call.arguments.push_str(part),
                Some(object @ Value::Object(_)) => call.arguments = object.to_string(),
                _ => {}
            }
        }
    }
}

pub fn whole_reply(body: &str) -> Result<(Reply, Option<String>), Failure> {
    let value: Value = serde_json::from_str(body).map_err(|_| Failure {
        kind: FailureKind::Other,
        message: format!(
            "The API answered something that is not JSON: {}",
            cut(body, 200)
        ),
    })?;
    if value.get("error").is_some_and(|error| !error.is_null()) {
        return Err(classify(None, &value));
    }
    let message = value
        .pointer("/choices/0/message")
        .cloned()
        .unwrap_or(Value::Null);
    let mut reply = Reply {
        text: message
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        calls: Vec::new(),
        finish: value
            .pointer("/choices/0/finish_reason")
            .and_then(Value::as_str)
            .map(str::to_owned),
        reasoning: message
            .get("reasoning_content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    };
    if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
        for (index, call) in calls.iter().enumerate() {
            let function = call.get("function").cloned().unwrap_or(Value::Null);
            let name = function
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let arguments = match function.get("arguments") {
                Some(Value::String(text)) => text.clone(),
                Some(other) if !other.is_null() => other.to_string(),
                _ => String::new(),
            };
            reply.calls.push(Call {
                id: call
                    .get("id")
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty())
                    .map_or_else(|| format!("call_{index}"), str::to_owned),
                name: name.to_owned(),
                arguments,
            });
        }
    }
    let thinking = ["reasoning_content", "reasoning"]
        .iter()
        .find_map(|key| message.get(*key).and_then(Value::as_str))
        .filter(|text| !text.is_empty())
        .map(str::to_owned);
    Ok((reply, thinking))
}

pub fn classify(status: Option<u16>, body: &Value) -> Failure {
    let error = body.get("error").unwrap_or(body);
    let message = match error {
        Value::String(text) => text.clone(),
        _ => error
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    };
    let code = ["code", "type"]
        .iter()
        .filter_map(|key| error.get(*key))
        .map(|value| match value {
            Value::String(text) => text.to_ascii_lowercase(),
            other => other.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ");
    failure(status, &message, &code)
}

pub fn classify_text(status: u16, body: &str) -> Failure {
    match serde_json::from_str::<Value>(body) {
        Ok(value) if value.is_object() => classify(Some(status), &value),
        _ => failure(Some(status), body.trim(), ""),
    }
}

fn failure(status: Option<u16>, message: &str, code: &str) -> Failure {
    let lower = message.to_ascii_lowercase();
    let kind = if code.contains("context_length")
        || code.contains("exceed_context")
        || (lower.contains("context")
            && ["length", "size", "too long", "exceed", "window"]
                .iter()
                .any(|word| lower.contains(word)))
    {
        FailureKind::ContextTooLong
    } else if matches!(status, Some(401 | 403))
        || code.contains("invalid_api_key")
        || code.contains("authentication")
        || lower.contains("incorrect api key")
        || lower.contains("invalid api key")
    {
        FailureKind::NotLoggedIn
    } else if code.contains("model_not_found")
        || (lower.contains("model")
            && [
                "does not exist",
                "not found",
                "unknown model",
                "no such model",
                "not exist",
            ]
            .iter()
            .any(|phrase| lower.contains(phrase)))
    {
        FailureKind::ModelNotFound
    } else if status == Some(429)
        || code.contains("insufficient_quota")
        || code.contains("rate_limit")
    {
        FailureKind::UsageLimit
    } else {
        FailureKind::Other
    };
    let shown = cut(message, MESSAGE_CHARS);
    let message = match (status, shown.is_empty()) {
        (Some(status), true) => format!("The API answered HTTP {status}."),
        (Some(status), false) => format!("The API answered HTTP {status}: {shown}"),
        (None, true) => "The API reported an error.".to_owned(),
        (None, false) => shown,
    };
    Failure { kind, message }
}

pub fn models(body: &str) -> Result<Vec<Model>, String> {
    let value: Value =
        serde_json::from_str(body).map_err(|_| format!("not a model list: {}", cut(body, 200)))?;
    let list = value
        .get("data")
        .or_else(|| value.get("models"))
        .and_then(Value::as_array)
        .ok_or_else(|| "the answer holds no model list".to_owned())?;
    let mut models: Vec<Model> = Vec::new();
    for entry in list {
        let id = entry
            .get("id")
            .or_else(|| entry.get("name"))
            .or_else(|| entry.get("model"))
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or_default();
        if id.is_empty() || models.iter().any(|model| model.id == id) {
            continue;
        }
        let owner = entry
            .get("owned_by")
            .and_then(Value::as_str)
            .filter(|owner| !owner.is_empty())
            .map(str::to_owned);
        models.push(Model {
            id: id.to_owned(),
            name: id.to_owned(),
            description: owner,
            is_default: false,
            effort: EffortSupport::Unknown,
        });
    }
    Ok(models)
}

pub fn cut(text: &str, limit: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.to_owned(),
    }
}
