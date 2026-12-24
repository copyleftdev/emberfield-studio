//! One connection to one database.

use crate::auth::TokenSource;
use crate::convert::fields_from_proto;
use crate::{ConvertError, Error};
use core::time::Duration;
use ef_value::{Fields, Timestamp};
use gcloud_sdk::google::firestore::v1 as pb;
use pb::firestore_client::FirestoreClient;
use std::sync::Arc;
use tonic::metadata::{Ascii, MetadataValue};
use tonic::transport::{Channel, ClientTlsConfig};

/// The database a connection is scoped to. Every request names it; nothing is inferred.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Target {
    /// The Google Cloud project ID.
    pub project: String,
    /// The database ID; the default database is literally `(default)`.
    pub database: String,
}

impl Target {
    /// `projects/{project}/databases/{database}`.
    #[must_use]
    pub fn database_name(&self) -> String {
        format!("projects/{}/databases/{}", self.project, self.database)
    }

    /// The resource name of the document root, the parent of top-level collections.
    #[must_use]
    pub fn documents_root(&self) -> String {
        format!("{}/documents", self.database_name())
    }

    /// The resource name of the document or collection at `path` (`orders/ord_1`).
    #[must_use]
    pub fn resource(&self, path: &str) -> String {
        format!("{}/{}", self.documents_root(), path.trim_matches('/'))
    }

    /// The path below the document root for a resource name of this database, if it is one.
    #[must_use]
    pub fn relative<'a>(&self, name: &'a str) -> Option<&'a str> {
        name.strip_prefix(self.documents_root().as_str())?
            .strip_prefix('/')
    }
}

/// A document as the server returned it.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    /// The full resource name.
    pub name: String,
    /// The typed fields.
    pub fields: Fields,
    /// When the document was created, if the server said.
    pub create_time: Option<Timestamp>,
    /// When the document last changed: the token for a concurrency precondition.
    pub update_time: Option<Timestamp>,
}

/// One page of collection IDs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CollectionPage {
    /// The collection IDs on this page.
    pub ids: Vec<String>,
    /// The token for the next page; `None` at the end.
    pub next_page_token: Option<String>,
}

/// The documents one query run returned.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryPage {
    /// The documents, in the server's order.
    pub documents: Vec<Document>,
    /// The snapshot time the server read at, if it said.
    pub read_time: Option<Timestamp>,
}

/// How a connection proves who it is.
#[derive(Debug, Clone)]
pub(crate) enum Auth {
    /// The emulator's administrator token.
    Emulator,
    /// A Google credential: a person's or a service account's.
    Google(Arc<TokenSource>),
}

/// A document named by a listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// Its full resource name.
    pub name: String,
    /// When it last changed; `None` for a missing document that only has documents below it.
    pub update_time: Option<Timestamp>,
    /// Its fields, when the listing asked for them; empty otherwise.
    pub fields: Fields,
}

/// One page of [`Client::list_names`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamePage {
    /// The documents, in name order.
    pub documents: Vec<Listed>,
    /// The token for the next page, if there is one.
    pub next_page_token: Option<String>,
}

/// How long a call may take before it is given up on. Without one, a server that keeps the
/// connection open and never answers holds a write open for good.
///
/// The defaults are Google's own [P]: the timeouts its client libraries are generated with, in
/// `google/firestore/v1/firestore_grpc_service_config.json` of googleapis. 60 s for `Commit`,
/// `BatchWrite`, `GetDocument`, `ListDocuments` and `ListCollectionIds`; 300 s for `RunQuery`,
/// `RunAggregationQuery` and `BatchGetDocuments`. `Listen` is a stream that stays open, with
/// 86,400 s there, and gets none here.
///
/// Google's configuration also retries; this client does not. A write that got no answer is
/// reported as an unknown outcome and the person decides, because a second attempt would meet
/// the first one's result as a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deadlines {
    /// For a write, a read of one document, and a listing.
    pub call: Duration,
    /// For a query, an aggregation, and a read of many documents.
    pub query: Duration,
}

impl Default for Deadlines {
    fn default() -> Self {
        Self {
            call: Duration::from_secs(60),
            query: Duration::from_secs(300),
        }
    }
}

/// A connection to one database.
#[derive(Debug, Clone)]
pub struct Client {
    pub(crate) grpc: FirestoreClient<Channel>,
    pub(crate) target: Target,
    pub(crate) auth: Auth,
    pub(crate) deadlines: Deadlines,
}

pub(crate) fn header(value: &str) -> Result<MetadataValue<Ascii>, Error> {
    value
        .parse()
        .map_err(|_| Error::Endpoint("a request header holds a character it may not".to_owned()))
}

/// What to say when an address cannot be made into an endpoint at all.
fn not_an_address(error: &dyn std::fmt::Display) -> String {
    format!(
        "That is not an address a connection can be made to ({error}). Write a host and a port, like 127.0.0.1:8080."
    )
}

