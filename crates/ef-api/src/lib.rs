//! The one vocabulary between the UI and the shell.
//!
//! The UI sends a [`Request`] as JSON and gets a [`Response`] as JSON. The shell owns every
//! credential: a service account key goes in once, when it is added, and no credential ever comes
//! back out. Documents travel as `google.firestore.v1.Value`-shaped JSON, so
//! the UI decodes them with `ef-value` and nothing is coerced in transit.

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};

/// What the UI asks of the shell.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Request {
    /// The current connection, the saved preferences and any emulators found on this machine.
    Status,
    /// Connect to a Firestore emulator.
    ConnectEmulator {
        /// `host:port`, no scheme.
        host: String,
        /// The project ID to use; the emulator keeps data per project.
        project: String,
        /// The database ID; `(default)` unless named.
        database: String,
    },
    /// The projects a Google account can see.
    ListProjects {
        /// The account's ID, from [`Status::accounts`].
        account: String,
    },
    /// The Firestore databases in one project.
    ListDatabases {
        /// The account's ID.
        account: String,
        /// The project ID.
        project: String,
    },
    /// Connect to a database on Google Cloud.
    ConnectGoogle {
        /// The account's ID.
        account: String,
        /// The project ID.
        project: String,
        /// The database ID.
        database: String,
        /// The label the person chose for this database. Never guessed.
        environment: Environment,
    },
    /// Add a service account: the text of its key file. The shell checks it and moves it into the
    /// keychain; it is never sent back.
    AddServiceAccountKey {
        /// The key file's JSON text.
        json: String,
    },
    /// Forget an added service account and delete its key from the keychain.
    RemoveAccount {
        /// The account's ID.
        account: String,
    },
    /// Read one document.
    GetDocument {
        /// The document path below the root, such as `orders/ord_1`.
        path: String,
    },
    /// Write some values of a document, only if the document is unchanged since it was read.
    /// What the writes do not name is left as it is.
    WriteDocument {
        /// The document path below the root.
        path: String,
        /// What to set and remove.
        writes: Vec<FieldWrite>,
        /// The document's `update_time` when it was read, RFC 3339: the write's precondition.
        base_update_time: String,
    },
    /// Read several documents in one call. The answer has one entry per path, in order.
    GetDocuments {
        /// The document paths below the root.
        paths: Vec<String>,
    },
    /// Write to several documents in one call. Each write stands or falls by itself and is
    /// applied only if its document is unchanged since `base_update_time`.
    BulkWrite {
        /// The writes. No path may appear twice.
        items: Vec<BulkItem>,
    },
    /// Create a document, only if there is none at that path.
    CreateDocument {
        /// The document path below the root.
        path: String,
        /// Its fields: field name to `google.firestore.v1.Value` JSON.
        fields: serde_json::Map<String, serde_json::Value>,
    },
    /// Keep a draft of a document of the live connection on this computer, replacing any
    /// earlier one for the same document.
    SaveDraft {
        /// The document path below the root.
        path: String,
        /// The draft.
        draft: SavedDraft,
    },
    /// Every project an account can see, each with its Firestore databases. Names and settings.
    ScanProjects {
        /// The account's ID.
        account: String,
    },
    /// Keep these connections for one-click return. Answers with the status.
    ImportConnections {
        /// The connections to keep.
        items: Vec<SavedConnection>,
    },
    /// Forget a saved connection. Answers with the status.
    RemoveConnection {
        /// The connection to forget.
        item: SavedConnection,
    },
    /// The composite indexes of the live connection's database. Definitions only.
    ListIndexes,
    /// What the live connection's credential may do in its project.
    Access,
    /// The queries saved for the live connection's database.
    ListQueries,
    /// Save a query under a name, replacing one of the same name. Nothing is sent to Firestore.
    SaveQuery {
        /// The name, unique within the database.
        name: String,
        /// The query text.
        sql: String,
    },
    /// Forget a saved query.
    DeleteQuery {
        /// Its name.
        name: String,
    },
    /// The kept draft of a document of the live connection, if any.
    LoadDraft {
        /// The document path below the root.
        path: String,
    },
    /// Forget the kept draft of a document of the live connection.
    DropDraft {
        /// The document path below the root.
        path: String,
    },
    /// Delete one document, only if it is unchanged since it was read. Documents in its
    /// subcollections are not deleted.
    DeleteDocument {
        /// The document path below the root.
        path: String,
        /// The document's `update_time` when it was read, RFC 3339: the delete's precondition.
        base_update_time: String,
    },
    /// Every document stored below a document: in its subcollections, and in theirs, each with
    /// its update time and fields.
    ListTree {
        /// The document path below the root.
        path: String,
    },
    /// The missing documents of a collection: never written, or deleted, with documents still
    /// below them. Reads the collection's names, up to a bound; each is billed as a read.
    ListMissing {
        /// The collection path below the root.
        collection: String,
    },
    /// Watch a query for live updates, replacing any watch already running. Firestore sends
    /// the query's present result first, which is billed like a run of it.
    Watch {
        /// The query text.
        sql: String,
        /// The limit to use when the text has none.
        default_limit: i32,
    },
    /// What the watch has received since the last poll.
    PollWatch,
    /// Stop watching.
    Unwatch,
    /// Drop the connection.
    Disconnect,
    /// One page of collection IDs under the root, or under the document at `parent`.
    ListCollections {
        /// A document path such as `orders/ord_1`, or `None` for the root.
        parent: Option<String>,
        /// The token from the previous page.
        page_token: Option<String>,
    },
    /// The first `limit` documents of a collection.
    Scan {
        /// A collection path such as `orders` or `orders/ord_1/items`.
        collection: String,
        /// The most documents to return.
        limit: i32,
    },
    /// Run a query written in Emberfield's SQL dialect (see `ef-query`).
    RunQuery {
        /// The query text.
        sql: String,
        /// The limit to send when the text has none.
        default_limit: i32,
        /// For the next page: the last document of the page before, as it was received. The
        /// results start after it. `None` for the first page.
        #[serde(default)]
        after: Option<Document>,
        /// Which of the database's query interfaces runs it.
        #[serde(default)]
        engine: Engine,
        /// For the next page of a pipeline run, which has no cursor: how many full pages came
        /// before. The results start `pages_before × default_limit` in.
        #[serde(default)]
        pages_before: u32,
    },
    /// How much this app keeps on this computer: recent databases, kept drafts, saved queries.
    LocalData,
    /// Forget everything of one kind kept on this computer. Nothing on a server is touched.
    ClearLocal {
        /// Which kind.
        what: LocalKind,
    },
    /// Save the appearance preferences.
    SetPrefs {
        /// The preferences to save.
        prefs: Prefs,
    },
}

