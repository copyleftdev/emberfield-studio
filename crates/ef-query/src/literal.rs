//! SQL literals to Firestore values.

use crate::source::Ctx;
use ef_value::{GeoPoint, Timestamp, Value};
use sqlparser::ast::{
    self, DataType, Expr, FunctionArg, FunctionArgExpr, FunctionArguments, Spanned, UnaryOperator,
};

/// What an expression is, read as a literal.
pub(crate) enum Lit {
    /// A value.
    Value(Value),
    /// Not a literal at all: a field, a comparison, anything else. Nothing was reported.
    NotLiteral,
    /// Meant as a literal but wrong; the problem has been reported.
    Bad,
}

/// The expression without the parentheses around it.
pub(crate) fn unwrap_nested(mut expr: &Expr) -> &Expr {
    while let Expr::Nested(inner) = expr {
        expr = inner;
    }
    expr
}

/// The upper-case name of a function written as one unquoted word.
pub(crate) fn function_name(function: &ast::Function) -> Option<String> {
    match function.name.0.as_slice() {
        [ast::ObjectNamePart::Identifier(ident)] if ident.quote_style.is_none() => {
            Some(ident.value.to_ascii_uppercase())
        }
        _ => None,
    }
}

/// The arguments of a plain call `F(a, b)`: no `DISTINCT`, `FILTER`, `OVER` or named arguments.
pub(crate) fn plain_args(function: &ast::Function) -> Option<Vec<&FunctionArgExpr>> {
    let FunctionArguments::List(list) = &function.args else {
        return None;
    };
    let plain = list.duplicate_treatment.is_none()
        && list.clauses.is_empty()
        && function.filter.is_none()
        && function.over.is_none()
        && function.within_group.is_empty()
        && function.null_treatment.is_none()
        && matches!(function.parameters, FunctionArguments::None);
    if !plain {
        return None;
    }
    let mut args = Vec::with_capacity(list.args.len());
    for arg in &list.args {
        let FunctionArg::Unnamed(arg) = arg else {
            return None;
        };
        args.push(arg);
    }
    Some(args)
}

/// A value that is not an array.
pub(crate) fn scalar(ctx: &mut Ctx<'_>, expr: &Expr) -> Lit {
    let expr = unwrap_nested(expr);
    match expr {
        Expr::Value(value) => sql_value(ctx, expr, &value.value, false),
        Expr::UnaryOp { op, expr: inner } => signed(ctx, expr, *op, unwrap_nested(inner)),
        Expr::Identifier(ident) if ident.quote_style.is_none() => {
            named_double(&ident.value, false).map_or(Lit::NotLiteral, Lit::Value)
        }
        Expr::TypedString(typed) => typed_string(ctx, expr, typed),
        Expr::Function(function) => call(ctx, expr, function),
        Expr::Array(_) => {
            ctx.error(
                expr.span(),
                "Firestore cannot store an array directly inside an array.",
                None,
            );
            Lit::Bad
        }
        _ => Lit::NotLiteral,
    }
}

/// A value: a scalar, or an array of scalars.
pub(crate) fn value(ctx: &mut Ctx<'_>, expr: &Expr) -> Lit {
    let expr = unwrap_nested(expr);
    let Expr::Array(array) = expr else {
        return scalar(ctx, expr);
    };
    let mut items = Vec::with_capacity(array.elem.len());
    let mut bad = false;
    for element in &array.elem {
        match scalar(ctx, element) {
            Lit::Value(item) => items.push(item),
            Lit::Bad => bad = true,
            Lit::NotLiteral => {
                ctx.error(element.span(), "An array holds literal values only.", None);
                bad = true;
            }
        }
    }
    if bad {
        Lit::Bad
    } else {
        Lit::Value(Value::Array(items))
    }
}

