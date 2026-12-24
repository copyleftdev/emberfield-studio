//! What the UI holds: loaded documents as typed values, and the app's signals.

use ef_api::{ApiError, ErrorKind, Request, Response, Status};
use ef_core::columns::{Column, sample};
use ef_query::{Filter, Op, Query, UnaryOp};
use ef_value::{FieldPath, Fields, Value};
use leptos::prelude::*;
use std::collections::BTreeSet;

/// A place in the workbench: the entries of the left navigation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    /// Collections and their documents.
    Explorer,
    /// Queries written as text.
    Query,
    /// One document, read and edited as a draft.
    Editor,
    /// The queries saved for this database.
    Saved,
    /// The database's index definitions.
    Indexes,
    /// The writes this app sent in this session.
    Activity,
    /// Appearance and the connection.
    Settings,
}

/// One server-side filter on a top-level field.
#[derive(Debug, Clone, PartialEq)]
pub struct Clause {
    /// The literal field name.
    pub field: String,
    /// The comparison.
    pub op: Op,
    /// The value compared with.
    pub value: Value,
}

/// What the explorer would ask for: filters and sort. The draft is what the toolbar shows; it
/// only reaches the server when the person runs it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Draft {
    /// The filters; a document must match all of them.
    pub clauses: Vec<Clause>,
    /// The sort: field name and whether it is descending, in priority order.
    pub sort: Vec<(String, bool)>,
}

pub use crate::doc::EditorDoc;

/// Everything one tab holds while another is in front.
#[derive(Debug, Clone, PartialEq, Default)]
struct Slot {
    /// The collection an explorer tab shows; `None` for Query Studio's slot.
    collection: Option<String>,
    sql: String,
    draft: Draft,
    ran: Draft,
    current: Option<String>,
    loaded: Option<Loaded>,
    selected: Option<usize>,
    page_error: Option<ApiError>,
    trail: Vec<Doc>,
}

/// The slot that belongs to Query Studio. It always exists.
const QUERY_SLOT: usize = 0;

/// The default number of documents a query with no `LIMIT` loads. [P] spec §07: "Default limit 50".
pub const DEFAULT_LIMIT: i32 = ef_api::DEFAULT_LIMIT;

/// One loaded document.
#[derive(Debug, Clone, PartialEq)]
pub struct Doc {
    /// The path below the document root.
    pub path: String,
    /// The document ID: the last path segment.
    pub id: String,
    /// The typed fields.
    pub fields: Fields,
    /// When it was created, as the server reported.
    pub create_time: Option<String>,
    /// When it last changed, as the server reported.
    pub update_time: Option<String>,
}

/// The result of one query run, as shown in the grid.
#[derive(Debug, Clone, PartialEq)]
pub struct Loaded {
    /// The query text that ran.
    pub sql: String,
    /// The limit that was sent, if any.
    pub limit: Option<i32>,
    /// Whether that limit came from the query text, not the default.
    pub limit_written: bool,
    /// Whether this is an aggregation: one row of aggregate values, not documents.
    pub aggregate: bool,
    /// The interface the query ran through.
    pub engine: ef_api::Engine,
    /// The documents, in the server's order.
    pub docs: Vec<Doc>,
    /// The columns sampled from those documents.
    pub columns: Vec<Column>,
    /// The server's snapshot time.
    pub read_time: Option<String>,
    /// What the server reported about the cost, if anything.
    pub stats: Option<ef_api::QueryStats>,
    /// The round trip as this window measured it, in milliseconds. Not server time.
    pub elapsed_ms: f64,
}

pub(crate) fn decode_error(path: &str, error: &impl core::fmt::Display) -> ApiError {
    ApiError {
        kind: ErrorKind::Other,
        message: format!("{path}: {error}"),
    }
}

