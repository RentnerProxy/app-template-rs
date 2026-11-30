use std::{io, path::PathBuf, sync::Arc};

use rentnerproxy_app_runtime::{ApiRequest, App, AppProblem};
use serde_json::{Value, json};
use tokio::{sync::Mutex, task::spawn_blocking};

use crate::state::{StateError, StateFile, read_state};

pub const DEFAULT_GREETING: &str = "Hello from RentnerProxy!";
/// The longest greeting in Unicode scalar values, as `api/openapi.json` declares it.
pub const MAX_GREETING_LENGTH: usize = 120;
/// The state file is a small JSON document; anything larger is not a greeting.
const MAX_STATE_BYTES: u64 = 4096;

/// Read a `{"greeting": ...}` document: one member, a greeting of 1 to 120 characters without
/// control characters and without whitespace at either end.
pub fn read_greeting(document: &Value) -> Option<&str> {
    let members = document.as_object().filter(|members| members.len() == 1)?;
    members
        .get("greeting")?
        .as_str()
        .filter(|greeting| is_greeting(greeting))
}

/// Whether `text` is a greeting as [`read_greeting`] accepts it.
pub(crate) fn is_greeting(text: &str) -> bool {
    // JavaScript's trim also removes U+FEFF, which is no Unicode whitespace.
    let edge = |character: char| character.is_whitespace() || character == '\u{feff}';
    !text.is_empty()
        && text.trim_matches(edge) == text
        && text.chars().count() <= MAX_GREETING_LENGTH
        && !text.chars().any(char::is_control)
}

/// The Greeting app: one greeting, persisted in a JSON file in the app's data directory.
pub struct Greeting {
    /// The current greeting. Holding the lock across a write orders writes and lets reads wait
    /// for a pending one.
    current: Arc<Mutex<Current>>,
}

struct Current {
    greeting: String,
    file: StateFile,
}

impl Greeting {
    /// Load the saved greeting, or the default one when nothing was saved yet.
    ///
    /// # Errors
    ///
    /// Returns [`StateError`] for an unreadable or invalid state file. Starting with a corrupt
    /// state would silently replace it, so the app refuses to start instead.
    pub fn load(path: impl Into<PathBuf>) -> Result<Self, StateError> {
        let path = path.into();
        let greeting = match read_state(&path, MAX_STATE_BYTES)? {
            Some(document) => read_greeting(&document)
                .ok_or(StateError::Invalid)?
                .to_owned(),
            None => DEFAULT_GREETING.to_owned(),
        };
        Ok(Self {
            current: Arc::new(Mutex::new(Current {
                greeting,
                file: StateFile::new(path),
            })),
        })
    }

    /// The current greeting, after any pending write.
    pub async fn get(&self) -> String {
        self.current.lock().await.greeting.clone()
    }

    /// Save a greeting durably, then make it current. Saving the current greeting again writes
    /// nothing, but retries a directory sync that failed before.
    ///
    /// # Errors
    ///
    /// Returns the I/O error of the write. When the file was not replaced, the previous greeting
    /// stays current and saved. When only syncing its directory failed, the file holds the new
    /// greeting, so it becomes current, but a crash may still restore the previous one until a
    /// later save succeeds.
    pub async fn save(&self, greeting: &str) -> io::Result<()> {
        let mut current = Arc::clone(&self.current).lock_owned().await;
        let changed = current.greeting != greeting;
        if !changed && current.file.is_durable() {
            return Ok(());
        }
        let greeting = greeting.to_owned();
        // The blocking job keeps the lock even if the caller stops waiting for it.
        spawn_blocking(move || {
            if changed {
                let document = format!("{}\n", json!({ "greeting": greeting }));
                current.file.replace(document.as_bytes())?;
                current.greeting = greeting;
            }
            current.file.sync()
        })
        .await
        .map_err(io::Error::other)?
    }
}

impl App for Greeting {
    async fn call(&self, request: ApiRequest) -> Result<Value, AppProblem> {
        match request.operation_id() {
            "get-greeting" => {
                if request
                    .payload()
                    .as_object()
                    .is_none_or(|payload| !payload.is_empty())
                {
                    return Err(AppProblem::invalid_request("Expected an empty object"));
                }
                Ok(json!({ "greeting": self.get().await }))
            }
            "save-greeting" => {
                let greeting = read_greeting(request.payload())
                    .ok_or_else(|| AppProblem::invalid_request("Invalid greeting"))?;
                self.save(greeting)
                    .await
                    .map_err(|_| AppProblem::internal())?;
                Ok(json!({ "greeting": greeting }))
            }
            _ => Err(AppProblem::not_found()),
        }
    }
}
