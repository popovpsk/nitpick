use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    AnyElement, App, AppContext as _, Axis, Context, ElementId, Entity, Focusable as _,
    IntoElement, ParentElement as _, SharedString, Styled as _, Subscription, Window, div,
    prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    setting::{SettingField, SettingGroup, SettingItem},
    switch::Switch,
    v_flex,
};
use review_core::overview::ImpactKind;
use ui_resources::Icons;
use ui_resources::i18n::Strings;

use super::{AGENT_SAVE_DELAY, FIELD_MAX_WIDTH, SettingsView};
use crate::impact_labels::{
    LabelColor, LabelProblem, MAX_CUSTOM_LABELS, builtin_color, builtin_desc, builtin_tag,
    is_blank, label_chip, label_problems,
};
use crate::localization::tr;
use crate::settings_store::{ImpactLabel, settings, update_settings};

const ID_FIELD_REMS: f32 = 7.;

struct LabelRow {
    key: u64,
    id: Entity<InputState>,
    tag: Entity<InputState>,
    hint: Entity<InputState>,
    color: LabelColor,
    enabled: bool,
    problem: Option<(LabelProblem, SharedString)>,
    _subscriptions: [Subscription; 3],
}

pub(super) struct LabelsForm {
    rows: Vec<LabelRow>,
    baseline: Vec<ImpactLabel>,
    generation: Rc<Cell<u64>>,
    next_key: u64,
}

impl LabelsForm {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SettingsView>) -> Self {
        let saved = settings(cx).agent.impact_labels.clone();
        let mut form = Self {
            rows: Vec::new(),
            baseline: saved.clone(),
            generation: Rc::default(),
            next_key: 0,
        };
        form.fill(&saved, window, cx);
        form
    }

    fn fill(
        &mut self,
        labels: &[ImpactLabel],
        window: &mut Window,
        cx: &mut Context<SettingsView>,
    ) {
        self.rows = labels
            .iter()
            .map(|label| {
                self.next_key += 1;
                new_row(self.next_key, label, window, cx)
            })
            .collect();
        self.mark_problems(cx);
    }

    fn collect(&self, cx: &App) -> Vec<ImpactLabel> {
        self.rows
            .iter()
            .map(|row| ImpactLabel {
                id: row.id.read(cx).value().trim().to_string(),
                tag: row.tag.read(cx).value().trim().to_string(),
                color: row.color.id().to_string(),
                hint: row.hint.read(cx).value().trim().to_string(),
                enabled: row.enabled,
            })
            .collect()
    }

    fn mark_problems(&mut self, cx: &App) {
        let problems = label_problems(&self.collect(cx));
        for (row, problem) in self.rows.iter_mut().zip(problems) {
            if row.problem.as_ref().map(|(known, _)| *known) != problem {
                row.problem = problem.map(|problem| (problem, problem.message()));
            }
        }
    }

    fn focused(&self, window: &Window, cx: &App) -> bool {
        self.rows.iter().any(|row| {
            [&row.id, &row.tag, &row.hint]
                .into_iter()
                .any(|input| input.read(cx).focus_handle(cx).contains_focused(window, cx))
        })
    }

    fn free_color(&self) -> LabelColor {
        LabelColor::ALL
            .into_iter()
            .find(|color| {
                !ImpactKind::ALL
                    .into_iter()
                    .any(|kind| builtin_color(kind) == *color)
                    && !self.rows.iter().any(|row| row.color == *color)
            })
            .unwrap_or(LabelColor::CUSTOM)
    }
}

