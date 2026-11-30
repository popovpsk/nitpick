use gpui::{App, Div, Hsla, ParentElement as _, SharedString, Styled as _, div};
use gpui_component::ActiveTheme as _;
use review_core::overview::{self, CustomLabel, Format, ImpactKind, LABEL_ID_CHARS, Module};

use crate::localization::tr;
use crate::settings_store::{AgentSettings, ImpactLabel};

pub const MAX_CUSTOM_LABELS: usize = 12;
pub const TAG_CHARS: usize = 24;
pub const HINT_CHARS: usize = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LabelColor {
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Magenta,
    Gray,
}

impl LabelColor {
    pub const ALL: [LabelColor; 8] = [
        LabelColor::Red,
        LabelColor::Orange,
        LabelColor::Yellow,
        LabelColor::Green,
        LabelColor::Cyan,
        LabelColor::Blue,
        LabelColor::Magenta,
        LabelColor::Gray,
    ];

    pub const CUSTOM: LabelColor = LabelColor::Cyan;

    pub fn id(self) -> &'static str {
        match self {
            LabelColor::Red => "red",
            LabelColor::Orange => "orange",
            LabelColor::Yellow => "yellow",
            LabelColor::Green => "green",
            LabelColor::Cyan => "cyan",
            LabelColor::Blue => "blue",
            LabelColor::Magenta => "magenta",
            LabelColor::Gray => "gray",
        }
    }

    pub fn of(stored: &str) -> LabelColor {
        let stored = stored.trim();
        LabelColor::ALL
            .into_iter()
            .find(|color| color.id().eq_ignore_ascii_case(stored))
            .unwrap_or(LabelColor::CUSTOM)
    }

    pub fn name(self) -> SharedString {
        let s = tr();
        match self {
            LabelColor::Red => s.label_color_red.clone(),
            LabelColor::Orange => s.label_color_orange.clone(),
            LabelColor::Yellow => s.label_color_yellow.clone(),
            LabelColor::Green => s.label_color_green.clone(),
            LabelColor::Cyan => s.label_color_cyan.clone(),
            LabelColor::Blue => s.label_color_blue.clone(),
            LabelColor::Magenta => s.label_color_magenta.clone(),
            LabelColor::Gray => s.label_color_gray.clone(),
        }
    }

    pub fn hsla(self, cx: &App) -> Hsla {
        let theme = cx.theme();
        match self {
            LabelColor::Red => theme.red,
            LabelColor::Orange => theme.warning,
            LabelColor::Yellow => theme.yellow,
            LabelColor::Green => theme.green,
            LabelColor::Cyan => theme.cyan,
            LabelColor::Blue => theme.blue,
            LabelColor::Magenta => theme.magenta,
            LabelColor::Gray => theme.muted_foreground,
        }
    }
}

pub fn builtin_color(kind: ImpactKind) -> LabelColor {
    match kind {
        ImpactKind::Api => LabelColor::Red,
        ImpactKind::Data => LabelColor::Orange,
        ImpactKind::Removed => LabelColor::Magenta,
        ImpactKind::Infra => LabelColor::Yellow,
        ImpactKind::Contract => LabelColor::Blue,
    }
}

pub fn builtin_tag(kind: ImpactKind) -> SharedString {
    let s = tr();
    match kind {
        ImpactKind::Api => s.overview_impact_api.clone(),
        ImpactKind::Data => s.overview_impact_data.clone(),
        ImpactKind::Removed => s.overview_impact_removed.clone(),
        ImpactKind::Infra => s.overview_impact_infra.clone(),
        ImpactKind::Contract => s.overview_impact_contract.clone(),
    }
}

pub fn builtin_desc(kind: ImpactKind) -> SharedString {
    let s = tr();
    match kind {
        ImpactKind::Api => s.impact_api_desc.clone(),
        ImpactKind::Data => s.impact_data_desc.clone(),
        ImpactKind::Removed => s.impact_removed_desc.clone(),
        ImpactKind::Infra => s.impact_infra_desc.clone(),
        ImpactKind::Contract => s.impact_contract_desc.clone(),
    }
}

