//! Settings: appearance, connections, safety, privacy, Jev and the keyboard. Every control here
//! changes something; what cannot be changed is stated as a fact, not drawn as a control.

use crate::bridge::{self, call};
use crate::model::App;
use crate::shell::{density_name, save_prefs, theme_name};
use ef_api::{
    AccountSource, Density, LIMIT_CHOICES, LocalData, LocalKind, Request, Response, Theme,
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
            <div class="set-actions">
                <button class="btn" on:click=move |_| bridge::click_element("switch-project")>"Switch database…"</button>
                <button class="btn" on:click=move |_| bridge::open_dialog(crate::shell::DISCONNECT)>"Disconnect…"</button>
            </div>
            <h3>"Credentials on this computer"</h3>
            <Accounts />
            <p class="note" id="set-saved">
                {move || match saved() {
                    0 => "No database is saved for one-click return. Import projects from the switcher.".to_owned(),
                    1 => "1 saved database. It is listed in the switcher.".to_owned(),
                    n => format!("{n} saved databases. They are listed in the switcher."),
                }}
            </p>
        </section>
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
    view! {
        <section aria-labelledby="set-keyboard">
            <h2 id="set-keyboard">"Keyboard"</h2>
            <table class="set-keys" id="set-keys">
                <tbody>
                    {crate::palette::KEYS.into_iter().map(|(keys, what)| view! {
                        <tr><td><kbd>{keys}</kbd></td><td>{what}</td></tr>
                    }).collect_view()}
                </tbody>
            </table>
            <p class="note">"⌘ on a Mac, Ctrl elsewhere. The shortcuts are fixed in this version."</p>
        </section>
    }
}
