//! The `WHERE` expression to a filter tree, without recursion: an explicit stack of work.

use crate::literal::{self, Lit, function_name, plain_args, unwrap_nested};
use crate::source::Ctx;
use crate::{FieldPath, Filter, Op, UnaryOp};
use ef_value::Value;
use sqlparser::ast::{self, BinaryOperator, Expr, FunctionArgExpr, Spanned};

/// A field named by an expression, if the expression is an identifier.
pub(crate) fn field(ctx: &mut Ctx<'_>, expr: &Expr) -> Option<FieldPath> {
    let expr = unwrap_nested(expr);
    let segments: Vec<String> = match expr {
        Expr::Identifier(ident) => vec![ident.value.clone()],
        Expr::CompoundIdentifier(idents) => idents.iter().map(|i| i.value.clone()).collect(),
        _ => return None,
    };
    match FieldPath::new(segments) {
        Ok(path) => Some(path),
        Err(error) => {
            ctx.error(
                expr.span(),
                &format!("This is not a field path: {error}."),
                None,
            );
            None
        }
    }
}

fn is_field(expr: &Expr) -> bool {
    matches!(
        unwrap_nested(expr),
        Expr::Identifier(_) | Expr::CompoundIdentifier(_)
    )
}

#[derive(Clone, Copy)]
enum Joiner {
    And,
    Or,
}

enum Task<'a> {
    Visit(&'a Expr),
    Join(Joiner),
}

/// The filter for a `WHERE` expression. `None` when something in it was refused (and reported).
pub(crate) fn lower(ctx: &mut Ctx<'_>, root: &Expr) -> Option<Filter> {
    let mut tasks = vec![Task::Visit(root)];
    let mut done: Vec<Option<Filter>> = Vec::new();
    while let Some(task) = tasks.pop() {
        match task {
            Task::Visit(expr) => match unwrap_nested(expr) {
                Expr::BinaryOp { left, op, right }
                    if matches!(op, BinaryOperator::And | BinaryOperator::Or) =>
                {
                    let joiner = if matches!(op, BinaryOperator::And) {
                        Joiner::And
                    } else {
                        Joiner::Or
                    };
                    tasks.push(Task::Join(joiner));
                    tasks.push(Task::Visit(right));
                    tasks.push(Task::Visit(left));
                }
                leaf => done.push(self::leaf(ctx, leaf)),
            },
            Task::Join(joiner) => {
                let right = done.pop().flatten();
                let left = done.pop().flatten();
                done.push(
                    left.zip(right)
                        .map(|(left, right)| join(joiner, left, right)),
                );
            }
        }
    }
    done.pop().flatten()
}

/// Join two filters, splicing in a side that is already the same kind of join.
fn join(joiner: Joiner, left: Filter, right: Filter) -> Filter {
    let mut parts = Vec::new();
    for side in [left, right] {
        match (joiner, side) {
            (Joiner::And, Filter::And(inner)) | (Joiner::Or, Filter::Or(inner)) => {
                parts.extend(inner);
            }
            (_, other) => parts.push(other),
        }
    }
    match joiner {
        Joiner::And => Filter::And(parts),
        Joiner::Or => Filter::Or(parts),
    }
}

fn refuse(ctx: &mut Ctx<'_>, expr: &Expr, message: &str, hint: Option<&str>) -> Option<Filter> {
    ctx.error(expr.span(), message, hint);
    None
}

fn leaf(ctx: &mut Ctx<'_>, expr: &Expr) -> Option<Filter> {
    match expr {
        Expr::BinaryOp { left, op, right } => comparison(ctx, expr, left, op, right),
        Expr::In {
            expr: subject,
            target,
            negated,
            global: false,
        } => match target {
            ast::InTarget::List(list) => in_list(ctx, subject, list, *negated),
            _ => refuse(
                ctx,
                expr,
                "IN takes a list of literal values in parentheses; Firestore has no subqueries.",
                None,
            ),
        },
        Expr::IsNull(subject) => unary(ctx, subject, UnaryOp::IsNull),
        Expr::IsNotNull(subject) => unary(ctx, subject, UnaryOp::IsNotNull),
        Expr::Between {
            expr: subject,
            negated,
            low,
            high,
        } => between(ctx, expr, subject, *negated, low, high),
        Expr::Function(function) => array_test(ctx, expr, function),
        other => refuse_leaf(ctx, other),
    }
}

