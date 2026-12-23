//! Witnesses for the SQL form: what is accepted and what it means, what is refused and where, and
//! that printing a query and parsing it again gives the same query.

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    unused_results,
    reason = "test helpers sit outside #[test] functions, where clippy.toml's test allowances stop"
)]

use ef_query::{
    Aggregate, AggregateKind, FieldPath, Filter, Op, Order, Projection, Query, Source, UnaryOp,
    Value, parse,
};
use ef_value::{GeoPoint, Timestamp};

fn path(segments: &[&str]) -> FieldPath {
    FieldPath::new(segments.iter().map(|s| (*s).to_owned()).collect()).unwrap()
}

fn text(value: &str) -> Value {
    Value::String(value.to_owned())
}

fn cmp(field: &str, op: Op, value: Value) -> Filter {
    Filter::Field {
        path: path(&[field]),
        op,
        value,
    }
}

fn from(collection: &str) -> Query {
    Query {
        source: Source {
            parent: None,
            collection_id: collection.to_owned(),
            all_descendants: false,
        },
        projection: Projection::All,
        filter: None,
        order_by: Vec::new(),
        limit: None,
        offset: None,
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one table of statements and their meanings"
)]
fn accepted() -> Vec<(&'static str, Query)> {
    let orders = from("orders");
    vec![
        ("SELECT * FROM orders", orders.clone()),
        ("select * from orders;", orders.clone()),
        (
            "SELECT * FROM `orders/ord_1/items` LIMIT 50",
            Query {
                source: Source {
                    parent: Some("orders/ord_1".to_owned()),
                    collection_id: "items".to_owned(),
                    all_descendants: false,
                },
                limit: Some(50),
                ..orders.clone()
            },
        ),
        (
            "SELECT * FROM COLLECTION_GROUP(items)",
            Query {
                source: Source {
                    parent: None,
                    collection_id: "items".to_owned(),
                    all_descendants: true,
                },
                ..orders.clone()
            },
        ),
        (
            "SELECT * FROM collection_group('line items', 'orders/ord_1')",
            Query {
                source: Source {
                    parent: Some("orders/ord_1".to_owned()),
                    collection_id: "line items".to_owned(),
                    all_descendants: true,
                },
                ..orders.clone()
            },
        ),
        (
            "SELECT status, metadata.source, `a.b`, __name__ FROM orders",
            Query {
                projection: Projection::Fields(vec![
                    path(&["status"]),
                    path(&["metadata", "source"]),
                    path(&["a.b"]),
                    path(&["__name__"]),
                ]),
                ..orders.clone()
            },
        ),
        (
            "SELECT COUNT(*), SUM(total) AS revenue, AVG(line.price) FROM orders",
            Query {
                projection: Projection::Aggregates(vec![
                    Aggregate {
                        kind: AggregateKind::Count,
                        alias: "count".to_owned(),
                    },
                    Aggregate {
                        kind: AggregateKind::Sum(path(&["total"])),
                        alias: "revenue".to_owned(),
                    },
                    Aggregate {
                        kind: AggregateKind::Avg(path(&["line", "price"])),
                        alias: "avg_line_price".to_owned(),
                    },
                ]),
                ..orders.clone()
            },
        ),
        (
            "SELECT * FROM orders WHERE status = 'paid' AND total >= 100 AND total < 1e3 \
             ORDER BY total DESC, __name__ LIMIT 10 OFFSET 20",
            Query {
                filter: Some(Filter::And(vec![
                    cmp("status", Op::Eq, text("paid")),
                    cmp("total", Op::Ge, Value::Integer(100)),
                    cmp("total", Op::Lt, Value::Double(1000.0)),
                ])),
                order_by: vec![
                    Order {
                        path: path(&["total"]),
                        descending: true,
                    },
                    Order {
                        path: path(&["__name__"]),
                        descending: false,
                    },
                ],
                limit: Some(10),
                offset: Some(20),
                ..orders.clone()
            },
        ),
        (
            "SELECT * FROM orders WHERE (a = 1 OR b <> \"x\") AND c IN (1, 'two', [3]) \
             AND d NOT IN (NULL) AND 5 < e",
            Query {
                filter: Some(Filter::And(vec![
                    Filter::Or(vec![
                        cmp("a", Op::Eq, Value::Integer(1)),
                        cmp("b", Op::Ne, text("x")),
                    ]),
                    cmp(
                        "c",
                        Op::In,
                        Value::Array(vec![
                            Value::Integer(1),
                            text("two"),
                            Value::Array(vec![Value::Integer(3)]),
                        ]),
                    ),
                    cmp("d", Op::NotIn, Value::Array(vec![Value::Null])),
                    cmp("e", Op::Gt, Value::Integer(5)),
                ])),
                ..orders.clone()
            },
        ),
        (
            "SELECT * FROM orders WHERE a IS NULL OR b IS NOT NULL OR c = NULL OR d != NULL \
             OR e = NAN OR f != nan",
            Query {
                filter: Some(Filter::Or(
                    [
                        ("a", UnaryOp::IsNull),
                        ("b", UnaryOp::IsNotNull),
                        ("c", UnaryOp::IsNull),
                        ("d", UnaryOp::IsNotNull),
                        ("e", UnaryOp::IsNan),
                        ("f", UnaryOp::IsNotNan),
                    ]
                    .into_iter()
                    .map(|(field, op)| Filter::Unary {
                        path: path(&[field]),
                        op,
                    })
                    .collect(),
                )),
                ..orders.clone()
            },
        ),
        (
            "SELECT * FROM orders WHERE ARRAY_CONTAINS(tags, 'new') \
             AND array_contains_any(tags, ['a', 2]) AND total BETWEEN 1 AND 2.5",
            Query {
                filter: Some(Filter::And(vec![
                    cmp("tags", Op::ArrayContains, text("new")),
                    cmp(
                        "tags",
                        Op::ArrayContainsAny,
                        Value::Array(vec![text("a"), Value::Integer(2)]),
                    ),
                    cmp("total", Op::Ge, Value::Integer(1)),
                    cmp("total", Op::Le, Value::Double(2.5)),
                ])),
                ..orders.clone()
            },
        ),
        (
            "SELECT * FROM orders WHERE big = 9223372036854775807 AND small = -9223372036854775808 \
             AND at > TIMESTAMP '2026-01-01T00:00:00.5Z' AND who = REF('customers/c1') \
             AND here = GEOPOINT(34.05, -118) AND raw = X'00ff' AND ok = TRUE AND inf > -INFINITY",
            Query {
                filter: Some(Filter::And(vec![
                    cmp("big", Op::Eq, Value::Integer(i64::MAX)),
                    cmp("small", Op::Eq, Value::Integer(i64::MIN)),
                    cmp(
                        "at",
                        Op::Gt,
                        Value::Timestamp(Timestamp::parse("2026-01-01T00:00:00.5Z").unwrap()),
                    ),
                    cmp("who", Op::Eq, Value::Reference("customers/c1".to_owned())),
                    cmp(
                        "here",
                        Op::Eq,
                        Value::GeoPoint(GeoPoint {
                            latitude: 34.05,
                            longitude: -118.0,
                        }),
                    ),
                    cmp("raw", Op::Eq, Value::Bytes(vec![0, 255])),
                    cmp("ok", Op::Eq, Value::Boolean(true)),
                    cmp("inf", Op::Gt, Value::Double(f64::NEG_INFINITY)),
                ])),
                ..orders
            },
        ),
    ]
}

