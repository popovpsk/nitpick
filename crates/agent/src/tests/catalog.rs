use std::ffi::OsString;

use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, duplex, split};

use crate::catalog::{
    EffortOption, EffortSupport, Model, acp_models, api_effort_options, claude_models,
    codex_models, effort_label, opencode_models, parse_acp, parse_acp_effort, parse_claude,
    parse_codex_page, parse_pi, pi_models,
};
use crate::lines::Lines;
use crate::{HarnessKind, Launch};

const CLAUDE_MODELS: &str = include_str!("../fixtures/claude/models.jsonl");

fn model(id: &str, name: &str, description: Option<&str>, is_default: bool) -> Model {
    Model {
        id: id.to_owned(),
        name: name.to_owned(),
        description: description.map(str::to_owned),
        is_default,
        effort: EffortSupport::Unknown,
    }
}

fn model_with_effort(
    id: &str,
    name: &str,
    description: Option<&str>,
    is_default: bool,
    effort: EffortSupport,
) -> Model {
    Model {
        effort,
        ..model(id, name, description, is_default)
    }
}

fn launch() -> Launch {
    Launch {
        kind: HarnessKind::Acp(crate::AcpFlavor::Generic),
        command: "agent".into(),
        cwd: std::env::temp_dir(),
        model: None,
        effort: None,
        resume: None,
        history: false,
        instructions: String::new(),
        scratch: Default::default(),
        api: None,
    }
}

fn recorded_reply() -> Value {
    let last = CLAUDE_MODELS.lines().last().unwrap();
    serde_json::from_str(last).unwrap()
}

#[test]
fn the_recorded_claude_reply_gives_ids_names_and_the_default() {
    let reply = recorded_reply();
    let models = parse_claude(&reply["response"]["response"]);
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "opus",
            "fable",
            "sonnet",
            "haiku",
            "claude-fable-5-1",
            "claude-haiku-4-5-20251001",
            "claude-sonnet-5",
            "claude-opus-5",
            "claude-fable-5",
            "claude-opus-4-8",
            "claude-opus-4-7",
            "claude-opus-4-6",
            "claude-sonnet-4-6",
        ]
    );
    assert!(!ids.contains(&"default"));
    let opus = models.iter().find(|model| model.id == "opus").unwrap();
    assert_eq!(
        opus,
        &model_with_effort(
            "opus",
            "Opus 5.5",
            Some("For complex work and everyday tasks"),
            true,
            EffortSupport::Known(
                ["low", "medium", "high", "xhigh", "max"]
                    .into_iter()
                    .map(|id| EffortOption {
                        id: id.to_owned(),
                        name: effort_label(id),
                        description: None,
                        is_default: false,
                    })
                    .collect()
            ),
        )
    );
    let opus46 = models
        .iter()
        .find(|model| model.id == "claude-opus-4-6")
        .unwrap();
    assert_eq!(
        opus46.effort,
        EffortSupport::Known(
            ["low", "medium", "high", "max"]
                .into_iter()
                .map(|id| EffortOption {
                    id: id.to_owned(),
                    name: effort_label(id),
                    description: None,
                    is_default: false,
                })
                .collect()
        )
    );
    let haiku45 = models
        .iter()
        .find(|model| model.id == "claude-haiku-4-5-20251001")
        .unwrap();
    assert_eq!(haiku45.effort, EffortSupport::Unsupported);
    assert_eq!(models.iter().filter(|model| model.is_default).count(), 1);
}

#[test]
fn a_claude_reply_without_models_is_empty() {
    assert!(parse_claude(&json!({"commands": []})).is_empty());
    assert!(parse_claude(&json!({"models": "none"})).is_empty());
}

#[test]
fn claude_entries_without_a_value_are_skipped_and_a_name_falls_back_to_the_value() {
    let reply = json!({"models": [
        {"displayName": "Nameless"},
        {"value": "x", "description": "  "},
    ]});
    assert_eq!(
        parse_claude(&reply),
        [model_with_effort(
            "x",
            "x",
            None,
            false,
            EffortSupport::Unsupported
        )]
    );
}

