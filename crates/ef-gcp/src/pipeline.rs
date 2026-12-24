//! Running a query as a pipeline: the second query interface of an Enterprise edition database
//! (`Firestore.ExecutePipeline`), which answers without needing a composite index.
//!
//! The same parsed query is sent either way, and the pipeline is built to return what the
//! core run would: a document that lacks a field it is ordered by or compared with `!=` is left
//! out, and ties are broken by document name, as the core interface does without being asked.
//! The names of stages and functions here were each run against the Firestore emulator in
//! Enterprise edition (1.23.0, 2026-12-23) and the two interfaces are compared, query by query,
//! in `tests/pipeline.rs`.
//!

use crate::client::{document_from_proto, timestamp};
use crate::query::literal;
use crate::{Client, Error, QueryRun, Target};
use ef_query::{AggregateKind, FieldPath, Filter, Op, Projection, Query, UnaryOp};
use ef_value::{Fields, Value};
use gcloud_sdk::google::firestore::v1 as pb;
use pb::pipeline::Stage;
use pb::value::ValueType as Kind;

/// A pipeline argument: a value, a field of the document in hand, or a function of arguments.
type Arg = pb::Value;

const fn arg(kind: Kind) -> Arg {
    Arg {
        value_type: Some(kind),
    }
}

fn text(value: &str) -> Arg {
    arg(Kind::StringValue(value.to_owned()))
}

fn null() -> Arg {
    arg(Kind::NullValue(0))
}

fn nan() -> Arg {
    arg(Kind::DoubleValue(f64::NAN))
}

fn named() -> Arg {
    arg(Kind::FieldReferenceValue("__name__".to_owned()))
}

fn field(path: &FieldPath) -> Arg {
    arg(Kind::FieldReferenceValue(path.to_string()))
}

fn call(name: &str, args: Vec<Arg>) -> Arg {
    arg(Kind::FunctionValue(pb::Function {
        name: name.to_owned(),
        args,
        options: Default::default(),
    }))
}

fn stage(name: &str, args: Vec<Arg>) -> Stage {
    Stage {
        name: name.to_owned(),
        args,
        options: Default::default(),
    }
}

fn map(entries: impl IntoIterator<Item = (String, Arg)>) -> Arg {
    arg(Kind::MapValue(pb::MapValue {
        fields: entries.into_iter().collect(),
    }))
}

fn exists(path: &FieldPath) -> Arg {
    call("exists", vec![field(path)])
}

/// One comparison, with the core interface's rule that a document without the field does not
/// match a negative comparison either.
fn leaf(filter: &Filter, target: &Target) -> Result<Arg, Error> {
    Ok(match filter {
        Filter::Field { path, op, value } => {
            let value = literal(value, target)?;
            let (name, negative) = match op {
                Op::Lt => ("less_than", false),
                Op::Le => ("less_than_or_equal", false),
                Op::Gt => ("greater_than", false),
                Op::Ge => ("greater_than_or_equal", false),
                Op::Eq => ("equal", false),
                Op::Ne => ("not_equal", true),
                Op::ArrayContains => ("array_contains", false),
                Op::ArrayContainsAny => ("array_contains_any", false),
                Op::In => ("equal_any", false),
                Op::NotIn => ("not_equal_any", true),
            };
            let compare = call(name, vec![field(path), value]);
            if negative {
                // The core `!=` and `NOT IN` also leave out a field that is null.
                let not_null = call("not_equal", vec![field(path), null()]);
                call("and", vec![exists(path), not_null, compare])
            } else {
                compare
            }
        }
        Filter::Unary { path, op } => match op {
            UnaryOp::IsNull => call("equal", vec![field(path), null()]),
            UnaryOp::IsNan => call("equal", vec![field(path), nan()]),
            UnaryOp::IsNotNull => call(
                "and",
                vec![exists(path), call("not_equal", vec![field(path), null()])],
            ),
            UnaryOp::IsNotNan => call(
                "and",
                vec![
                    exists(path),
                    call("not_equal", vec![field(path), null()]),
                    call("not_equal", vec![field(path), nan()]),
                ],
            ),
        },
        Filter::And(_) | Filter::Or(_) => {
            return Err(Error::Unsupported("a join is not a comparison".to_owned()));
        }
    })
}

