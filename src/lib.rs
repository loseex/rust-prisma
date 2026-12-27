#![doc = include_str!("../docs/api.md")]

mod query;
mod value;

use std::{fmt, time::Duration};

use sha2::{Digest, Sha256};
use sqlx::{PgPool, postgres::PgPoolOptions};

pub use chrono;
pub use query::{
    Field, Filter, FindFirstQuery, FindManyQuery, ModelClient, ModelMetadata, NoInclude, OrderBy,
    RelationInclude, RelationMetadata, RelationOperation, RelationWrite,
};
pub use rust_decimal;
pub use rustprisma_generator::{
    GeneratedFiles, MigrationPlan, MigrationSource, generate, generate_with_migrations,
    plan_migration,
};
pub use rustprisma_schema::{
    Diagnostic, NamedBlock, Schema, Value as SchemaValue, parse, parse_and_validate, validate,
};
pub use serde_json;
pub use sqlx;
pub use value::{IntoFieldValue, IntoValue, Value, ValueKind};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database operation failed")]
    Database(#[from] sqlx::Error),
    #[error("invalid query: {0}")]
    InvalidQuery(String),
    #[error("required environment variable `{0}` is not set")]
    MissingEnvironmentVariable(String),
    #[error("database connection timed out")]
    ConnectionTimeout,
    #[error("database contains application objects but has no RustPrisma migration baseline")]
    UntrackedDatabase,
    #[error("database migration `{0}` does not match the generated migration checksum")]
    MigrationChecksumMismatch(String),
    #[error("database contains migration `{0}` which is absent from the generated migration list")]
    UnknownMigration(String),
    #[error("invalid migration list: {0}")]
    InvalidMigration(String),
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Migration<'a> {
    version: &'a str,
    sql: &'a str,
    destructive: bool,
}

impl<'a> Migration<'a> {
    #[doc(hidden)]
    pub const fn new(version: &'a str, sql: &'a str, destructive: bool) -> Self {
        Self {
            version,
            sql,
            destructive,
        }
    }

    pub const fn version(&self) -> &'a str {
        self.version
    }

    pub const fn sql(&self) -> &'a str {
        self.sql
    }

    pub const fn is_destructive(&self) -> bool {
        self.destructive
    }
}

pub struct Config {
    database_url: String,
    min_connections: u32,
    max_connections: u32,
    connect_timeout: Duration,
    acquire_timeout: Duration,
}

impl Config {
    pub fn new(database_url: impl Into<String>) -> Self {
        Self {
            database_url: database_url.into(),
            min_connections: 0,
            max_connections: 10,
            connect_timeout: Duration::from_secs(30),
            acquire_timeout: Duration::from_secs(30),
        }
    }

    pub fn from_env(variable: &str) -> Result<Self> {
        if let Err(error) = dotenvy::dotenv() {
            if !matches!(error, dotenvy::Error::Io(ref io_error) if io_error.kind() == std::io::ErrorKind::NotFound)
            {
                return Err(Error::InvalidQuery(
                    "failed to load the local .env file".to_owned(),
                ));
            }
        }
        let database_url = std::env::var(variable)
            .map_err(|_| Error::MissingEnvironmentVariable(variable.to_owned()))?;
        Ok(Self::new(database_url))
    }

    pub fn min_connections(mut self, min_connections: u32) -> Self {
        self.min_connections = min_connections.min(self.max_connections);
        self
    }

    pub fn max_connections(mut self, max_connections: u32) -> Self {
        self.max_connections = max_connections.max(1);
        self.min_connections = self.min_connections.min(self.max_connections);
        self
    }

    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    pub fn acquire_timeout(mut self, timeout: Duration) -> Self {
        self.acquire_timeout = timeout;
        self
    }

    pub fn pool_limits(mut self, min_connections: u32, max_connections: u32) -> Self {
        self.max_connections = max_connections.max(1);
        self.min_connections = min_connections.min(self.max_connections);
        self
    }
}

impl fmt::Debug for Config {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Config")
            .field("database_url", &"<redacted>")
            .field("min_connections", &self.min_connections)
            .field("max_connections", &self.max_connections)
            .field("connect_timeout", &self.connect_timeout)
            .field("acquire_timeout", &self.acquire_timeout)
            .finish()
    }
}

#[derive(Clone)]
pub struct Client {
    pool: PgPool,
}

impl Client {
    pub async fn connect(config: Config) -> Result<Self> {
        let pool = tokio::time::timeout(
            config.connect_timeout,
            PgPoolOptions::new()
                .min_connections(config.min_connections)
                .max_connections(config.max_connections)
                .acquire_timeout(config.acquire_timeout)
                .connect(&config.database_url),
        )
        .await
        .map_err(|_| Error::ConnectionTimeout)??;
        Ok(Self { pool })
    }

