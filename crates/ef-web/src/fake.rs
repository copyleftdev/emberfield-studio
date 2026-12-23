//! A stand-in for Google, for developing the interface with no Google account: a token endpoint, a project list and database lists, all on loopback. The data side is a local
//! Firestore emulator. Nothing here is compiled into the desktop app.

use axum::body::Body;
use axum::extract::Request;
use axum::http::Response;
use axum::routing::post;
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

async fn projects(request: Request) -> Response<Body> {
    use ef_fake::resourcemanager::{SearchProjectsRequest, SearchProjectsResponse};
    ef_fake::unary(request, |_, _: SearchProjectsRequest| {
        Ok(SearchProjectsResponse {
            projects: vec![
                ef_fake::project("demo-emberfield", "Emberfield demo"),
                ef_fake::project("demo-ember-supply", "Ember Supply Co. (sample)"),
                ef_fake::project("acme-shop-prod", "Acme Shop (production)"),
                ef_fake::project("acme-shop-staging", "Acme Shop (staging)"),
                ef_fake::project("no-firestore-here", "No Firestore"),
                ef_fake::project("acme-billing", "Acme Billing (no access)"),
            ],
            next_page_token: String::new(),
        })
    })
    .await
}

async fn databases(request: Request) -> Response<Body> {
    use ef_fake::admin::database::{DatabaseEdition, DatabaseType};
    use ef_fake::admin::{ListDatabasesRequest, ListDatabasesResponse};
    ef_fake::unary(request, |_, asked: ListDatabasesRequest| {
        let project = asked.parent.trim_start_matches("projects/");
        let native = DatabaseType::FirestoreNative;
        let standard = Some(DatabaseEdition::Standard);
        let databases = match project {
            "no-firestore-here" => {
                return Err((
                    ef_fake::code::PERMISSION_DENIED,
                    "Cloud Firestore API has not been used in project no-firestore-here before or it is disabled."
                        .to_owned(),
                ));
            }
            "acme-billing" => {
                return Err((
                    ef_fake::code::PERMISSION_DENIED,
                    "Missing or insufficient permissions.".to_owned(),
                ));
            }
            "acme-shop-prod" => vec![
                ef_fake::database(project, "(default)", native, standard, "nam5"),
                ef_fake::database(project, "analytics", native, Some(DatabaseEdition::Enterprise), "eur3"),
                ef_fake::database(project, "legacy", DatabaseType::DatastoreMode, standard, "nam5"),
            ],
            _ => vec![ef_fake::database(project, "(default)", native, standard, "nam5")],
        };
        Ok(ListDatabasesResponse {
            databases,
            unreachable: Vec::new(),
        })
    })
    .await
}

/// One index of the sample company: collection, collection-group scope, ready, fields.
type SampleIndex = (
    &'static str,
    bool,
    bool,
    &'static [(&'static str, ef_fake::Mode)],
);

