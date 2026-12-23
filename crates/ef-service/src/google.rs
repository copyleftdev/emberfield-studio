//! Google Cloud accounts: credentials found on this machine, added service account keys,
//! discovery and connecting.

use crate::{
    ACCOUNTS_KEY, Live, Service, api_error, discover, gcp_api_error, gcp_error, parse_or_default,
};
use ef_api::{
    Account, AccountSource, ApiError, Connection, DatabaseInfo, DatabaseList, Edition, Environment,
    ErrorKind, Project, ProjectList, Recent, Response,
};
use ef_gcp::{Credential, DatabaseMode, Failure, Google, Target};
use serde::{Deserialize, Serialize};

/// The ID prefix of an account whose key was added in the app.
const ADDED: &str = "key:";

/// The most bytes a key file may hold. A real one is under 3 KiB; this only stops a mistaken
/// file from being read into the keychain.
const MAX_KEY_BYTES: usize = 32 * 1024;

/// An added service account, as listed in the local store. The key is not here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SavedKey {
    email: String,
    project: Option<String>,
}

fn secret_name(account: &str) -> String {
    format!("account:{account}")
}

fn refused(message: impl Into<String>) -> Response {
    Response::error(ErrorKind::Invalid, message)
}

impl Service {
    /// Every account there is a credential for: found on this machine, then added keys.
    pub(crate) fn accounts(&self, keys: &[SavedKey]) -> Vec<Account> {
        let mut accounts: Vec<Account> = discover::google_credentials(&self.env)
            .into_iter()
            .map(|found| found.account)
            .collect();
        accounts.extend(keys.iter().map(|key| Account {
            id: format!("{ADDED}{}", key.email),
            source: AccountSource::Key,
            email: Some(key.email.clone()),
            default_project: key.project.clone(),
        }));
        accounts
    }

    /// The credential behind an account ID, read fresh from where it lives.
    fn credential(&self, account: &str) -> Result<Credential, ApiError> {
        let text = if account.starts_with(ADDED) {
            match self.secrets.get(&secret_name(account)) {
                Ok(Some(text)) => text,
                Ok(None) => {
                    return Err(api_error(
                        ErrorKind::Unauthenticated,
                        "This service account's key is no longer in the keychain. Add the key again.",
                    ));
                }
                Err(message) => return Err(api_error(ErrorKind::Other, message)),
            }
        } else {
            let found = discover::google_credentials(&self.env)
                .into_iter()
                .find(|found| found.account.id == account)
                .ok_or_else(|| {
                    api_error(
                        ErrorKind::Unauthenticated,
                        "No credential was found for this account. Run \
                         `gcloud auth application-default login`, or add a service account key.",
                    )
                })?;
            std::fs::read_to_string(&found.file)
                .map_err(|e| api_error(ErrorKind::Other, e.to_string()))?
        };
        Credential::from_json(&text).map_err(|error| gcp_api_error(&error))
    }

    /// The handle for an account, made once and reused so its token is too.
    pub(crate) async fn google(&self, account: &str) -> Result<Google, ApiError> {
        if let Some(google) = self.state.lock().await.google.get(account) {
            return Ok(google.clone());
        }
        let credential = self.credential(account)?;
        let google = Google::new(self.env.endpoints.clone(), credential, self.env.clock)
            .map_err(|error| gcp_api_error(&error))?;
        let mut state = self.state.lock().await;
        drop(state.google.insert(account.to_owned(), google.clone()));
        Ok(google)
    }

    /// Answer with an error, and forget the handle if the credential behind it stopped working:
    /// the next request reads the credential again, so a fresh `gcloud` login is picked up.
    pub(crate) async fn google_error(&self, account: &str, error: &ef_gcp::Error) -> Response {
        let stale = matches!(
            error,
            ef_gcp::Error::Status {
                failure: Failure::Unauthenticated,
                ..
            }
        );
        if stale {
            drop(self.state.lock().await.google.remove(account));
        }
        gcp_error(error)
    }

