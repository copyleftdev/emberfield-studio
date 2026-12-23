//! Witnesses for sign-in and discovery, against local fakes of Google's endpoints. No real
//! credential and no network beyond this machine.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    unused_results,
    reason = "test helpers"
)]

use aws_lc_rs::encoding::AsDer as _;
use aws_lc_rs::signature::KeyPair as _;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Form, Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use ef_gcp::{Clock, Credential, DatabaseMode, Edition, Endpoints, Error, Failure, Google};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Fake {
    refreshes: AtomicUsize,
    /// The public key assertions must verify against, when a service account is under test.
    public_key: Mutex<Vec<u8>>,
    /// The claims of each verified assertion.
    claims: Mutex<Vec<Value>>,
    /// The `x-goog-user-project` header of each discovery call.
    quota: Mutex<Vec<Option<String>>>,
}

async fn token(
    State(fake): State<Arc<Fake>>,
    Form(form): Form<BTreeMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    fake.refreshes.fetch_add(1, Ordering::SeqCst);
    if form["grant_type"] == "urn:ietf:params:oauth:grant-type:jwt-bearer" {
        return service_account_token(&fake, &form["assertion"]);
    }
    assert_eq!(form["grant_type"], "refresh_token");
    assert_eq!(form["client_id"], "client-1");
    if form["refresh_token"] == "revoked" {
        let body = json!({"error": "invalid_grant", "error_description": "Token has been expired or revoked."});
        return (StatusCode::BAD_REQUEST, Json(body));
    }
    (
        StatusCode::OK,
        Json(json!({"access_token": "tok-1", "expires_in": 3599, "token_type": "Bearer"})),
    )
}

/// Verify an assertion as Google would: RS256 over `header.claims` with the account's public key.
fn service_account_token(fake: &Fake, assertion: &str) -> (StatusCode, Json<Value>) {
    let parts: Vec<&str> = assertion.split('.').collect();
    assert_eq!(parts.len(), 3);
    let signed = format!("{}.{}", parts[0], parts[1]);
    let signature = URL_SAFE_NO_PAD.decode(parts[2]).unwrap();
    let public = fake.public_key.lock().unwrap().clone();
    let key = aws_lc_rs::signature::UnparsedPublicKey::new(
        &aws_lc_rs::signature::RSA_PKCS1_2048_8192_SHA256,
        public,
    );
    if key.verify(signed.as_bytes(), &signature).is_err() {
        let body = json!({"error": "invalid_grant", "error_description": "Invalid JWT Signature."});
        return (StatusCode::BAD_REQUEST, Json(body));
    }
    let header: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0]).unwrap()).unwrap();
    assert_eq!(
        header,
        json!({"alg": "RS256", "typ": "JWT", "kid": "key-7"})
    );
    let claims: Value = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).unwrap()).unwrap();
    fake.claims.lock().unwrap().push(claims);
    (
        StatusCode::OK,
        Json(json!({"access_token": "tok-1", "expires_in": 3599, "token_type": "Bearer"})),
    )
}

/// A fresh RSA key as a service account key file, and its public half.
fn key_file(token_uri: &str) -> (String, Vec<u8>) {
    let pair = aws_lc_rs::rsa::KeyPair::generate(aws_lc_rs::rsa::KeySize::Rsa2048).unwrap();
    let der: aws_lc_rs::encoding::Pkcs8V1Der<'_> = pair.as_der().unwrap();
    let pem = format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
        STANDARD.encode(der.as_ref())
    );
    let file = json!({
        "type": "service_account", "project_id": "alpha", "private_key_id": "key-7",
        "private_key": pem, "client_email": "robot@alpha.iam.gserviceaccount.com",
        "token_uri": token_uri,
    });
    (file.to_string(), pair.public_key().as_ref().to_vec())
}

fn authorized(headers: &HeaderMap) -> bool {
    headers
        .get("authorization")
        .is_some_and(|v| v == "Bearer tok-1")
}

