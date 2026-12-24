//! The Emberfield interface.
//!
//! One Leptos app, compiled to WebAssembly. It holds no credential and makes no network call of its
//! own: everything goes to the shell as an `ef-api` request through [`bridge`].

#![forbid(unsafe_code)]
#![allow(
    unreachable_pub,
    reason = "#[component] emits a pub props struct for every component, whatever its visibility"
)]

pub mod activity;
mod bridge;
mod builder;
mod bulk;
mod delete;
mod doc;
mod editor;
mod editor_fields;
mod editor_review;
mod explorer;
mod filter;
mod icons;
mod import;
mod indexes;
mod inspector;
mod keys;
mod live;
mod missing;
pub mod model;
mod onboarding;
mod palette;
mod query;
mod refs;
mod results;
mod runs;
mod saved;
mod settings;
mod shell;
mod tree;

use leptos::prelude::*;
use model::App;

/// The root: onboarding until connected, then the workbench.
#[component]
fn Root() -> impl IntoView {
    let app = App::new();
    provide_context(app);
    app.refresh_status();
    // The saved appearance applies as soon as the shell reports it.
    let _effect = Effect::new(move |_| {
        app.status.with(|status| {
            if let Some(status) = status {
                shell::apply_prefs(status.prefs);
            }
        });
    });
    // Whenever a connection appears, by connecting or because the shell already had one when the
    // window opened, list its collections.
    // Switching to another database is a new connection too: the memo holds which one it is,
    // and the session number makes connecting again to the same one count as well.
    let connected = Memo::new(move |_| {
        let session = app.session.get();
        app.status.with(|status| {
            let live = status.as_ref()?.connection.as_ref()?;
            Some((
                session,
                live.account.clone(),
                live.endpoint.clone(),
                live.project.clone(),
                live.database.clone(),
            ))
        })
    });
    let _effect = Effect::new(move |_| {
        if connected.with(Option::is_some) {
            app.load_collections();
            app.probe_indexes();
        }
    });
    view! {
        <Show when=move || app.connected() fallback=|| view! { <onboarding::Onboarding /> }>
            <shell::Workbench />
        </Show>
    }
}

/// Mount the app on the document body.
pub fn mount() {
    leptos::mount::mount_to_body(Root);
}
