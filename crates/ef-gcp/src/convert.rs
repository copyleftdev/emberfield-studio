//! Proto values to typed values and back, with an explicit stack and nothing coerced.

use core::fmt;
use ef_value::{
    Fields, GeoPoint, MAX_DEPTH, Opaque, Timestamp, Value, map_or_vector, vector_fields,
};
use gcloud_sdk::google::firestore::v1 as pb;
use gcloud_sdk::google::r#type::LatLng;
use pb::value::ValueType;

/// A vector is a map holding an array, so the stack may be one deeper than [`MAX_DEPTH`].
const MAX_FRAMES: usize = MAX_DEPTH + 1;

/// Why a value could not cross the proto boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConvertError {
    /// The proto value has no type set.
    Unset,
    /// A timestamp is outside years 0001 to 9999 or has bad nanoseconds.
    Timestamp,
    /// Maps and arrays nest deeper than Firestore allows.
    TooDeep,
    /// A value of a kind this build does not know cannot be written; the string is its tag.
    Unsupported(String),
    /// Converter state that cannot happen.
    Internal,
}

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unset => f.write_str("the server sent a value with no type"),
            Self::Timestamp => f.write_str("a timestamp is outside years 0001 to 9999"),
            Self::TooDeep => write!(f, "maps and arrays nest deeper than {MAX_DEPTH} levels"),
            Self::Unsupported(tag) => write!(f, "this build cannot write a {tag}"),
            Self::Internal => f.write_str("internal converter state"),
        }
    }
}

impl core::error::Error for ConvertError {}

// ---- proto to typed ----

enum InFrame {
    Array {
        rest: std::vec::IntoIter<pb::Value>,
        out: Vec<Value>,
    },
    Map {
        rest: std::collections::hash_map::IntoIter<String, pb::Value>,
        key: Option<String>,
        out: Fields,
    },
}

/// Convert a proto value to a typed value.
///
/// # Errors
/// The value is unset, too deep, or holds an impossible timestamp.
pub fn from_proto(root: pb::Value) -> Result<Value, ConvertError> {
    let mut stack: Vec<InFrame> = Vec::new();
    let mut ready = open(root, &mut stack)?;
    loop {
        if let Some(value) = ready.take() {
            match stack.last_mut() {
                None => return Ok(value),
                Some(InFrame::Array { out, .. }) => out.push(value),
                Some(InFrame::Map { key, out, .. }) => {
                    let name = key.take().ok_or(ConvertError::Internal)?;
                    drop(out.insert(name, value));
                }
            }
        }
        let next = match stack.last_mut().ok_or(ConvertError::Internal)? {
            InFrame::Array { rest, .. } => rest.next(),
            InFrame::Map { rest, key, .. } => rest.next().map(|(name, child)| {
                *key = Some(name);
                child
            }),
        };
        ready = match next {
            Some(child) => open(child, &mut stack)?,
            None => Some(match stack.pop().ok_or(ConvertError::Internal)? {
                InFrame::Array { out, .. } => Value::Array(out),
                InFrame::Map { out, .. } => map_or_vector(out),
            }),
        };
    }
}

fn open(value: pb::Value, stack: &mut Vec<InFrame>) -> Result<Option<Value>, ConvertError> {
    let frame = match value.value_type.ok_or(ConvertError::Unset)? {
        ValueType::ArrayValue(array) => InFrame::Array {
            rest: array.values.into_iter(),
            out: Vec::new(),
        },
        ValueType::MapValue(map) => InFrame::Map {
            rest: map.fields.into_iter(),
            key: None,
            out: Fields::new(),
        },
        scalar => return scalar_in(scalar).map(Some),
    };
    if stack.len() >= MAX_FRAMES {
        return Err(ConvertError::TooDeep);
    }
    stack.push(frame);
    Ok(None)
}

fn timestamp_in(stamp: prost_types::Timestamp) -> Result<Timestamp, ConvertError> {
    let nanos = u32::try_from(stamp.nanos).map_err(|_| ConvertError::Timestamp)?;
    Timestamp::new(stamp.seconds, nanos).map_err(|_| ConvertError::Timestamp)
}

fn opaque(tag: &str) -> Value {
    Value::Opaque(Opaque {
        tag: tag.to_owned(),
        json: serde_json_null(),
    })
}

fn serde_json_null() -> ef_value::OpaqueJson {
    ef_value::OpaqueJson::Null
}

fn scalar_in(scalar: ValueType) -> Result<Value, ConvertError> {
    Ok(match scalar {
        ValueType::NullValue(_) => Value::Null,
        ValueType::BooleanValue(b) => Value::Boolean(b),
        ValueType::IntegerValue(i) => Value::Integer(i),
        ValueType::DoubleValue(d) => Value::Double(d),
        ValueType::TimestampValue(stamp) => Value::Timestamp(timestamp_in(stamp)?),
        ValueType::StringValue(s) => Value::String(s),
        ValueType::BytesValue(bytes) => Value::Bytes(bytes),
        ValueType::ReferenceValue(name) => Value::Reference(name),
        ValueType::GeoPointValue(point) => Value::GeoPoint(GeoPoint {
            latitude: point.latitude,
            longitude: point.longitude,
        }),
        ValueType::FieldReferenceValue(_) => opaque("fieldReferenceValue"),
        ValueType::FunctionValue(_) => opaque("functionValue"),
        ValueType::PipelineValue(_) => opaque("pipelineValue"),
        // Containers are framed by `open`; any kind added upstream later is kept as opaque.
        _ => opaque("unknownValue"),
    })
}

