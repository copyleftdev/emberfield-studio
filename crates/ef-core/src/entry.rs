//! Reading a typed value from the text a person typed in the editor, and the text to start
//! editing a value from. Every Firestore type this build knows can be entered.

use crate::display::double_text;
use ef_value::{Fields, GeoPoint, Value};

/// The types the editor offers, by the names used across the app.
pub const TYPES: [&str; 12] = [
    "string",
    "int64",
    "double",
    "boolean",
    "null",
    "timestamp",
    "bytes",
    "reference",
    "geopoint",
    "vector",
    "map",
    "array",
];

/// What to type for a type, shown under the value box.
#[must_use]
pub fn hint(kind: &str) -> &'static str {
    match kind {
        "double" => "A number, or NaN, Infinity, -Infinity.",
        "timestamp" => "Like 2026-12-21T16:04:11.482Z.",
        "bytes" => "Base64 with padding.",
        "reference" => {
            "A document path in this database, like orders/ord_1. For another database, the \
             whole name: projects/…/databases/…/documents/orders/ord_1."
        }
        "geopoint" => "Latitude, longitude in degrees, like 45.52, -122.68.",
        "vector" => "Numbers separated by commas.",
        "map" => "Starts empty. Add keys to it afterwards.",
        "array" => "Starts empty. Add elements to it afterwards.",
        "null" => "Null has no value to type.",
        _ => "",
    }
}

/// Whether a type takes no text.
#[must_use]
pub fn no_text(kind: &str) -> bool {
    matches!(kind, "null" | "map" | "array")
}

fn double(text: &str) -> Option<f64> {
    match text {
        "NaN" => Some(f64::NAN),
        "Infinity" => Some(f64::INFINITY),
        "-Infinity" => Some(f64::NEG_INFINITY),
        other => other.parse::<f64>().ok().filter(|n| n.is_finite()),
    }
}

fn reference(text: &str, root: &str) -> Result<Value, String> {
    // A whole resource name is how a reference into another database or project is written.
    let elsewhere = crate::display::reference_parts(text.trim());
    let (root, path) = match elsewhere {
        Some(parts) if !parts.project.is_empty() && !parts.database.is_empty() => {
            let root = text.trim().strip_suffix(parts.path).unwrap_or(root);
            (root.trim_end_matches('/'), parts.path)
        }
        _ => (root, text),
    };
    let path = path.trim_matches('/');
    let segments = path.split('/').count();
    if path.is_empty() || !segments.is_multiple_of(2) || path.split('/').any(str::is_empty) {
        return Err(
            "A reference is a document path: collection/document, with an even number of parts. \
             For another database, write projects/…/databases/…/documents/ before it."
                .to_owned(),
        );
    }
    Ok(Value::Reference(format!("{root}/{path}")))
}

fn geo_point(text: &str) -> Result<Value, String> {
    let wrong = || "A geopoint is latitude, longitude: −90 to 90, then −180 to 180.".to_owned();
    let (lat, lng) = text.split_once(',').ok_or_else(wrong)?;
    let latitude = double(lat.trim()).filter(|n| (-90.0..=90.0).contains(n));
    let longitude = double(lng.trim()).filter(|n| (-180.0..=180.0).contains(n));
    match (latitude, longitude) {
        (Some(latitude), Some(longitude)) => Ok(Value::GeoPoint(GeoPoint {
            latitude,
            longitude,
        })),
        _ => Err(wrong()),
    }
}

fn bytes(text: &str) -> Result<Value, String> {
    let wrong = || "Bytes are written as base64 with padding, like aGVsbG8=.".to_owned();
    // Only the base64 alphabet goes into the wire text below, so it cannot break out of it.
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '=');
    if !text.chars().all(plain) {
        return Err(wrong());
    }
    ef_value::decode_str(&format!("{{\"bytesValue\":\"{text}\"}}")).map_err(|_| wrong())
}

fn vector(text: &str) -> Result<Value, String> {
    // With or without the square brackets a vector is usually written in.
    let text = text.trim();
    let inside = text
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
        .unwrap_or(text);
    let items: Option<Vec<f64>> = inside.split(',').map(|item| double(item.trim())).collect();
    match items {
        Some(items) if !inside.trim().is_empty() => Ok(Value::Vector(items)),
        _ => Err("A vector is numbers separated by commas, like 0.1, 0.25, -3.".to_owned()),
    }
}

