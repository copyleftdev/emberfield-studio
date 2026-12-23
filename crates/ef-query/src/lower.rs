//! One parsed statement to a [`Query`], clause by clause. Every clause Firestore cannot run is
//! reported where it is written.

use crate::dialect::FirestoreSql;
use crate::filter;
use crate::literal::{function_name, is_document_path, plain_args, unwrap_nested};
use crate::source::Ctx;
use crate::{Aggregate, AggregateKind, Diagnostic, FieldPath, Order, Projection, Query, Source};
use sqlparser::ast::{
    self, Expr, FunctionArg, FunctionArgExpr, GroupByExpr, LimitClause, OrderByKind, OrderBySort,
    SelectItem, SetExpr, Spanned, Statement, TableFactor,
};
use sqlparser::parser::Parser;
use sqlparser::tokenizer::Span;

/// How deeply the parser may nest. [P] sqlparser's own default (`DEFAULT_REMAINING_DEPTH`), set
/// here because the crate's stack-growing guard is switched off for the browser build.
const PARSER_DEPTH: usize = 50;

/// The most aggregates one query may carry. [P] `docs/research/firestore-capabilities.md` §1,
/// from `google/firestore/v1/query.proto`: "one to five aggregations per query".
pub(crate) const MAX_AGGREGATES: usize = 5;

pub(crate) fn parse(sql: &str) -> Result<Query, Vec<Diagnostic>> {
    let mut ctx = Ctx::new(sql);
    if sql.trim().is_empty() {
        ctx.whole("Write a query.", Some("SELECT * FROM orders LIMIT 50"));
        return Err(ctx.finish());
    }
    let parsed = Parser::new(&FirestoreSql)
        .with_recursion_limit(PARSER_DEPTH)
        .try_with_sql(sql)
        .and_then(|mut parser| parser.parse_statements());
    let query = match parsed {
        Ok(statements) => statement(&mut ctx, &statements),
        Err(error) => {
            ctx.parser_error(&error);
            None
        }
    };
    match query {
        Some(query) if ctx.is_clean() => Ok(query),
        _ => {
            if ctx.is_clean() {
                ctx.whole("This is not a query Firestore can run.", None);
            }
            Err(ctx.finish())
        }
    }
}

fn statement(ctx: &mut Ctx<'_>, statements: &[Statement]) -> Option<Query> {
    let Some((first, rest)) = statements.split_first() else {
        ctx.whole("Write a query.", Some("SELECT * FROM orders LIMIT 50"));
        return None;
    };
    if let Some(extra) = rest.first() {
        ctx.error(extra.span(), "One statement at a time.", None);
    }
    let Statement::Query(query) = first else {
        ctx.error(first.span(), "Only SELECT statements are queries.", None);
        return None;
    };
    query_parts(ctx, query)
}

fn query_parts(ctx: &mut Ctx<'_>, query: &ast::Query) -> Option<Query> {
    refuse_query_clauses(ctx, query);
    let SetExpr::Select(select) = query.body.as_ref() else {
        ctx.error(
            query.body.span(),
            "Firestore runs one SELECT; UNION, INTERSECT, EXCEPT and VALUES are not available.",
            None,
        );
        return None;
    };
    refuse_select_clauses(ctx, select);
    let source = source(ctx, select);
    let projection = projection(ctx, &select.projection);
    let filter = select
        .selection
        .as_ref()
        .map(|expr| filter::lower(ctx, expr));
    let order_by = order_by(ctx, query.order_by.as_ref());
    let (limit, offset) = limits(ctx, query.limit_clause.as_ref());
    Some(Query {
        source: source?,
        projection: projection?,
        filter: filter.flatten(),
        order_by,
        limit,
        offset,
    })
}

fn refuse_query_clauses(ctx: &mut Ctx<'_>, query: &ast::Query) {
    if query.with.is_some() {
        ctx.at_keywords(
            &["WITH"],
            "Firestore has no WITH clause or subqueries.",
            None,
        );
    }
    if query.fetch.is_some() {
        ctx.at_keywords(&["FETCH"], "FETCH is not available.", Some("Use LIMIT n."));
    }
    let other = !query.locks.is_empty()
        || query.for_clause.is_some()
        || query.settings.is_some()
        || query.format_clause.is_some()
        || !query.pipe_operators.is_empty();
    if other {
        ctx.whole("This query has a clause Firestore does not have.", None);
    }
}

