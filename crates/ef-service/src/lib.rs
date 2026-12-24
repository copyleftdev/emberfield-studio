//! The service behind the UI: it owns the connection and the store, and answers `ef-api` requests.
//!
//! The desktop shell is a thin wrapper around [`Service::handle_json`]. Every request is checked
//! here again, whatever the UI believed: the UI is not trusted to enforce anything.

#![forbid(unsafe_code)]

pub mod discover;
mod document;
mod google;
mod import;
mod local;
pub mod secrets;
mod tree;
mod watch;
mod workspace;

use ef_api::{
    ApiError, Collections, Connection, Document, Edition, Engine, Environment, ErrorKind, Page,
    Prefs, Recent, Request, Response, Status,
};
use ef_gcp::{Client, Endpoints, Failure, Target};
use ef_store::Store;
use secrets::{MemorySecrets, SecretStore};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;

/// What the shell read from its surroundings at start-up, passed in so this crate reads nothing.
#[derive(Debug, Clone, Default)]
pub struct Env {
    /// `FIRESTORE_EMULATOR_HOST`, if set.
    pub emulator_host: Option<String>,
    /// `GOOGLE_CLOUD_PROJECT` or `GCLOUD_PROJECT`, if set.
    pub project: Option<String>,
    /// The temporary directory, where the Firebase CLI leaves its hub files.
    pub temp_dir: PathBuf,
    /// gcloud's configuration directory, where its application-default credentials live.
    pub gcloud_dir: Option<PathBuf>,
    /// The file `GOOGLE_APPLICATION_CREDENTIALS` names, if set.
    pub adc_file: Option<PathBuf>,
    /// Google's endpoints. Only tests change them.
    pub endpoints: Endpoints,
    /// The clock, for service account assertions. The default is a stopped test clock.
    pub clock: ef_gcp::Clock,
}

impl Env {
    /// Read the surroundings of this process. The one place the workspace reads the environment;
    /// a shell calls it once at start-up.
    #[must_use]
    #[allow(
        clippy::disallowed_methods,
        reason = "the one marked place that reads the environment"
    )]
    pub fn from_process() -> Self {
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        // Where gcloud keeps its files: CLOUDSDK_CONFIG if set, else %APPDATA%\gcloud on Windows
        // and ~/.config/gcloud elsewhere.
        let gcloud_dir = var("CLOUDSDK_CONFIG").map(PathBuf::from).or_else(|| {
            if cfg!(windows) {
                var("APPDATA").map(|dir| PathBuf::from(dir).join("gcloud"))
            } else {
                var("HOME").map(|dir| PathBuf::from(dir).join(".config").join("gcloud"))
            }
        });
        Self {
            emulator_host: var("FIRESTORE_EMULATOR_HOST"),
            project: var("GOOGLE_CLOUD_PROJECT").or_else(|| var("GCLOUD_PROJECT")),
            temp_dir: std::env::temp_dir(),
            gcloud_dir,
            adc_file: var("GOOGLE_APPLICATION_CREDENTIALS").map(PathBuf::from),
            endpoints: Endpoints::default(),
            clock: ef_gcp::Clock(|| {
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |since| since.as_secs())
            }),
        }
    }
}

/// The setting key for [`Prefs`].
const PREFS_KEY: &str = "prefs";
/// The setting key for the recent connections.
pub(crate) const RECENT_KEY: &str = "recent";
/// The setting key for the list of added service accounts (email and project). The keys themselves
/// are in the secret store.
const ACCOUNTS_KEY: &str = "accounts";

/// The most recent connections kept. A bound on a list the onboarding screen shows whole.
const MAX_RECENT: usize = 8;

struct Live {
    client: Client,
    connection: Connection,
    /// The query being watched for live updates, if one is.
    watch: Option<watch::Watch>,
}

struct State {
    store: Store,
    live: Option<Live>,
    /// Account handles by account ID, so a token is fetched once and reused.
    google: BTreeMap<String, ef_gcp::Google>,
}

/// The service.
pub struct Service {
    state: Arc<Mutex<State>>,
    env: Arc<Env>,
    secrets: Arc<dyn SecretStore>,
}

impl core::fmt::Debug for Service {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Service")
            .field("env", &self.env)
            .finish_non_exhaustive()
    }
}

