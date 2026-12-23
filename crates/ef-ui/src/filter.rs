//! The dialog that adds a server filter to the explorer's draft. The filter is not applied to the
//! rows on screen: it is part of the next query that is run.

use crate::bridge;
use crate::explorer::op_text;
use crate::icons::{Icon, icon};
use crate::model::{App, Clause};
use ef_query::Op;
use ef_value::{Kind, Value};
use leptos::prelude::*;

const DIALOG: &str = "filter-dialog";

/// The comparisons the dialog offers: every one Firestore has that takes a value. The set
/// operators take a list, written with commas.
const OPS: [Op; 10] = [
    Op::Eq,
    Op::Ne,
    Op::Ge,
    Op::Le,
    Op::Gt,
    Op::Lt,
    Op::In,
    Op::NotIn,
    Op::ArrayContains,
    Op::ArrayContainsAny,
];

/// Whether the comparison takes a list of values.
const fn takes_list(op: Op) -> bool {
    matches!(op, Op::In | Op::NotIn | Op::ArrayContainsAny)
}

/// Read a list written with commas, each item as the chosen type.
fn parse_list(kind: &str, text: &str) -> Result<Value, String> {
    if text.trim().is_empty() {
        return Err("Write at least one value; separate several with commas.".to_owned());
    }
    text.split(',')
        .map(|item| parse_value(kind, item))
        .collect::<Result<Vec<_>, _>>()
        .map(Value::Array)
}

/// The value types the dialog can write.
pub(crate) const TYPES: [&str; 6] = ["string", "int64", "double", "boolean", "null", "timestamp"];

pub(crate) fn type_for(kind: Kind) -> &'static str {
    match kind {
        Kind::Integer => "int64",
        Kind::Double => "double",
        Kind::Boolean => "boolean",
        Kind::Null => "null",
        Kind::Timestamp => "timestamp",
        _ => "string",
    }
}

/// Read the value as the chosen type, or say why it is not one.
pub(crate) fn parse_value(kind: &str, text: &str) -> Result<Value, String> {
    let text = text.trim();
    match kind {
        "string" => Ok(Value::String(text.to_owned())),
        "int64" => text
            .parse::<i64>()
            .map(Value::Integer)
            .map_err(|_| "An int64 is a whole number between −2⁶³ and 2⁶³−1.".to_owned()),
        "double" => match text.parse::<f64>() {
            Ok(number) if number.is_finite() => Ok(Value::Double(number)),
            _ => Err("A double here is a finite number. NaN is tested in Query Studio.".to_owned()),
        },
        "boolean" => match text {
            "true" => Ok(Value::Boolean(true)),
            "false" => Ok(Value::Boolean(false)),
            _ => Err("A boolean is true or false.".to_owned()),
        },
        "null" => Ok(Value::Null),
        "timestamp" => ef_value::Timestamp::parse(text)
            .map(Value::Timestamp)
            .map_err(|_| "A timestamp is written like 2026-12-21T16:04:11.482Z.".to_owned()),
        _ => Err("Choose a type.".to_owned()),
    }
}

fn op_from(text: &str) -> Option<Op> {
    OPS.into_iter().find(|op| op_text(*op) == text)
}

/// What the dialog's controls hold.
#[derive(Debug, Clone, Copy)]
struct Form {
    field: RwSignal<String>,
    op: RwSignal<String>,
    kind: RwSignal<String>,
    value: RwSignal<String>,
}

