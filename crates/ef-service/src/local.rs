//! What the app keeps on this computer besides credentials: the recent databases, kept drafts
//! and saved queries. Counted for the Settings page, and forgotten when asked. Nothing here
//! reaches a server.

use crate::{RECENT_KEY, Service, parse_or_default, store_error};
use ef_api::{LocalData, LocalKind, Recent, Response};
use ef_store::{Store, StoreError};

/// Every kept draft's key starts with this; see `draft_key`.
pub(crate) const DRAFT_PREFIX: &str = "draft:";
/// Every database's saved queries are under a key that starts with this; see `queries_key`.
pub(crate) const QUERIES_PREFIX: &str = "queries:";

fn counted(store: &Store) -> Result<LocalData, StoreError> {
    let recent = parse_or_default::<Vec<Recent>>(store.setting(RECENT_KEY)?).len();
    Ok(LocalData {
        recent: u64::try_from(recent).unwrap_or(u64::MAX),
        drafts: store.count_prefix(DRAFT_PREFIX)?,
        query_sets: store.count_prefix(QUERIES_PREFIX)?,
    })
}

impl Service {
    /// How much is kept.
    pub(crate) async fn local_data(&self) -> Response {
        match counted(&self.state.lock().await.store) {
            Ok(found) => Response::Local(found),
            Err(error) => store_error(&error),
        }
    }

    /// Forget one kind, then say how much is left.
    pub(crate) async fn clear_local(&self, what: LocalKind) -> Response {
        let state = self.state.lock().await;
        let cleared = match what {
            LocalKind::Recent => state.store.remove_setting(RECENT_KEY),
            LocalKind::Drafts => state.store.remove_prefix(DRAFT_PREFIX),
            LocalKind::Queries => state.store.remove_prefix(QUERIES_PREFIX),
        };
        match cleared.and_then(|()| counted(&state.store)) {
            Ok(found) => Response::Local(found),
            Err(error) => store_error(&error),
        }
    }
}
