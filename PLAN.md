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
| Enterprise edition | In scope in full: pipelines and the extra types | Owner decision 2026-12-22. Built 2026-12-23: a Query Studio query runs as a pipeline, proven on the emulator. Not built: the extra types, a pipeline language of its own |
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

Measured against the local emulator (firebase-tools 14.26.0, emulator jar 1.19.8; the emulator is
now 1.23.0, see "Closed 2026-12-23, later") [M]:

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
remedy. (Pipelines: see "Closed 2026-12-23, later".)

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

### The sample database: built 2026-12-23

There is no published large sample database for Firestore (searched 2026-12-23: codelab
data is tiny, TheLook is relational, MongoDB's samples carry none of Firestore's own types).
So `crates/ef-seed` generates one: Ember Supply Co., a made-up company, 142,178 documents,
the same on every run. `docs/sample-data.md` is its catalogue, generated from the code.

- Business data with realistic skew, references, soft deletes, sparse columns, subcollections
  four levels deep, and two collection groups that span different parents.
- `query_lab`: a flat collection plus 24 queries whose answers the generator works out by
  itself from Firestore's documented rules [P], never from a server.
- Edge families: every value type at its extremes, names and IDs that need quoting, one field
  with twelve types, documents near the size limits, fieldless documents and missing parents.
- It writes to emulators only: `ef-seed` refuses a host that is not this machine and a project
  not named `demo-…`, and `Client::put_documents` refuses any connection but an emulator.
- `make sample-emulator`, `make sample` (about five seconds), `make sample-catalogue`.

Proven:
- `make check`: 100 tests. New: two builds are identical and no path repeats; the catalogue in
  `docs/` is current; on the emulator, all 24 known answers match what the app's client gets;
  all 482 edge documents read back field for field; awkward collection and field names can be
  queried and the printed SQL reads back as the same query.
- In the browser, all 26 root collections of the full database open in the Explorer (each
  under 300 ms except `edge_large`), and every awkward document ID opens in the inspector.

Found by it, not fixed yet:
1. A reference into another database or project is shown as a bare path, as if it were local.
2. Control and direction-override characters are shown raw: a right-to-left override in a
   string reverses the text after it in the cell.
3. Documents whose parent was never written cannot be reached from the Explorer; the console
   lists such parents (`show_missing`).
4. A document with 4,000 fields makes the grid draw 4,007 columns (about 85,000 elements, two
   seconds). The grid needs a column limit.
5. The inspector puts a whole 1 MB string into the page. Long values need cutting short.
6. Leading, trailing and tab characters in field names and IDs are invisible.
7. Known before: the tree walk does not find fieldless documents.

Walk of the other regions on the full database (2026-12-23, in the browser):

- Query Studio: 16 varied queries (ordering, projections, aggregates, collection groups,
  subcollection paths, awkward names, OR groups, vectors) returned the right rows; paging
  forward three pages and back, run details, recent runs, SDK export (filters, OR, aggregates,
  collection groups, NaN) and the invalid-query state (Run disabled, "Edited since this run")
  all behaved. Saved queries: save, replace with a warning, empty and overlong names refused,
  open, run, delete. Activity after a 40-document bulk edit and a 40-document bulk delete.
- Fixed: connecting again to the database already open (through the switcher) left the
  collection list empty until "Refresh collections". The connection effect now counts
  sessions.

Found, not fixed:
8. A result of 5,000 rows takes about five seconds to draw: the grid draws every row.
9. Deleting a saved query asks nothing and cannot be undone.
10. A bulk delete is logged as paths only ("0 values"): what the documents held is not kept,
    and "Open" is offered on documents that are gone.
11. Activity search matches paths only, not the kind of change, field names or values.
12. SDK export writes JavaScript only, and nothing for a query with chosen fields.
13. Queries the server will refuse (two `!=`, an empty `IN`, two `ARRAY_CONTAINS`) are sent
    and come back as the server's raw message; the editor could say so first.
14. Indexes could not be walked on the sample database: the emulator keeps none. The
    stand-in now serves 26 made for this data (`SAMPLE_INDEXES` in `ef-web`).
