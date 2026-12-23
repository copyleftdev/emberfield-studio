//! The query builder's form: a query as boxes a person fills in, and back.
//!
//! The form shows a subset of what the query language can say: one collection or collection
//! group, conditions that must all hold or any of which may hold, sort terms and a limit.
//! [`Form::from_query`] gives a form only for a query the form can give back exactly, so opening a
//! query in the builder never changes it.

use crate::entry;
use ef_query::{FieldPath, Filter, Op, Order, Projection, Query, Source, UnaryOp};
use ef_value::Value;

/// The comparisons the builder offers, as shown, in the order shown.
pub const OPS: [&str; 14] = [
    "==",
    "!=",
    "<",
    "<=",
    ">",
    ">=",
    "in",
    "not-in",
    "array-contains",
    "array-contains-any",
    "is null",
    "is not null",
    "is NaN",
    "is not NaN",
];

/// The value types a condition can compare with: the ones the query language has a literal for.
pub const TYPES: [&str; 8] = [
    "string",
    "int64",
    "double",
    "boolean",
    "timestamp",
    "bytes",
    "reference",
    "geopoint",
];

/// Whether a comparison takes no value.
#[must_use]
pub fn unary(op: &str) -> bool {
    unary_op(op).is_some()
}

/// Whether a comparison takes several values, written separated by commas.
#[must_use]
pub fn takes_list(op: &str) -> bool {
    matches!(op, "in" | "not-in" | "array-contains-any")
}

fn unary_op(op: &str) -> Option<UnaryOp> {
    Some(match op {
        "is null" => UnaryOp::IsNull,
        "is not null" => UnaryOp::IsNotNull,
        "is NaN" => UnaryOp::IsNan,
        "is not NaN" => UnaryOp::IsNotNan,
        _ => return None,
    })
}

fn field_op(op: &str) -> Option<Op> {
    Some(match op {
        "==" => Op::Eq,
        "!=" => Op::Ne,
        "<" => Op::Lt,
        "<=" => Op::Le,
        ">" => Op::Gt,
        ">=" => Op::Ge,
        "in" => Op::In,
        "not-in" => Op::NotIn,
        "array-contains" => Op::ArrayContains,
        "array-contains-any" => Op::ArrayContainsAny,
        _ => return None,
    })
}

const fn op_name(op: Op) -> &'static str {
    match op {
        Op::Eq => "==",
        Op::Ne => "!=",
        Op::Lt => "<",
        Op::Le => "<=",
        Op::Gt => ">",
        Op::Ge => ">=",
        Op::In => "in",
        Op::NotIn => "not-in",
        Op::ArrayContains => "array-contains",
        Op::ArrayContainsAny => "array-contains-any",
    }
}

const fn unary_name(op: UnaryOp) -> &'static str {
    match op {
        UnaryOp::IsNull => "is null",
        UnaryOp::IsNotNull => "is not null",
        UnaryOp::IsNan => "is NaN",
        UnaryOp::IsNotNan => "is not NaN",
    }
}

/// One condition row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Condition {
    /// The field path as typed, like `status` or `ship.city`.
    pub field: String,
    /// One of [`OPS`].
    pub op: String,
    /// One of [`TYPES`]. Not used by a comparison that takes no value.
    pub kind: String,
    /// The value as typed; for a list comparison, values separated by commas.
    pub text: String,
    /// The OR group this row is in, or 0 for none. Neighbouring rows with the same number are
    /// one group: a document matches the group if it matches any of its rows.
    pub group: usize,
}

impl Default for Condition {
    fn default() -> Self {
        Self {
            field: String::new(),
            op: "==".to_owned(),
            kind: "string".to_owned(),
            text: String::new(),
            group: 0,
        }
    }
}

/// One sort row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sort {
    /// The field path as typed.
    pub field: String,
    /// Descending order.
    pub descending: bool,
}

