use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, App, Context, Div, Entity, HighlightStyle, Hsla, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, SharedString, StatefulInteractiveElement as _,
    Styled as _, StyledText, Window, div, list, prelude::FluentBuilder as _, px, relative, rems,
    uniform_list,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
    StyledExt as _,
    button::{Button, ButtonGroup, ButtonVariants as _},
    h_flex,
    menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem},
    popover::{Popover, PopoverState},
    spinner::Spinner,
    switch::Switch,
    v_flex,
};
use review_core::overview::Module;
use review_core::rail::{Role, Segment};
use review_core::{FileStatus, hidden};
use ui_resources::Icons;

use super::diff_panel::{ProgressFit, TOOLBAR_HEIGHT_REMS};
use super::overview::BlocksAvailable;
use super::overview::{BlockHeading, block_tooltip, impact_chip};
use super::{
    CollapseSelected, ExpandSelected, FindFile, HiddenFile, NextFile, OpenSelected, PreviousFile,
    ReviewEvent, ReviewView, SelectNext, SelectPrevious, ToggleViewed, TreeRow, file_actions,
};
use crate::localization::tr;
use crate::settings_store::{
    HideScope, TreeMode, TreeSide, add_hide_pattern, settings, update_settings,
};

pub(super) const ROW_HEIGHT: f32 = 1.625;
const HIDDEN_ROW: f32 = 1.625;