/// A saved setting as a value; a missing or unreadable one is the default.
pub(crate) fn parse_or_default<T: serde::de::DeserializeOwned + Default>(
    saved: Option<String>,
) -> T {
    saved
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn api_error(kind: ErrorKind, message: impl Into<String>) -> ApiError {
    ApiError {
        kind,
        message: message.into(),
    }
}

pub(crate) fn store_error(error: &ef_store::StoreError) -> Response {
    Response::error(ErrorKind::Other, error.to_string())
}

/// Where a later page of a pipeline run starts: pages of a pipeline are counted, not continued
/// from a document. `None` when the count does not fit.
fn pipeline_skip(pages_before: u32, default_limit: i32) -> Option<i32> {
    i32::try_from(pages_before)
        .ok()
        .and_then(|pages| pages.checked_mul(default_limit))
}

fn query_answer(sql: String, engine: Engine, run: ef_gcp::QueryRun, target: &Target) -> Response {
    Response::Query(ef_api::QueryResult {
        sql,
        engine,
        documents: run
            .documents
            .into_iter()
            .map(|document| wire_document(target, document))
            .collect(),
        aggregates: run.aggregates.as_ref().map(ef_value::encode_fields),
        limit: run.limit,
        read_time: run.read_time.map(|t| t.to_string()),
        stats: run.stats.map(|stats| ef_api::QueryStats {
            read_operations: stats.read_operations,
            results_returned: stats.results_returned,
            execution_micros: stats.execution_micros,
            indexes_used: stats.indexes_used,
        }),
    })
}

fn gcp_error(error: &ef_gcp::Error) -> Response {
    Response::Error(gcp_api_error(error))
}

/// The first call to an address given as an emulator failed. A failure with no kind of its own
/// (a protocol error, a status with no text) means the address answered but not as a Firestore
/// emulator would for this project and database: say that, with the detail if there is one.
fn not_an_emulator(error: &ef_gcp::Error) -> Response {
    let mut api = gcp_api_error(error);
    if api.kind == ErrorKind::Other {
        // A status with no kind prints as `Other: <text>`; the text may be empty.
        let text = api.message.trim();
        let detail = text
            .strip_prefix("Other:")
            .unwrap_or(text)
            .trim()
            .to_owned();
        api.message = if detail.is_empty() {
            "The address answered, but not as a Firestore emulator does for this project and \
             database. Check the project ID, the database ID and the port."
                .to_owned()
        } else {
            format!(
                "The address answered, but not as a Firestore emulator does for this project \
                 and database ({detail}). Check the project ID, the database ID and the port."
            )
        };
    }
    Response::Error(api)
}

fn gcp_api_error(error: &ef_gcp::Error) -> ApiError {
    let kind = match error {
        ef_gcp::Error::Endpoint(_) | ef_gcp::Error::Unsupported(_) => ErrorKind::Invalid,
        ef_gcp::Error::Connect(_) => ErrorKind::Unreachable,
        ef_gcp::Error::Convert(_) => ErrorKind::Other,
        ef_gcp::Error::Credential(_) => ErrorKind::Unauthenticated,
        ef_gcp::Error::Status { failure, .. } => match failure {
            Failure::PermissionDenied => ErrorKind::PermissionDenied,
            Failure::Unauthenticated => ErrorKind::Unauthenticated,
            Failure::NotFound => ErrorKind::NotFound,
            Failure::FailedPrecondition if ef_core::index::is_required(&error.to_string()) => {
                ErrorKind::IndexRequired
            }
            Failure::InvalidArgument | Failure::FailedPrecondition => ErrorKind::Invalid,
            // This client cancels nothing itself: a cancelled call is one its deadline ended.
            Failure::Unavailable | Failure::DeadlineExceeded | Failure::Cancelled => {
                ErrorKind::Unreachable
            }
            _ => ErrorKind::Other,
        },
    };
    let message = match kind {
        ErrorKind::Unreachable => format!("The database endpoint did not answer ({error})."),
        _ => error.to_string(),
    };
    ApiError { kind, message }
}

/// A document as the interface receives it: its path below the root and its fields in wire form.
pub(crate) fn wire_document(target: &Target, document: ef_gcp::Document) -> Document {
    Document {
        path: target
            .relative(&document.name)
            .unwrap_or(&document.name)
            .to_owned(),
        fields: ef_value::encode_fields(&document.fields),
        create_time: document.create_time.map(|t| t.to_string()),
        update_time: document.update_time.map(|t| t.to_string()),
    }
}

/// A document the interface sent back, as the client takes it.
fn typed_document(target: &Target, document: Document) -> Result<ef_gcp::Document, String> {
    Ok(ef_gcp::Document {
        name: target.resource(document.path.trim_matches('/')),
        fields: ef_value::decode_fields(document.fields).map_err(|e| e.to_string())?,
        create_time: None,
        update_time: None,
    })
}

/// A collection path has an odd number of non-empty segments: `orders`, `orders/ord_1/items`.
fn is_collection_path(path: &str) -> bool {
    let mut segments = 0_usize;
    for segment in path.split('/') {
        if segment.is_empty() {
            return false;
        }
        segments += 1;
    }
    segments % 2 == 1
}

/// A document path has an even, non-zero number of non-empty segments.
fn is_document_path(path: &str) -> bool {
    !path.is_empty() && !is_collection_path(path) && path.split('/').all(|s| !s.is_empty())
}

impl Service {
    /// A service over `store`, with nothing connected, keeping secrets in memory.
    #[must_use]
    pub fn new(store: Store, env: Env) -> Self {
        Self::with_secrets(store, env, Arc::new(MemorySecrets::default()))
    }

    /// A service that keeps secrets in `secrets`: the keychain, in the desktop app.
    #[must_use]
    pub fn with_secrets(store: Store, env: Env, secrets: Arc<dyn SecretStore>) -> Self {
        let state = State {
            store,
            live: None,
            google: BTreeMap::new(),
        };
        Self {
            state: Arc::new(Mutex::new(state)),
            env: Arc::new(env),
            secrets,
        }
    }

    /// Answer one request given as JSON text, with JSON text.
    pub async fn handle_json(&self, body: &str) -> String {
        match Request::from_json(body) {
            Ok(request) => self.handle(request).await.to_json(),
            Err(message) => Response::error(ErrorKind::Invalid, message).to_json(),
        }
    }

    /// Answer one request.
    pub async fn handle(&self, request: Request) -> Response {
        match request {
            Request::Status => self.status().await,
            Request::ConnectEmulator {
                host,
                project,
                database,
            } => self.connect_emulator(host, project, database).await,
            Request::ListProjects { account } => self.list_projects(account).await,
            Request::ListDatabases { account, project } => {
                self.list_databases(account, project).await
            }
            Request::ConnectGoogle {
                account,
                project,
                database,
                environment,
            } => {
                self.connect_google(account, project, database, environment)
                    .await
            }
            Request::AddServiceAccountKey { json } => self.add_key(&json).await,
            Request::RemoveAccount { account } => self.remove_account(account).await,
            Request::Disconnect => {
                self.state.lock().await.live = None;
                self.status().await
            }
            Request::ListCollections { parent, page_token } => {
                self.list_collections(parent, page_token).await
            }
            Request::Scan { collection, limit } => self.scan(collection, limit).await,
            Request::GetDocument { path } => self.get_document(&path).await,
            Request::DeleteDocument {
                path,
                base_update_time,
            } => self.delete_document(&path, &base_update_time).await,
            Request::WriteDocument {
                path,
                writes,
                base_update_time,
            } => self.write_document(&path, writes, &base_update_time).await,
            Request::CreateDocument { path, fields } => self.create_document(&path, fields).await,
            Request::GetDocuments { paths } => self.get_documents(&paths).await,
            Request::BulkWrite { items } => self.bulk_write(items).await,
            request @ (Request::ListIndexes
            | Request::Access
            | Request::ScanProjects { .. }
            | Request::ListTree { .. }
            | Request::ListMissing { .. }
            | Request::Watch { .. }
            | Request::PollWatch
            | Request::Unwatch
            | Request::ImportConnections { .. }
            | Request::RemoveConnection { .. }
            | Request::ListQueries
            | Request::SaveQuery { .. }
            | Request::DeleteQuery { .. }
            | Request::SaveDraft { .. }
            | Request::LoadDraft { .. }
            | Request::DropDraft { .. }) => self.workspace(request).await,
            run @ Request::RunQuery { .. } => self.run_query(run).await,
            Request::SetPrefs { prefs } => self.set_prefs(prefs).await,
            Request::LocalData => self.local_data().await,
            Request::ClearLocal { what } => self.clear_local(what).await,
        }
    }

    async fn status(&self) -> Response {
        let (connection, prefs, recent, keys, saved) = {
            let state = self.state.lock().await;
            let read = |key: &str| state.store.setting(key);
            let (prefs, recent, keys) =
                match (read(PREFS_KEY), read(RECENT_KEY), read(ACCOUNTS_KEY)) {
                    (Ok(prefs), Ok(recent), Ok(accounts)) => (
                        parse_or_default::<Prefs>(prefs),
                        parse_or_default::<Vec<Recent>>(recent),
                        parse_or_default::<Vec<google::SavedKey>>(accounts),
                    ),
                    (Err(error), _, _) | (_, Err(error), _) | (_, _, Err(error)) => {
                        return store_error(&error);
                    }
                };
            let connection = state.live.as_ref().map(|live| live.connection.clone());
            let saved = Self::saved_connections(&state.store);
            (connection, prefs, recent, keys, saved)
        };
        let emulators = discover::emulators(&self.env).await;
        Response::Status(Status {
            connection,
            prefs,
            emulators,
            accounts: self.accounts(&keys),
            recent,
            saved,
        })
    }

    /// Put a connection first in the recent list.
    fn remember(store: &Store, entry: Recent) {
        let mut recent: Vec<Recent> = parse_or_default(store.setting(RECENT_KEY).ok().flatten());
        recent.retain(|other| {
            (&other.account, &other.host, &other.project, &other.database)
                != (&entry.account, &entry.host, &entry.project, &entry.database)
        });
        recent.insert(0, entry);
        recent.truncate(MAX_RECENT);
        // Losing the recent list costs one click next time; it does not fail the connection.
        if let Ok(text) = serde_json::to_string(&recent) {
            drop(store.set_setting(RECENT_KEY, &text));
        }
    }

    async fn set_prefs(&self, prefs: Prefs) -> Response {
        if !ef_api::LIMIT_CHOICES.contains(&prefs.default_limit) {
            return Response::error(ErrorKind::Invalid, "That is not one of the limits offered.");
        }
        if let Some(problem) = prefs.keys.problem() {
            return Response::error(ErrorKind::Invalid, &problem);
        }
        let text = serde_json::to_string(&prefs).unwrap_or_default();
        match self.state.lock().await.store.set_setting(PREFS_KEY, &text) {
            Ok(()) => Response::Done,
            Err(error) => store_error(&error),
        }
    }

    async fn connect_emulator(&self, host: String, project: String, database: String) -> Response {
        if project.trim().is_empty() || database.trim().is_empty() {
            return Response::error(
                ErrorKind::Invalid,
                "A project ID and a database ID are needed.",
            );
        }
        let target = Target {
            project: project.trim().to_owned(),
            database: database.trim().to_owned(),
        };
        let mut client = match Client::emulator(host.trim(), target.clone()).await {
            Ok(client) => client,
            Err(error) => return gcp_error(&error),
        };
        // Prove the endpoint speaks Firestore before calling it connected.
        if let Err(error) = client.list_collection_ids(None, None).await {
            return not_an_emulator(&error);
        }
        // An emulator has no list of databases to read the edition from: ask it to run a
        // pipeline over nothing, and believe what it answers.
        let edition = client.runs_pipelines().await.map(|runs| {
            if runs {
                Edition::Enterprise
            } else {
                Edition::Standard
            }
        });
        let connection = Connection {
            project: target.project,
            database: target.database,
            environment: Environment::Emulator,
            // A local emulator holds no real data: it is the one place writes are allowed today.
            read_only: false,
            endpoint: host.trim().to_owned(),
            account: None,
            edition,
        };
        {
            let mut state = self.state.lock().await;
            let entry = Recent {
                account: None,
                host: Some(connection.endpoint.clone()),
                project: connection.project.clone(),
                database: connection.database.clone(),
                environment: Environment::Emulator,
            };
            Self::remember(&state.store, entry);
            state.live = Some(Live {
                client,
                connection,
                watch: None,
            });
        }
        self.status().await
    }

    /// A clone of the live client; the lock is not held while a request is in flight.
    async fn client(&self) -> Result<Client, ApiError> {
        let state = self.state.lock().await;
        state
            .live
            .as_ref()
            .map(|live| live.client.clone())
            .ok_or_else(|| api_error(ErrorKind::NotConnected, "Not connected."))
    }

    async fn list_collections(&self, parent: Option<String>, token: Option<String>) -> Response {
        if parent.as_deref().is_some_and(|p| !is_document_path(p)) {
            return Response::error(ErrorKind::Invalid, "The parent is not a document path.");
        }
        let mut client = match self.client().await {
            Ok(client) => client,
            Err(error) => return Response::Error(error),
        };
        match client.list_collection_ids(parent.as_deref(), token).await {
            Ok(page) => Response::Collections(Collections {
                parent,
                ids: page.ids,
                next_page_token: page.next_page_token,
            }),
            Err(error) => gcp_error(&error),
        }
    }

    async fn get_document(&self, path: &str) -> Response {
        let mut client = match self.client().await {
            Ok(client) => client,
            Err(error) => return Response::Error(error),
        };
        match client.get_document(path).await {
            Ok(found) => {
                let target = client.target();
                Response::Document(found.map(|document| wire_document(target, document)))
            }
            Err(error) => gcp_error(&error),
        }
    }

    async fn run_query(&self, request: Request) -> Response {
        let Request::RunQuery {
            sql,
            default_limit,
            after,
            engine,
            pages_before,
        } = request
        else {
            return Response::error(ErrorKind::Invalid, "Not a query run.");
        };
        if default_limit < 1 {
            return Response::error(ErrorKind::Invalid, "The limit must be at least 1.");
        }
        // The interface checks the text as it is typed; it is checked again here, because the
        // interface is not trusted to.
        let query = match ef_query::parse(&sql) {
            Ok(query) => query,
            Err(problems) => {
                let first = problems
                    .first()
                    .map_or("not a query", |p| p.message.as_str());
                return Response::error(ErrorKind::Invalid, first);
            }
        };
        let mut client = match self.client().await {
            Ok(client) => client,
            Err(error) => return Response::Error(error),
        };
        // A LIMIT in the text is the most the person asked for, not a page size.
        if after.is_some() && query.limit.is_some() {
            return Response::error(
                ErrorKind::Invalid,
                "This query has its own LIMIT, so it has no further pages.",
            );
        }
        let after = match after.map(|last| typed_document(client.target(), last)) {
            Some(Err(message)) => return Response::error(ErrorKind::Invalid, message),
            Some(Ok(last)) => Some(last),
            None => None,
        };
        let run = match engine {
            Engine::Core => {
                client
                    .run_after(&query, default_limit, after.as_ref())
                    .await
            }
            Engine::Pipeline => match pipeline_skip(pages_before, default_limit) {
                Some(skip) => client.run_pipeline_from(&query, default_limit, skip).await,
                None => return Response::error(ErrorKind::Invalid, "That page is too far in."),
            },
        };
        match run {
            Ok(run) => query_answer(sql, engine, run, client.target()),
            Err(ef_gcp::Error::Endpoint(message)) if after.is_some() => {
                Response::error(ErrorKind::Invalid, message)
            }
            Err(error) => gcp_error(&error),
        }
    }

    async fn scan(&self, collection: String, limit: i32) -> Response {
        if !is_collection_path(&collection) {
            return Response::error(ErrorKind::Invalid, "This is not a collection path.");
        }
        if limit < 1 {
            return Response::error(ErrorKind::Invalid, "The limit must be at least 1.");
        }
        let mut client = match self.client().await {
            Ok(client) => client,
            Err(error) => return Response::Error(error),
        };
        let page = match client.scan(&collection, limit).await {
            Ok(page) => page,
            Err(error) => return gcp_error(&error),
        };
        let target = client.target();
        let documents = page
            .documents
            .into_iter()
            .map(|document| wire_document(target, document))
            .collect();
        Response::Page(Page {
            collection,
            limit,
            documents,
            read_time: page.read_time.map(|t| t.to_string()),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::gcp_api_error;
    use ef_api::ErrorKind;
    use ef_gcp::{Error, Failure};

    #[test]
    fn a_query_that_needs_an_index_is_told_apart_from_other_refusals() {
        let status = |message: &str| Error::Status {
            failure: Failure::FailedPrecondition,
            message: message.to_owned(),
        };
        let needs = gcp_api_error(&status(
            "The query requires an index. You can create it here: https://console.firebase.google.com/x",
        ));
        assert_eq!(needs.kind, ErrorKind::IndexRequired);
        assert!(
            needs
                .message
                .contains("https://console.firebase.google.com/x")
        );
        assert_eq!(
            gcp_api_error(&status("something else")).kind,
            ErrorKind::Invalid
        );
    }
}
