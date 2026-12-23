//! A document draft: the fields as loaded, a copy being edited, and what differs between them.
//! Nothing here talks to a server; a draft becomes a write only when it is committed.

use crate::display::Home;
use ef_value::{Fields, Value};

/// One step from a value to a value inside it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Into a map, or from the document to a top-level field, by the literal field name.
    Field(String),
    /// Into an array, by position.
    Index(usize),
}

fn child<'a>(value: &'a Value, step: &Step) -> Option<&'a Value> {
    match (value, step) {
        (Value::Map(fields), Step::Field(name)) => fields.get(name),
        (Value::Array(items), Step::Index(index)) => items.get(*index),
        _ => None,
    }
}

fn child_mut<'a>(value: &'a mut Value, step: &Step) -> Option<&'a mut Value> {
    match (value, step) {
        (Value::Map(fields), Step::Field(name)) => fields.get_mut(name),
        (Value::Array(items), Step::Index(index)) => items.get_mut(*index),
        _ => None,
    }
}

/// The value at `path`, if the document has one there.
#[must_use]
pub fn value_at<'a>(fields: &'a Fields, path: &[Step]) -> Option<&'a Value> {
    let (first, rest) = path.split_first()?;
    let Step::Field(name) = first else {
        return None;
    };
    let mut at = fields.get(name)?;
    for step in rest {
        at = child(at, step)?;
    }
    Some(at)
}

fn value_at_mut<'a>(fields: &'a mut Fields, path: &[Step]) -> Option<&'a mut Value> {
    let (Step::Field(name), rest) = path.split_first()? else {
        return None;
    };
    let mut at = fields.get_mut(name)?;
    for step in rest {
        at = child_mut(at, step)?;
    }
    Some(at)
}

/// Replace the value at `path`. Returns whether there was a value there to replace: this never
/// creates a field, a map key or an array element.
pub fn replace_at(fields: &mut Fields, path: &[Step], value: Value) -> bool {
    match value_at_mut(fields, path) {
        Some(at) => {
            *at = value;
            true
        }
        None => false,
    }
}

/// Remove the field, map key or array element at `path`. Later elements of an array move up.
/// Returns whether there was something there.
pub fn remove_at(fields: &mut Fields, path: &[Step]) -> bool {
    let Some((last, parents)) = path.split_last() else {
        return false;
    };
    if parents.is_empty() {
        return matches!(last, Step::Field(name) if fields.remove(name).is_some());
    }
    match (value_at_mut(fields, parents), last) {
        (Some(Value::Map(inner)), Step::Field(name)) => inner.remove(name).is_some(),
        (Some(Value::Array(items)), Step::Index(index)) if *index < items.len() => {
            drop(items.remove(*index));
            true
        }
        _ => false,
    }
}

/// Why a value could not be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddError {
    /// A field or key needs a name.
    NoName,
    /// There is already a value under that name.
    Taken,
    /// The place to add to is not the document, a map or an array.
    NotAContainer,
    /// Firestore keeps the name for itself: see [`reserved_name`].
    Reserved,
}

/// Whether Firestore keeps `name` for itself. [P] Firestore, "Usage and limits": a field name
/// must not match `__.*__`. A name that only starts with two underscores is allowed.
#[must_use]
pub fn reserved_name(name: &str) -> bool {
    name.len() >= 4 && name.starts_with("__") && name.ends_with("__")
}

/// Read a document typed as its Firestore value (what the typed source shows): a `mapValue`
/// whose `fields` are the document's fields. The words of the error are for the person typing.
///
/// # Errors
/// The text is not JSON, is not a well-formed map value, or names a top-level field Firestore
/// does not allow.
pub fn from_source(text: &str) -> Result<Fields, String> {
    let fields = match ef_value::decode_str(text) {
        Ok(Value::Map(fields)) => fields,
        Ok(other) => {
            return Err(format!(
                "A document is a map of fields: the source must be a mapValue, not {}.",
                other.kind().name().to_lowercase()
            ));
        }
        Err(error) => return Err(format!("This is not a Firestore value: {error}.")),
    };
    // The walk over nested maps uses its own stack: no recursion.
    let mut stack: Vec<&Fields> = vec![&fields];
    while let Some(map) = stack.pop() {
        for (name, value) in map {
            if name.is_empty() {
                return Err("A field has an empty name.".to_owned());
            }
            if reserved_name(name) {
                return Err(format!(
                    "Firestore keeps names that start and end with __ for itself: {name}."
                ));
            }
            match value {
                Value::Map(inner) => stack.push(inner),
                Value::Array(items) => stack.extend(items.iter().filter_map(|item| match item {
                    Value::Map(inner) => Some(inner),
                    _ => None,
                })),
                _ => {}
            }
        }
    }
    Ok(fields)
}

