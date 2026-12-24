//! Settings: appearance, connections, safety, privacy, Jev and the keyboard. Every control here
//! changes something; what cannot be changed is stated as a fact, not drawn as a control.

use crate::bridge::{self, call};
use crate::model::App;
use crate::shell::{density_name, save_prefs, theme_name};
use ef_api::{
    Access, AccountSource, Command, Density, LIMIT_CHOICES, LocalData, LocalKind, Request,
    Response, Theme,
};
use leptos::prelude::*;

/// The settings page.
#[component]
pub(crate) fn Settings() -> impl IntoView {
    view! {
        <div class="settings">
            <h1>"Settings"</h1>
            <Appearance />
            <Connection />
            <Safety />
            <Privacy />
            <Jev />
            <Keyboard />
            <About />
        </div>
    }
}

#[component]
fn Appearance() -> impl IntoView {
    let app = expect_context::<App>();
    let set_theme = move |ev| {
        let theme = match event_target_value(&ev).as_str() {
            "dark" => Theme::Dark,
            "light" => Theme::Light,
            _ => Theme::System,
        };
        save_prefs(app, |p| p.theme = theme);
    };
    let set_density = move |ev| {
        let density = match event_target_value(&ev).as_str() {
            "compact" => Density::Compact,
            "comfortable" => Density::Comfortable,
            _ => Density::Standard,
        };
        save_prefs(app, |p| p.density = density);
    };
    view! {
        <section aria-labelledby="set-appearance">
            <h2 id="set-appearance">"Appearance"</h2>
            <div class="addf">
                <label>"Theme"
                    <select id="pref-theme" on:change=set_theme prop:value=move || theme_name(app.prefs().theme)>
                        <option value="system">"System"</option>
                        <option value="dark">"Dark"</option>
                        <option value="light">"Light"</option>
                    </select>
                </label>
                <label>"Density"
                    <select id="pref-density" on:change=set_density prop:value=move || density_name(app.prefs().density)>
                        <option value="compact">"Compact"</option>
                        <option value="standard">"Standard"</option>
                        <option value="comfortable">"Comfortable"</option>
                    </select>
                </label>
            </div>
        </section>
    }
}

/// What this window is connected to, the credentials on this computer, and the way out.
#[component]
fn Connection() -> impl IntoView {
    let app = expect_context::<App>();
    let connection = move || {
        app.status
            .with(|s| s.as_ref().and_then(|s| s.connection.clone()))
    };
    let saved = move || app.status.with(|s| s.as_ref().map_or(0, |s| s.saved.len()));
    view! {
        <section aria-labelledby="set-connection">
            <h2 id="set-connection">"Connections"</h2>
            {move || connection().map(|c| view! {
                <dl class="facts">
                    <dt>"Project"</dt><dd class="mono">{c.project}</dd>
                    <dt>"Database"</dt><dd class="mono">{c.database}</dd>
                    <dt>"Endpoint"</dt><dd class="mono">{c.endpoint}</dd>
                    <dt>"Account"</dt><dd class="mono">{c.account.unwrap_or_else(|| "none (emulator)".to_owned())}</dd>
                    <dt>"Label"</dt><dd>{crate::onboarding::environment_chip(c.environment)}</dd>
                    <dt>"Writes"</dt>
                    <dd>{if c.read_only { "Off: this connection is read-only" } else { "Allowed" }}</dd>
                </dl>
            })}
            <Show when=move || connection().is_some()>
                <AccessList />
            </Show>
            <div class="set-actions">
                <button class="btn" on:click=move |_| bridge::click_element("switch-project")>"Switch database…"</button>
                <button class="btn" on:click=move |_| bridge::open_dialog(crate::shell::DISCONNECT)>"Disconnect…"</button>
            </div>
            <h3>"Credentials on this computer"</h3>
            <Accounts />
            <p class="note" id="set-saved">
                {move || match saved() {
                    0 => "No Google Cloud database is saved. Import projects from the switcher; it also lists the ones used recently.".to_owned(),
                    1 => "1 saved database. It is listed in the switcher.".to_owned(),
                    n => format!("{n} saved databases. They are listed in the switcher."),
                }}
            </p>
        </section>
    }
}

