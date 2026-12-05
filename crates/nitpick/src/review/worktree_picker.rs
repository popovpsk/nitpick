use gpui::{AppContext as _, Context, Entity, Subscription, Task, Window, px};
use ui_resources::Icons;

use super::{ReviewEvent, ReviewSource, ReviewView};
use crate::localization::tr;
use crate::picker::{Picker, PickerEvent, WorktreeInfo, list_worktrees, worktree_entries};

pub struct WorktreePicker {
    picker: Entity<Picker>,
    items: Vec<WorktreeInfo>,
    _load: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl WorktreePicker {
    pub fn new(window: &mut Window, cx: &mut Context<ReviewView>) -> Self {
        let picker = cx.new(|cx| {
            Picker::new(
                Icons::GitBranch,
                || tr().search_worktrees.clone(),
                px(440.),
                window,
                cx,
            )
        });
        let subscriptions = vec![
            cx.subscribe_in(&picker, window, |this, _, event, window, cx| {
                this.on_worktree_picker(event, window, cx)
            }),
            cx.observe(&picker, |_, _, cx| cx.notify()),
        ];
        Self {
            picker,
            items: Vec::new(),
            _load: Task::ready(()),
            _subscriptions: subscriptions,
        }
    }

    pub fn picker(&self) -> &Entity<Picker> {
        &self.picker
    }

    pub fn has_multiple(&self) -> bool {
        self.items.len() > 1
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

impl ReviewView {
    pub(super) fn close_worktree_picker(&mut self, cx: &mut Context<Self>) {
        self.worktree_picker
            .picker
            .update(cx, |picker, cx| picker.close(cx));
    }

    fn on_worktree_picker(
        &mut self,
        event: &PickerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            PickerEvent::Open => self.load_worktree_choices(window, cx),
            PickerEvent::Confirm { entry, .. } => self.pick_worktree(*entry, cx),
        }
    }

    pub(super) fn load_worktree_choices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.source.is_working_tree() {
            return;
        }
        let picker = self.worktree_picker.picker.clone();
        picker.update(cx, |picker, cx| {
            let empty = picker.is_empty(cx);
            picker.set_loading(empty, cx);
        });
        let repo = self.repo.clone();
        self.worktree_picker._load = cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_spawn(async move { list_worktrees(&repo) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(items) => this.install_worktree_choices(items, window, cx),
                Err(err) => {
                    log::warn!("worktrees: {err}");
                    picker.update(cx, |picker, cx| picker.set_loading(false, cx));
                }
            });
        });
    }

    fn install_worktree_choices(
        &mut self,
        items: Vec<WorktreeInfo>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = self.working_tree_root();
        let checked = items.iter().position(|item| item.path == active);
        let entries = worktree_entries(&items);
        self.worktree_picker.items = items;
        self.worktree_picker.picker.update(cx, |picker, cx| {
            picker.set_entries(entries, checked, window, cx)
        });
        cx.notify();
    }

    fn pick_worktree(&mut self, entry: usize, cx: &mut Context<Self>) {
        let Some(chosen) = self.worktree_picker.items.get(entry) else {
            return;
        };
        if chosen.path == self.working_tree_root() {
            return;
        }
        let worktree = (!chosen.is_current).then(|| chosen.path.clone());
        cx.emit(ReviewEvent::Open(ReviewSource::WorkingTree { worktree }));
    }
}
