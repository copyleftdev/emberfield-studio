//! The editor's field table. In a draft, any value that is not a map or an array can be
//! replaced by a value of any type; anything can be removed; and a value can be added to the
//! document, to a map, or to the end of an array.

use crate::bridge;
use crate::editor::{draft_changes, drafting, shown};
use crate::icons::{Icon, icon};
use crate::model::App;
use ef_core::display::glyph;
use ef_core::draft::{AddError, Step, add_at, remove_at, replace_at, value_at};
use ef_core::entry::{TYPES, editable, hint, no_text, parse};
use ef_core::inspect::{FieldRow, rows};
use ef_value::Kind;
use leptos::prelude::*;
use std::collections::BTreeSet;

/// What the inline value editor holds.
#[derive(Debug, Clone, Copy)]
struct Form {
    /// The value being edited, by its place in the document.
    path: RwSignal<Option<Vec<Step>>>,
    kind: RwSignal<String>,
    text: RwSignal<String>,
    error: RwSignal<Option<String>>,
}

/// The resource name document paths of the connected database hang under.
pub(crate) fn root(app: App) -> String {
    app.status.with_untracked(|s| {
        s.as_ref()
            .and_then(|s| s.connection.as_ref())
            .map(|c| format!("projects/{}/databases/{}/documents", c.project, c.database))
            .unwrap_or_default()
    })
}

/// A place in the document as text: `shipping.items[0]`.
fn place(path: &[Step]) -> String {
    let mut out = String::new();
    for step in path {
        match step {
            Step::Field(name) if out.is_empty() => out.push_str(name),
            Step::Field(name) => {
                out.push('.');
                out.push_str(name);
            }
            Step::Index(index) => out.push_str(&format!("[{index}]")),
        }
    }
    out
}

/// The field table and, in a draft, the form that adds a value.
/// Add a field to the document, and open or close every map and array at once.
fn tree_tools(
    app: App,
    expanded: RwSignal<BTreeSet<String>>,
    target: RwSignal<Vec<Step>>,
) -> impl IntoView {
    view! {
        <div class="ftool">
            <Show when=move || drafting(app)>
                <button id="add-top" class="btn small" on:click=move |_| {
                    target.set(Vec::new());
                    bridge::reveal("add-name");
                    bridge::focus_element("add-name");
                }>
                    {icon(Icon::Plus)} "Add field…"
                </button>
            </Show>
            <button id="expand-all" class="btn small quiet" on:click=move |_| {
                let all = app.editor.with_untracked(|e| {
                    e.as_ref().map(|doc| ef_core::inspect::container_keys(shown(doc))).unwrap_or_default()
                });
                expanded.set(all);
            }>
                {icon(Icon::ChevronDown)} "Expand all"
            </button>
            <button id="collapse-all" class="btn small quiet" on:click=move |_| expanded.set(BTreeSet::new())>
                {icon(Icon::ChevronRight)} "Collapse all"
            </button>
        </div>
    }
}

#[component]
pub(crate) fn FieldsTab() -> impl IntoView {
    let app = expect_context::<App>();
    let expanded = RwSignal::new(BTreeSet::<String>::new());
    let form = Form {
        path: RwSignal::new(None),
        kind: RwSignal::new("string".to_owned()),
        text: RwSignal::new(String::new()),
        error: RwSignal::new(None),
    };
    // Where "Add" puts a value: the document itself when empty, else a map or an array.
    let target = RwSignal::new(Vec::<Step>::new());
    let listed = move || {
        app.editor.with(|e| {
            e.as_ref()
                .map(|doc| expanded.with(|open| rows(shown(doc), open)))
                .unwrap_or_default()
        })
    };
    let touched = move || {
        draft_changes(app)
            .into_iter()
            .map(|change| (change.name, change.before.is_none()))
            .collect::<Vec<_>>()
    };
    view! {
        <p class="ed-note">
            {icon(Icon::Lock)}
            {move || if drafting(app) {
                "Edits stay in this draft and are kept on this computer. Nothing is written until you review and commit."
            } else {
                "Read-only view. Start a draft to edit."
            }}
        </p>
        {tree_tools(app, expanded, target)}
        <div class="ed-table" role="table" aria-label="Fields">
            <div class="ed-row ed-headrow" role="row">
                <span role="columnheader">"Field"</span>
                <span role="columnheader">"Type"</span>
                <span role="columnheader">"Value"</span>
                <span role="columnheader">"Change"</span>
            </div>
            {move || {
                let marks = touched();
                listed().into_iter().map(|row| field_row(app, row, expanded, form, target, &marks)).collect_view()
            }}
            <Show when=move || listed().is_empty()>
                <p class="side-note">"This document has no fields."</p>
            </Show>
        </div>
        <Show when=move || drafting(app)>
            <AddValue target />
        </Show>
    }
}

