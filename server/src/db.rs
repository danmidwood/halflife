use std::time::Duration;

use anyhow::{Context, Result};
use sqlx::{PgPool, migrate::Migrator, postgres::PgPoolOptions};

pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Connects and migrates, retrying the connection for about a minute.
///
/// Postgres runs in its own container and can come up after this one does,
/// most obviously when the host boots. Failing immediately would turn an
/// ordinary startup race into a restart loop. Giving up after a minute still
/// exits for a database that is really gone, so the container's restart
/// count shows it.
pub async fn connect(url: &str) -> Result<PgPool> {
    let options = PgPoolOptions::new().max_connections(10).acquire_timeout(Duration::from_secs(5));

    let mut delay = Duration::from_secs(1);
    let mut attempt = 1;
    let pool = loop {
        match options.clone().connect(url).await {
            Ok(pool) => break pool,
            Err(err) if attempt < 8 => {
                tracing::warn!(attempt, error = %err, "database not reachable yet, retrying");
                tokio::time::sleep(delay).await;
                delay = (delay * 2).min(Duration::from_secs(15));
                attempt += 1;
            }
            Err(err) => return Err(err).context("connecting to the database"),
        }
    };

    MIGRATOR.run(&pool).await.context("running migrations")?;
    Ok(pool)
}