/// The whole form.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Form {
    /// A collection group (every collection with this ID), not one collection.
    pub group: bool,
    /// The collection path, or the collection ID for a group.
    pub path: String,
    /// Documents may match any condition; otherwise they must match every one.
    pub any: bool,
    /// The conditions.
    pub conditions: Vec<Condition>,
    /// The sort terms, most significant first.
    pub sorts: Vec<Sort>,
    /// The limit as typed; empty for none.
    pub limit: String,
}

/// Something in the form that is not a query yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// Which box, like `Condition 2`.
    pub at: String,
    /// What is wrong with it.
    pub message: String,
}

fn problem(at: impl Into<String>, message: impl Into<String>) -> Problem {
    Problem {
        at: at.into(),
        message: message.into(),
    }
}

/// A typed value. A reference stays a path relative to the database, as the query language
/// keeps it.
fn value(kind: &str, text: &str) -> Result<Value, String> {
    if !TYPES.contains(&kind) {
        return Err("Choose a type.".to_owned());
    }
    match entry::parse(kind, text, "")? {
        Value::Reference(path) => Ok(Value::Reference(path.trim_start_matches('/').to_owned())),
        other => Ok(other),
    }
}

fn condition(row: &Condition) -> Result<Filter, String> {
    let path = FieldPath::parse(row.field.trim())
        .map_err(|_| "Choose a field path, like status or ship.city.".to_owned())?;
    if let Some(op) = unary_op(&row.op) {
        return Ok(Filter::Unary { path, op });
    }
    let op = field_op(&row.op).ok_or_else(|| "Choose a comparison.".to_owned())?;
    let value = if takes_list(&row.op) {
        let items: Result<Vec<Value>, String> = row
            .text
            .split(',')
            .map(|item| value(&row.kind, item.trim()))
            .collect();
        if row.text.trim().is_empty() {
            return Err("List at least one value, separated by commas.".to_owned());
        }
        Value::Array(items?)
    } else {
        value(&row.kind, &row.text)?
    };
    Ok(Filter::Field { path, op, value })
}

/// End an OR group whose last row is row number `last` (counted from one).
fn close(
    open: Option<(usize, Vec<Filter>)>,
    last: usize,
    filters: &mut Vec<Filter>,
    problems: &mut Vec<Problem>,
) {
    let Some((_, parts)) = open else { return };
    if parts.len() < 2 {
        // A group whose rows are themselves wrong is already reported row by row.
        if problems.is_empty() || parts.len() == 1 {
            problems.push(problem(
                format!("Condition {last}"),
                "An OR group needs at least two conditions. Add one, or remove the group.",
            ));
        }
        return;
    }
    filters.push(Filter::Or(parts));
}

fn source(form: &Form) -> Result<Source, String> {
    let path = form.path.trim().trim_matches('/');
    let parts: Vec<&str> = path.split('/').collect();
    if path.is_empty() || parts.iter().any(|part| part.is_empty()) {
        return Err("Choose a collection.".to_owned());
    }
    if form.group {
        if parts.len() != 1 {
            return Err("A collection group is a collection ID only, without slashes.".to_owned());
        }
        return Ok(Source {
            parent: None,
            collection_id: path.to_owned(),
            all_descendants: true,
        });
    }
    if parts.len().is_multiple_of(2) {
        return Err(
            "That looks like a document path. Collection paths have an odd number of segments."
                .to_owned(),
        );
    }
    let (parent, id) = match path.rsplit_once('/') {
        Some((parent, id)) => (Some(parent.to_owned()), id),
        None => (None, path),
    };
    Ok(Source {
        parent,
        collection_id: id.to_owned(),
        all_descendants: false,
    })
}

fn limit(text: &str) -> Result<Option<i32>, String> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    match text.parse::<i32>() {
        Ok(number) if number >= 1 => Ok(Some(number)),
        Ok(_) => Err("Limit must be at least 1.".to_owned()),
        Err(_) => Err("Enter a whole number.".to_owned()),
    }
}