/// What a permission lets its holder do, in plain words.
fn permission_words(name: &str) -> &'static str {
    match name {
        "datastore.entities.get" => "Read a document",
        "datastore.entities.list" => "List and query documents",
        "datastore.entities.create" => "Create documents",
        "datastore.entities.update" => "Change documents",
        "datastore.entities.delete" => "Delete documents",
        "datastore.indexes.list" => "See the indexes",
        "datastore.databases.list" => "See the project's databases",
        "datastore.databases.get" => "See a database's details",
        _ => "Other",
    }
}

/// What the credential in use may do in its project, asked of Google each time the connection
/// changes.
#[component]
fn AccessList() -> impl IntoView {
    let app = expect_context::<App>();
    let answer = RwSignal::new(None::<Result<Access, String>>);
    let asked_for = Memo::new(move |_| {
        app.status.with(|s| {
            s.as_ref()
                .and_then(|s| s.connection.as_ref())
                .map(|c| (c.project.clone(), c.account.clone()))
        })
    });
    let _asking = Effect::new(move |_| {
        let _connection = asked_for.get();
        answer.set(None);
        leptos::task::spawn_local(async move {
            let got = match call(&Request::Access).await {
                Response::Access(access) => Ok(access),
                Response::Error(error) => Err(error.message),
                _ => Err("The shell gave an answer this page does not know.".to_owned()),
            };
            // The page may be gone by the time Google answers.
            let _gone = answer.try_set(Some(got));
        });
    });
    view! {
        <h3>"What this credential may do"</h3>
        {move || match answer.get() {
            None => view! { <p class="note" id="access-wait">"Asking Google…"</p> }.into_any(),
            Some(Err(why)) => view! {
                <p class="note error" id="access-error" role="alert">
                    "Google did not say what this credential may do. " {why}
                </p>
            }.into_any(),
            Some(Ok(access)) if !access.checked => view! {
                <p class="note" id="access-emulator">
                    "An emulator checks no permissions: anything may be read and written."
                </p>
            }.into_any(),
            Some(Ok(access)) => view! {
                <ul class="access" id="access-list">
                    {access.items.into_iter().map(|item| view! {
                        <li class:held=item.held>
                            <span class="mark">{if item.held { "Yes" } else { "No" }}</span>
                            <span>{permission_words(&item.name)}</span>
                            <span class="mono">{item.name}</span>
                        </li>
                    }).collect_view()}
                </ul>
                <p class="note">
                    "Asked of Google for the whole project. A grant narrowed to one database by a condition does not show here, and security rules do not bind this kind of credential. Emberfield keeps a Google Cloud connection read-only whatever this list says."
                </p>
            }.into_any(),
        }}
    }
}

/// The Google credentials the shell found or was given. A key added here can be removed here;
/// one that belongs to gcloud is removed with gcloud.
#[component]
fn Accounts() -> impl IntoView {
    let app = expect_context::<App>();
    let accounts = move || {
        app.status
            .with(|s| s.as_ref().map(|s| s.accounts.clone()).unwrap_or_default())
    };
    let in_use = move |id: &str| {
        app.status.with(|s| {
            s.as_ref()
                .and_then(|s| s.connection.as_ref())
                .is_some_and(|c| c.account.as_deref() == Some(id))
        })
    };
    view! {
        <ul class="set-list" id="set-accounts">
            {move || {
                let found = accounts();
                if found.is_empty() {
                    return view! { <li class="note">"None. Emulator connections need none."</li> }.into_any();
                }
                found.into_iter().map(|account| {
                    let words = crate::onboarding::account_words(&account);
                    let (id, live) = (account.id.clone(), account.id.clone());
                    let added = account.source == AccountSource::Key;
                    view! {
                        <li>
                            <span class="grow">{words}</span>
                            {if added {
                                view! {
                                    <button class="btn quiet small" disabled=move || in_use(&live)
                                        title="Take this key out of the keychain. Disconnect first if it is in use."
                                        on:click=move |_| app.send(Request::RemoveAccount { account: id.clone() })>
                                        "Remove"
                                    </button>
                                }.into_any()
                            } else {
                                view! { <span class="note">"Managed by gcloud"</span> }.into_any()
                            }}
                        </li>
                    }
                }).collect_view().into_any()
            }}
        </ul>
    }
}

