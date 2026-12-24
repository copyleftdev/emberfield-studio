//! The pipeline run against the core run, query by query. The core answer comes from the
//! Standard edition emulator (`EF_EMULATOR_HOST`), the pipeline answer from the Enterprise
//! edition one (`EF_ENTERPRISE_HOST`), both seeded by `dev/seed.sh`. Skipped unless both are set.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::print_stderr,
    clippy::disallowed_methods,
    unused_results,
    reason = "tests assert by panicking"
)]

use ef_gcp::{Client, Error, QueryRun, Target};

async fn clients() -> Option<(Client, Client)> {
    let (Ok(standard), Ok(enterprise)) = (
        std::env::var("EF_EMULATOR_HOST"),
        std::env::var("EF_ENTERPRISE_HOST"),
    ) else {
        eprintln!("skipped: EF_EMULATOR_HOST and EF_ENTERPRISE_HOST are not both set");
        return None;
    };
    let target = |project: &str| Target {
        project: project.into(),
        database: "(default)".into(),
    };
    let core = Client::emulator(&standard, target("demo-emberfield")).await;
    let pipe = Client::emulator(&enterprise, target("demo-emberfield-enterprise")).await;
    Some((core.unwrap(), pipe.unwrap()))
}

/// What a run answered, without what differs by project: document paths in order, the names of
/// the fields each holds, and the aggregates.
fn shape(run: &QueryRun) -> String {
    let rows: Vec<String> = run
        .documents
        .iter()
        .map(|d| {
            let path = d.name.split("/documents/").nth(1).unwrap();
            let fields: Vec<&str> = d.fields.keys().map(String::as_str).collect();
            format!("{path} {fields:?}")
        })
        .collect();
    format!("{rows:#?} {:?}", run.aggregates)
}

const QUERIES: [&str; 44] = [
    "SELECT * FROM orders",
    "SELECT * FROM customers",
    "SELECT * FROM orders LIMIT 2",
    "SELECT * FROM orders LIMIT 2 OFFSET 2",
    "SELECT * FROM orders WHERE status = 'paid'",
    "SELECT * FROM orders WHERE status = 'paid' ORDER BY total DESC",
    "SELECT * FROM orders WHERE status = 'paid' ORDER BY total",
    "SELECT * FROM orders WHERE status != 'paid'",
    "SELECT * FROM orders WHERE status IS NULL",
    "SELECT * FROM orders WHERE status IS NOT NULL",
    "SELECT * FROM orders WHERE notes IS NULL",
    "SELECT * FROM orders WHERE total = NAN",
    "SELECT * FROM orders WHERE total != NAN",
    "SELECT * FROM orders WHERE total > 0",
    "SELECT * FROM orders WHERE total >= 459",
    "SELECT * FROM orders WHERE total < 849.5",
    "SELECT * FROM orders WHERE total <= 849.5 ORDER BY total DESC",
    "SELECT * FROM orders WHERE total > 100 AND total < 1000",
    "SELECT * FROM orders WHERE total > 100 AND status = 'paid'",
    "SELECT * FROM orders WHERE status = 'pending' OR total > 1000",
    "SELECT * FROM orders WHERE (status = 'pending' OR gift = TRUE) AND total < 500",
    "SELECT * FROM orders WHERE customerId = ''",
    "SELECT * FROM orders WHERE customerId != ''",
    "SELECT * FROM orders WHERE gift = FALSE",
    "SELECT * FROM orders WHERE gift IN (TRUE, FALSE)",
    "SELECT * FROM orders WHERE status IN ('paid', 'pending') ORDER BY status DESC",
    "SELECT * FROM orders WHERE status NOT IN ('paid')",
    "SELECT * FROM orders WHERE sequence = 9223372036854775807",
    "SELECT * FROM orders WHERE sequence > 0",
    "SELECT * FROM orders WHERE `a.b` = 'dot'",
    "SELECT * FROM orders WHERE metadata.source = 'web'",
    "SELECT * FROM orders ORDER BY total",
    "SELECT * FROM orders ORDER BY total DESC",
    "SELECT * FROM orders ORDER BY status, total DESC",
    "SELECT * FROM orders ORDER BY customerId",
    "SELECT * FROM orders ORDER BY updatedAt DESC LIMIT 2",
    "SELECT status, total FROM orders ORDER BY total",
    "SELECT status FROM orders LIMIT 3",
    "SELECT metadata, metadata.source, status FROM orders",
    "SELECT metadata.source FROM orders",
    "SELECT * FROM orders WHERE status = 'pending' OR total > 500",
    "SELECT * FROM orders WHERE (sequence > 0 OR gift = TRUE) AND total >= 0",
    "SELECT * FROM `orders/ord_91B7D/items`",
    "SELECT * FROM COLLECTION_GROUP(items)",
];

#[tokio::test]
async fn a_pipeline_answers_what_the_core_query_does() {
    let Some((mut core, mut pipe)) = clients().await else {
        return;
    };
    let mut differ = Vec::new();
    for sql in QUERIES {
        let query = ef_query::parse(sql).unwrap_or_else(|problems| panic!("{sql}: {problems:?}"));
        let want = core.run(&query, 50).await;
        let got = pipe.run_pipeline(&query, 50).await;
        let want = want.unwrap_or_else(|error| panic!("core, {sql}: {error}"));
        let got = got.unwrap_or_else(|error| panic!("pipeline, {sql}: {error}"));
        if shape(&want) != shape(&got) {
            differ.push(format!(
                "{sql}\ncore: {}\npipeline: {}",
                shape(&want),
                shape(&got)
            ));
        }
        assert_eq!(got.limit, want.limit, "{sql}");
    }
    assert!(
        differ.is_empty(),
        "{} differ:\n{}",
        differ.len(),
        differ.join("\n\n")
    );
}