fn value_class(kind: Kind, expandable: bool) -> &'static str {
    match kind {
        _ if expandable => "vl m",
        Kind::String => "vl s",
        Kind::Integer | Kind::Double => "vl n",
        Kind::Boolean | Kind::Null => "vl b",
        Kind::Reference => "vl r",
        _ => "vl",
    }
}

/// Start editing the value a row shows.
fn begin(app: App, form: Form, path: &[Step]) {
    let root = root(app);
    let start = app.editor.with_untracked(|e| {
        let doc = e.as_ref()?;
        editable(value_at(shown(doc), path)?, &root)
    });
    if let Some((kind, text)) = start {
        form.kind.set(kind.to_owned());
        form.text.set(text);
        form.error.set(None);
        form.path.set(Some(path.to_vec()));
    }
}

/// The name cell: indented by depth, with a disclosure for a map or array that has children.
fn name_cell(row: &FieldRow, expanded: RwSignal<BTreeSet<String>>) -> impl IntoView + use<> {
    let key = row.key.clone();
    let toggle = move |_| {
        expanded.update(|open| {
            if !open.remove(&key) {
                let _new = open.insert(key.clone());
            }
        });
    };
    let indent = format!("padding-left: calc(12px + {} * 20px)", row.depth);
    view! {
        <span class="ed-name" style=indent role="cell">
            {if row.expandable {
                view! {
                    <button class="disc" on:click=toggle aria-label=format!("Expand {}", row.label)
                        aria-expanded=if row.expanded { "true" } else { "false" }>
                        {icon(Icon::ChevronRight)}
                    </button>
                }.into_any()
            } else {
                view! { <span class="disc"></span> }.into_any()
            }}
            <span class="nm field-name">{row.label.clone()}</span>
        </span>
    }
}

/// The buttons of a row in a draft: edit a plain value, add into a map or array, remove.
fn row_actions(
    app: App,
    row: &FieldRow,
    expanded: RwSignal<BTreeSet<String>>,
    form: Form,
    target: RwSignal<Vec<Step>>,
) -> impl IntoView + use<> {
    let at = place(&row.path);
    let container = matches!(row.kind, Kind::Map | Kind::Array);
    let (edit_path, add_path, remove_path) = (row.path.clone(), row.path.clone(), row.path.clone());
    let key = row.key.clone();
    let edit = (!container).then(|| {
        view! {
            <button class="btn icon quiet small" aria-label=format!("Edit {at}")
                on:click=move |_| begin(app, form, &edit_path)>
                {icon(Icon::Pencil)}
            </button>
        }
    });
    let add = container.then(|| {
        view! {
            <button class="btn icon quiet small" aria-label=format!("Add to {at}")
                on:click=move |_| {
                    expanded.update(|open| {
                        let _new = open.insert(key.clone());
                    });
                    target.set(add_path.clone());
                    bridge::focus_element("add-name");
                }>
                {icon(Icon::Plus)}
            </button>
        }
    });
    view! {
        {edit}
        {add}
        <button class="btn icon quiet small" aria-label=format!("Remove {at}")
            on:click=move |_| {
                form.path.set(None);
                target.set(Vec::new());
                app.edit_draft(|draft| {
                    let _removed = remove_at(draft, &remove_path);
                });
            }>
            {icon(Icon::Close)}
        </button>
    }
}

fn field_row(
    app: App,
    row: FieldRow,
    expanded: RwSignal<BTreeSet<String>>,
    form: Form,
    target: RwSignal<Vec<Step>>,
    marks: &[(String, bool)],
) -> impl IntoView + use<> {
    let top = match row.path.first() {
        Some(Step::Field(name)) if row.depth == 0 => Some(name),
        _ => None,
    };
    let mark = top
        .and_then(|name| marks.iter().find(|(changed, _)| changed == name))
        .map(|(_, added)| if *added { "added" } else { "changed" });
    let in_draft = app
        .editor
        .with_untracked(|e| e.as_ref().is_some_and(|d| d.draft.is_some()));
    let editing = {
        let path = row.path.clone();
        move || form.path.with(|at| at.as_ref() == Some(&path))
    };
    let class = value_class(row.kind, row.expandable);
    let text = row.text.clone();
    view! {
        <div class="ed-row" role="row" class:touched=mark.is_some()>
            {name_cell(&row, expanded)}
            <span role="cell"><span class="tg">{glyph(row.kind)} " " {row.kind.name()}</span></span>
            <span role="cell" class="ed-value">
                <Show when=editing fallback=move || view! { <span class=class>{text.clone()}</span> }>
                    <EditValue form />
                </Show>
            </span>
            <span role="cell" class="ed-change">
                {mark.map(|mark| view! { <span class="chip draft">{mark}</span> })}
                {in_draft.then(|| row_actions(app, &row, expanded, form, target))}
            </span>
        </div>
    }
}

