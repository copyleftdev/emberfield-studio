//! Witnesses for Google Cloud accounts: credentials found on the machine, discovery, connecting,
//! and Google sign-in. Google's HTTP endpoints are local fakes; the gRPC side is the emulator
//! (those tests skip without `EF_EMULATOR_HOST`). No real credential is read.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::print_stderr,
    clippy::disallowed_methods,
    unused_results,
    reason = "test helpers; the emulator address comes from the environment"
)]

use aws_lc_rs::encoding::AsDer as _;
use axum::body::Body;
use axum::routing::post;
use axum::{Json, Router};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ef_api::{AccountSource, Edition, Environment, ErrorKind, Request, Response, Status};
use ef_gcp::Endpoints;
use ef_service::secrets::{MemorySecrets, SecretStore};
use ef_service::{Env, Service};
use ef_store::Store;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

/// Any grant gets the token the emulator accepts as an administrator. That the assertion a
/// service account key makes would satisfy Google is witnessed in `ef-gcp/tests/google.rs`.
async fn token() -> Json<Value> {
    Json(json!({"access_token": "owner", "expires_in": 3599}))
}

/// A fresh RSA key as a service account key file.
fn key_file() -> String {
    let pair = aws_lc_rs::rsa::KeyPair::generate(aws_lc_rs::rsa::KeySize::Rsa2048).unwrap();
    let der: aws_lc_rs::encoding::Pkcs8V1Der<'_> = pair.as_der().unwrap();
    let pem = format!(
        "-----BEGIN PRIVATE KEY-----\n{}\n-----END PRIVATE KEY-----\n",
        STANDARD.encode(der.as_ref())
    );
    json!({
        "type": "service_account", "project_id": "demo-emberfield", "private_key_id": "k1",
        "private_key": pem, "client_email": "robot@demo-emberfield.iam.gserviceaccount.com",
    })
    .to_string()
}

async fn projects(request: axum::extract::Request) -> axum::http::Response<Body> {
    use ef_fake::resourcemanager::{SearchProjectsRequest, SearchProjectsResponse};
    ef_fake::unary(request, |headers, _: SearchProjectsRequest| {
        assert_eq!(headers["authorization"], "Bearer owner");
        Ok(SearchProjectsResponse {
            projects: vec![
                ef_fake::project("demo-emberfield", "Demo"),
                ef_fake::project("another-project", "Another"),
                ef_fake::project("hidden-project", "Hidden"),
                ef_fake::project("no-api", "No API"),
            ],
            next_page_token: String::new(),
        })
    })
    .await
}

async fn databases(request: axum::extract::Request) -> axum::http::Response<Body> {
    use ef_fake::admin::database::{DatabaseEdition, DatabaseType};
    use ef_fake::admin::{ListDatabasesRequest, ListDatabasesResponse};
    ef_fake::unary(request, |_, asked: ListDatabasesRequest| {
        let project = asked.parent.trim_start_matches("projects/");
        let standard = Some(DatabaseEdition::Standard);
        let databases = match project {
            "demo-emberfield" => vec![
                ef_fake::database(project, "(default)", DatabaseType::FirestoreNative, standard, "nam5"),
                ef_fake::database(project, "legacy", DatabaseType::DatastoreMode, standard, "nam5"),
            ],
            "hidden-project" => return Err((ef_fake::code::PERMISSION_DENIED, "denied".to_owned())),
            "no-api" => {
                return Err((
                    ef_fake::code::PERMISSION_DENIED,
                    "Cloud Firestore API has not been used in project no-api before or it is disabled."
                        .to_owned(),
                ));
            }
            _ => Vec::new(),
        };
        Ok(ListDatabasesResponse {
            databases,
            unreachable: Vec::new(),
        })
    })
    .await
}

struct World {
    service: Service,
    env: Env,
    secrets: Arc<MemorySecrets>,
    dir: PathBuf,
}

impl Drop for World {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).unwrap_or(());
    }
}

/// A service whose Google endpoints are local fakes, with a gcloud directory holding
/// application-default credentials and a configured project.
async fn indexes(request: axum::extract::Request) -> axum::http::Response<Body> {
    use ef_fake::admin::{ListIndexesRequest, ListIndexesResponse};
    ef_fake::unary(request, |_, asked: ListIndexesRequest| {
        let at = asked.parent.trim_end_matches("/-");
        Ok(ListIndexesResponse {
            indexes: vec![ef_fake::index(
                &format!("{at}/orders/indexes/A1"),
                false,
                true,
                &[
                    ("status", ef_fake::Mode::Ascending),
                    ("total", ef_fake::Mode::Descending),
                ],
            )],
            next_page_token: String::new(),
        })
    })
    .await
}

