use gpui::{
    AnyElement, App, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    SharedString, StatefulInteractiveElement as _, Styled as _, div, px,
};
use gpui_component::{
    ActiveTheme as _, Icon, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    tooltip::Tooltip,
};
use review_core::{Change, ViewedStore, run_fingerprint};
use ui_components::diff::DiffLinePosition;
use ui_resources::Icons;

use super::ReviewView;
use super::model::LoadedReview;
use crate::localization::tr;

pub(super) const SCOPE_CONTEXT: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ViewedState {
    Unviewed,
    Partial,
    Viewed,
}

pub(super) fn viewed_state(
    review: &LoadedReview,
    store: &ViewedStore,
) -> (Vec<bool>, Vec<Vec<bool>>) {
    files_viewed(
        review.files.iter().map(|file| {
            (
                file.path.as_ref(),
                file.fingerprint.as_str(),
                file.run_keys.as_slice(),
            )
        }),
        store,
    )
}

pub(super) fn files_viewed<'a>(
    files: impl IntoIterator<Item = (&'a str, &'a str, &'a [String])>,
    store: &ViewedStore,
) -> (Vec<bool>, Vec<Vec<bool>>) {
    let mut viewed = Vec::new();
    let mut runs = Vec::new();
    for (path, fingerprint, keys) in files {
        let covered = store.is_viewed(path, fingerprint);
        let marks: Vec<bool> = keys
            .iter()
            .map(|key| covered || store.is_run_viewed(path, key))
            .collect();
        viewed.push(covered || (!marks.is_empty() && marks.iter().all(|m| *m)));
        runs.push(marks);
    }
    (viewed, runs)
}

pub(super) struct MarkedFile<'a> {
    pub path: &'a str,
    pub fingerprint: &'a str,
    pub run_keys: &'a [String],
    pub runs_viewed: &'a [bool],
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct MarkPlan {
    pub add: Vec<(String, String)>,
    pub remove: Vec<(String, String)>,
    pub complete: bool,
}

pub(super) fn plan_marks(
    store: &ViewedStore,
    file: MarkedFile<'_>,
    runs: Option<&[usize]>,
    viewed: bool,
) -> MarkPlan {
    let count = file.run_keys.len();
    let chosen: Vec<usize> = match runs {
        Some(runs) if count > 0 => runs.iter().copied().filter(|&r| r < count).collect(),
        _ => (0..count).collect(),
    };
    let whole = runs.is_none() || count == 0;
    let path = file.path.to_owned();
    let run_mark = |r: usize| (path.clone(), run_fingerprint(&file.run_keys[r]));
    let mut plan = MarkPlan::default();
    if viewed {
        plan.add.extend(chosen.iter().map(|&r| run_mark(r)));
        plan.complete = whole
            || (0..count)
                .all(|r| chosen.contains(&r) || file.runs_viewed.get(r).copied().unwrap_or(false));
        if plan.complete {
            plan.add.push((path.clone(), file.fingerprint.to_owned()));
        }
        return plan;
    }
    plan.remove.extend(chosen.iter().map(|&r| run_mark(r)));
    if store.is_viewed(file.path, file.fingerprint) {
        let covering = store.covering_marks(file.path, file.fingerprint);
        if covering.is_empty() {
            plan.remove
                .push((path.clone(), file.fingerprint.to_owned()));
        }
        plan.remove.extend(covering);
        if !whole {
            plan.add
                .extend((0..count).filter(|r| !chosen.contains(r)).map(run_mark));
        }
    }
    plan
}

pub(super) fn kept_keys(
    path: &SharedString,
    fingerprint: &str,
    run_keys: &[String],
    runs: Option<&[usize]>,
) -> Vec<(SharedString, String)> {
    if run_keys.is_empty() {
        return vec![(path.clone(), fingerprint.to_owned())];
    }
    let keys: Vec<&String> = match runs {
        Some(runs) => runs.iter().filter_map(|&r| run_keys.get(r)).collect(),
        None => run_keys.iter().collect(),
    };
    keys.into_iter()
        .map(|key| (path.clone(), run_fingerprint(key)))
        .collect()
}

pub(super) fn state_of(marks: impl IntoIterator<Item = bool>) -> ViewedState {
    let (mut any, mut all, mut count) = (false, true, 0usize);
    for mark in marks {
        any |= mark;
        all &= mark;
        count += 1;
    }
    match (count, any, all) {
        (0, _, _) => ViewedState::Unviewed,
        (_, _, true) => ViewedState::Viewed,
        (_, true, false) => ViewedState::Partial,
        _ => ViewedState::Unviewed,
    }
}