/// A channel to `endpoint`. An `https` endpoint is verified against the bundled web roots; a plain
/// `http` one is only ever a local stand-in.
pub(crate) async fn channel_to(endpoint: &str) -> Result<Channel, Error> {
    let mut channel = Channel::from_shared(endpoint.to_owned())
        .map_err(|e| Error::Endpoint(not_an_address(&e)))?;
    if endpoint.starts_with("https://") {
        channel = channel
            .tls_config(ClientTlsConfig::new().with_webpki_roots())
            .map_err(|e| Error::Endpoint(not_an_address(&e)))?;
    }
    channel
        .connect()
        .await
        .map_err(|e| Error::Connect(e.to_string()))
}

impl Client {
    /// Connect to a Firestore emulator at `host` (`127.0.0.1:8080`, no scheme) over plaintext.
    /// The emulator treats `Bearer owner` as an administrator, which listing collections needs.
    ///
    /// # Errors
    /// The host is not an address, or nothing answers there.
    pub async fn emulator(host: &str, target: Target) -> Result<Self, Error> {
        let endpoint = Channel::from_shared(format!("http://{host}"))
            .map_err(|e| Error::Endpoint(not_an_address(&e)))?;
        let channel = endpoint
            .connect()
            .await
            .map_err(|e| Error::Connect(e.to_string()))?;
        Ok(Self {
            grpc: FirestoreClient::new(channel),
            target,
            auth: Auth::Emulator,
            deadlines: Deadlines::default(),
        })
    }

    /// Connect to Firestore at `endpoint` (`https://firestore.googleapis.com`) with a Google
    /// credential. An `https` endpoint is verified against the bundled web roots; a plain `http` one
    /// is only ever a local fake in a test.
    ///
    /// # Errors
    /// The endpoint is not an address, or nothing answers there.
    pub(crate) async fn google(
        endpoint: &str,
        target: Target,
        tokens: Arc<TokenSource>,
    ) -> Result<Self, Error> {
        let channel = channel_to(endpoint).await?;
        Ok(Self {
            grpc: FirestoreClient::new(channel),
            target,
            auth: Auth::Google(tokens),
            deadlines: Deadlines::default(),
        })
    }

    /// The same connection with other deadlines. For a test, which cannot wait a minute.
    #[must_use]
    pub const fn with_deadlines(mut self, deadlines: Deadlines) -> Self {
        self.deadlines = deadlines;
        self
    }

    /// [`Client::headed`] with the deadline of a write, a single read or a listing.
    pub(crate) async fn request<T>(&self, message: T) -> Result<tonic::Request<T>, Error> {
        let mut request = self.headed(message).await?;
        request.set_timeout(self.deadlines.call);
        Ok(request)
    }

    /// [`Client::headed`] with the deadline of a query or a read of many documents.
    pub(crate) async fn query_request<T>(&self, message: T) -> Result<tonic::Request<T>, Error> {
        let mut request = self.headed(message).await?;
        request.set_timeout(self.deadlines.query);
        Ok(request)
    }

    /// Wrap a message with the headers every call carries: who is asking, and which database the
    /// call is for (Google routes on it; a named database is not found without it). No deadline:
    /// that is for the caller to choose, and a stream that stays open has none.
    pub(crate) async fn headed<T>(&self, message: T) -> Result<tonic::Request<T>, Error> {
        let mut request = tonic::Request::new(message);
        let metadata = request.metadata_mut();
        let routing = format!(
            "project_id={}&database_id={}",
            self.target.project, self.target.database
        );
        drop(metadata.insert("x-goog-request-params", header(&routing)?));
        match &self.auth {
            Auth::Emulator => {
                drop(metadata.insert("authorization", MetadataValue::from_static("Bearer owner")));
            }
            Auth::Google(tokens) => {
                let token = tokens.token().await?;
                drop(metadata.insert("authorization", header(&format!("Bearer {token}"))?));
                if let Some(project) = tokens.credential().quota_project() {
                    drop(metadata.insert("x-goog-user-project", header(project)?));
                }
            }
        }
        Ok(request)
    }

    /// The database this connection is scoped to.
    #[must_use]
    pub const fn target(&self) -> &Target {
        &self.target
    }

