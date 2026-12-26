use gpui::{
    AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, Pixels, Render,
    Styled as _, TestAppContext, VisualTestContext, Window, div, px, size,
};
use gpui_component::Root;

use super::{Diff, DiffFile, DiffLinePosition, DiffMode, DiffSide, DiffState, document::fixture};

const INSET: f32 = 29.;

struct Host {
    state: Entity<DiffState>,
    soft_wrap: bool,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            Diff::new(&self.state)
                .size_full()
                .jump_inset(px(INSET))
                .soft_wrap(self.soft_wrap),
        )
    }
}

fn open(
    files: Vec<DiffFile>,
    mode: DiffMode,
    soft_wrap: bool,
    cx: &mut TestAppContext,
) -> (Entity<DiffState>, &mut VisualTestContext) {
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
    let shown = state.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|_| Host {
            state: shown,
            soft_wrap,
        });
        Root::new(view, window, cx)
    });
    (state, cx)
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

#[gpui::test]
fn a_revealed_line_stands_right_below_the_inset(cx: &mut TestAppContext) {
    let text = (1..=200)
        .map(|line| match line > 100 {
            true => format!("line {line} {}\n", "long ".repeat(60)),
            false => format!("line {line}\n"),
        })
        .collect::<String>();
    let files = ["a.txt", "b.txt"].map(|path| fixture::document(None, Some((path, &text))));
    let (state, cx) = open(files.to_vec(), DiffMode::Split, true, cx);
    cx.simulate_resize(size(px(700.), px(300.)));
    run_frames(cx);
    for (path, line) in [("a.txt", 60), ("b.txt", 1), ("b.txt", 90), ("b.txt", 1)] {
        let line = DiffLinePosition::new(path, DiffSide::Modified, line);
        state.update(cx, |state, cx| state.scroll_to_line(line.clone(), cx));
        run_frames(cx);
        let top = top_of(&state, &line, cx);
        assert!((top - INSET).abs() < 1., "{line:?} is at {top}");
    }
}

#[gpui::test]
fn among_equal_rows_a_revealed_line_needs_no_correction(cx: &mut TestAppContext) {
    let file = fixture::document(None, Some(("a.txt", &"line\n".repeat(200))));
    let (state, cx) = open(vec![file], DiffMode::Split, false, cx);
    run_frames(cx);
    let line = DiffLinePosition::new("a.txt", DiffSide::Modified, 60);
    state.update(cx, |state, cx| state.scroll_to_line(line.clone(), cx));
    cx.run_until_parked();
    assert_eq!(cx.update(|window, cx| window.simulate_next_frame(cx)), 0);
    assert!((top_of(&state, &line, cx) - INSET).abs() < 1.);
}
