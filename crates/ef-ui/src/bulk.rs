//! Bulk field edit and bulk delete, after the design reference. Both act only on the ticked
//! rows. A dry run reads every one of them again and shows what would happen to each; the person
//! types a confirmation; the writes go out with each document guarded by the version the dry run
//! saw, and each document reports its own outcome.

use crate::activity::{Line, Touched};
use crate::bridge::{self, call};
use crate::icons::{Icon, icon};
use crate::model::{App, Doc, failure_title};
use ef_api::{ApiError, BulkItem, BulkState, ErrorKind, Request, Response};
use ef_core::bulk::{Fresh, Settled, Verdict, check_delete, check_edit, settle};
use ef_core::display::{Home, value_text, value_text_from};
use ef_core::draft::reserved_name;
use ef_core::entry::{TYPES, hint, no_text, parse};
use ef_value::{FieldPath, Value};
use leptos::prelude::*;

pub(crate) const DIALOG: &str = "bulk-dialog";

/// The most documents sent in one call. [P] Firestore `BatchWrite`: up to 500 writes.
const BATCH: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Edit,
    Delete,
    /// Putting back what an edit replaced.
    Revert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Setup,
    Checking,
    Review,
    Running,
    Done,
}

/// How one document's write ended.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Applied(Option<String>),
    Conflict,
    Denied,
    Failed(String),
    /// Sent, no answer.
    Unknown,
    /// Read after no answer: neither as planned nor as before.
    Unclear,
    /// Never sent: the run stopped first.
    NotSent,
}

/// One document in a bulk run.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    path: String,
    id: String,
    /// The version the person was looking at.
    seen: Option<String>,
    /// The value this document's field is set to; `None` removes it. Not used by a delete.
    target: Option<Value>,
    /// The version the dry run read: the write's precondition.
    base: Option<String>,
    verdict: Option<Verdict>,
    outcome: Option<Outcome>,
    /// What a document to be deleted held when the dry run read it: the log's "before".
    held: Option<ef_value::Fields>,
}

/// The state of the dialog.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Bulk {
    pub kind: RwSignal<Kind>,
    stage: RwSignal<Stage>,
    rows: RwSignal<Vec<Row>>,
    /// The field's keys, for an edit or a revert.
    keys: RwSignal<Vec<String>>,
    error: RwSignal<Option<ApiError>>,
    stop: RwSignal<bool>,
    field: RwSignal<String>,
    remove: RwSignal<bool>,
    value_kind: RwSignal<String>,
    text: RwSignal<String>,
    problem: RwSignal<Option<String>>,
    typed: RwSignal<String>,
}

impl Bulk {
    pub(crate) fn new() -> Self {
        Self {
            kind: RwSignal::new(Kind::Edit),
            stage: RwSignal::new(Stage::Setup),
            rows: RwSignal::new(Vec::new()),
            keys: RwSignal::new(Vec::new()),
            error: RwSignal::new(None),
            stop: RwSignal::new(false),
            field: RwSignal::new(String::new()),
            remove: RwSignal::new(false),
            value_kind: RwSignal::new("string".to_owned()),
            text: RwSignal::new(String::new()),
            problem: RwSignal::new(None),
            typed: RwSignal::new(String::new()),
        }
    }

    /// Open the dialog for the ticked rows.
    pub(crate) fn open(self, app: App, kind: Kind) {
        let rows = app.loaded.with_untracked(|loaded| {
            let checked = app.checked.get_untracked();
            loaded
                .as_ref()
                .map(|l| {
                    l.docs
                        .iter()
                        .filter(|d| checked.contains(&d.path))
                        .map(row)
                        .collect()
                })
                .unwrap_or_default()
        });
        self.kind.set(kind);
        self.rows.set(rows);
        self.error.set(None);
        self.problem.set(None);
        self.typed.set(String::new());
        self.stop.set(false);
        bridge::open_dialog(DIALOG);
        if kind == Kind::Delete {
            self.check();
        } else {
            self.stage.set(Stage::Setup);
        }
    }

    fn included(self) -> usize {
        self.rows.with(|rows| {
            rows.iter()
                .filter(|r| r.verdict.as_ref().is_some_and(Verdict::included))
                .count()
        })
    }

    fn count(self, pick: fn(&Outcome) -> bool) -> usize {
        self.rows.with(|rows| {
            rows.iter()
                .filter(|r| r.outcome.as_ref().is_some_and(pick))
                .count()
        })
    }

