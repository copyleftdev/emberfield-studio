//! Live updates: Firestore's `Listen` stream for one query. The server first sends the query's
//! present result, says it is current, and from then on sends each change as it happens.

use crate::Error;
use crate::client::{Client, Document, document_from_proto};
use crate::query::structured;
use ef_query::{Projection, Query};
use gcloud_sdk::google::firestore::v1 as pb;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

/// The one target a listener adds. Any number would do; the stream carries only this one.
const TARGET: i32 = 1;

/// One thing the stream said.
#[derive(Debug, Clone, PartialEq)]
pub enum Change {
    /// A document is in the result with these contents: new to it, or changed.
    Upsert(Document),
    /// The document with this full resource name left the result: deleted, or no longer matching.
    Gone(String),
    /// Everything sent so far is the result as it stands now.
    Current,
    /// The server dropped what it had sent; what was received is no longer a faithful picture.
    Reset,
}

/// An open `Listen` stream.
#[derive(Debug)]
pub struct Listener {
    inbound: tonic::Streaming<pb::ListenResponse>,
    /// Holding the sending half keeps the request stream, and so the listener, open.
    _outbound: mpsc::Sender<pb::ListenRequest>,
}

fn change(response: pb::ListenResponse) -> Result<Option<Change>, Error> {
    use pb::listen_response::ResponseType;
    use pb::target_change::TargetChangeType;
    Ok(match response.response_type {
        Some(ResponseType::DocumentChange(change)) => {
            let Some(document) = change.document else {
                return Ok(None);
            };
            if change.target_ids.contains(&TARGET) {
                Some(Change::Upsert(document_from_proto(document)?))
            } else {
                Some(Change::Gone(document.name))
            }
        }
        Some(ResponseType::DocumentDelete(gone)) => Some(Change::Gone(gone.document)),
        Some(ResponseType::DocumentRemove(gone)) => Some(Change::Gone(gone.document)),
        Some(ResponseType::TargetChange(target)) => {
            match TargetChangeType::try_from(target.target_change_type) {
                Ok(TargetChangeType::Current) => Some(Change::Current),
                Ok(TargetChangeType::Reset) => Some(Change::Reset),
                Ok(TargetChangeType::Remove) => {
                    let why = target.cause.map_or_else(
                        || "The server stopped the listener.".to_owned(),
                        |cause| cause.message,
                    );
                    return Err(Error::Endpoint(why));
                }
                _ => None,
            }
        }
        // An existence filter is a count to check against; this listener does not keep one.
        Some(ResponseType::Filter(_)) | None => None,
    })
}

impl Client {
    /// Listen to `query`. A query with no `LIMIT` listens to its first `default_limit`
    /// documents, like a run of it.
    ///
    /// # Errors
    /// The query is an aggregation, which has no documents to watch, or the server refused.
    pub async fn listen(&mut self, query: &Query, default_limit: i32) -> Result<Listener, Error> {
        if matches!(query.projection, Projection::Aggregates(_)) {
            return Err(Error::Endpoint(
                "An aggregation has no live updates.".to_owned(),
            ));
        }
        let limit = Some(query.limit.unwrap_or(default_limit));
        let (parent, structured_query) = structured(query, &self.target, limit, None)?;
        let add = pb::Target {
            target_id: TARGET,
            target_type: Some(pb::target::TargetType::Query(pb::target::QueryTarget {
                parent,
                query_type: Some(pb::target::query_target::QueryType::StructuredQuery(
                    structured_query,
                )),
            })),
            ..Default::default()
        };
        let first = pb::ListenRequest {
            database: self.target.database_name(),
            target_change: Some(pb::listen_request::TargetChange::AddTarget(add)),
            ..Default::default()
        };
        // One request is ever sent; the channel stays open so the stream does.
        let (outbound, requests) = mpsc::channel(1);
        outbound
            .send(first)
            .await
            .map_err(|_| Error::Connect("the listener could not be started".to_owned()))?;
        let request = self.request(ReceiverStream::new(requests)).await?;
        let inbound = self.grpc.listen(request).await?.into_inner();
        Ok(Listener {
            inbound,
            _outbound: outbound,
        })
    }
}

impl Listener {
    /// The next thing the stream says; `None` when the server ends it.
    ///
    /// # Errors
    /// The stream failed, or a document could not be converted.
    pub async fn next(&mut self) -> Result<Option<Change>, Error> {
        // Messages that say nothing a listener acts on are skipped; the stream itself is the
        // bound on this loop: every pass consumes one message.
        while let Some(response) = self.inbound.message().await? {
            if let Some(change) = change(response)? {
                return Ok(Some(change));
            }
        }
        Ok(None)
    }
}
