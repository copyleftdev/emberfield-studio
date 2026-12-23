# Crate shortlist for a Firestore desktop workbench (Tauri 2 + Leptos CSR), as of 2026-12-22

Surveyed 2026-12-22 from the crates.io API; nothing was compiled for this survey.

Versions, dates, licences and downloads come from the crates.io API today; "recent" means 90-day downloads. Nothing was compiled, so Windows/macOS build behaviour is unverified throughout. No project directory was touched.

## 1. Firestore access

| Crate | Latest (date) | Signal | Licence | Limits |
|---|---|---|---|---|
| `google-cloud-firestore` (official data plane) | Not on crates.io; in-repo `publish = false`, `version = "0.0.0"` | Path last touched 2026-12-07 | Apache-2.0 | README says "do **not** … use this crate in production". Not GA. Streaming types were only generated in 2026-09 (PR 6635). |
| `google-cloud-firestore-admin-v1` (official) | 1.16.0 (2026-12-15) | 1.6k recent | Apache-2.0 | Admin v1 only, 1.x; rustls + aws-lc-rs by default. Its own model types, not prost. |
| `firestore` (abdolence) | 0.69.0 (2026-12-14) | 517k recent; single maintainer | Apache-2.0 | Pre-1.0 with frequent breaking releases. Defaults pull `native-tls`. |
| `gcloud-sdk` | 0.34.2 (2026-12-07) | 1.8M recent; same maintainer | MIT OR Apache-2.0 | Raw tonic 0.14 clients for all of v1 and admin v1; auth now delegates to `google-cloud-auth` ^1.17. |
| `googleapis-tonic-google-firestore-v1` | 0.34.0 (2026-06-21) | 17.5k recent; stale 6 months | MIT OR Apache-2.0 | Protos only; no auth or channel help. |

Findings in the `firestore` 0.69.0 source:
- **Raw values:** `FirestoreValue { pub value: Value }` wraps the prost `Value`, so `integer_value` stays `i64` with no serde step.
- **Full surface:** `db.client()` returns the raw `FirestoreClient`, so every v1 RPC is reachable. List-collection-ids, explain options, write preconditions and listen also exist in the fluent API.
- **Emulator and database:** `FIRESTORE_EMULATOR_HOST` or `firebase_api_url` for the endpoint, `with_database_id`, and `with_options_auth` accepting `GoogleAuthHeaders` for a custom header.
- **TLS trap:** default feature `tls-roots` maps to `reqwest/native-tls`. Use `default-features = false, features = ["tls-webpki-roots", "auth-default-crypto"]` for pure rustls.

**Pick: `firestore` 0.69.0 with the `admin` feature, using `db.client()` and raw `Value` for the data path.** It is the only maintained option meeting every requirement today. Wrap it behind your own trait so the official crate can replace it once published.

## 2. Google auth

| Crate | Latest (date) | Signal | Licence | Coverage |
|---|---|---|---|---|
| `google-cloud-auth` | 1.20.0 (2026-12-15) | 21M recent | Apache-2.0 | ADC, `authorized_user`, service-account keys, impersonation, external account, API key. No interactive flow (no PKCE or loopback code in source). Pluggable token cache unverified. |
| `oauth2` | 5.0.0 (2025-01-21) | 23M recent; no release in 23 months | MIT OR Apache-2.0 | Auth-code + PKCE primitives; you write the loopback listener and token storage. |
| `yup-oauth2` | 12.1.2 (2026-01-07) | 10M recent | MIT OR Apache-2.0 | Installed flow with redirect, ADC, authorized user, service account; no PKCE in source. |
| `gcp_auth` | 0.13.1 (2026-12-07) | 7.6M recent | MIT | ADC, gcloud authorized user, service account, metadata server. No user flow; impersonation unverified. |

**Pick: `oauth2` 5.0.0 for the loopback + PKCE sign-in, then hand the refresh token to `google-cloud-auth` 1.20.0 as an `authorized_user` credential.** That gives one credential type for ADC, service-account keys and impersonation, and it is what `gcloud-sdk` already consumes.

## 3. Secret storage

| Crate | Latest (date) | Signal | Licence | Limits |
|---|---|---|---|---|
| `keyring` | 4.2.0 (2026-08-29); `keyring-core` 1.1.0 (2026-11-20) | 25M recent | MIT OR Apache-2.0 | v4 is a facade over store crates. Default `v1` feature = macOS Keychain, Windows Credential Manager, Secret Service via zbus. Headless Linux needs a running secret service (keyutils and db stores are optional). |
| `tauri-plugin-stronghold` | 2.4.0 (2026-09-26) | 86k recent | Apache-2.0 OR MIT | Password-derived vault file, not the OS store; heavy dependencies. |
| `tauri-plugin-keyring` / `tauri-plugin-secure-storage` | 0.1.0 (2024-12-23) / 1.5.0 (2026-05-05) | Community; crates.io lists no repository | MIT | Thin wrappers. |

