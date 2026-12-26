use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    Anchor, Animation, AnimationExt as _, AnyElement, App, AppContext as _, ClickEvent, Context,
    CursorStyle, DragMoveEvent, ElementId, Empty, Entity, FocusHandle, Focusable as _,
    HighlightStyle, Hsla, InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, ParentElement as _, Pixels, Render, ScrollDelta, ScrollEvent, SharedString,
    StatefulInteractiveElement as _, Styled as _, StyledText, Window, canvas, div, ease_out_quint,
    prelude::FluentBuilder as _, px, rems,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
    StyledExt as _, WindowExt as _,
    button::{Button, ButtonGroup, ButtonVariant, ButtonVariants as _, DropdownButton},
    h_flex,
    menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem},
    progress::Progress as ProgressBar,
    spinner::Spinner,
    tag::Tag,
    tooltip::Tooltip,
    v_flex,
};
use review_core::{FileStatus, FileTree, MovedBlock};
use ui_components::diff::{
    Diff, DiffChangeIndicator, DiffGutterMarker, DiffHoverHighlight, DiffMode,
};
use ui_resources::Icons;

use super::overview::SectionKey;
use super::scope::ViewedState;
use super::{
    AddComment, AskAgent, Busy, COMMENT_MARKER, CrossHint, FindFile, FindInFile, FocusDiff,
    FocusTree, LoadState, LoadedReview, MOVED_FROM_MARKER, MOVED_TO_MARKER, NextChange, NextFile,
    OpenDiffLink, PreviousChange, PreviousFile, PullSide, Refresh, ReviewSource, ReviewView,
    TREE_SLIDE, ToggleAgent, ToggleAllFiles, ToggleBlame, ToggleBlocks, ToggleRenderedMarkdown,
    ToggleTree, ToggleViewed, agent, comment_list, comments, feed, file_actions,
};
use crate::localization::tr;
use crate::picker::Picker;
use crate::settings_store::{
    DiffLayout, DiffViewMode, SPLIT_MIN_COLUMN, SPLIT_RATIO_RANGE, TreeSide, WrapLines,
    fit_split_ratio, settings, update_settings,
};

