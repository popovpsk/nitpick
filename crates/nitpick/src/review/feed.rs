use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, HighlightStyle, InteractiveElement as _,
    IntoElement, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledText, Task, canvas, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Icon, IconName, Sizable as _, StyledExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    tooltip::Tooltip,
};
use review_core::{
    CollapseAnchor, FeedFocus, FeedItem, FeedViewport, FileStatus, HeaderRect, LineKind,
    StickyHeader,
};
use ui_components::diff::{DiffFile, DiffLinePosition, DiffSide, SCROLLBAR_TRACK_WIDTH};
use ui_resources::Icons;

use super::diff_panel::{DIFF_BORDER, status_icon};
use super::overview::SectionKey;
use super::scope::ViewedState;
use super::{ReviewEvent, ReviewView, model};
use crate::localization::tr;
use crate::settings_store::{DiffViewMode, settings, update_settings};

#[derive(Clone, PartialEq, Eq)]
struct FeedSpec {
    install_generation: u64,
    nav_generation: u64,
    section: Option<SectionKey>,
    unviewed_only: bool,
    whole_file: bool,
    extra_file: Option<usize>,
}

#[derive(Clone)]
pub(super) struct FeedEntry {
    pub file: usize,
    pub path: SharedString,
    pub runs: Option<Vec<usize>>,
    scope_runs: Option<Vec<usize>>,
    name_start: usize,
    status: FileStatus,
    additions: Option<SharedString>,
    deletions: Option<SharedString>,
    renamed_from: Option<SharedString>,
}

impl FeedEntry {
    pub(super) fn scope_runs(&self) -> Option<&[usize]> {
        self.scope_runs.as_deref()
    }
}

#[derive(Clone)]
pub(super) enum PendingScroll {
    File(usize),
    Line(usize, DiffLinePosition, LineReveal),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LineReveal {
    Scroll,
    Jump,
}

struct ParseJob {
    entry: FeedEntry,
    range: Range<usize>,
}

pub(super) struct FeedState {
    entries: Vec<FeedEntry>,
    items: Vec<FeedItem>,
    by_file: HashMap<usize, usize>,
    by_path: HashMap<SharedString, usize>,
    collapsed: HashSet<SharedString>,
    focus: FeedFocus,
    sticky: Option<StickyHeader>,
    sticky_height: f32,
    viewed_short: SharedString,
    viewed_hint_key: Option<String>,
    viewed_hint_label: SharedString,
    viewport_width: f32,
    viewport_height: f32,
    frame_headers: Rc<RefCell<Vec<(usize, f32, f32)>>>,
    scratch_headers: Vec<HeaderRect>,
    spec: Option<FeedSpec>,
    files_generation: Option<u64>,
    loading: bool,
    generation: u64,
    pending_scroll: Option<PendingScroll>,
    extra_file: Option<usize>,
    _task: Task<()>,
}

impl Default for FeedState {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            items: Vec::new(),
            by_file: HashMap::new(),
            by_path: HashMap::new(),
            collapsed: HashSet::new(),
            focus: FeedFocus::new(),
            sticky: None,
            sticky_height: 29.0,
            viewed_short: SharedString::default(),
            viewed_hint_key: None,
            viewed_hint_label: SharedString::default(),
            viewport_width: 0.0,
            viewport_height: 0.0,
            frame_headers: Rc::new(RefCell::new(Vec::new())),
            scratch_headers: Vec::new(),
            spec: None,
            files_generation: None,
            loading: false,
            generation: 0,
            pending_scroll: None,
            extra_file: None,
            _task: Task::ready(()),
        }
    }
}

impl FeedState {
    pub(super) fn reset(&mut self) {
        self.generation += 1;
        self._task = Task::ready(());
        self.entries.clear();
        self.items.clear();
        self.by_file.clear();
        self.by_path.clear();
        self.collapsed.clear();
        self.focus.reset();
        self.sticky = None;
        self.frame_headers.borrow_mut().clear();
        self.scratch_headers.clear();
        self.spec = None;
        self.files_generation = None;
        self.loading = false;
        self.pending_scroll = None;
        self.extra_file = None;
    }

    pub(super) fn clear_extra_file(&mut self) {
        self.extra_file = None;
    }

    pub(super) fn set_extra_file(&mut self, file: Option<usize>) {
        self.extra_file = file;
    }

    pub(super) fn suppress_next_scroll(&mut self) {
        self.focus.suppress_next_scroll();
    }

    pub(super) fn pending_scroll(&self) -> Option<PendingScroll> {
        self.pending_scroll.clone()
    }

    pub(super) fn clear_frame_headers(&self) {
        self.frame_headers.borrow_mut().clear();
    }

    pub(super) fn frame_headers(&self) -> Rc<RefCell<Vec<(usize, f32, f32)>>> {
        self.frame_headers.clone()
    }

    pub(super) fn is_loading(&self) -> bool {
        self.loading
    }

    pub(super) fn sticky_height(&self) -> f32 {
        self.sticky_height
    }

    pub(super) fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub(super) fn any_collapsed(&self) -> bool {
        self.entries
            .iter()
            .any(|e| self.collapsed.contains(&e.path))
    }

    pub(super) fn all_collapsed(&self) -> bool {
        !self.entries.is_empty()
            && self
                .entries
                .iter()
                .all(|e| self.collapsed.contains(&e.path))
    }

    pub(super) fn sync_viewed_labels(&mut self, short: &SharedString, key: Option<String>) {
        if self.viewed_short == *short && self.viewed_hint_key == key {
            return;
        }
        self.viewed_short = short.clone();
        self.viewed_hint_label = match &key {
            Some(key) => format!("{short} · {key}").into(),
            None => short.clone(),
        };
        self.viewed_hint_key = key;
    }

    fn viewed_label(&self, active: bool) -> SharedString {
        if active && !self.viewed_hint_label.is_empty() {
            self.viewed_hint_label.clone()
        } else {
            self.viewed_short.clone()
        }
    }

    pub(super) fn entries(&self) -> &[FeedEntry] {
        &self.entries
    }

    pub(super) fn index_of_file(&self, file: usize) -> Option<usize> {
        self.by_file.get(&file).copied()
    }

    pub(super) fn index_of_path(&self, path: &str) -> Option<usize> {
        self.by_path.get(path).copied()
    }

