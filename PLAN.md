# Emberfield build plan

Emberfield is a desktop workbench for Cloud Firestore: Rust end to end, one Tauri 2 app for Windows,
macOS and Linux. The UX contract is `design-specs/Emberfield_Design_System_v0.1.md`; this file says
how it gets built and what has been proven so far.

Every gate below is binary. A number carries its source: [P] published by Google or the cited
project, [M] measured here.

## Decisions (2026-12-22)

| Decision | Choice | Why |
|---|---|---|
| Language and shell | Rust, Tauri 2, Leptos CSR frontend compiled to WebAssembly | Owner direction; same shape as Cutline |
| Access model | Developer/admin through IAM, not Security Rules | The Explorer tree needs `ListCollectionIds`, which only IAM-authorized callers get |
| Transport | gRPC (`google.firestore.v1`) through `gcloud-sdk` generated clients | One transport covers queries, commits, Listen and the admin API; REST cannot do Listen [P] |
| TLS | rustls with bundled roots | No system OpenSSL on any platform |
| Local persistence | SQLite (`rusqlite`, bundled, WAL) | Crash-safe drafts, searchable history (FTS5), one file per profile directory |
| Secrets | OS keychain through `keyring`; never in SQLite or the webview | Spec §04: no secrets in browser storage |
| Query language | SQL text parsed by `sqlparser`, lowered to our own typed query (`ef-query`), then to `StructuredQuery` | Owner direction 2026-12-22 (use the best existing crates); SQL is what people already know; the typed query is the round-trip contract. Replaces the earlier `chumsky` plan |
| Query editor | CodeMirror 6, vendored as one pinned bundle (`dev/editor`), diagnostics from `ef-query` compiled to WebAssembly | Owner direction 2026-12-22 (pro front-end library); the underlines are the runner's own parser, not a second grammar |
| Design direction | The prototype in the private repo `copyleftdev/emberfield` (seven screens: Explorer, Query Studio, Document editor, Delete document, Bulk field edit, Bulk delete, Activity) is the reference for look and behaviour | Owner decision 2026-12-23: "total revamping of the user experience based off this". It replaces the earlier one-workspace layout, where choosing a collection wrote SQL into an editor above the grid |
| Explorer and queries | The explorer has a toolbar of server filters and sortable headers, held as a draft until run; SQL text lives in Query Studio | From the design reference. The explorer still sends a query built by `ef-query`, so one engine serves both |
| Credentials | gcloud application-default credentials and service account keys. No Google sign-in of the app's own | Owner decision 2026-12-22: "this is for GCP and service keys". The browser sign-in that was built the same day was removed; it also needed an OAuth client and Google's verification |
| Discovery | Projects, databases and collections are listed for the person; gcloud's configured project is the first choice | Owner decision 2026-12-22 |
| Enterprise edition | In scope in full: pipelines and the extra types | Owner decision 2026-12-22; not built yet, the edition is detected and shown |
| Jev | Optional, off by default, behind a cargo feature and a setting | See "Jev" below |

Still open (owner):

1. Name and trademark clearance (spec §13).

## What users get on first launch

Onboarding offers the path with the least friction first and detects each one before showing it:

1. **Local emulator.** If `FIRESTORE_EMULATOR_HOST` is set or the default port answers, one click
   connects. Labelled EMULATOR, writes allowed.
2. **gcloud credentials.** If an Application Default Credentials file exists, the app lists the
   projects and databases that account can see, shows the access it actually has
   (`testIamPermissions`), and connects read-only.
3. **Service account key.** A key file named by `GOOGLE_APPLICATION_CREDENTIALS` is found by
   itself and read in place. Any other is added once with a file chooser and its text is kept in
   the operating system's keychain; the file is left as it is. (The first plan said "referenced by
   path, never copied". The copy was chosen because a web view cannot give the shell a file's
   path, only its contents; a native file dialog would allow the by-path form. Owner may reverse.)

Each connection becomes a saved profile: target, credential source, an environment label the user
sets (production, staging, development, emulator) and a read-only switch that defaults on.

Settings has six sections: Appearance, Connections, Safety (read-only default, confirmation policy,
default limit), Privacy (history, cache, redaction), Jev, and Keyboard.

## Architecture

