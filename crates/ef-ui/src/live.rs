//! Live updates for the query on screen, after the design reference: Firestore's listener
//! keeps the rows current, each row it touches is marked, and the marks stay until cleared.
//! The shell holds the stream; this side asks it what arrived.

use crate::bridge::call;
use crate::icons::{Icon, icon};
use crate::model::{App, Doc, unexpected};
use ef_api::{Request, Response, WatchChange, WatchState};
use ef_core::columns::sample;
use leptos::prelude::*;
use std::collections::BTreeMap;

/// How often the shell is asked what arrived. A bound on how stale the rows can be, not a
/// tuned value.
const POLL: core::time::Duration = core::time::Duration::from_secs(1);

/// What a live update did to a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mark {
    Added,
    Changed,
}

/// The live state of the query on screen.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Live {
    /// Whether a watch is running.
    pub on: RwSignal<bool>,
    /// The rows live updates touched, by document path.
    pub marks: RwSignal<BTreeMap<String, Mark>>,
    /// How many rows live updates took away.
    pub gone: RwSignal<usize>,
    /// Why the watch ended by itself, if it did.
    pub note: RwSignal<Option<String>>,
    /// The number of the watch in flight; an answer for an older one is dropped.
    run: RwSignal<u64>,
    timer: StoredValue<Option<IntervalHandle>>,
}

impl Live {
    pub(crate) fn new() -> Self {
        Self {
            on: RwSignal::new(false),
            marks: RwSignal::new(BTreeMap::new()),
            gone: RwSignal::new(0),
            note: RwSignal::new(None),
            run: RwSignal::new(0),
            timer: StoredValue::new(None),
        }
    }

    /// Forget the marks.
    pub(crate) fn clear_marks(self) {
        self.marks.set(BTreeMap::new());
        self.gone.set(0);
    }

    /// Stop watching, if a watch is running. The rows and their marks stay.
    pub(crate) fn stop(self) {
        self.run.update(|n| *n += 1);
        if let Some(timer) = self.timer.get_value() {
            timer.clear();
            self.timer.set_value(None);
        }
        if self.on.get_untracked() {
            self.on.set(false);
            leptos::task::spawn_local(async move {
                let _stopped = call(&Request::Unwatch).await;
            });
        }
    }

    /// Watch the query whose rows are on screen.
    pub(crate) fn start(self, app: App) {
        let Some(sql) = app
            .loaded
            .with_untracked(|l| l.as_ref().map(|l| l.sql.clone()))
        else {
            return;
        };
        self.stop();
        self.clear_marks();
        self.note.set(None);
        let run = self.run.get_untracked();
        leptos::task::spawn_local(async move {
            let request = Request::Watch {
                sql,
                default_limit: app.default_limit(),
            };
            let answer = call(&request).await;
            if self.run.get_untracked() != run {
                return;
            }
            match answer {
                Response::Watch(_) => {
                    self.on.set(true);
                    let poll = move || self.poll(app, run);
                    self.timer
                        .set_value(set_interval_with_handle(poll, POLL).ok());
                }
                Response::Error(error) => self.note.set(Some(error.message)),
                other => self.note.set(Some(unexpected(&other).message)),
            }
        });
    }

    fn poll(self, app: App, run: u64) {
        leptos::task::spawn_local(async move {
            let answer = call(&Request::PollWatch).await;
            if self.run.get_untracked() != run {
                return;
            }
            match answer {
                Response::Watch(state) => self.take(app, state),
                Response::Error(error) => {
                    self.stop();
                    self.note.set(Some(error.message));
                }
                other => {
                    self.stop();
                    self.note.set(Some(unexpected(&other).message));
                }
            }
        });
    }

    /// Put what arrived into the rows.
    fn take(self, app: App, state: WatchState) {
        let mut marks = Vec::new();
        let mut gone = 0_usize;
        let mut problem = None;
        app.loaded.update(|loaded| {
            let Some(loaded) = loaded else { return };
            for change in state.changes {
                match change {
                    WatchChange::Upsert { document } => match decode(document) {
                        Ok(doc) => marks.extend(upsert(&mut loaded.docs, doc)),
                        Err(message) => problem = Some(message),
                    },
                    WatchChange::Gone { path } => {
                        let before = loaded.docs.len();
                        loaded.docs.retain(|doc| doc.path != path);
                        gone += before - loaded.docs.len();
                    }
                }
            }
            if !marks.is_empty() || gone != 0 {
                reorder(&loaded.sql, &mut loaded.docs);
                loaded.columns = sample(loaded.docs.iter().map(|doc| &doc.fields));
            }
        });
        if gone != 0 {
            // Row numbers moved; a selection by number would point at another document.
            app.selected.set(None);
            self.gone.update(|n| *n += gone);
        }
        if !marks.is_empty() {
            self.marks.update(|all| all.extend(marks));
        }
        if let Some(why) = state.ended.or(problem) {
            self.stop();
            self.note.set(Some(why));
        }
    }
}

