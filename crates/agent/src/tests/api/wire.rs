use rstest::rstest;
use serde_json::json;

use crate::FailureKind;
use crate::api::wire::{self, Call, Decoder, Delta, Reply};

fn line(value: serde_json::Value) -> Vec<u8> {
    format!("data: {value}\n\n").into_bytes()
}

#[test]
fn a_stream_of_thinking_and_text_becomes_deltas_and_one_reply() {
    let mut decoder = Decoder::default();
    let mut deltas = decoder
        .push(&line(
            json!({"choices": [{"delta": {"reasoning_content": "hm"}}]}),
        ))
        .unwrap();
    deltas.extend(
        decoder
            .push(&line(json!({"choices": [{"delta": {"content": "Hel"}}]})))
            .unwrap(),
    );
    deltas.extend(
        decoder
            .push(&line(
                json!({"choices": [{"delta": {"content": "lo"}, "finish_reason": "stop"}]}),
            ))
            .unwrap(),
    );
    deltas.extend(decoder.push(b"data: [DONE]\n\n").unwrap());
    assert_eq!(
        deltas,
        [
            Delta::Thinking("hm".to_owned()),
            Delta::Text("Hel".to_owned()),
            Delta::Text("lo".to_owned()),
        ]
    );
    let reply = decoder.finish().unwrap();
    assert_eq!(reply.text, "Hello");
    assert_eq!(reply.finish.as_deref(), Some("stop"));
    assert!(reply.calls.is_empty());
}

#[test]
fn a_line_split_across_chunks_is_read_whole() {
    let mut decoder = Decoder::default();
    assert!(
        decoder
            .push(b"data: {\"choices\":[{\"delta\":{\"con")
            .unwrap()
            .is_empty()
    );
    let deltas = decoder.push(b"tent\":\"x\"}}]}\r\n\r\n").unwrap();
    assert_eq!(deltas, [Delta::Text("x".to_owned())]);
}

#[test]
fn the_reasoning_field_is_thinking_too() {
    let mut decoder = Decoder::default();
    let deltas = decoder
        .push(&line(
            json!({"choices": [{"delta": {"reasoning": "plan"}}]}),
        ))
        .unwrap();
    assert_eq!(deltas, [Delta::Thinking("plan".to_owned())]);
}

#[test]
fn tool_call_fragments_are_joined_by_index() {
    let mut decoder = Decoder::default();
    for chunk in [
        json!({"choices": [{"delta": {"tool_calls": [
            {"index": 0, "id": "c1", "type": "function", "function": {"name": "git", "arguments": ""}}
        ]}}]}),
        json!({"choices": [{"delta": {"tool_calls": [
            {"index": 0, "function": {"arguments": "{\"args\":"}}
        ]}}]}),
        json!({"choices": [{"delta": {"tool_calls": [
            {"index": 0, "function": {"arguments": "[\"log\"]}"}},
            {"index": 1, "id": "c2", "function": {"name": "list_dir", "arguments": "{}"}}
        ]}, "finish_reason": "tool_calls"}]}),
    ] {
        assert!(decoder.push(&line(chunk)).unwrap().is_empty());
    }
    let reply = decoder.finish().unwrap();
    assert_eq!(
        reply.calls,
        [
            Call {
                id: "c1".to_owned(),
                name: "git".to_owned(),
                arguments: "{\"args\":[\"log\"]}".to_owned(),
            },
            Call {
                id: "c2".to_owned(),
                name: "list_dir".to_owned(),
                arguments: "{}".to_owned(),
            },
        ]
    );
}

#[test]
fn a_call_without_an_id_gets_one_and_a_nameless_one_is_dropped() {
    let mut decoder = Decoder::default();
    decoder
        .push(&line(json!({"choices": [{"delta": {"tool_calls": [
            {"index": 0, "function": {"name": "list_dir", "arguments": {"path": "src"}}},
            {"index": 1, "function": {"arguments": "{}"}}
        ]}}]})))
        .unwrap();
    let reply = decoder.finish().unwrap();
    assert_eq!(
        reply.calls,
        [Call {
            id: "call_0".to_owned(),
            name: "list_dir".to_owned(),
            arguments: "{\"path\":\"src\"}".to_owned(),
        }]
    );
}

#[test]
fn an_error_in_the_stream_fails_the_turn() {
    let mut decoder = Decoder::default();
    let failure = decoder
        .push(&line(json!({"error": {
            "message": "the request exceeds the available context size",
            "type": "exceed_context_size_error"
        }})))
        .unwrap_err();
    assert_eq!(failure.kind, FailureKind::ContextTooLong);
}

#[test]
fn lines_that_are_not_data_or_not_json_are_skipped() {
    let mut decoder = Decoder::default();
    let deltas = decoder
        .push(b": keep-alive\n\nevent: ping\ndata: not json\n\n")
        .unwrap();
    assert!(deltas.is_empty());
    assert_eq!(decoder.finish().unwrap(), Reply::default());
}

#[test]
fn a_whole_reply_is_read_when_the_server_does_not_stream() {
    let body = json!({"choices": [{
        "message": {
            "content": "Checking.",
            "reasoning_content": "first",
            "tool_calls": [{"id": "x", "function": {"name": "git", "arguments": "{\"args\":[\"status\"]}"}}]
        },
        "finish_reason": "tool_calls"
    }]})
    .to_string();
    let (reply, thinking) = wire::whole_reply(&body).unwrap();
    assert_eq!(reply.text, "Checking.");
    assert_eq!(thinking.as_deref(), Some("first"));
    assert_eq!(reply.calls[0].name, "git");
    assert_eq!(reply.calls[0].id, "x");
}

