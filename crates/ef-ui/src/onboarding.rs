//! First screen: connect. What was used before comes first, then Google Cloud accounts found on
//! this machine with their projects and databases listed for them, then local emulators. The
//! common cases are one or two clicks and no typing.

use crate::bridge;
use crate::icons::{Icon, icon};
use crate::model::{App, failure_title};
use ef_api::{
    Account, AccountSource, ApiError, DatabaseInfo, DetectedEmulator, Environment, Project, Recent,
    Request, Response,
};
use leptos::prelude::*;

/// The onboarding screen.
#[component]
pub(crate) fn Onboarding() -> impl IntoView {
    view! {
        <main class="onboard">
            <div class="onboard-card">
                <img class="lockup lockup-on-dark" src="assets/emberfield-lockup-stacked-light.svg"
                    alt="Emberfield, Firestore Studio" />
                <img class="lockup lockup-on-light" src="assets/emberfield-lockup-stacked-dark.svg"
                    alt="Emberfield, Firestore Studio" />
                <h1>"Connect to Firestore"</h1>
                <p class="lede">
                    "Pick a database. Every connection opens read-only."
                </p>
                <ConnectError />
                <crate::import::SavedList />
                <RecentList />
                <GoogleCloud />
                <Emulators />
            </div>
        </main>
    }
}

/// The chip for an environment label.
pub(crate) fn environment_chip(environment: Environment) -> impl IntoView {
    let class = match environment {
        Environment::Emulator => "chip chip-env",
        Environment::Development => "chip chip-info",
        Environment::Staging => "chip chip-staging",
        Environment::Production => "chip chip-production",
    };
    view! { <span class=class>{environment.label()}</span> }
}

fn notice(error: ApiError) -> impl IntoView {
    view! {
        <div class="notice error" role="alert">
            {icon(Icon::Alert)}
            <div><b>{failure_title(error.kind)}</b> " " {error.message}</div>
        </div>
    }
}

#[component]
fn ConnectError() -> impl IntoView {
    let app = expect_context::<App>();
    view! { {move || app.connect_error.get().map(notice)} }
}

pub(crate) fn account_words(account: &Account) -> String {
    let source = match account.source {
        AccountSource::Gcloud => "gcloud credentials",
        AccountSource::EnvFile => "GOOGLE_APPLICATION_CREDENTIALS",
        AccountSource::Key => "service account key",
    };
    match &account.email {
        Some(email) => format!("{email} · {source}"),
        None => source.to_owned(),
    }
}

#[component]
pub(crate) fn RecentList(#[prop(optional)] switching: bool) -> impl IntoView {
    let app = expect_context::<App>();
    // A recent database that is also kept under "Your databases" is shown there only.
    let recent = move || {
        app.status.with(|s| {
            let Some(status) = s else { return Vec::new() };
            let kept = |entry: &Recent| {
                status.saved.iter().any(|saved| {
                    entry.account.as_deref() == Some(saved.account.as_str())
                        && entry.project == saved.project
                        && entry.database == saved.database
                })
            };
            status
                .recent
                .iter()
                .filter(|entry| !kept(entry))
                .cloned()
                .collect()
        })
    };
    view! {
        <Show when=move || !recent().is_empty()>
            <section aria-labelledby="recent-title">
                <h2 id="recent-title">"Recent"</h2>
                <ul class="found">
                    {move || recent().into_iter().map(|entry| view! { <RecentItem entry switching /> })
                        .collect_view()}
                </ul>
            </section>
        </Show>
    }
}

#[component]
fn RecentItem(entry: Recent, switching: bool) -> impl IntoView {
    let app = expect_context::<App>();
    let through = entry.host.clone().unwrap_or_else(|| {
        let id = entry.account.clone().unwrap_or_default();
        id.strip_prefix("key:").map_or(id.clone(), str::to_owned)
    });
    let request = match (&entry.account, &entry.host) {
        (Some(account), _) => Request::ConnectGoogle {
            account: account.clone(),
            project: entry.project.clone(),
            database: entry.database.clone(),
            environment: entry.environment,
        },
        (None, host) => Request::ConnectEmulator {
            host: host.clone().unwrap_or_default(),
            project: entry.project.clone(),
            database: entry.database.clone(),
        },
    };
    view! {
        <li class="found-item recent-item">
            <div class="found-text">
                <div class="found-title">
                    {icon(Icon::Database)}
                    <span class="mono">{entry.project.clone()} " / " {entry.database.clone()}</span>
                    {environment_chip(entry.environment)}
                </div>
                <div class="found-meta">"Through " <span class="mono">{through}</span></div>
            </div>
            <button class="btn" disabled=move || app.connecting.get()
                on:click=move |_| if switching {
                    app.switch_to(request.clone());
                } else {
                    app.send(request.clone());
                }>
                "Connect"
            </button>
        </li>
    }
}

