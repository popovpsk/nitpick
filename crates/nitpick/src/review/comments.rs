use gpui::{
    AnyElement, App, ElementId, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div,
    linear_color_stop, linear_gradient, prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    diff::{DiffAnnotation, DiffGutterMarker, DiffLineRange},
    h_flex,
    tag::Tag,
    text::TextView,
    v_flex,
};
use ui_resources::Icons;

use super::{
    ComposerTarget, DiscussionView, NoteView, ReviewView, avatars, note_actions, pending,
    remote_images,
};
use crate::localization::tr;
use crate::settings_store::settings;

const COLLAPSED_REMS: f32 = 14.;
const COMMENT_HOT_ZONE: &str = "comment-hot-zone";

pub fn render_annotation(
    view: &Entity<ReviewView>,
    annotation: &DiffAnnotation,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    match annotation.id() {
        ElementId::NamedInteger(name, ix) if name.as_ref() == "discussion" => {
            let discussions = view.read(cx).discussions();
            match discussions.get(*ix as usize) {
                Some(discussion) => div()
                    .px_3()
                    .py_1p5()
                    .child(render_discussion(view, *ix as usize, discussion, cx))
                    .into_any_element(),
                None => div().into_any_element(),
            }
        }
        ElementId::NamedInteger(name, ix) if name.as_ref() == "pending-draft" => div()
            .px_3()
            .py_1p5()
            .child(pending::render_draft(view, *ix as usize, cx))
            .into_any_element(),
        ElementId::NamedInteger(name, id) if name.as_ref() == "outgoing" => div()
            .px_3()
            .py_1p5()
            .child(super::outgoing::render_outgoing(view, *id, cx))
            .into_any_element(),
        ElementId::NamedInteger(name, _) if name.as_ref() == "draft" => div()
            .px_3()
            .py_1p5()
            .child(render_composer(view, cx))
            .into_any_element(),
        ElementId::NamedInteger(name, ix) if name.as_ref() == "moved-from" => {
            render_moved_hint(view, *ix as usize, true, cx)
        }
        ElementId::NamedInteger(name, ix) if name.as_ref() == "moved-to" => {
            render_moved_hint(view, *ix as usize, false, cx)
        }
        _ => div().into_any_element(),
    }
}

