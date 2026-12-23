//! The canonical SQL text of a query. No recursion: the filter tree is printed from a stack.

use crate::{AggregateKind, FieldPath, Filter, Op, Projection, Query, Source, UnaryOp};
use ef_value::Value;
use sqlparser::keywords::ALL_KEYWORDS;

pub(crate) fn query(query: &Query) -> String {
    let mut out = String::from("SELECT ");
    projection(&mut out, &query.projection);
    out.push_str(" FROM ");
    source(&mut out, &query.source);
    if let Some(root) = &query.filter {
        out.push_str(" WHERE ");
        filter(&mut out, root);
    }
    for (index, order) in query.order_by.iter().enumerate() {
        out.push_str(if index == 0 { " ORDER BY " } else { ", " });
        path(&mut out, &order.path);
        if order.descending {
            out.push_str(" DESC");
        }
    }
    if let Some(limit) = query.limit {
        out.push_str(" LIMIT ");
        out.push_str(&limit.to_string());
    }
    if let Some(offset) = query.offset {
        out.push_str(" OFFSET ");
        out.push_str(&offset.to_string());
    }
    out
}

/// A word the parser reads back as this identifier without quotes.
fn is_bare(word: &str) -> bool {
    let mut chars = word.chars();
    let plain = chars
        .next()
        .is_some_and(|c| c == '_' || c.is_ascii_alphabetic())
        && chars.all(|c| c == '_' || c.is_ascii_alphanumeric());
    let upper = word.to_ascii_uppercase();
    plain
        && ALL_KEYWORDS.binary_search(&upper.as_str()).is_err()
        && !matches!(upper.as_str(), "NAN" | "INFINITY" | "COLLECTION_GROUP")
}

/// An identifier: bare when it can be, otherwise in backticks with inner backticks doubled.
fn ident(out: &mut String, word: &str) {
    if is_bare(word) {
        out.push_str(word);
        return;
    }
    out.push('`');
    for c in word.chars() {
        if c == '`' {
            out.push('`');
        }
        out.push(c);
    }
    out.push('`');
}

fn path(out: &mut String, path: &FieldPath) {
    for (index, segment) in path.segments().iter().enumerate() {
        if index > 0 {
            out.push('.');
        }
        ident(out, segment);
    }
}

fn string(out: &mut String, text: &str) {
    out.push('\'');
    for c in text.chars() {
        if c == '\'' {
            out.push('\'');
        }
        out.push(c);
    }
    out.push('\'');
}

fn projection(out: &mut String, projection: &Projection) {
    match projection {
        Projection::All => out.push('*'),
        Projection::Fields(fields) => {
            for (index, field) in fields.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                path(out, field);
            }
        }
        Projection::Aggregates(aggregates) => {
            for (index, aggregate) in aggregates.iter().enumerate() {
                if index > 0 {
                    out.push_str(", ");
                }
                match &aggregate.kind {
                    AggregateKind::Count => out.push_str("COUNT(*)"),
                    AggregateKind::Sum(field) => call(out, "SUM", field),
                    AggregateKind::Avg(field) => call(out, "AVG", field),
                }
                out.push_str(" AS ");
                ident(out, &aggregate.alias);
            }
        }
    }
}

fn call(out: &mut String, name: &str, field: &FieldPath) {
    out.push_str(name);
    out.push('(');
    path(out, field);
    out.push(')');
}

fn source(out: &mut String, source: &Source) {
    if source.all_descendants {
        out.push_str("COLLECTION_GROUP(");
        ident(out, &source.collection_id);
        if let Some(parent) = &source.parent {
            out.push_str(", ");
            string(out, parent);
        }
        out.push(')');
        return;
    }
    let full = source.parent.as_ref().map_or_else(
        || source.collection_id.clone(),
        |parent| format!("{parent}/{}", source.collection_id),
    );
    ident(out, &full);
}