fn refuse_leaf(ctx: &mut Ctx<'_>, expr: &Expr) -> Option<Filter> {
    let (message, hint) = match expr {
        Expr::Like { .. } | Expr::ILike { .. } | Expr::SimilarTo { .. } | Expr::RLike { .. } => (
            "Firestore has no LIKE or pattern matching.",
            Some("A prefix is a range: name >= 'ab' AND name < 'ac'."),
        ),
        Expr::UnaryOp {
            op: ast::UnaryOperator::Not,
            ..
        } => (
            "Firestore has no NOT over a filter.",
            Some("Use !=, NOT IN or IS NOT NULL on the field."),
        ),
        Expr::In { .. } | Expr::Exists { .. } | Expr::Subquery(_) => {
            ("Firestore has no subqueries.", None)
        }
        Expr::Identifier(_) | Expr::CompoundIdentifier(_) => (
            "A filter compares a field with a value.",
            Some("For a boolean field write: field = TRUE."),
        ),
        _ => (
            "This is not a filter Firestore can run; a filter compares one field with one literal value.",
            None,
        ),
    };
    refuse(ctx, expr, message, hint)
}

const fn comparison_op(op: &BinaryOperator) -> Option<Op> {
    match op {
        BinaryOperator::Eq => Some(Op::Eq),
        BinaryOperator::NotEq => Some(Op::Ne),
        BinaryOperator::Lt => Some(Op::Lt),
        BinaryOperator::LtEq => Some(Op::Le),
        BinaryOperator::Gt => Some(Op::Gt),
        BinaryOperator::GtEq => Some(Op::Ge),
        _ => None,
    }
}

/// The operator that says the same with its sides swapped.
const fn mirrored(op: Op) -> Op {
    match op {
        Op::Lt => Op::Gt,
        Op::Le => Op::Ge,
        Op::Gt => Op::Lt,
        Op::Ge => Op::Le,
        other => other,
    }
}

fn comparison(
    ctx: &mut Ctx<'_>,
    whole: &Expr,
    left: &Expr,
    op: &BinaryOperator,
    right: &Expr,
) -> Option<Filter> {
    let Some(op) = comparison_op(op) else {
        return refuse(
            ctx,
            whole,
            "Firestore filters have no arithmetic or other operators; a filter compares a field with a literal value.",
            None,
        );
    };
    // `5 < total` reads the same as `total > 5`.
    let (subject, operand, op) = if !is_field(left) && is_field(right) {
        (right, left, mirrored(op))
    } else {
        (left, right, op)
    };
    if !is_field(subject) {
        return refuse_side(ctx, subject, "The left side of a comparison is a field.");
    }
    let value = match literal::value(ctx, operand) {
        Lit::Value(value) => Some(value),
        Lit::Bad => None,
        Lit::NotLiteral if is_field(operand) => refuse(
            ctx,
            operand,
            "Firestore cannot compare two fields; the right side is a literal value.",
            Some("A string goes in single quotes: status = 'paid'."),
        )
        .and(None),
        Lit::NotLiteral => refuse_side(
            ctx,
            operand,
            "The right side of a comparison is a literal value.",
        )
        .and(None),
    };
    let path = field(ctx, subject)?;
    Some(field_filter(path, op, value?))
}

/// Refuse one side of a comparison, saying what was written there when that is clearer.
fn refuse_side(ctx: &mut Ctx<'_>, side: &Expr, fallback: &str) -> Option<Filter> {
    let message = match unwrap_nested(side) {
        Expr::Subquery(_) => "Firestore has no subqueries.",
        Expr::BinaryOp { .. } | Expr::UnaryOp { .. } => {
            "Firestore filters have no arithmetic; a filter compares a field with a literal value."
        }
        Expr::Function(_) => "Firestore filters cannot apply a function to a field.",
        _ => fallback,
    };
    refuse(ctx, side, message, None)
}

/// Equality with `NULL` or `NAN` is a unary test in Firestore.
fn field_filter(path: FieldPath, op: Op, value: Value) -> Filter {
    let nan = matches!(value, Value::Double(double) if double.is_nan());
    let unary = match (op, &value) {
        (Op::Eq, Value::Null) => Some(UnaryOp::IsNull),
        (Op::Ne, Value::Null) => Some(UnaryOp::IsNotNull),
        (Op::Eq, _) if nan => Some(UnaryOp::IsNan),
        (Op::Ne, _) if nan => Some(UnaryOp::IsNotNan),
        _ => None,
    };
    match unary {
        Some(op) => Filter::Unary { path, op },
        None => Filter::Field { path, op, value },
    }
}

