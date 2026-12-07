use gpui::{
    AnyElement, App, Context, ElementId, Entity, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Icon, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    notification::Notification,
    spinner::Spinner,
    tag::Tag,
    v_flex,
};
use ui_resources::Icons;

use super::comments::remote_markdown;
use super::pending::confirm_discard_comment;
use super::{ComposerTarget, PostRequest, ReviewView};
use crate::localization::tr;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Reload {
    Pending(u64),
    Discussions(u64),
}

#[derive(Clone)]
pub(super) enum State {
    Queued,
    Sending,
    Sent(Reload),
    Failed(SharedString),
}

pub(super) struct Outgoing {
    id: u64,
    body: SharedString,
    target: ComposerTarget,
    request: PostRequest,
    to_review: bool,
    resolve: bool,
    state: State,
}

impl Outgoing {
    pub(super) fn new(
        body: String,
        target: ComposerTarget,
        request: PostRequest,
        to_review: bool,
        resolve: bool,
    ) -> Self {
        Self {
            id: 0,
            body: body.into(),
            target,
            request,
            to_review,
            resolve,
            state: State::Queued,
        }
    }

    fn unsent(&self) -> bool {
        !matches!(self.state, State::Sent(_))
    }
}

#[derive(Default)]
pub(super) struct Outbox {
    items: Vec<Outgoing>,
    next_id: u64,
    pub(super) pending_loads: u64,
    pub(super) discussion_loads: u64,
}

impl Outbox {
    pub(super) fn has_unsent(&self) -> bool {
        self.items.iter().any(Outgoing::unsent)
    }

    pub(super) fn drafts_in_flight(&self) -> bool {
        self.items.iter().any(|item| {
            item.to_review && matches!(item.state, State::Queued | State::Sending | State::Sent(_))
        })
    }

    pub(super) fn lines(
        &self,
    ) -> impl Iterator<Item = (u64, &ui_components::diff::DiffLinePosition)> {
        self.items.iter().filter_map(|item| match &item.target {
            ComposerTarget::Line(position) => Some((item.id, position)),
            _ => None,
        })
    }

    pub(super) fn overview_entries(&self) -> impl Iterator<Item = (&ComposerTarget, bool)> {
        self.items
            .iter()
            .map(|item| (&item.target, matches!(item.state, State::Failed(_))))
    }

    pub(super) fn replies_to<'a>(&'a self, discussion: &'a str) -> impl Iterator<Item = u64> + 'a {
        self.items
            .iter()
            .filter(
                move |item| matches!(&item.target, ComposerTarget::Reply(id) if id == discussion),
            )
            .map(|item| item.id)
    }

    pub(super) fn general(&self) -> impl Iterator<Item = u64> + '_ {
        self.items
            .iter()
            .filter(|item| matches!(item.target, ComposerTarget::General))
            .map(|item| item.id)
    }

    fn get(&self, id: u64) -> Option<&Outgoing> {
        self.items.iter().find(|item| item.id == id)
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Outgoing> {
        self.items.iter_mut().find(|item| item.id == id)
    }

    pub(super) fn prune(&mut self, loaded: Reload) -> bool {
        let before = self.items.len();
        self.items.retain(|item| match (&item.state, loaded) {
            (State::Sent(Reload::Pending(sent)), Reload::Pending(done)) => *sent > done,
            (State::Sent(Reload::Discussions(sent)), Reload::Discussions(done)) => *sent > done,
            _ => true,
        });
        self.items.len() != before
    }
}

impl ReviewView {
    pub(super) fn queue_outgoing(
        &mut self,
        mut item: Outgoing,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.outbox.next_id += 1;
        item.id = self.outbox.next_id;
        self.outbox.items.push(item);
        self.rebuild_annotations();
        self.pump_outgoing(window, cx);
        cx.notify();
    }