impl ReviewView {
    fn render_header(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let s = tr();
        let busy = self.busy;
        let chips = match &self.source {
            ReviewSource::Branches { target, source } => Some((
                branch_chip(
                    0,
                    target.clone(),
                    PullSide::Target,
                    self.branch_pickers.picker(PullSide::Target),
                    busy,
                    cx,
                ),
                branch_chip(
                    1,
                    source.clone(),
                    PullSide::Source,
                    self.branch_pickers.picker(PullSide::Source),
                    busy,
                    cx,
                ),
            )),
            ReviewSource::MergeRequest { .. } | ReviewSource::WorkingTree { .. } => None,
        };
        let worktree_chip = self
            .source
            .is_working_tree()
            .then(|| {
                let show = self.worktree_picker.has_multiple()
                    || (self.source.worktree_path().is_some() && !self.worktree_picker.is_empty());
                show.then(|| {
                    let label = self
                        .worktree_display_name()
                        .unwrap_or_else(|| s.worktree_detached.clone());
                    let trigger = Button::new("pick-worktree")
                        .ghost()
                        .small()
                        .icon(Icon::new(Icons::GitBranch))
                        .label(label)
                        .tooltip(s.switch_worktree.clone());
                    let popover = self.worktree_picker.picker().read(cx).popover(
                        "worktree-picker",
                        trigger,
                        cx,
                    );
                    let theme = cx.theme();
                    h_flex()
                        .flex_none()
                        .items_center()
                        .rounded(theme.radius)
                        .bg(theme.secondary)
                        .child(popover)
                        .into_any_element()
                })
            })
            .flatten();
        self.refresh_header_text(cx);
        let commits = self.render_commits_button(cx);
        let theme = cx.theme();
        let mut left = h_flex().flex_1().min_w_0().gap_2().items_center();
        match (&self.source, &self.mr) {
            (_, Some(ctx)) => {
                let request = &ctx.request;
                let url = request.web_url.clone();
                left = left
                    .child(
                        Icon::new(Icons::GitPullRequest)
                            .small()
                            .text_color(theme.primary),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .font_semibold()
                            .child(format!("{} {}", request.reference(), request.title)),
                    )
                    .map(|el| match request.state {
                        forge::RequestState::Open => el,
                        forge::RequestState::Merged => el.child(
                            Tag::info()
                                .xsmall()
                                .flex_none()
                                .child(s.request_merged.clone()),
                        ),
                        forge::RequestState::Closed => el.child(
                            Tag::danger()
                                .xsmall()
                                .flex_none()
                                .child(s.request_closed.clone()),
                        ),
                    })
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{} → {} · {}",
                                request.source_branch, request.target_branch, request.author.name
                            )),
                    )
                    .children(commits)
                    .child(
                        Button::new("open-mr")
                            .ghost()
                            .xsmall()
                            .icon(IconName::ExternalLink)
                            .tooltip(s.open_in_browser.clone())
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    );
            }
            (ReviewSource::Branches { .. }, None) => {
                left = left.child(
                    Icon::new(Icons::GitCompare)
                        .small()
                        .text_color(theme.primary),
                );
                if let Some((target_chip, source_chip)) = chips {
                    left = left
                        .child(target_chip)
                        .child(div().text_color(theme.muted_foreground).child("←"))
                        .child(source_chip);
                }
                left = left.children(commits);
            }
            (ReviewSource::WorkingTree { .. }, None) => {
                left = left
                    .child(Icon::new(Icons::FilePen).small().text_color(theme.primary))
                    .child(div().font_semibold().child(s.uncommitted_changes.clone()));
                if let Some(chip) = worktree_chip {
                    left = left.child(chip);
                    if let Some(review) = &self.review {
                        left = left.child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(short_sha(&review.base_sha).to_string()),
                        );
                    }
                } else if let Some(review) = &self.review {
                    left = left.child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(format!(
                                "{} · {}",
                                review.target,
                                short_sha(&review.base_sha)
                            )),
                    );
                }
            }
            (ReviewSource::MergeRequest { forge, number, .. }, None) => {
                left = left
                    .child(Icon::new(Icons::GitPullRequest).small())
                    .child(forge.reference(*number));
            }
        }
        let approve_button = self.approval.as_ref().and_then(|approval| {
            let label = approval.label.clone()?;
            let mine = approval.approved_by_me;
            let actionable = approval.can_approve || approval.can_unapprove;
            Some(
                Button::new("approve")
                    .small()
                    .icon(Icon::new(if mine {
                        Icons::CircleCheckBig
                    } else {
                        Icons::ThumbsUp
                    }))
                    .label(label)
                    .map(|button| {
                        if mine {
                            button.success()
                        } else if approval.can_approve {
                            button.outline()
                        } else {
                            button.ghost()
                        }
                    })
                    .loading(self.approval_busy)
                    .tooltip(approval.tooltip.clone())
                    .when(actionable, |button| {
                        button.on_click(
                            cx.listener(|this, _, window, cx| this.toggle_approval(window, cx)),
                        )
                    }),
            )
        });
        let review_button = self.drafts.has_review().then(|| {
            Button::new("pending-review")
                .primary()
                .small()
                .icon(Icon::new(Icons::ClipboardCheck))
                .label(self.drafts.button_label.clone())
                .loading(self.drafts.submitting)
                .tooltip(s.review_tooltip.clone())
                .on_click(cx.listener(|this, _, window, cx| this.open_review_sheet(window, cx)))
        });
        let notes_button = (self.takes_notes() && !self.drafts.list.is_empty()).then(|| {
            Button::new("local-notes")
                .outline()
                .small()
                .icon(Icon::new(Icons::MessageSquareText))
                .label(self.drafts.button_label.clone())
                .tooltip(s.notes_tooltip.clone())
                .on_click(cx.listener(|this, _, window, cx| this.open_notes_sheet(window, cx)))
        });
        let comments_button = self.mr.as_ref().map(|_| {
            let count = self.comments_count();
            Button::new("general-comments")
                .ghost()
                .small()
                .icon(Icon::new(Icons::MessageSquareText))
                .label(count.to_string())
                .loading(self.discussions_loading)
                .tooltip(tr().comments.clone())
                .on_click(cx.listener(|this, _, window, cx| {
                    comment_list::open_comments_sheet(this, window, cx)
                }))
        });
        let agent_button = settings(cx).agent.enabled.then(|| {
            let panel = self.agent.read(cx);
            Button::new("assistant")
                .ghost()
                .small()
                .icon(Icon::new(Icons::Sparkles))
                .selected(panel.has_unread())
                .tooltip_with_action(s.toggle_assistant.clone(), &ToggleAgent, Some("Review"))
                .on_click(cx.listener(|this, _, _, cx| this.toggle_agent(cx)))
        });
        h_flex()
            .flex_none()
            .h(px(40.))
            .px_3()
            .gap_2()
            .items_center()
            .border_b_1()
            .border_color(theme.border)
            .child(left)
            .when(
                self.review.as_ref().is_some_and(|r| r.context_limited),
                |el| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(theme.warning)
                            .child(s.context_limited.clone()),
                    )
                },
            )
            .children(review_button)
            .children(notes_button)
            .children(approve_button)
            .child(
                Button::new("refresh-review")
                    .ghost()
                    .small()
                    .icon(IconName::RefreshCw)
                    .loading(busy == Some(Busy::Refreshing))
                    .tooltip_with_action(s.refresh.clone(), &Refresh, Some("Review"))
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .children(comments_button)
            .children(agent_button)
            .into_any_element()
    }

    pub(super) fn render_viewed_progress(
        &mut self,
        fit: ProgressFit,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let text = self.header_text.as_ref()?;
        let summary = text.summary();
        let progress_label = text.progress.clone();
        let progress_tooltip = text.progress_tooltip.clone();
        let progress_lines = text.progress_lines.clone();
        let theme = cx.theme();
        let (_, total) = summary.display();
        (total > 0).then(|| {
            let complete = summary.complete();
            let percent = summary.bar_percent();
            let view = cx.entity();
            Button::new("viewed-progress")
                .ghost()
                .small()
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .when(fit.label, |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_color(if complete {
                                        theme.success
                                    } else {
                                        theme.muted_foreground
                                    })
                                    .child(progress_label),
                            )
                        })
                        .child(
                            ProgressBar::new("viewed-progress-bar")
                                .xsmall()
                                .w(fit.bar)
                                .value(percent)
                                .when(complete, |bar| bar.color(theme.success)),
                        ),
                )
                .tooltip(progress_tooltip)
                .dropdown_menu_with_anchor(Anchor::TopLeft, move |mut menu, _, _| {
                    let view = view.clone();
                    for line in progress_lines.iter() {
                        menu = menu.label(line.clone());
                    }
                    if !progress_lines.is_empty() {
                        menu = menu.separator();
                    }
                    menu.item(
                        PopupMenuItem::new(tr().reset_progress_ellipsis.clone())
                            .icon(Icon::new(Icons::RotateCcw))
                            .on_click(move |_, window, cx| {
                                confirm_reset_progress(&view, window, cx)
                            }),
                    )
                })
                .into_any_element()
        })
    }

    pub(super) fn cached_progress(&mut self, cx: &App) -> ProgressSummary {
        match self.header_text.as_ref() {
            Some(text) => text.summary(),
            None => {
                self.refresh_header_text(cx);
                self.header_text
                    .as_ref()
                    .map_or_else(|| self.progress_summary(cx), HeaderText::summary)
            }
        }
    }

    pub(super) fn moved_label(&self, ix: usize, to_destination: bool) -> Option<SharedString> {
        let (to_label, from_label) = self.header_text.as_ref()?.moved_labels.get(ix)?;
        Some(if to_destination {
            to_label.clone()
        } else {
            from_label.clone()
        })
    }

    fn refresh_header_text(&mut self, cx: &App) {
        let summary = self.progress_summary(cx);
        let commits = self
            .review
            .as_ref()
            .map_or(0, |review| review.commits.len());
        let has_review = self.review.is_some();
        let lang = ui_resources::i18n::active();
        let key = (
            summary,
            commits,
            self.install_generation,
            self.moved_generation,
            has_review,
            lang,
        );
        if self
            .header_text
            .as_ref()
            .is_some_and(|text| text.key == key)
        {
            return;
        }
        let s = tr();
        let moved_key = (
            self.install_generation,
            self.moved_generation,
            has_review,
            lang,
        );
        let moved_labels = match self.header_text.as_ref() {
            Some(prev) if prev.moved_key == moved_key => prev.moved_labels.clone(),
            _ => Rc::new(build_moved_labels(
                self.review.as_deref(),
                self.moved_blocks(),
                s,
            )),
        };
        let commits_tooltip = match (&self.source, &self.review) {
            (ReviewSource::Branches { .. }, Some(review)) => s
                .merge_base(short_sha(&review.merge_base_sha), commits)
                .into(),
            _ => s.pick_commit.clone(),
        };
        let (viewed, total) = summary.display();
        let lines = summary.lines(s);
        let tooltip: SharedString = lines
            .iter()
            .map(SharedString::as_ref)
            .collect::<Vec<_>>()
            .join("\n")
            .into();
        self.header_text = Some(HeaderText {
            key,
            moved_key,
            moved_labels,
            progress: format!("{viewed}/{total}").into(),
            progress_tooltip: tooltip,
            progress_lines: Rc::new(lines),
            commits: s.commits_count(commits).into(),
            commits_tooltip,
        });
    }

    fn render_commits_button(&self, cx: &App) -> Option<AnyElement> {
        let review = self.review.as_ref()?;
        if review.commits.is_empty() && review.commit.is_none() {
            return None;
        }
        let picker = &self.commit_picker;
        let text = self.header_text.as_ref()?;
        let label: SharedString = match picker.label() {
            Some(label) => label.clone(),
            None => text.commits.clone(),
        };
        let tooltip: SharedString = match picker.tooltip() {
            Some(tooltip) => tooltip.clone(),
            None => text.commits_tooltip.clone(),
        };
        let button = Button::new("pick-commit")
            .ghost()
            .xsmall()
            .icon(Icon::new(Icons::GitCommitHorizontal))
            .label(label)
            .selected(review.commit.is_some())
            .tooltip(tooltip);
        Some(
            div()
                .flex_none()
                .child(
                    picker
                        .picker()
                        .read(cx)
                        .popover("commit-picker", button, cx),
                )
                .into_any_element(),
        )
    }

    fn refresh_file_label(&mut self) {
        let (Some(review), Some(file)) = (&self.review, self.current_file) else {
            self.file_label = None;
            return;
        };
        let section = self.overview.current.filter(|_| self.block_mode());
        if self.file_label.as_ref().is_some_and(|label| {
            label.file == file
                && label.section == section
                && Rc::ptr_eq(&label.review, review)
                && Arc::ptr_eq(&label.tree, &self.tree)
                && label.nav_generation == self.nav_generation
        }) {
            return;
        }
        let Some(shown) = review.files.get(file) else {
            self.file_label = None;
            return;
        };
        let order = &self.nav_order;
        let position = order.iter().position(|&f| f == file).map_or(0, |p| p + 1);
        let (has_previous, has_next) = if self.block_mode() {
            (
                self.neighbour_entry(false).is_some(),
                self.neighbour_entry(true).is_some(),
            )
        } else {
            (
                self.visible_neighbour(file, false).is_some(),
                self.visible_neighbour(file, true).is_some(),
            )
        };
        let name_start = shown.path.rfind('/').map_or(0, |slash| slash + 1);
        self.file_label = Some(FileLabel {
            review: review.clone(),
            tree: self.tree.clone(),
            nav_generation: self.nav_generation,
            section,
            file,
            path: shown.path.clone(),
            name_start,
            status: shown.status,
            additions: (shown.additions > 0).then(|| format!("+{}", shown.additions).into()),
            deletions: (shown.deletions > 0).then(|| format!("\u{2212}{}", shown.deletions).into()),
            position: format!("{position} / {}", order.len()).into(),
            renamed_from: (shown.status == FileStatus::Renamed && shown.old_path != shown.path)
                .then(|| shown.old_path.clone()),
            has_previous,
            has_next,
        });
    }

    fn render_file_label(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let label = self.file_label.as_ref()?;
        let s = tr();
        let theme = cx.theme();
        let (icon, color) = status_icon(label.status, cx);
        let tag = match label.status {
            FileStatus::Added => Some((s.file_added_tag.clone(), theme.green)),
            FileStatus::Deleted => Some((s.file_deleted_tag.clone(), theme.red)),
            FileStatus::Renamed => label
                .renamed_from
                .as_ref()
                .map(|_| (s.file_renamed_tag.clone(), theme.blue)),
            FileStatus::Modified => None,
        };
        let dir = (label.name_start > 0).then(|| {
            (
                0..label.name_start,
                HighlightStyle {
                    color: Some(theme.muted_foreground),
                    ..Default::default()
                },
            )
        });
        let full_path = label.path.clone();
        let renamed_from = label.renamed_from.clone();
        let view = cx.entity();
        let open_view = view.clone();
        Some(
            h_flex()
                .min_w_0()
                .gap_1p5()
                .items_center()
                .child(Icon::new(icon).small().text_color(color))
                .child(
                    div()
                        .id("file-path")
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis_start()
                        .text_sm()
                        .font_medium()
                        .text_color(theme.foreground)
                        .child(StyledText::new(label.path.clone()).with_highlights(dir))
                        .tooltip(move |window, cx| {
                            Tooltip::new(full_path.clone()).build(window, cx)
                        })
                        .context_menu(move |menu, _, cx| {
                            file_actions::shown_file_menu(menu, &view, cx)
                        }),
                )
                .children(label.additions.clone().map(|text| {
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.success)
                        .child(text)
                }))
                .children(label.deletions.clone().map(|text| {
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(text)
                }))
                .children(tag.map(|(text, color)| {
                    div()
                        .id("file-tag")
                        .flex_none()
                        .px_1()
                        .rounded(theme.radius)
                        .bg(color.opacity(0.12))
                        .text_xs()
                        .text_color(color)
                        .child(text)
                        .when_some(renamed_from, |el, from| {
                            el.tooltip(move |window, cx| {
                                Tooltip::new(tr().renamed_from(&from)).build(window, cx)
                            })
                        })
                }))
                .child({
                    let view = open_view;
                    Button::new("open-file")
                        .ghost()
                        .xsmall()
                        .flex_none()
                        .icon(Icon::new(Icons::SquareArrowOutUpRight))
                        .tooltip(tr().open_file.clone())
                        .dropdown_menu(move |menu, _, cx| {
                            file_actions::open_file_menu(menu, &view, cx)
                        })
                })
                .into_any_element(),
        )
    }

    fn render_file_toolbar(&mut self, cx: &mut Context<Self>) -> AnyElement {
        self.refresh_file_label();
        let s = tr();
        let current = settings(cx);
        let layout = current.diff_layout;
        let view_mode = current.diff_view_mode;
        let all_files = view_mode == DiffViewMode::AllFiles;
        let any_file = !self.nav_order.is_empty();
        let (has_previous, has_next) = self
            .file_label
            .as_ref()
            .map_or((any_file, any_file), |label| {
                (label.has_previous, label.has_next)
            });
        let position = self.file_label.as_ref().map(|label| label.position.clone());
        let file_label = self.render_file_label(cx);
        let since_toggle = self.render_scope_toggles(cx);
        let state = self.current_state();
        let current_viewed = state == ViewedState::Viewed;
        let tree_left = settings(cx).tree_side == TreeSide::Left;
        let toggle_tree = Button::new("toggle-tree")
            .ghost()
            .xsmall()
            .icon(if tree_left {
                IconName::PanelLeft
            } else {
                IconName::PanelRight
            })
            .selected(self.tree_visible)
            .tooltip_with_action(s.toggle_tree.clone(), &ToggleTree, Some("Review"))
            .on_click(cx.listener(|this, _, window, cx| this.toggle_tree(window, cx)));
        let (toggle_left, toggle_right) = if tree_left {
            (Some(toggle_tree), None)
        } else {
            (None, Some(toggle_tree))
        };
        let theme = cx.theme();
        h_flex()
            .flex_none()
            .h(rems(TOOLBAR_HEIGHT_REMS))
            .px_2()
            .gap_1()
            .items_center()
            .border_b_1()
            .border_color(theme.border)
            .children(toggle_left)
            .child(
                Button::new("prev-change")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronUp)
                    .tooltip_with_action(s.previous_change.clone(), &PreviousChange, Some("Review"))
                    .on_click(cx.listener(|this, _, _, cx| this.step_change(false, cx))),
            )
            .child(
                Button::new("next-change")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronDown)
                    .tooltip_with_action(s.next_change.clone(), &NextChange, Some("Review"))
                    .on_click(cx.listener(|this, _, _, cx| this.step_change(true, cx))),
            )
            .child(
                Button::new("prev-file")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ArrowLeft)
                    .disabled(!has_previous)
                    .tooltip_with_action(s.cmd_previous_file.clone(), &PreviousFile, Some("Review"))
                    .on_click(cx.listener(|this, _, _, cx| this.step_file(-1, cx))),
            )
            .child(
                Button::new("next-file")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ArrowRight)
                    .disabled(!has_next)
                    .tooltip_with_action(s.cmd_next_file.clone(), &NextFile, Some("Review"))
                    .on_click(cx.listener(|this, _, _, cx| this.step_file(1, cx))),
            )
            .children(position.map(|position| {
                div()
                    .flex_none()
                    .px_1()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(position)
            }))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .ml_1()
                    .gap_2()
                    .items_center()
                    .children(file_label)
                    .children(since_toggle)
                    .children(self.cross_hint.map(|hint| {
                        div()
                            .flex_none()
                            .px_1p5()
                            .rounded(theme.radius)
                            .bg(theme.accent)
                            .text_xs()
                            .text_color(theme.accent_foreground)
                            .child(match hint {
                                CrossHint::PressForNextFile => s.press_again_next_file.clone(),
                                CrossHint::PressForPreviousFile => {
                                    s.press_again_previous_file.clone()
                                }
                                CrossHint::NoNextFile => s.no_next_change.clone(),
                                CrossHint::NoPreviousFile => s.no_previous_change.clone(),
                            })
                    })),
            )
            .child(
                Button::new("find")
                    .ghost()
                    .small()
                    .icon(IconName::Search)
                    .selected(self.find.is_some())
                    .tooltip_with_action(s.find_in_file.clone(), &FindInFile, Some("Review"))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_find(window, cx))),
            )
            .when(!all_files, |el| {
                el.children(self.render_markdown_toggle(cx))
            })
            .child(self.render_blame_toggle(cx))
            .when(
                !self.markdown_active() && self.diff.read(cx).has_expanded_folds(),
                |el| {
                    el.child(
                        Button::new("collapse-expanded-context")
                            .ghost()
                            .small()
                            .icon(Icon::new(Icons::ChevronsDownUp))
                            .tooltip(s.collapse_expanded_context.clone())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.diff
                                    .update(cx, |state, cx| state.collapse_unchanged(cx));
                                cx.notify();
                            })),
                    )
                },
            )
            .when(all_files && !self.feed.is_empty(), |el| {
                el.child(
                    Button::new("feed-expand-all")
                        .ghost()
                        .small()
                        .disabled(!self.feed.any_collapsed())
                        .icon(Icon::new(Icons::ChevronsUpDown))
                        .tooltip(s.expand_all_files.clone())
                        .on_click(
                            cx.listener(|this, _, _, cx| this.feed_set_all_collapsed(false, cx)),
                        ),
                )
                .child(
                    Button::new("feed-collapse-all")
                        .ghost()
                        .small()
                        .disabled(self.feed.all_collapsed())
                        .icon(Icon::new(Icons::ChevronsDownUp))
                        .tooltip(s.collapse_all_files.clone())
                        .on_click(
                            cx.listener(|this, _, _, cx| this.feed_set_all_collapsed(true, cx)),
                        ),
                )
            })
            .child(
                ButtonGroup::new("diff-view-mode")
                    .small()
                    .outline()
                    .child(
                        Button::new("mode-single-file")
                            .icon(Icon::new(Icons::File))
                            .tooltip(s.single_file_view.clone())
                            .selected(view_mode == DiffViewMode::SingleFile),
                    )
                    .child(
                        Button::new("mode-all-files")
                            .icon(Icon::new(Icons::Files))
                            .tooltip_with_action(
                                s.all_files_view.clone(),
                                &ToggleAllFiles,
                                Some("Review"),
                            )
                            .selected(view_mode == DiffViewMode::AllFiles),
                    )
                    .on_click(cx.listener(|this, clicks: &Vec<usize>, _, cx| {
                        let mode = if clicks.first() == Some(&1) {
                            DiffViewMode::AllFiles
                        } else {
                            DiffViewMode::SingleFile
                        };
                        this.set_diff_view_mode(mode, cx);
                    })),
            )
            .child(
                ButtonGroup::new("diff-layout")
                    .small()
                    .outline()
                    .child(
                        Button::new("layout-split")
                            .icon(Icon::new(Icons::Columns2))
                            .tooltip(s.split_view.clone())
                            .selected(layout == DiffLayout::Split),
                    )
                    .child(
                        Button::new("layout-unified")
                            .icon(Icon::new(Icons::Rows2))
                            .tooltip(s.unified_view.clone())
                            .selected(layout == DiffLayout::Unified),
                    )
                    .on_click(cx.listener(|this, clicks: &Vec<usize>, _, cx| {
                        let layout = if clicks.first() == Some(&1) {
                            DiffLayout::Unified
                        } else {
                            DiffLayout::Split
                        };
                        this.set_layout(layout, cx);
                    })),
            )
            .child(
                DropdownButton::new("viewed")
                    .small()
                    .map(|button| {
                        if current_viewed {
                            button.success()
                        } else {
                            button.outline()
                        }
                    })
                    .button(
                        Button::new("mark-viewed")
                            .disabled(self.current_file.is_none())
                            .icon(Icon::new(match state {
                                ViewedState::Viewed => Icons::SquareCheck,
                                ViewedState::Partial => Icons::SquareMinus,
                                ViewedState::Unviewed => Icons::Square,
                            }))
                            .label(s.viewed_short.clone())
                            .tooltip_with_action(
                                if current_viewed {
                                    s.mark_unviewed.clone()
                                } else {
                                    s.mark_viewed.clone()
                                },
                                &ToggleViewed,
                                Some("Review"),
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_current_viewed(cx))),
                    )
                    .menu_accessibility_label(s.viewed_options.clone())
                    .dropdown_menu({
                        let feed_view = cx.entity();
                        move |menu, _, cx| {
                            let s = tr();
                            let current = settings(cx);
                            let (auto_mark, advance, collapse_files) = (
                                current.auto_mark_viewed,
                                current.advance_on_viewed,
                                current.collapse_viewed_files,
                            );
                            let all_files = current.diff_view_mode == DiffViewMode::AllFiles;
                            let mut menu = menu
                                .item(
                                    PopupMenuItem::new(s.auto_mark_viewed.clone())
                                        .checked(auto_mark)
                                        .on_click(move |_, _, cx| {
                                            update_settings(cx, |s| s.auto_mark_viewed = !auto_mark)
                                        }),
                                )
                                .item(
                                    PopupMenuItem::new(s.advance_on_viewed.clone())
                                        .checked(advance)
                                        .on_click(move |_, _, cx| {
                                            update_settings(cx, |s| s.advance_on_viewed = !advance)
                                        }),
                                );
                            if all_files {
                                let collapse_view = feed_view.clone();
                                let expand_view = feed_view.clone();
                                menu = menu
                                    .item(
                                        PopupMenuItem::new(s.collapse_viewed_files.clone())
                                            .checked(collapse_files)
                                            .on_click(move |_, _, cx| {
                                                update_settings(cx, |s| {
                                                    s.collapse_viewed_files = !collapse_files
                                                })
                                            }),
                                    )
                                    .separator()
                                    .item(
                                        PopupMenuItem::new(s.collapse_all_files.clone()).on_click(
                                            move |_, _, cx| {
                                                collapse_view.update(cx, |this, cx| {
                                                    this.feed_set_all_collapsed(true, cx)
                                                })
                                            },
                                        ),
                                    )
                                    .item(PopupMenuItem::new(s.expand_all_files.clone()).on_click(
                                        move |_, _, cx| {
                                            expand_view.update(cx, |this, cx| {
                                                this.feed_set_all_collapsed(false, cx)
                                            })
                                        },
                                    ));
                            }
                            menu
                        }
                    }),
            )
            .children(toggle_right)
            .into_any_element()
    }

    fn render_diff(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(review) = self.review.clone() else {
            return div().into_any_element();
        };
        let diff_focus = self.diff.read(cx).focus_handle(cx);
        if review.files.is_empty() {
            let text = match self.source {
                ReviewSource::Branches { .. } => tr().no_changes.clone(),
                ReviewSource::MergeRequest { .. } => tr().no_changes_request.clone(),
                ReviewSource::WorkingTree { .. } => tr().no_changes_worktree.clone(),
            };
            return focus_holder(&diff_focus, empty_state(text, cx));
        }
        if self.nav_order.is_empty() && self.current_file.is_none() {
            return focus_holder(&diff_focus, empty_state(tr().all_files_hidden.clone(), cx));
        }
        let all_files = self.all_files_mode(cx);
        if all_files {
            self.feed.clear_frame_headers();
        }
        let placeholder = if all_files {
            if self.feed.is_loading() {
                Some(
                    v_flex()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .child(Spinner::new().large())
                        .into_any_element(),
                )
            } else if self.nothing_unviewed() {
                Some(empty_state(tr().no_unviewed_changes.clone(), cx))
            } else {
                None
            }
        } else {
            match self.render_image_preview(shown_file(&review, self.current_file), cx) {
                Some(preview) => Some(preview),
                None if self.nothing_unviewed() => {
                    Some(empty_state(tr().no_unviewed_changes.clone(), cx))
                }
                None => None,
            }
        };
        let ratio = if self.split_width > 0. {
            fit_split_ratio(self.split_ratio, self.split_width)
        } else {
            self.split_ratio
                .clamp(SPLIT_RATIO_RANGE.0, SPLIT_RATIO_RANGE.1)
        };
        let split_mode = self.diff.read(cx).mode() == DiffMode::Split;
        let placeholder = if all_files {
            placeholder
        } else {
            self.render_markdown(split_mode, ratio, cx).or(placeholder)
        };
        let wrap = match settings(cx).wrap_lines {
            WrapLines::SplitOnly => settings(cx).diff_layout == DiffLayout::Split,
            WrapLines::Always => true,
            WrapLines::Never => false,
        };
        let theme = cx.theme();
        let view = cx.entity();
        let can_comment = self.can_comment_lines();
        let can_ask = settings(cx).agent.enabled;
        let viewed_bg = theme.success.opacity(0.08);
        let current_viewed = !all_files && self.current_state() == ViewedState::Viewed;
        let shown = self.current_file.and_then(|f| review.files.get(f));
        let whole_file = !all_files
            && shown.is_some_and(|f| matches!(f.status, FileStatus::Added | FileStatus::Deleted));
        let resizable = split_mode
            && self.split_width >= 2. * SPLIT_MIN_COLUMN
            && if all_files {
                !self.feed.is_loading() && !self.feed.is_empty() && !self.nothing_unviewed()
            } else {
                shown.is_some_and(|f| !f.binary && f.additions + f.deletions > 0)
            };
        let divider_center = self.split_width * ratio - 0.5;
        let grip = theme.drag_border;
        let dragging = self.split_drag.is_some() && cx.has_active_drag();
        if placeholder.is_none() {
            self.sync_gutter_markers(cx);
            self.sync_overview_markers(cx);
        }
        let annotations = self.annotations.clone();
        let diff_decorations = self.diff_decorations.clone();
        let gutter_markers = self.gutter_cache.markers.clone();
        let overview_markers = self.overview_cache.markers.clone();
        let overview_changes = settings(cx).show_whole_file && !all_files && !whole_file;
        let sticky_height = self.feed.sticky_height(f32::from(window.rem_size()));
        let shown_blame = (!gutter_markers.is_empty())
            .then(|| self.blame_marks().cloned())
            .flatten();
        let annotation_view = view.clone();
        let measure_view = view.clone();
        let header_view = view.clone();
        let hover_view = view.clone();
        let ask_view = view.clone();
        let marker_view = view.clone();
        let find_bar = self.render_find_bar(cx);
        let sticky_header = (all_files && placeholder.is_none())
            .then(|| self.render_sticky_header(&view, cx))
            .flatten();
        let area = div()
            .id("diff-area")
            .relative()
            .flex_1()
            .min_h_0()
            .when(current_viewed, |el| el.bg(viewed_bg))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                this.note_manual_scroll(cx);
                if this.clear_hovered_moved(cx) {
                    cx.notify();
                }
                let delta_y = match event.delta {
                    ScrollDelta::Pixels(p) => -f32::from(p.y),
                    ScrollDelta::Lines(l) => -l.y * 24.0,
                };
                this.feed_note_scroll(delta_y, cx);
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered && this.leave_diff(cx) {
                    cx.notify();
                }
            }))
            .capture_any_mouse_down(cx.listener(|this, _, _, cx| this.note_manual_scroll(cx)))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if window.has_focused_input(cx) {
                    return;
                }
                let keys = &event.keystroke;
                let plain = !keys.modifiers.alt
                    && !keys.modifiers.control
                    && !keys.modifiers.platform
                    && !keys.modifiers.function;
                if plain {
                    match keys.key.as_str() {
                        "down" | "pagedown" | "end" => {
                            this.note_manual_scroll(cx);
                            this.feed_note_scroll(48.0, cx);
                        }
                        "up" | "pageup" | "home" => {
                            this.note_manual_scroll(cx);
                            this.feed_note_scroll(-48.0, cx);
                        }
                        _ => {}
                    }
                }
            }))
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<SplitResize>, _, cx| {
                    let Some((start_x, start_ratio)) = this.split_drag else {
                        return;
                    };
                    let width = f32::from(event.bounds.size.width);
                    if width < 2. * SPLIT_MIN_COLUMN {
                        return;
                    }
                    let moved = f32::from(event.event.position.x - start_x);
                    let ratio = fit_split_ratio((width * start_ratio + moved) / width, width);
                    this.resize_split(ratio, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_split_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.end_split_drag(cx)),
            )
            .map(|el| match placeholder {
                Some(placeholder) => el.child(focus_holder(&diff_focus, placeholder)),
                None => el.child(
                    Diff::new(&self.diff)
                        .header_visible(all_files)
                        .when(all_files, |diff| {
                            diff.render_header(move |file, _, cx| {
                                feed::render_feed_header(&header_view, file, cx)
                            })
                        })
                        .hover_highlight(DiffHoverHighlight::LineNumber)
                        .soft_wrap(wrap)
                        .when(split_mode, |diff| diff.split_ratio(ratio))
                        .change_background(!whole_file)
                        .change_indicator(if whole_file {
                            DiffChangeIndicator::Bars
                        } else if split_mode {
                            DiffChangeIndicator::Edge
                        } else {
                            DiffChangeIndicator::Signs
                        })
                        .fold_scope_names(settings(cx).fold_scope_names)
                        .when(all_files, |diff| diff.jump_inset(px(sticky_height)))
                        .overview_changes(overview_changes)
                        .when(!overview_markers.is_empty(), |diff| {
                            diff.overview_markers(overview_markers)
                        })
                        .annotations(annotations)
                        .render_annotation(move |annotation, window, cx| {
                            comments::render_annotation(&annotation_view, annotation, window, cx)
                        })
                        .when(can_comment || can_ask || all_files, |diff| {
                            diff.on_line_hover(move |position, _, cx| {
                                hover_view.update(cx, |this, cx| {
                                    this.feed_note_hover(position, cx);
                                    if this.set_hovered_line(position, cx) {
                                        cx.notify();
                                    }
                                })
                            })
                        })
                        .when(!diff_decorations.is_empty(), |diff| {
                            diff.decorations(diff_decorations)
                        })
                        .when(!gutter_markers.is_empty(), |diff| {
                            diff.gutter_markers(gutter_markers).render_gutter_marker(
                                move |marker, window, cx| match (&shown_blame, marker.id()) {
                                    (_, ElementId::Name(name))
                                        if name.as_ref() == COMMENT_MARKER =>
                                    {
                                        let (hot, lane) =
                                            comment_hot_zone(marker, split_mode, window, cx);
                                        comments::render_comment_marker(
                                            &marker_view,
                                            marker,
                                            hot,
                                            lane,
                                            cx,
                                        )
                                    }
                                    (_, ElementId::NamedInteger(name, ix))
                                        if name.as_ref() == MOVED_FROM_MARKER =>
                                    {
                                        comments::render_moved_marker(
                                            &marker_view,
                                            *ix as usize,
                                            true,
                                            window,
                                            cx,
                                        )
                                    }
                                    (_, ElementId::NamedInteger(name, ix))
                                        if name.as_ref() == MOVED_TO_MARKER =>
                                    {
                                        comments::render_moved_marker(
                                            &marker_view,
                                            *ix as usize,
                                            false,
                                            window,
                                            cx,
                                        )
                                    }
                                    (Some(marks), _) => marks.render_chip(marker, window, cx),
                                    (None, _) => Empty.into_any_element(),
                                },
                            )
                        }),
                ),
            })
            .child(
                canvas(
                    {
                        let measure_view = measure_view.clone();
                        move |bounds, window, cx| {
                            let width = f32::from(bounds.size.width);
                            measure_view.update(cx, |this, _| {
                                if (this.split_width - width).abs() >= 0.5 {
                                    this.split_width = width;
                                    window.request_animation_frame();
                                }
                            });
                        }
                    },
                    move |bounds, _, window, cx| {
                        if all_files {
                            let top = f32::from(bounds.top());
                            let width = f32::from(bounds.size.width);
                            let height = f32::from(bounds.size.height);
                            let rem = f32::from(window.rem_size());
                            let changed = measure_view.update(cx, |this, cx| {
                                this.feed_sync_frame(top, width, height, rem, cx)
                            });
                            if changed {
                                window.request_animation_frame();
                            }
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .when(resizable, |el| {
                el.child(
                    div()
                        .id("split-resize")
                        .debug_selector(|| "split-resize".into())
                        .group("split-resize")
                        .absolute()
                        .top_0()
                        .h_full()
                        .left(px(divider_center - SPLIT_HANDLE / 2.))
                        .w(px(SPLIT_HANDLE))
                        .flex()
                        .justify_center()
                        .cursor(CursorStyle::ResizeLeftRight)
                        .block_mouse_except_scroll()
                        .child(
                            div()
                                .w(px(SPLIT_GRIP))
                                .h_full()
                                .when(dragging, |el| el.bg(grip))
                                .group_hover("split-resize", move |style| style.bg(grip)),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                this.split_drag = Some((event.position.x, ratio));
                                cx.notify();
                            }),
                        )
                        .on_drag(SplitResize, |drag, _, _, cx| {
                            cx.stop_propagation();
                            cx.new(|_| drag.clone())
                        })
                        .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                            if event.click_count() == 2 {
                                this.resize_split(0.5, cx);
                            }
                        })),
                )
            })
            .children(sticky_header)
            .children(find_bar);
        if can_ask {
            area.context_menu(move |menu, _, cx| {
                let capture = ask_view.read(cx).capture_selection(cx);
                let view = ask_view.clone();
                menu.item(
                    PopupMenuItem::new(tr().ask_assistant.clone())
                        .action(Box::new(AskAgent))
                        .on_click(move |_, window, cx| {
                            let capture = capture.clone();
                            view.update(cx, |this, cx| this.ask_with(capture, window, cx))
                        }),
                )
            })
            .into_any_element()
        } else {
            area.into_any_element()
        }
    }

    fn end_split_drag(&mut self, cx: &mut Context<Self>) {
        if self.split_drag.take().is_some() {
            cx.notify();
        }
    }
}

