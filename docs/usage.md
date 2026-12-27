# Using RustPrisma in an application

This guide covers adding RustPrisma to an existing Cargo project, validating a schema, generating its Rust client, and connecting to PostgreSQL. RustPrisma currently targets PostgreSQL and does not create or migrate database objects.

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

Generated code refers directly to the `sqlx` crate for PostgreSQL row and enum derives. If the schema uses `DateTime`, `Decimal`, or `Json` fields, also add direct dependencies on `chrono`, `rust_decimal`, or `serde_json`, respectively; generated fields reference those crate names. For example, add only the entries matching the scalar types in your schema:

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

The configured output path is resolved relative to the schema file's directory. With this layout it generates modules under `src/generated`. Validate and generate after changing the schema:

```text
rustprisma validate --schema prisma/schema.prisma
rustprisma generate --schema prisma/schema.prisma
```

The generator writes ordinary Rust source, including `src/generated/mod.rs`. Keep generated files under source control if desired, but do not edit them by hand; regenerate after schema changes.

## Prepare PostgreSQL

RustPrisma does not generate migrations or create tables, indexes, or enum types. Create and update database objects using your migration tool or SQL before running the application. Field `@map`/model `@@map` names and PostgreSQL column types must match the generated schema. PostgreSQL enum types must already exist and use the schema's exact enum labels.

Put the connection string in the process environment, or in a local `.env` file in the process working directory:

```dotenv
DATABASE_URL=postgres://postgres:password@localhost:5432/app_db
```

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

The base record is available as `user.user`, and an included relation is available under its schema field name (`user.posts` here). The include loader batches related-record queries and currently supports one level. See the [API reference](api.md) for filters, CRUD, and transactional nested relation writes.

## Supported scope

RustPrisma supports typed CRUD and queries, one-hop `include`, and transactional nested relation writes for supported one-to-one and one-to-many relations. Many-to-many associations use an explicit join model; they are not exposed as direct, flattened relation fields. Composite primary keys, composite relation keys, migrations, introspection, and non-PostgreSQL providers are not supported. See the [schema reference](schema.md) for the accepted DSL and constraints.