async fn peer_answers_claude(reply: String) -> Result<Vec<Model>, String> {
    let (ours, theirs) = duplex(1 << 20);
    let (reader, writer) = split(ours);
    let (peer_reader, mut peer_writer) = split(theirs);
    let peer = tokio::spawn(async move {
        let mut lines = Lines::new(peer_reader);
        let request: Value =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(request["type"], "control_request");
        assert_eq!(request["request"]["subtype"], "initialize");
        assert_eq!(request["request_id"], "init-1");
        peer_writer.write_all(reply.as_bytes()).await.unwrap();
        peer_writer.shutdown().await.unwrap();
    });
    let result = claude_models(reader, writer).await;
    peer.await.unwrap();
    result
}

#[tokio::test]
async fn claude_is_asked_with_an_initialize_request_and_hook_frames_are_skipped() {
    let models = peer_answers_claude(CLAUDE_MODELS.to_owned()).await.unwrap();
    assert!(models.iter().any(|model| model.id == "sonnet"));
}

#[tokio::test]
async fn claude_answers_to_other_requests_are_ignored() {
    let other = json!({"type": "control_response", "response": {"subtype": "success", "request_id": "other", "response": {"models": [{"value": "wrong"}]}}});
    let reply = format!("{other}\n{CLAUDE_MODELS}");
    let models = peer_answers_claude(reply).await.unwrap();
    assert!(models.iter().all(|model| model.id != "wrong"));
}

#[tokio::test]
async fn a_claude_refusal_and_an_early_exit_are_errors() {
    let refusal = json!({"type": "control_response", "response": {"subtype": "error", "request_id": "init-1", "error": "not ready"}});
    assert_eq!(
        peer_answers_claude(format!("{refusal}\n"))
            .await
            .unwrap_err(),
        "not ready"
    );
    assert!(peer_answers_claude(String::new()).await.is_err());
}

#[test]
fn opencode_verbose_output_gives_provider_slash_id_and_the_name() {
    let output = "\
opencode/big-pickle
{
  \"id\": \"big-pickle\",
  \"providerID\": \"opencode\",
  \"name\": \"Big Pickle\",
  \"limit\": {
    \"context\": 1
  }
}
deepseek/deepseek-flash
{
  \"id\": \"deepseek-flash\",
  \"providerID\": \"deepseek\",
  \"name\": \"DeepSeek V4.1 Flash\"
}
";
    assert_eq!(
        opencode_models(output),
        [
            model("opencode/big-pickle", "Big Pickle", Some("opencode"), false),
            model(
                "deepseek/deepseek-flash",
                "DeepSeek V4.1 Flash",
                Some("deepseek"),
                false
            ),
        ]
    );
}

#[test]
fn opencode_plain_output_is_the_fallback() {
    let output = "opencode/a\nnot a model line\nllama-cpp/qwen\n";
    assert_eq!(
        opencode_models(output),
        [
            model("opencode/a", "opencode/a", None, false),
            model("llama-cpp/qwen", "llama-cpp/qwen", None, false),
        ]
    );
    assert!(opencode_models("").is_empty());
}

fn config_options_reply() -> Value {
    json!({
        "sessionId": "s",
        "configOptions": [
            {"id": "mode", "category": "mode", "options": [{"value": "build"}]},
            {"id": "model", "category": "model", "currentValue": "b/two", "options": [
                {"value": "a/one", "name": "One"},
                {"group": "g", "options": [
                    {"value": "b/two", "name": "Two", "description": "second"}
                ]}
            ]}
        ],
        "models": {
            "currentModelId": "unused",
            "availableModels": [{"modelId": "unused", "name": "Unused"}]
        }
    })
}

#[test]
fn acp_config_options_win_and_groups_are_flattened() {
    assert_eq!(
        parse_acp(&config_options_reply()),
        [
            model("a/one", "One", None, false),
            model_with_effort(
                "b/two",
                "Two",
                Some("second"),
                true,
                EffortSupport::Unsupported,
            ),
        ]
    );
}

#[test]
fn acp_thought_level_attaches_to_the_active_model() {
    let reply = json!({
        "sessionId": "s",
        "configOptions": [
            {
                "id": "model",
                "category": "model",
                "currentValue": "m1",
                "options": [
                    {"value": "m1", "name": "M1"},
                    {"value": "m2", "name": "M2"}
                ]
            },
            {
                "id": "effort",
                "category": "thought_level",
                "currentValue": "high",
                "options": [
                    {"value": "low", "name": "Low"},
                    {"group": "deep", "options": [
                        {"value": "high", "name": "High", "description": "deep"}
                    ]}
                ]
            }
        ]
    });
    let models = parse_acp(&reply);
    assert_eq!(
        models[0].effort,
        EffortSupport::Known(vec![
            EffortOption {
                id: "low".into(),
                name: "Low".into(),
                description: None,
                is_default: false,
            },
            EffortOption {
                id: "high".into(),
                name: "High".into(),
                description: Some("deep".into()),
                is_default: true,
            },
        ])
    );
    assert_eq!(models[1].effort, EffortSupport::Unknown);
    assert_eq!(parse_acp_effort(&reply), models[0].effort);
}