    #[doc(hidden)]
    pub async fn connect_with_migrations(
        config: Config,
        migrations: &[Migration<'_>],
    ) -> Result<Self> {
        let client = Self::connect(config).await?;
        client.apply_migrations(migrations).await?;
        Ok(client)
    }

    #[doc(hidden)]
    pub async fn apply_migrations(&self, migrations: &[Migration<'_>]) -> Result<()> {
        validate_migrations(migrations)?;
        for (index, migration) in migrations.iter().enumerate() {
            let mut transaction = self.pool.begin().await?;
            sqlx::query("SELECT pg_advisory_xact_lock($1)")
                .bind(MIGRATION_LOCK_ID)
                .execute(&mut *transaction)
                .await?;

            ensure_migration_table(&mut transaction).await?;
            let applied = read_applied_migrations(&mut transaction).await?;
            validate_database_migrations(migrations, &applied)?;

            if let Some(checksum) = applied.get(migration.version) {
                if checksum != &migration_checksum(migration.sql) {
                    return Err(Error::MigrationChecksumMismatch(
                        migration.version.to_owned(),
                    ));
                }
                transaction.commit().await?;
                continue;
            }
            if migrations[..index]
                .iter()
                .any(|previous| !applied.contains_key(previous.version))
            {
                return Err(Error::InvalidMigration(format!(
                    "migration `{}` cannot run before earlier versions",
                    migration.version
                )));
            }

            sqlx::raw_sql(migration.sql)
                .execute(&mut *transaction)
                .await?;
            sqlx::query(
                "INSERT INTO \"_rustprisma_migrations\" (version, checksum) VALUES ($1, $2)",
            )
            .bind(migration.version)
            .bind(migration_checksum(migration.sql))
            .execute(&mut *transaction)
            .await?;
            transaction.commit().await?;
        }
        Ok(())
    }

    pub fn from_pool(pool: PgPool) -> Self {
        Self { pool }
    }

    pub(crate) fn pool(&self) -> &PgPool {
        &self.pool
    }

    pub async fn ping(&self) -> Result<()> {
        sqlx::query("SELECT 1").execute(&self.pool).await?;
        Ok(())
    }

    pub async fn close(&self) {
        self.pool.close().await;
    }

    #[doc(hidden)]
    pub fn model<T>(
        &self,
        table: &'static str,
        columns: &'static [&'static str],
    ) -> ModelClient<'_, T> {
        ModelClient::new(self, table, columns)
    }
}

const MIGRATION_LOCK_ID: i64 = 0x5255_5354_5052_4953;

async fn ensure_migration_table(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<()> {
    let table_exists = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM information_schema.tables WHERE table_schema = current_schema() AND table_name = '_rustprisma_migrations')",
    )
    .fetch_one(&mut **transaction)
    .await?;
    let has_application_objects = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = current_schema() AND c.relkind IN ('r', 'p', 'v', 'm', 'S', 'f') AND c.relname <> '_rustprisma_migrations') OR EXISTS (SELECT 1 FROM pg_type t JOIN pg_namespace n ON n.oid = t.typnamespace WHERE n.nspname = current_schema() AND t.typtype = 'e')",
    )
    .fetch_one(&mut **transaction)
    .await?;

    if !table_exists && has_application_objects {
        return Err(Error::UntrackedDatabase);
    }
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS \"_rustprisma_migrations\" (version TEXT PRIMARY KEY, checksum TEXT NOT NULL, applied_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP)",
    )
    .execute(&mut **transaction)
    .await?;

    let applied_count =
        sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM \"_rustprisma_migrations\"")
            .fetch_one(&mut **transaction)
            .await?;
    if applied_count == 0 && has_application_objects {
        return Err(Error::UntrackedDatabase);
    }
    Ok(())
}