/// One value a write sets or removes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldWrite {
    /// The literal map keys from the document down to the value: `["shipping", "city"]`.
    pub path: Vec<String>,
    /// The value as `google.firestore.v1.Value` JSON; `None` removes what is there.
    pub value: Option<serde_json::Value>,
}

/// One document's part of a bulk write.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BulkItem {
    /// The document path below the root.
    pub path: String,
    /// The document's `update_time` when the write was planned, RFC 3339.
    pub base_update_time: String,
    /// What to set and remove; `None` deletes the document.
    pub writes: Option<Vec<FieldWrite>>,
}

/// How one document's part of a bulk write ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkResult {
    /// What happened.
    pub state: BulkState,
    /// The document's new `update_time` after an applied update, RFC 3339.
    pub update_time: Option<String>,
    /// The server's message when the write was refused.
    pub message: Option<String>,
}

/// What happened to one write of a bulk write.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BulkState {
    /// Applied.
    Applied,
    /// The document changed or was deleted after the write was planned. Nothing was written.
    Conflict,
    /// The principal may not write this document. Nothing was written.
    Denied,
    /// Refused for another reason. Nothing was written.
    Failed,
}

/// A draft kept on this computer: what it would write, and the version it was made from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedDraft {
    /// The document's `update_time` when the draft was started, RFC 3339.
    pub base_update_time: String,
    /// What the draft sets and removes.
    pub writes: Vec<FieldWrite>,
}

