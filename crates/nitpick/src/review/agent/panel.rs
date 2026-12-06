use gpui::{
    Anchor, Animation, AnimationExt as _, AnyElement, App, AppContext as _, Context, CursorStyle,
    DragMoveEvent, ElementId, Empty, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, WeakEntity, Window,
    div, ease_out_quint, prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Textarea,
    menu::{DropdownMenu as _, PopupMenuItem},
    message_scroller::MessageScroller,
    popover::Popover,
    v_flex,
};
use ui_resources::Icons;

use super::logic::OverviewState;
use super::{AgentEvent, AgentPanel, Lookup, Phase, SLIDE};
use crate::localization::tr;
use crate::review::diff_panel::TOOLBAR_HEIGHT_REMS;
use crate::settings_store::settings;

#[derive(Clone)]
struct AgentResize;

impl Render for AgentResize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

pub(super) fn model_picker_footer(
    panel: WeakEntity<AgentPanel>,
) -> impl Fn(&mut Window, &mut App) -> AnyElement + 'static {
    move |_, cx| {
        let s = tr();
        let loading = panel
            .upgrade()
            .is_some_and(|panel| panel.read(cx).models_loading);
        let refresh_panel = panel.clone();
        let settings_panel = panel.clone();
        h_flex()
            .w_full()
            .justify_between()
            .gap_1()
            .child(
                Button::new("agent-picker-refresh")
                    .ghost()
                    .xsmall()
                    .icon(IconName::RefreshCw)
                    .label(s.refresh.clone())
                    .loading(loading)
                    .disabled(loading)
                    .on_click(move |_, window, cx| {
                        let _ = refresh_panel
                            .update(cx, |this, cx| this.refresh_models(true, window, cx));
                    }),
            )
            .child(
                Button::new("agent-picker-settings")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Settings)
                    .label(s.settings_ellipsis.clone())
                    .on_click(move |_, _, cx| {
                        let _ = settings_panel
                            .update(cx, |this, cx| this.open_settings_from_picker(cx));
                    }),
            )
            .into_any_element()
    }
}

pub(in crate::review) fn frame(panel: &Entity<AgentPanel>, cx: &App) -> Option<AnyElement> {
    let state = panel.read(cx);
    if !(state.open || state.closing) {
        return None;
    }
    let theme = cx.theme();
    let width = state.width;
    let closing = state.closing;
    let toggles = state.toggles;
    let resizing = panel.clone();
    let grip = theme.drag_border;
    let handle = div()
        .id("agent-resize")
        .group("agent-resize")
        .absolute()
        .top_0()
        .left(px(-3.))
        .h_full()
        .w(px(6.))
        .flex()
        .justify_center()
        .cursor(CursorStyle::ResizeLeftRight)
        .block_mouse_except_scroll()
        .child(
            div()
                .w(px(2.))
                .h_full()
                .group_hover("agent-resize", move |style| style.bg(grip)),
        )
        .on_drag(AgentResize, |drag, _, _, cx| {
            cx.stop_propagation();
            cx.new(|_| drag.clone())
        });
    let frame = div()
        .id("agent-panel")
        .relative()
        .flex_none()
        .h_full()
        .on_drag_move(move |event: &DragMoveEvent<AgentResize>, _, cx| {
            let width = event.bounds.right() - event.event.position.x;
            resizing.update(cx, |panel, cx| panel.resize(f32::from(width), cx));
        })
        .child(
            div()
                .size_full()
                .overflow_hidden()
                .border_l_1()
                .border_color(theme.border)
                .child(div().h_full().w(px(width)).child(panel.clone())),
        )
        .when(!closing, |el| el.child(handle))
        .when(closing, |el| {
            el.child(
                div()
                    .id("agent-closing")
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude(),
            )
        });
    Some(
        frame
            .with_animation(
                ElementId::NamedInteger("agent-slide".into(), toggles as u64),
                Animation::new(SLIDE).with_easing(ease_out_quint()),
                move |el, delta| {
                    let factor = if closing { 1.0 - delta } else { delta };
                    el.w(px(width * factor))
                },
            )
            .into_any_element(),
    )
}

