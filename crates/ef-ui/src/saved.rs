//! Saved queries, after the design reference: query text kept under a name for one database.
//! They are kept on this computer; saving never writes to Firestore.

use crate::bridge::{self, call};
use crate::icons::{Icon, icon};
use crate::model::{App, Region, failure_title, unexpected};
use ef_api::{ApiError, Request, Response};
use leptos::prelude::*;

pub(crate) const DIALOG: &str = "save-dialog";

impl App {
    /// Take the answer to a saved-query request; `Err` is shown where the caller chooses.
    async fn saved_request(self, request: Request) -> Result<(), ApiError> {
        match call(&request).await {
            Response::Queries(queries) => {
                self.saved.set(queries);
                Ok(())
            }
            Response::Error(error) => Err(error),
            other => Err(unexpected(&other)),
        }
    }

    /// Read the saved queries of the live database.
    pub(crate) fn load_saved(self) {
        leptos::task::spawn_local(async move {
            self.saved_problem
                .set(self.saved_request(Request::ListQueries).await.err());
        });
    }

    /// The name under which the text in the editor is saved, if it is saved as it stands.
    pub(crate) fn saved_as(self) -> Option<String> {
        let sql = self.sql.get();
        self.saved.with(|saved| {
            saved
                .iter()
                .find(|q| q.sql.trim() == sql.trim())
                .map(|q| q.name.clone())
        })
    }
}

/// The name box and Save button of the Query Studio.
#[component]
pub(crate) fn SaveDialog() -> impl IntoView {
    let app = expect_context::<App>();
    let name = RwSignal::new(String::new());
    let problem = RwSignal::new(None::<String>);
    let replaces = move || {
        name.with(|n| {
            app.saved
                .with(|saved| saved.iter().any(|q| q.name == n.trim()))
        })
    };
    let save = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        let request = Request::SaveQuery {
            name: name.get_untracked(),
            sql: app.sql.get_untracked(),
        };
        leptos::task::spawn_local(async move {
            match app.saved_request(request).await {
                Ok(()) => {
                    problem.set(None);
                    bridge::close_dialog(DIALOG);
                    app.say("Saved on this computer. Nothing was written to Firestore.");
                }
                Err(error) => problem.set(Some(error.message)),
            }
        });
    };
    view! {
        <dialog id=DIALOG aria-labelledby="save-title">
            <form class="dlg-body" on:submit=save>
                <h2 id="save-title">"Save query"</h2>
                <p class="dlg-note">
                    "Saved queries are kept on this computer, for this database. Saving never writes to \
                     Firestore. Filter values are saved as written: don't save values you consider sensitive."
                </p>
                <div class="addf">
                    <label>"Name"
                        <input id="save-name" autocomplete="off" prop:value=move || name.get()
                            on:input=move |ev| name.set(event_target_value(&ev)) />
                    </label>
                </div>
                <Show when=replaces>
                    <p class="dlg-note" id="save-replaces">"A query with this name exists. Saving replaces it."</p>
                </Show>
                <Show when=move || problem.with(Option::is_some)>
                    <p class="err-text" role="alert">{icon(Icon::CircleAlert)} {move || problem.get()}</p>
                </Show>
                <div class="dlg-actions">
                    <button type="button" class="btn" on:click=move |_| bridge::close_dialog(DIALOG)>"Cancel"</button>
                    <button type="submit" id="save-go" class="btn primary"
                        disabled=move || name.with(|n| n.trim().is_empty())>
                        {move || if replaces() { "Replace" } else { "Save" }}
                    </button>
                </div>
            </form>
        </dialog>
    }
}

/// The query deleted last on the page, kept so that it can be put back: its name and text.
type Removed = RwSignal<Option<(String, String)>>;

fn forget(app: App, removed: Removed, name: String, sql: String) {
    leptos::task::spawn_local(async move {
        let request = Request::DeleteQuery { name: name.clone() };
        let outcome = app.saved_request(request).await;
        if outcome.is_ok() {
            removed.set(Some((name, sql)));
        }
        app.saved_problem.set(outcome.err());
    });
}

/// What was just deleted, and a way back.
#[component]
fn Undo(removed: Removed) -> impl IntoView {
    let app = expect_context::<App>();
    let put_back = move |_| {
        let Some((name, sql)) = removed.get_untracked() else {
            return;
        };
        leptos::task::spawn_local(async move {
            let outcome = app.saved_request(Request::SaveQuery { name, sql }).await;
            if outcome.is_ok() {
                removed.set(None);
            }
            app.saved_problem.set(outcome.err());
        });
    };
    view! {
        {move || removed.get().map(|(name, _)| view! {
            <div class="banner" id="saved-undo" role="status">
                {icon(Icon::Trash)}
                <span class="grow">"Deleted the saved query " <b>{name}</b> "."</span>
                <button class="btn small" on:click=put_back>"Put it back"</button>
                <button class="btn quiet small" on:click=move |_| removed.set(None)>"Dismiss"</button>
            </div>
        })}
    }
}

/// The Saved queries page.
#[component]
pub(crate) fn Saved() -> impl IntoView {
    let app = expect_context::<App>();
    app.load_saved();
    let open = move |sql: String, run: bool| {
        app.sql.set(sql);
        app.go(Region::Query);
        if run {
            app.run_query();
        }
    };
    let removed = RwSignal::new(None::<(String, String)>);
    let delete = move |name: String, sql: String| forget(app, removed, name, sql);
    view! {
        <div class="settings wide">
            <h1>"Saved queries"</h1>
            <p class="dlg-note">
                "Kept on this computer, for the database you are connected to. Saving never writes to Firestore. \
                 Opening one puts its text in Query Studio; nothing is fetched until you run it."
            </p>
            <Show when=move || app.saved_problem.with(Option::is_some)>
                <div class="banner err" role="alert">
                    {icon(Icon::CircleAlert)}
                    <span class="grow">
                        <b>{move || app.saved_problem.with(|e| e.as_ref().map(|e| failure_title(e.kind)))}</b>
                        " "
                        {move || app.saved_problem.with(|e| e.as_ref().map(|e| e.message.clone()))}
                    </span>
                </div>
            </Show>
            <Undo removed />
            <div id="saved-list">
                {move || app.saved.get().into_iter().map(|query| {
                    let (sql_open, sql_run, name) = (query.sql.clone(), query.sql.clone(), query.name.clone());
                    let sql_kept = query.sql.clone();
                    let label = format!("Delete the saved query {}", query.name);
                    view! {
                        <section class="saved-row">
                            <div class="saved-head">
                                <h2>{query.name}</h2>
                                <button class="btn small" on:click=move |_| open(sql_open.clone(), false)>"Open"</button>
                                <button class="btn small primary" on:click=move |_| open(sql_run.clone(), true)>
                                    {icon(Icon::Play)} "Run"
                                </button>
                                <button class="iconbtn" aria-label=label title="Delete"
                                    on:click=move |_| delete(name.clone(), sql_kept.clone())>{icon(Icon::Trash)}</button>
                            </div>
                            <pre class="mono saved-sql">{query.sql}</pre>
                        </section>
                    }
                }).collect_view()}
            </div>
            <Show when=move || app.saved.with(Vec::is_empty) && app.saved_problem.with(Option::is_none)>
                <p class="side-note" id="saved-empty">
                    {icon(Icon::Bookmark)} " No saved queries for this database. Write one in Query Studio and choose Save query."
                </p>
            </Show>
        </div>
    }
}