/// The type menu, value box and hint shared by editing a value and adding one.
fn type_and_value(
    kind: RwSignal<String>,
    text: RwSignal<String>,
    value_id: &'static str,
) -> impl IntoView {
    view! {
        <select aria-label="Type" prop:value=move || kind.get()
            on:change=move |ev| kind.set(event_target_value(&ev))>
            {TYPES.into_iter().map(|t| view! { <option>{t}</option> }).collect_view()}
        </select>
        <input id=value_id aria-label="Value" autocomplete="off" spellcheck="false"
            disabled=move || kind.with(|k| no_text(k))
            placeholder=move || kind.with(|k| hint(k))
            prop:value=move || text.get()
            on:input=move |ev| text.set(event_target_value(&ev)) />
    }
}

/// The inline editor for one value: its type, its text, Apply and Cancel.
#[component]
fn EditValue(form: Form) -> impl IntoView {
    let app = expect_context::<App>();
    let apply = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let Some(path) = form.path.get_untracked() else {
            return;
        };
        match parse(
            &form.kind.get_untracked(),
            &form.text.get_untracked(),
            &root(app),
        ) {
            Ok(value) => {
                app.edit_draft(|draft| {
                    let _replaced = replace_at(draft, &path, value);
                });
                form.path.set(None);
            }
            Err(message) => form.error.set(Some(message)),
        }
    };
    view! {
        <form class="ed-edit" on:submit=apply>
            {type_and_value(form.kind, form.text, "edit-value")}
            <button type="submit" class="btn primary small">"Apply"</button>
            <button type="button" class="btn small" on:click=move |_| form.path.set(None)>"Cancel"</button>
            <Show when=move || form.error.with(Option::is_some)>
                <span class="err-text" role="alert">{icon(Icon::CircleAlert)} {move || form.error.get()}</span>
            </Show>
        </form>
    }
}

/// Whether `target` is an array in the draft: its elements have no names.
fn into_array(app: App, target: &[Step]) -> bool {
    app.editor.with(|e| {
        e.as_ref()
            .and_then(|doc| value_at(shown(doc), target))
            .is_some_and(|value| value.kind() == Kind::Array)
    })
}

/// Add a value to the document, or to the map or array chosen with a row's plus button.
#[component]
fn AddValue(target: RwSignal<Vec<Step>>) -> impl IntoView {
    let app = expect_context::<App>();
    let name = RwSignal::new(String::new());
    let kind = RwSignal::new("string".to_owned());
    let text = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let nameless = move || target.with(|t| into_array(app, t));
    let add = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let (field, at) = (name.get_untracked(), target.get_untracked());
        let value = match parse(&kind.get_untracked(), &text.get_untracked(), &root(app)) {
            Ok(value) => value,
            Err(message) => return error.set(Some(message)),
        };
        let mut outcome = Ok(());
        app.edit_draft(|draft| outcome = add_at(draft, &at, &field, value));
        error.set(match outcome {
            Ok(()) => {
                name.set(String::new());
                text.set(String::new());
                None
            }
            Err(AddError::NoName) => Some("Give it a name.".to_owned()),
            Err(AddError::Taken) => Some(format!("There is already a value named {field} there.")),
            Err(AddError::NotAContainer) => {
                target.set(Vec::new());
                Some(
                    "That map or array is no longer in the draft. Adding to the document."
                        .to_owned(),
                )
            }
        });
    };
    view! {
        <form class="addf ed-add" on:submit=add>
            <span class="ed-target" id="add-target">
                "Add to "
                <b class="mono">{move || target.with(|t| if t.is_empty() { "the document".to_owned() } else { place(t) })}</b>
                <Show when=move || target.with(|t| !t.is_empty())>
                    <button type="button" class="btn quiet small" on:click=move |_| target.set(Vec::new())>
                        "Add to the document instead"
                    </button>
                </Show>
            </span>
            <label>"Name"
                <input id="add-name" autocomplete="off" spellcheck="false" disabled=nameless
                    prop:value=move || name.get()
                    on:input=move |ev| name.set(event_target_value(&ev)) />
            </label>
            <label>"Type and value"
                <span class="ed-edit">{type_and_value(kind, text, "add-value")}</span>
            </label>
            <button type="submit" id="add-go" class="btn">{icon(Icon::Plus)} "Add"</button>
            <Show when=move || error.with(Option::is_some)>
                <span class="err-text" role="alert">{icon(Icon::CircleAlert)} {move || error.get()}</span>
            </Show>
        </form>
    }
}
