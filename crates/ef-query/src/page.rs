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
}