    pub(super) fn entry_by_path(&self, path: &str) -> Option<(usize, &FeedEntry)> {
        let ix = *self.by_path.get(path)?;
        Some((ix, &self.entries[ix]))
    }

    pub(super) fn runs_for(&self, file: usize) -> Option<&[usize]> {
        let ix = *self.by_file.get(&file)?;
        self.entries[ix].runs.as_deref()
    }

    pub(super) fn set_collapsed_flag(&mut self, path: &SharedString, collapsed: bool) {
        if collapsed {
            self.collapsed.insert(path.clone());
        } else {
            self.collapsed.remove(path);
        }
        if let Some(&ix) = self.by_path.get(path) {
            if let Some(item) = self.items.get_mut(ix) {
                item.collapsed = collapsed;
            }
            if collapsed && self.sticky.is_some_and(|s| s.index == ix) {
                self.sticky = None;
            }
        }
    }

    fn viewport(&self) -> FeedViewport {
        FeedViewport {
            height: self.viewport_height,
        }
    }
}

impl ReviewView {
    pub(super) fn all_files_mode(&self, cx: &App) -> bool {
        settings(cx).diff_view_mode == DiffViewMode::AllFiles
    }

    pub(super) fn set_diff_view_mode(&mut self, mode: DiffViewMode, cx: &mut Context<Self>) {
        if settings(cx).diff_view_mode == mode {
            return;
        }
        update_settings(cx, |s| s.diff_view_mode = mode);
        self.sync_diff_view_mode(cx);
    }

    pub(super) fn toggle_all_files(&mut self, cx: &mut Context<Self>) {
        let next = if self.all_files_mode(cx) {
            DiffViewMode::SingleFile
        } else {
            DiffViewMode::AllFiles
        };
        self.set_diff_view_mode(next, cx);
    }

    pub(super) fn sync_diff_view_mode(&mut self, cx: &mut Context<Self>) {
        let all_files = self.all_files_mode(cx);
        let collapse_viewed = settings(cx).collapse_viewed_files;
        if all_files == self.feed_mode_active {
            if all_files && collapse_viewed != self.feed_collapse_viewed {
                self.feed_collapse_viewed = collapse_viewed;
                if collapse_viewed {
                    let files: Vec<usize> = self.feed.entries().iter().map(|e| e.file).collect();
                    self.feed_sync_viewed_collapse(&files, false, cx);
                } else {
                    let viewed_paths: Vec<SharedString> = self
                        .feed
                        .entries()
                        .iter()
                        .filter(|e| {
                            self.scope_state(e.file, e.scope_runs.as_deref()) == ViewedState::Viewed
                                && self.feed.collapsed.contains(&e.path)
                        })
                        .map(|e| e.path.clone())
                        .collect();
                    if !viewed_paths.is_empty() {
                        self.feed.focus.suppress_next_scroll();
                        for path in &viewed_paths {
                            self.feed.set_collapsed_flag(path, false);
                        }
                        self.diff.update(cx, |state, cx| {
                            state.set_files_collapsed(viewed_paths, false, cx)
                        });
                    }
                }
            }
            return;
        }
        self.feed_mode_active = all_files;
        self.feed_collapse_viewed = collapse_viewed;
        if self.review.is_none() {
            return;
        }
        if all_files {
            self.leave_markdown_file();
            self.request_markdown(cx);
            self.request_image_preview(cx);
            if let Some(file) = self.current_file
                && self.tree.file_node(file).is_none()
                && (!self.block_mode() || self.section_for(file, None).is_none())
            {
                self.feed.extra_file = Some(file);
            }
            let target = self.current_file.map(PendingScroll::File);
            self.install_feed(target, true, cx);
            self.sync_find(cx);
        } else {
            self.feed.reset();
            self.shown_runs = None;
            self.diff
                .update(cx, |state, cx| state.set_all_files_collapsed(false, cx));
            if let Some(file) = self.current_file {
                self.install_content(file, cx);
                self.rebuild_annotations();
                self.rebuild_moved(cx);
                self.request_blame(cx);
                self.sync_find(cx);
                self.request_image_preview(cx);
                self.request_markdown(cx);
            } else {
                self.diff.update(cx, |state, cx| state.set_files([], cx));
                self.rebuild_moved(cx);
                self.sync_find(cx);
            }
        }
        cx.emit(ReviewEvent::Changed);
        cx.notify();
    }

    fn feed_spec(&self) -> FeedSpec {
        FeedSpec {
            install_generation: self.install_generation,
            nav_generation: self.nav_generation,
            section: self.block_mode().then_some(self.overview.current).flatten(),
            unviewed_only: self.unviewed_only,
            whole_file: self.whole_file,
            extra_file: self.feed.extra_file,
        }
    }

