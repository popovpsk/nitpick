use std::{cell::Cell, ops::Range, rc::Rc};

use gpui::{
    AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, Pixels, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, canvas, div, point, px, size,
};
use gpui_base::ScrollbarHandle as _;
use gpui_component::{Root, Theme};

use super::{
    Diff, DiffAnnotation, DiffAnnotations, DiffFile, DiffLinePosition, DiffMode, DiffSide,
    DiffState, document::fixture, state::decode_key,
};

const INSET: f32 = 29.;

struct Host {
    state: Entity<DiffState>,
    soft_wrap: bool,
    inset: f32,
    card: DiffAnnotations,
    card_height: f32,
    card_asks: Rc<Cell<bool>>,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let height = px(self.card_height);
        let asks = self.card_asks.clone();
        div().size_full().child(
            Diff::new(&self.state)
                .size_full()
                .jump_inset(px(self.inset))
                .soft_wrap(self.soft_wrap)
                .annotations(self.card.clone())
                .render_annotation(move |_, _, _| {
                    let asks = asks.clone();
                    let ask_once = move |bounds, window: &mut Window, _: &mut _| {
                        if asks.take() {
                            window.request_autoscroll(bounds);
                        }
                    };
                    canvas(ask_once, |_, _, _, _| {}).h(height)
                }),
        )
    }
}

fn open(
    files: Vec<DiffFile>,
    mode: DiffMode,
    soft_wrap: bool,
    cx: &mut TestAppContext,
) -> (Entity<DiffState>, &mut VisualTestContext) {
    let (host, cx) = open_host(files, mode, soft_wrap, cx);
    (host.read_with(cx, |host, _| host.state.clone()), cx)
}

fn open_host(
    files: Vec<DiffFile>,
    mode: DiffMode,
    soft_wrap: bool,
    cx: &mut TestAppContext,
) -> (Entity<Host>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        super::init(cx);
        cx.set_reduce_motion(true);
    });
    let state = cx.new(|cx| {
        let mut state = DiffState::new(files, cx);
        state.set_mode(mode, cx);
        state
    });
    let host = cx.new(|_| Host {
        state,
        soft_wrap,
        inset: INSET,
        card: DiffAnnotations::default(),
        card_height: 30.,
        card_asks: Rc::default(),
    });
    let shown = host.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| Root::new(shown, window, cx));
    (host, cx)
}

fn run_frames(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    for _ in 0..8 {
        if cx.update(|window, cx| window.simulate_next_frame(cx)) == 0 {
            return;
        }
        cx.run_until_parked();
    }
    panic!("the diff keeps asking for frames");
}

fn row_bounds(state: &Entity<DiffState>, cx: &mut VisualTestContext) -> Vec<Bounds<Pixels>> {
    cx.update(|_, cx| {
        let state = state.read(cx);
        (0..state.list().item_count())
            .filter_map(|ix| state.list().bounds_for_item(ix))
            .collect()
    })
}

fn assert_final(state: &Entity<DiffState>, width: f32, cx: &mut VisualTestContext) {
    run_frames(cx);
    let shown = row_bounds(state, cx);
    assert!(!shown.is_empty());
    assert!(shown.iter().all(|row| row.size.width >= px(width)));
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
    assert_eq!(shown, row_bounds(state, cx));
}

fn check_widths(mode: DiffMode, soft_wrap: bool, cx: &mut TestAppContext) {
    let text = "one two three four five six seven eight nine ten\n".repeat(40);
    let file = fixture::document(None, Some(("a.txt", &text)));
    let (state, cx) = open(vec![file], mode, soft_wrap, cx);
    let width = cx.update(|window, _| f32::from(window.viewport_size().width));
    assert_final(&state, width, cx);
    cx.simulate_resize(size(px(700.), px(300.)));
    assert_final(&state, 700., cx);
    cx.simulate_resize(size(px(500.), px(400.)));
    assert_final(&state, 500., cx);
    let line = DiffLinePosition::new("a.txt", DiffSide::Modified, 30);
    state.update(cx, |state, cx| state.jump_to_line(line, cx));
    assert_final(&state, 500., cx);
}

#[gpui::test]
fn split_code_gets_its_width_without_input(cx: &mut TestAppContext) {
    check_widths(DiffMode::Split, false, cx);
}

#[gpui::test]
fn wrapped_split_code_gets_its_width_without_input(cx: &mut TestAppContext) {
    check_widths(DiffMode::Split, true, cx);
}

#[gpui::test]
fn unified_code_gets_its_width_without_input(cx: &mut TestAppContext) {
    check_widths(DiffMode::Unified, false, cx);
}

#[gpui::test]
fn wrapped_unified_code_gets_its_width_without_input(cx: &mut TestAppContext) {
    check_widths(DiffMode::Unified, true, cx);
}