pub(super) fn wanted_runs(
    count: usize,
    block: Option<&[usize]>,
    unviewed: Option<&[usize]>,
) -> Option<Vec<usize>> {
    let runs: Option<Vec<usize>> = match (block, unviewed) {
        (None, None) => None,
        (Some(block), None) => Some(block.to_vec()),
        (None, Some(unviewed)) => Some(unviewed.to_vec()),
        (Some(block), Some(unviewed)) => Some(
            block
                .iter()
                .copied()
                .filter(|run| unviewed.contains(run))
                .collect(),
        ),
    };
    runs.filter(|runs| count > 0 && !(runs.len() == count && (0..count).all(|r| runs.contains(&r))))
}

impl ReviewView {
    pub(super) fn refresh_viewed(&mut self, cx: &App) -> bool {
        let Some(review) = self.review.clone() else {
            return false;
        };
        let store = self.viewed_store.read(cx).store();
        let (viewed, runs) = viewed_state(&review, store);
        let changed = viewed != self.viewed || runs != self.runs_viewed;
        self.viewed = viewed;
        self.runs_viewed = runs;
        if changed {
            self.invalidate_overview_markers();
        }
        changed
    }

    pub(super) fn entry_runs(&self, section: Option<usize>, file: usize) -> Option<&[usize]> {
        self.overview
            .sections
            .get(section?)?
            .runs
            .get(&file)
            .map(Vec::as_slice)
            .filter(|runs| !runs.is_empty())
    }

    pub(super) fn scope_state(&self, file: usize, runs: Option<&[usize]>) -> ViewedState {
        if self.viewed.get(file).copied().unwrap_or(false) {
            return ViewedState::Viewed;
        }
        let marks = self.runs_viewed.get(file).map(Vec::as_slice).unwrap_or(&[]);
        match runs {
            Some(runs) => state_of(runs.iter().map(|&r| marks.get(r).copied().unwrap_or(false))),
            None => state_of(marks.iter().copied()),
        }
    }

    pub(super) fn entry_viewed(&self, section: Option<usize>, file: usize) -> bool {
        self.scope_state(file, self.entry_runs(section, file)) == ViewedState::Viewed
    }

    pub(super) fn file_partial(&self, file: usize) -> bool {
        self.scope_state(file, None) == ViewedState::Partial
    }

    pub(super) fn current_scope(&self) -> Option<&[usize]> {
        let file = self.current_file?;
        if self.whole_file {
            return None;
        }
        self.entry_runs(self.current_section(), file)
    }

    pub(super) fn current_state(&self) -> ViewedState {
        match self.current_file {
            Some(file) => self.scope_state(file, self.current_scope()),
            None => ViewedState::Unviewed,
        }
    }

    pub(super) fn toggle_current_viewed(&mut self, cx: &mut Context<Self>) {
        let Some(file) = self.current_file else {
            return;
        };
        let runs = self.current_scope().map(<[usize]>::to_vec);
        self.toggle_scope_viewed(file, runs, true, cx);
    }

    pub(super) fn toggle_scope_viewed(
        &mut self,
        file: usize,
        runs: Option<Vec<usize>>,
        advance: bool,
        cx: &mut Context<Self>,
    ) {
        let viewed = self.scope_state(file, runs.as_deref()) == ViewedState::Viewed;
        if self.all_files_mode(cx) {
            self.mark_with_collapse(&[(file, runs)], !viewed, false, cx);
            self.feed_after_viewed_toggle(file, !viewed, advance, cx);
            return;
        }
        self.mark(&[(file, runs)], !viewed, cx);
        if !viewed
            && advance
            && self.current_file == Some(file)
            && super::settings(cx).advance_on_viewed
        {
            if self.block_mode() {
                if let Some((section, next)) = self.next_unviewed_entry() {
                    self.show_entry(section, next, cx);
                }
            } else if let Some(next) = self.next_unviewed_after(file) {
                self.show_file(next, cx);
            }
        }
    }

    pub(super) fn mark(
        &mut self,
        items: &[(usize, Option<Vec<usize>>)],
        viewed: bool,
        cx: &mut Context<Self>,
    ) {
        self.mark_with_collapse(items, viewed, true, cx);
    }