    pub(crate) async fn list_projects(&self, account: String) -> Response {
        let google = match self.google(&account).await {
            Ok(google) => google,
            Err(error) => return Response::Error(error),
        };
        match google.projects().await {
            Ok(found) => Response::Projects(ProjectList {
                account,
                projects: found
                    .projects
                    .into_iter()
                    .map(|p| Project {
                        id: p.id,
                        name: p.name,
                    })
                    .collect(),
                partial: found.partial,
            }),
            Err(error) => self.google_error(&account, &error).await,
        }
    }

    pub(crate) async fn list_databases(&self, account: String, project: String) -> Response {
        let project = project.trim().to_owned();
        if !is_project_id(&project) {
            return refused("This is not a project ID.");
        }
        let google = match self.google(&account).await {
            Ok(google) => google,
            Err(error) => return Response::Error(error),
        };
        match google.databases(&project).await {
            Ok(databases) => Response::Databases(DatabaseList {
                project,
                databases: databases.into_iter().map(database_info).collect(),
            }),
            Err(error) => self.google_error(&account, &error).await,
        }
    }

    pub(crate) async fn connect_google(
        &self,
        account: String,
        project: String,
        database: String,
        environment: Environment,
    ) -> Response {
        let target = Target {
            project: project.trim().to_owned(),
            database: database.trim().to_owned(),
        };
        if !is_project_id(&target.project) || target.database.is_empty() {
            return refused("A project ID and a database ID are needed.");
        }
        if environment == Environment::Emulator {
            return refused("A Google Cloud database cannot be labelled as an emulator.");
        }
        let google = match self.google(&account).await {
            Ok(google) => google,
            Err(error) => return Response::Error(error),
        };
        let edition = match self.check_database(&google, &target).await {
            Ok(edition) => edition,
            Err(error) => return Response::Error(error),
        };
        let mut client = match google.connect(target.clone()).await {
            Ok(client) => client,
            Err(error) => return gcp_error(&error),
        };
        // Prove the account can list this database's collections before calling it connected.
        if let Err(error) = client.list_collection_ids(None, None).await {
            return self.google_error(&account, &error).await;
        }
        let endpoint = self.env.endpoints.firestore.clone();
        let connection = Connection {
            project: target.project,
            database: target.database,
            environment,
            read_only: true,
            endpoint: endpoint
                .split_once("://")
                .map_or(endpoint.clone(), |(_, host)| host.to_owned()),
            account: Some(account.clone()),
            edition,
        };
        {
            let mut state = self.state.lock().await;
            let entry = Recent {
                account: Some(account),
                host: None,
                project: connection.project.clone(),
                database: connection.database.clone(),
                environment,
            };
            let connected = ef_api::SavedConnection {
                account: entry.account.clone().unwrap_or_default(),
                project: entry.project.clone(),
                project_name: String::new(),
                database: entry.database.clone(),
                environment: Some(environment),
            };
            Self::label_saved(&state.store, &connected);
            Self::remember(&state.store, entry);
            state.live = Some(Live {
                client,
                connection,
                watch: None,
            });
        }
        self.status().await
    }

    /// Look the database up before connecting: its edition is shown, and a Datastore-mode or
    /// missing database gets a plain answer instead of a confusing one later. An account that may
    /// not list databases can still connect; the edition is then unknown.
    async fn check_database(
        &self,
        google: &Google,
        target: &Target,
    ) -> Result<Option<Edition>, ApiError> {
        let databases = match google.databases(&target.project).await {
            Ok(databases) => databases,
            Err(ef_gcp::Error::Status {
                failure: Failure::PermissionDenied,
                ..
            }) => return Ok(None),
            Err(error) => return Err(gcp_api_error(&error)),
        };
        let Some(found) = databases.iter().find(|d| d.id == target.database) else {
            let names: Vec<&str> = databases.iter().map(|d| d.id.as_str()).collect();
            return Err(api_error(
                ErrorKind::NotFound,
                format!(
                    "Project {} has no database named {}. It has: {}.",
                    target.project,
                    target.database,
                    if names.is_empty() {
                        "none".to_owned()
                    } else {
                        names.join(", ")
                    }
                ),
            ));
        };
        if found.mode != DatabaseMode::Native {
            return Err(api_error(
                ErrorKind::Invalid,
                format!(
                    "{} is a Datastore-mode database. Emberfield works with Firestore native mode.",
                    target.database
                ),
            ));
        }
        Ok(database_info(found.clone()).edition)
    }