#[rstest]
#[case::unauthorized(
    401,
    r#"{"error":{"message":"Incorrect API key provided","code":"invalid_api_key"}}"#,
    FailureKind::NotLoggedIn
)]
#[case::forbidden(403, "Forbidden", FailureKind::NotLoggedIn)]
#[case::model(
    404,
    r#"{"error":{"message":"The model `x` does not exist","code":"model_not_found"}}"#,
    FailureKind::ModelNotFound
)]
#[case::context(
    400,
    r#"{"error":{"message":"This model's maximum context length is 128000 tokens","code":"context_length_exceeded"}}"#,
    FailureKind::ContextTooLong
)]
#[case::llama_context(
    400,
    r#"{"error":{"code":400,"message":"the request exceeds the available context size, try increasing it","type":"exceed_context_size_error"}}"#,
    FailureKind::ContextTooLong
)]
#[case::quota(
    429,
    r#"{"error":{"message":"You exceeded your current quota","code":"insufficient_quota"}}"#,
    FailureKind::UsageLimit
)]
#[case::rate(429, "Too Many Requests", FailureKind::UsageLimit)]
#[case::gateway(502, "Bad Gateway", FailureKind::Other)]
#[case::wrong_path(404, "Not Found", FailureKind::Other)]
fn http_errors_are_classified(#[case] status: u16, #[case] body: &str, #[case] kind: FailureKind) {
    assert_eq!(wire::classify_text(status, body).kind, kind);
}

#[test]
fn the_message_names_the_status() {
    assert_eq!(
        wire::classify_text(502, "Bad Gateway").message,
        "The API answered HTTP 502: Bad Gateway"
    );
    assert_eq!(
        wire::classify_text(500, "").message,
        "The API answered HTTP 500."
    );
}

#[test]
fn a_model_list_is_read_from_data_or_models() {
    let models = wire::models(
        r#"{"object":"list","data":[{"id":"gpt-x","owned_by":"openai"},{"id":"gpt-x"},{"id":""},{"id":"b"}]}"#,
    )
    .unwrap();
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, ["gpt-x", "b"]);
    assert_eq!(models[0].description.as_deref(), Some("openai"));
    let ollama = wire::models(r#"{"models":[{"name":"llama3"}]}"#).unwrap();
    assert_eq!(ollama[0].id, "llama3");
    assert!(wire::models("<html>").is_err());
}

#[test]
fn a_reply_with_calls_becomes_an_assistant_message_with_tool_calls() {
    let reply = Reply {
        text: String::new(),
        calls: vec![Call {
            id: "c1".to_owned(),
            name: "git".to_owned(),
            arguments: "{}".to_owned(),
        }],
        finish: None,
        reasoning: String::new(),
    };
    assert_eq!(
        reply.message(),
        json!({
            "role": "assistant",
            "content": null,
            "tool_calls": [{"id": "c1", "type": "function", "function": {"name": "git", "arguments": "{}"}}]
        })
    );
}

#[rstest]
#[case::plain("http://h/v1", "http://h/v1/models")]
#[case::trailing_slash("http://h/v1/", "http://h/v1/models")]
#[case::spaces("  https://h/api/v1  ", "https://h/api/v1/models")]
fn the_endpoint_joins_without_a_double_slash(#[case] base: &str, #[case] expected: &str) {
    assert_eq!(wire::endpoint(base, "models"), expected);
}

#[test]
fn reasoning_content_goes_back_with_the_tool_calls_it_led_to() {
    let mut decoder = Decoder::default();
    decoder
        .push(&line(
            json!({"choices": [{"delta": {"reasoning_content": "check git"}}]}),
        ))
        .unwrap();
    decoder
        .push(&line(json!({"choices": [{"delta": {"tool_calls": [
            {"index": 0, "id": "c1", "function": {"name": "git", "arguments": "{}"}}
        ]}}]})))
        .unwrap();
    let message = decoder.finish().unwrap().message();
    assert_eq!(message["reasoning_content"], "check git");
}

#[test]
fn request_body_omits_reasoning_effort_unless_set() {
    let tools = json!([]);
    let plain = wire::request_body("m", &[], &tools, None);
    assert!(plain.get("reasoning_effort").is_none());
    let blank = wire::request_body("m", &[], &tools, Some("   "));
    assert!(blank.get("reasoning_effort").is_none());
    let set = wire::request_body("m", &[], &tools, Some("  high "));
    assert_eq!(set["reasoning_effort"], "high");
}

#[test]
fn reasoning_under_another_name_is_shown_but_not_sent_back() {
    let mut decoder = Decoder::default();
    decoder
        .push(&line(
            json!({"choices": [{"delta": {"reasoning": "plan"}}]}),
        ))
        .unwrap();
    decoder
        .push(&line(json!({"choices": [{"delta": {"tool_calls": [
            {"index": 0, "id": "c1", "function": {"name": "git", "arguments": "{}"}}
        ]}}]})))
        .unwrap();
    assert!(
        decoder
            .finish()
            .unwrap()
            .message()
            .get("reasoning_content")
            .is_none()
    );
}
