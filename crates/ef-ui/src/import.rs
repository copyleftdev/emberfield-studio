//! Importing from a Google login: every project the account can see, with its Firestore
//! databases, to tick and keep. Kept databases are one click away on the start screen and in
//! the top bar's switcher.

use crate::bridge::{self, call};
use crate::icons::{Icon, icon};
use crate::model::{App, failure_title, unexpected};
use ef_api::{
    ApiError, Environment, ProjectScan, Request, Response, SavedConnection, ScanState,
    ScannedProject,
};
use leptos::prelude::*;
use std::collections::BTreeSet;

pub(crate) const DIALOG: &str = "import-dialog";

/// The import dialog's state.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Import {
    account: RwSignal<String>,
    scan: RwSignal<Option<Result<ProjectScan, ApiError>>>,
    /// The ticked databases, as (project, database).
    ticked: RwSignal<BTreeSet<(String, String)>>,
    find: RwSignal<String>,
    label: RwSignal<Option<Environment>>,
    run: RwSignal<u64>,
}

impl Import {
    pub(crate) fn new() -> Self {
        Self {
            account: RwSignal::new(String::new()),
            scan: RwSignal::new(None),
            ticked: RwSignal::new(BTreeSet::new()),
            find: RwSignal::new(String::new()),
            label: RwSignal::new(None),
            run: RwSignal::new(0),
        }
    }

    /// Open the dialog and scan what `account` can see.
    pub(crate) fn open(self, account: String) {
        self.account.set(account);
        self.find.set(String::new());
        self.label.set(None);
        bridge::open_dialog(DIALOG);
        self.scan();
    }

    fn scan(self) {
        self.scan.set(None);
        self.ticked.set(BTreeSet::new());
        self.run.update(|n| *n += 1);
        let this = self.run.get_untracked();
        let account = self.account.get_untracked();
        leptos::task::spawn_local(async move {
            let found = match call(&Request::ScanProjects { account }).await {
                Response::ProjectScan(scan) => Ok(scan),
                Response::Error(error) => Err(error),
                other => Err(unexpected(&other)),
            };
            if self.run.get_untracked() == this {
                self.scan.set(Some(found));
            }
        });
    }

    /// The scanned projects that match the filter box.
    fn shown(self) -> Vec<ScannedProject> {
        let find = self.find.get().trim().to_lowercase();
        self.scan.with(|scan| match scan {
            Some(Ok(scan)) => scan
                .projects
                .iter()
                .filter(|p| {
                    find.is_empty()
                        || p.id.to_lowercase().contains(&find)
                        || p.name.to_lowercase().contains(&find)
                })
                .cloned()
                .collect(),
            _ => Vec::new(),
        })
    }

    fn count(self, state: ScanState) -> usize {
        self.scan.with(|scan| match scan {
            Some(Ok(scan)) => scan.projects.iter().filter(|p| p.state == state).count(),
            _ => 0,
        })
    }

    /// Tick every usable database of the projects shown.
    fn tick_shown(self) {
        let all: Vec<(String, String)> = self
            .shown()
            .into_iter()
            .flat_map(|p| {
                let id = p.id;
                p.databases
                    .into_iter()
                    .filter(|d| d.native)
                    .map(move |d| (id.clone(), d.id))
            })
            .collect();
        self.ticked.update(|ticked| ticked.extend(all));
    }

    /// Keep the ticked databases.
    fn import(self, app: App) {
        let account = self.account.get_untracked();
        let environment = self.label.get_untracked();
        let names: Vec<(String, String)> = self.scan.with_untracked(|scan| match scan {
            Some(Ok(scan)) => scan
                .projects
                .iter()
                .map(|p| (p.id.clone(), p.name.clone()))
                .collect(),
            _ => Vec::new(),
        });
        let items: Vec<SavedConnection> = self
            .ticked
            .get_untracked()
            .into_iter()
            .map(|(project, database)| SavedConnection {
                account: account.clone(),
                project_name: names
                    .iter()
                    .find(|(id, _)| *id == project)
                    .map(|(_, name)| name.clone())
                    .unwrap_or_default(),
                project,
                database,
                environment,
            })
            .collect();
        let count = items.len();
        leptos::task::spawn_local(async move {
            match call(&Request::ImportConnections { items }).await {
                Response::Status(status) => {
                    app.status.set(Some(status));
                    bridge::close_dialog(DIALOG);
                    app.say(&format!("{count} databases imported"));
                }
                Response::Error(error) => self.scan.set(Some(Err(error))),
                other => self.scan.set(Some(Err(unexpected(&other)))),
            }
        });
    }
}