fn view_options_panel(
    view: &Entity<ReviewView>,
    hidden: &Rc<Vec<HiddenFile>>,
    cx: &mut Context<PopoverState>,
) -> AnyElement {
    let s = tr();
    let current = settings(cx);
    let flat = current.tree_mode == TreeMode::List;
    let show_hidden = current.show_hidden_files;
    let compact = current.compact_folders;
    let comments = current.tree_comments;
    let strike = current.strike_viewed;
    let agent_enabled = current.agent.enabled;
    let show_blocks = current.show_tree_blocks;
    let blocks = current.blocks_enabled();
    let links = current.tree_links;
    let links_written =
        Module::enabled(&current.agent.disabled_overview_modules).contains(&Module::Needs);
    let theme = cx.theme();
    let popover = cx.entity();
    let rows = hidden.len();
    let list_view = view.clone();
    let list_hidden = hidden.clone();
    let settings_view = view.clone();
    let option = |label: SharedString, control: AnyElement| {
        h_flex()
            .w_full()
            .gap_3()
            .items_center()
            .justify_between()
            .child(div().text_sm().child(label))
            .child(control)
    };
    v_flex()
        .w(rems(21.25))
        .gap_2()
        .child(option(
            s.tree_view_label.clone(),
            ButtonGroup::new("tree-mode")
                .small()
                .outline()
                .child(
                    Button::new("tree-mode-tree")
                        .icon(Icon::new(Icons::ListTree))
                        .label(s.tree_mode_tree.clone())
                        .selected(!flat),
                )
                .child(
                    Button::new("tree-mode-list")
                        .icon(IconName::Menu)
                        .label(s.tree_mode_list.clone())
                        .selected(flat),
                )
                .on_click(|clicks: &Vec<usize>, _, cx| {
                    let mode = if clicks.first() == Some(&1) {
                        TreeMode::List
                    } else {
                        TreeMode::Tree
                    };
                    update_settings(cx, |s| s.tree_mode = mode);
                })
                .into_any_element(),
        ))
        .child(div().h(px(1.)).w_full().bg(theme.border))
        .child(option(
            s.compact_folders.clone(),
            Switch::new("tree-compact")
                .small()
                .checked(compact && !flat)
                .disabled(flat)
                .on_click(|checked, _, cx| {
                    let checked = *checked;
                    update_settings(cx, move |s| s.compact_folders = checked)
                })
                .into_any_element(),
        ))
        .child(option(
            s.show_hidden_files.clone(),
            Switch::new("tree-show-hidden")
                .small()
                .checked(show_hidden)
                .on_click(|checked, _, cx| {
                    let checked = *checked;
                    update_settings(cx, move |s| s.show_hidden_files = checked)
                })
                .into_any_element(),
        ))
        .child(option(
            s.tree_comments.clone(),
            Switch::new("tree-comments")
                .small()
                .checked(comments)
                .on_click(|checked, _, cx| {
                    let checked = *checked;
                    update_settings(cx, move |s| s.tree_comments = checked)
                })
                .into_any_element(),
        ))
        .child(option(
            s.strike_viewed.clone(),
            Switch::new("tree-strike-viewed")
                .small()
                .checked(strike)
                .on_click(|checked, _, cx| {
                    let checked = *checked;
                    update_settings(cx, move |s| s.strike_viewed = checked)
                })
                .into_any_element(),
        ))
        .when(agent_enabled, |el| {
            el.child(option(
                s.show_tree_blocks.clone(),
                Switch::new("tree-show-blocks")
                    .small()
                    .checked(show_blocks)
                    .on_click(|checked, _, cx| {
                        let checked = *checked;
                        update_settings(cx, move |s| s.show_tree_blocks = checked)
                    })
                    .into_any_element(),
            ))
            .when(!show_blocks, |el| {
                let blocks_view = view.clone();
                el.child(option(
                    s.tree_blocks_label.clone(),
                    ButtonGroup::new("tree-blocks-mode")
                        .small()
                        .outline()
                        .child(
                            Button::new("tree-blocks-files")
                                .label(s.tree_files.clone())
                                .selected(!blocks),
                        )
                        .child(
                            Button::new("tree-blocks-groups")
                                .label(s.tree_blocks.clone())
                                .selected(blocks),
                        )
                        .on_click(move |clicks: &Vec<usize>, _, cx| {
                            let enabled = clicks.first() == Some(&1);
                            blocks_view.update(cx, |this, cx| this.set_blocks(enabled, cx));
                        })
                        .into_any_element(),
                ))
            })
            .when(show_blocks || blocks, |el| {
                el.child(option(
                    s.tree_links.clone(),
                    Switch::new("tree-links")
                        .small()
                        .checked(links && links_written)
                        .disabled(!links_written)
                        .on_click(|checked, _, cx| {
                            let checked = *checked;
                            update_settings(cx, move |s| s.tree_links = checked)
                        })
                        .into_any_element(),
                ))
            })
        })
        .when(rows > 0 && !show_hidden, |el| {
            el.child(div().h(px(1.)).w_full().bg(theme.border)).child(
                v_flex()
                    .gap_1()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(s.hidden_count(rows)),
                    )
                    .child(
                        uniform_list("hidden-files-list", rows, move |range, _, cx| {
                            let hover = cx.theme().list_hover;
                            let muted = cx.theme().muted_foreground;
                            let highlight = HighlightStyle {
                                color: Some(cx.theme().blue),
                                ..Default::default()
                            };
                            range
                                .map(|ix| {
                                    let file = &list_hidden[ix];
                                    let file_ix = file.ix;
                                    let view = list_view.clone();
                                    let popover = popover.clone();
                                    h_flex()
                                        .id(("hidden-file", ix))
                                        .h(rems(HIDDEN_ROW))
                                        .px_1p5()
                                        .gap_2()
                                        .items_center()
                                        .rounded_sm()
                                        .cursor_pointer()
                                        .hover(move |style| style.bg(hover))
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .text_ellipsis()
                                                .whitespace_nowrap()
                                                .text_sm()
                                                .child(
                                                    StyledText::new(file.path.clone())
                                                        .with_highlights(file.matched.iter().map(
                                                            |range| (range.clone(), highlight),
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex_none()
                                                .text_xs()
                                                .text_color(muted)
                                                .child(file.rule.clone()),
                                        )
                                        .on_click(move |_, window, cx| {
                                            view.update(cx, |this, cx| this.show_file(file_ix, cx));
                                            popover
                                                .update(cx, |state, cx| state.dismiss(window, cx));
                                        })
                                })
                                .collect::<Vec<_>>()
                        })
                        .h(rems(rows.min(8) as f32 * HIDDEN_ROW)),
                    ),
            )
        })
        .child(div().h(px(1.)).w_full().bg(theme.border))
        .child(
            h_flex().justify_end().child(
                Button::new("edit-hidden-files")
                    .ghost()
                    .small()
                    .icon(IconName::Settings)
                    .label(s.edit_hidden_files.clone())
                    .on_click(move |_, _, cx| {
                        settings_view.update(cx, |_, cx| cx.emit(ReviewEvent::EditHiddenFiles))
                    }),
            ),
        )
        .into_any_element()
}

fn block_menu(
    menu: PopupMenu,
    view: &Entity<ReviewView>,
    section: usize,
    complete: bool,
) -> PopupMenu {
    let s = tr();
    let (mark, collapse, expand) = (view.clone(), view.clone(), view.clone());
    let label = if complete {
        s.mark_block_unviewed.clone()
    } else {
        s.mark_block_viewed.clone()
    };
    menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
        mark.update(cx, |this, cx| {
            this.set_section_viewed(section, !complete, cx)
        })
    }))
    .separator()
    .item(
        PopupMenuItem::new(s.collapse_all.clone())
            .on_click(move |_, _, cx| collapse.update(cx, |this, cx| this.collapse_all(cx))),
    )
    .item(
        PopupMenuItem::new(s.expand_all.clone())
            .on_click(move |_, _, cx| expand.update(cx, |this, cx| this.expand_all(cx))),
    )
}