pub(super) const TOOLBAR_HEIGHT_REMS: f32 = 2.125;
const GUTTER_DIGITS: f32 = 5.;
const SPLIT_HANDLE: f32 = 8.;
const SPLIT_GRIP: f32 = 2.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ProgressSummary {
    pub files: (usize, usize),
    pub changes: (usize, usize),
    pub blocks: Option<(usize, usize)>,
    pub show_blocks: bool,
}

impl ProgressSummary {
    pub(super) fn display(self) -> (usize, usize) {
        if self.show_blocks
            && let Some(blocks) = self.blocks
        {
            return blocks;
        }
        self.files
    }

    pub(super) fn complete(self) -> bool {
        let (viewed, total) = self.display();
        total > 0 && viewed == total
    }

    pub(super) fn bar_percent(self) -> f32 {
        if self.complete() {
            return 100.;
        }
        let (viewed, total) = if self.changes.1 > 0 {
            self.changes
        } else {
            self.display()
        };
        if total == 0 {
            0.
        } else {
            (viewed as f32 * 100. / total as f32).clamp(0., 100.)
        }
    }

    pub(super) fn lines(self, s: &ui_resources::i18n::Strings) -> Vec<SharedString> {
        let (fd, ft) = self.files;
        let (cd, ct) = self.changes;
        let show_changes = ct > 0 && self.changes != self.files;
        if let Some((bd, bt)) = self.blocks {
            let mut out = vec![
                s.progress_blocks(bd, bt).into(),
                s.progress_files(fd, ft).into(),
            ];
            if show_changes {
                out.push(s.progress_changes(cd, ct).into());
            }
            return out;
        }
        if show_changes {
            vec![
                s.progress_files(fd, ft).into(),
                s.progress_changes(cd, ct).into(),
            ]
        } else {
            vec![s.viewed_progress(fd, ft).into()]
        }
    }
}