/// What stands between a click and a write.
#[component]
fn Safety() -> impl IntoView {
    let app = expect_context::<App>();
    let set_limit = move |ev| {
        if let Ok(limit) = event_target_value(&ev).parse::<i32>()
            && LIMIT_CHOICES.contains(&limit)
        {
            save_prefs(app, |p| p.default_limit = limit);
        }
    };
    let mut limits = LIMIT_CHOICES;
    limits.sort_unstable();
    view! {
        <section aria-labelledby="set-safety">
            <h2 id="set-safety">"Safety"</h2>
            <div class="addf">
                <label>"Default limit"
                    <select id="pref-limit" on:change=set_limit prop:value=move || app.prefs().default_limit.to_string()>
                        {limits.into_iter().map(|limit| view! {
                            <option value=limit.to_string()>{limit} " documents"</option>
                        }).collect_view()}
                    </select>
                </label>
            </div>
            <p class="note">
                "Put on a query that names no limit, in the Explorer and in Query Studio. A query that \
                 writes LIMIT uses its own. Each document returned is one billed read on Google Cloud."
            </p>
            <label class="set-check">
                <input id="pref-typed" type="checkbox" prop:checked=move || app.prefs().typed_confirm
                    on:change=move |ev| {
                        let on = event_target_checked(&ev);
                        save_prefs(app, |p| p.typed_confirm = on);
                    } />
                <span>"On an emulator, confirm deletes and bulk writes by typing"</span>
            </label>
            <p class="note">
                "Off: on an emulator the button alone confirms. A Google Cloud connection always asks \
                 for the typing, whatever is set here."
            </p>
            <dl class="facts wide">
                <dt>"Google Cloud"</dt>
                <dd>"Read-only in this version: no write is sent to a Google Cloud database."</dd>
                <dt>"Every write"</dt>
                <dd>"Goes through only if the document is unchanged since it was read; a newer version is a conflict, never an overwrite."</dd>
                <dt>"Drafts"</dt>
                <dd>"Nothing is written until a draft is reviewed and committed."</dd>
            </dl>
        </section>
    }
}

/// One kind of kept data: how much there is and the button that forgets it. Forgetting cannot
/// be undone, so the button asks once before it does.
fn kept_row(
    kept: RwSignal<Option<LocalData>>,
    what: LocalKind,
    id: &'static str,
    words: fn(&LocalData) -> String,
    forget: impl Fn(LocalKind) + Copy + 'static,
    none: fn(&LocalData) -> bool,
) -> impl IntoView {
    let sure = RwSignal::new(false);
    view! {
        <li>
            <span class="grow">{move || kept.get().map_or_else(|| "…".to_owned(), |k| words(&k))}</span>
            <Show when=move || sure.get()>
                <span class="note">"This cannot be undone."</span>
                <button class="btn quiet small" on:click=move |_| sure.set(false)>"Keep"</button>
            </Show>
            <button id=id class="btn quiet small" class:danger=move || sure.get()
                disabled=move || kept.get().is_none_or(|k| none(&k))
                on:click=move |_| {
                    if sure.get_untracked() {
                        forget(what);
                    }
                    sure.update(|s| *s = !*s);
                }>
                {move || if sure.get() { "Forget for every database" } else { "Forget" }}
            </button>
        </li>
    }
}