/// The field, operator, type and value controls.
#[component]
fn FilterFields(form: Form, choose: Callback<String>) -> impl IntoView {
    let app = expect_context::<App>();
    let Form {
        field,
        op,
        kind,
        value,
    } = form;
    let columns = move || {
        app.loaded
            .with(|l| l.as_ref().map(|l| l.columns.clone()).unwrap_or_default())
    };
    view! {
                <div class="addf">
                <label>"Field"
                    <select prop:value=move || field.get()
                        on:change=move |ev| choose.run(event_target_value(&ev))>
                        {move || columns().into_iter().map(|c| {
                            let kinds: Vec<&str> = c.kinds.iter().map(|k| k.name()).collect();
                            let label = format!("{} · {}", c.name, kinds.join(", "));
                            view! { <option value=c.name.clone()>{label}</option> }
                        }).collect_view()}
                    </select>
                </label>
                <label>"Operator"
                    <select prop:value=move || op.get()
                        on:change=move |ev| op.set(event_target_value(&ev))>
                        {OPS.into_iter().map(|o| view! { <option>{op_text(o)}</option> }).collect_view()}
                    </select>
                </label>
                <label>"Type"
                    <select prop:value=move || kind.get()
                        on:change=move |ev| kind.set(event_target_value(&ev))>
                        {TYPES.into_iter().map(|t| view! { <option>{t}</option> }).collect_view()}
                    </select>
                </label>
                <label>{move || if op_from(&op.get()).is_some_and(takes_list) { "Values, separated by commas" } else { "Value" }}
                    <input id="filter-value" autocomplete="off"
                        disabled=move || kind.with(|k| k == "null")
                        prop:value=move || value.get()
                        on:input=move |ev| value.set(event_target_value(&ev)) />
                </label>
            </div>
    }
}

/// The filter the controls describe, or why they do not describe one.
fn read_clause(form: Form) -> Result<Clause, String> {
    let op = op_from(&form.op.get_untracked()).ok_or("Choose an operator.")?;
    let (kind, text) = (form.kind.get_untracked(), form.value.get_untracked());
    let value = if takes_list(op) {
        parse_list(&kind, &text)?
    } else {
        parse_value(&kind, &text)?
    };
    if value == Value::Null && !matches!(op, Op::Eq | Op::Ne) {
        return Err("null can only be compared with == or !=.".to_owned());
    }
    Ok(Clause {
        field: form.field.get_untracked(),
        op,
        value,
    })
}

/// Add a filter on a field seen in the loaded rows.
#[component]
pub(crate) fn FilterDialog() -> impl IntoView {
    let app = expect_context::<App>();
    let form = Form {
        field: RwSignal::new(String::new()),
        op: RwSignal::new("==".to_owned()),
        kind: RwSignal::new("string".to_owned()),
        value: RwSignal::new(String::new()),
    };
    let Form { field, kind, .. } = form;
    let error = RwSignal::new(None::<String>);
    let columns = move || {
        app.loaded
            .with(|l| l.as_ref().map(|l| l.columns.clone()).unwrap_or_default())
    };
    // A field brings the type it was first seen with; the person can change it.
    let choose = move |name: String| {
        // A field that is sometimes null is usually filtered by its other type.
        let seen = columns()
            .into_iter()
            .find(|c| c.name == name)
            .and_then(|c| {
                let other = c.kinds.iter().copied().find(|k| *k != Kind::Null);
                other.or_else(|| c.kinds.first().copied())
            });
        kind.set(type_for(seen.unwrap_or(Kind::String)).to_owned());
        field.set(name);
    };
    let _first = Effect::new(move |_| {
        let names: Vec<String> = columns().into_iter().map(|c| c.name).collect();
        if !names.contains(&field.get_untracked())
            && let Some(first) = names.into_iter().next()
        {
            choose(first);
        }
    });
    let add = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        match read_clause(form) {
            Ok(clause) => {
                app.draft.update(|draft| draft.clauses.push(clause));
                error.set(None);
                bridge::close_dialog(DIALOG);
            }
            Err(message) => error.set(Some(message)),
        }
    };
    view! {
        <dialog id=DIALOG aria-labelledby="filter-title">
            <form class="dlg-body" on:submit=add>
                <h2 id="filter-title">"Add server filter"</h2>
                <p class="dlg-note">
                    "Filters run as a Firestore query after you choose Run query. They are not \
                     applied to loaded rows."
                </p>
                <FilterFields form choose=Callback::new(choose) />
                <Show when=move || error.with(Option::is_some)>
                    <p class="err-text" role="alert">{icon(Icon::CircleAlert)} <span>{move || error.get()}</span></p>
                </Show>
                <div class="dlg-actions">
                    <button type="button" class="btn" on:click=move |_| bridge::close_dialog(DIALOG)>"Cancel"</button>
                    <button type="submit" class="btn primary">"Add filter"</button>
                </div>
            </form>
        </dialog>
    }
}