fn top_of(state: &Entity<DiffState>, line: &DiffLinePosition, cx: &mut VisualTestContext) -> f32 {
    cx.update(|_, cx| {
        let state = state.read(cx);
        let row = state.source_row(line).unwrap();
        let list = state.list();
        let top = list.bounds_for_item(row).unwrap().top();
        f32::from(top - list.viewport_bounds().top())
    })
}

fn painted_at(
    state: &Entity<DiffState>,
    y: f32,
    cx: &mut VisualTestContext,
) -> (usize, usize, usize) {
    cx.update(|_, cx| {
        let state = state.read(cx);
        let width = state.list().viewport_bounds().size.width;
        let point = point(width * 0.75, px(y)) - state.list().offset();
        let key = state.geometry().borrow().key_at(point, None).unwrap();
        let (file, side, offset) = decode_key(key);
        let before = &state.files()[file].source(side)[..offset];
        let line = before.matches('\n').count() + 1;
        (
            file,
            line,
            before.len() - before.rfind('\n').map_or(0, |ix| ix + 1),
        )
    })
}

fn uneven(lines: usize, long: Range<usize>, words: usize) -> String {
    (1..=lines)
        .map(|line| match long.contains(&line) {
            true => format!("line {line} {}\n", "long ".repeat(words)),
            false => format!("line {line}\n"),
        })
        .collect()
}

fn reveal(state: &Entity<DiffState>, line: &DiffLinePosition, cx: &mut VisualTestContext) {
    state.update(cx, |state, cx| state.scroll_to_line(line.clone(), cx));
    cx.run_until_parked();
}

fn bottom_of(
    state: &Entity<DiffState>,
    line: &DiffLinePosition,
    cx: &mut VisualTestContext,
) -> Option<f32> {
    cx.update(|_, cx| {
        let state = state.read(cx);
        let bounds = state.list().bounds_for_item(state.source_row(line)?)?;
        let top = state.list().viewport_bounds().top();
        Some(f32::from(bounds.bottom() - top))
    })
}

#[gpui::test]
fn a_revealed_line_stands_right_below_the_inset_from_the_first_frame(cx: &mut TestAppContext) {
    let text = uneven(200, 101..201, 60);
    let paths = ["a.txt", "b.txt"];
    let files = paths.map(|path| fixture::document(None, Some((path, &text))));
    let (state, cx) = open(files.to_vec(), DiffMode::Split, true, cx);
    cx.simulate_resize(size(px(700.), px(300.)));
    run_frames(cx);
    for (file, line) in [(0, 60), (1, 1), (1, 90), (0, 150), (1, 1)] {
        let position = DiffLinePosition::new(paths[file], DiffSide::Modified, line);
        reveal(&state, &position, cx);
        for _ in 0..2 {
            let (at_file, at_line, column) = painted_at(&state, INSET + 4., cx);
            assert_eq!((at_file, at_line), (file, line));
            assert!(column < 30, "{position:?} is hit at column {column}");
            run_frames(cx);
        }
        let top = top_of(&state, &position, cx);
        assert!((top - INSET).abs() < 1., "{position:?} is at {top}");
    }
}

#[gpui::test]
fn a_revealed_line_near_the_end_is_not_covered(cx: &mut TestAppContext) {
    let text = uneven(160, 1..101, 300);
    let file = fixture::document(None, Some(("a.txt", &text)));
    let (state, cx) = open(vec![file], DiffMode::Split, true, cx);
    for line in 126..=160 {
        let first = DiffLinePosition::new("a.txt", DiffSide::Modified, 1);
        reveal(&state, &first, cx);
        run_frames(cx);
        for width in [1001., 1000.] {
            cx.simulate_resize(size(px(width), px(600.)));
            run_frames(cx);
        }
        let line = DiffLinePosition::new("a.txt", DiffSide::Modified, line);
        reveal(&state, &line, cx);
        run_frames(cx);
        let top = top_of(&state, &line, cx);
        assert!(top > INSET - 1., "{line:?} is at {top}");
    }
}

#[gpui::test]
fn a_revealed_line_follows_the_inset_until_the_list_is_scrolled(cx: &mut TestAppContext) {
    let text = uneven(200, 0..0, 0);
    let file = fixture::document(None, Some(("a.txt", &text)));
    let (host, cx) = open_host(vec![file], DiffMode::Split, false, cx);
    let state = host.read_with(cx, |host, _| host.state.clone());
    let line = DiffLinePosition::new("a.txt", DiffSide::Modified, 60);
    let top_at = |scale: f32, inset: f32, cx: &mut VisualTestContext| {
        cx.update(|_, cx| Theme::update(cx, |theme| theme.font_size = px(scale)));
        host.update(cx, |host, cx| {
            host.inset = inset;
            cx.notify();
        });
        run_frames(cx);
        top_of(&state, &line, cx)
    };
    run_frames(cx);
    reveal(&state, &line, cx);
    for (scale, inset) in [(16., 47.), (22., 47.), (22., 43.), (11., 21.5)] {
        let top = top_at(scale, inset, cx);
        assert!((top - inset).abs() < 1., "{top} at {scale} below {inset}");
    }
    state.update(cx, |state, cx| {
        state.list().scroll_by(px(5.));
        cx.notify();
    });
    assert!((top_at(11., 60., cx) - 16.5).abs() < 1.);
}

