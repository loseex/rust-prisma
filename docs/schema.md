# Supported schema subset

The parser accepts `generator`, `datasource`, `model`, and `enum` blocks; scalar fields, nullable fields, relation lists, comments, and field/model attributes are parsed into a span-aware AST.

The MVP validator supports PostgreSQL only. Supported field attributes are `@id`, `@unique`, `@default`, `@map`, `@updatedAt`, and `@relation`; supported model attributes are `@@unique` and `@@map`. Default functions recognized by the schema engine are `autoincrement()`, `now()`, `uuid()`, and `cuid()`.

Current generator/runtime constraints:

- Every model must have exactly one field-level `@id`; composite `@@id` is rejected.
- Relation foreign-key declarations and inverse fields are validated. Generated clients support one-hop eager loading with `include` and transactional nested `create`, `connect`, `disconnect`, `update`, and `delete` operations for one-to-one and one-to-many relations. Explicit join models can represent many-to-many associations; implicit join tables are not supported.
- Scalar list fields, custom database attributes, and providers other than `postgresql` are rejected.
- `DateTime` is represented as `chrono::DateTime<chrono::Utc>` and is intended for PostgreSQL `TIMESTAMPTZ`; `Decimal` uses `rust_decimal::Decimal` and PostgreSQL `NUMERIC`.
- PostgreSQL enum types must already exist in the database; migration generation is not part of this MVP.
- The CLI currently implements `validate` and `generate`. Migration and introspection commands are not available.
- `connect_timeout` bounds initial pool creation; `acquire_timeout` controls later waits for a pooled connection.

Diagnostics are displayed as `file:line:column: message`. The generator emits ordinary Rust source; generated files do not require proc macros beyond normal SQLx derive support.