fn refuse_select_clauses(ctx: &mut Ctx<'_>, select: &ast::Select) {
    if matches!(
        select.distinct,
        Some(ast::Distinct::Distinct | ast::Distinct::On(_))
    ) {
        ctx.at_keywords(&["DISTINCT"], "Firestore queries have no DISTINCT.", None);
    }
    let grouped = !matches!(&select.group_by, GroupByExpr::Expressions(by, with) if by.is_empty() && with.is_empty());
    if grouped {
        ctx.at_keywords(
            &["GROUP", "BY"],
            "Firestore has no GROUP BY; an aggregate runs over every matching document.",
            None,
        );
    }
    if select.having.is_some() {
        ctx.at_keywords(&["HAVING"], "Firestore has no HAVING.", None);
    }
    if select.into.is_some() {
        ctx.at_keywords(&["INTO"], "A query cannot write its result anywhere.", None);
    }
    if select.top.is_some() {
        ctx.at_keywords(&["TOP"], "TOP is not available.", Some("Use LIMIT n."));
    }
    let other = !select.lateral_views.is_empty()
        || select.prewhere.is_some()
        || !select.connect_by.is_empty()
        || !select.cluster_by.is_empty()
        || !select.distribute_by.is_empty()
        || !select.sort_by.is_empty()
        || !select.named_window.is_empty()
        || select.qualify.is_some()
        || select.value_table_mode.is_some()
        || select.exclude.is_some()
        || select.select_modifiers.is_some()
        || !select.optimizer_hints.is_empty();
    if other {
        ctx.whole("This query has a clause Firestore does not have.", None);
    }
}

const FROM_HINT: &str = "FROM orders, FROM `orders/ord_1/items` or FROM COLLECTION_GROUP(items)";

fn source(ctx: &mut Ctx<'_>, select: &ast::Select) -> Option<Source> {
    let Some((table, more)) = select.from.split_first() else {
        ctx.whole("A query reads from a collection.", Some(FROM_HINT));
        return None;
    };
    let join = more
        .first()
        .map(Spanned::span)
        .or_else(|| table.joins.first().map(Spanned::span));
    if let Some(span) = join {
        ctx.error(
            span,
            "Firestore reads one collection per query; there are no joins.",
            None,
        );
    }
    relation(ctx, &table.relation)
}

fn relation(ctx: &mut Ctx<'_>, relation: &TableFactor) -> Option<Source> {
    let span = relation.span();
    let TableFactor::Table {
        name,
        alias,
        args,
        with_hints,
        version,
        partitions,
        json_path,
        sample,
        ..
    } = relation
    else {
        ctx.error(span, "FROM takes a collection.", Some(FROM_HINT));
        return None;
    };
    let extras = !with_hints.is_empty()
        || version.is_some()
        || !partitions.is_empty()
        || json_path.is_some()
        || sample.is_some();
    if extras {
        ctx.error(
            span,
            "FROM takes a collection and nothing else.",
            Some(FROM_HINT),
        );
    }
    if let Some(alias) = alias {
        ctx.error(
            alias.name.span,
            "A collection takes no alias; fields are named directly.",
            None,
        );
    }
    let [ast::ObjectNamePart::Identifier(ident)] = name.0.as_slice() else {
        ctx.error(
            name.span(),
            "A collection path, or an ID with a dot in it, goes in backticks.",
            Some(FROM_HINT),
        );
        return None;
    };
    let group = ident.quote_style.is_none() && ident.value.eq_ignore_ascii_case("COLLECTION_GROUP");
    match args {
        Some(args) if group => collection_group(ctx, span, &args.args),
        Some(_) => {
            ctx.error(span, "FROM takes a collection.", Some(FROM_HINT));
            None
        }
        None => collection(ctx, ident),
    }
}

fn collection(ctx: &mut Ctx<'_>, ident: &ast::Ident) -> Option<Source> {
    let path = ident.value.as_str();
    let segments: Vec<&str> = path.split('/').collect();
    let valid =
        segments.iter().all(|segment| !segment.is_empty()) && !segments.len().is_multiple_of(2);
    let (Some((id, parents)), true) = (segments.split_last(), valid) else {
        ctx.error(
            ident.span,
            "This is not a collection path: collection and document IDs alternate, ending in a collection.",
            Some(FROM_HINT),
        );
        return None;
    };
    Some(Source {
        parent: Some(parents.join("/")).filter(|parent| !parent.is_empty()),
        collection_id: (*id).to_owned(),
        all_descendants: false,
    })
}

/// The text of an argument that is a bare word, a backticked word or a quoted string.
fn word_or_string(arg: &FunctionArg) -> Option<&str> {
    let FunctionArg::Unnamed(FunctionArgExpr::Expr(expr)) = arg else {
        return None;
    };
    match unwrap_nested(expr) {
        Expr::Identifier(ident) => Some(ident.value.as_str()),
        Expr::Value(value) => match &value.value {
            ast::Value::SingleQuotedString(text) | ast::Value::DoubleQuotedString(text) => {
                Some(text)
            }
            _ => None,
        },
        _ => None,
    }
}

