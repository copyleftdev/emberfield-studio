//! The explorer, after the design reference: tabs, the path, a toolbar of server filters, the
//! result grid and its pager. Filters and sort are a draft until they are run.

use crate::bridge;
use crate::filter::FilterDialog;
use crate::icons::{Icon, icon};
use crate::model::{App, Clause, Region, failure_title};
use crate::results::{Results, visible_rows};
use ef_core::display::value_text;
use ef_query::Op;
use ef_value::Value;
use leptos::prelude::*;

/// The explorer: the open tabs, and the collection in front.
#[component]
pub(crate) fn Explorer() -> impl IntoView {
    let app = expect_context::<App>();
    view! {
        <Tabs />
        <DeletedBanner />
        <Show
            when=move || app.front_tab().is_some()
            fallback=|| view! {
                <div class="empty">
                    {icon(Icon::Tree)}
                    <strong>"Choose a collection"</strong>
                    <span>"Pick a collection on the left to load its first documents."</span>
                </div>
            }
        >
            <Crumbs />
            <Toolbar />
            <StaleBanner />
            <PageNotice />
            <Tray />
            <Results explorer=true />
        </Show>
        <FilterDialog />
        <crate::missing::MissingDialog />
    }
}

/// The last document deleted in this session: its snapshot is still here, to copy or to write
/// back as a new document.
#[component]
fn DeletedBanner() -> impl IntoView {
    let app = expect_context::<App>();
    let path = move || app.deleted.with(|d| d.as_ref().map(|d| d.path.clone()));
    let copy = move |_| {
        let text = app.deleted.with_untracked(|d| {
            d.as_ref()
                .map(|d| ef_value::encode_pretty(&ef_value::Value::Map(d.fields.clone())))
        });
        if let Some(text) = text {
            bridge::copy_text(&text);
            app.say("Last snapshot copied as typed JSON");
        }
    };
    view! {
        <Show when=move || path().is_some()>
            <div class="banner" id="deleted-banner" role="status">
                {icon(Icon::Trash)}
                <span class="grow">
                    "Deleted " <b class="mono">{move || path().map(|p| format!("/{p}"))}</b>
                    ". Its last snapshot is kept here until you leave this connection. Recreating \
                     writes a new document at the same path with new created and updated times."
                </span>
                <button id="copy-snapshot" class="btn small" on:click=copy>
                    {icon(Icon::Copy)} "Copy last snapshot as JSON"
                </button>
                <button id="recreate" class="btn small" disabled=move || !app.writable()
                    on:click=move |_| app.undo_delete()>
                    {icon(Icon::FileJson)} "Recreate as new document"
                </button>
                <button class="btn icon quiet small" aria-label="Dismiss" on:click=move |_| app.deleted.set(None)>
                    {icon(Icon::Close)}
                </button>
            </div>
        </Show>
    }
}

/// The id of whichever tab is in front.
const FRONT_TAB: &str = "front-tab";

/// One tab per open collection.
#[component]
pub(crate) fn Tabs() -> impl IntoView {
    let app = expect_context::<App>();
    // The strip scrolls sideways without a scrollbar, so the tab in front is brought into view.
    let _front = Effect::new(move |_| {
        let _ = (app.region.get(), app.front_tab(), app.tabs().len());
        request_animation_frame(|| bridge::reveal(FRONT_TAB));
    });
    view! {
        <div class="tabs" role="tablist" aria-label="Workbench tabs">
            {move || app.tabs().into_iter().map(|(index, collection)| {
                let front = move || app.region.get() == Region::Explorer && app.front_tab() == Some(index);
                let close_label = format!("Close {collection}");
                view! {
                    <span class="tab" class:front=front id=move || front().then_some(FRONT_TAB)>
                        <button role="tab" aria-selected=move || if front() { "true" } else { "false" }
                            tabindex=move || if front() { "0" } else { "-1" }
                            on:click=move |_| app.show_tab(index)>
                            {icon(Icon::Folder)} <span class="mono">{collection}</span>
                        </button>
                        <button class="tab-close" aria-label=close_label
                            on:click=move |_| app.close_tab(index)>
                            {icon(Icon::Close)}
                        </button>
                    </span>
                }
            }).collect_view()}
            <DocumentTab />
        </div>
    }
}