impl AgentPanel {
    fn render_profile_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = tr();
        let theme = cx.theme();
        let busy = self.is_busy();
        let panel = cx.entity();
        let button = Button::new("agent-profile-picker")
            .ghost()
            .xsmall()
            .disabled(busy)
            .dropdown_caret(true)
            .tooltip(s.assistant_switch_agent.clone())
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(self.profile_name.clone()),
            );
        if busy {
            return div()
                .min_w_0()
                .max_w(rems(11.))
                .overflow_hidden()
                .child(button)
                .into_any_element();
        }
        div()
            .min_w_0()
            .max_w(rems(11.))
            .overflow_hidden()
            .child(
                button.dropdown_menu_with_anchor(Anchor::TopLeft, move |menu, _, cx| {
                    let agent = &settings(cx).agent;
                    let current = agent.active_profile().id;
                    let menu = agent.profiles().into_iter().fold(menu, |menu, profile| {
                        let checked = profile.id == current;
                        let panel = panel.clone();
                        let id = profile.id;
                        menu.item(PopupMenuItem::new(profile.name).checked(checked).on_click(
                            move |_, _, cx| {
                                let id = id.clone();
                                panel.update(cx, |this, cx| this.select_profile(id, cx));
                            },
                        ))
                    });
                    let settings_panel = panel.clone();
                    menu.separator().item(
                        PopupMenuItem::new(tr().settings_ellipsis.clone())
                            .icon(IconName::Settings)
                            .on_click(move |_, _, cx| {
                                settings_panel
                                    .update(cx, |_, cx| cx.emit(AgentEvent::OpenSettings));
                            }),
                    )
                }),
            )
            .into_any_element()
    }

    fn can_reset_conversation(&self) -> bool {
        (!self.messages.is_empty() || self.resumable) && !self.is_busy()
    }

    fn can_rebuild_overview(&self) -> bool {
        self.card.is_some() && self.can_request_overview()
    }

    fn render_reset_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = tr();
        let can_reset = self.can_reset_conversation();
        let can_rebuild = self.can_rebuild_overview();
        let tooltip = match (can_rebuild, can_reset) {
            (true, true) => s.assistant_reset_menu.clone(),
            (true, false) => s.overview_rebuild.clone(),
            (false, _) => s.assistant_reset_conversation.clone(),
        };
        let panel = cx.entity();
        Popover::new("agent-reset-conversation")
            .anchor(Anchor::TopRight)
            .trigger(
                Button::new("agent-reset-trigger")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Icons::RotateCcw))
                    .tooltip(tooltip),
            )
            .content(move |_, _, cx| {
                let s = tr();
                let theme = cx.theme();
                let popover = cx.entity();
                let state = panel.read(cx);
                let show_rebuild = state.can_rebuild_overview();
                let show_reset = state.can_reset_conversation();
                let both = show_rebuild && show_reset;
                let mut content = v_flex().w(px(270.)).gap_2p5();
                if show_rebuild {
                    let rebuild_popover = popover.clone();
                    let rebuild_panel = panel.clone();
                    let cancel_popover = popover.clone();
                    content = content.child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .child(s.overview_rebuild.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(s.overview_rebuild_desc.clone()),
                            )
                            .child(
                                h_flex()
                                    .justify_end()
                                    .gap_1p5()
                                    .pt_0p5()
                                    .when(!both, |el| {
                                        el.child(
                                            Button::new("agent-rebuild-cancel")
                                                .ghost()
                                                .xsmall()
                                                .label(s.cancel.clone())
                                                .on_click(move |_, window, cx| {
                                                    cancel_popover.update(cx, |state, cx| {
                                                        state.dismiss(window, cx)
                                                    });
                                                }),
                                        )
                                    })
                                    .child(
                                        Button::new("agent-rebuild-confirm")
                                            .outline()
                                            .xsmall()
                                            .icon(Icon::new(Icons::RotateCcw))
                                            .label(s.overview_rebuild_confirm.clone())
                                            .on_click(move |_, window, cx| {
                                                rebuild_panel.update(cx, |this, cx| {
                                                    this.rebuild_overview(cx)
                                                });
                                                rebuild_popover.update(cx, |state, cx| {
                                                    state.dismiss(window, cx)
                                                });
                                            }),
                                    ),
                            ),
                    );
                }
                if both {
                    content = content.child(div().h(px(1.)).w_full().bg(theme.border));
                }
                if show_reset {
                    let cancel_popover = popover.clone();
                    let confirm_popover = popover.clone();
                    let confirm_panel = panel.clone();
                    content = content.child(
                        v_flex()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_medium()
                                    .child(s.assistant_reset_conversation.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(s.assistant_reset_desc.clone()),
                            )
                            .child(
                                h_flex()
                                    .justify_end()
                                    .gap_1p5()
                                    .pt_0p5()
                                    .when(!both, |el| {
                                        el.child(
                                            Button::new("agent-reset-cancel")
                                                .ghost()
                                                .xsmall()
                                                .label(s.cancel.clone())
                                                .on_click(move |_, window, cx| {
                                                    cancel_popover.update(cx, |state, cx| {
                                                        state.dismiss(window, cx)
                                                    });
                                                }),
                                        )
                                    })
                                    .child(
                                        Button::new("agent-reset-confirm")
                                            .danger()
                                            .xsmall()
                                            .label(s.assistant_reset_confirm.clone())
                                            .on_click(move |_, window, cx| {
                                                confirm_panel.update(cx, |this, cx| {
                                                    this.clear_conversation(cx)
                                                });
                                                confirm_popover.update(cx, |state, cx| {
                                                    state.dismiss(window, cx)
                                                });
                                            }),
                                    ),
                            ),
                    );
                }
                content
            })
            .into_any_element()
    }

    fn render_title(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = tr();
        let theme = cx.theme();
        h_flex()
            .flex_none()
            .h(rems(TOOLBAR_HEIGHT_REMS))
            .px_3()
            .gap_1p5()
            .items_center()
            .border_b_1()
            .border_color(theme.border)
            .child(Icon::new(Icons::Sparkles).small().text_color(theme.primary))
            .child(div().flex_none().font_semibold().child(s.assistant.clone()))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .child(self.render_profile_button(cx)),
            )
            .when(self.can_start_overview_from_title(), |el| {
                el.child(
                    Button::new("agent-title-overview")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Icons::Sparkles))
                        .tooltip(s.assistant_request_overview.clone())
                        .on_click(cx.listener(|this, _, _, cx| this.request_overview(cx))),
                )
            })
            .when(
                self.can_reset_conversation() || self.can_rebuild_overview(),
                |el| el.child(self.render_reset_button(cx)),
            )
            .child(
                Button::new("agent-close")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip(s.assistant_close.clone())
                    .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
            )
            .into_any_element()
    }

    fn render_missing(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = tr();
        let theme = cx.theme();
        centered()
            .child(
                Icon::new(IconName::TriangleAlert)
                    .large()
                    .text_color(theme.warning),
            )
            .child(
                div()
                    .font_semibold()
                    .child(s.assistant_missing_title.clone()),
            )
            .child(
                div()
                    .text_sm()
                    .text_center()
                    .text_color(theme.muted_foreground)
                    .child(self.missing_hint.clone()),
            )
            .child(
                Button::new("agent-open-settings")
                    .small()
                    .label(s.assistant_open_settings.clone())
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(AgentEvent::OpenSettings))),
            )
            .into_any_element()
    }

    fn render_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = tr();
        let theme = cx.theme();
        let (title, hint) = if self.resumable {
            (
                s.assistant_resume_title.clone(),
                s.assistant_resume_hint.clone(),
            )
        } else {
            (
                s.assistant_overview_title.clone(),
                s.assistant_overview_hint.clone(),
            )
        };
        centered()
            .child(
                Icon::new(Icons::Sparkles)
                    .large()
                    .text_color(theme.muted_foreground),
            )
            .child(div().font_semibold().child(title))
            .child(
                div()
                    .text_sm()
                    .text_center()
                    .text_color(theme.muted_foreground)
                    .child(hint),
            )
            .when_some(self.failure(), |el, message| {
                el.child(
                    div()
                        .text_sm()
                        .text_center()
                        .text_color(theme.danger)
                        .child(message),
                )
            })
            .child(
                Button::new("agent-request-overview")
                    .primary()
                    .small()
                    .label(s.assistant_request_overview.clone())
                    .disabled(!self.can_request_overview())
                    .on_click(cx.listener(|this, _, _, cx| this.request_overview(cx))),
            )
            .into_any_element()
    }

    fn render_card_hint(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let theme = cx.theme();
        let failure = self.failure();
        let resume = self.resumable.then(|| tr().assistant_resume_hint.clone());
        if failure.is_none() && resume.is_none() {
            return None;
        }
        Some(
            v_flex()
                .flex_none()
                .gap_1()
                .px_3()
                .py_2()
                .text_xs()
                .children(resume.map(|hint| div().text_color(theme.muted_foreground).child(hint)))
                .children(failure.map(|message| div().text_color(theme.danger).child(message)))
                .into_any_element(),
        )
    }

    pub(in crate::review) fn failure(&self) -> Option<gpui::SharedString> {
        match &self.phase {
            Phase::Failed(message) => Some(message.clone()),
            _ => None,
        }
    }

    fn can_start_overview_from_title(&self) -> bool {
        !self.messages.is_empty()
            && self.overview == OverviewState::None
            && self.can_request_overview()
    }

    fn render_banner(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !matches!(self.overview, OverviewState::Outdated { .. }) || self.is_busy() {
            return None;
        }
        let s = tr();
        let theme = cx.theme();
        Some(
            h_flex()
                .flex_none()
                .gap_2()
                .px_3()
                .py_2()
                .items_center()
                .border_b_1()
                .border_color(theme.border)
                .bg(theme.warning.opacity(0.12))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .child(s.assistant_changed_banner.clone()),
                )
                .child(
                    Button::new("agent-update-overview")
                        .small()
                        .label(s.assistant_update_overview.clone())
                        .disabled(!self.can_request_overview())
                        .on_click(cx.listener(|this, _, _, cx| this.request_overview(cx))),
                )
                .into_any_element(),
        )
    }

    fn render_conversation(&self, cx: &mut Context<Self>) -> AnyElement {
        MessageScroller::new(
            "agent-messages",
            self.scroll.clone(),
            cx.processor(|this, ix, _, cx| this.render_row(ix, cx)),
        )
        .with_jump_button_label(tr().assistant_jump_to_latest.clone())
        .with_row_style(gpui::StyleRefinement::default().pb_3())
        .size_full()
        .into_any_element()
    }

    fn render_model_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let busy = self.is_busy();
        let color = if self.model.is_some() {
            theme.foreground
        } else {
            theme.muted_foreground
        };
        let trigger = Button::new("agent-model-picker")
            .ghost()
            .xsmall()
            .disabled(busy)
            .dropdown_caret(true)
            .tooltip(self.model_tooltip.clone())
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_xs()
                    .text_color(color)
                    .child(self.model_label.clone()),
            );
        if busy {
            return div()
                .min_w_0()
                .max_w_full()
                .overflow_hidden()
                .child(trigger)
                .into_any_element();
        }
        div()
            .min_w_0()
            .max_w_full()
            .overflow_hidden()
            .child(
                self.model_picker
                    .read(cx)
                    .popover("agent-model-popover", trigger, cx),
            )
            .into_any_element()
    }

    fn render_effort_button(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (label, overridden) = self.effort_label.as_ref()?;
        let s = tr();
        let theme = cx.theme();
        let busy = self.is_busy();
        let color = if *overridden {
            theme.foreground
        } else {
            theme.muted_foreground
        };
        let trigger = Button::new("agent-effort-picker")
            .ghost()
            .xsmall()
            .flex_none()
            .disabled(busy)
            .dropdown_caret(true)
            .tooltip(s.assistant_effort_tooltip.clone())
            .child(
                div()
                    .text_xs()
                    .whitespace_nowrap()
                    .text_color(color)
                    .child(label.clone()),
            );
        if busy {
            return Some(trigger.into_any_element());
        }
        let panel = cx.entity();
        Some(
            trigger
                .dropdown_menu_with_anchor(Anchor::BottomLeft, move |mut menu, _, cx| {
                    let state = panel.read(cx);
                    let current = state.effective_effort().unwrap_or_default();
                    let choices = state.effort_choices.clone();
                    for (ix, choice) in choices.into_iter().enumerate() {
                        if ix == 1 {
                            menu = menu.separator();
                        }
                        let checked = choice.value == current;
                        let value = choice.value;
                        let title: gpui::SharedString = choice.title.into();
                        let description = choice.description;
                        let panel = panel.clone();
                        let item = match description {
                            Some(desc) => {
                                let desc: gpui::SharedString = desc.into();
                                PopupMenuItem::element(move |_, cx| {
                                    v_flex()
                                        .flex_1()
                                        .min_w_0()
                                        .py_0p5()
                                        .max_w(px(240.))
                                        .child(div().text_sm().child(title.clone()))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(desc.clone()),
                                        )
                                })
                            }
                            None => PopupMenuItem::new(title),
                        };
                        menu = menu.item(item.checked(checked).on_click(move |_, _, cx| {
                            let value = value.clone();
                            panel.update(cx, |this, cx| this.select_effort(value, cx));
                        }));
                    }
                    menu
                })
                .into_any_element(),
        )
    }

    fn render_footer(&self, cx: &mut Context<Self>) -> AnyElement {
        let s = tr();
        let theme = cx.theme();
        if self.lookup == Lookup::Missing {
            return v_flex()
                .flex_none()
                .gap_2()
                .p_3()
                .border_t_1()
                .border_color(theme.border)
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(self.missing_hint.clone()),
                )
                .child(
                    Button::new("agent-footer-settings")
                        .small()
                        .label(s.assistant_open_settings.clone())
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(AgentEvent::OpenSettings))),
                )
                .into_any_element();
        }
        let busy = self.is_busy();
        let action = if busy {
            Button::new("agent-stop")
                .danger()
                .xsmall()
                .icon(Icon::new(Icons::Square))
                .tooltip(s.assistant_stop.clone())
                .on_click(cx.listener(|this, _, _, cx| this.interrupt(cx)))
        } else {
            Button::new("agent-send")
                .primary()
                .xsmall()
                .icon(Icon::new(Icons::Send))
                .tooltip(s.assistant_send.clone())
                .disabled(!self.can_send())
                .on_click(cx.listener(|this, _, window, cx| this.submit_input(window, cx)))
        };
        let failure = if self.messages.is_empty() {
            None
        } else {
            self.failure()
        };
        v_flex()
            .flex_none()
            .gap_2()
            .p_3()
            .border_t_1()
            .border_color(theme.border)
            .children(
                failure.map(|message| div().text_sm().text_color(theme.danger).child(message)),
            )
            .when(busy, |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(s.assistant_input_busy.clone()),
                )
            })
            .child(
                v_flex()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.input)
                    .bg(theme.background)
                    .pt_0p5()
                    .child(Textarea::new(&self.input).appearance(false))
                    .child(
                        h_flex()
                            .px_1p5()
                            .pb_1p5()
                            .pt_0p5()
                            .gap_1()
                            .items_center()
                            .justify_between()
                            .child(
                                h_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_1()
                                    .items_center()
                                    .child(self.render_model_button(cx))
                                    .children(self.render_effort_button(cx)),
                            )
                            .child(action),
                    ),
            )
            .into_any_element()
    }
}

fn centered() -> gpui::Div {
    v_flex()
        .size_full()
        .min_h_0()
        .items_center()
        .justify_center()
        .gap_3()
        .p_6()
}

impl Render for AgentPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let background = theme.sidebar;
        let title = self.render_title(cx);
        let banner = self.render_banner(cx);
        let conversation = !self.messages.is_empty() || self.is_busy();
        let fill = !conversation && self.lookup != Lookup::Missing && self.card.is_some();
        let card = self.render_card(fill, cx);
        let body = if conversation {
            Some(self.render_conversation(cx))
        } else if self.lookup == Lookup::Missing {
            Some(self.render_missing(cx))
        } else if fill {
            None
        } else {
            Some(self.render_empty(cx))
        };
        let hint = fill.then(|| self.render_card_hint(cx)).flatten();
        let footer = (self.lookup != Lookup::Missing || !self.messages.is_empty())
            .then(|| self.render_footer(cx));
        v_flex()
            .id("agent-panel-content")
            .size_full()
            .min_w_0()
            .bg(background)
            .child(title)
            .children(banner)
            .children(card)
            .children(hint)
            .children(body.map(|body| div().flex_1().min_h_0().child(body)))
            .children(footer)
    }
}