15. Settings holds Appearance and Connection only.

#### The full walk: 2026-12-23

Every region was then walked on the full database. Fixed on the way, each proven on the
emulator:

- Reconnecting to the database already open left the collection list empty.
- Editing a multi-line string flattened it to one line and committed that. The value box is
  now a text area: Enter applies, Shift+Enter adds a line.
- A field named like `__x__` could be added in the editor; the server then refused the whole
  commit. The editor refuses the name first. The bulk dialog refused every name starting
  with `__`, which is stricter than Firestore's rule (`__.*__`); both now share
  `ef_core::draft::reserved_name`.
- Live updates put a new or moved row at the bottom, whatever the query's order. Rows are
  now kept in the query's full order (`ef_query::compare_documents`); a query that returns
  chosen fields is left as it arrives.
- On a window 1024 px wide or less the inspector opened over the results; it now starts
  closed there. Choosing a collection now closes the navigation drawer.
- An address entered as an emulator that answers, but not as one, gave "Request failed.
  Other:" with nothing after it. It now says what to check.
- `make desktop-check` failed about one run in four: its select-all in the query editor
  was undone when the editor redrew. The check now selects until it holds; 3 of 3 pass.

Walked and sound: delete with the typed ID, the deleted banner and recreate; delete with
subcollections on an organization (102 documents below it; listing them took 12.8 s);
drilling four levels down through subcollections; the Explorer's find box, server filter,
paging under a filter, Copy IDs and Export selected; live updates (changed, added, removed,
Clear marks, stopping on a new tab); five query tabs with their own text and rows; the
builder's scope, comparisons, types, sort and limit on a collection group; the command
palette and shortcuts; the drawer and inspector at 760 px; import, saved databases, manual
emulator entry.

Found and not fixed:

16. Indexes: the filter is case-sensitive, matches the collection only, and gives no count
    or empty message; a vector index shows no dimension; no sorting, no row actions.
17. The project switcher does not offer local emulators; one must disconnect first.
18. A reference to another database or project cannot be put back in the editor.
19. The editor and the review dialog show the nested `a` → `b` and the top-level field
    named `a.b` both as `a.b`. The writes are right; the labels cannot be told apart.
20. The review dialog holds the whole before and after of a 1 MB string.
21. The Typed source tab is read-only.
22. A reference cell is plain text: no click-through to the document it names.
23. The Explorer's server filter offers six comparisons; the builder offers fourteen.
24. The builder says nothing about a value that does not fit its type (`yesterday` as a
    timestamp): the SQL keeps the last good value and Run stays on.
25. Query tabs have no upper bound (12 opened), and the palette finds commands only, not
    collections or documents.
26. Listing what is below a document for a tree delete took 12.8 s for 102 documents.
27. Disconnect from the palette and removing a saved database ask nothing first.
28. The manual emulator entry accepts any host, not only this machine.

#### The findings, fixed: 2026-12-23

Each was built, then checked in the browser on the sample database. `make check` passes
(106 tests); `make desktop-check` passes 5 runs of 5.