/// A join being built: its function, the children still to visit, and those already built.
struct Join<'a> {
    name: &'static str,
    rest: core::slice::Iter<'a, Filter>,
    built: Vec<Arg>,
}

/// The filter tree as one expression, walked with an explicit stack as the core translation is.
fn condition(root: &Filter, target: &Target) -> Result<Arg, Error> {
    let mut stack: Vec<Join<'_>> = Vec::new();
    let mut visit = Some(root);
    let mut done: Option<Arg> = None;
    loop {
        if let Some(node) = visit.take() {
            match node {
                Filter::And(children) | Filter::Or(children) => stack.push(Join {
                    name: if matches!(node, Filter::And(_)) {
                        "and"
                    } else {
                        "or"
                    },
                    rest: children.iter(),
                    built: Vec::with_capacity(children.len()),
                }),
                _ => done = Some(leaf(node, target)?),
            }
        }
        let Some(top) = stack.last_mut() else {
            return done.ok_or_else(|| Error::Unsupported("the filter is empty".to_owned()));
        };
        if let Some(built) = done.take() {
            top.built.push(built);
        }
        match top.rest.next() {
            Some(child) => visit = Some(child),
            None => {
                if let Some(join) = stack.pop() {
                    done = Some(call(join.name, join.built));
                }
            }
        }
    }
}

/// The fields the filter compares with `<`, `<=`, `>`, `>=`, `!=` or `NOT IN`, in name order:
/// the core interface orders by these when the query does not say.
fn inequality_fields(root: Option<&Filter>) -> Vec<&FieldPath> {
    let mut found: Vec<&FieldPath> = Vec::new();
    let mut stack: Vec<&Filter> = root.into_iter().collect();
    while let Some(node) = stack.pop() {
        match node {
            Filter::And(children) | Filter::Or(children) => stack.extend(children),
            Filter::Field {
                path,
                op: Op::Lt | Op::Le | Op::Gt | Op::Ge | Op::Ne | Op::NotIn,
                ..
            } => {
                found.push(path);
            }
            Filter::Unary {
                path,
                op: UnaryOp::IsNotNull | UnaryOp::IsNotNan,
            } => {
                found.push(path);
            }
            _ => {}
        }
    }
    found.sort_by_key(|path| path.to_string());
    found.dedup();
    found
}

fn direction(path: Arg, descending: bool) -> Arg {
    let word = if descending {
        "descending"
    } else {
        "ascending"
    };
    map([
        ("direction".to_owned(), text(word)),
        ("expression".to_owned(), path),
    ])
}

/// The order the core interface would return: the query's own, then any compared field it did
/// not name, then the document name, in the direction of the last of those. Returned with the
/// fields ordered by, named or not: a core query answers only with documents that hold them
/// all, even when the comparison is one side of an `OR`.
fn sort_stage(query: &Query) -> (Stage, Vec<FieldPath>) {
    let mut keys: Vec<(FieldPath, bool)> = query
        .order_by
        .iter()
        .map(|order| (order.path.clone(), order.descending))
        .collect();
    let last = keys.last().is_some_and(|(_, descending)| *descending);
    for path in inequality_fields(query.filter.as_ref()) {
        if !keys.iter().any(|(have, _)| have == path) {
            keys.push((path.clone(), last));
        }
    }
    let mut args: Vec<Arg> = keys
        .iter()
        .map(|(path, descending)| direction(field(path), *descending))
        .collect();
    args.push(direction(named(), last));
    let ordered = keys.into_iter().map(|(path, _)| path).collect();
    (stage("sort", args), ordered)
}

fn source(query: &Query) -> Result<Stage, Error> {
    let from = &query.source;
    if from.all_descendants {
        if from.parent.is_some() {
            // The emulator (1.23.0) ignores the ancestor and answers for the whole database.
            return Err(Error::Unsupported(
                "A collection group under one document cannot be run as a pipeline yet.".to_owned(),
            ));
        }
        return Ok(stage(
            "collection_group",
            vec![
                arg(Kind::ReferenceValue(String::new())),
                text(&from.collection_id),
            ],
        ));
    }
    let path = match &from.parent {
        Some(parent) => format!("/{parent}/{}", from.collection_id),
        None => format!("/{}", from.collection_id),
    };
    Ok(stage("collection", vec![arg(Kind::ReferenceValue(path))]))
}

