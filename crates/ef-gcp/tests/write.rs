//! Witnesses for the guarded field update, against the emulator (`make emulator`). Each test
//! works in its own document under `scratch`, so the seeded collections are never touched.
//! Skipped without `EF_EMULATOR_HOST`.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::print_stderr,
    clippy::disallowed_methods,
    unused_results,
    reason = "test helpers; the emulator address comes from the environment"
)]

use ef_gcp::{Client, Error, Failure, FieldWrite, Target};
use ef_value::{FieldPath, Fields, Value};
use serde_json::json;

fn write(path: &[&str], value: Option<Value>) -> FieldWrite {
    FieldWrite {
        path: FieldPath::new(path.iter().map(|s| (*s).to_owned()).collect()).unwrap(),
        value,
    }
}

async fn client() -> Option<(Client, String)> {
    let Ok(host) = std::env::var("EF_EMULATOR_HOST") else {
        eprintln!("skipped: EF_EMULATOR_HOST is not set");
        return None;
    };
    let target = Target {
        project: "demo-emberfield".into(),
        database: "(default)".into(),
    };
    Some((Client::emulator(&host, target).await.unwrap(), host))
}

/// Create `scratch/{id}` over the emulator's REST interface, as some other program would.
async fn create(host: &str, id: &str, b: &str) {
    let url = format!(
        "http://{host}/v1/projects/demo-emberfield/databases/(default)/documents/scratch/{id}"
    );
    let body = json!({"fields": {
        "a": {"integerValue": "1"}, "b": {"stringValue": b}, "c": {"booleanValue": true},
    }});
    let reply = reqwest::Client::new()
        .patch(url)
        .bearer_auth("owner")
        .json(&body)
        .send()
        .await
        .unwrap();
    assert!(
        reply.status().is_success(),
        "{}",
        reply.text().await.unwrap()
    );
}

#[tokio::test]
async fn an_update_touches_only_the_named_fields_and_keeps_their_types() {
    let Some((mut client, host)) = client().await else {
        return;
    };
    create(&host, "w1", "x").await;
    let before = client.get_document("scratch/w1").await.unwrap().unwrap();
    assert_eq!(before.fields.get("a"), Some(&Value::Integer(1)));

    let mut inner = Fields::new();
    inner.insert(
        "deep".into(),
        Value::Array(vec![Value::Null, Value::Double(0.5)]),
    );
    let writes = [
        write(&["a"], Some(Value::Integer(i64::MAX))),
        write(&["d"], Some(Value::Map(inner.clone()))),
        // A dot in a field name is part of the name, not a path into a map.
        write(&["x.y"], Some(Value::String("literal".into()))),
        write(&["b"], None),
    ];
    let stamp = client
        .update_fields("scratch/w1", &writes, before.update_time.unwrap())
        .await
        .unwrap();
    assert!(stamp > before.update_time.unwrap());

    let after = client.get_document("scratch/w1").await.unwrap().unwrap();
    assert_eq!(after.update_time, Some(stamp));
    assert_eq!(after.fields.get("a"), Some(&Value::Integer(i64::MAX)));
    assert_eq!(after.fields.get("b"), None, "deleted");
    assert_eq!(
        after.fields.get("c"),
        Some(&Value::Boolean(true)),
        "untouched"
    );
    assert_eq!(after.fields.get("d"), Some(&Value::Map(inner)));
    assert_eq!(
        after.fields.get("x.y"),
        Some(&Value::String("literal".into()))
    );
    assert_eq!(after.fields.get("x"), None);
}

