use std::{str::FromStr, time::Duration};

use sqlx::{
    SqlitePool,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions},
};

/// Open a connection pool, run pending migrations and load the built-in
/// imposter prompts into an empty database.
///
/// An in-memory URL (`sqlite::memory:`) is pinned to a single long-lived
/// connection, since every new in-memory connection would otherwise be a
/// separate, empty database.
pub async fn connect(url: &str) -> Result<SqlitePool, sqlx::Error> {
    let in_memory = url.contains(":memory:");
    let mut options = SqliteConnectOptions::from_str(url)?
        .create_if_missing(true)
        .foreign_keys(true)
        .busy_timeout(Duration::from_secs(5));
    if !in_memory {
        options = options.journal_mode(SqliteJournalMode::Wal);
    }

    let pool_options = if in_memory {
        SqlitePoolOptions::new()
            .max_connections(1)
            .min_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
    } else {
        SqlitePoolOptions::new().max_connections(8)
    };

    let pool = pool_options.connect_with(options).await?;
    sqlx::migrate!("./migrations").run(&pool).await?;
    crate::games::imposter::prompts::seed(&pool).await?;
    Ok(pool)
}

/// SQL to open a write transaction. `IMMEDIATE` takes the write lock up
/// front so concurrent read-then-write handlers are serialized instead of
/// failing with `SQLITE_BUSY` on lock upgrade.
pub const BEGIN_WRITE: &str = "BEGIN IMMEDIATE";