fn build_moved_labels(
    review: Option<&LoadedReview>,
    blocks: &[MovedBlock],
    s: &ui_resources::i18n::Strings,
) -> Vec<(SharedString, SharedString)> {
    let Some(review) = review else {
        return Vec::new();
    };
    blocks
        .iter()
        .map(|block| {
            let same_file = block.from.file == block.to.file;
            let to_path = review
                .files
                .get(block.to.file)
                .map_or("", |file| file.path.as_ref());
            let from_path = review
                .files
                .get(block.from.file)
                .map_or("", |file| file.old_path.as_ref());
            let to_label: SharedString = comments::moved_hint_label(
                true,
                same_file,
                to_path,
                block.to.start,
                block.to.end,
                s,
            )
            .into();
            let from_label: SharedString = comments::moved_hint_label(
                false,
                same_file,
                from_path,
                block.from.start,
                block.from.end,
                s,
            )
            .into();
            (to_label, from_label)
        })
        .collect()
}

pub(super) struct HeaderText {
    key: (
        ProgressSummary,
        usize,
        u64,
        u64,
        bool,
        ui_resources::i18n::Lang,
    ),
    moved_key: (u64, u64, bool, ui_resources::i18n::Lang),
    moved_labels: Rc<Vec<(SharedString, SharedString)>>,
    progress: SharedString,
    progress_tooltip: SharedString,
    progress_lines: Rc<Vec<SharedString>>,
    commits: SharedString,
    commits_tooltip: SharedString,
}