```
ef-value    typed values, field paths, Firestore ordering, Value-shaped JSON     (no I/O)
ef-query    query AST, validation, text form, lowering                           (no I/O)
ef-core     tabs, runs, drafts, diffs as state machines                          (no I/O)
ef-api      the one request/response enum the UI and the shell share             (no I/O)
ef-gcp      gRPC, auth, admin API, discovery        the only crate that talks to Google
ef-store    SQLite: profiles, history, saved queries, drafts, layout
ef-jev      optional assist, behind a feature
ef-ui       Leptos components, compiled to WebAssembly
ef-desktop  Tauri shell: owns credentials, runs ef-gcp, answers ef-api
```

The webview never sees a credential. It sends `ef-api` requests; the shell revalidates the target and
the read-only switch on every one.

## Capability facts the design rests on

From Google's documentation and the protos, checked 2026-12-22. Full notes with URLs are in
`docs/research/firestore-capabilities.md`.

- `orderBy`, `!=` and `not-in` drop documents that lack the field [P]. A sorted grid is not the
  whole collection, and the UI says so.
- Query Explain with `analyze` returns `read_operations`, "total billable read operations" [P]. This
  is the only truthful source for a read count; without it the footer says "unknown".
- A commit has no write-count limit since 2023; the ceilings are request size (10 MiB in a
  transaction on Standard) and 500 transforms per document [P].
- `updateTime` as a precondition is the concurrency token. A commit that times out has an unknown
  outcome; the app re-reads before it reports anything.
- `Database.databaseEdition` tells Standard from Enterprise. Enterprise allows 16 MiB documents and
  queries without indexes, and bills by bytes, not documents [P].
- The `datastore` scope cannot list projects or test permissions; those need `cloud-platform` or
  `cloud-platform.read-only` [P].
- Data Access audit logs are off by default [P]. The Activity screen shows the app's own history and
  says that it is not an audit log.

Measured against the local emulator (firebase-tools 14.26.0, emulator jar 1.19.8) [M]:

| Probe | Result |
|---|---|
| `Authorization: Bearer owner` | Accepted; required for `ListCollectionIds` (403 without it) |
| `ListCollectionIds`, root and under a document | Works |
| `explainOptions` | Ignored: no metrics come back, so the emulator footer reads "unknown" |
| `updateTime` precondition with a stale time | `FAILED_PRECONDITION` |
| Aggregation (`count`) | Works |
| Admin API (`/databases`) | Absent (404): no index or database listing on the emulator |
| Named database | Created on first write |
| Timestamp with nanoseconds | Stored and returned at microseconds |

## Findings so far

- **F-01** `serde_json` parses some doubles one bit off unless `float_roundtrip` is on. Caught by the
  seeded round-trip witness on seed 1. Fixed in the workspace manifest.
- **F-02** Dark theme, spec §02: `text-muted` on `selection` is 3.88:1 and on `surface-hover` 4.46:1
  (target 4.5); `border-control` on `selection` is 2.54:1 and on `surface-hover` 2.91:1 (target 3).
  The light theme passes every pair. Until the palette is amended, selected and hovered rows use
  `text-secondary` and the focus ring instead of those two tokens.
- **F-04** Once during browser testing the saved density read "comfortable" after "compact" had been
  chosen. Four attempts to reproduce it failed, including the same steps with real key presses.
  Unexplained; watch for it.
- **F-05** Sending `x-goog-user-project` with gcloud's configured project made the project list
  fail (403, `serviceusage.services.use`), while the same calls with no such header succeeded. The
  header is now sent only when the credential file itself names a quota project.
- **F-06** `trunk` copies every JavaScript snippet in the cargo target directory into `dist`. With
  a target directory shared across projects, another project's script was copied into this app's
  bundle. The interface now builds in its own target directory (`make ui`).
- **F-07** `sqlparser` spans are often narrow or missing (a `JOIN` is underlined at the joined
  table only; some clauses carry no span and are located by a keyword scan). Diagnostics are
  correct in substance; a few underlines are shorter than the mistake.
- **F-03** The spec's sample query types `total` as int64; the component sheet shows a double. The
  seed data uses a double, as the sheet does.

## Milestones

### M0 Foundations: done 2026-12-22

- G0.1 A value survives wire JSON and back, bit for bit, on 2,000 seeded values. **Pass.**
- G0.2 Ordering matches Firestore's published type order on a 39-row ladder, including int64 against
  double beyond 2^53. **Pass.**
