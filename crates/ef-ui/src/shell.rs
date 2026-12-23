//! The workbench frame, after the design reference: top bar, navigation with the collection tree,
//! the work area for the region in front, the inspector and the status footer.

use crate::bridge;
use crate::explorer::Explorer;
use crate::icons::{Icon, icon};
use crate::inspector::Inspector;
use crate::model::{App, Region, failure_title};
use ef_api::{Density, Prefs, Request, Theme};
use leptos::prelude::*;

pub(crate) const fn theme_name(theme: Theme) -> &'static str {
    match theme {
        Theme::System => "system",
        Theme::Dark => "dark",
        Theme::Light => "light",
    }
}

pub(crate) const fn density_name(density: Density) -> &'static str {
    match density {
        Density::Compact => "compact",
        Density::Standard => "standard",
        Density::Comfortable => "comfortable",
    }
}

/// Put the preferences on the document root.
pub(crate) fn apply_prefs(prefs: Prefs) {
    bridge::set_appearance(theme_name(prefs.theme), density_name(prefs.density));
}

/// Apply and save new preferences.
pub(crate) fn save_prefs(app: App, change: impl FnOnce(&mut Prefs)) {
    let mut prefs = app
        .status
        .with_untracked(|s| s.as_ref().map(|s| s.prefs).unwrap_or_default());
    change(&mut prefs);
    app.status.update(|status| {
        if let Some(status) = status {
            status.prefs = prefs;
        }
    });
    apply_prefs(prefs);
    leptos::task::spawn_local(async move {
        // A failure to save is not worth interrupting the user: the choice still applies now.
        let _saved = bridge::call(&Request::SetPrefs { prefs }).await;
    });
}

/// Switch between the dark and light themes. From "system" the first press goes to light.
pub(crate) fn toggle_theme(app: App) {
    save_prefs(app, |prefs| {
        prefs.theme = if prefs.theme == Theme::Light {
            Theme::Dark
        } else {
            Theme::Light
        };
    });
}

/// The connected workbench.
#[component]
pub(crate) fn Workbench() -> impl IntoView {
    let app = expect_context::<App>();
    // The inspector belongs to the regions that show documents.
    let with_inspector =
        move || app.inspector.get() && matches!(app.region.get(), Region::Explorer | Region::Query);
    let on_key = window_event_listener(leptos::ev::keydown, move |ev| {
        if (ev.ctrl_key() || ev.meta_key()) && ev.key().eq_ignore_ascii_case("k") {
            ev.prevent_default();
            crate::palette::open();
        }
    });
    on_cleanup(move || on_key.remove());
    view! {
        <div class="app" class:no-insp=move || !with_inspector()>
            <TopBar />
            <Sidebar />
            <main id="main">
                {move || match app.region.get() {
                    Region::Explorer => view! { <Explorer /> }.into_any(),
                    Region::Query => view! { <crate::query::QueryStudio /> }.into_any(),
                    Region::Editor => view! { <crate::editor::Editor /> }.into_any(),
                    Region::Activity => view! { <crate::activity::Activity /> }.into_any(),
                    Region::Saved => view! { <crate::saved::Saved /> }.into_any(),
                    Region::Indexes => view! { <crate::indexes::Indexes /> }.into_any(),
                    Region::Settings => view! { <crate::settings::Settings /> }.into_any(),
                }}
            </main>
            <Show when=with_inspector>
                <Inspector />
            </Show>
            <Footer />
        </div>
        <crate::palette::Palette />
        <crate::palette::Shortcuts />
        <Toast />
    }
}

/// Two letters for the account in use: from its email address, or "EM" for an emulator.
fn initials(account: Option<&str>) -> String {
    let Some(email) = account else {
        return "EM".to_owned();
    };
    email
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(2)
        .collect::<String>()
        .to_ascii_uppercase()
}

