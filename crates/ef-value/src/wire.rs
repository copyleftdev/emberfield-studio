//! The `google.firestore.v1.Value` JSON form: `{"integerValue": "42"}`, `{"mapValue": {...}}`.
//!
//! This is the lossless text the source editor shows. Decoding accepts what the REST API emits,
//! including proto3's omission of default fields (`{"arrayValue": {}}` is an empty array). A tag
//! this build does not know becomes [`Value::Opaque`] and encodes back unchanged. Both directions use
//! an explicit stack, bounded by [`MAX_DEPTH`].

use crate::{Fields, GeoPoint, MAX_DEPTH, Opaque, Timestamp, Value};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use core::fmt;
use serde_json::{Map, Number, Value as Json};

/// The wire stack may be one deeper than [`MAX_DEPTH`]: a vector is a map holding an array.
const MAX_FRAMES: usize = MAX_DEPTH + 1;

/// Why a wire value was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WireError {
    /// The text is not JSON.
    Json(String),
    /// A value must be an object with exactly one type tag.
    NotOneTag,
    /// The content under `tag` has the wrong shape; the string says what was expected.
    Shape {
        /// The type tag.
        tag: &'static str,
        /// What the content should have been.
        expected: &'static str,
    },
    /// Maps and arrays nest deeper than Firestore allows.
    TooDeep,
    /// A double that JSON cannot carry reached the encoder inside an opaque value.
    Internal,
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Json(message) => write!(f, "not JSON: {message}"),
            Self::NotOneTag => f.write_str("a value is an object with exactly one type tag"),
            Self::Shape { tag, expected } => write!(f, "{tag}: expected {expected}"),
            Self::TooDeep => write!(f, "maps and arrays nest deeper than {MAX_DEPTH} levels"),
            Self::Internal => f.write_str("internal encoder state"),
        }
    }
}

impl core::error::Error for WireError {}

const fn shape(tag: &'static str, expected: &'static str) -> WireError {
    WireError::Shape { tag, expected }
}

/// Decode one value from JSON text.
///
/// # Errors
/// The text is not JSON, or not a well-formed value.
pub fn decode_str(text: &str) -> Result<Value, WireError> {
    let json: Json = serde_json::from_str(text).map_err(|e| WireError::Json(e.to_string()))?;
    decode(json)
}

/// Decode a document's `fields` object: field name to wire value.
///
/// # Errors
/// A field is not a well-formed value.
pub fn decode_fields(fields: Map<String, Json>) -> Result<Fields, WireError> {
    let mut wrapper = Map::new();
    drop(wrapper.insert("fields".to_owned(), Json::Object(fields)));
    let mut tagged = Map::new();
    drop(tagged.insert("mapValue".to_owned(), Json::Object(wrapper)));
    match decode(Json::Object(tagged))? {
        Value::Map(fields) => Ok(fields),
        // A document whose fields happen to spell a vector is still a document.
        Value::Vector(items) => Ok(vector_fields(&items)),
        _ => Err(WireError::Internal),
    }
}

/// Encode a document's fields as its `fields` object.
#[must_use]
pub fn encode_fields(fields: &Fields) -> Map<String, Json> {
    let mut out = Map::new();
    for (name, value) in fields {
        drop(out.insert(name.clone(), encode(value)));
    }
    out
}

/// Encode a value as indented JSON text.
#[must_use]
pub fn encode_pretty(value: &Value) -> String {
    serde_json::to_string_pretty(&encode(value)).unwrap_or_default()
}

// ---- decode ----

enum Node {
    Leaf(Value),
    Array(Vec<Json>),
    Map(Map<String, Json>),
}

enum DecodeFrame {
    Array {
        rest: std::vec::IntoIter<Json>,
        out: Vec<Value>,
    },
    Map {
        rest: serde_json::map::IntoIter,
        key: Option<String>,
        out: Fields,
    },
}