pub(super) fn render_discussion(
    view: &Entity<ReviewView>,
    ix: usize,
    discussion: &DiscussionView,
    cx: &App,
) -> AnyElement {
    let s = tr();
    let theme = cx.theme();
    let resolved = discussion.resolved;
    let replying = matches!(
        &view.read(cx).composer,
        Some(c) if matches!(&c.target, ComposerTarget::Reply(id) if *id == discussion.id)
    );
    let reply_view = view.clone();
    let resolve_view = view.clone();
    let ask_view = view.clone();
    let copy_view = view.clone();
    let can_ask = settings(cx).agent.enabled;
    let collapsed = view.read(cx).thread_collapsed(discussion);
    let resolving = discussion
        .resolve_id
        .as_ref()
        .is_some_and(|id| view.read(cx).resolving.contains(id));
    let toggle = {
        let toggle_view = view.clone();
        let id = discussion.id.clone();
        Button::new(ElementId::NamedInteger("thread-toggle".into(), ix as u64))
            .ghost()
            .xsmall()
            .icon(if collapsed {
                IconName::ChevronRight
            } else {
                IconName::ChevronDown
            })
            .tooltip(if collapsed {
                s.expand_thread.clone()
            } else {
                s.collapse_thread.clone()
            })
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                toggle_view.update(cx, |this, cx| this.toggle_thread(&id, cx));
            })
    };
    let card = h_flex()
        .max_w(px(820.))
        .gap_1()
        .p_2()
        .rounded(theme.radius_lg)
        .border_1()
        .border_color(if resolved {
            theme.border
        } else {
            theme.warning.opacity(0.5)
        })
        .bg(theme.popover)
        .text_color(theme.popover_foreground);
    if collapsed {
        let first = &discussion.notes[0];
        let expand_view = view.clone();
        let id = discussion.id.clone();
        return card
            .id(ElementId::NamedInteger(
                "thread-collapsed".into(),
                ix as u64,
            ))
            .items_center()
            .gap_2()
            .py_1()
            .cursor_pointer()
            .child(toggle)
            .child(avatars::render(
                first.avatar.as_ref(),
                &first.initials,
                first.tint,
                px(16.),
                cx,
            ))
            .child(
                div()
                    .flex_none()
                    .text_xs()
                    .font_semibold()
                    .child(first.author.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(discussion.preview.clone()),
            )
            .when_some(discussion.replies.clone(), |el, replies| {
                el.child(
                    h_flex()
                        .flex_none()
                        .gap_0p5()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(Icon::new(Icons::MessageSquare).xsmall())
                        .child(replies),
                )
            })
            .when(resolved, |el| {
                el.child(Tag::success().xsmall().child(s.resolved.clone()))
            })
            .on_click(move |_, _, cx| {
                expand_view.update(cx, |this, cx| this.toggle_thread(&id, cx));
            })
            .into_any_element();
    }
    let body = v_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .children(
            discussion
                .notes
                .iter()
                .map(|note| render_note(view, &discussion.id, note, cx)),
        )
        .children(
            view.read(cx)
                .drafts
                .replies_to(&discussion.id)
                .iter()
                .map(|&draft| pending::render_draft(view, draft, cx)),
        )
        .children(
            view.read(cx)
                .outbox
                .replies_to(&discussion.id)
                .map(|id| super::outgoing::render_outgoing(view, id, cx)),
        )
        .when(replying, |el| el.child(render_composer(view, cx)))
        .child(
            h_flex()
                .gap_1()
                .when(!replying && discussion.can_reply, |el| {
                    el.child(
                        Button::new(ElementId::NamedInteger("reply".into(), ix as u64))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(Icons::Reply))
                            .label(s.reply.clone())
                            .on_click(move |_, window, cx| {
                                reply_view.update(cx, |this, cx| {
                                    if let Some(id) = this.discussions.get(ix).map(|d| d.id.clone())
                                    {
                                        this.open_composer(ComposerTarget::Reply(id), window, cx)
                                    }
                                });
                            }),
                    )
                })
                .when(discussion.resolve_id.is_some(), |el| {
                    el.child(
                        Button::new(ElementId::NamedInteger("resolve".into(), ix as u64))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(Icons::CircleCheckBig))
                            .label(if resolved {
                                s.unresolve.clone()
                            } else {
                                s.resolve.clone()
                            })
                            .loading(resolving)
                            .disabled(resolving)
                            .on_click(move |_, window, cx| {
                                resolve_view.update(cx, |this, cx| {
                                    if let Some(id) =
                                        this.discussions.get(ix).and_then(|d| d.resolve_id.clone())
                                    {
                                        this.set_resolved(id, !resolved, window, cx)
                                    }
                                });
                            }),
                    )
                })
                .when(can_ask, |el| {
                    el.child(
                        Button::new(ElementId::NamedInteger("ask-thread".into(), ix as u64))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(Icons::Sparkles))
                            .label(s.ask_thread.clone())
                            .tooltip(s.ask_thread_tip.clone())
                            .on_click(move |_, window, cx| {
                                ask_view
                                    .update(cx, |this, cx| this.ask_about_thread(ix, window, cx));
                            }),
                    )
                })
                .child(
                    Button::new(ElementId::NamedInteger("copy-thread".into(), ix as u64))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Icons::Copy))
                        .label(s.copy_thread.clone())
                        .tooltip(s.copy_thread_tip.clone())
                        .on_click(move |_, _, cx| {
                            copy_view.update(cx, |this, cx| this.copy_thread(ix, cx));
                        }),
                )
                .when(resolved, |el| {
                    el.child(Tag::success().small().child(s.resolved.clone()))
                }),
        );
    card.items_start()
        .child(toggle)
        .child(body)
        .into_any_element()
}