/// What the shell answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "body", rename_all = "snake_case")]
pub enum Response {
    /// One document, or `None` if there is none at that path.
    Document(Option<Document>),
    /// A document was deleted.
    Deleted {
        /// `false` when the server confirmed the delete. `true` when the delete got no answer
        /// and a read of the path then found no document.
        found_gone: bool,
    },
    /// The answer to [`Request::GetDocuments`]: one entry per path asked, `None` where there
    /// is no document.
    Documents(Vec<Option<Document>>),
    /// The answer to [`Request::BulkWrite`]: one result per item, in order.
    Bulk(Vec<BulkResult>),
    /// The answer to [`Request::LoadDraft`].
    Draft(Option<SavedDraft>),
    /// The answer to [`Request::ListIndexes`].
    Indexes(IndexList),
    /// The answer to [`Request::Access`].
    Access(Access),
    /// The answer to [`Request::ScanProjects`].
    ProjectScan(ProjectScan),
    /// The answer to [`Request::ListTree`].
    Tree(Tree),
    /// The answer to [`Request::ListMissing`].
    Missing(Missing),
    /// The answer to [`Request::Watch`] and [`Request::PollWatch`].
    Watch(WatchState),
    /// The saved queries, by name: the answer to the saved-query requests.
    Queries(Vec<SavedQuery>),
    /// A write was applied.
    Written {
        /// The document's new `update_time`, RFC 3339.
        update_time: String,
    },
    /// The answer to [`Request::Status`], and to a connect or disconnect.
    Status(Status),
    /// The answer to [`Request::LocalData`] and [`Request::ClearLocal`].
    Local(LocalData),
    /// The answer to [`Request::ListCollections`].
    Collections(Collections),
    /// The answer to [`Request::ListProjects`].
    Projects(ProjectList),
    /// The answer to [`Request::ListDatabases`].
    Databases(DatabaseList),
    /// The answer to [`Request::Scan`].
    Page(Page),
    /// The answer to [`Request::RunQuery`].
    Query(QueryResult),
    /// The request was done and has nothing to return.
    Done,
    /// The request failed.
    Error(ApiError),
}

/// Where the app stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Status {
    /// The live connection, if any.
    pub connection: Option<Connection>,
    /// The saved appearance preferences.
    pub prefs: Prefs,
    /// Emulators found on this machine, for the onboarding screen.
    pub emulators: Vec<DetectedEmulator>,
    /// Google accounts ready to use: credentials found on this machine, then added keys.
    pub accounts: Vec<Account>,
    /// Databases connected to before, most recent first, for one-click return.
    pub recent: Vec<Recent>,
    /// Connections imported from a Google account, by project.
    #[serde(default)]
    pub saved: Vec<SavedConnection>,
}

/// A Google Cloud database kept for one-click return.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedConnection {
    /// The account's ID.
    pub account: String,
    /// The project ID.
    pub project: String,
    /// The project's display name, as it was when imported.
    pub project_name: String,
    /// The database ID.
    pub database: String,
    /// The label, once one was chosen. Never guessed from a name.
    pub environment: Option<Environment>,
}

/// One thing a watched query's stream said.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WatchChange {
    /// A document is in the result with these contents: new to it, or changed. The first of
    /// these, before the watch is live, are the result as it stood when the watch began.
    Upsert {
        /// The document.
        document: Document,
    },
    /// A document left the result: deleted, or no longer matching.
    Gone {
        /// Its path below the root.
        path: String,
    },
}

/// What a watch has to report.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct WatchState {
    /// The server has sent the whole present result; what follows are changes as they happen.
    pub live: bool,
    /// What arrived since the last poll, in order.
    pub changes: Vec<WatchChange>,
    /// Why the watch ended, once it has.
    pub ended: Option<String>,
}

/// One document below another.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeDoc {
    /// The document path below the root.
    pub path: String,
    /// When it last changed, RFC 3339, if the server said: the precondition for deleting it.
    pub update_time: Option<String>,
    /// What it held at that time: field name to `google.firestore.v1.Value` JSON. A delete
    /// that passes the precondition removes exactly these values.
    #[serde(default)]
    pub fields: serde_json::Map<String, serde_json::Value>,
}

/// The answer to [`Request::ListMissing`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missing {
    /// The paths of the missing documents, in name order.
    pub paths: Vec<String>,
    /// How many names were read to find them.
    pub read: usize,
    /// The collection holds more names than were read.
    pub partial: bool,
}

