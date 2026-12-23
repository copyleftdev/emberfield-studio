//! What to show when Firestore says a query needs an index: the link from its message, and the
//! index definition the query's shape asks for. This app never creates an index.

use crate::sdk::quoted;
use ef_query::{Filter, Op, Query, UnaryOp, page_order};

/// Whether a server message says the query needs an index.
#[must_use]
pub fn is_required(message: &str) -> bool {
    message.contains("requires an index") || message.contains("requires a COLLECTION_GROUP")
}

/// The link Firestore puts in that message to create the index in the console.
#[must_use]
pub fn create_link(message: &str) -> Option<&str> {
    let start = message.find("https://console.")?;
    let rest = message.get(start..)?;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    rest.get(..end)
        .map(|link| link.trim_end_matches(['.', ',']))
}

/// A composite index definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Definition {
    /// The collection ID.
    pub collection: String,
    /// The query is over a collection group.
    pub group: bool,
    /// Field path and `ASCENDING`, `DESCENDING` or `CONTAINS`, in index order.
    pub fields: Vec<(String, &'static str)>,
}

impl Definition {
    /// The definition as an entry of `firestore.indexes.json`.
    #[must_use]
    pub fn to_json(&self) -> String {
        let fields: Vec<String> = self
            .fields
            .iter()
            .map(|(path, mode)| {
                let key = if *mode == "CONTAINS" {
                    "arrayConfig"
                } else {
                    "order"
                };
                format!(
                    "    {{ \"fieldPath\": {}, \"{key}\": \"{mode}\" }}",
                    quoted(path)
                )
            })
            .collect();
        format!(
            "{{\n  \"collectionGroup\": {},\n  \"queryScope\": \"{}\",\n  \"fields\": [\n{}\n  ]\n}}",
            quoted(&self.collection),
            if self.group {
                "COLLECTION_GROUP"
            } else {
                "COLLECTION"
            },
            fields.join(",\n")
        )
    }
}

/// The composite index a query's shape asks for: the fields compared for equality, then an array
/// membership test, then the fields it orders by (written or implied by an inequality). `None`
/// for a query with OR, which can need several indexes, and for one that touches fewer than two
/// fields. Derived from the query, not read from Firestore: the link in Firestore's message is
/// the authority.
#[must_use]
pub fn definition(query: &Query) -> Option<Definition> {
    let leaves: &[Filter] = match &query.filter {
        None => &[],
        Some(Filter::And(parts)) => parts,
        Some(Filter::Or(_)) => return None,
        Some(leaf) => std::slice::from_ref(leaf),
    };
    let mut fields: Vec<(String, &'static str)> = Vec::new();
    let mut contains = None;
    for leaf in leaves {
        match leaf {
            Filter::And(_) | Filter::Or(_) => return None,
            Filter::Field {
                path,
                op: Op::Eq | Op::In,
                ..
            }
            | Filter::Unary {
                path,
                op: UnaryOp::IsNull | UnaryOp::IsNan,
            } => {
                let path = path.to_string();
                if !fields.iter().any(|(have, _)| *have == path) {
                    fields.push((path, "ASCENDING"));
                }
            }
            Filter::Field {
                path,
                op: Op::ArrayContains | Op::ArrayContainsAny,
                ..
            } => contains = Some(path.to_string()),
            _ => {}
        }
    }
    fields.extend(contains.map(|path| (path, "CONTAINS")));
    let mut order = page_order(query);
    // The document name closes every index by itself.
    if order
        .last()
        .is_some_and(|last| last.path.segments() == [ef_query::NAME])
    {
        drop(order.pop());
    }
    for term in order {
        let path = term.path.to_string();
        if !fields.iter().any(|(have, _)| *have == path) {
            fields.push((
                path,
                if term.descending {
                    "DESCENDING"
                } else {
                    "ASCENDING"
                },
            ));
        }
    }
    (fields.len() >= 2).then(|| Definition {
        collection: query.source.collection_id.clone(),
        group: query.source.all_descendants,
        fields,
    })
}

#[cfg(test)]
mod tests {
    use super::{create_link, definition, is_required};

    fn fields(sql: &str) -> Option<String> {
        let query = ef_query::parse(sql).unwrap();
        definition(&query).map(|d| {
            let parts: Vec<String> = d.fields.iter().map(|(p, m)| format!("{p} {m}")).collect();
            format!(
                "{}{}: {}",
                d.collection,
                if d.group { " (group)" } else { "" },
                parts.join(", ")
            )
        })
    }

    #[test]
    fn the_definition_is_equalities_then_membership_then_the_order() {
        let cases = [
            (
                "SELECT * FROM orders WHERE status = 'paid' AND total > 5 ORDER BY total DESC",
                Some("orders: status ASCENDING, total DESCENDING"),
            ),
            (
                "SELECT * FROM COLLECTION_GROUP(items) WHERE ARRAY_CONTAINS(tags, 'a') AND kind IN ('x', 'y') ORDER BY price",
                Some("items (group): kind ASCENDING, tags CONTAINS, price ASCENDING"),
            ),
            // An inequality orders by its field without being asked to.
            (
                "SELECT * FROM orders WHERE status = 'paid' AND total >= 100",
                Some("orders: status ASCENDING, total ASCENDING"),
            ),
            ("SELECT * FROM orders WHERE status = 'paid'", None),
            ("SELECT * FROM orders ORDER BY total DESC", None),
            ("SELECT * FROM orders WHERE a = 1 OR b = 2", None),
        ];
        for (sql, want) in cases {
            assert_eq!(fields(sql).as_deref(), want, "{sql}");
        }
    }

    #[test]
    fn the_json_is_an_indexes_file_entry_and_the_link_is_taken_from_the_message() {
        let query = ef_query::parse(
            "SELECT * FROM orders WHERE ARRAY_CONTAINS(tags, 'a') AND status = 'paid'",
        )
        .unwrap();
        let json: serde_json::Value =
            serde_json::from_str(&definition(&query).unwrap().to_json()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"collectionGroup": "orders", "queryScope": "COLLECTION", "fields": [
                {"fieldPath": "status", "order": "ASCENDING"},
                {"fieldPath": "tags", "arrayConfig": "CONTAINS"}]})
        );
        let message = "FailedPrecondition: The query requires an index. You can create it here: \
                       https://console.firebase.google.com/v1/r/project/p/firestore/indexes?create_composite=Abc.";
        assert!(is_required(message));
        assert_eq!(
            create_link(message),
            Some(
                "https://console.firebase.google.com/v1/r/project/p/firestore/indexes?create_composite=Abc"
            )
        );
        assert!(!is_required("FailedPrecondition: the document was changed"));
        assert_eq!(create_link("no link here"), None);
    }
}
