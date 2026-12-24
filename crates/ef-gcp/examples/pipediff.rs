//! Does a pipeline answer what the core query does? Queries are made from the data itself: every
//! field of every collection, with values the documents really hold, through every comparison,
//! order, join and aggregate the query language has. Each is run as a core query on a Standard
//! edition emulator and as a pipeline on an Enterprise edition one holding the same documents,
//! and the two answers are compared: the same documents, with the same fields and values, in the
//! same order.
//!
//!     cargo run -p ef-gcp --example pipediff -- <standard host> <enterprise host> [project]
//!
//! Both emulators must hold the same data (`ef-seed --host … --project demo-ember-supply`).
//! A query the core interface refuses is counted and left out. Exits 1 if any answer differs.

#![allow(
    clippy::print_stdout,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::disallowed_methods,
    clippy::too_many_lines,
    clippy::indexing_slicing,
    unused_results,
    reason = "a development probe"
)]

use ef_gcp::{Client, QueryRun, Target};
use ef_query::{
    Aggregate, AggregateKind, FieldPath, Filter, Op, Order, Projection, Query, Source, UnaryOp,
};
use ef_value::{Fields, Value};
use std::collections::BTreeMap;

/// Documents read from a collection to learn its fields. A bound on the probe's own reading.
const SAMPLE: i32 = 300;
/// The most documents asked of either side for one query.
const LIMIT: i32 = 200;
/// Values kept per field, and fields joined in pairs per collection: bounds on how many queries
/// are made, so the run ends in minutes.
const VALUES: usize = 3;
const PAIRED: usize = 6;
/// Fields used per collection, subcollections followed per collection, and the longest text or
/// bytes value compared: the sample data has a document with thousands of fields, one with 120
/// subcollections and a 1 MiB string, and none of those would end.
const FIELDS: usize = 24;
const SUBCOLLECTIONS: usize = 4;
const LONGEST: usize = 256;

#[derive(Default)]
struct Seen {
    scalars: Vec<Value>,
    elements: Vec<Value>,
    numeric: bool,
}

fn scalar(value: &Value) -> bool {
    let short = match value {
        Value::String(text) => text.len() <= LONGEST,
        Value::Bytes(bytes) => bytes.len() <= LONGEST,
        _ => true,
    };
    short
        && !matches!(
            value,
            Value::Null | Value::Array(_) | Value::Map(_) | Value::Vector(_) | Value::Opaque(_)
        )
        && !matches!(value, Value::Double(d) if d.is_nan())
}

fn note(seen: &mut BTreeMap<FieldPath, Seen>, path: FieldPath, value: &Value, depth: u8) {
    if let Value::Map(inner) = value {
        if depth < 2 {
            for (name, value) in inner {
                if let Ok(child) = path.child(name) {
                    note(seen, child, value, depth + 1);
                }
            }
        }
        return;
    }
    if seen.len() >= FIELDS && !seen.contains_key(&path) {
        return;
    }
    let entry = seen.entry(path).or_default();
    match value {
        Value::Array(items) => {
            for item in items.iter().filter(|item| scalar(item)) {
                if !entry.elements.contains(item) {
                    entry.elements.push(item.clone());
                }
            }
        }
        value if scalar(value) => {
            entry.numeric |= matches!(value, Value::Integer(_) | Value::Double(_));
            if !entry.scalars.contains(value) {
                entry.scalars.push(value.clone());
            }
        }
        _ => {}
    }
}

/// A few of `values`, spread across what was seen.
fn spread(values: &[Value]) -> Vec<Value> {
    let step = (values.len() / VALUES).max(1);
    values.iter().step_by(step).take(VALUES).cloned().collect()
}

fn fields_of(documents: &[ef_gcp::Document]) -> BTreeMap<FieldPath, Seen> {
    let mut seen = BTreeMap::new();
    for document in documents {
        let fields: &Fields = &document.fields;
        for (name, value) in fields {
            if let Ok(path) = FieldPath::field(name) {
                note(&mut seen, path, value, 0);
            }
        }
    }
    seen
}

fn base(source: &Source) -> Query {
    Query {
        source: source.clone(),
        projection: Projection::All,
        filter: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    }
}

