# Emberfield — Firestore Studio
## Brand identity, UX architecture and component contract · v0.1

**Status:** proposed design direction / engineering handoff  
**Product:** independent, desktop-first workspace for Cloud Firestore.  
**Positioning:** Your data, in focus.  
**Audience:** software engineers, QA engineers, SREs, data/platform engineers and authorized administrators.

This document defines a new design, not a reproduction of Adobe or Firebase Console. Adobe Spectrum 2 informs the discipline (semantic tokens, accessibility, consistent iconography, density and contextual actions); Emberfield owns its independent expression. "Emberfield" is a working name, not a cleared brand or domain. Here, "editor" means the native typed-document/code editing workspace informed by creative-tool UX, not an Adobe product integration.

## 01 · Identity

- **Wordmark:** lowercase "emberfield", medium/semi-bold geometric sans; optical spacing, no italic, no decorative letter substitutions.
- **Symbol:** three overlapping isometric document layers; top layer light ember, middle warm burnt orange, base deep copper. The symbol suggests the hierarchy of data and revealing layers of truth. No Firebase flame, Google G, or Adobe glyph in the mark.
- **Lockups:** horizontal primary (symbol left); compact symbol-only at navigation/favicon; stacked for sign-in/marketing. Minimum rendered symbol 20 px; full lockup 132 px. Clear space at least one quarter of symbol width. Use monochrome ivory/graphite in one-color contexts.
- **Voice:** direct, calm, specific; action-first verbs. "Save document", "Run query", "Permission denied". No anthropomorphism, celebratory animation for mutations, fake data claims, or generic failure copy.
- **Tagline:** Your data, in focus. Product descriptor: Firestore Studio. Do not suggest Google endorsement.
- **Typography:** Inter or system UI fallback for UI; JetBrains Mono or ui-monospace for code/paths/IDs; tabular numerals. Self-host fonts or use system fallback; no layout shifts while loading.
- **Core visual:** quiet neutral surfaces; orange only for primary product emphasis. High information density balanced with readable whitespace. Status uses text + icon, not color alone.

## 02 · Design tokens

All product styles consume semantic variables. Primitive palette never appears directly inside a component. Both themes are proposed, to be tested against target contrast before release. Use WCAG 2.2 AA as baseline (4.5:1 normal text, 3:1 large text and meaningful UI boundaries/focus). Do not assume every pair below is valid when combined arbitrarily.

| Semantic token | Dark | Light | Purpose |
|---|---|---|---|
| canvas | #101318 | #F4F6F8 | Application background |
| surface | #171C22 | #FFFFFF | Main panel |
| surface-raised | #20262E | #EAF0F4 | Toolbar, popover, selected neutral |
| surface-hover | #252E38 | #E2E8EF | Hover |
| text-primary | #F2F4F6 | #18232E | Text/data |
| text-secondary | #B2BEC9 | #4A5969 | Metadata |
| text-muted | #8794A4 | #526274 | Placeholder/quiet label; not disabled text mandate |
| border-subtle | #303944 | #D9E1E8 | Decorative separation only |
| border-control | #667585 | #697A8B | Interactive boundaries when needed |
| accent | #F5A15C | #A84321 | Brand emphasis |
| action-primary | #F5A15C | #A84321 | Primary fill |
| action-on-primary | #101318 | #FFFFFF | Text on fill |
| focus | #84B7F6 | #1765AF | 2px ring + 2px separation |
| info | #84B7F6 | #185C9D | Read-only / informational |
| success | #7FD5AC | #146B49 | Successful write |
| warning | #F3C66D | #875700 | Pending index / caution |
| danger | #FF9595 | #B42D36 | Destructive action / failure |
| changed | #B9A6FF | #5C43A3 | Draft mutation |
| selection | #27384B | #DCE9F7 | Selected row, not action brand |
| code-string | #A8DDBE | #22623F | Syntax only, paired with quotes |
| code-number | #F1C381 | #815100 | Syntax only |
| code-keyword | #B9A6FF | #5C43A3 | Syntax only |
| code-property | #9BCCF5 | #175A88 | Syntax only |

