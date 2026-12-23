//! Delete with subcollections, after the design reference: the person sees every document that
//! would go, types the document ID, and each document is deleted only if it is unchanged since
//! it was listed. The document itself goes last, and only if everything below it went.

use crate::activity::{Kind, Touched};
use crate::bridge::{self, call};
use crate::icons::{Icon, icon};
use crate::model::{App, failure_title, unexpected};
use ef_api::{ApiError, BulkItem, BulkState, ErrorKind, Request, Response, Tree, TreeDoc};
use leptos::prelude::*;
use std::collections::BTreeMap;

pub(crate) const DIALOG: &str = "tree-dialog";
/// The most writes in one request: Firestore's limit for a batch [P], which the shell enforces.
const BATCH: usize = 500;

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Report {
    /// Documents below the root that were deleted.
    deleted: usize,
    /// Documents that were not: changed since they were listed, or refused.
    kept: usize,
    /// A request got no answer, so some deletes may or may not have happened.
    unknown: bool,
    /// The server's words for the first refusal.
    why: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
enum Stage {
    Listing,
    Listed(Tree),
    Failed(ApiError),
    Running,
    Done(Report),
}

/// The dialog's state.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TreeDelete {
    stage: RwSignal<Stage>,
    typed: RwSignal<String>,
    /// The document, and its update time when the dialog opened.
    root: RwSignal<Option<(String, String)>>,
}

/// The collection a document is in.
fn collection_of(path: &str) -> &str {
    path.rsplit_once('/')
        .map_or(path, |(collection, _)| collection)
}

/// The log's record of a deleted document: every value it held.
fn lost(app: App, path: &str, fields: &ef_value::Fields) -> Touched {
    Touched {
        path: path.to_owned(),
        lines: app.lines(fields, &ef_value::Fields::new()),
    }
}

/// Delete `docs` in batches. Returns the documents deleted with what they held, how many were
/// kept, whether an answer went missing, and the first refusal's words.
async fn delete_below(app: App, docs: &[TreeDoc]) -> (Vec<Touched>, usize, bool, Option<String>) {
    let (mut gone, mut kept, mut why) = (Vec::new(), 0_usize, None);
    for batch in docs.chunks(BATCH) {
        let items = batch
            .iter()
            .map(|doc| BulkItem {
                path: doc.path.clone(),
                base_update_time: doc.update_time.clone().unwrap_or_default(),
                writes: None,
            })
            .collect();
        match call(&Request::BulkWrite { items }).await {
            Response::Bulk(results) if results.len() == batch.len() => {
                for (doc, result) in batch.iter().zip(results) {
                    if result.state == BulkState::Applied {
                        // The delete passed its precondition, so these are the values it removed.
                        let held = ef_value::decode_fields(doc.fields.clone()).unwrap_or_default();
                        gone.push(lost(app, &doc.path, &held));
                    } else {
                        kept += 1;
                        why = why.or(result.message);
                    }
                }
            }
            Response::Error(error) if error.kind == ErrorKind::OutcomeUnknown => {
                return (gone, kept, true, Some(error.message));
            }
            Response::Error(error) => {
                return (gone, kept + batch.len(), false, Some(error.message));
            }
            other => {
                return (
                    gone,
                    kept + batch.len(),
                    false,
                    Some(unexpected(&other).message),
                );
            }
        }
    }
    (gone, kept, false, why)
}

impl TreeDelete {
    pub(crate) fn new() -> Self {
        Self {
            stage: RwSignal::new(Stage::Listing),
            typed: RwSignal::new(String::new()),
            root: RwSignal::new(None),
        }
    }

    /// Open the dialog for the editor's document and list what is below it.
    pub(crate) fn open(self, app: App) {
        let root = app.editor.with_untracked(|e| {
            let doc = e.as_ref()?;
            Some((doc.path.clone(), doc.update_time.clone()?))
        });
        let Some((path, _)) = root.clone() else {
            return;
        };
        self.root.set(root);
        self.typed.set(String::new());
        self.stage.set(Stage::Listing);
        bridge::open_dialog(DIALOG);
        leptos::task::spawn_local(async move {
            let found = match call(&Request::ListTree { path: path.clone() }).await {
                Response::Tree(tree) => Stage::Listed(tree),
                Response::Error(error) => Stage::Failed(error),
                other => Stage::Failed(unexpected(&other)),
            };
            // An answer for a document the dialog has since left is dropped.
            if self
                .root
                .with_untracked(|r| r.as_ref().is_some_and(|(at, _)| *at == path))
            {
                self.stage.set(found);
            }
        });
    }

    fn id(self) -> String {
        self.root.with(|r| {
            r.as_ref()
                .and_then(|(path, _)| path.rsplit('/').next().map(str::to_owned))
                .unwrap_or_default()
        })
    }

    /// Whether everything is in place to delete: a whole listing with update times, and the ID.
    fn ready(self, app: App) -> bool {
        let listed = self.stage.with(|stage| match stage {
            Stage::Listed(tree) => {
                !tree.partial && tree.docs.iter().all(|d| d.update_time.is_some())
            }
            _ => false,
        });
        listed
            && (!app.must_type()
                || self
                    .typed
                    .with(|typed| !typed.is_empty() && *typed == self.id()))
    }

