//! What ran: the details of the result on screen, and the runs of this session. Run history is
//! kept apart from write history (Activity) and, like it, is gone when the app closes.

use crate::bridge;
use crate::icons::{Icon, icon};
use crate::model::{App, Loaded, failure_title};
use ef_api::ApiError;
use leptos::prelude::*;

/// The most runs remembered. A bound on the list, not a tuned value.
const KEPT: usize = 50;

/// How a run ended.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Ended {
    Returned { rows: usize, elapsed_ms: f64 },
    Failed(ApiError),
}

/// One run of a query in this session.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Run {
    /// When the answer arrived, by this computer's clock, ISO 8601.
    pub at: String,
    /// The query text as it ran.
    pub sql: String,
    /// The page that was asked for, from 1.
    pub page: usize,
    pub ended: Ended,
}

impl App {
    /// Remember a run.
    pub(crate) fn remember_run(self, sql: String, page: usize, ended: Ended) {
        let at = String::from(js_sys::Date::new_0().to_iso_string());
        self.runs.update(|runs| {
            runs.insert(
                0,
                Run {
                    at,
                    sql,
                    page,
                    ended,
                },
            );
            runs.truncate(KEPT);
        });
    }
}

fn fact(name: &'static str, value: String) -> impl IntoView {
    view! { <div class="rd-fact"><dt>{name}</dt><dd class="mono">{value}</dd></div> }
}

fn facts(loaded: &Loaded) -> impl IntoView + use<> {
    let limit = match loaded.limit {
        Some(limit) if loaded.limit_written => format!("{limit}, written in the query"),
        Some(limit) => format!("{limit}, the page size"),
        None => "none".to_owned(),
    };
    let pipeline = loaded.engine == ef_api::Engine::Pipeline;
    let interface = if pipeline {
        "Pipeline (Enterprise edition). No index is needed. Later pages are counted, not continued from a document: a write between two pages can repeat or skip a row."
    } else {
        "Core query"
    };
    let (reads, served, server_time) = match &loaded.stats {
        Some(stats) => (
            format!("{} billed, reported by Firestore", stats.read_operations),
            if stats.indexes_used.is_empty() {
                "Firestore named no index".to_owned()
            } else {
                stats.indexes_used.join("; ")
            },
            stats.execution_micros.map_or_else(
                || "not reported".to_owned(),
                |micros| format!("{} ms", micros / 1000),
            ),
        ),
        None if pipeline => (
            "not asked for on a pipeline run yet. No estimate is shown.".to_owned(),
            "a pipeline: no index is named".to_owned(),
            "not reported".to_owned(),
        ),
        None => (
            "not reported. No estimate is shown.".to_owned(),
            "not reported".to_owned(),
            "not reported".to_owned(),
        ),
    };
    view! {
        <dl class="rd-facts" id="run-facts">
            {fact("Executed query", loaded.sql.clone())}
            {fact("Run as", interface.to_owned())}
            {fact("Limit sent", limit)}
            {fact("Returned", if loaded.aggregate {
                "one row of aggregate values".to_owned()
            } else {
                format!("{} documents", loaded.docs.len())
            })}
            {fact("Elapsed", format!("{:.0} ms, client-measured round trip, not server time", loaded.elapsed_ms))}
            {fact("Server time", server_time)}
            {fact("Snapshot", loaded.read_time.clone().unwrap_or_else(|| "not reported".to_owned()))}
            {fact("Reads", reads)}
            {fact("Served by", served)}
        </dl>
    }
}

/// The frozen query of the result on screen, its timing, and what Firestore said about serving it.
#[component]
pub(crate) fn RunDetails() -> impl IntoView {
    let app = expect_context::<App>();
    let stale = move || {
        app.loaded.with(|l| {
            l.as_ref()
                .is_some_and(|l| app.sql.with(|sql| sql.trim() != l.sql.trim()))
        })
    };
    view! {
        <details class="rd" id="run-details">
            <summary>
                "Run details"
                <Show when=stale>
                    <span class="chip env" id="run-stale">"Edited since this run"</span>
                </Show>
            </summary>
            {move || app.loaded.with(|l| match l {
                Some(loaded) => facts(loaded).into_any(),
                None => view! {
                    <p class="note">"No run yet. Run details appear here: the frozen query, timing, and how Firestore served it."</p>
                }.into_any(),
            })}
        </details>
    }
}

fn run_row(app: App, run: Run) -> impl IntoView {
    let (open_sql, again_sql) = (run.sql.clone(), run.sql.clone());
    let (class, words) = match &run.ended {
        Ended::Returned { rows, elapsed_ms } => {
            ("chip", format!("{rows} returned · {elapsed_ms:.0} ms"))
        }
        Ended::Failed(error) => (
            "chip chip-production",
            format!("Failed · {}", failure_title(error.kind)),
        ),
    };
    let title = run.sql.clone();
    let page = (run.page > 1).then(|| format!("page {}", run.page));
    view! {
        <li class="rr-row">
            <span class="mono act-time">{run.at}</span>
            <span class=class>{words}</span>
            <span class="note">{page}</span>
            <span class="mono act-doc" title=title>{run.sql}</span>
            <button class="btn quiet small" on:click=move |_| app.sql.set(open_sql.clone())>"Open"</button>
            <button class="btn quiet small" on:click=move |_| {
                app.sql.set(again_sql.clone());
                app.run_query();
            }>{icon(Icon::Play)} "Run again"</button>
        </li>
    }
}