#[tokio::test]
async fn pipeline_aggregates_match_the_core_ones() {
    let Some((mut core, mut pipe)) = clients().await else {
        return;
    };
    for sql in [
        "SELECT COUNT(*) FROM orders",
        "SELECT COUNT(*) AS n, SUM(sequence) AS s FROM orders WHERE gift IN (TRUE, FALSE)",
        "SELECT COUNT(*) AS n, SUM(total) AS s, AVG(total) AS a FROM orders WHERE total > 0",
        "SELECT COUNT(*) AS n FROM orders WHERE status = 'nobody'",
        "SELECT SUM(total) AS s, AVG(total) AS a FROM orders WHERE status = 'nobody'",
        "SELECT COUNT(*) AS n, AVG(sequence) AS a FROM orders",
        "SELECT COUNT(*) AS n, SUM(sequence) AS s, SUM(total) AS t FROM orders",
        "SELECT COUNT(*) AS n FROM orders LIMIT 2",
    ] {
        let query = ef_query::parse(sql).unwrap();
        let want = core.run(&query, 50).await.unwrap();
        let got = pipe.run_pipeline(&query, 50).await.unwrap();
        assert_eq!(got.aggregates, want.aggregates, "{sql}");
        assert!(got.documents.is_empty(), "{sql}");
    }
}

#[tokio::test]
async fn a_standard_database_refuses_a_pipeline_and_says_why() {
    let Some((mut core, _)) = clients().await else {
        return;
    };
    let query = ef_query::parse("SELECT * FROM orders").unwrap();
    let Err(Error::Status { message, .. }) = core.run_pipeline(&query, 50).await else {
        panic!("a Standard edition database ran a pipeline")
    };
    assert!(message.contains("enterprise"), "{message}");
}

#[tokio::test]
async fn what_is_not_sent_yet_is_refused_before_any_call() {
    let Some((_, mut pipe)) = clients().await else {
        return;
    };
    let query =
        ef_query::parse("SELECT * FROM collection_group('items', 'orders/ord_91B7D')").unwrap();
    assert!(matches!(
        pipe.run_pipeline(&query, 50).await,
        Err(Error::Unsupported(_))
    ));
}

/// The stage names of the pipeline built for `sql`, in order. Needs nothing running.
fn stages(sql: &str) -> Vec<String> {
    let target = Target {
        project: "p".into(),
        database: "(default)".into(),
    };
    let query = ef_query::parse(sql).unwrap();
    let built = ef_gcp::pipeline::from_query(&query, &target, query.limit.or(Some(50))).unwrap();
    built.stages.into_iter().map(|stage| stage.name).collect()
}

#[test]
fn a_pipeline_has_the_stages_the_query_needs_and_no_others() {
    assert_eq!(
        stages("SELECT * FROM orders"),
        ["collection", "sort", "limit"]
    );
    assert_eq!(
        stages("SELECT status FROM orders WHERE total > 1 ORDER BY total LIMIT 5 OFFSET 2"),
        ["collection", "where", "sort", "offset", "limit", "select"]
    );
    assert_eq!(
        stages("SELECT * FROM COLLECTION_GROUP(items)"),
        ["collection_group", "sort", "limit"]
    );
    // An aggregation has no page size: no limit is sent unless one is written.
    let target = Target {
        project: "p".into(),
        database: "(default)".into(),
    };
    let count = ef_query::parse("SELECT COUNT(*) FROM orders WHERE gift = TRUE").unwrap();
    let built = ef_gcp::pipeline::from_query(&count, &target, None).unwrap();
    let names: Vec<&str> = built.stages.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["collection", "where", "sort", "aggregate"]);
}

#[test]
fn a_collection_group_under_one_document_is_not_sent() {
    let target = Target {
        project: "p".into(),
        database: "(default)".into(),
    };
    let query = ef_query::parse("SELECT * FROM collection_group('items', 'orders/o1')").unwrap();
    assert!(matches!(
        ef_gcp::pipeline::from_query(&query, &target, Some(50)),
        Err(Error::Unsupported(_))
    ));
}

/// An Enterprise edition database returns an unordered core query in no fixed order, so the
/// order is always sent: pages of two must show every document once, in name order.
#[tokio::test]
async fn core_pages_on_an_enterprise_database_show_every_document_once() {
    let Some((_, mut enterprise)) = clients().await else {
        return;
    };
    let query = ef_query::parse("SELECT * FROM orders").unwrap();
    let whole = enterprise.run(&query, 100).await.unwrap();
    let mut want: Vec<String> = whole
        .documents
        .iter()
        .map(|d| format!("{:?}", d.name))
        .collect();
    assert!(want.len() >= 5, "the seed has five orders");
    let in_one_run = want.clone();
    want.sort();
    assert_eq!(in_one_run, want, "one run is in name order");

    let mut seen = Vec::new();
    let mut after = None;
    for _ in 0..want.len() {
        let page = enterprise
            .run_after(&query, 2, after.as_ref())
            .await
            .unwrap();
        let Some(last) = page.documents.last().cloned() else {
            break;
        };
        seen.extend(page.documents.iter().map(|d| format!("{:?}", d.name)));
        after = Some(last);
    }
    assert_eq!(seen, want, "pages of two");
}