fn render_note(
    view: &Entity<ReviewView>,
    discussion_id: &str,
    note: &NoteView,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let this = view.read(cx);
    if let Some(edit) = this.editing.as_ref().filter(|e| e.note_id == note.id) {
        return render_note_editor(view, note, edit.editor.clone(), this.note_busy, cx);
    }
    let collapsed = note.long && !this.expanded_notes.contains(&note.id);
    let actions = note.own.then(|| {
        let s = tr();
        let id = note.id;
        let edit_view = view.clone();
        let delete_view = view.clone();
        let edit_discussion = discussion_id.to_string();
        let delete_discussion = discussion_id.to_string();
        let body = note.body.clone();
        h_flex()
            .flex_none()
            .gap_0p5()
            .invisible()
            .group_hover("note", |style| style.visible())
            .child(
                Button::new(ElementId::NamedInteger("note-edit".into(), id))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Icons::Pencil))
                    .tooltip(s.edit_comment.clone())
                    .on_click(move |_, window, cx| {
                        let discussion = edit_discussion.clone();
                        let body = body.clone();
                        edit_view.update(cx, |this, cx| {
                            this.start_edit(discussion, id, body, window, cx)
                        });
                    }),
            )
            .child(
                Button::new(ElementId::NamedInteger("note-delete".into(), id))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Icons::Trash))
                    .tooltip(s.delete_comment.clone())
                    .on_click(move |_, window, cx| {
                        note_actions::confirm_delete(
                            &delete_view,
                            delete_discussion.clone(),
                            id,
                            window,
                            cx,
                        );
                    }),
            )
    });
    let body = div().text_sm().child(remote_markdown(
        ElementId::NamedInteger("note".into(), note.id),
        note.body.clone(),
        &view.read(cx).images,
    ));
    let body = if collapsed {
        div()
            .relative()
            .max_h(rems(COLLAPSED_REMS))
            .overflow_hidden()
            .child(body)
            .child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .h(px(32.))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(theme.popover.opacity(0.), 0.),
                        linear_color_stop(theme.popover, 1.),
                    )),
            )
            .into_any_element()
    } else {
        body.into_any_element()
    };
    let toggle = note.long.then(|| {
        let toggle_view = view.clone();
        let id = note.id;
        Button::new(ElementId::NamedInteger("note-toggle".into(), id))
            .ghost()
            .xsmall()
            .icon(if collapsed {
                IconName::ChevronDown
            } else {
                IconName::ChevronUp
            })
            .label(if collapsed {
                tr().show_more.clone()
            } else {
                tr().show_less.clone()
            })
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                toggle_view.update(cx, |this, cx| this.toggle_note(id, cx));
            })
    });
    v_flex()
        .group("note")
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(avatars::render(
                    note.avatar.as_ref(),
                    &note.initials,
                    note.tint,
                    px(20.),
                    cx,
                ))
                .child(div().text_sm().font_semibold().child(note.author.clone()))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(note.meta.clone()),
                )
                .children(actions),
        )
        .child(body)
        .children(toggle)
        .into_any_element()
}