/// Add a value: a top-level field when `parent` is empty, a key of the map at `parent`, or one
/// more element at the end of the array at `parent` (`name` is not used for an array). Never
/// replaces a value.
///
/// # Errors
/// See [`AddError`].
pub fn add_at(
    fields: &mut Fields,
    parent: &[Step],
    name: &str,
    value: Value,
) -> Result<(), AddError> {
    let into = if parent.is_empty() {
        fields
    } else {
        match value_at_mut(fields, parent) {
            Some(Value::Map(inner)) => inner,
            Some(Value::Array(items)) => {
                items.push(value);
                return Ok(());
            }
            _ => return Err(AddError::NotAContainer),
        }
    };
    if name.is_empty() {
        return Err(AddError::NoName);
    }
    if reserved_name(name) {
        return Err(AddError::Reserved);
    }
    if into.contains_key(name) {
        return Err(AddError::Taken);
    }
    drop(into.insert(name.to_owned(), value));
    Ok(())
}

/// One top-level field that differs between the loaded document and the draft.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    /// The literal field name.
    pub name: String,
    /// The loaded value; `None` if the draft adds the field.
    pub before: Option<Value>,
    /// The draft's value; `None` if the draft removes the field.
    pub after: Option<Value>,
}

/// Same type and same value. Unlike `==` on doubles, NaN matches NaN and 0.0 does not match
/// -0.0: a draft that was not touched must compare as unchanged, and a change of sign is one.
#[must_use]
pub fn same(a: &Value, b: &Value) -> bool {
    // Compared as wire text: JSON numbers compare -0.0 equal to 0.0, their text does not.
    let text = |value: &Value| ef_value::encode(value).to_string();
    let (a, b) = (text(a), text(b));
    a == b
}