**Spacing tokens:** 2, 4, 8, 12, 16, 24, 32, 48 px.  
**Radius:** 4 px (fields/chips), 6 px (buttons), 8 px (cards/popovers), 12 px (dialogs).  
**Borders:** 1 px; focus 2 px. No frosted glass or gradient in task surfaces. Overlay elevation only: border + soft shadow.  
**Layout typography:** app title 22/28 semibold; panel title 14/20 semibold; body 13/20; table data 12/18; labels 12/16 medium; footnote 11/16 only for supplementary metadata; code 13/20. At 200% zoom reflow panels into tabs/drawers rather than hide content.  
**Density:** Compact table rows 32 px, standard 40 px, comfortable 48 px; toolbars 40/44/48 px; fields 32/36/40 px; hit targets 24px minimum with spacing or 44px touch where possible.  
**Motion:** 100 ms hover/focus, 160 ms panel open, 200 ms dialog. Never animate data reordering unnecessarily. Honor reduced motion.  
**Themes:** persist explicit setting; default to system preference. Forced-colors/high-contrast mode uses solid semantic boundaries and visible text. Every state has dark/light variants.

## 03 · Iconography contract

Use a single coherent outline library such as Lucide, with a documented custom extension set only for missing Firestore concepts. Adopt the Spectrum 2 idea of restrained consistent outline geometry, but do not mix Adobe branded icon assets into the product. Native sizes: 16 px table/metadata, 20 px control/navigation, 24 px empty state, 32 px feature illustration, optical 1.5–2 px stroke and rounded joins. Match line weight and viewbox within each size. Icon-only controls use accessible names, tooltip on hover and keyboard focus, visible focus, and target separate from glyph.

| Icon ID (library metaphor) | Action or meaning | Treatment |
|---|---|---|
| layers-3 | Workspace / databases | Brand symbol reserved for app |
| database | Database | Neutral |
| folder | Collection | Neutral |
| folder-tree | Nested collection structure | Neutral |
| file-json | Document | Neutral |
| list-tree | Typed field inspector | Neutral |
| braces | Typed JSON/source editor | Neutral |
| rows-3 | Table mode | Neutral |
| panel-right | Inspector visibility | Toggle, pressed state |
| code-2 | Query source | Tab icon with text |
| list-filter | Server query conditions | Include active count |
| search | Local find / global search | Explicit scope label |
| arrow-up / arrow-down | Sort asc/desc | Header indicator + precedence number |
| chevrons-up-down | Sortable unsorted field | Low emphasis |
| list-ordered | Multi-sort editor | Menu option |
| play | Run query | Text label; primary |
| square | Cancel/stop request or listener | Distinguish cancellation vs already-issued work |
| radio-tower | Live subscription | Label "Live"; status text |
| refresh-cw | Refresh snapshot | Keep prior results while loading |
| plus | Create document / field | Scope-specific accessible name |
| pencil | Edit field | Visible on focus as well as hover |
| copy | Copy value, ID or path | Scope indicated in menu |
| clipboard-check | Copied | Brief nonblocking feedback |
| history | Query/write history | Neutral |
| bookmark | Saved queries | Saved vs unsaved separate |
| download | Export result | Label scope (page/all) |
| upload | Import | Preview before commit |
| diff | Review before/after | Changes label |
| trash-2 | Delete | Danger only in confirm/explicit menu |
| lock-keyhole | Read-only / restricted | Label reason |
| shield-check | Authorization status | Not a promise of security |
| alert-triangle | Warning | Text describes consequence |
| circle-alert | Error | Text describes recovery |
| check-circle | Success | Text describes result |
| external-link | Open Cloud Console/index | External destination announced |
| ellipsis | Context actions | Menu, not an unlabeled group |
| command | Command palette | Show shortcut |
| settings | Workspace settings | Neutral |
| user-circle | Account | Optional Google account avatar |
| keyboard | Shortcuts | Accessible reference |

Data type glyphs use compact semantic labels: Aa string, 123 int64, 1.2 double, T/F Boolean, clock timestamp, [ ] array, { } map, arrow reference, pin GeoPoint, 0x bytes, ∅ null, and — missing. No reliance on syntax colors alone.

## 04 · Workspace architecture

Route model: /workspaces → /project/:projectId/db/:databaseId → explorer/query/indexes/history/settings. Every tab and result is scoped to project + database + principal. Full document path is always available and copyable. Account identity and target database are independent context indicators.

