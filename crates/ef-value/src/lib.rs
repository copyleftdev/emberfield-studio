//! Typed Firestore values.
//!
//! A document field is one [`Value`]. Nothing here coerces: an int64 stays an `i64`, a double keeps
//! its bits, `null` is a value and a missing field is the absence of one. A wire kind this crate does
//! not know is kept verbatim as [`Value::Opaque`], so reading and writing a document back cannot
//! change it.
//!
//! - [`FieldPath`]: literal path segments, so a key named `a.b` is one segment.
//! - [`compare`]: Firestore's ordering across mixed types, for local sorts of loaded rows.
//! - [`decode`] / [`encode`]: the `google.firestore.v1.Value` JSON form the source editor shows.

#![forbid(unsafe_code)]

mod order;
mod path;
mod time;
mod walk;
mod wire;

use std::collections::BTreeMap;

pub use order::compare;
pub use path::{FieldPath, PathError, segment_text};
pub use time::{TimeError, Timestamp};
pub use wire::{
    WireError, decode, decode_fields, decode_str, encode, encode_fields, encode_pretty,
    map_or_vector, vector_fields,
};

/// Deepest nesting of maps and arrays in one field value. [P] Firestore "Maximum depth of fields in
/// a map or array: 20" (firebase.google.com/docs/firestore/quotas).
pub const MAX_DEPTH: usize = 20;

/// The fields of a document or of a map value, keyed by literal field name. Firestore orders map
/// keys by their UTF-8 bytes, which is the order a `BTreeMap<String, _>` keeps.
pub type Fields = BTreeMap<String, Value>;

/// A latitude and longitude in degrees.
#[derive(Debug, Clone, Copy)]
pub struct GeoPoint {
    /// Degrees north, in `[-90, 90]`.
    pub latitude: f64,
    /// Degrees east, in `[-180, 180]`.
    pub longitude: f64,
}

/// One Firestore value.
#[derive(Debug, Clone)]
pub enum Value {
    /// An explicit null. Not the same as a missing field.
    Null,
    /// `true` or `false`.
    Boolean(bool),
    /// A signed 64-bit integer.
    Integer(i64),
    /// An IEEE-754 double, including NaN, the infinities and negative zero.
    Double(f64),
    /// An instant in UTC.
    Timestamp(Timestamp),
    /// UTF-8 text.
    String(String),
    /// Raw bytes.
    Bytes(Vec<u8>),
    /// A full document resource name, `projects/{p}/databases/{d}/documents/{path}`.
    Reference(String),
    /// A point on the globe.
    GeoPoint(GeoPoint),
    /// An ordered list.
    Array(Vec<Value>),
    /// A map of literal field names to values.
    Map(Fields),
    /// An embedding vector (a map tagged `__type__: "__vector__"` on the wire).
    Vector(Vec<f64>),
    /// A wire kind this build does not know, kept exactly as it arrived.
    Opaque(Opaque),
}

/// The JSON an [`Opaque`] value carries.
pub type OpaqueJson = serde_json::Value;

/// A value of an unknown wire kind: its tag and its JSON, untouched.
#[derive(Debug, Clone, PartialEq)]
pub struct Opaque {
    /// The wire tag, for example `decimal128Value`.
    pub tag: String,
    /// The JSON under that tag.
    pub json: serde_json::Value,
}

/// The type of a [`Value`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// See [`Value::Null`].
    Null,
    /// See [`Value::Boolean`].
    Boolean,
    /// See [`Value::Integer`].
    Integer,
    /// See [`Value::Double`].
    Double,
    /// See [`Value::Timestamp`].
    Timestamp,
    /// See [`Value::String`].
    String,
    /// See [`Value::Bytes`].
    Bytes,
    /// See [`Value::Reference`].
    Reference,
    /// See [`Value::GeoPoint`].
    GeoPoint,
    /// See [`Value::Array`].
    Array,
    /// See [`Value::Map`].
    Map,
    /// See [`Value::Vector`].
    Vector,
    /// See [`Value::Opaque`].
    Opaque,
}

impl Kind {
    /// The type's name as the inspector shows it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Null => "Null",
            Self::Boolean => "Boolean",
            Self::Integer => "Int64",
            Self::Double => "Double",
            Self::Timestamp => "Timestamp",
            Self::String => "String",
            Self::Bytes => "Bytes",
            Self::Reference => "Reference",
            Self::GeoPoint => "GeoPoint",
            Self::Array => "Array",
            Self::Map => "Map",
            Self::Vector => "Vector",
            Self::Opaque => "Unsupported",
        }
    }
}

impl Value {
    /// This value's type.
    #[must_use]
    pub const fn kind(&self) -> Kind {
        match self {
            Self::Null => Kind::Null,
            Self::Boolean(_) => Kind::Boolean,
            Self::Integer(_) => Kind::Integer,
            Self::Double(_) => Kind::Double,
            Self::Timestamp(_) => Kind::Timestamp,
            Self::String(_) => Kind::String,
            Self::Bytes(_) => Kind::Bytes,
            Self::Reference(_) => Kind::Reference,
            Self::GeoPoint(_) => Kind::GeoPoint,
            Self::Array(_) => Kind::Array,
            Self::Map(_) => Kind::Map,
            Self::Vector(_) => Kind::Vector,
            Self::Opaque(_) => Kind::Opaque,
        }
    }

    /// How deeply maps and arrays nest: 0 for a scalar, 1 for a flat map or array.
    #[must_use]
    pub fn depth(&self) -> usize {
        let mut walker = walk::Walker::new(self);
        let mut deepest = 0;
        while walker.next().is_some() {
            deepest = deepest.max(walker.depth());
        }
        deepest
    }

    /// The value at `path` below this one, following map keys only. `None` means missing.
    #[must_use]
    pub fn get(&self, path: &FieldPath) -> Option<&Self> {
        let mut at = self;
        for segment in path.segments() {
            match at {
                Self::Map(fields) => at = fields.get(segment)?,
                _ => return None,
            }
        }
        Some(at)
    }
}

/// Identity, not Firestore equality: the same type and the same bits. `1` is not `1.0`, `0.0` is not
/// `-0.0`, and a NaN equals the NaN with the same payload. This is what "unchanged" means in a diff.
impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        let mut left = walk::Walker::new(self);
        let mut right = walk::Walker::new(other);
        loop {
            match (left.next(), right.next()) {
                (None, None) => return true,
                (Some(a), Some(b)) if walk::same_token(&a, &b) => {}
                _ => return false,
            }
        }
    }
}

impl Eq for Value {}