**Pick: `keyring` 4.2.0 called from Rust commands.** Store only refresh tokens, keyed by principal.

## 4. Local persistence

| Crate | Latest (date) | Signal | Licence | Limits |
|---|---|---|---|---|
| `rusqlite` | 0.44.0 (2026-12-10); 0.43.0 (2026-11-15) | 90M recent | MIT | `bundled` compiles SQLite with a C compiler and no system library. WAL, FTS5, JSON1 available. |
| `rusqlite_migration` | 2.9.0 (2026-11-23) | 1.65M recent | Apache-2.0 | Requires `rusqlite ^0.43`, so not yet 0.44. |
| `refinery` | 0.10.0 (2026-10-02) | 4.3M recent | MIT | `refinery-core` caps rusqlite at `<=0.40`. |
| `sqlx` | 0.9.1 (2026-11-18) | 75M recent | MIT OR Apache-2.0 | Async and compile-time-checked macros add weight for a single-file store; `tauri-plugin-sql` 2.7.0 wraps it. |
| `redb` | 5.0.1 (2026-12-02) | 8.6M recent | MIT OR Apache-2.0 | Pure Rust, crash-safe key-value; no SQL or full-text search. |
| `fjall` / `heed` | 3.1.13 (2026-10-25) / 0.23.1 (2026-10-26) | 1.2M / 3.0M recent | MIT OR Apache-2.0 / MIT | Key-value only; `heed` is LMDB (C, fixed map size). |
| `turso` | 0.8.4 (2026-11-20), 0.9.0-pre.10 | 1.3M recent | MIT | Pre-1.0 SQLite rewrite; `limbo` is abandoned at 0.0.22. |
| `sled` | 0.34.7 (2021-09-12) | Stalled | MIT/Apache-2.0 | Avoid. |
| `duckdb` | 1.20001.0 (2026-11-20) | 3.7M recent | MIT | Large C++ build and binary; analytics engine, not an app-state store. |

**Pick: `rusqlite` 0.43.0 (`bundled`) + `rusqlite_migration` 2.9.0, WAL mode, FTS5 for history search.** One database serves drafts, history and the scoped document cache; store cached documents as raw proto bytes keyed by (principal, project, database, path).

## 5. Query language

| Crate | Latest (date) | Signal | Licence | Notes |
|---|---|---|---|---|
| `chumsky` | 0.14.2 (2026-11-17) | 7.5M recent; pre-1.0, repo on Codeberg | MIT | Best error recovery; pairs with `ariadne`. |
| `winnow` | 1.0.5 (2026-11-05) | 484M recent | MIT | 1.x and fast; recovery is manual. |
| `logos` + `rowan` | 0.16.2 (2026-12-06) / 0.17.0 (2026-08-02) | 47M / 9.8M recent | MIT OR Apache-2.0 | Lossless trees; `cstree` 0.15.0 (2026-12-18) is the alternative. |
| `sqlparser` | 0.64.0 (2026-11-09) | 25M recent | Apache-2.0 | Full SQL AST; you would whitelist a subset. |
| `cel` | 0.16.1 (2026-11-24) | 6.2M recent | MIT | Expression language only; `cel-interpreter` is the stale old name. |
| `ariadne` / `miette` / `codespan-reporting` | 0.6.0 (2025-10-28) / 7.6.0 (2025-04-27) / 0.13.1 (2025-10-22) | 5.7M / 35M / 53M recent | MIT / Apache-2.0 / Apache-2.0 | All render to terminal strings. |
| `pest` | 2.9.7 (2026-11-24) | 107M recent | MIT OR Apache-2.0 | Untyped pairs; weak for round-tripping. |

Existing mappings:
- `firestore` has a `sql` feature (BigQuery dialect via `sqlparser` ^0.64) that translates to **Enterprise-edition pipelines**, not to `StructuredQuery`.
- `firestore-cli` 0.4.0 (`fsq`, same author) is a SQL REPL built on it.
- `firestore-structured-query` 0.30.0 is a builder only.
- I found nothing that lowers SQL text to a Standard-edition `StructuredQuery`.

**Pick: your own typed AST, with a `chumsky` 0.14.2 parser and a hand-written printer.** The AST is the round-trip contract. Emit diagnostics as span + message data and render them in the editor, not with a terminal renderer. Add `rowan` only if comments and whitespace must survive edits.

## 6. Local operations on loaded rows