| # | Finding | What was done |
|---|---------|---------------|
| 1, 22 | References shown as bare paths, not clickable | A reference into this database is a link that opens its document; one into another database or project names it and is not a link (`refs.rs`, `display::reference_elsewhere`). |
| 2, 6 | Control, direction-override and edge white-space characters invisible | `display::shown` puts a stand-in for each (`␉`, `␣`, `⟦U+202E⟧`) in values, field names, IDs and collection names. Joiners and direction marks are left: emoji and right-to-left text need them. |
| 3, 7 | Missing parents unreachable; tree walk skipped what is below them | The tree walk lists with `show_missing`, so everything below a never-written parent is found. The Explorer has "Missing parents…", which reads the collection's names (at most 2,000, said to be billed) and opens what is below each. |
| 4 | 4,007 columns | The grid draws the 100 most common fields and says so. |
| 5, 20 | 1 MB string put whole into the page and the review | Text on screen is cut at 2,000 characters with its length; the typed source and the editor hold all of it. |
| 8 | 5,000 rows drew in about 5 s | Results over 200 rows are drawn through a window (30 to 50 rows exist at a time): 1.7 s, most of it the fetch. Keys scroll by arithmetic. |
| 9 | Saved-query delete had no way back | "Put it back" after a delete. |
| 10 | Bulk delete logged as paths only; "Open" on deleted documents | The log holds every value each deleted document had; no "Open" on a deleted document. |
| 11 | Activity search matched paths only | It matches the kind of change, paths, field places and values. |
| 12 | SDK export: JavaScript only, nothing for chosen fields | A second target, the Node.js Admin SDK, which carries chosen fields and `OFFSET`. |
| 13 | Refusable queries sent raw | Notes before running for two `!=`, two `ARRAY_CONTAINS` and an empty list ([T] emulator, [P] docs). They do not block: with OR the limits are per branch, and nothing is claimed there. |
| 16 | Indexes page thin | The filter looks through collection, fields, scope and state in any case, with "n of 26 shown"; vector dimensions; sort by collection, scope or state; copy as `firestore.indexes.json`. |
| 17 | Switcher did not offer emulators | It lists the emulators found and the address form. |
| 18 | Cross-database reference not editable | The whole resource name is accepted and kept as written. |
| 19 | `a.b` the field and `b` in `a` looked the same | Places are written as field paths: the first is `` `a.b` ``. |
| 21 | Typed source read-only | In a draft it is a text box; "Apply to draft" is one undo step, reviewed and committed like any edit. |
| 23 | Explorer filter had six comparisons | Ten: `in`, `not-in`, `array-contains`, `array-contains-any` added, lists written with commas. |
| 25 | Palette found commands only | It opens collections by name and a document by its path. |
| 26 | Tree listing 12.8 s for 102 documents | Eight documents are looked under at once: 1.6 s for 50. |
| 27 | Disconnect and removing a saved database asked nothing | Disconnect asks first; removing says how to bring it back. |
| 28 | Manual emulator entry took any host | A host that is not this machine gets a warning: no credentials, no encryption, writes allowed. |

Not findings after all: 24 (the builder does name a value that does not fit its type, in
`#b-problems`; the walk looked in the wrong place) and the tab bound in 25 (twelve query
tabs is the bound; the walk stopped at it).

#### The open items, closed: 2026-12-23

Each was built, then checked in the browser on the sample database. `make check` passes
(110 tests); `make desktop-check` passes 12 runs of 12.

| Open item | What was done |
|-----------|---------------|
| 15: Settings held Appearance and Connection only | Six sections. **Connections**: the connection, the credentials on this computer (an added key can be removed when not in use), the count of saved databases. **Safety**: the default limit (25, 50, 100, 250 or 500 documents; choices, not tuning), and whether an emulator asks for typed confirmation (a Google Cloud connection always does). **Privacy**: the session log's size, a button to clear it, a switch that keeps values out of it, and what is kept on this computer (recent databases, kept drafts, saved queries) with a "Forget" for each that asks once. **Jev**: states that this version is built without it. **Keyboard**: every shortcut the app listens for, the same list the palette shows. |
| A tree delete was logged as paths only | The tree listing asks for each document's fields (a listed document is one read with or without them), and a delete that passes its precondition logs exactly those values. 49 documents, 188 values in the walk. |
| A reference in the review and the log had no database | Diff text names the database, and the project if it differs, of a reference that points elsewhere (`display::value_text_from`). A change of only the database now reads as one. |
| Column widths shifted while a long result scrolled | A windowed grid holds its columns at the widths of the first draw (fixed layout, a longer value is cut with an ellipsis) until the result, its columns or the row height change. Identical at seven scroll positions over 5,000 rows. |
| Missing parents had no row | Once "Missing parents…" has read the names, each missing parent is a row at the end of the Explorer's grid, in italics, with the way to its subcollections. Still asked for by a button: each name read is billed. |
| Verify server state and Check document were not walked | Walked through a proxy cut while the emulator was frozen mid-write, so the write was applied and its answer lost. See finding 29. |