/// `NAN` and `INFINITY`, in any letter case.
fn named_double(word: &str, negative: bool) -> Option<Value> {
    if word.eq_ignore_ascii_case("NAN") && !negative {
        Some(Value::Double(f64::NAN))
    } else if word.eq_ignore_ascii_case("INFINITY") {
        let infinity = if negative {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
        Some(Value::Double(infinity))
    } else {
        None
    }
}

fn signed(ctx: &mut Ctx<'_>, whole: &Expr, op: UnaryOperator, inner: &Expr) -> Lit {
    let negative = match op {
        UnaryOperator::Minus => true,
        UnaryOperator::Plus => false,
        _ => return Lit::NotLiteral,
    };
    match inner {
        Expr::Value(value) if matches!(value.value, ast::Value::Number(..)) => {
            sql_value(ctx, whole, &value.value, negative)
        }
        Expr::Identifier(ident) if ident.quote_style.is_none() => {
            named_double(&ident.value, negative).map_or(Lit::NotLiteral, Lit::Value)
        }
        _ => Lit::NotLiteral,
    }
}

fn sql_value(ctx: &mut Ctx<'_>, at: &Expr, value: &ast::Value, negative: bool) -> Lit {
    match value {
        ast::Value::Number(text, _) => number(ctx, at, text, negative),
        ast::Value::SingleQuotedString(text) | ast::Value::DoubleQuotedString(text) => {
            Lit::Value(Value::String(text.clone()))
        }
        ast::Value::Boolean(flag) => Lit::Value(Value::Boolean(*flag)),
        ast::Value::Null => Lit::Value(Value::Null),
        ast::Value::HexStringLiteral(hex) => bytes(ctx, at, hex),
        _ => {
            ctx.error(
                at.span(),
                "This kind of literal is not available.",
                Some("Strings go in single quotes, bytes are X'00ff'."),
            );
            Lit::Bad
        }
    }
}

/// An integer stays a 64-bit integer; only text with a decimal point or an exponent is a double.
fn number(ctx: &mut Ctx<'_>, at: &Expr, text: &str, negative: bool) -> Lit {
    let signed = if negative {
        format!("-{text}")
    } else {
        text.to_owned()
    };
    if text.contains(['.', 'e', 'E']) {
        return match signed.parse::<f64>() {
            Ok(double) if double.is_finite() => Lit::Value(Value::Double(double)),
            _ => {
                ctx.error(
                    at.span(),
                    "This number is outside the range of a double.",
                    Some("Infinity is written INFINITY or -INFINITY."),
                );
                Lit::Bad
            }
        };
    }
    if let Ok(integer) = signed.parse::<i64>() {
        return Lit::Value(Value::Integer(integer));
    }
    ctx.error(
        at.span(),
        "This integer does not fit in 64 bits, the largest integer Firestore stores.",
        Some("Write it with a decimal point to compare as a double."),
    );
    Lit::Bad
}

fn bytes(ctx: &mut Ctx<'_>, at: &Expr, hex: &str) -> Lit {
    let digits: Option<Vec<u8>> = hex
        .chars()
        .map(|c| c.to_digit(16).and_then(|digit| u8::try_from(digit).ok()))
        .collect();
    match digits {
        Some(digits) if digits.len().is_multiple_of(2) => {
            let bytes = digits
                .chunks(2)
                .map(|pair| pair.iter().fold(0_u8, |byte, digit| (byte << 4) | digit))
                .collect();
            Lit::Value(Value::Bytes(bytes))
        }
        _ => {
            ctx.error(
                at.span(),
                "Bytes are an even number of hex digits, as in X'00ff'.",
                None,
            );
            Lit::Bad
        }
    }
}

fn typed_string(ctx: &mut Ctx<'_>, at: &Expr, typed: &ast::TypedString) -> Lit {
    let text = match (&typed.data_type, &typed.value.value) {
        (DataType::Timestamp(..), ast::Value::SingleQuotedString(text)) => text,
        _ => {
            ctx.error(
                at.span(),
                "The only typed literal is a timestamp.",
                Some("TIMESTAMP '2026-01-01T00:00:00Z'"),
            );
            return Lit::Bad;
        }
    };
    if let Ok(stamp) = Timestamp::parse(text) {
        return Lit::Value(Value::Timestamp(stamp));
    }
    ctx.error(
        at.span(),
        "A timestamp is written in RFC 3339 with a time zone.",
        Some("TIMESTAMP '2026-01-01T00:00:00Z'"),
    );
    Lit::Bad
}

/// `REF('orders/ord_1')` and `GEOPOINT(lat, lng)`.
fn call(ctx: &mut Ctx<'_>, at: &Expr, function: &ast::Function) -> Lit {
    let name = function_name(function).unwrap_or_default();
    let args = plain_args(function).unwrap_or_default();
    match (name.as_str(), args.as_slice()) {
        ("REF", [FunctionArgExpr::Expr(path)]) => reference(ctx, at, path),
        (
            "GEOPOINT",
            [
                FunctionArgExpr::Expr(latitude),
                FunctionArgExpr::Expr(longitude),
            ],
        ) => match (degrees(ctx, latitude), degrees(ctx, longitude)) {
            (Some(latitude), Some(longitude)) => Lit::Value(Value::GeoPoint(GeoPoint {
                latitude,
                longitude,
            })),
            _ => {
                ctx.error(
                    at.span(),
                    "GEOPOINT takes two numbers: latitude, longitude.",
                    None,
                );
                Lit::Bad
            }
        },
        ("REF", _) => {
            ctx.error(
                at.span(),
                "REF takes one document path in quotes.",
                Some("REF('orders/ord_1')"),
            );
            Lit::Bad
        }
        ("GEOPOINT", _) => {
            ctx.error(
                at.span(),
                "GEOPOINT takes two numbers: latitude, longitude.",
                None,
            );
            Lit::Bad
        }
        _ => {
            ctx.error(
                at.span(),
                "Firestore filters have no functions; a filter compares a field with a literal value.",
                Some("Value forms: REF('orders/ord_1'), GEOPOINT(lat, lng), TIMESTAMP '...'."),
            );
            Lit::Bad
        }
    }
}

fn degrees(ctx: &mut Ctx<'_>, expr: &Expr) -> Option<f64> {
    match scalar(ctx, expr) {
        Lit::Value(Value::Double(double)) => Some(double),
        Lit::Value(Value::Integer(integer)) => integer.to_string().parse().ok(),
        _ => None,
    }
}

/// Whether `path` names a document: an even, non-zero number of non-empty segments.
pub(crate) fn is_document_path(path: &str) -> bool {
    let mut segments = 0_usize;
    for segment in path.split('/') {
        if segment.is_empty() {
            return false;
        }
        segments += 1;
    }
    segments > 0 && segments.is_multiple_of(2)
}

fn reference(ctx: &mut Ctx<'_>, at: &Expr, path: &Expr) -> Lit {
    let text = match unwrap_nested(path) {
        Expr::Value(value) => match &value.value {
            ast::Value::SingleQuotedString(text) | ast::Value::DoubleQuotedString(text) => text,
            _ => "",
        },
        _ => "",
    };
    if is_document_path(text) {
        return Lit::Value(Value::Reference(text.to_owned()));
    }
    ctx.error(
        at.span(),
        "REF takes a document path: collection and document IDs in pairs.",
        Some("REF('orders/ord_1')"),
    );
    Lit::Bad
}