/// The answer to [`Request::ListTree`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tree {
    /// The documents, parents before their children.
    pub docs: Vec<TreeDoc>,
    /// There are more documents than were listed.
    pub partial: bool,
}

/// What a scan found in one project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanState {
    /// It has Firestore databases.
    Firestore,
    /// Firestore is on and there is no database.
    NoDatabases,
    /// The Firestore API is not enabled in the project.
    ApiOff,
    /// The account may not list the project's databases.
    NoAccess,
    /// The question could not be answered; the note says why.
    Failed,
}

/// One project of a scan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScannedProject {
    /// The project ID.
    pub id: String,
    /// The display name.
    pub name: String,
    /// What was found.
    pub state: ScanState,
    /// Its databases, the default one first.
    pub databases: Vec<DatabaseInfo>,
    /// Google's own words when it refused or failed.
    pub note: Option<String>,
}

/// The answer to [`Request::ScanProjects`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectScan {
    /// The projects, by ID.
    pub projects: Vec<ScannedProject>,
    /// The account sees more projects than were scanned.
    pub partial: bool,
}

/// A Google account the shell holds a credential for. The credential itself never appears.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// The ID to name this account in requests.
    pub id: String,
    /// Where the credential came from.
    pub source: AccountSource,
    /// The email address requests are made as, when the credential records it.
    pub email: Option<String>,
    /// The project offered as the first choice: gcloud's configured project, or the project a
    /// service account belongs to.
    pub default_project: Option<String>,
}

/// Where an account's credential came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountSource {
    /// `gcloud auth application-default login` on this machine.
    Gcloud,
    /// The file `GOOGLE_APPLICATION_CREDENTIALS` names.
    EnvFile,
    /// A service account key added in the app; the key is in the operating system's keychain.
    Key,
}

/// A database connected to before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recent {
    /// The account's ID, or `None` for an emulator.
    pub account: Option<String>,
    /// The emulator host, for an emulator.
    pub host: Option<String>,
    /// The project ID.
    pub project: String,
    /// The database ID.
    pub database: String,
    /// The label it was given.
    pub environment: Environment,
}

/// A project an account can see.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// The project ID.
    pub id: String,
    /// The display name.
    pub name: String,
}

/// The answer to [`Request::ListProjects`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectList {
    /// The account that was asked about.
    pub account: String,
    /// The projects, by ID.
    pub projects: Vec<Project>,
    /// Whether more exist than are listed.
    pub partial: bool,
}

/// A Firestore database.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseInfo {
    /// The database ID.
    pub id: String,
    /// Whether it is a native-mode database, which is what Emberfield works with.
    pub native: bool,
    /// The mode as the server names it, for display.
    pub mode: String,
    /// The edition, if the server said.
    pub edition: Option<Edition>,
    /// The location ID.
    pub location: String,
}

/// The interface a query is run through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    /// The core query interface, which every database has. It needs an index for most queries
    /// with more than one condition.
    #[default]
    Core,
    /// The pipeline interface of an Enterprise edition database. It needs no index.
    Pipeline,
}

/// A database's edition.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Edition {
    /// Standard.
    Standard,
    /// Enterprise.
    Enterprise,
}

impl Edition {
    /// The label shown next to a database.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Enterprise => "Enterprise",
        }
    }
}

/// A query kept under a name. Kept on this computer; never written to Firestore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedQuery {
    /// The name, unique within one database.
    pub name: String,
    /// The query text.
    pub sql: String,
}

/// One field of a composite index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexField {
    /// The field path.
    pub path: String,
    /// `ASCENDING`, `DESCENDING`, `CONTAINS` or `VECTOR`.
    pub mode: String,
    /// For a vector field, how many dimensions the index was built for.
    #[serde(default)]
    pub dimension: Option<u32>,
}

/// One composite index.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexInfo {
    /// The collection ID it covers.
    pub collection: String,
    /// `COLLECTION` or `COLLECTION_GROUP`.
    pub scope: String,
    /// `READY`, `CREATING` or `NEEDS_REPAIR`.
    pub state: String,
    /// Its fields, in index order.
    pub fields: Vec<IndexField>,
}

