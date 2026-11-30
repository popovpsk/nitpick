use gpui::{
    AnyElement, App, AppContext as _, Context, Div, Entity, Focusable as _, IntoElement,
    ParentElement as _, SharedString, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    setting::{SettingField, SettingGroup, SettingItem},
    switch::Switch,
    v_flex,
};
use review_core::overview::ImpactKind;
use ui_resources::Icons;
use ui_resources::i18n::Strings;

use super::SettingsView;
use crate::impact_labels::{
    LabelColor, LabelProblem, MAX_CUSTOM_LABELS, builtin_color, builtin_desc, builtin_tag,
    draft_problem, is_blank, label_chip, label_problems, label_tag,
};
use crate::localization::tr;
use crate::settings_store::{ImpactLabel, settings, update_settings};

const FIELD_REMS: f32 = 14.;
const HINT_MIN_ROWS: usize = 3;
const HINT_MAX_ROWS: usize = 10;
const SHOWN_HINT_LINES: usize = 3;
const SWATCH_PX: f32 = 14.;

struct Shown {
    chip: SharedString,
    color: LabelColor,
    hint: SharedString,
    problem: Option<(LabelProblem, SharedString)>,
}

struct LabelEditor {
    id: Entity<InputState>,
    tag: Entity<InputState>,
    hint: Entity<TextareaState>,
    color: LabelColor,
    enabled: bool,
    preview: SharedString,
    problem: Option<LabelProblem>,
    message: Option<(LabelProblem, SharedString)>,
    _subscriptions: [Subscription; 3],
}

impl LabelEditor {
    fn draft(&self, cx: &App) -> ImpactLabel {
        ImpactLabel {
            id: self.id.read(cx).value().trim().to_string(),
            tag: self.tag.read(cx).value().trim().to_string(),
            color: self.color.id().to_string(),
            hint: self.hint.read(cx).value().trim().to_string(),
            enabled: self.enabled,
        }
    }
}

struct LabelRow {
    key: u64,
    saved: Option<ImpactLabel>,
    shown: Option<Shown>,
    editor: Option<LabelEditor>,
}

pub(super) struct LabelsForm {
    rows: Vec<LabelRow>,
    baseline: Vec<ImpactLabel>,
    next_key: u64,
}

impl LabelsForm {
    pub(super) fn new(cx: &App) -> Self {
        let saved = settings(cx).agent.impact_labels.clone();
        let mut form = Self {
            rows: Vec::new(),
            baseline: saved.clone(),
            next_key: 0,
        };
        form.fill(&saved);
        form
    }

    fn fill(&mut self, labels: &[ImpactLabel]) {
        self.rows = labels
            .iter()
            .filter(|label| !is_blank(label))
            .map(|label| {
                self.next_key += 1;
                LabelRow {
                    key: self.next_key,
                    saved: Some(label.clone()),
                    shown: None,
                    editor: None,
                }
            })
            .collect();
        self.refresh_shown();
    }

    fn saved(&self) -> Vec<ImpactLabel> {
        self.rows
            .iter()
            .filter_map(|row| row.saved.clone())
            .collect()
    }

    fn others(&self, key: u64) -> Vec<ImpactLabel> {
        self.rows
            .iter()
            .filter(|row| row.key != key)
            .filter_map(|row| row.saved.clone())
            .collect()
    }

    fn refresh_shown(&mut self) {
        let mut problems = label_problems(&self.saved()).into_iter();
        for row in &mut self.rows {
            row.shown = row.saved.as_ref().map(|label| {
                let problem = problems.next().flatten();
                Shown {
                    chip: label_tag(label).into(),
                    color: LabelColor::of(&label.color),
                    hint: label.hint.clone().into(),
                    problem: problem.map(|problem| (problem, problem.message())),
                }
            });
        }
    }

    fn row_mut(&mut self, key: u64) -> Option<&mut LabelRow> {
        self.rows.iter_mut().find(|row| row.key == key)
    }

    fn editing(&self) -> bool {
        self.rows.iter().any(|row| row.editor.is_some())
    }