    pub(super) fn install_feed(
        &mut self,
        target: Option<PendingScroll>,
        force: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = self.review.clone() else {
            self.feed.reset();
            return;
        };
        if self.block_mode() {
            if let Some(extra) = self.feed.extra_file
                && self.section_for(extra, None).is_some()
            {
                self.feed.extra_file = None;
            }
            if self.overview.current.is_none() {
                let section = self
                    .current_file
                    .and_then(|file| self.section_for(file, None))
                    .or_else(|| (!self.overview.sections.is_empty()).then_some(0));
                if let Some(section) = section {
                    self.overview.current = Some(self.overview.sections[section].key);
                }
            }
        }
        let spec = self.feed_spec();
        if !force && self.feed.spec.as_ref() == Some(&spec) {
            if self.feed.loading {
                if target.is_some() {
                    self.feed.pending_scroll = target;
                }
                return;
            }
            if let Some(scroll) = target {
                self.apply_pending_scroll(scroll, false, cx);
            }
            return;
        }
        let ordered_files: Vec<usize> = if self.block_mode() {
            self.current_section()
                .and_then(|s| self.overview.sections.get(s))
                .map(|section| section.tree.file_order().to_vec())
                .unwrap_or_default()
        } else {
            self.tree.file_order().to_vec()
        };
        let mut files = ordered_files;
        if let Some(extra) = self.feed.extra_file
            && extra < review.files.len()
            && !files.contains(&extra)
        {
            files.push(extra);
        }
        let mut jobs = Vec::with_capacity(files.len());
        let mut seen_paths = HashSet::with_capacity(files.len());
        for file in files {
            let Some(shown) = review.files.get(file) else {
                continue;
            };
            if !seen_paths.insert(shown.path.clone()) {
                continue;
            }
            let scope_runs = if self.whole_file {
                None
            } else {
                self.entry_runs(self.current_section(), file)
                    .map(<[usize]>::to_vec)
            };
            if self.unviewed_only
                && self.scope_state(file, scope_runs.as_deref()) == ViewedState::Viewed
            {
                continue;
            }
            let runs = self.wanted_for(file);
            if runs.as_ref().is_some_and(Vec::is_empty) {
                continue;
            }
            let name_start = shown.path.rfind('/').map_or(0, |slash| slash + 1);
            let entry = FeedEntry {
                file,
                path: shown.path.clone(),
                runs,
                scope_runs,
                name_start,
                status: shown.status,
                additions: (shown.additions > 0).then(|| format!("+{}", shown.additions).into()),
                deletions: (shown.deletions > 0)
                    .then(|| format!("\u{2212}{}", shown.deletions).into()),
                renamed_from: (shown.status == FileStatus::Renamed && shown.old_path != shown.path)
                    .then(|| shown.old_path.clone()),
            };
            jobs.push(ParseJob {
                entry,
                range: shown.patch.clone(),
            });
        }
        self.feed.generation += 1;
        let generation = self.feed.generation;
        self.feed.spec = Some(spec.clone());
        if target.is_some() || !self.feed.loading {
            self.feed.pending_scroll = target;
        }
        if jobs.is_empty() {
            self.feed._task = Task::ready(());
            self.feed.loading = false;
            self.feed.pending_scroll = None;
            self.feed.entries.clear();
            self.feed.items.clear();
            self.feed.by_file.clear();
            self.feed.by_path.clear();
            self.feed.collapsed.clear();
            self.feed.focus.reset();
            self.feed.sticky = None;
            self.shown_runs = self.unviewed_only.then(Vec::new);
            self.diff.update(cx, |state, cx| state.set_files([], cx));
            self.rebuild_annotations();
            self.rebuild_moved(cx);
            self.sync_feed_find(cx);
            cx.notify();
            return;
        }
        let mut parsed: HashMap<SharedString, DiffFile> =
            if self.feed.files_generation == Some(spec.install_generation) {
                self.diff
                    .read(cx)
                    .files()
                    .iter()
                    .map(|file| (file.path().clone(), file.clone()))
                    .collect()
            } else {
                HashMap::new()
            };
        self.feed.loading = true;
        self.invalidate_feed_find(true, cx);
        if jobs.iter().all(|job| parsed.contains_key(&job.entry.path)) {
            let built = jobs
                .into_iter()
                .filter_map(|job| {
                    let file = parsed.remove(&job.entry.path)?;
                    Some((job.entry, file))
                })
                .collect();
            self.feed._task = Task::ready(());
            self.finish_feed(generation, spec, built, cx);
            return;
        }
        let patch = review.patch.clone();
        self.feed._task = cx.spawn(async move |this, cx| {
            let built = cx
                .background_spawn(async move {
                    let mut out = Vec::with_capacity(jobs.len());
                    for job in jobs {
                        if let Some(file) = parsed.remove(&job.entry.path) {
                            out.push((job.entry, file));
                            continue;
                        }
                        let Some(section) = patch.get(job.range.clone()) else {
                            continue;
                        };
                        let diff_file = model::parse_file(section)
                            .inspect_err(|err| log::warn!("{}: {err:#}", job.entry.path))
                            .ok();
                        if let Some(diff_file) = diff_file {
                            out.push((job.entry, diff_file));
                        }
                    }
                    out
                })
                .await;
            let _ = this.update(cx, |this, cx| this.finish_feed(generation, spec, built, cx));
        });
        cx.notify();
    }

    fn finish_feed(
        &mut self,
        generation: u64,
        spec: FeedSpec,
        built: Vec<(FeedEntry, DiffFile)>,
        cx: &mut Context<Self>,
    ) {
        if self.feed.generation != generation || !self.all_files_mode(cx) {
            return;
        }
        self.feed.loading = false;
        self.feed.files_generation = Some(spec.install_generation);
        self.feed.spec = Some(spec);
        self.feed.entries.clear();
        self.feed.items.clear();
        self.feed.by_file.clear();
        self.feed.by_path.clear();
        self.feed.collapsed.clear();
        self.feed.focus.reset();
        self.feed.sticky = None;

        let pending = self.feed.pending_scroll.take();
        let keep_expanded_file = match &pending {
            Some(PendingScroll::File(f)) | Some(PendingScroll::Line(f, _, _)) => Some(*f),
            None => self.current_file,
        };
        let collapse_viewed = settings(cx).collapse_viewed_files;
        let mut diff_files = Vec::with_capacity(built.len());
        let mut initially_collapsed = Vec::new();

        for (ix, (mut entry, diff_file)) in built.into_iter().enumerate() {
            let state = self.scope_state(entry.file, entry.scope_runs.as_deref());
            let collapsed = collapse_viewed
                && state == ViewedState::Viewed
                && keep_expanded_file != Some(entry.file);
            if collapsed {
                self.feed.collapsed.insert(entry.path.clone());
                initially_collapsed.push(entry.path.clone());
            }
            let expected_runs = self
                .review
                .as_ref()
                .and_then(|r| r.files.get(entry.file))
                .map_or(0, |f| f.changes.len());
            let file_scope = match entry.runs.as_ref() {
                Some(runs) if diff_file.change_run_count() == expected_runs => {
                    Some(self.diff_scope_for(entry.file, runs.clone()))
                }
                Some(_) => {
                    log::warn!(
                        "scope run count mismatch for {}: diff has {}, review has {}",
                        entry.path,
                        diff_file.change_run_count(),
                        expected_runs
                    );
                    entry.runs = None;
                    None
                }
                None => None,
            };
            self.feed.by_file.insert(entry.file, ix);
            self.feed.by_path.insert(entry.path.clone(), ix);
            self.feed.items.push(FeedItem {
                file: entry.file,
                collapsed,
            });
            self.feed.entries.push(entry);
            diff_files.push((diff_file, file_scope));
        }

        self.shown_runs = None;
        self.sync_diff_mode(cx);
        self.diff.update(cx, |state, cx| {
            state.set_files_with_scopes(diff_files, cx);
            state.set_all_files_collapsed(false, cx);
            if !initially_collapsed.is_empty() {
                state.set_files_collapsed(initially_collapsed, true, cx);
            }
        });
        self.rebuild_annotations();
        self.rebuild_moved(cx);

        let scrolled = pending.is_some_and(|scroll| self.apply_pending_scroll(scroll, true, cx));
        if !scrolled
            && let Some(file) = self
                .current_file
                .filter(|&f| self.feed.by_file.contains_key(&f))
                .or_else(|| self.feed.entries.first().map(|e| e.file))
        {
            if self.feed.index_of_file(file).is_some_and(|ix| ix > 0) {
                self.apply_pending_scroll(PendingScroll::File(file), true, cx);
            } else {
                self.current_file = Some(file);
                self.shown_at = Some(Instant::now());
                self.sync_feed_tree_selection(file, gpui::ScrollStrategy::Center, cx);
                self.request_blame(cx);
            }
        }
        self.sync_feed_find(cx);
        cx.emit(ReviewEvent::Changed);
        cx.notify();
    }

