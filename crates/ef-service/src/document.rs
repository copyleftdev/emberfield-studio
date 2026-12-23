//! Writing, creating and deleting one document, and keeping drafts on this computer. Every write
//! is checked here, in the shell, before anything is sent: the interface is not trusted to hide
//! a control.

use crate::{Service, api_error, gcp_error, wire_document};
use ef_api::{
    ApiError, BulkItem, BulkResult, BulkState, ErrorKind, FieldWrite, Response, SavedDraft,
};
use ef_gcp::Failure;
use ef_value::FieldPath;

/// A failed write as the interface should see it: a lost precondition is a conflict, and no
/// answer is an unknown outcome, not a failure.
fn write_error(error: &ef_gcp::Error) -> Response {
    match error {
        ef_gcp::Error::Status {
            failure: Failure::FailedPrecondition | Failure::NotFound,
            ..
        } => Response::error(
            ErrorKind::Conflict,
            "The document changed or was deleted on the server after you loaded it. Nothing was \
             written.",
        ),
        ef_gcp::Error::Status {
            failure: Failure::AlreadyExists,
            ..
        } => Response::error(
            ErrorKind::Conflict,
            "There is already a document at this path. Nothing was written.",
        ),
        ef_gcp::Error::Status { failure, .. } if failure.outcome_unknown() => Response::error(
            ErrorKind::OutcomeUnknown,
            "No answer came back from the server. The write may or may not have been applied: \
             reload the document to see.",
        ),
        other => gcp_error(other),
    }
}

/// Whether a write that failed this way may still have been applied. Anything that is not a
/// refusal by the server counts: a deadline, an unreachable service, and also a connection
/// that broke after the request left, which arrives as a status of no particular kind.
fn outcome_unknown(error: &ef_gcp::Error) -> bool {
    matches!(error, ef_gcp::Error::Status { failure, .. } if failure.outcome_unknown())
}

fn invalid(message: impl Into<String>) -> Response {
    Response::error(ErrorKind::Invalid, message)
}

/// The writes as the client takes them, or why one cannot be sent.
fn decode_writes(writes: Vec<FieldWrite>) -> Result<Vec<ef_gcp::FieldWrite>, String> {
    let mut out = Vec::with_capacity(writes.len());
    for write in writes {
        let shown = write.path.join(".");
        let path = FieldPath::new(write.path).map_err(|e| format!("\"{shown}\": {e}"))?;
        let value = match write.value {
            Some(json) => Some(ef_value::decode(json).map_err(|e| format!("{shown}: {e}"))?),
            None => None,
        };
        out.push(ef_gcp::FieldWrite { path, value });
    }
    Ok(out)
}