**Shell at 1440 px:** top 56 px global bar; left navigation 244 px (resize 184–360, collapsible to 52); primary work area flexible min 440 px; right inspector 340 px (resize 280–560); footer/status 28 px. Persistent top bar project → database → user, target/environment, command palette, account. Workbench tabs retain queries and drafts; tab switch never auto-writes. When viewport below 1024 px, inspector becomes on-demand drawer; below 720 px, explorer and inspector become sequential routes. Do not force horizontal page scroll; allow horizontal scrolling inside a grid.

**Navigation regions:** Explorer, Query Studio, Saved Queries, Indexes, Activity, Settings. Avoid promising indexes/activity where connection lacks permission; disable or explain. No arbitrary KPI dashboard. Default after connection = Explorer with database identity and last visited path. Discovery (project/database/collection listings) is permission-dependent and must use supported API capabilities rather than inventing client SDK enumeration.

**Connection identity:** account sign-in is not database authorization. User signs in with an approved Google identity button; then explicitly selects/authorizes project/database, sees access level and environment, and confirms connection. Show app session separately from credentials and target role. Support permission denied, account switching, reauthorization, expired/revoked grant, and sign-out. No persistent service-account keys exposed in browser. An implementation must choose end-user Firestore Security Rules vs delegated Google Cloud IAM for admin operations; never conflate them or imply signing into app grants admin access. All server operations recheck permissions; conceal credentials and redact sensitive history. Default read-only until authorization and user enablement. Environment designation configured explicitly, not inferred solely from project name.

### Primary screens and behavioral flow

1. Sign-in: centered wordmark and short product descriptor; SDK-rendered Google sign-in (official asset/approved appearance); secondary privacy/access help. Loading, canceled, retry, popup blocked, account error. Distinguish sign-in from granting database access.
2. Connect: choose authorized project/account → database → access summary; explicit connect. List only visible projects; manual ID may be an alternative but reveals no inaccessible metadata. Empty and permission states.
3. Explorer: collection hierarchy, editable breadcrumb, result table, inspector. Selecting document opens read-only inspector. Selecting multiple shows a scoped selection tray; no implicit edit.
4. Query Studio: scope, visual clauses, typed source, run/cancel, result table + read/latency metadata. Saved queries are user-owned metadata, not Firestore writes.
5. Document editor: typed form/tree or lossless typed source, draft changes, explicit review & save. Reference navigation and subcollection access.
6. Indexes: status, field order, scope; if authorized, clear proposed index and link/create flow. Never claim a missing index can be created automatically without authorization.
7. Activity: actual operation history with project, database, actor, path, outcome/time; do not imply audit completeness unless service guarantees it. Display unavailable or redacted fields honestly.

## 05 · Component sheet — inventory

Every interactive component implements enabled/default, hover, focus-visible, pressed/selected (where applicable), disabled (with accessible reason), pending, error and success where meaningful. Disabled is not silently equivalent to unauthorized. No icon-only destructive action without accessible name and contextual confirmation. Use native buttons/inputs where possible. All specimens in visual sheet are design references, not a live service.