    fn free_color(&self) -> LabelColor {
        let taken = |color: LabelColor| {
            ImpactKind::ALL
                .into_iter()
                .any(|kind| builtin_color(kind) == color)
                || self.rows.iter().any(|row| {
                    row.editor.as_ref().map(|editor| editor.color) == Some(color)
                        || row.shown.as_ref().map(|shown| shown.color) == Some(color)
                })
        };
        LabelColor::ALL
            .into_iter()
            .find(|color| !taken(*color))
            .unwrap_or(LabelColor::CUSTOM)
    }
}

fn open_editor(
    key: u64,
    label: &ImpactLabel,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> LabelEditor {
    let s = tr();
    let line = |placeholder: SharedString,
                value: &str,
                window: &mut Window,
                cx: &mut Context<SettingsView>| {
        let value = value.to_string();
        cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(value)
        })
    };
    let id = line(s.impact_id_placeholder.clone(), &label.id, window, cx);
    let tag = line(s.impact_tag_placeholder.clone(), &label.tag, window, cx);
    let hint_text = label.hint.clone();
    let hint = cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(HINT_MIN_ROWS, HINT_MAX_ROWS)
            .placeholder(s.impact_hint_placeholder.clone())
            .default_value(hint_text)
    });
    let on_line = move |this: &mut SettingsView,
                        _: Entity<InputState>,
                        event: &InputEvent,
                        cx: &mut Context<SettingsView>| match event {
        InputEvent::Change => this.check_label(key, cx),
        InputEvent::PressEnter { .. } => this.save_label(key, cx),
        _ => {}
    };
    let subscriptions = [
        cx.subscribe(&id, on_line),
        cx.subscribe(&tag, on_line),
        cx.subscribe(
            &hint,
            move |this, _, event: &InputEvent, cx: &mut Context<SettingsView>| {
                if matches!(event, InputEvent::Change) {
                    this.check_label(key, cx);
                }
            },
        ),
    ];
    LabelEditor {
        id,
        tag,
        hint,
        color: LabelColor::of(&label.color),
        enabled: label.enabled,
        preview: SharedString::default(),
        problem: None,
        message: None,
        _subscriptions: subscriptions,
    }
}

impl SettingsView {
    fn store_labels(&mut self, cx: &mut Context<Self>) {
        self.labels.refresh_shown();
        let labels = self.labels.saved();
        self.labels.baseline = labels.clone();
        if settings(cx).agent.impact_labels != labels {
            update_settings(cx, move |s| s.agent.impact_labels = labels);
        }
        self.recheck_editors(cx);
        cx.notify();
    }

    fn recheck_editors(&mut self, cx: &mut Context<Self>) {
        let open: Vec<u64> = self
            .labels
            .rows
            .iter_mut()
            .filter_map(|row| row.editor.as_mut().map(|editor| (row.key, editor)))
            .map(|(key, editor)| {
                editor.message = None;
                key
            })
            .collect();
        for key in open {
            self.check_label(key, cx);
        }
    }

    fn check_label(&mut self, key: u64, cx: &mut Context<Self>) {
        let others = self.labels.others(key);
        let Some(editor) = self.labels.row_mut(key).and_then(|row| row.editor.as_mut()) else {
            return;
        };
        let draft = editor.draft(cx);
        let tag = label_tag(&draft);
        editor.preview = if tag.is_empty() {
            tr().impact_tag_label.clone()
        } else {
            tag.into()
        };
        let problem = draft_problem(&draft, &others);
        let shown = problem.filter(|_| !is_blank(&draft));
        if editor.message.as_ref().map(|(known, _)| *known) != shown {
            editor.message = shown.map(|problem| (problem, problem.message()));
        }
        editor.problem = problem;
        cx.notify();
    }

