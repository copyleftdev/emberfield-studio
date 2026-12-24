//! Running an `ef-query` query: the typed query becomes a `StructuredQuery`, and the answer comes
//! back as typed documents with whatever the server said about the cost.

use crate::client::{Client, Document, Target, document_from_proto, timestamp};
use crate::convert::{fields_from_proto, to_proto};
use crate::{ConvertError, Error};
use ef_query::{AggregateKind, Filter, Op, Projection, Query, UnaryOp};
use ef_value::{Fields, Timestamp, Value};
use gcloud_sdk::google::firestore::v1 as pb;
use pb::structured_query as sq;

/// What the server reported about running a query. Present only when the server sent it: the
/// emulator does not, and nothing here is ever estimated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stats {
    /// Billed read operations.
    pub read_operations: i64,
    /// Results returned.
    pub results_returned: i64,
    /// Server-side execution time in microseconds, if stated.
    pub execution_micros: Option<i64>,
    /// The indexes the plan used, each as the server described it.
    pub indexes_used: Vec<String>,
}

/// The answer to one query run.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryRun {
    /// The documents, in the server's order. Empty for an aggregation.
    pub documents: Vec<Document>,
    /// The aggregate values by alias, for an aggregation.
    pub aggregates: Option<Fields>,
    /// The limit that was sent, if any.
    pub limit: Option<i32>,
    /// The snapshot time the server read at, if it said.
    pub read_time: Option<Timestamp>,
    /// What the server reported about the cost, if it did.
    pub stats: Option<Stats>,
}

fn field(path: &ef_query::FieldPath) -> sq::FieldReference {
    sq::FieldReference {
        field_path: path.to_string(),
    }
}

/// A literal as the server wants it: a relative reference becomes a full resource name.
pub(crate) fn literal(value: &Value, target: &Target) -> Result<pb::Value, ConvertError> {
    let absolute = |path: &str| {
        if path.starts_with("projects/") {
            Value::Reference(path.to_owned())
        } else {
            Value::Reference(target.resource(path))
        }
    };
    let resolved = match value {
        Value::Reference(path) => absolute(path),
        // Firestore arrays cannot hold arrays, so one level is all there is.
        Value::Array(items) => Value::Array(
            items
                .iter()
                .map(|item| match item {
                    Value::Reference(path) => absolute(path),
                    other => other.clone(),
                })
                .collect(),
        ),
        other => other.clone(),
    };
    to_proto(&resolved)
}

fn leaf(filter: &Filter, target: &Target) -> Result<Option<sq::Filter>, ConvertError> {
    let filter_type = match filter {
        Filter::Field { path, op, value } => {
            let op = match op {
                Op::Lt => sq::field_filter::Operator::LessThan,
                Op::Le => sq::field_filter::Operator::LessThanOrEqual,
                Op::Gt => sq::field_filter::Operator::GreaterThan,
                Op::Ge => sq::field_filter::Operator::GreaterThanOrEqual,
                Op::Eq => sq::field_filter::Operator::Equal,
                Op::Ne => sq::field_filter::Operator::NotEqual,
                Op::ArrayContains => sq::field_filter::Operator::ArrayContains,
                Op::ArrayContainsAny => sq::field_filter::Operator::ArrayContainsAny,
                Op::In => sq::field_filter::Operator::In,
                Op::NotIn => sq::field_filter::Operator::NotIn,
            };
            sq::filter::FilterType::FieldFilter(sq::FieldFilter {
                field: Some(field(path)),
                op: op.into(),
                value: Some(literal(value, target)?),
            })
        }
        Filter::Unary { path, op } => {
            let op = match op {
                UnaryOp::IsNull => sq::unary_filter::Operator::IsNull,
                UnaryOp::IsNotNull => sq::unary_filter::Operator::IsNotNull,
                UnaryOp::IsNan => sq::unary_filter::Operator::IsNan,
                UnaryOp::IsNotNan => sq::unary_filter::Operator::IsNotNan,
            };
            sq::filter::FilterType::UnaryFilter(sq::UnaryFilter {
                op: op.into(),
                operand_type: Some(sq::unary_filter::OperandType::Field(field(path))),
            })
        }
        Filter::And(_) | Filter::Or(_) => return Ok(None),
    };
    Ok(Some(sq::Filter {
        filter_type: Some(filter_type),
    }))
}

/// A join being built: its operator, the children still to visit, and those already built.
struct Join<'a> {
    and: bool,
    rest: core::slice::Iter<'a, Filter>,
    built: Vec<sq::Filter>,
}

impl Join<'_> {
    fn finish(self) -> sq::Filter {
        let op = if self.and {
            sq::composite_filter::Operator::And
        } else {
            sq::composite_filter::Operator::Or
        };
        sq::Filter {
            filter_type: Some(sq::filter::FilterType::CompositeFilter(
                sq::CompositeFilter {
                    op: op.into(),
                    filters: self.built,
                },
            )),
        }
    }
}

