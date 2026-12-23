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

/// The most characters of one string put on screen. A bound, not a tuned value: far more than a
/// cell or an inspector row can show, and small enough that a 1 MiB string costs nothing to draw.
/// The typed source and the editor hold the whole value.
pub const SHOWN_CHARS: usize = 2_000;

/// What stands for a character that would be invisible or would reorder the text around it, or
/// `None` for a character shown as it is. [P] Unicode: C0 controls have pictures at U+2400 and
/// up, and DEL at U+2421; the C1 controls, the bidirectional embeddings, overrides and isolates
/// (U+202A to U+202E, U+2066 to U+2069, UAX #9) and the zero-width space, word joiner and
/// byte-order mark draw nothing. The zero-width joiners and the left-to-right and right-to-left
/// marks are left alone: emoji and right-to-left text need them.
fn stand_in(c: char) -> Option<String> {
    let code = u32::from(c);
    match code {
        0x00..=0x1F => char::from_u32(0x2400 + code).map(String::from),
        0x7F => Some("\u{2421}".to_owned()),
        0x80..=0x9F | 0x202A..=0x202E | 0x2066..=0x2069 | 0x200B | 0x2060 | 0xFEFF => {
            Some(format!("⟦U+{code:04X}⟧"))
        }
        _ => None,
    }
}

/// The picture of white space at the start or end of a text, where it cannot be seen.
fn edge_space(c: char) -> String {
    if c == ' ' {
        "␣".to_owned()
    } else {
        stand_in(c).unwrap_or_else(|| format!("⟦U+{:04X}⟧", u32::from(c)))
    }
}

/// `text` as it is put on screen: at most `limit` characters, with a stand-in for each character
/// that would be invisible (controls, white space at either end) or would reorder what follows
/// (direction overrides). A text cut short ends with how long it is.
#[must_use]
pub fn shown(text: &str, limit: usize) -> String {
    let lead = text.len() - text.trim_start().len();
    let tail = text.trim_end().len();
    let mut out = String::new();
    for (taken, (at, c)) in text.char_indices().enumerate() {
        if taken == limit {
            let total = text.chars().count();
            out.push_str(&format!("… ({total} characters)"));
            return out;
        }
        if c.is_whitespace() && (at < lead || at >= tail) {
            out.push_str(&edge_space(c));
        } else if let Some(picture) = stand_in(c) {
            out.push_str(&picture);
        } else {
            out.push(c);
        }
    }
    out
}

/// A field name, document ID or collection ID as it is put on screen: see [`shown`].
#[must_use]
pub fn name_shown(name: &str) -> String {
    shown(name, SHOWN_CHARS)
}

/// A reference's resource name, taken apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReferenceParts<'a> {
    /// The project the document is in.
    pub project: &'a str,
    /// The database the document is in.
    pub database: &'a str,
    /// The document's path below that database's root.
    pub path: &'a str,
}

/// The parts of `projects/{project}/databases/{database}/documents/{path}`, or `None` for a
/// name of another shape.
#[must_use]
pub fn reference_parts(name: &str) -> Option<ReferenceParts<'_>> {
    let rest = name.strip_prefix("projects/")?;
    let (project, rest) = rest.split_once("/databases/")?;
    let (database, path) = rest.split_once("/documents/")?;
    Some(ReferenceParts {
        project,
        database,
        path,
    })
}

/// Where a reference points when it is not the database in use: `None` for a reference into
/// `project` and `database`, else words naming the other database, and the project if that
/// differs too. A name that cannot be read is treated as elsewhere.
#[must_use]
pub fn reference_elsewhere(name: &str, project: &str, database: &str) -> Option<String> {
    let Some(parts) = reference_parts(name) else {
        return Some("unreadable reference".to_owned());
    };
    if parts.project != project {
        Some(format!(
            "project {}, database {}",
            parts.project, parts.database
        ))
    } else if parts.database != database {
        Some(format!("database {}", parts.database))
    } else {
        None
    }
}

/// The one-line text of a value. Strings are shown through [`shown`], except the empty string,
/// which is shown as `""` so it cannot be mistaken for missing.
#[must_use]
pub fn value_text(value: &Value) -> String {
    match value {
        Value::Null => "null".to_owned(),
        Value::Boolean(b) => b.to_string(),
        Value::Integer(i) => i.to_string(),
        Value::Double(d) => double_text(*d),
        Value::Timestamp(stamp) => stamp.to_string(),
        Value::String(text) if text.is_empty() => "\"\"".to_owned(),
        Value::String(text) => shown(text, SHOWN_CHARS),
        Value::Bytes(bytes) => count(bytes.len(), "byte", "bytes"),
        Value::Reference(name) => reference_text(name).to_owned(),
        Value::GeoPoint(p) => format!("{}, {}", double_text(p.latitude), double_text(p.longitude)),
        Value::Array(items) => format!("[ ] {}", count(items.len(), "item", "items")),
        Value::Map(fields) => format!("{{ }} {}", count(fields.len(), "field", "fields")),
        Value::Vector(items) => format!("⟨ ⟩ {}", count(items.len(), "dimension", "dimensions")),
        Value::Opaque(opaque) => format!("Unsupported type ({})", opaque.tag),
    }
}

/// The database a screen belongs to: what a reference is "here" or "elsewhere" against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Home<'a> {
    /// The project ID.
    pub project: &'a str,
    /// The database ID.
    pub database: &'a str,
}

/// [`value_text`] for a reader in `home`: a reference into another database or project says
/// so, so that two references with the same path and different databases do not read alike.
#[must_use]
pub fn value_text_from(value: &Value, home: Option<Home<'_>>) -> String {
    if let (Value::Reference(name), Some(home)) = (value, home)
        && let Some(place) = reference_elsewhere(name, home.project, home.database)
    {
        return format!("{} ({place})", reference_text(name));
    }
    value_text(value)
}

/// The document path inside a reference's resource name; the whole name if it has no such part.
#[must_use]
pub fn reference_text(name: &str) -> &str {
    name.split_once("/documents/")
        .map_or(name, |(_, path)| path)
}
