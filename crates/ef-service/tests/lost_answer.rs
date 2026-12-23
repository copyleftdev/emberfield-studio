//! Witnesses for a write whose answer never arrives. A small proxy stands between the service
//! and the emulator and, when told to, loses the answer to a commit: either after passing the
//! commit on (the write happened) or without passing it on (it did not). Skipped without
//! `EF_EMULATOR_HOST`.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::disallowed_methods,
    unused_results,
    reason = "test helpers; the emulator address comes from the environment"
)]

use axum::body::{Body, Bytes};
use axum::extract::{Request as HttpRequest, State};
use axum::http::{HeaderMap, HeaderValue, Response as HttpResponse};
use ef_api::{ErrorKind, Request, Response};
use ef_service::{Env, Service};
use ef_store::Store;
use http_body_util::{BodyExt, Full};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

const PASS: u8 = 0;
/// Pass the commit on, then lose its answer.
const LOSE_ANSWER: u8 = 1;
/// Lose the commit itself.
const LOSE_REQUEST: u8 = 2;
/// Pass the commit on, then answer with a stream that ends with no status: what a connection
/// that breaks mid-call looks like to the client.
const CUT_ANSWER: u8 = 3;

#[derive(Clone)]
struct Proxy {
    upstream: String,
    mode: Arc<AtomicU8>,
    http: reqwest::Client,
}

fn unavailable() -> HttpResponse<Body> {
    HttpResponse::builder()
        .header("content-type", "application/grpc")
        .header("grpc-status", "14")
        .header("grpc-message", "lost by the test proxy")
        .body(Body::empty())
        .unwrap()
}

async fn forward(State(proxy): State<Proxy>, request: HttpRequest) -> HttpResponse<Body> {
    let path = request.uri().path().to_owned();
    let commit = path.ends_with("/Commit") || path.ends_with("/BatchWrite");
    let mode = proxy.mode.load(Ordering::SeqCst);
    if commit && mode == LOSE_REQUEST {
        return unavailable();
    }
    let headers = request.headers().clone();
    let body = request.into_body().collect().await.unwrap().to_bytes();
    let mut upstream = proxy
        .http
        .post(format!("http://{}{path}", proxy.upstream))
        .body(body);
    for (name, value) in &headers {
        if name != "host" && name != "content-length" {
            upstream = upstream.header(name, value);
        }
    }
    let reply = upstream.send().await.unwrap();
    if commit && mode == LOSE_ANSWER {
        return unavailable();
    }
    if commit && mode == CUT_ANSWER {
        return HttpResponse::builder()
            .header("content-type", "application/grpc")
            .body(Body::empty())
            .unwrap();
    }
    // An error comes back with its status in the headers; an answer needs it after the body.
    let failed = reply.headers().get("grpc-status").cloned();
    let message = reply.headers().get("grpc-message").cloned();
    let bytes: Bytes = reply.bytes().await.unwrap();
    let mut out = HttpResponse::builder().header("content-type", "application/grpc");
    if let Some(status) = failed {
        out = out.header("grpc-status", status);
        if let Some(message) = message {
            out = out.header("grpc-message", message);
        }
        return out.body(Body::empty()).unwrap();
    }
    let mut trailers = HeaderMap::new();
    trailers.insert("grpc-status", HeaderValue::from_static("0"));
    let body = Full::new(bytes).with_trailers(async move { Some(Ok(trailers)) });
    out.body(Body::new(body)).unwrap()
}

