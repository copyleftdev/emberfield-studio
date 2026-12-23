//! What a user should know before running a query. Each note states a documented fact; the source
//! for every one is `docs/research/firestore-capabilities.md` unless marked otherwise.

use crate::{Filter, Note, Op, Projection, Query};
use ef_value::Value;

/// The most values in an `IN` or `ARRAY_CONTAINS_ANY` list on a Standard edition database.
/// [P] capabilities §1, "Query limits on Standard": "up to 30 values each".
const MAX_IN_VALUES: usize = 30;
/// The most values in a `NOT IN` list. [P] same section: "`not-in`: up to 10 values".
const MAX_NOT_IN_VALUES: usize = 10;
/// The most disjunctions once the filter is put in disjunctive normal form. [P] same section:
/// "OR queries: at most 30 disjunctions in disjunctive normal form".
const MAX_DISJUNCTIONS: u64 = 30;

fn note(notes: &mut Vec<Note>, code: &'static str, message: String) {
    if !notes
        .iter()
        .any(|existing| existing.code == code && existing.message == message)
    {
        notes.push(Note { code, message });
    }
}

/// What the leaves of a filter add up to.
#[derive(Default)]
struct Shape {
    not_in: bool,
    not_equal: bool,
    in_or_any: bool,
    or: bool,
    /// How many `!=` tests there are, and how many `ARRAY_CONTAINS`.
    not_equals: usize,
    contains: usize,
}

pub(crate) fn notes(query: &Query) -> Vec<Note> {
    let mut notes = Vec::new();
    if let Some(root) = &query.filter {
        let shape = leaves(&mut notes, root);
        if shape.not_in && (shape.not_equal || shape.in_or_any || shape.or) {
            note(
                &mut notes,
                "not-in-combined",
                "On a Standard edition database NOT IN cannot be combined with IN, ARRAY_CONTAINS_ANY, OR or !=.".to_owned(),
            );
        }
        // With OR the limits below hold for each branch, which this count does not follow: say
        // nothing sooner than say something wrong.
        if !shape.or && shape.not_equals > 1 {
            // [T] The emulator refuses it (2026-12-23): "only one '!=' filter is allowed".
            note(
                &mut notes,
                "two-not-equal",
                "Firestore accepts one != test in a query; this one has more and is expected to be refused.".to_owned(),
            );
        }
        if !shape.or && shape.contains > 1 {
            // [P] Firestore, "Query limitations": at most one array-contains clause per
            // disjunction.
            note(
                &mut notes,
                "two-array-contains",
                "Firestore accepts one ARRAY_CONTAINS test in a query; this one has more and is expected to be refused.".to_owned(),
            );
        }
        if disjunctions(root) > MAX_DISJUNCTIONS {
            note(
                &mut notes,
                "too-many-disjunctions",
                "On a Standard edition database a filter may expand to at most 30 OR branches; this one expands to more.".to_owned(),
            );
        }
    }
    for order in &query.order_by {
        if order.path.segments() != ["__name__"] {
            note(
                &mut notes,
                "order-excludes-missing",
                format!(
                    "Ordering by {} leaves out documents that do not have that field.",
                    order.path
                ),
            );
        }
    }
    if query.offset.is_some_and(|offset| offset > 0) {
        // Not in the capability survey: google/firestore/v1/query.proto documents `offset` as the
        // number of documents to skip, and Firestore's pricing page bills each skipped one as a read.
        note(
            &mut notes,
            "offset-billed",
            "Documents skipped by OFFSET are still read and billed.".to_owned(),
        );
    }
    if query.source.all_descendants {
        // Not in the capability survey beyond the COLLECTION_GROUP index scope it lists: Firestore's
        // index documentation requires a collection-group-scoped index for these queries.
        note(
            &mut notes,
            "collection-group-index",
            "A collection group query needs an index with collection group scope for each field it filters or orders by.".to_owned(),
        );
    }
    if query.limit.is_none() && !matches!(query.projection, Projection::Aggregates(_)) {
        note(
            &mut notes,
            "default-limit",
            "No LIMIT is written, so the app's default limit applies.".to_owned(),
        );
    }
    notes
}

