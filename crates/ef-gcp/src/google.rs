//! A Google account, a person's or a service account's: what it can see, and connections made with it.
//!
//! Discovery goes through Google's own typed gRPC clients: the projects the account can see
//! (Resource Manager `SearchProjects`), the Firestore databases in one project and a database's
//! indexes (the Firestore admin service). All return names and settings only, never document
//! data.

use crate::auth::{Clock, Credential, Endpoints, TokenSource};
use crate::client::{channel_to, header};
use crate::{Client, Error, Target};
use gcloud_sdk::google::cloud::resourcemanager::v3::{
    self as resourcemanager, projects_client::ProjectsClient,
};
use gcloud_sdk::google::firestore::admin::v1::{
    self as admin, firestore_admin_client::FirestoreAdminClient,
};
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio::time::Duration;
use tonic::transport::Channel;

/// The IAM permissions the app asks about, in the order it shows them: what it takes to read,
/// to write, and to see the databases and indexes.
pub const PERMISSIONS: [&str; 8] = [
    "datastore.entities.get",
    "datastore.entities.list",
    "datastore.entities.create",
    "datastore.entities.update",
    "datastore.entities.delete",
    "datastore.indexes.list",
    "datastore.databases.list",
    "datastore.databases.get",
];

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
    /// For a vector field, how many dimensions the index was built for.
    pub dimension: Option<u32>,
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

fn index_from(index: admin::Index) -> Option<Index> {
    use admin::index::index_field::{ArrayConfig, Order, ValueMode};
    // projects/{p}/databases/{d}/collectionGroups/{collection}/indexes/{id}
    let collection = index
        .name
        .rsplit('/')
        .nth(2)
        .filter(|c| !c.is_empty())?
        .to_owned();
    let fields = index
        .fields
        .iter()
        .map(|field| IndexField {
            path: field.field_path.clone(),
            dimension: match &field.value_mode {
                Some(ValueMode::VectorConfig(config)) => u32::try_from(config.dimension).ok(),
                _ => None,
            },
            mode: match &field.value_mode {
                Some(ValueMode::Order(order)) => Order::try_from(*order)
                    .map_or("ORDER_UNSPECIFIED", |order| order.as_str_name())
                    .to_owned(),
                Some(ValueMode::ArrayConfig(config)) => ArrayConfig::try_from(*config)
                    .map_or("ARRAY_CONFIG_UNSPECIFIED", |config| config.as_str_name())
                    .to_owned(),
                Some(ValueMode::VectorConfig(_)) => "VECTOR".to_owned(),
                Some(ValueMode::SearchConfig(_)) => "SEARCH".to_owned(),
                None => String::new(),
            },
        })
        .collect();
    Some(Index {
        collection,
        scope: index.query_scope().as_str_name().to_owned(),
        state: index.state().as_str_name().to_owned(),
        fields,
    })
}