    fn pump_outgoing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .outbox
            .items
            .iter()
            .any(|item| matches!(item.state, State::Sending))
        {
            return;
        }
        let Some(ctx) = self.mr.clone() else {
            return;
        };
        let Some(item) = self
            .outbox
            .items
            .iter_mut()
            .find(|item| matches!(item.state, State::Queued))
        else {
            return;
        };
        item.state = State::Sending;
        let id = item.id;
        let body = item.body.to_string();
        let to_review = item.to_review;
        let resolve = item.resolve;
        let request = item.request.clone();
        let handle = self.drafts.pending.as_ref().and_then(|p| p.handle.clone());
        cx.spawn_in(window, async move |this, cx| {
            let result = net_runtime::spawn(async move {
                let number = ctx.request.number;
                match (request, to_review) {
                    (PostRequest::Reply(id), false) => {
                        ctx.client.reply(&ctx.project, number, &id, &body).await?;
                        if resolve
                            && let Err(err) = ctx
                                .client
                                .set_resolved(&ctx.project, number, &id, true)
                                .await
                        {
                            return Ok(Some(err.to_string()));
                        }
                        Ok(None)
                    }
                    (PostRequest::New(position), false) => ctx
                        .client
                        .comment(&ctx.project, number, &body, position.as_ref())
                        .await
                        .map(|_| None),
                    (PostRequest::Reply(id), true) => {
                        let target = forge::DraftTarget::Reply {
                            discussion_id: &id,
                            resolve,
                        };
                        ctx.client
                            .add_draft(&ctx.project, number, handle.as_ref(), &body, target)
                            .await
                            .map(|_| None)
                    }
                    (PostRequest::New(position), true) => {
                        let target = match position.as_ref() {
                            Some(position) => forge::DraftTarget::Line(position),
                            None => forge::DraftTarget::General,
                        };
                        ctx.client
                            .add_draft(&ctx.project, number, handle.as_ref(), &body, target)
                            .await
                            .map(|_| None)
                    }
                }
            })
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_outgoing(id, to_review, result, window, cx);
            });
        })
        .detach();
    }

    fn finish_outgoing(
        &mut self,
        id: u64,
        to_review: bool,
        result: Result<Option<String>, forge::Error>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Ok(Some(err)) = &result {
            log::warn!("resolving after a reply: {err}");
            window.push_notification(
                Notification::error(err.clone()).title(tr().resolve_failed.clone()),
                cx,
            );
        }
        let set = |this: &mut Self, state: State| {
            if let Some(item) = this.outbox.get_mut(id) {
                item.state = state;
            }
        };
        match result {
            Ok(_) if to_review => {
                set(
                    self,
                    State::Sent(Reload::Pending(self.outbox.pending_loads + 1)),
                );
                self.load_pending(cx);
            }
            Ok(_) => {
                set(
                    self,
                    State::Sent(Reload::Discussions(self.outbox.discussion_loads + 1)),
                );
                self.load_discussions(cx);
                self.push_watch.last_check = None;
                self.check_for_push(cx);
            }
            Err(err) => {
                log::warn!("posting a comment: {err}");
                let title = if to_review {
                    tr().draft_failed.clone()
                } else {
                    tr().comment_failed.clone()
                };
                let message: SharedString = match err {
                    forge::Error::DraftLineIgnored => {
                        self.load_pending(cx);
                        tr().draft_line_ignored.clone()
                    }
                    err => err.to_string().into(),
                };
                window.push_notification(Notification::error(message.clone()).title(title), cx);
                set(self, State::Failed(message));
            }
        }
        self.pump_outgoing(window, cx);
        self.rebuild_annotations();
        cx.notify();
    }

    fn retry_outgoing(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if !self.request_open() {
            return;
        }
        if let Some(item) = self.outbox.get_mut(id)
            && matches!(item.state, State::Failed(_))
        {
            item.state = State::Queued;
            self.invalidate_overview_markers();
            self.pump_outgoing(window, cx);
            cx.notify();
        }
    }

    fn edit_outgoing(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        if !self.request_open() {
            return;
        }
        if self.composer_has_text(cx) {
            self.reveal_composer(window, cx);
            return;
        }
        let Some(at) = self
            .outbox
            .items
            .iter()
            .position(|item| item.id == id && matches!(item.state, State::Failed(_)))
        else {
            return;
        };
        let item = self.outbox.items.remove(at);
        self.open_composer(item.target.clone(), window, cx);
        match self.composer.as_mut() {
            Some(composer) => {
                composer.resolve = item.resolve;
                let body = item.body.clone();
                composer
                    .input
                    .update(cx, |state, cx| state.set_value(body, window, cx));
            }
            None => self.outbox.items.insert(at, item),
        }
        self.rebuild_annotations();
        cx.notify();
    }

    fn discard_outgoing(&mut self, id: u64, cx: &mut Context<Self>) {
        self.outbox.items.retain(|item| item.id != id);
        self.rebuild_annotations();
        cx.notify();
    }
}

