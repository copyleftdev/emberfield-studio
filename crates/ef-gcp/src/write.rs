//! Reading one document, and writing some of its fields back or deleting it, guarded by the document's
//! `update_time`: the write happens only if nobody else has changed the document since it was read.

use crate::client::{Client, Document, document_from_proto, timestamp};
use crate::convert::to_proto;
use crate::{Error, Failure};
use ef_value::{FieldPath, Fields, Timestamp, Value};
use gcloud_sdk::google::firestore::v1 as pb;

/// One value a commit sets or removes.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldWrite {
    /// Where: literal map keys from the document down. In the update mask it is quoted as needed.
    pub path: FieldPath,
    /// The value to set; `None` removes what is there.
    pub value: Option<Value>,
}

/// Put `value` under `keys` in the document that is sent, making the maps on the way. The mask
/// names the full path, so the server takes only that value from these maps.
fn place(fields: &mut Fields, keys: &[String], value: Value) {
    let Some((last, parents)) = keys.split_last() else {
        return;
    };
    let mut at = fields;
    for key in parents {
        let slot = at
            .entry(key.clone())
            .or_insert_with(|| Value::Map(Fields::new()));
        if !matches!(slot, Value::Map(_)) {
            *slot = Value::Map(Fields::new());
        }
        let Value::Map(inner) = slot else {
            return;
        };
        at = inner;
    }
    drop(at.insert(last.clone(), value));
}

/// The generated type holds a hash map; it is built and sent, never iterated here.
pub(crate) fn proto_fields<C: FromIterator<(String, pb::Value)>>(
    fields: &Fields,
) -> Result<C, Error> {
    fields
        .iter()
        .map(|(name, value)| Ok((name.clone(), to_proto(value)?)))
        .collect()
}

/// "Only if the document's `update_time` is still this."
pub(crate) fn precondition(base: Timestamp) -> pb::Precondition {
    pb::Precondition {
        condition_type: Some(pb::precondition::ConditionType::UpdateTime(
            prost_types::Timestamp {
                seconds: base.seconds(),
                nanos: i32::try_from(base.nanos()).unwrap_or(0),
            },
        )),
    }
}

/// The write that applies `writes` to the document named `name`, leaving everything they do not
/// name as it is, only if its `update_time` is still `base`.
pub(crate) fn masked_update(
    name: String,
    writes: &[FieldWrite],
    base: Timestamp,
) -> Result<pb::Write, Error> {
    let mut set = Fields::new();
    for write in writes {
        if let Some(value) = &write.value {
            place(&mut set, write.path.segments(), value.clone());
        }
    }
    Ok(pb::Write {
        update_mask: Some(pb::DocumentMask {
            field_paths: writes.iter().map(|w| w.path.to_string()).collect(),
        }),
        current_document: Some(precondition(base)),
        operation: Some(pb::write::Operation::Update(pb::Document {
            name,
            fields: proto_fields(&set)?,
            ..Default::default()
        })),
        ..Default::default()
    })
}

impl Client {
    /// The document at `path` (`orders/ord_1`), or `None` if there is none.
    ///
    /// # Errors
    /// The server refused, or a value could not be converted.
    pub async fn get_document(&mut self, path: &str) -> Result<Option<Document>, Error> {
        let request = pb::GetDocumentRequest {
            name: self.target().resource(path.trim_matches('/')),
            ..Default::default()
        };
        let request = self.request(request).await?;
        match self.grpc.get_document(request).await {
            Ok(reply) => Ok(Some(document_from_proto(reply.into_inner())?)),
            Err(status) => match Error::from(status) {
                Error::Status {
                    failure: Failure::NotFound,
                    ..
                } => Ok(None),
                other => Err(other),
            },
        }
    }

    /// Apply `writes` to the document at `path` in one commit, leaving everything they do not
    /// name as it is, but only if the document's `update_time` is still `base`. Returns the
    /// document's new `update_time`.
    ///
    /// # Errors
    /// `FailedPrecondition` if the document changed or is gone since `base`: nothing was written.
    /// `DeadlineExceeded` or `Unavailable` leave the outcome unknown. Otherwise the server
    /// refused, or a value cannot be written.
    pub async fn update_fields(
        &mut self,
        path: &str,
        writes: &[FieldWrite],
        base: Timestamp,
    ) -> Result<Timestamp, Error> {
        let name = self.target().resource(path.trim_matches('/'));
        let write = masked_update(name, writes, base)?;
        self.commit_one(write).await
    }

    /// Create the document at `path` with `fields`, only if there is no document there.
    ///
    /// # Errors
    /// `AlreadyExists` if there is one: nothing was written.
    pub async fn create_document(
        &mut self,
        path: &str,
        fields: &Fields,
    ) -> Result<Timestamp, Error> {
        let write = pb::Write {
            current_document: Some(pb::Precondition {
                condition_type: Some(pb::precondition::ConditionType::Exists(false)),
            }),
            operation: Some(pb::write::Operation::Update(pb::Document {
                name: self.target().resource(path.trim_matches('/')),
                fields: proto_fields(fields)?,
                ..Default::default()
            })),
            ..Default::default()
        };
        self.commit_one(write).await
    }

    /// Commit one write and return the time the server gave it.
    async fn commit_one(&mut self, write: pb::Write) -> Result<Timestamp, Error> {
        let request = pb::CommitRequest {
            database: self.target().database_name(),
            writes: vec![write],
            ..Default::default()
        };
        let request = self.request(request).await?;
        let reply = self.grpc.commit(request).await?.into_inner();
        let stamp = reply
            .write_results
            .into_iter()
            .next()
            .and_then(|result| result.update_time)
            .or(reply.commit_time)
            .ok_or_else(|| Error::Endpoint("the commit reported no time".to_owned()))?;
        Ok(timestamp(stamp)?)
    }

    /// Delete the document at `path`, but only if its `update_time` is still `base`. Documents in
    /// its subcollections are not touched: they stay, under a document that no longer exists.
    ///
    /// # Errors
    /// `FailedPrecondition` or `NotFound` if the document changed or is gone since `base`:
    /// nothing was deleted. `DeadlineExceeded` or `Unavailable` leave the outcome unknown.
    pub async fn delete_document(&mut self, path: &str, base: Timestamp) -> Result<(), Error> {
        let write = pb::Write {
            current_document: Some(precondition(base)),
            operation: Some(pb::write::Operation::Delete(
                self.target().resource(path.trim_matches('/')),
            )),
            ..Default::default()
        };
        let request = pb::CommitRequest {
            database: self.target().database_name(),
            writes: vec![write],
            ..Default::default()
        };
        let request = self.request(request).await?;
        let _reply = self.grpc.commit(request).await?;
        Ok(())
    }
}
