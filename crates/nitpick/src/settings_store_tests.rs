use forge::ForgeKind;
use gpui_component::highlighter::HighlightThemeStyle;
use rstest::rstest;

use super::{
    AgentSettings, CustomAgent, DiffViewMode, ImpactLabel, Settings, SyntaxPalettes, WrapLines,
    clamp_agent_panel_width, fit_split_ratio, highlight_style,
};

#[rstest]
#[case::the_theme_alone(true, false, "own", true)]
#[case::a_chosen_palette(true, true, "palette", true)]
#[case::a_theme_without_highlight(false, false, "fallback", false)]
#[case::a_palette_over_a_theme_without_highlight(false, true, "palette", false)]
fn a_palette_sets_only_syntax_and_editor_colors_are_the_themes_own_or_none(
    #[case] has_own: bool,
    #[case] has_palette: bool,
    #[case] syntax_from: &str,
    #[case] keeps_editor_colors: bool,
) {
    let style = |editor: &str, keyword: &str| -> HighlightThemeStyle {
        serde_json::from_value(serde_json::json!({
            "editor.foreground": editor,
            "editor.line_number": editor,
            "syntax": { "keyword": { "color": keyword } },
        }))
        .unwrap()
    };
    let own = style("#111111", "#222222");
    let palette = style("#333333", "#444444");
    let fallback = style("#555555", "#666666");
    let shown = highlight_style(
        has_own.then_some(&own),
        has_palette.then_some(&palette),
        &fallback,
    );
    let source = match syntax_from {
        "own" => &own,
        "palette" => &palette,
        _ => &fallback,
    };
    assert_eq!(shown.syntax, source.syntax);
    let editor = |color| keeps_editor_colors.then_some(color).flatten();
    assert_eq!(shown.editor_foreground, editor(own.editor_foreground));
    assert_eq!(shown.editor_line_number, editor(own.editor_line_number));
}

