use std::{
    error::Error,
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use rentnerproxy_app_runtime::{ApiRequest, App, AppProblem};
use serde_json::{Value, json};
use tokio::{sync::Mutex, task::spawn_blocking};

pub const DEFAULT_GREETING: &str = "Hello from RentnerProxy!";
/// The longest greeting in Unicode scalar values, as `api/openapi.json` declares it.
pub const MAX_GREETING_LENGTH: usize = 120;
/// The state file is a small JSON document; anything larger is not a greeting.
const MAX_STATE_BYTES: u64 = 4096;

/// Read a `{"greeting": ...}` document: one member, a greeting of 1 to 120 characters without
/// control characters and without whitespace at either end.
pub fn read_greeting(document: &Value) -> Option<&str> {
    let members = document.as_object().filter(|members| members.len() == 1)?;
    let greeting = members.get("greeting")?.as_str()?;
    // JavaScript's trim also removes U+FEFF, which is no Unicode whitespace.
    let edge = |character: char| character.is_whitespace() || character == '\u{feff}';
    let valid = !greeting.is_empty()
        && greeting.trim_matches(edge) == greeting
        && greeting.chars().count() <= MAX_GREETING_LENGTH
        && !greeting.chars().any(char::is_control);
    valid.then_some(greeting)
}

/// Why the saved greeting cannot be loaded.
#[derive(Debug)]
pub enum StateError {
    Read(io::Error),
    Invalid,
}

impl fmt::Display for StateError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Read(_) => "The greeting state cannot be read",
            Self::Invalid => "Invalid greeting state",
        })
    }
}

impl Error for StateError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Read(error) => Some(error),
            Self::Invalid => None,
        }
    }
}

/// The Greeting app: one greeting, persisted in a JSON file in the app's data directory.
pub struct Greeting {
    path: PathBuf,
    /// The current greeting. Holding the lock across a write orders writes and lets reads wait
    /// for a pending one.
    current: Mutex<Current>,
}

struct Current {
    greeting: String,
    /// False after a rename whose directory sync failed, until a later sync succeeds.
    durable: bool,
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
        let greeting = match File::open(&path) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(MAX_STATE_BYTES + 1)
                    .read_to_end(&mut bytes)
                    .map_err(StateError::Read)?;
                let document: Value = (bytes.len() as u64 <= MAX_STATE_BYTES)
                    .then(|| serde_json::from_slice(&bytes).ok())
                    .flatten()
                    .ok_or(StateError::Invalid)?;
                read_greeting(&document)
                    .ok_or(StateError::Invalid)?
                    .to_owned()
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => DEFAULT_GREETING.to_owned(),
            Err(error) => return Err(StateError::Read(error)),
        };
        Ok(Self {
            path,
            current: Mutex::new(Current {
                greeting,
                durable: true,
            }),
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
        let mut current = self.current.lock().await;
        if current.greeting != greeting {
            let path = self.path.clone();
            let document = format!("{}\n", json!({ "greeting": greeting }));
            spawn_blocking(move || write_atomically(&path, document.as_bytes()))
                .await
                .map_err(io::Error::other)??;
            greeting.clone_into(&mut current.greeting);
            current.durable = false;
        }
        if !current.durable {
            let path = self.path.clone();
            spawn_blocking(move || sync_directory(&path))
                .await
                .map_err(io::Error::other)??;
            current.durable = true;
        }
        Ok(())
    }
}

/// Write a private file next to the target and rename it over the target, so a crash leaves
/// either the old or the new greeting. The rename is durable once [`sync_directory`] succeeds.
fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{}.tmp", uuid::Uuid::new_v4()));
    let temporary = PathBuf::from(name);
    let written = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)
        .and_then(|mut file| {
            file.write_all(bytes)?;
            file.sync_all()
        })
        .and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        // Best effort: a failed write must not leave its temporary file behind.
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// Sync the directory that holds `path`, which persists a rename into it.
fn sync_directory(path: &Path) -> io::Result<()> {
    let directory = path
        .parent()
        .filter(|directory| !directory.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    File::open(directory)?.sync_all()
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