fn aggregate_stage(aggregates: &[ef_query::Aggregate]) -> Stage {
    let wanted = aggregates.iter().map(|aggregate| {
        let function = match &aggregate.kind {
            AggregateKind::Count => call("count", Vec::new()),
            AggregateKind::Sum(path) => call("sum", vec![field(path)]),
            AggregateKind::Avg(path) => call("average", vec![field(path)]),
        };
        (aggregate.alias.clone(), function)
    });
    stage("aggregate", vec![map(wanted), map([])])
}

/// The pipeline that answers `query` as the core interface would, with `limit` documents at
/// most.
///
/// # Errors
/// The query uses something not sent to a pipeline yet: a collection group under one document.
pub fn from_query(
    query: &Query,
    target: &Target,
    limit: Option<i32>,
) -> Result<pb::Pipeline, Error> {
    let mut stages = vec![source(query)?];
    let (sort, ordered) = sort_stage(query);
    // A document must hold every field it is ordered by, as in a core query (a field compared
    // with `<`, `>`, `!=` and the like is ordered by, said or not), and every field that is
    // summed or averaged: a core aggregation counts only the documents that hold them.
    let mut conditions: Vec<Arg> = ordered.iter().map(exists).collect();
    if let Projection::Aggregates(aggregates) = &query.projection {
        for aggregate in aggregates {
            if let AggregateKind::Sum(path) | AggregateKind::Avg(path) = &aggregate.kind {
                conditions.push(exists(path));
            }
        }
    }
    if let Some(filter) = &query.filter {
        conditions.push(condition(filter, target)?);
    }
    if conditions.len() > 1 {
        stages.push(stage("where", vec![call("and", conditions)]));
    } else if let Some(only) = conditions.pop() {
        stages.push(stage("where", vec![only]));
    }
    stages.push(sort);
    if let Some(offset) = query.offset {
        stages.push(stage(
            "offset",
            vec![arg(Kind::IntegerValue(i64::from(offset)))],
        ));
    }
    if let Some(limit) = limit {
        stages.push(stage(
            "limit",
            vec![arg(Kind::IntegerValue(i64::from(limit)))],
        ));
    }
    match &query.projection {
        Projection::All => {}
        Projection::Fields(paths) => {
            // The name is asked for by name: a selection drops it otherwise.
            let name = ("__name__".to_owned(), named());
            let kept = selected(paths)
                .into_iter()
                .map(|path| (path.to_string(), field(path)));
            stages.push(stage("select", vec![map(kept.chain([name]))]));
        }
        Projection::Aggregates(aggregates) => stages.push(aggregate_stage(aggregates)),
    }
    Ok(pb::Pipeline { stages })
}

/// The paths a selection asks a pipeline for. A field under a selected map comes with the map,
/// as a core field mask has it; a pipeline refuses to be asked for both.
fn selected(paths: &[FieldPath]) -> Vec<&FieldPath> {
    let covered = |path: &FieldPath| {
        paths.iter().any(|other| {
            other.segments().len() < path.segments().len()
                && path.segments().starts_with(other.segments())
        })
    };
    paths.iter().filter(|path| !covered(path)).collect()
}

/// Make a pipeline's answer the core one where the two word it differently.
fn as_core(run: &mut QueryRun, query: &Query) {
    match &query.projection {
        Projection::All => {}
        Projection::Fields(paths) => {
            for document in &mut run.documents {
                for path in selected(paths) {
                    drop_empty_parents(&mut document.fields, path);
                }
            }
        }
        Projection::Aggregates(aggregates) => {
            let mut values: Fields = run
                .documents
                .pop()
                .map(|row| row.fields)
                .unwrap_or_default();
            for aggregate in aggregates {
                // A sum of no documents is null from a pipeline and zero from a core query.
                if let (AggregateKind::Sum(_), Some(sum @ Value::Null)) =
                    (&aggregate.kind, values.get_mut(&aggregate.alias))
                {
                    *sum = Value::Integer(0);
                }
            }
            run.documents.clear();
            run.aggregates = Some(values);
        }
    }
}