    fn add_label(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.labels.rows.len() >= MAX_CUSTOM_LABELS {
            return;
        }
        let label = ImpactLabel {
            id: String::new(),
            tag: String::new(),
            color: self.labels.free_color().id().to_string(),
            hint: String::new(),
            enabled: true,
        };
        self.labels.next_key += 1;
        let key = self.labels.next_key;
        let editor = open_editor(key, &label, window, cx);
        let focus = editor.id.read(cx).focus_handle(cx);
        self.labels.rows.push(LabelRow {
            key,
            saved: None,
            shown: None,
            editor: Some(editor),
        });
        self.check_label(key, cx);
        window.focus(&focus, cx);
    }

    fn edit_label(&mut self, key: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.labels.row_mut(key) else {
            return;
        };
        let Some(label) = row.saved.clone().filter(|_| row.editor.is_none()) else {
            return;
        };
        let editor = open_editor(key, &label, window, cx);
        if let Some(row) = self.labels.row_mut(key) {
            row.editor = Some(editor);
        }
        self.check_label(key, cx);
    }

    fn save_label(&mut self, key: u64, cx: &mut Context<Self>) {
        self.check_label(key, cx);
        let Some(row) = self.labels.row_mut(key) else {
            return;
        };
        let Some(editor) = row
            .editor
            .as_ref()
            .filter(|editor| editor.problem.is_none())
        else {
            return;
        };
        row.saved = Some(editor.draft(cx));
        row.editor = None;
        self.store_labels(cx);
    }

    fn cancel_label(&mut self, key: u64, cx: &mut Context<Self>) {
        self.labels
            .rows
            .retain(|row| row.key != key || row.saved.is_some());
        if let Some(row) = self.labels.row_mut(key) {
            row.editor = None;
        }
        cx.notify();
    }

    fn remove_label(&mut self, key: u64, cx: &mut Context<Self>) {
        self.labels.rows.retain(|row| row.key != key);
        self.store_labels(cx);
    }

    fn toggle_label(&mut self, key: u64, on: bool, cx: &mut Context<Self>) {
        let Some(label) = self.labels.row_mut(key).and_then(|row| row.saved.as_mut()) else {
            return;
        };
        label.enabled = on;
        self.store_labels(cx);
    }

    fn color_label(&mut self, key: u64, color: LabelColor, cx: &mut Context<Self>) {
        if let Some(editor) = self.labels.row_mut(key).and_then(|row| row.editor.as_mut()) {
            editor.color = color;
            cx.notify();
        }
    }

    pub(super) fn reload_labels(&mut self, cx: &mut Context<Self>) {
        let saved = settings(cx).agent.impact_labels.clone();
        if saved != self.labels.baseline && !self.labels.editing() {
            self.labels.baseline = saved.clone();
            self.labels.fill(&saved);
            return;
        }
        self.labels.refresh_shown();
        self.recheck_editors(cx);
    }
}

fn builtin_on(cx: &App, kind: ImpactKind) -> bool {
    settings(cx).agent.builtin_label_on(kind)
}

fn set_builtin(cx: &mut App, kind: ImpactKind, on: bool) {
    update_settings(cx, move |s| {
        let list = &mut s.agent.disabled_impact_labels;
        list.retain(|id| id.trim() != kind.keyword());
        if !on {
            list.push(kind.keyword().to_string());
        }
    });
}

fn described(chip: Div, desc: SharedString, cx: &App) -> Div {
    v_flex()
        .flex_1()
        .max_w_3_5()
        .gap_0p5()
        .items_start()
        .child(chip.text_sm())
        .child(
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .line_clamp(SHOWN_HINT_LINES)
                .child(desc),
        )
}

fn builtin_item(kind: ImpactKind, ix: usize) -> SettingItem {
    let tag = builtin_tag(kind);
    let desc = builtin_desc(kind);
    SettingItem::render({
        let tag = tag.clone();
        let desc = desc.clone();
        move |_, _, cx| {
            h_flex()
                .w_full()
                .gap_3()
                .justify_between()
                .items_center()
                .child(described(
                    label_chip(tag.clone(), builtin_color(kind), cx),
                    desc.clone(),
                    cx,
                ))
                .child(
                    Switch::new(("impact-builtin", ix))
                        .checked(builtin_on(cx, kind))
                        .accessibility_label(tag.clone())
                        .on_click(move |on, _, cx| set_builtin(cx, kind, *on)),
                )
                .into_any_element()
        }
    })
    .keywords([tag, desc, SharedString::new_static(kind.keyword())])
}