impl HeaderText {
    fn summary(&self) -> ProgressSummary {
        self.key.0
    }
}

pub(super) struct FileLabel {
    nav_generation: u64,
    section: Option<SectionKey>,
    review: Rc<LoadedReview>,
    tree: Arc<FileTree>,
    file: usize,
    path: SharedString,
    name_start: usize,
    status: FileStatus,
    additions: Option<SharedString>,
    deletions: Option<SharedString>,
    position: SharedString,
    renamed_from: Option<SharedString>,
    has_previous: bool,
    has_next: bool,
}

pub(super) fn status_icon(status: FileStatus, cx: &App) -> (Icons, Hsla) {
    let theme = cx.theme();
    match status {
        FileStatus::Added => (Icons::FilePlus, theme.green),
        FileStatus::Deleted => (Icons::FileMinus, theme.red),
        FileStatus::Renamed => (Icons::FileDiff, theme.blue),
        FileStatus::Modified => (Icons::FileDiff, theme.yellow),
    }
}

#[derive(Clone)]
struct SplitResize;

impl Render for SplitResize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

fn branch_chip(
    ix: usize,
    branch: String,
    side: PullSide,
    picker: &Entity<Picker>,
    busy: Option<Busy>,
    cx: &mut Context<ReviewView>,
) -> AnyElement {
    let s = tr();
    let pull = Button::new(("pull-branch", ix))
        .ghost()
        .xsmall()
        .icon(Icon::new(Icons::ArrowDownToLine))
        .loading(busy == Some(Busy::Pulling(side)))
        .disabled(busy.is_some())
        .tooltip(s.pull_branch(&branch))
        .on_click(cx.listener(move |this, _, window, cx| this.pull(side, window, cx)));
    let name = Button::new(("pick-branch", ix))
        .ghost()
        .small()
        .icon(Icon::new(Icons::GitBranch))
        .label(SharedString::from(branch))
        .tooltip(match side {
            PullSide::Target => s.change_target_branch.clone(),
            PullSide::Source => s.change_source_branch.clone(),
        });
    let name = picker.read(cx).popover(("branch-picker", ix), name, cx);
    let theme = cx.theme();
    h_flex()
        .flex_none()
        .gap_0p5()
        .items_center()
        .pr_0p5()
        .rounded(theme.radius)
        .bg(theme.secondary)
        .child(name)
        .child(pull)
        .into_any_element()
}