| Component ID | Anatomy and variants | Behavior / accessibility |
|---|---|---|
| EF-BTN | Primary, secondary, quiet, icon, danger; label + optional leading icon | Enter/Space; preserve width during pending; spinner + label; prevent duplicate submission |
| EF-INPUT | Label, value, placeholder, clear, help/error | Visible label; value never substituted with placeholder; validate on blur or explicit action |
| EF-SELECT | Trigger, current option, caret, list, optional search | Arrow navigation, typeahead, Escape; announce current selection, no focus leak |
| EF-COMBO | Field selector, suggestions, custom field path | Accept exact typed path; distinguish sampled suggestion vs guaranteed schema |
| EF-CHECK | Selection / boolean field | Native or correct checked/mixed semantics; never conflate unset and false |
| EF-SWITCH | Live updates, explicitly reversible preference | Immediate only for safe preferences; announce on/off; expensive operations require context |
| EF-TABS | Label, optional draft dot, close, reorder | One active tab; roving focus; Arrow, Home/End; ask before discarding unsaved draft |
| EF-TREE | Disclosure, type icon, path label, state | Right expands, Left collapses, arrow movement; load children on demand; do not show fictional count |
| EF-CRUMB | Project / database / collection / document | Overflow ellipsis opens omitted path; copy full path; editable direct navigation |
| EF-TOOLBAR | Context-specific controls, overflow, count, filter chip | Priority actions preserved on narrower width; accessible overflow menu |
| EF-TABLE | Sticky headers, row key, data, selection, sort, resizing, pagination | Interactive grid pattern only when required; keyboard focus visible; announce counts/selection and order |
| EF-CELL | String, int64/double, Boolean, null, missing, map, array, timestamp, reference, bytes, geo | Type-aware display; full value via inspector; never edit on single click |
| EF-FILTER | Field + comparator + typed operand; AND/OR grouping, validation | Operator-specific value control; nested group names/keyboard; no silent client fallback |
| EF-SORT | Ordered sort clauses (field, asc/desc, remove/reorder) | Header indicates direction and rank; distinguish server vs local; no silent scope switch |
| EF-EDITOR | Typed tree/source pane, changes, diagnostics, review bar | Draft survives navigation or explicit discard; tab indent in code only with escape mechanism |
| EF-CHIP | Active clause, status, type, environment | Clear/remove button only where applicable; type and text explicit |
| EF-POPOVER | Context controls/menu, anchored | Dismiss Escape/outside; return focus; scroll boundaries |
| EF-DIALOG | Title, consequence, target, body, cancel/confirm | Modal focus trap; cancel default on destructive; no mutation until explicit confirm |
| EF-DIFF | Before/after typed values; added/removed/changed row | Color + text/sign; view unchanged toggle; full path and precondition visible |
| EF-TOAST | Success / retryable failure / copied | Nonblocking live region; errors also persistent in context; no sensitive payloads |
| EF-INLINE-ERROR | Exact issue, affected field/clause, remedy | Associate error with control; focus summary after failed submit; preserve draft |
| EF-EMPTY | No documents / no matches / no access / disconnected | Different messages and next actions; never conflate zero results with failed request |
| EF-SKELETON | Layout-preserving loading rows/tree | Use aria-busy, accessible loading text; reduce motion |
| EF-PAGINATION | Visible page range or loaded count, forward/back | Cursor history; no invented total or random pages; buttons disabled with explanation |
| EF-STATUS | Connection, target, read time, latency, read metrics | Reflect measured facts; show unknown when not reported |
| EF-COMMAND | Searchable commands and navigation, filtered by privileges | Ctrl/Cmd+K; keyboard list; dangerous command leads to confirm, never auto-runs |
| EF-RESIZER | Panel/table separator | Pointer drag, keyboard resize, reset; announce size; retain saved layout |
| EF-AUTH | Official Google button, account menu, reauthorize | Provider branding; no faux G or custom color; cancellation handling |

## 06 · Data grid: the central object

**Anatomy:** selection checkbox + pinned document ID column; data columns; optional row access menu; column header with field path, type distribution hint (sampled), sort indicator, menu, resize separator; sticky toolbar and footer. Header height standard 40 px, grid row default 40 px; min widths ID 180, scalar 112, timestamp 190, map/array preview 148; user resize and drag/reorder plus keyboard alternative. Freeze ID column; optionally freeze one user-defined column. Hide/reveal columns in a chooser; use virtualized rows only with correct keyboard focus semantics and assistive technology row indexing. Row focus and selection are separate, with active document marked.

**Semantics:** Firestore collections are schemaless. Columns represent observed or explicitly chosen field paths, not schema. Show "Sampled fields from 50 loaded documents" if applicable. Do not imply exhaustive schema. Newly encountered fields are available in chooser; do not move columns as data streams. Distinct missing ("— Missing"), null ("null"), empty string ('""'), false ("false"), 0 ("0"), empty array ("[ ] 0 items"), empty map ("{ } 0 fields"), restricted and pending states. Preserve typed values and field paths including literal dots using explicit path segments.

**Cell format:** strings are truncated after available width, full text accessible via inspector; int64 displayed losslessly with tabular digits; floating point preserves NaN/Infinity as supported; timestamp displays local zone with explicit UTC/source detail and precision; map shows property count, list shows item count; bytes shows byte count with optional explicit hex/base64; reference shows target path and navigate action with permission handling; GeoPoint shows lat/lng. No JSON stringify coercion or editable HTML rendering of user values. Use text rendering for strings/IDs.

**Interactions:** single-click selects/focuses; double-click/Enter opens inspector or explicit edit depending mode; never write on blur. Space toggles row selection when grid focus context supports it. Shift+click or keyboard selects loaded range; bulk scope is loaded/explicit, never implies unseen query set. Copy cell/row/ID/path via menu; export only selected/loaded scope by default and label any broader operation/cost. Distinguish original response from local transformations and stale results.

