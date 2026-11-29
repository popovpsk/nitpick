use std::ops::Range;

use gpui::{
    Action, App, Context, Entity, FocusHandle, Focusable, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, Styled as _, Window, actions, div,
    prelude::FluentBuilder as _, rems,
};
use gpui_component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Textarea, TextareaState},
    v_flex,
};
use review_core::markdown_edit::{self, Inline, LinePrefix, TextEdit};
use ui_resources::Icons;

use super::comments::remote_markdown;
use super::file_actions::OpenInEditor;
use super::remote_images::ImageBase;
use super::{AddComment, NextChange, NextFile, PreviousChange, PreviousFile, ToggleViewed};
use crate::localization::tr;

pub const CONTEXT: &str = "CommentEditor";

actions!(
    comment_editor,
    [
        Bold,
        Italic,
        Code,
        Link,
        Quote,
        BulletList,
        NumberedList,
        Suggest,
        TogglePreview,
    ]
);

pub struct CommentEditor {
    input: Entity<TextareaState>,
    suggestion: Option<SharedString>,
    preview: bool,
    preview_text: SharedString,
    images: ImageBase,
    focus: FocusHandle,
}

impl CommentEditor {
    pub fn new(
        input: Entity<TextareaState>,
        suggestion: Option<SharedString>,
        images: ImageBase,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            input,
            suggestion,
            preview: false,
            preview_text: SharedString::default(),
            images,
            focus: cx.focus_handle(),
        }
    }

    fn edit(
        &mut self,
        make: impl FnOnce(&str, Range<usize>) -> TextEdit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.preview {
            self.preview = false;
            cx.notify();
        }
        self.input.update(cx, |state, cx| {
            let text = state.value();
            let edit = make(&text, state.selected_range());
            state.set_selected_range(edit.range, cx);
            state.replace(edit.text, window, cx);
            state.set_selected_range(edit.selection, cx);
            state.focus(window, cx);
        });
    }

    fn inline(&mut self, style: Inline, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(
            |text, sel| markdown_edit::toggle_inline(text, sel, style),
            window,
            cx,
        );
    }

    fn prefix(&mut self, kind: LinePrefix, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(
            |text, sel| markdown_edit::toggle_line_prefix(text, sel, kind),
            window,
            cx,
        );
    }

    fn link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(markdown_edit::link, window, cx);
    }

    fn suggest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(lines) = self.suggestion.clone() else {
            return;
        };
        self.edit(
            |text, sel| markdown_edit::suggestion(text, sel, &lines),
            window,
            cx,
        );
    }

    fn toggle_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_preview(!self.preview, window, cx);
    }

    fn set_preview(&mut self, preview: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.preview = preview;
        self.preview_text = if preview {
            self.input.read(cx).value()
        } else {
            SharedString::default()
        };
        if preview {
            window.focus(&self.focus, cx);
        } else {
            self.input.update(cx, |state, cx| state.focus(window, cx));
        }
        cx.notify();
    }
}