/// The filter tree as a proto, walked with an explicit stack: each step either opens a join,
/// builds a leaf, or closes a join, so the loop ends after two steps per node.
fn filter_to_proto(root: &Filter, target: &Target) -> Result<sq::Filter, ConvertError> {
    let mut stack: Vec<Join<'_>> = Vec::new();
    let mut visit = Some(root);
    let mut done: Option<sq::Filter> = None;
    loop {
        if let Some(node) = visit.take() {
            match node {
                Filter::And(children) | Filter::Or(children) => stack.push(Join {
                    and: matches!(node, Filter::And(_)),
                    rest: children.iter(),
                    built: Vec::with_capacity(children.len()),
                }),
                other => done = leaf(other, target)?,
            }
        }
        let Some(top) = stack.last_mut() else {
            // Nothing is open: the last thing built is the whole filter. A root with nothing in
            // it cannot come from the parser; it is reported as a value with no type.
            return done.ok_or(ConvertError::Unset);
        };
        top.built.extend(done.take());
        match top.rest.next() {
            Some(child) => visit = Some(child),
            None => done = stack.pop().map(Join::finish),
        }
    }
}

/// Where the page after `after` starts: that document's value for every term of `orders`, which
/// must be the query's full order ([`ef_query::page_order`]).
fn cursor_after(orders: &[ef_query::Order], after: &Document) -> Result<pb::Cursor, Error> {
    let fields = Value::Map(after.fields.clone());
    let mut values = Vec::with_capacity(orders.len());
    for order in orders {
        let value = if matches!(order.path.segments(), [only] if only == ef_query::NAME) {
            Value::Reference(after.name.clone())
        } else {
            fields.get(&order.path).cloned().ok_or_else(|| {
                Error::Endpoint(format!(
                    "The next page starts after the last document's value for {}, which is not \
                     in the result. Add it to the SELECT list.",
                    order.path
                ))
            })?
        };
        values.push(to_proto(&value)?);
    }
    Ok(pb::Cursor {
        values,
        before: false,
    })
}

/// The parent resource and the `StructuredQuery` for `query`, with its full order written out.
/// With `after`, it starts after that document and its `OFFSET` is not applied again.
pub(crate) fn structured(
    query: &Query,
    target: &Target,
    limit: Option<i32>,
    after: Option<&Document>,
) -> Result<(String, pb::StructuredQuery), Error> {
    let parent = query
        .source
        .parent
        .as_deref()
        .map_or_else(|| target.documents_root(), |p| target.resource(p));
    let select = match &query.projection {
        Projection::Fields(paths) => Some(sq::Projection {
            fields: paths.iter().map(field).collect(),
        }),
        Projection::All | Projection::Aggregates(_) => None,
    };
    // The full order is always written out, the document name last. A Standard edition
    // database applies the same order by itself; an Enterprise edition one returns an unordered
    // query in no fixed order, and the next page's cursor would then repeat and skip documents.
    // An aggregation has no rows to order.
    let orders = match (&query.projection, after) {
        (Projection::Aggregates(_), None) => query.order_by.clone(),
        _ => ef_query::page_order(query),
    };
    let start_at = after
        .map(|after| cursor_after(&orders, after))
        .transpose()?;
    let order_by = orders
        .iter()
        .map(|order| sq::Order {
            field: Some(field(&order.path)),
            direction: if order.descending {
                sq::Direction::Descending.into()
            } else {
                sq::Direction::Ascending.into()
            },
        })
        .collect();
    let structured = pb::StructuredQuery {
        select,
        from: vec![sq::CollectionSelector {
            collection_id: query.source.collection_id.clone(),
            all_descendants: query.source.all_descendants,
        }],
        r#where: query
            .filter
            .as_ref()
            .map(|f| filter_to_proto(f, target))
            .transpose()?,
        order_by,
        limit,
        start_at,
        offset: if after.is_some() {
            0
        } else {
            query.offset.unwrap_or(0)
        },
        ..Default::default()
    };
    Ok((parent, structured))
}

fn aggregations(query: &Query) -> Vec<pb::structured_aggregation_query::Aggregation> {
    use pb::structured_aggregation_query::aggregation as agg;
    let Projection::Aggregates(list) = &query.projection else {
        return Vec::new();
    };
    list.iter()
        .map(|aggregate| pb::structured_aggregation_query::Aggregation {
            alias: aggregate.alias.clone(),
            operator: Some(match &aggregate.kind {
                AggregateKind::Count => agg::Operator::Count(agg::Count { up_to: None }),
                AggregateKind::Sum(path) => agg::Operator::Sum(agg::Sum {
                    field: Some(field(path)),
                }),
                AggregateKind::Avg(path) => agg::Operator::Avg(agg::Avg {
                    field: Some(field(path)),
                }),
            }),
        })
        .collect()
}