    fn feed_include_missing_file(&mut self, file: usize) -> bool {
        let mut changed = false;
        if self.unviewed_only {
            self.unviewed_only = false;
            changed = true;
        }
        if self.tree.file_node(file).is_none() && self.feed.extra_file != Some(file) {
            self.feed.extra_file = Some(file);
            changed = true;
        }
        changed
    }

    fn apply_pending_scroll(
        &mut self,
        scroll: PendingScroll,
        force_sync: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        match scroll {
            PendingScroll::File(file) => {
                let Some(ix) = self.feed.index_of_file(file) else {
                    if self.feed_include_missing_file(file) {
                        self.current_file = Some(file);
                        self.install_feed(Some(PendingScroll::File(file)), true, cx);
                        return true;
                    }
                    return false;
                };
                let path = self.feed.entries[ix].path.clone();
                self.feed.focus.pin(ix);
                self.feed.sticky = None;
                self.feed_set_collapsed(&path, false, cx);
                self.current_file = Some(file);
                self.shown_at = Some(Instant::now());
                self.diff
                    .update(cx, |state, cx| state.scroll_to_file(&path, cx));
                self.sync_feed_tree_selection(file, gpui::ScrollStrategy::Center, cx);
                self.request_blame(cx);
                true
            }
            PendingScroll::Line(file, position, reveal) => {
                let Some(ix) = self.feed.index_of_file(file) else {
                    if self.feed_include_missing_file(file) {
                        self.current_file = Some(file);
                        self.install_feed(
                            Some(PendingScroll::Line(file, position, reveal)),
                            true,
                            cx,
                        );
                        return true;
                    }
                    return false;
                };
                if !self.diff.read(cx).is_line_in_scope(&position) {
                    if self.feed_widen_for_line(file, position, reveal, cx) {
                        return true;
                    }
                    return self.apply_pending_scroll(PendingScroll::File(file), force_sync, cx);
                }
                let path = self.feed.entries[ix].path.clone();
                let file_changed = self.current_file != Some(file);
                self.feed.focus.pin(ix);
                self.feed.sticky = None;
                self.feed_set_collapsed(&path, false, cx);
                self.current_file = Some(file);
                if file_changed || self.shown_at.is_none() {
                    self.shown_at = Some(Instant::now());
                }
                self.diff.update(cx, |state, cx| match reveal {
                    LineReveal::Scroll => state.scroll_to_line(position, cx),
                    LineReveal::Jump => state.jump_to_line(position, cx),
                });
                if file_changed || force_sync {
                    self.sync_feed_tree_selection(file, gpui::ScrollStrategy::Center, cx);
                    self.request_blame(cx);
                }
                true
            }
        }
    }

    fn feed_widen_for_line(
        &mut self,
        file: usize,
        position: DiffLinePosition,
        reveal: LineReveal,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.unviewed_only {
            self.unviewed_only = false;
        } else if self.block_mode() && !self.whole_file {
            self.whole_file = true;
        } else {
            return false;
        }
        self.current_file = Some(file);
        self.install_feed(Some(PendingScroll::Line(file, position, reveal)), true, cx);
        true
    }

    pub(super) fn feed_has_pending_scroll(&self) -> bool {
        self.feed.pending_scroll.is_some()
    }

    pub(super) fn feed_set_pending_run(&mut self, file: usize, run: usize) {
        let Some(review) = self.review.as_ref() else {
            return;
        };
        let Some(shown) = review.files.get(file) else {
            return;
        };
        let Some(target) = shown.changes.get(run).copied() else {
            return;
        };
        let (side, line) = match target.anchor {
            LineKind::Context { new, .. } | LineKind::Added { new } => (DiffSide::Modified, new),
            LineKind::Removed { old } => (DiffSide::Original, old),
        };
        let position = DiffLinePosition::new(shown.path.clone(), side, line as usize);
        self.feed.pending_scroll = Some(PendingScroll::Line(file, position, LineReveal::Scroll));
        self.change_cursor = self
            .wanted_for(file)
            .map_or(Some(run), |runs| runs.iter().position(|&r| r == run));
        self.change_scrolled = false;
        self.cross_hint = None;
    }