fn database_from(database: &admin::Database) -> Option<Database> {
    use admin::database::{DatabaseEdition, DatabaseType};
    let id = database
        .name
        .rsplit('/')
        .next()
        .filter(|id| !id.is_empty())?;
    Some(Database {
        id: id.to_owned(),
        mode: match DatabaseType::try_from(database.r#type) {
            Ok(DatabaseType::FirestoreNative) => DatabaseMode::Native,
            Ok(DatabaseType::DatastoreMode) => DatabaseMode::DatastoreMode,
            Ok(other) => DatabaseMode::Other(other.as_str_name().to_owned()),
            Err(_) => DatabaseMode::Other(format!("type {}", database.r#type)),
        },
        edition: match DatabaseEdition::try_from(database.database_edition) {
            Ok(DatabaseEdition::Standard) => Edition::Standard,
            Ok(DatabaseEdition::Enterprise) => Edition::Enterprise,
            _ => Edition::Unknown,
        },
        location: database.location_id.clone(),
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
    endpoints: Endpoints,
    tokens: Arc<TokenSource>,
    /// The channel to Resource Manager, opened on first use.
    resource: Arc<Mutex<Option<Channel>>>,
    /// The channel to the Firestore admin service, opened on first use.
    admin: Arc<Mutex<Option<Channel>>>,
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
            endpoints,
            tokens,
            resource: Arc::default(),
            admin: Arc::default(),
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

    /// The channel kept in `slot`, opened to `endpoint` on first use.
    async fn channel(slot: &Mutex<Option<Channel>>, endpoint: &str) -> Result<Channel, Error> {
        let mut kept = slot.lock().await;
        if let Some(channel) = kept.as_ref() {
            return Ok(channel.clone());
        }
        let channel = channel_to(endpoint).await?;
        *kept = Some(channel.clone());
        Ok(channel)
    }

    /// A discovery request: who is asking, the quota project if the credential names one, the
    /// routing header Google's front end reads, and a time limit.
    async fn request<T>(
        &self,
        message: T,
        routing: Option<&str>,
    ) -> Result<tonic::Request<T>, Error> {
        let mut request = tonic::Request::new(message);
        request.set_timeout(DISCOVERY_TIMEOUT);
        let token = self.tokens.token().await?;
        let metadata = request.metadata_mut();
        drop(metadata.insert("authorization", header(&format!("Bearer {token}"))?));
        if let Some(project) = self.quota_project() {
            drop(metadata.insert("x-goog-user-project", header(project)?));
        }
        if let Some(parent) = routing {
            let value = format!("parent={}", parent.replace('/', "%2F"));
            drop(metadata.insert("x-goog-request-params", header(&value)?));
        }
        Ok(request)
    }

    /// The active projects this account can see, by ID (Resource Manager `SearchProjects`).
    ///
    /// # Errors
    /// Google refused or could not be reached.
    pub async fn projects(&self) -> Result<Projects, Error> {
        let channel = Self::channel(&self.resource, &self.endpoints.resource_manager).await?;
        let mut client = ProjectsClient::new(channel);
        let mut projects = Vec::new();
        let mut page_token = String::new();
        let mut partial = true;
        for _page in 0..MAX_PAGES {
            let message = resourcemanager::SearchProjectsRequest {
                query: "state:ACTIVE".to_owned(),
                page_token,
                page_size: 0,
            };
            let page = client
                .search_projects(self.request(message, None).await?)
                .await?
                .into_inner();
            projects.extend(
                page.projects
                    .into_iter()
                    .filter(|project| !project.project_id.is_empty())
                    .map(|project| Project {
                        id: project.project_id,
                        name: project.display_name,
                    }),
            );
            page_token = page.next_page_token;
            if page_token.is_empty() {
                partial = false;
                break;
            }
        }
        projects.sort();
        Ok(Projects { projects, partial })
    }

    /// Which of [`PERMISSIONS`] this account holds on `project` (Resource Manager
    /// `TestIamPermissions`). The answer is about the project: it does not see a condition that
    /// narrows a grant to one database, nor security rules, which do not bind this kind of
    /// credential at all.
    ///
    /// # Errors
    /// Google refused or could not be reached.
    pub async fn access(&self, project: &str) -> Result<Vec<String>, Error> {
        let channel = Self::channel(&self.resource, &self.endpoints.resource_manager).await?;
        let message = gcloud_sdk::google::iam::v1::TestIamPermissionsRequest {
            resource: format!("projects/{project}"),
            permissions: PERMISSIONS.iter().map(|name| (*name).to_owned()).collect(),
        };
        let answer = ProjectsClient::new(channel)
            .test_iam_permissions(self.request(message, None).await?)
            .await?
            .into_inner();
        Ok(answer.permissions)
    }

    /// The Firestore databases in `project`, the default one first (Firestore admin
    /// `ListDatabases`).
    ///
    /// # Errors
    /// Google refused or could not be reached. A project with no Firestore is not an error: the
    /// list is empty.
    pub async fn databases(&self, project: &str) -> Result<Vec<Database>, Error> {
        let channel = Self::channel(&self.admin, &self.endpoints.firestore_admin).await?;
        let parent = format!("projects/{project}");
        let message = admin::ListDatabasesRequest {
            parent: parent.clone(),
            show_deleted: false,
        };
        let listed = FirestoreAdminClient::new(channel)
            .list_databases(self.request(message, Some(&parent)).await?)
            .await?
            .into_inner();
        let mut databases: Vec<Database> =
            listed.databases.iter().filter_map(database_from).collect();
        databases.sort_by(|a, b| (a.id != "(default)", &a.id).cmp(&(b.id != "(default)", &b.id)));
        Ok(databases)
    }

    /// The composite indexes of one database: definitions and states, never data (Firestore
    /// admin `ListIndexes` over every collection group).
    ///
    /// # Errors
    /// Google refused or could not be reached.
    pub async fn indexes(&self, target: &Target) -> Result<Indexes, Error> {
        let channel = Self::channel(&self.admin, &self.endpoints.firestore_admin).await?;
        let mut client = FirestoreAdminClient::new(channel);
        let parent = format!(
            "projects/{}/databases/{}/collectionGroups/-",
            target.project, target.database
        );
        let mut indexes = Vec::new();
        let mut page_token = String::new();
        let mut partial = true;
        for _ in 0..MAX_PAGES {
            let message = admin::ListIndexesRequest {
                parent: parent.clone(),
                filter: String::new(),
                page_size: 0,
                page_token,
            };
            let page = client
                .list_indexes(self.request(message, Some(&parent)).await?)
                .await?
                .into_inner();
            indexes.extend(page.indexes.into_iter().filter_map(index_from));
            page_token = page.next_page_token;
            if page_token.is_empty() {
                partial = false;
                break;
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
