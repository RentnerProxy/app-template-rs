//! The backend of the Greeting app, a RentnerProxy app written in Rust.
//!
//! [`run`] reads the bootstrap, confirms the platform context on `core.sock` and serves the
//! Greeting operations on `app.sock` with `rentnerproxy-app-runtime`. Replace [`Greeting`] with
//! your app's own state and operations.

mod config;
mod database;
mod greeting;

use std::path::Path;

use rentnerproxy_app_runtime::{AppServer, Bootstrap, BoxError, PlatformClient, Readiness};
use tokio::signal::unix::{SignalKind, signal};

pub use config::AppConfig;
pub use database::connect;
pub use greeting::{DEFAULT_GREETING, Greeting, MAX_GREETING_LENGTH, StateError, read_greeting};

/// The greeting file, relative to the data directory the platform starts the app in.
const STATE_FILE: &str = "greeting.json";
/// The largest app operation request. A greeting needs far less than the contract's 1 MiB.
const MAX_REQUEST_BYTES: usize = 4096;

/// Start the app and serve until the platform stops it with SIGTERM.
///
/// # Errors
///
/// Returns the first startup failure: an invalid bootstrap, a platform context that does not
/// confirm this generation, an invalid saved greeting or an app socket that cannot be bound.
pub async fn run() -> Result<(), BoxError> {
    let config = AppConfig::bundled()?;
    let bootstrap = Bootstrap::read(&config.identity())?;
    let platform = PlatformClient::from_bootstrap(&bootstrap)?;
    // core.sock must serve this installation generation before the app reports readiness.
    platform
        .verify_context(&bootstrap, &config.capabilities())
        .await?;
    let greeting = Greeting::load(Path::new(STATE_FILE))?;
    let mut readiness = Readiness::new();
    if let Some(version) = config.data_version() {
        readiness = readiness.data_version(version);
    }
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    AppServer::bind(&bootstrap, readiness, greeting)?
        .body_limit(MAX_REQUEST_BYTES)
        .serve(async move {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = interrupt.recv() => {}
            }
        })
        .await?;
    Ok(())
}