fn state_words(project: &ScannedProject) -> &'static str {
    match project.state {
        ScanState::Firestore => "",
        ScanState::NoDatabases => "No Firestore database",
        ScanState::ApiOff => "Firestore API not enabled",
        ScanState::NoAccess => "You can't list its databases",
        ScanState::Failed => "Could not be checked",
    }
}

fn project_rows(import: Import, project: ScannedProject) -> impl IntoView {
    let words = state_words(&project);
    let note = project.note.clone().unwrap_or_default();
    let id = project.id.clone();
    view! {
        <li class="imp-project" class:out=project.state != ScanState::Firestore>
            <div class="imp-head">
                <b>{if project.name.is_empty() { project.id.clone() } else { project.name.clone() }}</b>
                <span class="mono note">{project.id.clone()}</span>
                <span class="note" title=note>{words}</span>
            </div>
            {project.databases.into_iter().map(|database| {
                let key = (id.clone(), database.id.clone());
                let (read_key, write_key) = (key.clone(), key);
                let detail = [
                    Some(database.mode.clone()),
                    database.edition.map(|e| e.label().to_owned()),
                    Some(database.location.clone()).filter(|l| !l.is_empty()),
                ];
                let detail = detail.into_iter().flatten().collect::<Vec<_>>().join(" · ");
                view! {
                    <label class="choice imp-db" class:disabled=!database.native>
                        <input type="checkbox" disabled=!database.native
                            prop:checked=move || import.ticked.with(|t| t.contains(&read_key))
                            on:change=move |ev| {
                                let on = event_target_checked(&ev);
                                let key = write_key.clone();
                                import.ticked.update(|ticked| {
                                    if on {
                                        let _new = ticked.insert(key);
                                    } else {
                                        let _was = ticked.remove(&key);
                                    }
                                });
                            } />
                        <span class="mono">{database.id}</span>
                        <span class="note">{detail}</span>
                    </label>
                }
            }).collect_view()}
        </li>
    }
}

/// How many projects were found, by what the scan says of them.
#[component]
fn Summary(import: Import) -> impl IntoView {
    let words = move || {
        let total = import.scan.with(|s| match s {
            Some(Ok(scan)) => scan.projects.len(),
            _ => 0,
        });
        let parts = [
            (ScanState::Firestore, "with Firestore"),
            (ScanState::NoDatabases, "with no database"),
            (ScanState::ApiOff, "with the Firestore API off"),
            (ScanState::NoAccess, "you can't list"),
            (ScanState::Failed, "that could not be checked"),
        ];
        let listed: Vec<String> = parts
            .into_iter()
            .map(|(state, words)| (import.count(state), words))
            .filter(|(count, _)| *count != 0)
            .map(|(count, words)| format!("{count} {words}"))
            .collect();
        format!("{total} projects: {}.", listed.join(", "))
    };
    view! {
        <p class="dlg-note" id="import-summary">
            {words}
            <Show when=move || import.scan.with(|s| matches!(s, Some(Ok(scan)) if scan.partial))>
                " This account sees more projects than were checked; type a project ID on the start screen for the rest."
            </Show>
        </p>
    }
}

/// The label for what is imported, and the button that keeps it.
#[component]
fn Actions(import: Import) -> impl IntoView {
    let app = expect_context::<App>();
    let count = move || import.ticked.with(BTreeSet::len);
    let set_label = move |ev| {
        import.label.set(match event_target_value(&ev).as_str() {
            "Development" => Some(Environment::Development),
            "Staging" => Some(Environment::Staging),
            "Production" => Some(Environment::Production),
            _ => None,
        });
    };
    view! {
        <div class="dlg-actions">
            <label class="imp-label">"Label them as "
                <select id="import-label" on:change=set_label>
                    <option>"Decide when connecting"</option>
                    <option>"Development"</option>
                    <option>"Staging"</option>
                    <option>"Production"</option>
                </select>
            </label>
            <span class="grow"></span>
            <button class="btn" on:click=move |_| bridge::close_dialog(DIALOG)>"Cancel"</button>
            <button id="import-go" class="btn primary" disabled=move || count() == 0
                on:click=move |_| import.import(app)>
                {move || format!("Import {} databases", count())}
            </button>
        </div>
    }
}