    pub(super) fn feed_show_file(
        &mut self,
        file: usize,
        section: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = self.review.clone() else {
            return;
        };
        if file >= review.files.len() {
            return;
        }
        let from = self.current_section();
        let target = self.section_for(file, section);
        let section_changed = self.block_mode() && from != target;
        let entry_changed = self.current_file != Some(file) || section_changed;
        if entry_changed {
            if let Some(left) = self.current_file
                && settings(cx).auto_mark_viewed
            {
                self.auto_mark(left, from, cx);
            }
            self.shown_at = Some(Instant::now());
        }
        if self.block_mode() {
            if let Some(target) = target {
                self.feed.extra_file = None;
                self.overview.current = Some(self.overview.sections[target].key);
            } else if self.tree.file_node(file).is_none() {
                self.feed.extra_file = Some(file);
            }
        } else if self.tree.file_node(file).is_none() {
            self.feed.extra_file = Some(file);
        } else {
            self.feed.extra_file = None;
        }
        self.change_cursor = None;
        self.change_scrolled = false;
        self.cross_hint = None;
        self.current_file = Some(file);

        let spec_changed = self.feed.spec.as_ref() != Some(&self.feed_spec());
        if section_changed || spec_changed || self.feed.is_loading() {
            self.install_feed(Some(PendingScroll::File(file)), section_changed, cx);
            self.sync_feed_tree_selection(file, gpui::ScrollStrategy::Center, cx);
            cx.emit(ReviewEvent::Changed);
            cx.notify();
            return;
        }
        if let Some(ix) = self.feed.index_of_file(file) {
            let path = self.feed.entries[ix].path.clone();
            self.feed.focus.pin(ix);
            self.feed.sticky = None;
            self.feed_set_collapsed(&path, false, cx);
            self.diff
                .update(cx, |state, cx| state.scroll_to_file(&path, cx));
            self.sync_feed_tree_selection(file, gpui::ScrollStrategy::Center, cx);
            self.request_blame(cx);
        } else {
            if self.unviewed_only {
                self.unviewed_only = false;
            }
            if self.tree.file_node(file).is_none() {
                self.feed.extra_file = Some(file);
            }
            self.install_feed(Some(PendingScroll::File(file)), true, cx);
            self.sync_feed_tree_selection(file, gpui::ScrollStrategy::Center, cx);
        }
        cx.emit(ReviewEvent::Changed);
        cx.notify();
    }

    pub(super) fn feed_reveal_line(
        &mut self,
        file: usize,
        position: DiffLinePosition,
        reveal: LineReveal,
        cx: &mut Context<Self>,
    ) {
        let from = self.current_section();
        let target_section = self.section_for(file, None);
        let section_changed = self.block_mode() && from != target_section;
        if self.current_file != Some(file) || section_changed {
            if let Some(left) = self.current_file
                && settings(cx).auto_mark_viewed
            {
                self.auto_mark(left, from, cx);
            }
            self.shown_at = Some(Instant::now());
        }
        if self.block_mode() {
            if let Some(section) = target_section {
                self.feed.extra_file = None;
                self.overview.current = Some(self.overview.sections[section].key);
            } else if self.tree.file_node(file).is_none() {
                self.feed.extra_file = Some(file);
            }
        } else if self.tree.file_node(file).is_none() {
            self.feed.extra_file = Some(file);
        } else {
            self.feed.extra_file = None;
        }
        let spec_changed = self.feed.spec.as_ref() != Some(&self.feed_spec());
        if section_changed || spec_changed || self.feed.is_loading() {
            self.current_file = Some(file);
            self.install_feed(
                Some(PendingScroll::Line(file, position, reveal)),
                section_changed,
                cx,
            );
            return;
        }
        if self.feed.index_of_file(file).is_none() {
            if self.unviewed_only {
                self.unviewed_only = false;
            }
            if self.tree.file_node(file).is_none() {
                self.feed.extra_file = Some(file);
            }
            self.current_file = Some(file);
            self.install_feed(Some(PendingScroll::Line(file, position, reveal)), true, cx);
            return;
        }
        if !self.diff.read(cx).is_line_in_scope(&position) {
            if !self.feed_widen_for_line(file, position, reveal, cx) {
                self.apply_pending_scroll(PendingScroll::File(file), false, cx);
                cx.emit(ReviewEvent::Changed);
                cx.notify();
            }
            return;
        }
        self.apply_pending_scroll(PendingScroll::Line(file, position, reveal), false, cx);
        self.change_cursor = None;
        cx.emit(ReviewEvent::Changed);
        cx.notify();
    }

    pub(super) fn feed_note_scroll(&mut self, delta_y: f32, cx: &mut Context<Self>) {
        if self.all_files_mode(cx) {
            self.feed.focus.note_user_scroll(delta_y);
        }
    }

    pub(super) fn feed_note_hover(
        &mut self,
        position: Option<&DiffLinePosition>,
        cx: &mut Context<Self>,
    ) {
        if !self.all_files_mode(cx) || self.feed.is_loading() {
            return;
        }
        let Some(position) = position else {
            return;
        };
        let Some(ix) = self.feed.index_of_path(position.path()) else {
            return;
        };
        let prev = self.feed.focus.active();
        if let Some(next) = self.feed.focus.note_line_hover(ix, &self.feed.items)
            && Some(next) != prev
        {
            let file = self.feed.entries[next].file;
            if self.current_file != Some(file) {
                self.switch_active_feed_file(file, gpui::ScrollStrategy::Nearest, cx);
            }
        }
    }

    pub(super) fn feed_sync_frame(
        &mut self,
        viewport_top: f32,
        viewport_width: f32,
        viewport_height: f32,
        rem: f32,
        cx: &mut Context<Self>,
    ) {
        if !self.all_files_mode(cx) || self.feed.is_loading() || self.feed.entries.is_empty() {
            return;
        }
        let body_top = viewport_top + DIFF_BORDER;
        let body_width = (viewport_width - 2.0 * DIFF_BORDER).max(0.0);
        let body_height = (viewport_height - 2.0 * DIFF_BORDER).max(0.0);
        if self.feed.viewport_width > 0.0 && (self.feed.viewport_width - body_width).abs() >= 0.5 {
            self.feed.focus.suppress_next_scroll();
        }
        self.feed.viewport_width = body_width;
        let pad_v = 0.25 * rem;
        self.feed.viewport_height = body_height;
        self.feed.scratch_headers.clear();
        {
            let mut recorded = self.feed.frame_headers.borrow_mut();
            self.feed
                .scratch_headers
                .extend(recorded.drain(..).map(|(index, top, bottom)| {
                    let pad_top = pad_v + if index > 0 { 1.0 } else { 0.0 };
                    let pad_bottom = pad_v + 1.0;
                    HeaderRect {
                        index,
                        top: top - body_top - pad_top,
                        bottom: bottom - body_top + pad_bottom,
                    }
                }));
        }
        let active = self.feed.focus.sync_frame(
            &self.feed.items,
            &self.feed.scratch_headers,
            FeedViewport {
                height: body_height,
            },
        );
        let next_sticky = self
            .feed
            .focus
            .sticky_header(&self.feed.items, self.feed.sticky_height);
        let sticky_changed = match (self.feed.sticky, next_sticky) {
            (None, None) => false,
            (Some(a), Some(b)) => a.index != b.index || (a.top - b.top).abs() >= 0.5,
            _ => true,
        };
        if sticky_changed {
            self.feed.sticky = next_sticky;
        }
        if self.feed.focus.last_frame_delta().abs() > 0.5 {
            self.note_manual_scroll(cx);
        }
        let Some(active_ix) = active else {
            if sticky_changed {
                cx.notify();
            }
            return;
        };
        let Some(entry) = self.feed.entries.get(active_ix) else {
            if sticky_changed {
                cx.notify();
            }
            return;
        };
        let file = entry.file;
        if self.current_file != Some(file) {
            self.switch_active_feed_file(file, gpui::ScrollStrategy::Nearest, cx);
        } else if sticky_changed {
            cx.notify();
        }
    }

