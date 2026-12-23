//! Deleting one document, after the design reference: the person sees what goes and what stays,
//! types the document ID, and the delete happens only if the document is unchanged on the server.

use crate::bridge;
use crate::doc::EditorDoc;
use crate::icons::{Icon, icon};
use crate::model::{App, failure_title};
use ef_api::{ApiError, Request, Response};
use leptos::prelude::*;

pub(crate) const DIALOG: &str = "delete-dialog";

/// What listing the document's subcollections found.
type Listed = Option<Result<Vec<String>, ApiError>>;

/// List the subcollections of the editor's document. An answer for another document is dropped.
fn list_subcollections(app: App, listed: RwSignal<Listed>) {
    let Some(path) = app
        .editor
        .with_untracked(|e| e.as_ref().map(|e| e.path.clone()))
    else {
        return;
    };
    listed.set(None);
    leptos::task::spawn_local(async move {
        let request = Request::ListCollections {
            parent: Some(path.clone()),
            page_token: None,
        };
        let outcome = match bridge::call(&request).await {
            Response::Collections(page) => Ok(page.ids),
            Response::Error(error) => Err(error),
            other => Err(ApiError {
                kind: ef_api::ErrorKind::Other,
                message: format!("{other:?}"),
            }),
        };
        let still = app
            .editor
            .with_untracked(|e| e.as_ref().is_some_and(|e| e.path == path));
        if still {
            listed.set(Some(outcome));
        }
    });
}

/// What happens to the subcollections: they stay.
fn subcollection_words(listed: &Listed) -> String {
    match listed {
        None => "Listing subcollections…".to_owned(),
        Some(Err(error)) => format!(
            "Subcollections could not be listed ({}). Any that exist are not deleted.",
            error.message
        ),
        Some(Ok(ids)) if ids.is_empty() => "This document has no subcollections.".to_owned(),
        Some(Ok(ids)) => format!(
            "Its {} not deleted: {}. Their documents stay and remain reachable by path.",
            if ids.len() == 1 {
                "subcollection is"
            } else {
                "subcollections are"
            },
            ids.join(", ")
        ),
    }
}

/// The delete dialog. `opened` counts the times it was opened, so each opening lists afresh.
#[component]
pub(crate) fn DeleteDialog(opened: RwSignal<u32>) -> impl IntoView {
    let app = expect_context::<App>();
    let listed = RwSignal::new(None::<Result<Vec<String>, ApiError>>);
    let typed = RwSignal::new(String::new());
    let _effect = Effect::new(move |_| {
        if opened.get() != 0 {
            typed.set(String::new());
            list_subcollections(app, listed);
        }
    });
    let fact = move |pick: fn(&EditorDoc) -> Option<String>| {
        app.editor.with(|e| e.as_ref().and_then(pick))
    };
    let id = move || fact(|d| d.path.rsplit('/').next().map(str::to_owned)).unwrap_or_default();
    let matches = move || typed.with(|t| !t.is_empty() && *t == id());
    let wrong = move || typed.with(|t| !t.is_empty() && *t != id());
    let close = move || {
        app.editor_error.set(None);
        bridge::close_dialog(DIALOG);
    };
    let delete = move |_| {
        let stay = listed.with_untracked(|l| match l {
            Some(Ok(ids)) => ids.len(),
            _ => 0,
        });
        app.delete_editor(stay, move || bridge::close_dialog(DIALOG));
    };
    view! {
        <dialog id=DIALOG aria-labelledby="delete-title">
            <div class="dlg-body">
                <h2 id="delete-title">"Delete document"</h2>
                <p class="dlg-note">
                    <b class="mono">{move || fact(|d| Some(format!("/{}", d.path)))}</b>
                    {move || fact(|d| Some(format!(" and its {} fields will be deleted.", d.base.len())))}
                </p>
                <p class="dlg-note" id="delete-subs">{move || listed.with(subcollection_words)}</p>
                <p class="dlg-note">
                    "The delete goes through only if the document is still at update time "
                    <b class="mono">{move || fact(|d| d.update_time.clone())}</b>
                    ". It cannot be undone from here."
                </p>
                <div class="addf">
                    <label>"Type the document ID to enable delete."
                        <input id="delete-confirm" class="mono" autocomplete="off"
                            prop:value=move || typed.get()
                            on:input=move |ev| typed.set(event_target_value(&ev)) />
                    </label>
                </div>
                <Show when=wrong>
                    <p class="err-text">{icon(Icon::CircleAlert)} "Doesn’t match. Exact and case-sensitive."</p>
                </Show>
                <Show when=move || app.editor_error.with(Option::is_some)>
                    <div class="banner err" role="alert">
                        {icon(Icon::CircleAlert)}
                        <span class="grow">
                            <b>{move || app.editor_error.with(|e| e.as_ref().map(|e| failure_title(e.kind)))}</b>
                            " "
                            {move || app.editor_error.with(|e| e.as_ref().map(|e| e.message.clone()))}
                        </span>
                    </div>
                </Show>
                <div class="dlg-actions">
                    <button class="btn" on:click=move |_| close()>"Cancel"</button>
                    <button id="delete-go" class="btn danger" on:click=delete
                        disabled=move || !matches() || app.editor_busy.get()>
                        {move || if app.editor_busy.get() { "Deleting…" } else { "Delete document" }}
                    </button>
                </div>
            </div>
        </dialog>
    }
}