/// The import dialog.
#[component]
pub(crate) fn ImportDialog(import: Import) -> impl IntoView {
    view! {
        <dialog id=DIALOG aria-labelledby="import-title">
            <div class="dlg-body">
                <h2 id="import-title">"Import from Google Cloud"</h2>
                {move || match import.scan.get() {
                    None => view! {
                        <p class="dlg-note" id="import-busy">
                            "Asking Google for your projects, then each project for its Firestore databases. \
                             Names and settings only: no document is read."
                        </p>
                    }.into_any(),
                    Some(Err(error)) => view! {
                        <div class="banner err" role="alert">
                            {icon(Icon::CircleAlert)}
                            <span class="grow"><b>{failure_title(error.kind)}</b> " " {error.message}</span>
                            <button class="btn small" on:click=move |_| import.scan()>"Try again"</button>
                        </div>
                    }.into_any(),
                    Some(Ok(_)) => view! {
                        <Summary import />
                        <div class="act-tools">
                            <input id="import-find" aria-label="Filter projects" placeholder="Filter by project name or ID"
                                autocomplete="off" prop:value=move || import.find.get()
                                on:input=move |ev| import.find.set(event_target_value(&ev)) />
                            <button id="import-all" class="btn small" on:click=move |_| import.tick_shown()>
                                "Tick all shown"
                            </button>
                            <button class="btn small" on:click=move |_| import.scan()>{icon(Icon::Refresh)} "Scan again"</button>
                        </div>
                        <ul class="imp-list" id="import-list">
                            {move || import.shown().into_iter().map(|p| project_rows(import, p)).collect_view()}
                        </ul>
                    }.into_any(),
                }}
                <Actions import />
            </div>
        </dialog>
    }
}

/// The label of a saved connection without one, chosen before connecting.
fn label_select(label: RwSignal<Option<Environment>>) -> impl IntoView {
    view! {
        <select class="imp-pick" aria-label="Label it as" on:change=move |ev| {
            label.set(match event_target_value(&ev).as_str() {
                "Development" => Some(Environment::Development),
                "Staging" => Some(Environment::Staging),
                "Production" => Some(Environment::Production),
                _ => None,
            });
        }>
            <option>"Label it as…"</option>
            <option>"Development"</option>
            <option>"Staging"</option>
            <option>"Production"</option>
        </select>
    }
}

/// One saved connection: connect to it, or forget it.
#[component]
pub(crate) fn SavedItem(item: SavedConnection, #[prop(optional)] switching: bool) -> impl IntoView {
    let app = expect_context::<App>();
    let label = RwSignal::new(item.environment);
    let current = {
        let item = item.clone();
        move || {
            app.status.with(|s| {
                s.as_ref()
                    .and_then(|s| s.connection.as_ref())
                    .is_some_and(|c| {
                        c.account.as_deref() == Some(item.account.as_str())
                            && c.project == item.project
                            && c.database == item.database
                    })
            })
        }
    };
    let (to_connect, to_remove) = (item.clone(), item.clone());
    let connect = move |_| {
        let Some(environment) = label.get_untracked() else {
            return;
        };
        let request = Request::ConnectGoogle {
            account: to_connect.account.clone(),
            project: to_connect.project.clone(),
            database: to_connect.database.clone(),
            environment,
        };
        if switching {
            app.switch_to(request);
        } else {
            app.send(request);
        }
    };
    let name = if item.project_name.is_empty() {
        item.project.clone()
    } else {
        item.project_name.clone()
    };
    view! {
        <li class="found-item recent-item saved-item">
            <div class="found-text">
                <div class="found-title">
                    {icon(Icon::Database)}
                    <span>{name}</span>
                    {item.environment.map(crate::onboarding::environment_chip)}
                </div>
                <div class="found-meta mono">{item.project.clone()} " / " {item.database.clone()}</div>
            </div>
            <Show when=move || item.environment.is_none()>{label_select(label)}</Show>
            <Show when=current.clone() fallback=move || view! {
                <button class="btn" on:click=connect.clone()
                    disabled=move || label.with(Option::is_none) || app.connecting.get()>"Connect"</button>
            }>
                <span class="chip chip-info">"Connected"</span>
            </Show>
            <button class="iconbtn" aria-label=format!("Remove {} / {}", to_remove.project, to_remove.database)
                title="Remove from this list"
                on:click=move |_| {
                    app.send(Request::RemoveConnection { item: to_remove.clone() });
                    app.say("Removed from this list. Import projects… brings it back.");
                }>
                {icon(Icon::Close)}
            </button>
        </li>
    }
}

/// The saved connections.
#[component]
pub(crate) fn SavedList(#[prop(optional)] switching: bool) -> impl IntoView {
    let app = expect_context::<App>();
    let saved = move || {
        app.status
            .with(|s| s.as_ref().map(|s| s.saved.clone()).unwrap_or_default())
    };
    view! {
        <Show when=move || !saved().is_empty()>
            <section aria-labelledby="saved-conn-title">
                <h2 id="saved-conn-title">"Your databases"</h2>
                <ul class="found" id="saved-connections">
                    {move || saved().into_iter().map(|item| view! { <SavedItem item switching /> }).collect_view()}
                </ul>
            </section>
        </Show>
    }
}