    fn switch_active_feed_file(
        &mut self,
        file: usize,
        strategy: gpui::ScrollStrategy,
        cx: &mut Context<Self>,
    ) {
        let from = self.current_section();
        if let Some(left) = self.current_file
            && settings(cx).auto_mark_viewed
        {
            self.auto_mark(left, from, cx);
        }
        self.shown_at = Some(Instant::now());
        self.change_cursor = None;
        self.change_scrolled = false;
        self.cross_hint = None;
        self.current_file = Some(file);
        self.sync_feed_tree_selection(file, strategy, cx);
        self.request_blame(cx);
        cx.emit(ReviewEvent::Changed);
        cx.notify();
    }

    fn sync_feed_tree_selection(
        &mut self,
        file: usize,
        strategy: gpui::ScrollStrategy,
        cx: &mut Context<Self>,
    ) {
        let target = self.current_section();
        if self.block_mode() {
            if let Some(target) = target
                && self.reveal_in_section(target, file)
            {
                self.rebuild_rows();
            }
        } else if let Some(node) = self.tree.file_node(file) {
            let mut changed = false;
            for ancestor in self.tree.ancestors(node) {
                changed |= self.collapsed.remove(&ancestor.path);
            }
            if changed {
                self.rebuild_rows();
            }
        }
        self.selected_row = self
            .rows
            .iter()
            .position(|r| r.file == Some(file) && target.is_none_or(|t| r.section == t))
            .or_else(|| self.rows.iter().position(|r| r.file == Some(file)));
        if let Some(row) = self.selected_row {
            self.reveal_tree_row(row, strategy, cx);
        }
    }

    pub(super) fn feed_handle_collapse_event(
        &mut self,
        path: &SharedString,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.all_files_mode(cx) {
            return;
        }
        self.feed.focus.suppress_next_scroll();
        let anchor = if collapsed {
            self.feed.index_of_path(path).map(|ix| {
                if self.current_file == Some(self.feed.entries[ix].file) {
                    self.shown_at = None;
                }
                self.feed
                    .focus
                    .plan_collapse(ix, None, self.feed.viewport())
            })
        } else {
            if let Some(ix) = self.feed.index_of_path(path)
                && self.current_file == Some(self.feed.entries[ix].file)
                && self.shown_at.is_none()
            {
                self.shown_at = Some(Instant::now());
            }
            None
        };
        self.feed.set_collapsed_flag(path, collapsed);
        if matches!(anchor, Some(CollapseAnchor::AnchorCollapsedHeader(_))) {
            let path = path.clone();
            self.diff
                .update(cx, |state, cx| state.scroll_to_file(&path, cx));
        }
        cx.notify();
    }

    pub(super) fn feed_toggle_header_collapse(
        &mut self,
        path: &SharedString,
        cx: &mut Context<Self>,
    ) {
        if !self.all_files_mode(cx) {
            return;
        }
        self.feed.focus.suppress_next_scroll();
        let collapsed = !self.feed.collapsed.contains(path);
        let anchor = if collapsed {
            self.feed.index_of_path(path).map(|ix| {
                if self.current_file == Some(self.feed.entries[ix].file) {
                    self.shown_at = None;
                }
                self.feed
                    .focus
                    .plan_collapse(ix, None, self.feed.viewport())
            })
        } else {
            if let Some(ix) = self.feed.index_of_path(path)
                && self.current_file == Some(self.feed.entries[ix].file)
                && self.shown_at.is_none()
            {
                self.shown_at = Some(Instant::now());
            }
            None
        };
        self.feed.set_collapsed_flag(path, collapsed);
        self.diff.update(cx, |state, cx| {
            state.set_file_collapsed(path, collapsed, cx);
            if matches!(anchor, Some(CollapseAnchor::AnchorCollapsedHeader(_))) {
                state.scroll_to_file(path, cx);
            }
        });
        cx.notify();
    }

    pub(super) fn feed_set_collapsed(
        &mut self,
        path: &SharedString,
        collapsed: bool,
        cx: &mut Context<Self>,
    ) {
        let currently = self.feed.collapsed.contains(path);
        if currently == collapsed {
            return;
        }
        self.feed.focus.suppress_next_scroll();
        self.feed.set_collapsed_flag(path, collapsed);
        self.diff.update(cx, |state, cx| {
            state.set_file_collapsed(path, collapsed, cx)
        });
    }

