use std::path::PathBuf;
use std::rc::Rc;

use gpui::{
    AnyElement, Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, prelude::FluentBuilder as _,
    relative, rems,
};
use gpui_component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    text::TextView,
    v_flex,
};
use review_core::overview::{self, Depth, HiddenCheck, Impact, Overview};
use ui_resources::Icons;

use super::AgentPanel;
use super::messages::{Kind, guard_links};
use crate::impact_labels::ImpactStyles;
use crate::localization::tr;
use crate::review::overview::{
    CardRest, ImpactTag, NeedTag, OverviewCard, block_title, changed_labels, depth_label,
    impact_chip, impact_evidence, impact_tags, need_tags, needs_label, needs_list, numbered,
};
use crate::settings_store::{HideScope, add_hide_pattern};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Clipped {
    pub short: SharedString,
    pub full: Option<SharedString>,
}

impl Clipped {
    fn new(text: &str, max: usize) -> Self {
        let text = review_core::md_diff::shallow_or_code(text);
        let (short, cut) = overview::clip(&text, max);
        Self {
            short: review_core::md_diff::shallow_or_code(&short).into(),
            full: cut.then(|| SharedString::from(text)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CardRow {
    pub block: Option<usize>,
    pub number: Option<SharedString>,
    pub depth: Option<SharedString>,
    pub title: SharedString,
    pub why: Option<Clipped>,
    pub impacts: Vec<ImpactTag>,
    pub needs: Vec<NeedTag>,
    pub needs_label: Option<SharedString>,
    pub files: Option<SharedString>,
    pub added: Option<SharedString>,
    pub removed: Option<SharedString>,
    pub quiet: bool,
    pub progress: Option<SharedString>,
    pub complete: bool,
}

impl CardRow {
    fn needing(mut self, needs: &[(usize, String)]) -> Self {
        self.needs = need_tags(needs);
        self.needs_label = needs_label(needs);
        self
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum HiddenAction {
    Hide(SharedString),
    Done,
    Refused,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HiddenRow {
    pub path: SharedString,
    pub evidence: SharedString,
    pub pattern: SharedString,
    pub action: HiddenAction,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CardView {
    pub live: bool,
    pub gist: Option<Clipped>,
    pub impacts: Vec<ImpactTag>,
    pub rows: Vec<CardRow>,
    pub hidden: Vec<HiddenRow>,
    pub hidden_label: SharedString,
}

fn block_row(
    block: usize,
    number: usize,
    depth: Depth,
    title: Option<&str>,
    why: &str,
    impacts: &[Impact],
    styles: &ImpactStyles,
) -> CardRow {
    let title = block_title(number, title);
    let impacts = impact_tags(impacts, styles);
    CardRow {
        block: Some(block),
        number: Some(number.to_string().into()),
        depth: Some(depth_label(Some(depth))),
        title: title.into(),
        why: (!why.is_empty()).then(|| Clipped::new(why, overview::WHY_CHARS)),
        impacts,
        needs: Vec::new(),
        needs_label: None,
        files: None,
        added: None,
        removed: None,
        quiet: depth == Depth::Glance,
        progress: None,
        complete: false,
    }
}

fn group_row(title: SharedString, group: &CardRest) -> CardRow {
    let (progress, complete) = progress(group.viewed, group.files);
    CardRow {
        block: None,
        number: None,
        depth: None,
        title,
        why: None,
        impacts: Vec::new(),
        needs: Vec::new(),
        needs_label: None,
        files: Some(tr().overview_files(group.files).into()),
        added: None,
        removed: None,
        quiet: true,
        progress,
        complete,
    }
}

fn progress(viewed: usize, total: usize) -> (Option<SharedString>, bool) {
    let complete = total > 0 && viewed == total;
    let label = (viewed > 0 && !complete).then(|| format!("{viewed}/{total}").into());
    (label, complete)
}

pub(super) fn from_card(card: &OverviewCard, styles: &ImpactStyles) -> CardView {
    let mut rows: Vec<CardRow> = card
        .blocks
        .iter()
        .map(|block| {
            let mut row = block_row(
                block.block,
                block.number,
                block.depth,
                block.title.as_deref(),
                &block.why,
                &block.impacts,
                styles,
            )
            .needing(&block.needs);
            row.files = Some(tr().overview_files(block.files).into());
            (row.added, row.removed) = changed_labels(block.added, block.removed);
            (row.progress, row.complete) = progress(block.viewed, block.files);
            row
        })
        .collect();
    let s = tr();
    if let Some(deleted) = &card.deleted {
        rows.push(group_row(s.overview_deleted.clone(), deleted));
    }
    if let Some(rest) = &card.rest {
        rows.push(group_row(s.overview_rest.clone(), rest));
    }
    let hidden: Vec<HiddenRow> = card
        .hidden
        .iter()
        .map(|candidate| HiddenRow {
            path: candidate.path.clone().into(),
            evidence: candidate.evidence.clone().into(),
            pattern: candidate.pattern.clone().into(),
            action: match candidate.check {
                HiddenCheck::Hides(files) => HiddenAction::Hide(s.overview_hide(files).into()),
                HiddenCheck::Hidden => HiddenAction::Done,
                HiddenCheck::Refused => HiddenAction::Refused,
            },
        })
        .collect();
    CardView {
        live: true,
        gist: card
            .gist
            .as_deref()
            .map(|gist| Clipped::new(gist, overview::GIST_CHARS)),
        impacts: impact_tags(&card.impacts, styles),
        hidden_label: s.overview_hidden(hidden.len()).into(),
        rows,
        hidden,
    }
}

pub(super) fn from_draft(draft: &Overview, styles: &ImpactStyles) -> CardView {
    let s = tr();
    let links = draft.links();
    let hidden: Vec<HiddenRow> = draft
        .hidden
        .iter()
        .map(|candidate| HiddenRow {
            path: candidate.path.clone().into(),
            evidence: candidate.evidence.clone().into(),
            pattern: candidate.pattern.clone().into(),
            action: HiddenAction::Refused,
        })
        .collect();
    CardView {
        live: false,
        gist: draft
            .gist
            .as_deref()
            .map(|gist| Clipped::new(gist, overview::GIST_CHARS)),
        impacts: impact_tags(&draft.impacts, styles),
        rows: draft
            .blocks
            .iter()
            .enumerate()
            .map(|(ix, block)| {
                block_row(
                    ix,
                    ix + 1,
                    block.depth,
                    block.title.as_deref(),
                    &block.why,
                    &block.impacts,
                    styles,
                )
                .needing(&numbered(links.needs(ix)))
            })
            .collect(),
        hidden_label: s.overview_hidden(hidden.len()).into(),
        hidden,
    }
}

impl AgentPanel {
    pub(in crate::review) fn overview_running(&self) -> bool {
        self.turn
            .as_ref()
            .is_some_and(|turn| turn.request.kind() == Kind::Overview)
            || self
                .starting
                .as_ref()
                .is_some_and(|(kind, _)| *kind == Kind::Overview)
    }

    pub(in crate::review) fn overview_checking(&self) -> bool {
        self.turn
            .as_ref()
            .is_some_and(|turn| matches!(turn.request, super::logic::Request::Review { .. }))
    }

    pub(super) fn forget_card_state(&mut self) {
        self.card_why.clear();
        self.card_full.clear();
        self.card_gist = false;
    }

    pub(super) fn rebuild_card(&mut self) {
        let fresh = self.overview_running() || self.written.is_some();
        let stored = self
            .context
            .as_ref()
            .and_then(|context| context.card.clone());
        let styles = &self.styles;
        let view = match (&self.draft, stored) {
            (Some(draft), _) if fresh => Some(from_draft(draft, styles)),
            (_, Some(card)) => Some(from_card(&card, styles)),
            (Some(draft), None) => Some(from_draft(draft, styles)),
            (None, None) => None,
        };
        self.card = view.map(Rc::new);
    }

    pub(super) fn render_card(&self, fill: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let card = self.card.clone()?;
        let s = tr();
        let border = cx.theme().border;
        let collapsed = self.card_collapsed;
        let gist = match &card.gist {
            Some(gist) if self.card_gist => gist.full.clone().unwrap_or_else(|| gist.short.clone()),
            Some(gist) => gist.short.clone(),
            None if self.overview_checking() => s.overview_checking.clone(),
            None if self.overview_running() => s.overview_writing.clone(),
            None => s.overview_marker_plain.clone(),
        };
        let gist_cut = card.gist.as_ref().is_some_and(|gist| gist.full.is_some());
        let header = h_flex()
            .w_full()
            .gap_1()
            .items_start()
            .child(
                Button::new("overview-card-collapse")
                    .ghost()
                    .xsmall()
                    .icon(if collapsed {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    })
                    .tooltip(if collapsed {
                        s.overview_expand.clone()
                    } else {
                        s.overview_collapse.clone()
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.card_collapsed = !this.card_collapsed;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("overview-card-gist")
                    .flex_1()
                    .min_w_0()
                    .pt(rems(0.125))
                    .text_sm()
                    .font_medium()
                    .map(|el| {
                        if collapsed {
                            el.overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(gist)
                        } else {
                            el.child(guard_links(
                                TextView::markdown("overview-card-gist-text", gist)
                                    .selectable(false),
                            ))
                        }
                    })
                    .when(gist_cut, |el| {
                        el.cursor_pointer().on_click(cx.listener(|this, _, _, cx| {
                            this.card_gist = !this.card_gist;
                            cx.notify();
                        }))
                    }),
            );
        let mut body = v_flex().w_full().gap_0p5();
        if !collapsed {
            if !card.impacts.is_empty() {
                body = body.child(
                    v_flex()
                        .w_full()
                        .gap_1p5()
                        .pl(rems(1.75))
                        .pr_1()
                        .pb_1()
                        .children(card.impacts.iter().enumerate().map(|(ix, tag)| {
                            impact_evidence(("overview-card-impact", ix), tag, cx)
                        })),
                );
            }
            for (ix, row) in card.rows.iter().enumerate() {
                body = body.child(self.render_card_row(ix, row, card.live, cx));
            }
            if !card.hidden.is_empty() {
                body = body.child(self.render_hidden(&card, cx));
            }
        }
        Some(
            v_flex()
                .id("overview-card")
                .flex_none()
                .w_full()
                .when(!fill, |el| el.max_h(relative(0.5)))
                .when(fill, |el| el.flex_1().min_h_0())
                .overflow_y_scroll()
                .px_2()
                .py_2()
                .gap_1()
                .border_b_1()
                .border_color(border)
                .child(header)
                .child(body)
                .into_any_element(),
        )
    }

    fn render_card_row(
        &self,
        ix: usize,
        row: &CardRow,
        live: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let open = self.card_why.contains(&ix);
        let full = self.card_full.contains(&ix);
        let clickable = live && row.block.is_some();
        let block = row.block;
        let title_color = if row.complete || row.quiet {
            theme.muted_foreground
        } else {
            theme.foreground
        };
        let meta_color = theme.muted_foreground;
        let details = row.why.is_some()
            || !row.needs.is_empty()
            || row.impacts.iter().any(|tag| tag.evidence.is_some());
        let chevron = if details {
            div().flex_none().h(rems(1.25)).flex().items_center().child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .xsmall()
                .text_color(theme.muted_foreground),
            )
        } else {
            div().flex_none().w(rems(0.75))
        };
        let badge = match &row.number {
            Some(number) => div()
                .flex_none()
                .min_w(rems(1.25))
                .h(rems(1.25))
                .px_1()
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.radius)
                .bg(theme.secondary)
                .text_xs()
                .text_color(theme.secondary_foreground)
                .child(number.clone()),
            None => div().flex_none().w(rems(1.25)),
        };
        let meta = row.files.clone().map(|files| {
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .text_xs()
                .text_color(meta_color)
                .children(row.impacts.iter().map(|tag| impact_chip(tag, cx)))
                .child(files)
                .children(
                    row.added
                        .clone()
                        .map(|added| div().text_color(theme.success).child(added)),
                )
                .children(
                    row.removed
                        .clone()
                        .map(|removed| div().text_color(theme.danger).child(removed)),
                )
                .children(row.needs_label.clone())
                .children(row.progress.clone())
        });
        let hover = theme.list_hover;
        let open_button = clickable.then(|| {
            div()
                .flex_none()
                .invisible()
                .group_hover("overview-row", |style| style.visible())
                .child(
                    Button::new(("overview-row-open", ix))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Icons::ArrowUpRight))
                        .tooltip(tr().overview_open_group.clone())
                        .on_click(cx.listener(move |_, _, _, cx| {
                            cx.stop_propagation();
                            if let Some(block) = block {
                                cx.emit(super::AgentEvent::OpenBlock(block));
                            }
                        })),
                )
        });
        let line = h_flex()
            .id(("overview-row", ix))
            .group("overview-row")
            .w_full()
            .items_start()
            .px_1()
            .py_1()
            .gap_1p5()
            .rounded(theme.radius)
            .when(details || clickable, |el| {
                el.hover(move |style| style.bg(hover))
            })
            .when(details, |el| {
                el.cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.card_why.remove(&ix) {
                            this.card_why.insert(ix);
                        }
                        cx.notify();
                    }))
            })
            .child(chevron)
            .child(badge)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .text_color(title_color)
                            .line_clamp(2)
                            .child(row.title.clone()),
                    )
                    .children(meta),
            )
            .when(row.complete, |el| {
                el.child(
                    div().flex_none().h(rems(1.25)).flex().items_center().child(
                        Icon::new(IconName::Check)
                            .xsmall()
                            .text_color(theme.success),
                    ),
                )
            })
            .children(open_button);
        let why = row.why.as_ref().filter(|_| open).map(|why| {
            let text = if full {
                why.full.clone().unwrap_or_else(|| why.short.clone())
            } else {
                why.short.clone()
            };
            let cut = why.full.is_some();
            div()
                .id(("overview-row-reason", ix))
                .w_full()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(guard_links(
                    TextView::markdown(("overview-row-reason-text", ix), text).selectable(false),
                ))
                .when(cut, |el| {
                    el.cursor_pointer()
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !this.card_full.remove(&ix) {
                                this.card_full.insert(ix);
                            }
                            cx.notify();
                        }))
                })
        });
        let evidence = open && row.impacts.iter().any(|tag| tag.evidence.is_some());
        let needs = open && !row.needs.is_empty();
        let has_why = why.is_some();
        let reason = (has_why || needs || evidence).then(|| {
            let border = theme.border;
            v_flex()
                .w_full()
                .gap_1p5()
                .pl(rems(3.0))
                .pr_1()
                .pb_1p5()
                .children(row.depth.clone().map(|depth| {
                    div()
                        .text_xs()
                        .font_medium()
                        .text_color(theme.muted_foreground)
                        .child(depth)
                }))
                .children(why)
                .when(needs, |el| {
                    el.child(
                        needs_list("overview-row-needs", ix, &row.needs, cx)
                            .when(has_why, |el| el.pt_1p5().border_t_1().border_color(border)),
                    )
                })
                .when(evidence, |el| {
                    el.child(
                        v_flex()
                            .w_full()
                            .gap_1p5()
                            .when(has_why || needs, |el| {
                                el.pt_1p5().border_t_1().border_color(border)
                            })
                            .children(
                                row.impacts
                                    .iter()
                                    .filter(|tag| tag.evidence.is_some())
                                    .enumerate()
                                    .map(|(tag_ix, tag)| {
                                        impact_evidence(
                                            ElementId::NamedInteger(
                                                "overview-row-impact".into(),
                                                ((ix as u64) << 32) | (tag_ix as u64),
                                            ),
                                            tag,
                                            cx,
                                        )
                                    }),
                            ),
                    )
                })
        });
        v_flex()
            .w_full()
            .child(line)
            .children(reason)
            .into_any_element()
    }

    fn render_hidden(&self, card: &CardView, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let open = self.card_hidden;
        let has_repo = self.context.is_some();
        let toggle = h_flex()
            .id("overview-hidden-toggle")
            .w_full()
            .h(rems(1.5))
            .px_1()
            .gap_1()
            .items_center()
            .cursor_pointer()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(
                Icon::new(if open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                })
                .xsmall(),
            )
            .child(card.hidden_label.clone())
            .on_click(cx.listener(|this, _, _, cx| {
                this.card_hidden = !this.card_hidden;
                cx.notify();
            }));
        let mut list = v_flex().w_full().gap_2().pl(rems(1.25)).pr_1();
        if open {
            for (ix, candidate) in card.hidden.iter().enumerate() {
                let refused = candidate.action == HiddenAction::Refused;
                let action = match &candidate.action {
                    HiddenAction::Hide(label) => has_repo.then(|| {
                        let pattern = candidate.pattern.clone();
                        Button::new(("overview-hide", ix))
                            .small()
                            .label(label.clone())
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(context) = &this.context {
                                    add_hide_pattern(
                                        cx,
                                        HideScope::Repository(PathBuf::from(&context.repo)),
                                        pattern.to_string(),
                                    );
                                }
                            }))
                            .into_any_element()
                    }),
                    HiddenAction::Done => Some(
                        h_flex()
                            .gap_1()
                            .text_xs()
                            .text_color(theme.success)
                            .child(Icon::new(IconName::Check).xsmall())
                            .child(tr().overview_hidden_done.clone())
                            .into_any_element(),
                    ),
                    HiddenAction::Refused => Some(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(tr().overview_hidden_refused.clone())
                            .into_any_element(),
                    ),
                };
                list = list.child(
                    v_flex()
                        .w_full()
                        .gap_0p5()
                        .text_xs()
                        .when(refused, |el| el.opacity(0.6))
                        .child(
                            div()
                                .text_sm()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(candidate.path.clone()),
                        )
                        .when(!candidate.evidence.is_empty(), |el| {
                            el.child(
                                div()
                                    .text_color(theme.muted_foreground)
                                    .child(candidate.evidence.clone()),
                            )
                        })
                        .child(
                            div()
                                .font_family(theme.mono_font_family.clone())
                                .text_color(theme.muted_foreground)
                                .child(candidate.pattern.clone()),
                        )
                        .children(action),
                );
            }
        }
        v_flex()
            .w_full()
            .child(toggle)
            .when(open, |el| el.child(list))
            .into_any_element()
    }
}