#[tokio::test]
async fn a_stale_base_writes_nothing_and_a_missing_document_is_none() {
    let Some((mut client, host)) = client().await else {
        return;
    };
    create(&host, "w2", "x").await;
    let loaded = client.get_document("scratch/w2").await.unwrap().unwrap();
    // Somebody else changes the document after we loaded. (A write that changes nothing leaves
    // `update_time` as it was, so it would not count as a change.)
    create(&host, "w2", "theirs").await;
    let set = [write(&["a"], Some(Value::Integer(2)))];
    let refused = client
        .update_fields("scratch/w2", &set, loaded.update_time.unwrap())
        .await;
    match refused {
        Err(Error::Status {
            failure: Failure::FailedPrecondition,
            ..
        }) => {}
        other => panic!("expected a failed precondition, got {other:?}"),
    }
    let now = client.get_document("scratch/w2").await.unwrap().unwrap();
    assert_eq!(
        now.fields.get("a"),
        Some(&Value::Integer(1)),
        "nothing was written"
    );

    assert_eq!(client.get_document("scratch/none").await.unwrap(), None);
    // A document that is gone cannot be updated into existence.
    let gone = client
        .update_fields("scratch/none", &set, loaded.update_time.unwrap())
        .await;
    assert!(
        matches!(
            gone,
            Err(Error::Status {
                failure: Failure::FailedPrecondition | Failure::NotFound,
                ..
            })
        ),
        "{gone:?}"
    );
}

#[tokio::test]
async fn a_delete_is_guarded_and_leaves_subcollections_alone() {
    let Some((mut client, host)) = client().await else {
        return;
    };
    create(&host, "w3", "x").await;
    create(&host, "w3/sub/child", "kept").await;
    let loaded = client.get_document("scratch/w3").await.unwrap().unwrap();
    create(&host, "w3", "theirs").await;
    let stale = client
        .delete_document("scratch/w3", loaded.update_time.unwrap())
        .await;
    assert!(
        matches!(
            stale,
            Err(Error::Status {
                failure: Failure::FailedPrecondition,
                ..
            })
        ),
        "{stale:?}"
    );
    let now = client.get_document("scratch/w3").await.unwrap().unwrap();
    assert_eq!(
        now.fields.get("b"),
        Some(&Value::String("theirs".into())),
        "still there"
    );

    client
        .delete_document("scratch/w3", now.update_time.unwrap())
        .await
        .unwrap();
    assert_eq!(client.get_document("scratch/w3").await.unwrap(), None);
    let child = client.get_document("scratch/w3/sub/child").await.unwrap();
    assert!(
        child.is_some(),
        "a document in a subcollection is not deleted with its parent"
    );
    // Deleting what is already gone deletes nothing and says so.
    let again = client
        .delete_document("scratch/w3", now.update_time.unwrap())
        .await;
    assert!(
        matches!(
            again,
            Err(Error::Status {
                failure: Failure::FailedPrecondition | Failure::NotFound,
                ..
            })
        ),
        "{again:?}"
    );
}

#[tokio::test]
async fn a_write_to_one_key_of_a_map_leaves_its_sibling_keys_alone() {
    let Some((mut client, host)) = client().await else {
        return;
    };
    create(&host, "w4", "x").await;
    let first = client.get_document("scratch/w4").await.unwrap().unwrap();
    let mut ship = Fields::new();
    ship.insert("city".into(), Value::String("Portland".into()));
    ship.insert("zip".into(), Value::String("97205".into()));
    ship.insert("geo.tag".into(), Value::Integer(1));
    let stamp = client
        .update_fields(
            "scratch/w4",
            &[write(&["ship"], Some(Value::Map(ship)))],
            first.update_time.unwrap(),
        )
        .await
        .unwrap();

    // One key set, one removed, one added two maps down under a key that does not exist yet,
    // and a key whose name holds a dot.
    let writes = [
        write(&["ship", "city"], Some(Value::String("Salem".into()))),
        write(&["ship", "geo.tag"], None),
        write(&["ship", "to", "name"], Some(Value::String("Ada".into()))),
    ];
    client
        .update_fields("scratch/w4", &writes, stamp)
        .await
        .unwrap();
    let after = client.get_document("scratch/w4").await.unwrap().unwrap();
    let Some(Value::Map(ship)) = after.fields.get("ship") else {
        panic!("ship is not a map: {:?}", after.fields);
    };
    assert_eq!(ship.get("city"), Some(&Value::String("Salem".into())));
    assert_eq!(
        ship.get("zip"),
        Some(&Value::String("97205".into())),
        "sibling untouched"
    );
    assert_eq!(ship.get("geo.tag"), None, "removed");
    let mut to = Fields::new();
    to.insert("name".into(), Value::String("Ada".into()));
    assert_eq!(ship.get("to"), Some(&Value::Map(to)));
    assert_eq!(
        after.fields.get("a"),
        Some(&Value::Integer(1)),
        "other fields untouched"
    );
}

