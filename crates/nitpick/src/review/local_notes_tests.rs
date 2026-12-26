use gpui::{Entity, TestAppContext, VisualTestContext};
use ui_components::diff::{DiffLinePosition, DiffSide};

use crate::review::fixture::{Fixture, git, settle};
use crate::review::{ComposerTarget, ReviewSource, ReviewView};

const COMMITTED: &str = "fn load() {
    let file = open();
    parse(file)
}

fn save() {
    let file = create();
    store(file)
}
";

fn fixture(cx: &mut TestAppContext) -> Fixture {
    Fixture::new(&[("a.rs", COMMITTED)], r#"{"agent":{"enabled":false}}"#, cx)
}

fn note(
    view: &Entity<ReviewView>,
    cx: &mut VisualTestContext,
    side: DiffSide,
    line: usize,
    body: &str,
) {
    let count = view.read_with(cx, |view, _| view.drafts.list.len());
    let body = body.to_string();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            assert!(view.can_comment_lines());
            let target = ComposerTarget::Line(DiffLinePosition::new("a.rs", side, line));
            view.open_composer(target, window, cx);
            let input = view.composer.as_ref().unwrap().input.clone();
            input.update(cx, |input, cx| input.set_value(body, window, cx));
            assert!(view.has_unsent_comment(cx));
            view.submit_primary(window, cx);
        });
    });
    settle(view, cx, |view| view.drafts.list.len() == count + 1);
    view.read_with(cx, |view, cx| {
        assert!(view.composer.is_none());
        assert!(!view.has_unsent_comment(cx));
    });
}

fn compose(view: &Entity<ReviewView>, cx: &mut VisualTestContext, line: usize, body: &str) {
    let body = body.to_string();
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            let target =
                ComposerTarget::Line(DiffLinePosition::new("a.rs", DiffSide::Modified, line));
            view.open_composer(target, window, cx);
            let input = view.composer.as_ref().unwrap().input.clone();
            input.update(cx, |input, cx| input.set_value(body, window, cx));
        });
    });
}

fn composer_line(view: &Entity<ReviewView>, cx: &VisualTestContext) -> Option<usize> {
    view.read_with(cx, |view, _| match &view.composer.as_ref()?.target {
        ComposerTarget::Line(position) => Some(position.line()),
        _ => None,
    })
}

fn places(view: &Entity<ReviewView>, cx: &VisualTestContext) -> Vec<Option<usize>> {
    view.read_with(cx, |view, _| {
        view.drafts
            .list
            .iter()
            .map(|draft| {
                assert_eq!(draft.outdated, draft.placed.is_none());
                draft.placed.as_ref().map(DiffLinePosition::line)
            })
            .collect()
    })
}

fn reload(view: &Entity<ReviewView>, cx: &mut VisualTestContext) {
    let before = view.read_with(cx, |view, _| view.install_generation);
    view.update(cx, |view, cx| view.reload(cx));
    settle(view, cx, |view| view.install_generation > before);
}

fn worktree() -> ReviewSource {
    ReviewSource::WorkingTree { worktree: None }
}

#[gpui::test]
fn a_note_follows_its_line_until_that_line_changes(cx: &mut TestAppContext) {
    let fixture = fixture(cx);
    fixture.write(
        "a.rs",
        &COMMITTED.replace("parse(file)", "parse(file).unwrap()"),
    );
    let (view, cx) = fixture.open(worktree(), cx);
    note(&view, cx, DiffSide::Modified, 3, "Handle the error");
    assert_eq!(places(&view, cx), vec![Some(3)]);

    fixture.write(
        "a.rs",
        &format!(
            "use a;\nuse b;\n{}",
            COMMITTED.replace("parse(file)", "parse(file).unwrap()")
        ),
    );
    reload(&view, cx);
    assert_eq!(places(&view, cx), vec![Some(5)]);
    view.read_with(cx, |view, _| {
        assert_eq!(
            view.notes_text(),
            "Review notes on uncommitted changes\n\n## a.rs:5\n> parse(file).unwrap()\n\nHandle the error"
        );
    });

    fixture.write("a.rs", &COMMITTED.replace("parse(file)", "parse(file)?"));
    reload(&view, cx);
    assert_eq!(places(&view, cx), vec![None]);
}

#[gpui::test]
fn notes_are_kept_for_their_review_and_sorted_by_line(cx: &mut TestAppContext) {
    let fixture = fixture(cx);
    fixture.write("a.rs", &COMMITTED.replace("    store(file)\n", ""));
    git(&fixture.root(), &["branch", "other"]);
    {
        let (view, cx) = fixture.open(worktree(), cx);
        note(&view, cx, DiffSide::Original, 8, "Why drop it?");
        note(&view, cx, DiffSide::Original, 2, "On an unchanged line");
        view.read_with(cx, |view, _| {
            assert!(view.drafts.button_label.ends_with(" · 2"));
        });
    }
    let (view, cx2) = fixture.open(worktree(), cx);
    settle(&view, cx2, |view| view.drafts.list.len() == 2);
    view.read_with(cx2, |view, _| {
        assert_eq!(
            view.notes_text(),
            "Review notes on uncommitted changes\n\n\
             ## a.rs:2\n> let file = open();\n\nOn an unchanged line\n\n\
             ## a.rs:8 (removed line, old numbering)\n> store(file)\n\nWhy drop it?"
        );
    });
    let source = ReviewSource::Branches {
        target: "main".to_string(),
        source: "other".to_string(),
    };
    let (view, cx) = fixture.open(source, cx);
    view.read_with(cx, |view, _| assert!(view.drafts.list.is_empty()));
}