#[derive(Clone, Copy)]
pub(super) struct ProgressFit {
    pub label: bool,
    pub bar: Pixels,
}

const PROGRESS_BAR_REMS: f32 = 3.5;
const PROGRESS_BAR_MIN_REMS: f32 = 0.75;
const TREE_HEADER_FIXED_REMS: f32 = 7.25;
const PROGRESS_BUTTON_PADDING_REMS: f32 = 1.0;
const PROGRESS_LABEL_CHAR_REMS: f32 = 0.45;
const PROGRESS_LABEL_GAP_REMS: f32 = 0.375;

impl ProgressFit {
    pub(super) fn for_width(width: Pixels, rem: Pixels, label_chars: usize) -> Self {
        let full = rem * PROGRESS_BAR_REMS;
        let room = width - rem * (TREE_HEADER_FIXED_REMS + PROGRESS_BUTTON_PADDING_REMS);
        let label = rem * (PROGRESS_LABEL_CHAR_REMS * label_chars as f32 + PROGRESS_LABEL_GAP_REMS);
        if room - label >= full {
            return Self {
                label: true,
                bar: full,
            };
        }
        Self {
            label: false,
            bar: room.min(full).max(rem * PROGRESS_BAR_MIN_REMS),
        }
    }
}

fn confirm_reset_progress(view: &Entity<ReviewView>, window: &mut Window, cx: &mut App) {
    let viewed = view.read(cx).viewed_count();
    if viewed == 0 {
        return;
    }
    let view = view.clone();
    window.open_alert_dialog(cx, move |alert, _, _| {
        let s = tr();
        let view = view.clone();
        alert
            .title(s.reset_progress_title.clone())
            .description(s.reset_progress_desc(viewed))
            .ok_text(s.reset_progress.clone())
            .ok_variant(ButtonVariant::Danger)
            .show_cancel(true)
            .on_ok(move |_, _, cx| {
                view.update(cx, |this, cx| this.reset_progress(cx));
                true
            })
    });
}

