//! Runs only when `bun run test:database` provisions a disposable app database and passes its
//! URL file in `APP_TEST_DATABASE_URL_FILE`.

use std::path::Path;

use rentnerproxy_app_runtime::AppDatabase;
use tokio_postgres::error::SqlState;

#[tokio::test]
async fn the_runtime_role_changes_rows_but_not_the_schema() {
    let Some(path) = std::env::var_os("APP_TEST_DATABASE_URL_FILE") else {
        eprintln!("Skipped: APP_TEST_DATABASE_URL_FILE is not set.");
        return;
    };
    let database = AppDatabase::read(Path::new(&path)).unwrap();
    let client = app::connect(&database).await.unwrap();

    let identity = client
        .query_one("SELECT current_user::text, current_database()::text", &[])
        .await
        .unwrap();
    assert_eq!(identity.get::<_, String>(0), database.user());
    assert_eq!(identity.get::<_, String>(1), database.database());

    let saved = client
        .query_one(
            "INSERT INTO app.greeting_history (greeting) VALUES ($1) RETURNING greeting",
            &[&"Gude from Rust!"],
        )
        .await
        .unwrap();
    assert_eq!(saved.get::<_, String>(0), "Gude from Rust!");

    let forbidden = client
        .batch_execute("CREATE TABLE app.forbidden (id bigint)")
        .await
        .unwrap_err();
    assert_eq!(forbidden.code(), Some(&SqlState::INSUFFICIENT_PRIVILEGE));
}
