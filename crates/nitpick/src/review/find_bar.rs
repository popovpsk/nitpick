use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, Hsla, InteractiveElement as _, IntoElement,
    KeyDownEvent, MouseButton, ParentElement as _, SharedString, Styled as _, Subscription, Task,
    Window, div, prelude::FluentBuilder as _, px,
};
use gpui_component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Enter, InputEvent, Textarea, TextareaState},
};
use review_core::{LineKind, LineMap, Side};
use ui_components::diff::{
    DiffDecoration, DiffLinePosition, DiffLineRange, DiffOverviewLane, DiffOverviewMarker, DiffSide,
};

use super::find_match::{
    FindText, Hit, TextSource, find_hits, hit_lines, query_for, seed_query, start_hit, text_side,
};
use super::{FindInFile, ReviewSource, ReviewView};
use crate::localization::tr;

const LEAD_ROWS: usize = 3;
const FIELD_ROWS: usize = 6;
const SCAN_DELAY: Duration = Duration::from_millis(120);
const INDEX_LIMIT: usize = 256 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct FindSource {
    pub(super) key: String,
    pub(super) path: SharedString,
    pub(super) old: TextSource,
    pub(super) new: TextSource,
    pub(super) map: LineMap,
}

struct FindIndex {
    generation: u64,
    texts: Vec<Option<FindText>>,
}

struct FeedHitGroup {
    file: usize,
    path: SharedString,
    hits: Vec<Hit>,
}

pub(super) struct FindBar {
    input: Entity<TextareaState>,
    query: String,
    case: bool,
    text: Option<Rc<FindText>>,
    loading: Option<String>,
    hits: Vec<Hit>,
    current: Option<usize>,
    feed_groups: Vec<FeedHitGroup>,
    feed_total: usize,
    feed_current: Option<usize>,
    feed_preserve: Option<(usize, usize)>,
    feed_scan_gen: u64,
    anchor: Option<DiffLinePosition>,
    jump_on_load: bool,
    index: Option<Arc<FindIndex>>,
    indexing: Option<u64>,
    files: usize,
    count: SharedString,
    alert: bool,
    decorations: Vec<DiffDecoration>,
    overview_markers: Vec<DiffOverviewMarker>,
    _subscription: Subscription,
    _load: Task<()>,
    _index: Task<()>,
    _scan: Task<()>,
    _feed_scan: Task<()>,
}

pub(super) struct FoundLines {
    pub(super) path: SharedString,
    pub(super) old: Vec<u32>,
    pub(super) new: Vec<u32>,
    pub(super) current_old: Vec<u32>,
    pub(super) current_new: Vec<u32>,
}

impl FindBar {
    pub(super) fn decorations(&self) -> &[DiffDecoration] {
        &self.decorations
    }

    pub(super) fn overview_markers(&self) -> &[DiffOverviewMarker] {
        &self.overview_markers
    }

    pub(super) fn found_lines(&self) -> Option<FoundLines> {
        let text = self.text.as_ref()?;
        let mut found = FoundLines {
            path: text.path.clone(),
            old: Vec::new(),
            new: Vec::new(),
            current_old: Vec::new(),
            current_new: Vec::new(),
        };
        for (k, hit) in self.hits.iter().enumerate() {
            if Some(k) == self.current {
                hit_lines(text, hit, &mut found.current_old, &mut found.current_new);
            } else {
                hit_lines(text, hit, &mut found.old, &mut found.new);
            }
        }
        Some(found)
    }

    pub(super) fn current_line(&self) -> Option<(SharedString, Side, u32)> {
        let text = self.text.as_ref()?;
        let hit = self.hits.get(self.current?)?;
        let row = *text.rows.get(hit.first())?;
        let line = match (hit.side, row.new_line(), row.old_line()) {
            (Some(Side::Old), _, Some(old)) | (_, None, Some(old)) => (Side::Old, old),
            (_, Some(new), _) => (Side::New, new),
            _ => return None,
        };
        Some((text.path.clone(), line.0, line.1))
    }

    pub(super) fn forget_text(&mut self) {
        self.text = None;
        self.loading = None;
        self._load = Task::ready(());
    }
}

