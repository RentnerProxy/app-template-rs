use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    sync::Arc,
};

use rentnerproxy_app_runtime::AppProblem;
use serde_json::{Value, json};
use tokio::{sync::Mutex, task::spawn_blocking};

use crate::{
    greeting::{MAX_GREETING_LENGTH, is_greeting},
    state::{StateError, StateFile, read_state},
};

/// The most proxy hosts the greetings file holds; a greeting for another host is refused.
pub const MAX_HOST_GREETINGS: usize = 10_000;
/// The operations [`HostGreetings::run`] answers.
pub const HOST_OPERATIONS: [&str; 3] = [
    "get-host-greetings",
    "get-host-greeting",
    "save-host-greeting",
];
/// The most hosts the proxy host table asks about at once, one table page.
const MAX_HOST_CELLS: usize = 100;
/// The greetings file holds up to 10,000 hosts with 120 characters each.
const MAX_STATE_BYTES: u64 = 8 * 1024 * 1024;

/// The greeting of each proxy host, persisted in a JSON file in the app's data directory. It
/// answers the greeting column of the platform's proxy host table and the row action dialog
/// that reads and saves the greeting of one host.
pub struct HostGreetings {
    /// Holding the lock across a write orders writes and lets reads wait for a pending one.
    hosts: Arc<Mutex<Hosts>>,
}

struct Hosts {
    greetings: BTreeMap<String, String>,
    file: StateFile,
}

impl HostGreetings {
    /// Load the saved host greetings, or none when nothing was saved yet.
    ///
    /// # Errors
    ///
    /// Returns [`StateError`] for an unreadable or invalid file, including one with more than
    /// [`MAX_HOST_GREETINGS`] hosts. The app refuses to start instead of replacing it.
    pub fn load(path: impl Into<PathBuf>) -> Result<Self, StateError> {
        let path = path.into();
        let greetings = match read_state(&path, MAX_STATE_BYTES)? {
            Some(document) => read_host_greetings(&document).ok_or(StateError::Invalid)?,
            None => BTreeMap::new(),
        };
        Ok(Self {
            hosts: Arc::new(Mutex::new(Hosts {
                greetings,
                file: StateFile::new(path),
            })),
        })
    }

    /// Run one of the [`HOST_OPERATIONS`]. The platform checks the user's access to every host
    /// before the app sees it and drops the cells of hosts the user may not see.
    ///
    /// # Errors
    ///
    /// Returns `400 invalidRequest` for an invalid payload, `409 conflict` for a greeting of
    /// another host beyond [`MAX_HOST_GREETINGS`], `500 internalError` when the file cannot be
    /// written, and `404 notFound` for any other operation.
    pub async fn run(&self, operation_id: &str, payload: &Value) -> Result<Value, AppProblem> {
        let invalid = || AppProblem::invalid_request("Invalid request");
        match operation_id {
            "get-host-greetings" => {
                let host_ids = read_proxy_host_ids(payload).ok_or_else(invalid)?;
                let hosts = self.hosts.lock().await;
                let cells: Vec<Value> = host_ids
                    .into_iter()
                    .filter_map(|host_id| {
                        let text = hosts.greetings.get(host_id)?;
                        Some(json!({ "proxyHostId": host_id, "text": text }))
                    })
                    .collect();
                Ok(json!({ "cells": cells }))
            }
            "get-host-greeting" => {
                let host_id = read_host_selector(payload).ok_or_else(invalid)?;
                let greeting = self.hosts.lock().await.greetings.get(host_id).cloned();
                Ok(json!({ "hostId": host_id, "greeting": greeting }))
            }
            "save-host-greeting" => {
                let (host_id, greeting) = read_host_greeting_save(payload).ok_or_else(invalid)?;
                // An absolute value, so a repeated request is harmless.
                self.save(host_id, greeting).await?;
                Ok(json!({ "hostId": host_id, "greeting": greeting }))
            }
            _ => Err(AppProblem::not_found()),
        }
    }