/// The composite indexes the sample company (`docs/sample-data.md`) would have in production:
/// one for each kind of query its data invites, two still building.
const SAMPLE_INDEXES: &[SampleIndex] = {
    use ef_fake::Mode::{Ascending as Asc, Contains, Descending as Desc, Vector};
    &[
        (
            "orders",
            false,
            true,
            &[("status", Asc), ("placedAt", Desc), ("__name__", Desc)],
        ),
        (
            "orders",
            false,
            true,
            &[("customerId", Asc), ("placedAt", Desc), ("__name__", Desc)],
        ),
        (
            "orders",
            false,
            true,
            &[("status", Asc), ("total", Desc), ("__name__", Desc)],
        ),
        (
            "orders",
            false,
            true,
            &[
                ("channel", Asc),
                ("currency", Asc),
                ("placedAt", Asc),
                ("__name__", Asc),
            ],
        ),
        (
            "orders",
            false,
            false,
            &[("shipTo.country", Asc), ("total", Desc), ("__name__", Desc)],
        ),
        (
            "events",
            true,
            true,
            &[("source", Asc), ("at", Desc), ("__name__", Desc)],
        ),
        (
            "events",
            true,
            true,
            &[("type", Asc), ("at", Asc), ("__name__", Asc)],
        ),
        (
            "reviews",
            true,
            true,
            &[("stars", Desc), ("createdAt", Desc), ("__name__", Desc)],
        ),
        (
            "reviews",
            true,
            true,
            &[("verified", Asc), ("stars", Asc), ("__name__", Asc)],
        ),
        (
            "items",
            true,
            true,
            &[("product", Asc), ("qty", Desc), ("__name__", Desc)],
        ),
        (
            "customers",
            false,
            true,
            &[
                ("tags", Contains),
                ("lifetimeCents", Desc),
                ("__name__", Desc),
            ],
        ),
        (
            "customers",
            false,
            true,
            &[("tier", Asc), ("orderCount", Desc), ("__name__", Desc)],
        ),
        (
            "products",
            false,
            true,
            &[
                ("category", Contains),
                ("priceCents", Asc),
                ("__name__", Asc),
            ],
        ),
        (
            "products",
            false,
            true,
            &[("discontinued", Asc), ("embedding", Vector(8))],
        ),
        (
            "embeddings",
            false,
            false,
            &[("model", Asc), ("vector", Vector(768))],
        ),
        (
            "tickets",
            false,
            true,
            &[
                ("status", Asc),
                ("priority", Asc),
                ("openedAt", Desc),
                ("__name__", Desc),
            ],
        ),
        (
            "tickets",
            false,
            true,
            &[("labels", Contains), ("openedAt", Desc), ("__name__", Desc)],
        ),
        (
            "shipments",
            false,
            true,
            &[("carrier", Asc), ("deliveredAt", Asc), ("__name__", Asc)],
        ),
        (
            "readings",
            true,
            true,
            &[("quality", Asc), ("at", Desc), ("__name__", Desc)],
        ),
        (
            "auditLog",
            false,
            true,
            &[("action", Asc), ("at", Desc), ("__name__", Desc)],
        ),
        (
            "jobs",
            false,
            true,
            &[("state", Asc), ("createdAt", Asc), ("__name__", Asc)],
        ),
        (
            "query_lab",
            false,
            true,
            &[("status", Asc), ("score", Asc), ("__name__", Asc)],
        ),
        (
            "query_lab",
            false,
            true,
            &[("bucket", Asc), ("a", Asc), ("b", Asc), ("__name__", Asc)],
        ),
        (
            "query_lab",
            false,
            true,
            &[("tags", Contains), ("n", Asc), ("__name__", Asc)],
        ),
        (
            "members",
            true,
            true,
            &[("role", Asc), ("lastSeen", Desc), ("__name__", Desc)],
        ),
        (
            "edge_names",
            false,
            true,
            &[("`a.b`", Asc), ("`with space`", Desc), ("__name__", Desc)],
        ),
    ]
};

/// Three invented indexes, one of them still building.
async fn indexes(request: Request) -> Response<Body> {
    use ef_fake::Mode;
    use ef_fake::admin::{ListIndexesRequest, ListIndexesResponse};
    ef_fake::unary(request, |_, asked: ListIndexesRequest| {
        // One project's indexes are closed to this account, to show the "No access" mark.
        if asked.parent.starts_with("projects/acme-shop-staging/") {
            return Err((
                ef_fake::code::PERMISSION_DENIED,
                "Missing datastore.indexes.list".to_owned(),
            ));
        }
        let at = asked.parent.trim_end_matches("/-");
        let name = |collection: &str, id: &str| format!("{at}/{collection}/indexes/{id}");
        if asked.parent.starts_with("projects/demo-ember-supply/") {
            return Ok(ListIndexesResponse {
                indexes: SAMPLE_INDEXES
                    .iter()
                    .enumerate()
                    .map(|(number, (collection, group, ready, fields))| {
                        ef_fake::index(
                            &name(collection, &format!("S{number:02}")),
                            *group,
                            *ready,
                            fields,
                        )
                    })
                    .collect(),
                next_page_token: String::new(),
            });
        }
        Ok(ListIndexesResponse {
            indexes: vec![
                ef_fake::index(
                    &name("orders", "A1"),
                    false,
                    true,
                    &[
                        ("status", Mode::Ascending),
                        ("total", Mode::Descending),
                        ("__name__", Mode::Descending),
                    ],
                ),
                ef_fake::index(
                    &name("items", "B2"),
                    true,
                    false,
                    &[("tags", Mode::Contains), ("price", Mode::Ascending)],
                ),
                ef_fake::index(
                    &name("products", "C3"),
                    false,
                    true,
                    &[
                        ("category", Mode::Ascending),
                        ("embedding", Mode::Vector(3)),
                    ],
                ),
            ],
            next_page_token: String::new(),
        })
    })
    .await
}

/// Start the stand-in. Returns the endpoints to use and a gcloud directory that holds a
/// credential for it, with `demo-emberfield` as gcloud's project.
pub(crate) async fn start(emulator: &str) -> Result<(Endpoints, PathBuf), String> {
    let app = Router::new()
        .route("/token", post(token))
        .route(ef_fake::SEARCH_PROJECTS, post(projects))
        .route(ef_fake::LIST_DATABASES, post(databases))
        .route(ef_fake::LIST_INDEXES, post(indexes));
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