fn position(path: &SharedString, row: LineKind) -> DiffLinePosition {
    match row {
        LineKind::Context { new, .. } | LineKind::Added { new } => {
            DiffLinePosition::new(path.clone(), DiffSide::Modified, new as usize)
        }
        LineKind::Removed { old } => {
            DiffLinePosition::new(path.clone(), DiffSide::Original, old as usize)
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct FindHitStyle {
    pub(super) decoration: Hsla,
    pub(super) marker: Hsla,
    pub(super) lane: DiffOverviewLane,
    pub(super) priority: u8,
    pub(super) min_height: f32,
}

impl FindHitStyle {
    pub(super) fn regular(warning: Hsla, dark: bool) -> Self {
        Self {
            decoration: warning.opacity(if dark { 0.15 } else { 0.22 }),
            marker: warning.opacity(0.75),
            lane: DiffOverviewLane::Foreground,
            priority: 60,
            min_height: 2.0,
        }
    }

    pub(super) fn current(warning: Hsla, dark: bool) -> Self {
        Self {
            decoration: warning.opacity(if dark { 0.30 } else { 0.55 }),
            marker: warning,
            lane: DiffOverviewLane::Wide,
            priority: 100,
            min_height: 3.0,
        }
    }
}

pub(super) fn push_lines(
    decorations: &mut Vec<DiffDecoration>,
    overview_markers: &mut Vec<DiffOverviewMarker>,
    path: &SharedString,
    side: DiffSide,
    mut lines: Vec<u32>,
    style: FindHitStyle,
) {
    lines.sort_unstable();
    lines.dedup();
    for &line in &lines {
        overview_markers.push(
            DiffOverviewMarker::line(
                DiffLinePosition::new(path.clone(), side, line as usize),
                style.marker,
            )
            .with_lane(style.lane)
            .with_priority(style.priority)
            .with_min_height(style.min_height),
        );
    }
    let mut ix = 0;
    while ix < lines.len() {
        let start = lines[ix];
        let mut end = start;
        while ix + 1 < lines.len() && lines[ix + 1] == end + 1 {
            ix += 1;
            end = lines[ix];
        }
        ix += 1;
        let range = DiffLineRange::new(path.clone(), side, start as usize, end as usize);
        decorations.push(DiffDecoration::new(range).with_background(style.decoration));
    }
}

fn push_hit_sides(
    decorations: &mut Vec<DiffDecoration>,
    overview_markers: &mut Vec<DiffOverviewMarker>,
    path: &SharedString,
    old: Vec<u32>,
    new: Vec<u32>,
    style: FindHitStyle,
) {
    if !old.is_empty() {
        push_lines(
            decorations,
            overview_markers,
            path,
            DiffSide::Original,
            old,
            style,
        );
    }
    if !new.is_empty() {
        push_lines(
            decorations,
            overview_markers,
            path,
            DiffSide::Modified,
            new,
            style,
        );
    }
}

impl ReviewView {
    pub(super) fn find_source(&self) -> Option<FindSource> {
        let review = self.review.as_ref()?;
        let file = review.files.get(self.current_file?)?;
        if file.binary {
            return None;
        }
        Some(FindSource {
            key: format!(
                "{}\0{}\0{}",
                file.path, file.fingerprint, self.installed_whitespace
            ),
            path: file.path.clone(),
            old: text_side(&file.old_blob),
            new: self.new_text_source(&file.new_blob, file.new_path.as_ref()),
            map: file.shown_map().clone(),
        })
    }

    fn new_text_source(&self, blob: &str, path: &str) -> TextSource {
        match (&self.source, text_side(blob)) {
            (_, TextSource::None) => TextSource::None,
            (ReviewSource::WorkingTree { .. }, _) => {
                TextSource::Disk(self.working_tree_root().join(path))
            }
            (_, side) => side,
        }
    }

    pub(super) fn toggle_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find.is_some() {
            self.close_find(window, cx);
        } else {
            self.open_find(window, cx);
        }
    }

    pub(super) fn open_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let seed = {
            let diff = self.diff.read(cx);
            match diff.selected_lines() {
                Some(_) => None,
                None => seed_query(&diff.selected_text(cx)).map(str::to_owned),
            }
        };
        let anchor = seed.as_ref().and(self.hovered_line.clone());
        let all_files = self.all_files_mode(cx);
        if let Some(find) = self.find.as_mut() {
            let input = find.input.clone();
            input.update(cx, |state, cx| {
                if let Some(seed) = &seed {
                    state.set_value(seed.clone(), window, cx);
                }
                state.focus(window, cx);
                state.select_all(window, cx);
            });
            if seed.is_some() {
                find.anchor = anchor;
                if all_files {
                    if find.index.is_none() || self.feed.is_loading() {
                        find.jump_on_load = true;
                    }
                } else if find.text.is_none() && find.loading.is_some() {
                    find.jump_on_load = true;
                }
                self.run_find(true, cx);
            }
            return;
        }
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, FIELD_ROWS)
                .placeholder(tr().find_in_file_placeholder.clone())
                .submit_on_enter(true)
        });
        if let Some(seed) = &seed {
            input.update(cx, |state, cx| {
                state.set_value(seed.clone(), window, cx);
                state.select_all(window, cx);
            });
        }
        let subscription =
            cx.subscribe_in(
                &input,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::Change => this.run_find(true, cx),
                    InputEvent::PressEnter { shift, .. } => this.step_find(!shift, cx),
                    _ => {}
                },
            );
        input.update(cx, |state, cx| state.focus(window, cx));
        let initial_query = seed
            .as_deref()
            .map(|s| query_for(s, self.find_case))
            .unwrap_or_default();
        self.find = Some(FindBar {
            input,
            query: initial_query,
            case: self.find_case,
            text: None,
            loading: None,
            hits: Vec::new(),
            current: None,
            feed_groups: Vec::new(),
            feed_total: 0,
            feed_current: None,
            feed_preserve: None,
            feed_scan_gen: 0,
            jump_on_load: seed.is_some(),
            anchor,
            index: None,
            indexing: None,
            files: 0,
            count: SharedString::default(),
            alert: false,
            decorations: Vec::new(),
            overview_markers: Vec::new(),
            _subscription: subscription,
            _load: Task::ready(()),
            _index: Task::ready(()),
            _scan: Task::ready(()),
            _feed_scan: Task::ready(()),
        });
        self.sync_find_index(cx);
        self.sync_find(cx);
        cx.notify();
    }

    pub(super) fn close_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(find) = self.find.take() {
            if !find.decorations.is_empty() {
                self.rebuild_diff_decorations();
            }
            if !find.overview_markers.is_empty() {
                self.invalidate_overview_markers();
            }
            self.sync_markdown_find();
            self.set_find_files(Rc::default());
            self.focus_diff(window, cx);
            cx.notify();
        }
    }

    pub(super) fn toggle_find_case(&mut self, cx: &mut Context<Self>) {
        self.find_case = !self.find_case;
        self.run_find(true, cx);
    }

    fn set_find_files(&mut self, counts: Rc<Vec<usize>>) {
        if self.find_files.is_empty() && counts.is_empty() {
            return;
        }
        self.find_files = counts;
        self.rebuild_rows();
    }

    pub(super) fn sync_find(&mut self, cx: &mut Context<Self>) {
        if self.find.is_none() {
            return;
        }
        if self.all_files_mode(cx) {
            let case = self.find_case;
            if let Some(find) = self.find.as_mut() {
                find.query = query_for(&find.input.read(cx).value(), case);
                find.case = case;
                find.text = None;
                find.loading = None;
                find._load = Task::ready(());
                find.hits.clear();
                find.current = None;
                find.feed_preserve = None;
            }
            self.sync_find_index(cx);
            if !self.feed.is_loading()
                && let Some(find) = self.find.as_mut()
                && find.index.is_some()
                && !find.query.is_empty()
            {
                let jump = std::mem::take(&mut find.jump_on_load);
                self.run_feed_find(jump, cx);
            } else {
                self.refresh_find_view(cx);
            }
            return;
        }
        let source = self.find_source();
        let Some(find) = self.find.as_mut() else {
            return;
        };
        find.feed_groups.clear();
        find.feed_total = 0;
        find.feed_current = None;
        find.feed_preserve = None;
        find.feed_scan_gen += 1;
        find._feed_scan = Task::ready(());
        let Some(source) = source else {
            find.text = None;
            find.loading = None;
            find._load = Task::ready(());
            self.run_find(false, cx);
            return;
        };
        if find
            .text
            .as_ref()
            .is_some_and(|text| text.key == source.key)
            || find.loading.as_ref() == Some(&source.key)
        {
            return;
        }
        find.text = None;
        find.loading = Some(source.key.clone());
        let repo = self.repo.clone();
        let (context, min_folded) = {
            let state = self.diff.read(cx);
            (state.context_lines(), state.min_collapsed_lines())
        };
        find._load = cx.spawn(async move |this, cx| {
            let text = cx
                .background_spawn(async move {
                    FindText::new(
                        source.key,
                        source.path,
                        source.map.rows(),
                        [
                            source.map.shown_lines(Side::Old, context, min_folded),
                            source.map.shown_lines(Side::New, context, min_folded),
                        ],
                        source.old.read(&repo),
                        source.new.read(&repo),
                    )
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(find) = this.find.as_mut() else {
                    return;
                };
                if find.loading.as_ref() != Some(&text.key) {
                    return;
                }
                find.loading = None;
                find.text = Some(Rc::new(text));
                let jump = std::mem::take(&mut find.jump_on_load);
                this.run_find(jump, cx);
            });
        });
        self.run_find(false, cx);
    }

    pub(super) fn invalidate_feed_find(&mut self, preserve_current: bool, cx: &mut Context<Self>) {
        if !self.all_files_mode(cx) {
            return;
        }
        let Some(find) = self.find.as_mut() else {
            return;
        };
        if preserve_current {
            if find.feed_preserve.is_none() {
                find.feed_preserve = find
                    .feed_current
                    .and_then(|k| resolve_feed_hit(&find.feed_groups, k))
                    .map(|(g, h)| {
                        (
                            find.feed_groups[g].file,
                            find.feed_groups[g].hits[h].first(),
                        )
                    });
            }
        } else {
            find.feed_preserve = None;
        }
        find.feed_scan_gen += 1;
        find.feed_groups.clear();
        find.feed_total = 0;
        find.feed_current = None;
        find._feed_scan = Task::ready(());
        self.refresh_find_view(cx);
    }

    pub(super) fn sync_feed_find(&mut self, cx: &mut Context<Self>) {
        if self.find.is_none() || !self.all_files_mode(cx) {
            return;
        }
        if let Some(find) = self.find.as_mut() {
            find.text = None;
            find.loading = None;
            find._load = Task::ready(());
            find.hits.clear();
            find.current = None;
        }
        self.sync_find_index(cx);
        if self.feed.is_loading() {
            self.refresh_find_view(cx);
            return;
        }
        let jump = self
            .find
            .as_mut()
            .filter(|find| find.index.is_some())
            .is_some_and(|find| std::mem::take(&mut find.jump_on_load));
        self.run_feed_find(jump, cx);
    }

    pub(super) fn sync_find_index(&mut self, cx: &mut Context<Self>) {
        let generation = self.install_generation;
        let Some(find) = self.find.as_mut() else {
            return;
        };
        if find
            .index
            .as_ref()
            .is_some_and(|index| index.generation == generation)
            || find.indexing == Some(generation)
        {
            return;
        }
        let Some(review) = self.review.clone() else {
            return;
        };
        let sources: Vec<Option<FindSource>> = review
            .files
            .iter()
            .map(|file| {
                (!file.binary).then(|| FindSource {
                    key: String::new(),
                    path: file.path.clone(),
                    old: text_side(&file.old_blob),
                    new: self.new_text_source(&file.new_blob, file.new_path.as_ref()),
                    map: file.shown_map().clone(),
                })
            })
            .collect();
        let all_files = self.all_files_mode(cx);
        let Some(find) = self.find.as_mut() else {
            return;
        };
        find.index = None;
        find.feed_groups.clear();
        find.feed_total = 0;
        find.feed_current = None;
        find.feed_preserve = None;
        find.feed_scan_gen += 1;
        find._feed_scan = Task::ready(());
        find.indexing = Some(generation);
        find.files = 0;
        find._scan = Task::ready(());
        if all_files {
            self.refresh_find_view(cx);
        }
        let repo = self.repo.clone();
        let Some(find) = self.find.as_mut() else {
            return;
        };
        find._index = cx.spawn(async move |this, cx| {
            let texts = cx
                .background_spawn(async move {
                    let mut used = 0usize;
                    let mut texts = Vec::with_capacity(sources.len());
                    for source in sources {
                        let text = source.filter(|_| used < INDEX_LIMIT).map(|source| {
                            let text = FindText::new(
                                source.key,
                                source.path,
                                source.map.rows(),
                                [Vec::new(), Vec::new()],
                                source.old.read(&repo),
                                source.new.read(&repo),
                            );
                            used += text.size();
                            text
                        });
                        texts.push(text);
                    }
                    if used >= INDEX_LIMIT {
                        log::info!("find: the review's text is too large to search in full");
                    }
                    texts
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let all_files = this.all_files_mode(cx);
                let Some(find) = this.find.as_mut() else {
                    return;
                };
                if find.indexing != Some(generation) {
                    return;
                }
                find.indexing = None;
                find.index = Some(Arc::new(FindIndex { generation, texts }));
                let jump = if all_files && !this.feed.is_loading() {
                    std::mem::take(&mut find.jump_on_load)
                } else {
                    false
                };
                this.scan_find_files(cx);
                if all_files && !this.feed.is_loading() {
                    this.run_feed_find(jump, cx);
                } else if all_files {
                    this.refresh_find_view(cx);
                }
            });
        });
    }

    fn scan_find_files(&mut self, cx: &mut Context<Self>) {
        let Some(find) = self.find.as_mut() else {
            return;
        };
        let (query, case) = (find.query.clone(), find.case);
        let index = find.index.clone();
        let Some(index) = index.filter(|_| !query.is_empty()) else {
            find._scan = Task::ready(());
            find.files = 0;
            self.set_find_files(Rc::default());
            self.refresh_find_view(cx);
            cx.notify();
            return;
        };
        find._scan = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SCAN_DELAY).await;
            let scanned = query.clone();
            let counts = cx
                .background_spawn(async move {
                    index
                        .texts
                        .iter()
                        .map(|text| {
                            text.as_ref()
                                .map_or(0, |text| find_hits(text, &scanned, case).len())
                        })
                        .collect::<Vec<usize>>()
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let Some(find) = this.find.as_mut() else {
                    return;
                };
                if find.query != query || find.case != case {
                    return;
                }
                let counts = Rc::new(counts);
                find.files = counts.iter().filter(|&&count| count > 0).count();
                this.set_find_files(counts);
                this.refresh_find_view(cx);
                cx.notify();
            });
        });
    }

    fn run_find(&mut self, jump: bool, cx: &mut Context<Self>) {
        let all_files = self.all_files_mode(cx);
        let case = self.find_case;
        let Some(find) = self.find.as_mut() else {
            return;
        };
        let query = query_for(&find.input.read(cx).value(), case);
        let changed = query != find.query || case != find.case;
        find.query = query;
        find.case = case;
        if all_files {
            if (find.index.is_none() || self.feed.is_loading()) && jump {
                find.jump_on_load = true;
            }
            if changed {
                find.feed_current = None;
                find.feed_preserve = None;
                self.scan_find_files(cx);
            }
            if self.feed.is_loading() {
                self.invalidate_feed_find(false, cx);
                cx.notify();
                return;
            }
            self.run_feed_find(jump, cx);
            return;
        }
        let text = find.text.clone();
        if text.is_none() && find.loading.is_some() && jump && changed {
            find.jump_on_load = true;
        }
        find.hits = match &text {
            Some(text) => find_hits(text, &find.query, case),
            None => Vec::new(),
        };
        let anchor = match &text {
            Some(_) if jump => find.anchor.take(),
            _ => None,
        };
        find.current = match &text {
            Some(text) if jump && !find.hits.is_empty() => {
                let anchor = anchor.filter(|anchor| *anchor.path() == text.path);
                let anchor = anchor.and_then(|anchor| {
                    let side = match anchor.side() {
                        DiffSide::Original => Side::Old,
                        DiffSide::Modified => Side::New,
                    };
                    Some((side, u32::try_from(anchor.line()).ok()?))
                });
                let firsts: Vec<usize> = find.hits.iter().map(Hit::first).collect();
                Some(start_hit(&text.rows, &firsts, anchor))
            }
            _ => None,
        };
        if changed {
            self.scan_find_files(cx);
        }
        self.refresh_find_view(cx);
        if find_jump_target(self).is_some() && jump {
            self.scroll_to_find_hit(cx);
        }
        cx.notify();
    }

    fn run_feed_find(&mut self, jump: bool, cx: &mut Context<Self>) {
        if self.feed.is_loading() {
            self.invalidate_feed_find(!jump, cx);
            cx.notify();
            return;
        }
        let feed_files: Vec<usize> = self.feed.entries().iter().map(|e| e.file).collect();
        let Some(find) = self.find.as_mut() else {
            return;
        };
        find.feed_scan_gen += 1;
        let generation = find.feed_scan_gen;
        let query = find.query.clone();
        let case = find.case;
        let index = find.index.clone();
        if query.is_empty() || feed_files.is_empty() || index.is_none() {
            if query.is_empty() {
                find.anchor = None;
                find.feed_preserve = None;
            }
            find.feed_groups.clear();
            find.feed_total = 0;
            find.feed_current = None;
            find._feed_scan = Task::ready(());
            self.refresh_find_view(cx);
            cx.notify();
            return;
        }
        let preserved = find.feed_preserve.take();
        let preserve_hit = (!jump)
            .then(|| {
                find.feed_current
                    .and_then(|k| resolve_feed_hit(&find.feed_groups, k))
                    .map(|(g, h)| {
                        (
                            find.feed_groups[g].file,
                            find.feed_groups[g].hits[h].first(),
                        )
                    })
                    .or(preserved)
            })
            .flatten();
        let Some(index) = index else {
            return;
        };
        find._feed_scan = cx.spawn(async move |this, cx| {
            let groups = cx
                .background_spawn(async move {
                    let mut groups = Vec::new();
                    for file in feed_files {
                        let Some(text) = index.texts.get(file).and_then(Option::as_ref) else {
                            continue;
                        };
                        let hits = find_hits(text, &query, case);
                        if !hits.is_empty() {
                            groups.push(FeedHitGroup {
                                file,
                                path: text.path.clone(),
                                hits,
                            });
                        }
                    }
                    groups
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let all_files = this.all_files_mode(cx);
                let loading = this.feed.is_loading();
                let current_file = this.current_file;
                let feed_order: Vec<usize> = this.feed.entries().iter().map(|e| e.file).collect();
                let Some(find) = this.find.as_mut() else {
                    return;
                };
                if !all_files || loading || find.feed_scan_gen != generation {
                    return;
                }
                let total: usize = groups.iter().map(|g| g.hits.len()).sum();
                let anchor = if jump { find.anchor.take() } else { None };
                let picked = if jump && total > 0 {
                    pick_feed_start(
                        &groups,
                        find.index.as_deref(),
                        anchor.as_ref(),
                        current_file,
                        &feed_order,
                    )
                } else if let Some((target_file, target_first)) = preserve_hit {
                    groups.iter().enumerate().find_map(|(g_ix, g)| {
                        (g.file == target_file).then(|| {
                            g.hits
                                .iter()
                                .position(|h| h.first() == target_first)
                                .map(|h_ix| group_offset(&groups, g_ix) + h_ix)
                        })?
                    })
                } else {
                    None
                };
                find.feed_groups = groups;
                find.feed_total = total;
                find.feed_current = picked;
                this.refresh_find_view(cx);
                if jump && picked.is_some() {
                    this.scroll_to_find_hit(cx);
                }
                cx.notify();
            });
        });
    }

    fn step_find(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.all_files_mode(cx) {
            if self.feed.is_loading() {
                return;
            }
            let current_file = self.current_file;
            let feed_order: Vec<usize> = self.feed.entries().iter().map(|e| e.file).collect();
            let Some(find) = self.find.as_mut() else {
                return;
            };
            let count = find.feed_total;
            if count == 0 {
                return;
            }
            find.feed_current = Some(match (find.feed_current, forward) {
                (None, true) => pick_feed_start(
                    &find.feed_groups,
                    find.index.as_deref(),
                    None,
                    current_file,
                    &feed_order,
                )
                .unwrap_or(0),
                (None, false) => {
                    pick_feed_start_before(&find.feed_groups, current_file, &feed_order)
                        .unwrap_or(count - 1)
                }
                (Some(k), true) => (k + 1) % count,
                (Some(k), false) => (k + count - 1) % count,
            });
            self.refresh_find_view(cx);
            self.scroll_to_find_hit(cx);
            cx.notify();
            return;
        }
        let Some(find) = self.find.as_mut() else {
            return;
        };
        let count = find.hits.len();
        if count == 0 {
            return;
        }
        find.current = Some(match (find.current, forward) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(k), true) => (k + 1) % count,
            (Some(k), false) => (k + count - 1) % count,
        });
        self.refresh_find_view(cx);
        self.scroll_to_find_hit(cx);
        cx.notify();
    }

    fn scroll_to_find_hit(&mut self, cx: &mut Context<Self>) {
        if self.markdown_active() {
            self.reveal_markdown_find(cx);
            return;
        }
        if self.all_files_mode(cx) {
            let Some((file, path, hit, lead)) = feed_find_jump_target(self, cx) else {
                return;
            };
            let hit = position(&path, hit);
            let target = if self.diff.read(cx).is_line_in_scope(&hit) {
                let lead = position(&path, lead);
                if self.diff.read(cx).is_line_in_scope(&lead) {
                    lead
                } else {
                    hit
                }
            } else {
                hit
            };
            self.feed_reveal_line(file, target, super::feed::LineReveal::Scroll, cx);
            self.note_manual_scroll(cx);
            return;
        }
        let Some((path, hit, lead)) = find_jump_target(self) else {
            return;
        };
        let hit = position(&path, hit);
        self.widen_for(&hit, cx);
        let lead = position(&path, lead);
        let target = if self.diff.read(cx).is_line_in_scope(&lead) {
            lead
        } else {
            hit
        };
        self.diff
            .update(cx, |state, cx| state.scroll_to_line(target, cx));
        self.note_manual_scroll(cx);
    }

    pub(super) fn refresh_find_view(&mut self, cx: &App) {
        let all_files = self.all_files_mode(cx);
        let feed_loading = all_files && self.feed.is_loading();
        let Some(find) = self.find.as_mut() else {
            return;
        };
        let (warning, dark) = (cx.theme().warning, cx.theme().is_dark());
        let regular_style = FindHitStyle::regular(warning, dark);
        let current_style = FindHitStyle::current(warning, dark);
        let mut decorations = Vec::new();
        let mut overview_markers = Vec::new();
        if all_files {
            if let Some(index) = &find.index {
                let active_pos = find
                    .feed_current
                    .and_then(|k| resolve_feed_hit(&find.feed_groups, k));
                for (group_ix, group) in find.feed_groups.iter().enumerate() {
                    let Some(text) = index.texts.get(group.file).and_then(Option::as_ref) else {
                        continue;
                    };
                    let mut old = Vec::new();
                    let mut new = Vec::new();
                    let mut cur_old = Vec::new();
                    let mut cur_new = Vec::new();
                    for (hit_ix, hit) in group.hits.iter().enumerate() {
                        if active_pos == Some((group_ix, hit_ix)) {
                            hit_lines(text, hit, &mut cur_old, &mut cur_new);
                        } else {
                            hit_lines(text, hit, &mut old, &mut new);
                        }
                    }
                    push_hit_sides(
                        &mut decorations,
                        &mut overview_markers,
                        &group.path,
                        old,
                        new,
                        regular_style,
                    );
                    push_hit_sides(
                        &mut decorations,
                        &mut overview_markers,
                        &group.path,
                        cur_old,
                        cur_new,
                        current_style,
                    );
                }
            }
            let pending = (find.indexing.is_some() || feed_loading) && find.feed_total == 0;
            find.alert =
                !find.query.is_empty() && !pending && find.feed_total == 0 && find.files == 0;
            find.count = if find.query.is_empty() || pending {
                SharedString::default()
            } else if find.feed_total == 0 {
                tr().no_results.clone()
            } else if let Some(k) = find.feed_current {
                format!("{}/{}", k + 1, find.feed_total).into()
            } else {
                find.feed_total.to_string().into()
            };
        } else {
            if let Some(text) = &find.text {
                let mut old = Vec::new();
                let mut new = Vec::new();
                for (k, hit) in find.hits.iter().enumerate() {
                    if Some(k) != find.current {
                        hit_lines(text, hit, &mut old, &mut new);
                    }
                }
                push_hit_sides(
                    &mut decorations,
                    &mut overview_markers,
                    &text.path,
                    old,
                    new,
                    regular_style,
                );
                if let Some(hit) = find.current.and_then(|k| find.hits.get(k)) {
                    let (mut cur_old, mut cur_new) = (Vec::new(), Vec::new());
                    hit_lines(text, hit, &mut cur_old, &mut cur_new);
                    push_hit_sides(
                        &mut decorations,
                        &mut overview_markers,
                        &text.path,
                        cur_old,
                        cur_new,
                        current_style,
                    );
                }
            }
            find.alert = !find.query.is_empty() && find.hits.is_empty() && find.files == 0;
            find.count = match (find.query.is_empty(), find.hits.len(), find.current) {
                (true, _, _) => SharedString::default(),
                (false, 0, _) => tr().no_results.clone(),
                (false, total, Some(k)) => format!("{}/{total}", k + 1).into(),
                (false, total, None) => total.to_string().into(),
            };
        }
        let decorations_changed = !find.decorations.is_empty() || !decorations.is_empty();
        let markers_changed = !find.overview_markers.is_empty() || !overview_markers.is_empty();
        find.decorations = decorations;
        find.overview_markers = overview_markers;
        if decorations_changed {
            self.rebuild_diff_decorations();
        }
        if markers_changed {
            self.invalidate_overview_markers();
        }
        self.sync_markdown_find();
    }

    pub(super) fn render_find_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let find = self.find.as_ref()?;
        let s = tr();
        let theme = cx.theme();
        let can_step = if self.all_files_mode(cx) {
            !self.feed.is_loading() && find.feed_total > 0
        } else {
            !find.hits.is_empty()
        };
        Some(
            h_flex()
                .id("find-bar")
                .absolute()
                .top_2()
                .right(px(18.))
                .w(px(360.))
                .p_1()
                .gap_1()
                .items_center()
                .rounded(theme.radius_lg)
                .border_1()
                .border_color(theme.border)
                .bg(theme.popover)
                .shadow_md()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" && !event.keystroke.modifiers.modified() {
                        cx.stop_propagation();
                        this.close_find(window, cx);
                    }
                }))
                .capture_action(cx.listener(|this, action: &Enter, _, cx| {
                    if action.shift && !action.secondary {
                        cx.stop_propagation();
                        this.step_find(false, cx);
                    }
                }))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w_0()
                        .items_center()
                        .gap_1()
                        .pl_2()
                        .pr_1()
                        .rounded(theme.radius)
                        .border_1()
                        .border_color(theme.input)
                        .bg(theme.background)
                        .child(
                            Icon::new(IconName::Search)
                                .small()
                                .text_color(theme.muted_foreground),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(Textarea::new(&find.input).small().appearance(false)),
                        )
                        .when(!find.count.is_empty(), |field| {
                            field.child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .whitespace_nowrap()
                                    .text_color(if find.alert {
                                        theme.danger
                                    } else {
                                        theme.muted_foreground
                                    })
                                    .child(find.count.clone()),
                            )
                        }),
                )
                .child(
                    Button::new("find-case")
                        .ghost()
                        .xsmall()
                        .label("Aa")
                        .selected(self.find_case)
                        .tooltip(s.find_match_case.clone())
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_find_case(cx))),
                )
                .child(
                    Button::new("find-previous")
                        .ghost()
                        .xsmall()
                        .icon(IconName::ChevronUp)
                        .disabled(!can_step)
                        .tooltip(s.find_previous.clone())
                        .on_click(cx.listener(|this, _, _, cx| this.step_find(false, cx))),
                )
                .child(
                    Button::new("find-next")
                        .ghost()
                        .xsmall()
                        .icon(IconName::ChevronDown)
                        .disabled(!can_step)
                        .tooltip(s.find_next.clone())
                        .on_click(cx.listener(|this, _, _, cx| this.step_find(true, cx))),
                )
                .child(
                    Button::new("find-close")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .tooltip_with_action(s.find_in_file.clone(), &FindInFile, Some("Review"))
                        .on_click(cx.listener(|this, _, window, cx| this.close_find(window, cx))),
                )
                .into_any_element(),
        )
    }
}