impl Loaded {
    /// Decode a result from the shell. A field that does not decode fails the whole result:
    /// showing the document without it would be a silent lie.
    fn from_result(result: ef_api::QueryResult, query: &Query) -> Result<Self, ApiError> {
        let group = query.source.all_descendants;
        let mut docs = Vec::with_capacity(result.documents.len());
        for document in result.documents {
            let fields = ef_value::decode_fields(document.fields)
                .map_err(|e| decode_error(&document.path, &e))?;
            // In a collection group the same ID can sit under many parents: show the path.
            let id = if group {
                document.path.clone()
            } else {
                document
                    .path
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            };
            docs.push(Doc {
                path: document.path,
                id,
                fields,
                create_time: document.create_time,
                update_time: document.update_time,
            });
        }
        let aggregate = result.aggregates.is_some();
        if let Some(values) = result.aggregates {
            let fields =
                ef_value::decode_fields(values).map_err(|e| decode_error("aggregate", &e))?;
            docs.push(Doc {
                path: String::new(),
                id: "aggregate".to_owned(),
                fields,
                create_time: None,
                update_time: None,
            });
        }
        let columns = sample(docs.iter().map(|doc| &doc.fields));
        Ok(Self {
            sql: result.sql,
            limit: result.limit,
            limit_written: query.limit.is_some(),
            aggregate,
            engine: result.engine,
            docs,
            columns,
            read_time: result.read_time,
            stats: result.stats,
            elapsed_ms: 0.0,
        })
    }
}

/// The collection path a query reads, when it reads one collection and not a group.
fn collection_of(query: &Query) -> Option<String> {
    if query.source.all_descendants {
        return None;
    }
    Some(match &query.source.parent {
        Some(parent) => format!("{parent}/{}", query.source.collection_id),
        None => query.source.collection_id.clone(),
    })
}

fn clause_filter(clause: &Clause) -> Option<Filter> {
    let path = FieldPath::field(&clause.field).ok()?;
    Some(match (&clause.value, clause.op) {
        (Value::Null, Op::Eq) => Filter::Unary {
            path,
            op: UnaryOp::IsNull,
        },
        (Value::Null, Op::Ne) => Filter::Unary {
            path,
            op: UnaryOp::IsNotNull,
        },
        (value, op) => Filter::Field {
            path,
            op,
            value: value.clone(),
        },
    })
}