29. **A connection that broke mid-write was reported as a failure.** Found by the walk above:
    the commit was applied on the server and the app said "Request failed. Other: transport
    error", with no "Verify server state". The service counted only a deadline, an unreachable
    service and a cancel as an unknown outcome; a broken connection arrives as a status of no
    particular kind. Fixed: every failure that is not the server refusing the write is an
    unknown outcome (`Failure::outcome_unknown`). Walked again: "Outcome unknown", "Verify
    server state" finds the write applied, closes the draft and logs it; a delete cut the same
    way is found gone by "Check document". A service test cuts an answer short
    (`lost_answer.rs`).

Also fixed: the desktop check's editor typing, which failed about one run in three. It
selected the old text from outside the editor, and a redraw could undo that. It now gives
the editor the select-all chord as a key event.

30. **A write had no deadline.** Against a server that keeps the connection open and never
    answers, a commit waited for good. Fixed with Google's own numbers [P], from
    `google/firestore/v1/firestore_grpc_service_config.json` in googleapis, which its client
    libraries are generated with: 60 s for `Commit`, `BatchWrite`, `GetDocument`,
    `ListDocuments` and `ListCollectionIds`; 300 s for `RunQuery`, `RunAggregationQuery` and
    `BatchGetDocuments`; none for `Listen`, a stream that stays open. Google's configuration
    also retries; this client does not: a second attempt at a guarded write would meet the
    first one's result as a conflict, so the person is told the outcome is unknown and
    verifies. A test (`ef-gcp/tests/emulator.rs`) connects to a server that never answers.
    Walked with the emulator frozen: "Outcome unknown" at 60 s, and "Verify server state"
    found the write not applied and the draft intact. `make check` passes (111 tests);
    `make desktop-check` 3 of 3.

Closed 2026-12-23:

- **Shortcuts can be changed.** Settings, Keyboard: Change, then the new keys (Ctrl or ⌘, Shift
  if wanted, a letter, a digit or Enter). Six commands: palette, run, review, undo, and redo
  twice. Refused: one shortcut for two commands, and copy, cut, paste and select all. Kept in
  the preferences record; the query editor is told which key runs the query, so its bundle no
  longer hard-codes Ctrl Enter. Walked in the browser: Ctrl R ran a query and Ctrl Enter then
  did not; the refusals; Esc; Reset. The walk found a crash (leaving Settings with a Change
  button in focus aborted the interface), fixed.
- **What the credential may do.** Settings, Connections lists eight Firestore permissions and
  whether the credential holds each (`TestIamPermissions` on the project). An emulator says it
  checks none. Against real Google with the dev key [M]: the call answered, 8 of 8 held. The
  list is about the project; it says so, and that a Google connection stays read-only anyway.
- **Indexes against a real database.** Measured with the dev key, names never read [M]: 114
  composite indexes over 40 collections, all `READY` and collection-scoped, 3 to 8 fields each
  (the last always `__name__`), modes `ASCENDING` and `DESCENDING` only, no field without a
  path. The stand-in Google now has a project of that shape with invented names; the page drew
  its 114 rows in 115 ms with no sideways scroll and the filter worked. Not seen with real
  names on screen: that takes the owner looking.

Still open:

- Jev: two uses were tested with real calls and neither passed (see "Jev" below).
- Enterprise: the extra value types, the server's cost report for a pipeline run
  (`explain_stats`), a pipeline language of its own (stages a SQL query cannot say), and a
  collection group under one document as a pipeline. See below for what is built.

Closed 2026-12-23, later:

- **The emulator is upgraded and pinned.** The Firebase CLI is a pinned dependency in
  `dev/emulator` (firebase-tools 16.0.1, emulator 1.23.0, Java 25), no longer whatever is
  installed globally. `make enterprise-emulator` starts a second emulator in Enterprise
  edition on 127.0.0.1:8696, and `make check` runs against both. **Pass**: [M] the 117 tests
  that passed on 1.19.8 pass on 1.23.0.
  One bug of ours showed up: a CLI that is killed leaves its `hub-<project>.json` behind, and
  the next emulator on the same port was then reported under the dead one's project. A hub
  file is now believed only when the live hub answers with the version and process ID the file
  records.