fn count(n: u64, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// What is kept on this computer, what the session log holds, and what leaves the machine.
#[component]
fn Privacy() -> impl IntoView {
    let app = expect_context::<App>();
    let kept = RwSignal::new(None::<LocalData>);
    let take = move |response: Response| {
        if let Response::Local(found) = response {
            kept.set(Some(found));
        }
    };
    leptos::task::spawn_local(async move { take(call(&Request::LocalData).await) });
    let forget = move |what: LocalKind| {
        leptos::task::spawn_local(async move {
            take(call(&Request::ClearLocal { what }).await);
            match what {
                LocalKind::Recent => {
                    app.status.update(|s| {
                        if let Some(s) = s {
                            s.recent.clear();
                        }
                    });
                    app.say("Recent databases forgotten");
                }
                LocalKind::Drafts => app.say("Kept drafts forgotten"),
                LocalKind::Queries => app.say("Saved queries forgotten"),
            }
        });
    };
    let entries = move || app.activity.with(Vec::len);
    view! {
        <section aria-labelledby="set-privacy">
            <h2 id="set-privacy">"Privacy"</h2>
            <h3>"History"</h3>
            <p class="note" id="privacy-log">
                {move || format!(
                    "The activity log holds {} this session. It is kept in memory only and is gone on disconnect or when the app closes.",
                    count(u64::try_from(entries()).unwrap_or(u64::MAX), "write", "writes"),
                )}
            </p>
            <div class="set-actions">
                <button id="privacy-clear-log" class="btn" disabled=move || entries() == 0
                    on:click=move |_| {
                        app.activity.set(Vec::new());
                        app.say("Activity log cleared");
                    }>
                    "Clear the activity log"
                </button>
            </div>
            <label class="set-check">
                <input id="pref-redact" type="checkbox" prop:checked=move || app.prefs().redact_log
                    on:change=move |ev| {
                        let on = event_target_checked(&ev);
                        save_prefs(app, |p| p.redact_log = on);
                    } />
                <span>"Keep values out of the activity log"</span>
            </label>
            <p class="note">
                "On: the log records where each write was and the type of what it changed, not the values. \
                 Entries already in the log are not changed."
            </p>
            <h3>"Kept on this computer"</h3>
            <ul class="set-list" id="privacy-kept">
                {kept_row(kept, LocalKind::Recent, "forget-recent",
                    |k| count(k.recent, "recent database", "recent databases"), forget, |k| k.recent == 0)}
                {kept_row(kept, LocalKind::Drafts, "forget-drafts",
                    |k| count(k.drafts, "kept draft", "kept drafts"), forget, |k| k.drafts == 0)}
                {kept_row(kept, LocalKind::Queries, "forget-queries",
                    |k| format!("Saved queries for {}", count(k.query_sets, "database", "databases")), forget, |k| k.query_sets == 0)}
            </ul>
            <p class="note">
                "Forgetting removes them from this computer for every database; nothing on a server is touched. \
                 Query results are not kept: closing a tab drops them. Service account keys are in the \
                 system keychain and are removed under Connections."
            </p>
            <h3>"What leaves this computer"</h3>
            <p class="note">
                "Requests to the Firestore and Google Cloud APIs of the database in use, and nothing else. \
                 There is no telemetry and no update check."
            </p>
        </section>
    }
}

/// Jev, TypeSafe's assist: optional, and not in this version.
#[component]
fn Jev() -> impl IntoView {
    view! {
        <section aria-labelledby="set-jev">
            <h2 id="set-jev">"Jev"</h2>
            <dl class="facts wide" id="jev-state">
                <dt>"State"</dt>
                <dd>"Off. This version is built without Jev: there is no key to enter and nothing is sent to TypeSafe."</dd>
                <dt>"What it is"</dt>
                <dd>"An optional assist from TypeSafe. The app is complete without it; it would never write and never run a query."</dd>
            </dl>
        </section>
    }
}

/// Every shortcut the app listens for.
#[component]
fn Keyboard() -> impl IntoView {
    let app = expect_context::<App>();
    // The command waiting for its new keys, and why the last try was refused.
    let waiting = RwSignal::new(None::<Command>);
    let refused = RwSignal::new(None::<String>);
    let reset = move |_| {
        waiting.set(None);
        refused.set(None);
        save_prefs(app, |p| p.keys = ef_api::Keys::default());
    };
    view! {
        <section aria-labelledby="set-keyboard">
            <h2 id="set-keyboard">"Keyboard"</h2>
            <table class="set-keys" id="set-keys">
                <tbody>
                    {Command::ALL.into_iter().map(|command| key_row(app, command, waiting, refused)).collect_view()}
                    {crate::palette::FIXED_KEYS.into_iter().map(|(keys, what)| view! {
                        <tr><td><kbd>{keys}</kbd></td><td>{what}</td><td></td></tr>
                    }).collect_view()}
                </tbody>
            </table>
            <p class="note error" id="keys-refused" role="alert">{move || refused.get()}</p>
            <p class="note">
                "To change a shortcut, press Change and then the new keys: Ctrl (⌘ on a Mac), Shift if wanted, and a letter, a digit or Enter. Esc leaves it as it was. The rows without a button belong to the control in focus and are fixed."
            </p>
            <button id="keys-reset" class="btn small" on:click=reset
                disabled=move || app.keys() == ef_api::Keys::default()>
                "Reset shortcuts"
            </button>
        </section>
    }
}

/// One shortcut the user can change: its keys, what it does, and the button that takes new keys.
fn key_row(
    app: App,
    command: Command,
    waiting: RwSignal<Option<Command>>,
    refused: RwSignal<Option<String>>,
) -> impl IntoView {
    let on_key = move |ev: leptos::ev::KeyboardEvent| {
        if waiting.try_get_untracked().flatten() != Some(command) {
            return;
        }
        // The press is for this button alone: not the palette, not the page.
        ev.stop_propagation();
        if ev.key() == "Escape" {
            waiting.set(None);
            return;
        }
        if matches!(
            ev.key().as_str(),
            "Control" | "Meta" | "Shift" | "Alt" | "Tab"
        ) {
            return;
        }
        ev.prevent_default();
        let Some(chord) = crate::keys::chord_of(&ev) else {
            refused.set(Some(
                "A shortcut is Ctrl or ⌘ with a letter, a digit or Enter.".to_owned(),
            ));
            return;
        };
        let mut keys = app.keys_now();
        keys.set(command, chord);
        let problem = keys.problem();
        if problem.is_none() {
            save_prefs(app, |p| p.keys = keys);
            waiting.set(None);
        }
        refused.set(problem);
    };
    let id = format!("key-{command:?}").to_lowercase();
    view! {
        <tr>
            <td><kbd>{move || crate::keys::label(app.keys().of(command))}</kbd></td>
            <td>{command.what()}</td>
            <td>
                <button id=id class="btn small quiet" on:keydown=on_key
                    // Leaving the page blurs the button after the page's signals are gone.
                    on:blur=move |_| {
                        if waiting.try_get_untracked().flatten() == Some(command) {
                            let _gone = waiting.try_set(None);
                        }
                    }
                    on:click=move |_| { refused.set(None); waiting.set(Some(command)); }>
                    {move || if waiting.get() == Some(command) { "Press the new keys…" } else { "Change" }}
                </button>
            </td>
        </tr>
    }
}

/// Which version this is.
#[component]
fn About() -> impl IntoView {
    view! {
        <section aria-labelledby="set-about">
            <h2 id="set-about">"About"</h2>
            <dl class="facts wide" id="about">
                <dt>"Version"</dt>
                <dd class="mono">{concat!("Emberfield ", env!("CARGO_PKG_VERSION"))}</dd>
                <dt>"Licence"</dt>
                <dd>"MIT or Apache-2.0, at your option."</dd>
            </dl>
        </section>
    }
}