#[component]
fn GoogleCloud() -> impl IntoView {
    let app = expect_context::<App>();
    let accounts = move || {
        app.status
            .with(|s| s.as_ref().map(|s| s.accounts.clone()).unwrap_or_default())
    };
    let import = crate::import::Import::new();
    provide_context(import);
    view! {
        <crate::import::ImportDialog import />
        <section aria-labelledby="cloud-title">
            <h2 id="cloud-title">"Google Cloud"</h2>
            <div class="found">
                <For each=accounts key=|account| account.id.clone() let:account>
                    <AccountPicker account />
                </For>
                <Show when=move || accounts().is_empty()>
                    <div class="empty">
                        <p>
                            "No Google credential was found on this machine. If you use gcloud, \
                             run this once and check again, or add a service account key below:"
                        </p>
                        <pre class="command">"gcloud auth application-default login"</pre>
                        <button class="btn" on:click=move |_| app.refresh_status()
                            disabled=move || app.connecting.get()>
                            {icon(Icon::Refresh)} "Check again"
                        </button>
                    </div>
                </Show>
                <AddKey />
            </div>
        </section>
    }
}

/// One account: its projects and databases are fetched for it, and the likely choice is made.
#[component]
fn AccountPicker(account: Account) -> impl IntoView {
    let app = expect_context::<App>();
    let id = StoredValue::new(account.id.clone());
    let project = RwSignal::new(account.default_project.clone().unwrap_or_default());
    let projects = RwSignal::new(Vec::<Project>::new());
    let projects_note = RwSignal::new(None::<String>);
    let databases = RwSignal::new(None::<Vec<DatabaseInfo>>);
    let databases_error = RwSignal::new(None::<ApiError>);
    let database = RwSignal::new(None::<String>);
    let environment = RwSignal::new(None::<Environment>);
    let run = RwSignal::new(0_u64);

    let load_databases = move || {
        let wanted = project.get_untracked().trim().to_owned();
        run.update(|n| *n += 1);
        let this = run.get_untracked();
        databases.set(None);
        database.set(None);
        databases_error.set(None);
        if wanted.is_empty() {
            return;
        }
        leptos::task::spawn_local(async move {
            let request = Request::ListDatabases {
                account: id.get_value(),
                project: wanted,
            };
            let response = crate::bridge::call(&request).await;
            if run.get_untracked() != this {
                return;
            }
            match response {
                Response::Databases(list) => {
                    // One usable database is the choice; more than one is the person's to make.
                    let mut native = list.databases.iter().filter(|d| d.native);
                    if let (Some(only), None) = (native.next(), native.next()) {
                        database.set(Some(only.id.clone()));
                    }
                    databases.set(Some(list.databases));
                }
                Response::Error(error) => databases_error.set(Some(error)),
                _ => {}
            }
        });
    };
    leptos::task::spawn_local(async move {
        let request = Request::ListProjects {
            account: id.get_value(),
        };
        match crate::bridge::call(&request).await {
            Response::Projects(list) => {
                if list.partial {
                    projects_note.set(Some(
                        "More projects exist than are listed; type an ID.".into(),
                    ));
                }
                projects.set(list.projects);
            }
            Response::Error(error) => projects_note.set(Some(format!(
                "Projects could not be listed ({}). Type a project ID.",
                error.message
            ))),
            _ => {}
        }
    });
    load_databases();

    let pick_project = move |value: String| {
        let known = projects.with_untracked(|all| all.iter().any(|p| p.id == value));
        project.set(value);
        if known {
            load_databases();
        }
    };
    let connect = move |_| {
        if let (Some(database), Some(environment)) = (database.get(), environment.get()) {
            app.send(Request::ConnectGoogle {
                account: id.get_value(),
                project: project.get().trim().to_owned(),
                database,
                environment,
            });
        }
    };
    let ready = move || database.with(Option::is_some) && environment.with(Option::is_some);
    let list_id = format!("projects-{}", account.id);
    let input_id = format!("project-{}", account.id);
    let added = account.source == AccountSource::Key;
    let import = expect_context::<crate::import::Import>();
    view! {
        <div class="found-item account">
            <div class="found-title">
                {icon(Icon::Database)}
                <span>{account_words(&account)}</span>
                <span class="grow"></span>
                <button class="btn small import-open"
                    on:click=move |_| import.open(id.get_value())>
                    {icon(Icon::Layers)} "Import projects…"
                </button>
                <Show when=move || added>
                    <button class="btn quiet small"
                        on:click=move |_| app.send(Request::RemoveAccount { account: id.get_value() })>
                        "Remove"
                    </button>
                </Show>
            </div>
            <label for=input_id.clone()>"Project"</label>
            <input id=input_id class="input mono" list=list_id.clone() autocomplete="off"
                spellcheck="false" placeholder="project-id"
                prop:value=move || project.get()
                on:input=move |ev| pick_project(event_target_value(&ev))
                on:change=move |_| load_databases() />
            <datalist id=list_id>
                {move || projects.get().into_iter().map(|p| view! {
                    <option value=p.id>{p.name}</option>
                }).collect_view()}
            </datalist>
            {move || projects_note.get().map(|note| view! { <p class="found-meta">{note}</p> })}
            {move || databases_error.get().map(notice)}
            <DatabaseChoice databases database project />
            <EnvironmentChoice environment name=format!("env-{}", account.id) />
            <button class="btn primary" on:click=connect
                disabled=move || !ready() || app.connecting.get()>
                {move || if app.connecting.get() { "Connecting…" } else { "Connect read-only" }}
            </button>
        </div>
    }
}