    pub(super) fn mark_with_collapse(
        &mut self,
        items: &[(usize, Option<Vec<usize>>)],
        viewed: bool,
        sync_collapse: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(review) = self.review.clone() else {
            return;
        };
        let mut plan = MarkPlan::default();
        let mut touched: Vec<usize> = Vec::new();
        {
            let store = self.viewed_store.read(cx).store();
            for (file, runs) in items {
                let Some(shown) = review.files.get(*file) else {
                    continue;
                };
                touched.push(*file);
                let marks = self
                    .runs_viewed
                    .get(*file)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let file_plan = plan_marks(
                    store,
                    MarkedFile {
                        path: &shown.path,
                        fingerprint: &shown.fingerprint,
                        run_keys: &shown.run_keys,
                        runs_viewed: marks,
                    },
                    runs.as_deref(),
                    viewed,
                );
                let kept = kept_keys(
                    &shown.path,
                    &shown.fingerprint,
                    &shown.run_keys,
                    runs.as_deref(),
                );
                for key in kept {
                    if viewed {
                        self.kept_unviewed.remove(&key);
                    } else {
                        self.kept_unviewed.insert(key);
                    }
                }
                plan.add.extend(file_plan.add);
                plan.remove.extend(file_plan.remove);
            }
        }
        self.viewed_store.update(cx, |store, cx| {
            if !plan.remove.is_empty() {
                let marks: Vec<(&str, &str)> = plan
                    .remove
                    .iter()
                    .map(|(p, f)| (p.as_str(), f.as_str()))
                    .collect();
                store.set(&marks, false, cx);
            }
            if !plan.add.is_empty() {
                let marks: Vec<(&str, &str)> = plan
                    .add
                    .iter()
                    .map(|(p, f)| (p.as_str(), f.as_str()))
                    .collect();
                store.set(&marks, true, cx);
            }
        });
        self.refresh_viewed(cx);
        self.after_marking(&touched, viewed, sync_collapse, cx);
    }

    pub(super) fn is_kept_unviewed(&self, file: usize, runs: Option<&[usize]>) -> bool {
        self.review
            .as_ref()
            .and_then(|review| review.files.get(file))
            .is_some_and(|shown| {
                kept_keys(&shown.path, &shown.fingerprint, &shown.run_keys, runs)
                    .iter()
                    .any(|key| self.kept_unviewed.contains(key))
            })
    }

    pub(super) fn unviewed_runs(&self, file: usize) -> Option<Vec<usize>> {
        match self.scope_state(file, None) {
            ViewedState::Viewed => Some(Vec::new()),
            ViewedState::Partial => {
                let marks = self.runs_viewed.get(file)?;
                Some((0..marks.len()).filter(|&r| !marks[r]).collect())
            }
            _ => None,
        }
    }

    pub(super) fn wanted_for(&self, file: usize) -> Option<Vec<usize>> {
        let count = self.review.as_ref()?.files.get(file)?.changes.len();
        let block = (!self.whole_file)
            .then(|| self.entry_runs(self.current_section(), file))
            .flatten();
        let unviewed = if self.unviewed_only {
            self.unviewed_runs(file)
        } else {
            None
        };
        wanted_runs(count, block, unviewed.as_deref())
    }

    pub(super) fn install_content(&mut self, file: usize, cx: &mut Context<Self>) {
        let Some(review) = self.review.clone() else {
            return;
        };
        let wanted = self.wanted_for(file);
        let (diff_file, wanted) = match wanted {
            None => (review.diff_file(file), None),
            Some(runs) if runs.is_empty() => (None, Some(runs)),
            Some(runs) => match review.diff_file_runs(file, &runs, SCOPE_CONTEXT) {
                Some(part) => (Some(part), Some(runs)),
                None => (review.diff_file(file), None),
            },
        };
        self.shown_runs = wanted;
        self.sync_diff_mode(cx);
        self.diff
            .update(cx, |state, cx| state.set_files(diff_file, cx));
    }

    pub(super) fn sync_scope(&mut self, cx: &mut Context<Self>) -> bool {
        if self.all_files_mode(cx) {
            let target = if self.feed.is_loading() && self.feed_has_pending_scroll() {
                self.feed.pending_scroll()
            } else {
                self.current_file.map(super::feed::PendingScroll::File)
            };
            self.install_feed(target, false, cx);
            return true;
        }
        let Some(file) = self.current_file else {
            return false;
        };
        if self.wanted_for(file) == self.shown_runs {
            return false;
        }
        self.change_cursor = None;
        self.change_scrolled = false;
        self.install_content(file, cx);
        self.rebuild_annotations();
        self.rebuild_moved(cx);
        self.request_blame(cx);
        self.sync_find(cx);
        true
    }

    pub(super) fn nothing_unviewed(&self) -> bool {
        if self.feed_mode_active {
            self.unviewed_only && !self.feed.is_loading() && self.feed.is_empty()
        } else {
            self.shown_runs.as_ref().is_some_and(Vec::is_empty)
        }
    }

    pub(super) fn shown_changes(&self, file: usize) -> Vec<Change> {
        let Some(shown) = self
            .review
            .as_ref()
            .and_then(|review| review.files.get(file))
        else {
            return Vec::new();
        };
        let runs = if self.feed_mode_active {
            if !self.feed.is_loading() && self.feed.index_of_file(file).is_none() {
                return Vec::new();
            }
            self.feed.runs_for(file)
        } else {
            self.shown_runs
                .as_deref()
                .filter(|_| self.current_file == Some(file))
        };
        match runs {
            Some(runs) => runs
                .iter()
                .filter_map(|&run| shown.changes.get(run).copied())
                .collect(),
            None => shown.changes.clone(),
        }
    }

