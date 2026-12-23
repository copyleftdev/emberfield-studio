//! The query lab: one flat collection made so that every operator has something to find, and
//! the answers can be worked out here, without a server.
//!
//! The counts follow Firestore's documented rules [P] ("Perform simple and compound queries"):
//! `!=` and `NOT IN` leave out documents that lack the field; a range comparison matches only
//! values of the compared type; `IS NULL` matches an explicit null, never a missing field.

use crate::company::total_of;
use crate::rng::Rng;
use crate::{Ctx, Doc, Family, NOW, int, real, s, strings, time};
use ef_value::Value;

const STATUSES: &[&str] = &["open", "held", "closed", "draft", "void"];
const REGIONS: &[&str] = &["amer", "emea", "apac", "latam"];
const TAGS: &[&str] = &[
    "red", "blue", "green", "gold", "new", "sale", "bulky", "fragile",
];

pub(crate) fn families() -> Vec<Family> {
    vec![Family {
        name: "query_lab",
        purpose: "A flat collection for trying every operator: equality, ranges, `IN`, \
                  `NOT IN`, `!=`, array membership, `OR`, ranges on two fields, nulls against \
                  missing fields. The answers are listed below.",
        build: lab,
    }]
}

/// `rank` in one lab document: a number, an explicit null, or no field at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rank {
    Missing,
    Null,
    Is(i64),
}

#[derive(Debug, Clone)]
struct Row {
    score: i64,
    bucket: usize,
    active: bool,
    status: &'static str,
    region: Option<&'static str>,
    tags: Vec<&'static str>,
    rank: Rank,
    a: i64,
    b: i64,
}

fn row(number: usize) -> Row {
    let mut rng = Rng::of("lab", number);
    Row {
        score: rng.between(0, 99),
        bucket: number % 10,
        active: rng.chance(600),
        status: rng.pick(STATUSES),
        region: if rng.chance(100) {
            None
        } else {
            Some(rng.pick(REGIONS))
        },
        tags: TAGS.iter().copied().filter(|_| rng.chance(180)).collect(),
        rank: match rng.below(100) {
            0..10 => Rank::Missing,
            10..25 => Rank::Null,
            _ => Rank::Is(rng.between(0, 20)),
        },
        a: rng.between(0, 9),
        b: rng.between(0, 9),
    }
}

fn lab(ctx: &Ctx) -> Vec<Doc> {
    (0..ctx.scale.lab)
        .map(|number| {
            let row = row(number);
            let mut fields = crate::map_of([
                ("n", int(number)),
                ("bucket", int(row.bucket)),
                ("score", Value::Integer(row.score)),
                ("price", Value::Double(real(row.score) * 2.5 + 0.25)),
                ("active", Value::Boolean(row.active)),
                ("status", s(row.status)),
                ("tags", strings(&row.tags)),
                ("a", Value::Integer(row.a)),
                ("b", Value::Integer(row.b)),
                ("name", s(&format!("Lab document {number}"))),
                (
                    "createdAt",
                    time(NOW - i64::try_from(number).unwrap_or(0) * 3600),
                ),
            ]);
            if let Some(region) = row.region {
                let _ = fields.insert("region".to_owned(), s(region));
            }
            match row.rank {
                Rank::Missing => {}
                Rank::Null => drop(fields.insert("rank".to_owned(), Value::Null)),
                Rank::Is(rank) => drop(fields.insert("rank".to_owned(), Value::Integer(rank))),
            }
            Doc {
                path: format!("query_lab/lab_{number:04}"),
                fields,
            }
        })
        .collect()
}

/// A query and the number it must return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    /// The query, in the app's SQL.
    pub sql: String,
    /// The single aggregate it returns.
    pub count: usize,
}

type Rule = fn(&Row) -> bool;

const RULES: &[(&str, Rule)] = &[
    ("status = 'open'", |r| r.status == "open"),
    ("status IN ('open', 'held')", |r| {
        matches!(r.status, "open" | "held")
    }),
    ("status NOT IN ('open', 'held')", |r| {
        !matches!(r.status, "open" | "held")
    }),
    ("status != 'closed'", |r| r.status != "closed"),
    ("score >= 50 AND score < 75", |r| {
        (50..75).contains(&r.score)
    }),
    ("score BETWEEN 10 AND 20", |r| (10..=20).contains(&r.score)),
    ("price > 100.5", |r| r.score * 10 + 1 > 402),
    ("active = TRUE AND bucket = 3", |r| {
        r.active && r.bucket == 3
    }),
    ("ARRAY_CONTAINS(tags, 'red')", |r| r.tags.contains(&"red")),
    ("ARRAY_CONTAINS_ANY(tags, ['red', 'blue'])", |r| {
        r.tags.contains(&"red") || r.tags.contains(&"blue")
    }),
    ("region = 'emea'", |r| r.region == Some("emea")),
    ("region != 'emea'", |r| {
        r.region.is_some_and(|region| region != "emea")
    }),
    ("rank IS NULL", |r| r.rank == Rank::Null),
    ("rank IS NOT NULL", |r| matches!(r.rank, Rank::Is(_))),
    ("rank > 5", |r| matches!(r.rank, Rank::Is(rank) if rank > 5)),
    ("a > 4 AND b < 3", |r| r.a > 4 && r.b < 3),
    ("status = 'open' OR score > 90", |r| {
        r.status == "open" || r.score > 90
    }),
    ("bucket = 1 AND (a = 2 OR b = 7)", |r| {
        r.bucket == 1 && (r.a == 2 || r.b == 7)
    }),
];

/// The queries whose answers are known for the database built from `ctx`.
#[must_use]
pub fn answers(ctx: &Ctx) -> Vec<Answer> {
    let rows: Vec<Row> = (0..ctx.scale.lab).map(row).collect();
    let mut out = vec![Answer {
        sql: "SELECT COUNT(*) FROM query_lab".to_owned(),
        count: rows.len(),
    }];
    for (filter, rule) in RULES {
        out.push(Answer {
            sql: format!("SELECT COUNT(*) FROM query_lab WHERE {filter}"),
            count: rows.iter().filter(|row| rule(row)).count(),
        });
    }
    let mut groups = [("reviews", 0_usize), ("events", 0), ("items", 0)];
    for family in crate::families() {
        for doc in (family.build)(ctx) {
            let collection = doc.path.rsplit('/').nth(1).unwrap_or_default();
            for (name, count) in &mut groups {
                if collection == *name {
                    *count += 1;
                }
            }
        }
    }
    for (name, count) in groups {
        out.push(Answer {
            sql: format!("SELECT COUNT(*) FROM COLLECTION_GROUP({name})"),
            count,
        });
    }
    let orders = ctx.scale.orders;
    out.push(Answer {
        sql: "SELECT SUM(orderCount) FROM customers".to_owned(),
        count: orders,
    });
    out.push(Answer {
        sql: "SELECT SUM(lifetimeCents) FROM customers".to_owned(),
        count: (0..orders).map(|order| total_of(ctx, order)).sum(),
    });
    out
}