/// The items as the client takes them, or why they cannot be sent.
fn decode_items(items: Vec<BulkItem>) -> Result<Vec<ef_gcp::BulkWrite>, String> {
    if items.len() > ef_gcp::MAX_BATCH {
        return Err(format!(
            "One bulk write holds at most {} documents.",
            ef_gcp::MAX_BATCH
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if !seen.insert(item.path.clone()) {
            return Err(format!("{} is listed twice.", item.path));
        }
        let base = ef_value::Timestamp::parse(&item.base_update_time)
            .map_err(|_| format!("{}: the base update time is not a time.", item.path))?;
        let writes = match item.writes {
            Some(writes) if writes.is_empty() => {
                return Err(format!("{}: there is nothing to write.", item.path));
            }
            Some(writes) => Some(decode_writes(writes)?),
            None => None,
        };
        out.push(ef_gcp::BulkWrite {
            path: item.path,
            base,
            writes,
        });
    }
    Ok(out)
}

fn bulk_result(outcome: ef_gcp::BulkOutcome) -> BulkResult {
    match outcome {
        ef_gcp::BulkOutcome::Applied(stamp) => BulkResult {
            state: BulkState::Applied,
            update_time: stamp.map(|t| t.to_string()),
            message: None,
        },
        ef_gcp::BulkOutcome::Refused(failure, message) => BulkResult {
            state: match failure {
                Failure::FailedPrecondition | Failure::NotFound => BulkState::Conflict,
                Failure::PermissionDenied => BulkState::Denied,
                _ => BulkState::Failed,
            },
            update_time: None,
            message: Some(message),
        },
    }
}

impl Service {
    pub(crate) async fn get_documents(&self, paths: &[String]) -> Response {
        if paths.len() > ef_gcp::MAX_BATCH {
            return invalid(format!(
                "At most {} documents are read in one call.",
                ef_gcp::MAX_BATCH
            ));
        }
        let mut client = match self.client().await {
            Ok(client) => client,
            Err(error) => return Response::Error(error),
        };
        match client.get_documents(paths).await {
            Ok(found) => {
                let target = client.target();
                Response::Documents(
                    found
                        .into_iter()
                        .map(|doc| doc.map(|doc| wire_document(target, doc)))
                        .collect(),
                )
            }
            Err(error) => gcp_error(&error),
        }
    }

    pub(crate) async fn bulk_write(&self, items: Vec<BulkItem>) -> Response {
        if let Some(refusal) = self.refuse_write().await {
            return refusal;
        }
        if items.is_empty() {
            return invalid("There is nothing to write.");
        }
        let items = match decode_items(items) {
            Ok(items) => items,
            Err(message) => return invalid(message),
        };
        let mut client = match self.client().await {
            Ok(client) => client,
            Err(error) => return Response::Error(error),
        };
        match client.batch_write(&items).await {
            Ok(outcomes) => Response::Bulk(outcomes.into_iter().map(bulk_result).collect()),
            Err(error) if outcome_unknown(&error) => Response::error(
                ErrorKind::OutcomeUnknown,
                "No answer came back from the server. Any of these writes may or may not have \
                 been applied.",
            ),
            Err(error) => gcp_error(&error),
        }
    }

    /// Why a write may not be sent on this connection, if it may not.
    async fn refuse_write(&self) -> Option<Response> {
        let read_only = {
            let state = self.state.lock().await;
            state.live.as_ref().map(|live| live.connection.read_only)
        };
        match read_only {
            None => Some(Response::error(ErrorKind::NotConnected, "Connect first.")),
            Some(true) => Some(Response::error(
                ErrorKind::ReadOnly,
                "This connection is read-only. Nothing was written.",
            )),
            Some(false) => None,
        }
    }

    pub(crate) async fn delete_document(&self, path: &str, base_update_time: &str) -> Response {
        if let Some(refusal) = self.refuse_write().await {
            return refusal;
        }
        let Ok(base) = ef_value::Timestamp::parse(base_update_time) else {
            return invalid("The base update time is not a time.");
        };
        let mut client = match self.client().await {
            Ok(client) => client,
            Err(error) => return Response::Error(error),
        };
        match client.delete_document(path, base).await {
            Ok(()) => Response::Deleted { found_gone: false },
            // No answer does not mean no delete: look once, and report what is there now.
            Err(error) if outcome_unknown(&error) => match client.get_document(path).await {
                Ok(None) => Response::Deleted { found_gone: true },
                Ok(Some(_)) => Response::error(
                    ErrorKind::OutcomeUnknown,
                    "The delete got no answer, and the document is still there. It was not \
                     deleted, or not yet: reload to see.",
                ),
                Err(_) => write_error(&error),
            },
            Err(error) => write_error(&error),
        }
    }

    pub(crate) async fn write_document(
        &self,
        path: &str,
        writes: Vec<FieldWrite>,
        base_update_time: &str,
    ) -> Response {
        if let Some(refusal) = self.refuse_write().await {
            return refusal;
        }
        if writes.is_empty() {
            return invalid("There is nothing to write.");
        }
        let Ok(base) = ef_value::Timestamp::parse(base_update_time) else {
            return invalid("The base update time is not a time.");
        };
        let writes = match decode_writes(writes) {
            Ok(writes) => writes,
            Err(message) => return invalid(message),
        };
        let mut client = match self.client().await {
            Ok(client) => client,
            Err(error) => return Response::Error(error),
        };
        match client.update_fields(path, &writes, base).await {
            Ok(stamp) => Response::Written {
                update_time: stamp.to_string(),
            },
            Err(error) => write_error(&error),
        }
    }

    pub(crate) async fn create_document(
        &self,
        path: &str,
        fields: serde_json::Map<String, serde_json::Value>,
    ) -> Response {
        if let Some(refusal) = self.refuse_write().await {
            return refusal;
        }
        let fields = match ef_value::decode_fields(fields) {
            Ok(fields) => fields,
            Err(error) => return invalid(error.to_string()),
        };
        let mut client = match self.client().await {
            Ok(client) => client,
            Err(error) => return Response::Error(error),
        };
        match client.create_document(path, &fields).await {
            Ok(stamp) => Response::Written {
                update_time: stamp.to_string(),
            },
            Err(error) => write_error(&error),
        }
    }

    /// The store key of a document's draft: drafts belong to one database at one endpoint.
    async fn draft_key(&self, path: &str) -> Result<String, ApiError> {
        let state = self.state.lock().await;
        let live = state
            .live
            .as_ref()
            .ok_or_else(|| api_error(ErrorKind::NotConnected, "Not connected."))?;
        let at = &live.connection;
        Ok(format!(
            "{}{}/{}/{}/{}",
            crate::local::DRAFT_PREFIX,
            at.endpoint,
            at.project,
            at.database,
            path.trim_matches('/')
        ))
    }

    pub(crate) async fn save_draft(&self, path: &str, draft: &SavedDraft) -> Response {
        let key = match self.draft_key(path).await {
            Ok(key) => key,
            Err(error) => return Response::Error(error),
        };
        let Ok(text) = serde_json::to_string(draft) else {
            return invalid("The draft cannot be saved.");
        };
        let state = self.state.lock().await;
        match state.store.set_setting(&key, &text) {
            Ok(()) => Response::Done,
            Err(error) => Response::error(ErrorKind::Other, error.to_string()),
        }
    }

    pub(crate) async fn load_draft(&self, path: &str) -> Response {
        let key = match self.draft_key(path).await {
            Ok(key) => key,
            Err(error) => return Response::Error(error),
        };
        let state = self.state.lock().await;
        match state.store.setting(&key) {
            // A draft that no longer parses is as good as none.
            Ok(text) => Response::Draft(text.and_then(|text| serde_json::from_str(&text).ok())),
            Err(error) => Response::error(ErrorKind::Other, error.to_string()),
        }
    }

    pub(crate) async fn drop_draft(&self, path: &str) -> Response {
        let key = match self.draft_key(path).await {
            Ok(key) => key,
            Err(error) => return Response::Error(error),
        };
        let state = self.state.lock().await;
        match state.store.remove_setting(&key) {
            Ok(()) => Response::Done,
            Err(error) => Response::error(ErrorKind::Other, error.to_string()),
        }
    }
}
