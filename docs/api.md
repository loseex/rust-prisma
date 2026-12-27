# RustPrisma API

RustPrisma is a schema-first asynchronous ORM facade. The current runtime supports PostgreSQL through SQLx and expects the application to provide an active Tokio runtime.

## Connection

`Config::from_env("DATABASE_URL")` optionally loads `.env` from the process working directory, then reads the named environment variable. `Config` can also be constructed directly with `Config::new(url)`. `min_connections` and `max_connections` configure pool bounds; `connect_timeout` bounds initial pool creation, and `acquire_timeout` controls later waits for a pooled connection. The database URL is redacted from `Debug` output.

Generated schemas expose a `PrismaClient` wrapper:

```rust,ignore
let db = generated::PrismaClient::connect(
    rustprisma::Config::from_env("DATABASE_URL")?,
)
.await?;
```

The generated client's `connect` applies every embedded migration not recorded in the database before returning. Migration versions and SHA-256 checksums are recorded in `_rustprisma_migrations`; the runner serializes concurrent startups with a PostgreSQL advisory lock and applies each migration transactionally. The lower-level `Client::connect` has no generated schema history and does not apply migrations.

## Schema introspection

The CLI command `rustprisma introspect --schema <PATH>` reads catalog metadata from PostgreSQL's current schema in a read-only transaction. It replaces that file's models and enums after successful generation and validation, while preserving the generator and datasource blocks. It does not modify database objects; supported catalog objects and current limits are described in the [usage guide](usage.md#start-from-an-existing-database).

## Queries

Generated field constants carry Rust types and SQL column names. A query is composed before `exec().await`:

```rust,ignore
let users = db
    .user()
    .find_many()
    .filter(generated::user::email.eq("dev@example.com"))
    .order_by(generated::user::created_at.desc())
    .limit(50)
    .offset(0)
    .exec()
    .await?;
```

Filters support comparisons, `in_values`, `not_in`, string `contains`/`starts_with`/`ends_with`, `is_null`, and logical `and`, `or`, and `negate`. Values are bound parameters; table and column identifiers are quoted separately. Empty `in_values` matches no rows, while empty `not_in` matches all rows.

## Relations

Generated clients support one-hop eager loading for validated one-to-one and one-to-many relations. Select relation fields with the model's include builder:

```rust,ignore
let users = db
    .user()
    .find_many()
    .include(generated::user::UserInclude::new().posts())
    .exec()
    .await?;
```

The result is `Vec<UserWithRelations>`; each item contains the base record in `.user` and the selected relation in `.posts`. Each selected relation is loaded in a batched query. Explicit join models can be included as ordinary one-to-many relations; include does not yet recursively load through the join model.

## Nested writes

Generated model clients expose `create_with_relations` and `update_with_relations`. Build relation operations with the generated nested-write types; all parent and related-record changes execute in one PostgreSQL transaction and roll back together if any operation fails:

```rust,ignore
let relations = generated::user::UserNestedWrites::new().posts(
    generated::post::PostNestedWrite::Create(generated::post::PostNestedCreate::new(
        generated::post::PostNestedCreateData {
            title: "Nested post".to_owned(),
        },
    )),
);
let user = db
    .user()
    .create_with_relations(
        generated::user::UserNestedCreateData {
            email: "dev@example.com".to_owned(),
            name: None,
        },
        relations,
    )
    .await?;
```

Relation operations support `Create`, `Connect`, `Disconnect`, `Update`, and `Delete`. Disconnect removes only the relation and is rejected for required foreign keys; list-side disconnect needs the related record ID. A many-to-many association can be written through an explicit join model using nested operations on each side.

## CRUD

Generated model clients provide `find_unique` by primary key, `find_first`, `find_many`, `count`, `create`, `create_many`, `update`, `update_many`, `delete`, and `delete_many`. Bulk update/delete require an explicit typed `Filter`; empty bulk inserts return zero, and an empty update payload is a no-op. Update payload fields are optional; nullable fields use nested `Option` so callers can distinguish “unchanged” from “set to NULL”.

All fallible database operations return `rustprisma::Result<T>`. SQLx errors remain available as the source of `Error::Database`; connection-timeout and missing-environment-variable errors avoid embedding credentials.

## Current boundaries

This MVP supports only PostgreSQL. Introspection supports a catalog subset and rejects composite keys, unsupported types/defaults, and cross-schema foreign keys. Composite relation keys and composite primary keys are not supported. Destructive schema changes require `rustprisma migrate --force`; unsupported transformations require a manual migration. Existing databases with untracked application objects are rejected rather than adopted automatically. Eager loading remains one hop; explicit join models are not flattened into direct many-to-many fields. See `README.md` and `schema.md` for the supported DSL subset.