    /// The words the person types to confirm.
    fn phrase(self) -> String {
        let verb = if self.kind.get() == Kind::Delete {
            "delete"
        } else {
            "update"
        };
        format!("{verb} {}", self.included())
    }

    /// Read the field, type and value boxes into the rows, then run the dry run.
    fn plan(self, app: App) {
        let keys = match FieldPath::parse(self.field.get_untracked().trim()) {
            Ok(path) if path.segments().iter().any(|key| reserved_name(key)) => {
                return self.problem.set(Some(
                    "Names that start and end with __ are reserved by Firestore.".to_owned(),
                ));
            }
            Ok(path) => path.segments().to_vec(),
            Err(_) => {
                return self.problem.set(Some(
                    "Name one field, like status or fulfillment.carrier.".to_owned(),
                ));
            }
        };
        let target = if self.remove.get_untracked() {
            None
        } else {
            let root = crate::editor_fields::root(app);
            match parse(
                &self.value_kind.get_untracked(),
                &self.text.get_untracked(),
                &root,
            ) {
                Ok(value) => Some(value),
                Err(message) => return self.problem.set(Some(message)),
            }
        };
        self.problem.set(None);
        self.keys.set(keys);
        self.rows.update(|rows| {
            for row in rows {
                row.target.clone_from(&target);
            }
        });
        self.check();
    }

    /// The dry run: read every row's document again and decide what would happen to it.
    fn check(self) {
        self.stage.set(Stage::Checking);
        self.typed.set(String::new());
        let (kind, keys) = (self.kind.get_untracked(), self.keys.get_untracked());
        leptos::task::spawn_local(async move {
            let mut rows = self.rows.get_untracked();
            match read(&rows).await {
                Ok(found) => {
                    for (row, fresh) in rows.iter_mut().zip(&found) {
                        let now = fresh.as_ref().map(|doc| Fresh {
                            fields: &doc.fields,
                            update_time: doc.update_time.as_deref(),
                        });
                        row.verdict = Some(if kind == Kind::Delete {
                            check_delete(row.seen.as_deref(), now.map(|f| f.update_time))
                        } else {
                            check_edit(&keys, row.target.as_ref(), row.seen.as_deref(), now)
                        });
                        row.base = fresh.as_ref().and_then(|doc| doc.update_time.clone());
                        row.held = match (kind, &fresh) {
                            (Kind::Delete, Some(doc)) => Some(doc.fields.clone()),
                            _ => None,
                        };
                        row.outcome = None;
                    }
                    self.rows.set(rows);
                    self.error.set(None);
                    self.stage.set(Stage::Review);
                }
                Err(error) => {
                    self.error.set(Some(error));
                    self.stage.set(Stage::Review);
                }
            }
        });
    }

    /// Send the included rows, a batch at a time, and record each document's outcome.
    fn run(self, app: App) {
        self.stage.set(Stage::Running);
        self.stop.set(false);
        let keys = self.keys.get_untracked();
        leptos::task::spawn_local(async move {
            let mut rows = self.rows.get_untracked();
            let todo: Vec<usize> = rows
                .iter()
                .enumerate()
                .filter(|(_, r)| r.verdict.as_ref().is_some_and(Verdict::included))
                .map(|(index, _)| index)
                .collect();
            let mut halted = false;
            for batch in todo.chunks(BATCH) {
                let outcomes = if halted || self.stop.get_untracked() {
                    batch.iter().map(|_| Outcome::NotSent).collect()
                } else {
                    let sent = send(&rows, batch, &keys).await;
                    // After no answer nothing more is sent: what happened has to be seen first.
                    halted = sent.contains(&Outcome::Unknown);
                    sent
                };
                for (index, outcome) in batch.iter().zip(outcomes) {
                    if let Some(row) = rows.get_mut(*index) {
                        row.outcome = Some(outcome);
                    }
                }
                self.rows.set(rows.clone());
            }
            self.stage.set(Stage::Done);
            self.record(app, &rows);
            self.show_in_grid(app).await;
        });
    }