    pub(super) fn feed_set_all_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        if !self.all_files_mode(cx) || self.feed.entries.is_empty() {
            return;
        }
        self.feed.focus.suppress_next_scroll();
        if collapsed {
            self.shown_at = None;
            self.feed.sticky = None;
            self.feed.collapsed = self
                .feed
                .entries
                .iter()
                .map(|entry| entry.path.clone())
                .collect();
        } else {
            if self.shown_at.is_none() && self.current_file.is_some() {
                self.shown_at = Some(Instant::now());
            }
            self.feed.collapsed.clear();
        }
        for item in &mut self.feed.items {
            item.collapsed = collapsed;
        }
        self.diff
            .update(cx, |state, cx| state.set_all_files_collapsed(collapsed, cx));
        cx.notify();
    }

    pub(super) fn feed_toggle_file_viewed(&mut self, file: usize, cx: &mut Context<Self>) {
        let runs = if self.whole_file {
            None
        } else {
            self.entry_runs(self.current_section(), file)
                .map(<[usize]>::to_vec)
        };
        let advance = self.current_file == Some(file);
        self.toggle_scope_viewed(file, runs, advance, cx);
    }

    pub(super) fn feed_after_viewed_toggle(
        &mut self,
        file: usize,
        marking_viewed: bool,
        advance: bool,
        cx: &mut Context<Self>,
    ) {
        let collapse_viewed = settings(cx).collapse_viewed_files;
        let feed_ix = self.feed.index_of_file(file);
        let should_advance = marking_viewed
            && advance
            && self.current_file == Some(file)
            && settings(cx).advance_on_viewed;

        let next_entry = if should_advance {
            if self.block_mode() {
                self.next_unviewed_entry()
                    .map(|(section, next)| (Some(section), next))
            } else {
                self.next_unviewed_after(file).map(|next| (None, next))
            }
        } else {
            None
        };

        let same_feed_next = next_entry.and_then(|(section, next)| {
            if self.block_mode() && section != self.current_section() {
                None
            } else {
                self.feed.index_of_file(next)
            }
        });

        let anchor = feed_ix.map(|ix| {
            self.feed
                .focus
                .plan_collapse(ix, same_feed_next, self.feed.viewport())
        });

        if collapse_viewed && let Some(ix) = feed_ix {
            let entry = &self.feed.entries[ix];
            let path = entry.path.clone();
            let collapsed =
                self.scope_state(file, entry.scope_runs.as_deref()) == ViewedState::Viewed;
            self.feed_set_collapsed(&path, collapsed, cx);
        }

        if let Some((next_section, next_file)) = next_entry {
            if let Some(next_ix) = same_feed_next {
                let next_path = self.feed.entries[next_ix].path.clone();
                self.feed.focus.pin(next_ix);
                self.feed_set_collapsed(&next_path, false, cx);
                self.shown_at = Some(Instant::now());
                self.change_cursor = None;
                self.change_scrolled = false;
                self.cross_hint = None;
                self.current_file = Some(next_file);
                self.sync_feed_tree_selection(next_file, gpui::ScrollStrategy::Center, cx);
                self.request_blame(cx);
                if collapse_viewed {
                    match anchor {
                        Some(CollapseAnchor::KeepPosition) => {}
                        Some(CollapseAnchor::AnchorCollapsedHeader(collapsed_ix)) => {
                            let path = self.feed.entries[collapsed_ix].path.clone();
                            self.feed.sticky = None;
                            self.diff
                                .update(cx, |state, cx| state.scroll_to_file(&path, cx));
                        }
                        Some(CollapseAnchor::ScrollToFile(target_ix)) => {
                            let path = self.feed.entries[target_ix].path.clone();
                            self.feed.sticky = None;
                            self.diff
                                .update(cx, |state, cx| state.scroll_to_file(&path, cx));
                        }
                        None => {
                            self.feed.sticky = None;
                            self.diff
                                .update(cx, |state, cx| state.scroll_to_file(&next_path, cx));
                        }
                    }
                } else {
                    self.feed.sticky = None;
                    self.diff
                        .update(cx, |state, cx| state.scroll_to_file(&next_path, cx));
                }
                cx.emit(ReviewEvent::Changed);
                cx.notify();
            } else {
                match next_section {
                    Some(section) => self.show_entry(section, next_file, cx),
                    None => self.show_file(next_file, cx),
                }
            }
        } else if marking_viewed
            && collapse_viewed
            && let Some(CollapseAnchor::AnchorCollapsedHeader(collapsed_ix)) = anchor
        {
            let path = self.feed.entries[collapsed_ix].path.clone();
            self.diff
                .update(cx, |state, cx| state.scroll_to_file(&path, cx));
        }
    }

    pub(super) fn feed_sync_viewed_collapse(
        &mut self,
        files: &[usize],
        expand_unviewed: bool,
        cx: &mut Context<Self>,
    ) {
        if !self.all_files_mode(cx) || !settings(cx).collapse_viewed_files || self.feed.is_empty() {
            return;
        }
        let mut to_collapse = Vec::new();
        let mut to_expand = Vec::new();
        for &file in files {
            let Some(ix) = self.feed.index_of_file(file) else {
                continue;
            };
            let entry = &self.feed.entries[ix];
            let viewed = self.scope_state(file, entry.scope_runs.as_deref()) == ViewedState::Viewed;
            let collapsed = self.feed.collapsed.contains(&entry.path);
            if viewed && !collapsed {
                to_collapse.push(entry.path.clone());
            } else if expand_unviewed && !viewed && collapsed {
                to_expand.push(entry.path.clone());
            }
        }
        if !to_collapse.is_empty() {
            self.feed.focus.suppress_next_scroll();
            for path in &to_collapse {
                self.feed.set_collapsed_flag(path, true);
            }
            self.diff.update(cx, |state, cx| {
                state.set_files_collapsed(to_collapse, true, cx)
            });
        }
        if !to_expand.is_empty() {
            self.feed.focus.suppress_next_scroll();
            for path in &to_expand {
                self.feed.set_collapsed_flag(path, false);
            }
            self.diff.update(cx, |state, cx| {
                state.set_files_collapsed(to_expand, false, cx)
            });
        }
    }

    pub(super) fn render_sticky_header(
        &self,
        view: &Entity<ReviewView>,
        cx: &App,
    ) -> Option<AnyElement> {
        if !self.all_files_mode(cx) || self.feed.is_loading() {
            return None;
        }
        let sticky = self.feed.sticky?;
        let entry = self.feed.entries.get(sticky.index)?;
        if self.feed.collapsed.contains(&entry.path) {
            return None;
        }
        let collapse_path = entry.path.clone();
        let collapse_view = view.clone();
        let measure_view = view.clone();
        let at_rest = sticky.top.abs() < 0.5;
        let theme = cx.theme();
        let header_content = feed_header_row(self, view, entry, true, cx);

        Some(
            div()
                .id("feed-sticky-clip")
                .absolute()
                .top(px(DIFF_BORDER))
                .left(px(DIFF_BORDER))
                .right(px(DIFF_BORDER + SCROLLBAR_TRACK_WIDTH))
                .overflow_hidden()
                .child(
                    div()
                        .id("feed-sticky-header")
                        .relative()
                        .w_full()
                        .mt(px(sticky.top))
                        .bg(theme.background)
                        .border_b_1()
                        .border_color(theme.border)
                        .block_mouse_except_scroll()
                        .child(
                            h_flex()
                                .w_full()
                                .min_w_0()
                                .pl_1()
                                .pr_0()
                                .py_1()
                                .gap_1()
                                .child(
                                    Button::new("sticky-collapse-file")
                                        .ghost()
                                        .xsmall()
                                        .icon(IconName::ChevronDown)
                                        .on_click(move |_, _, cx| {
                                            collapse_view.update(cx, |this, cx| {
                                                this.feed_toggle_header_collapse(&collapse_path, cx)
                                            });
                                        }),
                                )
                                .child(div().flex_1().min_w_0().child(header_content)),
                        )
                        .child(
                            canvas(
                                |_, _, _| {},
                                move |bounds, _, _, cx| {
                                    if at_rest {
                                        let h = f32::from(bounds.size.height);
                                        measure_view.update(cx, |this, _| {
                                            if h > 0.0 && (this.feed.sticky_height - h).abs() >= 0.5
                                            {
                                                this.feed.sticky_height = h;
                                            }
                                        });
                                    }
                                },
                            )
                            .absolute()
                            .inset_0(),
                        ),
                )
                .into_any_element(),
        )
    }

    pub(super) fn feed_annotation_files(&self) -> Vec<usize> {
        self.feed.entries.iter().map(|e| e.file).collect()
    }
}