fn render_note_editor(
    view: &Entity<ReviewView>,
    note: &NoteView,
    editor: Entity<super::comment_editor::CommentEditor>,
    busy: bool,
    cx: &App,
) -> AnyElement {
    let s = tr();
    let cancel_view = view.clone();
    let save_view = view.clone();
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(avatars::render(
                    note.avatar.as_ref(),
                    &note.initials,
                    note.tint,
                    px(20.),
                    cx,
                ))
                .child(div().text_sm().font_semibold().child(note.author.clone())),
        )
        .child(editor)
        .child(
            h_flex()
                .gap_2()
                .justify_end()
                .child(
                    Button::new(ElementId::NamedInteger("note-edit-cancel".into(), note.id))
                        .outline()
                        .small()
                        .label(s.cancel.clone())
                        .on_click(move |_, _, cx| {
                            cancel_view.update(cx, |this, cx| this.cancel_edit(cx))
                        }),
                )
                .child(
                    Button::new(ElementId::NamedInteger("note-edit-save".into(), note.id))
                        .primary()
                        .small()
                        .label(s.save.clone())
                        .loading(busy)
                        .disabled(busy)
                        .on_click(move |_, window, cx| {
                            save_view.update(cx, |this, cx| this.save_edit(window, cx))
                        }),
                ),
        )
        .into_any_element()
}

pub(super) fn render_composer(view: &Entity<ReviewView>, cx: &App) -> AnyElement {
    let s = tr();
    let this = view.read(cx);
    let Some(composer) = this.composer.as_ref() else {
        return div().into_any_element();
    };
    let to_review = this.can_draft(&composer.target);
    let resolvable = this.can_resolve_on_submit(&composer.target);
    let started = this.drafts.has_review();
    let editor = composer.editor.clone();
    let cancel_view = view.clone();
    let now_view = view.clone();
    let primary_view = view.clone();
    let resolve_view = view.clone();
    let direct = !this.direct_blocked(&composer.target);
    let hint = if to_review {
        composer.review_hint.clone()
    } else {
        composer.send_hint.clone()
    };
    let primary_label = match (to_review, started) {
        (false, _) => s.comment.clone(),
        (true, false) => s.start_review.clone(),
        (true, true) => s.add_to_review.clone(),
    };
    v_flex()
        .max_w(px(820.))
        .gap_2()
        .p_2()
        .rounded(cx.theme().radius_lg)
        .border_1()
        .border_color(cx.theme().primary.opacity(0.6))
        .bg(cx.theme().popover)
        .child(editor)
        .child(
            h_flex()
                .flex_wrap()
                .gap_2()
                .justify_end()
                .items_center()
                .child(
                    div()
                        .flex_grow(1.)
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(hint),
                )
                .when(resolvable, |el| {
                    el.child(
                        Checkbox::new("composer-resolve")
                            .small()
                            .label(s.resolve_thread.clone())
                            .checked(composer.resolve)
                            .on_click(move |_, _, cx| {
                                resolve_view.update(cx, |this, cx| this.toggle_composer_resolve(cx))
                            }),
                    )
                })
                .child(
                    Button::new("composer-cancel")
                        .outline()
                        .small()
                        .label(s.cancel.clone())
                        .on_click(move |_, window, cx| {
                            cancel_view
                                .update(cx, |this, cx| this.request_cancel_composer(window, cx))
                        }),
                )
                .when(to_review && direct, |el| {
                    el.child(
                        Button::new("composer-now")
                            .outline()
                            .small()
                            .label(s.comment_now.clone())
                            .on_click(move |_, window, cx| {
                                now_view
                                    .update(cx, |this, cx| this.submit_composer(false, window, cx))
                            }),
                    )
                })
                .child(
                    Button::new("composer-submit")
                        .primary()
                        .small()
                        .icon(Icon::new(if to_review {
                            Icons::ClipboardCheck
                        } else {
                            Icons::Send
                        }))
                        .label(primary_label)
                        .on_click(move |_, window, cx| {
                            primary_view.update(cx, |this, cx| this.submit_primary(window, cx))
                        }),
                ),
        )
        .into_any_element()
}