pub(super) fn labels_group(
    view: &Entity<SettingsView>,
    form: &LabelsForm,
    s: &Strings,
) -> SettingGroup {
    let add_view = view.clone();
    let full = form.rows.len() >= MAX_CUSTOM_LABELS;
    let group = ImpactKind::ALL.into_iter().enumerate().fold(
        SettingGroup::new()
            .title(s.impact_labels_group.clone())
            .description(s.impact_labels_desc.clone()),
        |group, (ix, kind)| group.item(builtin_item(kind, ix)),
    );
    let group = group.item(
        SettingItem::new(
            s.impact_custom.clone(),
            SettingField::render(move |_, _, _| {
                let view = add_view.clone();
                Button::new("impact-add")
                    .small()
                    .icon(IconName::Plus)
                    .label(tr().impact_add.clone())
                    .disabled(full)
                    .on_click(move |_, window, cx| {
                        view.update(cx, |this, cx| this.add_label(window, cx))
                    })
            }),
        )
        .description(s.impact_custom_desc.clone()),
    );
    form.rows.iter().fold(group, |group, row| {
        let key = row.key;
        let row_view = view.clone();
        let mut keywords = vec![s.impact_custom.clone(), s.impact_custom_desc.clone()];
        if let Some(shown) = &row.shown {
            keywords.extend([shown.chip.clone(), shown.hint.clone()]);
        }
        group.item(
            SettingItem::render(move |_, _, cx| custom_row(&row_view, key, cx)).keywords(keywords),
        )
    })
}

fn custom_row(view: &Entity<SettingsView>, key: u64, cx: &App) -> AnyElement {
    let Some(row) = view.read(cx).labels.rows.iter().find(|row| row.key == key) else {
        return div().into_any_element();
    };
    match (&row.editor, &row.shown, &row.saved) {
        (Some(editor), _, saved) => label_editor(view, key, editor, saved.is_some(), cx),
        (None, Some(shown), Some(saved)) => label_view(view, key, shown, saved.enabled, cx),
        _ => div().into_any_element(),
    }
}

fn problem_line(problem: LabelProblem, message: SharedString, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .text_xs()
        .text_color(if problem.incomplete() {
            theme.muted_foreground
        } else {
            theme.danger
        })
        .child(message)
}

fn label_view(
    view: &Entity<SettingsView>,
    key: u64,
    shown: &Shown,
    enabled: bool,
    cx: &App,
) -> AnyElement {
    let edit_view = view.clone();
    let switch_view = view.clone();
    h_flex()
        .w_full()
        .gap_3()
        .justify_between()
        .items_center()
        .child(
            described(
                label_chip(shown.chip.clone(), shown.color, cx),
                shown.hint.clone(),
                cx,
            )
            .when_some(shown.problem.clone(), |el, (problem, message)| {
                el.child(problem_line(problem, message, cx))
            }),
        )
        .child(
            h_flex()
                .flex_none()
                .gap_2()
                .items_center()
                .child(
                    Button::new(("impact-edit", key))
                        .ghost()
                        .small()
                        .icon(Icon::new(Icons::Pencil))
                        .tooltip(tr().impact_edit.clone())
                        .on_click(move |_, window, cx| {
                            edit_view.update(cx, |this, cx| this.edit_label(key, window, cx))
                        }),
                )
                .child(
                    Switch::new(("impact-on", key))
                        .checked(enabled)
                        .accessibility_label(shown.chip.clone())
                        .on_click(move |on, _, cx| {
                            let on = *on;
                            switch_view.update(cx, |this, cx| this.toggle_label(key, on, cx))
                        }),
                ),
        )
        .into_any_element()
}

