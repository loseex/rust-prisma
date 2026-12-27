#![doc = include_str!("../docs/api.md")]

mod query;
mod value;

use std::{fmt, time::Duration};

use sqlx::{PgPool, postgres::PgPoolOptions};

pub use chrono;
pub use query::{
    Field, Filter, FindFirstQuery, FindManyQuery, ModelClient, ModelMetadata, NoInclude, OrderBy,
    RelationInclude, RelationMetadata, RelationOperation, RelationWrite,
};
pub use rust_decimal;
pub use rustprisma_generator::{GeneratedFiles, generate};
pub use rustprisma_schema::{
    Diagnostic, Schema, Value as SchemaValue, parse, parse_and_validate, validate,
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
}

pub type Result<T> = std::result::Result<T, Error>;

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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::{Config, Error};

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
}