    /// Read the documents whose write got no answer, and settle each by what is there now.
    fn verify(self, app: App) {
        let keys = self.keys.get_untracked();
        leptos::task::spawn_local(async move {
            let mut rows = self.rows.get_untracked();
            let unknown: Vec<Row> = rows
                .iter()
                .filter(|r| r.outcome == Some(Outcome::Unknown))
                .cloned()
                .collect();
            let found = match read(&unknown).await {
                Ok(found) => found,
                Err(error) => return self.error.set(Some(error)),
            };
            for (was, fresh) in unknown.iter().zip(&found) {
                let now = fresh.as_ref().map(|doc| Fresh {
                    fields: &doc.fields,
                    update_time: doc.update_time.as_deref(),
                });
                let Some(verdict) = &was.verdict else {
                    continue;
                };
                let settled = settle(verdict, &keys, was.base.as_deref(), now);
                if let Some(row) = rows.iter_mut().find(|r| r.path == was.path) {
                    row.outcome = Some(match settled {
                        Settled::Applied => {
                            Outcome::Applied(fresh.as_ref().and_then(|d| d.update_time.clone()))
                        }
                        Settled::NotApplied => Outcome::NotSent,
                        Settled::Unclear => Outcome::Unclear,
                    });
                }
            }
            // Only what this read settled as applied is new to the log.
            let settled: Vec<Row> = rows
                .iter()
                .filter(|r| unknown.iter().any(|u| u.path == r.path))
                .cloned()
                .collect();
            self.record(app, &settled);
            self.rows.set(rows);
            self.error.set(None);
            self.show_in_grid(app).await;
        });
    }

    /// Put the applied rows of `rows` in the session's activity log.
    fn record(self, app: App, rows: &[Row]) {
        let at = self.keys.get_untracked().join(".");
        let home = crate::refs::home(app);
        let home = home
            .as_ref()
            .map(|(project, database)| Home { project, database });
        let typed = |value: &Option<Value>| {
            value
                .as_ref()
                .map(|v| format!("{} {}", v.kind().name(), value_text_from(v, home)))
        };
        let docs = rows
            .iter()
            .filter(|row| matches!(row.outcome, Some(Outcome::Applied(_))))
            .map(|row| Touched {
                path: row.path.clone(),
                lines: match (&row.verdict, &row.held) {
                    (Some(Verdict::Write { before, after }), _) => vec![Line {
                        at: at.clone(),
                        before: typed(before),
                        after: typed(after),
                    }],
                    // A delete: every value the document held, so the log says what was lost.
                    (Some(Verdict::Delete), Some(held)) => {
                        app.lines(held, &ef_value::Fields::new())
                    }
                    _ => Vec::new(),
                },
            })
            .collect();
        let kind = match self.kind.get_untracked() {
            Kind::Edit => crate::activity::Kind::BulkEdit,
            Kind::Revert => crate::activity::Kind::BulkRevert,
            Kind::Delete => crate::activity::Kind::BulkDelete,
        };
        app.log(kind, docs);
    }

    /// Make the grid show what was applied: deleted rows leave, edited rows are read again.
    async fn show_in_grid(self, app: App) {
        let applied: Vec<Row> = self.rows.with_untracked(|rows| {
            rows.iter()
                .filter(|r| matches!(r.outcome, Some(Outcome::Applied(_))))
                .cloned()
                .collect()
        });
        if applied.is_empty() {
            return;
        }
        app.checked.update(|checked| {
            for row in &applied {
                let _was = checked.remove(&row.path);
            }
        });
        if self.kind.get_untracked() == Kind::Delete {
            for row in &applied {
                let _where = app.forget_row(&row.path);
            }
        } else if let Ok(found) = read(&applied).await {
            for doc in found.into_iter().flatten() {
                app.refresh_row(&doc);
            }
        }
    }

    /// Dry-run again with only the documents that were not written.
    fn retry(self) {
        self.rows.update(|rows| {
            rows.retain(|r| !matches!(r.outcome, Some(Outcome::Applied(_))));
            for row in rows {
                // What was read last is what the person has now seen.
                if row.base.is_some() {
                    row.seen.clone_from(&row.base);
                }
            }
        });
        self.check();
    }

    /// Dry-run putting back, in every document that was updated, the value it had before.
    fn revert(self) {
        self.rows.update(|rows| {
            rows.retain(|r| matches!(r.outcome, Some(Outcome::Applied(_))));
            for row in rows {
                if let (Some(Verdict::Write { before, .. }), Some(Outcome::Applied(now))) =
                    (row.verdict.take(), row.outcome.take())
                {
                    row.target = before;
                    row.seen = now;
                }
            }
        });
        self.kind.set(Kind::Revert);
        self.check();
    }
}

fn row(doc: &Doc) -> Row {
    Row {
        path: doc.path.clone(),
        id: doc.id.clone(),
        seen: doc.update_time.clone(),
        target: None,
        base: None,
        verdict: None,
        outcome: None,
        held: None,
    }
}