fn new_row(
    key: u64,
    label: &ImpactLabel,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> LabelRow {
    let s = tr();
    let input = |placeholder: SharedString,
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
    let id = input(s.impact_id_placeholder.clone(), &label.id, window, cx);
    let tag = input(s.impact_tag_placeholder.clone(), &label.tag, window, cx);
    let hint = input(s.impact_hint_placeholder.clone(), &label.hint, window, cx);
    let on_change = |this: &mut SettingsView,
                     _: Entity<InputState>,
                     event: &InputEvent,
                     cx: &mut Context<SettingsView>| {
        if matches!(event, InputEvent::Change) {
            this.schedule_labels_save(cx);
        }
    };
    let subscriptions = [
        cx.subscribe(&id, on_change),
        cx.subscribe(&tag, on_change),
        cx.subscribe(&hint, on_change),
    ];
    LabelRow {
        key,
        id,
        tag,
        hint,
        color: LabelColor::of(&label.color),
        enabled: label.enabled,
        problem: None,
        _subscriptions: subscriptions,
    }
}

impl SettingsView {
    fn schedule_labels_save(&mut self, cx: &mut Context<Self>) {
        self.labels.mark_problems(cx);
        let generation = self.labels.generation.get() + 1;
        self.labels.generation.set(generation);
        let counter = self.labels.generation.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(AGENT_SAVE_DELAY).await;
            if counter.get() != generation {
                return;
            }
            let _ = this.update(cx, |this, cx| this.save_labels(cx));
        })
        .detach();
        cx.notify();
    }

    fn save_labels(&mut self, cx: &mut Context<Self>) {
        self.labels.generation.set(self.labels.generation.get() + 1);
        self.labels.mark_problems(cx);
        let labels: Vec<ImpactLabel> = self
            .labels
            .collect(cx)
            .into_iter()
            .filter(|label| !is_blank(label))
            .collect();
        self.labels.baseline = labels.clone();
        if settings(cx).agent.impact_labels != labels {
            update_settings(cx, move |s| s.agent.impact_labels = labels);
        }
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
        let row = new_row(self.labels.next_key, &label, window, cx);
        let focus = row.id.read(cx).focus_handle(cx);
        self.labels.rows.push(row);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn edit_label(&mut self, key: u64, cx: &mut Context<Self>, edit: impl FnOnce(&mut LabelRow)) {
        let Some(ix) = self.labels.rows.iter().position(|row| row.key == key) else {
            return;
        };
        edit(&mut self.labels.rows[ix]);
        self.save_labels(cx);
    }

    fn remove_label(&mut self, key: u64, cx: &mut Context<Self>) {
        self.labels.rows.retain(|row| row.key != key);
        self.save_labels(cx);
    }

    pub(super) fn reload_labels(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let saved = settings(cx).agent.impact_labels.clone();
        if saved == self.labels.baseline || self.labels.focused(window, cx) {
            return;
        }
        self.labels.baseline = saved.clone();
        self.labels.fill(&saved, window, cx);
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
                .child(
                    v_flex()
                        .flex_1()
                        .max_w_3_5()
                        .gap_0p5()
                        .items_start()
                        .child(label_chip(tag.clone(), builtin_color(kind), cx).text_sm())
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(desc.clone()),
                        ),
                )
                .child(
                    Switch::new(ElementId::NamedInteger("impact-builtin".into(), ix as u64))
                        .checked(builtin_on(cx, kind))
                        .accessibility_label(tag.clone())
                        .on_click(move |on, _, cx| set_builtin(cx, kind, *on)),
                )
                .into_any_element()
        }
    })
    .keywords([tag, desc, SharedString::new_static(kind.keyword())])
}

pub(super) fn labels_group(view: &Entity<SettingsView>, s: &Strings) -> SettingGroup {
    let field_view = view.clone();
    ImpactKind::ALL
        .into_iter()
        .enumerate()
        .fold(
            SettingGroup::new()
                .title(s.impact_labels_group.clone())
                .description(s.impact_labels_desc.clone()),
            |group, (ix, kind)| group.item(builtin_item(kind, ix)),
        )
        .item(
            SettingItem::new(
                s.impact_custom.clone(),
                SettingField::render(move |_, _, cx| custom_labels(&field_view, cx)),
            )
            .layout(Axis::Vertical)
            .description(s.impact_custom_desc.clone()),
        )
}

