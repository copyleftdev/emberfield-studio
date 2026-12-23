//! Write the sample database to a Firestore emulator.
//!
//!     ef-seed [--host 127.0.0.1:8686] [--project demo-ember-supply] [--scale full|small]
//!     ef-seed --catalogue [--scale full|small]
//!
//! It writes to emulators only: the host must be this machine and the project must be named
//! `demo-…`, which Firebase keeps local. Documents are replaced, so a second run changes
//! nothing; documents the generator no longer makes are not removed (restart the emulator).

#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::disallowed_methods,
    reason = "a development tool: it reads its arguments and the clock, and reports on the terminal"
)]

use ef_gcp::{Client, MAX_BATCH, Target};
use ef_seed::{Ctx, Doc, PROJECT, Scale, catalogue, families};
use ef_value::{Fields, Value};
use std::process::ExitCode;

/// The most bytes of documents sent in one batch. A bound, well under the 10 MiB Firestore
/// takes in one request [P], so one batch holds a few of the largest documents.
const MAX_BATCH_BYTES: usize = 3_000_000;

#[derive(Debug)]
struct Args {
    host: String,
    project: String,
    scale: Scale,
    catalogue: bool,
}

fn args() -> Result<Args, String> {
    let mut out = Args {
        host: "127.0.0.1:8686".to_owned(),
        project: PROJECT.to_owned(),
        scale: Scale::FULL,
        catalogue: false,
    };
    let mut given = std::env::args().skip(1);
    while let Some(flag) = given.next() {
        let mut value = || given.next().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--host" => out.host = value()?,
            "--project" => out.project = value()?,
            "--scale" => {
                out.scale = match value()?.as_str() {
                    "full" => Scale::FULL,
                    "small" => Scale::SMALL,
                    other => return Err(format!("unknown scale {other}; use full or small")),
                }
            }
            "--catalogue" => out.catalogue = true,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let local = ["127.0.0.1:", "localhost:", "[::1]:"];
    if !local.iter().any(|start| out.host.starts_with(start)) {
        return Err(format!(
            "{} is not this machine; sample data goes to a local emulator only",
            out.host
        ));
    }
    if !out.project.starts_with("demo-") {
        return Err(format!(
            "the project must be named demo-…, which Firebase keeps local; got {}",
            out.project
        ));
    }
    Ok(out)
}

/// About how many bytes a document takes on the wire. Walks with a stack: no recursion.
fn weight(doc: &Doc) -> usize {
    let mut total = doc.path.len();
    let mut stack: Vec<&Value> = Vec::new();
    for (name, value) in &doc.fields {
        total += name.len() + 8;
        stack.push(value);
    }
    while let Some(value) = stack.pop() {
        total += match value {
            Value::String(text) | Value::Reference(text) => text.len(),
            Value::Bytes(bytes) => bytes.len(),
            Value::Vector(numbers) => numbers.len() * 11,
            Value::Array(items) => {
                stack.extend(items);
                items.len() * 2
            }
            Value::Map(fields) => {
                for (name, value) in fields {
                    total += name.len() + 8;
                    stack.push(value);
                }
                0
            }
            _ => 16,
        };
    }
    total
}

async fn write(client: &mut Client, docs: Vec<Doc>) -> Result<(), String> {
    let mut batch: Vec<(String, Fields)> = Vec::new();
    let mut bytes = 0;
    for doc in docs {
        let size = weight(&doc);
        if !batch.is_empty() && (batch.len() == MAX_BATCH || bytes + size > MAX_BATCH_BYTES) {
            client
                .put_documents(&batch)
                .await
                .map_err(|e| e.to_string())?;
            batch.clear();
            bytes = 0;
        }
        bytes += size;
        batch.push((doc.path, doc.fields));
    }
    if !batch.is_empty() {
        client
            .put_documents(&batch)
            .await
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

async fn seed(args: &Args) -> Result<usize, String> {
    let target = Target {
        project: args.project.clone(),
        database: "(default)".to_owned(),
    };
    let mut client = Client::emulator(&args.host, target)
        .await
        .map_err(|e| format!("no emulator answered at {}: {e}", args.host))?;
    let ctx = Ctx::new(args.scale, &args.project);
    let mut total = 0;
    for family in families() {
        let started = std::time::Instant::now();
        let docs = (family.build)(&ctx);
        let count = docs.len();
        write(&mut client, docs)
            .await
            .map_err(|e| format!("{}: {e}", family.name))?;
        total += count;
        println!(
            "{:>24}  {count:>6} documents  {:>6} ms",
            family.name,
            started.elapsed().as_millis()
        );
    }
    Ok(total)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let args = match args() {
        Ok(args) => args,
        Err(why) => {
            eprintln!("ef-seed: {why}");
            return ExitCode::from(2);
        }
    };
    if args.catalogue {
        print!("{}", catalogue(args.scale));
        return ExitCode::SUCCESS;
    }
    match seed(&args).await {
        Ok(total) => {
            println!(
                "seeded {total} documents into {} on {}",
                args.project, args.host
            );
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("ef-seed: {why}");
            ExitCode::FAILURE
        }
    }
}