fn subject_field(ctx: &mut Ctx<'_>, subject: &Expr) -> Option<FieldPath> {
    if is_field(subject) {
        return field(ctx, subject);
    }
    ctx.error(subject.span(), "This must be a field.", None);
    None
}

fn unary(ctx: &mut Ctx<'_>, subject: &Expr, op: UnaryOp) -> Option<Filter> {
    let path = subject_field(ctx, subject)?;
    Some(Filter::Unary { path, op })
}

fn in_list(ctx: &mut Ctx<'_>, subject: &Expr, list: &[Expr], negated: bool) -> Option<Filter> {
    let path = subject_field(ctx, subject);
    let mut values = Vec::with_capacity(list.len());
    let mut bad = false;
    for item in list {
        match literal::value(ctx, item) {
            Lit::Value(value) => values.push(value),
            Lit::Bad => bad = true,
            Lit::NotLiteral => {
                ctx.error(item.span(), "An IN list holds literal values only.", None);
                bad = true;
            }
        }
    }
    if bad {
        return None;
    }
    let op = if negated { Op::NotIn } else { Op::In };
    Some(Filter::Field {
        path: path?,
        op,
        value: Value::Array(values),
    })
}

fn between(
    ctx: &mut Ctx<'_>,
    whole: &Expr,
    subject: &Expr,
    negated: bool,
    low: &Expr,
    high: &Expr,
) -> Option<Filter> {
    if negated {
        return refuse(
            ctx,
            whole,
            "Firestore has no NOT BETWEEN.",
            Some("Write it as: field < low OR field > high."),
        );
    }
    let path = subject_field(ctx, subject);
    let mut bounds = Vec::with_capacity(2);
    for (bound, op) in [(low, Op::Ge), (high, Op::Le)] {
        match literal::scalar(ctx, bound) {
            Lit::Value(value) => bounds.push((op, value)),
            Lit::Bad => {}
            Lit::NotLiteral => ctx.error(bound.span(), "A BETWEEN bound is a literal value.", None),
        }
    }
    let path = path?;
    if bounds.len() != 2 {
        return None;
    }
    let parts = bounds
        .into_iter()
        .map(|(op, value)| Filter::Field {
            path: path.clone(),
            op,
            value,
        })
        .collect();
    Some(Filter::And(parts))
}

/// `ARRAY_CONTAINS(field, value)` and `ARRAY_CONTAINS_ANY(field, [..])`.
fn array_test(ctx: &mut Ctx<'_>, whole: &Expr, function: &ast::Function) -> Option<Filter> {
    let name = function_name(function).unwrap_or_default();
    let op = match name.as_str() {
        "ARRAY_CONTAINS" => Op::ArrayContains,
        "ARRAY_CONTAINS_ANY" => Op::ArrayContainsAny,
        _ => {
            return refuse(
                ctx,
                whole,
                "Firestore filters have no functions other than ARRAY_CONTAINS and ARRAY_CONTAINS_ANY.",
                None,
            );
        }
    };
    let args = plain_args(function).unwrap_or_default();
    let [
        FunctionArgExpr::Expr(subject),
        FunctionArgExpr::Expr(operand),
    ] = args.as_slice()
    else {
        return refuse(
            ctx,
            whole,
            "This takes a field and a value.",
            Some("ARRAY_CONTAINS(tags, 'new') or ARRAY_CONTAINS_ANY(tags, ['new', 'sale'])"),
        );
    };
    let path = subject_field(ctx, subject);
    let value = match (op, literal::value(ctx, operand)) {
        (Op::ArrayContainsAny, Lit::Value(value @ Value::Array(_))) => Some(value),
        (Op::ArrayContainsAny, Lit::Value(_)) => refuse(
            ctx,
            operand,
            "ARRAY_CONTAINS_ANY takes a list of values in square brackets.",
            Some("ARRAY_CONTAINS_ANY(tags, ['new', 'sale'])"),
        )
        .and(None),
        (_, Lit::Value(Value::Array(_))) => refuse(
            ctx,
            operand,
            "ARRAY_CONTAINS takes one value; an array cannot hold an array.",
            Some("For several values use ARRAY_CONTAINS_ANY."),
        )
        .and(None),
        (_, Lit::Value(value)) => Some(value),
        (_, Lit::Bad) => None,
        (_, Lit::NotLiteral) => refuse(
            ctx,
            operand,
            "The second argument is a literal value.",
            None,
        )
        .and(None),
    };
    Some(Filter::Field {
        path: path?,
        op,
        value: value?,
    })
}
