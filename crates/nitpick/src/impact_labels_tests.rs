use review_core::overview::{CustomLabel, ImpactKind, Module};
use rstest::rstest;

use super::{
    LabelColor, LabelProblem, MAX_CUSTOM_LABELS, draft_problem, label_problems, label_tag,
};
use crate::settings_store::{AgentSettings, ImpactLabel};

fn label(id: &str, hint: &str) -> ImpactLabel {
    ImpactLabel {
        id: id.to_owned(),
        tag: String::new(),
        color: String::new(),
        hint: hint.to_owned(),
        enabled: true,
    }
}

fn agent(labels: Vec<ImpactLabel>) -> AgentSettings {
    AgentSettings {
        impact_labels: labels,
        ..AgentSettings::default()
    }
}

#[test]
fn by_default_every_builtin_label_is_on_and_none_of_yours() {
    let format = AgentSettings::default().overview_format();
    assert_eq!(format.modules, Module::ALL.to_vec());
    assert_eq!(format.kinds, ImpactKind::ALL.to_vec());
    assert!(format.custom.is_empty());
}

#[test]
fn a_disabled_builtin_label_leaves_the_format() {
    let settings = AgentSettings {
        disabled_impact_labels: vec![" infra ".to_owned(), "future".to_owned()],
        ..AgentSettings::default()
    };
    assert!(!settings.builtin_label_on(ImpactKind::Infra));
    assert!(settings.builtin_label_on(ImpactKind::Api));
    assert_eq!(
        settings.overview_format().kinds,
        vec![
            ImpactKind::Api,
            ImpactKind::Data,
            ImpactKind::Removed,
            ImpactKind::Contract
        ]
    );
}

#[rstest]
#[case::fine(label("perf", "slower hot path"), None)]
#[case::blank(label("  ", " "), None)]
#[case::no_id(label("", "slower hot path"), Some(LabelProblem::NoId))]
#[case::bad_id(label("hot-path", "slower"), Some(LabelProblem::BadId))]
#[case::cyrillic(label("перф", "slower"), Some(LabelProblem::BadId))]
#[case::builtin(label("API", "slower"), Some(LabelProblem::Builtin))]
#[case::alias(label("config", "slower"), Some(LabelProblem::Builtin))]
#[case::no_hint(label("perf", "  "), Some(LabelProblem::NoHint))]
fn a_label_shows_its_first_problem(
    #[case] label: ImpactLabel,
    #[case] expected: Option<LabelProblem>,
) {
    assert_eq!(label_problems(&[label]), vec![expected]);
}

#[test]
fn the_second_label_with_an_id_is_taken_even_when_the_first_has_no_hint() {
    let labels = [
        label("perf", ""),
        label("Perf", "slower"),
        label("perf", "again"),
    ];
    assert_eq!(
        label_problems(&labels),
        vec![
            Some(LabelProblem::NoHint),
            Some(LabelProblem::Taken),
            Some(LabelProblem::Taken)
        ]
    );
}

#[rstest]
#[case::fine(label("perf", "slower"), None)]
#[case::blank(label(" ", ""), Some(LabelProblem::NoId))]
#[case::taken(label(" SEC ", "auth"), Some(LabelProblem::Taken))]
#[case::own_problem_first(label("sec", ""), Some(LabelProblem::NoHint))]
#[case::builtin(label("data", "x"), Some(LabelProblem::Builtin))]
fn a_draft_is_checked_against_the_saved_labels(
    #[case] draft: ImpactLabel,
    #[case] expected: Option<LabelProblem>,
) {
    let others = [label("sec", "touches auth"), label("i18n", "strings")];
    assert_eq!(draft_problem(&draft, &others), expected);
}

#[test]
fn a_chip_shows_the_tag_or_else_the_id() {
    let mut perf = label(" Perf ", "slower");
    assert_eq!(label_tag(&perf), "perf");
    perf.tag = "  hot   path ".to_owned();
    assert_eq!(label_tag(&perf), "hot path");
}

#[test]
fn only_enabled_labels_without_problems_reach_the_format() {
    let mut off = label("sec", "touches auth");
    off.enabled = false;
    let settings = agent(vec![
        label(" Perf ", "makes a hot path\n slower"),
        off,
        label("api", "clash"),
        label("", ""),
        label("i18n", "adds user-facing strings"),
    ]);
    assert_eq!(
        settings.overview_format().custom,
        vec![
            CustomLabel {
                id: "perf".to_owned(),
                hint: "makes a hot path slower".to_owned(),
            },
            CustomLabel {
                id: "i18n".to_owned(),
                hint: "adds user-facing strings".to_owned(),
            },
        ]
    );
}

#[test]
fn labels_that_are_off_or_unfinished_stay_known_as_dormant() {
    let mut off = label("sec", "touches auth");
    off.enabled = false;
    let settings = agent(vec![
        label("perf", "slower"),
        off,
        label("Todo", ""),
        label("api", "clash"),
        label("hot-path", "bad id"),
        label("perf", "again"),
    ]);
    let format = settings.overview_format();
    assert_eq!(format.dormant, vec!["sec".to_owned(), "todo".to_owned()]);
    assert!(format.prompted().dormant.is_empty());
}

#[test]
fn the_format_keeps_at_most_the_label_limit() {
    let labels = (0..MAX_CUSTOM_LABELS + 3)
        .map(|ix| label(&format!("l{ix}"), "hint"))
        .collect();
    assert_eq!(
        agent(labels).overview_format().custom.len(),
        MAX_CUSTOM_LABELS
    );
}

#[test]
fn a_long_hint_is_clipped() {
    let settings = agent(vec![label("perf", &"word ".repeat(200))]);
    let hint = &settings.overview_format().custom[0].hint;
    assert!(hint.chars().count() <= super::HINT_CHARS + 1);
    assert!(hint.chars().count() > super::HINT_CHARS - 5);
    assert!(hint.ends_with('\u{2026}'));
}

#[test]
fn styles_give_a_tag_and_a_color_and_fall_back_to_the_id() {
    let mut perf = label("perf", "slower");
    perf.tag = "  перф  ".to_owned();
    perf.color = "Blue".to_owned();
    let mut sec = label("sec", "auth");
    sec.color = "chartreuse".to_owned();
    let styles = agent(vec![perf, sec]).impact_styles();
    assert_eq!(styles.style("perf"), ("перф".into(), LabelColor::Blue));
    assert_eq!(styles.style("sec"), ("sec".into(), LabelColor::CUSTOM));
    assert_eq!(
        styles.style("api"),
        (super::builtin_tag(ImpactKind::Api), LabelColor::Red)
    );
    assert_eq!(styles.style("gone"), ("gone".into(), LabelColor::Gray));
}

#[test]
fn every_color_reads_back_from_its_id() {
    for color in LabelColor::ALL {
        assert_eq!(LabelColor::of(color.id()), color);
    }
}