#[test]
fn opencode_verbose_variants_are_parsed_without_disabled_entries() {
    let output = "\
openai/gpt-5
{
  \"id\": \"gpt-5\",
  \"providerID\": \"openai\",
  \"name\": \"GPT 5\",
  \"variants\": {
    \"high\": {},
    \"low\": {},
    \"fast\": {\"disabled\": true},
    \"custom\": {}
  }
}
";
    let models = opencode_models(output);
    assert_eq!(
        models[0].effort,
        EffortSupport::Known(vec![
            EffortOption {
                id: "low".into(),
                name: "Low".into(),
                description: None,
                is_default: false,
            },
            EffortOption {
                id: "high".into(),
                name: "High".into(),
                description: None,
                is_default: false,
            },
            EffortOption {
                id: "custom".into(),
                name: "Custom".into(),
                description: None,
                is_default: false,
            },
        ])
    );
}

#[test]
fn codex_and_pi_and_api_effort_metadata_is_parsed() {
    let page = json!({
        "data": [
            {
                "id": "gpt-6",
                "model": "gpt-6",
                "displayName": "GPT 6",
                "defaultReasoningEffort": "medium",
                "supportedReasoningEfforts": [
                    {"reasoningEffort": "low", "description": "Fast"},
                    {"reasoningEffort": "medium", "description": "Balanced"}
                ]
            },
            {
                "id": "gpt-plain",
                "supportedReasoningEfforts": []
            }
        ]
    });
    let (codex, _) = parse_codex_page(&page);
    assert_eq!(
        codex[0].effort,
        EffortSupport::Known(vec![
            EffortOption {
                id: "low".into(),
                name: "Low".into(),
                description: Some("Fast".into()),
                is_default: false,
            },
            EffortOption {
                id: "medium".into(),
                name: "Medium".into(),
                description: Some("Balanced".into()),
                is_default: true,
            },
        ])
    );
    assert_eq!(codex[1].effort, EffortSupport::Unsupported);

    let pi = parse_pi(&json!({"models": [
        {"id": "reasoner", "provider": "p", "reasoning": true},
        {"id": "plain", "provider": "p", "reasoning": false},
        {"id": "unknown", "provider": "p"}
    ]}));
    assert!(matches!(pi[0].effort, EffortSupport::Known(ref v) if v.len() == 6));
    assert_eq!(pi[1].effort, EffortSupport::Unsupported);
    assert_eq!(pi[2].effort, EffortSupport::Unknown);

    let api_options = api_effort_options();
    let api_ids: Vec<&str> = api_options.iter().map(|opt| opt.id.as_str()).collect();
    assert_eq!(
        api_ids,
        ["none", "minimal", "low", "medium", "high", "xhigh"]
    );
}

#[test]
fn acp_falls_back_to_the_unstable_model_list() {
    let reply = json!({
        "sessionId": "s",
        "models": {
            "currentModelId": "m2",
            "availableModels": [
                {"modelId": "m1", "name": "M1"},
                {"modelId": "m2", "name": "M2", "description": "d"},
                {"name": "no id"}
            ]
        }
    });
    assert_eq!(
        parse_acp(&reply),
        [
            model("m1", "M1", None, false),
            model("m2", "M2", Some("d"), true)
        ]
    );
}

#[test]
fn acp_without_either_list_is_empty() {
    assert!(parse_acp(&json!({"sessionId": "s"})).is_empty());
    assert!(parse_acp(&json!({"configOptions": [{"id": "mode", "category": "mode"}]})).is_empty());
}

async fn answer(
    lines: &mut Lines<tokio::io::ReadHalf<tokio::io::DuplexStream>>,
    writer: &mut tokio::io::WriteHalf<tokio::io::DuplexStream>,
    result: Value,
) -> Value {
    let request: Value = serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
    let reply = json!({"jsonrpc": "2.0", "id": request["id"], "result": result});
    writer
        .write_all(format!("{reply}\n").as_bytes())
        .await
        .unwrap();
    request
}

