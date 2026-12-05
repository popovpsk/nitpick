use std::collections::HashMap;
use std::path::PathBuf;

use agent::{EffortSupport, HarnessKind, Model};
use gpui::{App, Global};
use serde::{Deserialize, Serialize};

const CACHE_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub value: String,
    pub title: String,
    pub description: Option<String>,
}

pub fn choices(
    models: &[Model],
    stored: &str,
    default_label: &str,
    custom_label: &str,
) -> Vec<Choice> {
    let stored = stored.trim();
    let default_title = match models.iter().find(|model| model.is_default) {
        Some(model) => format!("{default_label} ({})", model.name),
        None => default_label.to_owned(),
    };
    let mut out = vec![Choice {
        value: String::new(),
        title: default_title,
        description: None,
    }];
    for model in models {
        if model.id.is_empty() {
            continue;
        }
        let title = if model.name == model.id {
            model.id.clone()
        } else {
            format!("{} ({})", model.name, model.id)
        };
        out.push(Choice {
            value: model.id.clone(),
            title,
            description: model.description.clone(),
        });
    }
    if !stored.is_empty() && !out.iter().any(|choice| choice.value == stored) {
        out.push(Choice {
            value: stored.to_owned(),
            title: stored.to_owned(),
            description: Some(custom_label.to_owned()),
        });
    }
    out
}

pub fn display_model_name(models: &[Model], stored: Option<&str>, default_label: &str) -> String {
    match stored.map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => models
            .iter()
            .find(|model| model.id == id)
            .map(|model| model.name.clone())
            .unwrap_or_else(|| id.to_owned()),
        None => models
            .iter()
            .find(|model| model.is_default)
            .map(|model| model.name.clone())
            .unwrap_or_else(|| default_label.to_owned()),
    }
}

pub fn active_model_id<'a>(models: &'a [Model], stored: Option<&'a str>) -> Option<&'a str> {
    stored
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .or_else(|| {
            models
                .iter()
                .find(|model| model.is_default)
                .map(|model| model.id.as_str())
        })
}

pub fn resolve_effort_support(
    kind: HarnessKind,
    models: &[Model],
    stored_model: Option<&str>,
    live: Option<&EffortSupport>,
) -> EffortSupport {
    if kind == HarnessKind::Api {
        return EffortSupport::Known(agent::api_effort_options());
    }
    if let Some(live) = live
        && *live != EffortSupport::Unknown
    {
        return live.clone();
    }
    let found = match stored_model.map(str::trim).filter(|id| !id.is_empty()) {
        Some(id) => models.iter().find(|model| model.id == id),
        None => models.iter().find(|model| model.is_default),
    };
    found
        .map(|model| model.effort.clone())
        .unwrap_or(EffortSupport::Unknown)
}

pub fn effective_effort(stored: Option<&str>, support: &EffortSupport) -> Option<String> {
    let stored = stored.map(str::trim).filter(|value| !value.is_empty())?;
    match support {
        EffortSupport::Unsupported => None,
        EffortSupport::Known(options) => options
            .iter()
            .any(|option| option.id == stored)
            .then(|| stored.to_owned()),
        EffortSupport::Unknown => Some(stored.to_owned()),
    }
}

pub fn effort_choices(support: &EffortSupport, default_label: &str) -> Vec<Choice> {
    let EffortSupport::Known(options) = support else {
        return Vec::new();
    };
    if options.is_empty() {
        return Vec::new();
    }
    let default_title = match options.iter().find(|option| option.is_default) {
        Some(option) => format!("{default_label} ({})", option.name),
        None => default_label.to_owned(),
    };
    let mut out = vec![Choice {
        value: String::new(),
        title: default_title,
        description: None,
    }];
    for option in options {
        if option.id.is_empty() {
            continue;
        }
        out.push(Choice {
            value: option.id.clone(),
            title: option.name.clone(),
            description: option.description.clone(),
        });
    }
    out
}

pub fn display_effort_button(
    kind: HarnessKind,
    support: &EffortSupport,
    stored: Option<&str>,
    default_label: &str,
    api_off_label: &str,
) -> Option<(String, bool)> {
    let EffortSupport::Known(options) = support else {
        return None;
    };
    if options.is_empty() {
        return None;
    }
    let stored = stored.map(str::trim).filter(|value| !value.is_empty());
    if let Some(id) = stored
        && let Some(option) = options.iter().find(|option| option.id == id)
    {
        return Some((option.name.clone(), true));
    }
    if kind == HarnessKind::Api {
        return Some((api_off_label.to_owned(), false));
    }
    let label = options
        .iter()
        .find(|option| option.is_default)
        .map(|option| option.name.clone())
        .unwrap_or_else(|| default_label.to_owned());
    Some((label, false))
}

pub fn position(choices: &[Choice], stored: &str) -> usize {
    let stored = stored.trim();
    choices
        .iter()
        .position(|choice| choice.value == stored)
        .unwrap_or(0)
}

pub fn effective_command(typed: &str, default: &str) -> String {
    let typed = typed.trim();
    if typed.is_empty() { default } else { typed }.to_owned()
}

#[derive(Serialize, Deserialize)]
struct StoredCache {
    version: u32,
    #[serde(default)]
    entries: Vec<CachedCatalog>,
    #[serde(default)]
    live_efforts: Vec<CachedEffort>,
}

#[derive(Serialize, Deserialize)]
struct CachedCatalog {
    kind: HarnessKind,
    command: String,
    models: Vec<Model>,
}

#[derive(Serialize, Deserialize)]
struct CachedEffort {
    kind: HarnessKind,
    command: String,
    model: Option<String>,
    support: EffortSupport,
}

