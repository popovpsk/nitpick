use std::collections::HashMap;
use std::future::Future;
use std::rc::Rc;

use gpui::{
    App, ClipboardItem, Context, Entity, ParentElement as _, SharedString, Styled as _, Task,
    Window, px,
};
use gpui_component::{
    Disableable as _, Icon, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariant, ButtonVariants as _},
    h_flex,
    notification::Notification,
    sheet::Sheet,
    v_flex,
};
use review_core::{CopiedNote, NoteAnchor, Side, format_notes, side_lines};
use ui_components::diff::{DiffLinePosition, DiffSide};
use ui_resources::Icons;

use super::pending::{DraftView, render_sheet_draft};
use super::{Composer, ComposerTarget, ReviewSource, ReviewView, agent};
use crate::localization::tr;

#[derive(Default)]
pub struct LocalNotes {
    stored: Rc<Vec<app_db::StoredNote>>,
    load: Option<Task<()>>,
    writes: usize,
}

pub struct OpenNote {
    path: SharedString,
    anchor: NoteAnchor,
    moved: bool,
    saving: bool,
}

fn diff_side(side: Side) -> DiffSide {
    match side {
        Side::Old => DiffSide::Original,
        Side::New => DiffSide::Modified,
    }
}

fn lines_of(text: &str) -> Vec<String> {
    text.split('\n').map(str::to_string).collect()
}

fn anchor_of(note: &app_db::Note) -> NoteAnchor {
    NoteAnchor {
        side: if note.old_side { Side::Old } else { Side::New },
        line: note.line,
        code: note.code.clone(),
        above: lines_of(&note.above),
        below: lines_of(&note.below),
    }
}

impl ReviewView {
    pub(super) fn takes_notes(&self) -> bool {
        !matches!(self.source, ReviewSource::MergeRequest { .. })
    }

    fn notes_key(&self) -> (String, String) {
        (
            self.repo.root().to_string_lossy().into_owned(),
            agent::review_key(&self.source),
        )
    }

