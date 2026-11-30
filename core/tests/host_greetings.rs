use std::{fs, os::unix::fs::PermissionsExt, path::Path, sync::Arc};

use app::{HOST_OPERATIONS, HostGreetings, MAX_HOST_GREETINGS, StateError};
use regex::Regex;
use serde_json::{Map, Value, json};
use tokio::task::JoinSet;

fn openapi() -> Value {
    serde_json::from_str(include_str!("../../api/openapi.json")).unwrap()
}

/// A platform proxy host ID, as the host table passes it.
fn host_id(index: usize) -> String {
    format!("0198d98a-0000-7000-8000-{index:012}")
}

/// The result of an operation, with a problem reduced to its status and code.
async fn run(
    hosts: &HostGreetings,
    operation: &str,
    payload: Value,
) -> Result<Value, (u16, String)> {
    hosts
        .run(operation, &payload)
        .await
        .map_err(|problem| (problem.status(), problem.code().to_owned()))
}

fn stored(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[tokio::test]
async fn the_backend_and_the_published_schema_agree_on_host_ids() {
    let openapi = openapi();
    let schemas = &openapi["components"]["schemas"];
    let proxy_host_id = Regex::new(
        schemas["HostGreetingsQuery"]["properties"]["proxyHostIds"]["items"]["pattern"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let record_id = Regex::new(
        schemas["HostSelector"]["properties"]["hostId"]["pattern"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    // A saved greeting follows the same rules as the installation's greeting.
    assert_eq!(
        schemas["HostGreeting"]["properties"]["hostId"],
        schemas["HostSelector"]["properties"]["hostId"]
    );
    for rule in ["pattern", "minLength", "maxLength"] {
        assert_eq!(
            schemas["HostGreeting"]["properties"]["greeting"][rule],
            schemas["Greeting"]["properties"]["greeting"][rule],
            "{rule}"
        );
    }

    let directory = tempfile::tempdir().unwrap();
    let hosts = HostGreetings::load(directory.path().join("host-greetings.json")).unwrap();
    for (id, accepted) in [
        ("0198d98a-0000-7000-8000-000000000001", true),
        ("123e4567-e89b-12d3-a456-426614174000", true),
        ("123e4567-e89b-82d3-b456-426614174000", true),
        ("0198D98A-0000-7000-8000-000000000001", false),
        ("0198d98a-0000-0000-8000-000000000001", false),
        ("0198d98a-0000-9000-8000-000000000001", false),
        ("0198d98a-0000-7000-c000-000000000001", false),
        ("0198d98a-0000-7000-8000-00000000000g", false),
        ("0198d98a00007000-8000-000000000001", false),
        ("0198d98a-0000-7000-8000-0000000000001", false),
        ("{0198d98a-0000-7000-8000-000000000001}", false),
        ("host-1", false),
        ("", false),
    ] {
        assert_eq!(proxy_host_id.is_match(id), accepted, "schema: {id}");
        let result = run(
            &hosts,
            "get-host-greetings",
            json!({ "proxyHostIds": [id] }),
        )
        .await;
        assert_eq!(result.is_ok(), accepted, "backend: {id}");
    }
    let longest = "a".repeat(64);
    let too_long = "a".repeat(65);
    for (id, accepted) in [
        ("host-1", true),
        ("a", true),
        ("0", true),
        ("a_b-c", true),
        ("0198d98a-0000-7000-8000-000000000001", true),
        (longest.as_str(), true),
        (too_long.as_str(), false),
        ("", false),
        ("Host-1", false),
        ("-host", false),
        ("_host", false),
        ("host 1", false),
        ("host.1", false),
        ("hö", false),
    ] {
        assert_eq!(record_id.is_match(id), accepted, "schema: {id}");
        let result = run(&hosts, "get-host-greeting", json!({ "hostId": id })).await;
        assert_eq!(result.is_ok(), accepted, "backend: {id}");
    }
}

#[test]
fn every_operation_of_the_api_document_is_served() {
    let openapi = openapi();
    let mut operations: Vec<&str> = openapi["paths"]
        .as_object()
        .unwrap()
        .values()
        .map(|path| path["post"]["operationId"].as_str().unwrap())
        .filter(|operation| !["get-greeting", "save-greeting"].contains(operation))
        .collect();
    operations.sort_unstable();
    let mut served = HOST_OPERATIONS.to_vec();
    served.sort_unstable();
    assert_eq!(operations, served);
}

#[tokio::test]
async fn the_column_answers_the_greetings_of_the_requested_hosts_only() {
    let directory = tempfile::tempdir().unwrap();
    let hosts = HostGreetings::load(directory.path().join("host-greetings.json")).unwrap();
    for (index, greeting) in [(1, "Moin!"), (2, "Servus!")] {
        let saved = json!({ "hostId": host_id(index), "greeting": greeting });
        assert_eq!(
            run(&hosts, "save-host-greeting", saved.clone()).await,
            Ok(saved)
        );
    }
    let query = json!({ "proxyHostIds": [host_id(1), host_id(3)] });
    assert_eq!(
        run(&hosts, "get-host-greetings", query).await,
        Ok(json!({ "cells": [{ "proxyHostId": host_id(1), "text": "Moin!" }] }))
    );
    // Cells follow the order of the request; a page without greetings has no cells.
    let query = json!({ "proxyHostIds": [host_id(3), host_id(2), host_id(1)] });
    assert_eq!(
        run(&hosts, "get-host-greetings", query).await,
        Ok(json!({ "cells": [
            { "proxyHostId": host_id(2), "text": "Servus!" },
            { "proxyHostId": host_id(1), "text": "Moin!" },
        ] }))
    );
    let page: Vec<String> = (10..110).map(host_id).collect();
    assert_eq!(
        run(
            &hosts,
            "get-host-greetings",
            json!({ "proxyHostIds": page })
        )
        .await,
        Ok(json!({ "cells": [] }))
    );
}

#[tokio::test]
async fn a_host_greeting_survives_a_restart_in_a_private_file_and_is_removed_with_null() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("host-greetings.json");
    let first = HostGreetings::load(&path).unwrap();
    assert_eq!(
        run(&first, "get-host-greeting", json!({ "hostId": "host-1" })).await,
        Ok(json!({ "hostId": "host-1", "greeting": null }))
    );
    // Removing a greeting that does not exist writes nothing.
    let removal = json!({ "hostId": "host-1", "greeting": null });
    assert_eq!(
        run(&first, "save-host-greeting", removal.clone()).await,
        Ok(removal.clone())
    );
    assert!(!path.exists());
    let save = json!({ "hostId": "host-1", "greeting": "Moin!" });
    assert_eq!(
        run(&first, "save-host-greeting", save.clone()).await,
        Ok(save)
    );
    assert_eq!(stored(&path), json!({ "hosts": { "host-1": "Moin!" } }));
    let mode = fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(
        fs::read_dir(directory.path()).unwrap().count(),
        1,
        "no temporary file stays"
    );

    let restarted = HostGreetings::load(&path).unwrap();
    assert_eq!(
        run(
            &restarted,
            "get-host-greeting",
            json!({ "hostId": "host-1" })
        )
        .await,
        Ok(json!({ "hostId": "host-1", "greeting": "Moin!" }))
    );
    assert_eq!(
        run(&restarted, "save-host-greeting", removal.clone()).await,
        Ok(removal)
    );
    assert_eq!(
        run(
            &restarted,
            "get-host-greeting",
            json!({ "hostId": "host-1" })
        )
        .await,
        Ok(json!({ "hostId": "host-1", "greeting": null }))
    );
    assert_eq!(stored(&path), json!({ "hosts": {} }));
}

#[tokio::test]
async fn concurrent_saves_are_applied_one_after_the_other() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("host-greetings.json");
    let hosts = Arc::new(HostGreetings::load(&path).unwrap());
    let mut saves = JoinSet::new();
    for index in 0..20 {
        let hosts = Arc::clone(&hosts);
        saves.spawn(async move {
            let save =
                json!({ "hostId": format!("host-{index}"), "greeting": format!("Hello {index}") });
            hosts.run("save-host-greeting", &save).await
        });
    }
    while let Some(saved) = saves.join_next().await {
        assert!(saved.unwrap().is_ok());
    }
    let stored = stored(&path);
    assert_eq!(stored["hosts"].as_object().unwrap().len(), 20);
    assert_eq!(
        fs::read_dir(directory.path()).unwrap().count(),
        1,
        "no temporary file stays"
    );
}

#[tokio::test]
async fn invalid_requests_are_refused_and_other_operations_are_not_found() {
    let directory = tempfile::tempdir().unwrap();
    let hosts = HostGreetings::load(directory.path().join("host-greetings.json")).unwrap();
    let full_page: Vec<String> = (0..100).map(host_id).collect();
    let over_page: Vec<String> = (0..101).map(host_id).collect();
    assert!(
        run(
            &hosts,
            "get-host-greetings",
            json!({ "proxyHostIds": full_page })
        )
        .await
        .is_ok()
    );
    for (operation, payload) in [
        ("get-host-greetings", json!({})),
        ("get-host-greetings", json!({ "proxyHostIds": [] })),
        ("get-host-greetings", json!({ "proxyHostIds": over_page })),
        (
            "get-host-greetings",
            json!({ "proxyHostIds": [host_id(1), host_id(1)] }),
        ),
        (
            "get-host-greetings",
            json!({ "proxyHostIds": [host_id(1), 7] }),
        ),
        ("get-host-greetings", json!({ "proxyHostIds": host_id(1) })),
        (
            "get-host-greetings",
            json!({ "proxyHostIds": [host_id(1)], "extra": 1 }),
        ),
        ("get-host-greeting", json!({})),
        ("get-host-greeting", json!({ "hostId": "Host 1" })),
        (
            "get-host-greeting",
            json!({ "hostId": "host-1", "greeting": null }),
        ),
        ("save-host-greeting", json!({ "hostId": "host-1" })),
        (
            "save-host-greeting",
            json!({ "hostId": "host-1", "greeting": " padded " }),
        ),
        (
            "save-host-greeting",
            json!({ "hostId": "host-1", "greeting": "" }),
        ),
        (
            "save-host-greeting",
            json!({ "hostId": "host-1", "greeting": "x".repeat(121) }),
        ),
        (
            "save-host-greeting",
            json!({ "hostId": "host-1", "greeting": "a\nb" }),
        ),
        (
            "save-host-greeting",
            json!({ "hostId": "host-1", "greeting": 7 }),
        ),
        (
            "save-host-greeting",
            json!({ "hostId": "host 1", "greeting": "Moin!" }),
        ),
        (
            "save-host-greeting",
            json!({ "hostId": "host-1", "text": "Moin!" }),
        ),
    ] {
        assert_eq!(
            run(&hosts, operation, payload.clone()).await,
            Err((400, "invalidRequest".to_owned())),
            "{operation} {payload}"
        );
    }
    assert_eq!(
        run(&hosts, "drop-hosts", json!({})).await,
        Err((404, "notFound".to_owned()))
    );
    assert_eq!(
        run(&hosts, "get-greeting", json!({})).await,
        Err((404, "notFound".to_owned()))
    );
}

#[tokio::test]
async fn the_file_holds_at_most_10000_hosts() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("host-greetings.json");
    let full: Map<String, Value> = (0..MAX_HOST_GREETINGS)
        .map(|index| (format!("host-{index}"), json!("Hi")))
        .collect();
    fs::write(&path, json!({ "hosts": full }).to_string()).unwrap();
    let hosts = HostGreetings::load(&path).unwrap();
    let another = json!({ "hostId": "another-host", "greeting": "Moin!" });
    assert_eq!(
        run(&hosts, "save-host-greeting", another.clone()).await,
        Err((409, "conflict".to_owned()))
    );
    assert_eq!(stored(&path)["hosts"].get("another-host"), None);
    // A host that already has a greeting can still change or remove it.
    let change = json!({ "hostId": "host-1", "greeting": "Servus!" });
    assert_eq!(
        run(&hosts, "save-host-greeting", change.clone()).await,
        Ok(change)
    );
    let removal = json!({ "hostId": "host-2", "greeting": null });
    assert_eq!(
        run(&hosts, "save-host-greeting", removal.clone()).await,
        Ok(removal)
    );
    assert_eq!(
        run(&hosts, "save-host-greeting", another.clone()).await,
        Ok(another)
    );
    assert_eq!(
        stored(&path)["hosts"].as_object().unwrap().len(),
        MAX_HOST_GREETINGS
    );

    let mut over = stored(&path);
    over["hosts"]["one-more"] = json!("Hi");
    fs::write(&path, over.to_string()).unwrap();
    assert!(matches!(
        HostGreetings::load(&path),
        Err(StateError::Invalid)
    ));
}

#[test]
fn a_corrupt_file_stops_the_start_instead_of_being_replaced() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("host-greetings.json");
    for state in [
        "not json".to_owned(),
        r#"{"hosts":{"host-1":""}}"#.to_owned(),
        r#"{"hosts":{"Host 1":"Moin!"}}"#.to_owned(),
        r#"{"hosts":{"host-1":7}}"#.to_owned(),
        r#"{"hosts":[]}"#.to_owned(),
        r#"{"hosts":{},"extra":1}"#.to_owned(),
        format!(
            r#"{{"hosts":{{"host-1":"{}"}}}}"#,
            "a".repeat(9 * 1024 * 1024)
        ),
    ] {
        fs::write(&path, state).unwrap();
        assert!(matches!(
            HostGreetings::load(&path),
            Err(StateError::Invalid)
        ));
    }
    fs::create_dir(directory.path().join("unreadable")).unwrap();
    let unreadable = HostGreetings::load(directory.path().join("unreadable"));
    assert!(matches!(unreadable, Err(StateError::Read(_))));
}