fn find_jump_target(view: &ReviewView) -> Option<(SharedString, LineKind, LineKind)> {
    let find = view.find.as_ref()?;
    let text = find.text.as_ref()?;
    let ix = find.hits.get(find.current?)?.first();
    let row = *text.rows.get(ix)?;
    let mut anchor = ix;
    if text.is_shown(row) {
        while anchor > 0 && ix - anchor < LEAD_ROWS && text.is_shown(text.rows[anchor - 1]) {
            anchor -= 1;
        }
    }
    Some((text.path.clone(), row, text.rows[anchor]))
}

fn resolve_feed_hit(groups: &[FeedHitGroup], mut global: usize) -> Option<(usize, usize)> {
    for (group_ix, group) in groups.iter().enumerate() {
        if global < group.hits.len() {
            return Some((group_ix, global));
        }
        global -= group.hits.len();
    }
    None
}

fn group_offset(groups: &[FeedHitGroup], target_group: usize) -> usize {
    groups[..target_group].iter().map(|g| g.hits.len()).sum()
}

fn pick_feed_start(
    groups: &[FeedHitGroup],
    index: Option<&FindIndex>,
    anchor: Option<&DiffLinePosition>,
    current_file: Option<usize>,
    feed_order: &[usize],
) -> Option<usize> {
    if groups.is_empty() {
        return None;
    }
    if let (Some(anchor), Some(index)) = (anchor, index)
        && let Some((group_ix, group)) = groups
            .iter()
            .enumerate()
            .find(|(_, g)| g.path == *anchor.path())
        && let Some(text) = index.texts.get(group.file).and_then(Option::as_ref)
        && let Ok(line) = u32::try_from(anchor.line())
    {
        let side = match anchor.side() {
            DiffSide::Original => Side::Old,
            DiffSide::Modified => Side::New,
        };
        let firsts: Vec<usize> = group.hits.iter().map(Hit::first).collect();
        let local = start_hit(&text.rows, &firsts, Some((side, line)));
        return Some(group_offset(groups, group_ix) + local);
    }
    let start_pos = current_file
        .and_then(|file| feed_order.iter().position(|&f| f == file))
        .unwrap_or(0);
    let group_ix = groups
        .iter()
        .position(|g| {
            feed_order
                .iter()
                .position(|&f| f == g.file)
                .is_some_and(|pos| pos >= start_pos)
        })
        .unwrap_or(0);
    Some(group_offset(groups, group_ix))
}

