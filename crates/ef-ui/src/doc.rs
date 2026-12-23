//! The state of the document editor: the loaded document, its draft with undo, the copy of the
//! draft kept on this computer, a conflict with a newer version, and delete with undo.

use crate::activity::{Kind, Touched, differ};
use crate::bridge::call;
use crate::model::{App, Doc, decode_error, unexpected};
use ef_api::{ApiError, ErrorKind, Request, Response, SavedDraft};
use ef_core::columns::sample;
use ef_core::draft::{FieldWrite, apply, writes};
use ef_value::Fields;
use leptos::prelude::*;

/// A bound on the undo steps kept for one draft, so a long session cannot grow without limit.
const HISTORY: usize = 200;

/// The newer version of the document that a commit ran into.
#[derive(Debug, Clone, PartialEq)]
pub struct Theirs {
    /// Its fields; `None` if the document was deleted.
    pub fields: Option<Fields>,
    /// Its `update_time`.
    pub update_time: Option<String>,
}

/// A draft kept from an earlier version of the document, waiting for the person to decide.
#[derive(Debug, Clone, PartialEq)]
pub struct Stale {
    /// The `update_time` the draft was made from.
    pub update_time: String,
    /// What it would write.
    pub writes: Vec<FieldWrite>,
}

/// The document open in the editor.
#[derive(Debug, Clone, PartialEq)]
pub struct EditorDoc {
    /// The path below the document root.
    pub path: String,
    /// The fields as the server returned them.
    pub base: Fields,
    /// The copy being edited, while a draft is open.
    pub draft: Option<Fields>,
    /// Earlier states of the draft, oldest first: what Undo goes back to.
    pub past: Vec<Fields>,
    /// States undone, most recent last: what Redo goes forward to.
    pub future: Vec<Fields>,
    /// A kept draft that was made from an older version than `base`.
    pub stale: Option<Stale>,
    /// The newer version the last commit ran into.
    pub conflict: Option<Theirs>,
    /// The server's `update_time` for `base`: the precondition of a commit.
    pub update_time: Option<String>,
    /// When the document was created, as the server reported.
    pub create_time: Option<String>,
}

impl EditorDoc {
    /// What a commit of the draft would write.
    #[must_use]
    pub fn writes(&self) -> Vec<FieldWrite> {
        self.draft
            .as_ref()
            .map(|draft| writes(&self.base, draft))
            .unwrap_or_default()
    }
}

/// A deleted document, kept so the delete can be undone in this session.
#[derive(Debug, Clone, PartialEq)]
pub struct Deleted {
    /// Where it was.
    pub path: String,
    /// Its fields when it was deleted.
    pub fields: Fields,
    /// Its place in the grid, if it was listed there.
    pub row: Option<usize>,
}

fn to_api(found: Vec<FieldWrite>) -> Vec<ef_api::FieldWrite> {
    found
        .into_iter()
        .map(|write| ef_api::FieldWrite {
            path: write.path,
            value: write.value.as_ref().map(ef_value::encode),
        })
        .collect()
}

fn from_api(found: Vec<ef_api::FieldWrite>) -> Option<Vec<FieldWrite>> {
    found
        .into_iter()
        .map(|write| {
            let value = match write.value {
                Some(json) => Some(ef_value::decode(json).ok()?),
                None => None,
            };
            Some(FieldWrite {
                path: write.path,
                value,
            })
        })
        .collect()
}

/// Read one document, decoded.
async fn fetch(path: &str) -> Result<Option<Doc>, ApiError> {
    let request = Request::GetDocument {
        path: path.to_owned(),
    };
    match call(&request).await {
        Response::Document(Some(document)) => {
            let fields =
                ef_value::decode_fields(document.fields).map_err(|e| decode_error(path, &e))?;
            Ok(Some(Doc {
                id: document
                    .path
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned(),
                path: document.path,
                fields,
                create_time: document.create_time,
                update_time: document.update_time,
            }))
        }
        Response::Document(None) => Ok(None),
        Response::Error(error) => Err(error),
        other => Err(unexpected(&other)),
    }
}

/// The draft kept for `path`, if it still decodes.
async fn kept(path: &str) -> Option<Stale> {
    let request = Request::LoadDraft {
        path: path.to_owned(),
    };
    let Response::Draft(Some(saved)) = call(&request).await else {
        return None;
    };
    Some(Stale {
        update_time: saved.base_update_time,
        writes: from_api(saved.writes)?,
    })
}