/// The tab of the document open in the editor, with a dot while its draft has changes.
#[component]
fn DocumentTab() -> impl IntoView {
    let app = expect_context::<App>();
    let path = move || app.editor.with(|e| e.as_ref().map(|e| e.path.clone()));
    let front = move || app.region.get() == Region::Editor;
    let dirty = move || {
        app.editor
            .with(|e| e.as_ref().is_some_and(|doc| !doc.writes().is_empty()))
    };
    view! {
        <Show when=move || path().is_some()>
            <span class="tab" class:front=front id=move || front().then_some(FRONT_TAB)>
                <button role="tab" aria-selected=move || if front() { "true" } else { "false" }
                    on:click=move |_| app.go(Region::Editor)>
                    {icon(Icon::FileJson)} <span class="mono">{path}</span>
                    <Show when=dirty>
                        <span class="dot" role="img" aria-label="Unsaved draft"></span>
                    </Show>
                </button>
                <button class="tab-close" aria-label="Close document" on:click=move |_| app.close_editor()>
                    {icon(Icon::Close)}
                </button>
            </span>
        </Show>
    }
}

/// Where the grid reads from: project, database, then the collection path. Parent collections
/// are links.
#[component]
fn Crumbs() -> impl IntoView {
    let app = expect_context::<App>();
    let path = move || app.front_collection().unwrap_or_default();
    let target = move || {
        app.status.with(|s| {
            s.as_ref()
                .and_then(|s| s.connection.as_ref())
                .map(|c| (c.project.clone(), c.database.clone()))
        })
    };
    view! {
        <div class="crumbs">
            <ol aria-label="Path">
                {move || target().map(|(project, database)| view! {
                    <li>{project}</li>
                    <li class="sep" aria-hidden="true">"/"</li>
                    <li class="mono">{database}</li>
                })}
                {move || {
                    let full = path();
                    let segments: Vec<String> = full.split('/').map(str::to_owned).collect();
                    let last = segments.len().saturating_sub(1);
                    segments.iter().enumerate().map(|(index, segment)| {
                        let prefix = segments.iter().take(index + 1).cloned().collect::<Vec<_>>().join("/");
                        let link = index % 2 == 0 && index != last;
                        view! {
                            <li class="sep" aria-hidden="true">"/"</li>
                            <li class="mono" aria-current=(index == last).then_some("location")>
                                {if link {
                                    view! {
                                        <button class="crumb" on:click=move |_| app.open_collection(prefix.clone())>
                                            {segment.clone()}
                                        </button>
                                    }.into_any()
                                } else {
                                    view! { <span>{segment.clone()}</span> }.into_any()
                                }}
                            </li>
                        }
                    }).collect_view()
                }}
            </ol>
            <button class="btn icon quiet small" aria-label="Copy collection path"
                on:click=move |_| {
                    bridge::copy_text(&format!("/{}", path()));
                    app.say("Collection path copied");
                }>
                {icon(Icon::Copy)}
            </button>
        </div>
    }
}

/// The operator as the toolbar writes it.
pub(crate) const fn op_text(op: Op) -> &'static str {
    match op {
        Op::Eq => "==",
        Op::Ne => "!=",
        Op::Lt => "<",
        Op::Le => "<=",
        Op::Gt => ">",
        Op::Ge => ">=",
        Op::ArrayContains => "array-contains",
        Op::ArrayContainsAny => "array-contains-any",
        Op::In => "in",
        Op::NotIn => "not-in",
    }
}

fn value_class(value: &Value) -> &'static str {
    match value {
        Value::String(_) => "s",
        Value::Integer(_) | Value::Double(_) => "n",
        _ => "op",
    }
}

/// A filter's value as the chip shows it: the items of a list, not their count.
fn clause_value(value: &Value) -> String {
    match value {
        Value::Array(items) => items.iter().map(value_text).collect::<Vec<_>>().join(", "),
        other => value_text(other),
    }
}

