mod decoration;
mod document;
mod highlight;
mod overview;
mod parser;
mod presentation;
mod selection;
mod state;

pub use decoration::{
    DiffAnnotation, DiffAnnotations, DiffDecoration, DiffDecorations, DiffGutterMarker,
    DiffGutterMarkers, DiffSpanHighlight, DiffSpanHighlights,
};
pub use document::{DiffFile, DiffFileStatus, DiffLinePosition, DiffLineRange, DiffSide};
pub use highlight::{detected_language, highlight, language_name};
pub use overview::{
    DiffOverviewLane, DiffOverviewMarker, DiffOverviewMarkers, DiffOverviewTarget,
    SCROLLBAR_TRACK_WIDTH,
};
pub use parser::{DiffParseError, DiffParseOptions};
pub use presentation::DiffInlineUnit;
pub use state::{DiffEvent, DiffFileScope, DiffScopeKind, DiffState};

use std::{cell::RefCell, ops::Range, rc::Rc, sync::Arc};

use gpui::{
    AnyElement, App, AvailableSpace, Axis, Bounds, ClipboardItem, Context, ElementId, Entity,
    Focusable as _, HighlightStyle, Hsla, InteractiveElement as _, IntoElement, KeyBinding,
    ListOffset, ListState, MouseButton, ParentElement as _, Pixels, RenderOnce, Rgba, SharedString,
    StatefulInteractiveElement as _, StyleRefinement, Styled, TextRun, Window, div, list, point,
    prelude::FluentBuilder as _, px, size,
};
use gpui_base::{ScrollBounce, ScrollbarHandle};
use gpui_component::{
    ActiveTheme as _, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Copy, SelectAll},
    scroll::{ScrollableMask, Scrollbar},
    tooltip::Tooltip,
    v_flex,
};
use ui_resources::i18n::{Strings, strings};

use actions::*;
use document::has_line_ending_change;
use presentation::FilePresentation;
use selection::{CodeText, SelectionGeometry, SelectionLayer};
use state::{DisplayRow, FoldExpansion, LayoutKey, ResolvedStylesList, RowChange, SelectedLines};

mod actions {
    gpui::actions!(
        ui_diff,
        [
            ScrollUp,
            ScrollDown,
            ScrollLeft,
            ScrollRight,
            PageUp,
            PageDown,
            First,
            Last,
            ExtendUp,
            ExtendDown
        ]
    );
}

