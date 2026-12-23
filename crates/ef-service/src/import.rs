//! Importing from a Google login: every project the account can see is asked for its Firestore
//! databases, and the ones a person picks are kept as saved connections. Names and settings
//! only: nothing here reads a document.

use crate::google::database_info;
use crate::{Service, parse_or_default};
use ef_api::{ErrorKind, ProjectScan, Response, SavedConnection, ScanState, ScannedProject};
use ef_gcp::{Failure, Google};
use ef_store::Store;
use tokio::task::JoinSet;

/// The setting key for the saved connections.
pub(crate) const SAVED_KEY: &str = "connections";
/// The most projects asked about in one scan. A bound on the loop; a longer list is reported as
/// partial.
const MAX_SCANNED: usize = 500;
/// The most database lists asked for at once. A bound on concurrent calls, not a tuned value.
const IN_FLIGHT: usize = 8;
/// The most saved connections kept. A bound on a list shown whole.
const MAX_SAVED: usize = 200;

/// What one project's database list says about it.
fn scanned(
    id: String,
    name: String,
    listed: Result<Vec<ef_gcp::Database>, ef_gcp::Error>,
) -> ScannedProject {
    let (state, databases, note) = match listed {
        Ok(databases) if databases.is_empty() => (ScanState::NoDatabases, Vec::new(), None),
        Ok(databases) => (
            ScanState::Firestore,
            databases.into_iter().map(database_info).collect(),
            None,
        ),
        Err(ef_gcp::Error::Status { failure, message }) => {
            let off = message.contains("has not been used") || message.contains("is disabled");
            let state = match failure {
                Failure::PermissionDenied if off => ScanState::ApiOff,
                Failure::PermissionDenied => ScanState::NoAccess,
                Failure::NotFound => ScanState::NoDatabases,
                _ => ScanState::Failed,
            };
            (state, Vec::new(), Some(message))
        }
        Err(other) => (ScanState::Failed, Vec::new(), Some(other.to_string())),
    };
    ScannedProject {
        id,
        name,
        state,
        databases,
        note,
    }
}

/// Ask each project for its databases, a bounded number at a time.
async fn scan(google: &Google, projects: Vec<ef_gcp::Project>) -> Vec<ScannedProject> {
    let mut waiting = projects.into_iter();
    let mut running = JoinSet::new();
    let mut out = Vec::new();
    loop {
        while running.len() < IN_FLIGHT {
            let Some(project) = waiting.next() else { break };
            let google = google.clone();
            drop(running.spawn(async move {
                let listed = google.databases(&project.id).await;
                scanned(project.id, project.name, listed)
            }));
        }
        match running.join_next().await {
            Some(Ok(project)) => out.push(project),
            // A task that panicked or was cancelled reports nothing; its project is left out.
            Some(Err(_)) => {}
            None => break,
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

fn read_saved(store: &Store) -> Vec<SavedConnection> {
    parse_or_default(store.setting(SAVED_KEY).ok().flatten())
}

fn same(a: &SavedConnection, b: &SavedConnection) -> bool {
    (&a.account, &a.project, &a.database) == (&b.account, &b.project, &b.database)
}

impl Service {
    /// Every project `account` can see, with its Firestore databases.
    pub(crate) async fn scan_projects(&self, account: String) -> Response {
        let google = match self.google(&account).await {
            Ok(google) => google,
            Err(error) => return Response::Error(error),
        };
        let found = match google.projects().await {
            Ok(found) => found,
            Err(error) => return self.google_error(&account, &error).await,
        };
        let total = found.projects.len();
        let mut projects = found.projects;
        projects.truncate(MAX_SCANNED);
        Response::ProjectScan(ProjectScan {
            partial: found.partial || total > MAX_SCANNED,
            projects: scan(&google, projects).await,
        })
    }

    /// The saved connections, for the status.
    pub(crate) fn saved_connections(store: &Store) -> Vec<SavedConnection> {
        read_saved(store)
    }

    /// Keep these connections, replacing any already kept for the same database.
    pub(crate) async fn import_connections(&self, items: Vec<SavedConnection>) -> Response {
        if items.iter().any(|item| {
            item.account.is_empty() || item.project.is_empty() || item.database.is_empty()
        }) {
            return Response::error(
                ErrorKind::Invalid,
                "A connection needs an account, a project and a database.",
            );
        }
        {
            let state = self.state.lock().await;
            let mut saved = read_saved(&state.store);
            saved.retain(|kept| !items.iter().any(|item| same(kept, item)));
            saved.extend(items);
            if saved.len() > MAX_SAVED {
                return Response::error(
                    ErrorKind::Invalid,
                    format!("At most {MAX_SAVED} connections are kept. Remove some first."),
                );
            }
            saved.sort_by(|a, b| (&a.project, &a.database).cmp(&(&b.project, &b.database)));
            let text = serde_json::to_string(&saved).unwrap_or_default();
            if let Err(error) = state.store.set_setting(SAVED_KEY, &text) {
                return Response::error(ErrorKind::Other, error.to_string());
            }
        }
        self.status().await
    }

    /// Forget one saved connection.
    pub(crate) async fn remove_connection(&self, item: &SavedConnection) -> Response {
        {
            let state = self.state.lock().await;
            let mut saved = read_saved(&state.store);
            saved.retain(|kept| !same(kept, item));
            let text = serde_json::to_string(&saved).unwrap_or_default();
            if let Err(error) = state.store.set_setting(SAVED_KEY, &text) {
                return Response::error(ErrorKind::Other, error.to_string());
            }
        }
        self.status().await
    }

    /// Record the label a saved connection was connected with, so it is not asked for again.
    pub(crate) fn label_saved(store: &Store, connected: &SavedConnection) {
        let mut saved = read_saved(store);
        let Some(kept) = saved.iter_mut().find(|kept| same(kept, connected)) else {
            return;
        };
        kept.environment = connected.environment;
        // Losing the label costs one more choice next time; it does not fail the connection.
        if let Ok(text) = serde_json::to_string(&saved) {
            drop(store.set_setting(SAVED_KEY, &text));
        }
    }
}