/// What a credential may do in its project: the answer to [`Request::Access`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Access {
    /// Whether permissions are checked at all: an emulator checks none, and `items` is empty.
    pub checked: bool,
    /// Each permission asked about, in a fixed order, and whether it is held.
    pub items: Vec<Permission>,
}

/// One IAM permission and whether the credential holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Permission {
    /// Its name, such as `datastore.entities.get`.
    pub name: String,
    /// Whether the credential holds it on the project.
    pub held: bool,
}

/// The answer to [`Request::ListIndexes`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexList {
    /// False for an emulator: it keeps no indexes and serves every query without one.
    pub kept: bool,
    /// The composite indexes, by collection.
    pub indexes: Vec<IndexInfo>,
    /// The server had more pages than were followed.
    pub partial: bool,
}

/// The answer to [`Request::ListDatabases`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DatabaseList {
    /// The project that was asked about.
    pub project: String,
    /// Its databases, the default one first.
    pub databases: Vec<DatabaseInfo>,
}

/// A live connection: the target and how it may be used. Shown in the top bar at all times.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Connection {
    /// The project ID.
    pub project: String,
    /// The database ID.
    pub database: String,
    /// The environment label.
    pub environment: Environment,
    /// Whether writes are refused by the shell.
    pub read_only: bool,
    /// The endpoint, for display: an emulator host or `firestore.googleapis.com`.
    pub endpoint: String,
    /// The account's ID, for a Google Cloud connection.
    pub account: Option<String>,
    /// The database's edition, if the server said.
    pub edition: Option<Edition>,
}

/// The environment a connection is labelled with. Set explicitly, never guessed from a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    /// A local emulator.
    Emulator,
    /// A development database.
    Development,
    /// A staging database.
    Staging,
    /// A production database.
    Production,
}

impl Environment {
    /// The label on the environment chip.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Emulator => "EMULATOR",
            Self::Development => "DEVELOPMENT",
            Self::Staging => "STAGING",
            Self::Production => "PRODUCTION",
        }
    }
}

/// An emulator found on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedEmulator {
    /// `host:port` of the Firestore emulator.
    pub host: String,
    /// The project it was started for, when known.
    pub project: Option<String>,
    /// How it was found, in words the onboarding screen can show.
    pub found_by: String,
}

/// The colour theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    /// Follow the operating system.
    #[default]
    System,
    /// Dark.
    Dark,
    /// Light.
    Light,
}

/// The row and control density.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Density {
    /// 32 px rows.
    Compact,
    /// 40 px rows.
    #[default]
    Standard,
    /// 48 px rows.
    Comfortable,
}

/// The limits a person may choose as the default for a query that names none. Choices, not
/// tuning: each is a page a grid can hold, and the first is the default.
pub const LIMIT_CHOICES: [i32; 5] = [50, 25, 100, 250, 500];

/// The limit put on a query that names none, unless the person chose another.
pub const DEFAULT_LIMIT: i32 = 50;

/// The key of a shortcut, pressed with Ctrl (⌘ on a Mac).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyName {
    /// The Enter key.
    Enter,
    /// A letter or a digit, lower case.
    Char(char),
}

/// A shortcut: Ctrl (⌘ on a Mac), Shift or not, and one key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chord {
    /// The key.
    pub key: KeyName,
    /// Whether Shift is held too.
    pub shift: bool,
}

impl Chord {
    /// Ctrl and a key, without Shift.
    #[must_use]
    pub const fn plain(key: KeyName) -> Self {
        Self { key, shift: false }
    }
}

/// What a shortcut does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Command {
    /// Open the command palette.
    Palette,
    /// Run the query.
    Run,
    /// In a draft: review the changes.
    Review,
    /// In a draft: undo the last edit.
    Undo,
    /// In a draft: redo.
    Redo,
    /// In a draft: redo, the second shortcut.
    RedoAlt,
}

impl Command {
    /// Every command that has a shortcut the user can change.
    pub const ALL: [Self; 6] = [
        Self::Palette,
        Self::Run,
        Self::Review,
        Self::Undo,
        Self::Redo,
        Self::RedoAlt,
    ];

