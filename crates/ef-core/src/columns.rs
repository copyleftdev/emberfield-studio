//! The grid's columns.
//!
//! Firestore has no schema, so columns are the top-level field names observed in the documents
//! loaded so far (spec §06). Each carries how many of those documents have it and with which types,
//! so the header can say "sampled" and mean it.

use ef_value::{Fields, Kind};
use std::collections::{BTreeMap, BTreeSet};

/// One observed top-level field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Column {
    /// The literal field name.
    pub name: String,
    /// How many of the sampled documents have the field.
    pub present: usize,
    /// The types seen for it, in type order.
    pub kinds: Vec<Kind>,
}

/// The columns observed across `documents`, most common first, then by name. The order is stable
/// for a given sample, so columns do not move unless the sample changes.
#[must_use]
pub fn sample<'a>(documents: impl IntoIterator<Item = &'a Fields>) -> Vec<Column> {
    let mut seen: BTreeMap<&str, (usize, BTreeSet<Kind>)> = BTreeMap::new();
    for fields in documents {
        for (name, value) in fields {
            let entry = seen.entry(name.as_str()).or_default();
            entry.0 += 1;
            let _new = entry.1.insert(value.kind());
        }
    }
    let mut columns: Vec<Column> = seen
        .into_iter()
        .map(|(name, (present, kinds))| Column {
            name: name.to_owned(),
            present,
            kinds: kinds.into_iter().collect(),
        })
        .collect();
    columns.sort_by(|a, b| b.present.cmp(&a.present).then_with(|| a.name.cmp(&b.name)));
    columns
}
