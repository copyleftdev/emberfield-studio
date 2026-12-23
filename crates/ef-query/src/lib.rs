//! Firestore queries written as SQL.
//!
//! [`parse`] reads one `SELECT` statement and returns a typed [`Query`], or a list of
//! [`Diagnostic`]s with byte ranges into the text. Anything Firestore cannot run (joins, grouping,
//! `LIKE`, arithmetic, subqueries) is refused at the place it is written; nothing is dropped
//! silently. [`Query::to_sql`] prints the canonical text, and [`Query::notes`] lists what the user
//! should know before running it.
//!
//! The dialect:
//!
//! ```text
//! SELECT * | field, a.b, `odd name` | COUNT(*) [AS n], SUM(f), AVG(f)
//! FROM orders | `orders/ord_1/items` | COLLECTION_GROUP(items [, 'orders/ord_1'])
//! [WHERE filter] [ORDER BY field [ASC|DESC], ...] [LIMIT n] [OFFSET n]
//! ```
//!
//! Filters: `=`, `!=`, `<>`, `<`, `<=`, `>`, `>=`, `IN (..)`, `NOT IN (..)`, `IS NULL`,
//! `IS NOT NULL`, `= NAN`, `!= NAN`, `BETWEEN a AND b`, `ARRAY_CONTAINS(field, value)`,
//! `ARRAY_CONTAINS_ANY(field, [..])`, joined with `AND`, `OR` and parentheses.
//!
//! Literals: integers (64-bit, never widened to a double), decimals, `NAN`, `INFINITY`, strings in
//! single or double quotes, `TRUE`, `FALSE`, `NULL`, `TIMESTAMP '2026-01-01T00:00:00Z'`,
//! `X'00ff'` for bytes, `REF('orders/ord_1')`, `GEOPOINT(lat, lng)` and arrays `[1, 2]`.
//! Identifiers that are not plain words go in backticks; a backtick inside is doubled.

#![forbid(unsafe_code)]

mod dialect;
mod filter;
mod literal;
mod lower;
mod notes;
mod page;
mod print;
mod source;

pub use ef_value::{FieldPath, Value};
pub use page::{NAME, compare_documents, page_order};

/// One problem in the query text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    /// What is wrong, in a sentence.
    pub message: String,
    /// The byte offset in the text where the problem starts.
    pub start: usize,
    /// The byte offset just past the problem. Always greater than `start` for non-empty text.
    pub end: usize,
    /// What to write instead, when there is something.
    pub hint: Option<String>,
}

/// A query Firestore can be asked to run.
#[derive(Debug, Clone, PartialEq)]
pub struct Query {
    /// The collection or collection group read.
    pub source: Source,
    /// What comes back for each document, or the aggregates.
    pub projection: Projection,
    /// The `WHERE` filter.
    pub filter: Option<Filter>,
    /// The `ORDER BY` fields, most significant first.
    pub order_by: Vec<Order>,
    /// The `LIMIT`: at least 1.
    pub limit: Option<i32>,
    /// The `OFFSET`: at least 0.
    pub offset: Option<i32>,
}

/// Where a query reads from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    /// The document the collection sits under (`orders/ord_1`), or `None` for the document root.
    pub parent: Option<String>,
    /// The collection ID: the last segment of a collection path.
    pub collection_id: String,
    /// Whether every collection with this ID below `parent` is read (a collection group).
    pub all_descendants: bool,
}

/// What a query returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Projection {
    /// Whole documents (`SELECT *`).
    All,
    /// Only these fields. `__name__` alone returns document names without fields.
    Fields(Vec<FieldPath>),
    /// Aggregates over the matching documents; no documents come back.
    Aggregates(Vec<Aggregate>),
}

/// One aggregate and the name its result comes back under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aggregate {
    /// What is computed.
    pub kind: AggregateKind,
    /// The result's name. Defaults to `count`, `sum_<field>` or `avg_<field>`.
    pub alias: String,
}

/// What an aggregate computes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AggregateKind {
    /// `COUNT(*)`: the number of matching documents.
    Count,
    /// `SUM(field)`.
    Sum(FieldPath),
    /// `AVG(field)`.
    Avg(FieldPath),
}

/// A filter tree.
///
/// [`parse`] returns it in normal form: an `And` never directly holds an `And`, an `Or` never
/// directly holds an `Or`, both hold at least two filters, and equality with `NULL` or `NAN` is a
/// [`Filter::Unary`]. [`Query::to_sql`] followed by [`parse`] gives back an equal query for trees
/// in normal form.
#[derive(Debug, Clone, PartialEq)]
pub enum Filter {
    /// Every filter holds.
    And(Vec<Self>),
    /// At least one filter holds.
    Or(Vec<Self>),
    /// A field compared with a value.
    Field {
        /// The field.
        path: FieldPath,
        /// The comparison.
        op: Op,
        /// The value. For [`Op::In`], [`Op::NotIn`] and [`Op::ArrayContainsAny`] it is a
        /// [`Value::Array`]. A [`Value::Reference`] that does not start with `projects/` is a
        /// document path relative to the database's document root (`orders/ord_1`); the caller
        /// resolves it against the connection before sending.
        value: Value,
    },
    /// A test on a field that takes no value.
    Unary {
        /// The field.
        path: FieldPath,
        /// The test.
        op: UnaryOp,
    },
}

/// A comparison between a field and a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Op {
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `=`
    Eq,
    /// `!=`
    Ne,
    /// The field is an array holding the value.
    ArrayContains,
    /// The field is an array holding at least one of the values.
    ArrayContainsAny,
    /// The field equals one of the values.
    In,
    /// The field exists and equals none of the values.
    NotIn,
}

/// A test on a field alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum UnaryOp {
    /// The field is null.
    IsNull,
    /// The field exists and is not null.
    IsNotNull,
    /// The field is NaN.
    IsNan,
    /// The field exists and is not NaN.
    IsNotNan,
}

/// One `ORDER BY` term.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    /// The field. `__name__` orders by document name.
    pub path: FieldPath,
    /// Whether the order is descending.
    pub descending: bool,
}

/// Something true about a query that the user should see before running it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// A stable identifier, for tests and for muting.
    pub code: &'static str,
    /// The sentence to show.
    pub message: String,
}

/// Parse one `SELECT` statement.
///
/// # Errors
/// The text is not a query Firestore can run. Every problem found is reported with its byte range
/// in `sql`; the list is never empty.
pub fn parse(sql: &str) -> Result<Query, Vec<Diagnostic>> {
    lower::parse(sql)
}

impl Query {
    /// The canonical SQL text of this query.
    ///
    /// A value the SQL form has no literal for (a map, a vector, an unknown kind, or an array
    /// nested deeper than Firestore stores) prints as `UNSUPPORTED('kind')`, which [`parse`]
    /// refuses: the text never stands for a different query.
    #[must_use]
    pub fn to_sql(&self) -> String {
        print::query(self)
    }

    /// What the user should know before running this query. Facts only; see `notes.rs` for the
    /// source of each.
    #[must_use]
    pub fn notes(&self) -> Vec<Note> {
        notes::notes(self)
    }
}