/// Walk every leaf, adding the notes for each, and say what kinds of leaf there are.
fn leaves(notes: &mut Vec<Note>, root: &Filter) -> Shape {
    let mut shape = Shape::default();
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        match node {
            Filter::And(parts) => stack.extend(parts),
            Filter::Or(parts) => {
                shape.or = true;
                stack.extend(parts);
            }
            Filter::Unary { .. } => {}
            Filter::Field { path, op, value } => {
                let count = if let Value::Array(items) = value {
                    items.len()
                } else {
                    0
                };
                if matches!(op, Op::In | Op::NotIn | Op::ArrayContainsAny)
                    && matches!(value, Value::Array(items) if items.is_empty())
                {
                    // [T] The emulator refuses an empty list (2026-12-23).
                    note(
                        notes,
                        "empty-list",
                        format!(
                            "The list for {path} is empty; Firestore needs at least one value and is expected to refuse this."
                        ),
                    );
                }
                shape.not_equals += usize::from(*op == Op::Ne);
                shape.contains += usize::from(*op == Op::ArrayContains);
                match op {
                    Op::Ne | Op::NotIn => {
                        shape.not_equal |= *op == Op::Ne;
                        shape.not_in |= *op == Op::NotIn;
                        note(
                            notes,
                            "inequality-excludes-missing",
                            format!(
                                "The test on {path} leaves out documents that do not have that field."
                            ),
                        );
                        if *op == Op::NotIn && count > MAX_NOT_IN_VALUES {
                            note(
                                notes,
                                "not-in-values",
                                format!(
                                    "On a Standard edition database NOT IN takes at most 10 values; the list for {path} has {count}."
                                ),
                            );
                        }
                    }
                    Op::In | Op::ArrayContainsAny => {
                        shape.in_or_any = true;
                        if count > MAX_IN_VALUES {
                            note(
                                notes,
                                "in-values",
                                format!(
                                    "On a Standard edition database IN and ARRAY_CONTAINS_ANY take at most 30 values; the list for {path} has {count}."
                                ),
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    shape
}

enum Step<'a> {
    Visit(&'a Filter),
    Product(usize),
    Sum(usize),
}

/// How many OR branches the filter has in disjunctive normal form: a leaf is one (an `IN` or
/// `ARRAY_CONTAINS_ANY` is one per value), `OR` adds, `AND` multiplies. Saturating.
fn disjunctions(root: &Filter) -> u64 {
    let mut steps = vec![Step::Visit(root)];
    let mut counts: Vec<u64> = Vec::new();
    while let Some(step) = steps.pop() {
        match step {
            Step::Visit(Filter::And(parts)) => {
                steps.push(Step::Product(parts.len()));
                steps.extend(parts.iter().map(Step::Visit));
            }
            Step::Visit(Filter::Or(parts)) => {
                steps.push(Step::Sum(parts.len()));
                steps.extend(parts.iter().map(Step::Visit));
            }
            Step::Visit(Filter::Field {
                op: Op::In | Op::ArrayContainsAny,
                value: Value::Array(items),
                ..
            }) => {
                counts.push(u64::try_from(items.len()).unwrap_or(u64::MAX).max(1));
            }
            Step::Visit(_) => counts.push(1),
            Step::Product(parts) | Step::Sum(parts) => {
                let from = counts.len().saturating_sub(parts);
                let taken = counts.split_off(from);
                let total = if matches!(step, Step::Product(_)) {
                    taken
                        .iter()
                        .fold(1_u64, |total, count| total.saturating_mul(*count))
                } else {
                    taken
                        .iter()
                        .fold(0_u64, |total, count| total.saturating_add(*count))
                };
                counts.push(total);
            }
        }
    }
    counts.pop().unwrap_or(1)
}