fn collection_group(ctx: &mut Ctx<'_>, span: Span, args: &[FunctionArg]) -> Option<Source> {
    let (id, parent) = match args {
        [id] => (word_or_string(id), None),
        [id, parent] => (
            word_or_string(id),
            Some(word_or_string(parent).unwrap_or_default()),
        ),
        _ => (None, None),
    };
    let id = id.filter(|id| !id.is_empty() && !id.contains('/'));
    let parent_valid = parent.is_none_or(is_document_path);
    let (Some(id), true) = (id, parent_valid) else {
        ctx.error(
            span,
            "COLLECTION_GROUP takes a collection ID, and optionally the path of a document to stay under.",
            Some("COLLECTION_GROUP(items) or COLLECTION_GROUP(items, 'orders/ord_1')"),
        );
        return None;
    };
    Some(Source {
        parent: parent.map(str::to_owned),
        collection_id: id.to_owned(),
        all_descendants: true,
    })
}

enum Item {
    Star,
    Field(FieldPath),
    Aggregate(Aggregate),
}

fn projection(ctx: &mut Ctx<'_>, items: &[SelectItem]) -> Option<Projection> {
    let mut stars = 0_usize;
    let mut fields = Vec::new();
    let mut aggregates = Vec::new();
    let mut bad = false;
    for item in items {
        match select_item(ctx, item) {
            Some(Item::Star) => stars += 1,
            Some(Item::Field(path)) => fields.push(path),
            Some(Item::Aggregate(aggregate)) => aggregates.push(aggregate),
            None => bad = true,
        }
    }
    let span = items.first().map_or_else(Span::empty, Spanned::span);
    let span = items.last().map_or(span, |last| span.union(&last.span()));
    let kinds = usize::from(stars > 0)
        + usize::from(!fields.is_empty())
        + usize::from(!aggregates.is_empty());
    if kinds > 1 || stars > 1 {
        ctx.error(
            span,
            "SELECT takes *, or a list of fields, or aggregates: not a mix.",
            Some("Aggregates return no documents, so they cannot sit beside fields."),
        );
        return None;
    }
    if bad {
        return None;
    }
    if aggregates.is_empty() {
        return Some(if fields.is_empty() {
            Projection::All
        } else {
            Projection::Fields(fields)
        });
    }
    check_aggregates(ctx, span, &aggregates).then_some(Projection::Aggregates(aggregates))
}

fn check_aggregates(ctx: &mut Ctx<'_>, span: Span, aggregates: &[Aggregate]) -> bool {
    let mut ok = true;
    if aggregates.len() > MAX_AGGREGATES {
        ctx.error(span, "A query carries at most five aggregates.", None);
        ok = false;
    }
    let mut aliases: Vec<&str> = aggregates.iter().map(|a| a.alias.as_str()).collect();
    aliases.sort_unstable();
    if aliases.windows(2).any(|pair| pair.first() == pair.last()) {
        ctx.error(
            span,
            "Two aggregates have the same name.",
            Some("Name each one: SUM(total) AS revenue."),
        );
        ok = false;
    }
    ok
}

fn select_item(ctx: &mut Ctx<'_>, item: &SelectItem) -> Option<Item> {
    match item {
        SelectItem::Wildcard(options) if *options == ast::WildcardAdditionalOptions::default() => {
            Some(Item::Star)
        }
        SelectItem::UnnamedExpr(Expr::Function(function)) => {
            aggregate(ctx, item.span(), function, None).map(Item::Aggregate)
        }
        SelectItem::ExprWithAlias {
            expr: Expr::Function(function),
            alias,
        } => aggregate(ctx, item.span(), function, Some(alias)).map(Item::Aggregate),
        SelectItem::UnnamedExpr(expr @ (Expr::Identifier(_) | Expr::CompoundIdentifier(_))) => {
            filter::field(ctx, expr).map(Item::Field)
        }
        SelectItem::ExprWithAlias { alias, .. } => {
            ctx.error(
                alias.span,
                "Firestore returns fields under their own names; only aggregates take AS.",
                None,
            );
            None
        }
        _ => {
            ctx.error(
                item.span(),
                "SELECT takes *, field names, or the aggregates COUNT(*), SUM(field) and AVG(field).",
                Some("A field whose name is not a plain word goes in backticks."),
            );
            None
        }
    }
}

