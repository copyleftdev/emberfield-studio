//! The desktop app: the UI bundle in a Tauri window and one command, `api`, that hands the request
//! to `ef_service::Service`. There is no socket; the webview loads only the bundled assets and holds
//! no credential.
//!
//! The local store is `emberfield.sqlite` in the operating system's per-user data directory for this
//! app. If that cannot be opened the app still runs, on a store that lives in memory, and says so.

#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use ef_service::secrets::{MemorySecrets, SecretStore};
use ef_service::{Env, Service};
use ef_store::Store;
use std::io::Write;
use std::process::ExitCode;
use std::sync::Arc;
use tauri::Manager;

/// The one command, in its own module: `tauri::command` expands to a sibling macro that uses
/// `unreachable!`, which the workspace lints refuse; the allow covers that expansion only.
mod command {
    #![allow(
        clippy::unreachable,
        reason = "the tauri::command expansion contains unreachable!; the body has none"
    )]

    use ef_service::Service;

    /// Answer one `ef-api` request, JSON in and JSON out.
    #[tauri::command]
    pub(crate) async fn api(
        service: tauri::State<'_, Service>,
        body: String,
    ) -> Result<String, String> {
        Ok(service.handle_json(&body).await)
    }
}

/// The bundled config and assets.
#[allow(
    clippy::disallowed_types,
    reason = "generate_context! expands to a HashMap of assets; nothing here iterates it"
)]
fn context() -> tauri::Context {
    tauri::generate_context!()
}

fn warn(message: &str) {
    writeln!(std::io::stderr(), "emberfield: {message}").unwrap_or(());
}

/// Open the store in the app's data directory, or in memory if that fails.
fn open_store(app: &tauri::App) -> Result<Store, ef_store::StoreError> {
    let on_disk = app.path().app_data_dir().ok().and_then(|dir| {
        std::fs::create_dir_all(&dir).ok()?;
        Store::open(&dir.join("emberfield.sqlite")).ok()
    });
    match on_disk {
        Some(store) => Ok(store),
        None => {
            warn("the local store could not be opened; preferences will not be saved this run");
            Store::in_memory()
        }
    }
}

/// The name secrets are filed under in the operating system's keychain.
const KEYCHAIN_SERVICE: &str = "dev.emberfield.studio";

/// Secrets in the operating system's keychain.
struct Keychain;

impl Keychain {
    fn entry(key: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(KEYCHAIN_SERVICE, key).map_err(|e| format!("keychain: {e}"))
    }
}

impl SecretStore for Keychain {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        match Self::entry(key)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(format!("keychain: {error}")),
        }
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        Self::entry(key)?
            .set_password(value)
            .map_err(|e| format!("keychain: {e}"))
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        match Self::entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(format!("keychain: {error}")),
        }
    }
}

/// The keychain if this session has one, else memory. A Linux session with no Secret Service
/// (a bare window manager, a container) has none; added keys then last until the app closes.
fn open_secrets() -> Arc<dyn SecretStore> {
    let keychain = Keychain;
    match keychain.get("probe") {
        Ok(_) => Arc::new(keychain),
        Err(message) => {
            warn(&format!(
                "{message}; added service account keys will not be kept after the app closes"
            ));
            Arc::new(MemorySecrets::default())
        }
    }
}

/// `emberfield --add-key <file>`: add a service account key without opening the window, the same
/// way the connect screen does. Says whether it was added; never prints the key or the account.
fn add_key_from_args(service: &Service) -> Option<bool> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("--add-key") {
        return None;
    }
    let Some(path) = args.next() else {
        warn("--add-key needs the path of a service account key file");
        return Some(false);
    };
    let json = match std::fs::read_to_string(&path) {
        Ok(json) => json,
        Err(error) => {
            warn(&format!("the key file could not be read: {error}"));
            return Some(false);
        }
    };
    let request = ef_api::Request::AddServiceAccountKey { json };
    match tauri::async_runtime::block_on(service.handle(request)) {
        ef_api::Response::Error(error) => {
            warn(&error.message);
            Some(false)
        }
        _ => {
            warn("the service account key was added");
            Some(true)
        }
    }
}

fn main() -> ExitCode {
    let ran = tauri::Builder::default()
        .setup(|app| {
            let store = open_store(app)?;
            let service = Service::with_secrets(store, Env::from_process(), open_secrets());
            if let Some(added) = add_key_from_args(&service) {
                app.handle().exit(i32::from(!added));
            }
            let _first = app.manage(service);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![command::api])
        .run(context());
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            warn(&error.to_string());
            ExitCode::from(1)
        }
    }
}
