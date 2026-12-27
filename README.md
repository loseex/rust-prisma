# RustPrisma

RustPrisma is a schema-first Rust ORM with a Prisma-inspired DSL. It provides a PostgreSQL client, schema validation, deterministic Rust generation, versioned schema migrations, and a typed async CRUD/query API.

For setup and use from a separate Cargo application, see the [application usage guide](docs/usage.md).

## Requirements

- Rust 1.85 or newer (Edition 2024)
- PostgreSQL
- Tokio runtime supplied by the application

## Quick start

Add the library to your application with `rust-prisma = "0.2.0"` in `Cargo.toml`, then place a schema at `prisma/schema.prisma`:

```prisma
generator client {
  provider = "rustprisma"
  output   = "../src/generated"
}

datasource db {
  provider = "postgresql"
  url      = env("DATABASE_URL")
}

model User {
  id    Int     @id @default(autoincrement())
  email String  @unique
  name  String?
}
```

Install the CLI from crates.io; this provides the `rustprisma` command:

```text
cargo install rustprisma-cli
```

Validate the schema, create and apply its initial migration, then generate Rust source (see the [usage guide](docs/usage.md) for details):

```text
rustprisma validate --schema prisma/schema.prisma
rustprisma migrate --schema prisma/schema.prisma
rustprisma generate --schema prisma/schema.prisma
```

Include the generated module in the application and use the query builder:

```rust,ignore
mod generated;

use rustprisma::{Config, Result};

async fn load_users() -> Result<()> {
    let db = generated::PrismaClient::connect(Config::from_env("DATABASE_URL")?).await?;
    let users = db
        .user()
        .find_many()
        .filter(generated::user::email.eq("dev@example.com"))
        .order_by(generated::user::id.desc())
        .limit(50)
        .exec()
        .await?;
    println!("{} users", users.len());
    db.close().await;
    Ok(())
}
```

`Config::from_env` optionally loads `.env` from the process working directory. Do not commit `.env`; database URLs are redacted from `Config` debug output.

Pool sizing is configured with `min_connections`/`max_connections`; `connect_timeout` bounds initial pool creation, while `acquire_timeout` bounds waiting for a pooled connection.

## Current support

| Area | MVP status |
| --- | --- |
| Schema DSL, diagnostics, validation | Implemented subset; see [schema reference](docs/schema.md) |
| Code generation and CLI | `validate`, `generate`, `migrate`, and `introspect` |
| Database | PostgreSQL only |
| CRUD / queries | Generated single and bulk create/update/delete; find-by-primary-key, find-first/find-many/count and typed filters |
| Relations | Validated relations, one-hop `include`, and transactional nested `create`/`connect`/`disconnect`/`update`/`delete`; explicit join models are used for many-to-many relations |
| MySQL / SQLite | Not implemented |
| Migrations | Versioned PostgreSQL SQL; pending migrations run on generated `PrismaClient::connect` |
| Introspection | Read-only PostgreSQL tables, scalar columns, enums, keys, and supported foreign keys |

This is not full Prisma compatibility. Unsupported syntax or database providers must fail validation rather than be silently treated as supported. Generated output is deterministic and should not be edited by hand.

Relations are loaded one level at a time; explicit join models are not flattened into direct many-to-many fields. Composite primary keys and composite relation keys are not supported. See the [API reference](docs/api.md) and [schema reference](docs/schema.md) for details.

`rustprisma migrate` compares the schema with its latest migration snapshot, writes a versioned SQL migration, applies pending migrations to `DATABASE_URL`, and refreshes the generated client. Destructive changes require `--force`; existing databases with application objects but no RustPrisma migration history are rejected without changes.

`rustprisma introspect` reads the current PostgreSQL schema using the datasource URL and replaces the models/enums in the specified schema file while preserving its generator and datasource blocks. It does not modify the database. Composite keys, unsupported PostgreSQL types/defaults, and foreign keys outside the current schema are rejected; see the [usage guide](docs/usage.md).

For an existing database, run `rustprisma introspect --schema prisma/schema.prisma` before validation/generation to build the model definitions from its current PostgreSQL schema. Do not run this step against an empty database.

## Workspace

- `rust-prisma`: public facade, PostgreSQL runtime and query API
- `crates/rustprisma-schema`: lexer, parser, AST, diagnostics and validator
- `crates/rustprisma-generator`: deterministic Rust source generator
- `crates/rustprisma-cli`: `rustprisma` binary

Run checks with `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`.