fn caption(title: SharedString, help: Option<SharedString>, cx: &App) -> Div {
    v_flex()
        .gap_0p5()
        .child(div().text_sm().child(title))
        .when_some(help, |el, help| {
            el.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(help),
            )
        })
}

fn form_line(
    title: SharedString,
    help: Option<SharedString>,
    field: impl IntoElement,
    cx: &App,
) -> Div {
    h_flex()
        .w_full()
        .gap_3()
        .justify_between()
        .items_center()
        .child(caption(title, help, cx).flex_1().max_w_3_5())
        .child(div().flex_none().w(rems(FIELD_REMS)).child(field))
}

fn swatches(view: &Entity<SettingsView>, key: u64, current: LabelColor, cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .gap_0p5()
        .children(LabelColor::ALL.into_iter().enumerate().map(|(ix, color)| {
            let view = view.clone();
            let selected = color == current;
            Button::new((
                "impact-swatch",
                key * LabelColor::ALL.len() as u64 + ix as u64,
            ))
            .ghost()
            .small()
            .selected(selected)
            .tooltip(color.name())
            .child(
                div()
                    .size(px(SWATCH_PX))
                    .rounded_full()
                    .bg(color.hsla(cx))
                    .when(selected, |dot| {
                        dot.border_2().border_color(theme.foreground)
                    }),
            )
            .on_click(move |_, _, cx| view.update(cx, |this, cx| this.color_label(key, color, cx)))
        }))
}

fn label_editor(
    view: &Entity<SettingsView>,
    key: u64,
    editor: &LabelEditor,
    saved: bool,
    cx: &App,
) -> AnyElement {
    let s = tr();
    let theme = cx.theme();
    let remove_view = view.clone();
    let cancel_view = view.clone();
    let save_view = view.clone();
    v_flex()
        .w_full()
        .gap_3()
        .p_3()
        .rounded(theme.radius_lg)
        .border_1()
        .border_color(theme.border)
        .child(h_flex().child(label_chip(editor.preview.clone(), editor.color, cx).text_sm()))
        .child(form_line(
            s.impact_id_label.clone(),
            Some(s.impact_id_help.clone()),
            Input::new(&editor.id).small(),
            cx,
        ))
        .child(form_line(
            s.impact_tag_label.clone(),
            Some(s.impact_tag_help.clone()),
            Input::new(&editor.tag).small(),
            cx,
        ))
        .child(
            h_flex()
                .w_full()
                .gap_3()
                .justify_between()
                .items_center()
                .child(caption(s.impact_color.clone(), None, cx))
                .child(swatches(view, key, editor.color, cx)),
        )
        .child(
            v_flex()
                .w_full()
                .gap_1p5()
                .child(caption(
                    s.impact_hint_label.clone(),
                    Some(s.impact_hint_help.clone()),
                    cx,
                ))
                .child(Textarea::new(&editor.hint).small()),
        )
        .when_some(editor.message.clone(), |el, (problem, message)| {
            el.child(problem_line(problem, message, cx))
        })
        .child(
            h_flex()
                .w_full()
                .gap_2()
                .items_center()
                .when(saved, |el| {
                    el.child(
                        Button::new(("impact-remove", key))
                            .ghost()
                            .small()
                            .icon(Icon::new(Icons::Trash))
                            .label(s.remove.clone())
                            .on_click(move |_, _, cx| {
                                remove_view.update(cx, |this, cx| this.remove_label(key, cx))
                            }),
                    )
                })
                .child(div().flex_1())
                .child(
                    Button::new(("impact-cancel", key))
                        .ghost()
                        .small()
                        .label(s.cancel.clone())
                        .on_click(move |_, _, cx| {
                            cancel_view.update(cx, |this, cx| this.cancel_label(key, cx))
                        }),
                )
                .child(
                    Button::new(("impact-save", key))
                        .primary()
                        .small()
                        .label(s.save.clone())
                        .disabled(editor.problem.is_some())
                        .on_click(move |_, _, cx| {
                            save_view.update(cx, |this, cx| this.save_label(key, cx))
                        }),
                ),
        )
        .into_any_element()
}