async fn projects(
    State(fake): State<Arc<Fake>>,
    headers: HeaderMap,
    Query(query): Query<BTreeMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    if !authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": {"message": "no token"}})),
        );
    }
    let quota = headers
        .get("x-goog-user-project")
        .map(|v| v.to_str().unwrap().to_owned());
    fake.quota.lock().unwrap().push(quota);
    assert_eq!(query["query"], "state:ACTIVE");
    let body = match query.get("pageToken").map(String::as_str) {
        None => {
            json!({"projects": [{"projectId": "zeta", "displayName": "Zeta"}], "nextPageToken": "p2"})
        }
        Some("p2") => json!({"projects": [{"projectId": "alpha", "displayName": "Alpha"}]}),
        Some(other) => panic!("unexpected page token {other}"),
    };
    (StatusCode::OK, Json(body))
}

async fn databases(
    headers: HeaderMap,
    axum::extract::Path(project): axum::extract::Path<String>,
) -> (StatusCode, Json<Value>) {
    if !authorized(&headers) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"error": {"message": "no token"}})),
        );
    }
    match project.as_str() {
        "alpha" => (
            StatusCode::OK,
            Json(json!({"databases": [
                {"name": "projects/alpha/databases/reports", "type": "FIRESTORE_NATIVE", "locationId": "eur3", "databaseEdition": "ENTERPRISE"},
                {"name": "projects/alpha/databases/legacy", "type": "DATASTORE_MODE", "locationId": "nam5", "databaseEdition": "STANDARD"},
                {"name": "projects/alpha/databases/(default)", "type": "FIRESTORE_NATIVE", "locationId": "nam5"},
            ]})),
        ),
        "empty" => (StatusCode::OK, Json(json!({}))),
        _ => (
            StatusCode::FORBIDDEN,
            Json(json!({"error": {"message": "The caller does not have permission"}})),
        ),
    }
}

/// Two pages of indexes for `alpha`'s default database.
async fn indexes(
    axum::extract::Path((project, database)): axum::extract::Path<(String, String)>,
    axum::extract::Query(query): axum::extract::Query<std::collections::BTreeMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    if project != "alpha" {
        return (
            StatusCode::FORBIDDEN,
            Json(json!({"error": {"message": "Missing datastore.indexes.list"}})),
        );
    }
    let at = format!("projects/{project}/databases/{database}/collectionGroups");
    let body = match query.get("pageToken").map(String::as_str) {
        None => json!({"nextPageToken": "two", "indexes": [
            {"name": format!("{at}/orders/indexes/A1"), "queryScope": "COLLECTION", "state": "READY",
             "fields": [{"fieldPath": "status", "order": "ASCENDING"},
                        {"fieldPath": "total", "order": "DESCENDING"},
                        {"fieldPath": "__name__", "order": "DESCENDING"}]},
        ]}),
        Some("two") => json!({"indexes": [
            {"name": format!("{at}/items/indexes/B2"), "queryScope": "COLLECTION_GROUP", "state": "CREATING",
             "fields": [{"fieldPath": "tags", "arrayConfig": "CONTAINS"},
                        {"fieldPath": "embedding", "vectorConfig": {"dimension": 3, "flat": {}}}]},
        ]}),
        Some(other) => panic!("unexpected page token {other}"),
    };
    (StatusCode::OK, Json(body))
}

