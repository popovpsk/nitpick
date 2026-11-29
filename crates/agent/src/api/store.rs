use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Entry, EntryRole};

pub const VERSION: u32 = 1;
pub const KEEP: Duration = Duration::from_secs(60 * 60 * 24 * 60);
const MAX_ID_CHARS: usize = 64;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stored {
    pub version: u32,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub messages: Vec<Value>,
}

pub fn file(store: &Path, id: &str) -> Option<PathBuf> {
    let valid = !id.is_empty()
        && id.chars().count() <= MAX_ID_CHARS
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    valid.then(|| store.join(format!("{id}.json")))
}

pub fn load(store: &Path, id: &str) -> std::io::Result<Option<Stored>> {
    let Some(path) = file(store, id) else {
        return Ok(None);
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    match serde_json::from_str::<Stored>(&text) {
        Ok(stored) if stored.version == VERSION => Ok(Some(stored)),
        Ok(stored) => {
            log::warn!(
                "the assistant session {id} has format {}, not {VERSION}",
                stored.version
            );
            Ok(None)
        }
        Err(error) => {
            log::warn!("reading the assistant session {id}: {error}");
            Ok(None)
        }
    }
}

pub fn save(store: &Path, id: &str, stored: &Stored) -> std::io::Result<()> {
    let Some(path) = file(store, id) else {
        return Err(std::io::Error::other("not a session id"));
    };
    create_store(store)?;
    let text = serde_json::to_string(stored).map_err(std::io::Error::other)?;
    let mut temporary = tempfile::NamedTempFile::new_in(store)?;
    std::io::Write::write_all(&mut temporary, text.as_bytes())?;
    temporary.persist(&path).map_err(|error| error.error)?;
    Ok(())
}

fn create_store(store: &Path) -> std::io::Result<()> {
    if store.is_dir() {
        return Ok(());
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(store)
}

pub fn prune(store: &Path, keep: Duration, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(store) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let old = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .ok()
            .and_then(|modified| now.duration_since(modified).ok())
            .is_some_and(|age| age > keep);
        if old && let Err(error) = std::fs::remove_file(&path) {
            log::debug!(
                "removing an old assistant session {}: {error}",
                path.display()
            );
        }
    }
}

pub fn history(messages: &[Value]) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut answer: Vec<String> = Vec::new();
    let flush = |answer: &mut Vec<String>, entries: &mut Vec<Entry>| {
        if !answer.is_empty() {
            entries.push(Entry {
                role: EntryRole::Assistant,
                text: answer.join("\n\n"),
            });
            answer.clear();
        }
    };
    for message in messages {
        let text = content(message);
        match message.get("role").and_then(Value::as_str) {
            Some("user") => {
                flush(&mut answer, &mut entries);
                if !text.is_empty() {
                    entries.push(Entry {
                        role: EntryRole::User,
                        text,
                    });
                }
            }
            Some("assistant") if !text.trim().is_empty() => answer.push(text.trim().to_owned()),
            _ => {}
        }
    }
    flush(&mut answer, &mut entries);
    entries
}

fn content(message: &Value) -> String {
    match message.get("content") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|part| part.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}
