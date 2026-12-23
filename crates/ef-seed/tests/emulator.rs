//! The sample database on a real emulator, read back through the app's own client: every
//! known answer, and every edge document field for field. Needs `EF_EMULATOR_HOST`; without it
//! the tests skip.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::disallowed_methods,
    reason = "test helpers; the emulator address comes from the environment"
)]

use ef_gcp::{Client, Target};
use ef_seed::{Ctx, Doc, Scale, answers, families};
use ef_value::{Fields, Timestamp, Value};

/// A project of its own, so the tests never meet the data a person is looking at.
const PROJECT: &str = "demo-ember-supply-test";

async fn seeded() -> Option<(Client, Ctx, Vec<Doc>)> {
    let Ok(host) = std::env::var("EF_EMULATOR_HOST") else {
        eprintln!("skipped: EF_EMULATOR_HOST is not set");
        return None;
    };
    let target = Target {
        project: PROJECT.to_owned(),
        database: "(default)".to_owned(),
    };
    let mut client = Client::emulator(&host, target).await.unwrap();
    let ctx = Ctx::new(Scale::SMALL, PROJECT);
    let mut all = Vec::new();
    for family in families() {
        let docs = (family.build)(&ctx);
        for batch in docs.chunks(20) {
            let items: Vec<_> = batch
                .iter()
                .map(|d| (d.path.clone(), d.fields.clone()))
                .collect();
            client.put_documents(&items).await.unwrap();
        }
        all.extend(docs);
    }
    Some((client, ctx, all))
}

/// What the server keeps of `fields`: a timestamp is held to the microsecond, so the three
/// edge documents that carry nanoseconds come back shortened.
fn stored(fields: &Fields) -> Fields {
    let mut out = fields.clone();
    if let Some(Value::Timestamp(at)) = fields.get("value") {
        let micros = Timestamp::new(at.seconds(), at.nanos() / 1000 * 1000).unwrap();
        drop(out.insert("value".to_owned(), Value::Timestamp(micros)));
    }
    out
}

#[tokio::test]
async fn every_known_answer_is_what_the_server_returns() {
    let Some((mut client, ctx, _)) = seeded().await else {
        return;
    };
    let mut wrong = Vec::new();
    for answer in answers(&ctx) {
        let query = ef_query::parse(&answer.sql)
            .unwrap_or_else(|why| panic!("{} does not parse: {why:?}", answer.sql));
        let got = match client.run(&query, 50).await {
            Ok(run) => run.aggregates.and_then(|a| a.into_values().next()),
            Err(why) => {
                wrong.push(format!("{}: refused: {why}", answer.sql));
                continue;
            }
        };
        let expected = Value::Integer(i64::try_from(answer.count).unwrap());
        if got.as_ref() != Some(&expected) {
            wrong.push(format!(
                "{}: expected {}, got {got:?}",
                answer.sql, answer.count
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test]
async fn every_edge_document_reads_back_field_for_field() {
    let Some((mut client, _, all)) = seeded().await else {
        return;
    };
    let mut wrong = Vec::new();
    let edges = all.iter().filter(|d| {
        ["edge", "phantoms"]
            .iter()
            .any(|start| d.path.starts_with(start))
    });
    let mut checked = 0;
    for doc in edges {
        checked += 1;
        match client.get_document(&doc.path).await {
            Ok(Some(found)) if found.fields == stored(&doc.fields) => {}
            Ok(Some(found)) => {
                let differing: Vec<_> = doc
                    .fields
                    .iter()
                    .filter(|(name, value)| found.fields.get(*name) != Some(value))
                    .filter(|(name, _)| found.fields.get(*name) != stored(&doc.fields).get(*name))
                    .map(|(name, _)| name.chars().take(40).collect::<String>())
                    .collect();
                wrong.push(format!(
                    "{}: differs in {differing:?}",
                    doc.path.chars().take(80).collect::<String>()
                ));
            }
            Ok(None) => wrong.push(format!("{}: not found", doc.path)),
            Err(why) => wrong.push(format!(
                "{}: {why}",
                doc.path.chars().take(80).collect::<String>()
            )),
        }
    }
    assert!(checked > 400, "only {checked} edge documents");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[tokio::test]
async fn awkward_names_can_be_queried_and_the_printed_query_means_the_same() {
    let Some((mut client, _, _)) = seeded().await else {
        return;
    };
    let cases = [
        ("SELECT * FROM `edge collection with spaces`", 1),
        ("SELECT * FROM `edge.dotted.collection`", 1),
        ("SELECT * FROM `edge-ünïcode-コレクション`", 1),
        ("SELECT * FROM `edge_ids/with space/none`", 0),
        (
            "SELECT * FROM edge_names WHERE `a.b` = 'the top-level field whose name contains a dot'",
            1,
        ),
        (
            "SELECT * FROM edge_names WHERE a.b = 'the field b inside the map a'",
            1,
        ),
        (
            "SELECT * FROM edge_names WHERE a.`c.d`.e = 'a dotted name inside a map'",
            1,
        ),
        (
            "SELECT * FROM edge_names WHERE `with space` = 'the field named \"with space\"'",
            1,
        ),
        (
            "SELECT * FROM edge_names WHERE `select` = 'the field named \"select\"' AND `from` > ''",
            1,
        ),
        ("SELECT * FROM edge_names WHERE `日本語` >= ''", 1),
        ("SELECT * FROM edge_mixed ORDER BY v LIMIT 300", 240),
        ("SELECT * FROM edge_mixed WHERE v > 3 LIMIT 300", 26),
        ("SELECT * FROM edge_types WHERE value = NAN", 1),
        ("SELECT * FROM edge_types WHERE value IS NULL", 1),
        ("SELECT * FROM edge_types WHERE value = ''", 1),
        ("SELECT * FROM edge_types WHERE value = 0", 3),
    ];
    let mut wrong = Vec::new();
    for (sql, expected) in cases {
        let query = match ef_query::parse(sql) {
            Ok(query) => query,
            Err(why) => {
                wrong.push(format!("{sql}: does not parse: {why:?}"));
                continue;
            }
        };
        let printed = query.to_sql();
        if ef_query::parse(&printed).ok().as_ref() != Some(&query) {
            wrong.push(format!(
                "{sql}: printed as {printed}, which reads differently"
            ));
        }
        match client.run(&query, 300).await {
            Ok(run) if run.documents.len() == expected => {}
            Ok(run) => wrong.push(format!(
                "{sql}: expected {expected}, got {}",
                run.documents.len()
            )),
            Err(why) => wrong.push(format!("{sql}: refused: {why}")),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