    /// What the command does, for the list of shortcuts.
    #[must_use]
    pub const fn what(self) -> &'static str {
        match self {
            Self::Palette => "Command palette",
            Self::Run => "Run the query",
            Self::Review => "In a draft: review the changes",
            Self::Undo => "In a draft: undo the last edit",
            Self::Redo | Self::RedoAlt => "In a draft: redo",
        }
    }
}

/// The shortcuts the user can change. A field a saved record does not have takes its default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Keys {
    /// Open the command palette.
    pub palette: Chord,
    /// Run the query.
    pub run: Chord,
    /// Review a draft's changes.
    pub review: Chord,
    /// Undo in a draft.
    pub undo: Chord,
    /// Redo in a draft.
    pub redo: Chord,
    /// Redo in a draft, the second shortcut.
    pub redo_alt: Chord,
}

impl Default for Keys {
    fn default() -> Self {
        Self {
            palette: Chord::plain(KeyName::Char('k')),
            run: Chord::plain(KeyName::Enter),
            review: Chord::plain(KeyName::Char('s')),
            undo: Chord::plain(KeyName::Char('z')),
            redo: Chord {
                key: KeyName::Char('z'),
                shift: true,
            },
            redo_alt: Chord::plain(KeyName::Char('y')),
        }
    }
}

impl Keys {
    /// The shortcut for a command.
    #[must_use]
    pub const fn of(&self, command: Command) -> Chord {
        match command {
            Command::Palette => self.palette,
            Command::Run => self.run,
            Command::Review => self.review,
            Command::Undo => self.undo,
            Command::Redo => self.redo,
            Command::RedoAlt => self.redo_alt,
        }
    }

    /// Give a command another shortcut.
    pub const fn set(&mut self, command: Command, chord: Chord) {
        match command {
            Command::Palette => self.palette = chord,
            Command::Run => self.run = chord,
            Command::Review => self.review = chord,
            Command::Undo => self.undo = chord,
            Command::Redo => self.redo = chord,
            Command::RedoAlt => self.redo_alt = chord,
        }
    }

    /// Why these shortcuts cannot be used, if they cannot: a key that is not a letter, a digit
    /// or Enter; a shortcut the text boxes need (copy, cut, paste, select all); or one shortcut
    /// given to two commands.
    #[must_use]
    pub fn problem(&self) -> Option<String> {
        for (at, command) in Command::ALL.iter().enumerate() {
            let chord = self.of(*command);
            if let KeyName::Char(key) = chord.key {
                if !(key.is_ascii_lowercase() || key.is_ascii_digit()) {
                    return Some(
                        "A shortcut is Ctrl or ⌘ with a letter, a digit or Enter.".to_owned(),
                    );
                }
                if !chord.shift && matches!(key, 'c' | 'x' | 'v' | 'a') {
                    return Some(
                        "That one is copy, cut, paste or select all, which text boxes need."
                            .to_owned(),
                    );
                }
            }
            let taken = Command::ALL
                .iter()
                .skip(at.saturating_add(1))
                .find(|other| self.of(**other) == chord);
            if let Some(other) = taken {
                return Some(format!(
                    "\"{}\" and \"{}\" would have the same shortcut.",
                    command.what(),
                    other.what()
                ));
            }
        }
        None
    }
}

/// Preferences, saved by the shell. A field a saved record does not have takes its default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// The colour theme.
    pub theme: Theme,
    /// The density.
    pub density: Density,
    /// The limit put on a query that names none: one of [`LIMIT_CHOICES`].
    pub default_limit: i32,
    /// Whether a delete or a bulk write on an emulator connection must be confirmed by typing.
    /// A Google Cloud connection always asks for the typing.
    pub typed_confirm: bool,
    /// Whether the activity log leaves values out and keeps only where a write was and the
    /// type of what it changed.
    pub redact_log: bool,
    /// The shortcuts the user can change.
    pub keys: Keys,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            density: Density::default(),
            default_limit: DEFAULT_LIMIT,
            typed_confirm: true,
            redact_log: false,
            keys: Keys::default(),
        }
    }
}

/// What this app keeps on this computer besides credentials.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalKind {
    /// The list of databases connected to before.
    Recent,
    /// Drafts kept for later, of every database.
    Drafts,
    /// Saved queries, of every database.
    Queries,
}