/// Convert a document's proto fields.
pub(crate) fn fields_from_proto(
    fields: impl IntoIterator<Item = (String, pb::Value)>,
) -> Result<Fields, ConvertError> {
    let mut out = Fields::new();
    for (name, value) in fields {
        drop(out.insert(name, from_proto(value)?));
    }
    Ok(out)
}

// ---- typed to proto ----

enum OutFrame<'a> {
    Array {
        rest: core::slice::Iter<'a, Value>,
        out: Vec<pb::Value>,
    },
    Map {
        rest: std::collections::btree_map::Iter<'a, String, Value>,
        key: Option<&'a str>,
        out: Vec<(String, pb::Value)>,
    },
}

const fn wrap(value_type: ValueType) -> pb::Value {
    pb::Value {
        value_type: Some(value_type),
    }
}

/// Convert a typed value to its proto, for a write.
///
/// # Errors
/// The value holds a kind this build cannot write.
pub fn to_proto(root: &Value) -> Result<pb::Value, ConvertError> {
    let mut stack: Vec<OutFrame<'_>> = Vec::new();
    let mut ready = begin(root, &mut stack)?;
    loop {
        if let Some(value) = ready.take() {
            match stack.last_mut() {
                None => return Ok(value),
                Some(OutFrame::Array { out, .. }) => out.push(value),
                Some(OutFrame::Map { key, out, .. }) => {
                    let name = key.take().ok_or(ConvertError::Internal)?;
                    out.push((name.to_owned(), value));
                }
            }
        }
        let next = match stack.last_mut().ok_or(ConvertError::Internal)? {
            OutFrame::Array { rest, .. } => rest.next(),
            OutFrame::Map { rest, key, .. } => rest.next().map(|(name, child)| {
                *key = Some(name.as_str());
                child
            }),
        };
        ready = match next {
            Some(child) => begin(child, &mut stack)?,
            None => Some(match stack.pop().ok_or(ConvertError::Internal)? {
                OutFrame::Array { out, .. } => {
                    wrap(ValueType::ArrayValue(pb::ArrayValue { values: out }))
                }
                OutFrame::Map { out, .. } => wrap(ValueType::MapValue(pb::MapValue {
                    fields: out.into_iter().collect(),
                })),
            }),
        };
    }
}

fn begin<'a>(
    value: &'a Value,
    stack: &mut Vec<OutFrame<'a>>,
) -> Result<Option<pb::Value>, ConvertError> {
    match value {
        Value::Array(items) => stack.push(OutFrame::Array {
            rest: items.iter(),
            out: Vec::new(),
        }),
        Value::Map(fields) => {
            stack.push(OutFrame::Map {
                rest: fields.iter(),
                key: None,
                out: Vec::new(),
            });
        }
        scalar => return scalar_out(scalar).map(Some),
    }
    Ok(None)
}

/// A vector's map form, built directly: `{__type__: "__vector__", value: [doubles]}`.
fn vector_out(items: &[f64]) -> ValueType {
    let fields = vector_fields(items).into_iter().map(|(name, value)| {
        let proto = match value {
            Value::Array(doubles) => wrap(ValueType::ArrayValue(pb::ArrayValue {
                values: doubles.iter().map(double_out).collect(),
            })),
            Value::String(kind) => wrap(ValueType::StringValue(kind)),
            other => double_out(&other),
        };
        (name, proto)
    });
    ValueType::MapValue(pb::MapValue {
        fields: fields.collect(),
    })
}

fn double_out(value: &Value) -> pb::Value {
    wrap(ValueType::DoubleValue(if let Value::Double(d) = value {
        *d
    } else {
        f64::NAN
    }))
}

fn scalar_out(value: &Value) -> Result<pb::Value, ConvertError> {
    Ok(wrap(match value {
        Value::Null => ValueType::NullValue(0),
        Value::Boolean(b) => ValueType::BooleanValue(*b),
        Value::Integer(i) => ValueType::IntegerValue(*i),
        Value::Double(d) => ValueType::DoubleValue(*d),
        Value::Timestamp(stamp) => ValueType::TimestampValue(prost_types::Timestamp {
            seconds: stamp.seconds(),
            nanos: i32::try_from(stamp.nanos()).map_err(|_| ConvertError::Timestamp)?,
        }),
        Value::String(s) => ValueType::StringValue(s.clone()),
        Value::Bytes(bytes) => ValueType::BytesValue(bytes.clone()),
        Value::Reference(name) => ValueType::ReferenceValue(name.clone()),
        Value::GeoPoint(point) => ValueType::GeoPointValue(LatLng {
            latitude: point.latitude,
            longitude: point.longitude,
        }),
        Value::Vector(items) => vector_out(items),
        Value::Opaque(opaque) => return Err(ConvertError::Unsupported(opaque.tag.clone())),
        Value::Array(_) | Value::Map(_) => return Err(ConvertError::Internal),
    }))
}
