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
mod indexes;
mod inspector;
pub mod model;
mod onboarding;
mod palette;
mod query;
mod results;
mod runs;
mod saved;
mod settings;
mod shell;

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
    let connected = Memo::new(move |_| app.connected());
    let _effect = Effect::new(move |_| {
        if connected.get() {
            app.load_collections();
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