#[component]
fn TopBar() -> impl IntoView {
    let app = expect_context::<App>();
    let connection = move || {
        app.status
            .with(|s| s.as_ref().and_then(|s| s.connection.clone()))
    };
    // The email address behind the connection's account, when the shell knows one.
    let email = move || {
        app.status.with(|s| {
            let status = s.as_ref()?;
            let id = status.connection.as_ref()?.account.clone()?;
            let account = status.accounts.iter().find(|a| a.id == id)?;
            account.email.clone()
        })
    };
    let light = move || {
        app.status
            .with(|s| s.as_ref().is_some_and(|s| s.prefs.theme == Theme::Light))
    };
    view! {
        <header class="top">
            <div class="brand" aria-label="emberfield Firestore Studio">
                <img src="assets/emberfield-symbol-color.svg" alt="" />
                <span class="word">"emberfield"</span>
            </div>
            {move || connection().map(|c| view! {
                <nav class="ctx" aria-label="Connection context">
                    <button type="button" title="Connection settings"
                        on:click=move |_| app.go(Region::Settings)>
                        {icon(Icon::Layers)} <span>{c.project}</span>
                    </button>
                    <span class="sep" aria-hidden="true">"/"</span>
                    <button type="button" class="db-part" title="Connection settings"
                        on:click=move |_| app.go(Region::Settings)>
                        {icon(Icon::Database)} <span class="mono">{c.database}</span>
                    </button>
                </nav>
                {crate::onboarding::environment_chip(c.environment)}
                <Show when=move || c.read_only>
                    <span class="chip ro" title="This connection cannot write">
                        {icon(Icon::Lock)} "Read-only"
                    </span>
                </Show>
            })}
            <div class="spacer"></div>
            <button class="btn quiet hide-md" aria-keyshortcuts="Control+K Meta+K"
                on:click=move |_| crate::palette::open()>
                {icon(Icon::Command)} "Commands "
                <kbd>{if bridge::is_mac() { "⌘K" } else { "Ctrl K" }}</kbd>
            </button>
            <button class="btn icon quiet"
                aria-label=move || if light() { "Switch to dark theme" } else { "Switch to light theme" }
                on:click=move |_| toggle_theme(app)>
                {move || if light() { icon(Icon::Moon).into_any() } else { icon(Icon::Sun).into_any() }}
            </button>
            <button class="btn icon quiet" aria-label="Inspector"
                aria-pressed=move || if app.inspector.get() { "true" } else { "false" }
                on:click=move |_| app.inspector.update(|open| *open = !*open)>
                {icon(Icon::PanelRight)}
            </button>
            <span class="avatar" role="img"
                aria-label=move || email().map_or_else(|| "Local emulator".to_owned(), |e| format!("Connected as {e}"))
                title=move || email().unwrap_or_else(|| "Local emulator".to_owned())>
                {move || initials(email().as_deref())}
            </span>
        </header>
    }
}

/// One entry of the left navigation.
#[component]
fn RegionLink(region: Region, glyph: Icon, label: &'static str) -> impl IntoView {
    let app = expect_context::<App>();
    view! {
        <a href="#" aria-current=move || {
                // The editor is part of the explorer: a document opened from a collection.
                let here = app.region.get();
                (here == region || (here == Region::Editor && region == Region::Explorer)).then_some("page")
            }
            on:click=move |ev| {
                ev.prevent_default();
                app.go(region);
            }>
            {icon(glyph)} {label}
        </a>
    }
}

#[component]
fn Sidebar() -> impl IntoView {
    let app = expect_context::<App>();
    let on_key = move |ev: leptos::ev::KeyboardEvent| {
        let delta = match ev.key().as_str() {
            "ArrowDown" => 1,
            "ArrowUp" => -1,
            "Home" => -10_000,
            "End" => 10_000,
            _ => return,
        };
        ev.prevent_default();
        bridge::move_focus("collections", delta);
    };
    let database = move || {
        app.status.with(|s| {
            s.as_ref()
                .and_then(|s| s.connection.as_ref().map(|c| c.database.clone()))
        })
    };
    view! {
        <nav class="side" aria-label="Workspace">
            <div class="regions">
                <RegionLink region=Region::Explorer glyph=Icon::Tree label="Explorer" />
                <RegionLink region=Region::Query glyph=Icon::Code label="Query Studio" />
                <RegionLink region=Region::Saved glyph=Icon::Bookmark label="Saved queries" />
                <RegionLink region=Region::Indexes glyph=Icon::Lock label="Indexes" />
                <RegionLink region=Region::Activity glyph=Icon::History label="Activity" />
                <RegionLink region=Region::Settings glyph=Icon::Settings label="Settings" />
            </div>
            <div class="sec">
                <span id="collections-label">"Collections"</span>
                <span class="sec-right">
                    <span class="mono">{database}</span>
                    <button class="btn icon quiet tiny" aria-label="Refresh collections"
                        title="Refresh collections" on:click=move |_| app.load_collections()>
                        {icon(Icon::Refresh)}
                    </button>
                </span>
            </div>
            <Show when=move || app.collections_error.with(Option::is_some)>
                <div class="banner err" role="alert">
                    {icon(Icon::CircleAlert)}
                    <span class="grow">
                        <b>{move || app.collections_error.with(|e| e.as_ref().map(|e| failure_title(e.kind)))}</b>
                        " Could not list collections."
                    </span>
                </div>
            </Show>
            <ul id="collections" class="tree" role="tree" aria-labelledby="collections-label"
                on:keydown=on_key>
                <For each=move || app.collections.get() key=Clone::clone let:id>
                    <CollectionItem id />
                </For>
            </ul>
            <Show when=move || {
                app.collections.with(Vec::is_empty) && app.collections_error.with(Option::is_none)
            }>
                <p class="side-note">"This database has no collections."</p>
            </Show>
        </nav>
    }
}

