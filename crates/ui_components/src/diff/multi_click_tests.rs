use gpui::{
    AppContext as _, Bounds, Context, Entity, InteractiveElement as _, IntoElement, Modifiers,
    MouseButton, MouseDownEvent, MouseUpEvent, ParentElement as _, Pixels, Point, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, div, point, px, size,
};
use gpui_base::TextSelection;
use gpui_component::{Root, text::TextView};

use super::{
    Diff, DiffAnnotation, DiffAnnotations, DiffLinePosition, DiffSide, DiffState, document::fixture,
};

const CARD_HEAD: &str = "card-head";
const CARD_BODY: &str = "card-body";

struct Host {
    state: Entity<DiffState>,
    annotations: DiffAnnotations,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            Diff::new(&self.state)
                .size_full()
                .soft_wrap(true)
                .annotations(self.annotations.clone())
                .render_annotation(|_, _, _| {
                    div()
                        .w_full()
                        .child(
                            div()
                                .h(px(40.))
                                .w_full()
                                .debug_selector(|| CARD_HEAD.into()),
                        )
                        .child(
                            div()
                                .w_full()
                                .debug_selector(|| CARD_BODY.into())
                                .child(TextView::markdown("note", "remark").selectable(true)),
                        )
                }),
        )
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    width: Pixels,
    text: &str,
    annotations: DiffAnnotations,
) -> (Entity<DiffState>, &'a mut VisualTestContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        super::init(cx);
        cx.set_reduce_motion(true);
    });
    let file = fixture::document(None, Some(("a.txt", text)));
    let state = cx.new(|cx| DiffState::new([file], cx));
    let host = state.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|_| Host {
            state: host,
            annotations,
        });
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(width, px(400.)));
    for _ in 0..4 {
        draw(cx);
    }
    (state, cx)
}

fn line(line: usize) -> DiffLinePosition {
    DiffLinePosition::new("a.txt", DiffSide::Modified, line)
}

fn line_bounds(state: &Entity<DiffState>, ix: usize, cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.update(|_, cx| {
        let state = state.read(cx);
        let row = state.source_row(&line(ix)).expect("the line has a row");
        state
            .list()
            .bounds_for_item(row)
            .expect("the row is painted")
    })
}

fn click(cx: &mut VisualTestContext, position: Point<Pixels>, click_count: usize) {
    cx.simulate_event(MouseDownEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count,
        first_mouse: false,
    });
    cx.simulate_event(MouseUpEvent {
        position,
        button: MouseButton::Left,
        modifiers: Modifiers::default(),
        click_count,
    });
}

fn selected_after(cx: &mut VisualTestContext, position: Point<Pixels>, clicks: usize) -> String {
    cx.update(TextSelection::clear);
    draw(cx);
    for click_count in 1..=clicks {
        click(cx, position, click_count);
    }
    draw(cx);
    cx.update(TextSelection::selected_text)
}

fn selections_along(
    cx: &mut VisualTestContext,
    y: Pixels,
    width: Pixels,
    clicks: usize,
) -> Vec<String> {
    (0..)
        .map(|step| px(4. + step as f32 * 12.))
        .take_while(|x| *x < width)
        .map(|x| selected_after(cx, point(x, y), clicks))
        .collect()
}

#[gpui::test]
fn several_clicks_on_code_select_its_word_or_line(cx: &mut TestAppContext) {
    let (state, cx) = open(
        cx,
        px(600.),
        "alpha beta\nomega\n",
        DiffAnnotations::default(),
    );
    let y = line_bounds(&state, 1, cx).center().y;
    let words = selections_along(cx, y, px(600.), 2);
    assert!(words.iter().any(|text| text == "alpha"), "{words:?}");
    assert!(words.iter().any(|text| text == "beta"), "{words:?}");
    let lines = selections_along(cx, y, px(600.), 3);
    assert!(
        lines.iter().any(|text| text.trim_end() == "alpha beta"),
        "{lines:?}"
    );
}

#[gpui::test]
fn several_clicks_beside_the_code_select_nothing(cx: &mut TestAppContext) {
    let (state, cx) = open(
        cx,
        px(600.),
        "alpha beta\nomega\n",
        DiffAnnotations::default(),
    );
    let first = line_bounds(&state, 1, cx);
    let last = line_bounds(&state, 2, cx);
    let beside = [
        ("file header", point(px(300.), px(10.))),
        ("gutter edge", point(px(4.), first.center().y)),
        ("past the line end", point(px(560.), first.center().y)),
        ("below the file", point(px(300.), last.bottom() + px(60.))),
    ];
    for clicks in [2, 3] {
        for (place, position) in beside {
            if clicks == 3 && place == "past the line end" {
                continue;
            }
            assert_eq!(
                selected_after(cx, position, clicks),
                "",
                "{place}, {clicks} clicks"
            );
        }
    }
}

#[gpui::test]
fn a_double_click_beside_a_wrapped_lines_last_row_selects_nothing(cx: &mut TestAppContext) {
    let text = format!("{}end\n", "word ".repeat(30));
    let (state, cx) = open(cx, px(420.), &text, DiffAnnotations::default());
    let bounds = line_bounds(&state, 1, cx);
    assert!(bounds.size.height > px(40.), "the line wraps: {bounds:?}");
    let y = bounds.bottom() - px(6.);
    let words = selections_along(cx, y, px(420.), 2);
    assert!(words.iter().any(|text| text == "end"), "{words:?}");
    assert_eq!(selected_after(cx, point(px(400.), y), 2), "");
}

#[gpui::test]
fn a_double_click_in_a_comment_card_selects_only_the_comments_words(cx: &mut TestAppContext) {
    let annotations = DiffAnnotations::new([DiffAnnotation::line("note", line(1))]);
    let (_, cx) = open(cx, px(600.), "alpha beta\nomega\n", annotations);
    let head = cx.debug_bounds(CARD_HEAD).expect("the card is painted");
    let body = cx.debug_bounds(CARD_BODY).expect("the comment is painted");
    assert_eq!(selected_after(cx, head.center(), 2), "");
    let on_text = point(body.left() + px(6.), body.top() + px(8.));
    assert_eq!(selected_after(cx, on_text, 2), "remark");
}
