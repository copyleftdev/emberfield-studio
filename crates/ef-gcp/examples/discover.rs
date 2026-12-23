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
    let Some(project) = fallback else { return };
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