fn custom_labels(view: &Entity<SettingsView>, cx: &App) -> AnyElement {
    let form = &view.read(cx).labels;
    let full = form.rows.len() >= MAX_CUSTOM_LABELS;
    let add_view = view.clone();
    v_flex()
        .w_full()
        .max_w(px(FIELD_MAX_WIDTH))
        .gap_3()
        .children(form.rows.iter().map(|row| label_row(view, row, cx)))
        .child(
            h_flex().child(
                Button::new("impact-add")
                    .small()
                    .icon(IconName::Plus)
                    .label(tr().impact_add.clone())
                    .disabled(full)
                    .on_click(move |_, window, cx| {
                        add_view.update(cx, |this, cx| this.add_label(window, cx))
                    }),
            ),
        )
        .into_any_element()
}

fn label_row(view: &Entity<SettingsView>, row: &LabelRow, cx: &App) -> AnyElement {
    let s = tr();
    let key = row.key;
    let preview: SharedString = [&row.tag, &row.id]
        .into_iter()
        .map(|input| input.read(cx).value())
        .find(|text| !text.trim().is_empty())
        .unwrap_or_else(|| s.impact_tag_placeholder.clone());
    let switch_view = view.clone();
    let remove_view = view.clone();
    let menu_view = view.clone();
    let current = row.color;
    v_flex()
        .w_full()
        .gap_1()
        .child(
            h_flex()
                .w_full()
                .gap_1p5()
                .items_center()
                .child(
                    Switch::new(ElementId::NamedInteger("impact-on".into(), key))
                        .small()
                        .checked(row.enabled)
                        .accessibility_label(preview.clone())
                        .on_click(move |on, _, cx| {
                            let on = *on;
                            switch_view.update(cx, |this, cx| {
                                this.edit_label(key, cx, |row| row.enabled = on)
                            })
                        }),
                )
                .child(
                    Button::new(ElementId::NamedInteger("impact-color".into(), key))
                        .ghost()
                        .small()
                        .tooltip(s.impact_color.clone())
                        .child(label_chip(preview, current, cx))
                        .dropdown_menu(move |menu, _, _| {
                            LabelColor::ALL.into_iter().fold(menu, |menu, color| {
                                let view = menu_view.clone();
                                menu.item(
                                    PopupMenuItem::element(move |_, cx| {
                                        h_flex()
                                            .gap_2()
                                            .items_center()
                                            .child(
                                                div()
                                                    .size(px(10.))
                                                    .rounded_full()
                                                    .bg(color.hsla(cx)),
                                            )
                                            .child(color.name())
                                    })
                                    .checked(color == current)
                                    .on_click(
                                        move |_, _, cx| {
                                            view.update(cx, |this, cx| {
                                                this.edit_label(key, cx, |row| row.color = color)
                                            })
                                        },
                                    ),
                                )
                            })
                        }),
                )
                .child(
                    div()
                        .w(rems(ID_FIELD_REMS))
                        .flex_none()
                        .child(Input::new(&row.id).small()),
                )
                .child(div().flex_1().min_w_0().child(Input::new(&row.tag).small()))
                .child(
                    Button::new(ElementId::NamedInteger("impact-remove".into(), key))
                        .ghost()
                        .small()
                        .icon(Icon::new(Icons::Trash))
                        .tooltip(s.impact_remove.clone())
                        .on_click(move |_, _, cx| {
                            remove_view.update(cx, |this, cx| this.remove_label(key, cx))
                        }),
                ),
        )
        .child(Input::new(&row.hint).small())
        .when_some(row.problem.clone(), |el, (problem, message)| {
            let theme = cx.theme();
            el.child(
                div()
                    .text_xs()
                    .text_color(if problem.incomplete() {
                        theme.muted_foreground
                    } else {
                        theme.danger
                    })
                    .child(message),
            )
        })
        .into_any_element()
}