impl Form {
    /// The parts of the WHERE clause, in row order: one per ungrouped row and one per OR group.
    fn filters(&self, problems: &mut Vec<Problem>) -> Vec<Filter> {
        let mut filters = Vec::new();
        // The OR group being gathered: its number and its rows' filters.
        let mut open: Option<(usize, Vec<Filter>)> = None;
        for (index, row) in self.conditions.iter().enumerate() {
            let at = format!("Condition {}", index + 1);
            if open.as_ref().is_some_and(|(group, _)| *group != row.group) {
                close(open.take(), index, &mut filters, problems);
            }
            if row.group != 0 && self.any {
                problems.push(problem(
                    at.clone(),
                    "\"Match any of these\" already joins every row with OR. Choose \"every row\" to use OR groups.",
                ));
            }
            let filter = match condition(row) {
                Ok(filter) => filter,
                Err(message) => {
                    problems.push(problem(at, message));
                    continue;
                }
            };
            if row.group == 0 {
                filters.push(filter);
            } else {
                open.get_or_insert_with(|| (row.group, Vec::new()))
                    .1
                    .push(filter);
            }
        }
        close(open, self.conditions.len(), &mut filters, problems);
        filters
    }

    /// The query the form describes, or everything that keeps it from being one.
    ///
    /// # Errors
    /// One problem per box that is empty or wrong.
    pub fn to_query(&self) -> Result<Query, Vec<Problem>> {
        let mut problems = Vec::new();
        let source = source(self)
            .map_err(|m| problems.push(problem("Scope", m)))
            .ok();
        let mut filters = self.filters(&mut problems);
        let mut order_by = Vec::new();
        for (index, sort) in self.sorts.iter().enumerate() {
            match FieldPath::parse(sort.field.trim()) {
                Ok(path) => order_by.push(Order {
                    path,
                    descending: sort.descending,
                }),
                Err(_) => problems.push(problem(
                    format!("Sort {}", index + 1),
                    "Choose a field to sort by.",
                )),
            }
        }
        let limit = limit(&self.limit)
            .map_err(|m| problems.push(problem("Limit", m)))
            .ok();
        let filter = if filters.len() > 1 {
            Some(if self.any {
                Filter::Or(filters)
            } else {
                Filter::And(filters)
            })
        } else {
            filters.pop()
        };
        match (source, limit) {
            (Some(source), Some(limit)) if problems.is_empty() => Ok(Query {
                source,
                projection: Projection::All,
                filter,
                order_by,
                limit,
                offset: None,
            }),
            _ => Err(problems),
        }
    }

    /// The form for a query, if the form can say exactly that query.
    ///
    /// # Errors
    /// What the query uses that the form has no box for.
    pub fn from_query(query: &Query) -> Result<Self, String> {
        if query.projection != Projection::All {
            return Err("chosen fields or aggregates in SELECT".to_owned());
        }
        if query.offset.is_some() {
            return Err("OFFSET".to_owned());
        }
        if query.source.all_descendants && query.source.parent.is_some() {
            return Err("a collection group below one document".to_owned());
        }
        let (any, leaves): (bool, &[Filter]) = match &query.filter {
            None => (false, &[]),
            Some(Filter::And(parts)) => (false, parts),
            Some(Filter::Or(parts)) => (true, parts),
            Some(leaf) => (false, std::slice::from_ref(leaf)),
        };
        let conditions = rows(leaves, any);
        let path = match &query.source.parent {
            Some(parent) => format!("{parent}/{}", query.source.collection_id),
            None => query.source.collection_id.clone(),
        };
        let form = Self {
            group: query.source.all_descendants,
            path,
            any,
            conditions: conditions?,
            sorts: query
                .order_by
                .iter()
                .map(|order| Sort {
                    field: order.path.to_string(),
                    descending: order.descending,
                })
                .collect(),
            limit: query.limit.map(|n| n.to_string()).unwrap_or_default(),
        };
        // Only a form that gives the same query back is shown.
        if form.to_query().as_ref() == Ok(query) {
            Ok(form)
        } else {
            Err("a value or name the builder's boxes cannot hold exactly".to_owned())
        }
    }
}

