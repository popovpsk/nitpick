use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px, size};
use gpui_component::Theme;

use ui_components::diff::{DiffLinePosition, DiffSide};

use super::LineReveal;
use crate::review::fixture::{Fixture, run_frames, settle};
use crate::review::{ReviewSource, ReviewView};

const FILES: [(&str, &str); 2] = [("a.txt", "sticky-header-0"), ("b.txt", "sticky-header-1")];

fn text(changed: &[usize]) -> String {
    (1..=200)
        .map(|line| match changed.contains(&line) {
            true => format!("line {line} changed\n"),
            false => format!("line {line}\n"),
        })
        .collect()
}

fn open<'a>(
    changed: &[usize],
    cx: &'a mut TestAppContext,
) -> (Entity<ReviewView>, &'a mut VisualTestContext) {
    let committed = text(&[]);
    let fixture = Fixture::new(
        &FILES.map(|(path, _)| (path, committed.as_str())),
        r#"{"agent":{"enabled":false},"diff_view_mode":"all_files"}"#,
        cx,
    );
    for (path, _) in FILES {
        fixture.write(path, &text(changed));
    }
    let (view, cx) = fixture.open(ReviewSource::WorkingTree { worktree: None }, cx);
    cx.simulate_resize(size(px(1000.), px(400.)));
    settle(&view, cx, |view| !view.feed.is_loading());
    (view, cx)
}

fn set_scale(font_size: f32, cx: &mut VisualTestContext) {
    cx.update(|_, cx| Theme::update(cx, |theme| theme.font_size = px(font_size)));
    run_frames(cx);
}

fn check_pinned_height(view: &Entity<ReviewView>, file: usize, cx: &mut VisualTestContext) {
    let pinned = cx.debug_bounds(FILES[file].1).unwrap();
    let height = f32::from(pinned.size.height);
    let rem = cx.update(|window, _| f32::from(window.rem_size()));
    let inset = view.read_with(cx, |view, _| view.feed.sticky_height(rem));
    assert!((height - inset).abs() < 1., "{height} and {inset}");
}

fn line_below_pinned(view: &Entity<ReviewView>, file: usize, cx: &mut VisualTestContext) -> usize {
    let pinned = cx.debug_bounds(FILES[file].1).unwrap();
    let below = point(pinned.center().x, pinned.bottom() + px(4.));
    cx.simulate_mouse_move(below, None, Modifiers::default());
    view.read_with(cx, |view, _| view.hovered_line.as_ref().unwrap().line())
}

#[gpui::test]
fn the_pinned_header_follows_a_change_jump_without_input(cx: &mut TestAppContext) {
    let (view, cx) = open(&[60, 120, 180], cx);
    let mut shown = Vec::new();
    for _ in 0..6 {
        view.update(cx, |view, cx| view.step_change(true, cx));
        cx.run_until_parked();
        let file = view.read_with(cx, |view, _| view.current_file.unwrap());
        let stays = shown.last().is_some_and(|&(last, _)| last == file);
        assert!(!stays || cx.debug_bounds(FILES[file].1).is_some());
        run_frames(cx);
        let pinned = FILES.map(|(_, header)| cx.debug_bounds(header));
        assert_eq!(
            pinned.map(|header| header.is_some()),
            [file == 0, file == 1]
        );
        check_pinned_height(&view, file, cx);
        shown.push((file, line_below_pinned(&view, file, cx)));
    }
    assert_eq!(
        shown,
        [(0, 58), (0, 118), (0, 178), (0, 178), (1, 58), (1, 118)]
    );
}

#[gpui::test]
fn stepping_back_takes_one_press_per_change(cx: &mut TestAppContext) {
    let (view, cx) = open(&[60, 120], cx);
    for _ in 0..5 {
        view.update(cx, |view, cx| view.step_change(true, cx));
        run_frames(cx);
    }
    cx.simulate_resize(size(px(1001.), px(400.)));
    run_frames(cx);
    let steps = [(); 4].map(|_| {
        view.update(cx, |view, cx| view.step_change(false, cx));
        run_frames(cx);
        view.read_with(cx, |view, _| {
            let file = view.current_file.unwrap();
            (file, view.change_cursor, view.cross_hint.is_some())
        })
    });
    assert_eq!(
        steps,
        [
            (1, Some(0), false),
            (1, Some(0), true),
            (0, Some(1), false),
            (0, Some(0), false),
        ]
    );
}

#[gpui::test]
fn the_pinned_headers_height_is_known_at_any_scale(cx: &mut TestAppContext) {
    let (view, cx) = open(&[40, 80, 120, 160], cx);
    cx.simulate_resize(size(px(1000.), px(200.)));
    view.update(cx, |view, cx| {
        view.feed.header_rems = 0.;
        cx.notify();
    });
    run_frames(cx);
    let line = DiffLinePosition::new(FILES[1].0, DiffSide::Modified, 80);
    view.update(cx, |view, cx| {
        view.feed_reveal_line(1, line, LineReveal::Scroll, cx)
    });
    run_frames(cx);
    for scale in [16., 12., 24., 32.] {
        set_scale(scale, cx);
        check_pinned_height(&view, 1, cx);
    }
}
