use gpui::{Entity, TestAppContext, VisualTestContext, px, size};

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

#[gpui::test]
fn the_pinned_header_follows_a_change_jump_without_input(cx: &mut TestAppContext) {
    let (view, cx) = open(&[60, 120], cx);
    let mut visited = Vec::new();
    for _ in 0..5 {
        view.update(cx, |view, cx| view.step_change(true, cx));
        run_frames(cx);
        let file = view.read_with(cx, |view, _| view.current_file.unwrap());
        let pinned = FILES.map(|(_, header)| cx.debug_bounds(header).is_some());
        assert_eq!(pinned, [file == 0, file == 1]);
        visited.push(file);
    }
    assert_eq!(visited, [0, 0, 0, 1, 1]);
}
