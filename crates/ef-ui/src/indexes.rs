//! Indexes: the composite index definitions of the connected database, read from Google. Read
//! only: this app never creates or deletes an index.

use crate::bridge::call;
use crate::icons::{Icon, icon};
use crate::model::{App, failure_title, unexpected};
use ef_api::{ApiError, IndexInfo, IndexList, Request, Response};
use leptos::prelude::*;

/// How a field is indexed, in a few characters.
fn mode_words(mode: &str) -> &str {
    match mode {
        "ASCENDING" => "↑ ascending",
        "DESCENDING" => "↓ descending",
        "CONTAINS" => "array contains",
        "VECTOR" => "vector",
        "SEARCH" => "search",
        other => other,
    }
}

fn state_words(state: &str) -> (&'static str, &str) {
    match state {
        "READY" => ("chip", "Ready"),
        "CREATING" => ("chip env", "Building"),
        "NEEDS_REPAIR" => ("chip chip-production", "Needs repair"),
        other => ("chip", other),
    }
}

fn scope_words(scope: &str) -> &str {
    match scope {
        "COLLECTION" => "Collection",
        "COLLECTION_GROUP" => "Collection group",
        other => other,
    }
}

fn row(index: IndexInfo) -> impl IntoView {
    let (class, state) = state_words(&index.state);
    let state = state.to_owned();
    view! {
        <tr>
            <td class="nm mono">{index.collection}</td>
            <td>{scope_words(&index.scope).to_owned()}</td>
            <td>
                {index.fields.into_iter().map(|field| view! {
                    <span class="chip idx-field">
                        <span class="mono">{field.path}</span> " " {mode_words(&field.mode).to_owned()}
                    </span>
                }).collect_view()}
            </td>
            <td><span class=class>{state}</span></td>
        </tr>
    }
}

/// One line about what was read.
fn note_words(list: Option<&Result<IndexList, ApiError>>) -> String {
    match list {
            None => "Reading the index definitions…".to_owned(),
            Some(Ok(found)) if !found.kept => {
                "The emulator keeps no indexes: it serves every query without one. \
                 Connect to a Google Cloud database to see its indexes."
                    .to_owned()
            }
            Some(Ok(found)) if found.indexes.is_empty() => {
                "This database has no composite indexes. Single-field indexes are automatic and are not listed."
                    .to_owned()
            }
            Some(Ok(found)) => format!(
                "{} composite indexes{}. Single-field indexes are automatic and are not listed.",
                found.indexes.len(),
                if found.partial { ", and more that were not read" } else { "" }
            ),
            Some(Err(_)) => String::new(),
        }
}

/// The refusal, if reading the indexes was refused.
fn problem(list: RwSignal<Option<Result<IndexList, ApiError>>>) -> impl IntoView {
    view! {
            <Show when=move || list.with(|l| matches!(l, Some(Err(_))))>
                <div class="banner err" role="alert">
                    {icon(Icon::CircleAlert)}
                    <span class="grow">
                        <b>{move || list.with(|l| match l {
                            Some(Err(e)) => failure_title(e.kind),
                            _ => "",
                        })}</b>
                        " "
                        {move || list.with(|l| match l {
                            Some(Err(e)) => e.message.clone(),
                            _ => String::new(),
                        })}
                    </span>
                </div>
            </Show>
    }
}

/// The Indexes page.
#[component]
pub(crate) fn Indexes() -> impl IntoView {
    let app = expect_context::<App>();
    let list = RwSignal::new(None::<Result<IndexList, ApiError>>);
    let find = RwSignal::new(String::new());
    let load = move || {
        list.set(None);
        leptos::task::spawn_local(async move {
            list.set(Some(match call(&Request::ListIndexes).await {
                Response::Indexes(found) => Ok(found),
                Response::Error(error) => Err(error),
                other => Err(unexpected(&other)),
            }));
        });
    };
    load();
    let shown = move || {
        let find = find.get();
        list.with(|l| match l {
            Some(Ok(found)) => found
                .indexes
                .iter()
                .filter(|i| i.collection.contains(find.trim()))
                .cloned()
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        })
    };
    let kept = move || list.with(|l| matches!(l, Some(Ok(found)) if found.kept));
    let note = move || list.with(|l| note_words(l.as_ref()));
    let database = move || {
        app.status.with(|s| {
            s.as_ref().and_then(|s| {
                s.connection
                    .as_ref()
                    .map(|c| format!("{} · {}", c.project, c.database))
            })
        })
    };
    view! {
        <div class="settings wide">
            <h1>"Indexes" <span class="chip mono">{database}</span></h1>
            <p class="dlg-note">
                "Composite index definitions, read from Google. Read-only: Emberfield never creates or deletes an index."
            </p>
            {problem(list)}
            <div class="act-tools">
                <input id="idx-find" aria-label="Filter by collection" placeholder="Filter by collection"
                    autocomplete="off" prop:value=move || find.get()
                    on:input=move |ev| find.set(event_target_value(&ev)) />
                <button id="idx-refresh" class="btn small" on:click=move |_| load()>
                    {icon(Icon::Refresh)} "Read again"
                </button>
            </div>
            <p class="side-note" id="idx-note">{note}</p>
            <Show when=move || kept() && !shown().is_empty()>
                <table class="ed-compare" id="idx-table">
                    <thead><tr><th>"Collection"</th><th>"Scope"</th><th>"Fields, in index order"</th><th>"State"</th></tr></thead>
                    <tbody>{move || shown().into_iter().map(row).collect_view()}</tbody>
                </table>
            </Show>
        </div>
    }
}