/// The type the chip names: for a list, the type of its items.
fn clause_kind(value: &Value) -> &'static str {
    match value {
        Value::Array(items) => items.first().map_or("list", |item| item.kind().name()),
        other => other.kind().name(),
    }
}

fn clause_chip(app: App, index: usize, clause: &Clause) -> impl IntoView + use<> {
    let label = format!("Remove filter on {}", clause.field);
    view! {
        <span class="clause">
            <span class="f">{clause.field.clone()}</span>
            <span class="op">{op_text(clause.op)}</span>
            <span class=value_class(&clause.value)>{clause_value(&clause.value)}</span>
            <em>{clause_kind(&clause.value)}</em>
            <button aria-label=label on:click=move |_| app.draft.update(|draft| {
                if index < draft.clauses.len() {
                    drop(draft.clauses.remove(index));
                }
            })>
                {icon(Icon::Close)}
            </button>
        </span>
    }
}

/// Search within what is loaded, the server filters, and Run.
#[component]
fn Toolbar() -> impl IntoView {
    let app = expect_context::<App>();
    let loaded = move || app.loaded.with(|l| l.as_ref().map_or(0, |l| l.docs.len()));
    let on_key = move |ev: leptos::ev::KeyboardEvent| {
        if app.pressed(&ev, ef_api::Command::Run) {
            ev.prevent_default();
            app.run_explorer();
        }
    };
    view! {
        <div class="toolbar" role="toolbar" aria-label="Query" on:keydown=on_key>
            <div class="find">
                {icon(Icon::Search)}
                <label for="find" class="sr-only">"Search loaded results"</label>
                <input id="find" type="search" autocomplete="off"
                    placeholder=move || format!("Search loaded results ({})", loaded())
                    prop:value=move || app.find.get()
                    on:input=move |ev| app.find.set(event_target_value(&ev)) />
            </div>
            <div class="clauses" aria-label="Server query clauses">
                {move || app.draft.with(|draft| {
                    draft.clauses.iter().enumerate()
                        .map(|(index, clause)| clause_chip(app, index, clause))
                        .collect_view()
                })}
            </div>
            <button class="btn quiet" on:click=move |_| bridge::open_dialog("filter-dialog")
                disabled=move || app.loaded.with(Option::is_none)>
                {icon(Icon::Filter)} "Add filter"
            </button>
            <button id="missing-open" class="btn quiet"
                title="Find parents that were never written but have documents below them"
                on:click=move |_| bridge::open_dialog(crate::missing::DIALOG)
                disabled=move || app.current.with(Option::is_none)>
                "Missing parents…"
            </button>
            <div class="spacer"></div>
            <span class="chip" title="The default limit, from Settings. A query that names a limit uses its own.">
                {move || format!("limit {}", app.prefs().default_limit)}
            </span>
            <button class="btn icon" aria-label="Refresh snapshot" title="Run the last query again"
                disabled=move || app.busy.get()
                on:click=move |_| {
                    app.draft.set(app.ran.get_untracked());
                    app.run_explorer();
                }>
                {icon(Icon::Refresh)}
            </button>
            <button id="run-query" class="btn primary run"
                disabled=move || app.busy.get() on:click=move |_| app.run_explorer()>
                {move || if app.busy.get() { icon(Icon::Loader).into_any() } else { icon(Icon::Play).into_any() }}
                <span>{move || if app.busy.get() { "Running…" } else { "Run query" }}</span>
            </button>
        </div>
    }
}

/// Says that the toolbar no longer describes the rows below it.
#[component]
fn StaleBanner() -> impl IntoView {
    let app = expect_context::<App>();
    let sorted = move || app.draft.with(|draft| !draft.sort.is_empty());
    view! {
        <Show when=move || app.stale()>
            <div class="banner" role="status">
                {icon(Icon::Alert)}
                <span class="grow">
                    "The current filters and sort have not been run."
                    <Show when=sorted>
                        " Sorting by a field leaves out documents that do not have it."
                    </Show>
                </span>
                <button class="btn quiet small" on:click=move |_| app.run_explorer()>"Run query"</button>
            </div>
        </Show>
    }
}