fn hide_menu(
    menu: PopupMenu,
    view: &Entity<ReviewView>,
    section: usize,
    node: usize,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let menu = file_actions::row_menu(menu, view, section, node, cx);
    let s = tr();
    let review = view.read(cx);
    let root = review.repo_root().to_path_buf();
    let Some(node) = review.tree_node(section, node) else {
        return menu;
    };
    let here = HideScope::Repository(root);
    let item = |label: String, scope: HideScope, pattern: String| {
        PopupMenuItem::new(label)
            .on_click(move |_, _, cx| add_hide_pattern(cx, scope.clone(), pattern.clone()))
    };
    let menu = if node.is_dir() {
        let name = hidden::dir_name_pattern(&node.path);
        menu.item(item(
            s.hide_folder_here.to_string(),
            here,
            hidden::dir_pattern(&node.path),
        ))
        .item(item(s.hide_everywhere(&name), HideScope::Everywhere, name))
    } else {
        let menu = menu.item(item(
            s.hide_file_here.to_string(),
            here.clone(),
            hidden::file_pattern(&node.path),
        ));
        match hidden::family_pattern(&node.path) {
            Some(family) => menu
                .item(item(s.hide_here(&family), here, family.clone()))
                .item(item(
                    s.hide_everywhere(&family),
                    HideScope::Everywhere,
                    family,
                )),
            None => menu,
        }
    };
    let settings_view = view.clone();
    menu.separator()
        .item(
            PopupMenuItem::new(s.edit_hidden_files.clone()).on_click(move |_, _, cx| {
                settings_view.update(cx, |_, cx| cx.emit(ReviewEvent::EditHiddenFiles))
            }),
        )
}
const INDENT: f32 = 14.;
const CURRENT_BORDER: f32 = 2.;
const RAIL_GUTTER: f32 = 11.;
const RAIL_X: f32 = 8.;
const RAIL_ARM: f32 = 8.;
const RAIL_DOT: f32 = 7.;
const RAIL_NODE: f32 = 1.;

fn rail_color(role: Role, cx: &App) -> Hsla {
    let theme = cx.theme();
    match role {
        Role::Focus | Role::Need => theme.blue.opacity(0.8),
        Role::User => theme.muted_foreground.opacity(0.5),
    }
}

fn heading_separator(cx: &App) -> Div {
    div()
        .absolute()
        .top(px(-1.))
        .left_0()
        .right_0()
        .h(px(1.))
        .bg(cx.theme().border)
}

fn rail_pass(role: Role, border: f32, cx: &App) -> Div {
    div()
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(RAIL_X - border))
        .w(px(1.))
        .bg(rail_color(role, cx))
}

fn rail_header(segment: Segment, bordered: bool, cx: &App) -> Div {
    let Segment { above, below, node } = segment;
    let arm = node.filter(|role| *role != Role::Focus);
    let straight = |role: Role| div().absolute().w(px(1.)).bg(rail_color(role, cx));
    let elbow = |role: Role| {
        div()
            .absolute()
            .w(px(RAIL_ARM))
            .border_color(rail_color(role, cx))
            .border_l_1()
    };
    let above = above.map(|role| {
        if arm.is_some() && below.is_none() {
            elbow(role).border_b_1().rounded_bl(px(6.))
        } else {
            straight(role)
        }
        .top_0()
        .h(rems(RAIL_NODE))
    });
    let below = below.map(|role| {
        if arm.is_some() && above.is_none() {
            elbow(role).border_t_1().rounded_tl(px(6.))
        } else {
            straight(role)
        }
        .top(rems(RAIL_NODE))
        .bottom_0()
    });
    let arm = arm.filter(|_| above.is_some() && below.is_some());
    div()
        .absolute()
        .top(px(if bordered { -1. } else { 0. }))
        .bottom_0()
        .left(px(RAIL_X))
        .w(px(RAIL_ARM))
        .children(above)
        .children(below)
        .children(arm.map(|role| {
            div()
                .absolute()
                .top(rems(RAIL_NODE))
                .left(px(1.))
                .w(px(RAIL_ARM - 1.))
                .h(px(1.))
                .bg(rail_color(role, cx))
        }))
        .when(node == Some(Role::Focus), |el| {
            el.child(
                div()
                    .absolute()
                    .top(rems(RAIL_NODE))
                    .mt(px(-RAIL_DOT / 2.))
                    .left(px(-(RAIL_DOT - 1.) / 2.))
                    .size(px(RAIL_DOT))
                    .rounded_full()
                    .bg(cx.theme().blue),
            )
        })
}