impl Focusable for CommentEditor {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn tool(
    id: &'static str,
    icon: Icons,
    tooltip: SharedString,
    action: &dyn Action,
    on_click: impl Fn(&mut CommentEditor, &mut Window, &mut Context<CommentEditor>) + 'static,
    cx: &mut Context<CommentEditor>,
) -> Button {
    Button::new(id)
        .ghost()
        .xsmall()
        .icon(Icon::new(icon))
        .tooltip_with_action(tooltip, action, Some(CONTEXT))
        .on_click(cx.listener(move |this, _, window, cx| on_click(this, window, cx)))
}

fn keep_from_review<A: Action>(_: &A, window: &mut Window, cx: &mut App) {
    if window.has_focused_input(cx) {
        cx.propagate();
    }
}

impl Render for CommentEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = tr();
        let theme = cx.theme();
        let (border, muted, input_border, radius, background) = (
            theme.border,
            theme.muted_foreground,
            theme.input,
            theme.radius,
            theme.background,
        );
        let preview = self.preview;
        let tabs = h_flex()
            .gap_0p5()
            .child(
                Button::new("comment-write")
                    .ghost()
                    .xsmall()
                    .label(s.comment_write.clone())
                    .selected(!preview)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.set_preview(false, window, cx)),
                    ),
            )
            .child(
                Button::new("comment-preview")
                    .ghost()
                    .xsmall()
                    .label(s.comment_preview.clone())
                    .selected(preview)
                    .tooltip_with_action(
                        s.cmd_toggle_preview.clone(),
                        &TogglePreview,
                        Some(CONTEXT),
                    )
                    .on_click(
                        cx.listener(|this, _, window, cx| this.set_preview(true, window, cx)),
                    ),
            );
        let tools = h_flex()
            .gap_0p5()
            .when(self.suggestion.is_some(), |el| {
                el.child(tool(
                    "comment-suggest",
                    Icons::FileDiff,
                    s.fmt_suggest.clone(),
                    &Suggest,
                    |this, window, cx| this.suggest(window, cx),
                    cx,
                ))
                .child(div().w_px().h(rems(1.)).mx_1().bg(border))
            })
            .child(tool(
                "comment-bold",
                Icons::Bold,
                s.fmt_bold.clone(),
                &Bold,
                |this, window, cx| this.inline(Inline::Bold, window, cx),
                cx,
            ))
            .child(tool(
                "comment-italic",
                Icons::Italic,
                s.fmt_italic.clone(),
                &Italic,
                |this, window, cx| this.inline(Inline::Italic, window, cx),
                cx,
            ))
            .child(tool(
                "comment-code",
                Icons::Code,
                s.fmt_code.clone(),
                &Code,
                |this, window, cx| this.inline(Inline::Code, window, cx),
                cx,
            ))
            .child(tool(
                "comment-link",
                Icons::Link,
                s.fmt_link.clone(),
                &Link,
                |this, window, cx| this.link(window, cx),
                cx,
            ))
            .child(tool(
                "comment-quote",
                Icons::TextQuote,
                s.fmt_quote.clone(),
                &Quote,
                |this, window, cx| this.prefix(LinePrefix::Quote, window, cx),
                cx,
            ))
            .child(tool(
                "comment-bullets",
                Icons::List,
                s.fmt_bullets.clone(),
                &BulletList,
                |this, window, cx| this.prefix(LinePrefix::Bullet, window, cx),
                cx,
            ))
            .child(tool(
                "comment-numbered",
                Icons::ListOrdered,
                s.fmt_numbered.clone(),
                &NumberedList,
                |this, window, cx| this.prefix(LinePrefix::Numbered, window, cx),
                cx,
            ));
        let body = if preview {
            let text = self.preview_text.clone();
            let content = if text.trim().is_empty() {
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(s.preview_empty.clone())
                    .into_any_element()
            } else {
                remote_markdown(
                    ("comment-preview-body", cx.entity_id().as_u64()),
                    text,
                    &self.images,
                )
                .selectable(true)
                .into_any_element()
            };
            div()
                .min_h(rems(4.5))
                .px_3()
                .py_2()
                .rounded(radius)
                .border_1()
                .border_color(input_border)
                .child(content)
                .into_any_element()
        } else {
            div()
                .rounded(radius)
                .border_1()
                .border_color(input_border)
                .bg(background)
                .child(Textarea::new(&self.input).appearance(false))
                .into_any_element()
        };
        v_flex()
            .key_context(CONTEXT)
            .track_focus(&self.focus)
            .gap_1()
            .on_action(keep_from_review::<ToggleViewed>)
            .on_action(keep_from_review::<AddComment>)
            .on_action(keep_from_review::<NextChange>)
            .on_action(keep_from_review::<PreviousChange>)
            .on_action(keep_from_review::<NextFile>)
            .on_action(keep_from_review::<PreviousFile>)
            .on_action(keep_from_review::<OpenInEditor>)
            .on_action(
                cx.listener(|this, _: &Bold, window, cx| this.inline(Inline::Bold, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &Italic, window, cx| this.inline(Inline::Italic, window, cx)),
            )
            .on_action(
                cx.listener(|this, _: &Code, window, cx| this.inline(Inline::Code, window, cx)),
            )
            .on_action(cx.listener(|this, _: &Link, window, cx| this.link(window, cx)))
            .on_action(
                cx.listener(|this, _: &Quote, window, cx| {
                    this.prefix(LinePrefix::Quote, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &BulletList, window, cx| {
                this.prefix(LinePrefix::Bullet, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NumberedList, window, cx| {
                this.prefix(LinePrefix::Numbered, window, cx)
            }))
            .on_action(cx.listener(|this, _: &Suggest, window, cx| this.suggest(window, cx)))
            .on_action(
                cx.listener(|this, _: &TogglePreview, window, cx| this.toggle_preview(window, cx)),
            )
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .flex_wrap()
                    .gap_1()
                    .child(tabs)
                    .child(tools),
            )
            .child(body)
    }
}