/// Decode one value from parsed JSON.
///
/// # Errors
/// The JSON is not a well-formed value.
pub fn decode(root: Json) -> Result<Value, WireError> {
    let mut stack: Vec<DecodeFrame> = Vec::new();
    let mut ready = open(root, &mut stack)?;
    loop {
        if let Some(value) = ready.take() {
            match stack.last_mut() {
                None => return Ok(value),
                Some(DecodeFrame::Array { out, .. }) => out.push(value),
                Some(DecodeFrame::Map { key, out, .. }) => {
                    let name = key.take().ok_or(WireError::Internal)?;
                    drop(out.insert(name, value));
                }
            }
        }
        let next = match stack.last_mut().ok_or(WireError::Internal)? {
            DecodeFrame::Array { rest, .. } => rest.next(),
            DecodeFrame::Map { rest, key, .. } => rest.next().map(|(name, child)| {
                *key = Some(name);
                child
            }),
        };
        ready = match next {
            Some(child) => open(child, &mut stack)?,
            None => Some(close(stack.pop().ok_or(WireError::Internal)?)),
        };
    }
}

/// Start one value: a leaf is returned, a container is pushed and `None` returned.
fn open(json: Json, stack: &mut Vec<DecodeFrame>) -> Result<Option<Value>, WireError> {
    let frame = match classify(json)? {
        Node::Leaf(value) => return Ok(Some(value)),
        Node::Array(items) => DecodeFrame::Array {
            rest: items.into_iter(),
            out: Vec::new(),
        },
        Node::Map(fields) => DecodeFrame::Map {
            rest: fields.into_iter(),
            key: None,
            out: Fields::new(),
        },
    };
    if stack.len() >= MAX_FRAMES {
        return Err(WireError::TooDeep);
    }
    stack.push(frame);
    Ok(None)
}

fn close(frame: DecodeFrame) -> Value {
    match frame {
        DecodeFrame::Array { out, .. } => Value::Array(out),
        DecodeFrame::Map { out, .. } => map_or_vector(out),
    }
}

const VECTOR_TYPE_KEY: &str = "__type__";
const VECTOR_TYPE: &str = "__vector__";
const VECTOR_VALUE_KEY: &str = "value";

/// A map value from its fields: [`Value::Vector`] if they spell a vector, else [`Value::Map`].
#[must_use]
pub fn map_or_vector(fields: Fields) -> Value {
    as_vector(&fields).map_or(Value::Map(fields), Value::Vector)
}

/// A map `{__type__: "__vector__", value: [doubles]}` is a vector (the server SDKs' encoding).
fn as_vector(fields: &Fields) -> Option<Vec<f64>> {
    if fields.len() != 2 {
        return None;
    }
    let Some(Value::String(kind)) = fields.get(VECTOR_TYPE_KEY) else {
        return None;
    };
    let Some(Value::Array(items)) = fields.get(VECTOR_VALUE_KEY) else {
        return None;
    };
    if kind != VECTOR_TYPE {
        return None;
    }
    items
        .iter()
        .map(|item| {
            if let Value::Double(d) = item {
                Some(*d)
            } else {
                None
            }
        })
        .collect()
}

/// The map fields a vector has on the wire.
#[must_use]
pub fn vector_fields(items: &[f64]) -> Fields {
    let mut fields = Fields::new();
    drop(fields.insert(
        VECTOR_TYPE_KEY.to_owned(),
        Value::String(VECTOR_TYPE.to_owned()),
    ));
    let doubles = items.iter().copied().map(Value::Double).collect();
    drop(fields.insert(VECTOR_VALUE_KEY.to_owned(), Value::Array(doubles)));
    fields
}

fn classify(json: Json) -> Result<Node, WireError> {
    let Json::Object(object) = json else {
        return Err(WireError::NotOneTag);
    };
    let mut entries = object.into_iter();
    let (Some((tag, body)), None) = (entries.next(), entries.next()) else {
        return Err(WireError::NotOneTag);
    };
    match tag.as_str() {
        "arrayValue" => Ok(Node::Array(array_items(body)?)),
        "mapValue" => Ok(Node::Map(map_fields(body)?)),
        _ => leaf(tag, body).map(Node::Leaf),
    }
}

fn array_items(body: Json) -> Result<Vec<Json>, WireError> {
    let expected = shape("arrayValue", "an object with an optional `values` array");
    let Json::Object(mut object) = body else {
        return Err(expected);
    };
    match (object.remove("values"), object.is_empty()) {
        (None, true) => Ok(Vec::new()),
        (Some(Json::Array(items)), true) => Ok(items),
        _ => Err(expected),
    }
}

fn map_fields(body: Json) -> Result<Map<String, Json>, WireError> {
    let expected = shape("mapValue", "an object with an optional `fields` object");
    let Json::Object(mut object) = body else {
        return Err(expected);
    };
    match (object.remove("fields"), object.is_empty()) {
        (None, true) => Ok(Map::new()),
        (Some(Json::Object(fields)), true) => Ok(fields),
        _ => Err(expected),
    }
}