impl ReviewView {
    pub(super) fn render_tree(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let s = tr();
        let flat = self.tree_view.shape.flat;
        let hidden_count = self.hidden.len();
        let show_hidden = self.tree_view.show_hidden;
        let current_settings = settings(cx);
        let blocks_tab_visible = current_settings.blocks_tab_visible();
        let blocks_tab = current_settings.blocks_enabled();
        let tree_side = current_settings.tree_side;
        let available = self.blocks_available();
        let (
            overview_running,
            overview_checking,
            can_request,
            agent_missing,
            missing_hint,
            agent_failure,
        ) = {
            let panel = self.agent.read(cx);
            (
                panel.overview_running(),
                panel.overview_checking(),
                panel.can_request_overview(),
                panel.is_missing(),
                panel.missing_hint(),
                panel.failure(),
            )
        };
        let overview_busy = overview_running || self.overview.resolving;
        let view_options = {
            let view = cx.entity();
            let hidden = self.hidden.clone();
            Popover::new("tree-view-options")
                .anchor(match tree_side {
                    TreeSide::Left => Anchor::TopLeft,
                    TreeSide::Right => Anchor::TopRight,
                })
                .trigger(
                    Button::new("tree-view-options-button")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(if hidden_count > 0 && !show_hidden {
                            Icons::EyeOff
                        } else {
                            Icons::Eye
                        }))
                        .when(hidden_count > 0, |b| b.label(hidden_count.to_string()))
                        .tooltip(s.tree_view_options.clone()),
                )
                .content(move |_, _, cx| view_options_panel(&view, &hidden, cx))
        };
        let search_field = self.render_search_field(cx);
        let results = self.render_search_results(cx);
        let blocks_empty =
            results.is_none() && blocks_tab && available == BlocksAvailable::NoOverview;
        let show_rebuild = blocks_tab
            && matches!(available, BlocksAvailable::Yes | BlocksAvailable::OneBlock)
            && !self.overview_outdated();
        let (viewed, total) = self.cached_progress(cx).display();
        let label_chars = digits(viewed) + digits(total) + 1;
        let progress_width = if show_rebuild {
            px(self.tree_width) - window.rem_size() * 1.75
        } else {
            px(self.tree_width)
        };
        let fit = ProgressFit::for_width(progress_width, window.rem_size(), label_chars);
        let progress = self.render_viewed_progress(fit, cx);
        let theme = cx.theme();
        let header = h_flex()
            .flex_none()
            .h(window.rem_size() * TOOLBAR_HEIGHT_REMS)
            .px_2()
            .gap_1()
            .items_center()
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .children(progress),
            )
            .child(
                Button::new("tree-find-file")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Search)
                    .selected(self.file_search.is_some())
                    .tooltip_with_action(s.find_file.clone(), &FindFile, Some("Review"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.toggle_file_search(window, cx)),
                    ),
            )
            .when((!flat || self.block_mode()) && !blocks_empty, |el| {
                el.child(
                    Button::new("tree-expand-all")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Icons::ChevronsUpDown))
                        .tooltip(s.expand_all.clone())
                        .on_click(cx.listener(|this, _, _, cx| this.expand_all(cx))),
                )
                .child(
                    Button::new("tree-collapse-all")
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(Icons::ChevronsDownUp))
                        .tooltip(s.collapse_all.clone())
                        .on_click(cx.listener(|this, _, _, cx| this.collapse_all(cx))),
                )
            })
            .when(show_rebuild, |el| {
                let trigger = Button::new("tree-rebuild-overview")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Icons::RotateCcw))
                    .disabled(!can_request || overview_busy)
                    .tooltip(s.overview_rebuild.clone());
                if !can_request || overview_busy {
                    return el.child(trigger);
                }
                let view = cx.entity();
                el.child(
                    Popover::new("tree-rebuild-overview-popover")
                        .anchor(match tree_side {
                            TreeSide::Left => Anchor::TopLeft,
                            TreeSide::Right => Anchor::TopRight,
                        })
                        .trigger(trigger)
                        .content(move |_, _, cx| {
                            let s = tr();
                            let theme = cx.theme();
                            let popover = cx.entity();
                            let cancel_popover = popover.clone();
                            let confirm_popover = popover.clone();
                            let confirm_view = view.clone();
                            v_flex()
                                .w(px(270.))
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
                                        .child(
                                            Button::new("tree-rebuild-cancel")
                                                .ghost()
                                                .xsmall()
                                                .label(s.cancel.clone())
                                                .on_click(move |_, window, cx| {
                                                    cancel_popover.update(cx, |state, cx| {
                                                        state.dismiss(window, cx)
                                                    });
                                                }),
                                        )
                                        .child(
                                            Button::new("tree-rebuild-confirm")
                                                .outline()
                                                .xsmall()
                                                .icon(Icon::new(Icons::RotateCcw))
                                                .label(s.overview_rebuild_confirm.clone())
                                                .on_click(move |_, window, cx| {
                                                    confirm_view.update(cx, |this, cx| {
                                                        this.rebuild_overview(cx)
                                                    });
                                                    confirm_popover.update(cx, |state, cx| {
                                                        state.dismiss(window, cx)
                                                    });
                                                }),
                                        ),
                                )
                        }),
                )
            })
            .child(view_options);
        let blocks_tabs = blocks_tab_visible.then(|| {
            let sidebar = theme.sidebar;
            let border = theme.border;
            let fg = theme.foreground;
            let muted = theme.muted_foreground;
            let hover = theme.list_hover;
            let files_active = !blocks_tab;
            let groups_active = blocks_tab;
            h_flex()
                .id("tree-blocks-tabs")
                .flex_none()
                .w_full()
                .h(rems(2.0))
                .child(
                    h_flex()
                        .id("tree-tab-files")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .px_1()
                        .overflow_hidden()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .cursor_pointer()
                        .bg(sidebar)
                        .border_r_1()
                        .border_color(border)
                        .when(files_active, |el| el.text_color(fg).font_medium())
                        .when(!files_active, |el| {
                            el.text_color(muted)
                                .border_b_1()
                                .hover(move |style| style.bg(hover).text_color(fg))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(s.tree_files.clone()),
                        )
                        .on_click(cx.listener(|this, _, _, cx| this.set_blocks(false, cx))),
                )
                .child(
                    h_flex()
                        .id("tree-tab-groups")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .px_1()
                        .gap_1p5()
                        .overflow_hidden()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .cursor_pointer()
                        .bg(sidebar)
                        .border_color(border)
                        .when(groups_active, |el| el.text_color(fg).font_medium())
                        .when(!groups_active, |el| {
                            el.text_color(muted)
                                .border_b_1()
                                .hover(move |style| style.bg(hover).text_color(fg))
                        })
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_ellipsis()
                                .whitespace_nowrap()
                                .child(s.tree_blocks.clone()),
                        )
                        .when(overview_busy, |el| el.child(Spinner::new().xsmall()))
                        .on_click(cx.listener(|this, _, _, cx| this.set_blocks(true, cx))),
                )
        });
        let search_row = search_field.map(|field| {
            div()
                .flex_none()
                .px_2()
                .pb_1p5()
                .border_b_1()
                .border_color(theme.border)
                .child(field)
        });

        let blocks_banner = (results.is_none() && blocks_tab)
            .then(|| match available {
                BlocksAvailable::Yes if self.overview_outdated() => Some(
                    h_flex()
                        .flex_none()
                        .px_2()
                        .py_1()
                        .gap_1p5()
                        .items_center()
                        .border_b_1()
                        .border_color(theme.border)
                        .bg(theme.warning.opacity(0.08))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(s.tree_blocks_outdated.clone()),
                        )
                        .child(
                            Button::new("tree-update-overview")
                                .ghost()
                                .xsmall()
                                .icon(IconName::RefreshCw)
                                .loading(overview_busy)
                                .disabled(!can_request && !overview_busy)
                                .tooltip(s.assistant_update_overview.clone())
                                .on_click(cx.listener(|this, _, _, cx| this.request_overview(cx))),
                        )
                        .into_any_element(),
                ),
                BlocksAvailable::OneBlock => Some(
                    h_flex()
                        .flex_none()
                        .px_2()
                        .py_1()
                        .items_center()
                        .border_b_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(s.tree_blocks_one.clone()),
                        )
                        .into_any_element(),
                ),
                BlocksAvailable::CommitView => Some(
                    h_flex()
                        .flex_none()
                        .px_2()
                        .py_1()
                        .gap_1p5()
                        .items_center()
                        .border_b_1()
                        .border_color(theme.border)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(s.tree_blocks_commit.clone()),
                        )
                        .child(
                            Button::new("tree-blocks-all-changes")
                                .ghost()
                                .xsmall()
                                .label(s.all_changes.clone())
                                .on_click(cx.listener(|this, _, _, cx| this.show_all_changes(cx))),
                        )
                        .into_any_element(),
                ),
                _ => None,
            })
            .flatten();

        let list = match results {
            Some(results) => results,
            None if blocks_empty => {
                let waiting = !self.overview.loaded || overview_busy;
                let mut empty = v_flex()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .px_4()
                    .gap_2();
                if waiting {
                    empty = empty
                        .child(Spinner::new())
                        .when(overview_busy, |el| {
                            el.child(
                                div()
                                    .text_xs()
                                    .text_center()
                                    .text_color(theme.muted_foreground)
                                    .child(if overview_checking {
                                        s.overview_checking.clone()
                                    } else {
                                        s.overview_writing.clone()
                                    }),
                            )
                        })
                        .when(overview_running, |el| {
                            el.child(
                                Button::new("tree-stop-overview")
                                    .ghost()
                                    .xsmall()
                                    .label(s.assistant_stop.clone())
                                    .on_click(cx.listener(|this, _, _, cx| this.stop_overview(cx))),
                            )
                        });
                } else {
                    empty = empty
                        .child(Icon::new(Icons::Sparkles).text_color(theme.muted_foreground))
                        .child(
                            div()
                                .text_xs()
                                .text_center()
                                .text_color(theme.muted_foreground)
                                .child(s.tree_blocks_none.clone()),
                        );
                    if agent_missing {
                        empty = empty
                            .child(
                                div()
                                    .text_xs()
                                    .text_center()
                                    .text_color(theme.muted_foreground)
                                    .child(missing_hint),
                            )
                            .child(
                                Button::new("tree-open-assistant-settings")
                                    .outline()
                                    .small()
                                    .icon(IconName::Settings)
                                    .label(s.assistant_open_settings.clone())
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.emit(ReviewEvent::OpenAssistantSettings)
                                    })),
                            );
                    } else {
                        empty = empty
                            .when_some(agent_failure, |el, message| {
                                el.child(
                                    div()
                                        .text_xs()
                                        .text_center()
                                        .text_color(theme.danger)
                                        .child(message),
                                )
                            })
                            .child(
                                Button::new("tree-request-overview")
                                    .primary()
                                    .small()
                                    .icon(Icon::new(Icons::Sparkles))
                                    .label(s.assistant_request_overview.clone())
                                    .disabled(!can_request)
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.request_overview(cx)),
                                    ),
                            );
                    }
                }
                empty.into_any_element()
            }
            None => {
                let rows = self.rows.clone();
                let selected = self.selected_row;
                let current = self.current_file;
                if self.block_mode() {
                    list(
                        self.tree_list.clone(),
                        cx.processor(move |this, ix: usize, _window, cx| match rows.get(ix) {
                            Some(row) => {
                                this.render_row(ix, row, selected == Some(ix), current, cx)
                            }
                            None => div().into_any_element(),
                        }),
                    )
                    .size_full()
                    .into_any_element()
                } else {
                    uniform_list(
                        "review-tree",
                        rows.len(),
                        cx.processor(move |this, range: std::ops::Range<usize>, _window, cx| {
                            range
                                .map(|ix| {
                                    this.render_row(
                                        ix,
                                        &rows[ix],
                                        selected == Some(ix),
                                        current,
                                        cx,
                                    )
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(&self.tree_scroll)
                    .size_full()
                    .into_any_element()
                }
            }
        };
        let body = div()
            .id("review-tree-body")
            .key_context("ReviewTree")
            .track_focus(&self.tree_focus)
            .flex_1()
            .min_h_0()
            .on_action(cx.listener(|this, _: &SelectNext, _, cx| this.move_selection(1, cx)))
            .on_action(cx.listener(|this, _: &SelectPrevious, _, cx| this.move_selection(-1, cx)))
            .on_action(cx.listener(|this, _: &NextFile, _, cx| this.step_file(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousFile, _, cx| this.step_file(-1, cx)))
            .on_action(cx.listener(|this, _: &CollapseSelected, _, cx| this.collapse_selected(cx)))
            .on_action(cx.listener(|this, _: &ExpandSelected, _, cx| this.expand_selected(cx)))
            .on_action(
                cx.listener(|this, _: &OpenSelected, window, cx| this.open_selected(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleViewed, _, cx| {
                if let Some(row) = this.selected_row {
                    this.toggle_row_viewed(row, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.focus_tree(window, cx)),
            )
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered && let Some(row) = this.overview.hovered {
                    this.hover_row(row, false, cx);
                }
            }))
            .child(list);
        v_flex()
            .id("review-tree-panel")
            .size_full()
            .min_w_0()
            .bg(theme.sidebar)
            .child(header)
            .children(blocks_tabs)
            .children(search_row)
            .children(blocks_banner)
            .child(body)
            .into_any_element()
    }

    fn render_heading(
        &self,
        ix: usize,
        row: &TreeRow,
        heading: &BlockHeading,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let complete = row.progress.is_complete();
        let partial = row.progress.is_partial();
        let mark = if complete {
            Some(
                Icon::new(IconName::Check)
                    .xsmall()
                    .text_color(theme.success)
                    .into_any_element(),
            )
        } else if partial {
            Some(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .children(row.progress_label.clone())
                    .into_any_element(),
            )
        } else {
            None
        };
        let comments = row
            .comments_label
            .clone()
            .filter(|_| settings(cx).tree_comments)
            .map(|count| {
                h_flex()
                    .gap_0p5()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(Icon::new(Icons::MessageSquare).xsmall())
                    .child(count)
            });
        let background = if selected {
            Some(theme.list_active)
        } else if row.found {
            Some(theme.yellow.opacity(0.12))
        } else {
            None
        };
        let hover = theme.list_hover;
        let view = cx.entity();
        let section = row.section;
        let tip = heading.tip.clone();
        let title_color = if complete || heading.quiet {
            theme.muted_foreground
        } else {
            theme.sidebar_foreground
        };
        let meta_color = theme.muted_foreground;
        let linked = !self.overview.links.is_empty();
        let segment = self
            .rail_focus()
            .map(|focus| self.overview.links.header(focus, section))
            .unwrap_or_default();
        let (badge_bg, badge_color) = match segment.node {
            Some(Role::Focus | Role::Need) => (theme.blue.opacity(0.14), theme.blue),
            Some(Role::User) | None => (theme.secondary, theme.secondary_foreground),
        };
        let badge = match &heading.number {
            Some(number) => div()
                .flex_none()
                .min_w(rems(1.25))
                .h(rems(1.25))
                .px_1()
                .flex()
                .items_center()
                .justify_center()
                .rounded(theme.radius)
                .bg(badge_bg)
                .text_xs()
                .text_color(badge_color)
                .child(number.clone()),
            None => div().flex_none().w(rems(1.25)),
        };
        let toggle_tooltip = if complete {
            tr().mark_block_unviewed.clone()
        } else {
            tr().mark_block_viewed.clone()
        };
        let viewed_button = (row.progress.total > 0).then(|| {
            div()
                .invisible()
                .group_hover("tree-row", |style| style.visible())
                .child(
                    Button::new(("tree-heading-viewed", ix))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(if complete {
                            Icons::Undo2
                        } else {
                            Icons::SquareCheck
                        }))
                        .tooltip_with_action(toggle_tooltip, &ToggleViewed, Some("ReviewTree"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.toggle_row_viewed(ix, cx);
                        })),
                )
        });
        let right = h_flex()
            .flex_none()
            .h(rems(1.25))
            .items_center()
            .gap_1()
            .children(comments)
            .children(mark)
            .children(viewed_button);
        h_flex()
            .id(("tree-row", ix))
            .group("tree-row")
            .relative()
            .w_full()
            .items_start()
            .pl(px(6. + if linked { RAIL_GUTTER } else { 0. }))
            .pr_1()
            .pt_1p5()
            .pb_1()
            .gap_1p5()
            .when(ix > 0, |el| {
                el.border_t_1()
                    .border_color(theme.transparent)
                    .child(heading_separator(cx))
            })
            .cursor_pointer()
            .when_some(background, |el, bg| el.bg(bg))
            .hover(move |style| style.bg(hover))
            .when(linked, |el| {
                el.child(rail_header(segment, ix > 0, cx)).on_hover(
                    cx.listener(move |this, hovered: &bool, _, cx| {
                        this.hover_row(ix, *hovered, cx)
                    }),
                )
            })
            .child(
                div().flex_none().h(rems(1.25)).flex().items_center().child(
                    Icon::new(if row.expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .xsmall()
                    .text_color(theme.muted_foreground),
                ),
            )
            .child(badge)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_medium()
                            .text_color(title_color)
                            .line_clamp(2)
                            .child(heading.title.clone()),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_1p5()
                            .text_xs()
                            .text_color(meta_color)
                            .children(heading.impacts.iter().map(|tag| impact_chip(tag, cx)))
                            .child(heading.files.clone())
                            .children(
                                heading
                                    .added
                                    .clone()
                                    .map(|added| div().text_color(theme.success).child(added)),
                            )
                            .children(
                                heading
                                    .removed
                                    .clone()
                                    .map(|removed| div().text_color(theme.danger).child(removed)),
                            )
                            .children(heading.needs.clone()),
                    ),
            )
            .child(right)
            .tooltip(move |window, cx| block_tooltip(&tip, window, cx))
            .on_click(cx.listener(move |this, _, _, cx| this.click_row(ix, cx)))
            .context_menu(move |menu, _, _| block_menu(menu, &view, section, complete))
            .into_any_element()
    }

    fn render_row(
        &self,
        ix: usize,
        row: &TreeRow,
        selected: bool,
        current: Option<usize>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(heading) = &row.heading {
            return self.render_heading(ix, row, heading, selected, cx);
        }
        let theme = cx.theme();
        let complete = row.progress.is_complete();
        let partial = row.progress.is_partial();
        let is_current = row.file.is_some()
            && row.file == current
            && (!self.block_mode() || self.current_section() == Some(row.section));
        let text_color = if row.muted {
            theme.muted_foreground.opacity(0.6)
        } else if complete {
            theme.muted_foreground
        } else {
            theme.sidebar_foreground
        };
        let icon = if row.is_dir {
            Icon::new(if row.expanded {
                IconName::FolderOpen
            } else {
                IconName::Folder
            })
            .text_color(if complete {
                theme.success
            } else {
                theme.muted_foreground
            })
        } else {
            let (name, color) = match row.status {
                FileStatus::Added => (Icons::FilePlus, theme.green),
                FileStatus::Deleted => (Icons::FileMinus, theme.red),
                FileStatus::Renamed => (Icons::FileDiff, theme.blue),
                FileStatus::Modified => (Icons::FileDiff, theme.yellow),
            };
            Icon::new(name).text_color(if row.muted {
                theme.muted_foreground.opacity(0.6)
            } else {
                color
            })
        };
        let chevron = if row.is_dir {
            Icon::new(if row.expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .xsmall()
            .text_color(theme.muted_foreground)
            .into_any_element()
        } else {
            div().w(px(12.)).into_any_element()
        };
        let mark = if complete {
            Some(
                Icon::new(IconName::Check)
                    .xsmall()
                    .text_color(theme.success)
                    .into_any_element(),
            )
        } else if partial && row.is_dir {
            Some(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .children(row.progress_label.clone())
                    .into_any_element(),
            )
        } else if row.partial {
            Some(self.render_partial_badge(ix, cx))
        } else {
            None
        };
        let comments = row
            .comments_label
            .clone()
            .filter(|_| settings(cx).tree_comments)
            .map(|count| {
                h_flex()
                    .gap_0p5()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(Icon::new(Icons::MessageSquare).xsmall())
                    .child(count)
            });
        let background = if selected {
            Some(theme.list_active)
        } else if row.found {
            Some(theme.yellow.opacity(0.12))
        } else if complete {
            Some(theme.success.opacity(0.06))
        } else {
            None
        };
        let hover = theme.list_hover;
        let view = cx.entity();
        let node = row.node;
        let section = row.section;
        let marked = is_current && !selected;
        let linked = self.block_mode() && !self.overview.links.is_empty();
        let rail = self
            .rail_focus()
            .filter(|_| linked)
            .and_then(|focus| self.overview.links.under(focus, section))
            .map(|role| rail_pass(role, if marked { CURRENT_BORDER } else { 0. }, cx));
        let toggle_tooltip = if complete {
            tr().mark_unviewed.clone()
        } else {
            tr().mark_viewed.clone()
        };
        h_flex()
            .id(("tree-row", ix))
            .group("tree-row")
            .relative()
            .h(rems(ROW_HEIGHT))
            .w_full()
            .pl(px(6.
                + if linked { RAIL_GUTTER } else { 0. }
                + row.depth as f32 * INDENT))
            .pr_1()
            .gap_1()
            .items_center()
            .text_sm()
            .text_color(text_color)
            .cursor_pointer()
            .when_some(background, |el, bg| el.bg(bg))
            .when(marked, |el| {
                el.border_l(px(CURRENT_BORDER)).border_color(theme.primary)
            })
            .hover(move |style| style.bg(hover))
            .children(rail)
            .when(linked, |el| {
                el.on_hover(
                    cx.listener(move |this, hovered: &bool, _, cx| {
                        this.hover_row(ix, *hovered, cx)
                    }),
                )
            })
            .child(chevron)
            .child(icon.small())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .when(
                        complete && !row.is_dir && settings(cx).strike_viewed,
                        |el| el.line_through(),
                    )
                    .when(row.muted, |el| el.italic())
                    .child(row.name.clone()),
            )
            .children(row.detail.clone().map(|detail| {
                div()
                    .flex_shrink(1.)
                    .min_w_0()
                    .max_w(relative(0.5))
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(detail)
            }))
            .children(comments)
            .children(mark)
            .child(
                div()
                    .invisible()
                    .group_hover("tree-row", |style| style.visible())
                    .child(
                        Button::new(("tree-row-viewed", ix))
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(if complete {
                                Icons::Undo2
                            } else {
                                Icons::SquareCheck
                            }))
                            .tooltip_with_action(toggle_tooltip, &ToggleViewed, Some("ReviewTree"))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_row_viewed(ix, cx);
                            })),
                    ),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.click_row(ix, cx)))
            .context_menu(move |menu, _, cx| hide_menu(menu, &view, section, node, cx))
            .into_any_element()
    }

    fn collapse_selected(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.selected_row else {
            return;
        };
        let Some(row) = self.rows.get(ix).cloned() else {
            return;
        };
        if (row.is_dir || row.heading.is_some()) && row.expanded {
            self.toggle_dir(ix, cx);
            return;
        }
        if let Some(parent) = self.rows[..ix]
            .iter()
            .rposition(|r| (r.is_dir || r.heading.is_some()) && r.depth < row.depth)
        {
            self.selected_row = Some(parent);
            self.reveal_tree_row(parent, gpui::ScrollStrategy::Nearest, cx);
            cx.notify();
        }
    }

    fn expand_selected(&mut self, cx: &mut Context<Self>) {
        let Some(ix) = self.selected_row else {
            return;
        };
        match self
            .rows
            .get(ix)
            .map(|r| (r.is_dir || r.heading.is_some(), r.expanded))
        {
            Some((true, false)) => self.toggle_dir(ix, cx),
            Some((true, true)) => self.move_selection(1, cx),
            _ => {}
        }
    }

    fn open_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ix) = self.selected_row else {
            return;
        };
        match self
            .rows
            .get(ix)
            .map(|r| (r.is_dir || r.heading.is_some(), r.file, r.section))
        {
            Some((true, _, _)) => self.toggle_dir(ix, cx),
            Some((false, Some(file), section)) => {
                self.open_row_file(section, file, cx);
                self.focus_diff(window, cx);
            }
            _ => {}
        }
    }
}

fn digits(value: usize) -> usize {
    value.checked_ilog10().map_or(1, |log| log as usize + 1)
}