| Need | Candidates | Pick |
|---|---|---|
| Fuzzy find | `nucleo-matcher` 0.3.1 (2024-02-20, MPL-2.0, 8.5M recent); `frizbee` 0.13.0 (2026-08-13, MIT); `fuzzy-matcher` 0.3.7 (2020, stale) | `nucleo-matcher`; `frizbee` if MPL is unwanted |
| Filter / sort / aggregate | `datafusion` 56.0.0 (2026-11-24); `polars` 0.55.2 (2026-08-06); `duckdb` | None: overkill for thousands of loaded rows; use plain Rust over typed values |
| Full-text | `tantivy` 0.27.0 (2026-10-17, MIT) | None: substring scan now, FTS5 if persisted |
| JSON path | `jsonpath-rust` 1.0.13 (2026-11-14); `serde_json_path` 0.7.2 (2025-02-03) | Neither on the core path: both operate on `serde_json::Value`; use your own field-path walker |
| Diff | `similar` 3.3.0 (2026-12-12, Apache-2.0); `json-patch` 6.0.0 (2026-12-13) | Structural diff over typed `Value`; `similar` for text views |
| Big numbers | `serde_json` 1.0.157 `arbitrary_precision`; `rust_decimal` 1.43.0; `bigdecimal` 0.4.11 | Keep `i64`/`f64` variants in your own enum; int64 as strings at the JSON boundary |
| Time | `jiff` 1.1.1 (2026-12-09); `time` 0.3.55 (2026-08-01); `chrono` 0.4.46 (2026-12-10) | `jiff`: 1.x and already a `firestore` dependency |
| Export | `csv` 1.4.0 (2025-10-17); `parquet`/`arrow` 60.2.0 (2026-11-21) | `csv` + NDJSON; Parquet behind a feature flag later |

## 7. Tauri 2 ecosystem

| Item | Latest (date) | Notes |
|---|---|---|
| `tauri` / `tauri-build` | 2.13.1 / 2.8.1 (2026-12-12) | 3.0.0-alpha.7 exists; stay on 2.x. Your CLI 2.10.1 trails the crate; whether that matters is unverified. |
| Plugins | updater 2.14.1, window-state 2.5.1, store 2.5.1, deep-link 2.6.3, opener 2.7.3, dialog 2.9.0, fs 2.8.0, single-instance 2.5.5, os 2.4.0, clipboard-manager 2.5.0, global-shortcut 2.4.1, log 2.10.2 | All Apache-2.0 OR MIT. window-state, dialog and fs declare MSRV 1.94. |
| `tauri-specta` / `specta` | 2.0.0-rc.30 (2026-12-09) / 2.0.0-rc.29 | Still release candidates with exact pins. Generates TypeScript, so little value with a Rust frontend. |
| `taurpc` | 0.9.0 (2026-12-21) | Also TypeScript-oriented; 2.9k recent. |
| `tauri-sys` | Not on crates.io; git only, v0.1.0, pushed 2026-11-07 | Tauri 2 API coverage unverified. |
| `tauri-wasm` | 0.2.0 (2025-04-07) | 303 recent; effectively dormant. |
| `leptos` | 0.8.23 (2026-10-31); 0.9.0-rc2 (2026-12-04) | A 0.9 migration is coming. |
| `trunk` | 0.22.3 (2026-12-21) | You have 0.21.14. |
| `codemirror` (Rust wrapper) | 0.2.0 (2024-08-31) | Dead. |

- **Typed IPC:** share a `protocol` crate of serde types between backend and WASM frontend, and write a small `wasm-bindgen` shim over `window.__TAURI_INTERNALS__.invoke`. That removes the need for specta and tauri-sys.
- **Streaming:** `tauri::ipc::Channel<T>` is the intended route for result pages. Calling it from WASM needs a JS callback shim, which is unverified here.
- **Editor:** CodeMirror 6 through a small bundled JS module and `wasm-bindgen` externs. I found no mature Rust-native DOM editor.

## 8. Data grid and accessible primitives

| Crate | Latest (date) | Signal | Notes |
|---|---|---|---|
| `leptos-struct-table` | 0.20.0 (2026-11-19) | 42k recent; Leptos ^0.8 | Derive-per-struct columns; a poor fit for schemaless documents. Virtualization unverified. |
| `leptos-use` | 0.20.0 (2026-10-20) | 572k recent; Leptos ^0.8 | Has scroll, element-size and resize-observer hooks; no virtual-list module in its feature list. |
| `thaw` | 0.4.8 (2025-08-03) | Requires Leptos ^0.7.7 | Not usable on 0.8. |
| `biji-ui` / `singlestage` | 0.5.0 (2026-04-08) / 0.4.1 (2026-01-09) | 201 / 1.5k recent; Leptos ^0.8 | Small kits; no grid. |
| `leptix_primitives`, `radix-leptos`, `leptos_virtual_scroller` | 0.2.3 / 0.9.0 / 0.1.1 | Under 200 recent each | Dormant. |