/// Read the rows' documents in one call, in order.
async fn read(rows: &[Row]) -> Result<Vec<Option<Doc>>, ApiError> {
    if rows.is_empty() {
        return Ok(Vec::new());
    }
    let request = Request::GetDocuments {
        paths: rows.iter().map(|r| r.path.clone()).collect(),
    };
    let found = match call(&request).await {
        Response::Documents(found) => found,
        Response::Error(error) => return Err(error),
        other => return Err(crate::model::unexpected(&other)),
    };
    let mut out = Vec::with_capacity(found.len());
    for (row, document) in rows.iter().zip(found) {
        out.push(match document {
            Some(document) => {
                let fields = ef_value::decode_fields(document.fields)
                    .map_err(|e| crate::model::decode_error(&row.path, &e))?;
                Some(Doc {
                    path: row.path.clone(),
                    id: row.id.clone(),
                    fields,
                    create_time: document.create_time,
                    update_time: document.update_time,
                })
            }
            None => None,
        });
    }
    Ok(out)
}

/// Send one batch and give each of its rows an outcome.
async fn send(rows: &[Row], batch: &[usize], keys: &[String]) -> Vec<Outcome> {
    let mut items = Vec::with_capacity(batch.len());
    for row in batch.iter().filter_map(|index| rows.get(*index)) {
        let writes = match &row.verdict {
            Some(Verdict::Write { after, .. }) => Some(vec![ef_api::FieldWrite {
                path: keys.to_vec(),
                value: after.as_ref().map(ef_value::encode),
            }]),
            _ => None,
        };
        items.push(BulkItem {
            path: row.path.clone(),
            base_update_time: row.base.clone().unwrap_or_default(),
            writes,
        });
    }
    match call(&Request::BulkWrite { items }).await {
        Response::Bulk(results) if results.len() == batch.len() => results
            .into_iter()
            .map(|result| match result.state {
                BulkState::Applied => Outcome::Applied(result.update_time),
                BulkState::Conflict => Outcome::Conflict,
                BulkState::Denied => Outcome::Denied,
                BulkState::Failed => Outcome::Failed(result.message.unwrap_or_default()),
            })
            .collect(),
        Response::Error(error) if error.kind == ErrorKind::OutcomeUnknown => {
            batch.iter().map(|_| Outcome::Unknown).collect()
        }
        Response::Error(error) => batch
            .iter()
            .map(|_| Outcome::Failed(error.message.clone()))
            .collect(),
        other => {
            let message = crate::model::unexpected(&other).message;
            batch
                .iter()
                .map(|_| Outcome::Failed(message.clone()))
                .collect()
        }
    }
}

fn shown(value: Option<&Value>) -> String {
    value.map_or_else(
        || "not there".to_owned(),
        |value| format!("{} {}", value.kind().name(), value_text(value)),
    )
}

/// What the dry run says about a row, and whether it is part of the run.
fn verdict_words(verdict: Option<&Verdict>) -> (String, &'static str) {
    match verdict {
        Some(Verdict::Write { before, after }) => (
            format!(
                "{} → {}",
                shown(before.as_ref()),
                after
                    .as_ref()
                    .map_or_else(|| "removed".to_owned(), |v| shown(Some(v)))
            ),
            "will change",
        ),
        Some(Verdict::Delete) => (String::new(), "will be deleted"),
        Some(Verdict::Same) => (String::new(), "already has this value · left out"),
        Some(Verdict::Moved) => (
            String::new(),
            "changed on the server since listed · left out",
        ),
        Some(Verdict::Gone) => (String::new(), "no longer exists · left out"),
        None => (String::new(), ""),
    }
}

fn outcome_words(kind: Kind, outcome: &Outcome) -> String {
    match outcome {
        Outcome::Applied(_) if kind == Kind::Delete => "Deleted".to_owned(),
        Outcome::Applied(_) => "Updated".to_owned(),
        Outcome::Conflict => "Changed on the server after the dry run. Not written.".to_owned(),
        Outcome::Denied => "Permission denied. Not written.".to_owned(),
        Outcome::Failed(message) => format!("Refused. Not written. {message}"),
        Outcome::Unknown => "Sent, no response. May or may not be applied.".to_owned(),
        Outcome::Unclear => "Neither as planned nor as before. Open it to see.".to_owned(),
        Outcome::NotSent => "Not written.".to_owned(),
    }
}

