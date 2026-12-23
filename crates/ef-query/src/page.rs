//! The order a query's results really come in, written out in full, so that "the page after this
//! document" can be asked for. Firestore orders by more than the `ORDER BY` says: after it come
//! the fields compared by inequality, then the document name. A cursor has to name them all.

use crate::{FieldPath, Filter, Op, Order, Query, UnaryOp};

/// The field that orders by document name.
pub const NAME: &str = "__name__";

fn inequality(filter: &Filter) -> Option<&FieldPath> {
    match filter {
        Filter::Field {
            path,
            op: Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Ne | Op::NotIn,
            ..
        }
        | Filter::Unary {
            path,
            op: UnaryOp::IsNotNull | UnaryOp::IsNotNan,
        } => Some(path),
        _ => None,
    }
}

fn is_name(path: &FieldPath) -> bool {
    matches!(path.segments(), [only] if only == NAME)
}

/// The complete order of `query`'s results: its `ORDER BY`; then every field its filter compares
/// by inequality that is not already there, in field-path order; then the document name. The
/// added terms take the direction of the last written one, ascending if there is none. This is
/// the order the server applies by itself, so writing it out changes no result.
#[must_use]
pub fn page_order(query: &Query) -> Vec<Order> {
    let mut out = query.order_by.clone();
    let descending = out.last().is_some_and(|order| order.descending);
    let mut implied: Vec<&FieldPath> = Vec::new();
    // The filter tree is walked with a stack: no recursion.
    let mut stack: Vec<&Filter> = query.filter.iter().collect();
    while let Some(filter) = stack.pop() {
        match filter {
            Filter::And(parts) | Filter::Or(parts) => stack.extend(parts),
            leaf => implied.extend(inequality(leaf)),
        }
    }
    implied.sort_by(|a, b| a.segments().cmp(b.segments()));
    implied.dedup();
    for path in implied {
        if !is_name(path) && !out.iter().any(|order| &order.path == path) {
            out.push(Order {
                path: path.clone(),
                descending,
            });
        }
    }
    if !out.iter().any(|order| is_name(&order.path))
        && let Ok(path) = FieldPath::field(NAME)
    {
        out.push(Order { path, descending });
    }
    out
}

/// The value at `path` in `fields`, following map keys; `None` when it is missing.
fn value_at<'a>(fields: &'a ef_value::Fields, path: &FieldPath) -> Option<&'a ef_value::Value> {
    let mut segments = path.segments().iter();
    let first = fields.get(segments.next()?)?;
    segments.try_fold(first, |at, key| match at {
        ef_value::Value::Map(inner) => inner.get(key),
        _ => None,
    })
}

/// Where document `a` stands against document `b` in `order` (as [`page_order`] gives it): each
/// is its path below the database root and its fields. A listener reports changes with no
/// positions, so a client puts the rows in order with this. A missing field sorts first; the
/// server never returns such a document for a field it orders by.
#[must_use]
pub fn compare_documents(
    order: &[Order],
    a: (&str, &ef_value::Fields),
    b: (&str, &ef_value::Fields),
) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    for term in order {
        let found = if is_name(&term.path) {
            a.0.split('/').cmp(b.0.split('/'))
        } else {
            match (value_at(a.1, &term.path), value_at(b.1, &term.path)) {
                (Some(left), Some(right)) => ef_value::compare(left, right),
                (None, None) => Ordering::Equal,
                (None, Some(_)) => Ordering::Less,
                (Some(_), None) => Ordering::Greater,
            }
        };
        let found = if term.descending {
            found.reverse()
        } else {
            found
        };
        if found != Ordering::Equal {
            return found;
        }
    }
    Ordering::Equal
}

#[cfg(test)]
mod tests {
    use super::page_order;
    use crate::parse;

    fn order(sql: &str) -> Vec<String> {
        let query = parse(sql).unwrap_or_else(|problems| panic!("{sql}: {problems:?}"));
        page_order(&query)
            .into_iter()
            .map(|o| format!("{}{}", o.path, if o.descending { " desc" } else { "" }))
            .collect()
    }

    #[test]
    fn the_full_order_adds_inequality_fields_and_the_name_in_the_last_direction() {
        assert_eq!(order("SELECT * FROM orders"), ["__name__"]);
        assert_eq!(
            order("SELECT * FROM orders ORDER BY total DESC"),
            ["total desc", "__name__ desc"]
        );
        assert_eq!(
            order("SELECT * FROM orders WHERE status = 'paid' AND total > 5 AND age != 3"),
            ["age", "total", "__name__"]
        );
        // A field already ordered is not added again, and equality adds nothing.
        assert_eq!(
            order(
                "SELECT * FROM orders WHERE total > 5 AND (b < 1 OR status IN ('x')) \
                 ORDER BY total DESC, placed"
            ),
            ["total desc", "placed", "b", "__name__"]
        );
        assert_eq!(
            order("SELECT * FROM orders WHERE total IS NOT NULL ORDER BY __name__ DESC"),
            ["__name__ desc", "total desc"]
        );
    }

    #[test]
    fn documents_sort_by_the_full_order_across_number_types_and_then_by_name() {
        use super::compare_documents;
        use ef_value::{Fields, Value};
        let doc = |total: Value| -> Fields { [("total".to_owned(), total)].into_iter().collect() };
        let query = crate::parse("SELECT * FROM orders ORDER BY total DESC").unwrap();
        let order = page_order(&query);
        let mut rows = [
            ("orders/b", doc(Value::Integer(5))),
            ("orders/a", doc(Value::Double(5.5))),
            ("orders/c", doc(Value::Integer(5))),
            ("orders/d", doc(Value::Integer(9))),
        ];
        rows.sort_by(|a, b| compare_documents(&order, (a.0, &a.1), (b.0, &b.1)));
        let names: Vec<_> = rows.iter().map(|row| row.0).collect();
        // Ties on `total` fall to the name, in the direction of the last written term.
        assert_eq!(names, ["orders/d", "orders/a", "orders/c", "orders/b"]);
    }
}