/// The runs of this session, newest first.
#[component]
pub(crate) fn RecentRuns() -> impl IntoView {
    let app = expect_context::<App>();
    view! {
        <details class="rd" id="recent-runs">
            <summary>"Recent runs " <span class="note">{move || app.runs.with(Vec::len)}</span></summary>
            <Show when=move || app.runs.with(Vec::is_empty)>
                <p class="note">"No runs yet in this session."</p>
            </Show>
            <ul class="rr-list">
                {move || app.runs.get().into_iter().map(|run| run_row(app, run)).collect_view()}
            </ul>
        </details>
    }
}

/// What to do about a query that needs an index: Firestore's link, and the definition to copy.
#[component]
pub(crate) fn IndexNotice() -> impl IntoView {
    let app = expect_context::<App>();
    let needed = move || {
        app.page_error.with(|e| {
            e.as_ref()
                .is_some_and(|e| e.kind == ef_api::ErrorKind::IndexRequired)
        })
    };
    let link = move || {
        app.page_error.with(|e| {
            e.as_ref()
                .and_then(|e| ef_core::index::create_link(&e.message).map(str::to_owned))
        })
    };
    let definition = move || {
        app.sql
            .with(|sql| {
                ef_query::parse(sql)
                    .ok()
                    .and_then(|q| ef_core::index::definition(&q))
            })
            .map(|d| d.to_json())
    };
    view! {
        <Show when=needed>
            <section class="rd index-need" id="index-need">
                <p class="dlg-note">
                    "Firestore can't serve this query without a composite index. Emberfield never creates \
                     indexes: create it in the Firebase console or your indexes file, wait until it is \
                     Ready (see Indexes), then run again."
                </p>
                <div class="dlg-actions">
                    <Show when=move || link().is_some()>
                        <button id="index-link" class="btn small" on:click=move |_| {
                            bridge::copy_text(&link().unwrap_or_default());
                            app.say("Console link copied");
                        }>{icon(Icon::Copy)} "Copy Firestore's console link"</button>
                    </Show>
                    <Show when=move || definition().is_some()>
                        <button id="index-copy" class="btn small" on:click=move |_| {
                            bridge::copy_text(&definition().unwrap_or_default());
                            app.say("Index definition copied (firestore.indexes.json format)");
                        }>{icon(Icon::Copy)} "Copy index definition"</button>
                    </Show>
                </div>
                <Show when=move || definition().is_some()>
                    <pre class="mono saved-sql" id="index-json">{definition}</pre>
                    <p class="note">
                        "Derived from the query's shape, not read from Firestore. The link in Firestore's message is the authority."
                    </p>
                </Show>
            </section>
        </Show>
    }
}

/// What the query text may hold, as the `ef-query` crate documents its dialect.
#[component]
pub(crate) fn SqlReference() -> impl IntoView {
    const LINES: [(&str, &str); 7] = [
        (
            "Select",
            "SELECT *  |  field, a.b, `odd name`  |  COUNT(*), SUM(f), AVG(f)",
        ),
        (
            "From",
            "FROM orders  |  `orders/ord_1/items`  |  COLLECTION_GROUP(items)",
        ),
        (
            "Compare",
            "=  !=  <  <=  >  >=  IN (..)  NOT IN (..)  BETWEEN a AND b",
        ),
        ("Null and NaN", "IS NULL  IS NOT NULL  = NAN  != NAN"),
        (
            "Arrays",
            "ARRAY_CONTAINS(tags, 'new')  ARRAY_CONTAINS_ANY(tags, ['new', 'sale'])",
        ),
        (
            "Then",
            "AND  OR  ( )  ORDER BY f [DESC], ..  LIMIT n  OFFSET n",
        ),
        (
            "Values",
            "42  1.5  'text'  TRUE  NULL  TIMESTAMP '2026-01-01T00:00:00Z'  REF('orders/ord_1')  GEOPOINT(34.05, -118.25)  X'00ff'  [1, 2]",
        ),
    ];
    view! {
        <details class="rd" id="sql-reference">
            <summary>"SQL reference"</summary>
            <dl class="rd-facts">
                {LINES.into_iter().map(|(name, text)| view! {
                    <div class="rd-fact"><dt>{name}</dt><dd class="mono">{text}</dd></div>
                }).collect_view()}
            </dl>
            <p class="note">"One collection per query: no joins, grouping, LIKE or arithmetic. Names that are not plain words go in backticks."</p>
        </details>
    }
}