/// Start the proxy; returns its address and the switch for what it loses.
async fn proxy(upstream: String) -> (String, Arc<AtomicU8>) {
    let mode = Arc::new(AtomicU8::new(PASS));
    let state = Proxy {
        upstream,
        mode: Arc::clone(&mode),
        http: reqwest::Client::builder()
            .http2_prior_knowledge()
            .build()
            .unwrap(),
    };
    let app = axum::Router::new().fallback(forward).with_state(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (address, mode)
}

/// Write `scratch/{id}` over the emulator's REST interface.
async fn put(host: &str, id: &str, n: i64) {
    let url = format!(
        "http://{host}/v1/projects/demo-emberfield/databases/(default)/documents/scratch/{id}"
    );
    let body = serde_json::json!({"fields": {"n": {"integerValue": n.to_string()}}});
    let reply = reqwest::Client::new()
        .patch(url)
        .bearer_auth("owner")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert!(reply.status().is_success());
}

async fn read(service: &Service) -> Option<ef_api::Document> {
    let get = Request::GetDocument {
        path: "scratch/lost".into(),
    };
    match service.handle(get).await {
        Response::Document(doc) => doc,
        other => panic!("{other:?}"),
    }
}

/// A bulk write of one document: set `n` to 3 in `scratch/lost`.
fn bulk_set(base_update_time: String) -> Request {
    Request::BulkWrite {
        items: vec![ef_api::BulkItem {
            path: "scratch/lost".into(),
            base_update_time,
            writes: Some(vec![ef_api::FieldWrite {
                path: vec!["n".into()],
                value: Some(serde_json::json!({"integerValue": "3"})),
            }]),
        }],
    }
}

fn kind(response: &Response) -> (ErrorKind, String) {
    match response {
        Response::Error(error) => (error.kind, error.message.clone()),
        other => panic!("expected an error, got {other:?}"),
    }
}

#[tokio::test]
async fn a_lost_answer_is_never_reported_as_a_failure_or_a_success_it_cannot_know() {
    let Ok(host) = std::env::var("EF_EMULATOR_HOST") else {
        eprintln!("skipped: EF_EMULATOR_HOST is not set");
        return;
    };
    put(&host, "lost", 1).await;
    let (through, mode) = proxy(host.clone()).await;
    let service = Service::new(
        Store::in_memory().unwrap(),
        Env {
            emulator_host: Some(through.clone()),
            temp_dir: std::env::temp_dir(),
            ..Env::default()
        },
    );
    let connect = Request::ConnectEmulator {
        host: through,
        project: "demo-emberfield".into(),
        database: "(default)".into(),
    };
    assert!(matches!(service.handle(connect).await, Response::Status(_)));
    let base = read(&service).await.unwrap().update_time.unwrap();
    let write = Request::WriteDocument {
        path: "scratch/lost".into(),
        writes: vec![ef_api::FieldWrite {
            path: vec!["n".into()],
            value: Some(serde_json::json!({"integerValue": "2"})),
        }],
        base_update_time: base.clone(),
    };
    let delete = |base: String| Request::DeleteDocument {
        path: "scratch/lost".into(),
        base_update_time: base,
    };

    // The commit is lost on the way: nothing happened, and the service does not claim it did.
    mode.store(LOSE_REQUEST, Ordering::SeqCst);
    assert_eq!(
        kind(&service.handle(write.clone()).await).0,
        ErrorKind::OutcomeUnknown
    );
    let (unknown, message) = kind(&service.handle(delete(base.clone())).await);
    assert_eq!(unknown, ErrorKind::OutcomeUnknown);
    assert!(message.contains("still there"), "{message}");
    assert_eq!(
        read(&service).await.unwrap().update_time,
        Some(base.clone())
    );

    // The write is applied but its answer is lost: unknown, and a read shows it went through.
    mode.store(LOSE_ANSWER, Ordering::SeqCst);
    assert_eq!(
        kind(&service.handle(write).await).0,
        ErrorKind::OutcomeUnknown
    );
    let moved = read(&service).await.unwrap();
    assert_eq!(
        moved.fields.get("n"),
        Some(&serde_json::json!({"integerValue": "2"}))
    );
    assert_ne!(moved.update_time, Some(base));

    // The same for a bulk write: unknown for every document in it, and it did go through.
    let bulk = bulk_set(moved.update_time.clone().unwrap());
    assert_eq!(
        kind(&service.handle(bulk).await).0,
        ErrorKind::OutcomeUnknown
    );
    let moved = read(&service).await.unwrap();
    assert_eq!(
        moved.fields.get("n"),
        Some(&serde_json::json!({"integerValue": "3"}))
    );

    // The delete is applied but its answer is lost: the service looks, and says how it knows.
    let gone = service.handle(delete(moved.update_time.unwrap())).await;
    assert_eq!(gone, Response::Deleted { found_gone: true });
    assert_eq!(read(&service).await, None);
}

#[tokio::test]
async fn an_answer_cut_short_is_an_unknown_outcome_and_the_write_went_through() {
    let Ok(host) = std::env::var("EF_EMULATOR_HOST") else {
        eprintln!("skipped: EF_EMULATOR_HOST is not set");
        return;
    };
    put(&host, "cut", 1).await;
    let (through, mode) = proxy(host.clone()).await;
    let service = Service::new(
        Store::in_memory().unwrap(),
        Env {
            emulator_host: Some(through.clone()),
            temp_dir: std::env::temp_dir(),
            ..Env::default()
        },
    );
    let connect = Request::ConnectEmulator {
        host: through,
        project: "demo-emberfield".into(),
        database: "(default)".into(),
    };
    assert!(matches!(service.handle(connect).await, Response::Status(_)));
    let get = || Request::GetDocument {
        path: "scratch/cut".into(),
    };
    let Response::Document(Some(before)) = service.handle(get()).await else {
        panic!()
    };
    let write = Request::WriteDocument {
        path: "scratch/cut".into(),
        writes: vec![ef_api::FieldWrite {
            path: vec!["n".into()],
            value: Some(serde_json::json!({"integerValue": "2"})),
        }],
        base_update_time: before.update_time.clone().unwrap(),
    };
    mode.store(CUT_ANSWER, Ordering::SeqCst);
    let (unknown, message) = kind(&service.handle(write).await);
    assert_eq!(unknown, ErrorKind::OutcomeUnknown, "{message}");
    let Response::Document(Some(after)) = service.handle(get()).await else {
        panic!()
    };
    assert_eq!(
        after.fields.get("n"),
        Some(&serde_json::json!({"integerValue": "2"}))
    );
}