- **A query runs as a pipeline on an Enterprise edition database.** `ef-gcp::pipeline` turns the
  parsed query into `ExecutePipeline` stages (`collection` or `collection_group`, `where`,
  `sort`, `offset`, `limit`, `select`, `aggregate`). The generated client has the call; an
  earlier note here said it did not, which was wrong. Every stage and function name was run
  against the emulator before it was written down. Query Studio shows a "Core query /
  Pipeline" choice beside Run when the database's edition is Enterprise; an emulator's edition
  is found at connect by asking it to run a pipeline over nothing. Run details say which
  interface ran. Read-only.
  The gate, set before the work: the pipeline answers what the core query answers. **Pass**:
  [M] `make pipediff` makes queries from the sample data itself (every field of 56 collections,
  subcollections and collection groups, with values the documents hold, through every
  comparison, order, join, aggregate and projection) and runs each as a core query on the
  Standard emulator and as a pipeline on the Enterprise one: 17,267 queries, 17,049 with the
  same documents, field values and order, 218 refused by the core interface and left out, 0
  different. 48 fixed queries are compared the same way in `make check`.
  What the comparison found on the way, each now handled and in the fixed tests:
  - A core query answers only with documents that hold every field it orders by, and a field
    compared with `<`, `>`, `!=`, `NOT IN` is ordered by even when the comparison is one side
    of an `OR`. A pipeline keeps those documents unless told not to.
  - A core aggregation counts only documents that hold every summed or averaged field, and its
    sum of nothing is 0; a pipeline's is null.
  - A pipeline refuses `SELECT a, a.b`, and for `SELECT a.b` answers `a: {}` where a core
    field mask leaves `a` out.
  Limits, all stated in the interface or refused with a reason:
  - A pipeline has no cursor, so later pages are counted (`offset`): a write between two pages
    can repeat or skip a row. Core pages still continue from a document.
  - Live does not watch a pipeline run: the listener is the core interface's.
  - The cost report is not asked for on a pipeline run; nothing is estimated.
  - A collection group under one document is refused: emulator 1.23.0 ignores the ancestor.
  - The pipeline mirrors the core query, quirks included. That is what makes it provable; it
    also means none of what only pipelines can do is offered yet.
  **Not proven**: no real Enterprise database was used (creating one is the owner's call: one
  free database a project, 50,000 read units a day [P]). The emulator is the only witness, and
  the emulator is not the server.

Not proven: nothing here ran against real Google, so production limits (index entries per
document, request size) are untested; the emulator accepted every document. `make check` expects the emulator started by `make emulator` (project `demo-emberfield`) and
the one started by `make enterprise-emulator`; one service test fails under
`make sample-emulator`.

Release 0.1.0 and its acceptance walk, 2026-12-23:

- **0.1.0 released** as a pre-release on the repository: unsigned installers for Windows
  (`.exe`, `.msi`), macOS on Apple silicon (`.dmg`) and Linux (`.deb`, `.rpm`, AppImage), with a
  `SHA256SUMS` file, attached by a `release` job that runs on a `v*` tag. Licence: MIT or
  Apache-2.0.
- **The released Linux binary** (from the `.deb`) passed `dev/desktop_check.py`; the AppImage
  starts. The same interface was walked by hand against the sample database, the Enterprise
  emulator and the stand-in for Google.
- **Found and fixed for 0.1.1:**
  - On an Enterprise edition database a core query with no `ORDER BY` comes back in no fixed
    order, and the next page's cursor assumed name order: 120 orders showed as 174 rows over
    two pages, 112 of them distinct. The full order (`ef_query::page_order`) is now sent on
    every run, first page included. A test pages the Enterprise emulator two at a time; it
    fails without the change. Seen on the emulator only.
  - One long value set its column's width (13,251 px); cells are now at most 480 px wide.
  - The tab strip was clipped by its own scrollbar; it now has none and brings the front tab
    into view.
  - Ctrl+Enter ran the query only from inside the editor; it now runs from anywhere on the
    page with no dialog open.
  - At 1024 px and narrower the empty details panel covered the workspace; it now shows only
    while it has a document.
  - In Query Studio the results were squeezed to nothing under the builder and run details;
    they keep 200 px and the page scrolls.
  - The command palette kept its last search text.
  - Smaller: no "Read-only" badge in the inspector on a connection that can write; an About
    section with the version; an "SQL reference" in Query Studio and the README; code is
    drawn without ligatures (`!=` was shown as one sign); the sticky ID header is opaque; a
    vector may be typed with square brackets; plainer text for a mistyped address; a real
    description in the Linux packages.