#[derive(Default)]
pub struct ModelCache {
    models: HashMap<(HarnessKind, String), Vec<Model>>,
    live_efforts: HashMap<(HarnessKind, String, Option<String>), EffortSupport>,
    path: Option<PathBuf>,
}

impl Global for ModelCache {}

impl ModelCache {
    pub fn load(path: PathBuf) -> Self {
        let mut cache = Self {
            models: HashMap::new(),
            live_efforts: HashMap::new(),
            path: Some(path.clone()),
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return cache;
        };
        let Ok(stored) = serde_json::from_str::<StoredCache>(&text) else {
            return cache;
        };
        if stored.version != CACHE_VERSION {
            return cache;
        }
        for entry in stored.entries {
            cache
                .models
                .insert((entry.kind, entry.command), entry.models);
        }
        for entry in stored.live_efforts {
            cache
                .live_efforts
                .insert((entry.kind, entry.command, entry.model), entry.support);
        }
        cache
    }

    pub fn get(&self, kind: HarnessKind, command: &str) -> Option<&Vec<Model>> {
        self.models.get(&(kind, command.to_owned()))
    }

    pub fn put(&mut self, kind: HarnessKind, command: &str, models: Vec<Model>) {
        self.models.insert((kind, command.to_owned()), models);
        self.save();
    }

    pub fn live_effort(
        &self,
        kind: HarnessKind,
        command: &str,
        model: Option<&str>,
    ) -> Option<&EffortSupport> {
        let model_key = model
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        self.live_efforts
            .get(&(kind, command.to_owned(), model_key.clone()))
            .or_else(|| {
                if model_key.is_none() {
                    let active = self
                        .get(kind, command)
                        .and_then(|models| active_model_id(models, None))
                        .map(str::to_owned);
                    active
                        .and_then(|id| self.live_efforts.get(&(kind, command.to_owned(), Some(id))))
                } else {
                    None
                }
            })
            .or_else(|| {
                model_key
                    .is_none()
                    .then(|| self.live_efforts.get(&(kind, command.to_owned(), None)))
                    .flatten()
            })
    }

    pub fn live_effort_matches(
        &self,
        kind: HarnessKind,
        command: &str,
        model: Option<&str>,
        support: &EffortSupport,
    ) -> bool {
        let model_key = model
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        if self
            .live_efforts
            .get(&(kind, command.to_owned(), model_key.clone()))
            != Some(support)
        {
            return false;
        }
        if let Some(id) = model_key.as_deref()
            && let Some(models) = self.models.get(&(kind, command.to_owned()))
            && let Some(entry) = models.iter().find(|entry| entry.id == id)
        {
            return &entry.effort == support;
        }
        true
    }

    pub fn put_live_effort(
        &mut self,
        kind: HarnessKind,
        command: &str,
        model: Option<String>,
        support: EffortSupport,
    ) {
        let model_key = model
            .as_deref()
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .map(str::to_owned);
        let key = (kind, command.to_owned(), model_key.clone());
        let changed = self.live_efforts.get(&key) != Some(&support);
        self.live_efforts.insert(key, support.clone());
        let mut model_changed = false;
        if let Some(id) = model_key.as_deref()
            && let Some(models) = self.models.get_mut(&(kind, command.to_owned()))
            && let Some(entry) = models.iter_mut().find(|entry| entry.id == id)
        {
            model_changed = entry.effort != support;
            entry.effort = support;
        }
        if changed || model_changed {
            self.save();
        }
    }

    pub fn resolve_effort(
        &self,
        kind: HarnessKind,
        command: &str,
        stored_model: Option<&str>,
    ) -> EffortSupport {
        let models = self.get(kind, command).map_or(&[][..], Vec::as_slice);
        let active = active_model_id(models, stored_model);
        let live = self
            .live_effort(kind, command, active)
            .or_else(|| self.live_effort(kind, command, stored_model));
        resolve_effort_support(kind, models, stored_model, live)
    }

    fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        let stored = StoredCache {
            version: CACHE_VERSION,
            entries: self
                .models
                .iter()
                .map(|((kind, command), models)| CachedCatalog {
                    kind: *kind,
                    command: command.clone(),
                    models: models.clone(),
                })
                .collect(),
            live_efforts: self
                .live_efforts
                .iter()
                .map(|((kind, command, model), support)| CachedEffort {
                    kind: *kind,
                    command: command.clone(),
                    model: model.clone(),
                    support: support.clone(),
                })
                .collect(),
        };
        let Ok(bytes) = serde_json::to_vec(&stored) else {
            return;
        };
        if let Err(err) = review_core::write_atomic(path, &bytes) {
            log::debug!("saving the model cache: {err}");
        }
    }
}

pub fn put_models(cx: &mut App, kind: HarnessKind, command: &str, models: Vec<Model>) {
    if cx
        .try_global::<ModelCache>()
        .is_some_and(|cache| cache.get(kind, command) == Some(&models))
    {
        return;
    }
    cx.default_global::<ModelCache>().put(kind, command, models);
}

pub fn put_live_effort(
    cx: &mut App,
    kind: HarnessKind,
    command: &str,
    model: Option<String>,
    support: EffortSupport,
) {
    if cx
        .try_global::<ModelCache>()
        .is_some_and(|cache| cache.live_effort_matches(kind, command, model.as_deref(), &support))
    {
        return;
    }
    cx.default_global::<ModelCache>()
        .put_live_effort(kind, command, model, support);
}

#[cfg(test)]
#[path = "agent_models_tests.rs"]
mod tests;
