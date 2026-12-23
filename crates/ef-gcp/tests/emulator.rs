//! Witnesses against a running Firestore emulator. Set `EF_EMULATOR_HOST=127.0.0.1:8686`; without
//! it every test here reports that it was skipped and passes, so `cargo test` works offline.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::print_stderr,
    clippy::disallowed_methods,
    unused_results,
    reason = "test helpers; the emulator address comes from the environment"
)]

use ef_gcp::{Client, Failure, Target, from_proto, to_proto};
use ef_value::{FieldPath, Kind, Value, decode, encode};
use serde_json::json;

fn host() -> Option<String> {
    let host = std::env::var("EF_EMULATOR_HOST").ok();
    if host.is_none() {
        eprintln!("skipped: EF_EMULATOR_HOST is not set");
    }
    host
}

fn target() -> Target {
    Target {
        project: "demo-emberfield".into(),
        database: "(default)".into(),
    }
}

#[tokio::test]
async fn lists_collections_at_the_root_and_under_a_document() {
    let Some(host) = host() else { return };
    let mut client = Client::emulator(&host, target()).await.unwrap();
    let root = client.list_collection_ids(None, None).await.unwrap();
    assert!(root.ids.contains(&"orders".to_owned()), "{root:?}");
    assert!(root.ids.contains(&"customers".to_owned()), "{root:?}");
    let sub = client
        .list_collection_ids(Some("orders/ord_91B7D"), None)
        .await
        .unwrap();
    assert_eq!(sub.ids, ["items"]);
}

#[tokio::test]
async fn scan_returns_typed_values_with_nothing_coerced() {
    let Some(host) = host() else { return };
    let mut client = Client::emulator(&host, target()).await.unwrap();
    let page = client.scan("orders", 50).await.unwrap();
    assert!(page.read_time.is_some());
    let doc = page
        .documents
        .iter()
        .find(|d| d.name.ends_with("/orders/ord_91B7D"))
        .unwrap();
    assert_eq!(
        client.target().relative(&doc.name),
        Some("orders/ord_91B7D")
    );
    assert_eq!(doc.fields["sequence"], Value::Integer(i64::MAX));
    assert_eq!(doc.fields["total"], Value::Double(1249.0));
    assert_eq!(doc.fields["notes"], Value::Null);
    assert_eq!(doc.fields["status"], Value::String("paid".into()));
    // A key holding a dot is one literal field, not a nested path.
    assert_eq!(doc.fields["a.b"], Value::String("dot".into()));
    let as_map = Value::Map(doc.fields.clone());
    assert_eq!(as_map.get(&FieldPath::parse("a.b").unwrap()), None);
    // Firestore stores microseconds: the nanosecond digits written by the seed are gone.
    assert_eq!(doc.fields["updatedAt"].kind(), Kind::Timestamp);
    let Value::Timestamp(stamp) = &doc.fields["updatedAt"] else {
        panic!()
    };
    assert_eq!(stamp.to_string(), "2026-12-22T18:22:04.123456Z");
    assert!(doc.update_time.is_some() && doc.create_time.is_some());
    // The wire JSON the source editor shows equals what REST returns for the same field.
    assert_eq!(
        encode(&doc.fields["sequence"]),
        json!({"integerValue": "9223372036854775807"})
    );
}

#[tokio::test]
async fn scan_of_a_subcollection_and_of_nothing() {
    let Some(host) = host() else { return };
    let mut client = Client::emulator(&host, target()).await.unwrap();
    let items = client.scan("orders/ord_91B7D/items", 10).await.unwrap();
    assert_eq!(items.documents.len(), 1);
    let none = client.scan("no_such_collection", 10).await.unwrap();
    assert!(none.documents.is_empty(), "zero results is not an error");
    assert!(none.read_time.is_some());
}

#[tokio::test]
async fn a_dead_endpoint_is_a_connect_error_not_empty_results() {
    let result = Client::emulator("127.0.0.1:1", target()).await;
    assert!(
        matches!(result, Err(ef_gcp::Error::Connect(_))),
        "{result:?}"
    );
    assert!(Failure::Unavailable.outcome_unknown());
    assert!(!Failure::PermissionDenied.outcome_unknown());
}

#[test]
fn proto_conversion_round_trips_every_kind() {
    let wire = json!({"mapValue": {"fields": {
        "n": {"nullValue": null}, "b": {"booleanValue": false},
        "i": {"integerValue": "-9223372036854775808"}, "d": {"doubleValue": "NaN"},
        "z": {"doubleValue": -0.0}, "t": {"timestampValue": "0001-01-01T00:00:00Z"},
        "s": {"stringValue": ""}, "y": {"bytesValue": "AAEC"},
        "r": {"referenceValue": "projects/p/databases/(default)/documents/a/b"},
        "g": {"geoPointValue": {"latitude": -90.0, "longitude": 180.0}},
        "a": {"arrayValue": {"values": [{"mapValue": {}}, {"arrayValue": {}}]}},
        "v": {"mapValue": {"fields": {"__type__": {"stringValue": "__vector__"},
              "value": {"arrayValue": {"values": [{"doubleValue": 0.5}]}}}}}
    }}});
    let value = decode(wire).unwrap();
    let back = from_proto(to_proto(&value).unwrap()).unwrap();
    assert_eq!(back, value);
    let Value::Map(fields) = &back else { panic!() };
    assert_eq!(fields["v"], Value::Vector(vec![0.5]));
}

/// A server that takes the connection and every byte sent to it, and never answers.
async fn silent_server() -> String {
    use tokio::io::AsyncReadExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let mut sink = [0_u8; 4096];
                while socket.read(&mut sink).await.is_ok_and(|n| n != 0) {}
            });
        }
    });
    address
}

#[tokio::test]
async fn a_server_that_never_answers_is_given_up_on_at_the_deadline() {
    let short = std::time::Duration::from_millis(300);
    let client = Client::emulator(&silent_server().await, target())
        .await
        .unwrap()
        .with_deadlines(ef_gcp::Deadlines {
            call: short,
            query: short,
        });
    let started = std::time::Instant::now();

    // A write: the outcome is unknown, not a failure.
    let mut fields = ef_value::Fields::new();
    fields.insert("n".to_owned(), Value::Integer(1));
    let wrote = client
        .clone()
        .create_document("scratch/never", &fields)
        .await;
    let Err(ef_gcp::Error::Status { failure, .. }) = wrote else {
        panic!("{wrote:?}")
    };
    assert!(failure.outcome_unknown(), "{failure:?}");

    // A read and a query end too.
    assert!(client.clone().get_document("scratch/never").await.is_err());
    assert!(client.clone().scan("scratch", 5).await.is_err());
    assert!(started.elapsed() < std::time::Duration::from_secs(10));

    // What the app runs with is what Google publishes for its own clients.
    let google = ef_gcp::Deadlines::default();
    assert_eq!((google.call.as_secs(), google.query.as_secs()), (60, 300));
}
