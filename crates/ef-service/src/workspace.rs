//! What belongs to the workspace and not to a document: the queries a person saved for a
//! database (kept on this computer) and the database's index definitions (read from Google).

use crate::{Service, api_error, gcp_error};
use ef_api::{
    Access, ApiError, ErrorKind, IndexField, IndexInfo, IndexList, Permission, Request, Response,
    SavedQuery,
};
use ef_gcp::Target;

/// The most queries kept for one database. A bound on the list, not a tuned value.
const MAX_SAVED: usize = 200;
/// The longest name of a saved query, in characters. A bound.
const MAX_NAME: usize = 80;

impl Service {
    /// Answer a request about the workspace: saved queries, indexes and kept drafts.
    pub(crate) async fn workspace(&self, request: Request) -> Response {
        match request {
            Request::ListIndexes => self.list_indexes().await,
            Request::Access => self.access().await,
            Request::ListTree { path } => self.list_tree(path).await,
            Request::ListMissing { collection } => self.list_missing(collection).await,
            Request::Watch { sql, default_limit } => self.watch(&sql, default_limit).await,
            Request::PollWatch => self.poll_watch().await,
            Request::Unwatch => self.unwatch().await,
            Request::ScanProjects { account } => self.scan_projects(account).await,
            Request::ImportConnections { items } => self.import_connections(items).await,
            Request::RemoveConnection { item } => self.remove_connection(&item).await,
            Request::ListQueries => self.list_queries().await,
            Request::SaveQuery { name, sql } => self.save_query(&name, sql).await,
            Request::DeleteQuery { name } => self.delete_query(&name).await,
            Request::SaveDraft { path, draft } => self.save_draft(&path, &draft).await,
            Request::LoadDraft { path } => self.load_draft(&path).await,
            Request::DropDraft { path } => self.drop_draft(&path).await,
            _ => Response::error(ErrorKind::Other, "Not a workspace request."),
        }
    }

    /// The setting that holds the saved queries of the live connection's database.
    async fn queries_key(&self) -> Result<String, ApiError> {
        let state = self.state.lock().await;
        let Some(live) = state.live.as_ref() else {
            return Err(api_error(ErrorKind::NotConnected, "Not connected."));
        };
        let at = &live.connection;
        Ok(format!(
            "{}{}/{}/{}",
            crate::local::QUERIES_PREFIX,
            at.endpoint,
            at.project,
            at.database
        ))
    }

    async fn saved(&self, key: &str) -> Result<Vec<SavedQuery>, ApiError> {
        let state = self.state.lock().await;
        match state.store.setting(key) {
            Ok(text) => Ok(crate::parse_or_default(text)),
            Err(error) => Err(api_error(ErrorKind::Other, error.to_string())),
        }
    }

    async fn keep(&self, key: &str, queries: Vec<SavedQuery>) -> Response {
        let text = serde_json::to_string(&queries).unwrap_or_default();
        let state = self.state.lock().await;
        match state.store.set_setting(key, &text) {
            Ok(()) => Response::Queries(queries),
            Err(error) => Response::error(ErrorKind::Other, error.to_string()),
        }
    }

    pub(crate) async fn list_queries(&self) -> Response {
        let key = match self.queries_key().await {
            Ok(key) => key,
            Err(refusal) => return Response::Error(refusal),
        };
        self.saved(&key)
            .await
            .map_or_else(Response::Error, Response::Queries)
    }

    pub(crate) async fn save_query(&self, name: &str, sql: String) -> Response {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME {
            return Response::error(
                ErrorKind::Invalid,
                format!("A saved query needs a name of 1 to {MAX_NAME} characters."),
            );
        }
        if sql.trim().is_empty() {
            return Response::error(ErrorKind::Invalid, "There is no query to save.");
        }
        let key = match self.queries_key().await {
            Ok(key) => key,
            Err(refusal) => return Response::Error(refusal),
        };
        let mut queries = match self.saved(&key).await {
            Ok(queries) => queries,
            Err(refusal) => return Response::Error(refusal),
        };
        queries.retain(|query| query.name != name);
        if queries.len() >= MAX_SAVED {
            return Response::error(
                ErrorKind::Invalid,
                format!("{MAX_SAVED} queries are saved for this database. Delete one first."),
            );
        }
        queries.push(SavedQuery {
            name: name.to_owned(),
            sql,
        });
        queries.sort_by_key(|query| query.name.to_lowercase());
        self.keep(&key, queries).await
    }

    pub(crate) async fn delete_query(&self, name: &str) -> Response {
        let key = match self.queries_key().await {
            Ok(key) => key,
            Err(refusal) => return Response::Error(refusal),
        };
        let mut queries = match self.saved(&key).await {
            Ok(queries) => queries,
            Err(refusal) => return Response::Error(refusal),
        };
        queries.retain(|query| query.name != name);
        self.keep(&key, queries).await
    }

    /// What the live connection's credential may do in its project.
    pub(crate) async fn access(&self) -> Response {
        let (account, project) = {
            let state = self.state.lock().await;
            let Some(live) = state.live.as_ref() else {
                return Response::error(ErrorKind::NotConnected, "Not connected.");
            };
            let at = &live.connection;
            (at.account.clone(), at.project.clone())
        };
        // An emulator checks no permissions.
        let Some(account) = account else {
            return Response::Access(Access {
                checked: false,
                items: Vec::new(),
            });
        };
        let google = match self.google(&account).await {
            Ok(google) => google,
            Err(error) => return Response::Error(error),
        };
        match google.access(&project).await {
            Ok(held) => Response::Access(Access {
                checked: true,
                items: ef_gcp::PERMISSIONS
                    .iter()
                    .map(|name| Permission {
                        name: (*name).to_owned(),
                        held: held.iter().any(|one| one == name),
                    })
                    .collect(),
            }),
            Err(error) => gcp_error(&error),
        }
    }

    pub(crate) async fn list_indexes(&self) -> Response {
        let (account, target) = {
            let state = self.state.lock().await;
            let Some(live) = state.live.as_ref() else {
                return Response::error(ErrorKind::NotConnected, "Not connected.");
            };
            let at = &live.connection;
            let target = Target {
                project: at.project.clone(),
                database: at.database.clone(),
            };
            (at.account.clone(), target)
        };
        // An emulator has no index list to read.
        let Some(account) = account else {
            return Response::Indexes(IndexList {
                kept: false,
                indexes: Vec::new(),
                partial: false,
            });
        };
        let google = match self.google(&account).await {
            Ok(google) => google,
            Err(error) => return Response::Error(error),
        };
        match google.indexes(&target).await {
            Ok(listed) => Response::Indexes(IndexList {
                kept: true,
                partial: listed.partial,
                indexes: listed
                    .indexes
                    .into_iter()
                    .map(|index| IndexInfo {
                        collection: index.collection,
                        scope: index.scope,
                        state: index.state,
                        fields: index
                            .fields
                            .into_iter()
                            .map(|field| IndexField {
                                path: field.path,
                                mode: field.mode,
                                dimension: field.dimension,
                            })
                            .collect(),
                    })
                    .collect(),
            }),
            Err(error) => gcp_error(&error),
        }
    }
}