- **Left as they are:** saving a query under a name in use replaces it without asking; the
  edition is not shown before connecting.
- **Not walked:** the app on Windows or macOS; real Google Cloud (the stand-in only); adding a
  service account key through the dialog.

Trust and release 0.1.2, 2026-12-23 (the owner made the repository public the same day):

- **In CI:** `cargo deny check` before anything is built; every action pinned by commit and
  every installed tool by version; CodeQL over the Rust code and the workflows; OpenSSF
  Scorecard; three fuzz targets (`fuzz/`: the SQL parser, the wire JSON, the editor's value
  boxes) for five minutes each, weekly and on any change to what they read. The first CI run
  tried 1.3 million inputs on the parser and about 8 million on each of the others, no crash.
- **In a release:** `SHA256SUMS`, a CycloneDX bill of materials, and a signed build provenance
  statement for every file, also attached as `.intoto.jsonl`. Releases are immutable. Starting
  the `ci` workflow by hand rehearses the release job without publishing. Checked on 0.1.2:
  the `.deb` matches its checksum, and `gh attestation verify` names `ci.yml`, the tag and the
  tagged commit.
- **Accepted, with the reason beside each:** five "unmaintained" notices on crates further down
  the tree (`osv-scanner.toml`; none is a vulnerability), and one CodeQL finding on
  `Request::from_json`, dismissed as a false positive (a typed serde decode of the app's own
  request). CodeQL does not read `crates/*/tests`.
- **`main`:** a ruleset refuses force pushes and deletion. Pull requests are not required.
- **Open, for the owner:** the OpenSSF Best Practices questionnaire; Apple and Windows signing
  certificates; whether 0.1.0 and 0.1.1, which have no provenance, stay listed.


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

Done 2026-12-23 (`.github/workflows/ci.yml`, run 51432831031): on every push to `main`, Linux
runs the whole of `make check` against a Firestore emulator. Started by hand or by a version
tag, Windows and macOS build the interface and the desktop app and run the tests that need
nothing running. All three pass. The first runs found two faults, both in tests and neither in
the app: a Windows checkout turned `docs/sample-data.md` to CRLF (now `.gitattributes`), and a
store test deleted a folder with its database still open. Not done: installers, signing, the
updater, and opening the app on Windows or macOS; the desktop check drives it on Linux only.

## Jev

Jev (TypeSafe) is optional. The app is complete without it; with it off, nothing leaves the
machine except Firestore traffic. It is turned on in Settings, and it is not built yet.

What Jev is decides where it fits. Its calls judge; they do not write. Choice picks one of the
options it is given and says how sure it is. Score places something on an ordered scale. Noul
gives the probability that a statement is true. So Jev cannot produce SQL, a value or a
document: it can only choose among things the app already has, or put a number on a doubt. It
never writes, never runs a query, and never blocks one: with no answer in time the app does
what it does today.

That rules it in for the places where the app now guesses by a fixed rule, and out for the
places where the app already knows.

