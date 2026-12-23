//! A stand-in for Google, for developing the interface with no Google account: a token endpoint, a project list and database lists, all on loopback. The data side is a local
//! Firestore emulator. Nothing here is compiled into the desktop app.

use axum::extract::Path;
use axum::routing::{get, post};
use axum::{Json, Router};
use ef_gcp::Endpoints;
use serde_json::{Value, json};
use std::path::PathBuf;

/// The token the emulator accepts as an administrator.
const ACCESS: &str = "owner";

/// Any grant (a gcloud login's refresh, a service account's assertion) gets that token.
async fn token() -> Json<Value> {
    Json(json!({"access_token": ACCESS, "expires_in": 3599, "token_type": "Bearer"}))
}

async fn projects() -> Json<Value> {
    Json(json!({"projects": [
        {"projectId": "demo-emberfield", "displayName": "Emberfield demo"},
        {"projectId": "acme-shop-prod", "displayName": "Acme Shop (production)"},
        {"projectId": "acme-shop-staging", "displayName": "Acme Shop (staging)"},
        {"projectId": "no-firestore-here", "displayName": "No Firestore"},
    ]}))
}

async fn databases(Path(project): Path<String>) -> Json<Value> {
    let database = |id: &str, kind: &str, edition: &str, location: &str| {
        json!({"name": format!("projects/{project}/databases/{id}"), "type": kind,
               "databaseEdition": edition, "locationId": location})
    };
    let list = match project.as_str() {
        "no-firestore-here" => vec![],
        "acme-shop-prod" => vec![
            database("(default)", "FIRESTORE_NATIVE", "STANDARD", "nam5"),
            database("analytics", "FIRESTORE_NATIVE", "ENTERPRISE", "eur3"),
            database("legacy", "DATASTORE_MODE", "STANDARD", "nam5"),
        ],
        _ => vec![database(
            "(default)",
            "FIRESTORE_NATIVE",
            "STANDARD",
            "nam5",
        )],
    };
    Json(json!({"databases": list}))
}

/// Three invented indexes, one of them still building.
async fn indexes(Path((project, database)): Path<(String, String)>) -> Json<Value> {
    let index = |collection: &str, id: &str, scope: &str, state: &str, fields: Value| {
        json!({"name": format!("projects/{project}/databases/{database}/collectionGroups/{collection}/indexes/{id}"),
               "queryScope": scope, "state": state, "fields": fields})
    };
    Json(json!({"indexes": [
        index("orders", "A1", "COLLECTION", "READY", json!([
            {"fieldPath": "status", "order": "ASCENDING"},
            {"fieldPath": "total", "order": "DESCENDING"},
            {"fieldPath": "__name__", "order": "DESCENDING"}])),
        index("items", "B2", "COLLECTION_GROUP", "CREATING", json!([
            {"fieldPath": "tags", "arrayConfig": "CONTAINS"},
            {"fieldPath": "price", "order": "ASCENDING"}])),
        index("products", "C3", "COLLECTION", "READY", json!([
            {"fieldPath": "category", "order": "ASCENDING"},
            {"fieldPath": "embedding", "vectorConfig": {"dimension": 3, "flat": {}}}])),
    ]}))
}

/// Start the stand-in. Returns the endpoints to use and a gcloud directory that holds a
/// credential for it, with `demo-emberfield` as gcloud's project.
pub(crate) async fn start(emulator: &str) -> Result<(Endpoints, PathBuf), String> {
    let app = Router::new()
        .route("/token", post(token))
        .route("/v3/projects:search", get(projects))
        .route("/v1/projects/{project}/databases", get(databases))
        .route(
            "/v1/projects/{project}/databases/{database}/collectionGroups/-/indexes",
            get(indexes),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .map_err(|e| e.to_string())?;
    let base = format!(
        "http://{}",
        listener.local_addr().map_err(|e| e.to_string())?
    );
    drop(tokio::spawn(async move {
        drop(axum::serve(listener, app).await);
    }));
    let dir = std::env::temp_dir().join(format!("ef-web-gcloud-{}", std::process::id()));
    let write =
        |name: &str, text: &str| std::fs::write(dir.join(name), text).map_err(|e| e.to_string());
    std::fs::create_dir_all(dir.join("configurations")).map_err(|e| e.to_string())?;
    write("active_config", "default\n")?;
    write(
        "configurations/config_default",
        "[core]\nproject = demo-emberfield\n",
    )?;
    write(
        "application_default_credentials.json",
        r#"{"type":"authorized_user","client_id":"fake","client_secret":"","refresh_token":"fake"}"#,
    )?;
    let endpoints = Endpoints {
        token: format!("{base}/token"),
        firestore: format!("http://{emulator}"),
        firestore_admin: base.clone(),
        resource_manager: base,
    };
    Ok((endpoints, dir))
}