#[test]
fn accepted_statements_mean_what_they_say() {
    for (sql, expected) in accepted() {
        match parse(sql) {
            Ok(query) => assert_eq!(query, expected, "{sql}"),
            Err(diagnostics) => panic!("{sql}: {diagnostics:?}"),
        }
    }
}

/// Statement, the text the first diagnostic must cover, and a phrase its message must hold.
const REFUSED: &[(&str, &str, &str)] = &[
    ("", "", "Write a query"),
    ("   ", "   ", "Write a query"),
    ("SELECT * FROM orders o", "o", "no alias"),
    (
        "SELECT * FROM orders JOIN customers ON a = b",
        "customers ON a = b",
        "no joins",
    ),
    ("SELECT * FROM orders, customers", "customers", "no joins"),
    (
        "SELECT * FROM orders GROUP BY status",
        "GROUP BY",
        "no GROUP BY",
    ),
    (
        "SELECT status FROM orders HAVING total > 1",
        "HAVING",
        "no HAVING",
    ),
    (
        "SELECT DISTINCT status FROM orders",
        "DISTINCT",
        "no DISTINCT",
    ),
    (
        "SELECT * FROM orders WHERE name LIKE 'a%'",
        "name LIKE 'a%'",
        "no LIKE",
    ),
    (
        "SELECT * FROM orders WHERE total + 1 > 2",
        "total + 1",
        "no arithmetic",
    ),
    (
        "SELECT * FROM orders WHERE total > tax * 2",
        "tax * 2",
        "no arithmetic",
    ),
    (
        "SELECT * FROM orders WHERE a = (SELECT 1)",
        "SELECT 1",
        "no subqueries",
    ),
    (
        "SELECT * FROM orders WHERE a IN (SELECT b FROM c)",
        "a IN (SELECT b FROM c)",
        "no subqueries",
    ),
    (
        "SELECT * FROM (SELECT * FROM orders)",
        "SELECT * FROM orders",
        "FROM takes a collection",
    ),
    (
        "SELECT * FROM orders WHERE a = b",
        "b",
        "cannot compare two fields",
    ),
    ("SELECT * FROM orders WHERE NOT (a = 1)", "a = 1", "no NOT"),
    (
        "SELECT * FROM orders WHERE active",
        "active",
        "compares a field with a value",
    ),
    (
        "SELECT * FROM orders WHERE LOWER(name) = 'a'",
        "LOWER(name)",
        "cannot apply a function",
    ),
    (
        "SELECT * FROM orders WHERE a = NOW()",
        "NOW()",
        "no functions",
    ),
    (
        "SELECT * FROM orders WHERE a = 9223372036854775808",
        "9223372036854775808",
        "does not fit in 64 bits",
    ),
    (
        "SELECT * FROM orders WHERE a = 1e999",
        "1e999",
        "outside the range of a double",
    ),
    (
        "SELECT * FROM orders WHERE a = [[1]]",
        "1",
        "directly inside an array",
    ),
    (
        "SELECT * FROM orders WHERE a = X'0'",
        "X'0'",
        "even number of hex digits",
    ),
    (
        "SELECT * FROM orders WHERE a = TIMESTAMP 'yesterday'",
        "'yesterday'",
        "RFC 3339",
    ),
    (
        "SELECT * FROM orders WHERE a = DATE '2026-01-01'",
        "'2026-01-01'",
        "only typed literal",
    ),
    (
        "SELECT * FROM orders WHERE a = REF('orders')",
        "REF('orders')",
        "document path",
    ),
    (
        "SELECT * FROM orders WHERE a NOT BETWEEN 1 AND 2",
        "a NOT BETWEEN 1 AND 2",
        "no NOT BETWEEN",
    ),
    (
        "SELECT * FROM orders WHERE ARRAY_CONTAINS(tags, [1])",
        "1",
        "takes one value",
    ),
    (
        "SELECT * FROM orders WHERE ARRAY_CONTAINS_ANY(tags, 1)",
        "1",
        "square brackets",
    ),
    ("SELECT * FROM orders WHERE a IS NAN", "NAN", "SQL syntax"),
    ("SELECT * FROM orders WHERE", "WHERE", "SQL syntax"),
    ("SELECT * FROM orders WHERE é = 1", "é", "SQL syntax"),
    ("SELECT *, status FROM orders", "*, status", "not a mix"),
    (
        "SELECT status, COUNT(*) FROM orders",
        "status, COUNT(*)",
        "not a mix",
    ),
    (
        "SELECT status AS s FROM orders",
        "s",
        "only aggregates take AS",
    ),
    (
        "SELECT COUNT(status) FROM orders",
        "COUNT(status)",
        "COUNT(*), SUM(field) and AVG(field)",
    ),
    (
        "SELECT MAX(total) FROM orders",
        "MAX(total)",
        "COUNT(*), SUM(field) and AVG(field)",
    ),
    (
        "SELECT SUM(a), SUM(a) FROM orders",
        "SUM(a), SUM(a)",
        "same name",
    ),
    (
        "SELECT COUNT(*), SUM(a), SUM(b), SUM(c), SUM(d), SUM(e) FROM orders",
        "COUNT(*), SUM(a), SUM(b), SUM(c), SUM(d), SUM(e)",
        "at most five",
    ),
    ("SELECT total + 1 FROM orders", "total + 1", "SELECT takes"),
    ("SELECT * FROM orders.items", "orders.items", "backticks"),
    (
        "SELECT * FROM `orders/ord_1`",
        "`orders/ord_1`",
        "not a collection path",
    ),
    (
        "SELECT * FROM COLLECTION_GROUP('a/b')",
        "COLLECTION_GROUP('a/b')",
        "collection ID",
    ),
    (
        "SELECT * FROM orders ORDER BY total + 1",
        "total + 1",
        "not expressions",
    ),
    (
        "SELECT * FROM orders ORDER BY total NULLS LAST",
        "total",
        "NULLS FIRST",
    ),
    (
        "SELECT * FROM orders LIMIT 0",
        "0",
        "LIMIT is a whole number",
    ),
    (
        "SELECT * FROM orders LIMIT 2147483648",
        "2147483648",
        "LIMIT is a whole number",
    ),
    (
        "SELECT * FROM orders LIMIT 5 OFFSET 1.5",
        "1.5",
        "OFFSET is a whole number",
    ),
    (
        "SELECT * FROM orders UNION SELECT * FROM customers",
        "SELECT * FROM orders UNION SELECT * FROM customers",
        "UNION",
    ),
    (
        "SELECT * FROM orders; SELECT * FROM customers",
        "SELECT * FROM customers",
        "One statement",
    ),
    ("DELETE FROM orders", "DELETE FROM orders", "Only SELECT"),
    (
        "UPDATE orders SET a = 1",
        "UPDATE orders SET a = 1",
        "Only SELECT",
    ),
    (
        "WITH x AS (SELECT * FROM a) SELECT * FROM x",
        "WITH",
        "no WITH",
    ),
    (
        "SELECT * FROM orders WHERE name = 'żółć' AND total % 2 = 0",
        "total % 2",
        "no arithmetic",
    ),
    (
        "SELECT *\n  FROM orders\n  WHERE note = 'two\nlines' AND a LIKE 'x'",
        "a LIKE 'x'",
        "no LIKE",
    ),
];