async fn fake() -> (Endpoints, Arc<Fake>) {
    let state = Arc::new(Fake::default());
    let app = Router::new()
        .route("/token", post(token))
        .route("/v3/projects:search", get(projects))
        .route("/v1/projects/{project}/databases", get(databases))
        .route(
            "/v1/projects/{project}/databases/{database}/collectionGroups/-/indexes",
            get(indexes),
        )
        .with_state(Arc::clone(&state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let endpoints = Endpoints {
        token: format!("{base}/token"),
        firestore: base.clone(),
        firestore_admin: base.clone(),
        resource_manager: base,
    };
    (endpoints, state)
}

fn credential(refresh: &str, quota: Option<&str>) -> Credential {
    let mut file = json!({
        "type": "authorized_user", "client_id": "client-1", "client_secret": "s",
        "refresh_token": refresh, "account": "dev@example.com",
    });
    if let Some(project) = quota {
        file["quota_project_id"] = json!(project);
    }
    Credential::from_json(&file.to_string()).unwrap()
}

#[tokio::test]
async fn projects_and_databases_are_discovered_with_one_token() {
    let (endpoints, fake) = fake().await;
    let google = Google::new(endpoints, credential("r1", None), Clock::default()).unwrap();
    assert_eq!(google.account(), Some("dev@example.com"));

    let found = google.projects().await.unwrap();
    assert!(!found.partial);
    let ids: Vec<&str> = found.projects.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["alpha", "zeta"], "both pages, sorted by ID");

    let databases = google.databases("alpha").await.unwrap();
    let ids: Vec<&str> = databases.iter().map(|d| d.id.as_str()).collect();
    assert_eq!(
        ids,
        ["(default)", "legacy", "reports"],
        "the default database first"
    );
    assert_eq!(
        databases[0].edition,
        Edition::Unknown,
        "an edition the server did not state is not guessed"
    );
    assert_eq!(databases[1].mode, DatabaseMode::DatastoreMode);
    assert_eq!(databases[2].edition, Edition::Enterprise);
    assert_eq!(databases[2].location, "eur3");
    assert!(google.databases("empty").await.unwrap().is_empty());

    assert_eq!(
        fake.refreshes.load(Ordering::SeqCst),
        1,
        "the token is reused, not fetched per call"
    );
    let quota = fake.quota.lock().unwrap().clone();
    assert_eq!(
        quota,
        [None, None],
        "no quota project is sent unless the credential names one"
    );
}

#[tokio::test]
async fn the_credentials_own_quota_project_is_sent() {
    let (endpoints, fake) = fake().await;
    let google = Google::new(endpoints, credential("r1", Some("mine")), Clock::default()).unwrap();
    google.projects().await.unwrap();
    assert_eq!(fake.quota.lock().unwrap()[0].as_deref(), Some("mine"));
}

#[tokio::test]
async fn a_revoked_sign_in_and_a_refusal_are_told_apart() {
    let (endpoints, _fake) = fake().await;
    let revoked = Google::new(
        endpoints.clone(),
        credential("revoked", None),
        Clock::default(),
    )
    .unwrap();
    match revoked.projects().await {
        Err(Error::Status {
            failure: Failure::Unauthenticated,
            message,
        }) => {
            assert!(
                message.contains("gcloud auth application-default login"),
                "{message}"
            );
            assert!(
                !message.contains("revoked\""),
                "no credential text in the message"
            );
        }
        other => panic!("expected an expired sign-in, got {other:?}"),
    }
    let google = Google::new(endpoints, credential("r1", None), Clock::default()).unwrap();
    match google.databases("locked").await {
        Err(Error::Status {
            failure: Failure::PermissionDenied,
            message,
        }) => {
            assert_eq!(message, "The caller does not have permission");
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

#[tokio::test]
async fn a_service_account_key_signs_an_assertion_google_would_accept() {
    let (endpoints, fake) = fake().await;
    // The key file names another token address; the assertion must still be for Google's.
    let (file, public) = key_file("https://elsewhere.example/token");
    *fake.public_key.lock().unwrap() = public;
    let credential = Credential::from_json(&file).unwrap();
    assert_eq!(
        credential.email(),
        Some("robot@alpha.iam.gserviceaccount.com")
    );
    assert_eq!(credential.home_project(), Some("alpha"));
    let shown = format!("{credential:?}");
    assert!(
        !shown.contains("PRIVATE") && !shown.contains("key-7"),
        "{shown}"
    );

    let google = Google::new(endpoints.clone(), credential, Clock(|| 1_800_000_000)).unwrap();
    let databases = google.databases("alpha").await.unwrap();
    assert_eq!(databases.len(), 3);
    let claims = fake.claims.lock().unwrap()[0].clone();
    assert_eq!(claims["iss"], "robot@alpha.iam.gserviceaccount.com");
    assert_eq!(
        claims["aud"], endpoints.token,
        "the audience is the real token endpoint"
    );
    assert_eq!(
        (claims["iat"].as_u64(), claims["exp"].as_u64()),
        (Some(1_800_000_000), Some(1_800_003_600))
    );
    assert!(claims["scope"].as_str().unwrap().contains("auth/datastore"));

    // A key Google does not know (here: another key pair) is refused with a remedy.
    let (other, _public) = key_file("x");
    let stranger = Google::new(
        endpoints,
        Credential::from_json(&other).unwrap(),
        Clock::default(),
    )
    .unwrap();
    match stranger.databases("alpha").await {
        Err(Error::Status {
            failure: Failure::Unauthenticated,
            message,
        }) => {
            assert!(message.contains("service account key"), "{message}");
        }
        other => panic!("expected a refused key, got {other:?}"),
    }
}

#[test]
fn credential_files_are_read_strictly_and_never_printed() {
    let broken = json!({"type": "service_account", "client_email": "a@b", "private_key": "-----BEGIN PRIVATE KEY-----\nAAAA\n-----END PRIVATE KEY-----\n"}).to_string();
    let error = Credential::from_json(&broken).unwrap_err().to_string();
    assert!(
        error.contains("not an RSA key") && !error.contains("AAAA"),
        "{error}"
    );
    let other = Credential::from_json(r#"{"type":"external_account"}"#)
        .unwrap_err()
        .to_string();
    assert!(other.contains("external_account"), "{other}");
    assert!(Credential::from_json("not json").is_err());
    assert!(Credential::from_json(r#"{"type":"authorized_user","client_id":"c"}"#).is_err());
    let shown = format!("{:?}", credential("super-secret-refresh", None));
    assert!(
        !shown.contains("super-secret-refresh") && !shown.contains("client-1"),
        "{shown}"
    );
}

#[tokio::test]
async fn indexes_are_listed_across_pages_with_each_fields_mode() {
    let (endpoints, _fake) = fake().await;
    let google = Google::new(endpoints, credential("r1", None), Clock::default()).unwrap();
    let target = |project: &str| ef_gcp::Target {
        project: project.into(),
        database: "(default)".into(),
    };
    let listed = google.indexes(&target("alpha")).await.unwrap();
    assert!(!listed.partial);
    let seen: Vec<(String, String, String, String)> = listed
        .indexes
        .iter()
        .map(|i| {
            let fields: Vec<String> = i
                .fields
                .iter()
                .map(|f| format!("{} {}", f.path, f.mode))
                .collect();
            (
                i.collection.clone(),
                i.scope.clone(),
                i.state.clone(),
                fields.join(", "),
            )
        })
        .collect();
    let row = |a: &str, b: &str, c: &str, d: &str| {
        (a.to_owned(), b.to_owned(), c.to_owned(), d.to_owned())
    };
    assert_eq!(
        seen,
        vec![
            row(
                "items",
                "COLLECTION_GROUP",
                "CREATING",
                "tags CONTAINS, embedding VECTOR"
            ),
            row(
                "orders",
                "COLLECTION",
                "READY",
                "status ASCENDING, total DESCENDING, __name__ DESCENDING"
            ),
        ]
    );
    match google.indexes(&target("locked")).await {
        Err(ef_gcp::Error::Status { failure, message }) => {
            assert_eq!(failure, ef_gcp::Failure::PermissionDenied);
            assert!(message.contains("datastore.indexes.list"));
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}