**Local find versus server filter:** local find searches loaded rows only and displays "Search loaded results (50)". Server filters execute actual Firestore queries after Run. Full-text search cannot be represented as standard Firestore query unless separate capability exists; no silently downloading entire collections. Clear local find does not clear query clauses.

**Sorting:** header click can configure a server-side sort and mark results stale until Run; explicit local-sort mode says "Loaded rows only." For server mode, first click asc, second desc, third removes (alternative via menu); Shift+click adds sort priority. Show rank 1, 2 etc. Multi-sort panel allows reorder (keyboard alternative). Mention that Firestore orderBy excludes documents missing that field. Clear cursor when query order or filters change. Cursor-based Next/Previous; stable order/tie-break semantics based on supported API, cursor tokens/snapshots and query identity. Do not promise offset/page jumps or totals without appropriate execution. Mixed-type order follows actual Firestore semantics; local sort uses documented type-aware comparator.

**States:** initial connect, loading first results, refreshing with existing rows, no documents, no matches, permission denied, invalid query, index required, offline/partial cache (only if known), outdated result, live incoming, sync conflict, expired authentication. Preserve viewport on refresh where possible; visually mark changed records without reordering a user's active draft.

## 07 · Query Studio

Workspace layout: left scope and saved queries; center builder or source editor; lower result grid; right run details / selected document inspector. Each tab carries target identity, draft query, last executed immutable query, result origin and optional cursor history. Default limit 50 (policy configurable), user must explicitly change limit; no automatic query execution on every keystroke.

**Builder anatomy**
- Scope toggle Collection / Collection group (if supported); path selector + editable path. Show exact path and project/database. Validate scope and document/collection path shape; no joins or pretend SQL.
- Grouped condition rows: field path, operator, typed value. Add condition/group; choose AND/OR when supported. Operator choices vary by edition, API, field/value; validate supported combinations and disjunction/inequality limits against chosen API. Standard operators include ==, !=, <, <=, >, >=, in, not-in, array-contains, array-contains-any. Value editors follow operator: scalar, set/list, null, reference, timestamp, numeric, etc. Show which clause fails; do not silently remove unsupported operators.
- Sort rows: field, asc/desc, ordered precedence, remove. Limit, cursor state, field projections/aggregation only when explicitly supported by chosen backend and edition. Aggregations count/sum/average require compatible API; not automatically computed over partial rows.
- Source tab: canonical query AST shown as editable JSON-like typed representation or structured request. Generate SDK snippet as read-only export (e.g. JS SDK). Visual/source editing round-trips through one validated AST; unsupported syntax remains source-only with banner, never destructive conversion. MVP avoids arbitrary JS/SQL execution.
- Run: validate synchronously, freeze query snapshot, issue request; pending Cancel means stop/ignore UI response where possible, not guaranteed server cancellation or no billing. Disable duplicate run for same revision; allow explicit new run after cancellation. Changing drafts marks old results "Results from previous query". Race-safe request version; ignore stale responses.
- Result: documents loaded, elapsed time (client measured), source (server/cache if known), target, run time. Display actual billable/read metric only if reported by authoritative instrumentation; otherwise unknown or clearly labeled estimate. Index error surfaces exact supported remediation and link/permission. Do not auto-create indexes.
- Live mode: explicit toggle opt-in, query validated, show Live / Reconnecting / Paused, last update and potential read costs; stop subscriptions on tab close, scope change or logout. Protect actively edited document; don't overwrite draft with live changes.
- Query history/bookmark: save named AST and target scope, timestamp, privacy control; do not record credentials or values flagged sensitive; show exact permission behavior. Run history and write history separate.

### Sample visual query (illustrative)

Collection: /orders; status == "paid" (string); total >= 100 (int64); orderBy total desc; limit 50. If a composite index is required, show the API's error and proposed field ordering. Query preview is not proof of index availability.
 
### Editor microcopy
- "Run query" / "Stop waiting" / "Start live updates" / "Pause live updates"
- "The current filters have not been run."
- "Sorting by updatedAt excludes documents without that field."
- "This query requires an index. Review the index request."
- "No results matched this query." vs "Could not run query: permission denied."

