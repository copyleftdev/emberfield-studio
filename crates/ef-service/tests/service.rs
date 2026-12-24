//! Witnesses for the service. The emulator ones need `EF_EMULATOR_HOST`; without it they skip.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::disallowed_methods,
    unused_results,
    reason = "test helpers; the emulator address comes from the environment"
)]

use ef_api::{
    Chord, Command, Density, Environment, ErrorKind, KeyName, Keys, Prefs, Request, Response, Theme,
};
use ef_service::{Env, Service};
use ef_store::Store;

fn service(env: Env) -> Service {
    Service::new(Store::in_memory().unwrap(), env)
}

fn host() -> Option<String> {
    let host = std::env::var("EF_EMULATOR_HOST").ok();
    if host.is_none() {
        eprintln!("skipped: EF_EMULATOR_HOST is not set");
    }
    host
}

fn kind(response: &Response) -> ErrorKind {
    match response {
        Response::Error(error) => error.kind,
        other => panic!("expected an error, got {other:?}"),
    }
}

#[tokio::test]
async fn nothing_works_before_connecting_and_nothing_is_empty_by_mistake() {
    let service = service(Env::default());
    let scan = service
        .handle(Request::Scan {
            collection: "orders".into(),
            limit: 50,
        })
        .await;
    assert_eq!(kind(&scan), ErrorKind::NotConnected);
    let list = service
        .handle(Request::ListCollections {
            parent: None,
            page_token: None,
        })
        .await;
    assert_eq!(kind(&list), ErrorKind::NotConnected);
}

#[tokio::test]
async fn bad_requests_are_refused_by_the_service_itself() {
    let service = service(Env::default());
    for collection in [
        "",
        "orders/ord_1",
        "/orders",
        "orders//items",
        "orders/ord_1/",
    ] {
        let scan = service
            .handle(Request::Scan {
                collection: collection.into(),
                limit: 50,
            })
            .await;
        assert_eq!(kind(&scan), ErrorKind::Invalid, "{collection:?}");
    }
    let zero = service
        .handle(Request::Scan {
            collection: "orders".into(),
            limit: 0,
        })
        .await;
    assert_eq!(kind(&zero), ErrorKind::Invalid);
    let parent = Some("orders".to_owned());
    let list = service
        .handle(Request::ListCollections {
            parent,
            page_token: None,
        })
        .await;
    assert_eq!(kind(&list), ErrorKind::Invalid);
    assert!(
        service
            .handle_json("{\"op\":\"drop_everything\"}")
            .await
            .contains("\"invalid\"")
    );
}

