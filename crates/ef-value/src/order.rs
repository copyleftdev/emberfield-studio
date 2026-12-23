//! Firestore's ordering of values of mixed types, for local sorts of loaded rows.
//!
//! Type order [P] (firebase.google.com/docs/firestore/manage-data/data-types, "Value type
//! ordering"): null, boolean, NaN, numbers (int64 and double interleaved), timestamp, string (UTF-8
//! bytes), bytes, reference (by path segment), geo point (latitude, then longitude), array (by
//! element, then length), vector (by dimension, then element), map (by key, then value, then size).
//! An unknown kind sorts last here; the server may place it elsewhere, so the UI labels a local sort
//! over such values as approximate.

use crate::Value;
use crate::walk::{Token, Walker};
use core::cmp::Ordering;

/// Compare two values in Firestore order.
#[must_use]
pub fn compare(a: &Value, b: &Value) -> Ordering {
    let mut left = Walker::new(a);
    let mut right = Walker::new(b);
    loop {
        let ordering = match (left.next(), right.next()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) => compare_tokens(&x, &y),
        };
        if ordering != Ordering::Equal {
            return ordering;
        }
    }
}

fn compare_tokens(a: &Token<'_>, b: &Token<'_>) -> Ordering {
    match (a, b) {
        (Token::Key(x), Token::Key(y)) => x.as_bytes().cmp(y.as_bytes()),
        (Token::Scalar(x), Token::Scalar(y)) => compare_scalars(x, y),
        _ => token_rank(a).cmp(&token_rank(b)),
    }
}

/// `End` sorts first, so a shorter array or smaller map sorts before a longer one it prefixes.
fn token_rank(token: &Token<'_>) -> u8 {
    match token {
        Token::End => 0,
        Token::Key(_) => 1,
        Token::Scalar(value) => scalar_rank(value),
        Token::ArrayStart => 10,
        Token::MapStart => 12,
    }
}

fn scalar_rank(value: &Value) -> u8 {
    match value {
        Value::Null => 2,
        Value::Boolean(_) => 3,
        Value::Integer(_) | Value::Double(_) => 4,
        Value::Timestamp(_) => 5,
        Value::String(_) => 6,
        Value::Bytes(_) => 7,
        Value::Reference(_) => 8,
        Value::GeoPoint(_) => 9,
        Value::Array(_) => 10,
        Value::Vector(_) => 11,
        Value::Map(_) => 12,
        Value::Opaque(_) => 13,
    }
}

fn compare_scalars(a: &Value, b: &Value) -> Ordering {
    match (a, b) {
        (Value::Boolean(x), Value::Boolean(y)) => x.cmp(y),
        (Value::Integer(x), Value::Integer(y)) => x.cmp(y),
        (Value::Double(x), Value::Double(y)) => compare_doubles(*x, *y),
        (Value::Integer(x), Value::Double(y)) => compare_int_double(*x, *y),
        (Value::Double(x), Value::Integer(y)) => compare_int_double(*y, *x).reverse(),
        (Value::Timestamp(x), Value::Timestamp(y)) => x.cmp(y),
        (Value::String(x), Value::String(y)) => x.as_bytes().cmp(y.as_bytes()),
        (Value::Bytes(x), Value::Bytes(y)) => x.cmp(y),
        (Value::Reference(x), Value::Reference(y)) => x
            .split('/')
            .map(str::as_bytes)
            .cmp(y.split('/').map(str::as_bytes)),
        (Value::GeoPoint(x), Value::GeoPoint(y)) => compare_doubles(x.latitude, y.latitude)
            .then_with(|| compare_doubles(x.longitude, y.longitude)),
        (Value::Vector(x), Value::Vector(y)) => x.len().cmp(&y.len()).then_with(|| {
            x.iter()
                .zip(y)
                .map(|(p, q)| compare_doubles(*p, *q))
                .find(|o| *o != Ordering::Equal)
                .unwrap_or(Ordering::Equal)
        }),
        (Value::Opaque(x), Value::Opaque(y)) => x
            .tag
            .cmp(&y.tag)
            .then_with(|| x.json.to_string().cmp(&y.json.to_string())),
        _ => scalar_rank(a).cmp(&scalar_rank(b)),
    }
}

/// NaN sorts before every number and equals itself; `-0.0` equals `0.0`.
fn compare_doubles(x: f64, y: f64) -> Ordering {
    match (x.is_nan(), y.is_nan()) {
        (true, true) => Ordering::Equal,
        (true, false) => Ordering::Less,
        (false, true) => Ordering::Greater,
        (false, false) => x.partial_cmp(&y).unwrap_or(Ordering::Equal),
    }
}

/// 2^63 as a double: the first double above every `i64`.
const TWO_POW_63: f64 = 9_223_372_036_854_775_808.0;

/// Compare an int64 with a double exactly, without rounding the integer to a double.
fn compare_int_double(int: i64, double: f64) -> Ordering {
    if double.is_nan() {
        return Ordering::Greater;
    }
    if double >= TWO_POW_63 {
        return Ordering::Less;
    }
    if double < -TWO_POW_63 {
        return Ordering::Greater;
    }
    let whole = double.trunc();
    int.cmp(&truncated_to_i64(whole)).then_with(|| {
        // Equal whole parts: the fraction decides. `whole` is nearer zero than `double`.
        0.0_f64
            .partial_cmp(&(double - whole))
            .unwrap_or(Ordering::Equal)
    })
}

/// `whole` is integral and in `[-2^63, 2^63)`, so the conversion is exact.
#[allow(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "the caller has checked the range and that the value is integral; std has no checked form"
)]
fn truncated_to_i64(whole: f64) -> i64 {
    debug_assert!(whole.trunc().to_bits() == whole.to_bits());
    debug_assert!((-TWO_POW_63..TWO_POW_63).contains(&whole));
    whole as i64
}