#[tokio::test]
async fn an_acp_agent_is_asked_for_a_new_session_and_nothing_else() {
    let (ours, theirs) = duplex(1 << 20);
    let (reader, writer) = split(ours);
    let (peer_reader, mut peer_writer) = split(theirs);
    let peer = tokio::spawn(async move {
        let mut lines = Lines::new(peer_reader);
        let init = answer(&mut lines, &mut peer_writer, json!({"protocolVersion": 1})).await;
        assert_eq!(init["method"], "initialize");
        let new = answer(&mut lines, &mut peer_writer, config_options_reply()).await;
        assert_eq!(new["method"], "session/new");
        assert_eq!(new["params"]["mcpServers"], json!([]));
        assert!(new["params"].get("systemPrompt").is_none());
        assert!(lines.next_line().await.unwrap().is_none());
    });
    let models = acp_models(reader, writer, &launch()).await.unwrap();
    assert_eq!(models.len(), 2);
    peer.await.unwrap();
}

#[test]
fn codex_pages_skip_hidden_models_and_name_the_value_to_pass_back() {
    let page = json!({
        "data": [
            {"id": "gpt-x", "model": "gpt-x", "displayName": "GPT X", "description": "d", "hidden": false, "isDefault": true},
            {"id": "old", "model": "old", "hidden": true},
            {"id": "id-only"}
        ],
        "nextCursor": "c2"
    });
    let (models, next) = parse_codex_page(&page);
    assert_eq!(
        models,
        [
            model("gpt-x", "GPT X", Some("d"), true),
            model("id-only", "id-only", None, false)
        ]
    );
    assert_eq!(next.as_deref(), Some("c2"));
    assert_eq!(parse_codex_page(&json!({"data": []})).1, None);
}

#[tokio::test]
async fn codex_is_paged_until_the_cursor_ends() {
    let (ours, theirs) = duplex(1 << 20);
    let (reader, writer) = split(ours);
    let (peer_reader, mut peer_writer) = split(theirs);
    let peer = tokio::spawn(async move {
        let mut lines = Lines::new(peer_reader);
        let init = answer(
            &mut lines,
            &mut peer_writer,
            json!({"userAgent": "codex/1"}),
        )
        .await;
        assert_eq!(init["method"], "initialize");
        let notice: Value =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(notice["method"], "initialized");
        let first = answer(
            &mut lines,
            &mut peer_writer,
            json!({"data": [{"model": "a"}], "nextCursor": "next"}),
        )
        .await;
        assert_eq!(first["method"], "model/list");
        assert_eq!(first["params"], json!({}));
        let second = answer(
            &mut lines,
            &mut peer_writer,
            json!({"data": [{"model": "b"}]}),
        )
        .await;
        assert_eq!(second["params"], json!({"cursor": "next"}));
    });
    let models = codex_models(reader, writer).await.unwrap();
    let ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(ids, ["a", "b"]);
    peer.await.unwrap();
}

#[test]
fn pi_models_are_stored_as_provider_slash_id() {
    let data = json!({"models": [
        {"id": "sonnet", "name": "Sonnet", "provider": "anthropic"},
        {"id": "local"},
        {"name": "no id"}
    ]});
    assert_eq!(
        parse_pi(&data),
        [
            model("anthropic/sonnet", "Sonnet", Some("anthropic"), false),
            model("local", "local", None, false),
        ]
    );
}

#[tokio::test]
async fn pi_is_asked_for_its_available_models() {
    let (ours, theirs) = duplex(1 << 20);
    let (reader, writer) = split(ours);
    let (peer_reader, mut peer_writer) = split(theirs);
    let peer = tokio::spawn(async move {
        let mut lines = Lines::new(peer_reader);
        let request: Value =
            serde_json::from_str(&lines.next_line().await.unwrap().unwrap()).unwrap();
        assert_eq!(request["type"], "get_available_models");
        let noise = json!({"type": "response", "command": "get_state", "success": true});
        let reply = json!({"type": "response", "command": "get_available_models", "id": request["id"], "success": true, "data": {"models": [{"id": "m", "provider": "p"}]}});
        peer_writer
            .write_all(format!("not json\n{noise}\n{reply}\n").as_bytes())
            .await
            .unwrap();
    });
    let models = pi_models(reader, writer).await.unwrap();
    assert_eq!(models, [model("p/m", "m", Some("p"), false)]);
    peer.await.unwrap();
}