#[test]
fn settings_without_syntax_colors_still_load() {
    let settings: Settings =
        serde_json::from_str(r#"{ "theme": "system", "diff_layout": "unified" }"#).unwrap();
    assert_eq!(settings.syntax_colors, SyntaxPalettes::default());
    assert!(!settings.show_blame);
    assert!(!settings.show_whole_file);
    assert!(settings.show_moved_code);
    assert!(settings.fold_scope_names);
    assert_eq!(settings.fold_expand_lines, 20);
    assert_eq!(settings.wrap_lines, WrapLines::SplitOnly);
    assert!(settings.editor_command.is_empty());
    assert!(settings.auto_update);
}

#[test]
fn gitlab_only_settings_still_load_and_github_defaults_to_github_com() {
    let settings: Settings = serde_json::from_str(
        r#"{ "gitlab_url": "https://gitlab.example.com", "gitlab_token": "glpat-plain" }"#,
    )
    .unwrap();
    assert_eq!(settings.gitlab_url, "https://gitlab.example.com");
    assert_eq!(settings.gitlab_token, "glpat-plain");
    assert!(settings.github_url.is_empty());
    assert!(settings.github_token.is_empty());
    assert!(settings.forge_configured(ForgeKind::GitLab));
    assert!(!settings.forge_configured(ForgeKind::GitHub));
    assert!(settings.forge_client(ForgeKind::GitHub).is_none());
    assert_eq!(settings.forge_url(ForgeKind::GitHub), "https://github.com");
    assert_eq!(
        settings.forge_hosts(),
        vec![
            (ForgeKind::GitLab, "https://gitlab.example.com".to_string()),
            (ForgeKind::GitHub, "https://github.com".to_string()),
        ]
    );
}

#[test]
fn github_settings_pick_the_enterprise_host() {
    let settings: Settings = serde_json::from_str(
        r#"{ "github_url": " https://ghe.example.com ", "github_token": "ghp-plain" }"#,
    )
    .unwrap();
    assert_eq!(
        settings.forge_url(ForgeKind::GitHub),
        "https://ghe.example.com"
    );
    assert_eq!(
        settings.forge_hosts(),
        vec![(ForgeKind::GitHub, "https://ghe.example.com".to_string())]
    );
    let client = settings.forge_client(ForgeKind::GitHub).unwrap();
    assert_eq!(client.kind(), ForgeKind::GitHub);
    assert_eq!(client.base_url(), "https://ghe.example.com");
}

#[test]
fn syntax_palettes_are_kept_per_appearance() {
    let mut palettes = SyntaxPalettes::default();
    palettes.set(true, Some("Gruvbox Dark".into()));
    assert_eq!(palettes.get(true).map(String::as_str), Some("Gruvbox Dark"));
    assert_eq!(palettes.get(false), None);
    assert_eq!(
        serde_json::to_value(&palettes).unwrap(),
        serde_json::json!({ "dark": "Gruvbox Dark" })
    );
    let settings: Settings =
        serde_json::from_str(r#"{ "syntax_colors": { "dark": "Gruvbox Dark" } }"#).unwrap();
    assert_eq!(settings.syntax_colors, palettes);
    palettes.set(true, None);
    assert_eq!(
        serde_json::to_value(&palettes).unwrap(),
        serde_json::json!({})
    );
}

#[test]
fn settings_without_split_ratio_split_in_the_middle() {
    let settings: Settings = serde_json::from_str(r#"{ "tree_width": 300.0 }"#).unwrap();
    assert_eq!(settings.split_ratio, 0.5);
}

#[rstest]
#[case::kept(0.3, 1000., 0.3)]
#[case::left_column_minimum(0.05, 1000., 0.16)]
#[case::right_column_minimum(0.95, 1000., 0.84)]
#[case::component_range_on_a_wide_area(0.02, 4000., 0.1)]
#[case::too_narrow_for_two_minimums(0.3, 300., 0.5)]
#[case::unmeasured(0.3, 0., 0.5)]
#[case::not_a_number(f32::NAN, 1000., 0.5)]
fn split_ratio_keeps_both_columns_usable(
    #[case] ratio: f32,
    #[case] width: f32,
    #[case] expected: f32,
) {
    assert!((fit_split_ratio(ratio, width) - expected).abs() < 1e-6);
}

#[test]
fn settings_without_the_agent_field_get_its_defaults() {
    let settings: Settings = serde_json::from_str(r#"{ "theme": "system" }"#).unwrap();
    assert_eq!(settings.agent, AgentSettings::default());
    assert!(settings.agent.enabled);
    assert!(!settings.agent.auto_overview);
    assert_eq!(settings.agent.active, "claude");
    assert!(settings.agent.commands.is_empty());
    assert!(settings.agent.models.is_empty());
    assert!(settings.agent.efforts.is_empty());
    assert!(settings.agent.custom.is_empty());
    assert!(settings.agent.instructions.is_empty());
    assert_eq!(settings.agent.panel_width, 480.);
    assert!(settings.agent.disabled_overview_modules.is_empty());
}

#[test]
fn settings_without_the_overview_fields_turn_everything_on_and_blocks_off() {
    let settings: Settings =
        serde_json::from_str(r#"{ "tree_mode": "list", "agent": { "instructions": "Short." } }"#)
            .unwrap();
    assert!(!settings.tree_blocks);
    assert_eq!(settings.tree_mode, super::TreeMode::List);
    assert!(settings.agent.disabled_overview_modules.is_empty());
    assert_eq!(
        review_core::overview::Module::enabled(&settings.agent.disabled_overview_modules),
        review_core::overview::Module::ALL.to_vec()
    );
    let back: Settings = serde_json::from_str(
        &serde_json::to_string(&Settings {
            tree_blocks: true,
            ..settings
        })
        .unwrap(),
    )
    .unwrap();
    assert!(back.tree_blocks);
    assert!(back.show_tree_blocks);
    assert!(back.tree_links);
    assert!(back.blocks_tab_visible());
    assert!(back.blocks_enabled());
    let hidden = Settings {
        show_tree_blocks: false,
        ..back.clone()
    };
    assert!(!hidden.blocks_tab_visible());
    assert!(hidden.blocks_enabled());
    let disabled = Settings {
        agent: super::AgentSettings {
            enabled: false,
            ..back.agent
        },
        ..back
    };
    assert!(!disabled.blocks_tab_visible());
    assert!(!disabled.blocks_enabled());
}

#[test]
fn a_partial_impact_label_fills_in_the_rest() {
    let settings: Settings = serde_json::from_str(
        r#"{ "agent": { "impact_labels": [{ "id": "perf", "color": "chartreuse" }] } }"#,
    )
    .unwrap();
    let label = &settings.agent.impact_labels[0];
    assert_eq!(label.id, "perf");
    assert_eq!(label.color, "chartreuse");
    assert!(label.tag.is_empty());
    assert!(label.hint.is_empty());
    assert!(label.enabled);
    assert!(settings.agent.disabled_impact_labels.is_empty());
}

#[test]
fn a_partial_agent_section_fills_in_the_rest() {
    let settings: Settings =
        serde_json::from_str(r#"{ "agent": { "auto_overview": true } }"#).unwrap();
    assert!(settings.agent.auto_overview);
    assert!(settings.agent.enabled);
    assert_eq!(settings.agent.active, "claude");
    assert_eq!(settings.agent.panel_width, 480.);
}

#[test]
fn the_agent_section_round_trips() {
    let settings = Settings {
        agent: AgentSettings {
            enabled: false,
            auto_overview: true,
            active: "custom:mine".to_string(),
            commands: [("claude".to_string(), "my-claude-code".to_string())].into(),
            models: [("claude".to_string(), "opus".to_string())].into(),
            efforts: [("claude".to_string(), "high".to_string())].into(),
            custom: vec![CustomAgent {
                name: "mine".to_string(),
                command: "mine --acp".to_string(),
            }],
            api_key: "sk-test".to_string(),
            instructions: "Be terse.\nAnswer in two sentences.".to_string(),
            disabled_overview_modules: vec!["hidden".to_string()],
            disabled_impact_labels: vec!["infra".to_string()],
            impact_labels: vec![ImpactLabel {
                id: "perf".to_string(),
                tag: "перф".to_string(),
                color: "blue".to_string(),
                hint: "makes a hot path slower".to_string(),
                enabled: false,
            }],
            panel_width: 620.,
        },
        ..Settings::default()
    };
    let text = serde_json::to_string(&settings).unwrap();
    let back: Settings = serde_json::from_str(&text).unwrap();
    assert_eq!(back.agent, settings.agent);
}

#[rstest]
#[case::kept(480., 480.)]
#[case::lower_bound(320., 320.)]
#[case::too_narrow(10., 320.)]
#[case::upper_bound(900., 900.)]
#[case::too_wide(5000., 900.)]
#[case::not_a_number(f32::NAN, 480.)]
#[case::infinite(f32::INFINITY, 480.)]
fn the_agent_panel_width_stays_in_range(#[case] width: f32, #[case] expected: f32) {
    assert_eq!(clamp_agent_panel_width(width), expected);
}

#[rstest]
#[case::too_narrow("10", 320.)]
#[case::too_wide("5000.5", 900.)]
#[case::fine("600", 600.)]
fn a_stored_agent_panel_width_is_clamped_on_load(#[case] stored: &str, #[case] expected: f32) {
    let settings: Settings =
        serde_json::from_str(&format!(r#"{{ "agent": {{ "panel_width": {stored} }} }}"#)).unwrap();
    assert_eq!(settings.agent.panel_width, expected);
}

#[test]
fn a_binding_for_a_removed_command_still_loads_and_is_kept() {
    let settings: Settings = serde_json::from_str(
        r#"{ "keybindings": { "review.agent_next_stop": ["alt-shift-down"] } }"#,
    )
    .unwrap();
    assert!(crate::keymap::command("review.agent_next_stop").is_none());
    let text = serde_json::to_string(&settings).unwrap();
    assert!(text.contains("review.agent_next_stop"));
}

#[test]
fn diff_view_mode_and_collapse_viewed_files_default_and_round_trip() {
    let empty: Settings = serde_json::from_str("{}").unwrap();
    assert_eq!(empty.diff_view_mode, DiffViewMode::SingleFile);
    assert!(empty.collapse_viewed_files);

    let custom = Settings {
        diff_view_mode: DiffViewMode::AllFiles,
        collapse_viewed_files: false,
        ..Settings::default()
    };
    let text = serde_json::to_string(&custom).unwrap();
    let back: Settings = serde_json::from_str(&text).unwrap();
    assert_eq!(back.diff_view_mode, DiffViewMode::AllFiles);
    assert!(!back.collapse_viewed_files);
}

#[rstest]
#[case::kept("35", 35)]
#[case::zero("0", 1)]
#[case::negative("-5", 1)]
#[case::fraction("12.7", 12)]
#[case::too_many("100000", 1000)]
#[case::text("\"30\"", 30)]
#[case::garbage("\"many\"", 20)]
#[case::null("null", 20)]
#[case::list("[5]", 20)]
fn a_stored_fold_step_is_clamped_on_load(#[case] stored: &str, #[case] expected: u32) {
    let settings: Settings =
        serde_json::from_str(&format!(r#"{{ "fold_expand_lines": {stored} }}"#)).unwrap();
    assert_eq!(settings.fold_expand_lines, expected);
}
