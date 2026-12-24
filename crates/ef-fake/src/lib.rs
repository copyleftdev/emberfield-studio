//! A stand-in for Google's gRPC services, small enough to read in one sitting: a unary call is
//! one length-prefixed protobuf message each way over HTTP/2, with the status in trailers. Tests
//! and the development shell serve the calls discovery makes (projects, databases, indexes) with
//! this, so the app's real client code runs against them unchanged.

use axum::body::{Body, Bytes};
use axum::http::{HeaderMap, HeaderValue, Response, StatusCode};
use http_body_util::{BodyExt as _, Full};

pub use gcloud_sdk::google::cloud::resourcemanager::v3 as resourcemanager;
pub use gcloud_sdk::google::firestore::admin::v1 as admin;
pub use gcloud_sdk::google::iam::v1 as iam;

/// The path of `SearchProjects`.
pub const SEARCH_PROJECTS: &str = "/google.cloud.resourcemanager.v3.Projects/SearchProjects";
/// The path of `TestIamPermissions` on a project.
pub const TEST_PERMISSIONS: &str = "/google.cloud.resourcemanager.v3.Projects/TestIamPermissions";
/// The path of `ListDatabases`.
pub const LIST_DATABASES: &str = "/google.firestore.admin.v1.FirestoreAdmin/ListDatabases";
/// The path of `ListIndexes`.
pub const LIST_INDEXES: &str = "/google.firestore.admin.v1.FirestoreAdmin/ListIndexes";

/// gRPC status codes a stand-in answers with.
pub mod code {
    /// `INVALID_ARGUMENT`
    pub const INVALID_ARGUMENT: u8 = 3;
    /// `NOT_FOUND`
    pub const NOT_FOUND: u8 = 5;
    /// `PERMISSION_DENIED`
    pub const PERMISSION_DENIED: u8 = 7;
    /// `UNAUTHENTICATED`
    pub const UNAUTHENTICATED: u8 = 16;
}

/// A refusal: a gRPC status code and its message.
pub type Refusal = (u8, String);

/// The most bytes read of one request. A bound: discovery requests are a few dozen bytes.
const MAX_REQUEST: usize = 64 * 1024;

fn refuse(code: u8, message: &str) -> Response<Body> {
    // A refusal is "trailers only": the status travels in the headers and there is no body.
    let safe: String = message
        .chars()
        .map(|c| {
            if c.is_ascii_graphic() || c == ' ' {
                c
            } else {
                '?'
            }
        })
        .filter(|c| *c != '%')
        .collect();
    let mut response = Response::new(Body::empty());
    *response.status_mut() = StatusCode::OK;
    let headers = response.headers_mut();
    drop(headers.insert("content-type", HeaderValue::from_static("application/grpc")));
    drop(headers.insert("grpc-status", HeaderValue::from(u16::from(code))));
    if let Ok(value) = HeaderValue::from_str(&safe) {
        drop(headers.insert("grpc-message", value));
    }
    response
}

/// Answer one unary gRPC call: decode the request, let `handle` decide, encode what it returns.
pub async fn unary<Req, Res, F>(request: axum::extract::Request, handle: F) -> Response<Body>
where
    Req: prost::Message + Default,
    Res: prost::Message,
    F: FnOnce(&HeaderMap, Req) -> Result<Res, Refusal>,
{
    let (parts, body) = request.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, MAX_REQUEST).await else {
        return refuse(code::INVALID_ARGUMENT, "the request could not be read");
    };
    // One frame: a compression flag, a four-byte length, then the message.
    let Some(message) = bytes.get(5..) else {
        return refuse(code::INVALID_ARGUMENT, "the request has no frame");
    };
    let Ok(decoded) = Req::decode(message) else {
        return refuse(
            code::INVALID_ARGUMENT,
            "the request is not the expected message",
        );
    };
    let answer = match handle(&parts.headers, decoded) {
        Ok(answer) => answer.encode_to_vec(),
        Err((code, message)) => return refuse(code, &message),
    };
    let Ok(length) = u32::try_from(answer.len()) else {
        return refuse(code::INVALID_ARGUMENT, "the answer is too large");
    };
    let mut frame = Vec::with_capacity(answer.len() + 5);
    frame.push(0);
    frame.extend_from_slice(&length.to_be_bytes());
    frame.extend_from_slice(&answer);
    let mut trailers = HeaderMap::new();
    drop(trailers.insert("grpc-status", HeaderValue::from_static("0")));
    let body = Full::new(Bytes::from(frame))
        .with_trailers(async move { Some(Ok::<_, std::convert::Infallible>(trailers)) });
    let mut response = Response::new(Body::new(body));
    drop(
        response
            .headers_mut()
            .insert("content-type", HeaderValue::from_static("application/grpc")),
    );
    response
}

/// An active project.
#[must_use]
pub fn project(id: &str, name: &str) -> resourcemanager::Project {
    resourcemanager::Project {
        name: format!("projects/{id}"),
        project_id: id.to_owned(),
        display_name: name.to_owned(),
        state: resourcemanager::project::State::Active.into(),
        ..Default::default()
    }
}

/// A database of `project`. `edition` is `None` when the server does not state one.
#[must_use]
pub fn database(
    project: &str,
    id: &str,
    kind: admin::database::DatabaseType,
    edition: Option<admin::database::DatabaseEdition>,
    location: &str,
) -> admin::Database {
    admin::Database {
        name: format!("projects/{project}/databases/{id}"),
        location_id: location.to_owned(),
        r#type: kind.into(),
        database_edition: edition.map_or(0, i32::from),
        ..Default::default()
    }
}

/// How one field of an index is indexed.
#[derive(Debug, Clone, Copy)]
pub enum Mode {
    /// Ascending order.
    Ascending,
    /// Descending order.
    Descending,
    /// Array membership.
    Contains,
    /// A vector of this many dimensions.
    Vector(i32),
}

/// A composite index named by its full resource `name`
/// (`projects/p/databases/d/collectionGroups/c/indexes/i`).
#[must_use]
pub fn index(name: &str, group: bool, ready: bool, fields: &[(&str, Mode)]) -> admin::Index {
    use admin::index::index_field::{ArrayConfig, Order, ValueMode, VectorConfig};
    use admin::index::{IndexField, QueryScope, State};
    admin::Index {
        name: name.to_owned(),
        query_scope: if group {
            QueryScope::CollectionGroup
        } else {
            QueryScope::Collection
        }
        .into(),
        state: if ready { State::Ready } else { State::Creating }.into(),
        fields: fields
            .iter()
            .map(|(path, mode)| IndexField {
                field_path: (*path).to_owned(),
                value_mode: Some(match mode {
                    Mode::Ascending => ValueMode::Order(Order::Ascending.into()),
                    Mode::Descending => ValueMode::Order(Order::Descending.into()),
                    Mode::Contains => ValueMode::ArrayConfig(ArrayConfig::Contains.into()),
                    Mode::Vector(dimension) => ValueMode::VectorConfig(VectorConfig {
                        dimension: *dimension,
                        r#type: None,
                    }),
                }),
            })
            .collect(),
        ..Default::default()
    }
}