#[test]
fn refused_statements_point_at_the_problem() {
    let mut wrong = Vec::new();
    for (sql, covered, phrase) in REFUSED {
        let Err(diagnostics) = parse(sql) else {
            wrong.push(format!("accepted: {sql}"));
            continue;
        };
        let first = &diagnostics[0];
        if sql.get(first.start..first.end) != Some(*covered) || !first.message.contains(phrase) {
            wrong.push(format!(
                "{sql}\n    covers {:?}: {}",
                sql.get(first.start..first.end),
                first.message
            ));
        }
        for diagnostic in &diagnostics {
            assert!(
                diagnostic.start <= diagnostic.end && diagnostic.end <= sql.len(),
                "{sql}"
            );
            assert!(sql.is_char_boundary(diagnostic.start) && sql.is_char_boundary(diagnostic.end));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

#[test]
fn every_problem_is_reported_not_only_the_first() {
    let diagnostics =
        parse("SELECT * FROM orders o WHERE a LIKE 'x' AND b = c GROUP BY a LIMIT 0").unwrap_err();
    assert_eq!(diagnostics.len(), 5, "{diagnostics:?}");
}

fn codes(sql: &str) -> Vec<&'static str> {
    parse(sql)
        .unwrap()
        .notes()
        .into_iter()
        .map(|note| note.code)
        .collect()
}

#[test]
fn notes_say_what_a_query_leaves_out_or_costs() {
    assert_eq!(codes("SELECT * FROM orders LIMIT 5"), Vec::<&str>::new());
    assert_eq!(codes("SELECT * FROM orders"), ["default-limit"]);
    assert_eq!(codes("SELECT COUNT(*) FROM orders"), Vec::<&str>::new());
    assert_eq!(
        codes("SELECT * FROM orders ORDER BY __name__ LIMIT 5"),
        Vec::<&str>::new()
    );
    assert_eq!(
        codes("SELECT * FROM orders ORDER BY total LIMIT 5"),
        ["order-excludes-missing"]
    );
    assert_eq!(
        codes("SELECT * FROM orders WHERE a != 1 AND a != 2 LIMIT 5 OFFSET 0"),
        ["inequality-excludes-missing", "two-not-equal"]
    );
    assert_eq!(
        codes("SELECT * FROM orders WHERE ARRAY_CONTAINS(t, 1) AND ARRAY_CONTAINS(t, 2) LIMIT 5"),
        ["two-array-contains"]
    );
    assert_eq!(
        codes("SELECT * FROM orders WHERE ARRAY_CONTAINS(t, 1) LIMIT 5"),
        Vec::<&str>::new()
    );
    // Across OR the limits hold for each branch: nothing is claimed.
    assert_eq!(
        codes("SELECT * FROM orders WHERE ARRAY_CONTAINS(t, 1) OR ARRAY_CONTAINS(t, 2) LIMIT 5"),
        Vec::<&str>::new()
    );
    assert_eq!(
        codes("SELECT * FROM COLLECTION_GROUP(items) LIMIT 5 OFFSET 10"),
        ["offset-billed", "collection-group-index"]
    );
    assert_eq!(
        codes("SELECT * FROM orders WHERE a NOT IN (1) AND b IN (2) LIMIT 5"),
        ["inequality-excludes-missing", "not-in-combined"]
    );
    let many = |count: usize| {
        (0..count)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(", ")
    };
    assert_eq!(
        codes(&format!(
            "SELECT * FROM orders WHERE a IN ({}) LIMIT 5",
            many(30)
        )),
        Vec::<&str>::new()
    );
    assert_eq!(
        codes(&format!(
            "SELECT * FROM orders WHERE a IN ({}) LIMIT 5",
            many(31)
        )),
        ["in-values", "too-many-disjunctions"]
    );
    assert_eq!(
        codes(&format!(
            "SELECT * FROM orders WHERE a NOT IN ({}) LIMIT 5",
            many(11)
        )),
        ["inequality-excludes-missing", "not-in-values"]
    );
    // 6 x 6 = 36 branches in disjunctive normal form.
    assert_eq!(
        codes(&format!(
            "SELECT * FROM orders WHERE a IN ({}) AND (b = 1 OR b = 2 OR b = 3 OR b = 4 OR b = 5 OR b = 6) LIMIT 5",
            many(6)
        )),
        ["too-many-disjunctions"]
    );
}

#[test]
fn values_without_a_literal_print_as_text_that_is_refused() {
    let mut query = from("orders");
    query.filter = Some(cmp("a", Op::Eq, Value::Vector(vec![1.0])));
    let sql = query.to_sql();
    assert_eq!(sql, "SELECT * FROM orders WHERE a = UNSUPPORTED('Vector')");
    assert!(parse(&sql).is_err());
}

/// SplitMix64: a small seeded generator, so a failure names its seed.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n).unwrap()).unwrap()
    }

    fn pick<'a>(&mut self, pool: &[&'a str]) -> &'a str {
        pool[self.below(pool.len())]
    }

    fn name(&mut self) -> &'static str {
        self.pick(&[
            "a",
            "total",
            "status",
            "select",
            "from",
            "b c",
            "a.b",
            "we`ird",
            "``",
            "é",
            "0x",
            "NaN",
            "nan",
            "INFINITY",
            "count",
            "__name__",
            "x/y",
            "it's",
            "\"q\"",
            "Order",
            "null",
            "true",
            "collection_group",
            "tab\there",
            "_",
            "a1",
        ])
    }

    fn id(&mut self) -> &'static str {
        self.pick(&[
            "orders",
            "items",
            "my items",
            "a.b",
            "from",
            "ite`m",
            "o'k",
            "ünï",
            "COLLECTION_GROUP",
            "9",
        ])
    }

    fn path(&mut self) -> FieldPath {
        let count = 1 + self.below(3);
        FieldPath::new((0..count).map(|_| self.name().to_owned()).collect()).unwrap()
    }

    fn document(&mut self) -> String {
        let pairs = 1 + self.below(2);
        (0..pairs * 2)
            .map(|_| self.id())
            .collect::<Vec<_>>()
            .join("/")
    }

    fn string(&mut self) -> String {
        let pool = [
            "",
            "paid",
            "it's",
            "''",
            "a\"b",
            "back\\slash",
            "line\nbreak",
            "żółć 🔥",
            "`tick`",
            "--c",
            "/* c */",
            ";",
            "%_",
        ];
        let count = self.below(3);
        (0..=count).map(|_| self.pick(&pool)).collect()
    }

    fn double(&mut self) -> f64 {
        match self.below(8) {
            0 => f64::INFINITY,
            1 => f64::NEG_INFINITY,
            2 => -0.0,
            3 => 0.0,
            4 => 1e300,
            5 => 5e-324,
            _ => {
                let double = f64::from_bits(self.next());
                if double.is_finite() { double } else { 1.5 }
            }
        }
    }

    fn scalar(&mut self, nullish: bool) -> Value {
        match self.below(if nullish { 11 } else { 9 }) {
            0 => Value::Boolean(self.below(2) == 0),
            1 => Value::Integer(match self.below(4) {
                0 => i64::MIN,
                1 => i64::MAX,
                2 => 0,
                _ => i64::from_ne_bytes(self.next().to_ne_bytes()),
            }),
            2 | 3 => Value::Double(self.double()),
            4 => Value::Timestamp(
                Timestamp::new(
                    i64::try_from(self.below(4_000_000_000)).unwrap(),
                    u32::try_from(self.below(1_000_000_000)).unwrap(),
                )
                .unwrap(),
            ),
            5 => Value::String(self.string()),
            6 => Value::Bytes(
                (0..self.below(5))
                    .map(|_| self.next().to_ne_bytes()[0])
                    .collect(),
            ),
            7 => Value::Reference(self.document()),
            8 => Value::GeoPoint(GeoPoint {
                latitude: self.double(),
                longitude: if self.below(5) == 0 {
                    f64::NAN
                } else {
                    self.double()
                },
            }),
            9 => Value::Null,
            _ => Value::Double(f64::NAN),
        }
    }

    fn array(&mut self) -> Value {
        Value::Array((0..self.below(4)).map(|_| self.scalar(true)).collect())
    }

    fn value(&mut self, nullish: bool) -> Value {
        if self.below(5) == 0 {
            self.array()
        } else {
            self.scalar(nullish)
        }
    }

    fn leaf(&mut self) -> Filter {
        let path = self.path();
        let (op, value) = match self.below(11) {
            0 => {
                let op = [
                    UnaryOp::IsNull,
                    UnaryOp::IsNotNull,
                    UnaryOp::IsNan,
                    UnaryOp::IsNotNan,
                ][self.below(4)];
                return Filter::Unary { path, op };
            }
            // Equality with NULL or NAN is the unary form, so the generator never writes it here.
            1 => (Op::Eq, self.value(false)),
            2 => (Op::Ne, self.value(false)),
            3 => (Op::Lt, self.value(true)),
            4 => (Op::Le, self.value(true)),
            5 => (Op::Gt, self.value(true)),
            6 => (Op::Ge, self.value(true)),
            7 => (Op::ArrayContains, self.scalar(true)),
            8 => (Op::ArrayContainsAny, self.array()),
            9 => (
                Op::In,
                Value::Array((0..self.below(4)).map(|_| self.value(true)).collect()),
            ),
            _ => (
                Op::NotIn,
                Value::Array((0..self.below(4)).map(|_| self.value(true)).collect()),
            ),
        };
        Filter::Field { path, op, value }
    }

    /// A filter in normal form: a join never directly holds the same kind of join.
    fn filter(&mut self, depth: usize, parent_is_and: Option<bool>) -> Filter {
        if depth == 0 || self.below(3) == 0 {
            return self.leaf();
        }
        let and = match parent_is_and {
            Some(parent) => !parent,
            None => self.below(2) == 0,
        };
        let parts = (0..2 + self.below(3))
            .map(|_| self.filter(depth - 1, Some(and)))
            .collect();
        if and {
            Filter::And(parts)
        } else {
            Filter::Or(parts)
        }
    }

    fn projection(&mut self) -> Projection {
        match self.below(3) {
            0 => Projection::All,
            1 => Projection::Fields((0..1 + self.below(3)).map(|_| self.path()).collect()),
            _ => Projection::Aggregates(
                (0..1 + self.below(5))
                    .map(|index| Aggregate {
                        kind: match self.below(3) {
                            0 => AggregateKind::Count,
                            1 => AggregateKind::Sum(self.path()),
                            _ => AggregateKind::Avg(self.path()),
                        },
                        alias: format!("{}{index}", self.name()),
                    })
                    .collect(),
            ),
        }
    }

    fn query(&mut self) -> Query {
        let all_descendants = self.below(3) == 0;
        Query {
            source: Source {
                parent: (self.below(2) == 0).then(|| self.document()),
                collection_id: self.id().to_owned(),
                all_descendants,
            },
            projection: self.projection(),
            filter: (self.below(4) > 0).then(|| self.filter(3, None)),
            order_by: (0..self.below(4))
                .map(|_| Order {
                    path: self.path(),
                    descending: self.below(2) == 0,
                })
                .collect(),
            limit: (self.below(2) == 0)
                .then(|| i32::try_from(1 + self.below(2_147_483_647)).unwrap()),
            offset: (self.below(3) == 0).then(|| i32::try_from(self.below(2_147_483_648)).unwrap()),
        }
    }
}

#[test]
fn printing_then_parsing_gives_the_same_query() {
    for seed in 0..3000_u64 {
        let query = Rng(seed).query();
        let sql = query.to_sql();
        match parse(&sql) {
            Ok(again) => {
                assert_eq!(again, query, "seed {seed}: {sql}");
                assert_eq!(again.to_sql(), sql, "seed {seed}");
            }
            Err(diagnostics) => panic!("seed {seed}: {sql}\n{diagnostics:?}"),
        }
    }
}
