use std::{
    error::Error,
    fmt,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use serde_json::Value;
use tokio::task::spawn_blocking;

/// Why a saved greeting state cannot be loaded.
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

/// Read a JSON state file of at most `max_bytes`, or `None` when nothing was saved yet.
pub(crate) fn read_state(path: &Path, max_bytes: u64) -> Result<Option<Value>, StateError> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(StateError::Read(error)),
    };
    let mut bytes = Vec::new();
    file.take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(StateError::Read)?;
    if bytes.len() as u64 > max_bytes {
        return Err(StateError::Invalid);
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|_| StateError::Invalid)
}

/// A state file in the app's data directory, replaced atomically. A replacement is durable once
/// its directory was synced.
pub(crate) struct StateFile {
    path: PathBuf,
    /// False after a rename whose directory sync failed, until a later sync succeeds.
    durable: bool,
}

impl StateFile {
    pub(crate) fn new(path: PathBuf) -> Self {
        Self {
            path,
            durable: true,
        }
    }

    /// Replace the file with `bytes`, so a crash leaves either the old or the new content. Call
    /// [`Self::sync`] afterwards to make the rename durable.
    pub(crate) async fn replace(&mut self, bytes: Vec<u8>) -> io::Result<()> {
        let path = self.path.clone();
        spawn_blocking(move || write_atomically(&path, &bytes))
            .await
            .map_err(io::Error::other)??;
        self.durable = false;
        Ok(())
    }

    /// Sync the directory after a replacement, unless that already succeeded.
    pub(crate) async fn sync(&mut self) -> io::Result<()> {
        if !self.durable {
            let path = self.path.clone();
            spawn_blocking(move || sync_directory(&path))
                .await
                .map_err(io::Error::other)??;
            self.durable = true;
        }
        Ok(())
    }
}

/// Write a private file next to the target and rename it over the target. The rename is durable
/// once [`sync_directory`] succeeds.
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
