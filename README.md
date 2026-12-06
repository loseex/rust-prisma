# RustPrisma

RustPrisma is a schema-first Rust ORM with a Prisma-inspired DSL. The current MVP provides a PostgreSQL client, schema validation, deterministic Rust generation, and a typed async CRUD/query API.

## Requirements

- Rust 1.85 or newer (Edition 2024)
- PostgreSQL
- Tokio runtime supplied by the application

## Quick start

Add the library to an application and place a schema at `prisma/schema.prisma`:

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

Install and run the CLI from this workspace:

```text
cargo run -p rustprisma-cli -- validate --schema prisma/schema.prisma
cargo run -p rustprisma-cli -- generate --schema prisma/schema.prisma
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
| Code generation and CLI | `validate` and `generate` |
| Database | PostgreSQL only |
| CRUD / queries | Generated single and bulk create/update/delete; find-by-primary-key, find-first/find-many/count and typed filters |
| Relations | Schema references validated; relation loading and nested writes are not implemented |
| MySQL / SQLite | Not implemented |
| Migrations / introspection | Not implemented |

This is not full Prisma compatibility. Unsupported syntax or database providers must fail validation rather than be silently treated as supported. Generated output is deterministic and should not be edited by hand.

## Workspace

- `rust-prisma`: public facade, PostgreSQL runtime and query API
- `crates/rustprisma-schema`: lexer, parser, AST, diagnostics and validator
- `crates/rustprisma-generator`: deterministic Rust source generator
- `crates/rustprisma-cli`: `rustprisma` binary

Run checks with `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace`.