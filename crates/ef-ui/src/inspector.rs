//! The typed inspector: the selected document's fields, its wire source and its subcollections.
//! Read-only in this build; there is no control here that can write.

use crate::bridge;
use crate::icons::{Icon, icon};
use crate::model::{App, Doc, failure_title};
use ef_api::{ApiError, Request, Response};
use ef_core::display::{glyph, name_shown};
use ef_core::draft::value_at;
use ef_core::inspect::{FieldRow, rows};
use ef_value::{Kind, Value};
use leptos::prelude::*;
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Fields,
    Source,
    Subcollections,
}

/// The inspector panel.
#[component]
pub(crate) fn Inspector() -> impl IntoView {
    let app = expect_context::<App>();
    let doc = Memo::new(move |_| {
        let index = app.selected.get()?;
        app.loaded
            .with(|l| l.as_ref().and_then(|l| l.docs.get(index).cloned()))
    });
    let tab = RwSignal::new(Tab::Fields);
    view! {
        <aside class="insp" id="insp" aria-label="Document inspector" class:nothing=move || doc.with(Option::is_none)>
            <Show
                when=move || doc.with(Option::is_some)
                fallback=|| view! {
                    <div class="empty">
                        {icon(Icon::Document)}
                        <strong>"No document selected"</strong>
                        <span>"Select a row to inspect its typed fields."</span>
                    </div>
                }
            >
                <Header doc />
                <Tabs tab />
                <div class="insp-body">
                    {move || match tab.get() {
                        Tab::Fields => view! { <Fields doc /> }.into_any(),
                        Tab::Source => view! { <Source doc /> }.into_any(),
                        Tab::Subcollections => view! { <Subcollections doc /> }.into_any(),
                    }}
                </div>
                <div class="insp-foot">
                    <p>{move || if app.writable() {
                        "Open the document to edit it as a draft. Nothing is written until you commit."
                    } else {
                        "This connection is read-only. The editor opens the document for viewing."
                    }}</p>
                    <Show when=move || app.region.get() == crate::model::Region::Query>
                        <button id="open-in-explorer" class="btn"
                            disabled=move || doc.with(|d| d.as_ref().is_none_or(|d| d.path.is_empty()))
                            title="Open this document's collection in the Explorer"
                            on:click=move |_| {
                                let parent = doc.with_untracked(|d| {
                                    d.as_ref().and_then(|d| d.path.rsplit_once('/').map(|(parent, _)| parent.to_owned()))
                                });
                                if let Some(collection) = parent {
                                    app.open_collection(collection);
                                    app.region.set(crate::model::Region::Explorer);
                                }
                            }>
                            {icon(Icon::Tree)} "Open in Explorer"
                        </button>
                    </Show>
                    <button id="open-editor" class="btn"
                        disabled=move || doc.with(|d| d.as_ref().is_none_or(|d| d.path.is_empty()))
                        on:click=move |_| {
                            if let Some(path) = doc.with_untracked(|d| d.as_ref().map(|d| d.path.clone())) {
                                app.open_editor(path);
                            }
                        }>
                        {icon(Icon::Pencil)} "Open editor"
                    </button>
                </div>
            </Show>
        </aside>
    }
}

#[component]
fn Header(doc: Memo<Option<Doc>>) -> impl IntoView {
    let app = expect_context::<App>();
    let path = move || {
        doc.with(|d| {
            d.as_ref()
                .filter(|d| !d.path.is_empty())
                .map(|d| format!("/{}", d.path))
                .unwrap_or_default()
        })
    };
    let title = move || {
        doc.with(|d| match d {
            Some(d) if d.path.is_empty() => "Aggregation result".to_owned(),
            Some(d) => d.path.rsplit('/').next().unwrap_or_default().to_owned(),
            None => String::new(),
        })
    };
    let updated = move || doc.with(|d| d.as_ref().and_then(|d| d.update_time.clone()));
    view! {
        <div class="insp-head">
            <div class="row">
                {icon(Icon::FileJson)}
                <h2 class="mono">{title}</h2>
                <button class="btn icon quiet small" aria-label="Close inspector"
                    on:click=move |_| app.inspector.set(false)>
                    {icon(Icon::Close)}
                </button>
            </div>
            <Show when=move || !path().is_empty()>
                <div class="path">
                    <span class="inspect-path">{path}</span>
                    <button class="btn icon quiet small" aria-label="Copy document path"
                        on:click=move |_| {
                            bridge::copy_text(&path());
                            app.say("Document path copied");
                        }>
                        {icon(Icon::Copy)}
                    </button>
                </div>
            </Show>
            <div class="meta">
                <Show when=move || !app.writable()>
                    <span class="chip ro">{icon(Icon::Lock)} "Read-only"</span>
                </Show>
                {move || updated().map(|t| view! { <span class="chip mono">{format!("updated {t}")}</span> })}
            </div>
        </div>
    }
}

#[component]
fn Tabs(tab: RwSignal<Tab>) -> impl IntoView {
    let button = move |this: Tab, label: &'static str| {
        view! {
            <button role="tab"
                aria-selected=move || if tab.get() == this { "true" } else { "false" }
                on:click=move |_| tab.set(this)>
                {label}
            </button>
        }
    };
    view! {
        <div class="insp-tabs" role="tablist" aria-label="Document views">
            {button(Tab::Fields, "Fields")}
            {button(Tab::Source, "Typed source")}
            {button(Tab::Subcollections, "Subcollections")}
        </div>
    }
}

