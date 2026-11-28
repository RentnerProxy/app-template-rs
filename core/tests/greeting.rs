use std::fs;

use app::{DEFAULT_GREETING, Greeting, MAX_GREETING_LENGTH, StateError, read_greeting};
use regex::Regex;
use serde_json::{Value, json};

fn greeting_schema() -> Value {
    let openapi: Value = serde_json::from_str(include_str!("../../api/openapi.json")).unwrap();
    openapi["components"]["schemas"]["Greeting"]["properties"]["greeting"].clone()
}

/// The same cases as the UI's `greeting.test.ts`: the backend, the UI and the published schema
/// agree on what a greeting is.
const CASES: [(&str, &str, bool); 18] = [
    ("a single character", "é", true),
    (
        "ordinary Unicode and internal spaces",
        "Gude 👋   Grüße 世界",
        true,
    ),
    ("an internal nonbreaking space", "Hello\u{a0}world", true),
    ("120 ASCII characters", "", true),
    ("121 ASCII characters", "", false),
    ("120 emoji", "", true),
    ("121 emoji", "", false),
    ("an empty string", "", false),
    ("only whitespace", "   ", false),
    ("leading whitespace", " Hello", false),
    ("trailing whitespace", "Hello ", false),
    ("leading Unicode whitespace", "\u{a0}Hello", false),
    ("trailing Unicode whitespace", "Hello\u{3000}", false),
    ("a trailing newline", "Hello\n", false),
    ("an ASCII control character", "Hello\u{0}world", false),
    ("a tab between words", "Hello\tworld", false),
    ("a C1 control character", "Hello\u{85}world", false),
    ("a leading byte order mark", "\u{feff}Hello", false),
];

fn case_text(label: &str, text: &str) -> String {
    match label {
        "120 ASCII characters" => "a".repeat(120),
        "121 ASCII characters" => "a".repeat(121),
        "120 emoji" => "👋".repeat(120),
        "121 emoji" => "👋".repeat(121),
        _ => text.to_owned(),
    }
}

#[test]
fn the_backend_and_the_published_schema_agree_on_greetings() {
    let schema = greeting_schema();
    let pattern = Regex::new(schema["pattern"].as_str().unwrap()).unwrap();
    let (min, max) = (
        schema["minLength"].as_u64().unwrap(),
        schema["maxLength"].as_u64().unwrap(),
    );
    assert_eq!(max, MAX_GREETING_LENGTH as u64);
    for (label, text, accepted) in CASES {
        let greeting = case_text(label, text);
        let length = greeting.chars().count() as u64;
        // The schema's \s has no U+FEFF; the backend rejects it like JavaScript's trim.
        if label != "a leading byte order mark" {
            let matches_schema = (min..=max).contains(&length) && pattern.is_match(&greeting);
            assert_eq!(matches_schema, accepted, "schema: {label}");
        }
        let document = json!({ "greeting": greeting });
        assert_eq!(
            read_greeting(&document).is_some(),
            accepted,
            "backend: {label}"
        );
    }
}

#[test]
fn a_greeting_document_has_exactly_one_member() {
    assert_eq!(
        read_greeting(&json!({ "greeting": "Gude!" })),
        Some("Gude!")
    );
    for document in [
        json!({}),
        json!({ "greeting": "Gude!", "extra": 1 }),
        json!({ "greeting": 1 }),
        json!(["Gude!"]),
        json!("Gude!"),
    ] {
        assert_eq!(read_greeting(&document), None, "{document}");
    }
}

#[tokio::test]
async fn a_saved_greeting_survives_a_restart_in_a_private_file() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("greeting.json");
    let first = Greeting::load(&path).unwrap();
    assert_eq!(first.get().await, DEFAULT_GREETING);
    // Saving the current greeting writes nothing.
    first.save(DEFAULT_GREETING).await.unwrap();
    assert!(!path.exists());
    first.save("Gude from Rust!").await.unwrap();
    assert_eq!(first.get().await, "Gude from Rust!");
    let mode = fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(
        fs::read_dir(directory.path()).unwrap().count(),
        1,
        "no temporary file stays"
    );

    let restarted = Greeting::load(&path).unwrap();
    assert_eq!(restarted.get().await, "Gude from Rust!");
}

#[tokio::test]
async fn saving_again_retries_a_failed_directory_sync() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("greeting.json");
    let greeting = Greeting::load(&path).unwrap();
    // Without read permission the rename still works, but the directory cannot be opened to
    // sync it.
    fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o300)).unwrap();
    if fs::File::open(directory.path()).is_ok() {
        // Running as root ignores the permission, so the failure cannot be simulated.
        fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).unwrap();
        return;
    }
    let unsynced = greeting.save("Gude from Rust!").await;
    fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).unwrap();
    assert!(unsynced.is_err());
    // The file already holds the new greeting, so it is current.
    assert_eq!(greeting.get().await, "Gude from Rust!");

    // Saving it again syncs the directory instead of reporting success right away.
    fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o300)).unwrap();
    let retried = greeting.save("Gude from Rust!").await;
    fs::set_permissions(directory.path(), fs::Permissions::from_mode(0o700)).unwrap();
    assert!(retried.is_err());
    greeting.save("Gude from Rust!").await.unwrap();
    assert_eq!(
        Greeting::load(&path).unwrap().get().await,
        "Gude from Rust!"
    );
}

#[test]
fn a_corrupt_state_stops_the_start_instead_of_being_replaced() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("greeting.json");
    for state in [
        "not json".to_owned(),
        r#"{"greeting":""}"#.to_owned(),
        format!(r#"{{"greeting":"{}"}}"#, "a".repeat(5000)),
    ] {
        fs::write(&path, state).unwrap();
        assert!(matches!(Greeting::load(&path), Err(StateError::Invalid)));
    }
    fs::create_dir(directory.path().join("unreadable")).unwrap();
    let unreadable = Greeting::load(directory.path().join("unreadable"));
    assert!(matches!(unreadable, Err(StateError::Read(_))));
}