impl App {
    /// Open a document in the editor, reading it fresh from the server.
    pub fn open_editor(self, path: String) {
        self.region.set(crate::model::Region::Editor);
        let same = self
            .editor
            .with_untracked(|e| e.as_ref().is_some_and(|e| e.path == path));
        if same {
            return;
        }
        self.editor.set(None);
        self.read_editor(path);
    }

    /// Open the document a string was guessed to be the ID of. The guess may be wrong, so the
    /// document is looked for first: when there is none, say so and stay where we are.
    pub fn open_guess(self, path: String) {
        leptos::task::spawn_local(async move {
            match fetch(&path).await {
                Ok(Some(_)) => self.open_editor(path),
                Ok(None) => self.say(&format!(
                    "No document at /{}. The link was a guess from the field's name.",
                    ef_core::display::name_shown(&path)
                )),
                Err(error) => self.say(&error.message),
            }
        });
    }

    /// Close the editor. A draft with changes stays kept on this computer and comes back when
    /// the document is opened again.
    pub fn close_editor(self) {
        let kept = self
            .editor
            .with_untracked(|e| e.as_ref().is_some_and(|e| !e.writes().is_empty()));
        self.editor.set(None);
        self.editor_error.set(None);
        self.go(crate::model::Region::Explorer);
        if kept {
            self.say("Draft kept on this computer. Open the document to continue.");
        }
    }

    /// Read the editor's document again. A kept draft is offered again afterwards.
    pub fn reload_editor(self) {
        if let Some(path) = self
            .editor
            .with_untracked(|e| e.as_ref().map(|e| e.path.clone()))
        {
            self.read_editor(path);
        }
    }

    /// Forget the draft, here and on this computer, and read the document again.
    pub fn drop_draft_and_reload(self) {
        let Some(path) = self
            .editor
            .with_untracked(|e| e.as_ref().map(|e| e.path.clone()))
        else {
            return;
        };
        self.editor_error.set(None);
        leptos::task::spawn_local(async move {
            let _done = call(&Request::DropDraft { path: path.clone() }).await;
            self.read_editor(path);
        });
    }

    fn read_editor(self, path: String) {
        self.editor_busy.set(true);
        leptos::task::spawn_local(async move {
            let outcome = match fetch(&path).await {
                Ok(Some(doc)) => Ok(doc),
                Ok(None) => Err(ApiError {
                    kind: ErrorKind::NotFound,
                    message: format!("There is no document at /{path}."),
                }),
                Err(error) => Err(error),
            };
            let saved = match &outcome {
                Ok(_) => kept(&path).await,
                Err(_) => None,
            };
            self.editor_busy.set(false);
            match outcome {
                Ok(doc) => {
                    self.refresh_row(&doc);
                    self.editor_error.set(None);
                    self.editor.set(Some(opened(doc, saved)));
                }
                Err(error) => self.editor_error.set(Some(error)),
            }
        });
    }

    /// Show a freshly read document in the grid row that lists it.
    pub(crate) fn refresh_row(self, fresh: &Doc) {
        self.loaded.update(|loaded| {
            let Some(loaded) = loaded else { return };
            let Some(row) = loaded.docs.iter_mut().find(|doc| doc.path == fresh.path) else {
                return;
            };
            row.fields = fresh.fields.clone();
            row.update_time.clone_from(&fresh.update_time);
            loaded.columns = sample(loaded.docs.iter().map(|doc| &doc.fields));
        });
    }

    /// Begin a draft from the loaded document.
    pub fn start_draft(self) {
        self.editor.update(|e| {
            if let Some(doc) = e {
                doc.draft = Some(doc.base.clone());
                doc.past.clear();
                doc.future.clear();
            }
        });
    }

    /// Throw the draft away, here and on this computer.
    pub fn discard_draft(self) {
        self.editor.update(|e| {
            if let Some(doc) = e {
                doc.draft = None;
                doc.past.clear();
                doc.future.clear();
            }
        });
        self.keep_draft();
    }

    /// Change the draft. A change that leaves it the same is not an undo step.
    pub fn edit_draft(self, change: impl FnOnce(&mut Fields)) {
        self.editor.update(|e| {
            let Some(doc) = e else { return };
            let Some(draft) = doc.draft.as_mut() else {
                return;
            };
            let before = draft.clone();
            change(draft);
            if writes(&before, draft).is_empty() {
                return;
            }
            doc.past.push(before);
            if doc.past.len() > HISTORY {
                drop(doc.past.remove(0));
            }
            doc.future.clear();
        });
        self.keep_draft();
    }