## 08 · Document editor (Adobe-quality editing workflow)

A deliberate inspection → draft → review → commit sequence. Inspector supports compact preview; "Open editor" creates a dedicated workbench tab. Read-only by default; authorized edits enter draft mode. A typed tree view resembles a property inspector rather than generic plain JSON.

**Header:** document path, copy, current revision/update time where available, target/environment, access mode, stale/conflict status.   
**Tabs:** Fields | Typed source | Subcollections | Changes.  
**Tree row:** disclosure icon, field name or explicit path, type picker, typed value, change indicator, action menu. Nested maps expandable, arrays reorderable only with explicit action and keyboard mechanism; array indices show positional semantics. Add sibling/child field, duplicate where meaningful, rename as explicit remove/add diff, delete with staged change. No silent name/path transformations. A map field called "a.b" remains a literal segment, not nested a → b.

**Typed editor controls (Standard edition baseline):**
- string multiline, preserve whitespace/escaping; optional length metadata.
- signed int64 decimal input, prevent overflow and JS Number precision loss; doubles separately validated, represent allowed nonfinite values explicitly.
- Boolean select/toggle only true/false; null distinct from deleting field.
- timestamp date + time + zone / raw precision entry; stored precision and UTC clear.
- GeoPoint two numeric constrained inputs; reference full typed path with validation and navigate.
- bytes explicit encoding (base64/hex) and byte count, validate decode.
- map key/value tree; array ordered values; enforce edition-specific restrictions (e.g., Standard array cannot directly contain an array).
- field transforms (server timestamp, increment, union/remove) rendered as explicitly selected operations and supported by target, never ordinary scalar values.
- Edition-exclusive types are feature-gated with explicit read-only representation until supported. No coercion to nearest JSON type.

**Source editor:** gutter/line numbers, syntax/semantic diagnostics, bracket matching, folding, find, format, undo/redo, line/column status, copy. Use Monaco or CodeMirror 6 behind accessible adapter; choose dependency after interaction testing. The editable wire format uses tagged or Firestore REST Value-shaped representation; lossless int64 string and type distinctions. No arbitrary eval. Unknown fields/types preserve round-trip or hard-block with explanation. Import shows preview and validation, never automatic database writes.

**Draft system:** local immutable base snapshot + typed patch; edits update local draft only. Dirty dot on tab, changed field markers and count; undo/redo changes draft; discard confirmation when switching targets/closing document. Review Changes panel shows exact path, old/new typed values, transforms, field deletions and target. Save only after explicit review; apply minimal field-level patch (unless user explicitly chooses full replacement) and concurrency precondition/transaction where supported; stale base triggers conflict compare + reload/reapply, never silent overwrite. Distinguish save pending, confirmed, rejected, disconnected and ambiguous outcome. After uncertain write, verify server state; no blind resubmission. No "undo" promise for committed remote writes unless implemented as a new confirmed compensating operation.

## 09 · High-risk and operational flows

- Environment chip: production vs staging vs emulator/development, never color-only. Read-only default, permission-aware write controls. Prod changes require prominent exact target and impact; typing exact path/confirmation for mass destructive operations.
- Delete document: show exact path, target, effect; Firestore document delete does not inherently recursively remove its subcollections. Recursive delete is a separate authorized, explicitly scoped operation; do not imply default. Preview counts only when available and mark estimates.
- Multi-document edits/import: dry-run preview, validation per document and intended path, explicit selection, estimated impact and operation limits. Partition operations according to API limits; exhibit partial failure, retry scope and verified status. No misleading atomicity across separate batches.
- Indexes: missing-index remediation, pending/building/ready/error, permissions. Distinguish index requested vs ready and retry query explicitly. Don't expose an unauthenticated create action.
- Query/access error states include retry action, reason, technical details disclosure with redaction, and correlation identifier only if actual. Never leak OAuth tokens or sensitive document values in notifications.
- Sign-out/switch project: stop live subscriptions; clear sensitive cached state according to policy; warn/resolve unsaved data before changing context. Separate identities and ensure caches are scoped by principal/project/database.

## 10 · Keyboard and accessibility