| # | Where | The question Jev answers | Call | What is sent | Today's rule, which it must beat |
|---|-------|--------------------------|------|--------------|----------------------------------|
| 1 | Privacy: which fields the activity log and exports hide | "Does a field with this name, of this type, in this collection hold personal or secret data?" | Noul per field | Field names, types, collection name | The switch built today hides every value or none. A list of name patterns would be the plain rule. |
| 2 | Review changes, and the bulk dry run | "Is this change likely a mistake?" A type changed, a field every sampled document has is removed, the label says production. | Noul per change | Field path, type before and after, how many sampled documents have the field, the environment label | Nothing is flagged today. Fixed rules for the same three cases would be the plain rule. |
| 3 | Builder and Explorer filter: words into rows | "Which of these fields, and which of these ten comparisons, does this phrase mean?" The person still types the value, reviews the rows and runs. | Choice over the sampled fields, then over the comparisons | The phrase, field names and types | The person picks from two lists. |
| 4 | A string that is another document's ID | "Which of these collections does a field named `customerId` point into?" Then the cell can offer to open it, as a reference does. | Choice over collection names, with "none" | Field name, collection names | Name matching: drop `Id`, try the plural. |

Left out, and why:

- Routing an error to its remedy. The status code already says which; there is nothing to judge.
- Query notes, index advice, type mixes in a column. The app counts these exactly.
- The command palette. Matching by text finds a command or a collection, and candidate 3
  covers the plain-language case where it matters.
- Anything that would write a query or a value. Jev does not produce text.

Order: 1, then 2, then 3, then 4. The first two need only names and types, have a rule to
beat that is easy to write down, and attach to features that exist (the log's redaction and
the review dialog). The sample database has labelled ground truth for both: its field names
are known, and a set of intended and unintended diffs can be written from it.

Rules for all four, from the owner's standing ones:

- Each ships only after it beats its plain rule on a test whose pass mark is written down
  first, on cases held out from any tuning. Jev has lost such tests before (false asks) and
  won others (routing); the test decides, not the idea.
- Field names only by default. Sending values is a per-connection choice and is off, and
  cannot be turned on, for a connection labelled production.
- A Jev answer is shown as Jev's, with how sure it was, and never acts by itself: it marks a
  field, flags a line, or fills a row for the person to accept.
- A Jev call has a deadline and a spending limit, both to be set from measured numbers when
  it is built, not chosen here.

### Results

| # | Run | Result |
|---|-----|--------|
| 1 | 2026-12-23, `experiments/jev/01-sensitive-fields` (plan in `PREREG.md`, written first) | **Not built.** On 298 held-out field names from public Stripe and GitHub descriptions, Jev made 15 errors and the name-pattern rule 16 (exact McNemar p = 1.00): G1 "better" failed. G2 "no less safe" passed: Jev missed 5 sensitive fields, the rule 11. Neither is good enough to hide fields by itself (the rule found 69% of them), so the all-or-none switch stays the only setting. 573 live calls, about $0.03 by gavel's measured rate. Labels were Claude's; several of Jev's false alarms are arguable. |
| 4 | 2026-12-23, `experiments/jev/02-id-targets` (plan and amendment in `PREREG.md`) | **Not built on Jev.** 284 held-out Stripe fields, truth from Stripe's own marks. Name matching: 41 errors, 105 of 142 links found, 7 wrong links. Jev alone: 39 errors, 118 found, 24 wrong links (p = 0.87; both gates fail). Rule first and Jev only where the rule finds nothing: 39 errors, 107 found, 7 wrong links (p = 0.50; safe, and 2 links gained is too few). 1,224 live calls. |

Candidates 2 and 3 are not run.

**Built from run 4, without Jev (2026-12-23):** a string whose field name ends with a root
collection's name (`customerId`, `customers`) is a link to that document in the grid, the
inspector and the editor, dotted and titled as a guess (`ef-core/src/links.rs`). The walk over
the sample database caught one fault the held-out fields had not: the rule's last step linked
every `name` field to the `edge_names` collection. That step is out; without it the rule finds
101 of 142 held-out ID fields with 7 wrong links (measured after the fact, see the run's
`RESULTS.md`). A string inside an array is judged by the array's name (`customerIds`), in the
inspector and the editor. A click looks for the document first: when there is none, a message
says so and the page stays where it was. Not done: links from array cells in the grid, and
targets in subcollections.

Settings, when built: off by default; the key kept in the system keychain; one switch per
use above; the per-connection "send values" choice; and a list of what was sent this session.

## Stack pins

Exact versions live in `Cargo.toml`. The survey behind them is `docs/research/crates.md`.