#[component]
fn Fields(doc: Memo<Option<Doc>>) -> impl IntoView {
    let app = expect_context::<App>();
    let expanded = RwSignal::new(BTreeSet::<String>::new());
    // A different document starts closed: expansion keys belong to the document they came from.
    let _effect = Effect::new(move |_| {
        let _path = doc.with(|d| d.as_ref().map(|d| d.path.clone()));
        expanded.set(BTreeSet::new());
    });
    let listed = move || {
        doc.with(|d| {
            d.as_ref()
                .map(|d| {
                    expanded.with(|open| {
                        rows(&d.fields, open)
                            .into_iter()
                            .map(|row| {
                                let target = match value_at(&d.fields, &row.path) {
                                    Some(Value::Reference(name)) => Points::Reference(name.clone()),
                                    Some(Value::String(id)) => Points::Id(id.clone()),
                                    _ => Points::Nowhere,
                                };
                                (row, target)
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .unwrap_or_default()
        })
    };
    view! {
        <div class="fields" role="tabpanel">
            <Show when=move || listed().is_empty()>
                <p class="side-note">"This document has no fields."</p>
            </Show>
            {move || listed().into_iter().map(|(row, target)| field_row(app, row, target, expanded)).collect_view()}
        </div>
    }
}

/// What a value may open: a reference's document, or the document a string may be the ID of.
enum Points {
    Reference(String),
    Id(String),
    Nowhere,
}

fn field_row(
    app: App,
    row: FieldRow,
    target: Points,
    expanded: RwSignal<BTreeSet<String>>,
) -> impl IntoView + use<> {
    let key = row.key.clone();
    let toggle = move |_| {
        expanded.update(|open| {
            if !open.remove(&key) {
                let _new = open.insert(key.clone());
            }
        });
    };
    let indent = format!("padding-left: calc(8px + {} * 16px)", row.depth);
    let disclosure = if row.expandable {
        view! {
            <button class="disc" on:click=toggle aria-label=format!("Expand {}", row.label)
                aria-expanded=if row.expanded { "true" } else { "false" }>
                {icon(Icon::ChevronRight)}
            </button>
        }
        .into_any()
    } else {
        view! { <span></span> }.into_any()
    };
    let class = match row.kind {
        _ if row.expandable => "vl m",
        Kind::String => "vl s",
        Kind::Integer | Kind::Double => "vl n",
        Kind::Boolean | Kind::Null => "vl b",
        Kind::Reference => "vl r",
        _ => "vl",
    };
    view! {
        <div class="f" style=indent>
            {disclosure}
            <span class="tg" title=row.kind.name()>{glyph(row.kind)}</span>
            <span class="nm field-name">{name_shown(&row.label)}</span>
            {match target {
                Points::Reference(name) => view! { <span class=class>{crate::refs::reference(app, &name)}</span> }.into_any(),
                Points::Id(id) => {
                    let link = ef_core::links::naming_field(&row.path)
                        .and_then(|field| crate::refs::id_link(app, field, &id, row.text.clone()));
                    view! { <span class=class>{link.unwrap_or_else(|| row.text.into_any())}</span> }.into_any()
                }
                Points::Nowhere => view! { <span class=class>{row.text}</span> }.into_any(),
            }}
        </div>
    }
}

#[component]
fn Source(doc: Memo<Option<Doc>>) -> impl IntoView {
    let text = move || {
        doc.with(|d| {
            d.as_ref()
                .map(|d| ef_value::encode_pretty(&Value::Map(d.fields.clone())))
        })
    };
    view! {
        <div class="source" role="tabpanel">
            <p class="side-note">"The document as a Firestore value: every type is explicit."</p>
            <pre class="src" tabindex="0" aria-label="Typed source">{text}</pre>
        </div>
    }
}

/// The document's subcollections, listed when the tab opens. An answer for a document that is no
/// longer selected is dropped.
#[component]
fn Subcollections(doc: Memo<Option<Doc>>) -> impl IntoView {
    let app = expect_context::<App>();
    let listed = RwSignal::new(None::<Result<Vec<String>, ApiError>>);
    let _effect = Effect::new(move |_| {
        let Some(path) = doc.with(|d| d.as_ref().map(|d| d.path.clone())) else {
            return;
        };
        // An aggregation result is not a document: it has no path and no subcollections.
        if path.is_empty() {
            listed.set(Some(Ok(Vec::new())));
            return;
        }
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
            let still = doc.with_untracked(|d| d.as_ref().is_some_and(|d| d.path == path));
            if still {
                listed.set(Some(outcome));
            }
        });
    });
    let open = move |id: String| {
        if let Some(path) = doc.with_untracked(|d| d.as_ref().map(|d| d.path.clone())) {
            app.open_collection(format!("{path}/{id}"));
        }
    };
    view! {
        <div class="subs" role="tabpanel">
            {move || match listed.get() {
                None => view! { <p class="side-note">"Listing subcollections…"</p> }.into_any(),
                Some(Err(error)) => view! {
                    <div class="banner err" role="alert">
                        {icon(Icon::CircleAlert)}
                        <span class="grow"><b>{failure_title(error.kind)}</b> " " {error.message}</span>
                    </div>
                }.into_any(),
                Some(Ok(ids)) if ids.is_empty() => {
                    view! { <p class="side-note">"This document has no subcollections."</p> }.into_any()
                }
                Some(Ok(ids)) => ids.into_iter().map(|id| {
                    let target = id.clone();
                    view! {
                        <button class="sub" on:click=move |_| open(target.clone())>
                            {icon(Icon::Folder)} <span class="mono truncate">{id}</span>
                        </button>
                    }
                }).collect_view().into_any(),
            }}
        </div>
    }
}
