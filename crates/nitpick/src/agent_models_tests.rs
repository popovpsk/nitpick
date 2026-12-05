use agent::{AcpFlavor, EffortOption, EffortSupport, HarnessKind, Model};
use rstest::rstest;

use super::{
    ModelCache, choices, display_effort_button, display_model_name, effective_command,
    effective_effort, effort_choices, position, resolve_effort_support,
};

fn model(id: &str, name: &str, description: Option<&str>, is_default: bool) -> Model {
    Model {
        id: id.to_owned(),
        name: name.to_owned(),
        description: description.map(str::to_owned),
        is_default,
        effort: EffortSupport::Unknown,
    }
}

fn effort(id: &str, name: &str, is_default: bool) -> EffortOption {
    EffortOption {
        id: id.to_owned(),
        name: name.to_owned(),
        description: None,
        is_default,
    }
}

fn sample() -> Vec<Model> {
    vec![
        Model {
            effort: EffortSupport::Known(vec![
                effort("low", "Low", false),
                effort("medium", "Medium", true),
                effort("high", "High", false),
            ]),
            ..model("opus", "Opus 5.5", Some("complex work"), true)
        },
        Model {
            effort: EffortSupport::Unsupported,
            ..model("haiku", "Haiku 5.5", None, false)
        },
        model("p/plain", "p/plain", None, false),
    ]
}

#[test]
fn the_harness_default_comes_first_and_names_the_default_model() {
    let list = choices(&sample(), "", "Harness default", "Custom");
    assert_eq!(list[0].value, "");
    assert_eq!(list[0].title, "Harness default (Opus 5.5)");
    assert_eq!(list.len(), 4);
}

#[test]
fn the_default_entry_is_plain_when_the_default_is_unknown() {
    let list = choices(
        &[model("a", "A", None, false)],
        "",
        "Harness default",
        "Custom",
    );
    assert_eq!(list[0].title, "Harness default");
}

#[test]
fn a_model_shows_its_name_and_id_unless_they_are_the_same() {
    let list = choices(&sample(), "", "D", "C");
    assert_eq!(list[1].title, "Opus 5.5 (opus)");
    assert_eq!(list[1].description.as_deref(), Some("complex work"));
    assert_eq!(list[3].title, "p/plain");
}

#[rstest]
#[case::default_for_empty("", 0)]
#[case::default_for_blank("  ", 0)]
#[case::listed("haiku", 2)]
#[case::listed_padded(" haiku ", 2)]
fn a_stored_model_selects_its_entry(#[case] stored: &str, #[case] expected: usize) {
    let list = choices(&sample(), stored, "D", "C");
    assert_eq!(position(&list, stored), expected);
    assert_eq!(list.len(), 4);
}

#[test]
fn a_stored_id_outside_the_list_stays_selected_as_a_custom_entry() {
    let list = choices(&sample(), "my-fine-tune", "D", "Custom model id");
    assert_eq!(list.len(), 5);
    let last = list.last().unwrap();
    assert_eq!(last.value, "my-fine-tune");
    assert_eq!(last.description.as_deref(), Some("Custom model id"));
    assert_eq!(position(&list, "my-fine-tune"), 4);
}

#[test]
fn an_empty_list_still_offers_the_default_and_the_stored_id() {
    let list = choices(&[], "x", "D", "C");
    assert_eq!(list.len(), 2);
    assert_eq!(position(&list, "x"), 1);
}

#[test]
fn display_model_name_prefers_catalog_display_name() {
    let models = sample();
    assert_eq!(display_model_name(&models, None, "Default"), "Opus 5.5");
    assert_eq!(
        display_model_name(&models, Some("haiku"), "Default"),
        "Haiku 5.5"
    );
    assert_eq!(
        display_model_name(&models, Some("custom-id"), "Default"),
        "custom-id"
    );
    assert_eq!(display_model_name(&[], None, "Default"), "Default");
}

