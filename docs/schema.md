# Supported schema subset

The parser accepts `generator`, `datasource`, `model`, and `enum` blocks; scalar fields, nullable fields, relation lists, comments, and field/model attributes are parsed into a span-aware AST.

The MVP validator supports PostgreSQL only. Supported field attributes are `@id`, `@unique`, `@default`, `@map`, `@updatedAt`, and `@relation`; supported model attributes are `@@unique` and `@@map`. Default functions recognized by the schema engine are `autoincrement()`, `now()`, `uuid()`, and `cuid()`.

Current generator/runtime constraints:

- Every model must have exactly one field-level `@id`; composite `@@id` is rejected.
- Relation foreign-key declarations and inverse fields are validated. Generated clients support one-hop eager loading with `include` and transactional nested `create`, `connect`, `disconnect`, `update`, and `delete` operations for one-to-one and one-to-many relations. Explicit join models can represent many-to-many associations; implicit join tables are not supported.
- Scalar list fields, custom database attributes, and providers other than `postgresql` are rejected.
- `DateTime` is represented as `chrono::DateTime<chrono::Utc>` and maps to PostgreSQL `TIMESTAMPTZ`. `LocalDateTime` is represented as `chrono::NaiveDateTime` and maps to `TIMESTAMP WITHOUT TIME ZONE`; PostgreSQL introspection uses it for `timestamp` columns. `Decimal` uses `rust_decimal::Decimal` and PostgreSQL `NUMERIC`.
- `rustprisma migrate` creates versioned SQL and schema snapshots under `prisma/migrations`, applies pending migrations, and refreshes generated Rust code. Generated `PrismaClient::connect` automatically applies embedded pending migrations. Declared `onDelete`/`onUpdate` referential actions are emitted on generated foreign-key constraints.
- Destructive diffs (such as dropping a table/column or changing a column type) require `migrate --force`. Removing or reordering PostgreSQL enum labels, using a newly added label as a default in the same migration, changing identity generation, adding a required column without a default/backfill, and `cuid()` SQL defaults require a manual migration.
- A database containing application objects but no RustPrisma migration history is rejected without changes; existing databases must be migrated/baselined separately before automatic migrations can run.
- The CLI implements `validate`, `generate`, `migrate`, and read-only PostgreSQL `introspect`. Introspection replaces the models/enums in the schema file after validating generated output; it supports only the current schema's supported catalog subset. Composite keys, unsupported types/defaults, and cross-schema foreign keys are rejected.
- `connect_timeout` bounds initial pool creation; `acquire_timeout` controls later waits for a pooled connection.

Diagnostics are displayed as `file:line:column: message`. The generator emits ordinary Rust source; generated files do not require proc macros beyond normal SQLx derive support.