    /// Step the draft back (`back`) or forward again through its history.
    pub fn step_draft(self, back: bool) {
        self.editor.update(|e| {
            let Some(doc) = e else { return };
            let (from, to) = if back {
                (&mut doc.past, &mut doc.future)
            } else {
                (&mut doc.future, &mut doc.past)
            };
            let (Some(state), Some(draft)) = (from.pop(), doc.draft.as_mut()) else {
                return;
            };
            to.push(core::mem::replace(draft, state));
        });
        self.keep_draft();
    }

    /// Open the kept draft from an older version on the version now loaded: its writes are
    /// applied to the current fields, so what others changed elsewhere stays.
    pub fn adopt_stale(self) {
        self.editor.update(|e| {
            let Some(doc) = e else { return };
            let Some(stale) = doc.stale.take() else {
                return;
            };
            let mut draft = doc.base.clone();
            apply(&mut draft, &stale.writes);
            doc.draft = Some(draft);
            doc.past.clear();
            doc.future.clear();
        });
        self.keep_draft();
    }

    /// Keep the draft on this computer as it now stands, or forget it if it has no changes.
    /// One save runs at a time; a change made meanwhile is saved when that one returns, so an
    /// older state can never land after a newer one.
    fn keep_draft(self) {
        let (saving, _) = self.draft_saving.get_value();
        self.draft_saving.set_value((true, saving));
        if saving {
            return;
        }
        leptos::task::spawn_local(async move {
            for _ in 0..=HISTORY {
                let Some(doc) = self.editor.get_untracked() else {
                    break;
                };
                let found = doc.writes();
                let request = match doc.update_time {
                    Some(base_update_time) if !found.is_empty() => Request::SaveDraft {
                        path: doc.path,
                        draft: SavedDraft {
                            base_update_time,
                            writes: to_api(found),
                        },
                    },
                    _ => Request::DropDraft { path: doc.path },
                };
                if let Response::Error(error) = call(&request).await {
                    self.say(&format!(
                        "The draft could not be kept on this computer: {}",
                        error.message
                    ));
                }
                let (_, again) = self.draft_saving.get_value();
                if !again {
                    break;
                }
                self.draft_saving.set_value((true, false));
            }
            self.draft_saving.set_value((false, false));
        });
    }

    /// Commit the draft: write exactly the values that differ, only if the document is still at
    /// the version the draft was made from. `done` runs after a successful write. After a
    /// conflict the newer version is read, so the two can be compared.
    pub fn commit_editor(self, done: impl FnOnce() + 'static) {
        let Some(doc) = self.editor.get_untracked() else {
            return;
        };
        let found = doc.writes();
        let (false, Some(base_update_time)) = (found.is_empty(), doc.update_time) else {
            return;
        };
        self.editor_busy.set(true);
        leptos::task::spawn_local(async move {
            let request = Request::WriteDocument {
                path: doc.path.clone(),
                writes: to_api(found),
                base_update_time,
            };
            let response = call(&request).await;
            match response {
                Response::Written { .. } => {
                    let _done = call(&Request::DropDraft {
                        path: doc.path.clone(),
                    })
                    .await;
                    self.editor_busy.set(false);
                    self.editor_error.set(None);
                    done();
                    if let Some(draft) = &doc.draft {
                        let touched = Touched {
                            path: doc.path.clone(),
                            lines: self.lines(&doc.base, draft),
                        };
                        self.log(Kind::Edit, vec![touched]);
                    }
                    self.say("Committed. The document was reloaded from the server.");
                    self.read_editor(doc.path);
                }
                Response::Error(error) => {
                    if error.kind == ErrorKind::Conflict {
                        self.note_conflict(&doc.path).await;
                    }
                    self.editor_busy.set(false);
                    self.editor_error.set(Some(error));
                }
                other => {
                    self.editor_busy.set(false);
                    self.editor_error.set(Some(unexpected(&other)));
                }
            }
        });
    }

    /// Read the version a commit ran into and keep it beside the draft.
    async fn note_conflict(self, path: &str) {
        let Ok(now) = fetch(path).await else { return };
        let theirs = match now {
            Some(doc) => Theirs {
                fields: Some(doc.fields),
                update_time: doc.update_time,
            },
            None => Theirs {
                fields: None,
                update_time: None,
            },
        };
        self.editor.update(|e| {
            if let Some(doc) = e.as_mut().filter(|doc| doc.path == path) {
                doc.conflict = Some(theirs);
            }
        });
    }