pub fn label_chip(tag: SharedString, color: LabelColor, cx: &App) -> Div {
    let hsla = color.hsla(cx);
    div()
        .flex_none()
        .px_1()
        .rounded(cx.theme().radius)
        .bg(hsla.opacity(0.15))
        .text_xs()
        .text_color(hsla)
        .child(tag)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LabelProblem {
    NoId,
    BadId,
    Builtin,
    Taken,
    NoHint,
}

impl LabelProblem {
    pub fn incomplete(self) -> bool {
        matches!(self, LabelProblem::NoId | LabelProblem::NoHint)
    }

    pub fn message(self) -> SharedString {
        let s = tr();
        match self {
            LabelProblem::NoId => s.impact_no_id.clone(),
            LabelProblem::BadId => s.impact_bad_id(LABEL_ID_CHARS).into(),
            LabelProblem::Builtin => s.impact_builtin.clone(),
            LabelProblem::Taken => s.impact_taken.clone(),
            LabelProblem::NoHint => s.impact_no_hint.clone(),
        }
    }
}

pub fn label_id(label: &ImpactLabel) -> String {
    label.id.trim().to_ascii_lowercase()
}

pub fn is_blank(label: &ImpactLabel) -> bool {
    label.id.trim().is_empty() && label.tag.trim().is_empty() && label.hint.trim().is_empty()
}

pub fn label_problems(labels: &[ImpactLabel]) -> Vec<Option<LabelProblem>> {
    let mut seen: Vec<String> = Vec::new();
    labels
        .iter()
        .map(|label| {
            if is_blank(label) {
                return None;
            }
            let id = label_id(label);
            let problem = if id.is_empty() {
                Some(LabelProblem::NoId)
            } else if !overview::label_id_valid(&id) {
                Some(LabelProblem::BadId)
            } else if overview::label_id_reserved(&id) {
                Some(LabelProblem::Builtin)
            } else if seen.contains(&id) {
                Some(LabelProblem::Taken)
            } else if label.hint.trim().is_empty() {
                Some(LabelProblem::NoHint)
            } else {
                None
            };
            if !matches!(
                problem,
                Some(LabelProblem::NoId | LabelProblem::BadId | LabelProblem::Builtin)
            ) {
                seen.push(id);
            }
            problem
        })
        .collect()
}

pub fn draft_problem(draft: &ImpactLabel, others: &[ImpactLabel]) -> Option<LabelProblem> {
    if is_blank(draft) {
        return Some(LabelProblem::NoId);
    }
    let problem = label_problems(std::slice::from_ref(draft))[0];
    let id = label_id(draft);
    if problem.is_none() && others.iter().any(|other| label_id(other) == id) {
        return Some(LabelProblem::Taken);
    }
    problem
}

pub fn label_tag(label: &ImpactLabel) -> String {
    let tag = clipped(&label.tag, TAG_CHARS);
    if tag.is_empty() { label_id(label) } else { tag }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpactStyle {
    pub id: String,
    pub tag: SharedString,
    pub color: LabelColor,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImpactStyles(Vec<ImpactStyle>);

impl ImpactStyles {
    pub fn style(&self, id: &str) -> (SharedString, LabelColor) {
        self.0
            .iter()
            .find(|style| style.id == id)
            .map(|style| (style.tag.clone(), style.color))
            .unwrap_or_else(|| (SharedString::from(id.to_owned()), LabelColor::Gray))
    }
}

fn clipped(text: &str, max: usize) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    overview::clip(&words.join(" "), max).0
}

impl AgentSettings {
    pub fn builtin_label_on(&self, kind: ImpactKind) -> bool {
        !self
            .disabled_impact_labels
            .iter()
            .any(|id| id.trim() == kind.keyword())
    }

    fn usable_labels(&self) -> impl Iterator<Item = &ImpactLabel> {
        self.impact_labels
            .iter()
            .zip(label_problems(&self.impact_labels))
            .filter(|(label, problem)| label.enabled && problem.is_none() && !is_blank(label))
            .map(|(label, _)| label)
            .take(MAX_CUSTOM_LABELS)
    }

    pub fn overview_format(&self) -> Format {
        let custom: Vec<CustomLabel> = self
            .usable_labels()
            .map(|label| CustomLabel {
                id: label_id(label),
                hint: clipped(&label.hint, HINT_CHARS),
            })
            .collect();
        let mut dormant: Vec<String> = Vec::new();
        for id in self.impact_labels.iter().map(label_id) {
            if overview::label_id_valid(&id)
                && !overview::label_id_reserved(&id)
                && !custom.iter().any(|label| label.id == id)
                && !dormant.contains(&id)
            {
                dormant.push(id);
            }
        }
        Format {
            modules: Module::enabled(&self.disabled_overview_modules),
            kinds: ImpactKind::ALL
                .into_iter()
                .filter(|kind| self.builtin_label_on(*kind))
                .collect(),
            custom,
            dormant,
        }
    }

    pub fn impact_styles(&self) -> ImpactStyles {
        let builtin = ImpactKind::ALL.into_iter().map(|kind| ImpactStyle {
            id: kind.keyword().to_owned(),
            tag: builtin_tag(kind),
            color: builtin_color(kind),
        });
        let custom = self.usable_labels().map(|label| ImpactStyle {
            id: label_id(label),
            tag: label_tag(label).into(),
            color: LabelColor::of(&label.color),
        });
        ImpactStyles(builtin.chain(custom).collect())
    }
}

#[cfg(test)]
#[path = "impact_labels_tests.rs"]
mod tests;