fn filters(seen: &BTreeMap<FieldPath, Seen>) -> Vec<Filter> {
    let mut out = Vec::new();
    for (path, field) in seen {
        let values = spread(&field.scalars);
        for value in &values {
            for op in [Op::Eq, Op::Ne, Op::Lt, Op::Le, Op::Gt, Op::Ge] {
                out.push(Filter::Field {
                    path: path.clone(),
                    op,
                    value: value.clone(),
                });
            }
        }
        if values.len() > 1 {
            for op in [Op::In, Op::NotIn] {
                out.push(Filter::Field {
                    path: path.clone(),
                    op,
                    value: Value::Array(values.clone()),
                });
            }
        }
        let elements = spread(&field.elements);
        for element in &elements {
            out.push(Filter::Field {
                path: path.clone(),
                op: Op::ArrayContains,
                value: element.clone(),
            });
        }
        if elements.len() > 1 {
            out.push(Filter::Field {
                path: path.clone(),
                op: Op::ArrayContainsAny,
                value: Value::Array(elements),
            });
        }
        for op in [
            UnaryOp::IsNull,
            UnaryOp::IsNotNull,
            UnaryOp::IsNan,
            UnaryOp::IsNotNan,
        ] {
            out.push(Filter::Unary {
                path: path.clone(),
                op,
            });
        }
    }
    out
}

fn queries(source: &Source, seen: &BTreeMap<FieldPath, Seen>) -> Vec<Query> {
    let plain = base(source);
    let mut out = vec![plain.clone()];
    out.push(Query {
        limit: Some(7),
        offset: Some(3),
        ..plain.clone()
    });
    let orders: Vec<Order> = seen
        .keys()
        .flat_map(|path| {
            [false, true].map(|descending| Order {
                path: path.clone(),
                descending,
            })
        })
        .collect();
    for order in &orders {
        out.push(Query {
            order_by: vec![order.clone()],
            ..plain.clone()
        });
    }
    for pair in orders.windows(2).step_by(3) {
        out.push(Query {
            order_by: pair.to_vec(),
            limit: Some(25),
            ..plain.clone()
        });
    }
    let all = filters(seen);
    for (at, filter) in all.iter().enumerate() {
        out.push(Query {
            filter: Some(filter.clone()),
            ..plain.clone()
        });
        // The same filter under an order that is not its own field's, a page in.
        let order = &orders[(at * 7) % orders.len().max(1)];
        out.push(Query {
            filter: Some(filter.clone()),
            order_by: vec![order.clone()],
            limit: Some(20),
            offset: Some(u8::try_from(at % 3).map_or(0, i32::from)),
            ..plain.clone()
        });
    }
    let step = (all.len() / PAIRED).max(1);
    let picked: Vec<&Filter> = all.iter().step_by(step).take(PAIRED).collect();
    for (at, left) in picked.iter().enumerate() {
        for right in picked.iter().skip(at + 1) {
            let pair = vec![(*left).clone(), (*right).clone()];
            out.push(Query {
                filter: Some(Filter::And(pair.clone())),
                ..plain.clone()
            });
            out.push(Query {
                filter: Some(Filter::Or(pair.clone())),
                ..plain.clone()
            });
            if let Some(third) = picked.first() {
                out.push(Query {
                    filter: Some(Filter::And(vec![Filter::Or(pair), (*third).clone()])),
                    ..plain.clone()
                });
            }
        }
    }
    let count = |alias: &str| Aggregate {
        kind: AggregateKind::Count,
        alias: alias.to_owned(),
    };
    out.push(Query {
        projection: Projection::Aggregates(vec![count("n")]),
        ..plain.clone()
    });
    for filter in all.iter().step_by(5) {
        out.push(Query {
            projection: Projection::Aggregates(vec![count("n")]),
            filter: Some(filter.clone()),
            ..plain.clone()
        });
    }
    for (path, _) in seen.iter().filter(|(_, field)| field.numeric) {
        let sums = vec![
            count("n"),
            Aggregate {
                kind: AggregateKind::Sum(path.clone()),
                alias: "s".to_owned(),
            },
            Aggregate {
                kind: AggregateKind::Avg(path.clone()),
                alias: "a".to_owned(),
            },
        ];
        out.push(Query {
            projection: Projection::Aggregates(sums),
            ..plain.clone()
        });
    }
    let some: Vec<FieldPath> = seen.keys().step_by(2).take(3).cloned().collect();
    if !some.is_empty() {
        out.push(Query {
            projection: Projection::Fields(some),
            ..plain.clone()
        });
    }
    out
}

/// Sums and averages of doubles may differ in the last places when added in another order.
fn close(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Double(a), Value::Double(b)) => {
            a.to_bits() == b.to_bits()
                || (a - b).abs() <= a.abs().max(b.abs()) * 1e-9
                || (a.is_nan() && b.is_nan())
        }
        _ => left == right,
    }
}