/// The field, and the value to set it to or that it is removed.
#[component]
fn Setup(bulk: Bulk) -> impl IntoView {
    let app = expect_context::<App>();
    let total = move || bulk.rows.with(Vec::len);
    let go = move |ev: leptos::ev::SubmitEvent| {
        ev.prevent_default();
        bulk.plan(app);
    };
    view! {
        <p class="dlg-note">
            {move || format!("Choose one field and a typed value for the {} selected documents. ", total())}
            "You will see every change before anything is written. Only this field is touched."
        </p>
        <form class="addf" id="bulk-setup" on:submit=go>
            <label>"Field"
                <input id="bulk-field" class="mono" autocomplete="off" spellcheck="false"
                    prop:value=move || bulk.field.get()
                    on:input=move |ev| bulk.field.set(event_target_value(&ev)) />
            </label>
            <label>"Do"
                <select id="bulk-do" on:change=move |ev| bulk.remove.set(event_target_value(&ev) == "Remove the field")>
                    <option>"Set to"</option>
                    <option>"Remove the field"</option>
                </select>
            </label>
            <Show when=move || !bulk.remove.get()>
                <label>"Type"
                    <select id="bulk-type" prop:value=move || bulk.value_kind.get()
                        on:change=move |ev| bulk.value_kind.set(event_target_value(&ev))>
                        {TYPES.into_iter().map(|t| view! { <option>{t}</option> }).collect_view()}
                    </select>
                </label>
                <label>"Value"
                    <input id="bulk-value" class="mono" autocomplete="off" spellcheck="false"
                        disabled=move || bulk.value_kind.with(|k| no_text(k))
                        placeholder=move || bulk.value_kind.with(|k| hint(k))
                        prop:value=move || bulk.text.get()
                        on:input=move |ev| bulk.text.set(event_target_value(&ev)) />
                </label>
            </Show>
            <button type="submit" id="bulk-dry" class="btn primary">"Dry run"</button>
        </form>
        <Show when=move || bulk.problem.with(Option::is_some)>
            <p class="err-text" role="alert">{icon(Icon::CircleAlert)} {move || bulk.problem.get()}</p>
        </Show>
    }
}

/// One line per document: what the dry run found, then how its write ended.
#[component]
fn Rows(bulk: Bulk) -> impl IntoView {
    view! {
        <div class="bulk-rows" id="bulk-rows">
            <table class="ed-compare">
                <thead><tr><th>"Document"</th><th>"Change"</th><th>"State"</th></tr></thead>
                <tbody>
                    {move || bulk.rows.get().into_iter().map(|row| {
                        let (change, state) = verdict_words(row.verdict.as_ref());
                        let left_out = row.verdict.as_ref().is_some_and(|v| !v.included());
                        let state = row.outcome.as_ref().map_or_else(
                            || state.to_owned(),
                            |outcome| outcome_words(bulk.kind.get_untracked(), outcome),
                        );
                        view! {
                            <tr class:out=left_out>
                                <td class="nm">{row.id}</td>
                                <td class="mono">{change}</td>
                                <td>{state}</td>
                            </tr>
                        }
                    }).collect_view()}
                </tbody>
            </table>
        </div>
    }
}

/// The dry run's result and the typed confirmation.
#[component]
fn Review(bulk: Bulk) -> impl IntoView {
    let app = expect_context::<App>();
    let matches = move || {
        bulk.included() != 0 && (!app.must_type() || bulk.typed.with(|t| *t == bulk.phrase()))
    };
    let deleting = move || bulk.kind.get() == Kind::Delete;
    view! {
        <p class="dlg-note" id="bulk-summary">
            {move || {
                let total = bulk.rows.with(Vec::len);
                let verb = if deleting() { "will be deleted" } else { "will change" };
                format!(
                    "Each document was read again just now. {} of {total} {verb}; the rest are left out. ",
                    bulk.included()
                )
            }}
            {move || if deleting() {
                "Subcollections are not listed here and are not deleted. A deleted document cannot be restored from this dialog."
            } else {
                "Only this field is written; other fields and subcollections are untouched."
            }}
        </p>
        <Rows bulk />
        <Show when=move || bulk.included() != 0 && app.must_type()>
            <div class="addf">
                <label>{move || format!("Type \"{}\" to continue.", bulk.phrase())}
                    <input id="bulk-confirm" class="mono" autocomplete="off"
                        prop:value=move || bulk.typed.get()
                        on:input=move |ev| bulk.typed.set(event_target_value(&ev)) />
                </label>
            </div>
        </Show>
        <div class="dlg-actions">
            <button class="btn" on:click=move |_| bridge::close_dialog(DIALOG)>"Cancel"</button>
            <button id="bulk-go" class="btn" class:danger=deleting class:primary=move || !deleting()
                disabled=move || !matches() on:click=move |_| bulk.run(app)>
                {move || if deleting() {
                    format!("Delete {} documents", bulk.included())
                } else {
                    format!("Update {} documents", bulk.included())
                }}
            </button>
        </div>
    }
}