    fn run(self, app: App) {
        let (Stage::Listed(tree), Some((path, base))) =
            (self.stage.get_untracked(), self.root.get_untracked())
        else {
            return;
        };
        self.stage.set(Stage::Running);
        leptos::task::spawn_local(async move {
            // Children before their parents: the listing has parents first.
            let mut docs = tree.docs;
            docs.reverse();
            let (mut touched, kept, unknown, mut why) = delete_below(app, &docs).await;
            let gone = touched.len();
            let held = app.editor.with_untracked(|e| {
                e.as_ref()
                    .filter(|doc| doc.path == path)
                    .map(|doc| doc.base.clone())
            });
            let mut root = false;
            if kept == 0 && !unknown {
                let request = Request::DeleteDocument {
                    path: path.clone(),
                    base_update_time: base,
                };
                match call(&request).await {
                    Response::Deleted { .. } => {
                        root = true;
                        touched.push(lost(app, &path, &held.unwrap_or_default()));
                    }
                    Response::Error(error) => why = Some(error.message),
                    other => why = Some(unexpected(&other).message),
                }
            }
            app.log(Kind::TreeDelete, touched);
            if root {
                // The editor closes with its document, and this dialog with the editor.
                bridge::close_dialog(DIALOG);
                app.say(&format!("Deleted /{path} and {} documents below it.", gone));
                app.after_tree_delete(path);
                return;
            }
            self.stage.set(Stage::Done(Report {
                deleted: gone,
                kept,
                unknown,
                why,
            }));
        });
    }
}

/// What the listing found, by collection.
fn listing(tree: &Tree) -> impl IntoView + use<> {
    let mut groups: BTreeMap<&str, usize> = BTreeMap::new();
    for doc in &tree.docs {
        *groups.entry(collection_of(&doc.path)).or_default() += 1;
    }
    let rows: Vec<(String, usize)> = groups
        .into_iter()
        .map(|(at, count)| (at.to_owned(), count))
        .collect();
    let total = tree.docs.len();
    let partial = tree.partial;
    view! {
        <p class="dlg-note" id="tree-summary">
            {if total == 0 {
                "Nothing is stored below this document. Only the document itself would be deleted.".to_owned()
            } else {
                format!("{total} documents below it would be deleted, then the document itself.")
            }}
        </p>
        <ul class="imp-list" id="tree-groups">
            {rows.into_iter().map(|(at, count)| view! {
                <li class="imp-project"><span class="mono">"/" {at}</span> <span class="note">" " {count} " documents"</span></li>
            }).collect_view()}
        </ul>
        {partial.then(|| view! {
            <div class="banner err" role="alert">
                {icon(Icon::CircleAlert)}
                <span class="grow">
                    "There are more documents below this one than this app lists at once, so it will not \
                     delete them. Use the Firebase CLI for a tree this large."
                </span>
            </div>
        })}
        <p class="dlg-note">
            "Each document is deleted only if it is unchanged since this list was made. Documents below a \
             parent that was never written are found and listed too. This cannot be undone from here."
        </p>
    }
}

fn report(done: &Report) -> impl IntoView + use<> {
    let headline = if done.unknown {
        format!(
            "A request got no answer. {} documents were deleted for certain; others may or may not have been. \
             The document itself was not deleted. Open this dialog again to see what is left.",
            done.deleted
        )
    } else {
        format!(
            "{} documents were deleted and {} were not. The document itself was not deleted.",
            done.deleted, done.kept
        )
    };
    view! {
        <div class="banner err" id="tree-result" role="alert">
            {icon(Icon::CircleAlert)}
            <span class="grow">{headline} {done.why.clone().map(|why| format!(" {why}"))}</span>
        </div>
    }
}

/// The dialog.
#[component]
pub(crate) fn TreeDialog(tree: TreeDelete) -> impl IntoView {
    let app = expect_context::<App>();
    let path = move || {
        tree.root
            .with(|r| r.as_ref().map(|(path, _)| format!("/{path}")))
    };
    let running = move || tree.stage.with(|s| *s == Stage::Running);
    let done = move || tree.stage.with(|s| matches!(s, Stage::Done(_)));
    view! {
        <dialog id=DIALOG aria-labelledby="tree-title">
            <div class="dlg-body">
                <h2 id="tree-title">"Delete with subcollections"</h2>
                <p class="dlg-note"><b class="mono">{path}</b></p>
                {move || match tree.stage.get() {
                    Stage::Listing => view! { <p class="dlg-note">"Listing what is stored below this document…"</p> }.into_any(),
                    Stage::Running => view! { <p class="dlg-note">"Deleting…"</p> }.into_any(),
                    Stage::Failed(error) => view! {
                        <div class="banner err" role="alert">
                            {icon(Icon::CircleAlert)}
                            <span class="grow"><b>{failure_title(error.kind)}</b> " " {error.message}</span>
                        </div>
                    }.into_any(),
                    Stage::Listed(found) => listing(&found).into_any(),
                    Stage::Done(done) => report(&done).into_any(),
                }}
                <Show when=move || app.must_type() && tree.stage.with(|s| matches!(s, Stage::Listed(_)))>
                    <div class="addf">
                        <label>"Type the document ID to enable delete."
                            <input id="tree-confirm" class="mono" autocomplete="off"
                                prop:value=move || tree.typed.get()
                                on:input=move |ev| tree.typed.set(event_target_value(&ev)) />
                        </label>
                    </div>
                </Show>
                <div class="dlg-actions">
                    <button id="tree-close" class="btn" disabled=running on:click=move |_| bridge::close_dialog(DIALOG)>
                        {move || if done() { "Close" } else { "Cancel" }}
                    </button>
                    <Show when=move || !done()>
                        <button id="tree-go" class="btn danger" disabled=move || !tree.ready(app) || !app.writable()
                            on:click=move |_| tree.run(app)>
                            "Delete everything listed"
                        </button>
                    </Show>
                </div>
            </div>
        </dialog>
    }
}