fn decode(document: ef_api::Document) -> Result<Doc, String> {
    let fields = ef_value::decode_fields(document.fields)
        .map_err(|error| format!("{}: {error}", document.path))?;
    Ok(Doc {
        id: document
            .path
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .to_owned(),
        path: document.path,
        fields,
        create_time: document.create_time,
        update_time: document.update_time,
    })
}

/// Put `doc` among the rows. A row already at this version is left alone: that is the result
/// as it stood, not a change.
/// Put the rows back in the query's order: the listener says what changed, not where it goes.
/// A query that returns chosen fields may not hold the fields it is ordered by, so its rows
/// are left as they are.
fn reorder(sql: &str, docs: &mut [Doc]) {
    let Ok(query) = ef_query::parse(sql) else {
        return;
    };
    if !matches!(query.projection, ef_query::Projection::All) {
        return;
    }
    let order = ef_query::page_order(&query);
    docs.sort_by(|a, b| {
        ef_query::compare_documents(&order, (&a.path, &a.fields), (&b.path, &b.fields))
    });
}

fn upsert(docs: &mut Vec<Doc>, doc: Doc) -> Option<(String, Mark)> {
    let path = doc.path.clone();
    match docs.iter_mut().find(|row| row.path == path) {
        Some(row) if row.update_time == doc.update_time => None,
        Some(row) => {
            *row = doc;
            Some((path, Mark::Changed))
        }
        None => {
            docs.push(doc);
            Some((path, Mark::Added))
        }
    }
}

/// The Live switch of the query bar.
#[component]
pub(crate) fn LiveSwitch() -> impl IntoView {
    let app = expect_context::<App>();
    let live = app.live;
    // Only the first page of a document query whose text is the one that ran can be watched.
    let watchable = move || {
        app.trail.with(Vec::is_empty)
            && app.loaded.with(|l| {
                // The listener is the core interface's: it watches a core query only.
                l.as_ref().is_some_and(|l| {
                    !l.aggregate
                        && l.engine == ef_api::Engine::Core
                        && app.sql.with(|sql| *sql == l.sql)
                })
            })
    };
    view! {
        <button id="live-toggle" class="btn small" class:primary=move || live.on.get()
            aria-pressed=move || if live.on.get() { "true" } else { "false" }
            disabled=move || !live.on.get() && !watchable()
            title="Keep these rows current with Firestore's listener. Starting it reads the result once more, which is billed like a run."
            on:click=move |_| if live.on.get_untracked() { live.stop() } else { live.start(app) }>
            {icon(Icon::Refresh)} {move || if live.on.get() { "Live: on" } else { "Live" }}
        </button>
    }
}

/// What live updates have done to the rows, and why the watch stopped if it did.
#[component]
pub(crate) fn LiveBanner() -> impl IntoView {
    let app = expect_context::<App>();
    let live = app.live;
    let touched = move || live.marks.with(BTreeMap::len) + live.gone.get();
    let words = move || {
        let count = |mark: Mark| {
            live.marks
                .with(|m| m.values().filter(|v| **v == mark).count())
        };
        format!(
            "Live updates since the run: {} changed, {} added, {} removed. Changed and added rows are marked.",
            count(Mark::Changed),
            count(Mark::Added),
            live.gone.get()
        )
    };
    view! {
        <Show when=move || touched() != 0>
            <div class="banner live-banner" id="live-banner" role="status">
                {icon(Icon::Refresh)}
                <span class="grow">{words}</span>
                <button id="clear-marks" class="btn small" on:click=move |_| live.clear_marks()>"Clear marks"</button>
            </div>
        </Show>
        <Show when=move || live.note.with(Option::is_some)>
            <div class="banner err" id="live-note" role="alert">
                {icon(Icon::CircleAlert)}
                <span class="grow">"Live updates stopped. " {move || live.note.get()}</span>
                <button class="btn icon quiet small" aria-label="Dismiss" on:click=move |_| live.note.set(None)>
                    {icon(Icon::Close)}
                </button>
            </div>
        </Show>
    }
}