    /// Add a service account from the text of its key file: check it, move the key into the
    /// secret store, and list the account. Nothing is asked of the network.
    pub(crate) async fn add_key(&self, json: &str) -> Response {
        if json.len() > MAX_KEY_BYTES {
            return refused("This file is too large to be a service account key.");
        }
        let key = match Credential::from_json(json) {
            Ok(Credential::ServiceAccount(key)) => key,
            Ok(Credential::User(_)) => {
                return refused(
                    "This is a gcloud login, not a service account key. gcloud logins on this \
                     computer are found by themselves.",
                );
            }
            Err(error) => return gcp_error(&error),
        };
        let account = format!("{ADDED}{}", key.client_email);
        if let Err(message) = self.secrets.set(&secret_name(&account), json) {
            return Response::error(ErrorKind::Other, message);
        }
        {
            let mut state = self.state.lock().await;
            let mut keys: Vec<SavedKey> =
                parse_or_default(state.store.setting(ACCOUNTS_KEY).ok().flatten());
            keys.retain(|other| other.email != key.client_email);
            keys.push(SavedKey {
                email: key.client_email,
                project: key.project_id,
            });
            let text = serde_json::to_string(&keys).unwrap_or_default();
            if let Err(error) = state.store.set_setting(ACCOUNTS_KEY, &text) {
                return crate::store_error(&error);
            }
            // A handle made from an older key for this account is replaced on next use.
            drop(state.google.remove(&account));
        }
        self.status().await
    }

    pub(crate) async fn remove_account(&self, account: String) -> Response {
        let Some(email) = account.strip_prefix(ADDED) else {
            return refused(
                "This credential belongs to gcloud. Remove it with \
                 `gcloud auth application-default revoke`.",
            );
        };
        if let Err(message) = self.secrets.delete(&secret_name(&account)) {
            return Response::error(ErrorKind::Other, message);
        }
        {
            let mut state = self.state.lock().await;
            let mut keys: Vec<SavedKey> =
                parse_or_default(state.store.setting(ACCOUNTS_KEY).ok().flatten());
            keys.retain(|other| other.email != email);
            let text = serde_json::to_string(&keys).unwrap_or_default();
            if let Err(error) = state.store.set_setting(ACCOUNTS_KEY, &text) {
                return crate::store_error(&error);
            }
            drop(state.google.remove(&account));
            let live_here = state
                .live
                .as_ref()
                .is_some_and(|live| live.connection.account.as_deref() == Some(account.as_str()));
            if live_here {
                state.live = None;
            }
        }
        self.status().await
    }
}

/// A project ID is 6 to 30 lowercase letters, digits and hyphens [P: Resource Manager, "Creating
/// and managing projects"]; older ones may hold a domain prefix with a colon and dots. This only
/// keeps path characters out of a URL: the server decides what exists.
fn is_project_id(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | ':' | '_'))
}

pub(crate) fn database_info(database: ef_gcp::Database) -> DatabaseInfo {
    let (native, mode) = match database.mode {
        DatabaseMode::Native => (true, "Native mode".to_owned()),
        DatabaseMode::DatastoreMode => (false, "Datastore mode".to_owned()),
        DatabaseMode::Other(other) => (false, other),
    };
    DatabaseInfo {
        id: database.id,
        native,
        mode,
        edition: match database.edition {
            ef_gcp::Edition::Standard => Some(Edition::Standard),
            ef_gcp::Edition::Enterprise => Some(Edition::Enterprise),
            ef_gcp::Edition::Unknown => None,
        },
        location: database.location,
    }
}
