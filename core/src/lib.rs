//! The backend of the Greeting app, a RentnerProxy app written in Rust.
//!
//! [`run`] reads the bootstrap, confirms the platform context on `core.sock` and serves the
//! Greeting operations on `app.sock` with `rentnerproxy-app-runtime`. Replace [`Greeting`] and
//! [`HostGreetings`] with your app's own state and operations.

mod config;
mod database;
mod greeting;
mod host_greetings;
mod state;

use std::path::Path;

use rentnerproxy_app_runtime::{
    ApiRequest, App, AppProblem, AppServer, Bootstrap, BoxError, PlatformClient, Readiness,
};
use serde_json::Value;
use tokio::signal::unix::{SignalKind, signal};

pub use config::AppConfig;
pub use database::connect;
pub use greeting::{DEFAULT_GREETING, Greeting, MAX_GREETING_LENGTH, read_greeting};
pub use host_greetings::{HOST_OPERATIONS, HostGreetings, MAX_HOST_GREETINGS};
pub use state::StateError;

/// The greeting file, relative to the data directory the platform starts the app in.
const STATE_FILE: &str = "greeting.json";
/// The greetings of the proxy hosts, next to the greeting file.
const HOST_STATE_FILE: &str = "host-greetings.json";
/// The largest app operation request, far below the contract's 1 MiB. It still fits the 100
/// proxy host IDs of one host table page, about 3.9 KB.
const MAX_REQUEST_BYTES: usize = 4096;

/// The operations of the app: the greeting of the installation and the greeting of each proxy
/// host.
struct GreetingApp {
    greeting: Greeting,
    host_greetings: HostGreetings,
}

impl App for GreetingApp {
    async fn call(&self, request: ApiRequest) -> Result<Value, AppProblem> {
        let operation_id = request.operation_id();
        if HOST_OPERATIONS.contains(&operation_id) {
            self.host_greetings
                .run(operation_id, request.payload())
                .await
        } else {
            self.greeting.call(request).await
        }
    }
}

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
    let app = GreetingApp {
        greeting: Greeting::load(Path::new(STATE_FILE))?,
        host_greetings: HostGreetings::load(Path::new(HOST_STATE_FILE))?,
    };
    let mut readiness = Readiness::new();
    if let Some(version) = config.data_version() {
        readiness = readiness.data_version(version);
    }
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    AppServer::bind(&bootstrap, readiness, app)?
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
