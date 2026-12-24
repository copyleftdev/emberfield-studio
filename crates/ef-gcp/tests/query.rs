//! Witnesses that SQL text runs as the Firestore query it says, against the seeded emulator
//! (`make emulator`, `make seed`). Skipped without `EF_EMULATOR_HOST`.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::print_stderr,
    clippy::disallowed_methods,
    unused_results,
    reason = "test helpers; the emulator address comes from the environment"
)]

use ef_gcp::{Client, Target};
use ef_value::Value;

async fn client() -> Option<Client> {
    let Ok(host) = std::env::var("EF_EMULATOR_HOST") else {
        eprintln!("skipped: EF_EMULATOR_HOST is not set");
        return None;
    };
    let target = Target {
        project: "demo-emberfield".into(),
        database: "(default)".into(),
    };
    Some(Client::emulator(&host, target).await.unwrap())
}

/// Run `sql` and return the document IDs in the server's order.
async fn ids(client: &mut Client, sql: &str) -> Vec<String> {
    let query = ef_query::parse(sql).unwrap_or_else(|problems| panic!("{sql}: {problems:?}"));
    let run = client
        .run(&query, 50)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
    run.documents
        .iter()
        .map(|d| d.name.rsplit('/').next().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn filters_orders_and_limits_mean_what_they_say() {
    let Some(mut client) = client().await else {
        return;
    };
    let cases: [(&str, &[&str]); 11] = [
        (
            "SELECT * FROM orders WHERE status = 'paid' ORDER BY total DESC",
            &["ord_91B7D", "ord_81F2C", "ord_47B9C"],
        ),
        ("SELECT * FROM orders WHERE total = NAN", &["ord_47B9C"]),
        ("SELECT * FROM orders WHERE status IS NULL", &["ord_6C90F"]),
        ("SELECT * FROM orders WHERE customerId = ''", &["ord_7A31E"]),
        ("SELECT * FROM orders WHERE gift = FALSE", &["ord_7A31E"]),
        (
            "SELECT * FROM orders WHERE sequence = 9223372036854775807",
            &["ord_91B7D"],
        ),
        (
            "SELECT * FROM orders WHERE customer = REF('customers/c1')",
            &["ord_6C90F"],
        ),
        (
            "SELECT * FROM orders WHERE status = 'pending' OR (gift = TRUE AND total = 0.0)",
            &["ord_6C90F", "ord_7A31E"],
        ),
        (
            "SELECT * FROM orders WHERE status IN ('pending', 'refunded')",
            &["ord_7A31E"],
        ),
        (
            "SELECT * FROM orders WHERE total BETWEEN 400 AND 900 ORDER BY total",
            &["ord_7A31E", "ord_81F2C"],
        ),
        ("SELECT * FROM orders WHERE `a.b` = 'dot'", &["ord_91B7D"]),
    ];
    for (sql, expected) in cases {
        assert_eq!(ids(&mut client, sql).await, expected, "{sql}");
    }
    // Ordering by a field leaves out the documents that do not have it: two of five have no
    // updatedAt. The query's own note says so before it runs.
    let sql = "SELECT * FROM orders ORDER BY updatedAt";
    assert_eq!(
        ids(&mut client, sql).await,
        ["ord_7A31E", "ord_81F2C", "ord_91B7D"]
    );
    let notes = ef_query::parse(sql).unwrap().notes();
    assert!(
        notes.iter().any(|n| n.code == "order-excludes-missing"),
        "{notes:?}"
    );
}

#[tokio::test]
async fn subcollections_groups_projections_and_aggregates_run() {
    let Some(mut client) = client().await else {
        return;
    };
    assert_eq!(
        ids(&mut client, "SELECT * FROM `orders/ord_91B7D/items`").await,
        ["i1"]
    );
    let group = ef_query::parse("SELECT * FROM COLLECTION_GROUP(items)").unwrap();
    let run = client.run(&group, 50).await.unwrap();
    assert_eq!(run.documents.len(), 1);
    assert!(
        run.documents[0]
            .name
            .ends_with("/orders/ord_91B7D/items/i1")
    );

    let projected = ef_query::parse("SELECT status FROM orders LIMIT 2").unwrap();
    let run = client.run(&projected, 50).await.unwrap();
    assert_eq!((run.documents.len(), run.limit), (2, Some(2)));
    assert!(
        run.documents
            .iter()
            .all(|d| d.fields.keys().all(|k| k == "status"))
    );

    let unlimited = ef_query::parse("SELECT * FROM orders").unwrap();
    let run = client.run(&unlimited, 3).await.unwrap();
    assert_eq!(
        (run.documents.len(), run.limit),
        (3, Some(3)),
        "the default limit is sent and reported"
    );

    let count =
        ef_query::parse("SELECT COUNT(*) AS n, SUM(total) FROM orders WHERE gift IN (TRUE, FALSE)")
            .unwrap();
    let run = client.run(&count, 50).await.unwrap();
    let totals = run.aggregates.unwrap();
    assert!(run.documents.is_empty());
    assert_eq!(
        totals["n"],
        Value::Integer(2),
        "a count is an integer, not a double"
    );
    assert!(totals.contains_key("sum_total"), "{totals:?}");
    // [M] emulators 1.19.8 and 1.23.0 ignore explain options: no cost is reported, and none is made up.
    assert_eq!(run.stats, None);
}

#[tokio::test]
async fn pages_walked_one_after_another_are_the_whole_result_in_order() {
    let Some(mut client) = client().await else {
        return;
    };
    let queries = [
        "SELECT * FROM orders",
        "SELECT * FROM orders ORDER BY total DESC",
        "SELECT * FROM orders ORDER BY status, total DESC",
        "SELECT * FROM orders WHERE total > 0",
        "SELECT * FROM orders WHERE total > 0 ORDER BY total DESC",
        "SELECT * FROM orders WHERE status != 'refunded' ORDER BY status DESC",
        "SELECT * FROM orders ORDER BY total OFFSET 1",
        "SELECT * FROM COLLECTION_GROUP(items)",
        "SELECT * FROM COLLECTION_GROUP(items) ORDER BY qty DESC",
    ];
    for sql in queries {
        let whole = ids(&mut client, sql).await;
        let query = ef_query::parse(sql).unwrap();
        for size in [1, 2, 3] {
            let mut walked = Vec::new();
            let mut after = None;
            // One more round than there can be pages: the walk must end by itself.
            for _ in 0..=whole.len() {
                let run = client.run_after(&query, size, after.as_ref()).await;
                let run = run.unwrap_or_else(|error| panic!("{sql} after {after:?}: {error}"));
                walked.extend(
                    run.documents
                        .iter()
                        .map(|d| d.name.rsplit('/').next().unwrap().to_owned()),
                );
                let full = run.documents.len() == usize::try_from(size).unwrap();
                after = run.documents.into_iter().last();
                if !full {
                    break;
                }
            }
            assert_eq!(walked, whole, "{sql}, pages of {size}");
        }
    }
}

#[tokio::test]
async fn a_page_cannot_start_after_a_row_that_lacks_an_ordered_field() {
    let Some(mut client) = client().await else {
        return;
    };
    let query = ef_query::parse("SELECT status FROM orders ORDER BY total").unwrap();
    let first = client.run(&query, 2).await.unwrap();
    let last = first.documents.last().unwrap();
    let refused = client.run_after(&query, 2, Some(last)).await;
    let message = refused.unwrap_err().to_string();
    assert!(
        message.contains("total") && message.contains("SELECT"),
        "{message}"
    );
    let count = ef_query::parse("SELECT COUNT(*) FROM orders").unwrap();
    assert!(client.run_after(&count, 2, Some(last)).await.is_err());
}