    /// Set or, with `None`, remove the greeting of a host durably, then make it current. Saving
    /// the stored value again writes nothing, but retries a directory sync that failed before.
    /// After a failed write the previous greetings stay current, as in [`crate::Greeting::save`].
    async fn save(&self, host_id: &str, greeting: Option<&str>) -> Result<(), AppProblem> {
        let mut hosts = Arc::clone(&self.hosts).lock_owned().await;
        let next = if hosts.greetings.get(host_id).map(String::as_str) != greeting {
            // Greetings of removed hosts stay until a save removes them; a fork that keeps many
            // hosts should prune them against `listProxyHosts` before the limit refuses.
            if greeting.is_some()
                && !hosts.greetings.contains_key(host_id)
                && hosts.greetings.len() >= MAX_HOST_GREETINGS
            {
                return Err(AppProblem::conflict("Too many host greetings"));
            }
            let mut next = hosts.greetings.clone();
            match greeting {
                Some(greeting) => next.insert(host_id.to_owned(), greeting.to_owned()),
                None => next.remove(host_id),
            };
            Some(next)
        } else {
            None
        };
        if next.is_none() && hosts.file.is_durable() {
            return Ok(());
        }
        // The blocking job keeps the lock through replacement and directory sync.
        spawn_blocking(move || {
            if let Some(next) = next {
                let document = format!("{}\n", json!({ "hosts": &next }));
                hosts.file.replace(document.as_bytes())?;
                hosts.greetings = next;
            }
            hosts.file.sync()
        })
        .await
        .map_err(|_| AppProblem::internal())?
        .map_err(|_| AppProblem::internal())
    }
}

/// The greetings file `{"hosts": {hostId: greeting}}` with at most [`MAX_HOST_GREETINGS`] hosts.
fn read_host_greetings(document: &Value) -> Option<BTreeMap<String, String>> {
    let members = document.as_object().filter(|members| members.len() == 1)?;
    let hosts = members
        .get("hosts")?
        .as_object()
        .filter(|hosts| hosts.len() <= MAX_HOST_GREETINGS)?;
    hosts
        .iter()
        .map(|(host_id, greeting)| {
            let greeting = greeting
                .as_str()
                .filter(|greeting| is_host_greeting(greeting))?;
            is_proxy_host_id(host_id).then(|| (host_id.clone(), greeting.to_owned()))
        })
        .collect()
}

/// `{"proxyHostIds": [...]}` of one table page: 1 to 100 unique platform proxy host IDs.
fn read_proxy_host_ids(payload: &Value) -> Option<Vec<&str>> {
    let members = payload.as_object().filter(|members| members.len() == 1)?;
    let ids = members
        .get("proxyHostIds")?
        .as_array()
        .filter(|ids| (1..=MAX_HOST_CELLS).contains(&ids.len()))?;
    let ids: Vec<&str> = ids
        .iter()
        .map(|id| id.as_str().filter(|id| is_proxy_host_id(id)))
        .collect::<Option<_>>()?;
    let unique: HashSet<&str> = ids.iter().copied().collect();
    (unique.len() == ids.len()).then_some(ids)
}

/// `{"hostId": ...}` of a host operation: the proxy host ID the platform passed.
fn read_host_selector(payload: &Value) -> Option<&str> {
    let members = payload.as_object().filter(|members| members.len() == 1)?;
    members
        .get("hostId")?
        .as_str()
        .filter(|id| is_proxy_host_id(id))
}

/// `{"hostId": ..., "greeting": ...}` of a save: a valid greeting, or null to remove it.
fn read_host_greeting_save(payload: &Value) -> Option<(&str, Option<&str>)> {
    let members = payload.as_object().filter(|members| members.len() == 2)?;
    let host_id = members
        .get("hostId")?
        .as_str()
        .filter(|id| is_proxy_host_id(id))?;
    let greeting = match members.get("greeting")? {
        Value::Null => None,
        greeting => Some(
            greeting
                .as_str()
                .filter(|greeting| is_host_greeting(greeting))?,
        ),
    };
    Some((host_id, greeting))
}

/// A greeting for a host table cell: a valid greeting of at most 120 UTF-16 units, which is
/// how the platform counts the cell text.
fn is_host_greeting(text: &str) -> bool {
    is_greeting(text) && text.encode_utf16().count() <= MAX_GREETING_LENGTH
}

/// A platform proxy host ID: a lowercase UUID of version 1 to 8 with the RFC 9562 variant.
fn is_proxy_host_id(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            14 => (b'1'..=b'8').contains(&byte),
            19 => matches!(byte, b'8' | b'9' | b'a' | b'b'),
            _ => matches!(byte, b'0'..=b'9' | b'a'..=b'f'),
        })
}