fn aggregate(
    ctx: &mut Ctx<'_>,
    span: Span,
    function: &ast::Function,
    alias: Option<&ast::Ident>,
) -> Option<Aggregate> {
    let name = function_name(function).unwrap_or_default();
    let args = plain_args(function).unwrap_or_default();
    let kind = match (name.as_str(), args.as_slice()) {
        ("COUNT", [FunctionArgExpr::Wildcard]) => Some(AggregateKind::Count),
        ("SUM", [FunctionArgExpr::Expr(expr)]) => filter::field(ctx, expr).map(AggregateKind::Sum),
        ("AVG", [FunctionArgExpr::Expr(expr)]) => filter::field(ctx, expr).map(AggregateKind::Avg),
        _ => None,
    };
    let Some(kind) = kind else {
        ctx.error(
            span,
            "The aggregates are COUNT(*), SUM(field) and AVG(field); there are no other functions.",
            None,
        );
        return None;
    };
    let alias = alias.map_or_else(|| default_alias(&kind), |alias| alias.value.clone());
    if alias.is_empty() {
        ctx.error(span, "An aggregate name cannot be empty.", None);
        return None;
    }
    Some(Aggregate { kind, alias })
}

fn default_alias(kind: &AggregateKind) -> String {
    match kind {
        AggregateKind::Count => "count".to_owned(),
        AggregateKind::Sum(path) => format!("sum_{}", path.segments().join("_")),
        AggregateKind::Avg(path) => format!("avg_{}", path.segments().join("_")),
    }
}

fn order_by(ctx: &mut Ctx<'_>, order_by: Option<&ast::OrderBy>) -> Vec<Order> {
    let Some(order_by) = order_by else {
        return Vec::new();
    };
    if order_by.interpolate.is_some() {
        ctx.at_keywords(&["INTERPOLATE"], "INTERPOLATE is not available.", None);
    }
    let OrderByKind::Expressions(terms) = &order_by.kind else {
        ctx.at_keywords(&["ORDER", "BY"], "ORDER BY takes field names.", None);
        return Vec::new();
    };
    let mut orders = Vec::with_capacity(terms.len());
    for term in terms {
        let descending = match &term.options.sort {
            None | Some(OrderBySort::Asc) => false,
            Some(OrderBySort::Desc) => true,
            Some(OrderBySort::Using(_)) => {
                ctx.error(term.span(), "ORDER BY takes ASC or DESC.", None);
                false
            }
        };
        if term.options.nulls_first.is_some() || term.with_fill.is_some() {
            ctx.error(
                term.span(),
                "Firestore fixes where nulls sort: first ascending, last descending. NULLS FIRST and NULLS LAST are not available.",
                None,
            );
        }
        if !matches!(
            unwrap_nested(&term.expr),
            Expr::Identifier(_) | Expr::CompoundIdentifier(_)
        ) {
            ctx.error(
                term.expr.span(),
                "ORDER BY takes field names, not expressions.",
                None,
            );
            continue;
        }
        if let Some(path) = filter::field(ctx, &term.expr) {
            orders.push(Order { path, descending });
        }
    }
    orders
}

/// A whole number in a `LIMIT` or `OFFSET`, at least `least`.
fn count(ctx: &mut Ctx<'_>, expr: &Expr, least: i32, message: &str) -> Option<i32> {
    let number = match unwrap_nested(expr) {
        Expr::Value(value) => match &value.value {
            ast::Value::Number(text, _) => text.parse::<i32>().ok(),
            _ => None,
        },
        _ => None,
    };
    let number = number.filter(|number| *number >= least);
    if number.is_none() {
        ctx.error(expr.span(), message, None);
    }
    number
}

fn limits(ctx: &mut Ctx<'_>, clause: Option<&LimitClause>) -> (Option<i32>, Option<i32>) {
    match clause {
        None => (None, None),
        Some(LimitClause::LimitOffset {
            limit,
            offset,
            limit_by,
        }) => {
            if !limit_by.is_empty() {
                ctx.at_keywords(&["LIMIT"], "LIMIT BY is not available.", None);
            }
            let limit = limit.as_ref().and_then(|expr| {
                count(
                    ctx,
                    expr,
                    1,
                    "LIMIT is a whole number from 1 to 2147483647.",
                )
            });
            let offset = offset.as_ref().and_then(|offset| {
                count(
                    ctx,
                    &offset.value,
                    0,
                    "OFFSET is a whole number from 0 to 2147483647.",
                )
            });
            (limit, offset)
        }
        Some(LimitClause::OffsetCommaLimit { .. }) => {
            ctx.at_keywords(&["LIMIT"], "Write LIMIT n OFFSET m.", None);
            (None, None)
        }
    }
}