/// The top-level fields that differ, in field-name order. A write of exactly these fields turns
/// the loaded document into the draft.
#[must_use]
pub fn changes(base: &Fields, draft: &Fields) -> Vec<Change> {
    let mut out = Vec::new();
    for (name, before) in base {
        match draft.get(name) {
            Some(after) if same(before, after) => {}
            after => out.push(Change {
                name: name.clone(),
                before: Some(before.clone()),
                after: after.cloned(),
            }),
        }
    }
    for (name, after) in draft {
        if !base.contains_key(name) {
            out.push(Change {
                name: name.clone(),
                before: None,
                after: Some(after.clone()),
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// One value a commit writes or removes, named by the literal map keys from the document down to
/// it. Firestore can address a key of a map this way, but not an element of an array: an array
/// that differs is written whole.
#[derive(Debug, Clone, PartialEq)]
pub struct FieldWrite {
    /// The keys from the document to the value: `["shipping", "city"]`.
    pub path: Vec<String>,
    /// The value to set; `None` removes what is there.
    pub value: Option<Value>,
}

/// The smallest set of writes that turns `base` into `draft`: where both hold a map the walk goes
/// into it, so one changed key is one write and its sibling keys are not sent. In path order.
/// The walk uses its own stack: no recursion.
#[must_use]
pub fn writes(base: &Fields, draft: &Fields) -> Vec<FieldWrite> {
    let mut out = Vec::new();
    let mut stack = vec![(Vec::<String>::new(), base, draft)];
    while let Some((prefix, base, draft)) = stack.pop() {
        let at = |name: &String| {
            let mut path = prefix.clone();
            path.push(name.clone());
            path
        };
        for (name, before) in base {
            match (before, draft.get(name)) {
                (_, Some(after)) if same(before, after) => {}
                (Value::Map(before), Some(Value::Map(after))) => {
                    stack.push((at(name), before, after));
                }
                (_, after) => out.push(FieldWrite {
                    path: at(name),
                    value: after.cloned(),
                }),
            }
        }
        for (name, after) in draft {
            if !base.contains_key(name) {
                out.push(FieldWrite {
                    path: at(name),
                    value: Some(after.clone()),
                });
            }
        }
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// The map a write's parent keys lead to. With `create`, a missing key or a value that is not a
/// map becomes an empty map on the way, as the server does for a set.
fn parent_mut<'a>(fields: &'a mut Fields, keys: &[String], create: bool) -> Option<&'a mut Fields> {
    let mut at = fields;
    for key in keys {
        if create {
            let slot = at
                .entry(key.clone())
                .or_insert_with(|| Value::Map(Fields::new()));
            if !matches!(slot, Value::Map(_)) {
                *slot = Value::Map(Fields::new());
            }
        }
        let Some(Value::Map(inner)) = at.get_mut(key) else {
            return None;
        };
        at = inner;
    }
    Some(at)
}

/// Do to `fields` what the server does with these writes. Used to carry a draft over to a newer
/// version of its document: `apply(newer, writes(base, draft))`.
pub fn apply(fields: &mut Fields, writes: &[FieldWrite]) {
    for write in writes {
        let Some((last, parents)) = write.path.split_last() else {
            continue;
        };
        let Some(into) = parent_mut(fields, parents, write.value.is_some()) else {
            continue;
        };
        match &write.value {
            Some(value) => drop(into.insert(last.clone(), value.clone())),
            None => drop(into.remove(last)),
        }
    }
}

/// One value inside a changed map or array that differs: where it is, and its typed text before
/// and after (`None` where it does not exist).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InnerChange {
    /// The place inside the field, such as `city` or `items[0].sku`.
    pub at: String,
    /// The type and text before.
    pub before: Option<String>,
    /// The type and text after.
    pub after: Option<String>,
}

/// Every value in `root` that has no children, with its place and its type and text. An empty map
/// or array is such a value. The walk uses its own stack: no recursion.
fn leaves(root: &Value) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let mut stack = vec![(String::new(), root)];
    while let Some((at, value)) = stack.pop() {
        match value {
            Value::Map(fields) if !fields.is_empty() => {
                for (name, inner) in fields {
                    let dot = if at.is_empty() { "" } else { "." };
                    let name = ef_value::segment_text(name);
                    stack.push((format!("{at}{dot}{name}"), inner));
                }
            }
            Value::Array(items) if !items.is_empty() => {
                for (index, inner) in items.iter().enumerate() {
                    stack.push((format!("{at}[{index}]"), inner));
                }
            }
            leaf => {
                let text = format!(
                    "{} {}",
                    leaf.kind().name(),
                    crate::display::value_text(leaf)
                );
                drop(out.insert(at, text));
            }
        }
    }
    out
}

/// What differs inside a changed field when either side is a map or an array, so a review can
/// show the one key that changed and not just "a map became a map". Empty for two plain values.
#[must_use]
pub fn inner_changes(change: &Change) -> Vec<InnerChange> {
    let composite = |value: &Option<Value>| matches!(value, Some(Value::Map(_) | Value::Array(_)));
    if !composite(&change.before) && !composite(&change.after) {
        return Vec::new();
    }
    let before = change.before.as_ref().map(leaves).unwrap_or_default();
    let after = change.after.as_ref().map(leaves).unwrap_or_default();
    let mut out = Vec::new();
    for (at, text) in &before {
        if after.get(at) != Some(text) {
            out.push(InnerChange {
                at: at.clone(),
                before: Some(text.clone()),
                after: after.get(at).cloned(),
            });
        }
    }
    for (at, text) in &after {
        if !before.contains_key(at) {
            out.push(InnerChange {
                at: at.clone(),
                before: None,
                after: Some(text.clone()),
            });
        }
    }
    out.sort_by(|a, b| a.at.cmp(&b.at));
    out
}

/// One place where a draft, or the server's newer version, differs from the version the draft
/// was made from. Values are shown as their type and text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Compared {
    /// The place, keys joined with dots: `shipping.city`.
    pub at: String,
    /// What was there in the version the draft was made from, if anything.
    pub base: Option<String>,
    /// What the draft does here: `None` nothing, `Some(None)` removes, `Some(Some(_))` sets.
    pub mine: Option<Option<String>>,
    /// What the newer version did here, the same way.
    pub theirs: Option<Option<String>>,
    /// Whether both changed this place, or one changed a map the other changed inside of.
    pub both: bool,
}

fn typed(value: &Value, home: Option<Home<'_>>) -> String {
    format!(
        "{} {}",
        value.kind().name(),
        crate::display::value_text_from(value, home)
    )
}

fn at_keys<'a>(fields: &'a Fields, keys: &[String]) -> Option<&'a Value> {
    let (first, rest) = keys.split_first()?;
    let mut at = fields.get(first)?;
    for key in rest {
        let Value::Map(inner) = at else {
            return None;
        };
        at = inner.get(key)?;
    }
    Some(at)
}