fn leaf(tag: String, body: Json) -> Result<Value, WireError> {
    match (tag.as_str(), body) {
        ("nullValue", Json::Null) => Ok(Value::Null),
        ("nullValue", Json::String(s)) if s == "NULL_VALUE" => Ok(Value::Null),
        ("nullValue", _) => Err(shape("nullValue", "null")),
        ("booleanValue", Json::Bool(b)) => Ok(Value::Boolean(b)),
        ("booleanValue", _) => Err(shape("booleanValue", "true or false")),
        ("integerValue", body) => integer(&body).map(Value::Integer),
        ("doubleValue", body) => double(&body)
            .map(Value::Double)
            .ok_or(shape("doubleValue", DOUBLE_EXPECTED)),
        ("timestampValue", Json::String(s)) => {
            Timestamp::parse(&s).map(Value::Timestamp).map_err(|_| {
                shape(
                    "timestampValue",
                    "an RFC 3339 timestamp in years 0001 to 9999",
                )
            })
        }
        ("timestampValue", _) => Err(shape("timestampValue", "an RFC 3339 string")),
        ("stringValue", Json::String(s)) => Ok(Value::String(s)),
        ("stringValue", _) => Err(shape("stringValue", "a string")),
        ("bytesValue", Json::String(s)) => STANDARD
            .decode(s.as_bytes())
            .map(Value::Bytes)
            .map_err(|_| shape("bytesValue", "standard base64 with padding")),
        ("bytesValue", _) => Err(shape("bytesValue", "a base64 string")),
        ("referenceValue", Json::String(s)) => Ok(Value::Reference(s)),
        ("referenceValue", _) => Err(shape("referenceValue", "a document resource name")),
        ("geoPointValue", body) => geo_point(body).map(Value::GeoPoint),
        (_, json) => Ok(Value::Opaque(Opaque { tag, json })),
    }
}

const DOUBLE_EXPECTED: &str = "a number, or \"NaN\", \"Infinity\" or \"-Infinity\"";

fn integer(body: &Json) -> Result<i64, WireError> {
    let expected = shape(
        "integerValue",
        "a signed 64-bit integer, as a decimal string",
    );
    match body {
        Json::String(text) => text.parse::<i64>().map_err(|_| expected),
        Json::Number(number) => number.as_i64().ok_or(expected),
        _ => Err(expected),
    }
}

fn double(body: &Json) -> Option<f64> {
    match body {
        Json::Number(number) => number.as_f64(),
        Json::String(text) => match text.as_str() {
            "NaN" => Some(f64::NAN),
            "Infinity" => Some(f64::INFINITY),
            "-Infinity" => Some(f64::NEG_INFINITY),
            _ => None,
        },
        _ => None,
    }
}

fn geo_point(body: Json) -> Result<GeoPoint, WireError> {
    let expected = shape(
        "geoPointValue",
        "an object with numeric `latitude` and `longitude`",
    );
    let Json::Object(mut object) = body else {
        return Err(expected);
    };
    // proto3 JSON omits a field that holds its default, so an absent coordinate is zero.
    let mut take = |name: &str| match object.remove(name) {
        None => Some(0.0),
        Some(json) => double(&json),
    };
    let (Some(latitude), Some(longitude)) = (take("latitude"), take("longitude")) else {
        return Err(expected);
    };
    if object.is_empty() {
        Ok(GeoPoint {
            latitude,
            longitude,
        })
    } else {
        Err(expected)
    }
}

// ---- encode ----

enum EncodeFrame<'a> {
    Array {
        rest: core::slice::Iter<'a, Value>,
        out: Vec<Json>,
    },
    Map {
        rest: std::collections::btree_map::Iter<'a, String, Value>,
        key: Option<&'a str>,
        out: Map<String, Json>,
    },
}

fn tagged(tag: &str, body: Json) -> Json {
    let mut object = Map::new();
    drop(object.insert(tag.to_owned(), body));
    Json::Object(object)
}