#[tokio::test]
async fn prefs_default_then_persist() {
    let service = service(Env::default());
    let Response::Status(first) = service.handle(Request::Status).await else {
        panic!()
    };
    assert_eq!(first.prefs, Prefs::default());
    assert!(first.connection.is_none());
    let prefs = Prefs {
        theme: Theme::Light,
        density: Density::Compact,
        default_limit: 250,
        typed_confirm: false,
        redact_log: true,
        keys: moved_keys(),
    };
    assert_eq!(
        service.handle(Request::SetPrefs { prefs }).await,
        Response::Done
    );
    let Response::Status(second) = service.handle(Request::Status).await else {
        panic!()
    };
    assert_eq!(second.prefs, prefs);

    // A limit that is not one of the choices is refused and the saved record stays.
    let odd = Prefs {
        default_limit: 7,
        ..prefs
    };
    let Response::Error(error) = service.handle(Request::SetPrefs { prefs: odd }).await else {
        panic!()
    };
    assert_eq!(error.kind, ErrorKind::Invalid);

    // A record saved before the newer preferences existed takes their defaults.
    let old: Prefs = serde_json::from_str(r#"{"theme":"light","density":"compact"}"#).unwrap();
    assert_eq!(
        (
            old.default_limit,
            old.typed_confirm,
            old.redact_log,
            old.keys
        ),
        (ef_api::DEFAULT_LIMIT, true, false, Keys::default())
    );
    bad_shortcuts_are_refused(&service, prefs).await;
}

/// Shortcuts other than the defaults: run on Ctrl R, the palette on Ctrl Shift P.
fn moved_keys() -> Keys {
    let mut keys = Keys::default();
    keys.set(Command::Run, Chord::plain(KeyName::Char('r')));
    keys.set(
        Command::Palette,
        Chord {
            key: KeyName::Char('p'),
            shift: true,
        },
    );
    assert_eq!(keys.problem(), None);
    assert_eq!(Keys::default().problem(), None);
    keys
}

/// One shortcut for two commands, the clipboard's shortcuts and a key that is no letter are
/// each refused, and what was saved stays.
async fn bad_shortcuts_are_refused(service: &Service, saved: Prefs) {
    let twice = Chord::plain(KeyName::Char('s'));
    let paste = Chord::plain(KeyName::Char('v'));
    let odd = Chord::plain(KeyName::Char('/'));
    let upper = Chord::plain(KeyName::Char('K'));
    for chord in [twice, paste, odd, upper] {
        let mut keys = saved.keys;
        keys.set(Command::Undo, chord);
        assert!(keys.problem().is_some(), "{chord:?}");
        let prefs = Prefs { keys, ..saved };
        let Response::Error(error) = service.handle(Request::SetPrefs { prefs }).await else {
            panic!("{chord:?} was accepted")
        };
        assert_eq!(error.kind, ErrorKind::Invalid);
    }
    // With Shift, V is nobody's.
    let mut keys = saved.keys;
    keys.set(
        Command::Undo,
        Chord {
            shift: true,
            ..paste
        },
    );
    assert_eq!(keys.problem(), None);
    let Response::Status(status) = service.handle(Request::Status).await else {
        panic!()
    };
    assert_eq!(status.prefs, saved);
}

#[tokio::test]
async fn what_is_kept_on_this_computer_is_counted_and_forgotten_by_kind() {
    let service = service(Env::default());
    let empty = ef_api::LocalData {
        recent: 0,
        drafts: 0,
        query_sets: 0,
    };
    assert_eq!(
        service.handle(Request::LocalData).await,
        Response::Local(empty)
    );
    for what in [
        ef_api::LocalKind::Recent,
        ef_api::LocalKind::Drafts,
        ef_api::LocalKind::Queries,
    ] {
        assert_eq!(
            service.handle(Request::ClearLocal { what }).await,
            Response::Local(empty)
        );
    }
}

#[tokio::test]
async fn a_dead_emulator_is_unreachable_not_connected() {
    let service = service(Env::default());
    let connect = Request::ConnectEmulator {
        host: "127.0.0.1:1".into(),
        project: "demo-emberfield".into(),
        database: "(default)".into(),
    };
    assert_eq!(kind(&service.handle(connect).await), ErrorKind::Unreachable);
    let Response::Status(status) = service.handle(Request::Status).await else {
        panic!()
    };
    assert!(status.connection.is_none());
}

#[tokio::test]
async fn the_emulator_is_found_connected_listed_and_scanned() {
    let Some(host) = host() else { return };
    let env = Env {
        emulator_host: Some(host.clone()),
        project: None,
        temp_dir: std::env::temp_dir(),
        ..Env::default()
    };
    let service = service(env);
    let Response::Status(status) = service.handle(Request::Status).await else {
        panic!()
    };
    let found = status.emulators.iter().find(|e| e.host == host).unwrap();
    // The hub file supplies the project the variable does not carry.
    assert_eq!(
        found.project.as_deref(),
        Some("demo-emberfield"),
        "{status:?}"
    );

    let connect = Request::ConnectEmulator {
        host: host.clone(),
        project: "demo-emberfield".into(),
        database: "(default)".into(),
    };
    let Response::Status(status) = service.handle(connect).await else {
        panic!()
    };
    let connection = status.connection.unwrap();
    assert_eq!(connection.environment, Environment::Emulator);
    assert!(
        !connection.read_only,
        "an emulator is the one place writes are allowed"
    );

    let list = service
        .handle(Request::ListCollections {
            parent: None,
            page_token: None,
        })
        .await;
    let Response::Collections(collections) = list else {
        panic!("{list:?}")
    };
    assert!(collections.ids.contains(&"orders".to_owned()));

    let scan = service
        .handle(Request::Scan {
            collection: "orders".into(),
            limit: 50,
        })
        .await;
    let Response::Page(page) = scan else {
        panic!("{scan:?}")
    };
    let doc = page
        .documents
        .iter()
        .find(|d| d.path == "orders/ord_91B7D")
        .unwrap();
    assert_eq!(
        doc.fields["sequence"]["integerValue"],
        "9223372036854775807"
    );
    assert!(doc.fields.contains_key("a.b"));
    assert!(page.read_time.is_some());
}

#[tokio::test]
async fn the_exchange_survives_json_and_disconnect_clears_the_connection() {
    let Some(host) = host() else { return };
    let service = service(Env::default());
    let connect = Request::ConnectEmulator {
        host,
        project: "demo-emberfield".into(),
        database: "(default)".into(),
    };
    assert!(matches!(service.handle(connect).await, Response::Status(_)));
    // The whole exchange survives JSON, as the webview will see it.
    let text = service
        .handle_json(
            &Request::Scan {
                collection: "orders".into(),
                limit: 1,
            }
            .to_json(),
        )
        .await;
    let Response::Page(one) = Response::from_json(&text) else {
        panic!("{text}")
    };
    assert_eq!(one.documents.len(), 1);

    let Response::Status(after) = service.handle(Request::Disconnect).await else {
        panic!()
    };
    assert!(after.connection.is_none());
}

/// Create `scratch/{id}` over the emulator's REST interface.
async fn create(host: &str, id: &str) {
    let url = format!(
        "http://{host}/v1/projects/demo-emberfield/databases/(default)/documents/scratch/{id}"
    );
    let body = serde_json::json!({"fields": {"n": {"integerValue": "1"}}});
    let reply = reqwest::Client::new()
        .patch(url)
        .bearer_auth("owner")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert!(reply.status().is_success());
}

#[tokio::test]
async fn a_document_is_read_written_once_and_a_second_stale_write_is_a_conflict() {
    let Some(host) = host() else { return };
    create(&host, "s1").await;
    let service = service(Env {
        emulator_host: Some(host.clone()),
        temp_dir: std::env::temp_dir(),
        ..Env::default()
    });
    let write = |base: String| Request::WriteDocument {
        path: "scratch/s1".into(),
        writes: vec![set(&["n"], serde_json::json!({"integerValue": "2"}))],
        base_update_time: base,
    };
    assert_eq!(
        kind(&service.handle(write("2026-01-01T00:00:00Z".into())).await),
        ErrorKind::NotConnected
    );
    let connect = Request::ConnectEmulator {
        host,
        project: "demo-emberfield".into(),
        database: "(default)".into(),
    };
    assert!(matches!(service.handle(connect).await, Response::Status(_)));

    let get = Request::GetDocument {
        path: "scratch/s1".into(),
    };
    let Response::Document(Some(loaded)) = service.handle(get.clone()).await else {
        panic!("expected the document");
    };
    let base = loaded.update_time.unwrap();
    assert_eq!(
        kind(&service.handle(write("yesterday".into())).await),
        ErrorKind::Invalid
    );
    let Response::Written { update_time } = service.handle(write(base.clone())).await else {
        panic!("expected a write");
    };
    assert!(update_time > base);
    // The same base again: the document has moved on, so nothing is written.
    assert_eq!(
        kind(&service.handle(write(base)).await),
        ErrorKind::Conflict
    );
    let Response::Document(Some(now)) = service.handle(get.clone()).await else {
        panic!("expected the document");
    };
    assert_eq!(now.update_time, Some(update_time));
    let missing = service
        .handle(Request::GetDocument {
            path: "scratch/none".into(),
        })
        .await;
    assert_eq!(missing, Response::Document(None));
}

#[tokio::test]
async fn one_key_is_written_by_path_and_a_deleted_document_can_be_put_back_once() {
    let Some(host) = host() else { return };
    create(&host, "s3").await;
    let service = service(Env {
        emulator_host: Some(host.clone()),
        temp_dir: std::env::temp_dir(),
        ..Env::default()
    });
    let connect = Request::ConnectEmulator {
        host,
        project: "demo-emberfield".into(),
        database: "(default)".into(),
    };
    assert!(matches!(service.handle(connect).await, Response::Status(_)));
    let get = Request::GetDocument {
        path: "scratch/s3".into(),
    };
    let Response::Document(Some(loaded)) = service.handle(get.clone()).await else {
        panic!("expected the document");
    };

    // One key of a map, by path: the write is refused if a path has an empty key.
    let nested = |path: &[&str]| Request::WriteDocument {
        path: "scratch/s3".into(),
        writes: vec![set(path, serde_json::json!({"stringValue": "Salem"}))],
        base_update_time: loaded.update_time.clone().unwrap(),
    };
    assert_eq!(
        kind(&service.handle(nested(&["ship", ""])).await),
        ErrorKind::Invalid
    );
    let Response::Written { update_time } = service.handle(nested(&["ship", "city"])).await else {
        panic!("expected a write");
    };
    let Response::Document(Some(now)) = service.handle(get.clone()).await else {
        panic!("expected the document");
    };
    assert_eq!(
        serde_json::Value::Object(now.fields),
        serde_json::json!({
            "n": {"integerValue": "1"},
            "ship": {"mapValue": {"fields": {"city": {"stringValue": "Salem"}}}},
        })
    );

    // A delete with an old time is a conflict; with the current one the document goes.
    let delete = |base: String| Request::DeleteDocument {
        path: "scratch/s3".into(),
        base_update_time: base,
    };
    assert_eq!(
        kind(&service.handle(delete("2026-01-01T00:00:00Z".into())).await),
        ErrorKind::Conflict
    );
    assert_eq!(
        service.handle(delete(update_time)).await,
        Response::Deleted { found_gone: false }
    );
    assert_eq!(service.handle(get.clone()).await, Response::Document(None));

    // Put back what was deleted: only where there is no document.
    let create = Request::CreateDocument {
        path: "scratch/s3".into(),
        fields: serde_json::from_value(serde_json::json!({"n": {"integerValue": "2"}})).unwrap(),
    };
    assert!(matches!(
        service.handle(create.clone()).await,
        Response::Written { .. }
    ));
    assert_eq!(kind(&service.handle(create).await), ErrorKind::Conflict);
}

fn set(path: &[&str], value: serde_json::Value) -> ef_api::FieldWrite {
    ef_api::FieldWrite {
        path: path.iter().map(|s| (*s).to_owned()).collect(),
        value: Some(value),
    }
}

#[tokio::test]
async fn a_draft_is_kept_per_document_and_per_database_until_it_is_dropped() {
    let Some(host) = host() else { return };
    let service = service(Env {
        emulator_host: Some(host.clone()),
        temp_dir: std::env::temp_dir(),
        ..Env::default()
    });
    let load = |path: &str| Request::LoadDraft { path: path.into() };
    assert_eq!(
        kind(&service.handle(load("scratch/s1")).await),
        ErrorKind::NotConnected
    );
    let connect = |database: &str| Request::ConnectEmulator {
        host: host.clone(),
        project: "demo-emberfield".into(),
        database: database.into(),
    };
    assert!(matches!(
        service.handle(connect("(default)")).await,
        Response::Status(_)
    ));
    assert_eq!(
        service.handle(load("scratch/s1")).await,
        Response::Draft(None)
    );
    let draft = ef_api::SavedDraft {
        base_update_time: "2026-01-01T00:00:00Z".into(),
        writes: vec![set(
            &["n"],
            serde_json::json!({"integerValue": "9007199254740993"}),
        )],
    };
    let save = Request::SaveDraft {
        path: "scratch/s1".into(),
        draft: draft.clone(),
    };
    assert_eq!(service.handle(save).await, Response::Done);
    assert_eq!(
        service.handle(load("scratch/s1")).await,
        Response::Draft(Some(draft))
    );
    assert_eq!(
        service.handle(load("scratch/s2")).await,
        Response::Draft(None)
    );
    // Another database of the same project does not see it.
    assert!(matches!(
        service.handle(connect("other")).await,
        Response::Status(_)
    ));
    assert_eq!(
        service.handle(load("scratch/s1")).await,
        Response::Draft(None)
    );
    assert!(matches!(
        service.handle(connect("(default)")).await,
        Response::Status(_)
    ));
    let drop_it = Request::DropDraft {
        path: "scratch/s1".into(),
    };
    assert_eq!(service.handle(drop_it).await, Response::Done);
    assert_eq!(
        service.handle(load("scratch/s1")).await,
        Response::Draft(None)
    );
}

#[tokio::test]
async fn the_next_page_starts_after_the_last_row_and_a_written_limit_has_no_pages() {
    let Some(host) = host() else { return };
    let service = service(Env {
        emulator_host: Some(host.clone()),
        temp_dir: std::env::temp_dir(),
        ..Env::default()
    });
    let connect = Request::ConnectEmulator {
        host,
        project: "demo-emberfield".into(),
        database: "(default)".into(),
    };
    assert!(matches!(service.handle(connect).await, Response::Status(_)));
    let run = |sql: &str, after: Option<ef_api::Document>| Request::RunQuery {
        sql: sql.into(),
        default_limit: 2,
        after,
        engine: ef_api::Engine::Core,
        pages_before: 0,
    };
    let sql = "SELECT * FROM orders ORDER BY total DESC";
    let mut seen = Vec::new();
    let mut after = None;
    for _ in 0..4 {
        let Response::Query(page) = service.handle(run(sql, after.take())).await else {
            panic!("expected a page");
        };
        seen.extend(page.documents.iter().map(|d| d.path.clone()));
        if page.documents.len() < 2 {
            break;
        }
        after = page.documents.into_iter().last();
    }
    let Response::Query(whole) = service
        .handle(Request::RunQuery {
            sql: sql.into(),
            default_limit: 50,
            after: None,
            engine: ef_api::Engine::Core,
            pages_before: 0,
        })
        .await
    else {
        panic!("expected the whole result");
    };
    let all: Vec<String> = whole.documents.iter().map(|d| d.path.clone()).collect();
    assert!(
        all.len() > 2,
        "the seed has too few orders to page: {all:?}"
    );
    assert_eq!(seen, all);

    let last = whole.documents.into_iter().last();
    let limited = run("SELECT * FROM orders LIMIT 2", last.clone());
    assert_eq!(kind(&service.handle(limited).await), ErrorKind::Invalid);
    let narrow = run(
        "SELECT status FROM orders ORDER BY total",
        last.map(|mut d| {
            d.fields.remove("total");
            d
        }),
    );
    assert_eq!(kind(&service.handle(narrow).await), ErrorKind::Invalid);
}

#[tokio::test]
async fn a_bulk_write_reports_each_document_and_is_checked_before_it_is_sent() {
    use ef_api::{BulkItem, BulkState};
    let Some(host) = host() else { return };
    for id in ["k1", "k2"] {
        create(&host, id).await;
    }
    let service = service(Env {
        emulator_host: Some(host.clone()),
        temp_dir: std::env::temp_dir(),
        ..Env::default()
    });
    let connect = Request::ConnectEmulator {
        host,
        project: "demo-emberfield".into(),
        database: "(default)".into(),
    };
    assert!(matches!(service.handle(connect).await, Response::Status(_)));
    let paths = vec![
        "scratch/k1".to_owned(),
        "scratch/none".to_owned(),
        "scratch/k2".to_owned(),
    ];
    let Response::Documents(read) = service.handle(Request::GetDocuments { paths }).await else {
        panic!("expected documents");
    };
    assert_eq!(
        read.iter().map(Option::is_some).collect::<Vec<_>>(),
        [true, false, true]
    );
    let time = |index: usize| read[index].as_ref().unwrap().update_time.clone().unwrap();
    let item = |path: &str, base: String, delete: bool| BulkItem {
        path: path.into(),
        base_update_time: base,
        writes: (!delete).then(|| vec![set(&["n"], serde_json::json!({"integerValue": "5"}))]),
    };
    let bulk = |items| Request::BulkWrite { items };
    // Refused before anything is sent: a path twice, a bad time, nothing at all.
    let twice = vec![
        item("scratch/k1", time(0), false),
        item("scratch/k1", time(0), true),
    ];
    assert_eq!(kind(&service.handle(bulk(twice)).await), ErrorKind::Invalid);
    let bad = vec![item("scratch/k1", "yesterday".into(), false)];
    assert_eq!(kind(&service.handle(bulk(bad)).await), ErrorKind::Invalid);
    assert_eq!(
        kind(&service.handle(bulk(Vec::new())).await),
        ErrorKind::Invalid
    );

    // k1 is updated; k2 is planned against an old time and is left alone.
    let mixed = vec![
        item("scratch/k1", time(0), false),
        item("scratch/k2", "2026-01-01T00:00:00Z".into(), true),
    ];
    let Response::Bulk(results) = service.handle(bulk(mixed)).await else {
        panic!("expected results");
    };
    assert_eq!(results[0].state, BulkState::Applied);
    assert!(
        results[0]
            .update_time
            .as_ref()
            .is_some_and(|t| *t > time(0))
    );
    assert_eq!(results[1].state, BulkState::Conflict);
    let get = Request::GetDocument {
        path: "scratch/k2".into(),
    };
    assert!(matches!(
        service.handle(get).await,
        Response::Document(Some(_))
    ));
}

#[tokio::test]
async fn saved_queries_are_kept_by_name_per_database_and_an_emulator_keeps_no_indexes() {
    let Some(host) = host() else { return };
    let service = service(Env {
        emulator_host: Some(host.clone()),
        temp_dir: std::env::temp_dir(),
        ..Env::default()
    });
    assert_eq!(
        kind(&service.handle(Request::ListQueries).await),
        ErrorKind::NotConnected
    );
    let connect = |database: &str| Request::ConnectEmulator {
        host: host.clone(),
        project: "demo-emberfield".into(),
        database: database.into(),
    };
    let save = |name: &str, sql: &str| Request::SaveQuery {
        name: name.into(),
        sql: sql.into(),
    };
    let names = |response: Response| match response {
        Response::Queries(queries) => queries
            .into_iter()
            .map(|q| format!("{}={}", q.name, q.sql))
            .collect::<Vec<_>>(),
        other => panic!("expected queries, got {other:?}"),
    };
    assert!(matches!(
        service.handle(connect("(default)")).await,
        Response::Status(_)
    ));
    assert!(names(service.handle(Request::ListQueries).await).is_empty());
    assert_eq!(
        kind(&service.handle(save("  ", "SELECT * FROM a")).await),
        ErrorKind::Invalid
    );
    assert_eq!(
        kind(&service.handle(save("x", " ")).await),
        ErrorKind::Invalid
    );
    drop(service.handle(save("paid", "SELECT * FROM orders")).await);
    drop(service.handle(save("Big", "SELECT * FROM b")).await);
    // The same name again replaces; the list is by name whatever the case.
    let listed = names(
        service
            .handle(save(" paid ", "SELECT * FROM orders LIMIT 5"))
            .await,
    );
    assert_eq!(
        listed,
        ["Big=SELECT * FROM b", "paid=SELECT * FROM orders LIMIT 5"]
    );

    // Another database of the same project has its own list.
    assert!(matches!(
        service.handle(connect("other")).await,
        Response::Status(_)
    ));
    assert!(names(service.handle(Request::ListQueries).await).is_empty());
    assert!(matches!(
        service.handle(connect("(default)")).await,
        Response::Status(_)
    ));
    let left = names(
        service
            .handle(Request::DeleteQuery { name: "Big".into() })
            .await,
    );
    assert_eq!(left, ["paid=SELECT * FROM orders LIMIT 5"]);
    assert_eq!(names(service.handle(Request::ListQueries).await), left);

    kept_data_is_counted_and_forgotten(&service).await;
}

/// An emulator keeps no indexes. Then, after two databases were connected to and one holds a
/// saved query: what is kept is counted and forgotten by kind.
async fn kept_data_is_counted_and_forgotten(service: &Service) {
    match service.handle(Request::ListIndexes).await {
        Response::Indexes(list) => assert!(!list.kept && list.indexes.is_empty()),
        other => panic!("expected an index list, got {other:?}"),
    }
    let local = |response: Response| match response {
        Response::Local(found) => (found.recent, found.drafts, found.query_sets),
        other => panic!("expected local data, got {other:?}"),
    };
    assert_eq!(local(service.handle(Request::LocalData).await), (2, 0, 1));
    let clear = |what| Request::ClearLocal { what };
    assert_eq!(
        local(service.handle(clear(ef_api::LocalKind::Queries)).await),
        (2, 0, 0)
    );
    match service.handle(Request::ListQueries).await {
        Response::Queries(queries) => assert!(queries.is_empty()),
        other => panic!("expected queries, got {other:?}"),
    }
    assert_eq!(
        local(service.handle(clear(ef_api::LocalKind::Recent)).await),
        (0, 0, 0)
    );
    let Response::Status(status) = service.handle(Request::Status).await else {
        panic!()
    };
    assert!(status.recent.is_empty() && status.connection.is_some());
}

/// The never-written parent under `treetest/root/b` is named when asked for.
async fn missing_parents_are_named(service: &Service) {
    let Response::Missing(missing) = service
        .handle(Request::ListMissing {
            collection: "treetest/root/b".into(),
        })
        .await
    else {
        panic!("expected the missing documents");
    };
    assert_eq!(missing.paths, ["treetest/root/b/ghost"]);
    assert_eq!((missing.read, missing.partial), (2, false));
    let not_a_collection = Request::ListMissing {
        collection: "treetest/root".into(),
    };
    assert_eq!(
        kind(&service.handle(not_a_collection).await),
        ErrorKind::Invalid
    );
}

#[tokio::test]
async fn everything_below_a_document_is_listed_parents_first_and_nothing_beside_it() {
    let Some(host) = host() else { return };
    let service = service(Env {
        emulator_host: Some(host.clone()),
        temp_dir: std::env::temp_dir(),
        ..Env::default()
    });
    let connect = Request::ConnectEmulator {
        host,
        project: "demo-emberfield".into(),
        database: "(default)".into(),
    };
    assert!(matches!(service.handle(connect).await, Response::Status(_)));
    let make = |path: &str| Request::CreateDocument {
        path: path.into(),
        fields: serde_json::from_value(serde_json::json!({"n": {"integerValue": "1"}})).unwrap(),
    };
    let paths = [
        "treetest/root",
        "treetest/root/a/a1",
        "treetest/root/a/a2",
        "treetest/root/a/a1/deep/d1",
        "treetest/root/b/b1",
        // `ghost` is never written: only the document below it exists.
        "treetest/root/b/ghost/under/u1",
        "treetest/sibling",
        "treetest/sibling/a/x1",
    ];
    for path in paths {
        // A run before this one may have left the document; either way it is there now.
        let _made = service.handle(make(path)).await;
    }
    let Response::Tree(tree) = service
        .handle(Request::ListTree {
            path: "treetest/root".into(),
        })
        .await
    else {
        panic!("expected a tree");
    };
    assert!(!tree.partial);
    let listed: Vec<&str> = tree.docs.iter().map(|doc| doc.path.as_str()).collect();
    assert_eq!(
        listed,
        [
            "treetest/root/a/a1",
            "treetest/root/a/a2",
            "treetest/root/b/b1",
            "treetest/root/a/a1/deep/d1",
            "treetest/root/b/ghost/under/u1",
        ]
    );
    assert!(tree.docs.iter().all(|doc| doc.update_time.is_some()));
    missing_parents_are_named(&service).await;
    let not_a_document = Request::ListTree {
        path: "treetest".into(),
    };
    assert_eq!(
        kind(&service.handle(not_a_document).await),
        ErrorKind::Invalid
    );
}

/// Poll the watch until `enough` says so, gathering what arrives. Half a second at most per
/// wait and twenty waits: a bound on the test, not a tuned value.
async fn gather(
    service: &Service,
    enough: impl Fn(bool, &[ef_api::WatchChange]) -> bool,
) -> (bool, Vec<ef_api::WatchChange>) {
    let mut all = Vec::new();
    let mut live = false;
    for _wait in 0..20 {
        let Response::Watch(state) = service.handle(Request::PollWatch).await else {
            panic!("expected a watch state");
        };
        assert_eq!(state.ended, None);
        live |= state.live;
        all.extend(state.changes);
        if enough(live, &all) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    (live, all)
}

/// What a watch said, as `+path` and `-path`.
fn said(changes: &[ef_api::WatchChange]) -> Vec<String> {
    changes
        .iter()
        .map(|change| match change {
            ef_api::WatchChange::Upsert { document } => format!("+{}", document.path),
            ef_api::WatchChange::Gone { path } => format!("-{path}"),
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_watched_query_reports_its_result_then_each_change_and_stops_when_told() {
    let Some(host) = host() else { return };
    let service = service(Env {
        emulator_host: Some(host.clone()),
        temp_dir: std::env::temp_dir(),
        ..Env::default()
    });
    assert_eq!(
        kind(&service.handle(Request::PollWatch).await),
        ErrorKind::Invalid
    );
    let connect = Request::ConnectEmulator {
        host,
        project: "demo-emberfield".into(),
        database: "(default)".into(),
    };
    assert!(matches!(service.handle(connect).await, Response::Status(_)));
    // A collection of this run's own, so an earlier run's documents are not in the way.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let collection = format!("watch{stamp}");
    let make = |id: &str, n: i64| Request::CreateDocument {
        path: format!("{collection}/{id}"),
        fields: serde_json::from_value(serde_json::json!({"n": {"integerValue": n.to_string()}}))
            .unwrap(),
    };
    assert!(matches!(
        service.handle(make("w1", 1)).await,
        Response::Written { .. }
    ));
    let watch = Request::Watch {
        sql: format!("SELECT * FROM {collection}"),
        default_limit: 50,
    };
    assert!(matches!(service.handle(watch).await, Response::Watch(_)));
    let (live, first) = gather(&service, |live, _| live).await;
    assert!(live, "the watch never became live");
    assert_eq!(said(&first), [format!("+{collection}/w1")]);

    // A new document, then a delete of the first: both arrive, in order.
    assert!(matches!(
        service.handle(make("w2", 2)).await,
        Response::Written { .. }
    ));
    let ef_api::WatchChange::Upsert { document } = &first[0] else {
        panic!("expected the first document");
    };
    let delete = Request::DeleteDocument {
        path: document.path.clone(),
        base_update_time: document.update_time.clone().unwrap(),
    };
    assert!(matches!(
        service.handle(delete).await,
        Response::Deleted { .. }
    ));
    let (_, later) = gather(&service, |_, all| all.len() >= 2).await;
    assert_eq!(
        said(&later),
        [format!("+{collection}/w2"), format!("-{collection}/w1")]
    );

    assert_eq!(service.handle(Request::Unwatch).await, Response::Done);
    assert_eq!(
        kind(&service.handle(Request::PollWatch).await),
        ErrorKind::Invalid
    );
}

/// Connect to the emulator at `host` as `project` and return what the connection says.
async fn connect(service: &Service, host: &str, project: &str) -> ef_api::Connection {
    let connect = Request::ConnectEmulator {
        host: host.into(),
        project: project.into(),
        database: "(default)".into(),
    };
    let Response::Status(status) = service.handle(connect).await else {
        panic!("expected a connection");
    };
    status.connection.unwrap()
}

fn pipeline(sql: &str, default_limit: i32, pages_before: u32) -> Request {
    Request::RunQuery {
        sql: sql.into(),
        default_limit,
        after: None,
        engine: ef_api::Engine::Pipeline,
        pages_before,
    }
}

#[tokio::test]
async fn an_emulator_says_its_edition_and_only_enterprise_runs_pipelines() {
    let (Some(standard), Ok(enterprise)) = (host(), std::env::var("EF_ENTERPRISE_HOST")) else {
        eprintln!("skipped: EF_ENTERPRISE_HOST is not set");
        return;
    };
    let sql = "SELECT * FROM orders ORDER BY total DESC";

    let service = service(Env::default());
    let connection = connect(&service, &standard, "demo-emberfield").await;
    assert_eq!(connection.edition, Some(ef_api::Edition::Standard));
    let refused = service.handle(pipeline(sql, 50, 0)).await;
    assert_eq!(kind(&refused), ErrorKind::Invalid, "{refused:?}");
    let Response::Query(core) = service
        .handle(Request::RunQuery {
            sql: sql.into(),
            default_limit: 50,
            after: None,
            engine: ef_api::Engine::Core,
            pages_before: 0,
        })
        .await
    else {
        panic!("expected the core answer");
    };
    let want: Vec<String> = core.documents.iter().map(|d| d.path.clone()).collect();

    let connection = connect(&service, &enterprise, "demo-emberfield-enterprise").await;
    assert_eq!(connection.edition, Some(ef_api::Edition::Enterprise));
    let Response::Query(whole) = service.handle(pipeline(sql, 50, 0)).await else {
        panic!("expected the pipeline answer");
    };
    assert_eq!(whole.engine, ef_api::Engine::Pipeline);
    let got: Vec<String> = whole.documents.iter().map(|d| d.path.clone()).collect();
    assert_eq!(got, want);

    // Pages are counted: walking them two at a time gives the whole result, once each.
    let mut walked = Vec::new();
    for page in 0..4 {
        let Response::Query(part) = service.handle(pipeline(sql, 2, page)).await else {
            panic!("expected a page");
        };
        walked.extend(part.documents.iter().map(|d| d.path.clone()));
    }
    assert_eq!(walked, want);
}
