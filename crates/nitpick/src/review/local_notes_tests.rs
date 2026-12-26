use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use gpui_component::Root;
use tempfile::TempDir;
use ui_components::diff::{DiffLinePosition, DiffSide};

use crate::review::{ComposerTarget, LoadState, ReviewSource, ReviewView};
use crate::settings_store::SettingsStore;

const COMMITTED: &str = "fn load() {
    let file = open();
    parse(file)
}

fn save() {
    let file = create();
    store(file)
}
";

struct Fixture {
    dir: TempDir,
    db: app_db::Db,
}

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(
        status.status.success(),
        "{}",
        String::from_utf8_lossy(&status.stderr)
    );
}

impl Fixture {
    fn new(cx: &mut TestAppContext) -> Self {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("repo");
        std::fs::create_dir(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        std::fs::write(root.join("a.rs"), COMMITTED).unwrap();
        git(&root, &["add", "."]);
        git(&root, &["commit", "-q", "-m", "one"]);
        let db = app_db::Db::open_in_memory().unwrap();
        let settings = dir.path().join("settings.json");
        std::fs::write(&settings, r#"{"agent":{"enabled":false}}"#).unwrap();
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_component::init(cx);
            ui_components::diff::init(cx);
            cx.set_reduce_motion(true);
            cx.set_global(SettingsStore::load_from(settings));
            crate::db::init_with(db.clone(), cx);
        });
        Self { dir, db }
    }

    fn write(&self, text: &str) {
        std::fs::write(self.dir.path().join("repo/a.rs"), text).unwrap();
    }

    fn open<'a>(
        &self,
        source: ReviewSource,
        cx: &'a mut TestAppContext,
    ) -> (Entity<ReviewView>, &'a mut VisualTestContext) {
        let repo = git_repo::Repo::open(&self.dir.path().join("repo")).unwrap();
        let mut view = None;
        let (_, cx) = cx.add_window_view(|window, cx| {
            let review = cx.new(|cx| ReviewView::new(repo, source, window, cx));
            view = Some(review.clone());
            Root::new(review, window, cx)
        });
        let view = view.unwrap();
        settle(&view, cx, |view| {
            matches!(view.load_state, LoadState::Ready)
        });
        (view, cx)
    }
}

fn settle(
    view: &Entity<ReviewView>,
    cx: &mut VisualTestContext,
    done: impl Fn(&ReviewView) -> bool,
) {
    let start = Instant::now();
    loop {
        cx.run_until_parked();
        if view.read_with(cx, |view, _| done(view)) {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "timed out");
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.update(|window, cx| {
        _ = window.draw(cx);
    });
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
    let fixture = Fixture::new(cx);
    fixture.write(&COMMITTED.replace("parse(file)", "parse(file).unwrap()"));
    let (view, cx) = fixture.open(worktree(), cx);
    note(&view, cx, DiffSide::Modified, 3, "Handle the error");
    assert_eq!(places(&view, cx), vec![Some(3)]);

    fixture.write(&format!(
        "use a;\nuse b;\n{}",
        COMMITTED.replace("parse(file)", "parse(file).unwrap()")
    ));
    reload(&view, cx);
    assert_eq!(places(&view, cx), vec![Some(5)]);
    view.read_with(cx, |view, _| {
        assert_eq!(
            view.notes_text(),
            "Review notes on uncommitted changes\n\n## a.rs:5\n> parse(file).unwrap()\n\nHandle the error"
        );
    });

    fixture.write(&COMMITTED.replace("parse(file)", "parse(file)?"));
    reload(&view, cx);
    assert_eq!(places(&view, cx), vec![None]);
}

#[gpui::test]
fn notes_are_kept_for_their_review_and_sorted_by_line(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.write(&COMMITTED.replace("    store(file)\n", ""));
    git(&fixture.dir.path().join("repo"), &["branch", "other"]);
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
    let fixture = Fixture::new(cx);
    fixture.write(&COMMITTED.replace("parse(file)", "parse(file).unwrap()"));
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
    let fixture = Fixture::new(cx);
    let changed = COMMITTED.replace("parse(file)", "parse(file).unwrap()");
    fixture.write(&changed);
    let (view, cx) = fixture.open(worktree(), cx);
    compose(&view, cx, 3, "Handle the error");

    fixture.write(&format!("use a;\nuse b;\n{changed}"));
    reload(&view, cx);
    assert_eq!(composer_line(&view, cx), Some(5));
    fixture.write(&changed);
    reload(&view, cx);
    assert_eq!(composer_line(&view, cx), Some(3));
    fixture.write(&format!("use a;\n{changed}"));
    reload(&view, cx);

    cx.update(|window, cx| view.update(cx, |view, cx| view.submit_primary(window, cx)));
    settle(&view, cx, |view| view.drafts.list.len() == 1);
    assert_eq!(composer_line(&view, cx), None);
    assert_eq!(places(&view, cx), vec![Some(4)]);
}

#[gpui::test]
fn a_note_being_written_is_kept_when_its_file_leaves_the_diff(cx: &mut TestAppContext) {
    let fixture = Fixture::new(cx);
    fixture.write(&COMMITTED.replace("parse(file)", "parse(file).unwrap()"));
    let (view, cx) = fixture.open(worktree(), cx);
    compose(&view, cx, 3, "Handle the error");

    fixture.write(COMMITTED);
    reload(&view, cx);
    settle(&view, cx, |view| view.drafts.list.len() == 1);
    assert_eq!(composer_line(&view, cx), None);
    assert_eq!(places(&view, cx), vec![None]);
    view.read_with(cx, |view, cx| {
        assert_eq!(view.drafts.list[0].body, "Handle the error");
        assert!(!view.has_unsent_comment(cx));
    });
}