#[tokio::test]
async fn a_create_writes_only_where_there_is_no_document() {
    let Some((mut client, host)) = client().await else {
        return;
    };
    create(&host, "w5", "x").await;
    let there = client.get_document("scratch/w5").await.unwrap().unwrap();
    let mut fields = Fields::new();
    fields.insert("only".into(), Value::Boolean(true));
    let refused = client.create_document("scratch/w5", &fields).await;
    assert!(
        matches!(
            refused,
            Err(Error::Status {
                failure: Failure::AlreadyExists,
                ..
            })
        ),
        "{refused:?}"
    );
    assert_eq!(
        client.get_document("scratch/w5").await.unwrap().unwrap(),
        there
    );
    client
        .delete_document("scratch/w5", there.update_time.unwrap())
        .await
        .unwrap();
    client.create_document("scratch/w5", &fields).await.unwrap();
    let made = client.get_document("scratch/w5").await.unwrap().unwrap();
    assert_eq!(made.fields, fields);
}

#[tokio::test]
async fn a_batch_reads_in_order_and_each_write_stands_or_falls_alone() {
    use ef_gcp::BulkWrite;
    let Some((mut client, host)) = client().await else {
        return;
    };
    for id in ["b1", "b2", "b3", "b4"] {
        create(&host, id, "x").await;
    }
    let paths: Vec<String> = ["b3", "none", "b1", "b2", "b4"]
        .iter()
        .map(|id| format!("scratch/{id}"))
        .collect();
    let read = client.get_documents(&paths).await.unwrap();
    let names: Vec<Option<String>> = read
        .iter()
        .map(|d| {
            d.as_ref()
                .map(|d| d.name.rsplit('/').next().unwrap().to_owned())
        })
        .collect();
    assert_eq!(
        names,
        [
            Some("b3".into()),
            None,
            Some("b1".into()),
            Some("b2".into()),
            Some("b4".into())
        ]
    );
    let base = |index: usize| read[index].as_ref().unwrap().update_time.unwrap();
    // b2 changes after it was read: its write must be refused and the others applied.
    create(&host, "b2", "theirs").await;
    let set = |path: &str, base| BulkWrite {
        path: path.into(),
        base,
        writes: Some(vec![write(&["b"], Some(Value::String("bulk".into())))]),
    };
    let items = [
        set("scratch/b1", base(2)),
        set("scratch/b2", base(3)),
        BulkWrite {
            path: "scratch/b3".into(),
            base: base(0),
            writes: None,
        },
        BulkWrite {
            path: "scratch/b4".into(),
            base: base(3),
            writes: None,
        },
    ];
    let outcomes = client.batch_write(&items).await.unwrap();
    batch_left(&mut client, &paths, &outcomes).await;
}

/// What the batch above must have left on the server.
async fn batch_left(client: &mut Client, paths: &[String], outcomes: &[ef_gcp::BulkOutcome]) {
    use ef_gcp::BulkOutcome;
    assert!(
        matches!(outcomes[0], BulkOutcome::Applied(Some(_))),
        "{outcomes:?}"
    );
    assert!(
        matches!(
            outcomes[1],
            BulkOutcome::Refused(Failure::FailedPrecondition, _)
        ),
        "{outcomes:?}"
    );
    assert!(
        matches!(outcomes[2], BulkOutcome::Applied(_)),
        "{outcomes:?}"
    );
    assert!(
        matches!(outcomes[3], BulkOutcome::Refused(..)),
        "{outcomes:?}"
    );

    let after = client.get_documents(paths).await.unwrap();
    assert_eq!(after[0], None, "b3 deleted");
    let b = |index: usize| after[index].as_ref().unwrap().fields.get("b").cloned();
    assert_eq!(b(2), Some(Value::String("bulk".into())));
    assert_eq!(
        after[2].as_ref().unwrap().fields.get("a"),
        Some(&Value::Integer(1))
    );
    assert_eq!(
        b(3),
        Some(Value::String("theirs".into())),
        "the refused write changed nothing"
    );
    assert!(
        after[4].is_some(),
        "b4 was planned against another document's time and stays"
    );
}
