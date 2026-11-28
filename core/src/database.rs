use rentnerproxy_app_runtime::AppDatabase;
use tokio_postgres::{Client, Config, NoTls};

/// Connect to the app database as its runtime role.
///
/// The platform provisions the database for apps that declare `data`, runs the declared
/// migrations as a separate schema owner and passes a private URL file
/// (`RENTNERPROXY_APP_DATABASE_URL_FILE`, read with [`AppDatabase::from_env`]). The runtime role
/// may only read and change rows in the `app` schema, so schema changes belong in a migration.
/// The platform connects apps through a Unix socket directory; the sandbox admits no other
/// sockets. Keep the URL and password out of logs.
///
/// # Errors
///
/// Returns the error of a connection that fails.
pub async fn connect(database: &AppDatabase) -> Result<Client, tokio_postgres::Error> {
    let mut config = Config::new();
    config
        .user(database.user())
        .password(database.password())
        .dbname(database.database());
    match (database.socket_directory(), database.host()) {
        (Some(directory), _) => config.host_path(directory),
        (None, Some(host)) => config.host(host),
        (None, None) => config.host("localhost"),
    };
    if let Some(port) = database.port() {
        config.port(port);
    }
    let (client, connection) = config.connect(NoTls).await?;
    // The connection drives the socket; it ends when the client is dropped.
    tokio::spawn(async move {
        let _ = connection.await;
    });
    Ok(client)
}