    /// One page of the collection IDs under the document root (`parent` is `None`) or under the
    /// document at `parent` (`orders/ord_1`). The server chooses the page size.
    ///
    /// # Errors
    /// The server refused; listing collections needs `datastore.entities.list`.
    pub async fn list_collection_ids(
        &mut self,
        parent: Option<&str>,
        page_token: Option<String>,
    ) -> Result<CollectionPage, Error> {
        let parent =
            parent.map_or_else(|| self.target.documents_root(), |p| self.target.resource(p));
        let request = pb::ListCollectionIdsRequest {
            parent,
            page_token: page_token.unwrap_or_default(),
            ..Default::default()
        };
        let request = self.request(request).await?;
        let reply = self.grpc.list_collection_ids(request).await?.into_inner();
        let next = Some(reply.next_page_token).filter(|token| !token.is_empty());
        Ok(CollectionPage {
            ids: reply.collection_ids,
            next_page_token: next,
        })
    }

    /// One page of the documents of the collection at `collection`, names and update times
    /// only, in name order. Unlike a query this also returns each missing document: one never
    /// written, or deleted, that still has documents below it. Those come with no update time.
    /// Each document returned is billed as a read.
    ///
    /// # Errors
    /// The server refused.
    pub async fn list_names(
        &mut self,
        collection: &str,
        page_size: i32,
        page_token: Option<String>,
    ) -> Result<NamePage, Error> {
        self.listing(collection, page_size, page_token, false).await
    }

    /// [`Client::list_names`] with each document's fields. A document costs one read either
    /// way; this is for a caller that must know what the documents hold.
    ///
    /// # Errors
    /// The server refused, or a value could not be converted.
    pub async fn list_whole(
        &mut self,
        collection: &str,
        page_size: i32,
        page_token: Option<String>,
    ) -> Result<NamePage, Error> {
        self.listing(collection, page_size, page_token, true).await
    }

    async fn listing(
        &mut self,
        collection: &str,
        page_size: i32,
        page_token: Option<String>,
        whole: bool,
    ) -> Result<NamePage, Error> {
        let trimmed = collection.trim_matches('/');
        let (parent, id) = match trimmed.rsplit_once('/') {
            Some((document, id)) => (self.target.resource(document), id),
            None => (self.target.documents_root(), trimmed),
        };
        let request = pb::ListDocumentsRequest {
            parent,
            collection_id: id.to_owned(),
            page_size,
            page_token: page_token.unwrap_or_default(),
            // A mask with no paths: no field is sent back.
            mask: (!whole).then(|| pb::DocumentMask {
                field_paths: Vec::new(),
            }),
            show_missing: true,
            ..Default::default()
        };
        let request = self.request(request).await?;
        let reply = self.grpc.list_documents(request).await?.into_inner();
        let mut documents = Vec::new();
        for document in reply.documents {
            documents.push(Listed {
                name: document.name,
                update_time: document.update_time.map(timestamp).transpose()?,
                fields: fields_from_proto(document.fields)?,
            });
        }
        Ok(NamePage {
            documents,
            next_page_token: Some(reply.next_page_token).filter(|token| !token.is_empty()),
        })
    }

    /// The first `limit` documents of the collection at `collection` (`orders`, or
    /// `orders/ord_1/items`), in document-name order.
    ///
    /// # Errors
    /// The path is not a collection path, the server refused, or a value could not be converted.
    pub async fn scan(&mut self, collection: &str, limit: i32) -> Result<QueryPage, Error> {
        let trimmed = collection.trim_matches('/');
        let (parent, id) = match trimmed.rsplit_once('/') {
            Some((document, id)) => (self.target.resource(document), id),
            None => (self.target.documents_root(), trimmed),
        };
        let query = pb::StructuredQuery {
            from: vec![pb::structured_query::CollectionSelector {
                collection_id: id.to_owned(),
                all_descendants: false,
            }],
            limit: Some(limit),
            ..Default::default()
        };
        let request = pb::RunQueryRequest {
            parent,
            query_type: Some(pb::run_query_request::QueryType::StructuredQuery(query)),
            ..Default::default()
        };
        let request = self.query_request(request).await?;
        let mut stream = self.grpc.run_query(request).await?.into_inner();
        let mut page = QueryPage {
            documents: Vec::new(),
            read_time: None,
        };
        while let Some(reply) = stream.message().await? {
            if let Some(stamp) = reply.read_time {
                page.read_time = Some(timestamp(stamp)?);
            }
            if let Some(document) = reply.document {
                page.documents.push(document_from_proto(document)?);
            }
        }
        Ok(page)
    }
}

pub(crate) fn timestamp(stamp: prost_types::Timestamp) -> Result<Timestamp, ConvertError> {
    let nanos = u32::try_from(stamp.nanos).map_err(|_| ConvertError::Timestamp)?;
    Timestamp::new(stamp.seconds, nanos).map_err(|_| ConvertError::Timestamp)
}

pub(crate) fn document_from_proto(document: pb::Document) -> Result<Document, ConvertError> {
    Ok(Document {
        name: document.name,
        fields: fields_from_proto(document.fields)?,
        create_time: document.create_time.map(timestamp).transpose()?,
        update_time: document.update_time.map(timestamp).transpose()?,
    })
}