/// Encode a value as wire JSON.
#[must_use]
pub fn encode(root: &Value) -> Json {
    let mut stack: Vec<EncodeFrame<'_>> = Vec::new();
    let mut ready = begin(root, &mut stack);
    loop {
        if let Some(json) = ready.take() {
            match stack.last_mut() {
                None => return json,
                Some(EncodeFrame::Array { out, .. }) => out.push(json),
                Some(EncodeFrame::Map { key, out, .. }) => {
                    drop(out.insert(key.take().unwrap_or_default().to_owned(), json));
                }
            }
        }
        let Some(top) = stack.last_mut() else {
            return Json::Null;
        };
        let next = match top {
            EncodeFrame::Array { rest, .. } => rest.next(),
            EncodeFrame::Map { rest, key, .. } => rest.next().map(|(name, child)| {
                *key = Some(name.as_str());
                child
            }),
        };
        ready = match next {
            Some(child) => begin(child, &mut stack),
            None => stack.pop().map(finish),
        };
    }
}

fn begin<'a>(value: &'a Value, stack: &mut Vec<EncodeFrame<'a>>) -> Option<Json> {
    match value {
        Value::Array(items) => {
            stack.push(EncodeFrame::Array {
                rest: items.iter(),
                out: Vec::new(),
            });
            None
        }
        Value::Map(fields) => {
            stack.push(EncodeFrame::Map {
                rest: fields.iter(),
                key: None,
                out: Map::new(),
            });
            None
        }
        scalar => Some(encode_scalar(scalar)),
    }
}

fn finish(frame: EncodeFrame<'_>) -> Json {
    match frame {
        EncodeFrame::Array { out, .. } => {
            let mut body = Map::new();
            if !out.is_empty() {
                drop(body.insert("values".to_owned(), Json::Array(out)));
            }
            tagged("arrayValue", Json::Object(body))
        }
        EncodeFrame::Map { out, .. } => {
            let mut body = Map::new();
            if !out.is_empty() {
                drop(body.insert("fields".to_owned(), Json::Object(out)));
            }
            tagged("mapValue", Json::Object(body))
        }
    }
}

fn encode_double(double: f64) -> Json {
    if double.is_nan() {
        Json::String("NaN".to_owned())
    } else if double == f64::INFINITY {
        Json::String("Infinity".to_owned())
    } else if double == f64::NEG_INFINITY {
        Json::String("-Infinity".to_owned())
    } else {
        Number::from_f64(double).map_or(Json::Null, Json::Number)
    }
}

/// A vector's map form, built directly: `{__type__: "__vector__", value: [doubles]}`.
fn encode_vector(items: &[f64]) -> Json {
    let doubles = items
        .iter()
        .map(|d| tagged("doubleValue", encode_double(*d)))
        .collect();
    let mut values = Map::new();
    drop(values.insert("values".to_owned(), Json::Array(doubles)));
    let mut fields = Map::new();
    let kind = tagged("stringValue", Json::String(VECTOR_TYPE.to_owned()));
    drop(fields.insert(VECTOR_TYPE_KEY.to_owned(), kind));
    let array = if items.is_empty() { Map::new() } else { values };
    drop(fields.insert(
        VECTOR_VALUE_KEY.to_owned(),
        tagged("arrayValue", Json::Object(array)),
    ));
    let mut body = Map::new();
    drop(body.insert("fields".to_owned(), Json::Object(fields)));
    tagged("mapValue", Json::Object(body))
}

fn encode_scalar(value: &Value) -> Json {
    match value {
        Value::Null => tagged("nullValue", Json::Null),
        Value::Boolean(b) => tagged("booleanValue", Json::Bool(*b)),
        Value::Integer(i) => tagged("integerValue", Json::String(i.to_string())),
        Value::Double(d) => tagged("doubleValue", encode_double(*d)),
        Value::Timestamp(t) => tagged("timestampValue", Json::String(t.to_string())),
        Value::String(s) => tagged("stringValue", Json::String(s.clone())),
        Value::Bytes(b) => tagged("bytesValue", Json::String(STANDARD.encode(b))),
        Value::Reference(r) => tagged("referenceValue", Json::String(r.clone())),
        Value::GeoPoint(point) => {
            let mut body = Map::new();
            drop(body.insert("latitude".to_owned(), encode_double(point.latitude)));
            drop(body.insert("longitude".to_owned(), encode_double(point.longitude)));
            tagged("geoPointValue", Json::Object(body))
        }
        Value::Vector(items) => encode_vector(items),
        Value::Opaque(opaque) => tagged(&opaque.tag, opaque.json.clone()),
        // Containers never reach here: `begin` pushes a frame for them.
        Value::Array(_) | Value::Map(_) => Json::Null,
    }
}
