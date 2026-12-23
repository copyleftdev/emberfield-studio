//! Finding Firestore emulators on this machine, so onboarding needs no typing.
//!
//! Two sources. The `FIRESTORE_EMULATOR_HOST` variable, which every Google SDK honours. And the
//! Firebase CLI's hub: `firebase emulators:start` writes `hub-<project>.json` in the temporary
//! directory, naming the project and the hub's address, and the hub lists each emulator's port.

use crate::Env;
use ef_api::DetectedEmulator;
use std::path::Path;
use std::time::Duration;

/// The most directory entries examined when looking for hub files. A bound on the scan, not a
/// tuning value: a temporary directory can hold any number of unrelated files.
const MAX_ENTRIES: usize = 4096;

/// How long a hub on this machine gets to answer. A bound on how long onboarding can stall.
const HUB_TIMEOUT: Duration = Duration::from_secs(1);

/// Every emulator found, the environment variable's first, with duplicates by host removed.
pub async fn emulators(env: &Env) -> Vec<DetectedEmulator> {
    let mut found: Vec<DetectedEmulator> = Vec::new();
    if let Some(host) = env.emulator_host.as_ref().filter(|h| !h.is_empty()) {
        found.push(DetectedEmulator {
            host: host.clone(),
            project: env.project.clone(),
            found_by: "the FIRESTORE_EMULATOR_HOST variable".to_owned(),
        });
    }
    for (project, origin) in hub_files(&env.temp_dir) {
        let Some(host) = firestore_host(&origin).await else {
            continue;
        };
        match found.iter_mut().find(|e| e.host == host) {
            Some(existing) => existing.project = existing.project.take().or(Some(project)),
            None => found.push(DetectedEmulator {
                host,
                project: Some(project),
                found_by: "a running Firebase emulator suite".to_owned(),
            }),
        }
    }
    found
}

/// `(project, hub origin)` for each `hub-<project>.json` in `dir`.
fn hub_files(dir: &Path) -> Vec<(String, String)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut hubs = Vec::new();
    for entry in entries.take(MAX_ENTRIES).flatten() {
        let name = entry.file_name();
        let Some(project) = name
            .to_str()
            .and_then(|n| n.strip_prefix("hub-"))
            .and_then(|n| n.strip_suffix(".json"))
        else {
            continue;
        };
        let Ok(text) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else {
            continue;
        };
        if let Some(origin) = json
            .pointer("/origins/0")
            .and_then(serde_json::Value::as_str)
        {
            hubs.push((project.to_owned(), origin.to_owned()));
        }
    }
    hubs.sort();
    hubs
}

/// Ask a hub where its Firestore emulator listens. `None` if the hub is gone or has none.
async fn firestore_host(origin: &str) -> Option<String> {
    let client = reqwest::Client::builder()
        .timeout(HUB_TIMEOUT)
        .build()
        .ok()?;
    let reply = client
        .get(format!("{origin}/emulators"))
        .send()
        .await
        .ok()?;
    let json: serde_json::Value = reply.json().await.ok()?;
    let host = json.pointer("/firestore/host")?.as_str()?;
    let port = json.pointer("/firestore/port")?.as_u64()?;
    Some(format!("{host}:{port}"))
}

/// A Google credential found on this machine.
#[derive(Debug, Clone)]
pub struct FoundCredential {
    /// The account as the interface sees it.
    pub account: ef_api::Account,
    /// The file that holds the credential.
    pub file: std::path::PathBuf,
}

/// The most lines read of a gcloud configuration file. A bound on the scan.
const MAX_CONFIG_LINES: usize = 512;

/// The project gcloud's active configuration is set to: `[core] project = …` in
/// `configurations/config_<name>`, where `active_config` names the configuration.
fn gcloud_project(dir: &Path) -> Option<String> {
    let active = std::fs::read_to_string(dir.join("active_config")).ok();
    let name = active.as_deref().map_or("default", str::trim);
    let text =
        std::fs::read_to_string(dir.join("configurations").join(format!("config_{name}"))).ok()?;
    let mut in_core = false;
    for line in text.lines().take(MAX_CONFIG_LINES) {
        let line = line.trim();
        if line.starts_with('[') {
            in_core = line == "[core]";
        } else if let Some((key, value)) = line.split_once('=').filter(|_| in_core)
            && key.trim() == "project"
            && !value.trim().is_empty()
        {
            return Some(value.trim().to_owned());
        }
    }
    None
}

/// Read a credential file as an account, if it is a gcloud login or a service account key.
fn credential_at(file: &Path, id: &str, source: ef_api::AccountSource) -> Option<FoundCredential> {
    let text = std::fs::read_to_string(file).ok()?;
    let credential = ef_gcp::Credential::from_json(&text).ok()?;
    Some(FoundCredential {
        account: ef_api::Account {
            id: id.to_owned(),
            source,
            email: credential.email().map(str::to_owned),
            default_project: credential.home_project().map(str::to_owned),
        },
        file: file.to_owned(),
    })
}

/// Google credentials already on this machine: the file `GOOGLE_APPLICATION_CREDENTIALS` names,
/// then gcloud's application-default credentials.
/// Either file may hold a person's login or a service account key. Reading them asks nothing of the network.
#[must_use]
pub fn google_credentials(env: &Env) -> Vec<FoundCredential> {
    let mut found = Vec::new();
    let project = env.gcloud_dir.as_deref().and_then(gcloud_project);
    if let Some(file) = &env.adc_file {
        found.extend(credential_at(file, "env", ef_api::AccountSource::EnvFile));
    }
    if let Some(dir) = &env.gcloud_dir {
        let file = dir.join("application_default_credentials.json");
        found.extend(credential_at(
            &file,
            "gcloud",
            ef_api::AccountSource::Gcloud,
        ));
    }
    // A service account's own project comes first; a person's login gets gcloud's project.
    for credential in &mut found {
        let fallback = project.clone().or_else(|| env.project.clone());
        credential.account.default_project = credential.account.default_project.take().or(fallback);
    }
    found
}