#[component]
fn DatabaseChoice(
    databases: RwSignal<Option<Vec<DatabaseInfo>>>,
    database: RwSignal<Option<String>>,
    project: RwSignal<String>,
) -> impl IntoView {
    let row = move |info: DatabaseInfo| {
        let id = info.id.clone();
        let picked = {
            let id = id.clone();
            move || database.with(|d| d.as_deref() == Some(id.as_str()))
        };
        let detail = [
            Some(info.mode.clone()),
            info.edition.map(|e| e.label().to_owned()),
            Some(info.location.clone()).filter(|l| !l.is_empty()),
        ];
        let detail = detail.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        view! {
            <label class="choice" class:disabled=!info.native>
                <input type="radio" name="database" disabled=!info.native prop:checked=picked
                    on:change=move |_| database.set(Some(id.clone())) />
                <span class="mono">{info.id.clone()}</span>
                <span class="found-meta">{detail}</span>
            </label>
        }
    };
    view! {
        {move || match databases.get() {
            None if project.with(|p| p.trim().is_empty()) => ().into_any(),
            None => view! { <p class="found-meta">"Looking for databases…"</p> }.into_any(),
            Some(list) if list.is_empty() => view! {
                <p class="found-meta">"This project has no Firestore database."</p>
            }.into_any(),
            Some(list) => view! {
                <fieldset class="choices">
                    <legend>"Database"</legend>
                    {list.into_iter().map(row).collect_view()}
                </fieldset>
            }.into_any(),
        }}
    }
}

/// The label for this database. Chosen by the person, never guessed from a name.
#[component]
fn EnvironmentChoice(environment: RwSignal<Option<Environment>>, name: String) -> impl IntoView {
    let options = [
        Environment::Development,
        Environment::Staging,
        Environment::Production,
    ];
    view! {
        <fieldset class="choices inline">
            <legend>"Label it as"</legend>
            {options.into_iter().map(|option| view! {
                <label class="choice">
                    <input type="radio" name=name.clone()
                        prop:checked=move || environment.get() == Some(option)
                        on:change=move |_| environment.set(Some(option)) />
                    {environment_chip(option)}
                </label>
            }).collect_view()}
        </fieldset>
    }
}

/// Add a service account from its key file. The interface reads the file once and hands the text
/// to the shell, which checks it and keeps it in the keychain.
#[component]
fn AddKey() -> impl IntoView {
    let app = expect_context::<App>();
    let chosen = move |_| {
        leptos::task::spawn_local(async move {
            let json = bridge::chosen_file_text("key-file").await;
            if !json.is_empty() {
                app.send(Request::AddServiceAccountKey { json });
            }
        });
    };
    view! {
        <div class="found-item add-key">
            <div class="found-text">
                <div class="found-title">"Service account key"</div>
                <div class="found-meta">
                    "Choose a service account's JSON key file. The key is checked and kept in \
                     this computer's keychain; the file itself is left as it is."
                </div>
            </div>
            <input id="key-file" type="file" accept=".json,application/json" hidden on:change=chosen />
            <button class="btn" on:click=move |_| bridge::click_element("key-file")
                disabled=move || app.connecting.get()>
                "Add a key file…"
            </button>
        </div>
    }
}