enum Piece<'a> {
    Node(&'a Filter),
    Text(&'static str),
}

fn filter(out: &mut String, root: &Filter) {
    let mut stack = vec![Piece::Node(root)];
    let mut top = true;
    while let Some(piece) = stack.pop() {
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Node(Filter::And(parts)) => group(&mut stack, parts, " AND ", top),
            Piece::Node(Filter::Or(parts)) => group(&mut stack, parts, " OR ", top),
            Piece::Node(Filter::Field { path, op, value }) => field(out, path, *op, value),
            Piece::Node(Filter::Unary { path: subject, op }) => {
                path(out, subject);
                out.push_str(match op {
                    UnaryOp::IsNull => " IS NULL",
                    UnaryOp::IsNotNull => " IS NOT NULL",
                    UnaryOp::IsNan => " = NAN",
                    UnaryOp::IsNotNan => " != NAN",
                });
            }
        }
        top = false;
    }
}

/// Queue a joined group: its parts with the joiner between them, in parentheses below the top.
fn group<'a>(stack: &mut Vec<Piece<'a>>, parts: &'a [Filter], joiner: &'static str, top: bool) {
    if parts.is_empty() {
        stack.push(Piece::Text("UNSUPPORTED('empty group')"));
        return;
    }
    if !top {
        stack.push(Piece::Text(")"));
    }
    for (index, part) in parts.iter().enumerate().rev() {
        stack.push(Piece::Node(part));
        if index > 0 {
            stack.push(Piece::Text(joiner));
        }
    }
    if !top {
        stack.push(Piece::Text("("));
    }
}

fn field(out: &mut String, subject: &FieldPath, op: Op, operand: &Value) {
    let symbol = match op {
        Op::Lt => " < ",
        Op::Le => " <= ",
        Op::Gt => " > ",
        Op::Ge => " >= ",
        Op::Eq => " = ",
        Op::Ne => " != ",
        Op::In => " IN ",
        Op::NotIn => " NOT IN ",
        Op::ArrayContains | Op::ArrayContainsAny => {
            let name = if op == Op::ArrayContains {
                "ARRAY_CONTAINS("
            } else {
                "ARRAY_CONTAINS_ANY("
            };
            out.push_str(name);
            path(out, subject);
            out.push_str(", ");
            value(out, operand);
            out.push(')');
            return;
        }
    };
    path(out, subject);
    out.push_str(symbol);
    match (op, operand) {
        (Op::In | Op::NotIn, Value::Array(items)) => list(out, items, '(', ')', value),
        (Op::In | Op::NotIn, _) => out.push_str("UNSUPPORTED('IN needs a list')"),
        _ => value(out, operand),
    }
}

fn list(out: &mut String, items: &[Value], open: char, close: char, item: fn(&mut String, &Value)) {
    out.push(open);
    for (index, element) in items.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        item(out, element);
    }
    out.push(close);
}

/// A scalar, or an array of scalars.
fn value(out: &mut String, operand: &Value) {
    match operand {
        Value::Array(items) => list(out, items, '[', ']', scalar),
        other => scalar(out, other),
    }
}

fn double(out: &mut String, number: f64) {
    if number.is_nan() {
        out.push_str("NAN");
    } else if number.is_infinite() {
        out.push_str(if number > 0.0 {
            "INFINITY"
        } else {
            "-INFINITY"
        });
    } else {
        // The shortest text that reads back as the same double; it always has a `.` or an `e`.
        out.push_str(&format!("{number:?}"));
    }
}

fn scalar(out: &mut String, operand: &Value) {
    match operand {
        Value::Null => out.push_str("NULL"),
        Value::Boolean(flag) => out.push_str(if *flag { "TRUE" } else { "FALSE" }),
        Value::Integer(integer) => out.push_str(&integer.to_string()),
        Value::Double(number) => double(out, *number),
        Value::Timestamp(stamp) => {
            out.push_str("TIMESTAMP ");
            string(out, &stamp.to_string());
        }
        Value::String(text) => string(out, text),
        Value::Bytes(bytes) => {
            out.push_str("X'");
            for byte in bytes {
                out.push_str(&format!("{byte:02x}"));
            }
            out.push('\'');
        }
        Value::Reference(name) => {
            out.push_str("REF(");
            string(out, name);
            out.push(')');
        }
        Value::GeoPoint(point) => {
            out.push_str("GEOPOINT(");
            double(out, point.latitude);
            out.push_str(", ");
            double(out, point.longitude);
            out.push(')');
        }
        Value::Array(_) | Value::Map(_) | Value::Vector(_) | Value::Opaque(_) => {
            out.push_str("UNSUPPORTED(");
            string(out, operand.kind().name());
            out.push(')');
        }
    }
}