pub(super) fn render_feed_header(
    view: &Entity<ReviewView>,
    document: &DiffFile,
    cx: &App,
) -> AnyElement {
    let this = view.read(cx);
    let Some((feed_ix, entry)) = this.feed.entry_by_path(document.path()) else {
        return div().child(document.path().clone()).into_any_element();
    };
    let headers = this.feed.frame_headers();

    div()
        .relative()
        .w_full()
        .min_w_0()
        .child(feed_header_row(this, view, entry, false, cx))
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, _, _| {
                    headers.borrow_mut().push((
                        feed_ix,
                        f32::from(bounds.top()),
                        f32::from(bounds.bottom()),
                    ));
                },
            )
            .absolute()
            .inset_0(),
        )
        .into_any_element()
}

fn feed_header_row(
    this: &ReviewView,
    view: &Entity<ReviewView>,
    entry: &FeedEntry,
    sticky: bool,
    cx: &App,
) -> AnyElement {
    let file = entry.file;
    let path = entry.path.clone();
    let name_start = entry.name_start;
    let status = entry.status;
    let additions = entry.additions.clone();
    let deletions = entry.deletions.clone();
    let renamed_from = entry.renamed_from.clone();
    let state = this.scope_state(file, entry.scope_runs.as_deref());
    let viewed = state == ViewedState::Viewed;
    let partial = state == ViewedState::Partial;
    let active = this.current_file == Some(file);
    let strike = viewed && settings(cx).strike_viewed;

    let s = tr();
    let theme = cx.theme();
    let (icon, color) = status_icon(status, cx);
    let tag = match status {
        FileStatus::Added => Some((s.file_added_tag.clone(), theme.green)),
        FileStatus::Deleted => Some((s.file_deleted_tag.clone(), theme.red)),
        FileStatus::Renamed if renamed_from.is_some() => {
            Some((s.file_renamed_tag.clone(), theme.blue))
        }
        _ => None,
    };
    let dir = (name_start > 0).then(|| {
        (
            0..name_start,
            HighlightStyle {
                color: Some(theme.muted_foreground),
                ..Default::default()
            },
        )
    });
    let toggle_collapse_view = view.clone();
    let toggle_view = view.clone();
    let full_path = path.clone();
    let collapse_path = path.clone();
    let viewed_label = this.feed.viewed_label(active);

    h_flex()
        .id((
            if sticky {
                "sticky-feed-header"
            } else {
                "feed-header"
            },
            file,
        ))
        .w_full()
        .min_w_0()
        .gap_2()
        .items_center()
        .child(
            h_flex()
                .id((
                    if sticky {
                        "sticky-feed-select"
                    } else {
                        "feed-header-select"
                    },
                    file,
                ))
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .items_center()
                .cursor_pointer()
                .on_click(move |_, _, cx| {
                    toggle_collapse_view.update(cx, |this, cx| {
                        this.feed_toggle_header_collapse(&collapse_path, cx)
                    });
                })
                .child(Icon::new(icon).small().text_color(color))
                .child(
                    div()
                        .id((
                            if sticky {
                                "sticky-feed-path"
                            } else {
                                "feed-path"
                            },
                            file,
                        ))
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_ellipsis_start()
                        .text_sm()
                        .map(|el| {
                            if active {
                                el.font_semibold()
                            } else {
                                el.font_medium()
                            }
                        })
                        .text_color(if active {
                            theme.foreground
                        } else {
                            theme.muted_foreground
                        })
                        .when(strike, |el| el.line_through())
                        .child(StyledText::new(path).with_highlights(dir))
                        .tooltip(move |window, cx| {
                            Tooltip::new(full_path.clone()).build(window, cx)
                        }),
                )
                .children(additions.map(|text| {
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.success)
                        .child(text)
                }))
                .children(deletions.map(|text| {
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(text)
                }))
                .children(tag.map(|(text, color)| {
                    div()
                        .id((
                            if sticky {
                                "sticky-feed-tag"
                            } else {
                                "feed-tag"
                            },
                            file,
                        ))
                        .flex_none()
                        .px_1()
                        .rounded(theme.radius)
                        .bg(color.opacity(0.12))
                        .text_xs()
                        .text_color(color)
                        .child(text)
                        .when_some(renamed_from, |el, from| {
                            el.tooltip(move |window, cx| {
                                Tooltip::new(tr().renamed_from(&from)).build(window, cx)
                            })
                        })
                }))
                .when(partial, |el| {
                    el.child(div().flex_none().size(px(6.)).rounded_full().bg(theme.blue))
                }),
        )
        .child(
            Button::new((
                if sticky {
                    "sticky-feed-viewed"
                } else {
                    "feed-viewed"
                },
                file,
            ))
            .xsmall()
            .flex_none()
            .map(|button| {
                if viewed {
                    button.success()
                } else if active {
                    button.outline()
                } else {
                    button.ghost()
                }
            })
            .icon(Icon::new(match state {
                ViewedState::Viewed => Icons::SquareCheck,
                ViewedState::Partial => Icons::SquareMinus,
                ViewedState::Unviewed => Icons::Square,
            }))
            .label(viewed_label)
            .tooltip(if viewed {
                s.mark_unviewed.clone()
            } else {
                s.mark_viewed.clone()
            })
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                toggle_view.update(cx, |this, cx| this.feed_toggle_file_viewed(file, cx));
            }),
        )
        .into_any_element()
}
