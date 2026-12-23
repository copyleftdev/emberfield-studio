//! A string that is another document's ID: which collection a field's name says it points into.
//!
//! Name matching and nothing else. A field points at a collection when the field's words, an
//! `id` ending dropped, end with the collection's words, plural and singular alike
//! (`customerId` and `customers`); the longest such collection wins.
//!
//! Measured on 284 field names of a public API this rule was not written from
//! (`experiments/jev/02-id-targets`, `rule_no_tail.py`): it found 101 of 142 ID fields and
//! named a wrong collection 7 times. So the answer is a guess, and the screen says so.
//!
//! It does not take a field that is only the tail of a collection's name (`meter`,
//! `billingMeters`). That found 4 more of the 142, and in a real database it linked every
//! field called `name` to a collection called `edge_names`.

use crate::draft::Step;

/// The most words a name is cut into; the rest of a longer name is left out.
const MAX_WORDS: usize = 16;

/// The collection among `collections` that a string field called `field` holds an ID of.
///
/// `field` is the field's own name, not its path. A collection whose name has no letters or
/// digits is never the answer.
#[must_use]
pub fn target<'a>(field: &str, collections: &'a [String]) -> Option<&'a str> {
    let mut name = words(field);
    while name
        .last()
        .is_some_and(|word| word == "id" || word == "ids")
    {
        let _dropped = name.pop();
    }
    if name.is_empty() {
        return None;
    }
    let named: Vec<(&str, Vec<String>)> = collections
        .iter()
        .map(|collection| (collection.as_str(), words(collection)))
        .filter(|(_, parts)| !parts.is_empty())
        .collect();
    let longest = named
        .iter()
        .filter(|(_, parts)| name.ends_with(parts))
        .max_by_key(|(_, parts)| parts.len());
    longest.map(|(collection, _)| *collection)
}

/// The field name that decides where the string at `path` points: the nearest field above it,
/// with only array positions between. So each element of `customerIds` is judged by that name.
#[must_use]
pub fn naming_field(path: &[Step]) -> Option<&str> {
    path.iter().rev().find_map(|step| match step {
        Step::Field(name) => Some(Some(name.as_str())),
        Step::Index(_) => None,
    })?
}

/// Whether `value` can be a document ID: not empty, no slash, and not `.` or `..`.
#[must_use]
pub fn can_be_id(value: &str) -> bool {
    !value.is_empty() && !value.contains('/') && value != "." && value != ".."
}

/// A name cut into lower-case words at camelCase humps and at anything that is not a letter or
/// digit, each word made singular.
fn words(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut word = String::new();
    let mut after_lower = false;
    for ch in text.chars() {
        let hump = ch.is_uppercase() && after_lower;
        if (hump || !ch.is_alphanumeric()) && !word.is_empty() {
            out.push(singular(std::mem::take(&mut word)));
        }
        if ch.is_alphanumeric() {
            word.extend(ch.to_lowercase());
        }
        after_lower = ch.is_lowercase() || ch.is_numeric();
        if out.len() >= MAX_WORDS {
            return out;
        }
    }
    if !word.is_empty() {
        out.push(singular(word));
    }
    out
}

/// A word without its plural `s`, when it is long enough for the `s` to be one.
fn singular(mut word: String) -> String {
    if word.chars().count() > 3 && word.ends_with('s') {
        let _s = word.pop();
    }
    word
}
