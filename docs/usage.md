# Using RustPrisma in an application

This guide covers adding RustPrisma to an existing Cargo project, validating a schema, creating and applying versioned PostgreSQL migrations, and connecting to the generated client.

## Requirements

- Rust 1.85 or newer (Edition 2024).
- An existing PostgreSQL database and a Tokio runtime in the application.

## Add dependencies

Add RustPrisma and its runtime dependencies to the application's `Cargo.toml`:

```toml
[dependencies]
rust-prisma = "0.1.0"
sqlx = { version = "0.8.6", default-features = false, features = ["chrono", "json", "macros", "postgres", "runtime-tokio-rustls", "rust_decimal"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

Generated code refers directly to the `sqlx` crate for PostgreSQL row and enum derives. If the schema uses `DateTime` or `LocalDateTime`, add a direct dependency on `chrono`; `Decimal` and `Json` fields also require direct dependencies on `rust_decimal` and `serde_json`, respectively. Generated fields reference those crate names. For example, add only the entries matching the scalar types in your schema:

```toml
chrono = { version = "0.4", features = ["serde"] }
rust_decimal = { version = "1", features = ["serde"] }
serde_json = "1"
```

Install the latest CLI version published on crates.io:

```text
cargo install rustprisma-cli
```

To install the currently published `0.1.0` release specifically:

```text
cargo install rustprisma-cli@0.1.0
```

The installed executable is named `rustprisma`. During CLI development, you can instead install it from a local checkout:

```text
cargo install --path ../rust-prisma/crates/rustprisma-cli
```

Or run it directly from the checkout without installing:

```text
cargo run --manifest-path ../rust-prisma/Cargo.toml -p rustprisma-cli -- validate --schema prisma/schema.prisma
```

## Define the schema and generate the client

Create `prisma/schema.prisma` in the application. This example describes a one-to-many `User`/`Post` relation:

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
  id    Int    @id @default(autoincrement())
  email String @unique
  name  String?
  posts Post[]
}

model Post {
  id       Int    @id @default(autoincrement())
  title    String
  authorId Int
  author   User   @relation(fields: [authorId], references: [id])
}
```

The configured output path is resolved relative to the schema file's directory. With this layout it generates modules under `src/generated`. Validate the schema and generate the Rust client:

```text
rustprisma validate --schema prisma/schema.prisma
rustprisma generate --schema prisma/schema.prisma
```

`rustprisma migrate` creates a versioned migration and schema snapshot under `prisma/migrations`, applies pending migrations to the configured database, and refreshes the generated Rust source. `generate` also embeds the migration history in `src/generated/mod.rs` without connecting to PostgreSQL. Keep generated files and migration directories under source control; do not edit generated Rust files by hand.

### Start from an existing database

If the database already defines the schema, keep the `generator` and `datasource` blocks in `prisma/schema.prisma` and run:

```text
rustprisma introspect --schema prisma/schema.prisma
```

The command resolves `url = env("NAME")` from the process environment (and optionally `.env` in the current working directory), reads PostgreSQL's current schema in a read-only transaction, then replaces the file's models and enums while preserving its generator/datasource properties. Review the result, then run `validate` and `generate`. Introspection does not create, alter, or otherwise write to the database, and it does not create a migration-history baseline; pending embedded migrations remain subject to the normal untracked-database safety check.

## Prepare PostgreSQL

`rustprisma migrate` uses the latest saved schema snapshot as the previous version and generates SQL for the current schema. It creates tables, columns, PostgreSQL enums, primary/unique/foreign-key constraints, and supported defaults. Each migration runs transactionally and is recorded with a version and SHA-256 checksum. Generated `PrismaClient::connect` automatically applies any embedded migrations not yet recorded, so deploy the updated generated source and migration files together.

The migrator will not adopt a database that already contains application tables or enum types without a RustPrisma migration history; it stops without changing those objects. Start with an empty schema, or establish a migration baseline separately before using automatic migration startup. Destructive diffs such as dropping models/fields, changing types, or tightening nullability are blocked unless explicitly authorized with `rustprisma migrate --force`. The flag does not bypass the untracked-database safety check. Removing enum labels, changing identity generation, adding a required column without a default/backfill, and `cuid()` defaults need a manual migration.

Introspection reads base tables, scalar columns, PostgreSQL enums, primary/unique constraints, and supported foreign keys in the connection's current schema. Tables must have one scalar primary key; composite keys, unsupported column types/default expressions, foreign keys to another schema, views, and non-unique indexes are not represented and may cause the command to fail or be omitted. The command replaces schema contents only after the collected output parses and validates successfully.

Put the connection string in the process environment, or in a local `.env` file in the process working directory:

```dotenv
DATABASE_URL=postgres://postgres:password@localhost:5432/app_db
```

Run the migration command from the application directory, where it can read `DATABASE_URL`:

```text
rustprisma migrate --schema prisma/schema.prisma
```

This creates and applies the initial migration on an empty schema, then regenerates the client with its migration history embedded.

Do not commit `.env` or credentials. `Config::from_env("DATABASE_URL")` optionally loads `.env`; alternatively, construct `Config` with a URL from your own configuration system. Connection pool limits and timeouts are configurable; see the [API reference](api.md#connection).

## Include the generated module and query

Declare the generated module in the application (for example, in `src/main.rs`):

```rust,ignore
mod generated;

use rustprisma::{Config, Result};

#[tokio::main]
async fn main() -> Result<()> {
    let db = generated::PrismaClient::connect(Config::from_env("DATABASE_URL")?).await?;

    let users = db
        .user()
        .find_many()
        .include(generated::user::UserInclude::new().posts())
        .exec()
        .await?;

    for user in users {
        println!("{} has {} posts", user.user.email, user.posts.len());
    }

    db.close().await;
    Ok(())
}
```

The base record is available as `user.user`, and an included relation is available under its schema field name (`user.posts` here). The include loader batches related-record queries and currently supports one level. Migrations are complete before `PrismaClient::connect` returns. See the [API reference](api.md) for filters, CRUD, and transactional nested relation writes.

## Supported scope

RustPrisma supports typed CRUD and queries, one-hop `include`, transactional nested relation writes, versioned PostgreSQL migrations, and read-only PostgreSQL introspection for the supported catalog subset. Many-to-many associations use an explicit join model; they are not exposed as direct, flattened relation fields. Composite primary keys, composite relation keys, and non-PostgreSQL providers are not supported. See the [schema reference](schema.md) for the accepted DSL and constraints.