/// The rows for the parts of a WHERE clause. Under AND, a part that is an OR of plain
/// comparisons becomes an OR group; anything nested deeper has no box.
fn rows(parts: &[Filter], any: bool) -> Result<Vec<Condition>, String> {
    let mut out = Vec::new();
    let mut groups = 0_usize;
    for part in parts {
        match part {
            Filter::Or(inner) if !any => {
                groups += 1;
                for leaf in inner {
                    let mut condition = row(leaf)?;
                    condition.group = groups;
                    out.push(condition);
                }
            }
            leaf => out.push(row(leaf)?),
        }
    }
    Ok(out)
}

/// The row for one leaf of a filter.
fn row(filter: &Filter) -> Result<Condition, String> {
    match filter {
        Filter::And(_) | Filter::Or(_) => {
            Err("AND and OR nested deeper than one OR group inside AND".to_owned())
        }
        Filter::Unary { path, op } => Ok(Condition {
            field: path.to_string(),
            op: unary_name(*op).to_owned(),
            ..Condition::default()
        }),
        Filter::Field { path, op, value } => {
            let items = match value {
                Value::Array(items) if takes_list(op_name(*op)) => items.as_slice(),
                single => std::slice::from_ref(single),
            };
            let mut kind = None;
            let mut texts = Vec::new();
            for item in items {
                let (item_kind, text) = entry::editable(item, "")
                    .filter(|(kind, _)| TYPES.contains(kind))
                    .ok_or_else(|| "a map, array or null as a compared value".to_owned())?;
                if kind.is_some_and(|kind| kind != item_kind) {
                    return Err("a list of values of different types".to_owned());
                }
                kind = Some(item_kind);
                texts.push(text);
            }
            Ok(Condition {
                field: path.to_string(),
                op: op_name(*op).to_owned(),
                kind: kind.unwrap_or("string").to_owned(),
                text: texts.join(", "),
                group: 0,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Condition, Form, Sort};

    /// The SQL the form writes for a query text, or why the builder cannot show it.
    fn through(sql: &str) -> Result<String, String> {
        let query = ef_query::parse(sql).map_err(|d| format!("{d:?}"))?;
        let form = Form::from_query(&query)?;
        let back = form.to_query().map_err(|p| format!("{p:?}"))?;
        assert_eq!(back, query, "{sql}");
        Ok(back.to_sql())
    }

    #[test]
    fn a_query_the_form_can_hold_comes_back_as_the_same_query() {
        let held = [
            "SELECT * FROM orders",
            "SELECT * FROM `customers/c1/orders` WHERE status = 'paid' AND note = 'a, b' LIMIT 5",
            "SELECT * FROM COLLECTION_GROUP(items) WHERE price >= 10.5 AND qty < 3 ORDER BY price DESC, qty",
            "SELECT * FROM orders WHERE status IN ('paid', 'sent') OR gift = true OR total IS NULL",
            "SELECT * FROM orders WHERE total != NAN AND sequence = 9223372036854775807",
            "SELECT * FROM orders WHERE `a.b`.c != 'x' AND ARRAY_CONTAINS_ANY(tags, ['a', 'b'])",
            "SELECT * FROM orders WHERE at > TIMESTAMP '2026-12-20T00:00:00Z' AND ARRAY_CONTAINS(tags, 'new')",
            "SELECT * FROM orders WHERE owner = REF('customers/c1') AND at = GEOPOINT(45.5, -122.25) AND raw = X'00ff'",
            "SELECT * FROM orders WHERE a = 1 AND (b = 2 OR c = 3)",
            "SELECT * FROM orders WHERE (a = 1 OR b = 2) AND (c = 3 OR d = 4) AND e = 5 ORDER BY e",
            "SELECT * FROM orders WHERE (b = 2 OR c IS NULL) AND a = 1",
        ];
        for sql in held {
            let back = through(sql).unwrap_or_else(|why| panic!("{sql}: {why}"));
            assert_eq!(ef_query::parse(&back), ef_query::parse(sql), "{sql}");
        }
    }

    #[test]
    fn a_query_the_form_cannot_hold_is_refused_with_the_reason_and_never_changed() {
        let refused = [
            ("SELECT status FROM orders", "SELECT"),
            ("SELECT COUNT(*) FROM orders", "SELECT"),
            ("SELECT * FROM orders LIMIT 5 OFFSET 2", "OFFSET"),
            (
                "SELECT * FROM orders WHERE a = 1 OR (b = 2 AND c = 3)",
                "nested",
            ),
            (
                "SELECT * FROM orders WHERE a = 1 AND (b = 2 OR (c = 3 AND d = 4))",
                "nested",
            ),
            (
                "SELECT * FROM orders WHERE note IN ('a, b', 'c')",
                "exactly",
            ),
            (
                "SELECT * FROM orders WHERE note IN (' padded', 'c')",
                "exactly",
            ),
            (
                "SELECT * FROM orders WHERE code IN ('a', 1)",
                "different types",
            ),
        ];
        for (sql, why) in refused {
            let got = through(sql).expect_err(sql);
            assert!(got.contains(why), "{sql}: {got}");
        }
    }

    #[test]
    fn every_empty_or_wrong_box_is_named() {
        let form = Form {
            group: true,
            path: "a/b".into(),
            conditions: vec![
                Condition::default(),
                Condition {
                    field: "n".into(),
                    kind: "int64".into(),
                    text: "1.5".into(),
                    ..Condition::default()
                },
                Condition {
                    field: "s".into(),
                    op: "in".into(),
                    ..Condition::default()
                },
            ],
            sorts: vec![Sort::default()],
            limit: "0".into(),
            ..Form::default()
        };
        let problems = form.to_query().unwrap_err();
        let at: Vec<&str> = problems.iter().map(|p| p.at.as_str()).collect();
        assert_eq!(
            at,
            [
                "Scope",
                "Condition 1",
                "Condition 2",
                "Condition 3",
                "Sort 1",
                "Limit"
            ]
        );
        assert!(problems.iter().all(|p| !p.message.is_empty()));
        // A document path is told apart from a collection path.
        let form = Form {
            path: "orders/ord_1".into(),
            ..Form::default()
        };
        assert!(
            form.to_query().unwrap_err()[0]
                .message
                .contains("document path")
        );
    }

    #[test]
    fn neighbouring_rows_with_one_number_are_an_or_group_and_a_lone_row_is_not() {
        let row = |field: &str, group: usize| Condition {
            field: field.into(),
            kind: "int64".into(),
            text: "1".into(),
            group,
            ..Condition::default()
        };
        let form = |conditions: Vec<Condition>| Form {
            path: "orders".into(),
            conditions,
            ..Form::default()
        };
        // Two groups side by side stay two groups; the rows keep their order.
        let held = form(vec![
            row("a", 1),
            row("b", 1),
            row("c", 0),
            row("d", 2),
            row("e", 2),
        ]);
        assert_eq!(
            held.to_query().unwrap().to_sql(),
            "SELECT * FROM orders WHERE (a = 1 OR b = 1) AND c = 1 AND (d = 1 OR e = 1)"
        );
        let lone = form(vec![row("a", 0), row("b", 1)]).to_query().unwrap_err();
        assert_eq!(lone.len(), 1);
        assert!(lone[0].message.contains("at least two"), "{lone:?}");
        let both = Form {
            any: true,
            ..form(vec![row("a", 1), row("b", 1)])
        };
        assert!(
            both.to_query().unwrap_err()[0]
                .message
                .contains("every row")
        );
    }
}
