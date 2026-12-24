//! Firestore over gRPC.
//!
//! This is the only crate that knows tonic, the generated protos or Google's endpoints. Everything
//! it returns is in `ef-value` terms: a document's fields are typed values converted from the proto
//! with nothing coerced.

#![forbid(unsafe_code)]

mod auth;
mod bulk;
mod client;
mod convert;
mod error;
mod google;
mod listen;
pub mod pipeline;
pub use listen::{Change, Listener};
mod query;
pub use bulk::{BulkOutcome, BulkWrite, MAX_BATCH};
mod write;
pub use write::FieldWrite;

pub use auth::{Clock, Credential, Endpoints, ServiceAccountKey, TokenSource, UserCredential};
pub use client::{
    Client, CollectionPage, Deadlines, Document, Listed, NamePage, QueryPage, Target,
};
pub use convert::{ConvertError, from_proto, to_proto};
pub use error::{Error, Failure};
pub use google::{
    Database, DatabaseMode, Edition, Google, Index, IndexField, Indexes, PERMISSIONS, Project,
    Projects,
};
pub use query::{QueryRun, Stats};
