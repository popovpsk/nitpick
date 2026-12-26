use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use gpui_component::Root;
use tempfile::TempDir;

use super::{LoadState, ReviewSource, ReviewView};
use crate::settings_store::SettingsStore;

pub(super) struct Fixture {
    dir: TempDir,
    pub(super) db: app_db::Db,
}

pub(super) fn git(root: &Path, args: &[&str]) {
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
    pub(super) fn new(files: &[(&str, &str)], settings: &str, cx: &mut TestAppContext) -> Self {
        let dir = TempDir::new().unwrap();
        let root = dir.path().join("repo");
        std::fs::create_dir(&root).unwrap();
        git(&root, &["init", "-q", "-b", "main"]);
        for (path, text) in files {
            std::fs::write(root.join(path), text).unwrap();
        }
        git(&root, &["add", "."]);
        git(&root, &["commit", "-q", "-m", "one"]);
        let db = app_db::Db::open_in_memory().unwrap();
        let store = dir.path().join("settings.json");
        std::fs::write(&store, settings).unwrap();
        cx.executor().allow_parking();
        cx.update(|cx| {
            gpui_component::init(cx);
            ui_components::diff::init(cx);
            cx.set_reduce_motion(true);
            cx.set_global(SettingsStore::load_from(store));
            crate::db::init_with(db.clone(), cx);
        });
        Self { dir, db }
    }

    pub(super) fn root(&self) -> PathBuf {
        self.dir.path().join("repo")
    }

    pub(super) fn write(&self, path: &str, text: &str) {
        std::fs::write(self.root().join(path), text).unwrap();
    }

    pub(super) fn open<'a>(
        &self,
        source: ReviewSource,
        cx: &'a mut TestAppContext,
    ) -> (Entity<ReviewView>, &'a mut VisualTestContext) {
        let repo = git_repo::Repo::open(&self.root()).unwrap();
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

pub(super) fn settle(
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
    run_frames(cx);
}

pub(super) fn run_frames(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    for _ in 0..16 {
        if cx.update(|window, cx| window.simulate_next_frame(cx)) == 0 {
            return;
        }
        cx.run_until_parked();
    }
    panic!("the review keeps asking for frames");
}