#[component]
pub(crate) fn Emulators() -> impl IntoView {
    let app = expect_context::<App>();
    let emulators = move || {
        app.status
            .with(|s| s.as_ref().map(|s| s.emulators.clone()).unwrap_or_default())
    };
    view! {
        <section aria-labelledby="found-title">
            <h2 id="found-title">"Emulators on this machine"</h2>
            <Show when=move || !emulators().is_empty() fallback=move || view! { <NoneFound /> }>
                <ul class="found">
                    {move || {
                        emulators()
                            .into_iter()
                            .map(|emulator| view! { <Found emulator /> })
                            .collect_view()
                    }}
                </ul>
            </Show>
            <Manual />
        </section>
    }
}

#[component]
fn NoneFound() -> impl IntoView {
    let app = expect_context::<App>();
    view! {
        <div class="empty">
            <p>"No running emulator was found. Start one, then check again:"</p>
            <pre class="command">"firebase emulators:start --only firestore"</pre>
            <button class="btn" on:click=move |_| app.refresh_status()
                disabled=move || app.connecting.get()>
                {icon(Icon::Refresh)}
                {move || if app.connecting.get() { "Checking…" } else { "Check again" }}
            </button>
        </div>
    }
}

#[component]
fn Found(emulator: DetectedEmulator) -> impl IntoView {
    let app = expect_context::<App>();
    let host = emulator.host.clone();
    let project = emulator.project.clone();
    let known = project.is_some();
    let connect = move |_| {
        if let Some(project) = project.clone() {
            app.connect_emulator(host.clone(), project, "(default)".to_owned());
        }
    };
    view! {
        <li class="found-item emulator-item">
            <div class="found-text">
                <div class="found-title">
                    {icon(Icon::Database)}
                    <span class="mono">{emulator.host.clone()}</span>
                    {environment_chip(Environment::Emulator)}
                </div>
                <div class="found-meta">
                    {match emulator.project.clone() {
                        Some(project) => view! {
                            "Project " <span class="mono">{project}</span> " · found through "
                        }.into_any(),
                        None => view! { "Project not reported: enter it below · found through " }
                            .into_any(),
                    }}
                    {emulator.found_by.clone()}
                </div>
            </div>
            <button class="btn" on:click=connect
                disabled=move || !known || app.connecting.get()>
                {move || if app.connecting.get() { "Connecting…" } else { "Connect" }}
            </button>
        </li>
    }
}

/// Whether `host` (`name:port`) names this machine: `localhost`, a 127.x address or `[::1]`.
/// An empty box is not warned about.
fn on_this_machine(host: &str) -> bool {
    let host = host.trim();
    let name = host.rsplit_once(':').map_or(host, |(name, _port)| name);
    name.is_empty() || name == "localhost" || name == "[::1]" || name.starts_with("127.")
}

#[component]
fn Manual() -> impl IntoView {
    let app = expect_context::<App>();
    let host = RwSignal::new("127.0.0.1:8080".to_owned());
    let project = RwSignal::new(String::new());
    let database = RwSignal::new("(default)".to_owned());
    // A detected emulator with no project pre-fills the address the user would otherwise type.
    let _effect = Effect::new(move |_| {
        app.status.with(|status| {
            let first = status.as_ref().and_then(|s| s.emulators.first());
            if let Some(emulator) = first {
                host.set(emulator.host.clone());
                if let Some(found) = &emulator.project {
                    project.set(found.clone());
                }
            }
        });
    });
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        app.connect_emulator(host.get(), project.get(), database.get());
    };
    view! {
        <details class="manual">
            <summary>"Enter an emulator address"</summary>
            <form on:submit=submit>
                <label for="m-host">"Host and port"</label>
                <input id="m-host" class="input mono" autocomplete="off" spellcheck="false"
                    prop:value=move || host.get()
                    on:input=move |ev| host.set(event_target_value(&ev)) />
                <label for="m-project">"Project ID"</label>
                <input id="m-project" class="input mono" autocomplete="off" spellcheck="false"
                    prop:value=move || project.get()
                    on:input=move |ev| project.set(event_target_value(&ev)) />
                <label for="m-database">"Database ID"</label>
                <input id="m-database" class="input mono" autocomplete="off" spellcheck="false"
                    prop:value=move || database.get()
                    on:input=move |ev| database.set(event_target_value(&ev)) />
                <Show when=move || host.with(|host| !on_this_machine(host))>
                    <p class="dlg-note" id="m-remote">
                        "This address is not on this machine. An emulator connection sends no credentials, \
                         is not encrypted, and allows writes: use it only for an emulator you run."
                    </p>
                </Show>
                <button class="btn" type="submit" disabled=move || app.connecting.get()>
                    "Connect"
                </button>
            </form>
        </details>
    }
}