    pub(super) fn load_notes(&mut self, cx: &mut Context<Self>) {
        if !self.takes_notes() {
            return;
        }
        let Some(db) = crate::db::db(cx) else {
            return;
        };
        let (repo, key) = self.notes_key();
        let load = db.notes(&repo, &key);
        self.local_notes.load = Some(cx.spawn(async move |this, cx| {
            let result = load.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(notes) => this.set_notes(notes, cx),
                Err(err) => log::warn!("loading the review's notes: {err}"),
            });
        }));
    }

    fn set_notes(&mut self, notes: Vec<app_db::StoredNote>, cx: &mut Context<Self>) {
        if *self.local_notes.stored == notes {
            return;
        }
        self.local_notes.stored = Rc::new(notes);
        self.index_drafts();
        self.drop_stale_draft_edit();
        self.rebuild_annotations();
        cx.notify();
    }

    fn write_notes<F>(
        &mut self,
        write: impl FnOnce(&app_db::Db, &str, &str) -> F,
        cx: &mut Context<Self>,
        done: impl FnOnce(&mut Self, bool, &mut Context<Self>) + 'static,
    ) where
        F: Future<Output = app_db::Result<()>> + 'static,
    {
        let Some(db) = crate::db::db(cx) else {
            self.notify(Notification::error(tr().note_failed.clone()), cx);
            done(self, false, cx);
            return;
        };
        let (repo, key) = self.notes_key();
        let write = write(&db, &repo, &key);
        let read = db.notes(&repo, &key);
        self.local_notes.load = None;
        self.local_notes.writes += 1;
        self.drafts.busy = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = write.await;
            let notes = read.await;
            let _ = this.update(cx, |this, cx| {
                this.local_notes.writes = this.local_notes.writes.saturating_sub(1);
                this.drafts.busy = this.local_notes.writes > 0;
                if let Err(err) = &result {
                    log::warn!("saving the review's notes: {err}");
                    this.notify(
                        Notification::error(err.to_string()).title(tr().note_failed.clone()),
                        cx,
                    );
                }
                done(this, result.is_ok(), cx);
                match notes {
                    Ok(notes) => this.set_notes(notes, cx),
                    Err(err) => log::warn!("loading the review's notes: {err}"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn open_note(&self, position: &DiffLinePosition) -> Option<OpenNote> {
        let review = self.review.as_ref().filter(|r| r.commit.is_none())?;
        let file = &review.files[review.file_index(position.path())?];
        let side = match position.side() {
            DiffSide::Original => Side::Old,
            _ => Side::New,
        };
        let kind = file.shown_map().locate(side, position.line() as u32)?;
        let (side, line) = match (kind.new_line(), kind.old_line()) {
            (Some(line), _) => (Side::New, line),
            (None, Some(line)) => (Side::Old, line),
            (None, None) => return None,
        };
        let section = review.patch.get(file.patch.clone())?;
        Some(OpenNote {
            path: file.path.clone(),
            anchor: NoteAnchor::capture(&side_lines(section, side), side, line)?,
            moved: false,
            saving: false,
        })
    }

    pub(super) fn follow_open_note(&mut self, cx: &mut Context<Self>) {
        let Some(review) = self.review.clone().filter(|r| r.commit.is_none()) else {
            return;
        };
        let Some(note) = self.composer.as_ref().and_then(|c| c.note.as_ref()) else {
            return;
        };
        if note.saving {
            return;
        }
        let anchor = &note.anchor;
        let place = self.draft_file(&note.path).and_then(|ix| {
            let file = &review.files[ix];
            let lines = side_lines(review.patch.get(file.patch.clone())?, anchor.side);
            let line = anchor.locate(&lines).or_else(|| {
                let same = |&(number, _): &(u32, &str)| number == anchor.line;
                lines.iter().any(same).then_some(anchor.line)
            })?;
            Some((file.path.clone(), line))
        });
        let side = diff_side(anchor.side);
        match place {
            Some((path, line)) => {
                let Some(composer) = self.composer.as_mut() else {
                    return;
                };
                let Some(note) = composer.note.as_mut() else {
                    return;
                };
                let moved = path != note.path || line != note.anchor.line;
                if moved || note.moved {
                    note.moved = moved;
                    composer.target =
                        ComposerTarget::Line(DiffLinePosition::new(path, side, line as usize));
                }
            }
            None if self.composer_has_text(cx) => self.store_open_note(true, cx),
            None => self.composer = None,
        }
    }

    pub(super) fn save_note(&mut self, cx: &mut Context<Self>) {
        if !self.drafts.busy && self.composer_has_text(cx) {
            self.store_open_note(false, cx);
        }
    }

    fn store_open_note(&mut self, line_lost: bool, cx: &mut Context<Self>) {
        let Some(composer) = self.composer.as_mut() else {
            return;
        };
        let Some(open) = composer.note.as_mut() else {
            return;
        };
        open.saving = true;
        let note = app_db::Note {
            path: open.path.to_string(),
            old_side: open.anchor.side == Side::Old,
            line: open.anchor.line,
            above: open.anchor.above.join("\n"),
            code: open.anchor.code.clone(),
            below: open.anchor.below.join("\n"),
            body: composer.input.read(cx).value().trim().to_string(),
        };
        let input = composer.input.entity_id();
        self.write_notes(
            move |db, repo, key| db.add_note(repo, key, note),
            cx,
            move |this, saved, cx| {
                let same = |c: &&mut Composer| c.input.entity_id() == input;
                let Some(composer) = this.composer.as_mut().filter(same) else {
                    return;
                };
                if !saved {
                    if let Some(open) = composer.note.as_mut() {
                        open.saving = false;
                    }
                    return;
                }
                this.composer = None;
                this.rebuild_annotations();
                if line_lost {
                    this.notify(Notification::info(tr().note_kept.clone()), cx);
                }
            },
        );
    }

    pub(super) fn save_note_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.drafts.edit.as_ref().filter(|_| !self.drafts.busy) else {
            return;
        };
        let body = edit.input.read(cx).value().trim().to_string();
        let id = edit.id.clone();
        let mut stored = self.local_notes.stored.iter();
        let Some(mut edited) = stored.find(|note| note.id.to_string() == id).cloned() else {
            return;
        };
        if body.is_empty() {
            return;
        }
        edited.note.body = body;
        self.write_notes(
            move |db, repo, key| db.edit_note(repo, key, edited),
            cx,
            move |this, saved, _| {
                if saved && this.is_editing_draft(&id) {
                    this.drafts.edit = None;
                }
            },
        );
    }

    pub(super) fn delete_local_note(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Ok(id) = id.parse() {
            self.delete_notes(vec![id], cx);
        }
    }

    fn delete_notes(&mut self, ids: Vec<i64>, cx: &mut Context<Self>) {
        if self.drafts.busy {
            return;
        }
        let stored = &self.local_notes.stored;
        let last = stored.iter().all(|note| ids.contains(&note.id));
        self.write_notes(
            move |db, _, _| db.delete_notes(ids),
            cx,
            move |this, saved, cx| {
                if saved && last {
                    this.close_notes_sheet(cx);
                }
            },
        );
    }

    fn close_notes_sheet(&self, cx: &mut Context<Self>) {
        let handle = self.window_handle;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                if window.has_active_sheet(cx) {
                    window.close_sheet(cx);
                }
            });
        });
    }

    pub(super) fn index_notes(&mut self) {
        let stored = self.local_notes.stored.clone();
        let review = self.review.clone();
        let can_place = review.as_ref().is_some_and(|r| r.commit.is_none());
        let mut lines: HashMap<(usize, bool), Vec<(u32, &str)>> = HashMap::new();
        let mut list = Vec::with_capacity(stored.len());
        let mut keys = Vec::with_capacity(stored.len());
        for (ix, stored) in stored.iter().enumerate() {
            let note = &stored.note;
            let anchor = anchor_of(note);
            let file = self.draft_file(&note.path);
            let shown = review
                .as_deref()
                .and_then(|review| Some((review, file?)))
                .map(|(review, file)| (file, &review.files[file], &review.patch));
            let line = shown.filter(|_| can_place).and_then(|(ix, file, patch)| {
                let section = patch.get(file.patch.clone())?;
                let lines = lines
                    .entry((ix, note.old_side))
                    .or_insert_with(|| side_lines(section, anchor.side));
                anchor.locate(lines)
            });
            let path = match shown {
                Some((_, file, _)) => file.path.clone(),
                None => note.path.clone().into(),
            };
            let side = diff_side(anchor.side);
            let shown_line = line.unwrap_or(note.line);
            keys.push((file, Some(path.clone()), shown_line, ix));
            list.push(DraftView {
                id: stored.id.to_string(),
                body: note.body.clone().into(),
                reply_to: None,
                placed: line.map(|line| DiffLinePosition::new(path.clone(), side, line as usize)),
                path: Some(path),
                status: shown.map(|(_, file, _)| file.status),
                line_label: Some(format!("L{shown_line}").into()),
                context: (!note.code.is_empty()).then(|| note.code.clone().into()),
                outdated: can_place && line.is_none(),
            });
        }
        self.set_draft_list(list, keys, &tr().notes_title);
    }

    fn notes_subject(&self) -> String {
        match &self.source {
            ReviewSource::Branches { target, source } => {
                format!("the changes of `{source}` against `{target}`")
            }
            _ => "uncommitted changes".to_string(),
        }
    }

    pub(super) fn notes_text(&self) -> String {
        let notes = self.drafts.sheet.iter().filter_map(|row| {
            let draft = self.drafts.list.get(row.draft)?;
            let note = &self.local_notes.stored.get(row.draft)?.note;
            Some(CopiedNote {
                path: draft.path.as_ref()?,
                line: draft
                    .placed
                    .as_ref()
                    .map_or(note.line, |position| position.line() as u32),
                side: if note.old_side { Side::Old } else { Side::New },
                found: !draft.outdated,
                code: &note.code,
                body: &note.body,
            })
        });
        format_notes(&self.notes_subject(), notes)
    }

    fn copy_notes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.notes_text()));
        window.push_notification(Notification::success(tr().notes_copied.clone()), cx);
    }

    pub fn open_notes_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.entity();
        window.open_sheet(cx, move |sheet, _, cx| render_notes_sheet(sheet, &view, cx));
    }
}