/// Each document's outcome, and what can be done about those not written.
#[component]
fn Done(bulk: Bulk) -> impl IntoView {
    let app = expect_context::<App>();
    let applied = move || bulk.count(|o| matches!(o, Outcome::Applied(_)));
    let unknown = move || bulk.count(|o| *o == Outcome::Unknown);
    let not_done = move || bulk.count(|o| !matches!(o, Outcome::Applied(_) | Outcome::Unknown));
    view! {
        <p class="dlg-note" id="bulk-result">
            {move || {
                let verb = if bulk.kind.get() == Kind::Delete { "deleted" } else { "updated" };
                format!("{} {verb}, {} not written, {} with no answer.", applied(), not_done(), unknown())
            }}
            <Show when=move || unknown() != 0>
                " Verify first: retry and revert are off until the unknown outcomes are resolved."
            </Show>
        </p>
        <Rows bulk />
        <div class="dlg-actions">
            <Show when=move || unknown() != 0>
                <button id="bulk-verify" class="btn primary" on:click=move |_| bulk.verify(app)>
                    "Verify by reading them"
                </button>
            </Show>
            <Show when=move || unknown() == 0 && not_done() != 0>
                <button id="bulk-retry" class="btn" on:click=move |_| bulk.retry()>
                    {move || format!("Dry-run the {} not written again", not_done())}
                </button>
            </Show>
            <Show when=move || unknown() == 0 && applied() != 0 && bulk.kind.get() == Kind::Edit>
                <button id="bulk-revert" class="btn" on:click=move |_| bulk.revert()>
                    "Revert: dry-run putting the old values back"
                </button>
            </Show>
            <button id="bulk-close" class="btn" on:click=move |_| bridge::close_dialog(DIALOG)>"Close"</button>
        </div>
    }
}

/// The bulk dialog.
#[component]
pub(crate) fn BulkDialog(bulk: Bulk) -> impl IntoView {
    let title = move || match bulk.kind.get() {
        Kind::Edit => "Edit one field in the selected documents",
        Kind::Delete => "Delete the selected documents",
        Kind::Revert => "Revert: put the old values back",
    };
    view! {
        <dialog id=DIALOG aria-labelledby="bulk-title">
            <div class="dlg-body">
                <h2 id="bulk-title">{title}</h2>
                <Show when=move || bulk.error.with(Option::is_some)>
                    <div class="banner err" role="alert">
                        {icon(Icon::CircleAlert)}
                        <span class="grow">
                            <b>{move || bulk.error.with(|e| e.as_ref().map(|e| failure_title(e.kind)))}</b>
                            " "
                            {move || bulk.error.with(|e| e.as_ref().map(|e| e.message.clone()))}
                        </span>
                    </div>
                </Show>
                {move || match bulk.stage.get() {
                    Stage::Setup => view! {
                        <Setup bulk />
                        <div class="dlg-actions">
                            <button class="btn" on:click=move |_| bridge::close_dialog(DIALOG)>"Cancel"</button>
                        </div>
                    }.into_any(),
                    Stage::Checking => view! {
                        <p class="dlg-note">"Re-reading each document to build the dry run. Nothing is written yet."</p>
                    }.into_any(),
                    Stage::Review => view! { <Review bulk /> }.into_any(),
                    Stage::Running => view! {
                        <p class="dlg-note">"Writing. Each document is written only if it is unchanged since the dry run."</p>
                        <Rows bulk />
                        <div class="dlg-actions">
                            <button class="btn" disabled=move || bulk.stop.get() on:click=move |_| bulk.stop.set(true)>
                                {move || if bulk.stop.get() { "Stopping after the current batch" } else { "Stop after the current batch" }}
                            </button>
                        </div>
                    }.into_any(),
                    Stage::Done => view! { <Done bulk /> }.into_any(),
                }}
            </div>
        </dialog>
    }
}