pub fn render_comment_marker(
    view: &Entity<ReviewView>,
    marker: &DiffGutterMarker,
    hot_width: Pixels,
    lane_width: Pixels,
    cx: &App,
) -> AnyElement {
    let position = marker.position();
    let range = DiffLineRange::new(
        position.path().clone(),
        position.side(),
        position.line(),
        position.line(),
    );
    let view = view.clone();
    div()
        .size_full()
        .relative()
        .child(
            div()
                .id("comment-hot-zone")
                .group(COMMENT_HOT_ZONE)
                .absolute()
                .top_0()
                .bottom_0()
                .right_0()
                .w(hot_width)
                .flex()
                .justify_end()
                .child(
                    div()
                        .id(marker.id().clone())
                        .h_full()
                        .w(lane_width)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .opacity(0.)
                        .group_hover(COMMENT_HOT_ZONE, |style| style.opacity(1.))
                        .child(
                            Icon::new(Icons::MessageSquarePlus)
                                .xsmall()
                                .text_color(cx.theme().muted_foreground.opacity(0.6)),
                        )
                        .on_click(move |_, window, cx| {
                            view.update(cx, |this, cx| this.open_line_composer(&range, window, cx))
                        }),
                ),
        )
        .into_any_element()
}

pub fn remote_markdown(
    id: impl Into<ElementId>,
    text: SharedString,
    images: &remote_images::ImageBase,
) -> TextView {
    let images = images.clone();
    let text = if !review_core::md_diff::is_shallow(&text) {
        tr().markdown_too_deep.clone()
    } else {
        match review_core::md_diff::fill_empty_list_items(&text) {
            std::borrow::Cow::Borrowed(_) => text,
            std::borrow::Cow::Owned(filled) => filled.into(),
        }
    };
    TextView::markdown(id, text)
        .image_source(move |uri| remote_images::source(&images, uri))
        .on_link_click(|url, event, _, cx| {
            if (event.standard_click() || event.is_middle_click()) && opens_in_browser(url) {
                cx.open_url(url);
            }
        })
}

pub fn opens_in_browser(url: &str) -> bool {
    let scheme = url
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase());
    matches!(scheme.as_deref(), Some("http" | "https" | "mailto"))
}

pub(super) fn moved_hint_label(
    to_destination: bool,
    same_file: bool,
    target_path: &str,
    start: u32,
    end: u32,
    s: &ui_resources::i18n::Strings,
) -> String {
    let range = if start == end {
        start.to_string()
    } else {
        format!("{start}\u{2013}{end}")
    };
    if same_file {
        if to_destination {
            s.moved_to_lines(&range)
        } else {
            s.moved_from_lines(&range)
        }
    } else {
        let target = format!("{target_path}:{range}");
        if to_destination {
            s.moved_to(&target)
        } else {
            s.moved_from(&target)
        }
    }
}