/// Read `text` as a value of type `kind`, or say why it is not one. `root` is the resource name
/// that document paths of this database hang under, for references.
///
/// # Errors
/// The text is not a value of that type; the message says what one looks like.
pub fn parse(kind: &str, text: &str, root: &str) -> Result<Value, String> {
    let trimmed = text.trim();
    match kind {
        // A string is kept exactly as typed, spaces included.
        "string" => Ok(Value::String(text.to_owned())),
        "double" => double(trimmed)
            .map(Value::Double)
            .ok_or_else(|| "A double is a number, or NaN, Infinity or -Infinity.".to_owned()),
        "bytes" => bytes(trimmed),
        "reference" => reference(trimmed, root),
        "geopoint" => geo_point(trimmed),
        "vector" => vector(trimmed),
        "map" => Ok(Value::Map(Fields::new())),
        "array" => Ok(Value::Array(Vec::new())),
        "int64" => trimmed
            .parse::<i64>()
            .map(Value::Integer)
            .map_err(|_| "An int64 is a whole number between −2⁶³ and 2⁶³−1.".to_owned()),
        "boolean" => match trimmed {
            "true" => Ok(Value::Boolean(true)),
            "false" => Ok(Value::Boolean(false)),
            _ => Err("A boolean is true or false.".to_owned()),
        },
        "null" => Ok(Value::Null),
        "timestamp" => ef_value::Timestamp::parse(trimmed)
            .map(Value::Timestamp)
            .map_err(|_| "A timestamp is written like 2026-12-21T16:04:11.482Z.".to_owned()),
        _ => Err("Choose a type.".to_owned()),
    }
}

/// The type and text to start editing a value from. `None` for a map or array, which are edited
/// through their children, and for a value of a kind this build does not know.
#[must_use]
pub fn editable(value: &Value, root: &str) -> Option<(&'static str, String)> {
    Some(match value {
        Value::String(text) => ("string", text.clone()),
        Value::Integer(number) => ("int64", number.to_string()),
        Value::Double(number) => ("double", double_text(*number)),
        Value::Boolean(flag) => ("boolean", flag.to_string()),
        Value::Null => ("null", String::new()),
        Value::Timestamp(stamp) => ("timestamp", stamp.to_string()),
        Value::Bytes(_) => {
            let wire = ef_value::encode(value);
            let text = wire.get("bytesValue").and_then(|b| b.as_str());
            ("bytes", text.unwrap_or_default().to_owned())
        }
        Value::Reference(name) => {
            let path = name
                .strip_prefix(root)
                .map_or(name.as_str(), |rest| rest.trim_start_matches('/'));
            ("reference", path.to_owned())
        }
        Value::GeoPoint(point) => (
            "geopoint",
            format!(
                "{}, {}",
                double_text(point.latitude),
                double_text(point.longitude)
            ),
        ),
        Value::Vector(items) => {
            let parts: Vec<String> = items.iter().map(|item| double_text(*item)).collect();
            ("vector", parts.join(", "))
        }
        Value::Map(_) | Value::Array(_) | Value::Opaque(_) => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::{editable, parse};
    use ef_value::Value;

    const ROOT: &str = "projects/p/databases/(default)/documents";

    #[test]
    fn every_enterable_value_reads_back_as_the_text_it_is_edited_from() {
        let cases = [
            ("string", "  two words  "),
            ("int64", "-9223372036854775808"),
            ("double", "0.1"),
            ("double", "-0.0"),
            ("double", "NaN"),
            ("double", "-Infinity"),
            ("boolean", "false"),
            ("null", ""),
            ("timestamp", "2026-12-21T16:04:11.482Z"),
            ("bytes", "aGVsbG8="),
            ("reference", "orders/ord_1/lines/a"),
            ("geopoint", "45.52, -122.68"),
            ("vector", "0.1, 0.25, -3.0"),
        ];
        for (kind, text) in cases {
            let value = parse(kind, text, ROOT).unwrap_or_else(|e| panic!("{kind} {text}: {e}"));
            assert_eq!(value.kind().name().to_lowercase(), kind, "{text}");
            assert_eq!(
                editable(&value, ROOT),
                Some((kind, text.to_owned())),
                "{kind}"
            );
        }
        assert_eq!(
            parse("reference", "/orders/ord_1", ROOT),
            Ok(Value::Reference(format!("{ROOT}/orders/ord_1")))
        );
        // Another database or project is written with the whole name and kept as written.
        let other = "projects/elsewhere/databases/archive/documents/orders/ord_1";
        assert_eq!(
            parse("reference", other, ROOT),
            Ok(Value::Reference(other.to_owned()))
        );
        assert!(parse("reference", "projects/p/databases/d/documents/orders", ROOT).is_err());
        for kind in ["map", "array"] {
            let empty = parse(kind, "ignored", ROOT).unwrap();
            assert_eq!(editable(&empty, ROOT), None);
        }
    }

    #[test]
    fn text_that_is_not_a_value_of_the_type_is_refused_with_what_one_looks_like() {
        let wrong = [
            ("int64", "9223372036854775808"),
            ("int64", "1.0"),
            ("double", "abc"),
            ("double", "inf"),
            ("boolean", "True"),
            ("timestamp", "yesterday"),
            ("bytes", "not base64!"),
            ("bytes", "aGVsbG8"),
            ("bytes", "\"}"),
            ("reference", "orders"),
            ("reference", "orders//x"),
            ("geopoint", "91, 0"),
            ("geopoint", "45"),
            ("vector", ""),
            ("vector", "1, two"),
            ("decimal", "1"),
        ];
        for (kind, text) in wrong {
            assert!(
                parse(kind, text, ROOT).is_err(),
                "{kind} {text:?} was taken"
            );
        }
    }
}
