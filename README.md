# Emberfield · Firestore Studio

[![ci](https://github.com/copyleftdev/emberfield-studio/actions/workflows/ci.yml/badge.svg)](https://github.com/copyleftdev/emberfield-studio/actions/workflows/ci.yml)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/copyleftdev/emberfield-studio/badge)](https://scorecard.dev/viewer/?uri=github.com/copyleftdev/emberfield-studio)
[![licence: MIT or Apache-2.0](https://img.shields.io/badge/licence-MIT%20or%20Apache--2.0-blue)](#licence)

**[Website and downloads](https://copyleftdev.github.io/emberfield-studio/)**

![Emberfield: browsing a collection, opening a document, then typing a SQL query that fills the builder and runs](docs/media/emberfield.gif)

A desktop workbench for Cloud Firestore, written in Rust: a Tauri 2 app for Windows, macOS and Linux
with a Leptos interface compiled to WebAssembly. The name and brand are provisional and nothing here
is affiliated with Google.

- `PLAN.md`: decisions, what has been proven, the milestones and their gates.
- `design-specs/`: the UX specification and the brand kit.
- `site/`: the website, published to GitHub Pages; `dev/hero-video/` draws its background film.
- `docs/research/`: the Firestore capability survey and the crate survey behind the stack.

## Run it

```
make emulator        # terminal 1: a local Firestore emulator on 127.0.0.1:8686
make seed            # terminal 2: demo data
make desktop         # the app; it finds the emulator by itself
```

`make web` serves the same interface in a browser for development. `make check` runs the formatter,
the lint wall and every test; `make desktop-check` drives the real app through WebDriver.
`make bundle` builds installers for the platform it runs on.

`make check` wants two emulators: the one above, and `make enterprise-emulator`, an Enterprise
edition emulator on 127.0.0.1:8696 that the pipeline tests run against (`make seed` fills both).
`make pipediff` compares pipeline answers with core answers on the sample data.

Needs: Rust 1.99 with the `wasm32-unknown-unknown` target, `trunk`, `cargo-tauri`, Node and Java 25
for the emulator (the Firebase CLI is pinned in `dev/emulator` and installed there by `make
emulator`), and on Linux the WebKitGTK 4.1 development packages.

`make web-fake` does the same with a local stand-in for Google, so accounts and discovery can be
worked on with no Google account. With real gcloud credentials on the machine
(`gcloud auth application-default login`), `make desktop` lists your projects and databases.

## What works today

- **Connect** to a local emulator (found by itself), or to Google Cloud with gcloud credentials or
  a service account key. Projects, databases and collections are listed for you. Google
  connections are read-only; each carries the label you gave it.
- **Explore** a collection in its own tab: add server filters, sort by clicking a header, search
  within the loaded rows, tick rows and copy their IDs. Filters and sort are a draft until you run
  them.
- **Query** in SQL in Query Studio:
  `SELECT * FROM orders WHERE status = 'paid' ORDER BY total DESC LIMIT 20`, subcollections,
  collection groups, `COUNT`/`SUM`/`AVG`. The editor completes collection and field names and
  underlines what Firestore cannot run, before anything is sent.
- **Run as a pipeline** on an Enterprise edition database: the same query through the
  database's pipeline interface, which needs no index. The answer is built to be the one the
  core query gives; `make pipediff` checks that on thousands of queries.
- **Edit** a document as a draft (emulator connections only, for now): change, add or remove
  values at any depth and of any type, with undo; review exactly which paths will be written;
  commit. Drafts are kept on your computer until committed or discarded. If someone else changed
  the document meanwhile, nothing is written and you see both versions side by side.
- **Delete** a document after typing its ID, with Undo for the rest of the session.
- **Page** through a collection or query, 50 at a time.
- **Bulk edit or delete** the rows you tick: a dry run re-reads each one and shows what would
  happen, you confirm by typing, and each document reports its own outcome. A bulk edit can be
  reverted.
- **Query builder**: build a query in boxes or write it as SQL; they are the same query. Export
  it as Firebase JavaScript SDK code.
- **Activity**: what this app wrote in the session, with before and after values.
- **Saved queries**, kept on this computer per database, and a read-only list of the database's
  **composite indexes**.
- **Read** results in a typed grid and inspector that keep missing, null, empty and zero apart, with
  the server's own read count for each run when it reports one.

## What is not here yet

Writes to Google Cloud databases (they are read-only until that is switched on),
the Enterprise edition's extra value types and a pipeline language of its own (an Enterprise
database can run a Query Studio query as a pipeline, which is proven on the emulator only),
Jev assistance (two tested uses did not beat a plain rule, so
nothing calls it), and signed installers. CI builds the app and runs the
tests on Windows, macOS and Linux; nobody has yet opened the app on Windows or macOS. `PLAN.md` says, for every
feature, what was proven and how, and what was not.

## Layout

| Crate | What it is |
|---|---|
| `ef-value` | Typed Firestore values, field paths, Firestore's ordering, the wire JSON form |
| `ef-query` | SQL text parsed and checked into a typed query, and printed back |
| `ef-core` | Pure rules: cell text, drafts and their writes, bulk verdicts, the builder form, SDK export, index definitions |
| `ef-gcp` | The only crate that talks to Google: gRPC through Google's generated clients, credentials, discovery, indexes |
| `ef-store` | Local settings in one SQLite file |
| `ef-api` | The request and response vocabulary shared by the interface and the shells |
| `ef-service` | Answers those requests: owns the connection and the store |
| `ef-ui` | The interface: Leptos compiled to WebAssembly |
| `ef-desktop` | The Tauri app |
| `ef-web` | A loopback-only browser shell for development |
| `ef-fake` | A gRPC stand-in for Google's discovery services, for tests and `make web-fake` |
| `ef-seed` | The sample database: a made-up company of about 142,000 documents, generated the same on every run |

## Sample database

    make sample-emulator     # an emulator whose project is demo-ember-supply
    make sample              # fill it: about 142,000 documents in a few seconds

`docs/sample-data.md` lists every collection, the queries whose answers are known, and each
edge case. It goes to local emulators only.

`dev/` holds the emulator setup, the seed data, the editor bundle's source and the desktop check.
The look and behaviour follow a separate design prototype; `design-specs/` holds the UX
specification and brand kit.

The lint wall (`Cargo.toml`, `clippy.toml`) holds the code to the Power of Ten and TigerStyle: no
recursion, no `unwrap` outside tests, functions of at most 70 lines, bounded loops.

## Query language

Query Studio reads one `SELECT` per query; the same summary is in the app under "SQL reference".

```text
SELECT * | field, a.b, `odd name` | COUNT(*), SUM(f), AVG(f)
FROM orders | `orders/ord_1/items` | COLLECTION_GROUP(items)
[WHERE filter] [ORDER BY field [ASC|DESC], ...] [LIMIT n] [OFFSET n]
```

Filters: `=`, `!=`, `<`, `<=`, `>`, `>=`, `IN (..)`, `NOT IN (..)`, `BETWEEN a AND b`, `IS NULL`,
`IS NOT NULL`, `= NAN`, `ARRAY_CONTAINS(tags, 'new')`, `ARRAY_CONTAINS_ANY(tags, ['new', 'sale'])`,
joined with `AND`, `OR` and parentheses. Values: numbers, quoted strings, `TRUE`, `NULL`,
`TIMESTAMP '2026-01-01T00:00:00Z'`, `REF('orders/ord_1')`, `GEOPOINT(lat, lng)`, `X'00ff'`, `[1, 2]`.

## Trust

- **Reporting a problem:** `SECURITY.md`.
- **Dependencies:** `cargo deny check` runs in CI before anything is built: no crate with a known
  vulnerability, only the licences listed in `deny.toml`, only crates.io. Dependabot proposes
  updates weekly.
- **The workflow:** every action is pinned by commit, and the token it runs with can only read
  unless a job says otherwise.
- **Releases:** from 0.1.2 on, each one carries `SHA256SUMS`, a bill of materials (`.cdx.json`,
  CycloneDX) and a signed build provenance statement for every installer, which shows it was
  built by this repository's workflow from the tagged commit:
  `gh attestation verify <file> --repo copyleftdev/emberfield-studio`.
- **Analysis:** CodeQL over the Rust code and the workflows, OpenSSF Scorecard weekly, and three
  fuzz targets (`fuzz/`) run weekly: the SQL parser, the Firestore wire JSON and the editor's
  value boxes.
- **Not yet:** the installers are not signed with an Apple or Microsoft certificate.

## Licence

Licensed under either of the Apache License, Version 2.0 (`LICENSE-APACHE`) or the MIT licence
(`LICENSE-MIT`), at your option.