    /// After a conflict: move the draft onto the newer version. Its writes are applied to the
    /// newer fields, so the draft keeps what it changed and takes everything else from the
    /// server. Nothing is written; the person reviews again.
    pub fn carry_over(self) {
        self.editor.update(|e| {
            let Some(doc) = e else { return };
            let mine = doc.writes();
            let Some(Theirs {
                fields: Some(newer),
                update_time,
            }) = doc.conflict.take()
            else {
                return;
            };
            let mut draft = newer.clone();
            apply(&mut draft, &mine);
            doc.base = newer;
            doc.update_time = update_time;
            doc.draft = Some(draft);
            doc.past.clear();
            doc.future.clear();
        });
        self.editor_error.set(None);
        self.keep_draft();
    }

    /// Delete the editor's document, only if it is still at the version that was loaded. `stay`
    /// is the number of subcollections that were listed and are left behind. `done` runs once
    /// the document is known to be gone.
    pub fn delete_editor(self, stay: usize, done: impl FnOnce() + 'static) {
        let Some(doc) = self.editor.get_untracked() else {
            return;
        };
        let Some(base_update_time) = doc.update_time.clone() else {
            return;
        };
        self.editor_busy.set(true);
        leptos::task::spawn_local(async move {
            let request = Request::DeleteDocument {
                path: doc.path.clone(),
                base_update_time,
            };
            let response = call(&request).await;
            self.editor_busy.set(false);
            match response {
                Response::Deleted { found_gone } => {
                    done();
                    self.finish_delete(doc, stay, found_gone).await;
                }
                Response::Error(error) => self.editor_error.set(Some(error)),
                other => self.editor_error.set(Some(unexpected(&other))),
            }
        });
    }

    /// What follows a delete that is known to have happened: the editor closes, the row goes,
    /// the write is logged and Undo is offered.
    async fn finish_delete(self, doc: EditorDoc, stay: usize, found_gone: bool) {
        let _done = call(&Request::DropDraft {
            path: doc.path.clone(),
        })
        .await;
        self.editor.set(None);
        self.editor_error.set(None);
        self.go(crate::model::Region::Explorer);
        let row = self.forget_row(&doc.path);
        let touched = Touched {
            path: doc.path.clone(),
            lines: self.lines(&doc.base, &Fields::new()),
        };
        self.log(Kind::Delete, vec![touched]);
        let left = match stay {
            0 => "",
            1 => " Its subcollection was not deleted.",
            _ => " Its subcollections were not deleted.",
        };
        let how = if found_gone {
            " The delete got no answer, but reading the path found no document."
        } else {
            ""
        };
        self.deleted.set(Some(Deleted {
            path: doc.path.clone(),
            fields: doc.base,
            row,
        }));
        self.toast_undo.set(true);
        self.toast
            .set(Some(format!("Deleted /{}.{left}{how}", doc.path)));
    }

    /// After a delete whose outcome is unknown: read the path and say what is there now.
    pub fn check_deleted(self, stay: usize, done: impl FnOnce() + 'static) {
        let Some(doc) = self.editor.get_untracked() else {
            return;
        };
        self.editor_busy.set(true);
        leptos::task::spawn_local(async move {
            let found = fetch(&doc.path).await;
            self.editor_busy.set(false);
            match found {
                Ok(None) => {
                    done();
                    self.finish_delete(doc, stay, true).await;
                }
                Ok(Some(_)) => {
                    self.editor_error.set(None);
                    self.editor_note.set(Some(
                        "Checked: the document is still there. It was not deleted.".to_owned(),
                    ));
                }
                Err(error) => self.editor_error.set(Some(error)),
            }
        });
    }

