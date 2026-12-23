//! A reference value on screen: a link to its document when it points into the database in use,
//! and a plain path with the other database named when it does not. And a string that a field's
//! name says is another document's ID: a link to that document, marked as a guess.

use crate::icons::{Icon, icon};
use crate::model::App;
use ef_core::display::{name_shown, reference_elsewhere, reference_text};
use leptos::prelude::*;

/// The project and database of the connection in use.
pub(crate) fn home(app: App) -> Option<(String, String)> {
    app.status.with_untracked(|status| {
        let connection = status.as_ref()?.connection.as_ref()?;
        Some((connection.project.clone(), connection.database.clone()))
    })
}

/// The view of the reference whose resource name is `name`.
pub(crate) fn reference(app: App, name: &str) -> AnyView {
    let path = reference_text(name).to_owned();
    let label = name_shown(&path);
    let elsewhere =
        home(app).and_then(|(project, database)| reference_elsewhere(name, &project, &database));
    if let Some(place) = elsewhere {
        let title = format!(
            "This reference points into {place}. It cannot be opened from this connection."
        );
        return view! {
            <span class="c-ref" title=title>
                {icon(Icon::Link)} {label} <span class="ref-place">{place}</span>
            </span>
        }
        .into_any();
    }
    let title = format!("Open /{path}");
    view! {
        <button class="c-ref ref-open" title=title
            on:click=move |ev| {
                // The click is for the link, not for the row it sits in.
                ev.stop_propagation();
                app.open_editor(path.clone());
            }>
            {icon(Icon::Link)} {label}
        </button>
    }
    .into_any()
}

/// The link for a string field called `field` whose value is `value`, when the field's name
/// says it holds the ID of a document in one of the root collections. `text` is the value as
/// the caller shows it.
pub(crate) fn id_link(app: App, field: &str, value: &str, text: String) -> Option<AnyView> {
    if !ef_core::links::can_be_id(value) {
        return None;
    }
    let collection = app
        .collections
        .with_untracked(|all| ef_core::links::target(field, all).map(str::to_owned))?;
    let path = format!("{collection}/{value}");
    let title = format!(
        "Open /{} (a guess from the field's name: it may not exist)",
        name_shown(&path)
    );
    Some(
        view! {
            <button class="id-open ref-open" title=title
                on:click=move |ev| {
                    ev.stop_propagation();
                    app.open_guess(path.clone());
                }>
                {text}
            </button>
        }
        .into_any(),
    )
}
