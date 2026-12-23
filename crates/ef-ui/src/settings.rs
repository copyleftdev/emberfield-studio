//! Settings: appearance and the connection in use.

use crate::model::App;
use crate::shell::{density_name, save_prefs, theme_name};
use ef_api::{Density, Theme};
use leptos::prelude::*;

/// The settings page.
#[component]
pub(crate) fn Settings() -> impl IntoView {
    let app = expect_context::<App>();
    let prefs = move || {
        app.status
            .with(|s| s.as_ref().map(|s| s.prefs).unwrap_or_default())
    };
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
        <div class="settings">
            <h1>"Settings"</h1>
            <section aria-labelledby="set-appearance">
                <h2 id="set-appearance">"Appearance"</h2>
                <div class="addf">
                    <label>"Theme"
                        <select id="pref-theme" on:change=set_theme prop:value=move || theme_name(prefs().theme)>
                            <option value="system">"System"</option>
                            <option value="dark">"Dark"</option>
                            <option value="light">"Light"</option>
                        </select>
                    </label>
                    <label>"Density"
                        <select id="pref-density" on:change=set_density prop:value=move || density_name(prefs().density)>
                            <option value="compact">"Compact"</option>
                            <option value="standard">"Standard"</option>
                            <option value="comfortable">"Comfortable"</option>
                        </select>
                    </label>
                </div>
            </section>
            <Connection />
        </div>
    }
}

/// What this window is connected to, and the way out.
#[component]
fn Connection() -> impl IntoView {
    let app = expect_context::<App>();
    let connection = move || {
        app.status
            .with(|s| s.as_ref().and_then(|s| s.connection.clone()))
    };
    view! {
        <section aria-labelledby="set-connection">
            <h2 id="set-connection">"Connection"</h2>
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
            <button class="btn" on:click=move |_| app.disconnect()>"Disconnect"</button>
        </section>
    }
}
