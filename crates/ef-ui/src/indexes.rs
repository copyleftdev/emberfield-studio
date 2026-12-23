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

/// How one field is indexed, in words: the dimension of a vector is part of its definition.
fn field_words(field: &ef_api::IndexField) -> String {
    match field.dimension {
        Some(dimension) => format!("vector, {dimension} dimensions"),
        None => mode_words(&field.mode).to_owned(),
    }
}

/// The index as an entry of `firestore.indexes.json`, the file the Firebase CLI deploys.
fn definition(index: &IndexInfo) -> String {
    let fields: Vec<String> = index
        .fields
        .iter()
        .map(|field| {
            let path = serde_json::Value::String(field.path.clone());
            match (field.dimension, field.mode.as_str()) {
                (Some(dimension), _) => format!(
                    "    {{ \"fieldPath\": {path}, \"vectorConfig\": {{ \"dimension\": {dimension}, \"flat\": {{}} }} }}"
                ),
                (None, "CONTAINS") => {
                    format!("    {{ \"fieldPath\": {path}, \"arrayConfig\": \"CONTAINS\" }}")
                }
                (None, mode) => format!("    {{ \"fieldPath\": {path}, \"order\": \"{mode}\" }}"),
            }
        })
        .collect();
    format!(
        "{{\n  \"collectionGroup\": {},\n  \"queryScope\": \"{}\",\n  \"fields\": [\n{}\n  ]\n}}",
        serde_json::Value::String(index.collection.clone()),
        index.scope,
        fields.join(",\n")
    )
}

/// Everything a row shows, in lower case: what the filter looks through.
fn haystack(index: &IndexInfo) -> String {
    let mut text = format!(
        "{} {} {}",
        index.collection,
        scope_words(&index.scope),
        state_words(&index.state).1
    );
    for field in &index.fields {
        text.push(' ');
        text.push_str(&field.path);
        text.push(' ');
        text.push_str(&field_words(field));
    }
    text.to_lowercase()
}

fn row(app: App, index: IndexInfo) -> impl IntoView {
    let (class, state) = state_words(&index.state);
    let state = state.to_owned();
    let json = definition(&index);
    let label = format!("Copy the definition of the index on {}", index.collection);
    view! {
        <tr>
            <td class="nm mono">{ef_core::display::name_shown(&index.collection)}</td>
            <td>{scope_words(&index.scope).to_owned()}</td>
            <td>
                {index.fields.iter().map(|field| view! {
                    <span class="chip idx-field">
                        <span class="mono">{ef_core::display::name_shown(&field.path)}</span> " " {field_words(field)}
                    </span>
                }).collect_view()}
            </td>
            <td><span class=class>{state}</span></td>
            <td>
                <button class="btn quiet small idx-copy" aria-label=label
                    title="Copy as an entry of firestore.indexes.json"
                    on:click=move |_| {
                        crate::bridge::copy_text(&json);
                        app.say("Index definition copied as firestore.indexes.json");
                    }>
                    {icon(Icon::Copy)} "Copy"
                </button>
            </td>
        </tr>
    }
}

/// What the rows are ordered by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    Collection,
    Scope,
    State,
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

/// The indexes the filter leaves, in the chosen order.
fn listed(list: Option<&Result<IndexList, ApiError>>, find: &str, by: By) -> Vec<IndexInfo> {
    let needle = find.trim().to_lowercase();
    let mut rows = match list {
        Some(Ok(found)) => found
            .indexes
            .iter()
            .filter(|index| needle.is_empty() || haystack(index).contains(&needle))
            .cloned()
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    // A stable sort: within one collection, scope or state the server's order stays.
    match by {
        By::Collection => rows.sort_by(|a, b| a.collection.cmp(&b.collection)),
        By::Scope => rows.sort_by(|a, b| a.scope.cmp(&b.scope)),
        By::State => rows.sort_by(|a, b| a.state.cmp(&b.state)),
    }
    rows
}

/// The table of indexes; a click on a heading orders by it.
#[component]
fn Table(rows: Signal<Vec<IndexInfo>>, by: RwSignal<By>) -> impl IntoView {
    let app = expect_context::<App>();
    let head = move |this: By, label: &'static str| {
        view! {
            <th aria-sort=move || if by.get() == this { "ascending" } else { "none" }>
                <button class="sortbtn" class:on=move || by.get() == this
                    on:click=move |_| by.set(this)>{label}</button>
            </th>
        }
    };
    view! {
        <table class="ed-compare" id="idx-table">
            <thead><tr>
                {head(By::Collection, "Collection")}
                {head(By::Scope, "Scope")}
                <th>"Fields, in index order"</th>
                {head(By::State, "State")}
                <th><span class="sr-only">"Actions"</span></th>
            </tr></thead>
            <tbody>{move || rows.get().into_iter().map(|index| row(app, index)).collect_view()}</tbody>
        </table>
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
    let by = RwSignal::new(By::Collection);
    let shown = move || list.with(|l| listed(l.as_ref(), &find.get(), by.get()));
    let all = move || {
        list.with(|l| match l {
            Some(Ok(found)) => found.indexes.len(),
            _ => 0,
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
                <input id="idx-find" aria-label="Filter indexes" placeholder="Filter by collection, field, scope or state"
                    autocomplete="off" prop:value=move || find.get()
                    on:input=move |ev| find.set(event_target_value(&ev)) />
                <button id="idx-refresh" class="btn small" on:click=move |_| load()>
                    {icon(Icon::Refresh)} "Read again"
                </button>
            </div>
            <p class="side-note" id="idx-note">{note}</p>
            <Show when=move || kept() && all() != 0 && !find.with(|f| f.trim().is_empty())>
                <p class="side-note" id="idx-shown">
                    {move || match shown().len() {
                        0 => format!("None of the {} indexes matches the filter.", all()),
                        n => format!("{n} of {} shown.", all()),
                    }}
                </p>
            </Show>
            <Show when=move || kept() && !shown().is_empty()>
                <Table rows=Signal::derive(shown) by />
            </Show>
        </div>
    }
}
