use std::time::{Duration, SystemTime};

use serde_json::json;

use crate::api::store::{self, Stored};
use crate::{Entry, EntryRole};

fn entry(role: EntryRole, text: &str) -> Entry {
    Entry {
        role,
        text: text.to_owned(),
    }
}

#[test]
fn a_conversation_survives_a_save_and_a_load() {
    let dir = tempfile::tempdir().unwrap();
    let store = dir.path().join("sessions");
    let stored = Stored {
        version: store::VERSION,
        model: "m".to_owned(),
        messages: vec![json!({"role": "user", "content": "Hi"})],
    };
    store::save(&store, "abc-1", &stored).unwrap();
    assert_eq!(store::load(&store, "abc-1").unwrap(), Some(stored));
    assert_eq!(store::load(&store, "abc-2").unwrap(), None);
}

#[test]
fn an_id_that_is_not_a_plain_name_is_never_a_path() {
    let dir = tempfile::tempdir().unwrap();
    for id in ["../escape", "a/b", "", "a.json"] {
        assert_eq!(store::file(dir.path(), id), None, "{id}");
        assert_eq!(store::load(dir.path(), id).unwrap(), None);
    }
    let stored = Stored {
        version: store::VERSION,
        model: String::new(),
        messages: Vec::new(),
    };
    assert!(store::save(dir.path(), "../escape", &stored).is_err());
}

#[test]
fn a_file_of_another_format_is_not_a_session() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("x.json"), r#"{"version":99}"#).unwrap();
    std::fs::write(dir.path().join("y.json"), "not json").unwrap();
    assert_eq!(store::load(dir.path(), "x").unwrap(), None);
    assert_eq!(store::load(dir.path(), "y").unwrap(), None);
}

#[test]
fn history_pairs_each_prompt_with_the_text_of_its_answer() {
    let messages = vec![
        json!({"role": "system", "content": "rules"}),
        json!({"role": "user", "content": "q1"}),
        json!({"role": "assistant", "content": "Looking.", "tool_calls": [{"id": "c"}]}),
        json!({"role": "tool", "tool_call_id": "c", "content": "output"}),
        json!({"role": "assistant", "content": null, "tool_calls": [{"id": "d"}]}),
        json!({"role": "tool", "tool_call_id": "d", "content": "output"}),
        json!({"role": "assistant", "content": "Done."}),
        json!({"role": "user", "content": "q2"}),
    ];
    assert_eq!(
        store::history(&messages),
        [
            entry(EntryRole::User, "q1"),
            entry(EntryRole::Assistant, "Looking.\n\nDone."),
            entry(EntryRole::User, "q2"),
        ]
    );
}

#[test]
fn prune_removes_only_old_session_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("old.json"), "{}").unwrap();
    std::fs::write(dir.path().join("notes.txt"), "keep").unwrap();
    store::prune(dir.path(), store::KEEP, SystemTime::now());
    assert!(dir.path().join("old.json").exists());
    let later = SystemTime::now() + store::KEEP + Duration::from_secs(3600);
    store::prune(dir.path(), store::KEEP, later);
    assert!(!dir.path().join("old.json").exists());
    assert!(dir.path().join("notes.txt").exists());
}