- G0.3 Field path text round-trips for any segments; `a.b` as one key stays one segment. **Pass.**
- G0.4 Collections list and documents read from the emulator over gRPC with int64 max, null and
  microsecond timestamps intact. **Pass.**
- G0.5 The workspace builds under the Power of Ten lint wall with no warnings. **Pass.**

### M1 Shell and Explorer, read-only, on the emulator: built 2026-12-22, one gate partial

Checked by `make check` (33 tests) and `make desktop-check`, which drives the real Tauri app through
WebDriver against the seeded emulator.

- G1.1 The desktop app starts and shows the emulator's collections with no configuration. **Pass**
  (the Firebase CLI's hub file gives the project and port, so nothing is typed).
- G1.2 Selecting a collection shows its first 50 documents [P: spec §07 default limit], with
  missing, null, empty string, false and 0 each rendered differently. **Pass.**
- G1.3 Selecting a row shows the typed inspector; no control on screen can write. **Pass.**
- G1.4 Both themes and all three densities render; the choice persists across restarts. **Pass.**
- G1.5 Tree, grid and inspector are fully operable from the keyboard. **Partial.** Tree and grid
  pass with real key presses (arrows, Home, End, Enter). The inspector is reachable by Tab and
  Enter, but its tabs have no arrow-key movement, and nothing has been run with a screen reader.
- G1.6 A stopped emulator shows "disconnected", never an empty collection. **Pass**; the rows from
  the last load stay on screen, labelled as older, and loading resumes when the emulator returns.

Left for later milestones, by design: paging past the first 50, column resize, reorder and chooser,
row virtualization, local-time display (times are shown in UTC and say so), the command palette,
and Lucide icons (the app uses the component sheet's own icon geometry for now).

### M2 Connections and settings: credentials and discovery built 2026-12-22, settings screens not yet

Built and checked:

- gcloud application-default credentials are found (also `GOOGLE_APPLICATION_CREDENTIALS` and
  `CLOUDSDK_CONFIG`), with gcloud's configured project offered first. **Pass**, by test and by a
  live run against a real account that printed counts only.
- Service account keys: a key file named by `GOOGLE_APPLICATION_CREDENTIALS` is found by itself;
  any other is added once with a file chooser, checked, and kept in the keychain; the account's
  own project is offered first; Remove deletes the key. The token request is an RS256-signed
  assertion (RFC 7523) whose audience is always Google's token endpoint, whatever the file says.
  **Pass**: the test's stand-in verifies the signature with the public key, as Google would. Not
  yet run with a real key against Google.
- Projects and databases are listed; a single native database is preselected; Datastore-mode
  databases are shown and refused with the reason; the edition is shown. **Pass.**
- Every connection is read-only and carries a label the person chose; recent connections return in
  one click. **Pass.**
- Gate "a new user with gcloud installed reaches a read-only grid of a real database without typing
  a project ID": the path passes on the stand-in end to end (`make web-fake`); on the real account
  it was run as far as listing collections (counts only) and one count query, not through the
  interface.

Not built: the access summary from `testIamPermissions`, the settings screens, named profiles,
workload identity and other credential kinds.

### M3 Query Studio: first slice built 2026-12-22

Built and checked:

- `ef-query`: SQL to a typed query, 55 refused forms each with a located diagnostic, and
  `parse(to_sql(q)) == q` on 3,000 seeded queries. **Pass.**
- Every query in the accepted table runs on the emulator and returns the documents it says
  (`ef-gcp/tests/query.rs`): filters, `OR`, `IN`, `BETWEEN`, NaN, null, int64, references, dotted
  names, subcollections, collection groups, projections, `COUNT`/`SUM`/`AVG`. **Pass.**
- The editor underlines what the runner would refuse, as it is typed, and Run is disabled until the
  text is sound; a stale answer never replaces a newer one. **Pass** in the browser and inside the
  desktop app.
- The server's own cost report (read operations, time, indexes used) is requested with every run
  and shown in the footer when it comes; nothing is estimated when it does not. **Pass**: [M]
  2026-12-22 a real database reported 1 read, 1 result and 1 index for a count of at most one
  document; the emulator reports nothing.

Not built: paging with cursors, a visual builder, saved queries and history, the missing-index
remedy, pipelines for Enterprise databases.

### Redesign to the reference prototype: first slice built 2026-12-23

The reference is a click-through prototype on sample data. Its stylesheet is kept close to the
original in `crates/ef-ui/workbench.css`; its fonts (Inter, JetBrains Mono, OFL) and icons (Lucide
0.469.0, ISC) are bundled, because the app loads nothing from the network.

Built and checked in the browser and in the desktop app (`make desktop-check`):

- The frame: top bar with project, database, label and read-only chips, command palette
  (Ctrl/Cmd+K), theme switch, inspector switch; left navigation; status footer with the
  client-measured round trip and the server's read count when it reports one. **Pass.**
- Explorer: one tab per collection, each keeping its own rows, filters and sort; a search over
  loaded rows that never reaches the server; "Add filter" for server filters; header clicks for
  sort (Shift adds a field); a banner while the toolbar differs from the rows shown; tick boxes
  and a tray with Copy IDs. **Pass.**
- Inspector in the reference's form; Settings with appearance and the connection. **Pass.**
- Query Studio holds the SQL editor and shows the same grid. **Pass.**

Differs from the reference, on purpose or not yet:

- Query Studio's visual builder, SDK export, saved queries, recent runs, run details and live
  updates are not built; the page holds the text editor only.
- Bulk field edit, Bulk delete and Activity are not built. (The document editor and Delete
  document followed; see the next sections.)
- Saved queries, Indexes and Activity appear in the navigation marked "Not built".
- Previous and Next are shown and disabled: paging with cursors is not built.
- The tree lists root collections only; the reference also nests documents under a collection.
- "Export selected" is left out of the selection tray until it exists.
- The reference colours a status value with an icon; that is sample-data styling and is not copied.

### Document editor: first slice built 2026-12-23

Owner go-ahead 2026-12-23: build the editor with writes allowed on emulator connections only;
Google connections stay read-only until the owner says otherwise. The shell enforces this: a write
on a read-only connection is refused before anything is sent.

Built and checked (tests against the emulator, then in the browser):

- A write sets or removes exactly the named top-level fields, in one commit, with the document's
  `update_time` as a precondition. Other fields are untouched; int64 above 2^53, nested maps and a
  field name containing a dot survive. **Pass** (`ef-gcp/tests/write.rs`).
- A document changed by someone else after it was loaded is not written: the commit is refused as
  a conflict and the server keeps the other writer's value. **Pass**, in test and in the browser.
- The editor: read-only view; Start draft; replace a value of type string, int64, double, boolean,
  null or timestamp, at any depth; add or remove a top-level field; a Changes tab; Review lists
  exactly what will be written and the precondition; Commit; after a conflict, reload from the
  server. **Pass** in the browser.
- The whole flow in the real desktop app, on a scratch document: draft, nested edit, add, remove,
  review, commit, then a conflict forced by another writer. **Pass** (`make desktop-check`). Its
  first run failed and found that Review said only "Map → Map" for a nested edit; Review now
  lists the values inside a changed map or array that differ.
- A draft with no edits has no changes, also for NaN; 0.0 to -0.0 and int 0 to double 0.0 are
  changes. **Pass** (`ef-core` draft tests).

Finding:

- **F-08** A write that changes nothing leaves `update_time` as it was (seen on the emulator), so a
  precondition on `update_time` does not notice it. That is the right outcome (the document is
  the same) but it means `update_time` is "last changed", not "last written".

Differs from the reference, or not built:

- A write replaces whole top-level fields: editing `shipping.city` sends all of `shipping`. The
  precondition makes that safe, at the cost of a conflict when another writer touched a different
  key of the same map.
- (Since built: conflict compare, exact-path writes, nested add and remove, all types, undo,
  kept drafts, grid refresh. See the second slice below.)
- No add or remove inside maps and arrays, no editing of bytes, references, geopoints or vectors,
  no NaN or infinity from the value box, no undo/redo, no typed-source editing.
- No revision numbers: the reference's "r14" is sample data; Firestore has `update_time` only.
- The reference's right-hand panel (document facts, draft state, keys) is folded into the header.
- A draft lives in the window; closing the tab or the app drops it without asking.
- The grid a document was opened from is not refreshed after a commit.
- Activity is still not built. (Bulk edit and bulk delete followed; see below.)

### Delete document: built 2026-12-23

Emulator connections only, like every write. Built and checked:

- A delete carries the document's `update_time` as a precondition: a document changed since it
  was loaded is not deleted, and deleting what is already gone deletes nothing and says so.
  **Pass** (`ef-gcp/tests/write.rs`, `ef-service/tests/service.rs`).
- Documents in subcollections are not deleted with their parent. **Pass**, in test and in the
  desktop app. The dialog lists the subcollections that stay before the delete and the
  confirmation counts them after.
- The Delete button is enabled only once the document ID is typed exactly (case matters).
  **Pass** in the desktop app (`make desktop-check`).
- A read-only connection refuses the delete in the shell. **Pass.**
- If the delete gets no answer, the path is read once: no document there is reported as deleted,
  with that said. Written, not exercised: nothing here can make the emulator drop an answer.

Not built, from the reference: counting a subcollection's documents on request, the recursive
delete ("removes the document and every document beneath it", owner only), Stop while waiting,
and "Copy document as REST JSON" before deleting. A deleted document cannot be restored from the
app.

### Editor second slice, Undo for delete, and paging: built 2026-12-23

Owner go-ahead 2026-12-23 ("the things I should know can be solved": proceed). Emulator
connections only, as before. Each line was checked where it says.

Editor:

- A commit writes exact paths: a changed key of a map is one write and its sibling keys are not
  sent. Arrays are written whole, because Firestore cannot address an element. **Pass**
  (`ef-core` draft tests; `ef-gcp/tests/write.rs` on the emulator, incl. a key with a dot and a
  key two maps down that did not exist; desktop check).
- Add and remove at any depth: fields, map keys, array elements (add appends). **Pass** (core
  tests, desktop check).
- Every type can be entered: bytes (base64), reference (document path), geopoint, vector, NaN and
  the infinities, empty map and array. Each reads back as the text it was typed from. **Pass**
  (`ef-core` entry tests).
- Undo and redo of draft edits (bound: 200 steps per draft), by button and Ctrl+Z / Ctrl+Shift+Z.
  **Pass** (desktop check, buttons only; the keys were not driven).
- A draft with changes is kept in the local store after every edit, per document and database,
  and reopened with the document. A kept draft whose document has moved on is offered, not
  opened. Discarding a draft with changes asks first. **Pass** (service test, desktop check).
- After a conflict the dialog shows, per value, what was loaded, the draft, and the server now,
  and marks values both changed. "Keep my changes on the server's version" re-bases the draft;
  nothing is written until the next review and commit. **Pass** (core tests, desktop check: the
  other writer's change to a sibling key survived the second commit).
- After a commit the grid row shows the fresh values without a new query. **Pass** (desktop).
- A write or delete whose answer is lost is reported as unknown, never as failed; a delete then
  reads the path once and says how it knows. **Pass** (`ef-service/tests/lost_answer.rs`, a proxy
  that loses the commit or only its answer).

Undo for delete: the fields are held for the session and written back with a create that refuses
to overwrite. **Pass** (client and service tests, desktop check). The restored document has new
created and updated times. Its subcollections were never deleted, so they are simply under it
again.

Paging: Next sends the last row back and the query runs with its full order written out (the
`ORDER BY`, then inequality fields, then the document name) and a cursor after that row.
Previous runs the earlier page again as it is now. **Pass**: walking pages of 1, 2 and 3 gives
exactly the unpaged result for nine queries (`ef-gcp/tests/query.rs`); 120 documents page 50,
50, 20 and back in the desktop app.

Correction: the 2026-12-23 Delete section above said the stale delete and the read-only refusal
passed in `ef-service` tests. Those two assertions had not been added (an edit to the test file
did not apply and I did not check). They were added in this slice and pass; the client-level
test had run as stated.

Findings:

- **F-09** The emulator refuses `ORDER BY __name__ DESC` ("does not support descending key
  scans"). Not checked against Google. A descending sort on a field still pages, since the name
  then follows in that direction as the server itself orders it.

Limits to know:

- Kept drafts and the fields held for Undo are document contents on this computer: drafts in the
  local SQLite store, unencrypted, until committed or discarded; Undo in memory until disconnect.
- Only a draft's net changes are kept, not its undo history. Undo for delete does not survive a
  restart, and only the last delete can be undone.
- A grid row refreshed after a commit stays listed even if it no longer matches the filter,
  until the query runs again.
- Each page is its own read: a document added or removed between pages can shift what a page
  holds. A query with its own `LIMIT` has no pages. A result that leaves an ordered field out of
  its `SELECT` list cannot page, and says so.
- Not built: editing in the Typed source tab, inserting into the middle of an array or
  reordering one, recreating a document that was deleted under a draft, recursive delete.

### Bulk field edit and bulk delete: built 2026-12-23

Emulator connections only. Both act on the ticked rows of the page on screen, never on "all
matching".

- Dry run: every ticked document is read again in one call and sorted into will change / will
  be deleted, already has the value, changed on the server since it was listed, or gone. Only
  the first kind is part of the run. Nothing is written. **Pass** (`ef-core` bulk tests; desktop
  check, with a document changed by another writer before the dry run).
- The run needs a typed phrase (`update 2`, `delete 1`). **Pass** (desktop check).
- The writes go out as one batch of independent writes (`BatchWrite`, at most 500 per call [P]),
  each guarded by the version the dry run read. A document changed after the dry run is
  refused and the others applied, and each reports its own outcome. **Pass**
  (`ef-gcp/tests/write.rs`, service test, desktop check with a document changed after the dry
  run).
- A bulk edit writes one field path and nothing else in each document. **Pass** (desktop check
  reads the documents back).
- Revert: a dry run that puts back, per document, the value it had, guarded by the version the
  edit left. **Pass** (desktop check).
- A batch whose answer is lost is "unknown" for every document in it, and nothing more is sent.
  **Pass** at the service (`lost_answer.rs`). Verify then reads those documents and settles each
  as applied, not applied, or unclear: the rule is tested (`ef-core`), the button was not driven.
- A read-only connection refuses a bulk write in the shell. **Pass.**

Not driven by any test: Verify and Retry in the dialog, Stop between batches (it needs more than
500 ticked documents, and a page holds 50), a permission refusal for one document (the emulator
runs without rules here).

Not built, from the reference: the Subcollections column in bulk delete (a call per document),
CSV download of the diff and results, "Diff as JSON", selecting across pages, Undo for bulk
delete (deleted documents are not kept), changing more than one field at once.

### Activity, Saved queries, Indexes: built 2026-12-23

The three navigation entries that were marked "Not built" now lead somewhere, and the
navigation has no disabled entry (the desktop check asserts this).

- **Activity.** Every write the app sent and the server applied in this session, newest first,
  with before and after values: editor commits, deletes, restores, bulk edits, bulk reverts and
  bulk deletes. Filter by kind and by document path. Kept in memory only: it is gone when the app
  closes or the connection changes, and the page says it is not an audit trail. **Pass** (desktop
  check: all six kinds listed after the earlier flows, values shown, filter).
- **Saved queries.** Query text kept under a name, per database, in the settings store. Saving
  never writes to Firestore. Save from Query Studio; open, run or delete from the page. At most
  200 per database and 80 characters per name: bounds, not tuned. **Pass** (service test;
  desktop check saves, runs and deletes one).
- **Indexes.** Composite index definitions read from the Firestore admin API
  (`collectionGroups/-/indexes`), with scope, fields in order and state. Read-only. An emulator
  keeps no indexes and the page says so. **Pass** against a local stand-in for Google (`ef-gcp`
  and service tests; seen in the browser shell). Never run against Google itself.

Not built here (the builder and SDK export followed, see below): live updates, recent runs, sharing a
saved query with project members, "index required" hints tied to a failed query.

### Query Studio builder and SDK export: built 2026-12-23

- **Builder.** Scope (collection or collection group), conditions that must all hold or any of
  which may, sort terms and a limit, as boxes above the SQL editor. The builder writes the SQL
  text; the text is the one query. Text typed in the editor fills the boxes. A form that is not
  a whole query names each empty or wrong box and leaves the last complete SQL in place.
  Nothing runs until Run. **Pass** (`ef-core` builder tests; desktop check builds, runs and
  reads a typed query back into the boxes).
- **Never converts.** A query is shown as boxes only if the boxes give back exactly that query;
  otherwise the builder says what it cannot show (chosen fields, aggregates, OFFSET, AND and OR
  mixed, a list whose values hold commas or differ in type) and the text is untouched. **Pass**
  (`ef-core` tests; desktop check with an aggregate).
- **SDK export.** The query as Firebase JavaScript SDK code (modular API), with only the imports
  it uses, to copy. It notes an integer beyond JavaScript's safe range and a timestamp finer
  than a millisecond, and refuses by name what that SDK has no call for (chosen fields, OFFSET).
  **Pass** as text (`ef-core` sdk tests compare the exact code). The generated code was never
  run against the SDK.

Not built, from the reference: OR groups nested inside AND in the builder (they stay in SQL),
live updates, recent runs and run details, the "index required" panel, query tabs, export for
SDKs other than JavaScript.

### Run details, recent runs, index required: built 2026-12-23

- **Run details.** For the result on screen: the query as it ran, the limit sent and where it
  came from, what came back, the client-measured round trip, the snapshot time, and reads and
  indexes only as Firestore reported them ("not reported. No estimate is shown." otherwise). A
  mark says when the text was edited since that run. **Pass** (desktop check).
- **Recent runs.** The session's runs, newest first, failed ones included, with Open and Run
  again. At most 50: a bound. In memory only. **Pass** (desktop check, a successful run; a
  failed run's row was not driven).
- **Index required.** A refusal that says the query needs an index is its own error kind. The
  notice offers Firestore's console link from the message and an index definition in
  `firestore.indexes.json` form, derived from the query's shape (equalities, then array
  membership, then the order) and labelled as derived. **Pass** for the classification and the
  derivation as unit tests. **Never seen live**: the emulator needs no index, so the notice was
  not driven and the derived definition was not compared with one Firestore asked for.

Not built: live updates, query tabs.

### Project import and typed discovery: built 2026-12-23

Discovery moved from hand-written REST and JSON to Google's generated gRPC clients in
`gcloud-sdk`: Resource Manager `SearchProjects`, Firestore admin `ListDatabases` and
`ListIndexes`. Channels are opened once and kept; each call carries the bearer token, the quota
project when the credential names one, the `x-goog-request-params` routing header and a 20 s
time limit (a bound, not a tuned value). A `SEARCH` index field mode surfaced by the typed
client is now shown.

"Import projects…" on an account asks every project the account can see for its databases
(at most 8 calls in flight, at most 500 projects; both bounds) and sorts each project into:
has Firestore, no database, Firestore API off, cannot list, could not be checked. Ticked
databases are kept as saved connections ("Your databases") on the start screen. A label is
chosen at import or at first connect and remembered; it is never guessed from a name. The
project and database in the top bar open a switcher over the saved and recent databases.
"Login" here means the gcloud login and added service account keys: the app has no sign-in
of its own (owner decision 2026-12-22).

Also wired from the prototype: Stop waiting (the answer is dropped; the request is not
withdrawn), Copy as JSON in the editor, Export selected in the selection tray (typed JSON to
the clipboard).

Proven:
- `ef-gcp/tests/google.rs` (6) and `ef-service/tests/google.rs` (7) run the real tonic clients
  against `ef-fake`, a hand-written gRPC stand-in (gcloud-sdk ships no servers): paging, order,
  token reuse, refusals, routing header, scan states, import, replace, remove, label kept.
- Live, counts only (`EF_SCAN=1 cargo run -p ef-gcp --example discover`): a gcloud login saw 15
  projects, 15 with Firestore; a service account key saw 1 project, 1 database, 114 composite
  indexes with every state and field mode named. First live run of the index listing.
- In the browser against the stand-in (`make web-fake`): scan, tick all, import, label,
  connect, switch there and back. This found a bug, now fixed: collections were not reloaded
  when the connection changed without first disconnecting.
- `make check` (90 tests) and `make desktop-check` pass; the desktop check opens the switcher
  and copies a document.

Not proven:
- The import dialog has not been driven in the desktop app (its check has no stand-in Google)
  and has no automated UI test; the browser run above was by hand.
- Stop waiting was not exercised against a slow query. Clipboard contents were not read back.
- The scan against an account with hundreds of projects, or one that hits a quota.
- Credential kinds other than `authorized_user` and `service_account` (impersonation, workload
  identity, metadata server) are still not read.

### The rest of the prototype's controls: built 2026-12-23

Every control the prototype shows now does something real.

- **Query tabs.** Each tab keeps its own text, rows, selection and page. The first tab stays; at
  most twelve are open (a bound on the strip's width). A tab is named after the collection its
  query reads.
- **OR groups in the builder.** Neighbouring condition rows with one group number are one OR
  group, in row order, so `a AND (b OR c) AND (d OR e)` is held exactly. Deeper nesting is
  still left in SQL and never converted. A group needs two conditions.
- **Live updates.** `ef-gcp` opens Firestore's `Listen` stream for the query; the service keeps
  the result's picture (path and update time), follows a `RESET` by rebuilding it, and hands
  the interface only real differences when it polls once a second (a bound on staleness).
  Changed and added rows are marked, removed rows counted, until "Clear marks". Only the
  first page of a document query can be watched; a new run or a tab switch stops the watch.
  Starting a watch reads the result once more and is billed like a run; the button says so.
- **Delete with subcollections.** `ListTree` walks what is below a document (names and update
  times; at most 2,000 documents, a bound, past which nothing is offered for deletion). The
  person types the document ID; children go first in batches of 500 [P], each only if
  unchanged since it was listed; the document itself goes last and only if everything below
  it went. No undo. Emulator connections only, like every write.
- **Verify server state / Check document.** After a write or delete with an unknown outcome,
  the dialog reads the document and says which of three things is true. Nothing is resent.
- **Recreate as new document.** The last deleted document's snapshot stays on the Explorer
  with "Copy last snapshot as JSON" and "Recreate as new document".
- **Smaller ones.** Open in Explorer from a query result, Discard edits (back to the text that
  ran), Add field / Expand all / Collapse all in the editor, More document actions, the
  navigation toggle on narrow windows, "Details panel", and the "Indexes: No access" mark
  (one index-list request per connection decides it).

Proven:
- `make check`: 93 tests. New: the builder's OR groups (round trip, order, the lone-row and
  match-any refusals), the tree listing on the emulator (parents first, siblings left out),
  the watcher on the emulator (result, then an add and a delete in order, stop).
- `make desktop-check` drives, in the real app: an OR group read from SQL, removed and
  rebuilt; two query tabs keeping their own text and rows; a watched query marking a change,
  an add and a delete made by another program, and clearing; Discard edits; Open in Explorer;
  delete then Recreate; Add field focus; Expand and Collapse all; delete with subcollections
  removing exactly the three documents it listed and leaving a sibling; the details toggle.
- In the browser against the stand-in: the "No access" mark appears for a project whose index
  list is refused and goes away on switching.

Not proven:
- Verify server state and Check document were not driven: nothing here makes an answer go
  missing in the interface (the service's lost-answer test covers the service side only).
- Live updates and the tree walk have not run against real Google. A document deleted between
  a run and the start of its watch is not noticed. Documents with no fields of their own are
  not found by the tree walk, so what is only below them stays.
- A tree delete that is partly refused, or loses an answer midway, was not driven.
- The navigation toggle was not viewed at a narrow width.
- One desktop-check run failed once at an older step (select-all then type in the query
  editor prepended instead of replacing) and passed on every run after; the check now
  reports what held the focus if it happens again.

### M4 Editing

Draft as base snapshot plus typed patch, review diff, minimal field-mask commit with an `updateTime`
precondition, conflict compare, unknown-outcome verification. Gate: under a seeded simulation with
dropped and delayed commits, no write is applied twice and none is reported saved without a
confirming read.

### M5 Indexes, export, live updates, activity

### M6 Jev experiments

### M7 Packaging

Tauri bundles are built per platform, so releases come from a CI matrix (Windows, macOS, Linux), with
signing and the updater. `aws-lc-sys` needs a C toolchain on each runner.

## Jev

Jev (TypeSafe's Choice, Score and Noul calls) is optional. The app is complete without it; with it
off, nothing leaves the machine except Firestore traffic. Jev never writes and never runs a query.

Each use below is a candidate. It ships only after it beats its deterministic fallback on a test
whose pass mark is written down first.

| Candidate | Jev call | Fallback |
|---|---|---|
| Command palette understands intent ("show unpaid orders from last week") | Choice over commands | Fuzzy match |
| Plain-language filter prefills builder rows from sampled field names; the user reviews and runs | Choice over fields and operators | Manual builder |
| Review-changes warning when a diff looks unintended (type change, production target) | Noul | Fixed rules |
| Tagging fields that look sensitive, for history and export redaction | Noul on field names | Name patterns |
| Routing an error to its remedy | Choice over known remedies | Status-code table |

Data sent to Jev is field names only by default. Sending values is a per-connection opt-in and is
off for any connection labelled production.

## Stack pins

Exact versions live in `Cargo.toml`. The survey behind them is `docs/research/crates.md`.