#[test]
fn effort_resolution_and_clamping_respect_model_and_live_support() {
    let models = sample();
    let opus = resolve_effort_support(HarnessKind::Claude, &models, None, None);
    assert!(matches!(opus, EffortSupport::Known(ref v) if v.len() == 3));
    assert_eq!(
        effective_effort(Some("high"), &opus).as_deref(),
        Some("high")
    );
    assert_eq!(effective_effort(Some("xhigh"), &opus), None);
    assert_eq!(effective_effort(None, &opus), None);

    let haiku = resolve_effort_support(HarnessKind::Claude, &models, Some("haiku"), None);
    assert_eq!(haiku, EffortSupport::Unsupported);
    assert_eq!(effective_effort(Some("high"), &haiku), None);

    let unknown = resolve_effort_support(HarnessKind::Claude, &models, Some("p/plain"), None);
    assert_eq!(unknown, EffortSupport::Unknown);
    assert_eq!(
        effective_effort(Some("high"), &unknown).as_deref(),
        Some("high")
    );

    let live = EffortSupport::Known(vec![effort("low", "Low", false)]);
    let overridden = resolve_effort_support(
        HarnessKind::Acp(AcpFlavor::OpenCode),
        &models,
        Some("p/plain"),
        Some(&live),
    );
    assert_eq!(overridden, live);

    let api = resolve_effort_support(HarnessKind::Api, &[], None, None);
    assert!(matches!(api, EffortSupport::Known(ref v) if v.len() == 6));
}

#[test]
fn effort_choices_and_button_labels_distinguish_default_and_api_off() {
    let support = EffortSupport::Known(vec![
        effort("low", "Low", false),
        effort("medium", "Medium", true),
        effort("high", "High", false),
    ]);
    let list = effort_choices(&support, "Default");
    assert_eq!(list[0].title, "Default (Medium)");
    assert_eq!(list.len(), 4);
    assert!(effort_choices(&EffortSupport::Unsupported, "Default").is_empty());

    assert_eq!(
        display_effort_button(HarnessKind::Claude, &support, None, "Default", "Off"),
        Some(("Medium".into(), false))
    );
    assert_eq!(
        display_effort_button(
            HarnessKind::Claude,
            &support,
            Some("high"),
            "Default",
            "Off"
        ),
        Some(("High".into(), true))
    );
    assert_eq!(
        display_effort_button(
            HarnessKind::Claude,
            &support,
            Some("unsupported"),
            "Default",
            "Off"
        ),
        Some(("Medium".into(), false))
    );
    assert_eq!(
        display_effort_button(HarnessKind::Api, &support, None, "Default", "Off"),
        Some(("Off".into(), false))
    );
    assert_eq!(
        display_effort_button(
            HarnessKind::Claude,
            &EffortSupport::Unsupported,
            Some("high"),
            "Default",
            "Off"
        ),
        None
    );
}

#[rstest]
#[case::typed("claude --x", "claude", "claude --x")]
#[case::blank("  ", "claude", "claude")]
#[case::padded(" opencode acp ", "claude", "opencode acp")]
fn the_fetch_uses_the_command_that_would_launch(
    #[case] typed: &str,
    #[case] default: &str,
    #[case] expected: &str,
) {
    assert_eq!(effective_command(typed, default), expected);
}

#[test]
fn the_cache_is_per_kind_and_command_and_persists_to_disk() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agent-models.json");
    let mut cache = ModelCache::load(path.clone());
    cache.put(HarnessKind::Claude, "claude", sample());
    cache.put_live_effort(
        HarnessKind::Acp(AcpFlavor::OpenCode),
        "opencode acp",
        Some("openai/gpt-5".into()),
        EffortSupport::Known(vec![effort("high", "High", false)]),
    );
    assert!(cache.get(HarnessKind::Claude, "claude").is_some());
    assert!(cache.get(HarnessKind::Claude, "claude --other").is_none());
    assert!(
        cache
            .get(HarnessKind::Acp(AcpFlavor::Generic), "claude")
            .is_none()
    );

    let reloaded = ModelCache::load(path);
    assert_eq!(
        reloaded.get(HarnessKind::Claude, "claude").map(Vec::len),
        Some(3)
    );
    assert!(matches!(
        reloaded.resolve_effort(
            HarnessKind::Acp(AcpFlavor::OpenCode),
            "opencode acp",
            Some("openai/gpt-5")
        ),
        EffortSupport::Known(ref v) if v.len() == 1
    ));
}
