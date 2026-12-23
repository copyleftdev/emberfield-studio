//! Reading many documents in one call, and writing to many in one call where each write stands
//! or falls by itself: one document's lost precondition or refused permission does not stop the
//! others, and each comes back with its own outcome.

use crate::client::Auth;
use crate::client::{Client, Document, document_from_proto, timestamp};
use crate::write::{FieldWrite, masked_update, precondition, proto_fields};
use crate::{Error, Failure};
use ef_value::{Fields, Timestamp};
use gcloud_sdk::google::firestore::v1 as pb;

/// The most writes one `BatchWrite` call takes. [P] Firestore `BatchWrite`: "up to 500 writes".
pub const MAX_BATCH: usize = 500;

/// What to do to one document, only if its `update_time` is still `base`.
#[derive(Debug, Clone, PartialEq)]
pub struct BulkWrite {
    /// The document path below the root.
    pub path: String,
    /// The `update_time` the write was planned against.
    pub base: Timestamp,
    /// The values to set and remove; `None` deletes the document.
    pub writes: Option<Vec<FieldWrite>>,
}

/// How one write of a batch ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BulkOutcome {
    /// Applied. For an update, the document's new `update_time`.
    Applied(Option<Timestamp>),
    /// Refused, with the kind of refusal and the server's message. Nothing was written to this
    /// document.
    Refused(Failure, String),
}

impl Client {
    /// Read the documents at `paths` in one call. The answer has one entry per path, in the
    /// order asked; `None` where there is no document.
    ///
    /// # Errors
    /// The server refused, or a value could not be converted.
    pub async fn get_documents(
        &mut self,
        paths: &[String],
    ) -> Result<Vec<Option<Document>>, Error> {
        let names: Vec<String> = paths
            .iter()
            .map(|path| self.target().resource(path.trim_matches('/')))
            .collect();
        let request = pb::BatchGetDocumentsRequest {
            database: self.target().database_name(),
            documents: names.clone(),
            ..Default::default()
        };
        let request = self.query_request(request).await?;
        let mut stream = self.grpc.batch_get_documents(request).await?.into_inner();
        // The server answers in any order: each found document is put where its path was asked.
        let mut out: Vec<Option<Document>> = names.iter().map(|_| None).collect();
        while let Some(reply) = stream.message().await? {
            let Some(pb::batch_get_documents_response::Result::Found(found)) = reply.result else {
                continue;
            };
            let document = document_from_proto(found)?;
            let place = names.iter().position(|name| *name == document.name);
            if let Some(slot) = place.and_then(|index| out.get_mut(index)) {
                *slot = Some(document);
            }
        }
        Ok(out)
    }

    /// Send `items` as one batch of independent writes. The answer has one outcome per item, in
    /// order. No path may appear twice.
    ///
    /// # Errors
    /// The call itself failed: with `DeadlineExceeded` or `Unavailable` any of the writes may
    /// or may not have been applied. Also when there are more than [`MAX_BATCH`] items.
    pub async fn batch_write(&mut self, items: &[BulkWrite]) -> Result<Vec<BulkOutcome>, Error> {
        if items.len() > MAX_BATCH {
            return Err(Error::Endpoint(format!(
                "a batch holds at most {MAX_BATCH} writes"
            )));
        }
        let mut writes = Vec::with_capacity(items.len());
        for item in items {
            let name = self.target().resource(item.path.trim_matches('/'));
            writes.push(match &item.writes {
                Some(found) => masked_update(name, found, item.base)?,
                None => pb::Write {
                    current_document: Some(precondition(item.base)),
                    operation: Some(pb::write::Operation::Delete(name)),
                    ..Default::default()
                },
            });
        }
        let request = pb::BatchWriteRequest {
            database: self.target().database_name(),
            writes,
            ..Default::default()
        };
        let request = self.request(request).await?;
        let reply = self.grpc.batch_write(request).await?.into_inner();
        if reply.status.len() != items.len() {
            return Err(Error::Endpoint(format!(
                "the server answered {} of {} writes",
                reply.status.len(),
                items.len()
            )));
        }
        let mut results = reply.write_results.into_iter();
        let mut out = Vec::with_capacity(items.len());
        for status in reply.status {
            let result = results.next();
            out.push(if status.code == 0 {
                let stamp = result
                    .and_then(|r| r.update_time)
                    .map(timestamp)
                    .transpose()?;
                BulkOutcome::Applied(stamp)
            } else {
                let failure = Failure::from_code(tonic::Code::from_i32(status.code));
                BulkOutcome::Refused(failure, status.message)
            });
        }
        Ok(out)
    }

    /// Put whole documents at their paths in one batch, replacing whatever is there, with no
    /// precondition. This is for filling an emulator with sample data and is refused on every
    /// other connection, where each write is guarded.
    ///
    /// # Errors
    /// Not an emulator, more than [`MAX_BATCH`] documents, the call failed, or any one write was
    /// refused (the others of the batch may have been applied).
    pub async fn put_documents(&mut self, items: &[(String, Fields)]) -> Result<(), Error> {
        if !matches!(self.auth, Auth::Emulator) {
            return Err(Error::Endpoint(
                "sample data is written to emulators only".to_owned(),
            ));
        }
        if items.len() > MAX_BATCH {
            return Err(Error::Endpoint(format!(
                "a batch holds at most {MAX_BATCH} writes"
            )));
        }
        let mut writes = Vec::with_capacity(items.len());
        for (path, fields) in items {
            writes.push(pb::Write {
                operation: Some(pb::write::Operation::Update(pb::Document {
                    name: self.target().resource(path.trim_matches('/')),
                    fields: proto_fields(fields)?,
                    ..Default::default()
                })),
                ..Default::default()
            });
        }
        let request = pb::BatchWriteRequest {
            database: self.target().database_name(),
            writes,
            ..Default::default()
        };
        let request = self.request(request).await?;
        let reply = self.grpc.batch_write(request).await?.into_inner();
        let refused = reply.status.iter().position(|status| status.code != 0);
        match refused.and_then(|at| Some((items.get(at)?, reply.status.get(at)?))) {
            Some(((path, _), status)) => Err(Error::Endpoint(format!(
                "{path} was refused: {}",
                status.message
            ))),
            None => Ok(()),
        }
    }
}
