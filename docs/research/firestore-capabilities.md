# Firestore capability map for a desktop admin client (as of 2026-12-22)

Surveyed 2026-12-22 from Google's documentation and the googleapis protos.

Everything below was opened on a primary source unless marked **unverified**. `cloud.google.com/firestore/...` now 301-redirects to `docs.cloud.google.com/...`. "Proto" means `github.com/googleapis/googleapis`, master branch.

## 1. API surfaces and limits

**RPCs in `google.firestore.v1.Firestore`** ([RPC reference](https://docs.cloud.google.com/firestore/docs/reference/rpc/google.firestore.v1), [firestore.proto](https://github.com/googleapis/googleapis/blob/master/google/firestore/v1/firestore.proto)):

- **Unary:** GetDocument, ListDocuments, CreateDocument, UpdateDocument, DeleteDocument, BeginTransaction, Commit, Rollback, PartitionQuery, ListCollectionIds, BatchWrite.
- **Server-streaming:** BatchGetDocuments, RunQuery, RunAggregationQuery, ExecutePipeline.
- **Bidirectional streaming:** Write, Listen.

Details that matter for a client:

- **Listen:** the reference says it is "only available via gRPC or WebChannel (not REST)". The proto has an HTTP binding (`documents:listen`), but plain REST cannot use it.
- **Write:** bidirectional streaming, so treat it as gRPC-only in practice. I did not find an explicit "not REST" statement for Write (unverified).
- **ListDocuments `show_missing`:** a document is missing "if it does not exist, but there are sub-documents nested underneath it". Requests with `show_missing` may not specify `where` or `order_by`.
- **ListCollectionIds:** POST on `…/documents:listCollectionIds` for top-level collections, or `…/documents/{doc path}:listCollectionIds` for subcollections.
- **BatchWrite:** not atomic and unordered. Each write succeeds or fails independently, and the same document cannot appear twice in one request.
- **Commit:** atomic and in order.
- **RunAggregationQuery:** one to five aggregations per query ([query.proto](https://github.com/googleapis/googleapis/blob/master/google/firestore/v1/query.proto)).

**Limits** ([Firebase quotas](https://firebase.google.com/docs/firestore/quotas), [Cloud quotas](https://docs.cloud.google.com/firestore/quotas)):

| Item | Value |
|---|---|
| Writes per Commit or transaction | No count limit since 2023-03-29 ([release notes](https://docs.cloud.google.com/firestore/docs/release-notes)) |
| API request size | 18 MiB |
| Transaction request size | 10 MiB on Standard, 18 MiB on Enterprise ([transactions](https://firebase.google.com/docs/firestore/manage-data/transactions)) |
| Field transforms per document per commit | 500 |
| Transaction time | 270 s, 60 s idle expiry; lock deadline 20 s |
| Document size | 1 MiB (1,048,576 bytes) on Standard; 16 MiB on Enterprise (raised 2026-12-14) |
| Field value size | Document size minus 89 bytes |
| Document name | 6 KiB |
| Field name, field path, collection ID, document ID | 1,500 bytes each |
| Map/array nesting depth | 20 |
| Subcollection depth | 100 |
| Index entries per document | 40,000 |
| Single index entry size | 7.5 KiB |
| Total index entry size per document | 8 MiB |
| Fields per composite index | 100 |
| Composite indexes per database | 200 without billing, 1,000 with billing |
| Indexed value truncation (Standard) | First 1,500 bytes |
| Query memory | 128 MiB |
| Default deadline | 60 s |

- BatchWrite count limit: none is documented in the proto or the quota pages. Whether the server still enforces one is **unverified**.

**Query limits on Standard** ([queries](https://firebase.google.com/docs/firestore/query-data/queries)):

- `in` and `array-contains-any`: up to 30 values each.
- `not-in`: up to 10 values. It cannot be combined with `in`, `array-contains-any`, `or` or `!=`.
- OR queries: at most 30 disjunctions in disjunctive normal form, fixed.
- `!=` and `not-in` exclude documents where the field is missing.
- Range or inequality filters on multiple fields: GA since 2024-07-29, at most 10 fields ([multiple range fields](https://firebase.google.com/docs/firestore/query-data/multiple-range-fields)).
- Enterprise pipelines are "generally not limited" in query shape ([pipeline overview](https://docs.cloud.google.com/firestore/native/docs/pipeline/overview)).

## 2. Query Explain

Sources: [query_profile.proto](https://github.com/googleapis/googleapis/blob/master/google/firestore/v1/query_profile.proto), [Query Explain guide](https://firebase.google.com/docs/firestore/query-explain), [REST runQuery](https://docs.cloud.google.com/firestore/docs/reference/rest/v1/projects.databases.documents/runQuery).

- **Where it exists:** `explain_options` is a field on RunQueryRequest and RunAggregationQueryRequest, in both gRPC and REST. `explainMetrics` arrives with the last response.
- **`analyze=false` (default):** plan only, no results, billed as one read.
- **`analyze=true`:** runs the query, returns the results plus stats, billed as a normal query with no extra charge.
- **`PlanSummary.indexes_used`:** a list of structs such as `{"query_scope":"Collection","properties":"(foo ASC, __name__ ASC)"}`.
- **`ExecutionStats`:**
  - `results_returned`
  - `execution_duration`
  - `read_operations`, described as "Total billable read operations"
  - `debug_stats`, a free-form struct with `indexes_entries_scanned`, `documents_scanned` and `billing_details{documents_billable, index_entries_billable, min_query_cost}`
- **Stability:** the guide says the format and some metrics may change and are outside the deprecation policy. Parse `debug_stats` defensively.
- **Not supported:** streaming (Listen) queries.
- **Pipelines:** ExecutePipeline returns a separate `ExplainStats` message on the last response.
- **Enterprise billing:** Enterprise bills in "tranches of bytes read and written", not documents ([editions overview](https://docs.cloud.google.com/firestore/native/docs/editions-overview)). Whether `read_operations` is meaningful there is **unverified**.
- **GA status:** release notes list Explain as Preview on 2024-03-27, and I found no GA entry (unverified).

## 3. Writes

Source: RPC reference and [write.proto](https://github.com/googleapis/googleapis/blob/master/google/firestore/v1/write.proto).

- **Write operation:** one of `update` (a Document), `delete` (a name) or `transform`.
- **`update_mask`:** only valid with `update`. With no mask, an existing document is overwritten in full.
- **`update_transforms[]`:** applied atomically after the update, in order.
- **`current_document` precondition:**
  - `exists: true|false`
  - `update_time`: the document must exist and have been last updated at exactly that time. This is the optimistic-concurrency token.
- **Field transforms:**
  - `set_to_server_value: REQUEST_TIME`
  - `increment`
  - `maximum`
  - `minimum`
  - `append_missing_elements` (arrayUnion)
  - `remove_all_from_array` (arrayRemove)
- **WriteResult:**
  - `update_time` is unset after a delete, and unchanged if the write was a no-op.
  - `transform_results[]` come back in transform order.
- **Ambiguous outcomes:** the [error codes page](https://docs.cloud.google.com/firestore/native/docs/understand-error-codes) covers only ABORTED (retry), DEADLINE_EXCEEDED and RESOURCE_EXHAUSTED (exponential backoff). It says nothing on whether a timed-out commit was applied. The following is my design inference, not a documented rule:
  - Treat DEADLINE_EXCEEDED, UNAVAILABLE and connection loss on Commit as "unknown".
  - Make writes safe to retry with `update_time` or `exists` preconditions.
  - Re-read the document before reporting success or failure.
  - A retried `increment` or a create without a precondition is not idempotent.

## 4. Editions

Sources: [editions overview](https://docs.cloud.google.com/firestore/native/docs/editions-overview), [data types](https://docs.cloud.google.com/firestore/native/docs/concepts/data-types), [pipeline overview](https://docs.cloud.google.com/firestore/native/docs/pipeline/overview), release notes.

| | Standard | Enterprise |
|---|---|---|
| APIs | Native or Datastore mode, not both | Native API, MongoDB-compatible API, or both (2026-12-14) |
| Indexes | Automatic on all fields; "All queries require covered indexes" | Optional: "You can perform queries with or without an index". Supports unique, dense and sparse indexes. |
| Query engine | Core operations | Pipeline operations with 180+ stages and operators; GA 2026-04-20 |
| Document size | 1 MiB | 16 MiB |
| String/bytes in queries | First 1,500 bytes | Full value |
| Billing | Documents read and written | Byte tranches |

- **Pipelines:** "don't have realtime and offline capabilities". They do not yet use `array-contains` or vector indexes.
- **Enterprise-only types:** 32-bit integer, Decimal128, ObjectId, BSON timestamp, bytes with subtype, regular expression, min key, max key.
- **Wire form of the Enterprise types:** current `document.proto` has no dedicated fields for them. It only adds `field_reference_value`, `variable_reference_value`, `function_value` and `pipeline_value`, which are "not allowed … when writing documents". How these types appear in v1 `Value` is **unverified**. Expect reserved-key maps and test against a real database.
- **MongoDB-compatible API:** Enterprise only, uses standard MongoDB drivers ([overview](https://docs.cloud.google.com/firestore/mongodb-compatibility/docs/overview)). Connection and auth details were not verified.
- **Detecting the edition:** read `Database.databaseEdition` (`STANDARD` or `ENTERPRISE`, immutable). Also read `firestoreDataAccessMode`, `mongodbCompatibleDataAccessMode` and `realtimeUpdatesMode` ([Database resource](https://docs.cloud.google.com/firestore/docs/reference/rest/v1/projects.databases)).

## 5. Admin API and IAM

Sources: [firestore_admin.proto](https://github.com/googleapis/googleapis/blob/master/google/firestore/admin/v1/firestore_admin.proto), [index.proto](https://github.com/googleapis/googleapis/blob/master/google/firestore/admin/v1/index.proto), [IAM page](https://docs.cloud.google.com/firestore/docs/security/iam).

- **Database fields:**
  - `type`: `FIRESTORE_NATIVE` or `DATASTORE_MODE`
  - `locationId`
  - `concurrencyMode`
  - `pointInTimeRecoveryEnablement`
  - `versionRetentionPeriod`
  - `earliestVersionTime`
  - `deleteProtectionState`
  - `databaseEdition`
  - `cmekConfig`
  - `freeTier`
  - `etag`
- **Database methods:** list, get, create, patch, delete, exportDocuments, importDocuments, bulkDeleteDocuments, restore, clone.
- **Database count:** at most 100 per project ([manage databases](https://docs.cloud.google.com/firestore/native/docs/manage-databases)).
- **Indexes:**
  - Methods: Create (long-running operation), List, Get, Delete.
  - Location: under `collectionGroups/{id}/indexes`.
  - `state`: `CREATING`, `READY` or `NEEDS_REPAIR`.
  - `queryScope`: `COLLECTION`, `COLLECTION_GROUP` or `COLLECTION_RECURSIVE`.
  - `apiScope`: `ANY_API`, `DATASTORE_MODE_API` or `MONGODB_COMPATIBLE_API`.
  - `density`: `SPARSE_ALL`, `SPARSE_ANY` or `DENSE` (the Enterprise default).
  - Other fields: `unique`, `shard_count`.
- **Fields** ([Field resource](https://docs.cloud.google.com/firestore/docs/reference/rest/v1/projects.databases.collectionGroups.fields)):
  - Methods: Get, List, Update.
  - `indexConfig{indexes, usesAncestorConfig, ancestorField, reverting}`.
  - `ttlConfig.state`: `CREATING`, `ACTIVE` or `NEEDS_REPAIR`.
  - Database defaults live at `collectionGroups/__default__/fields/*`.
  - List only supports the filters `indexConfig.usesAncestorConfig:false` or `ttlConfig:*`.
- **Backups** ([backups](https://docs.cloud.google.com/firestore/native/docs/backups)):
  - Path is `projects/*/locations/*/backups/*`.
  - At most one daily and one weekly schedule per database; retention up to 14 weeks.
  - Restore always creates a new database.
  - TTL policies and Security Rules are not in the backup.
- **Bulk delete:** Preview announced 2024-11-06. The guide page returned 404, so GA status is **unverified**.

**Permissions:**

| Operation | Permission |
|---|---|
| GetDocument | `datastore.entities.get` |
| ListDocuments, RunQuery | `datastore.entities.get` + `datastore.entities.list` |
| ListCollectionIds | `datastore.entities.list` |
| Commit (update) | `datastore.entities.create` / `datastore.entities.update` |
| Commit (delete) | `datastore.entities.delete` |
| databases.list | `datastore.databases.list` |
| databases.get | `datastore.databases.getMetadata` |
| indexes.list / create | `datastore.schemas.list` / `datastore.schemas.create` |
| Export / import / bulk delete | `datastore.databases.export` / `.import` / `.bulkDelete` |
| Backups | `datastore.backups.get` / `.list` / `.delete` / `.restoreDatabase` |

The index delete and field update permissions were not confirmed line by line (unverified).

**Roles:** `roles/datastore.viewer`, `.user`, `.owner`, `.indexAdmin`, `.importExportAdmin`, `.bulkAdmin`, `.backupsViewer`, `.backupsAdmin`, `.backupSchedulesViewer`, `.backupSchedulesAdmin`, `.restoreAdmin`, `.cloneAdmin`, `.statisticsViewer`, `.keyVisualizerViewer`.

## 6. Discovery and access

- **Listing projects:** `GET cloudresourcemanager.googleapis.com/v3/projects:search` returns the projects where the caller has `resourcemanager.projects.get`. Results are eventually consistent and unordered. Scopes: `cloud-platform` or `cloud-platform.read-only` ([projects.search](https://docs.cloud.google.com/resource-manager/reference/rest/v3/projects/search)).
- **Checking permissions:** `POST v3/projects/{id}:testIamPermissions` with a `permissions[]` list. Wildcards are not allowed, so every `datastore.*` name must be listed ([testIamPermissions](https://docs.cloud.google.com/resource-manager/reference/rest/v3/projects/testIamPermissions)).
- **Not on that page (unverified):** that the response is the held subset, and any maximum list size.
- **Scope consequence:** the `datastore` scope alone cannot call Resource Manager.
- **IAM conditions:** database-level conditions exist, and "the console does not allow or deny access to databases based on IAM conditions". Whether a project-level test reflects per-database conditional access is **unverified**; probing per database is safer.

## 7. Auth

**(a) OAuth installed app** ([native-app guide](https://developers.google.com/identity/protocols/oauth2/native-app), [OAuth overview](https://developers.google.com/identity/protocols/oauth2)):

- Redirect to loopback `http://127.0.0.1:port` or `http://[::1]:port`, through the system browser.
- Out-of-band copy/paste and custom URI schemes are no longer supported. Embedded webviews are disallowed.
- "Always use PKCE" with S256.
- Desktop clients are "public clients and cannot keep secrets confidential". `client_secret` is listed as optional in the token exchange.
- Firestore accepts the `…/auth/datastore` or `…/auth/cloud-platform` scope ([scopes list](https://developers.google.com/identity/protocols/oauth2/scopes)).
- Whether those scopes are classed "sensitive" is **unverified**: the scopes list carries no marker. Check the consent-screen configuration in the Cloud console.
- Verification exemptions: Internal user type, testing mode, and personal use ([verification](https://developers.google.com/identity/protocols/oauth2/production-readiness/sensitive-scope-verification)).
- Refresh tokens stop working when:
  - the app is External and in Testing status (7 days);
  - the token is unused for 6 months;
  - more than 100 tokens exist per account per client;
  - an admin's Cloud session control expires, which returns `invalid_grant`.

**(b) Application Default Credentials** ([ADC](https://docs.cloud.google.com/docs/authentication/application-default-credentials)):

- Search order: `GOOGLE_APPLICATION_CREDENTIALS`, then the gcloud file, then the metadata server.
- File location: `$HOME/.config/gcloud/application_default_credentials.json` on Linux and macOS, `%APPDATA%\gcloud\application_default_credentials.json` on Windows.
- The JSON `type` values (`authorized_user`, `service_account`, `impersonated_service_account`, `external_account`) and the quota-project field were not on the page (unverified, though well known).

**(c) Service account key:** supported through `GOOGLE_APPLICATION_CREDENTIALS`. The ADC page calls keys a security risk.

**(d) Impersonation** ([impersonation](https://docs.cloud.google.com/docs/authentication/use-service-account-impersonation)):

- Needs `roles/iam.serviceAccountTokenCreator` (`iam.serviceAccounts.getAccessToken`) and the IAM Credentials API enabled.
- `gcloud auth application-default login --impersonate-service-account` writes an ADC file that not all auth libraries support.
- Token lifetime figures are unverified.

**(e) Emulator** ([Cloud emulator page](https://docs.cloud.google.com/firestore/native/docs/emulator), [Firebase emulator page](https://firebase.google.com/docs/emulator-suite/connect_firestore)):

- `FIRESTORE_EMULATOR_HOST=127.0.0.1:8080`, with no scheme.
- `gcloud emulators firestore start --edition=standard|enterprise`.
- Storage is in memory only.
- Composite indexes are not tracked: it "will instead execute any valid query".
- Limits and transaction semantics are not fully enforced.
- Named databases are created on demand.
- Clear data with `DELETE /emulator/v1/projects/{p}/databases/(default)/documents`.
- `Authorization: Bearer owner`: **unverified** on a primary source for Firestore. The Firebase docs state the "owner" admin token only for the Realtime Database emulator.
- Explain, Admin API, PITR and ListCollectionIds support in the emulator: **unverified**. Probe at runtime.

## 8. PITR, database paths, audit logs

- **`read_time`** ([PITR](https://docs.cloud.google.com/firestore/native/docs/pitr)):
  - Any microsecond timestamp within the past hour works without PITR.
  - With PITR enabled, whole-minute timestamps up to 7 days back work.
  - A non-minute timestamp returns "read_time is too old".
  - Never read earlier than `earliestVersionTime`. Right after PITR is enabled, the window does not yet reach back 7 days.
  - Stale reads are billed as reads.
- **Paths:**
  - Database: `projects/{p}/databases/{db}`.
  - Document: `projects/{p}/databases/{db}/documents/{path}`.
  - The default database is literally `(default)`.
  - Database IDs are 4–63 characters, lowercase letters, digits and hyphens, starting with a letter.
  - The gRPC routing header requirement is unverified.
- **Audit logs** ([Firestore audit logging](https://docs.cloud.google.com/firestore/native/docs/audit-logging), [Cloud Audit Logs](https://docs.cloud.google.com/logging/docs/audit)):
  - Admin Activity logs are always written. They cover database and index create/delete, export, import and restore.
  - Data Access logs are "disabled by default". They cover GetDocument, RunQuery, Listen, Commit, Write, BatchWrite and admin reads.
  - Enable them on `datastore.googleapis.com`. Entries appear under `firestore.googleapis.com`.
  - "Individual writes from import, bulk delete operations and TTL are not audit logged."
  - Listen logs per target (add, periodic counts, remove). Resumed streams omit the first entry.
  - `principalEmail` is sometimes redacted.
  - Whether document contents are logged is not stated.
  - An Activity screen can only show what Cloud Logging holds, and only if Data Access logging was turned on.

## 9. Value types on Standard

Sources: [REST Value](https://docs.cloud.google.com/firestore/docs/reference/rest/v1/Value), [document.proto](https://github.com/googleapis/googleapis/blob/master/google/firestore/v1/document.proto), [data types](https://docs.cloud.google.com/firestore/native/docs/concepts/data-types).

| Type | Wire form |
|---|---|
| `nullValue` | `null` |
| `booleanValue` | boolean |
| `integerValue` | int64, sent as a **JSON string** |
| `doubleValue` | number; includes NaN and ±Infinity |
| `timestampValue` | RFC 3339; microsecond precision, extra digits rounded down |
| `stringValue` | UTF-8, up to 1 MiB − 89 bytes |
| `bytesValue` | base64 in JSON, up to 1 MiB − 89 bytes |
| `referenceValue` | full `projects/…/databases/…/documents/…` string |
| `geoPointValue` | LatLng |
| `arrayValue` | cannot directly contain another array; array → map → array is allowed |
| `mapValue` | keys non-empty, at most 1,500 bytes; names matching `__.*__` are reserved |
| Vector | no proto field (see below) |

- **Vector:** per the Node server SDK source ([map-type.ts](https://github.com/googleapis/nodejs-firestore/blob/main/dev/src/map-type.ts)), it is a `mapValue` with `__type__: "__vector__"` and `value: arrayValue` of doubles. Maximum 2,048 dimensions. I found no docs page that describes this wire form.
- **Mixed-type order (Standard):** null < boolean < numbers (integers and doubles interleaved; NaN sorts below −Infinity) < timestamp < string < bytes < reference < geo point < array < vector < map.
- **Enterprise additions to the order:** min key, ObjectId, regular expression, max key.
- **Maps** compare by sorted keys, then values. **Arrays** compare element by element, with a shorter prefix first.
- **orderBy:** "An `orderBy()` clause also filters for existence of the given field" ([order and limit](https://firebase.google.com/docs/firestore/query-data/order-limit-data)).

## Gotchas for a client author

1. `orderBy`, `!=` and `not-in` silently drop documents that lack the field. A sorted grid is not the whole collection.
2. ListDocuments with `showMissing` is the only way to see phantom parent documents, and it forbids filters and ordering.
3. Listen is not available over plain REST. Realtime needs gRPC, and Enterprise databases can have realtime updates disabled (`realtimeUpdatesMode`).
4. The 500-writes limit is gone. The real ceilings are request and transaction size (10 or 18 MiB) and 500 transforms per document.
5. Explain without analyze costs one read. Analyze costs the full query. `debug_stats` is unstable. Billed reads on Enterprise are byte-based.
6. `integerValue` is a JSON string. Timestamps truncate to microseconds, so compare `updateTime` tokens exactly as returned.
7. Vectors look like ordinary maps unless the client special-cases `__type__`.
8. The edition changes the rules: 16 MiB documents, optional indexes, extra types, and a second MongoDB data plane on the same database. Branch on `databaseEdition` early.
9. The emulator runs queries that production would reject for a missing index, and does not enforce limits.
10. The `datastore` scope cannot list projects or test permissions. Those need `cloud-platform` or `cloud-platform.read-only`.
11. Data Access audit logs are off by default. Import, bulk-delete and TTL writes are never logged individually.
12. PITR reads older than one hour must be on whole minutes and no earlier than `earliestVersionTime`.