**Pick: hand-roll the grid and tree** with row and column windowing on `leptos-use` hooks, following the ARIA grid and treegrid patterns. Nothing published handles dynamic columns, typed cells and keyboard navigation together.

## 9. Testing and quality

| Tool | Latest (date) | Notes |
|---|---|---|
| `cargo-nextest` | 0.9.154 (2026-12-14) | Default runner. |
| `proptest` / `bolero` | 1.12.0 (2026-10-10) / 0.13.7 (2026-10-03) | `proptest` for parse/print and Value round-trips. |
| `insta` | 1.49.0 (2026-10-03) | Snapshots for lowered queries and diagnostics. |
| `cargo-deny` | 0.22.3 (2026-12-03) | Licence and advisory gate. |
| `cargo-mutants` | 27.1.0 (2026-06-02) | Run on the parser and value crates. |
| `wiremock` | 0.6.5 (2025-08-24) | HTTP only: useful for the OAuth token endpoint. |
| gRPC fakes | `tonic` 0.14.11 (2026-12-16) | In-process fake `Firestore` service plus the emulator. `hidane` 0.7.0 (a Java-free emulator) appeared in search; unevaluated. |
| `tauri-driver` | 2.2.0 (2026-11-28) | WebDriver e2e on Linux and Windows; macOS support unverified (historically absent). |
| `wasm-bindgen-test` | 0.3.80 (2026-10-30) | Frontend unit tests. |

## Recommended stack (pins as of today)

- **Firestore:** `firestore = "=0.69.0"` (no default features; `tls-webpki-roots`, `auth-default-crypto`, `admin`); `tonic` 0.14.11 and `prost` 0.14.6 come transitively via `gcloud-sdk` 0.34.2.
- **Auth and secrets:** `google-cloud-auth = "1.20.0"`, `oauth2 = "5.0.0"`, `keyring = "4.2.0"`.
- **Persistence:** `rusqlite = "0.43.0"` (`bundled`), `rusqlite_migration = "2.9.0"`.
- **Query:** `chumsky = "0.14.2"`; optionally `logos = "0.16.2"` and `rowan = "0.17.0"`.
- **Local ops:** `nucleo-matcher = "0.3.1"`, `similar = "3.3.0"`, `jiff = "1.1.1"`, `csv = "1.4.0"`, `serde_json = "1.0.157"`.
- **Shell:** `tauri = "2.13.1"`, `tauri-build = "2.8.1"`, plus the plugin versions in section 7.
- **Frontend:** `leptos = "0.8.23"` (csr), `leptos-use = "0.20.0"`, `wasm-bindgen = "0.2.130"`, `serde-wasm-bindgen = "0.6.5"`, CodeMirror 6 via JS.
- **Tooling:** `cargo-nextest` 0.9.154, `proptest` 1.12.0, `insta` 1.49.0, `cargo-deny` 0.22.3, `cargo-mutants` 27.1.0, `wiremock` 0.6.5, `tauri-driver` 2.2.0.

## Risks

- **No official data-plane crate.** `firestore` and `gcloud-sdk` are pre-1.0 and share one maintainer; pin exactly and isolate behind a trait.
- **TLS defaults.** `firestore` defaults bring in `native-tls`; the feature override in section 1 is required to avoid OpenSSL on Linux.
- **aws-lc-rs.** It is the default crypto provider in both the official crates and `gcloud-sdk`. `aws-lc-sys` 0.48.0 needs a C toolchain, and its compound licence (ISC, BSD-3-Clause, MIT-0, others) needs `cargo-deny` allow entries. Windows build requirements are unverified.
- **MPL-2.0.** `nucleo-matcher` is file-level copyleft and has had no release since 2024-02.
- **Version skew.** `rusqlite_migration` holds rusqlite at 0.43; `refinery` holds it at 0.40 or lower.
- **Stale but load-bearing.** `oauth2` 5.0.0 has had no release in 23 months.
- **Pre-1.0 UI stack.** Leptos 0.9 is at rc2; `leptos-use` and `chumsky` are also 0.x.
- **WASM bindings.** `tauri-sys` is unpublished and `tauri-wasm` is dormant, so the IPC shim is yours to own.
- **Enterprise-only SQL.** The `firestore` SQL feature targets pipelines; Standard-edition databases need your own lowering to `StructuredQuery`.
- **Keyring on Linux.** It needs a running Secret Service; plan a fallback or a clear error.
