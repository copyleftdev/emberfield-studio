//! A pre-order walk of a value as a flat token stream, with an explicit stack instead of recursion.
//! Ordering, identity and depth are all folds over this stream.

use crate::Value;
use std::collections::btree_map;

/// One step of the walk.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Token<'a> {
    /// The end of the innermost array or map.
    End,
    /// A map key; its value follows.
    Key(&'a str),
    /// The start of an array.
    ArrayStart,
    /// The start of a map.
    MapStart,
    /// Any value that is not an array or a map.
    Scalar(&'a Value),
}

enum Frame<'a> {
    Array(core::slice::Iter<'a, Value>),
    Map(btree_map::Iter<'a, String, Value>),
}

/// The walker. `depth()` is the nesting of the token just returned.
pub(crate) struct Walker<'a> {
    pending: Option<&'a Value>,
    stack: Vec<Frame<'a>>,
}

enum Step<'a> {
    Enter(&'a Value),
    Key(&'a str, &'a Value),
    Close,
}

impl<'a> Walker<'a> {
    pub(crate) fn new(root: &'a Value) -> Self {
        Self {
            pending: Some(root),
            stack: Vec::new(),
        }
    }

    pub(crate) fn depth(&self) -> usize {
        self.stack.len()
    }

    fn enter(&mut self, value: &'a Value) -> Token<'a> {
        match value {
            Value::Array(items) => {
                self.stack.push(Frame::Array(items.iter()));
                Token::ArrayStart
            }
            Value::Map(fields) => {
                self.stack.push(Frame::Map(fields.iter()));
                Token::MapStart
            }
            scalar => Token::Scalar(scalar),
        }
    }
}

impl<'a> Iterator for Walker<'a> {
    type Item = Token<'a>;

    fn next(&mut self) -> Option<Token<'a>> {
        if let Some(value) = self.pending.take() {
            return Some(self.enter(value));
        }
        let step = match self.stack.last_mut()? {
            Frame::Array(items) => items.next().map_or(Step::Close, Step::Enter),
            Frame::Map(fields) => fields.next().map_or(Step::Close, |(k, v)| Step::Key(k, v)),
        };
        match step {
            Step::Enter(value) => Some(self.enter(value)),
            Step::Key(key, value) => {
                self.pending = Some(value);
                Some(Token::Key(key))
            }
            Step::Close => {
                let _closed = self.stack.pop();
                Some(Token::End)
            }
        }
    }
}

/// Identity of two tokens: same shape, and for scalars the same type and bits.
pub(crate) fn same_token(a: &Token<'_>, b: &Token<'_>) -> bool {
    match (a, b) {
        (Token::End, Token::End)
        | (Token::ArrayStart, Token::ArrayStart)
        | (Token::MapStart, Token::MapStart) => true,
        (Token::Key(x), Token::Key(y)) => x == y,
        (Token::Scalar(x), Token::Scalar(y)) => same_scalar(x, y),
        _ => false,
    }
}

fn same_bits(x: f64, y: f64) -> bool {
    x.to_bits() == y.to_bits()
}

fn same_scalar(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null, Value::Null) => true,
        (Value::Boolean(x), Value::Boolean(y)) => x == y,
        (Value::Integer(x), Value::Integer(y)) => x == y,
        (Value::Double(x), Value::Double(y)) => same_bits(*x, *y),
        (Value::Timestamp(x), Value::Timestamp(y)) => x == y,
        (Value::String(x), Value::String(y)) | (Value::Reference(x), Value::Reference(y)) => x == y,
        (Value::Bytes(x), Value::Bytes(y)) => x == y,
        (Value::GeoPoint(x), Value::GeoPoint(y)) => {
            same_bits(x.latitude, y.latitude) && same_bits(x.longitude, y.longitude)
        }
        (Value::Vector(x), Value::Vector(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| same_bits(*p, *q))
        }
        (Value::Opaque(x), Value::Opaque(y)) => x == y,
        _ => false,
    }
}