fn same(core: &QueryRun, pipe: &QueryRun) -> bool {
    let rows = core.documents.len() == pipe.documents.len()
        && core
            .documents
            .iter()
            .zip(&pipe.documents)
            .all(|(a, b)| a.name == b.name && a.fields == b.fields);
    let totals = match (&core.aggregates, &pipe.aggregates) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| close(v, w)))
        }
        _ => false,
    };
    rows && totals
}

fn brief(run: &QueryRun) -> String {
    let ids: Vec<&str> = run
        .documents
        .iter()
        .take(6)
        .map(|d| d.name.rsplit('/').next().unwrap_or_default())
        .collect();
    format!("{} rows {ids:?} {:?}", run.documents.len(), run.aggregates)
}

#[derive(Default)]
struct Tally {
    same: usize,
    refused: BTreeMap<String, usize>,
    differ: Vec<String>,
}

async fn compare(core: &mut Client, pipe: &mut Client, query: &Query, tally: &mut Tally) {
    let want = match core.run(query, LIMIT).await {
        Ok(run) => run,
        Err(error) => {
            let text: String = error.to_string().chars().take(60).collect();
            *tally.refused.entry(text).or_default() += 1;
            return;
        }
    };
    match pipe.run_pipeline(query, LIMIT).await {
        Ok(got) if same(&want, &got) => tally.same += 1,
        Ok(got) => tally.differ.push(format!(
            "{}\n  core:     {}\n  pipeline: {}",
            query.to_sql(),
            brief(&want),
            brief(&got)
        )),
        Err(error) => tally
            .differ
            .push(format!("{}\n  pipeline refused: {error}", query.to_sql())),
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut args = std::env::args().skip(1);
    let standard = args.next().expect("the Standard edition emulator's host");
    let enterprise = args.next().expect("the Enterprise edition emulator's host");
    let project = args
        .next()
        .unwrap_or_else(|| "demo-ember-supply".to_owned());
    let target = Target {
        project,
        database: "(default)".into(),
    };
    let mut core = Client::emulator(&standard, target.clone()).await.unwrap();
    let mut pipe = Client::emulator(&enterprise, target).await.unwrap();

    let roots = core.list_collection_ids(None, None).await.unwrap().ids;
    let mut sources: Vec<Source> = Vec::new();
    let mut groups: Vec<String> = Vec::new();
    for root in &roots {
        sources.push(Source {
            parent: None,
            collection_id: root.clone(),
            all_descendants: false,
        });
        let page = core.scan(root, 1).await.unwrap();
        let Some(first) = page.documents.first() else {
            continue;
        };
        let path = first.name.split("/documents/").nth(1).unwrap().to_owned();
        let below = core.list_collection_ids(Some(&path), None).await;
        for id in below.unwrap().ids.into_iter().take(SUBCOLLECTIONS) {
            sources.push(Source {
                parent: Some(path.clone()),
                collection_id: id.clone(),
                all_descendants: false,
            });
            if !groups.contains(&id) {
                groups.push(id);
            }
        }
    }
    sources.extend(groups.into_iter().map(|id| Source {
        parent: None,
        collection_id: id,
        all_descendants: true,
    }));

    let mut tally = Tally::default();
    let mut made = 0_usize;
    for source in &sources {
        let sample = core.run(&base(source), SAMPLE).await.unwrap();
        let seen = fields_of(&sample.documents);
        let list = queries(source, &seen);
        made += list.len();
        let before = tally.differ.len();
        for query in &list {
            compare(&mut core, &mut pipe, query, &mut tally).await;
        }
        // Progress, and each difference as it is found: a run takes minutes.
        println!(
            "{} {}{}: {} fields, {} queries, {} different",
            if source.all_descendants {
                "group"
            } else {
                "collection"
            },
            source
                .parent
                .as_ref()
                .map(|p| format!("{p}/"))
                .unwrap_or_default(),
            source.collection_id,
            seen.len(),
            list.len(),
            tally.differ.len() - before
        );
        for difference in tally.differ.iter().skip(before).take(8) {
            println!("{difference}");
        }
    }
    println!("{} sources, {made} queries", sources.len());
    println!("same answer: {}", tally.same);
    println!(
        "refused by the core interface, left out: {}",
        tally.refused.values().sum::<usize>()
    );
    for (why, count) in &tally.refused {
        println!("  {count} × {why}");
    }
    println!("different: {}", tally.differ.len());
    if !tally.differ.is_empty() {
        std::process::exit(1);
    }
}
