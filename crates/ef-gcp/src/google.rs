//! A Google account, a person's or a service account's: what it can see, and connections made with it.
//!
//! Discovery is two REST calls: the projects the account can see (Resource Manager) and the
//! Firestore databases in one project (the Firestore admin API). Both return names and settings
//! only, never document data.

use crate::auth::{Clock, Credential, Endpoints, TokenSource};
use crate::{Client, Error, Failure, Target};
use std::sync::Arc;
use tokio::time::Duration;

/// A project the account can see.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Project {
    /// The project ID, as used in resource names.
    pub id: String,
    /// The display name.
    pub name: String,
}

/// What kind of database this is. Emberfield works with Firestore's native mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DatabaseMode {
    /// Firestore native mode.
    Native,
    /// Firestore in Datastore mode: entities, not documents.
    DatastoreMode,
    /// A mode this build does not know, verbatim.
    Other(String),
}

/// The edition, which decides limits, index behaviour and billing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edition {
    /// Standard edition.
    Standard,
    /// Enterprise edition.
    Enterprise,
    /// The server did not say, or said something this build does not know.
    Unknown,
}

/// A Firestore database in a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Database {
    /// The database ID; the default one is `(default)`.
    pub id: String,
    /// Native or Datastore mode.
    pub mode: DatabaseMode,
    /// The edition.
    pub edition: Edition,
    /// The location ID, such as `nam5` or `europe-west1`.
    pub location: String,
}

/// One field of a composite index and how it is indexed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexField {
    /// The field path, as Firestore writes it.
    pub path: String,
    /// `ASCENDING`, `DESCENDING`, `CONTAINS` or `VECTOR`, verbatim from the server.
    pub mode: String,
}

/// A composite index of a database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Index {
    /// The collection ID it covers.
    pub collection: String,
    /// `COLLECTION` or `COLLECTION_GROUP`, verbatim.
    pub scope: String,
    /// `READY`, `CREATING` or `NEEDS_REPAIR`, verbatim.
    pub state: String,
    /// Its fields, in index order.
    pub fields: Vec<IndexField>,
}

/// The indexes of a database, and whether the list was cut short.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Indexes {
    /// The indexes, by collection.
    pub indexes: Vec<Index>,
    /// More pages existed than this build follows.
    pub partial: bool,
}

fn index_from(json: &serde_json::Value) -> Option<Index> {
    let text = |value: &serde_json::Value, name: &str| {
        value
            .get(name)
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .to_owned()
    };
    // projects/{p}/databases/{d}/collectionGroups/{collection}/indexes/{id}
    let name = text(json, "name");
    let collection = name.rsplit('/').nth(2).filter(|c| !c.is_empty())?;
    let listed = json.get("fields").and_then(serde_json::Value::as_array);
    let fields = listed
        .into_iter()
        .flatten()
        .map(|field| IndexField {
            path: text(field, "fieldPath"),
            mode: if field.get("vectorConfig").is_some() {
                "VECTOR".to_owned()
            } else if field.get("arrayConfig").is_some() {
                text(field, "arrayConfig")
            } else {
                text(field, "order")
            },
        })
        .collect();
    Some(Index {
        collection: collection.to_owned(),
        scope: text(json, "queryScope"),
        state: text(json, "state"),
        fields,
    })
}

/// The most pages followed when listing projects. A bound on the loop, not a tuning value: an
/// account that sees more is told the list is partial.
const MAX_PAGES: usize = 64;

/// How long a discovery call gets. A bound on how long onboarding can stall.
const DISCOVERY_TIMEOUT: Duration = Duration::from_secs(20);

/// The projects found, and whether the list stopped early.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Projects {
    /// The projects, by ID.
    pub projects: Vec<Project>,
    /// Whether more exist than were listed.
    pub partial: bool,
}

/// A signed-in account.
#[derive(Debug, Clone)]
pub struct Google {
    http: reqwest::Client,
    endpoints: Endpoints,
    tokens: Arc<TokenSource>,
}

impl Google {
    /// An account from its credential.
    ///
    /// Calls carry `x-goog-user-project` only when the credential itself names a quota project.
    /// [M] 2026-12-22, a gcloud credential with none: the project list, the database list and
    /// gRPC all answered without the header, and the project list was refused (403, needs
    /// `serviceusage.services.use`) when gcloud's configured project was sent as a stand-in.
    ///
    /// # Errors
    /// The HTTP client could not be built.
    pub fn new(endpoints: Endpoints, credential: Credential, clock: Clock) -> Result<Self, Error> {
        let http = reqwest::Client::builder()
            .build()
            .map_err(|e| Error::Connect(e.to_string()))?;
        let tokens = Arc::new(TokenSource::new(
            http.clone(),
            &endpoints,
            credential,
            clock,
        ));
        Ok(Self {
            http,
            endpoints,
            tokens,
        })
    }

    /// The email address requests are made as, when the credential records it.
    #[must_use]
    pub fn account(&self) -> Option<&str> {
        self.tokens.credential().email()
    }

    fn quota_project(&self) -> Option<&str> {
        self.tokens.credential().quota_project()
    }