| Shortcut | Action |
|---|---|
| Ctrl/Cmd+K | Command palette |
| Ctrl/Cmd+Enter | Run query when query editor active |
| Ctrl/Cmd+S | Review save in document mode; save query metadata in query mode |
| Ctrl/Cmd+F | Find within focused editor or grid, with explicit scope |
| Ctrl/Cmd+Z / Shift+Z | Draft undo/redo only |
| Esc | Close popup/drawer or return focus; no silent discard |
| Enter | Activate focused control/open selected document |
| Space | Native toggle/select where applicable |
| Tab / Shift+Tab | Move between focusable controls |
| Arrow / Home / End | Navigate collection tree, grid and menus per pattern |

Provide shortcut help and an accessibility-oriented keymap. Do not override OS/browser commands globally without contextual handling. Code editor Tab usage must have an escape route. Do not trap focus in nonmodal panels; dialogs restore focus. User can operate sorting, filters, column resize/reorder, code and tree editing without mouse. ARIA grid/tree semantics validated with assistive technologies; announce sort direction, pressed state, selection count, errors and asynchronously loaded rows. Tooltips never sole source of meaning. Provide text alternative to all data displays. Test 200% zoom, system font changes, reduced motion, keyboard and screen reader, high-contrast, color-vision deficiencies.

## 11 · Implementation contract / acceptance

- Component inputs explicitly model value, type, permission, target, dirty, pending, selected, error, and control mode. A central capability adapter determines valid operators/types/edition behavior rather than static unchecked UI assumptions.
- UI does not own privileged access or authorize requests; backend revalidates project/database/path, identity, permission, query AST and writes. No secrets in source or browser storage; record redacted trace IDs if available.
- Query result provenance includes target, immutable AST revision, run ID, origin, loaded count, cursor, timestamp and state; data mutations and results are separate.
- Accessibility component testing: keyboard, focus restoration, ARIA role/name/value, error announcement, contrast, touch targets, zoom.
- Visual regression matrix: both themes × compact/standard/comfortable × base/hover/focus/disabled/selected/pending/error. Snapshot representative 1280 and 1440 screens, narrow inspector route and 200% zoom.
- Deterministic UX tests: rapid query runs resolve out of order; tabs switch during requests; identity changes; canceled/ambiguous write; live update to active draft; typed value round-trip incl int64 extrema/missing/null/empty; sort excludes missing; cursor reset on query changes; page export is scoped; unauthorized write never occurs; index unavailable; subcollection not implied deleted.
- Production test gates: confirm target environment, no implicit mutation from navigation, preview diff, audit truthfulness, permission fidelity, and no leakage in telemetry. Measure interaction latency and memory for realistically large grids; do not make unverified performance promises.
- Initial scope: Google login + connection UX; Explorer + typed inspector; explicit server queries/sort/filter/cursors; typed draft editing + review; keyboard accessibility and dark/light. Index creation, saved queries, live data, bulk tools and enterprise-only features may follow depending on capability/authorization.

## 12 · References

Primary source material consulted; component sizes, identity, tokens and workflow are Emberfield design proposals, not Adobe or Google specifications.

- Adobe Spectrum principles: https://spectrum.adobe.com/page/principles
- Adobe Spectrum color: https://spectrum.adobe.com/page/color
- Adobe Spectrum iconography: https://spectrum.adobe.com/page/iconography
- Firestore overview and security: https://firebase.google.com/docs/firestore/index
- Firestore query semantics: https://firebase.google.com/docs/firestore/query-data/queries
- Sorting and limiting: https://firebase.google.com/docs/firestore/query-data/order-limit-data
- Cursor pagination: https://firebase.google.com/docs/firestore/query-data/query-cursors
- Supported data types: https://firebase.google.com/docs/firestore/manage-data/data-types
- Google authentication: https://firebase.google.com/docs/auth/web/google-signin
- Google sign-in brand requirements: https://developers.google.com/identity/branding-guidelines

## 13 · Open decisions

- Final brand/name clearance and trademark/domain review; actual symbol refinement and production vector exports.
- Select connection architecture: app-authenticated client using Security Rules, or delegated Google Cloud OAuth/IAM workbench for authorized project management, or explicit separate modes. Permission model and project discovery depend on this.
- Confirm target Firestore edition(s), API surface, supported write semantics and actual source editor integration; verify details with chosen SDK/API.
- Validate palette and keyboard behavior in implemented components, including user testing on actual large collections.
- Confirm whether "Adobe editor" refers to native document/code editor or a specific Adobe integration; current spec assumes former.
