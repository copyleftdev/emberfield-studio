//! Missing documents: parents that were never written, or were deleted, and still have documents
//! below them. A query does not return them, so a result never holds them; the Firebase console
//! shows them in italics. This dialog finds them by reading the collection's names, which is
//! asked for by a button because each name read is billed as a document read. What it finds is
//! then listed at the end of the Explorer's grid, in italics, until another collection is opened.

use crate::bridge::{self, call};
use crate::icons::{Icon, icon};
use crate::model::{App, failure_title, unexpected};
use ef_api::{ApiError, Missing, Request, Response};
use ef_core::display::name_shown;
use leptos::prelude::*;

pub(crate) const DIALOG: &str = "missing-dialog";

/// The subcollections under one missing document, once asked for.
type Below = RwSignal<Option<Result<Vec<String>, ApiError>>>;

fn list_below(path: String, below: Below) {
    leptos::task::spawn_local(async move {
        let request = Request::ListCollections {
            parent: Some(path),
            page_token: None,
        };
        below.set(Some(match call(&request).await {
            Response::Collections(page) => Ok(page.ids),
            Response::Error(error) => Err(error),
            other => Err(unexpected(&other)),
        }));
    });
}

/// One missing document and a way to what is below it.
fn item(app: App, path: String) -> impl IntoView {
    view! {
        <li class="imp-project">
            <span class="mono miss-path">"/" {name_shown(&path)}</span>
            {ways(app, path)}
        </li>
    }
}

/// The missing documents found in `collection`, if it has been looked through.
pub(crate) fn found_in(app: App, collection: &str) -> Vec<String> {
    app.missing.with(|found| match found {
        Some((at, paths)) if at == collection => paths.clone(),
        _ => Vec::new(),
    })
}

/// A missing document's row at the end of the grid: its ID in italics and the way below it.
pub(crate) fn row(app: App, explorer: bool, path: String, span: usize) -> impl IntoView {
    let id = path.rsplit('/').next().unwrap_or_default().to_owned();
    view! {
        <tr class="missing-row">
            {explorer.then(|| view! { <td class="selc"></td> })}
            <th class="idc c-id" class:first=!explorer scope="row"
                title="No document is stored at this ID; documents are stored below it.">
                <i>{name_shown(&id)}</i>
            </th>
            <td colspan=span.max(1)>
                <span class="note">"No document here: never written, or deleted. "</span>
                {ways(app, path)}
            </td>
        </tr>
    }
}

/// The subcollections below a missing document, asked for by a button and opened by one each.
fn ways(app: App, path: String) -> impl IntoView {
    let below: Below = RwSignal::new(None);
    let asked = RwSignal::new(false);
    let (at, under) = (path.clone(), path);
    view! {
            <Show when=move || !asked.get()>
                <button class="btn quiet small" on:click={
                    let at = at.clone();
                    move |_| {
                        asked.set(true);
                        list_below(at.clone(), below);
                    }
                }>"Show subcollections"</button>
            </Show>
            {move || below.get().map(|found| match found {
                Err(error) => view! { <span class="err-text">{failure_title(error.kind)} " " {error.message}</span> }.into_any(),
                Ok(ids) if ids.is_empty() => view! { <span class="note">"Nothing is below it now."</span> }.into_any(),
                Ok(ids) => ids.into_iter().map(|id| {
                    let target = format!("{under}/{id}");
                    view! {
                        <button class="sub" on:click=move |_| {
                            bridge::close_dialog(DIALOG);
                            app.open_collection(target.clone());
                        }>
                            {icon(Icon::Folder)} <span class="mono truncate">{name_shown(&id)}</span>
                        </button>
                    }
                }).collect_view().into_any(),
            })}
    }
}

fn found_view(app: App, found: Missing) -> impl IntoView {
    let summary = match (found.paths.len(), found.partial) {
        (0, false) => format!("None: all {} documents here exist.", found.read),
        (0, true) => format!(
            "None among the first {} names; the collection holds more.",
            found.read
        ),
        (n, false) => format!("{n} missing among {} names read.", found.read),
        (n, true) => format!(
            "{n} missing among the first {} names; the collection holds more, which were not read.",
            found.read
        ),
    };
    let listed = (!found.paths.is_empty())
        .then_some("They are also listed at the end of the grid, in italics.");
    view! {
        <p class="dlg-note" id="missing-summary">{summary} " " {listed}</p>
        <ul class="imp-list" id="missing-list">
            {found.paths.into_iter().map(|path| item(app, path)).collect_view()}
        </ul>
    }
}

/// The dialog, for the collection the Explorer is showing.
#[component]
pub(crate) fn MissingDialog() -> impl IntoView {
    let app = expect_context::<App>();
    let state = RwSignal::new(None::<Result<Missing, ApiError>>);
    let looking = RwSignal::new(false);
    // Another collection starts with nothing looked for.
    let _reset = Effect::new(move |_| {
        let _collection = app.current.get();
        state.set(None);
    });
    let look = move |_| {
        let Some(collection) = app.current.get_untracked() else {
            return;
        };
        looking.set(true);
        leptos::task::spawn_local(async move {
            let answer = match call(&Request::ListMissing {
                collection: collection.clone(),
            })
            .await
            {
                Response::Missing(found) => Ok(found),
                Response::Error(error) => Err(error),
                other => Err(unexpected(&other)),
            };
            looking.set(false);
            // An answer for a collection the Explorer has since left is dropped.
            if app
                .current
                .with_untracked(|now| now.as_deref() == Some(collection.as_str()))
            {
                app.missing.set(
                    answer
                        .as_ref()
                        .ok()
                        .map(|found| (collection.clone(), found.paths.clone())),
                );
                state.set(Some(answer));
            }
        });
    };
    view! {
        <dialog id=DIALOG aria-labelledby="missing-title">
            <div class="dlg-body">
                <h2 id="missing-title">"Missing documents"</h2>
                <p class="dlg-note">
                    "A document that was never written, or was deleted, can still have documents below it. \
                     A query does not return it, so it has no row until it is looked for. Looking reads the names in "
                    <b class="mono">{move || app.current.get().map(|c| format!("/{c}"))}</b>
                    ", at most 2,000. On Google Cloud each name read is billed as one document read."
                </p>
                {move || state.get().map(|answer| match answer {
                    Ok(found) => found_view(app, found).into_any(),
                    Err(error) => view! {
                        <div class="banner err" role="alert">
                            {icon(Icon::CircleAlert)}
                            <span class="grow"><b>{failure_title(error.kind)}</b> " " {error.message}</span>
                        </div>
                    }.into_any(),
                })}
                <div class="dlg-actions">
                    <button class="btn" on:click=move |_| bridge::close_dialog(DIALOG)>"Close"</button>
                    <button id="missing-look" class="btn primary" disabled=move || looking.get() on:click=look>
                        {move || if looking.get() { "Reading names…" } else if state.with(Option::is_some) { "Look again" } else { "Look for them" }}
                    </button>
                </div>
            </div>
        </dialog>
    }
}