/// The map at `prefix` inside `fields`, if every step down is a map.
fn map_at<'a>(fields: &'a mut Fields, prefix: &[String]) -> Option<&'a mut Fields> {
    let mut here = fields;
    for step in prefix {
        match here.get_mut(step) {
            Some(Value::Map(inner)) => here = inner,
            _ => return None,
        }
    }
    Some(here)
}

/// A pipeline that selects `a.b` answers `a: {}` for a document with no `a.b`, where a core
/// field mask leaves `a` out. Take those empty maps away, deepest first.
fn drop_empty_parents(fields: &mut Fields, path: &FieldPath) {
    let segments = path.segments();
    for depth in (1..segments.len()).rev() {
        let (parents, rest) = segments.split_at(depth.saturating_sub(1));
        let Some(name) = rest.first() else { return };
        let Some(parent) = map_at(fields, parents) else {
            return;
        };
        if !matches!(parent.get(name), Some(Value::Map(inner)) if inner.is_empty()) {
            return;
        }
        drop(parent.remove(name));
    }
}

impl Client {
    /// Run `query` through the pipeline interface. The answer has the shape of a core run's;
    /// the server's cost report is not asked for, so `stats` is empty.
    ///
    /// # Errors
    /// The database is not Enterprise edition (the server says so), the query cannot be sent
    /// as a pipeline yet, the server refused, or no answer came in time.
    pub async fn run_pipeline(
        &mut self,
        query: &Query,
        default_limit: i32,
    ) -> Result<QueryRun, Error> {
        self.run_pipeline_from(query, default_limit, 0).await
    }

    /// Whether this database runs pipelines: `Some(true)` for Enterprise edition, `Some(false)`
    /// when the server says the edition is not, `None` when it says neither (an emulator from
    /// before pipelines, a credential that may not ask).
    pub async fn runs_pipelines(&mut self) -> Option<bool> {
        let nothing = Query {
            source: ef_query::Source {
                parent: None,
                collection_id: "emberfield-edition-probe".to_owned(),
                all_descendants: false,
            },
            projection: Projection::All,
            filter: None,
            order_by: Vec::new(),
            limit: Some(1),
            offset: None,
        };
        match self.run_pipeline(&nothing, 1).await {
            Ok(_) => Some(true),
            // [M] emulator 1.23.0: "ExecutePipeline requires the Database Edition to be
            // `enterprise`."
            Err(Error::Status { message, .. }) if message.contains("Database Edition") => {
                Some(false)
            }
            Err(_) => None,
        }
    }

    /// [`Client::run_pipeline`], starting `skip` results in: a pipeline has no cursor, so a
    /// later page is asked for by how many results came before it. A document written or
    /// deleted between two pages can therefore appear on both or on neither.
    ///
    /// # Errors
    /// As [`Client::run_pipeline`].
    pub async fn run_pipeline_from(
        &mut self,
        query: &Query,
        default_limit: i32,
        skip: i32,
    ) -> Result<QueryRun, Error> {
        let aggregation = matches!(query.projection, Projection::Aggregates(_));
        let limit = if aggregation {
            query.limit
        } else {
            Some(query.limit.unwrap_or(default_limit))
        };
        let mut paged;
        let query = if skip > 0 {
            paged = query.clone();
            paged.offset = Some(query.offset.unwrap_or(0).saturating_add(skip));
            &paged
        } else {
            query
        };
        let pipeline = pb::StructuredPipeline {
            pipeline: Some(from_query(query, &self.target, limit)?),
            options: Default::default(),
        };
        let message = pb::ExecutePipelineRequest {
            database: format!(
                "projects/{}/databases/{}",
                self.target.project, self.target.database
            ),
            pipeline_type: Some(
                pb::execute_pipeline_request::PipelineType::StructuredPipeline(pipeline),
            ),
            ..Default::default()
        };
        let request = self.query_request(message).await?;
        let mut stream = self.grpc.execute_pipeline(request).await?.into_inner();
        let mut run = QueryRun {
            documents: Vec::new(),
            aggregates: None,
            limit,
            read_time: None,
            stats: None,
        };
        while let Some(reply) = stream.message().await? {
            if let Some(stamp) = reply.execution_time {
                run.read_time = Some(timestamp(stamp)?);
            }
            for document in reply.results {
                run.documents.push(document_from_proto(document)?);
            }
        }
        as_core(&mut run, query);
        Ok(run)
    }
}