pub(super) fn render_outgoing(view: &Entity<ReviewView>, id: u64, cx: &App) -> AnyElement {
    let s = tr();
    let theme = cx.theme();
    let Some(item) = view.read(cx).outbox.get(id) else {
        return div().into_any_element();
    };
    let failed = match &item.state {
        State::Failed(message) => Some(message.clone()),
        _ => None,
    };
    let sent = matches!(item.state, State::Sent(_));
    let status = match &failed {
        None if sent => h_flex()
            .gap_1p5()
            .items_center()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(Icon::new(Icons::Check).xsmall())
            .child(s.sent.clone())
            .into_any_element(),
        None => h_flex()
            .gap_1p5()
            .items_center()
            .text_xs()
            .text_color(theme.muted_foreground)
            .child(Spinner::new().xsmall())
            .child(s.sending.clone())
            .into_any_element(),
        Some(message) => h_flex()
            .flex_1()
            .min_w_0()
            .gap_1p5()
            .items_center()
            .child(Tag::danger().xsmall().child(s.not_sent.clone()))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(message.clone()),
            )
            .into_any_element(),
    };
    let actions = failed.is_some().then(|| {
        let retry_view = view.clone();
        let edit_view = view.clone();
        let discard_view = view.clone();
        h_flex()
            .flex_none()
            .gap_0p5()
            .child(
                Button::new(ElementId::NamedInteger("outgoing-retry".into(), id))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Icons::RotateCcw))
                    .label(s.retry.clone())
                    .on_click(move |_, window, cx| {
                        retry_view.update(cx, |this, cx| this.retry_outgoing(id, window, cx))
                    }),
            )
            .child(
                Button::new(ElementId::NamedInteger("outgoing-edit".into(), id))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Icons::Pencil))
                    .label(s.edit_comment.clone())
                    .on_click(move |_, window, cx| {
                        edit_view.update(cx, |this, cx| this.edit_outgoing(id, window, cx))
                    }),
            )
            .child(
                Button::new(ElementId::NamedInteger("outgoing-discard".into(), id))
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Icons::Trash))
                    .tooltip(s.discard.clone())
                    .on_click(move |_, window, cx| {
                        let view = discard_view.clone();
                        confirm_discard_comment(window, cx, move |_, cx| {
                            view.update(cx, |this, cx| this.discard_outgoing(id, cx))
                        });
                    }),
            )
    });
    let border = match (&failed, item.to_review) {
        (Some(_), _) => theme.danger.opacity(0.6),
        (None, true) => theme.info.opacity(0.6),
        (None, false) => theme.border,
    };
    v_flex()
        .max_w(px(820.))
        .gap_1()
        .p_2()
        .rounded(theme.radius_lg)
        .border_1()
        .border_color(border)
        .bg(theme.popover)
        .text_color(theme.popover_foreground)
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .when(item.to_review, |el| {
                    el.child(Tag::info().xsmall().child(s.draft_tag.clone()))
                })
                .child(status)
                .children(actions),
        )
        .child(
            div()
                .text_sm()
                .when(failed.is_none(), |el| el.opacity(0.7))
                .child(remote_markdown(
                    ElementId::NamedInteger("outgoing-body".into(), id),
                    item.body.clone(),
                    &view.read(cx).images,
                )),
        )
        .into_any_element()
}