fn confirm_delete_all(view: &Entity<ReviewView>, window: &mut Window, cx: &mut App) {
    let view = view.clone();
    window.open_alert_dialog(cx, move |alert, _, _| {
        let s = tr();
        let view = view.clone();
        alert
            .title(s.notes_delete_all_title.clone())
            .description(s.note_delete_desc.clone())
            .ok_text(s.notes_delete_all.clone())
            .ok_variant(ButtonVariant::Danger)
            .show_cancel(true)
            .on_ok(move |_, _, cx| {
                view.update(cx, |this, cx| {
                    let ids = this.local_notes.stored.iter().map(|n| n.id).collect();
                    this.delete_notes(ids, cx)
                });
                true
            })
    });
}

fn render_notes_sheet(sheet: Sheet, view: &Entity<ReviewView>, cx: &App) -> Sheet {
    let s = tr();
    let this = view.read(cx);
    let rows = this.drafts.sheet.clone();
    let busy = this.drafts.busy;
    let delete_view = view.clone();
    let copy_view = view.clone();
    let footer = h_flex()
        .w_full()
        .gap_2()
        .justify_between()
        .child(
            Button::new("notes-delete-all")
                .ghost()
                .small()
                .label(s.notes_delete_all.clone())
                .disabled(busy || rows.is_empty())
                .on_click(move |_, window, cx| confirm_delete_all(&delete_view, window, cx)),
        )
        .child(
            Button::new("notes-copy")
                .primary()
                .small()
                .icon(Icon::new(Icons::Copy))
                .label(s.notes_copy.clone())
                .tooltip(s.notes_copy_tip.clone())
                .disabled(rows.is_empty())
                .on_click(move |_, window, cx| {
                    copy_view.update(cx, |this, cx| this.copy_notes(window, cx))
                }),
        );
    sheet
        .title(s.notes_title.clone())
        .size(px(480.))
        .child(
            v_flex().gap_2().pb_4().children(
                rows.iter()
                    .filter_map(|row| render_sheet_draft(view, *row, cx)),
            ),
        )
        .footer(footer)
}

#[cfg(test)]
#[path = "local_notes_tests.rs"]
mod tests;
