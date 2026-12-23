//! Development shell: serves the UI bundle and answers `POST /api` with the same service the
//! desktop app uses, so the interface can be driven by a browser and by browser tests.
//!
//! It listens on loopback only. `/api` needs the per-launch token, which is handed to the page in
//! the URL fragment and so is never sent anywhere by the browser itself, and a `Host` header that
//! names this listener, which stops another site reaching it through DNS rebinding.
//!
//! Usage: `ef-web --ui <dist dir> [--port <n>] [--fake-google <emulator host:port>]`.
//! With `--fake-google` the Google side is a local stand-in (see `fake`), so accounts and discovery
//! can be worked on with no Google account.

#![forbid(unsafe_code)]

mod fake;

use axum::Router;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::routing::post;
use ef_service::{Env, Service};
use ef_store::Store;
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use std::sync::Arc;
use tower_http::services::ServeDir;

struct Shared {
    service: Service,
    token: String,
    host: String,
}

async fn api(
    State(shared): State<Arc<Shared>>,
    headers: HeaderMap,
    body: String,
) -> (StatusCode, String) {
    let header_is = |name: &str, want: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|got| got == want)
    };
    if !header_is(header::HOST.as_str(), &shared.host) {
        return (StatusCode::FORBIDDEN, "wrong host".to_owned());
    }
    if !header_is("x-emberfield-token", &shared.token) {
        return (StatusCode::FORBIDDEN, "missing or wrong token".to_owned());
    }
    (StatusCode::OK, shared.service.handle_json(&body).await)
}

fn token() -> Result<String, String> {
    let mut bytes = [0_u8; 16];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// `--ui DIR`, `--port N` and `--fake-google HOST` from the arguments.
fn arguments() -> Result<(String, u16, Option<String>), String> {
    let mut ui = None;
    let mut port = 0_u16;
    let mut fake_google = None;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let value = args.next().ok_or_else(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--ui" => ui = Some(value),
            "--fake-google" => fake_google = Some(value),
            "--port" => {
                port = value
                    .parse()
                    .map_err(|_| "--port needs a number".to_owned())?
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    Ok((
        ui.ok_or("usage: ef-web --ui <dist dir> [--port <n>]")?,
        port,
        fake_google,
    ))
}

async fn run() -> Result<(), String> {
    let (ui, port, fake_google) = arguments()?;
    let mut env = Env::from_process();
    if let Some(emulator) = fake_google {
        let (endpoints, gcloud_dir) = fake::start(&emulator).await?;
        env.endpoints = endpoints;
        env.gcloud_dir = Some(gcloud_dir);
        env.adc_file = None;
    }
    let listener = tokio::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        .await
        .map_err(|e| e.to_string())?;
    let address = listener.local_addr().map_err(|e| e.to_string())?;
    let store = Store::in_memory().map_err(|e| e.to_string())?;
    let shared = Arc::new(Shared {
        service: Service::new(store, env),
        token: token()?,
        host: address.to_string(),
    });
    writeln!(
        std::io::stdout(),
        "http://{address}/#token={}",
        shared.token
    )
    .map_err(|e| e.to_string())?;
    let app = Router::new()
        .route("/api", post(api))
        .with_state(shared)
        .fallback_service(ServeDir::new(ui));
    axum::serve(listener, app).await.map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            writeln!(std::io::stderr(), "ef-web: {error}").unwrap_or(());
            return ExitCode::from(1);
        }
    };
    match runtime.block_on(run()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            writeln!(std::io::stderr(), "ef-web: {error}").unwrap_or(());
            ExitCode::from(1)
        }
    }
}