    /// After a commit whose outcome is unknown: read the document and compare it with the
    /// draft. Nothing is sent again.
    pub fn verify_commit(self, done: impl FnOnce() + 'static) {
        let Some(doc) = self.editor.get_untracked() else {
            return;
        };
        let Some(draft) = doc.draft.clone() else {
            return;
        };
        self.editor_busy.set(true);
        leptos::task::spawn_local(async move {
            let found = fetch(&doc.path).await;
            self.editor_busy.set(false);
            match found {
                Ok(Some(server)) if !differ(&server.fields, &draft) => {
                    let _done = call(&Request::DropDraft {
                        path: doc.path.clone(),
                    })
                    .await;
                    self.editor_error.set(None);
                    done();
                    let touched = Touched {
                        path: doc.path.clone(),
                        lines: self.lines(&doc.base, &draft),
                    };
                    self.log(Kind::Edit, vec![touched]);
                    self.say("Verified: your write was applied. The document was reloaded.");
                    self.read_editor(doc.path);
                }
                Ok(Some(server)) if server.update_time == doc.update_time => {
                    self.editor_error.set(None);
                    self.editor_note.set(Some(
                        "Verified: the write was not applied. The document is unchanged and \
                         your draft is intact; you can commit again."
                            .to_owned(),
                    ));
                }
                Ok(_) => {
                    self.note_conflict(&doc.path).await;
                    self.editor_error.set(Some(ApiError {
                        kind: ErrorKind::Conflict,
                        message: "The document on the server is neither the version you \
                                  loaded nor your draft. Compare before committing again."
                            .to_owned(),
                    }));
                }
                Err(error) => self.editor_error.set(Some(error)),
            }
        });
    }

    /// What follows deleting a document together with everything below it.
    pub(crate) fn after_tree_delete(self, path: String) {
        self.editor.set(None);
        self.editor_error.set(None);
        self.go(crate::model::Region::Explorer);
        let _row = self.forget_row(&path);
        leptos::task::spawn_local(async move {
            let _done = call(&Request::DropDraft { path }).await;
        });
    }

    /// Take a deleted document out of the rows on screen: it is known to be gone. Returns where
    /// it was.
    pub(crate) fn forget_row(self, path: &str) -> Option<usize> {
        self.selected.set(None);
        self.checked.update(|checked| {
            let _was = checked.remove(path);
        });
        let row = self.loaded.with_untracked(|loaded| {
            loaded
                .as_ref()
                .and_then(|loaded| loaded.docs.iter().position(|doc| doc.path == path))
        });
        if row.is_some() {
            self.loaded.update(|loaded| {
                if let Some(loaded) = loaded {
                    loaded.docs.retain(|doc| doc.path != path);
                }
            });
        }
        row
    }

    /// Put the last deleted document back: a new document at the same path with the same
    /// fields, only if nothing is there now. Its created and updated times are new.
    pub fn undo_delete(self) {
        let Some(gone) = self.deleted.get_untracked() else {
            return;
        };
        leptos::task::spawn_local(async move {
            let request = Request::CreateDocument {
                path: gone.path.clone(),
                fields: ef_value::encode_fields(&gone.fields),
            };
            match call(&request).await {
                Response::Written { .. } => {
                    self.deleted.set(None);
                    let touched = Touched {
                        path: gone.path.clone(),
                        lines: self.lines(&Fields::new(), &gone.fields),
                    };
                    self.log(Kind::Restore, vec![touched]);
                    if let (Some(row), Ok(Some(doc))) = (gone.row, fetch(&gone.path).await) {
                        self.loaded.update(|loaded| {
                            if let Some(loaded) = loaded {
                                loaded.docs.insert(row.min(loaded.docs.len()), doc);
                            }
                        });
                    }
                    self.say(&format!(
                        "Restored /{} with the same fields. Its created and updated times are new.",
                        gone.path
                    ));
                }
                Response::Error(error) => {
                    if error.kind == ErrorKind::Conflict {
                        self.deleted.set(None);
                    }
                    self.say(&format!("Not restored. {}", error.message));
                }
                other => self.say(&format!("Not restored. {}", unexpected(&other).message)),
            }
        });
    }
}

/// The editor's state for a freshly read document and the draft kept for it, if any. A draft
/// made from this very version is reopened; one from an older version waits for a decision.
fn opened(doc: Doc, saved: Option<Stale>) -> EditorDoc {
    let mut editor = EditorDoc {
        path: doc.path,
        base: doc.fields,
        draft: None,
        past: Vec::new(),
        future: Vec::new(),
        stale: None,
        conflict: None,
        update_time: doc.update_time,
        create_time: doc.create_time,
    };
    match saved {
        Some(stale) if Some(&stale.update_time) == editor.update_time.as_ref() => {
            let mut draft = editor.base.clone();
            apply(&mut draft, &stale.writes);
            editor.draft = Some(draft);
        }
        other => editor.stale = other,
    }
    editor
}