/// The answer to [`Request::LocalData`]: how much of each kind is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalData {
    /// Databases in the recent list.
    pub recent: u64,
    /// Kept drafts, over every database.
    pub drafts: u64,
    /// Databases that have saved queries.
    pub query_sets: u64,
}

/// One page of collection IDs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collections {
    /// The parent document path, or `None` for the root.
    pub parent: Option<String>,
    /// The collection IDs.
    pub ids: Vec<String>,
    /// The token for the next page; `None` at the end.
    pub next_page_token: Option<String>,
}

/// A document in wire form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Document {
    /// The path below the document root, such as `orders/ord_1`.
    pub path: String,
    /// The fields: field name to `google.firestore.v1.Value` JSON.
    pub fields: serde_json::Map<String, serde_json::Value>,
    /// When it was created, RFC 3339, if the server said.
    pub create_time: Option<String>,
    /// When it last changed, RFC 3339, if the server said.
    pub update_time: Option<String>,
}

/// The documents one scan returned, with where they came from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    /// The collection path that was scanned.
    pub collection: String,
    /// The limit that was asked for.
    pub limit: i32,
    /// The documents, in the server's order.
    pub documents: Vec<Document>,
    /// The snapshot time the server read at, RFC 3339, if it said.
    pub read_time: Option<String>,
}

/// What one query run returned.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct QueryResult {
    /// The query text that ran.
    pub sql: String,
    /// The interface it ran through.
    #[serde(default)]
    pub engine: Engine,
    /// The documents, in the server's order. Empty for an aggregation.
    pub documents: Vec<Document>,
    /// The aggregate values by alias, as `google.firestore.v1.Value` JSON, for an aggregation.
    pub aggregates: Option<serde_json::Map<String, serde_json::Value>>,
    /// The limit that was sent, if any.
    pub limit: Option<i32>,
    /// The snapshot time the server read at, RFC 3339, if it said.
    pub read_time: Option<String>,
    /// What the server reported about the cost. `None` when it reported nothing: the interface
    /// then says the cost is unknown and never estimates one.
    pub stats: Option<QueryStats>,
}

/// The server's own account of what a query cost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueryStats {
    /// Billed read operations.
    pub read_operations: i64,
    /// Results returned.
    pub results_returned: i64,
    /// Server-side execution time in microseconds, if stated.
    pub execution_micros: Option<i64>,
    /// The indexes the plan used, as the server described them.
    pub indexes_used: Vec<String>,
}

/// Why a request failed, by what the user can do about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    /// There is no connection; connect first.
    NotConnected,
    /// The endpoint could not be reached. Results on screen are from before.
    Unreachable,
    /// The principal may not do this.
    PermissionDenied,
    /// The credential is missing or expired.
    Unauthenticated,
    /// The request was refused as invalid; the message says why.
    Invalid,
    /// The thing asked for does not exist.
    NotFound,
    /// The shell refused: the connection is read-only.
    ReadOnly,
    /// The document changed or was deleted since it was read. Nothing was written.
    Conflict,
    /// A write got no answer in time: it may or may not have been applied.
    OutcomeUnknown,
    /// The query needs an index the database does not have. The message carries Firestore's
    /// own words, with its link to create the index.
    IndexRequired,
    /// Anything else; the message carries the detail.
    Other,
}

/// A failed request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError {
    /// What kind of failure.
    pub kind: ErrorKind,
    /// The detail, verbatim from its source. Never holds a credential.
    pub message: String,
}

impl Response {
    /// An error response.
    #[must_use]
    pub fn error(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self::Error(ApiError {
            kind,
            message: message.into(),
        })
    }

    /// Encode as JSON text.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|e| {
            format!(r#"{{"kind":"error","body":{{"kind":"other","message":"encode: {e}"}}}}"#)
        })
    }

    /// Decode from JSON text; a body that is not a response becomes an error response.
    #[must_use]
    pub fn from_json(text: &str) -> Self {
        serde_json::from_str(text)
            .unwrap_or_else(|e| Self::error(ErrorKind::Other, format!("bad response: {e}")))
    }
}

impl Request {
    /// Encode as JSON text.
    #[must_use]
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Decode from JSON text.
    ///
    /// # Errors
    /// The text is not a request; the string says why.
    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str(text).map_err(|e| e.to_string())
    }
}