fn put_card(host: &Entity<Host>, line: DiffLinePosition, asks: bool, cx: &mut VisualTestContext) {
    host.update(cx, |host, cx| {
        host.card = DiffAnnotations::new([DiffAnnotation::line("card", line)]);
        host.card_asks.set(asks);
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_revealed_line_is_in_place_after_a_card_above_it_changed_unseen(cx: &mut TestAppContext) {
    let text = uneven(200, 0..0, 0);
    let file = fixture::document(None, Some(("a.txt", &text)));
    let (host, cx) = open_host(vec![file], DiffMode::Unified, false, cx);
    let state = host.read_with(cx, |host, _| host.state.clone());
    let line = |line| DiffLinePosition::new("a.txt", DiffSide::Modified, line);
    put_card(&host, line(59), false, cx);
    for height in [30., 300., 30.] {
        reveal(&state, &line(150), cx);
        run_frames(cx);
        host.update(cx, |host, _| host.card_height = height);
        reveal(&state, &line(60), cx);
        let top = top_of(&state, &line(60), cx);
        assert!((top - INSET).abs() < 1., "below {height} at {top}");
        run_frames(cx);
    }
}

#[gpui::test]
fn a_revealed_line_at_the_end_stays_when_a_card_above_it_grows(cx: &mut TestAppContext) {
    let text = uneven(200, 0..0, 0);
    let file = fixture::document(None, Some(("a.txt", &text)));
    let (host, cx) = open_host(vec![file], DiffMode::Unified, false, cx);
    let state = host.read_with(cx, |host, _| host.state.clone());
    let line = |line| DiffLinePosition::new("a.txt", DiffSide::Modified, line);
    put_card(&host, line(194), false, cx);
    reveal(&state, &line(195), cx);
    let top = top_of(&state, &line(195), cx);
    assert!(top > INSET + 1.);
    host.update(cx, |host, cx| {
        host.card_height = 200.;
        cx.notify();
    });
    run_frames(cx);
    assert!((top_of(&state, &line(195), cx) - top).abs() < 1.);
}

#[gpui::test]
fn a_revealed_line_gives_way_to_a_field_that_asks_to_be_seen(cx: &mut TestAppContext) {
    let text = uneven(200, 0..0, 0);
    let file = fixture::document(None, Some(("a.txt", &text)));
    let (host, cx) = open_host(vec![file], DiffMode::Unified, false, cx);
    let state = host.read_with(cx, |host, _| host.state.clone());
    cx.simulate_resize(size(px(700.), px(300.)));
    run_frames(cx);
    let line = |line| DiffLinePosition::new("a.txt", DiffSide::Modified, line);
    let scrolled =
        |cx: &mut VisualTestContext| cx.update(|_, cx| state.read(cx).list().logical_scroll_top());
    reveal(&state, &line(60), cx);
    run_frames(cx);
    let last = (60..200)
        .rfind(|&ix| bottom_of(&state, &line(ix), cx).is_some_and(|bottom| bottom <= 300.))
        .unwrap();
    for field in [59, last] {
        put_card(&host, line(field), false, cx);
        reveal(&state, &line(60), cx);
        run_frames(cx);
        let before = scrolled(cx);
        put_card(&host, line(field), true, cx);
        let shown = scrolled(cx);
        assert_ne!(shown, before);
        host.update(cx, |_, cx| cx.notify());
        run_frames(cx);
        assert_eq!(scrolled(cx), shown);
    }
}

#[gpui::test]
fn a_revealed_line_at_the_end_gives_way_when_a_fold_above_it_expands(cx: &mut TestAppContext) {
    let old = uneven(200, 0..0, 0);
    let new = old.replace("line 195\n", "line 195 changed\n");
    let file = fixture::document(Some(("a.txt", &old)), Some(("a.txt", &new)));
    let (state, cx) = open(vec![file], DiffMode::Unified, false, cx);
    state.update(cx, |state, cx| state.set_context_lines(Some(3), cx));
    cx.simulate_resize(size(px(700.), px(400.)));
    run_frames(cx);

    let target = DiffLinePosition::new("a.txt", DiffSide::Modified, 195);
    reveal(&state, &target, cx);
    run_frames(cx);
    let fold = state.read_with(cx, |state, _| {
        state
            .rows()
            .iter()
            .find_map(|row| row.fold_pairs())
            .expect("unchanged lines above line 195 are folded")
    });
    let before = cx.update(|_, cx| state.read(cx).list().logical_scroll_top());
    state.update(cx, |state, cx| {
        state.expand_fold(0, fold, super::state::FoldExpansion::All, cx)
    });
    run_frames(cx);
    let after = cx.update(|_, cx| state.read(cx).list().logical_scroll_top());
    assert_eq!(after, before);
}