fn pick_feed_start_before(
    groups: &[FeedHitGroup],
    current_file: Option<usize>,
    feed_order: &[usize],
) -> Option<usize> {
    if groups.is_empty() {
        return None;
    }
    let start_pos = current_file
        .and_then(|file| feed_order.iter().position(|&f| f == file))
        .unwrap_or(feed_order.len());
    let group_ix = groups
        .iter()
        .rposition(|g| {
            feed_order
                .iter()
                .position(|&f| f == g.file)
                .is_some_and(|pos| pos <= start_pos)
        })
        .unwrap_or(groups.len() - 1);
    Some(group_offset(groups, group_ix) + groups[group_ix].hits.len() - 1)
}

fn feed_find_jump_target(
    view: &ReviewView,
    cx: &App,
) -> Option<(usize, SharedString, LineKind, LineKind)> {
    let find = view.find.as_ref()?;
    let index = find.index.as_ref()?;
    let (group_ix, hit_ix) = resolve_feed_hit(&find.feed_groups, find.feed_current?)?;
    let group = &find.feed_groups[group_ix];
    let text = index.texts.get(group.file)?.as_ref()?;
    let ix = group.hits.get(hit_ix)?.first();
    let row = *text.rows.get(ix)?;
    let mut anchor = ix;
    if let Some(review) = view.review.as_ref()
        && let Some(shown_file) = review.files.get(group.file)
    {
        let diff = view.diff.read(cx);
        let context = diff.context_lines();
        let min_folded = diff.min_collapsed_lines();
        let map = shown_file.shown_map();
        let shown = [
            map.shown_lines(Side::Old, context, min_folded),
            map.shown_lines(Side::New, context, min_folded),
        ];
        let is_shown = |kind: LineKind| {
            let (side, line) = match kind {
                LineKind::Context { new, .. } | LineKind::Added { new } => (1, new),
                LineKind::Removed { old } => (0, old),
            };
            line.checked_sub(1)
                .and_then(|line| shown[side].get(line as usize))
                .copied()
                .unwrap_or(false)
        };
        if is_shown(row) {
            while anchor > 0 && ix - anchor < LEAD_ROWS && is_shown(text.rows[anchor - 1]) {
                anchor -= 1;
            }
        }
    }
    Some((group.file, group.path.clone(), row, text.rows[anchor]))
}