    pub(super) fn shown_index(&self, file: usize, run: usize) -> Option<usize> {
        let runs = if self.feed_mode_active {
            if !self.feed.is_loading() && self.feed.index_of_file(file).is_none() {
                return None;
            }
            self.feed.runs_for(file)
        } else {
            self.shown_runs
                .as_deref()
                .filter(|_| self.current_file == Some(file))
        };
        match runs {
            Some(runs) => runs.iter().position(|&r| r == run),
            None => Some(run),
        }
    }

    pub(super) fn toggle_unviewed_only(&mut self, cx: &mut Context<Self>) {
        self.unviewed_only = !self.unviewed_only;
        self.sync_scope(cx);
        cx.notify();
    }

    pub(super) fn toggle_whole_file(&mut self, cx: &mut Context<Self>) {
        self.whole_file = !self.whole_file;
        self.sync_scope(cx);
        cx.notify();
    }

    pub(super) fn widen_for(&mut self, position: &DiffLinePosition, cx: &mut Context<Self>) {
        let shown = |this: &Self, cx: &App| {
            this.shown_runs.is_none() || this.diff.read(cx).has_line(position)
        };
        if shown(self, cx) {
            return;
        }
        if self.unviewed_only {
            self.unviewed_only = false;
            self.sync_scope(cx);
            if shown(self, cx) {
                return;
            }
        }
        self.whole_file = true;
        self.sync_scope(cx);
    }

    pub(super) fn reveal_line(
        &mut self,
        file: usize,
        position: DiffLinePosition,
        cx: &mut Context<Self>,
    ) {
        if self.all_files_mode(cx) {
            self.feed_reveal_line(file, position, cx);
            return;
        }
        if self.current_file != Some(file) {
            self.show_file(file, cx);
        }
        self.show_markdown_code(cx);
        self.widen_for(&position, cx);
        self.change_cursor = None;
        self.diff
            .update(cx, |state, cx| state.scroll_to_line(position, cx));
    }

    fn has_partial_block_runs(&self, file: usize, all_files: bool) -> bool {
        let Some(review) = self.review.as_ref() else {
            return false;
        };
        if all_files {
            return self
                .current_section()
                .and_then(|section| self.overview.sections.get(section))
                .is_some_and(|section| {
                    section.runs.iter().any(|(&f, runs)| {
                        !runs.is_empty()
                            && review
                                .files
                                .get(f)
                                .is_some_and(|shown| runs.len() < shown.changes.len())
                    })
                });
        }
        self.entry_runs(self.current_section(), file)
            .is_some_and(|runs| {
                review
                    .files
                    .get(file)
                    .is_some_and(|shown| runs.len() < shown.changes.len())
            })
    }

    pub(super) fn render_scope_toggles(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let file = self.current_file?;
        let s = tr();
        let all_files = self.all_files_mode(cx);
        let block = self.block_mode()
            && ((all_files && self.whole_file) || self.has_partial_block_runs(file, all_files));
        let since =
            self.unviewed_only || self.file_partial(file) || (all_files && self.viewed_count() > 0);
        if !block && !since {
            return None;
        }
        let mut row = gpui_component::h_flex().gap_1();
        if block {
            row = row.child(
                Button::new("whole-file")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Icons::FileDiff))
                    .label(s.whole_file_label.clone())
                    .selected(self.whole_file)
                    .tooltip(if self.whole_file {
                        s.whole_file_on.clone()
                    } else {
                        s.whole_file_off.clone()
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_whole_file(cx))),
            );
        }
        if since {
            row = row.child(
                Button::new("unviewed-only")
                    .ghost()
                    .xsmall()
                    .icon(Icon::new(Icons::FileClock))
                    .label(s.unviewed_label.clone())
                    .selected(self.unviewed_only)
                    .tooltip(if self.unviewed_only {
                        s.unviewed_on.clone()
                    } else {
                        s.unviewed_off.clone()
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_unviewed_only(cx))),
            );
        }
        Some(row.into_any_element())
    }

    pub(super) fn render_partial_badge(&self, ix: usize, cx: &App) -> AnyElement {
        div()
            .id(("tree-partial", ix))
            .flex_none()
            .size_3()
            .flex()
            .items_center()
            .justify_center()
            .child(div().size(px(6.)).rounded_full().bg(cx.theme().blue))
            .tooltip(|window, cx| Tooltip::new(tr().partial_tooltip.clone()).build(window, cx))
            .into_any_element()
    }
}