/// This account may read and see indexes and databases, and may not write.
async fn permissions(request: axum::extract::Request) -> axum::http::Response<Body> {
    use ef_fake::iam::{TestIamPermissionsRequest, TestIamPermissionsResponse};
    ef_fake::unary(request, |headers, asked: TestIamPermissionsRequest| {
        assert_eq!(headers["authorization"], "Bearer owner");
        assert_eq!(asked.resource, "projects/demo-emberfield");
        assert_eq!(asked.permissions, ef_gcp::PERMISSIONS);
        Ok(TestIamPermissionsResponse {
            permissions: asked
                .permissions
                .into_iter()
                .filter(|name| !name.ends_with(".create") && !name.ends_with(".update"))
                .filter(|name| !name.ends_with(".delete"))
                .collect(),
        })
    })
    .await
}

async fn world(tag: &str, grpc: Option<String>) -> World {
    let app = Router::new()
        .route("/token", post(token))
        .route(ef_fake::SEARCH_PROJECTS, post(projects))
        .route(ef_fake::LIST_DATABASES, post(databases))
        .route(ef_fake::LIST_INDEXES, post(indexes))
        .route(ef_fake::TEST_PERMISSIONS, post(permissions));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let dir = std::env::temp_dir().join(format!("ef-google-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("configurations")).unwrap();
    std::fs::write(dir.join("active_config"), "work\n").unwrap();
    std::fs::write(dir.join("configurations/config_work"), "[compute]\nproject = wrong\n[core]\naccount = dev@example.com\nproject = demo-emberfield\n").unwrap();
    std::fs::write(
        dir.join("application_default_credentials.json"),
        json!({"type": "authorized_user", "client_id": "gcloud-client", "client_secret": "s", "refresh_token": "gcloud-refresh"}).to_string(),
    )
    .unwrap();

    let env = Env {
        gcloud_dir: Some(dir.clone()),
        temp_dir: dir.clone(),
        endpoints: Endpoints {
            token: format!("{base}/token"),
            firestore: grpc.map_or_else(|| base.clone(), |host| format!("http://{host}")),
            firestore_admin: base.clone(),
            resource_manager: base,
        },
        ..Env::default()
    };
    let secrets = Arc::new(MemorySecrets::default());
    let dynamic: Arc<dyn SecretStore> = secrets.clone();
    let service = Service::with_secrets(Store::in_memory().unwrap(), env.clone(), dynamic);
    World {
        service,
        env,
        secrets,
        dir,
    }
}

async fn status(service: &Service) -> Status {
    match service.handle(Request::Status).await {
        Response::Status(status) => status,
        other => panic!("expected a status, got {other:?}"),
    }
}

fn kind(response: &Response) -> (ErrorKind, String) {
    match response {
        Response::Error(error) => (error.kind, error.message.clone()),
        other => panic!("expected an error, got {other:?}"),
    }
}

fn emulator() -> Option<String> {
    let host = std::env::var("EF_EMULATOR_HOST").ok();
    if host.is_none() {
        eprintln!("skipped: EF_EMULATOR_HOST is not set");
    }
    host
}

#[tokio::test]
async fn gcloud_credentials_are_found_and_projects_and_databases_listed() {
    let world = world("discover", None).await;
    let status = status(&world.service).await;
    assert_eq!(status.accounts.len(), 1);
    let account = &status.accounts[0];
    assert_eq!(
        (account.id.as_str(), account.source),
        ("gcloud", AccountSource::Gcloud)
    );
    assert_eq!(
        account.default_project.as_deref(),
        Some("demo-emberfield"),
        "the [core] project of the active configuration"
    );
    assert_eq!(
        account.email, None,
        "an address the credential file does not record is not borrowed from elsewhere"
    );
    assert!(
        !format!("{status:?}").contains("gcloud-refresh"),
        "no credential in a status"
    );

    let Response::Projects(list) = world
        .service
        .handle(Request::ListProjects {
            account: "gcloud".into(),
        })
        .await
    else {
        panic!("expected projects");
    };
    let ids: Vec<&str> = list.projects.iter().map(|p| p.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "another-project",
            "demo-emberfield",
            "hidden-project",
            "no-api"
        ]
    );

    let Response::Databases(list) = world
        .service
        .handle(Request::ListDatabases {
            account: "gcloud".into(),
            project: "demo-emberfield".into(),
        })
        .await
    else {
        panic!("expected databases");
    };
    assert_eq!(list.databases.len(), 2);
    assert!(list.databases[0].native && list.databases[0].edition == Some(Edition::Standard));
    assert!(!list.databases[1].native && list.databases[1].mode == "Datastore mode");

    let bad = world
        .service
        .handle(Request::ListDatabases {
            account: "gcloud".into(),
            project: "../x".into(),
        })
        .await;
    assert_eq!(kind(&bad).0, ErrorKind::Invalid);
    let nobody = world
        .service
        .handle(Request::ListProjects {
            account: "env".into(),
        })
        .await;
    assert_eq!(kind(&nobody).0, ErrorKind::Unauthenticated);
}

#[tokio::test]
async fn connecting_as_a_google_account_is_read_only_labelled_and_remembered() {
    let Some(host) = emulator() else { return };
    let world = world("connect", Some(host)).await;
    let connect = |database: &str, environment| Request::ConnectGoogle {
        account: "gcloud".into(),
        project: "demo-emberfield".into(),
        database: database.into(),
        environment,
    };
    let (refused, message) = kind(
        &world
            .service
            .handle(connect("legacy", Environment::Production))
            .await,
    );
    assert_eq!(refused, ErrorKind::Invalid);
    assert!(message.contains("Datastore-mode"), "{message}");
    let (missing, message) = kind(
        &world
            .service
            .handle(connect("nope", Environment::Production))
            .await,
    );
    assert_eq!(missing, ErrorKind::NotFound);
    assert!(message.contains("(default), legacy"), "{message}");
    let (label, _) = kind(
        &world
            .service
            .handle(connect("(default)", Environment::Emulator))
            .await,
    );
    assert_eq!(label, ErrorKind::Invalid);
    assert!(status(&world.service).await.connection.is_none());

    let Response::Status(after) = world
        .service
        .handle(connect("(default)", Environment::Staging))
        .await
    else {
        panic!("expected a status");
    };
    let connection = after.connection.unwrap();
    assert!(connection.read_only);
    assert_eq!(connection.environment, Environment::Staging);
    assert_eq!(connection.edition, Some(Edition::Standard));
    assert_eq!(connection.account.as_deref(), Some("gcloud"));
    assert_eq!(after.recent.len(), 1);
    assert_eq!(after.recent[0].account.as_deref(), Some("gcloud"));

    let Response::Collections(found) = world
        .service
        .handle(Request::ListCollections {
            parent: None,
            page_token: None,
        })
        .await
    else {
        panic!("expected collections");
    };
    assert!(
        found.ids.contains(&"orders".to_owned()),
        "collections are detected: {:?}",
        found.ids
    );
}

const ROBOT: &str = "key:robot@demo-emberfield.iam.gserviceaccount.com";

#[tokio::test]
async fn a_service_account_key_is_checked_kept_in_the_secret_store_and_removable() {
    let world = world("key", None).await;
    let add = |json: String| world.service.handle(Request::AddServiceAccountKey { json });
    assert!(matches!(add("not a key".into()).await, Response::Error(_)));
    let login =
        json!({"type": "authorized_user", "client_id": "c", "refresh_token": "r"}).to_string();
    let (kind_of, message) = kind(&add(login).await);
    assert_eq!(kind_of, ErrorKind::Invalid);
    assert!(message.contains("not a service account key"), "{message}");
    assert_eq!(kind(&add("x".repeat(40_000)).await).0, ErrorKind::Invalid);
    assert_eq!(
        status(&world.service).await.accounts.len(),
        1,
        "nothing was added by a refusal"
    );

    let Response::Status(added) = add(key_file()).await else {
        panic!("expected a status");
    };
    let robot = added
        .accounts
        .iter()
        .find(|a| a.source == AccountSource::Key)
        .unwrap();
    assert_eq!(robot.id, ROBOT);
    assert_eq!(
        robot.email.as_deref(),
        Some("robot@demo-emberfield.iam.gserviceaccount.com")
    );
    assert_eq!(
        robot.default_project.as_deref(),
        Some("demo-emberfield"),
        "the account's own project"
    );
    assert!(
        !format!("{added:?}").contains("PRIVATE KEY"),
        "no key in a status"
    );
    let kept = world
        .secrets
        .get(&format!("account:{ROBOT}"))
        .unwrap()
        .unwrap();
    assert!(kept.contains("PRIVATE KEY"));
}

#[tokio::test]
async fn an_added_key_is_not_listed_twice_works_and_is_removed_cleanly() {
    let world = world("keyremove", None).await;
    let add = |json: String| world.service.handle(Request::AddServiceAccountKey { json });
    add(key_file()).await;
    // Adding the same account again replaces it; it is not listed twice.
    let Response::Status(again) = add(key_file()).await else {
        panic!("expected a status");
    };
    assert_eq!(again.accounts.len(), 2);

    let listed = world
        .service
        .handle(Request::ListProjects {
            account: ROBOT.into(),
        })
        .await;
    assert!(matches!(listed, Response::Projects(_)), "{listed:?}");

    let Response::Status(removed) = world
        .service
        .handle(Request::RemoveAccount {
            account: ROBOT.into(),
        })
        .await
    else {
        panic!("expected a status");
    };
    assert!(
        removed
            .accounts
            .iter()
            .all(|a| a.source != AccountSource::Key)
    );
    assert_eq!(
        world.secrets.get(&format!("account:{ROBOT}")).unwrap(),
        None
    );
    let after = world
        .service
        .handle(Request::ListProjects {
            account: ROBOT.into(),
        })
        .await;
    assert_eq!(kind(&after).0, ErrorKind::Unauthenticated);
    let gcloud = world
        .service
        .handle(Request::RemoveAccount {
            account: "gcloud".into(),
        })
        .await;
    assert!(
        kind(&gcloud)
            .1
            .contains("gcloud auth application-default revoke")
    );
}

#[tokio::test]
async fn a_key_named_by_the_environment_is_found_and_a_key_account_connects() {
    let Some(host) = emulator() else { return };
    let mut world = world("keyconnect", Some(host)).await;
    // The same service, told that GOOGLE_APPLICATION_CREDENTIALS names a key file.
    let file = world.dir.join("robot.json");
    std::fs::write(&file, key_file()).unwrap();
    let env = Env {
        adc_file: Some(file),
        ..world.env.clone()
    };
    world.service = Service::new(Store::in_memory().unwrap(), env);
    let found = status(&world.service).await.accounts;
    assert_eq!(found[0].id, "env");
    assert_eq!(found[0].source, AccountSource::EnvFile);
    assert_eq!(
        found[0].email.as_deref(),
        Some("robot@demo-emberfield.iam.gserviceaccount.com")
    );
    assert_eq!(found[0].default_project.as_deref(), Some("demo-emberfield"));

    let connect = Request::ConnectGoogle {
        account: "env".into(),
        project: "demo-emberfield".into(),
        database: "(default)".into(),
        environment: Environment::Development,
    };
    let Response::Status(after) = world.service.handle(connect).await else {
        panic!("expected a status");
    };
    let connection = after.connection.unwrap();
    assert!(connection.read_only);
    assert_eq!(connection.account.as_deref(), Some("env"));
    // A Google connection refuses a write in the shell, before anything is sent.
    let write = Request::WriteDocument {
        path: "orders/ord_81F2C".into(),
        writes: vec![ef_api::FieldWrite {
            path: vec!["status".into()],
            value: Some(json!({"stringValue": "x"})),
        }],
        base_update_time: "2026-01-01T00:00:00Z".into(),
    };
    let delete = Request::DeleteDocument {
        path: "orders/ord_81F2C".into(),
        base_update_time: "2026-01-01T00:00:00Z".into(),
    };
    let create = Request::CreateDocument {
        path: "orders/new".into(),
        fields: serde_json::Map::new(),
    };
    let bulk = Request::BulkWrite {
        items: vec![ef_api::BulkItem {
            path: "orders/ord_81F2C".into(),
            base_update_time: "2026-01-01T00:00:00Z".into(),
            writes: None,
        }],
    };
    for refused in [write, delete, create, bulk] {
        assert_eq!(
            kind(&world.service.handle(refused).await).0,
            ErrorKind::ReadOnly
        );
    }
    let Response::Collections(listed) = world
        .service
        .handle(Request::ListCollections {
            parent: None,
            page_token: None,
        })
        .await
    else {
        panic!("expected collections");
    };
    assert!(listed.ids.contains(&"orders".to_owned()));
}

#[tokio::test]
async fn a_google_connection_lists_its_databases_indexes() {
    let Some(host) = emulator() else { return };
    let world = world("indexes", Some(host)).await;
    let connect = Request::ConnectGoogle {
        account: "gcloud".into(),
        project: "demo-emberfield".into(),
        database: "(default)".into(),
        environment: Environment::Development,
    };
    assert!(matches!(
        world.service.handle(connect).await,
        Response::Status(_)
    ));
    match world.service.handle(Request::ListIndexes).await {
        Response::Indexes(list) => {
            assert!(list.kept && !list.partial);
            assert_eq!(list.indexes.len(), 1);
            let index = &list.indexes[0];
            assert_eq!(
                (index.collection.as_str(), index.state.as_str()),
                ("orders", "READY")
            );
            let fields: Vec<String> = index
                .fields
                .iter()
                .map(|f| format!("{} {}", f.path, f.mode))
                .collect();
            assert_eq!(fields, ["status ASCENDING", "total DESCENDING"]);
        }
        other => panic!("expected an index list, got {other:?}"),
    }
}

/// What a scan says of each project, as `id: state (databases)`.
async fn scan_lines(service: &Service) -> Vec<String> {
    let scan = Request::ScanProjects {
        account: "gcloud".into(),
    };
    let Response::ProjectScan(scan) = service.handle(scan).await else {
        panic!("expected a scan");
    };
    assert!(!scan.partial);
    scan.projects
        .iter()
        .map(|p| {
            let databases: Vec<&str> = p.databases.iter().map(|d| d.id.as_str()).collect();
            format!("{}: {:?} [{}]", p.id, p.state, databases.join(", "))
        })
        .collect()
}

#[tokio::test]
async fn a_login_is_scanned_for_databases_and_the_chosen_ones_are_kept() {
    let world = world("import", emulator()).await;
    assert_eq!(
        scan_lines(&world.service).await,
        [
            "another-project: NoDatabases []",
            "demo-emberfield: Firestore [(default), legacy]",
            "hidden-project: NoAccess []",
            "no-api: ApiOff []",
        ]
    );
    let item = |database: &str| ef_api::SavedConnection {
        account: "gcloud".into(),
        project: "demo-emberfield".into(),
        project_name: "Demo".into(),
        database: database.into(),
        environment: None,
    };
    let saved = |response: Response| match response {
        Response::Status(status) => status.saved,
        other => panic!("expected a status, got {other:?}"),
    };
    let import = Request::ImportConnections {
        items: vec![item("(default)"), item("reports")],
    };
    assert_eq!(saved(world.service.handle(import.clone()).await).len(), 2);
    // Importing the same databases again keeps one of each.
    assert_eq!(saved(world.service.handle(import).await).len(), 2);
    let nameless = Request::ImportConnections {
        items: vec![item("")],
    };
    assert_eq!(
        kind(&world.service.handle(nameless).await).0,
        ErrorKind::Invalid
    );
    let left = saved(
        world
            .service
            .handle(Request::RemoveConnection {
                item: item("reports"),
            })
            .await,
    );
    assert_eq!(left, [item("(default)")]);

    // Connecting records the label, so it is asked for once.
    if emulator().is_none() {
        return;
    }
    let connect = Request::ConnectGoogle {
        account: "gcloud".into(),
        project: "demo-emberfield".into(),
        database: "(default)".into(),
        environment: Environment::Staging,
    };
    let labelled = saved(world.service.handle(connect).await);
    assert_eq!(labelled[0].environment, Some(Environment::Staging));
    assert_eq!(
        status(&world.service).await.saved,
        labelled,
        "kept across a status read"
    );
}

#[tokio::test]
async fn a_google_connection_says_what_its_credential_may_do() {
    let Some(host) = emulator() else { return };
    let world = world("access", Some(host)).await;
    assert_eq!(
        world.service.handle(Request::Access).await,
        Response::error(ErrorKind::NotConnected, "Not connected.")
    );
    let connect = Request::ConnectGoogle {
        account: "gcloud".into(),
        project: "demo-emberfield".into(),
        database: "(default)".into(),
        environment: Environment::Development,
    };
    assert!(matches!(
        world.service.handle(connect).await,
        Response::Status(_)
    ));
    let Response::Access(access) = world.service.handle(Request::Access).await else {
        panic!()
    };
    assert!(access.checked);
    let shown: Vec<(&str, bool)> = access
        .items
        .iter()
        .map(|item| (item.name.as_str(), item.held))
        .collect();
    assert_eq!(
        shown,
        [
            ("datastore.entities.get", true),
            ("datastore.entities.list", true),
            ("datastore.entities.create", false),
            ("datastore.entities.update", false),
            ("datastore.entities.delete", false),
            ("datastore.indexes.list", true),
            ("datastore.databases.list", true),
            ("datastore.databases.get", true),
        ]
    );
}