    async fn get(&self, url: &str, query: &[(&str, &str)]) -> Result<serde_json::Value, Error> {
        let token = self.tokens.token().await?;
        let mut request = self
            .http
            .get(url)
            .timeout(DISCOVERY_TIMEOUT)
            .query(query)
            .bearer_auth(token);
        if let Some(project) = self.quota_project() {
            request = request.header("x-goog-user-project", project);
        }
        let reply = request
            .send()
            .await
            .map_err(|e| Error::Connect(e.to_string()))?;
        let status = reply.status();
        let json: serde_json::Value = reply
            .json()
            .await
            .map_err(|e| Error::Connect(format!("the answer was not JSON: {e}")))?;
        if status.is_success() {
            return Ok(json);
        }
        let message = json
            .pointer("/error/message")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("no detail given")
            .to_owned();
        let failure = match status.as_u16() {
            401 => Failure::Unauthenticated,
            403 => Failure::PermissionDenied,
            404 => Failure::NotFound,
            400 => Failure::InvalidArgument,
            429 => Failure::ResourceExhausted,
            500..=599 => Failure::Unavailable,
            _ => Failure::Other,
        };
        Err(Error::Status { failure, message })
    }

    /// The active projects this account can see, by ID.
    ///
    /// # Errors
    /// Google refused or could not be reached.
    pub async fn projects(&self) -> Result<Projects, Error> {
        let url = format!("{}/v3/projects:search", self.endpoints.resource_manager);
        let mut projects = Vec::new();
        let mut token = String::new();
        let mut partial = true;
        for _page in 0..MAX_PAGES {
            let mut query = vec![("query", "state:ACTIVE")];
            if !token.is_empty() {
                query.push(("pageToken", token.as_str()));
            }
            let json = self.get(&url, &query).await?;
            let listed = json.get("projects").and_then(serde_json::Value::as_array);
            for project in listed.into_iter().flatten() {
                let text = |name: &str| {
                    project
                        .get(name)
                        .and_then(serde_json::Value::as_str)
                        .unwrap_or_default()
                        .to_owned()
                };
                if !text("projectId").is_empty() {
                    projects.push(Project {
                        id: text("projectId"),
                        name: text("displayName"),
                    });
                }
            }
            token = json
                .get("nextPageToken")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            if token.is_empty() {
                partial = false;
                break;
            }
        }
        projects.sort();
        Ok(Projects { projects, partial })
    }

    /// The Firestore databases in `project`, the default one first.
    ///
    /// # Errors
    /// Google refused or could not be reached. A project with no Firestore is not an error: the
    /// list is empty.
    pub async fn databases(&self, project: &str) -> Result<Vec<Database>, Error> {
        let url = format!(
            "{}/v1/projects/{project}/databases",
            self.endpoints.firestore_admin
        );
        let json = self.get(&url, &[]).await?;
        let listed = json.get("databases").and_then(serde_json::Value::as_array);
        let mut databases = Vec::new();
        for database in listed.into_iter().flatten() {
            let text = |name: &str| {
                database
                    .get(name)
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
            };
            let Some(id) = text("name").rsplit('/').next().filter(|id| !id.is_empty()) else {
                continue;
            };
            databases.push(Database {
                id: id.to_owned(),
                mode: match text("type") {
                    "FIRESTORE_NATIVE" => DatabaseMode::Native,
                    "DATASTORE_MODE" => DatabaseMode::DatastoreMode,
                    other => DatabaseMode::Other(other.to_owned()),
                },
                edition: match text("databaseEdition") {
                    "STANDARD" => Edition::Standard,
                    "ENTERPRISE" => Edition::Enterprise,
                    _ => Edition::Unknown,
                },
                location: text("locationId").to_owned(),
            });
        }
        databases.sort_by(|a, b| (a.id != "(default)", &a.id).cmp(&(b.id != "(default)", &b.id)));
        Ok(databases)
    }

    /// The composite indexes of one database: definitions and states, never data.
    ///
    /// # Errors
    /// Google refused or could not be reached.
    pub async fn indexes(&self, target: &Target) -> Result<Indexes, Error> {
        let url = format!(
            "{}/v1/projects/{}/databases/{}/collectionGroups/-/indexes",
            self.endpoints.firestore_admin, target.project, target.database
        );
        let mut indexes = Vec::new();
        let mut token = String::new();
        let mut partial = true;
        for _ in 0..MAX_PAGES {
            let query: &[(&str, &str)] = if token.is_empty() {
                &[]
            } else {
                &[("pageToken", token.as_str())]
            };
            let json = self.get(&url, query).await?;
            let listed = json.get("indexes").and_then(serde_json::Value::as_array);
            indexes.extend(listed.into_iter().flatten().filter_map(index_from));
            match json
                .get("nextPageToken")
                .and_then(serde_json::Value::as_str)
            {
                Some(next) if !next.is_empty() => token = next.to_owned(),
                _ => {
                    partial = false;
                    break;
                }
            }
        }
        indexes.sort_by(|a, b| (&a.collection, &a.scope).cmp(&(&b.collection, &b.scope)));
        Ok(Indexes { indexes, partial })
    }

    /// Open a connection to one database as this account.
    ///
    /// # Errors
    /// The endpoint is not an address, or nothing answers there.
    pub async fn connect(&self, target: Target) -> Result<Client, Error> {
        Client::google(&self.endpoints.firestore, target, Arc::clone(&self.tokens)).await
    }
}