fn stats(metrics: pb::ExplainMetrics) -> Option<Stats> {
    let execution = metrics.execution_stats?;
    let indexes_used = metrics
        .plan_summary
        .map(|plan| plan.indexes_used)
        .unwrap_or_default()
        .into_iter()
        .map(|index| {
            let mut parts = Vec::new();
            for (key, value) in index.fields {
                if let Some(prost_types::value::Kind::StringValue(text)) = value.kind {
                    parts.push(format!("{key}: {text}"));
                }
            }
            parts.join(", ")
        })
        .collect();
    let execution_micros = execution.execution_duration.map(|d| {
        d.seconds
            .saturating_mul(1_000_000)
            .saturating_add(i64::from(d.nanos) / 1000)
    });
    Some(Stats {
        read_operations: execution.read_operations,
        results_returned: execution.results_returned,
        execution_micros,
        indexes_used,
    })
}

/// Ask the server to run the query and say what it cost. With `analyze` the query runs and is
/// billed exactly as without it, and the metrics come with the results.
const EXPLAIN: Option<pb::ExplainOptions> = Some(pb::ExplainOptions { analyze: true });

impl Client {
    /// Run `query`. A query with no `LIMIT` is sent with `default_limit`; an aggregation is sent
    /// as written.
    ///
    /// # Errors
    /// The server refused (a missing index arrives as a failed precondition whose message holds
    /// the link that creates it), or a value could not be converted.
    pub async fn run(&mut self, query: &Query, default_limit: i32) -> Result<QueryRun, Error> {
        self.run_after(query, default_limit, None).await
    }

    /// Run `query` like [`Client::run`], starting after the document `after`: the next page,
    /// when `after` is the last document of the page before. `after` must hold every field the
    /// results are ordered by.
    ///
    /// # Errors
    /// As [`Client::run`]; also when `after` lacks an ordered field, or the query is an
    /// aggregation, which has no pages.
    pub async fn run_after(
        &mut self,
        query: &Query,
        default_limit: i32,
        after: Option<&Document>,
    ) -> Result<QueryRun, Error> {
        if matches!(query.projection, Projection::Aggregates(_)) {
            if after.is_some() {
                return Err(Error::Endpoint("An aggregation has no pages.".to_owned()));
            }
            return self.run_aggregation(query).await;
        }
        let limit = Some(query.limit.unwrap_or(default_limit));
        let (parent, structured_query) = structured(query, &self.target, limit, after)?;
        let request = pb::RunQueryRequest {
            parent,
            explain_options: EXPLAIN,
            query_type: Some(pb::run_query_request::QueryType::StructuredQuery(
                structured_query,
            )),
            ..Default::default()
        };
        let request = self.query_request(request).await?;
        let mut stream = self.grpc.run_query(request).await?.into_inner();
        let mut run = QueryRun {
            documents: Vec::new(),
            aggregates: None,
            limit,
            read_time: None,
            stats: None,
        };
        while let Some(reply) = stream.message().await? {
            if let Some(stamp) = reply.read_time {
                run.read_time = Some(timestamp(stamp)?);
            }
            if let Some(document) = reply.document {
                run.documents.push(document_from_proto(document)?);
            }
            if let Some(metrics) = reply.explain_metrics {
                run.stats = stats(metrics);
            }
        }
        Ok(run)
    }

    async fn run_aggregation(&mut self, query: &Query) -> Result<QueryRun, Error> {
        let (parent, structured_query) = structured(query, &self.target, query.limit, None)?;
        let aggregation = pb::StructuredAggregationQuery {
            aggregations: aggregations(query),
            query_type: Some(
                pb::structured_aggregation_query::QueryType::StructuredQuery(structured_query),
            ),
        };
        let request = pb::RunAggregationQueryRequest {
            parent,
            explain_options: EXPLAIN,
            query_type: Some(
                pb::run_aggregation_query_request::QueryType::StructuredAggregationQuery(
                    aggregation,
                ),
            ),
            ..Default::default()
        };
        let request = self.query_request(request).await?;
        let mut stream = self.grpc.run_aggregation_query(request).await?.into_inner();
        let mut run = QueryRun {
            documents: Vec::new(),
            aggregates: None,
            limit: query.limit,
            read_time: None,
            stats: None,
        };
        while let Some(reply) = stream.message().await? {
            if let Some(stamp) = reply.read_time {
                run.read_time = Some(timestamp(stamp)?);
            }
            if let Some(result) = reply.result {
                run.aggregates = Some(fields_from_proto(result.aggregate_fields)?);
            }
            if let Some(metrics) = reply.explain_metrics {
                run.stats = stats(metrics);
            }
        }
        Ok(run)
    }
}