fn render_moved_hint(
    view: &Entity<ReviewView>,
    ix: usize,
    to_destination: bool,
    cx: &App,
) -> AnyElement {
    let this = view.read(cx);
    let Some(review) = this.review.as_ref() else {
        return div().into_any_element();
    };
    let Some(&block) = review.moved.get(ix) else {
        return div().into_any_element();
    };
    let Some(label) = this.moved_label(ix, to_destination) else {
        return div().into_any_element();
    };
    let s = tr();
    let theme = cx.theme();
    let jump_view = view.clone();
    let tip = label.clone();
    let id = if to_destination {
        ElementId::NamedInteger("moved-jump-to".into(), ix as u64)
    } else {
        ElementId::NamedInteger("moved-jump-from".into(), ix as u64)
    };
    h_flex()
        .w_full()
        .min_w_0()
        .overflow_hidden()
        .items_center()
        .gap_1p5()
        .child(
            h_flex()
                .id(id)
                .min_w_0()
                .max_w_full()
                .overflow_hidden()
                .items_center()
                .gap_1()
                .px_1p5()
                .py_0p5()
                .rounded(theme.radius)
                .cursor_pointer()
                .text_xs()
                .text_color(theme.foreground)
                .hover(|style| style.bg(theme.secondary))
                .tooltip(move |window, cx| {
                    gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
                .child(
                    Icon::new(if to_destination {
                        Icons::ArrowRight
                    } else {
                        Icons::ArrowLeft
                    })
                    .xsmall()
                    .flex_none()
                    .text_color(theme.muted_foreground),
                )
                .child(
                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(label),
                )
                .on_click(move |_, window, cx| {
                    jump_view.update(cx, |this, cx| {
                        this.jump_to_moved(ix, to_destination, window, cx)
                    });
                }),
        )
        .when(block.edited, |el| {
            el.child(
                div()
                    .flex_none()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(s.moved_edited.clone()),
            )
        })
        .into_any_element()
}

pub(super) fn format_thread_for_copy(
    discussion: &DiscussionView,
    request_ref: Option<&str>,
    current_head: Option<&str>,
) -> String {
    use std::fmt::Write as _;

    let mut out = String::new();
    if let Some(pos) = discussion.position.as_ref() {
        let new_path = pos.new_path.as_deref().filter(|p| !p.is_empty());
        let old_path = pos.old_path.as_deref().filter(|p| !p.is_empty());
        match (pos.new_line, pos.old_line) {
            (Some(new_line), Some(old_line)) => {
                if let Some(path) = new_path.or(old_path) {
                    if old_line != new_line {
                        let _ = writeln!(out, "File: `{path}:{new_line}` (old line {old_line})");
                    } else {
                        let _ = writeln!(out, "File: `{path}:{new_line}`");
                    }
                }
            }
            (Some(new_line), None) => {
                if let Some(path) = new_path.or(old_path) {
                    let _ = writeln!(out, "File: `{path}:{new_line}`");
                }
            }
            (None, Some(old_line)) => {
                if let Some(path) = old_path.or(new_path) {
                    let _ = writeln!(out, "File: `{path}:{old_line}` (old)");
                }
            }
            (None, None) => {
                if let Some(path) = new_path.or(old_path) {
                    let _ = writeln!(out, "File: `{path}`");
                }
            }
        }
    }
    let pos_head = discussion
        .position
        .as_ref()
        .and_then(|p| p.head_sha.as_deref())
        .filter(|sha| !sha.is_empty());
    let cur_head = current_head.filter(|sha| !sha.is_empty());
    match (pos_head, cur_head) {
        (Some(ph), Some(ch)) if ph != ch => {
            let _ = writeln!(out, "Commit: `{ph}` (outdated; current head `{ch}`)");
        }
        (Some(ph), _) => {
            let _ = writeln!(out, "Commit: `{ph}`");
        }
        (None, Some(ch)) => {
            let _ = writeln!(out, "Commit: `{ch}`");
        }
        (None, None) => {}
    }
    let status = if discussion.resolved {
        "resolved"
    } else {
        "open"
    };
    match request_ref.filter(|r| !r.is_empty()) {
        Some(reference) => {
            let _ = writeln!(out, "Review: {reference} ({status})");
        }
        None => {
            let _ = writeln!(out, "Status: {status}");
        }
    }
    for note in &discussion.notes {
        out.push('\n');
        let author = note.author.trim();
        let username = note.username.trim();
        let created = note.created_at.trim();
        let who = match (author.is_empty(), username.is_empty()) {
            (false, false) => format!("{author} (@{username})"),
            (true, false) => format!("@{username}"),
            (false, true) => author.to_owned(),
            (true, true) => String::new(),
        };
        match (who.is_empty(), created.is_empty()) {
            (false, false) => {
                let _ = writeln!(out, "{who} · {created}:");
            }
            (false, true) => {
                let _ = writeln!(out, "{who}:");
            }
            (true, false) => {
                let _ = writeln!(out, "{created}:");
            }
            (true, true) => {}
        }
        out.push_str(note.body.trim());
        out.push('\n');
    }
    out.trim_end().to_owned()
}
