//! The text of a cell.
//!
//! Spec §06: missing, null, the empty string, `false`, `0`, an empty array and an empty map each
//! read differently, and no value is coerced on the way to the screen.

use ef_value::{Kind, Value};

/// What a grid cell holds for one document and one column.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cell<'a> {
    /// The document has no such field.
    Missing,
    /// The field's value.
    Present(&'a Value),
}

/// The text shown for a missing field.
pub const MISSING: &str = "— Missing";

/// The compact type label beside a value (spec §03, data type glyphs).
#[must_use]
pub const fn glyph(kind: Kind) -> &'static str {
    match kind {
        Kind::Null => "∅",
        Kind::Boolean => "T/F",
        Kind::Integer => "123",
        Kind::Double => "1.2",
        Kind::Timestamp => "◷",
        Kind::String => "Aa",
        Kind::Bytes => "0x",
        Kind::Reference => "→",
        Kind::GeoPoint => "⌖",
        Kind::Array => "[ ]",
        Kind::Map => "{ }",
        Kind::Vector => "⟨ ⟩",
        Kind::Opaque => "?",
    }
}

/// The one-line text of a cell.
#[must_use]
pub fn cell_text(cell: Cell<'_>) -> String {
    match cell {
        Cell::Missing => MISSING.to_owned(),
        Cell::Present(value) => value_text(value),
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// A double as text that reads back to the same bits, with the non-finite values spelled out.
#[must_use]
pub fn double_text(double: f64) -> String {
    if double.is_nan() {
        "NaN".to_owned()
    } else if double.is_infinite() {
        if double.is_sign_positive() {
            "Infinity".to_owned()
        } else {
            "-Infinity".to_owned()
        }
    } else {
        format!("{double:?}")
    }
}

/// The one-line text of a value. Strings are shown as they are, except the empty string, which is
/// shown as `""` so it cannot be mistaken for missing.
#[must_use]
pub fn value_text(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Boolean(b) => b.to_string(),
        Value::Integer(i) => i.to_string(),
        Value::Double(d) => double_text(*d),
        Value::Timestamp(stamp) => stamp.to_string(),
        Value::String(text) if text.is_empty() => "\"\"".to_owned(),
        Value::String(text) => text.clone(),
        Value::Bytes(bytes) => count(bytes.len(), "byte", "bytes"),
        Value::Reference(name) => reference_text(name).to_owned(),
        Value::GeoPoint(p) => format!("{}, {}", double_text(p.latitude), double_text(p.longitude)),
        Value::Array(items) => format!("[ ] {}", count(items.len(), "item", "items")),
        Value::Map(fields) => format!("{{ }} {}", count(fields.len(), "field", "fields")),
        Value::Vector(items) => format!("⟨ ⟩ {}", count(items.len(), "dimension", "dimensions")),
        Value::Opaque(opaque) => format!("Unsupported type ({})", opaque.tag),
    }
}

/// The document path inside a reference's resource name; the whole name if it has no such part.
#[must_use]
pub fn reference_text(name: &str) -> &str {
    name.split_once("/documents/")
        .map_or(name, |(_, path)| path)
}