#[component]
fn CollectionItem(id: String) -> impl IntoView {
    let app = expect_context::<App>();
    let path = id.clone();
    let is_current = {
        let id = id.clone();
        move || {
            app.region.get() == Region::Explorer
                && app
                    .front_collection()
                    .is_some_and(|front| front.split('/').next() == Some(&id))
        }
    };
    let open = is_current.clone();
    view! {
        <li role="none">
            <button class="lbl" role="treeitem" data-roving=""
                aria-selected=move || if is_current() { "true" } else { "false" }
                on:click=move |_| app.open_collection(path.clone())>
                {move || if open() { icon(Icon::FolderOpen).into_any() } else { icon(Icon::Folder).into_any() }}
                <span class="mono truncate">{id}</span>
            </button>
        </li>
    }
}

/// What the last run cost, in the server's words or not at all: the text and its explanation.
fn reads_text(stats: Option<&ef_api::QueryStats>) -> (String, String) {
    match stats {
        Some(stats) => {
            let time = stats
                .execution_micros
                .map(|micros| format!(" · {} ms on the server", micros / 1000))
                .unwrap_or_default();
            let title = if stats.indexes_used.is_empty() {
                "Reported by Firestore for this run.".to_owned()
            } else {
                format!(
                    "Reported by Firestore for this run. Indexes used: {}",
                    stats.indexes_used.join("; ")
                )
            };
            (
                format!("Reads: {} billed{time}", stats.read_operations),
                title,
            )
        }
        None => (
            "Reads: not reported".to_owned(),
            "Firestore reported no read count for this run (the emulator never does), and none \
             is estimated."
                .to_owned(),
        ),
    }
}

#[component]
fn Footer() -> impl IntoView {
    let app = expect_context::<App>();
    let connection = move || {
        app.status
            .with(|s| s.as_ref().and_then(|s| s.connection.clone()))
    };
    let unreachable = move || {
        app.page_error.with(|e| {
            e.as_ref()
                .is_some_and(|e| e.kind == ef_api::ErrorKind::Unreachable)
        })
    };
    let reads = move || {
        app.loaded
            .with(|l| reads_text(l.as_ref().and_then(|l| l.stats.as_ref())))
    };
    view! {
        <footer class="status" aria-label="Status">
            <span class:ok=move || !unreachable() class:down=unreachable role="status">
                {move || if unreachable() { icon(Icon::CircleAlert).into_any() } else { icon(Icon::CircleCheck).into_any() }}
                {move || if unreachable() { "Disconnected" } else { "Connected" }}
            </span>
            <span class="hide-sm mono">{move || connection().map(|c| c.endpoint)}</span>
            {move || app.loaded.with(|l| l.as_ref().map(|l| view! {
                <span id="last-run" title="Measured in this window: the whole round trip, not server time.">
                    {format!("Last run {:.0} ms (client-measured)", l.elapsed_ms)}
                </span>
            }))}
            <Show when=move || app.loaded.with(Option::is_some)>
                <span class="hide-sm reads" title=move || reads().1>{move || reads().0}</span>
            </Show>
            <span class="spacer"></span>
            <span class="hide-sm">
                {move || app.loaded.with(|l| l.as_ref().and_then(|l| l.read_time.clone()))
                    .map(|t| format!("Snapshot {t}"))}
            </span>
        </footer>
    }
}

/// A short confirmation that clears itself.
#[component]
fn Toast() -> impl IntoView {
    let app = expect_context::<App>();
    // Each message gets its own full time on screen: an older message's timer does not clear it.
    let shown = StoredValue::new(0_u32);
    let _effect = Effect::new(move |_| {
        if app.toast.with(Option::is_some) {
            shown.update_value(|n| *n = n.wrapping_add(1));
            let mine = shown.get_value();
            // Long enough to read one short line, or to read it and reach for Undo; a bound on
            // how long it covers the work area.
            let visible = core::time::Duration::from_millis(if app.toast_undo.get_untracked() {
                10_000
            } else {
                2400
            });
            set_timeout(
                move || {
                    if shown.get_value() == mine {
                        app.toast.set(None);
                    }
                },
                visible,
            );
        }
    });
    view! {
        <Show when=move || app.toast.with(Option::is_some)>
            <div class="toast" role="status" aria-live="polite">
                {icon(Icon::ClipboardCheck)}
                <span>{move || app.toast.get()}</span>
                <Show when=move || app.toast_undo.get() && app.deleted.with(Option::is_some)>
                    <button id="undo-delete" class="btn small" on:click=move |_| app.undo_delete()>
                        "Undo"
                    </button>
                </Show>
            </div>
        </Show>
    }
}