/// The query text for a collection path with a draft's filters and sort, or `None` if that is
/// not a query this build can write.
fn explorer_sql(collection: &str, draft: &Draft) -> Option<String> {
    let (parent, id) = match collection.rsplit_once('/') {
        Some((parent, id)) => (Some(parent.to_owned()), id),
        None => (None, collection),
    };
    let mut filters = draft
        .clauses
        .iter()
        .map(clause_filter)
        .collect::<Option<Vec<_>>>()?;
    let filter = if filters.len() > 1 {
        Some(Filter::And(filters))
    } else {
        filters.pop()
    };
    let order_by = draft
        .sort
        .iter()
        .map(|(name, descending)| {
            Some(ef_query::Order {
                path: FieldPath::field(name).ok()?,
                descending: *descending,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    let query = Query {
        source: ef_query::Source {
            parent,
            collection_id: id.to_owned(),
            all_descendants: false,
        },
        projection: ef_query::Projection::All,
        filter,
        order_by,
        limit: None,
        offset: None,
    };
    let sql = query.to_sql();
    // The text is only used if it reads back as the same query.
    (ef_query::parse(&sql).ok()? == query).then_some(sql)
}

/// The app's state. Copyable: each field is a signal.
#[derive(Debug, Clone, Copy)]
pub struct App {
    /// The shell's status; `None` until the first answer.
    pub status: RwSignal<Option<Status>>,
    /// Why the last connect or status request failed.
    pub connect_error: RwSignal<Option<ApiError>>,
    /// Whether a connect or status request is in flight.
    pub connecting: RwSignal<bool>,
    /// The root collection IDs.
    pub collections: RwSignal<Vec<String>>,
    /// Why the collections could not be listed.
    pub collections_error: RwSignal<Option<ApiError>>,
    /// The query text in the editor.
    pub sql: RwSignal<String>,
    /// The collection path the grid is showing or loading; `None` for a collection group.
    pub current: RwSignal<Option<String>>,
    /// The last result that loaded. Kept while a refresh runs or fails, and labelled as such.
    pub loaded: RwSignal<Option<Loaded>>,
    /// Whether a scan is in flight.
    pub busy: RwSignal<bool>,
    /// Why the last scan failed.
    pub page_error: RwSignal<Option<ApiError>>,
    /// The selected row.
    pub selected: RwSignal<Option<usize>>,
    /// The missing documents found in a collection, by "Missing parents…": the collection and
    /// their paths. Kept until another collection is looked through.
    pub missing: RwSignal<Option<(String, Vec<String>)>>,
    /// The number of the latest scan; an answer to an older one is dropped.
    run: RwSignal<u64>,
    /// Which part of the workbench is in front.
    pub region: RwSignal<Region>,
    /// The explorer's filters and sort as the toolbar shows them.
    pub draft: RwSignal<Draft>,
    /// The filters and sort the loaded rows came from.
    pub ran: RwSignal<Draft>,
    /// Text to narrow the loaded rows by. Never sent to the server.
    pub find: RwSignal<String>,
    /// The paths of the rows whose boxes are ticked.
    pub checked: RwSignal<BTreeSet<String>>,
    /// Whether the inspector is shown.
    pub inspector: RwSignal<bool>,
    /// Whether the navigation is shown on a narrow window, where it is an overlay.
    pub nav_open: RwSignal<bool>,
    /// Whether Google refused to list this database's indexes.
    pub indexes_denied: RwSignal<bool>,
    /// Counts the times the workspace was emptied, so that connecting again to the same
    /// database is still seen as a new connection.
    pub session: RwSignal<u32>,
    /// A short confirmation to show for a moment.
    pub toast: RwSignal<Option<String>>,
    /// The query runs of this session, newest first.
    pub(crate) runs: RwSignal<Vec<crate::runs::Run>>,
    /// The queries saved for the live database.
    pub(crate) saved: RwSignal<Vec<ef_api::SavedQuery>>,
    /// Why the saved queries could not be read or changed.
    pub(crate) saved_problem: RwSignal<Option<ApiError>>,
    /// The writes this app sent in this session, newest first.
    pub(crate) activity: RwSignal<Vec<crate::activity::Entry>>,
    /// The pages before the one on screen: for each, the last document of the page before it,
    /// which is where that page starts after. Empty on the first page.
    pub trail: RwSignal<Vec<Doc>>,
    /// Whether the page on screen is known to be the last: the page after it came back empty.
    pub last_page: RwSignal<bool>,
    /// Whether Query Studio runs its query as a pipeline, where the database can.
    pub(crate) as_pipeline: RwSignal<bool>,
    /// Whether the confirmation on screen offers to undo a delete.
    pub toast_undo: RwSignal<bool>,
    /// The last document deleted in this session, while its delete can still be undone.
    pub deleted: RwSignal<Option<crate::doc::Deleted>>,
    /// Whether a draft save is in flight, and whether another is wanted after it.
    pub(crate) draft_saving: StoredValue<(bool, bool)>,
    /// The document open in the editor, if any.
    pub editor: RwSignal<Option<EditorDoc>>,
    /// Why the editor's last read or commit failed.
    pub editor_error: RwSignal<Option<ApiError>>,
    /// Whether the editor is reading or committing.
    pub editor_busy: RwSignal<bool>,
    /// What checking the server after an unanswered write found, when it was not an error.
    pub editor_note: RwSignal<Option<String>>,
    /// The open tabs: Query Studio's slot first, then one per collection.
    slots: RwSignal<Vec<Slot>>,
    /// The slot in front.
    active: RwSignal<usize>,
    /// The explorer tab to come back to from another region.
    explorer_tab: RwSignal<Option<usize>>,
    /// Live updates for the query on screen.
    pub(crate) live: crate::live::Live,
    /// The Query Studio tab to come back to. The first one always exists.
    query_tab: RwSignal<usize>,
}

impl App {
    /// Fresh state.
    #[must_use]
    pub fn new() -> Self {
        Self {
            status: RwSignal::new(None),
            connect_error: RwSignal::new(None),
            connecting: RwSignal::new(false),
            collections: RwSignal::new(Vec::new()),
            collections_error: RwSignal::new(None),
            sql: RwSignal::new(String::new()),
            current: RwSignal::new(None),
            loaded: RwSignal::new(None),
            busy: RwSignal::new(false),
            page_error: RwSignal::new(None),
            selected: RwSignal::new(None),
            missing: RwSignal::new(None),
            run: RwSignal::new(0),
            region: RwSignal::new(Region::Explorer),
            draft: RwSignal::new(Draft::default()),
            ran: RwSignal::new(Draft::default()),
            find: RwSignal::new(String::new()),
            checked: RwSignal::new(BTreeSet::new()),
            inspector: RwSignal::new(!inspector_floats()),
            nav_open: RwSignal::new(false),
            indexes_denied: RwSignal::new(false),
            session: RwSignal::new(0),
            toast: RwSignal::new(None),
            activity: RwSignal::new(Vec::new()),
            saved: RwSignal::new(Vec::new()),
            runs: RwSignal::new(Vec::new()),
            saved_problem: RwSignal::new(None),
            trail: RwSignal::new(Vec::new()),
            as_pipeline: RwSignal::new(false),
            last_page: RwSignal::new(false),
            toast_undo: RwSignal::new(false),
            deleted: RwSignal::new(None),
            draft_saving: StoredValue::new((false, false)),
            editor: RwSignal::new(None),
            editor_error: RwSignal::new(None),
            editor_busy: RwSignal::new(false),
            editor_note: RwSignal::new(None),
            slots: RwSignal::new(vec![Slot::default()]),
            active: RwSignal::new(QUERY_SLOT),
            explorer_tab: RwSignal::new(None),
            query_tab: RwSignal::new(QUERY_SLOT),
            live: crate::live::Live::new(),
        }
    }

    /// Whether a connection is live.
    #[must_use]
    pub fn connected(self) -> bool {
        self.status
            .with(|s| s.as_ref().is_some_and(|s| s.connection.is_some()))
    }

    fn take_status(self, response: Response) {
        self.connecting.set(false);
        match response {
            Response::Status(status) => {
                self.connect_error.set(None);
                self.status.set(Some(status));
            }
            Response::Error(error) => self.connect_error.set(Some(error)),
            other => self.connect_error.set(Some(unexpected(&other))),
        }
    }

    /// Ask the shell where things stand.
    pub fn refresh_status(self) {
        self.connecting.set(true);
        leptos::task::spawn_local(async move {
            self.take_status(crate::bridge::call(&Request::Status).await);
        });
    }

    /// Connect to an emulator. The root lists collections whenever a connection appears.
    pub fn connect_emulator(self, host: String, project: String, database: String) {
        // From the switcher there is a connection already: what it loaded goes first.
        if self.connected() {
            self.reset_workspace();
        }
        self.connecting.set(true);
        leptos::task::spawn_local(async move {
            let request = Request::ConnectEmulator {
                host,
                project,
                database,
            };
            self.take_status(crate::bridge::call(&request).await);
        });
    }

    /// Ask the shell where things stand without marking the screen as busy: for polling.
    pub fn poll_status(self) {
        leptos::task::spawn_local(async move {
            if let Response::Status(status) = crate::bridge::call(&Request::Status).await {
                self.status.set(Some(status));
            }
        });
    }

    /// Send a request whose answer is a status: a connect, a sign-in step, a settings change.
    pub fn send(self, request: Request) {
        self.connecting.set(true);
        leptos::task::spawn_local(async move {
            self.take_status(crate::bridge::call(&request).await);
        });
    }

    /// Ask whether this account may list the database's indexes, to mark the navigation entry.
    /// One metadata request per connection; no index is shown from it.
    pub fn probe_indexes(self) {
        self.indexes_denied.set(false);
        leptos::task::spawn_local(async move {
            if let Response::Error(error) = crate::bridge::call(&Request::ListIndexes).await {
                self.indexes_denied
                    .set(error.kind == ErrorKind::PermissionDenied);
            }
        });
    }

    /// Connect somewhere else: everything loaded through the present connection goes first.
    pub fn switch_to(self, request: Request) {
        self.reset_workspace();
        self.send(request);
    }

    /// Drop the connection and everything loaded through it.
    pub fn disconnect(self) {
        self.reset_workspace();
        leptos::task::spawn_local(async move {
            self.take_status(crate::bridge::call(&Request::Disconnect).await);
        });
    }

    /// Forget everything loaded through the connection.
    fn reset_workspace(self) {
        self.missing.set(None);
        self.live.stop();
        self.live.clear_marks();
        self.session.update(|n| *n = n.wrapping_add(1));
        self.collections.set(Vec::new());
        self.sql.set(String::new());
        self.current.set(None);
        self.loaded.set(None);
        self.selected.set(None);
        self.page_error.set(None);
        self.run.update(|n| *n += 1);
        self.draft.set(Draft::default());
        self.ran.set(Draft::default());
        self.find.set(String::new());
        self.checked.set(BTreeSet::new());
        self.slots.set(vec![Slot::default()]);
        self.active.set(QUERY_SLOT);
        self.explorer_tab.set(None);
        self.query_tab.set(QUERY_SLOT);
        self.activity.set(Vec::new());
        self.saved.set(Vec::new());
        self.runs.set(Vec::new());
        self.trail.set(Vec::new());
        self.last_page.set(false);
        self.editor.set(None);
        self.editor_error.set(None);
        self.deleted.set(None);
        self.region.set(Region::Explorer);
    }

    /// List the root collections.
    pub fn load_collections(self) {
        leptos::task::spawn_local(async move {
            let request = Request::ListCollections {
                parent: None,
                page_token: None,
            };
            match crate::bridge::call(&request).await {
                Response::Collections(page) => {
                    self.collections_error.set(None);
                    self.collections.set(page.ids);
                }
                Response::Error(error) => self.collections_error.set(Some(error)),
                other => self.collections_error.set(Some(unexpected(&other))),
            }
        });
    }

    /// Put the live state away in the slot in front, and bring `index` forward.
    fn activate(self, index: usize) {
        let from = self.active.get_untracked();
        if from == index {
            return;
        }
        // A watch belongs to the rows it was started on.
        self.live.stop();
        self.live.clear_marks();
        // An answer still on its way belongs to the tab that asked; it is dropped.
        self.run.update(|n| *n += 1);
        self.busy.set(false);
        let stash = Slot {
            collection: None,
            sql: self.sql.get_untracked(),
            draft: self.draft.get_untracked(),
            ran: self.ran.get_untracked(),
            current: self.current.get_untracked(),
            loaded: self.loaded.get_untracked(),
            selected: self.selected.get_untracked(),
            page_error: self.page_error.get_untracked(),
            trail: self.trail.get_untracked(),
        };
        let mut next = None;
        self.slots.update(|slots| {
            if let Some(slot) = slots.get_mut(from) {
                *slot = Slot {
                    collection: slot.collection.take(),
                    ..stash
                };
            }
            next = slots.get(index).cloned();
        });
        let Some(next) = next else { return };
        self.active.set(index);
        self.trail.set(next.trail);
        self.last_page.set(false);
        self.sql.set(next.sql);
        self.draft.set(next.draft);
        self.ran.set(next.ran);
        self.current.set(next.current);
        self.loaded.set(next.loaded);
        self.selected.set(next.selected);
        self.page_error.set(next.page_error);
        self.find.set(String::new());
        self.checked.set(BTreeSet::new());
    }

    /// Bring a part of the workbench forward, with the tab it last showed.
    pub fn go(self, region: Region) {
        self.nav_open.set(false);
        match region {
            Region::Query => self.activate(self.query_tab.get_untracked()),
            Region::Explorer => {
                if let Some(tab) = self.explorer_tab.get_untracked() {
                    self.activate(tab);
                }
            }
            Region::Settings
            | Region::Editor
            | Region::Activity
            | Region::Saved
            | Region::Indexes => {}
        }
        self.region.set(region);
    }

    /// The open explorer tabs: slot number and collection path.
    #[must_use]
    pub fn tabs(self) -> Vec<(usize, String)> {
        self.slots.with(|slots| {
            slots
                .iter()
                .enumerate()
                .filter_map(|(index, slot)| Some((index, slot.collection.clone()?)))
                .collect()
        })
    }

    /// The explorer tab in front, if the explorer has one.
    #[must_use]
    pub fn front_tab(self) -> Option<usize> {
        self.explorer_tab.get()
    }

    /// The collection the explorer tab in front shows.
    #[must_use]
    pub fn front_collection(self) -> Option<String> {
        let tab = self.explorer_tab.get()?;
        self.slots
            .with(|slots| slots.get(tab).and_then(|slot| slot.collection.clone()))
    }

    /// Bring an explorer tab forward.
    pub fn show_tab(self, index: usize) {
        self.explorer_tab.set(Some(index));
        self.region.set(Region::Explorer);
        self.activate(index);
    }

    /// Close an explorer tab. The one before it, if any, comes forward.
    pub fn close_tab(self, index: usize) {
        let front = self.explorer_tab.get_untracked();
        if front == Some(index) {
            // Step off the tab first, so its state is not written back into the list.
            let before = self
                .tabs()
                .into_iter()
                .map(|(other, _)| other)
                .rfind(|other| *other != index);
            match before {
                Some(other) => self.show_tab(other),
                None => {
                    self.activate(self.query_tab.get_untracked());
                    self.clear_front();
                }
            }
        }
        self.slots.update(|slots| {
            if index != QUERY_SLOT && index < slots.len() {
                drop(slots.remove(index));
            }
        });
        // Slots after the closed one moved down by one.
        let shift = |at: usize| if at > index { at - 1 } else { at };
        self.active.update(|at| *at = shift(*at));
        self.explorer_tab.update(|tab| *tab = tab.map(shift));
        self.query_tab.update(|at| *at = shift(*at));
    }

    /// The Query Studio tabs: slot number and the query text each was left with.
    #[must_use]
    pub fn query_tabs(self) -> Vec<(usize, String)> {
        let front = self.active.get();
        let live = self.sql.get();
        self.slots.with(|slots| {
            slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| slot.collection.is_none())
                .map(|(index, slot)| {
                    // The tab in front keeps its text in the editor, not in its slot.
                    let sql = if index == front {
                        live.clone()
                    } else {
                        slot.sql.clone()
                    };
                    (index, sql)
                })
                .collect()
        })
    }

    /// The Query Studio tab in front.
    #[must_use]
    pub fn front_query_tab(self) -> usize {
        self.query_tab.get()
    }

    /// Bring a Query Studio tab forward.
    pub fn show_query_tab(self, index: usize) {
        self.query_tab.set(index);
        self.activate(index);
        // Setting the region again would rebuild Query Studio, and its editor with it.
        if self.region.get_untracked() != Region::Query {
            self.region.set(Region::Query);
        }
    }

    /// Open an empty Query Studio tab. The most at once is a bound on the strip's width.
    pub fn new_query_tab(self) {
        const MAX_QUERY_TABS: usize = 12;
        if self.query_tabs().len() >= MAX_QUERY_TABS {
            return self.say("Close a query tab first: twelve are open.");
        }
        let mut index = QUERY_SLOT;
        self.slots.update(|slots| {
            slots.push(Slot::default());
            index = slots.len() - 1;
        });
        self.show_query_tab(index);
    }

    /// Close a Query Studio tab; the one before it comes forward. The first tab stays.
    pub fn close_query_tab(self, index: usize) {
        let is_query = self.slots.with_untracked(|slots| {
            slots
                .get(index)
                .is_some_and(|slot| slot.collection.is_none())
        });
        if index == QUERY_SLOT || !is_query {
            return;
        }
        if self.query_tab.get_untracked() == index {
            let before = self
                .query_tabs()
                .into_iter()
                .map(|(other, _)| other)
                .rfind(|other| *other < index)
                .unwrap_or(QUERY_SLOT);
            self.query_tab.set(before);
            if self.active.get_untracked() == index {
                self.activate(before);
            }
        }
        self.slots.update(|slots| {
            if index < slots.len() {
                drop(slots.remove(index));
            }
        });
        let shift = |at: usize| if at > index { at - 1 } else { at };
        self.active.update(|at| *at = shift(*at));
        self.explorer_tab.update(|tab| *tab = tab.map(shift));
        self.query_tab.update(|at| *at = shift(*at));
    }

    /// Leave the explorer with no tab in front. Query Studio's own state stays in its slot.
    fn clear_front(self) {
        self.explorer_tab.set(None);
    }

    /// Show a collection in the explorer: in its tab if it has one, else in a new tab, loading
    /// its first documents.
    pub fn open_collection(self, collection: String) {
        self.nav_open.set(false);
        let existing = self
            .tabs()
            .into_iter()
            .find(|(_, open)| *open == collection)
            .map(|(index, _)| index);
        if let Some(index) = existing {
            self.show_tab(index);
            if self.loaded.with_untracked(Option::is_none) {
                self.run_explorer();
            }
            return;
        }
        let mut index = QUERY_SLOT;
        self.slots.update(|slots| {
            slots.push(Slot {
                collection: Some(collection),
                ..Slot::default()
            });
            index = slots.len() - 1;
        });
        self.show_tab(index);
        self.run_explorer();
    }

    /// Run the explorer's draft: its filters and sort become the query that is sent.
    pub fn run_explorer(self) {
        let Some(collection) = self.front_collection_untracked() else {
            return;
        };
        let draft = self.draft.get_untracked();
        let Some(sql) = explorer_sql(&collection, &draft) else {
            self.page_error.set(Some(ApiError {
                kind: ErrorKind::Invalid,
                message: "These filters cannot be written as a query.".to_owned(),
            }));
            return;
        };
        self.ran.set(draft);
        self.sql.set(sql);
        self.checked.set(BTreeSet::new());
        self.run_query();
    }

    fn front_collection_untracked(self) -> Option<String> {
        let tab = self.explorer_tab.get_untracked()?;
        self.slots
            .with_untracked(|slots| slots.get(tab).and_then(|slot| slot.collection.clone()))
    }

    /// Whether the explorer's filters or sort differ from what the loaded rows came from.
    #[must_use]
    pub fn stale(self) -> bool {
        self.draft.with(|draft| self.ran.with(|ran| draft != ran))
    }

    /// The saved preferences, tracked.
    #[must_use]
    pub fn prefs(self) -> ef_api::Prefs {
        self.status
            .with(|s| s.as_ref().map(|s| s.prefs).unwrap_or_default())
    }

    /// The limit put on a query that names none, as it is set now.
    #[must_use]
    pub fn default_limit(self) -> i32 {
        self.status
            .with_untracked(|s| s.as_ref().map_or(DEFAULT_LIMIT, |s| s.prefs.default_limit))
    }

    /// Whether a delete must be confirmed by typing: always on a Google Cloud connection, and
    /// on an emulator unless the person turned it off.
    #[must_use]
    pub fn must_type(self) -> bool {
        self.status.with(|s| {
            s.as_ref().is_none_or(|s| {
                s.prefs.typed_confirm || s.connection.as_ref().is_none_or(|c| c.account.is_some())
            })
        })
    }

    /// Whether the database on the line runs pipelines: Enterprise edition, as the server said.
    #[must_use]
    pub fn runs_pipelines(self) -> bool {
        self.status.with(|s| {
            s.as_ref()
                .and_then(|s| s.connection.as_ref())
                .is_some_and(|c| c.edition == Some(ef_api::Edition::Enterprise))
        })
    }

    /// The interface the next run goes through. A pipeline only from Query Studio, only where
    /// the database has them, and only when asked for.
    #[must_use]
    pub fn engine(self) -> ef_api::Engine {
        let studio = self.active.get() == QUERY_SLOT;
        if studio && self.as_pipeline.get() && self.runs_pipelines() {
            ef_api::Engine::Pipeline
        } else {
            ef_api::Engine::Core
        }
    }

    /// Whether this connection may write.
    #[must_use]
    pub fn writable(self) -> bool {
        self.status.with(|s| {
            s.as_ref()
                .and_then(|s| s.connection.as_ref())
                .is_some_and(|c| !c.read_only)
        })
    }

    /// Show a short confirmation.
    pub fn say(self, message: &str) {
        self.toast_undo.set(false);
        self.toast.set(Some(message.to_owned()));
    }

    /// Stop waiting for the run in flight. The request is not withdrawn: Firestore may still
    /// finish it, and whatever it answers is dropped.
    pub fn stop_waiting(self) {
        if self.busy.get_untracked() {
            self.run.update(|n| *n += 1);
            self.busy.set(false);
            self.say("Stopped waiting. The query may still finish on the server.");
        }
    }

    /// Run the query in the editor from its first page. Text with problems is not sent; the
    /// editor shows them. If another run starts before this one answers, this answer is dropped.
    pub fn run_query(self) {
        self.run_page(Vec::new());
    }

    /// Load the page after the one on screen.
    pub fn next_page(self) {
        let last = self
            .loaded
            .with_untracked(|l| l.as_ref().and_then(|l| l.docs.last().cloned()));
        if let Some(last) = last {
            let mut trail = self.trail.get_untracked();
            trail.push(last);
            self.run_page(trail);
        }
    }

    /// Load the page before the one on screen, as it is now on the server.
    pub fn previous_page(self) {
        let mut trail = self.trail.get_untracked();
        if trail.pop().is_some() {
            self.run_page(trail);
        }
    }

    /// Put the answer to a page request on screen.
    fn show_page(self, trail: Vec<Doc>, outcome: Result<Loaded, ApiError>) {
        match outcome {
            // Nothing after the page on screen: stay on it, and say it is the last.
            Ok(loaded) if loaded.docs.is_empty() && !trail.is_empty() => {
                self.page_error.set(None);
                self.last_page.set(true);
                self.say("No more documents. This is the last page.");
            }
            Ok(loaded) => {
                let moved = self.trail.with_untracked(|t| t.len() != trail.len());
                let keep = self
                    .selected
                    .get_untracked()
                    .filter(|i| !moved && *i < loaded.docs.len());
                self.selected.set(keep);
                if moved {
                    self.checked.set(BTreeSet::new());
                }
                self.page_error.set(None);
                self.last_page.set(false);
                self.trail.set(trail);
                self.loaded.set(Some(loaded));
            }
            Err(error) => self.page_error.set(Some(error)),
        }
    }

    /// Run the query for the page that `trail` leads to.
    fn run_page(self, trail: Vec<Doc>) {
        let sql = self.sql.get_untracked();
        let Ok(query) = ef_query::parse(&sql) else {
            return;
        };
        let changed = self
            .loaded
            .with_untracked(|l| l.as_ref().is_none_or(|l| l.sql != sql));
        if changed {
            self.selected.set(None);
            self.loaded.set(None);
        }
        self.current.set(collection_of(&query));
        self.live.stop();
        self.live.clear_marks();
        self.busy.set(true);
        self.run.update(|n| *n += 1);
        let run = self.run.get_untracked();
        let started = crate::bridge::now_ms();
        let engine = untrack(move || self.engine());
        // A core page starts after a document; a pipeline page is counted.
        let cursor = (engine == ef_api::Engine::Core)
            .then(|| trail.last())
            .flatten();
        let after = cursor.map(|doc| ef_api::Document {
            path: doc.path.clone(),
            fields: ef_value::encode_fields(&doc.fields),
            create_time: None,
            update_time: None,
        });
        let pages_before = u32::try_from(trail.len()).unwrap_or(u32::MAX);
        let ran = sql.clone();
        leptos::task::spawn_local(async move {
            let request = Request::RunQuery {
                sql,
                default_limit: self.default_limit(),
                after,
                engine,
                pages_before,
            };
            let response = crate::bridge::call(&request).await;
            let elapsed_ms = crate::bridge::now_ms() - started;
            if self.run.get_untracked() != run {
                return;
            }
            self.busy.set(false);
            let page = trail.len() + 1;
            let outcome = match response {
                Response::Query(result) => {
                    Loaded::from_result(result, &query).map(|loaded| Loaded {
                        elapsed_ms,
                        ..loaded
                    })
                }
                Response::Error(error) => Err(error),
                other => Err(unexpected(&other)),
            };
            let ended = match &outcome {
                Ok(loaded) => crate::runs::Ended::Returned {
                    rows: loaded.docs.len(),
                    elapsed_ms,
                },
                Err(error) => crate::runs::Ended::Failed(error.clone()),
            };
            self.remember_run(ran, page, ended);
            self.show_page(trail, outcome);
        });
    }
}

impl Default for App {
    fn default() -> Self {
        Self::new()
    }
}

pub(crate) fn unexpected(response: &Response) -> ApiError {
    ApiError {
        kind: ErrorKind::Other,
        message: format!("unexpected answer: {response:?}"),
    }
}

/// The words for a failure: what happened, in the spec's voice.
#[must_use]
pub fn failure_title(kind: ErrorKind) -> &'static str {
    match kind {
        ErrorKind::NotConnected => "Not connected.",
        ErrorKind::Unreachable => "Disconnected.",
        ErrorKind::PermissionDenied => "Permission denied.",
        ErrorKind::Unauthenticated => "Sign-in expired.",
        ErrorKind::Invalid => "Request refused.",
        ErrorKind::NotFound => "Not found.",
        ErrorKind::ReadOnly => "Read-only connection.",
        ErrorKind::Conflict => "Changed on the server.",
        ErrorKind::OutcomeUnknown => "Outcome unknown.",
        ErrorKind::IndexRequired => "Index required.",
        ErrorKind::Other => "Request failed.",
    }
}

/// Whether the window is narrow enough that the inspector floats over the results instead of
/// sitting beside them. [B] The width is the one `workbench.css` switches layout at
/// (`max-width:1024px`); there the inspector starts closed, so it does not cover the rows.
fn inspector_floats() -> bool {
    const FLOATS_BELOW_PX: f64 = 1024.0;
    leptos::prelude::window()
        .inner_width()
        .ok()
        .and_then(|width| width.as_f64())
        .is_some_and(|width| width <= FLOATS_BELOW_PX)
}
