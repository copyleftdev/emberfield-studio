//! Live updates for one query. A background task reads Firestore's `Listen` stream into a
//! buffer; the interface asks for what has arrived. One watch at a time: it belongs to the live
//! connection and ends with it.

use crate::{Service, gcp_error, wire_document};
use ef_api::{ErrorKind, Response, WatchChange, WatchState};
use ef_gcp::{Change, Listener, Target};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio::task::JoinHandle;

/// The most changes held between two polls. A bound: past it the watch ends and says so,
/// because a view that far behind is better reloaded.
const MAX_HELD: usize = 2000;

#[derive(Debug, Default)]
struct Held {
    changes: Vec<WatchChange>,
    /// The result as the stream has described it: each document's path and update time.
    known: BTreeMap<String, Option<String>>,
    /// After a reset the server sends the result again; these are the paths sent since, so
    /// that what is not sent again can be reported as gone.
    resent: Option<BTreeSet<String>>,
    /// The server has said the stream is current.
    live: bool,
    /// Why the stream ended, once it has.
    ended: Option<String>,
}

impl Held {
    /// A document is in the result. It is a change only if it is new or its update time moved.
    fn upsert(&mut self, document: ef_api::Document) {
        if let Some(resent) = self.resent.as_mut() {
            let _new = resent.insert(document.path.clone());
        }
        let before = self
            .known
            .insert(document.path.clone(), document.update_time.clone());
        if before.as_ref() != Some(&document.update_time) {
            self.changes.push(WatchChange::Upsert { document });
        }
    }

    fn gone(&mut self, path: &str) {
        if self.known.remove(path).is_some() {
            self.changes.push(WatchChange::Gone {
                path: path.to_owned(),
            });
        }
    }

    /// The stream is current. After a reset, whatever was not sent again has left the result.
    fn current(&mut self) {
        self.live = true;
        let Some(resent) = self.resent.take() else {
            return;
        };
        let left: Vec<String> = self
            .known
            .keys()
            .filter(|path| !resent.contains(*path))
            .cloned()
            .collect();
        for path in left {
            self.gone(&path);
        }
    }
}

/// A running watch. Dropping it stops the stream.
#[derive(Debug)]
pub(crate) struct Watch {
    task: JoinHandle<()>,
    held: Arc<Mutex<Held>>,
}

impl Drop for Watch {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Take one message from the stream into the buffer. Returns whether to go on.
async fn step(listener: &mut Listener, target: &Target, held: &Mutex<Held>) -> bool {
    let next = listener.next().await;
    let mut held = held.lock().await;
    match next {
        Ok(Some(Change::Upsert(document))) => held.upsert(wire_document(target, document)),
        Ok(Some(Change::Gone(name))) => {
            if let Some(path) = target.relative(&name) {
                held.gone(path);
            }
        }
        Ok(Some(Change::Current)) => held.current(),
        Ok(Some(Change::Reset)) => held.resent = Some(BTreeSet::new()),
        Ok(None) => held.ended = Some("The server closed the listener.".to_owned()),
        Err(error) => held.ended = Some(error.to_string()),
    }
    if held.changes.len() > MAX_HELD {
        held.ended = Some(format!(
            "More than {MAX_HELD} changes arrived before they were shown. Run the query again."
        ));
    }
    held.ended.is_none()
}

impl Service {
    /// Start watching `sql`, replacing any watch already running.
    pub(crate) async fn watch(&self, sql: &str, default_limit: i32) -> Response {
        if default_limit < 1 {
            return Response::error(ErrorKind::Invalid, "The limit must be at least 1.");
        }
        let Ok(query) = ef_query::parse(sql) else {
            return Response::error(ErrorKind::Invalid, "That is not a query.");
        };
        let mut client = match self.client().await {
            Ok(client) => client,
            Err(error) => return Response::Error(error),
        };
        let mut listener = match client.listen(&query, default_limit).await {
            Ok(listener) => listener,
            Err(error) => return gcp_error(&error),
        };
        let held = Arc::new(Mutex::new(Held::default()));
        let target = client.target().clone();
        let shared = Arc::clone(&held);
        // The stream is the bound on this loop: it runs until the stream ends or the watch is
        // dropped, which aborts the task.
        let task =
            tokio::spawn(async move { while step(&mut listener, &target, &shared).await {} });
        let mut state = self.state.lock().await;
        let Some(live) = state.live.as_mut() else {
            task.abort();
            return Response::error(ErrorKind::NotConnected, "Not connected.");
        };
        live.watch = Some(Watch { task, held });
        Response::Watch(WatchState::default())
    }

    /// What has arrived since the last poll.
    pub(crate) async fn poll_watch(&self) -> Response {
        let held = {
            let state = self.state.lock().await;
            state
                .live
                .as_ref()
                .and_then(|live| live.watch.as_ref())
                .map(|watch| Arc::clone(&watch.held))
        };
        let Some(held) = held else {
            return Response::error(ErrorKind::Invalid, "No query is being watched.");
        };
        let mut held = held.lock().await;
        Response::Watch(WatchState {
            live: held.live,
            changes: std::mem::take(&mut held.changes),
            ended: held.ended.clone(),
        })
    }

    /// Stop watching.
    pub(crate) async fn unwatch(&self) -> Response {
        if let Some(live) = self.state.lock().await.live.as_mut() {
            live.watch = None;
        }
        Response::Done
    }
}