/// What went wrong with the last run. Rows already on screen stay, labelled as older.
#[component]
pub(crate) fn PageNotice() -> impl IntoView {
    let app = expect_context::<App>();
    view! {
        <Show when=move || app.page_error.with(Option::is_some)>
            <div class="banner err" role="alert">
                {icon(Icon::CircleAlert)}
                <span class="grow">
                    <b>{move || app.page_error.with(|e| e.as_ref().map(|e| failure_title(e.kind)))}</b>
                    " "
                    {move || app.page_error.with(|e| e.as_ref().map(|e| e.message.clone()))}
                    <Show when=move || app.loaded.with(Option::is_some)>
                        " The rows below are from the last successful load."
                    </Show>
                </span>
            </div>
        </Show>
    }
}

/// What can be done with the ticked rows. They are always rows that are loaded and visible.
#[component]
fn Tray() -> impl IntoView {
    let app = expect_context::<App>();
    let count = move || app.checked.with(std::collections::BTreeSet::len);
    let any = move || count() != 0;
    let copy = move |_| {
        let ids: Vec<String> = app.loaded.with_untracked(|l| {
            l.as_ref()
                .map(|l| {
                    visible_rows(l, "")
                        .into_iter()
                        .filter(|(_, doc)| app.checked.with_untracked(|c| c.contains(&doc.path)))
                        .map(|(_, doc)| doc.id.clone())
                        .collect()
                })
                .unwrap_or_default()
        });
        bridge::copy_text(&ids.join("\n"));
        app.say(&format!("{} document IDs copied", ids.len()));
    };
    // The selected documents as one JSON array: each with its path and its typed fields.
    let export = move |_| {
        let docs: Vec<serde_json::Value> = app.loaded.with_untracked(|l| {
            l.as_ref()
                .map(|l| {
                    visible_rows(l, "")
                        .into_iter()
                        .filter(|(_, doc)| app.checked.with_untracked(|c| c.contains(&doc.path)))
                        .map(|(_, doc)| {
                            serde_json::json!({
                                "path": doc.path,
                                "fields": ef_value::encode_fields(&doc.fields),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default()
        });
        let count = docs.len();
        let text = serde_json::to_string_pretty(&docs).unwrap_or_default();
        bridge::copy_text(&text);
        app.say(&format!("{count} documents copied as typed JSON"));
    };
    let bulk = crate::bulk::Bulk::new();
    let why = move || {
        if app.writable() {
            ""
        } else {
            "This connection is read-only"
        }
    };
    view! {
        <crate::bulk::BulkDialog bulk />
        <Show when=any>
            <div class="selection-tray">
                <span>{move || format!("{} selected", count())}</span>
                <span class="tray-note">"from loaded results only"</span>
                <div class="spacer"></div>
                <button id="bulk-edit" class="btn quiet small" disabled=move || !app.writable() title=why
                    on:click=move |_| bulk.open(app, crate::bulk::Kind::Edit)>
                    {icon(Icon::Pencil)} "Edit field…"
                </button>
                <button id="bulk-delete" class="btn quiet small" disabled=move || !app.writable() title=why
                    on:click=move |_| bulk.open(app, crate::bulk::Kind::Delete)>
                    {icon(Icon::Trash)} "Delete…"
                </button>
                <button class="btn quiet small" on:click=copy>{icon(Icon::Copy)} "Copy IDs"</button>
                <button id="export-selected" class="btn quiet small" on:click=export
                    title="Copy the selected documents as typed JSON">
                    {icon(Icon::FileJson)} "Export selected"
                </button>
                <button class="btn icon quiet small" aria-label="Clear selection"
                    on:click=move |_| app.checked.update(std::collections::BTreeSet::clear)>
                    {icon(Icon::Close)}
                </button>
            </div>
        </Show>
    }
}
