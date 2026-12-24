//! A live check of sign-in and discovery with a real gcloud login or service account key. It prints counts and
//! settings only: no project name, no collection name, no document is printed or read.
//!
//!     cargo run -p ef-gcp --example discover -- <credential file> [project to look inside]

#![allow(
    clippy::print_stdout,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::disallowed_methods,
    clippy::too_many_lines,
    reason = "a development probe"
)]

use ef_gcp::{Clock, Credential, DatabaseMode, Endpoints, Google, Target};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut args = std::env::args().skip(1);
    let file = args.next().expect("a credential file");
    let fallback = args.next();
    let text = std::fs::read_to_string(file).unwrap();
    let credential = Credential::from_json(&text).unwrap();
    // A service account's own project is used when no project is named.
    let fallback = fallback.or_else(|| credential.home_project().map(str::to_owned));
    println!(
        "credential: service account {}, own quota project {}",
        matches!(credential, Credential::ServiceAccount(_)),
        credential.quota_project().is_some()
    );
    let google = Google::new(
        Endpoints::default(),
        credential,
        Clock(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs())
        }),
    )
    .unwrap();
    match google.projects().await {
        Ok(found) => println!(
            "projects: {} (partial: {})",
            found.projects.len(),
            found.partial
        ),
        Err(error) => println!("projects: FAILED {error}"),
    }
    if std::env::var_os("EF_SCAN").is_some() {
        scan(&google).await;
    }
    let Some(project) = fallback else { return };
    // Permission names are Google's, the same for everyone: printing which are held names
    // nothing of the project's.
    match google.access(&project).await {
        Ok(held) => println!(
            "permissions held in that project: {} of {} ({})",
            held.len(),
            ef_gcp::PERMISSIONS.len(),
            held.join(", ")
        ),
        Err(error) => println!("permissions: FAILED {error}"),
    }
    let databases = match google.databases(&project).await {
        Ok(databases) => databases,
        Err(error) => return println!("databases: FAILED {error}"),
    };
    println!("databases in that project: {}", databases.len());
    for (index, database) in databases.iter().enumerate() {
        println!(
            "  #{index}: default {}, {:?}, {:?}, {}",
            database.id == "(default)",
            database.mode,
            database.edition,
            database.location
        );
        if database.mode != DatabaseMode::Native {
            continue;
        }
        let target = Target {
            project: project.clone(),
            database: database.id.clone(),
        };
        match google.indexes(&target).await {
            Ok(found) => {
                println!(
                    "     composite indexes: {} (partial: {}), states and modes all named: {}",
                    found.indexes.len(),
                    found.partial,
                    found.indexes.iter().all(|index| !index.state.is_empty()
                        && index.fields.iter().all(|field| !field.mode.is_empty()))
                );
                index_shapes(&found.indexes);
            }
            Err(ef_gcp::Error::Status { failure, .. }) => {
                println!("     indexes: refused ({failure:?})")
            }
            Err(_) => println!("     indexes: FAILED"),
        }
        match google.connect(target).await {
            Ok(mut client) => match client.list_collection_ids(None, None).await {
                Ok(page) => {
                    println!(
                        "     root collections on the first page: {} (more: {})",
                        page.ids.len(),
                        page.next_page_token.is_some()
                    );
                    // Whether the server reports what a run cost: a count of at most one
                    // document of the first collection. Only the cost report is printed.
                    if let Some(first) = page.ids.first() {
                        let sql = format!("SELECT COUNT(*) FROM `{first}` LIMIT 1");
                        match ef_query::parse(&sql) {
                            Ok(query) => match client.run(&query, 1).await {
                                Ok(run) => println!(
                                    "     cost report for a count of at most one document: {:?}",
                                    run.stats.map(|s| (
                                        s.read_operations,
                                        s.results_returned,
                                        s.execution_micros.is_some(),
                                        s.indexes_used.len()
                                    ))
                                ),
                                Err(error) => println!("     count: FAILED {error}"),
                            },
                            Err(_) => println!(
                                "     count: the first collection's name needs quoting this probe does not do"
                            ),
                        }
                    }
                }
                Err(error) => println!("     collections: FAILED {error}"),
            },
            Err(error) => println!("     connect: FAILED {error}"),
        }
    }
}

/// Ask every visible project for its databases and print how the answers fall out. Counts only.
async fn scan(google: &Google) {
    let Ok(found) = google.projects().await else {
        return;
    };
    let (mut with, mut databases, mut empty, mut refused, mut failed) = (0, 0, 0, 0, 0);
    for project in &found.projects {
        match google.databases(&project.id).await {
            Ok(list) if list.is_empty() => empty += 1,
            Ok(list) => {
                with += 1;
                databases += list.len();
            }
            Err(ef_gcp::Error::Status { .. }) => refused += 1,
            Err(_) => failed += 1,
        }
    }
    println!(
        "scan: {with} projects with Firestore ({databases} databases), {empty} with none, {refused} refused, {failed} failed"
    );
}

/// What the Indexes page would draw, as counts: Google's own words for scope, state and mode,
/// and how many indexes have each. No collection and no field is named.
fn index_shapes(indexes: &[ef_gcp::Index]) {
    use std::collections::BTreeMap;
    let mut scopes: BTreeMap<&str, usize> = BTreeMap::new();
    let mut states: BTreeMap<&str, usize> = BTreeMap::new();
    let mut modes: BTreeMap<&str, usize> = BTreeMap::new();
    let mut widths: BTreeMap<usize, usize> = BTreeMap::new();
    let mut collections = std::collections::BTreeSet::new();
    for index in indexes {
        *scopes.entry(&index.scope).or_default() += 1;
        *states.entry(&index.state).or_default() += 1;
        *widths.entry(index.fields.len()).or_default() += 1;
        let _new = collections.insert(&index.collection);
        for field in &index.fields {
            *modes.entry(&field.mode).or_default() += 1;
        }
    }
    let nameless = indexes.iter().filter(|i| i.collection.is_empty()).count();
    let empty_paths = indexes
        .iter()
        .flat_map(|i| &i.fields)
        .filter(|f| f.path.is_empty())
        .count();
    let vectors = indexes
        .iter()
        .flat_map(|i| &i.fields)
        .filter(|f| f.dimension.is_some())
        .count();
    println!("       scopes {scopes:?}");
    println!("       states {states:?}");
    println!("       field modes {modes:?}");
    println!("       fields per index (count of indexes) {widths:?}");
    println!(
        "       distinct collections {}, indexes with no collection {nameless}, fields with no path {empty_paths}, vector fields {vectors}",
        collections.len()
    );
}