const CONTEXT: &str = "UiDiff";
const FLASH_OPACITY: f32 = 0.35;
const MIN_NUMBER_CONTRAST: f32 = 1.85;

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("up", ScrollUp, Some(CONTEXT)),
        KeyBinding::new("down", ScrollDown, Some(CONTEXT)),
        KeyBinding::new("left", ScrollLeft, Some(CONTEXT)),
        KeyBinding::new("right", ScrollRight, Some(CONTEXT)),
        KeyBinding::new("pageup", PageUp, Some(CONTEXT)),
        KeyBinding::new("pagedown", PageDown, Some(CONTEXT)),
        KeyBinding::new("home", First, Some(CONTEXT)),
        KeyBinding::new("end", Last, Some(CONTEXT)),
        KeyBinding::new("shift-up", ExtendUp, Some(CONTEXT)),
        KeyBinding::new("shift-down", ExtendDown, Some(CONTEXT)),
        KeyBinding::new(
            if cx.platform_info().is_mac() {
                "cmd-c"
            } else {
                "ctrl-c"
            },
            Copy,
            Some(CONTEXT),
        ),
        KeyBinding::new(
            if cx.platform_info().is_mac() {
                "cmd-a"
            } else {
                "ctrl-a"
            },
            SelectAll,
            Some(CONTEXT),
        ),
    ]);
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiffMode {
    Split,
    #[default]
    Unified,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiffHoverHighlight {
    #[default]
    None,
    Line,
    LineNumber,
    Both,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum DiffChangeIndicator {
    #[default]
    Signs,
    Bars,
    Edge,
    None,
}

impl DiffChangeIndicator {
    fn slot_width(self, rem: Pixels) -> Pixels {
        match self {
            Self::Signs | Self::Bars => rem,
            Self::Edge | Self::None => rem * 0.5,
        }
    }
}

type FileRenderer = Rc<dyn Fn(&DiffFile, &mut Window, &mut App) -> AnyElement>;
type AnnotationRenderer = Rc<dyn Fn(&DiffAnnotation, &mut Window, &mut App) -> AnyElement>;
type MarkerRenderer = Rc<dyn Fn(&DiffGutterMarker, &mut Window, &mut App) -> AnyElement>;
type HoverHandler = Rc<dyn Fn(Option<&DiffLinePosition>, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Diff {
    state: Entity<DiffState>,
    style: StyleRefinement,
    line_number: bool,
    syntax_highlight: bool,
    header_visible: bool,
    hover_highlight: DiffHoverHighlight,
    change_indicator: DiffChangeIndicator,
    change_background: bool,
    soft_wrap: bool,
    split_ratio: f32,
    header_content: Option<FileRenderer>,
    annotations: DiffAnnotations,
    annotation_content: Option<AnnotationRenderer>,
    decorations: DiffDecorations,
    span_highlights: DiffSpanHighlights,
    gutter_markers: DiffGutterMarkers,
    gutter_marker_content: Option<MarkerRenderer>,
    overview_changes: bool,
    overview_markers: DiffOverviewMarkers,
    on_line_hover: Option<HoverHandler>,
    fold_scope_names: bool,
    jump_inset: Pixels,
}

impl Diff {
    pub fn new(state: &Entity<DiffState>) -> Self {
        Self {
            state: state.clone(),
            style: StyleRefinement::default(),
            line_number: true,
            syntax_highlight: true,
            header_visible: true,
            hover_highlight: DiffHoverHighlight::default(),
            change_indicator: DiffChangeIndicator::default(),
            change_background: true,
            soft_wrap: false,
            split_ratio: 0.5,
            header_content: None,
            annotations: DiffAnnotations::default(),
            annotation_content: None,
            decorations: DiffDecorations::default(),
            span_highlights: DiffSpanHighlights::default(),
            gutter_markers: DiffGutterMarkers::default(),
            gutter_marker_content: None,
            overview_changes: false,
            overview_markers: DiffOverviewMarkers::default(),
            on_line_hover: None,
            fold_scope_names: true,
            jump_inset: px(0.),
        }
    }

    pub fn fold_scope_names(mut self, show: bool) -> Self {
        self.fold_scope_names = show;
        self
    }

    pub fn jump_inset(mut self, inset: Pixels) -> Self {
        self.jump_inset = inset;
        self
    }

    pub fn line_number(mut self, value: bool) -> Self {
        self.line_number = value;
        self
    }

    pub fn syntax_highlight(mut self, value: bool) -> Self {
        self.syntax_highlight = value;
        self
    }

    pub fn header_visible(mut self, visible: bool) -> Self {
        self.header_visible = visible;
        self
    }

    pub fn hover_highlight(mut self, highlight: DiffHoverHighlight) -> Self {
        self.hover_highlight = highlight;
        self
    }

    pub fn change_indicator(mut self, indicator: DiffChangeIndicator) -> Self {
        self.change_indicator = indicator;
        self
    }

    pub fn change_background(mut self, value: bool) -> Self {
        self.change_background = value;
        self
    }

    pub fn soft_wrap(mut self, value: bool) -> Self {
        self.soft_wrap = value;
        self
    }

    pub fn split_ratio(mut self, ratio: f32) -> Self {
        self.split_ratio = if ratio.is_finite() {
            ratio.clamp(0.1, 0.9)
        } else {
            0.5
        };
        self
    }

    pub fn annotations(mut self, annotations: DiffAnnotations) -> Self {
        self.annotations = annotations;
        self
    }

    pub fn render_annotation<F, E>(mut self, render: F) -> Self
    where
        F: Fn(&DiffAnnotation, &mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.annotation_content = Some(Rc::new(move |annotation, window, cx| {
            render(annotation, window, cx).into_any_element()
        }));
        self
    }

    pub fn decorations(mut self, decorations: DiffDecorations) -> Self {
        self.decorations = decorations;
        self
    }

    pub fn span_highlights(mut self, highlights: DiffSpanHighlights) -> Self {
        self.span_highlights = highlights;
        self
    }

    pub fn gutter_markers(mut self, markers: DiffGutterMarkers) -> Self {
        self.gutter_markers = markers;
        self
    }

    pub fn render_gutter_marker<F, E>(mut self, render: F) -> Self
    where
        F: Fn(&DiffGutterMarker, &mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.gutter_marker_content = Some(Rc::new(move |marker, window, cx| {
            render(marker, window, cx).into_any_element()
        }));
        self
    }

    pub fn overview_changes(mut self, enabled: bool) -> Self {
        self.overview_changes = enabled;
        self
    }

    pub fn overview_markers(mut self, markers: DiffOverviewMarkers) -> Self {
        self.overview_markers = markers;
        self
    }

    pub fn render_header<F, E>(mut self, render: F) -> Self
    where
        F: Fn(&DiffFile, &mut Window, &mut App) -> E + 'static,
        E: IntoElement,
    {
        self.header_content = Some(Rc::new(move |file, window, cx| {
            render(file, window, cx).into_any_element()
        }));
        self
    }

    pub fn on_line_hover<F>(mut self, handler: F) -> Self
    where
        F: Fn(Option<&DiffLinePosition>, &mut Window, &mut App) + 'static,
    {
        self.on_line_hover = Some(Rc::new(handler));
        self
    }
}

impl Styled for Diff {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Diff {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.state.clone();
        state.update(cx, |state, cx| render_diff(self, state, window, cx))
    }
}

fn render_diff(
    props: Diff,
    state: &mut DiffState,
    window: &mut Window,
    cx: &mut Context<DiffState>,
) -> AnyElement {
    state.set_window(window.window_handle().window_id());
    state.set_jump_inset(props.jump_inset);
    state.ensure_presentation(cx);
    if props.syntax_highlight {
        state.sync_resolved_styles(&cx.theme().highlight_theme);
    }
    let rem = window.rem_size();
    let font_size = rem * (f32::from(cx.theme().mono_font_size) / 16.);
    let font_family = cx.theme().mono_font_family.clone();
    let row_height = font_size * 1.6;
    let digits = state.digits();
    let gutter_width = if props.line_number {
        font_size * 0.7 * digits as f32 + rem
    } else {
        px(0.)
    };
    let mode = state.mode();
    let soft_wrap = props.soft_wrap;
    let marker_lane = !props.gutter_markers.is_empty() && props.gutter_marker_content.is_some();
    let lane_width = if marker_lane { row_height } else { px(0.) };
    let slot_width = props.change_indicator.slot_width(rem);
    let layout = LayoutKey::new(
        rem,
        font_size,
        font_family.clone(),
        mode,
        props.line_number,
        marker_lane,
        slot_width,
        soft_wrap,
        (mode == DiffMode::Split && (soft_wrap || !props.annotations.is_empty()))
            .then_some(props.split_ratio),
    );
    let char_width = if state.layout_changed(&layout) {
        f32::from(measure_char_width(font_size, &font_family, window, cx))
    } else {
        state.wrap_layout().char_width
    };
    let gutters = if mode == DiffMode::Split { 1. } else { 2. };
    let reserved = gutter_width * gutters + lane_width + rem + slot_width;
    state.set_wrap_layout(state::WrapLayout {
        soft_wrap,
        char_width,
        reserved: f32::from(reserved),
        split_ratio: props.split_ratio,
    });
    if state.update_layout(layout, row_height) {
        let width = if soft_wrap {
            px(0.)
        } else {
            measure_code_width(
                state.files(),
                font_size,
                &font_family,
                reserved,
                mode,
                window,
                cx,
            )
        };
        state.set_content_width(width);
    }
    state.sync_annotations(&props.annotations, props.annotation_content.is_some());
    let selected_source = selection::selected_source_range(state.selection(), cx);
    let viewport_width = state.viewport().width;
    let (content_width, column_width, modified_width, split_offset) = if mode == DiffMode::Split {
        let original = viewport_width * props.split_ratio;
        let modified = viewport_width * (1. - props.split_ratio);
        let overflow = (state.content_width() / 2. - original.min(modified)).max(px(0.));
        let offset = (!soft_wrap).then(|| {
            (-state.horizontal_scroll().offset().x)
                .max(px(0.))
                .min(overflow)
        });
        (original + modified + overflow, original, modified, offset)
    } else {
        let width = state.content_width().max(viewport_width);
        (width, width, width, None)
    };
    let has_overview = props.overview_changes || !props.overview_markers.is_empty();
    let clear_track = cx.theme().scrollbar.opacity(0.0);
    let header_visible = props.header_visible;
    let overview_changes = props.overview_changes;
    let overview_markers = props.overview_markers;
    let change_colors = overview_changes.then(|| overview::OverviewChangeColors {
        added: cx.theme().success.opacity(0.65),
        removed: cx.theme().danger.opacity(0.65),
        modified: cx.theme().blue.opacity(0.65),
    });
    let editor = &cx.theme().highlight_theme.style;
    let text_color = editor.editor_foreground.unwrap_or(cx.theme().foreground);
    let number_color = editor
        .editor_line_number
        .map_or(cx.theme().muted_foreground, |color| {
            legible_number(color, cx.theme().background, cx)
        });
    let reduce_motion = cx.reduce_motion();
    let flash = state.line_flash(reduce_motion);
    if flash.is_some() && !reduce_motion && state.flash_fading() {
        redraw_next_frame(&cx.entity(), window);
    }
    let code = Rc::new(CodePresentation {
        files: state.files_rc(),
        scopes: state.scopes_rc(),
        flash,
        fold_scope_names: props.fold_scope_names,
        presentations: state.presentations_rc(),
        resolved_styles: state.resolved_styles_rc(),
        mode,
        column_width,
        modified_width,
        split_offset,
        font_size,
        row_height,
        gutter_width,
        text_color,
        number_color,
        expansion_lines: state.expansion_lines(),
        line_number: props.line_number,
        syntax_highlight: props.syntax_highlight,
        header_visible: props.header_visible,
        hover_highlight: props.hover_highlight,
        change_indicator: props.change_indicator,
        change_background: props.change_background,
        soft_wrap,
        header_content: props.header_content,
        annotations: props.annotations,
        annotation_content: props.annotation_content,
        decorations: props.decorations,
        span_highlights: props.span_highlights,
        gutter_markers: props.gutter_markers,
        gutter_marker_content: props.gutter_marker_content.filter(|_| marker_lane),
        on_line_hover: props.on_line_hover,
        selected: state.selected_span(),
        selected_source,
        geometry: state.geometry().clone(),
        state: cx.entity(),
    });
    let rows = state.rows().clone();
    let held = state.held_row();
    let scrollbar = state.list().clone();
    let place_held = held.map(|row| {
        let list = scrollbar.clone();
        place_row(row, props.jump_inset, rows.clone(), code.clone(), list)
    });
    let horizontal = state.horizontal_scroll().clone();
    let has_rows = !rows.is_empty();
    let s = strings();
    let label = match state.files() {
        [file] => s.diff_viewer(file.path().as_str()),
        files => s.diff_viewer_files(files.len()),
    };
    let body = div()
        .id("diff-body")
        .relative()
        .min_h_0()
        .min_w_0()
        .flex_1()
        .child(SelectionLayer::new(
            div()
                .id("diff-horizontal")
                .size_full()
                .when(!soft_wrap, |this| this.overflow_x_hidden())
                .track_scroll(&horizontal)
                .child(ScrollBounce::new(
                    "diff-bounce",
                    &scrollbar,
                    div().w(content_width).h_full().children(place_held).child(
                        list(scrollbar.clone(), move |ix, window, cx| {
                            render_row(&rows[ix], code.clone(), window, cx)
                        })
                        .size_full(),
                    ),
                ))
                .into_any_element(),
            scrollbar.clone(),
            horizontal.clone(),
            state.selection().clone(),
            state.geometry().clone(),
        ))
        .child(
            gpui::canvas(
                {
                    let state = cx.entity();
                    move |_, window, cx| {
                        let changed = state.update(cx, |state, _| {
                            if let Some(row) = held {
                                state.keep_held_line(row);
                            }
                            let rehinted = state.keep_row_height_hint();
                            let recorded = state.record_row_heights(!rehinted);
                            state.settle_jump() || recorded || rehinted
                        });
                        if changed {
                            redraw_next_frame(&state, window);
                        }
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .when(has_rows && !soft_wrap, |this| {
            this.child(
                ScrollableMask::new(Axis::Horizontal, &horizontal).id("diff-horizontal-wheel"),
            )
        })
        .when(has_rows, |this| {
            this.when(has_overview, |this| {
                let overview_state = cx.entity();
                let scrollbar_for_overview = scrollbar.clone();
                this.child(
                    gpui::canvas(
                        |_, _, _| {},
                        move |bounds, _, window, cx| {
                            if bounds.size.height <= px(2.0 * overview::TRACK_PADDING_Y) {
                                return;
                            }
                            let content_height =
                                ScrollbarHandle::content_size(&scrollbar_for_overview).height;
                            if content_height <= bounds.size.height {
                                return;
                            }
                            let state = overview_state.read(cx);
                            let mut cache = state.overview_cache().borrow_mut();
                            cache.sync(
                                state,
                                header_visible,
                                overview_changes,
                                f32::from(bounds.size.height),
                                change_colors,
                                &overview_markers,
                            );
                            for rect in cache.rects() {
                                window.paint_quad(gpui::fill(
                                    Bounds::new(
                                        point(
                                            bounds.origin.x + px(rect.x),
                                            bounds.origin.y
                                                + px(overview::TRACK_PADDING_Y + rect.y),
                                        ),
                                        size(px(rect.width), px(rect.height)),
                                    ),
                                    rect.color,
                                ));
                            }
                        },
                    )
                    .absolute()
                    .top_0()
                    .right_0()
                    .bottom_0()
                    .w(px(SCROLLBAR_TRACK_WIDTH)),
                )
            })
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::vertical(&scrollbar)
                        .viewport_from_layout()
                        .styles(|styles| {
                            styles
                                .track(|style| style.width(px(SCROLLBAR_TRACK_WIDTH)))
                                .when(has_overview, |styles| {
                                    styles
                                        .track(|style| style.bg(clear_track))
                                        .track_hover(|style| style.bg(clear_track))
                                        .track_active(|style| {
                                            style.bg(clear_track).border_color(clear_track)
                                        })
                                })
                        }),
                ),
            )
            .when(!soft_wrap, |this| {
                this.child(Scrollbar::horizontal(&horizontal))
            })
        })
        .on_mouse_up(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| this.end_line_selection(cx)),
        )
        .on_mouse_up_out(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| this.end_line_selection(cx)),
        )
        .on_action(cx.listener(|this, _: &ScrollUp, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_by(-window.rem_size() * 1.5);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ScrollDown, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_by(window.rem_size() * 1.5);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ScrollLeft, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            let offset = this.horizontal_scroll().offset();
            this.horizontal_scroll()
                .set_offset(point(offset.x + window.rem_size() * 3., offset.y));
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ScrollRight, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            let offset = this.horizontal_scroll().offset();
            this.horizontal_scroll()
                .set_offset(point(offset.x - window.rem_size() * 3., offset.y));
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &PageUp, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_by(-this.viewport().height * 0.9);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &PageDown, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_by(this.viewport().height * 0.9);
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &First, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_to(ListOffset::default());
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &Last, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.list().scroll_to_end();
            cx.notify();
        }))
        .on_action(cx.listener(|this, _: &ExtendUp, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.keyboard_select(-1, true, window, cx)
        }))
        .on_action(cx.listener(|this, _: &ExtendDown, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            this.keyboard_select(1, true, window, cx)
        }))
        .on_action(cx.listener(|this, _: &SelectAll, window, cx| {
            if body_focused(this, window, cx) {
                this.select_all(window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &Copy, window, cx| {
            if !body_focused(this, window, cx) {
                return;
            }
            let text = this.selected_text(cx);
            if text.is_empty() {
                cx.propagate();
            } else {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        }))
        .child(
            gpui::canvas(
                {
                    let state = cx.entity();
                    move |bounds, window, cx| {
                        let changed = state.update(cx, |state, _| {
                            let painted = if soft_wrap {
                                px(0.)
                            } else {
                                let painted = state.geometry().borrow().painted_width();
                                code_width(painted, reserved, mode)
                            };
                            state.record_paint(bounds.size, painted)
                        });
                        if changed {
                            redraw_next_frame(&state, window);
                        }
                    }
                },
                |_, _, _, _| {},
            )
            .absolute()
            .size_full(),
        )
        .track_focus(&state.focus_handle(cx))
        .key_context(CONTEXT)
        .role(gpui::accesskit::Role::Document)
        .aria_label(label);
    v_flex()
        .id(("diff", cx.entity_id()))
        .size_full()
        .min_w_0()
        .min_h_0()
        .bg(cx.theme().background)
        .text_color(cx.theme().foreground)
        .text_sm()
        .child(body)
        .refine_style(&props.style)
        .into_any_element()
}

fn place_row(
    row: usize,
    inset: Pixels,
    rows: Rc<Vec<DisplayRow>>,
    code: Rc<CodePresentation>,
    list: ListState,
) -> impl IntoElement {
    gpui::canvas(
        move |bounds, window, cx| {
            let width = AvailableSpace::Definite(bounds.size.width);
            let height = |ix: usize| {
                let mut row = render_row(&rows[ix], code.clone(), window, cx);
                let size = row.layout_as_root(size(width, AvailableSpace::MinContent), window, cx);
                f32::from(size.height)
            };
            let (item_ix, offset) = state::place_at(height, row, f32::from(inset));
            list.scroll_to(ListOffset {
                item_ix,
                offset_in_item: px(offset),
            });
            list.remeasure_items(item_ix..item_ix + 1);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .size_full()
}

fn redraw_next_frame(state: &Entity<DiffState>, window: &Window) {
    let state = state.downgrade();
    window.on_next_frame(move |_, cx| {
        let _ = state.update(cx, |_, cx| cx.notify());
    });
}

fn body_focused(state: &DiffState, window: &Window, cx: &mut Context<DiffState>) -> bool {
    if state.focus_handle(cx).is_focused(window) {
        true
    } else {
        cx.propagate();
        false
    }
}

struct CodePresentation {
    files: Rc<Vec<DiffFile>>,
    scopes: Rc<Vec<Option<DiffFileScope>>>,
    flash: Option<(usize, DiffSide, usize, f32)>,
    fold_scope_names: bool,
    presentations: Rc<Vec<Option<Arc<FilePresentation>>>>,
    resolved_styles: ResolvedStylesList,
    mode: DiffMode,
    column_width: Pixels,
    modified_width: Pixels,
    split_offset: Option<Pixels>,
    font_size: Pixels,
    row_height: Pixels,
    gutter_width: Pixels,
    text_color: Hsla,
    number_color: Hsla,
    expansion_lines: usize,
    line_number: bool,
    syntax_highlight: bool,
    header_visible: bool,
    hover_highlight: DiffHoverHighlight,
    change_indicator: DiffChangeIndicator,
    change_background: bool,
    soft_wrap: bool,
    header_content: Option<FileRenderer>,
    annotations: DiffAnnotations,
    annotation_content: Option<AnnotationRenderer>,
    decorations: DiffDecorations,
    span_highlights: DiffSpanHighlights,
    gutter_markers: DiffGutterMarkers,
    gutter_marker_content: Option<MarkerRenderer>,
    on_line_hover: Option<HoverHandler>,
    selected: Option<SelectedLines>,
    selected_source: Option<(usize, DiffSide, Range<usize>)>,
    geometry: Rc<RefCell<SelectionGeometry>>,
    state: Entity<DiffState>,
}

impl CodePresentation {
    fn position(&self, file: usize, side: DiffSide, ix: usize) -> DiffLinePosition {
        let document = &self.files[file];
        DiffLinePosition::new(
            document.path().clone(),
            side,
            document.line_number(side, ix),
        )
    }

    fn is_selected(&self, file: usize, side: DiffSide, ix: usize) -> bool {
        self.selected
            .as_ref()
            .is_some_and(|selected| selected.contains(&self.files, file, side, ix))
    }
}

pub(crate) fn scoped_id(prefix: &'static str, file: usize, ix: usize) -> ElementId {
    ElementId::NamedInteger(prefix.into(), ((file as u64) << 32) | (ix as u32 as u64))
}

pub(crate) fn composite_over(base: Hsla, overlay: Hsla) -> Hsla {
    if overlay.a >= 1.0 {
        return overlay;
    }
    if overlay.a <= 0.0 {
        return base;
    }
    if base.a >= 1.0 {
        return base.blend(overlay);
    }
    let a = base.a + overlay.a * (1.0 - base.a);
    if a <= 0.0 {
        return overlay;
    }
    let b = Rgba::from(base);
    let o = Rgba::from(overlay);
    let k = (1.0 - o.a) * b.a;
    Hsla::from(Rgba {
        r: (b.r * k + o.r * o.a) / a,
        g: (b.g * k + o.g * o.a) / a,
        b: (b.b * k + o.b * o.a) / a,
        a,
    })
}

fn contrast(a: Hsla, b: Hsla) -> f32 {
    let linear = |channel: f32| {
        if channel <= 0.04045 {
            channel / 12.92
        } else {
            ((channel + 0.055) / 1.055).powf(2.4)
        }
    };
    let luminance = |color: Hsla| {
        let Rgba { r, g, b, .. } = Rgba::from(color);
        0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn is_legible_number(color: Hsla, background: Hsla) -> bool {
    contrast(composite_over(background, color), background) >= MIN_NUMBER_CONTRAST
}

fn legible_number(color: Hsla, background: Hsla, cx: &App) -> Hsla {
    if is_legible_number(color, background) {
        color
    } else {
        cx.theme().muted_foreground
    }
}

fn code_width(width: Pixels, reserved: Pixels, mode: DiffMode) -> Pixels {
    let columns = if mode == DiffMode::Split { 2. } else { 1. };
    (width + reserved) * columns
}

fn measure_char_width(
    font_size: Pixels,
    family: &SharedString,
    window: &mut Window,
    cx: &App,
) -> Pixels {
    let font = gpui::Font {
        family: family.clone(),
        ..Default::default()
    };
    window
        .text_system()
        .shape_line(
            SharedString::new_static("0"),
            font_size,
            &[TextRun {
                len: 1,
                font,
                color: cx.theme().foreground,
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        )
        .width
}

fn measure_code_width(
    files: &[DiffFile],
    font_size: Pixels,
    family: &SharedString,
    reserved: Pixels,
    mode: DiffMode,
    window: &mut Window,
    cx: &App,
) -> Pixels {
    const CANDIDATES: usize = 8;
    let mut candidates: Vec<(usize, &SharedString)> = Vec::with_capacity(CANDIDATES + 1);
    for file in files {
        for side in [DiffSide::Original, DiffSide::Modified] {
            for line in file.lines(side) {
                let cells = unicode_width::UnicodeWidthStr::width(line.display().as_str());
                if candidates.len() == CANDIDATES
                    && candidates
                        .last()
                        .is_some_and(|(widest, _)| *widest >= cells)
                {
                    continue;
                }
                let ix = candidates.partition_point(|(widest, _)| *widest >= cells);
                candidates.insert(ix, (cells, line.display()));
                candidates.truncate(CANDIDATES);
            }
        }
    }
    let font = gpui::Font {
        family: family.clone(),
        ..Default::default()
    };
    let width = candidates
        .into_iter()
        .map(|(_, text)| {
            window
                .text_system()
                .shape_line(
                    text.clone(),
                    font_size,
                    &[TextRun {
                        len: text.len(),
                        font: font.clone(),
                        color: cx.theme().foreground,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                )
                .width
        })
        .fold(px(0.), Pixels::max);
    code_width(width, reserved, mode)
}

fn render_row(
    row: &DisplayRow,
    code: Rc<CodePresentation>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    match row {
        DisplayRow::File(file) => render_file_header(*file as usize, &code, window, cx),
        DisplayRow::Notice(file) => render_notice(&code.files[*file as usize], cx),
        DisplayRow::Hunk { file, hunk } => {
            render_hunk_separator(*file as usize, *hunk as usize, &code, cx)
        }
        DisplayRow::Fold { .. } => render_fold(
            row.file(),
            row.fold_pairs().unwrap_or_default(),
            row.fold_lines(),
            &code,
            cx,
        ),
        DisplayRow::Code { change, .. } => {
            let file = row.file();
            let original = row.original();
            let modified = row.modified();
            if code.mode == DiffMode::Split {
                render_split_row(file, original, modified, *change, &code, window, cx)
            } else {
                let (side, ix) = match (original, modified) {
                    (_, Some(modified)) => (DiffSide::Modified, modified),
                    (Some(original), None) => (DiffSide::Original, original),
                    (None, None) => unreachable!("a code row shows at least one side"),
                };
                render_unified_cell(
                    file,
                    side,
                    ix,
                    (original, modified),
                    *change,
                    &code,
                    window,
                    cx,
                )
            }
        }
    }
}

fn render_hunk_separator(
    file: usize,
    hunk: usize,
    code: &CodePresentation,
    cx: &App,
) -> AnyElement {
    let hunks = code.files[file].hunks();
    h_flex()
        .w_full()
        .h_6()
        .px_3()
        .bg(cx.theme().muted.opacity(0.35))
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(hunks[hunk].label().clone())
        .into_any_element()
}

fn render_fold(
    file: usize,
    pairs: Range<usize>,
    hidden_lines: usize,
    code: &CodePresentation,
    cx: &App,
) -> AnyElement {
    let document = &code.files[file];
    let hunk = document
        .hunks()
        .iter()
        .find(|hunk| hunk.pairs().contains(&pairs.start))
        .map_or(0..document.pairs().len(), |hunk| hunk.pairs());
    let lines = code.expansion_lines;
    let partial = pairs.len() > lines;
    let show_down = partial && (pairs.start > hunk.start || pairs.end == hunk.end);
    let show_up = partial && pairs.end < hunk.end;
    let scope = code.scopes.get(file).and_then(Option::as_ref);
    let hidden_runs = scope.map_or(0, |scope| {
        scope.count_hidden_runs_in(document, pairs.clone())
    });
    let s = strings();
    let count_label = if hidden_runs > 0 {
        let base = s.diff_hidden_lines(hidden_lines);
        let extra = match scope.map(DiffFileScope::hidden_kind) {
            Some(DiffScopeKind::OtherGroup) => s.diff_hidden_outside_group(hidden_runs),
            Some(DiffScopeKind::Viewed) => s.diff_hidden_viewed(hidden_runs),
            Some(DiffScopeKind::Mixed) | None => s.diff_hidden_other_changes(hidden_runs),
        };
        format!("{base} · {extra}")
    } else {
        s.diff_unchanged_lines(hidden_lines)
    };
    let enclosing = code
        .presentations
        .get(file)
        .filter(|_| code.fold_scope_names)
        .and_then(Option::as_ref)
        .and_then(|presentation| {
            let (side, found) = presentation.fold_scope(document, pairs.clone(), hunk.clone())?;
            let target_pair = document.line_pair(side, found.start_line)?;
            let header_pair = document.line_pair(side, found.header_line)?;
            let line_num = document.line_number(side, found.header_line);
            Some((
                found.header.clone(),
                side,
                target_pair,
                header_pair,
                line_num,
            ))
        });
    let expand = |id: ElementId, expansion: FoldExpansion| {
        let state = code.state.clone();
        let pairs = pairs.clone();
        Button::new(id)
            .ghost()
            .xsmall()
            .w_auto()
            .text_color(cx.theme().muted_foreground)
            .on_click(move |_, _, cx| {
                state.update(cx, |state, cx| {
                    state.expand_fold(file, pairs.clone(), expansion, cx)
                })
            })
    };
    let mut row = h_flex()
        .w_full()
        .h_6()
        .px_2()
        .gap_1()
        .items_center()
        .overflow_hidden()
        .bg(cx.theme().muted.opacity(0.35))
        .when(show_down, |this| {
            let tip = s.diff_expand_below(lines);
            this.child(
                expand(
                    scoped_id("expand-down", file, pairs.start),
                    FoldExpansion::Down,
                )
                .icon(IconName::ArrowDown)
                .tooltip(tip.clone())
                .accessibility_label(tip),
            )
        })
        .when(show_up, |this| {
            let tip = s.diff_expand_above(lines);
            this.child(
                expand(scoped_id("expand-up", file, pairs.start), FoldExpansion::Up)
                    .icon(IconName::ArrowUp)
                    .tooltip(tip.clone())
                    .accessibility_label(tip),
            )
        });
    let tip = if hidden_runs > 0 {
        s.diff_expand_hidden_lines(hidden_lines)
    } else {
        s.diff_expand_lines(hidden_lines)
    };
    row = row.child(
        expand(scoped_id("expand", file, pairs.start), FoldExpansion::All)
            .icon(IconName::ChevronsUpDown)
            .tooltip(tip.clone())
            .accessibility_label(tip),
    );
    row = row.child(
        div()
            .flex_shrink_0()
            .px_1()
            .text_xs()
            .text_color(cx.theme().muted_foreground)
            .child(count_label),
    );
    if let Some((header, side, target_pair, header_pair, line_num)) = enclosing {
        let state = code.state.clone();
        let fold_pairs = pairs.clone();
        let tip_text = if pairs.contains(&target_pair) {
            s.diff_enclosing_reveal(line_num)
        } else {
            s.diff_enclosing_jump(line_num)
        };
        let tip = SharedString::from(tip_text.clone());
        row = row
            .child(
                div()
                    .flex_shrink_0()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground.opacity(0.6))
                    .child("·"),
            )
            .child(
                div().flex_1().min_w_0().flex().items_center().child(
                    div()
                        .id(scoped_id("fold-scope", file, pairs.start))
                        .max_w_full()
                        .truncate()
                        .px_1()
                        .cursor_pointer()
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .hover(|this| this.text_color(cx.theme().foreground))
                        .role(gpui::accesskit::Role::Button)
                        .aria_label(format!("{header} ({tip_text})"))
                        .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
                        .on_click(move |_, _, cx| {
                            state.update(cx, |state, cx| {
                                state.reveal_enclosing_header(
                                    file,
                                    fold_pairs.clone(),
                                    side,
                                    target_pair,
                                    header_pair,
                                    cx,
                                )
                            })
                        })
                        .child(header),
                ),
            );
    }
    row.into_any_element()
}

fn render_file_header(
    file: usize,
    code: &CodePresentation,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let document = &code.files[file];
    let file_ann_ixs = if code.annotation_content.is_some() && !code.annotations.is_empty() {
        code.annotations.file_indices(document.path())
    } else {
        &[]
    };
    if !code.header_visible {
        if file_ann_ixs.is_empty() {
            return div().into_any_element();
        }
        return div()
            .children(annotation_elements(file_ann_ixs, code, None, window, cx))
            .into_any_element();
    }
    let foreground = cx.theme().muted_foreground;
    let border = cx.theme().border;
    let collapsed = code.state.read(cx).is_file_collapsed(document.path());
    let s = strings();
    let content = if let Some(render) = &code.header_content {
        render(document, window, cx)
    } else {
        let name: SharedString = match (document.original_path(), document.modified_path()) {
            (Some(old), Some(new)) if old != new => format!("{old} → {new}").into(),
            _ => document.path().clone(),
        };
        let status = match document.status() {
            DiffFileStatus::Added => Some(s.diff_added_file.clone()),
            DiffFileStatus::Deleted => Some(s.diff_deleted_file.clone()),
            DiffFileStatus::Renamed => Some(s.diff_renamed_file.clone()),
            DiffFileStatus::Copied => Some(s.diff_copied_file.clone()),
            DiffFileStatus::Modified => None,
        };
        h_flex()
            .w_full()
            .min_w_0()
            .gap_2()
            .child(
                h_flex()
                    .min_w_0()
                    .flex_1()
                    .gap_2()
                    .child(div().min_w_0().truncate().font_medium().child(name)),
            )
            .child(div().text_xs().text_color(foreground).child(format!(
                "+{} −{}",
                document.additions(),
                document.deletions()
            )))
            .when_some(status, |this, status| {
                this.child(div().text_xs().text_color(foreground).child(status))
            })
            .into_any_element()
    };
    let state = code.state.clone();
    let name = document.path().clone();
    let scrolled = code.state.read(cx);
    let pin = -scrolled.horizontal_scroll().offset().x;
    let viewport = scrolled.viewport().width;
    v_flex()
        .id(("file-header", file))
        .map(|this| {
            if viewport > px(0.) {
                this.w(viewport).ml(pin)
            } else {
                this.w_full()
            }
        })
        .when(file > 0, |this| this.border_t_1())
        .border_b_1()
        .border_color(border)
        .child(
            h_flex()
                .w_full()
                .min_w_0()
                .pl_1()
                .pr(px(SCROLLBAR_TRACK_WIDTH))
                .py_1()
                .gap_1()
                .child(
                    Button::new(("collapse-file", file))
                        .ghost()
                        .xsmall()
                        .icon(if collapsed {
                            IconName::ChevronRight
                        } else {
                            IconName::ChevronDown
                        })
                        .accessibility_label(if collapsed {
                            s.diff_expand_file(name.as_str())
                        } else {
                            s.diff_collapse_file(name.as_str())
                        })
                        .on_click(move |_, _, cx| {
                            state.update(cx, |state, cx| state.toggle_file_collapsed(file, cx))
                        }),
                )
                .child(div().flex_1().min_w_0().child(content)),
        )
        .when(!file_ann_ixs.is_empty(), |this| {
            this.children(annotation_elements(file_ann_ixs, code, None, window, cx))
        })
        .into_any_element()
}

fn render_notice(file: &DiffFile, cx: &App) -> AnyElement {
    let s = strings();
    let message = if !file.has_changes() {
        s.diff_no_changes.clone()
    } else if file.is_binary() {
        s.diff_binary_changes.clone()
    } else if !file.extended_headers().is_empty() {
        s.diff_no_text_changes.clone()
    } else {
        s.diff_empty_file.clone()
    };
    v_flex()
        .w_full()
        .px_3()
        .py_2()
        .gap_1()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .children(
            file.extended_headers()
                .iter()
                .cloned()
                .map(|line| div().child(line)),
        )
        .child(div().text_sm().child(message))
        .into_any_element()
}

fn render_gutter(
    file: usize,
    side: DiffSide,
    ix: Option<usize>,
    color: Hsla,
    code: &CodePresentation,
    s: &Strings,
    cx: &App,
) -> AnyElement {
    let hover = matches!(
        code.hover_highlight,
        DiffHoverHighlight::LineNumber | DiffHoverHighlight::Both
    );
    div()
        .id(if side == DiffSide::Original {
            "old-gutter"
        } else {
            "new-gutter"
        })
        .flex_shrink_0()
        .w(code.gutter_width)
        .pr_1()
        .when(hover, |this| {
            this.hover(|this| this.bg(cx.theme().list_hover))
        })
        .when_some(ix, |this, ix| {
            let position = code.position(file, side, ix);
            let down = code.state.clone();
            let moved = code.state.clone();
            let dragged = position.clone();
            this.child(
                div()
                    .id(scoped_id("line", file, ix))
                    .w_full()
                    .h(code.row_height)
                    .px_1()
                    .flex()
                    .items_center()
                    .justify_end()
                    .text_size(code.font_size)
                    .text_color(color)
                    .hover(|this| this.text_color(cx.theme().foreground))
                    .role(gpui::accesskit::Role::Button)
                    .aria_label(s.diff_select_line(side_label(s, side), position.line()))
                    .child(position.line().to_string())
                    .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                        down.update(cx, |state, cx| {
                            state.begin_line_selection(
                                position.clone(),
                                event.modifiers.shift,
                                window,
                                cx,
                            )
                        })
                    })
                    .on_mouse_move(move |event, _, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            moved.update(cx, |state, cx| {
                                state.drag_line_selection(dragged.clone(), cx)
                            })
                        }
                    }),
            )
        })
        .into_any_element()
}

fn side_label(s: &Strings, side: DiffSide) -> &str {
    if side == DiffSide::Original {
        s.diff_original.as_str()
    } else {
        s.diff_modified.as_str()
    }
}

fn side_id(side: DiffSide) -> &'static str {
    if side == DiffSide::Original {
        "old"
    } else {
        "new"
    }
}

fn row_id_prefix(side: DiffSide) -> &'static str {
    if side == DiffSide::Original {
        "old-row"
    } else {
        "new-row"
    }
}

fn render_split_row(
    file: usize,
    original: Option<usize>,
    modified: Option<usize>,
    change: RowChange,
    code: &CodePresentation,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let cell_extras = |side: DiffSide,
                       ix: Option<usize>,
                       other_ix: Option<usize>|
     -> (Option<AnyElement>, &[usize]) {
        let Some(ix) = ix else {
            return (None, &[]);
        };
        let ending = line_ending_notice(file, side, ix, other_ix, change.is_changed(), code, cx);
        let ann_ixs = if code.annotation_content.is_some() && !code.annotations.is_empty() {
            code.annotations
                .line_indices(&code.position(file, side, ix))
        } else {
            &[]
        };
        (ending, ann_ixs)
    };
    let (orig_ending, orig_anns) = cell_extras(DiffSide::Original, original, modified);
    let (mod_ending, mod_anns) = cell_extras(DiffSide::Modified, modified, original);
    let row_has_extras = orig_ending.is_some()
        || !orig_anns.is_empty()
        || mod_ending.is_some()
        || !mod_anns.is_empty();
    h_flex()
        .items_stretch()
        .w_full()
        .when_some(code.split_offset, |this, offset| {
            this.relative().left(offset)
        })
        .child(render_cell(
            file,
            DiffSide::Original,
            original,
            change,
            orig_ending,
            orig_anns,
            row_has_extras,
            code,
            window,
            cx,
        ))
        .child(render_cell(
            file,
            DiffSide::Modified,
            modified,
            change,
            mod_ending,
            mod_anns,
            row_has_extras,
            code,
            window,
            cx,
        ))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_cell(
    file: usize,
    side: DiffSide,
    ix: Option<usize>,
    change: RowChange,
    ending: Option<AnyElement>,
    ann_ixs: &[usize],
    row_has_extras: bool,
    code: &CodePresentation,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let width = if side == DiffSide::Original {
        code.column_width
    } else {
        code.modified_width
    };
    let Some(ix) = ix else {
        return v_flex()
            .w(width)
            .min_w_0()
            .flex_shrink_0()
            .when(side == DiffSide::Original, |this| {
                this.border_r_1().border_color(cx.theme().border)
            })
            .child(div().h(code.row_height))
            .into_any_element();
    };
    let gutters = [Some((side, Some(ix))), None];
    if !row_has_extras {
        return code_line(
            file,
            side,
            ix,
            change,
            code,
            gutters,
            Some((width, side == DiffSide::Original)),
            window,
            cx,
        );
    }
    v_flex()
        .id(scoped_id(side_id(side), file, ix))
        .w(width)
        .min_w_0()
        .flex_shrink_0()
        .when(side == DiffSide::Original, |this| {
            this.border_r_1().border_color(cx.theme().border)
        })
        .child(code_line(
            file, side, ix, change, code, gutters, None, window, cx,
        ))
        .children(ending)
        .when(!ann_ixs.is_empty(), |this| {
            this.children(annotation_elements(ann_ixs, code, None, window, cx))
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn render_unified_cell(
    file: usize,
    side: DiffSide,
    ix: usize,
    pair: (Option<usize>, Option<usize>),
    change: RowChange,
    code: &CodePresentation,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let (original, modified) = pair;
    let counterpart = code.files[file].lines(side)[ix].counterpart();
    let other_ix = if side == DiffSide::Original {
        modified
    } else {
        original
    };
    let ending = line_ending_notice(file, side, ix, counterpart, change.is_changed(), code, cx);
    let (ann_ixs, other_ann_ixs) =
        if code.annotation_content.is_some() && !code.annotations.is_empty() {
            let primary = code
                .annotations
                .line_indices(&code.position(file, side, ix));
            let secondary = if !change.is_changed()
                && let Some(other_ix) = other_ix
            {
                code.annotations
                    .line_indices(&code.position(file, side.other(), other_ix))
            } else {
                &[]
            };
            (primary, secondary)
        } else {
            (&[][..], &[][..])
        };
    let gutters = [
        Some((DiffSide::Original, original)),
        Some((DiffSide::Modified, modified)),
    ];
    if ending.is_none() && ann_ixs.is_empty() && other_ann_ixs.is_empty() {
        return code_line(
            file,
            side,
            ix,
            change,
            code,
            gutters,
            Some((code.column_width, false)),
            window,
            cx,
        );
    }
    let placement = CardPlacement::resolve(code, cx);
    v_flex()
        .w(code.column_width)
        .id(scoped_id(side_id(side), file, ix))
        .child(code_line(
            file, side, ix, change, code, gutters, None, window, cx,
        ))
        .children(ending)
        .when(!ann_ixs.is_empty(), |this| {
            this.children(annotation_elements(ann_ixs, code, placement, window, cx))
        })
        .when(!other_ann_ixs.is_empty(), |this| {
            this.children(annotation_elements(
                other_ann_ixs,
                code,
                placement,
                window,
                cx,
            ))
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn line_highlights(
    file: usize,
    side: DiffSide,
    ix: usize,
    change: RowChange,
    selected: bool,
    selected_text_range: Option<Range<usize>>,
    status: Hsla,
    code: &CodePresentation,
    cx: &App,
) -> (Vec<(Range<usize>, HighlightStyle)>, bool) {
    let line = &code.files[file].lines(side)[ix];
    let presentation = code.presentations.get(file).and_then(Option::as_ref);
    let mut highlights = match (
        presentation,
        code.resolved_styles.get(file).and_then(Option::as_ref),
    ) {
        (Some(presentation), Some(resolved)) if code.syntax_highlight => {
            presentation.syntax_highlights_resolved(line, side, ix, resolved)
        }
        _ => Vec::new(),
    };
    let mut only_syntax = true;
    if change.is_changed()
        && let Some(presentation) = presentation
    {
        let mut inline = presentation.inline_changes(line, side, ix).peekable();
        if inline.peek().is_some() {
            only_syntax = false;
            let inline_bg = if change.is_active() {
                status.opacity(0.3)
            } else {
                cx.theme().muted_foreground.opacity(0.16)
            };
            let inline_style = HighlightStyle {
                background_color: Some(inline_bg),
                ..Default::default()
            };
            highlights.extend(inline.map(|range| (range, inline_style)));
        }
    }
    if selected {
        only_syntax = false;
        highlights.push((
            0..line.display().len(),
            HighlightStyle {
                background_color: Some(cx.theme().selection),
                ..Default::default()
            },
        ));
    }
    if !code.span_highlights.is_empty()
        && let Some(spans) = code.span_highlights.at(&code.position(file, side, ix))
    {
        for span in spans {
            let range = line.display_range(span.span());
            if range.is_empty() {
                continue;
            }
            only_syntax = false;
            highlights.push((
                range,
                HighlightStyle {
                    background_color: Some(
                        span.background()
                            .unwrap_or_else(|| cx.theme().warning.opacity(0.5)),
                    ),
                    color: span.foreground(),
                    underline: span.is_underlined().then(|| gpui::UnderlineStyle {
                        thickness: px(1.),
                        color: span.foreground(),
                        wavy: false,
                    }),
                    ..Default::default()
                },
            ));
        }
    }
    if let Some(range) = selected_text_range {
        only_syntax = false;
        highlights.push((
            range,
            HighlightStyle {
                background_color: Some(cx.theme().selection),
                ..Default::default()
            },
        ));
    }
    (highlights, only_syntax)
}

fn muted_reason(
    file: usize,
    side: DiffSide,
    ix: usize,
    code: &CodePresentation,
    s: &Strings,
) -> Option<SharedString> {
    let scope = code.scopes.get(file).and_then(Option::as_ref)?;
    let document = &code.files[file];
    if let Some(pair_ix) = document.line_pair(side, ix)
        && let Some(run_ix) = document.pair_run(pair_ix)
        && let Some(label) = scope.run_label(run_ix)
    {
        return Some(label.clone());
    }
    Some(match scope.hidden_kind() {
        DiffScopeKind::Viewed => s.diff_muted_viewed.clone(),
        DiffScopeKind::OtherGroup | DiffScopeKind::Mixed => s.diff_muted_other_group.clone(),
    })
}

#[allow(clippy::too_many_arguments)]
fn code_line(
    file: usize,
    side: DiffSide,
    ix: usize,
    change: RowChange,
    code: &CodePresentation,
    gutters: [Option<(DiffSide, Option<usize>)>; 2],
    cell_layout: Option<(Pixels, bool)>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let changed = change.is_changed();
    let document = &code.files[file];
    let line = &document.lines(side)[ix];
    let status = if side == DiffSide::Original {
        cx.theme().danger
    } else {
        cx.theme().success
    };
    let selected = code.is_selected(file, side, ix)
        || (code.mode == DiffMode::Unified
            && !changed
            && gutters
                .iter()
                .flatten()
                .any(|(side, ix)| ix.is_some_and(|ix| code.is_selected(file, *side, ix))));
    let (text_side, text_ix) = if code.mode == DiffMode::Unified
        && !changed
        && let Some((selected_file, selected_side, _)) = &code.selected_source
        && *selected_file == file
        && *selected_side != side
        && let Some(other_ix) = line.counterpart()
    {
        (*selected_side, other_ix)
    } else {
        (side, ix)
    };
    let source_line = &document.lines(text_side)[text_ix];
    let selected_text_range =
        code.selected_source
            .as_ref()
            .and_then(|(sel_file, sel_side, range)| {
                (*sel_file == file && *sel_side == text_side).then(|| {
                    let start = range.start.max(source_line.source().start);
                    let end = range.end.min(source_line.content_end());
                    (start < end).then(|| {
                        source_line.display_range(
                            start - source_line.source().start..end - source_line.source().start,
                        )
                    })
                })?
            });
    let (highlights, only_syntax) = line_highlights(
        file,
        side,
        ix,
        change,
        selected,
        selected_text_range,
        status,
        code,
        cx,
    );
    let unified_counterpart = (code.mode == DiffMode::Unified && !changed)
        .then(|| source_line.counterpart())
        .flatten();
    let display_len = source_line.display().len();
    let split_offset = code.split_offset.filter(|_| code.mode == DiffMode::Split);
    let text = if code.soft_wrap {
        div().w_full().child(CodeText::new(
            ("code", 0usize).into(),
            document.clone(),
            file,
            text_side,
            text_ix,
            unified_counterpart,
            0..display_len,
            true,
            only_syntax,
            highlights,
            code.geometry.clone(),
        ))
    } else {
        let mut ranges = source_line.chunk_ranges();
        let first = ranges.next();
        let second = ranges.next();
        if second.is_none() {
            let range = first.unwrap_or(0..0);
            div().flex().flex_row().flex_shrink_0().child(CodeText::new(
                ("code", 0usize).into(),
                document.clone(),
                file,
                text_side,
                text_ix,
                unified_counterpart,
                range,
                true,
                only_syntax,
                highlights,
                code.geometry.clone(),
            ))
        } else {
            let all_ranges = first.into_iter().chain(second).chain(ranges);
            div()
                .flex()
                .flex_row()
                .flex_shrink_0()
                .children(all_ranges.enumerate().map(|(chunk_ix, range)| {
                    CodeText::new(
                        ("code", chunk_ix).into(),
                        document.clone(),
                        file,
                        text_side,
                        text_ix,
                        unified_counterpart,
                        range,
                        false,
                        only_syntax,
                        highlights.clone(),
                        code.geometry.clone(),
                    )
                }))
        }
    };
    let s = strings();
    let muted_tip = (change == RowChange::Muted)
        .then(|| muted_reason(file, side, ix, code, s))
        .flatten();
    let on_edge = code.change_indicator == DiffChangeIndicator::Edge;
    let indicator_color = match change {
        RowChange::Changed => status,
        RowChange::Muted if on_edge => cx.theme().muted_foreground.opacity(0.4),
        RowChange::Muted => cx.theme().muted_foreground.opacity(0.75),
        RowChange::Unchanged => cx.theme().muted_foreground,
    };
    let slot_width = code.change_indicator.slot_width(window.rem_size());
    let slot = div().w(slot_width).flex_shrink_0();
    let indicator = match code.change_indicator {
        DiffChangeIndicator::Signs => {
            slot.text_color(indicator_color)
                .child(match (changed, side) {
                    (false, _) => " ",
                    (true, DiffSide::Original) => "−",
                    (true, DiffSide::Modified) => "+",
                })
        }
        DiffChangeIndicator::Bars => slot.h_full().when(changed, |this| {
            this.child(div().w(px(3.)).h_full().bg(indicator_color))
        }),
        DiffChangeIndicator::Edge => slot
            .absolute()
            .left_0()
            .top_0()
            .bottom_0()
            .when(changed, |this| {
                this.child(div().w_1().h_full().bg(indicator_color))
            }),
        DiffChangeIndicator::None => slot,
    };
    let indicator = match muted_tip {
        Some(tip) if code.change_indicator != DiffChangeIndicator::None => indicator
            .id(scoped_id(
                if side == DiffSide::Original {
                    "old-indicator"
                } else {
                    "new-indicator"
                },
                file,
                ix,
            ))
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .into_any_element(),
        _ => indicator.into_any_element(),
    };
    let hover_line = matches!(
        code.hover_highlight,
        DiffHoverHighlight::Line | DiffHoverHighlight::Both
    );
    let decoration = if !selected && !code.decorations.is_empty() {
        let path = document.path();
        gutters
            .iter()
            .flatten()
            .filter_map(|(g_side, g_ix)| {
                g_ix.and_then(|g_ix| {
                    code.decorations
                        .at(path, *g_side, document.line_number(*g_side, g_ix))
                })
            })
            .next()
            .map(|decoration| {
                decoration
                    .background()
                    .unwrap_or_else(|| cx.theme().warning.opacity(0.2))
            })
    } else {
        None
    };
    let base_bg = match change {
        RowChange::Changed if code.change_background => Some(status.opacity(0.12)),
        RowChange::Muted if code.change_background => Some(cx.theme().muted.opacity(0.45)),
        _ => None,
    };
    let row_bg = if selected {
        Some(cx.theme().selection)
    } else {
        match (base_bg, decoration) {
            (Some(base), Some(overlay)) => Some(composite_over(base, overlay)),
            (None, Some(overlay)) => Some(overlay),
            (Some(base), None) => Some(base),
            (None, None) => None,
        }
    };
    let number_color = if change.is_active() && code.change_background {
        status
    } else {
        code.number_color
    };
    let number_color = row_bg.map_or(number_color, |bg| {
        legible_number(number_color, composite_over(cx.theme().background, bg), cx)
    });
    let flash = code
        .flash
        .filter(|&(flash_file, flash_side, flash_ix, _)| {
            flash_file == file
                && if flash_side == side {
                    flash_ix == ix
                } else {
                    !changed && line.counterpart() == Some(flash_ix)
                }
        })
        .map(|(.., alpha)| cx.theme().info.opacity(FLASH_OPACITY * alpha));
    let row_bg = match (row_bg, flash) {
        (Some(base), Some(flash)) => Some(composite_over(base, flash)),
        (None, flash) => flash,
        (base, None) => base,
    };
    let has_markers = !code.gutter_markers.is_empty() && code.gutter_marker_content.is_some();
    let marker_lane = if has_markers {
        let render = code.gutter_marker_content.as_ref().unwrap();
        let marker = gutters.iter().flatten().find_map(|(g_side, g_ix)| {
            g_ix.and_then(|g_ix| code.gutter_markers.at(&code.position(file, *g_side, g_ix)))
        });
        Some(if let Some(marker) = marker {
            div()
                .id(scoped_id("marker-lane", file, ix))
                .flex_shrink_0()
                .size(code.row_height)
                .flex()
                .items_center()
                .justify_center()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(render(marker, window, cx))
                .into_any_element()
        } else {
            div().flex_shrink_0().w(code.row_height).into_any_element()
        })
    } else {
        None
    };
    let source = div()
        .id("source")
        .map(|this| {
            if code.soft_wrap {
                this.flex_1().min_w_0()
            } else {
                this.flex_shrink_0()
            }
        })
        .when_some(split_offset, |this, offset| this.relative().left(-offset))
        .text_color(code.text_color)
        .role(gpui::accesskit::Role::Label)
        .aria_label(source_line.text().clone())
        .aria_description({
            let side_text = side_label(s, text_side);
            let line_num = source_line.line_number();
            if changed {
                if side == DiffSide::Original {
                    s.diff_removed_line(side_text, line_num)
                } else {
                    s.diff_added_line(side_text, line_num)
                }
            } else {
                s.diff_source_line(side_text, line_num)
            }
        })
        .child(text);
    h_flex()
        .id(scoped_id(row_id_prefix(side), file, ix))
        .map(|this| match cell_layout {
            Some((width, border_right)) => this
                .w(width)
                .min_w_0()
                .flex_shrink_0()
                .when(border_right, |this| {
                    this.border_r_1().border_color(cx.theme().border)
                }),
            None => this.w_full(),
        })
        .px_2()
        .map(|this| {
            if code.soft_wrap {
                this.min_h(code.row_height)
                    .items_start()
                    .whitespace_normal()
            } else {
                this.h(code.row_height).whitespace_nowrap()
            }
        })
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(code.font_size)
        .line_height(code.row_height)
        .when_some(row_bg, |this, bg| this.bg(bg))
        .when(hover_line && !selected, |this| {
            this.hover(|this| this.bg(cx.theme().list_hover))
        })
        .when_some(code.on_line_hover.clone(), |this, handler| {
            let position = code.position(file, text_side, text_ix);
            this.on_hover(move |hovered, window, cx| {
                handler(hovered.then_some(&position), window, cx)
            })
        })
        .when(code.line_number, |this| {
            this.children(
                gutters
                    .into_iter()
                    .flatten()
                    .map(|(side, ix)| render_gutter(file, side, ix, number_color, code, s, cx)),
            )
        })
        .children(marker_lane)
        .when(on_edge, |this| {
            this.relative().child(div().w(slot_width).flex_shrink_0())
        })
        .child(indicator)
        .map(|this| {
            if split_offset.is_some() {
                this.child(
                    div()
                        .flex()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(source),
                )
            } else {
                this.child(source)
            }
        })
        .into_any_element()
}

fn line_ending_notice(
    file: usize,
    side: DiffSide,
    ix: usize,
    other_ix: Option<usize>,
    changed: bool,
    code: &CodePresentation,
    cx: &App,
) -> Option<AnyElement> {
    let document = &code.files[file];
    let line = &document.lines(side)[ix];
    let ending = &document.source(side)[line.content_end()..line.source().end];
    let ending_only = changed && has_line_ending_change(document, side, ix, other_ix);
    if ending.is_empty() || ending_only {
        let label: SharedString = if ending.is_empty() {
            strings().diff_no_newline.clone()
        } else {
            format!("\\ {}", if ending == "\r\n" { "CRLF" } else { "LF" }).into()
        };
        Some(
            div()
                .h_6()
                .px_3()
                .text_xs()
                .text_color(cx.theme().muted_foreground)
                .child(label)
                .into_any_element(),
        )
    } else {
        None
    }
}

#[derive(Clone, Copy)]
struct CardPlacement {
    pin: Pixels,
    viewport: Pixels,
}

impl CardPlacement {
    fn resolve(code: &CodePresentation, cx: &App) -> Option<Self> {
        if code.mode != DiffMode::Unified || code.soft_wrap {
            return None;
        }
        let state = code.state.read(cx);
        let viewport = state.viewport().width;
        (viewport > px(0.)).then(|| Self {
            pin: -state.horizontal_scroll().offset().x,
            viewport,
        })
    }
}

fn annotation_elements(
    ixs: &[usize],
    code: &CodePresentation,
    placement: Option<CardPlacement>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<AnyElement> {
    let Some(render) = &code.annotation_content else {
        return Vec::new();
    };
    let items = code.annotations.items();
    ixs.iter()
        .map(|ix| {
            let annotation = &items[*ix];
            div()
                .id(annotation.id().clone())
                .map(|this| match placement {
                    Some(placement) => this.w(placement.viewport).ml(placement.pin),
                    None => this.w_full(),
                })
                .px_3()
                .py_3()
                .border_t_1()
                .border_b_1()
                .border_color(cx.theme().border)
                .bg(cx.theme().muted.opacity(0.18))
                .child(render(annotation, window, cx))
                .into_any_element()
        })
        .collect()
}

#[cfg(test)]
mod copy_tests;
#[cfg(test)]
mod decoration_tests;
#[cfg(test)]
mod frame_tests;
#[cfg(test)]
mod multi_click_tests;
#[cfg(test)]
mod newline_tests;
#[cfg(test)]
mod overview_tests;
#[cfg(test)]
mod parser_tests;
#[cfg(test)]
mod review_tests;
#[cfg(test)]
mod selection_tests;
#[cfg(test)]
mod tests;