#[cfg(unix)]
mod process {
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use super::*;
    use crate::process::Environment;
    use crate::{AcpFlavor, Error};

    fn environment() -> Environment {
        Environment::merge(
            vec![(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))],
            &[],
            None,
        )
    }

    fn script(dir: &Path, name: &str, body: &str) -> String {
        let path = dir.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[tokio::test]
    async fn a_claude_process_is_asked_in_an_empty_folder_that_is_removed_afterwards() {
        let dir = tempfile::tempdir().unwrap();
        let fixture = dir.path().join("models.jsonl");
        std::fs::write(&fixture, CLAUDE_MODELS).unwrap();
        let seen = dir.path().join("cwd.txt");
        let modes = dir.path().join("modes.txt");
        let command = script(
            dir.path(),
            "claude",
            &format!(
                "pwd > {}\nls -ld .. > {}\nread request\ncase \"$request\" in *initialize*) ;; *) exit 3;; esac\n[ -z \"$(ls -A .)\" ] || exit 4\n/bin/cat {}\nsleep 5",
                seen.display(),
                modes.display(),
                fixture.display()
            ),
        );
        let models = crate::catalog::models_in(HarnessKind::Claude, &command, Some(environment()))
            .await
            .unwrap();
        assert!(models.iter().any(|model| model.id == "haiku"));
        let cwd = std::fs::read_to_string(&seen).unwrap();
        assert!(cwd.contains("nitpick-models-"));
        assert!(!std::path::Path::new(cwd.trim()).exists());
        let modes = std::fs::read_to_string(&modes).unwrap();
        assert!(modes.starts_with("drwx------"), "{modes}");
        let name = std::path::Path::new(cwd.trim())
            .parent()
            .and_then(|parent| parent.file_name())
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(name.starts_with("nitpick-models-") && name.len() > "nitpick-models-".len() + 4);
    }

    #[tokio::test]
    async fn opencode_is_asked_through_its_models_command_without_the_acp_argument() {
        let dir = tempfile::tempdir().unwrap();
        let command = script(
            dir.path(),
            "opencode",
            "[ \"$1 $2\" = \"models --verbose\" ] || exit 3\nprintf 'p/m\\n{\\n  \"id\": \"m\",\\n  \"providerID\": \"p\",\\n  \"name\": \"M\"\\n}\\n'",
        );
        let models = crate::catalog::models_in(
            HarnessKind::Acp(AcpFlavor::OpenCode),
            &format!("{command} acp"),
            Some(environment()),
        )
        .await
        .unwrap();
        assert_eq!(models, [model("p/m", "M", Some("p"), false)]);
    }

    #[tokio::test]
    async fn opencode_2_without_the_verbose_flag_is_asked_plainly() {
        let dir = tempfile::tempdir().unwrap();
        let command = script(
            dir.path(),
            "opencode",
            "case \"$*\" in\n  'models --verbose') echo 'Unrecognized flag: --verbose' >&2; exit 1;;\n  models) printf 'opencode/big-pickle\\nllama-cpp/qwen\\n';;\n  *) exit 3;;\nesac",
        );
        let models = crate::catalog::models_in(
            HarnessKind::Acp(AcpFlavor::OpenCode),
            &format!("{command} acp"),
            Some(environment()),
        )
        .await
        .unwrap();
        assert_eq!(
            models,
            [
                model("opencode/big-pickle", "opencode/big-pickle", None, false),
                model("llama-cpp/qwen", "llama-cpp/qwen", None, false),
            ]
        );
    }

    #[tokio::test]
    async fn a_failing_command_is_reported_with_its_error_line() {
        let dir = tempfile::tempdir().unwrap();
        let command = script(dir.path(), "opencode", "echo 'boom' >&2\nexit 1");
        let error = crate::catalog::models_in(
            HarnessKind::Acp(AcpFlavor::OpenCode),
            &command,
            Some(environment()),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, Error::Probe { ref detail, .. } if detail == "boom"));
    }

    #[tokio::test]
    async fn a_missing_program_is_not_found() {
        let error = crate::catalog::models_in(
            HarnessKind::Claude,
            "no-such-agent-program",
            Some(environment()),
        )
        .await
        .unwrap_err();
        assert!(matches!(error, Error::NotFound(_)));
    }
}
