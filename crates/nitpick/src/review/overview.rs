use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use app_db::StoredOverview;
use gpui::{
    AnyView, App, AppContext as _, Context, Div, ElementId, ParentElement as _, SharedString,
    Styled as _, Task, Window, div, prelude::FluentBuilder as _, rems,
};
use gpui_component::{
    ActiveTheme as _, StyledExt as _, h_flex, text::TextView, tooltip::Tooltip, v_flex,
};
use review_core::overview::{
    self, Depth, FileInput, Format, HiddenCheck, Impact, Layout, Overview, PlacedBlock, Placement,
    check_hidden,
};
use review_core::rail::Links;
use review_core::{FileStatus, FileTree, Progress, section_entries};

use super::model::ReviewFile;
use super::scope::ViewedState;
use super::{ReviewEvent, ReviewView, agent, model};
use crate::impact_labels::{ImpactStyles, LabelColor, label_chip};
use crate::localization::tr;
use crate::recent::now;
use crate::settings_store::settings;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::review) struct StoredContext {
    pub head: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::review) struct CardBlock {
    pub block: usize,
    pub number: usize,
    pub depth: Depth,
    pub title: Option<String>,
    pub why: String,
    pub impacts: Vec<Impact>,
    pub needs: Vec<(usize, String)>,
    pub files: usize,
    pub added: u32,
    pub removed: u32,
    pub viewed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::review) struct CardRest {
    pub files: usize,
    pub viewed: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::review) struct CardHidden {
    pub path: String,
    pub evidence: String,
    pub pattern: String,
    pub check: HiddenCheck,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::review) struct OverviewCard {
    pub gist: Option<String>,
    pub impacts: Vec<Impact>,
    pub blocks: Vec<CardBlock>,
    pub deleted: Option<CardRest>,
    pub rest: Option<CardRest>,
    pub hidden: Vec<CardHidden>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum SectionKey {
    Block(usize),
    Deleted,
    Rest,
}

pub(super) struct Section {
    pub key: SectionKey,
    pub depth: Option<Depth>,
    pub number: usize,
    pub title: Option<String>,
    pub why: String,
    pub impacts: Vec<Impact>,
    pub added: u32,
    pub removed: u32,
    pub files: usize,
    pub tree: Arc<FileTree>,
    pub runs: HashMap<usize, Vec<usize>>,
}

impl Section {
    pub(super) fn contains(&self, file: usize) -> bool {
        self.tree.file_node(file).is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImpactTag {
    pub label: SharedString,
    pub color: LabelColor,
    pub evidence: Option<SharedString>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedTag {
    pub number: SharedString,
    pub what: SharedString,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockTip {
    pub depth: SharedString,
    pub title: Option<SharedString>,
    pub why: Option<SharedString>,
    pub needs: Vec<NeedTag>,
    pub impacts: Vec<ImpactTag>,
}

#[derive(Clone)]
pub struct BlockHeading {
    pub number: Option<SharedString>,
    pub title: SharedString,
    pub tip: Rc<BlockTip>,
    pub impacts: Vec<ImpactTag>,
    pub needs: Option<SharedString>,
    pub files: SharedString,
    pub added: Option<SharedString>,
    pub removed: Option<SharedString>,
    pub quiet: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BlocksAvailable {
    Yes,
    CommitView,
    OneBlock,
    NoOverview,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct PriorCollapse {
    pub collapsed_titles: HashSet<String>,
    pub known_titles: HashSet<String>,
    pub completed_titles: HashSet<String>,
    pub deleted_collapsed: bool,
    pub rest_collapsed: bool,
    pub rest_completed: bool,
}

#[derive(Default)]
pub(super) struct ReviewOverview {
    pub loaded: bool,
    pub stored: Option<Rc<StoredContext>>,
    pub stored_at: i64,
    pub blocks: bool,
    pub outdated: bool,
    pub parsed: Option<Rc<Overview>>,
    pub layout: Option<Rc<Layout>>,
    pub format: Format,
    pub styles: ImpactStyles,
    pub generation: u64,
    pub fresh: bool,
    pub fold_viewed_pending: bool,
    pub fold_folders_pending: bool,
    pub prior_collapse: Option<PriorCollapse>,
    pub sections: Vec<Section>,
    pub links: Links,
    pub hovered: Option<usize>,
    pub entries: Vec<(usize, usize)>,
    pub collapsed: HashSet<SectionKey>,
    pub auto_collapsed: HashSet<SectionKey>,
    pub folded: HashMap<SectionKey, HashSet<String>>,
    pub current: Option<SectionKey>,
    pub pending: Option<usize>,
    pub load: Option<Task<()>>,
    pub resolve: Option<Task<()>>,
    pub resolving: bool,
    pub hidden_checks: Vec<HiddenCheck>,
}

pub(super) fn depth_label(depth: Option<Depth>) -> SharedString {
    let s = tr();
    match depth {
        Some(Depth::Careful) => s.overview_careful.clone(),
        Some(Depth::Skim) => s.overview_skim.clone(),
        Some(Depth::Glance) => s.overview_glance.clone(),
        None => s.overview_rest.clone(),
    }
}

pub(in crate::review) fn impact_tags(impacts: &[Impact], styles: &ImpactStyles) -> Vec<ImpactTag> {
    impacts
        .iter()
        .map(|impact| {
            let (label, color) = styles.style(&impact.kind);
            ImpactTag {
                label,
                color,
                evidence: (!impact.evidence.trim().is_empty()).then(|| {
                    let clipped = overview::clip(&impact.evidence, overview::EVIDENCE_CHARS).0;
                    SharedString::from(review_core::md_diff::shallow_or_code(&clipped))
                }),
            }
        })
        .collect()
}

pub(in crate::review) fn impact_chip(tag: &ImpactTag, cx: &App) -> Div {
    label_chip(tag.label.clone(), tag.color, cx)
}

pub(in crate::review) fn impact_evidence(
    id: impl Into<ElementId>,
    tag: &ImpactTag,
    cx: &App,
) -> Div {
    let id = id.into();
    v_flex()
        .w_full()
        .items_start()
        .gap_0p5()
        .child(impact_chip(tag, cx))
        .when_some(tag.evidence.clone(), |el, evidence| {
            el.child(
                div()
                    .w_full()
                    .min_w_0()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(agent::guard_links(
                        TextView::markdown(id, evidence).selectable(false),
                    )),
            )
        })
}

pub(super) fn changed_labels(
    added: u32,
    removed: u32,
) -> (Option<SharedString>, Option<SharedString>) {
    (
        (added > 0).then(|| format!("+{added}").into()),
        (removed > 0).then(|| format!("\u{2212}{removed}").into()),
    )
}

pub(in crate::review) fn numbered(needs: &[(usize, String)]) -> Vec<(usize, String)> {
    needs
        .iter()
        .map(|(at, what)| (at + 1, what.clone()))
        .collect()
}

pub(in crate::review) fn needs_label(needs: &[(usize, String)]) -> Option<SharedString> {
    if needs.is_empty() {
        return None;
    }
    let numbers: Vec<String> = needs.iter().map(|(number, _)| number.to_string()).collect();
    Some(format!("\u{2190} {}", numbers.join(", ")).into())
}

pub(in crate::review) fn need_tags(needs: &[(usize, String)]) -> Vec<NeedTag> {
    needs
        .iter()
        .map(|(number, what)| {
            let clipped = overview::clip(what, overview::EVIDENCE_CHARS).0;
            NeedTag {
                number: number.to_string().into(),
                what: review_core::md_diff::shallow_or_code(&clipped).into(),
            }
        })
        .collect()
}

pub(in crate::review) fn needs_list(
    name: &'static str,
    row: usize,
    needs: &[NeedTag],
    cx: &App,
) -> Div {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .gap_1()
        .text_xs()
        .text_color(theme.muted_foreground)
        .child(div().font_medium().child(tr().overview_needs.clone()))
        .children(needs.iter().enumerate().map(|(ix, need)| {
            h_flex()
                .w_full()
                .items_start()
                .gap_1p5()
                .child(
                    div()
                        .flex_none()
                        .min_w(rems(1.))
                        .px_0p5()
                        .rounded(theme.radius)
                        .bg(theme.blue.opacity(0.12))
                        .text_color(theme.blue)
                        .text_center()
                        .child(need.number.clone()),
                )
                .child(
                    div().flex_1().min_w_0().child(agent::guard_links(
                        TextView::markdown(
                            ElementId::NamedInteger(
                                name.into(),
                                ((row as u64) << 32) | (ix as u64),
                            ),
                            need.what.clone(),
                        )
                        .selectable(false),
                    )),
                )
        }))
}

const TIP_WIDTH_REMS: f32 = 24.;

pub(in crate::review) fn block_tip(
    label: SharedString,
    title: Option<&str>,
    why: &str,
    needs: Vec<NeedTag>,
    impacts: Vec<ImpactTag>,
) -> Rc<BlockTip> {
    let shallow = review_core::md_diff::shallow_or_code;
    Rc::new(BlockTip {
        depth: label,
        title: title.map(|title| SharedString::from(shallow(&format!("**{}**", title.trim())))),
        why: (!why.trim().is_empty()).then(|| SharedString::from(shallow(why))),
        needs,
        impacts,
    })
}

pub(in crate::review) fn block_tooltip(
    tip: &Rc<BlockTip>,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    let tip = tip.clone();
    Tooltip::element(move |_, cx| {
        let theme = cx.theme();
        v_flex()
            .py_1()
            .px_0p5()
            .gap_1p5()
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        div()
                            .text_xs()
                            .font_medium()
                            .text_color(theme.muted_foreground)
                            .child(tip.depth.clone()),
                    )
                    .when_some(tip.title.clone(), |el, title| {
                        el.child(div().text_sm().child(agent::guard_links(
                            TextView::markdown("block-tip-title", title).selectable(false),
                        )))
                    }),
            )
            .when_some(tip.why.clone(), |el, why| {
                el.child(div().text_sm().child(agent::guard_links(
                    TextView::markdown("block-tip-why", why).selectable(false),
                )))
            })
            .when(!tip.needs.is_empty(), |el| {
                el.child(
                    needs_list("block-tip-needs", 0, &tip.needs, cx)
                        .pt_2()
                        .mt_0p5()
                        .border_t_1()
                        .border_color(theme.border),
                )
            })
            .when(!tip.impacts.is_empty(), |el| {
                el.child(
                    v_flex()
                        .w_full()
                        .pt_2()
                        .mt_0p5()
                        .gap_2()
                        .border_t_1()
                        .border_color(theme.border)
                        .children(
                            tip.impacts.iter().enumerate().map(|(ix, tag)| {
                                impact_evidence(("block-tip-impact", ix), tag, cx)
                            }),
                        ),
                )
            })
    })
    .max_w(rems(TIP_WIDTH_REMS))
    .build(window, cx)
}

pub(super) fn block_title(number: usize, title: Option<&str>) -> String {
    match title {
        Some(title) => title.to_owned(),
        None => tr().overview_block(number),
    }
}

pub(super) fn normalized_title(title: Option<&str>) -> Option<String> {
    let trimmed = title?.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_lowercase())
}

pub(super) struct SectionCollapseInput {
    pub key: SectionKey,
    pub depth: Option<Depth>,
    pub title: Option<String>,
    pub complete: bool,
}

pub(super) fn initial_collapsed(
    sections: &[SectionCollapseInput],
    prior: Option<&PriorCollapse>,
    auto_fold: bool,
) -> (HashSet<SectionKey>, HashSet<SectionKey>) {
    let mut collapsed = HashSet::new();
    let mut auto = HashSet::new();
    for section in sections {
        let (should_collapse, by_complete) = match section.key {
            SectionKey::Block(_) => {
                let norm = normalized_title(section.title.as_deref());
                let known = prior.is_some_and(|prior| {
                    norm.as_deref()
                        .is_some_and(|title| prior.known_titles.contains(title))
                });
                if let (Some(prior), Some(title)) = (prior.filter(|_| known), norm.as_deref()) {
                    let woke_up = prior.completed_titles.contains(title) && !section.complete;
                    if woke_up {
                        (false, false)
                    } else if auto_fold && section.complete {
                        (true, true)
                    } else {
                        (prior.collapsed_titles.contains(title), false)
                    }
                } else if auto_fold && section.complete {
                    (true, true)
                } else {
                    (section.depth == Some(Depth::Glance), false)
                }
            }
            SectionKey::Deleted => {
                if auto_fold && section.complete {
                    (true, true)
                } else {
                    (prior.is_none_or(|prior| prior.deleted_collapsed), false)
                }
            }
            SectionKey::Rest => {
                if prior.is_some_and(|prior| prior.rest_completed) && !section.complete {
                    (false, false)
                } else if auto_fold && section.complete {
                    (true, true)
                } else {
                    (prior.is_some_and(|prior| prior.rest_collapsed), false)
                }
            }
        };
        if should_collapse {
            collapsed.insert(section.key);
            if by_complete {
                auto.insert(section.key);
            }
        }
    }
    (collapsed, auto)
}

pub(in crate::review) fn file_inputs(files: &[ReviewFile], hidden: &[bool]) -> Vec<FileInput> {
    files
        .iter()
        .enumerate()
        .map(|(ix, file)| FileInput {
            path: file.path.to_string(),
            old_path: (file.old_path != file.path).then(|| file.old_path.to_string()),
            runs: file.changes.clone(),
            added: file.additions,
            removed: file.deletions,
            hidden: hidden.get(ix).copied().unwrap_or(false),
            deleted: file.status == FileStatus::Deleted,
        })
        .collect()
}

pub(super) fn remap_layout(layout: &Layout, old: &[ReviewFile], new: &[ReviewFile]) -> Layout {
    let index: HashMap<&str, usize> = new
        .iter()
        .enumerate()
        .rev()
        .map(|(ix, file)| (file.path.as_ref(), ix))
        .collect();
    let moved = |file: usize| index.get(old.get(file)?.path.as_ref()).copied();
    let remap = |placement: &Placement| {
        let file = moved(placement.file)?;
        let count = new[file].changes.len();
        let runs: Vec<usize> = placement
            .runs
            .iter()
            .copied()
            .filter(|&run| run < count)
            .collect();
        (placement.runs.is_empty() || !runs.is_empty()).then_some(Placement {
            file,
            runs,
            added: placement.added,
            removed: placement.removed,
        })
    };
    Layout {
        blocks: layout
            .blocks
            .iter()
            .filter_map(|block| {
                let files: Vec<Placement> = block.files.iter().filter_map(remap).collect();
                (!files.is_empty()).then(|| PlacedBlock {
                    files,
                    ..block.clone()
                })
            })
            .collect(),
        deleted: layout.deleted.iter().filter_map(remap).collect(),
        rest: layout.rest.iter().filter_map(remap).collect(),
        hidden: layout
            .hidden
            .iter()
            .filter_map(|&file| moved(file))
            .collect(),
    }
}

pub(super) fn section_title(section: &Section) -> String {
    let s = tr();
    match section.key {
        SectionKey::Block(_) => block_title(section.number, section.title.as_deref()),
        SectionKey::Deleted => s.overview_deleted.to_string(),
        SectionKey::Rest => s.overview_rest.to_string(),
    }
}

impl ReviewView {
    pub(super) fn load_overview(&mut self, cx: &mut Context<Self>) {
        let Some(db) = crate::db::db(cx) else {
            self.overview.loaded = true;
            return;
        };
        let repo = self.repo.root().to_string_lossy().into_owned();
        let key = agent::review_key(&self.source);
        let load = db.overview(&repo, &key);
        self.overview.load = Some(cx.spawn(async move |this, cx| {
            let stored = load.await.unwrap_or_else(|err| {
                log::warn!("loading the review's overview: {err}");
                None
            });
            let _ = this.update(cx, |this, cx| {
                let first = !std::mem::replace(&mut this.overview.loaded, true);
                match stored {
                    Some(stored)
                        if this.overview.stored.is_none()
                            || stored.created_at > this.overview.stored_at =>
                    {
                        this.overview.stored_at = stored.created_at;
                        this.set_stored(stored.head, stored.text, stored.blocks, cx)
                    }
                    _ if first => this.sync_agent(cx),
                    _ => {}
                }
            });
        }));
    }

    fn snapshot_collapse(&self) -> Option<PriorCollapse> {
        let parsed = self.overview.parsed.as_ref()?;
        let layout = self.overview.layout.as_ref()?;
        let mut prior = PriorCollapse {
            deleted_collapsed: self.overview.collapsed.contains(&SectionKey::Deleted),
            rest_collapsed: self.overview.collapsed.contains(&SectionKey::Rest),
            rest_completed: self.overview.auto_collapsed.contains(&SectionKey::Rest)
                || self.placements_complete(&layout.rest),
            ..PriorCollapse::default()
        };
        for placed in &layout.blocks {
            let Some(block) = parsed.blocks.get(placed.block) else {
                continue;
            };
            let Some(title) = normalized_title(block.title.as_deref()) else {
                continue;
            };
            prior.known_titles.insert(title.clone());
            let key = SectionKey::Block(placed.block);
            if self.overview.collapsed.contains(&key) {
                prior.collapsed_titles.insert(title.clone());
            }
            if self.overview.auto_collapsed.contains(&key)
                || self.placements_complete(&placed.files)
            {
                prior.completed_titles.insert(title);
            }
        }
        Some(prior)
    }

    fn placements_complete(&self, placements: &[Placement]) -> bool {
        let mut any = false;
        for placement in placements {
            if !self.is_tracked(placement.file) {
                continue;
            }
            any = true;
            let runs = (!placement.runs.is_empty()).then_some(placement.runs.as_slice());
            if self.scope_state(placement.file, runs) != ViewedState::Viewed {
                return false;
            }
        }
        any
    }

    fn set_stored(&mut self, head: String, text: String, blocks: bool, cx: &mut Context<Self>) {
        let changed = self
            .overview
            .stored
            .as_ref()
            .is_none_or(|stored| stored.text != text);
        self.overview.stored = Some(Rc::new(StoredContext { head, text }));
        self.overview.blocks = blocks;
        if changed {
            if let Some(prior) = self.snapshot_collapse() {
                self.overview.prior_collapse = Some(prior);
            }
            self.overview.parsed = None;
            self.overview.layout = None;
            self.overview.collapsed.clear();
            self.overview.auto_collapsed.clear();
            self.overview.folded.clear();
            self.overview.current = None;
            self.overview.fresh = true;
            self.overview.fold_viewed_pending = false;
            self.overview.fold_folders_pending = false;
            self.rebuild_sections(cx);
            self.sync_scope(cx);
            self.rebuild_rows();
        }
        self.request_layout(cx);
        self.sync_agent(cx);
        cx.notify();
    }

    pub(super) fn overview_written(
        &mut self,
        head: String,
        text: String,
        blocks: bool,
        cx: &mut Context<Self>,
    ) {
        let created_at = now().max(self.overview.stored_at + 1);
        self.overview.stored_at = created_at;
        if let Some(db) = crate::db::db(cx) {
            let repo = self.repo.root().to_string_lossy().into_owned();
            let key = agent::review_key(&self.source);
            let write = db.put_overview(
                &repo,
                &key,
                StoredOverview {
                    head: head.clone(),
                    created_at,
                    blocks,
                    text: text.clone(),
                },
            );
            cx.background_spawn(async move {
                if let Err(err) = write.await {
                    log::warn!("saving the review's overview: {err}");
                }
            })
            .detach();
        }
        self.set_stored(head, text, blocks, cx);
    }

    pub(super) fn request_layout(&mut self, cx: &mut Context<Self>) {
        self.overview.generation += 1;
        let generation = self.overview.generation;
        self.overview.outdated = match (&self.overview.stored, agent::review_head(self)) {
            (Some(stored), Some(head)) => stored.head != head,
            _ => false,
        };
        self.overview.resolving = false;
        let (Some(stored), Some(review)) = (self.overview.stored.clone(), self.review.clone())
        else {
            self.overview.resolve = None;
            return;
        };
        let format = settings(cx).agent.overview_format();
        let styles = settings(cx).agent.impact_styles();
        if review.commit.is_some() {
            self.overview.format = format;
            self.overview.styles = styles;
            self.overview.resolve = None;
            self.overview.layout = None;
            self.rebuild_sections(cx);
            return;
        }
        let used = format.clone();
        let files = file_inputs(&review.files, &self.hidden_mask);
        let install = self.install_generation;
        let text = stored.text.clone();
        self.overview.resolving = true;
        self.overview.resolve = Some(cx.spawn(async move |this, cx| {
            let resolved = cx
                .background_spawn(async move {
                    let parsed = overview::parse(&text, &used, true)?;
                    let layout = overview::resolve(&parsed, &files);
                    let paths: Vec<(&str, bool)> = files
                        .iter()
                        .map(|file| (file.path.as_str(), file.hidden))
                        .collect();
                    let checks = parsed
                        .hidden
                        .iter()
                        .map(|candidate| check_hidden(candidate, &paths))
                        .collect();
                    Some((parsed, layout, checks))
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                this.install_layout(generation, install, (format, styles), resolved, cx)
            });
        }));
    }

    fn install_layout(
        &mut self,
        generation: u64,
        install: u64,
        (format, styles): (Format, ImpactStyles),
        resolved: Option<(Overview, Layout, Vec<HiddenCheck>)>,
        cx: &mut Context<Self>,
    ) {
        let (parsed, layout, checks) = match resolved {
            Some((parsed, layout, checks)) => (Some(parsed), Some(layout), checks),
            None => (None, None, Vec::new()),
        };
        if generation != self.overview.generation || install != self.install_generation {
            return;
        }
        self.overview.resolving = false;
        let was_fresh = std::mem::take(&mut self.overview.fresh);
        let prior = was_fresh
            .then(|| self.overview.prior_collapse.take())
            .flatten();
        let auto_fold = settings(cx).collapse_viewed_folders;
        let viewed_loaded = self.viewed_store.read(cx).is_loaded();
        if was_fresh && let (Some(parsed), Some(layout)) = (&parsed, &layout) {
            let mut inputs: Vec<SectionCollapseInput> = layout
                .blocks
                .iter()
                .filter_map(|placed| {
                    let block = parsed.blocks.get(placed.block)?;
                    Some(SectionCollapseInput {
                        key: SectionKey::Block(placed.block),
                        depth: Some(block.depth),
                        title: block.title.clone(),
                        complete: self.placements_complete(&placed.files),
                    })
                })
                .collect();
            inputs.push(SectionCollapseInput {
                key: SectionKey::Deleted,
                depth: None,
                title: None,
                complete: self.placements_complete(&layout.deleted),
            });
            inputs.push(SectionCollapseInput {
                key: SectionKey::Rest,
                depth: None,
                title: None,
                complete: self.placements_complete(&layout.rest),
            });
            let (collapsed, auto) = initial_collapsed(&inputs, prior.as_ref(), auto_fold);
            self.overview.collapsed = collapsed;
            self.overview.auto_collapsed = auto;
            self.overview.fold_viewed_pending = auto_fold && !viewed_loaded;
        } else if !was_fresh
            && let Some(layout) = &layout
            && !self.overview.auto_collapsed.is_empty()
        {
            let stale: Vec<SectionKey> = self
                .overview
                .auto_collapsed
                .iter()
                .copied()
                .filter(|&key| match key {
                    SectionKey::Block(ix) => layout
                        .blocks
                        .iter()
                        .find(|placed| placed.block == ix)
                        .is_some_and(|placed| !self.placements_complete(&placed.files)),
                    SectionKey::Rest => !self.placements_complete(&layout.rest),
                    SectionKey::Deleted => false,
                })
                .collect();
            for key in stale {
                self.overview.auto_collapsed.remove(&key);
                self.overview.collapsed.remove(&key);
            }
        }
        self.overview.format = format;
        self.overview.styles = styles;
        self.overview.parsed = parsed.map(Rc::new);
        self.overview.layout = layout.map(Rc::new);
        self.overview.hidden_checks = checks;
        self.rebuild_sections(cx);
        if was_fresh && auto_fold && viewed_loaded && self.overview.layout.is_some() {
            if self.overview.sections.is_empty() {
                self.overview.fold_folders_pending = true;
            } else {
                self.fold_all_finished_sections();
            }
        }
        self.sync_scope(cx);
        self.rebuild_rows();
        if let Some(row) = self.selected_row {
            self.reveal_tree_row(row, gpui::ScrollStrategy::Nearest, cx);
        }
        self.sync_agent(cx);
        self.resume_pending_block(cx);
        self.resume_pending_link(cx);
        cx.emit(ReviewEvent::Changed);
        cx.notify();
    }

    pub(super) fn sync_overview_format(&mut self, cx: &mut Context<Self>) {
        if self.overview.stored.is_none() {
            return;
        }
        let agent = &settings(cx).agent;
        if agent.overview_format() != self.overview.format
            || agent.impact_styles() != self.overview.styles
        {
            self.request_layout(cx);
        }
    }

    pub(super) fn blocks_available(&self) -> BlocksAvailable {
        if self.overview.stored.is_none() {
            return BlocksAvailable::NoOverview;
        }
        if self.commit.is_some() {
            return BlocksAvailable::CommitView;
        }
        if self.overview.layout.is_none() {
            return BlocksAvailable::NoOverview;
        }
        if !self.overview.blocks
            || self
                .overview
                .layout
                .as_ref()
                .is_some_and(|layout| layout.blocks.is_empty())
        {
            return BlocksAvailable::OneBlock;
        }
        BlocksAvailable::Yes
    }

    pub(super) fn block_mode(&self) -> bool {
        !self.overview.sections.is_empty()
    }

    pub(super) fn overview_outdated(&self) -> bool {
        self.block_mode() && self.overview.outdated
    }

    pub(super) fn blocks_progress(&self, cx: &App) -> Option<(usize, usize)> {
        if self.block_mode() {
            let mut viewed = 0;
            let mut total = 0;
            for (ix, section) in self.overview.sections.iter().enumerate() {
                let mut has_tracked = false;
                let mut all_viewed = true;
                for &file in section.tree.file_order() {
                    if !self.is_tracked(file) {
                        continue;
                    }
                    has_tracked = true;
                    if !self.entry_viewed(Some(ix), file) {
                        all_viewed = false;
                    }
                }
                if has_tracked {
                    total += 1;
                    if all_viewed {
                        viewed += 1;
                    }
                }
            }
            return (total > 0).then_some((viewed, total));
        }
        if !settings(cx).agent.enabled || self.blocks_available() != BlocksAvailable::Yes {
            return None;
        }
        let layout = self.overview.layout.as_ref()?;
        let mut viewed = 0;
        let mut total = 0;
        for placements in layout
            .blocks
            .iter()
            .map(|placed| placed.files.as_slice())
            .chain(std::iter::once(layout.deleted.as_slice()))
            .chain(std::iter::once(layout.rest.as_slice()))
        {
            if !placements
                .iter()
                .any(|placement| self.is_tracked(placement.file))
            {
                continue;
            }
            total += 1;
            if self.placements_complete(placements) {
                viewed += 1;
            }
        }
        (total > 0).then_some((viewed, total))
    }

    pub(super) fn rebuild_sections(&mut self, cx: &App) {
        self.overview.sections.clear();
        self.overview.links = Links::default();
        self.overview.entries.clear();
        self.nav_generation += 1;
        if !settings(cx).blocks_enabled() || self.blocks_available() != BlocksAvailable::Yes {
            return;
        }
        let (Some(review), Some(parsed), Some(layout)) = (
            self.review.clone(),
            self.overview.parsed.clone(),
            self.overview.layout.clone(),
        ) else {
            return;
        };
        let shape = self.tree_view.shape;
        let show_hidden = self.tree_view.show_hidden;
        let files = model::tree_files(&review.files);
        let mut sections = Vec::with_capacity(layout.blocks.len() + 1);
        for (ix, placed) in layout.blocks.iter().enumerate() {
            let Some(block) = parsed.blocks.get(placed.block) else {
                continue;
            };
            let runs: HashMap<usize, Vec<usize>> = placed
                .files
                .iter()
                .filter(|placement| self.is_tracked(placement.file))
                .map(|placement| (placement.file, placement.runs.clone()))
                .collect();
            if runs.is_empty() {
                continue;
            }
            let tree = FileTree::build_shaped(&files, |file| runs.contains_key(&file), shape);
            sections.push(Section {
                key: SectionKey::Block(placed.block),
                depth: Some(block.depth),
                number: ix + 1,
                title: block.title.clone(),
                why: block.why.clone(),
                impacts: block.impacts.clone(),
                added: placed.added,
                removed: placed.removed,
                files: runs.len(),
                tree: Arc::new(tree),
                runs,
            });
        }
        if self.tree_view.links {
            let shown: Vec<usize> = sections
                .iter()
                .filter_map(|section| match section.key {
                    SectionKey::Block(block) => Some(block),
                    SectionKey::Deleted | SectionKey::Rest => None,
                })
                .collect();
            self.overview.links = parsed.links_among(&shown);
        }
        let deleted: HashMap<usize, Vec<usize>> = layout
            .deleted
            .iter()
            .filter(|placement| self.is_tracked(placement.file))
            .map(|placement| (placement.file, placement.runs.clone()))
            .collect();
        if !deleted.is_empty() {
            let tree = FileTree::build_shaped(&files, |file| deleted.contains_key(&file), shape);
            sections.push(Section {
                key: SectionKey::Deleted,
                depth: None,
                number: 0,
                title: None,
                why: String::new(),
                impacts: Vec::new(),
                added: 0,
                removed: layout
                    .deleted
                    .iter()
                    .map(|placement| placement.removed)
                    .sum(),
                files: deleted.len(),
                tree: Arc::new(tree),
                runs: deleted,
            });
        }
        let mut runs: HashMap<usize, Vec<usize>> = layout
            .rest
            .iter()
            .filter(|placement| self.is_tracked(placement.file))
            .map(|placement| (placement.file, placement.runs.clone()))
            .collect();
        let tracked = runs.len();
        if show_hidden {
            runs.extend(layout.hidden.iter().map(|&file| (file, Vec::new())));
        }
        if !runs.is_empty() {
            let tree = FileTree::build_shaped(&files, |file| runs.contains_key(&file), shape);
            sections.push(Section {
                key: SectionKey::Rest,
                depth: None,
                number: 0,
                title: None,
                why: String::new(),
                impacts: Vec::new(),
                added: layout.rest.iter().map(|placement| placement.added).sum(),
                removed: layout.rest.iter().map(|placement| placement.removed).sum(),
                files: tracked,
                tree: Arc::new(tree),
                runs,
            });
        }
        let trees: Vec<&FileTree> = sections.iter().map(|section| &*section.tree).collect();
        self.overview.entries = section_entries(&trees)
            .into_iter()
            .filter(|&(_, file)| self.is_tracked(file))
            .collect();
        self.overview.sections = sections;
        if self.overview.fold_folders_pending
            && !self.overview.sections.is_empty()
            && self.viewed_store.read(cx).is_loaded()
        {
            self.overview.fold_folders_pending = false;
            if settings(cx).collapse_viewed_folders {
                self.fold_all_finished_sections();
            }
        }
        self.tree_list.remeasure();
        if let Some(file) = self.current_file {
            let holds = |key: SectionKey| {
                self.overview
                    .sections
                    .iter()
                    .any(|section| section.key == key && section.contains(file))
            };
            if !self.overview.current.is_some_and(holds) {
                self.overview.current = self
                    .overview
                    .sections
                    .iter()
                    .find(|section| section.contains(file))
                    .map(|section| section.key);
            }
        }
    }

    pub(super) fn current_section(&self) -> Option<usize> {
        let key = self.overview.current?;
        self.overview
            .sections
            .iter()
            .position(|section| section.key == key)
    }

    pub(super) fn section_index(&self, key: SectionKey) -> Option<usize> {
        self.overview
            .sections
            .iter()
            .position(|section| section.key == key)
    }

    pub(super) fn section_tree(&self, section: usize) -> &FileTree {
        match self.overview.sections.get(section) {
            Some(section) => &section.tree,
            None => &self.tree,
        }
    }

    pub(super) fn section_folded(&self, section: usize, path: &str) -> bool {
        match self.overview.sections.get(section) {
            Some(section) => self
                .overview
                .folded
                .get(&section.key)
                .is_some_and(|set| set.contains(path)),
            None => self.collapsed.contains(path),
        }
    }

    pub(super) fn section_for(&self, file: usize, wanted: Option<usize>) -> Option<usize> {
        let sections = &self.overview.sections;
        let holds = |ix: &usize| sections.get(*ix).is_some_and(|s| s.contains(file));
        wanted
            .filter(holds)
            .or_else(|| self.current_section().filter(holds))
            .or_else(|| sections.iter().position(|s| s.contains(file)))
    }

    fn entry_position(&self) -> Option<usize> {
        let file = self.current_file?;
        let entries = &self.overview.entries;
        let section = self.current_section();
        entries
            .iter()
            .position(|&(s, f)| f == file && Some(s) == section)
            .or_else(|| entries.iter().position(|&(_, f)| f == file))
    }

    pub(super) fn neighbour_entry(&self, forward: bool) -> Option<(usize, usize)> {
        let entries = &self.overview.entries;
        let nearest = || {
            let next = self.visible_neighbour(self.current_file?, forward)?;
            entries.iter().find(|&&(_, file)| file == next).copied()
        };
        match self.entry_position() {
            Some(pos) if forward => entries.get(pos + 1).copied(),
            Some(pos) => pos.checked_sub(1).map(|pos| entries[pos]),
            None => nearest().or_else(|| {
                if forward {
                    entries.first().copied()
                } else {
                    entries.last().copied()
                }
            }),
        }
    }

    pub(super) fn next_unviewed_entry(&self) -> Option<(usize, usize)> {
        let entries = &self.overview.entries;
        let unviewed =
            |&&(section, file): &&(usize, usize)| !self.entry_viewed(Some(section), file);
        match self.entry_position() {
            Some(pos) => entries[pos + 1..]
                .iter()
                .find(unviewed)
                .or_else(|| entries[..pos].iter().rev().find(unviewed))
                .copied(),
            None => entries.iter().find(unviewed).copied(),
        }
    }

    pub(super) fn first_unviewed_entry(&self) -> Option<(usize, usize)> {
        self.overview
            .entries
            .iter()
            .find(|&&(section, file)| !self.entry_viewed(Some(section), file))
            .copied()
    }

    pub(super) fn show_entry(&mut self, section: usize, file: usize, cx: &mut Context<Self>) {
        self.show_file_in(file, Some(section), cx);
        let run = self
            .overview
            .sections
            .get(section)
            .and_then(|section| section.runs.get(&file))
            .and_then(|runs| runs.first().copied());
        self.scroll_to_run(file, run, cx);
    }

    fn scroll_to_run(&mut self, file: usize, run: Option<usize>, cx: &mut Context<Self>) {
        let Some(run) = run else {
            return;
        };
        if self.markdown_active() || self.current_file != Some(file) {
            return;
        }
        if self.feed_mode_active && self.feed.is_loading() {
            let target = match self.wanted_for(file) {
                Some(runs) if runs.contains(&run) => Some(run),
                Some(runs) => runs.first().copied(),
                None => Some(run),
            };
            if let Some(target) = target {
                self.feed_set_pending_run(file, target);
            }
            return;
        }
        if let Some(change) = self.shown_index(file, run)
            && change < self.shown_changes(file).len()
        {
            self.scroll_to_change(file, change, cx);
        }
    }

    pub(super) fn section_files(&self, section: usize) -> Vec<usize> {
        self.overview
            .sections
            .get(section)
            .map(|section| {
                section
                    .tree
                    .file_order()
                    .iter()
                    .copied()
                    .filter(|&file| self.is_tracked(file))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn section_progress(&self, section: usize, progress: &[Progress]) -> Progress {
        self.section_tree(section)
            .roots()
            .iter()
            .fold(Progress::default(), |acc, &root| Progress {
                viewed: acc.viewed + progress[root].viewed,
                total: acc.total + progress[root].total,
            })
    }

    pub(super) fn rail_focus(&self) -> Option<usize> {
        self.overview
            .hovered
            .and_then(|row| self.rows.get(row))
            .map(|row| row.section)
            .or_else(|| self.current_section())
    }

    pub(super) fn hover_row(&mut self, row: usize, hovered: bool, cx: &mut Context<Self>) {
        let before = self.rail_focus();
        if hovered {
            self.overview.hovered = Some(row);
        } else if self.overview.hovered == Some(row) {
            self.overview.hovered = None;
        }
        if self.rail_focus() != before {
            cx.notify();
        }
    }

    pub(super) fn heading(&self, section: usize) -> Option<BlockHeading> {
        let needs: Vec<(usize, String)> = self
            .overview
            .links
            .needs(section)
            .iter()
            .filter_map(|(at, what)| Some((self.overview.sections.get(*at)?.number, what.clone())))
            .collect();
        let section = self.overview.sections.get(section)?;
        let s = tr();
        let title = section_title(section);
        let (number, label) = match section.key {
            SectionKey::Block(_) => (
                Some(SharedString::from(section.number.to_string())),
                depth_label(section.depth),
            ),
            SectionKey::Deleted => (None, s.overview_deleted.clone()),
            SectionKey::Rest => (None, s.overview_rest.clone()),
        };
        let (added, removed) = changed_labels(section.added, section.removed);
        let impacts = impact_tags(&section.impacts, &self.overview.styles);
        Some(BlockHeading {
            number,
            tip: block_tip(
                label,
                section.depth.is_some().then_some(title.as_str()),
                &section.why,
                need_tags(&needs),
                impacts.clone(),
            ),
            impacts,
            needs: needs_label(&needs),
            title: title.into(),
            files: s.overview_files(section.files).into(),
            added,
            removed,
            quiet: matches!(section.depth, Some(Depth::Glance) | None),
        })
    }

    pub(super) fn toggle_section(&mut self, section: usize, cx: &mut Context<Self>) {
        let Some(key) = self.overview.sections.get(section).map(|s| s.key) else {
            return;
        };
        if !self.expand_section(key) {
            self.overview.auto_collapsed.remove(&key);
            self.overview.collapsed.insert(key);
        }
        self.rebuild_rows();
        self.selected_row = self
            .rows
            .iter()
            .position(|row| row.section == section && row.heading.is_some());
        cx.notify();
    }

    fn expand_section(&mut self, key: SectionKey) -> bool {
        self.overview.auto_collapsed.remove(&key);
        if !self.overview.collapsed.remove(&key) {
            return false;
        }
        self.overview.folded.remove(&key);
        true
    }

    pub(super) fn set_section_viewed(
        &mut self,
        section: usize,
        viewed: bool,
        cx: &mut Context<Self>,
    ) {
        let items: Vec<(usize, Option<Vec<usize>>)> = self
            .section_files(section)
            .into_iter()
            .map(|file| {
                let runs = self.entry_runs(Some(section), file).map(<[usize]>::to_vec);
                (file, runs)
            })
            .collect();
        if !items.is_empty() {
            self.mark(&items, viewed, cx);
        }
    }

    pub(super) fn section_viewed(&self, section: usize) -> Vec<bool> {
        let count = self.viewed.len();
        match self.overview.sections.get(section) {
            Some(_) => (0..count)
                .map(|file| self.entry_viewed(Some(section), file))
                .collect(),
            None => self.viewed.clone(),
        }
    }

    pub(super) fn reveal_in_section(&mut self, section: usize, file: usize) -> bool {
        let Some(key) = self.overview.sections.get(section).map(|s| s.key) else {
            return false;
        };
        let mut changed = self.expand_section(key);
        let tree = self.overview.sections[section].tree.clone();
        if let Some(node) = tree.file_node(file)
            && let Some(folded) = self.overview.folded.get_mut(&key)
        {
            for ancestor in tree.ancestors(node) {
                changed |= folded.remove(&ancestor.path);
            }
        }
        changed
    }

    pub(super) fn fold_completed_overview(&mut self) -> bool {
        let mut folded = false;
        if let Some(layout) = self.overview.layout.clone() {
            for placed in &layout.blocks {
                if self.placements_complete(&placed.files) {
                    let key = SectionKey::Block(placed.block);
                    if self.overview.collapsed.insert(key) {
                        self.overview.auto_collapsed.insert(key);
                        folded = true;
                    }
                }
            }
            if self.placements_complete(&layout.deleted)
                && self.overview.collapsed.insert(SectionKey::Deleted)
            {
                self.overview.auto_collapsed.insert(SectionKey::Deleted);
                folded = true;
            }
            if self.placements_complete(&layout.rest)
                && self.overview.collapsed.insert(SectionKey::Rest)
            {
                self.overview.auto_collapsed.insert(SectionKey::Rest);
                folded = true;
            }
        }
        if !self.overview.sections.is_empty() {
            folded |= self.fold_all_finished_sections();
        } else if self.overview.layout.is_some() {
            self.overview.fold_folders_pending = true;
        }
        folded
    }

    pub(super) fn fold_all_finished_sections(&mut self) -> bool {
        let mask = &self.hidden_mask;
        let tracked = |f: usize| !mask.get(f).copied().unwrap_or(false);
        let mut folds: Vec<(SectionKey, Vec<String>, bool)> = Vec::new();
        for (ix, section) in self.overview.sections.iter().enumerate() {
            let viewed = self.section_viewed(ix);
            let progress = section.tree.progress_tracked(&viewed, tracked);
            let files: Vec<usize> = section.tree.file_order().to_vec();
            let folders = section.tree.completed_folders(&files, &progress);
            let complete = self.section_progress(ix, &progress).is_complete();
            if !folders.is_empty() || complete {
                folds.push((section.key, folders, complete));
            }
        }
        let mut folded = false;
        for (key, folders, complete) in folds {
            let entry = self.overview.folded.entry(key).or_default();
            for folder in folders {
                folded |= entry.insert(folder);
            }
            if complete && self.overview.collapsed.insert(key) {
                self.overview.auto_collapsed.insert(key);
                folded = true;
            }
        }
        folded
    }

    pub(super) fn fold_finished_sections(&mut self, files: &[usize]) -> bool {
        let mask = &self.hidden_mask;
        let tracked = |f: usize| !mask.get(f).copied().unwrap_or(false);
        let mut folds: Vec<(SectionKey, Vec<String>, bool)> = Vec::new();
        for (ix, section) in self.overview.sections.iter().enumerate() {
            if !files.iter().any(|&file| section.contains(file)) {
                continue;
            }
            let viewed = self.section_viewed(ix);
            let progress = section.tree.progress_tracked(&viewed, tracked);
            let folders = section.tree.completed_folders(files, &progress);
            let complete = self.section_progress(ix, &progress).is_complete();
            folds.push((section.key, folders, complete));
        }
        let mut folded = false;
        for (key, folders, complete) in folds {
            folded |= !folders.is_empty() || complete;
            self.overview.folded.entry(key).or_default().extend(folders);
            if complete {
                self.overview.collapsed.insert(key);
                self.overview.auto_collapsed.insert(key);
            }
        }
        folded
    }

    pub(super) fn collapse_sections(&mut self, collapse: bool) {
        self.overview.auto_collapsed.clear();
        if collapse {
            self.overview
                .collapsed
                .extend(self.overview.sections.iter().map(|section| section.key));
        } else {
            self.overview.collapsed.clear();
            self.overview.auto_collapsed.clear();
            self.overview.folded.clear();
        }
    }

    pub(super) fn open_block(&mut self, block: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.review.is_none() {
            return;
        }
        if self.commit.is_some() {
            self.overview.pending = Some(block);
            self.show_all_changes(cx);
            return;
        }
        let Some(layout) = self.overview.layout.clone() else {
            self.overview.pending = Some(block);
            return;
        };
        let Some(placed) = layout.blocks.iter().find(|placed| placed.block == block) else {
            return;
        };
        let previous_file = self.current_file;
        let mut switched_from_files = false;
        if settings(cx).agent.enabled {
            if self.file_search.is_some() {
                self.close_file_search(window, cx);
            }
            if !self.tree_visible {
                self.toggle_tree(window, cx);
            }
            if !settings(cx).blocks_enabled() {
                switched_from_files = true;
                self.set_blocks(true, cx);
                self.rebuild_tree(cx);
                self.rebuild_rows();
            }
        }
        let key = SectionKey::Block(block);
        if let Some(section) = self.section_index(key) {
            if self.expand_section(key) {
                self.rebuild_rows();
            }
            let files = self.section_files(section);
            let file = files
                .iter()
                .copied()
                .find(|&file| !self.entry_viewed(Some(section), file))
                .or_else(|| files.first().copied());
            if switched_from_files {
                if let Some(left) = previous_file
                    && Some(left) != file
                    && settings(cx).auto_mark_viewed
                {
                    self.auto_mark(left, None, cx);
                }
                self.shown_at = None;
                self.overview.current = Some(key);
            }
            if let Some(file) = file {
                self.show_entry(section, file, cx);
            } else if switched_from_files {
                self.sync_scope(cx);
            }
            if let Some(heading_row) = self
                .rows
                .iter()
                .position(|r| r.section == section && r.heading.is_some())
            {
                self.reveal_tree_row(heading_row, gpui::ScrollStrategy::Top, cx);
            }
        } else {
            if switched_from_files {
                self.sync_scope(cx);
            }
            let order = self.tree.file_order();
            let mut files: Vec<(usize, Option<usize>, bool)> = placed
                .files
                .iter()
                .filter(|placement| self.is_tracked(placement.file))
                .map(|placement| {
                    let runs = (!placement.runs.is_empty()).then_some(placement.runs.as_slice());
                    let done = self.scope_state(placement.file, runs) == ViewedState::Viewed;
                    (placement.file, placement.runs.first().copied(), done)
                })
                .collect();
            files.sort_by_key(|(file, _, _)| order.iter().position(|f| f == file));
            let target = files
                .iter()
                .find(|(_, _, done)| !done)
                .or_else(|| files.first())
                .map(|&(file, run, _)| (file, run));
            if let Some((file, run)) = target {
                self.show_file(file, cx);
                self.scroll_to_run(file, run, cx);
            }
            self.overview.current = Some(SectionKey::Block(block));
        }
        self.focus_diff(window, cx);
        cx.notify();
    }

    fn resume_pending_block(&mut self, cx: &mut Context<Self>) {
        if self.commit.is_some() || self.overview.layout.is_none() {
            return;
        }
        let Some(block) = self.overview.pending.take() else {
            return;
        };
        let view = cx.entity();
        let handle = self.window_handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                view.update(cx, |this, cx| this.open_block(block, window, cx))
            });
        });
    }

    pub(in crate::review) fn overview_card(&self) -> Option<OverviewCard> {
        let parsed = self.overview.parsed.as_ref()?;
        let layout = self.overview.layout.as_ref()?;
        let viewed = |placement: &Placement| {
            let runs = (!placement.runs.is_empty()).then_some(placement.runs.as_slice());
            self.scope_state(placement.file, runs) == ViewedState::Viewed
        };
        let (blocks, deleted, rest) = if self.overview.blocks && !layout.blocks.is_empty() {
            let shown: Vec<usize> = layout.blocks.iter().map(|placed| placed.block).collect();
            let links = parsed.links_among(&shown);
            let blocks = layout
                .blocks
                .iter()
                .enumerate()
                .filter_map(|(ix, placed)| {
                    let block = parsed.blocks.get(placed.block)?;
                    Some(CardBlock {
                        block: placed.block,
                        number: ix + 1,
                        depth: block.depth,
                        title: block.title.clone(),
                        why: block.why.clone(),
                        impacts: block.impacts.clone(),
                        needs: numbered(links.needs(ix)),
                        files: placed.files.len(),
                        added: placed.added,
                        removed: placed.removed,
                        viewed: placed.files.iter().filter(|p| viewed(p)).count(),
                    })
                })
                .collect();
            let rest = |placements: &[Placement]| {
                (!placements.is_empty()).then(|| CardRest {
                    files: placements.len(),
                    viewed: placements.iter().filter(|p| viewed(p)).count(),
                })
            };
            (blocks, rest(&layout.deleted), rest(&layout.rest))
        } else {
            (Vec::new(), None, None)
        };
        let hidden = parsed
            .hidden
            .iter()
            .zip(&self.overview.hidden_checks)
            .map(|(candidate, &check)| CardHidden {
                path: candidate.path.clone(),
                evidence: candidate.evidence.clone(),
                pattern: candidate.pattern.clone(),
                check,
            })
            .collect();
        Some(OverviewCard {
            gist: parsed.gist.clone(),
            impacts: parsed.impacts.clone(),
            blocks,
            deleted,
            rest,
            hidden,
        })
    }
}