fn short_sha(sha: &str) -> &str {
    sha.get(..8).unwrap_or(sha)
}

fn shown_file(review: &LoadedReview, file: Option<usize>) -> Option<&super::model::ReviewFile> {
    file.and_then(|ix| review.files.get(ix))
}

fn focus_holder(focus: &FocusHandle, content: AnyElement) -> AnyElement {
    div()
        .id("diff-focus-holder")
        .track_focus(focus)
        .size_full()
        .child(content)
        .into_any_element()
}

fn empty_state(message: SharedString, cx: &mut Context<ReviewView>) -> AnyElement {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_2()
        .text_color(cx.theme().muted_foreground)
        .child(message)
        .into_any_element()
}

#[derive(Clone)]
struct TreeResize;

impl Render for TreeResize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

fn tree_resize_handle(grip: Hsla) -> AnyElement {
    div()
        .id("tree-resize")
        .group("tree-resize")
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
                .group_hover("tree-resize", move |style| style.bg(grip)),
        )
        .on_drag(TreeResize, |drag, _, _, cx| {
            cx.stop_propagation();
            cx.new(|_| drag.clone())
        })
        .into_any_element()
}

impl ReviewView {
    fn render_tree_panel(
        &self,
        tree: AnyElement,
        side: TreeSide,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let width = self.tree_width;
        let closing = self.tree_closing;
        let grip = theme.drag_border;
        let panel = div()
            .relative()
            .flex_none()
            .h_full()
            .child(
                div()
                    .size_full()
                    .overflow_hidden()
                    .when(side == TreeSide::Left, |el| el.border_r_1())
                    .when(side == TreeSide::Right, |el| el.border_l_1())
                    .border_color(theme.border)
                    .child(div().h_full().w(px(width)).child(tree)),
            )
            .when(!closing && side == TreeSide::Right, |el| {
                el.child(tree_resize_handle(grip))
            })
            .when(closing, |el| {
                el.child(
                    div()
                        .id("tree-closing")
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .occlude(),
                )
            });
        if self.tree_toggles == 0 {
            return panel.w(px(width)).into_any_element();
        }
        panel
            .with_animation(
                ElementId::NamedInteger("tree-slide".into(), self.tree_toggles as u64),
                Animation::new(TREE_SLIDE).with_easing(ease_out_quint()),
                move |el, delta| {
                    let factor = if closing { 1.0 - delta } else { delta };
                    el.w(px(width * factor))
                },
            )
            .into_any_element()
    }
}