/// Whether one path is the other or leads into it.
fn overlaps(a: &[String], b: &[String]) -> bool {
    a.iter().zip(b).all(|(x, y)| x == y)
}

/// Line up what a draft changed with what a newer version of the document changed, both against
/// the version the draft was made from. In path order.
#[must_use]
pub fn compare(base: &Fields, draft: &Fields, newer: &Fields) -> Vec<Compared> {
    compare_from(base, draft, newer, None)
}

/// [`compare`] for a reader in `home`: a reference into another database names it.
#[must_use]
pub fn compare_from(
    base: &Fields,
    draft: &Fields,
    newer: &Fields,
    home: Option<Home<'_>>,
) -> Vec<Compared> {
    let mine = writes(base, draft);
    let theirs = writes(base, newer);
    let typed = |value: &Value| typed(value, home);
    let shown = |write: &FieldWrite| write.value.as_ref().map(typed);
    let row =
        |path: &[String], mine: Option<&FieldWrite>, theirs: Option<&FieldWrite>, both| Compared {
            at: path
                .iter()
                .map(|key| ef_value::segment_text(key))
                .collect::<Vec<_>>()
                .join("."),
            base: at_keys(base, path).map(typed),
            mine: mine.map(shown),
            theirs: theirs.map(shown),
            both,
        };
    let mut out = Vec::new();
    for write in &mine {
        let same_place = theirs.iter().find(|t| t.path == write.path);
        let both = theirs.iter().any(|t| overlaps(&t.path, &write.path));
        out.push(row(&write.path, Some(write), same_place, both));
    }
    for write in &theirs {
        if !mine.iter().any(|m| m.path == write.path) {
            let both = mine.iter().any(|m| overlaps(&m.path, &write.path));
            out.push(row(&write.path, None, Some(write), both));
        }
    }
    out.sort_by(|a, b| a.at.cmp(&b.at));
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]
    use super::*;

    fn doc() -> Fields {
        let mut inner = Fields::new();
        drop(inner.insert("city".into(), Value::String("Portland".into())));
        let mut fields = Fields::new();
        drop(fields.insert("total".into(), Value::Double(f64::NAN)));
        drop(fields.insert("zero".into(), Value::Double(0.0)));
        drop(fields.insert("shipping".into(), Value::Map(inner)));
        drop(fields.insert(
            "items".into(),
            Value::Array(vec![Value::Integer(1), Value::Integer(2)]),
        ));
        fields
    }

    #[test]
    fn values_are_found_and_replaced_only_where_they_exist() {
        let mut fields = doc();
        let city = [Step::Field("shipping".into()), Step::Field("city".into())];
        assert_eq!(
            value_at(&fields, &city),
            Some(&Value::String("Portland".into()))
        );
        assert!(replace_at(&mut fields, &city, Value::Null));
        assert_eq!(value_at(&fields, &city), Some(&Value::Null));
        let second = [Step::Field("items".into()), Step::Index(1)];
        assert!(replace_at(&mut fields, &second, Value::Boolean(true)));
        assert_eq!(value_at(&fields, &second), Some(&Value::Boolean(true)));
        for missing in [
            vec![Step::Field("nope".into())],
            vec![Step::Field("items".into()), Step::Index(2)],
            vec![Step::Field("shipping".into()), Step::Index(0)],
            vec![Step::Index(0)],
            vec![],
        ] {
            assert_eq!(value_at(&fields, &missing), None);
            assert!(
                !replace_at(&mut fields, &missing, Value::Null),
                "{missing:?}"
            );
        }
        assert_eq!(fields.len(), 4, "nothing was created");
    }

    #[test]
    fn an_untouched_draft_has_no_changes_even_with_nan() {
        assert_eq!(changes(&doc(), &doc()), Vec::new());
    }

    #[test]
    fn changes_name_the_top_level_field_and_tell_types_and_signs_apart() {
        let base = doc();
        let mut draft = doc();
        let city = [Step::Field("shipping".into()), Step::Field("city".into())];
        assert!(replace_at(&mut draft, &city, Value::String("Salem".into())));
        drop(draft.insert("zero".into(), Value::Double(-0.0)));
        drop(draft.remove("items"));
        drop(draft.insert("added".into(), Value::Integer(1)));
        let found = changes(&base, &draft);
        let names: Vec<&str> = found.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["added", "items", "shipping", "zero"]);
        assert_eq!(found[0].before, None);
        assert_eq!(found[1].after, None);
        // An integer 1 is not the double 1.0.
        let mut typed = doc();
        drop(typed.insert("zero".into(), Value::Integer(0)));
        assert_eq!(changes(&base, &typed).len(), 1);
    }

    #[test]
    fn a_changed_map_or_array_says_which_values_inside_changed() {
        let base = doc();
        let mut draft = doc();
        let city = [Step::Field("shipping".into()), Step::Field("city".into())];
        assert!(replace_at(&mut draft, &city, Value::String("Salem".into())));
        let first = [Step::Field("items".into()), Step::Index(0)];
        assert!(replace_at(&mut draft, &first, Value::Double(1.0)));
        let found = changes(&base, &draft);
        let inner: Vec<Vec<InnerChange>> = found.iter().map(inner_changes).collect();
        assert_eq!(
            inner,
            [
                vec![InnerChange {
                    at: "[0]".into(),
                    before: Some("Int64 1".into()),
                    after: Some("Double 1.0".into()),
                }],
                vec![InnerChange {
                    at: "city".into(),
                    before: Some("String Portland".into()),
                    after: Some("String Salem".into()),
                }],
            ]
        );
        // A plain value has nothing inside it; a removed map lists what goes with it.
        let plain = Change {
            name: "n".into(),
            before: Some(Value::Integer(1)),
            after: None,
        };
        assert_eq!(inner_changes(&plain), Vec::new());
        let gone = Change {
            name: "shipping".into(),
            before: base.get("shipping").cloned(),
            after: None,
        };
        assert_eq!(inner_changes(&gone).len(), 1);
        assert_eq!(inner_changes(&gone)[0].after, None);
    }

    fn write(path: &[&str], value: Option<Value>) -> FieldWrite {
        FieldWrite {
            path: path.iter().map(|s| (*s).to_owned()).collect(),
            value,
        }
    }

    #[test]
    fn a_changed_key_is_one_write_and_an_array_is_written_whole() {
        let base = doc();
        let mut draft = doc();
        let ship = [Step::Field("shipping".into())];
        assert_eq!(
            add_at(&mut draft, &ship, "zip", Value::String("97205".into())),
            Ok(())
        );
        assert_eq!(
            add_at(&mut draft, &ship, "zip", Value::Null),
            Err(AddError::Taken)
        );
        assert_eq!(
            add_at(&mut draft, &ship, "", Value::Null),
            Err(AddError::NoName)
        );
        let items = [Step::Field("items".into())];
        assert_eq!(add_at(&mut draft, &items, "", Value::Integer(3)), Ok(()));
        assert!(remove_at(
            &mut draft,
            &[Step::Field("items".into()), Step::Index(0)]
        ));
        assert!(!remove_at(
            &mut draft,
            &[Step::Field("items".into()), Step::Index(9)]
        ));
        assert!(remove_at(&mut draft, &[Step::Field("zero".into())]));
        assert_eq!(
            add_at(&mut draft, &[], "new", Value::Map(Fields::new())),
            Ok(())
        );
        assert_eq!(
            add_at(&mut draft, &[Step::Field("total".into())], "x", Value::Null),
            Err(AddError::NotAContainer)
        );
        let found = writes(&base, &draft);
        assert_eq!(
            found,
            [
                write(
                    &["items"],
                    Some(Value::Array(vec![Value::Integer(2), Value::Integer(3)]))
                ),
                write(&["new"], Some(Value::Map(Fields::new()))),
                write(&["shipping", "zip"], Some(Value::String("97205".into()))),
                write(&["zero"], None),
            ]
        );
        // Applying the writes to the base gives the draft, and so no further writes.
        let mut replayed = doc();
        apply(&mut replayed, &found);
        assert_eq!(writes(&replayed, &draft), Vec::new());
        assert_eq!(writes(&base, &base), Vec::new());
    }

    #[test]
    fn writes_carry_over_to_a_newer_version_without_touching_what_they_do_not_name() {
        let base = doc();
        let mut draft = doc();
        let city = [Step::Field("shipping".into()), Step::Field("city".into())];
        assert!(replace_at(&mut draft, &city, Value::String("Salem".into())));
        // Meanwhile someone else added a key beside it and removed a field.
        let mut newer = doc();
        let ship = [Step::Field("shipping".into())];
        assert_eq!(add_at(&mut newer, &ship, "zip", Value::Integer(1)), Ok(()));
        assert!(remove_at(&mut newer, &[Step::Field("zero".into())]));
        let mine = writes(&base, &draft);
        let mut carried = newer.clone();
        apply(&mut carried, &mine);
        assert_eq!(writes(&newer, &carried), mine);
        assert_eq!(value_at(&carried, &[Step::Field("zero".into())]), None);
        // A removal under a key that is gone creates nothing; a set under one recreates the map.
        let mut bare = Fields::new();
        apply(&mut bare, &[write(&["a", "b"], None)]);
        assert!(bare.is_empty());
        apply(&mut bare, &[write(&["a", "b"], Some(Value::Null))]);
        assert_eq!(
            value_at(&bare, &[Step::Field("a".into()), Step::Field("b".into())]),
            Some(&Value::Null)
        );
    }

    #[test]
    fn a_comparison_says_who_changed_what_and_where_both_did() {
        let base = doc();
        let mut draft = doc();
        let city = [Step::Field("shipping".into()), Step::Field("city".into())];
        assert!(replace_at(&mut draft, &city, Value::String("Salem".into())));
        assert!(replace_at(
            &mut draft,
            &[Step::Field("zero".into())],
            Value::Integer(1)
        ));
        let mut newer = doc();
        assert!(replace_at(&mut newer, &city, Value::String("Bend".into())));
        assert!(remove_at(&mut newer, &[Step::Field("items".into())]));
        let found = compare(&base, &draft, &newer);
        let brief: Vec<(&str, bool, bool, bool)> = found
            .iter()
            .map(|c| (c.at.as_str(), c.mine.is_some(), c.theirs.is_some(), c.both))
            .collect();
        assert_eq!(
            brief,
            [
                ("items", false, true, false),
                ("shipping.city", true, true, true),
                ("zero", true, false, false),
            ]
        );
        let city_row = found.iter().find(|c| c.at == "shipping.city").unwrap();
        assert_eq!(city_row.base.as_deref(), Some("String Portland"));
        assert_eq!(city_row.mine, Some(Some("String Salem".into())));
        let items_row = found.iter().find(|c| c.at == "items").unwrap();
        assert_eq!(items_row.theirs, Some(None), "they removed it");
        // One side replacing a map the other changed inside of is also a clash.
        let mut whole = doc();
        assert!(replace_at(
            &mut whole,
            &[Step::Field("shipping".into())],
            Value::Null
        ));
        let clashes = compare(&base, &draft, &whole)
            .iter()
            .filter(|c| c.both)
            .count();
        assert_eq!(clashes, 2);
    }

    #[test]
    fn a_name_wrapped_in_double_underscores_is_reserved_and_cannot_be_added() {
        for (name, reserved) in [
            ("__name__", true),
            ("____", true),
            ("__x__", true),
            ("__almost", false),
            ("almost__", false),
            ("___", false),
            ("_x_", false),
            ("", false),
        ] {
            assert_eq!(reserved_name(name), reserved, "{name}");
        }
        let mut fields = Fields::new();
        assert_eq!(
            add_at(&mut fields, &[], "__x__", Value::Null),
            Err(AddError::Reserved)
        );
        assert_eq!(add_at(&mut fields, &[], "__x", Value::Null), Ok(()));
    }

    #[test]
    fn typed_source_reads_back_to_the_same_fields_and_refuses_what_is_not_a_document() {
        let mut inner = Fields::new();
        drop(inner.insert("n".to_owned(), Value::Integer(1)));
        let mut fields = Fields::new();
        drop(fields.insert("a.b".to_owned(), Value::Map(inner)));
        drop(fields.insert("x".to_owned(), Value::Double(f64::NAN)));
        let text = ef_value::encode_pretty(&Value::Map(fields.clone()));
        let back = from_source(&text).unwrap();
        assert!(writes(&fields, &back).is_empty());

        assert!(
            from_source("{")
                .unwrap_err()
                .contains("not a Firestore value")
        );
        assert!(
            from_source(r#"{"stringValue":"x"}"#)
                .unwrap_err()
                .contains("mapValue")
        );
        let reserved =
            r#"{"mapValue":{"fields":{"a":{"mapValue":{"fields":{"__x__":{"nullValue":null}}}}}}}"#;
        assert!(from_source(reserved).unwrap_err().contains("__x__"));
        let unnamed = r#"{"mapValue":{"fields":{"":{"nullValue":null}}}}"#;
        assert!(from_source(unnamed).unwrap_err().contains("empty name"));
    }
}
