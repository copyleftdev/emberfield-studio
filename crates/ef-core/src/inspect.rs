//! The inspector's field tree as flat rows, so the view is a list and the walk has no recursion.

use crate::display::value_text;
use crate::draft::Step;
use ef_value::{Fields, Kind, Value};
use std::collections::BTreeSet;

/// One row of the field tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldRow {
    /// A key unique to this row's position, stable while the document is: use it for expansion.
    pub key: String,
    /// Nesting below the document: 0 for a top-level field.
    pub depth: usize,
    /// The field name exactly as stored, or `[index]` for an array element.
    pub label: String,
    /// The value's type.
    pub kind: Kind,
    /// The value's one-line text.
    pub text: String,
    /// Where the value sits in the document, for reading or replacing it.
    pub path: Vec<Step>,
    /// Whether the row has children to show.
    pub expandable: bool,
    /// Whether its children follow.
    pub expanded: bool,
}

enum Children<'a> {
    Map(std::collections::btree_map::Iter<'a, String, Value>),
    Array(core::iter::Enumerate<core::slice::Iter<'a, Value>>),
}

/// A position key: each segment is length-prefixed, so no two positions share a key whatever
/// characters the field names hold.
fn child_key(parent: &str, segment: &str) -> String {
    format!("{parent}{}:{segment}", segment.len())
}

fn children(value: &Value) -> Option<Children<'_>> {
    match value {
        Value::Map(fields) if !fields.is_empty() => Some(Children::Map(fields.iter())),
        Value::Array(items) if !items.is_empty() => Some(Children::Array(items.iter().enumerate())),
        _ => None,
    }
}

/// The keys of every map and array in `fields`, at any depth: what "Expand all" opens.
/// Firestore nests at most 20 levels [P], so the loop is bounded by that and stops sooner once
/// a pass finds nothing new.
#[must_use]
pub fn container_keys(fields: &Fields) -> BTreeSet<String> {
    let mut open = BTreeSet::new();
    for _level in 0..20 {
        let found: BTreeSet<String> = rows(fields, &open)
            .into_iter()
            .filter(|row| row.expandable)
            .map(|row| row.key)
            .collect();
        if found.len() == open.len() {
            break;
        }
        open = found;
    }
    open
}

/// The rows to show for `fields`, descending into the rows whose keys are in `expanded`.
#[must_use]
pub fn rows(fields: &Fields, expanded: &BTreeSet<String>) -> Vec<FieldRow> {
    let mut out = Vec::new();
    let mut stack: Vec<(Children<'_>, String, Vec<Step>)> =
        vec![(Children::Map(fields.iter()), String::new(), Vec::new())];
    while let Some((iter, prefix, parent)) = stack.last_mut() {
        let next = match iter {
            Children::Map(fields) => fields
                .next()
                .map(|(name, value)| (name.clone(), Step::Field(name.clone()), value)),
            Children::Array(items) => items
                .next()
                .map(|(index, value)| (format!("[{index}]"), Step::Index(index), value)),
        };
        let Some((label, step, value)) = next else {
            let _done = stack.pop();
            continue;
        };
        let key = child_key(prefix, &label);
        let mut path = parent.clone();
        path.push(step);
        let inner = children(value);
        let open = inner.is_some() && expanded.contains(&key);
        out.push(FieldRow {
            key: key.clone(),
            depth: stack.len() - 1,
            label,
            kind: value.kind(),
            text: value_text(value),
            path: path.clone(),
            expandable: inner.is_some(),
            expanded: open,
        });
        if let (true, Some(inner)) = (open, inner) {
            stack.push((inner, key, path));
        }
    }
    out
}