impl Render for ReviewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = v_flex()
            .id("review")
            .key_context("Review")
            .size_full()
            .min_h_0()
            .on_action(cx.listener(|this, _: &NextFile, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.step_file(1, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PreviousFile, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.step_file(-1, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NextChange, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.step_change(true, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &PreviousChange, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.step_change(false, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleViewed, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.toggle_current_viewed(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusTree, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.focus_tree(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &FocusDiff, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.focus_diff(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Refresh, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.refresh(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleTree, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.toggle_tree(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleAgent, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.toggle_agent(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &AskAgent, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.ask_agent(window, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &OpenDiffLink, window, cx| {
                this.open_diff_link(&action.url, window, cx);
            }))
            .on_action(cx.listener(|this, _: &FindFile, window, cx| {
                this.open_file_search(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FindInFile, window, cx| {
                this.open_find(window, cx);
            }))
            .on_action(cx.listener(|this, _: &AddComment, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.comment_here(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleBlame, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.toggle_blame(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleBlocks, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.toggle_blocks(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleAllFiles, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.toggle_all_files(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleRenderedMarkdown, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.toggle_rendered_markdown(cx);
                }
            }))
            .on_action(cx.listener(|this, _: &file_actions::CopyPath, window, cx| {
                if window.has_focused_input(cx) {
                    cx.propagate();
                } else {
                    this.copy_shown_path(cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &file_actions::OpenInEditor, window, cx| {
                    if window.has_focused_input(cx) {
                        cx.propagate();
                    } else {
                        this.open_shown_in_editor(cx);
                    }
                }),
            );
        match &self.load_state {
            LoadState::Loading => {
                return root
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(Spinner::new().large())
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr().loading_review.clone()),
                    )
                    .into_any_element();
            }
            LoadState::Failed(message) => {
                let message = message.clone();
                return root
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .p_8()
                    .child(
                        Icon::new(IconName::TriangleAlert)
                            .large()
                            .text_color(cx.theme().danger),
                    )
                    .child(div().max_w(px(640.)).text_sm().child(message))
                    .child(
                        Button::new("retry-review")
                            .label(tr().retry.clone())
                            .on_click(cx.listener(|this, _, _, cx| this.reload(cx))),
                    )
                    .into_any_element();
            }
            LoadState::Ready => {}
        }
        let header = self.render_header(cx);
        let tree = self.render_tree(window, cx).into_any_element();
        let diff = v_flex()
            .size_full()
            .min_w_0()
            .child(self.render_file_toolbar(cx))
            .child(self.render_diff(window, cx))
            .into_any_element();
        let side = settings(cx).tree_side;
        let tree_panel = (self.tree_visible || self.tree_closing)
            .then(|| self.render_tree_panel(tree, side, cx));
        let body = h_flex()
            .id("review-body")
            .size_full()
            .min_h_0()
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<TreeResize>, _, cx| {
                    let x = event.event.position.x;
                    let width = match side {
                        TreeSide::Left => x - event.bounds.left(),
                        TreeSide::Right => event.bounds.right() - x,
                    };
                    this.resize_tree(f32::from(width), cx);
                }),
            );
        let left_tree_handle = (side == TreeSide::Left && self.tree_visible && !self.tree_closing)
            .then(|| tree_resize_handle(cx.theme().drag_border));
        let diff = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(diff)
            .children(left_tree_handle);
        let agent_panel = agent::frame(&self.agent, cx);
        let body = match side {
            TreeSide::Left => body.children(tree_panel).child(diff).children(agent_panel),
            TreeSide::Right => body.child(diff).children(agent_panel).children(tree_panel),
        };
        let banner = self.render_push_banner(cx);
        root.child(header)
            .children(banner)
            .child(div().flex_1().min_h_0().child(body))
            .into_any_element()
    }
}

#[cfg(test)]
#[path = "diff_panel_tests.rs"]
mod tests;

fn comment_hot_zone(
    marker: &DiffGutterMarker,
    split_mode: bool,
    window: &Window,
    cx: &App,
) -> (Pixels, Pixels) {
    let rem = window.rem_size();
    let font = rem * (f32::from(cx.theme().mono_font_size) / 16.);
    let lane = font * 1.6;
    let digits = marker.position().line().max(1).ilog10() as f32 + 1.;
    let gutter = font * 0.7 * digits.max(GUTTER_DIGITS) + rem;
    let gutters = if split_mode { 1. } else { 2. };
    (rem / 2. + gutter * gutters + lane, lane)
}