async fn read_applied_migrations(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<std::collections::BTreeMap<String, String>> {
    let rows = sqlx::query_as::<_, (String, String)>(
        "SELECT version, checksum FROM \"_rustprisma_migrations\" ORDER BY version",
    )
    .fetch_all(&mut **transaction)
    .await?;
    Ok(rows.into_iter().collect())
}

fn validate_migrations(migrations: &[Migration<'_>]) -> Result<()> {
    let mut previous = None;
    for migration in migrations {
        if migration.version.is_empty() || migration.sql.trim().is_empty() {
            return Err(Error::InvalidMigration(
                "versions and SQL bodies must not be empty".to_owned(),
            ));
        }
        if previous.is_some_and(|version: &str| version >= migration.version) {
            return Err(Error::InvalidMigration(
                "versions must be unique and sorted in ascending order".to_owned(),
            ));
        }
        previous = Some(migration.version);
    }
    Ok(())
}

fn validate_database_migrations(
    migrations: &[Migration<'_>],
    applied: &std::collections::BTreeMap<String, String>,
) -> Result<()> {
    for (version, checksum) in applied {
        let migration = migrations
            .iter()
            .find(|migration| migration.version == version)
            .ok_or_else(|| Error::UnknownMigration(version.clone()))?;
        if checksum != &migration_checksum(migration.sql) {
            return Err(Error::MigrationChecksumMismatch(version.clone()));
        }
    }
    let mut missing_version_seen = false;
    for migration in migrations {
        if applied.contains_key(migration.version) {
            if missing_version_seen {
                return Err(Error::InvalidMigration(
                    "database migration history is not a continuous prefix".to_owned(),
                ));
            }
        } else {
            missing_version_seen = true;
        }
    }
    Ok(())
}

fn migration_checksum(sql: &str) -> String {
    let normalized_sql = sql.replace("\r\n", "\n").replace('\r', "\n");
    format!("{:x}", Sha256::digest(normalized_sql.as_bytes()))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::time::Duration;

    use super::{
        Config, Error, Migration, migration_checksum, validate_database_migrations,
        validate_migrations,
    };

    #[test]
    fn config_debug_redacts_database_url() {
        let config = Config::new("postgres://user:secret@example.com/app");
        let debug = format!("{config:?}");

        assert!(!debug.contains("secret"));
        assert!(debug.contains("<redacted>"));
    }

    #[test]
    fn missing_environment_variable_does_not_expose_a_connection_string() {
        let error = Config::from_env("RUSTPRISMA_TEST_MISSING_DATABASE_URL").unwrap_err();

        assert!(matches!(&error, Error::MissingEnvironmentVariable(_)));
        assert!(!error.to_string().contains("postgres://"));
    }

    #[test]
    fn pool_configuration_clamps_invalid_connection_count() {
        let config = Config::new("postgres://localhost/test")
            .max_connections(0)
            .connect_timeout(Duration::from_secs(4))
            .acquire_timeout(Duration::from_secs(2));
        let debug = format!("{config:?}");

        assert!(debug.contains("max_connections: 1"));
        assert!(debug.contains("connect_timeout: 4s"));
        assert!(debug.contains("2s"));
    }

    #[test]
    fn minimum_connections_never_exceeds_the_maximum() {
        let config = Config::new("postgres://localhost/test").pool_limits(5, 2);
        let debug = format!("{config:?}");

        assert!(debug.contains("min_connections: 2"));
        assert!(debug.contains("max_connections: 2"));
    }

    #[test]
    fn migration_versions_must_be_nonempty_unique_and_sorted() {
        let migrations = [
            Migration::new("0001", "SELECT 1;", false),
            Migration::new("0002", "SELECT 2;", true),
        ];
        assert!(validate_migrations(&migrations).is_ok());

        let unsorted = [
            Migration::new("0002", "SELECT 2;", false),
            Migration::new("0001", "SELECT 1;", false),
        ];
        assert!(matches!(
            validate_migrations(&unsorted),
            Err(Error::InvalidMigration(_))
        ));
    }

    #[test]
    fn migration_history_rejects_unknown_versions_and_changed_sql() {
        let migration = Migration::new("0001", "SELECT 1;", false);
        let unknown = BTreeMap::from([("0002".to_owned(), migration_checksum("SELECT 2;"))]);
        assert!(matches!(
            validate_database_migrations(&[migration], &unknown),
            Err(Error::UnknownMigration(version)) if version == "0002"
        ));

        let changed = BTreeMap::from([("0001".to_owned(), migration_checksum("SELECT 2;"))]);
        assert!(matches!(
            validate_database_migrations(&[migration], &changed),
            Err(Error::MigrationChecksumMismatch(version)) if version == "0001"
        ));
    }

    #[test]
    fn migration_history_rejects_gaps() {
        let migrations = [
            Migration::new("0001", "SELECT 1;", false),
            Migration::new("0002", "SELECT 2;", false),
            Migration::new("0003", "SELECT 3;", false),
        ];
        let applied = BTreeMap::from([
            ("0001".to_owned(), migration_checksum("SELECT 1;")),
            ("0003".to_owned(), migration_checksum("SELECT 3;")),
        ]);

        assert!(matches!(
            validate_database_migrations(&migrations, &applied),
            Err(Error::InvalidMigration(_))
        ));
    }

    #[test]
    fn migration_checksum_is_independent_of_line_endings() {
        assert_eq!(
            migration_checksum("CREATE TABLE example (id INT);\n"),
            migration_checksum("CREATE TABLE example (id INT);\r\n")
        );
    }
}