#[gpui::test]
fn a_note_is_edited_and_deleted_from_the_sheet(cx: &mut TestAppContext) {
    let fixture = fixture(cx);
    fixture.write(
        "a.rs",
        &COMMITTED.replace("parse(file)", "parse(file).unwrap()"),
    );
    let (view, cx) = fixture.open(worktree(), cx);
    note(&view, cx, DiffSide::Modified, 3, "First");
    cx.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.open_notes_sheet(window, cx);
            let id = view.drafts.list[0].id.clone();
            view.start_draft_edit(id, window, cx);
            let input = view.drafts.edit.as_ref().unwrap().input.clone();
            input.update(cx, |input, cx| input.set_value("Second", window, cx));
            assert!(view.has_unsent_comment(cx));
            view.save_draft_edit(window, cx);
        });
    });
    settle(&view, cx, |view| view.drafts.list[0].body == "Second");
    view.read_with(cx, |view, _| assert!(view.drafts.edit.is_none()));

    cx.update(|window, cx| {
        use gpui_component::WindowExt as _;
        assert!(window.has_active_sheet(cx));
        view.update(cx, |view, cx| {
            let id = view.drafts.list[0].id.clone();
            view.delete_local_note(&id, cx);
        });
    });
    settle(&view, cx, |view| view.drafts.list.is_empty());
    cx.update(|window, cx| {
        use gpui_component::WindowExt as _;
        assert!(!window.has_active_sheet(cx));
    });
    let root = view.read_with(cx, |view, _| {
        view.repo_root().to_string_lossy().into_owned()
    });
    let left = cx
        .foreground_executor()
        .clone()
        .block_on(fixture.db.notes(&root, "worktree"));
    assert_eq!(left.unwrap(), vec![]);
}

#[gpui::test]
fn a_note_being_written_follows_its_line(cx: &mut TestAppContext) {
    let fixture = fixture(cx);
    let changed = COMMITTED.replace("parse(file)", "parse(file).unwrap()");
    fixture.write("a.rs", &changed);
    let (view, cx) = fixture.open(worktree(), cx);
    compose(&view, cx, 3, "Handle the error");

    fixture.write("a.rs", &format!("use a;\nuse b;\n{changed}"));
    reload(&view, cx);
    assert_eq!(composer_line(&view, cx), Some(5));
    fixture.write("a.rs", &changed);
    reload(&view, cx);
    assert_eq!(composer_line(&view, cx), Some(3));
    fixture.write("a.rs", &format!("use a;\n{changed}"));
    reload(&view, cx);

    cx.update(|window, cx| view.update(cx, |view, cx| view.submit_primary(window, cx)));
    settle(&view, cx, |view| view.drafts.list.len() == 1);
    assert_eq!(composer_line(&view, cx), None);
    assert_eq!(places(&view, cx), vec![Some(4)]);
}

#[gpui::test]
fn a_note_being_written_is_kept_when_its_file_leaves_the_diff(cx: &mut TestAppContext) {
    let fixture = fixture(cx);
    fixture.write(
        "a.rs",
        &COMMITTED.replace("parse(file)", "parse(file).unwrap()"),
    );
    let (view, cx) = fixture.open(worktree(), cx);
    compose(&view, cx, 3, "Handle the error");

    fixture.write("a.rs", COMMITTED);
    reload(&view, cx);
    settle(&view, cx, |view| view.drafts.list.len() == 1);
    assert_eq!(composer_line(&view, cx), None);
    assert_eq!(places(&view, cx), vec![None]);
    view.read_with(cx, |view, cx| {
        assert_eq!(view.drafts.list[0].body, "Handle the error");
        assert!(!view.has_unsent_comment(cx));
    });
}

#[gpui::test]
fn notes_copied_in_commit_view_are_not_marked_missing(cx: &mut TestAppContext) {
    let fixture = fixture(cx);
    git(&fixture.root(), &["checkout", "-b", "feature"]);
    fixture.write(
        "a.rs",
        &COMMITTED.replace("parse(file)", "parse(file).unwrap()"),
    );
    git(&fixture.root(), &["add", "a.rs"]);
    git(&fixture.root(), &["commit", "-m", "change"]);
    let source = ReviewSource::Branches {
        target: "main".to_string(),
        source: "feature".to_string(),
    };
    let (view, cx) = fixture.open(source, cx);
    note(&view, cx, DiffSide::Modified, 3, "Handle the error");

    let sha = view.read_with(cx, |view, _| {
        view.review.as_ref().unwrap().commits[0].sha.clone()
    });
    let before = view.read_with(cx, |view, _| view.install_generation);
    view.update(cx, |view, cx| view.switch_commit(Some(sha), cx));
    settle(&view, cx, |view| view.install_generation > before);

    view.read_with(cx, |view, _| {
        let copied = view.notes_text();
        assert!(copied.contains("## a.rs:3\n"), "{copied}");
        assert!(
            !copied.contains("not found in the current diff"),
            "{copied}"
        );
    });
}
