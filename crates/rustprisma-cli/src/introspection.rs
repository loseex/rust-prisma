use std::collections::{BTreeMap, BTreeSet};

use rustprisma::{
    NamedBlock, Schema, SchemaValue,
    sqlx::{self, PgPool, Row, postgres::PgPoolOptions},
};

#[derive(Default)]
struct Catalog {
    namespace: String,
    enums: BTreeMap<String, Vec<String>>,
    tables: BTreeMap<String, Table>,
}

#[derive(Default)]
struct Table {
    columns: Vec<Column>,
    primary_key: Vec<String>,
    unique_constraints: Vec<Constraint>,
    foreign_keys: Vec<ForeignKey>,
}

struct Column {
    name: String,
    data_type: String,
    udt_name: String,
    nullable: bool,
    default: Option<String>,
    identity: bool,
    identity_generation: Option<String>,
}

struct Constraint {
    name: String,
    columns: Vec<String>,
}

struct ForeignKey {
    name: String,
    columns: Vec<String>,
    target_schema: String,
    target_table: String,
    target_columns: Vec<String>,
    on_delete: String,
    on_update: String,
}

struct Relation {
    source_field: String,
    target_field: String,
    local_field: String,
    referenced_field: String,
    source_table: String,
    target_table: String,
    relation_name: String,
    owner_optional: bool,
    inverse_list: bool,
    on_delete: &'static str,
    on_update: &'static str,
}

pub async fn introspect(schema: &Schema) -> Result<String, String> {
    let url = database_url(schema)?;
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .map_err(|error| format!("cannot connect to PostgreSQL: {error}"))?;
    let catalog = load_catalog(&pool).await?;
    pool.close().await;
    catalog.render(schema)
}

fn database_url(schema: &Schema) -> Result<String, String> {
    let datasource = schema
        .datasource
        .as_ref()
        .ok_or_else(|| "schema must contain a datasource block for introspection".to_owned())?;
    let provider = datasource
        .properties
        .iter()
        .find(|property| property.name == "provider")
        .map(|property| &property.value);
    if !matches!(provider, Some(SchemaValue::String(value)) if value == "postgresql") {
        return Err("introspection currently supports only PostgreSQL".to_owned());
    }
    let url = datasource
        .properties
        .iter()
        .find(|property| property.name == "url")
        .map(|property| &property.value)
        .ok_or_else(|| "datasource is missing its `url` property".to_owned())?;
    match url {
        SchemaValue::String(url) => Ok(url.clone()),
        SchemaValue::Call { name, arguments }
            if name == "env" && matches!(arguments.as_slice(), [SchemaValue::String(_)]) =>
        {
            if let Err(error) = dotenvy::dotenv()
                && !matches!(error, dotenvy::Error::Io(ref io_error) if io_error.kind() == std::io::ErrorKind::NotFound)
            {
                return Err("failed to load the local .env file".to_owned());
            }
            let SchemaValue::String(variable) = &arguments[0] else {
                unreachable!();
            };
            std::env::var(variable)
                .map_err(|_| format!("required environment variable `{variable}` is not set"))
        }
        _ => Err("datasource `url` must be a string or `env(\"NAME\")`".to_owned()),
    }
}

async fn load_catalog(pool: &PgPool) -> Result<Catalog, String> {
    let mut transaction = pool
        .begin()
        .await
        .map_err(|error| format!("cannot begin read-only introspection: {error}"))?;
    sqlx::query("SET TRANSACTION READ ONLY")
        .execute(&mut *transaction)
        .await
        .map_err(|error| format!("cannot make introspection read-only: {error}"))?;

    let result = load_catalog_in_transaction(&mut transaction).await;
    match result {
        Ok(catalog) => {
            transaction
                .commit()
                .await
                .map_err(|error| format!("cannot finish introspection transaction: {error}"))?;
            Ok(catalog)
        }
        Err(error) => {
            let _ = transaction.rollback().await;
            Err(error)
        }
    }
}

async fn load_catalog_in_transaction(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
) -> Result<Catalog, String> {
    let namespace: String = sqlx::query("SELECT current_schema() AS schema_name")
        .fetch_one(&mut **transaction)
        .await
        .map_err(|error| format!("cannot determine the PostgreSQL schema: {error}"))?
        .try_get("schema_name")
        .map_err(|error| format!("cannot decode the PostgreSQL schema name: {error}"))?;
    let mut catalog = Catalog {
        namespace,
        ..Catalog::default()
    };
    let table_rows = sqlx::query(
        "SELECT table_name FROM information_schema.tables \
         WHERE table_schema = current_schema() AND table_type = 'BASE TABLE' \
           AND table_name <> '_rustprisma_migrations' \
         ORDER BY table_name",
    )
    .fetch_all(&mut **transaction)
    .await
    .map_err(|error| format!("cannot read PostgreSQL tables: {error}"))?;
    for row in table_rows {
        let name: String = row
            .try_get("table_name")
            .map_err(|error| format!("cannot decode PostgreSQL table name: {error}"))?;
        catalog.tables.insert(name, Table::default());
    }
    if catalog.tables.is_empty() {
        return Err("no PostgreSQL tables were found in the current schema".to_owned());
    }

    let column_rows = sqlx::query(
        "SELECT table_name, column_name, data_type, udt_name, is_nullable, \
                column_default, is_identity, identity_generation \
         FROM information_schema.columns \
         WHERE table_schema = current_schema() \
         ORDER BY table_name, ordinal_position",
    )
    .fetch_all(&mut **transaction)
    .await
    .map_err(|error| format!("cannot read PostgreSQL columns: {error}"))?;
    for row in column_rows {
        let table_name: String = row
            .try_get("table_name")
            .map_err(|error| format!("cannot decode PostgreSQL column table: {error}"))?;
        let column = Column {
            name: row
                .try_get("column_name")
                .map_err(|error| format!("cannot decode PostgreSQL column name: {error}"))?,
            data_type: row
                .try_get("data_type")
                .map_err(|error| format!("cannot decode PostgreSQL column type: {error}"))?,
            udt_name: row
                .try_get("udt_name")
                .map_err(|error| format!("cannot decode PostgreSQL column type name: {error}"))?,
            nullable: row
                .try_get::<String, _>("is_nullable")
                .map_err(|error| format!("cannot decode PostgreSQL column nullability: {error}"))?
                == "YES",
            default: row
                .try_get("column_default")
                .map_err(|error| format!("cannot decode PostgreSQL column default: {error}"))?,
            identity: row
                .try_get::<String, _>("is_identity")
                .map_err(|error| format!("cannot decode PostgreSQL identity: {error}"))?
                == "YES",
            identity_generation: row.try_get("identity_generation").map_err(|error| {
                format!("cannot decode PostgreSQL identity generation: {error}")
            })?,
        };
        if let Some(table) = catalog.tables.get_mut(&table_name) {
            table.columns.push(column);
        }
    }

    let enum_rows = sqlx::query(
        "SELECT type.typname AS type_name, enum.enumlabel AS label \
         FROM pg_catalog.pg_type AS type \
         JOIN pg_catalog.pg_namespace AS namespace ON namespace.oid = type.typnamespace \
         JOIN pg_catalog.pg_enum AS enum ON enum.enumtypid = type.oid \
         WHERE namespace.nspname = current_schema() \
         ORDER BY type.typname, enum.enumsortorder",
    )
    .fetch_all(&mut **transaction)
    .await
    .map_err(|error| format!("cannot read PostgreSQL enums: {error}"))?;
    for row in enum_rows {
        let type_name: String = row
            .try_get("type_name")
            .map_err(|error| format!("cannot decode PostgreSQL enum name: {error}"))?;
        let label: String = row
            .try_get("label")
            .map_err(|error| format!("cannot decode PostgreSQL enum label: {error}"))?;
        catalog.enums.entry(type_name).or_default().push(label);
    }

    let constraint_rows = sqlx::query(
        "SELECT source.relname AS table_name, con.conname AS constraint_name, \
                con.contype::text AS constraint_type, \
                array_agg(attribute.attname::text ORDER BY key.ordinality) AS columns \
         FROM pg_catalog.pg_constraint AS con \
         JOIN pg_catalog.pg_class AS source ON source.oid = con.conrelid \
         JOIN pg_catalog.pg_namespace AS namespace ON namespace.oid = source.relnamespace \
         CROSS JOIN LATERAL unnest(con.conkey) WITH ORDINALITY AS key(attnum, ordinality) \
         JOIN pg_catalog.pg_attribute AS attribute \
           ON attribute.attrelid = source.oid AND attribute.attnum = key.attnum \
         WHERE namespace.nspname = current_schema() AND con.contype IN ('p', 'u') \
         GROUP BY source.relname, con.conname, con.contype \
         ORDER BY source.relname, con.conname",
    )
    .fetch_all(&mut **transaction)
    .await
    .map_err(|error| format!("cannot read PostgreSQL key constraints: {error}"))?;
    for row in constraint_rows {
        let table_name: String = row
            .try_get("table_name")
            .map_err(|error| format!("cannot decode key constraint table: {error}"))?;
        let name: String = row
            .try_get("constraint_name")
            .map_err(|error| format!("cannot decode key constraint name: {error}"))?;
        let kind: String = row
            .try_get("constraint_type")
            .map_err(|error| format!("cannot decode key constraint type: {error}"))?;
        let columns: Vec<String> = row
            .try_get("columns")
            .map_err(|error| format!("cannot decode key constraint columns: {error}"))?;
        if let Some(table) = catalog.tables.get_mut(&table_name) {
            if kind == "p" {
                table.primary_key = columns;
            } else {
                table.unique_constraints.push(Constraint { name, columns });
            }
        }
    }

    let foreign_key_rows = sqlx::query(
        "SELECT source.relname AS table_name, con.conname AS constraint_name, \
                target_namespace.nspname AS target_schema, target.relname AS target_table, \
                array_agg(source_attribute.attname::text ORDER BY source_key.ordinality) AS columns, \
                array_agg(target_attribute.attname::text ORDER BY source_key.ordinality) AS target_columns, \
                con.confdeltype::text AS on_delete, con.confupdtype::text AS on_update \
         FROM pg_catalog.pg_constraint AS con \
         JOIN pg_catalog.pg_class AS source ON source.oid = con.conrelid \
         JOIN pg_catalog.pg_namespace AS source_namespace ON source_namespace.oid = source.relnamespace \
         JOIN pg_catalog.pg_class AS target ON target.oid = con.confrelid \
         JOIN pg_catalog.pg_namespace AS target_namespace ON target_namespace.oid = target.relnamespace \
         CROSS JOIN LATERAL unnest(con.conkey) WITH ORDINALITY AS source_key(attnum, ordinality) \
         JOIN LATERAL unnest(con.confkey) WITH ORDINALITY AS target_key(attnum, ordinality) \
           ON target_key.ordinality = source_key.ordinality \
         JOIN pg_catalog.pg_attribute AS source_attribute \
           ON source_attribute.attrelid = source.oid AND source_attribute.attnum = source_key.attnum \
         JOIN pg_catalog.pg_attribute AS target_attribute \
           ON target_attribute.attrelid = target.oid AND target_attribute.attnum = target_key.attnum \
         WHERE source_namespace.nspname = current_schema() AND con.contype = 'f' \
         GROUP BY source.relname, con.conname, \
                  target_namespace.nspname, target.relname, con.confdeltype, con.confupdtype \
         ORDER BY source.relname, con.conname",
    )
    .fetch_all(&mut **transaction)
    .await
    .map_err(|error| format!("cannot read PostgreSQL foreign keys: {error}"))?;
    for row in foreign_key_rows {
        let table_name: String = row
            .try_get("table_name")
            .map_err(|error| format!("cannot decode foreign key table: {error}"))?;
        let foreign_key = ForeignKey {
            name: row
                .try_get("constraint_name")
                .map_err(|error| format!("cannot decode foreign key name: {error}"))?,
            columns: row
                .try_get("columns")
                .map_err(|error| format!("cannot decode foreign key columns: {error}"))?,
            target_schema: row
                .try_get("target_schema")
                .map_err(|error| format!("cannot decode foreign key target schema: {error}"))?,
            target_table: row
                .try_get("target_table")
                .map_err(|error| format!("cannot decode foreign key target table: {error}"))?,
            target_columns: row
                .try_get("target_columns")
                .map_err(|error| format!("cannot decode foreign key target columns: {error}"))?,
            on_delete: row
                .try_get("on_delete")
                .map_err(|error| format!("cannot decode foreign key delete action: {error}"))?,
            on_update: row
                .try_get("on_update")
                .map_err(|error| format!("cannot decode foreign key update action: {error}"))?,
        };
        if let Some(table) = catalog.tables.get_mut(&table_name) {
            table.foreign_keys.push(foreign_key);
        }
    }

    Ok(catalog)
}

impl Catalog {
    fn render(&self, schema: &Schema) -> Result<String, String> {
        let mut output = String::new();
        if let Some(generator) = &schema.generator {
            output.push_str(&render_named_block("generator", generator));
            output.push('\n');
        }
        if let Some(datasource) = &schema.datasource {
            output.push_str(&render_named_block("datasource", datasource));
            output.push('\n');
        }

        let mut model_names = BTreeMap::new();
        let mut seen_names = BTreeSet::new();
        for table_name in self.tables.keys() {
            let model_name = pascal_identifier(table_name, "Model")?;
            if !seen_names.insert(model_name.clone()) {
                return Err(format!(
                    "database table names collide after conversion to model names: `{model_name}`"
                ));
            }
            model_names.insert(table_name.clone(), model_name);
        }

        for (enum_name, values) in &self.enums {
            if !is_identifier(enum_name) {
                return Err(format!(
                    "PostgreSQL enum type `{enum_name}` cannot be represented as a schema identifier"
                ));
            }
            let mut variants = BTreeSet::new();
            for value in values {
                if !is_identifier(value) || !variants.insert(pascal_identifier(value, "Enum")?) {
                    return Err(format!(
                        "PostgreSQL enum `{enum_name}` has a label that cannot be represented safely: `{value}`"
                    ));
                }
            }
            output.push_str(&format!("enum {enum_name} {{\n"));
            for value in values {
                output.push_str(&format!("  {value}\n"));
            }
            output.push_str("}\n\n");
        }

        let mut field_names = BTreeMap::<String, BTreeMap<String, String>>::new();
        for (table_name, table) in &self.tables {
            if table.primary_key.len() != 1 {
                return Err(format!(
                    "table `{table_name}` must have exactly one primary-key column; composite or missing primary keys are not supported"
                ));
            }
            let mut names = BTreeMap::new();
            let mut used = BTreeSet::new();
            for column in &table.columns {
                let name = camel_identifier(&column.name, "field")?;
                if !used.insert(name.clone()) {
                    return Err(format!(
                        "columns in table `{table_name}` collide after conversion to schema fields: `{name}`"
                    ));
                }
                names.insert(column.name.clone(), name);
            }
            field_names.insert(table_name.clone(), names);
        }

        let relations = self.build_relations(&model_names, &field_names)?;
        for (table_name, table) in &self.tables {
            let model_name = &model_names[table_name];
            output.push_str(&format!("model {model_name} {{\n"));
            for column in &table.columns {
                let name = &field_names[table_name][&column.name];
                if column.identity_generation.as_deref() == Some("ALWAYS") {
                    return Err(format!(
                        "identity column `{}.{}` uses GENERATED ALWAYS, which cannot be represented by the schema DSL",
                        table_name, column.name
                    ));
                }
                let kind = scalar_type(column, &self.enums).map_err(|error| {
                    format!(
                        "unsupported PostgreSQL column `{}.{}`: {error}",
                        table_name, column.name
                    )
                })?;
                let is_primary = table.primary_key.first() == Some(&column.name);
                let default =
                    column_default(column, &kind, is_primary, &self.enums).map_err(|error| {
                        format!(
                            "unsupported default for `{}.{}`: {error}",
                            table_name, column.name
                        )
                    })?;
                output.push_str(&format!(
                    "  {name} {kind}{}",
                    if column.nullable { "?" } else { "" }
                ));
                if is_primary {
                    output.push_str(" @id");
                } else if let Some(constraint) = table
                    .unique_constraints
                    .iter()
                    .find(|constraint| constraint.columns == [column.name.clone()])
                {
                    output.push_str(&format!(
                        " @unique(map: {})",
                        quote_schema_string(&constraint.name)
                    ));
                }
                if let Some(default) = default {
                    output.push_str(&format!(" @default({default})"));
                }
                if name != &column.name {
                    output.push_str(&format!(" @map({})", quote_schema_string(&column.name)));
                }
                output.push('\n');
            }
            for relation in &relations {
                if relation.source_table == *table_name {
                    let target_model = &model_names[&relation.target_table];
                    output.push_str(&format!(
                        "  {} {target_model}{} @relation(name: {}, fields: [{}], references: [{}], onDelete: {}, onUpdate: {})\n",
                        relation.source_field,
                        if relation.owner_optional { "?" } else { "" },
                        quote_schema_string(&relation.relation_name),
                        relation.local_field,
                        relation.referenced_field,
                        relation.on_delete,
                        relation.on_update,
                    ));
                }
                if relation.target_table == *table_name {
                    let source_model = &model_names[&relation.source_table];
                    output.push_str(&format!(
                        "  {} {source_model}{} @relation(name: {})\n",
                        relation.target_field,
                        if relation.inverse_list { "[]" } else { "?" },
                        quote_schema_string(&relation.relation_name),
                    ));
                }
            }

            for constraint in &table.unique_constraints {
                if constraint.columns.len() > 1 {
                    let columns = constraint
                        .columns
                        .iter()
                        .map(|column| {
                            field_names[table_name].get(column).cloned().ok_or_else(|| {
                                format!(
                                    "unique constraint `{}` refers to unknown column",
                                    constraint.name
                                )
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    output.push_str(&format!(
                        "  @@unique([{}], map: {})\n",
                        columns.join(", "),
                        quote_schema_string(&constraint.name)
                    ));
                }
            }
            if model_name != table_name {
                output.push_str(&format!("  @@map({})\n", quote_schema_string(table_name)));
            }
            output.push_str("}\n\n");
        }
        Ok(output)
    }

    fn build_relations(
        &self,
        model_names: &BTreeMap<String, String>,
        field_names: &BTreeMap<String, BTreeMap<String, String>>,
    ) -> Result<Vec<Relation>, String> {
        let mut result = Vec::new();
        let mut used_fields = field_names
            .iter()
            .map(|(table, fields)| {
                (
                    table.clone(),
                    fields.values().cloned().collect::<BTreeSet<_>>(),
                )
            })
            .collect::<BTreeMap<_, _>>();
        for (source_table, table) in &self.tables {
            let mut used_local_columns = BTreeSet::new();
            for foreign_key in &table.foreign_keys {
                if foreign_key.columns.len() != 1 || foreign_key.target_columns.len() != 1 {
                    return Err(format!(
                        "composite foreign key `{}` on `{source_table}` is not supported",
                        foreign_key.name
                    ));
                }
                if foreign_key.target_schema != self.namespace {
                    return Err(format!(
                        "foreign key `{}` references schema `{}`, but only the current PostgreSQL schema can be introspected",
                        foreign_key.name, foreign_key.target_schema
                    ));
                }
                let target = self.tables.get(&foreign_key.target_table).ok_or_else(|| {
                    format!(
                        "foreign key `{}` references table `{}` outside the introspected schema",
                        foreign_key.name, foreign_key.target_table
                    )
                })?;
                let local_column = &foreign_key.columns[0];
                let target_column = &foreign_key.target_columns[0];
                if !used_local_columns.insert(local_column.clone()) {
                    return Err(format!(
                        "column `{}.{local_column}` participates in multiple foreign keys, which cannot be represented safely",
                        source_table
                    ));
                }
                let source_column = table
                    .columns
                    .iter()
                    .find(|column| &column.name == local_column)
                    .ok_or_else(|| {
                        format!(
                            "foreign key `{}` has an unknown local column",
                            foreign_key.name
                        )
                    })?;
                if !target
                    .columns
                    .iter()
                    .any(|column| &column.name == target_column)
                {
                    return Err(format!(
                        "foreign key `{}` has an unknown referenced column",
                        foreign_key.name
                    ));
                }
                let target_is_unique = target.primary_key == [target_column.clone()]
                    || target
                        .unique_constraints
                        .iter()
                        .any(|constraint| constraint.columns == [target_column.clone()]);
                if !target_is_unique {
                    return Err(format!(
                        "foreign key `{}` references a column that is not a single-column primary or unique key",
                        foreign_key.name
                    ));
                }
                let one_to_one = table.primary_key == [local_column.clone()]
                    || table
                        .unique_constraints
                        .iter()
                        .any(|constraint| constraint.columns == [local_column.clone()]);
                let source_model = &model_names[source_table];
                let target_model = &model_names[&foreign_key.target_table];
                let local_field = &field_names[source_table][local_column];
                let base_owner = relation_owner_name(local_field, target_model);
                let owner_suffix = format!("By{}", pascal_identifier(local_field, "Field")?);
                let source_field = choose_relation_field(
                    &base_owner,
                    &owner_suffix,
                    used_fields
                        .get_mut(source_table)
                        .ok_or_else(|| format!("missing fields for table `{source_table}`"))?,
                );
                let source_model_name = lower_camel(source_model);
                let base_inverse = if one_to_one {
                    singularize(&source_model_name)
                } else {
                    pluralize(&source_model_name)
                };
                let inverse_suffix = format!("By{}", pascal_identifier(local_field, "Field")?);
                let target_field = choose_relation_field(
                    &base_inverse,
                    &inverse_suffix,
                    used_fields
                        .get_mut(&foreign_key.target_table)
                        .ok_or_else(|| {
                            format!("missing fields for table `{}`", foreign_key.target_table)
                        })?,
                );
                let relation_name = format!(
                    "{source_model}To{target_model}By{}_{}",
                    pascal_identifier(local_field, "Field")?,
                    foreign_key.name
                );
                let on_delete = referential_action(&foreign_key.on_delete)?;
                let on_update = referential_action(&foreign_key.on_update)?;
                result.push(Relation {
                    source_field,
                    target_field,
                    local_field: local_field.clone(),
                    referenced_field: field_names[&foreign_key.target_table][target_column].clone(),
                    source_table: source_table.clone(),
                    target_table: foreign_key.target_table.clone(),
                    relation_name,
                    owner_optional: source_column.nullable,
                    inverse_list: !one_to_one,
                    on_delete,
                    on_update,
                });
            }
        }
        Ok(result)
    }
}

fn scalar_type(column: &Column, enums: &BTreeMap<String, Vec<String>>) -> Result<String, String> {
    if enums.contains_key(&column.udt_name) {
        return Ok(column.udt_name.clone());
    }
    let result = match column.udt_name.as_str() {
        "int2" | "int4" => "Int",
        "int8" => "BigInt",
        "float4" | "float8" => "Float",
        "numeric" => "Decimal",
        "bool" => "Boolean",
        "text" | "varchar" | "bpchar" | "name" => "String",
        "timestamptz" => "DateTime",
        "timestamp" => "LocalDateTime",
        "json" | "jsonb" => "Json",
        "bytea" => "Bytes",
        _ => {
            return Err(format!(
                "PostgreSQL type `{}` (`{}`) is not supported",
                column.data_type, column.udt_name
            ));
        }
    };
    Ok(result.to_owned())
}

fn column_default(
    column: &Column,
    kind: &str,
    is_primary: bool,
    enums: &BTreeMap<String, Vec<String>>,
) -> Result<Option<String>, String> {
    let Some(default) = column.default.as_deref() else {
        if column.identity {
            return autoincrement_default(kind, is_primary).map(Some);
        }
        return Ok(None);
    };
    let default = default.trim();
    if default.starts_with("nextval(") || column.identity {
        return autoincrement_default(kind, is_primary).map(Some);
    }
    let lower = default.to_ascii_lowercase();
    if strip_postgres_cast(default).eq_ignore_ascii_case("null") {
        return Ok(None);
    }
    if matches!(
        lower.as_str(),
        "now()" | "current_timestamp" | "transaction_timestamp()"
    ) {
        return if matches!(kind, "DateTime" | "LocalDateTime") {
            Ok(Some("now()".to_owned()))
        } else {
            Err("current-time defaults require a date-time column".to_owned())
        };
    }
    if lower == "true" || lower == "false" {
        return if kind == "Boolean" {
            Ok(Some(lower))
        } else {
            Err("boolean default does not match the column type".to_owned())
        };
    }

    let literal = strip_postgres_cast(default);
    if let Some(value) = unquote_postgres_string(literal) {
        if enums.contains_key(kind) {
            if !enums[kind].contains(&value) || !is_identifier(&value) {
                return Err(format!(
                    "enum label `{value}` cannot be represented as a default"
                ));
            }
            return Ok(Some(value));
        }
        return match kind {
            "String" | "DateTime" | "LocalDateTime" => Ok(Some(quote_schema_string(&value))),
            "Json" => {
                rustprisma::serde_json::from_str::<rustprisma::serde_json::Value>(&value)
                    .map_err(|_| "JSON default is not valid JSON".to_owned())?;
                Ok(Some(quote_schema_string(&value)))
            }
            "Int" => {
                value
                    .parse::<i32>()
                    .map_err(|_| "integer default is out of range".to_owned())?;
                Ok(Some(value))
            }
            "BigInt" => {
                value
                    .parse::<i64>()
                    .map_err(|_| "big integer default is out of range".to_owned())?;
                Ok(Some(value))
            }
            "Float" | "Decimal" => {
                let numeric = value
                    .parse::<f64>()
                    .map_err(|_| "numeric default is invalid".to_owned())?;
                if !numeric.is_finite() {
                    return Err("non-finite numeric defaults are unsupported".to_owned());
                }
                Ok(Some(value))
            }
            _ => Err(format!("string defaults are not supported for `{kind}`")),
        };
    }
    match kind {
        "Int" => {
            default
                .parse::<i32>()
                .map_err(|_| "integer default is unsupported".to_owned())?;
            Ok(Some(default.to_owned()))
        }
        "BigInt" => {
            default
                .parse::<i64>()
                .map_err(|_| "big integer default is unsupported".to_owned())?;
            Ok(Some(default.to_owned()))
        }
        "Float" | "Decimal" => {
            let numeric = strip_postgres_cast(default)
                .parse::<f64>()
                .map_err(|_| format!("SQL default expression `{default}` is unsupported"))?;
            if !numeric.is_finite() {
                return Err("non-finite numeric defaults are unsupported".to_owned());
            }
            Ok(Some(strip_postgres_cast(default).to_owned()))
        }
        _ => Err(format!("SQL default expression `{default}` is unsupported")),
    }
}

fn autoincrement_default(kind: &str, is_primary: bool) -> Result<String, String> {
    if is_primary && matches!(kind, "Int" | "BigInt") {
        Ok("autoincrement()".to_owned())
    } else {
        Err("sequence and identity defaults require an Int or BigInt primary key".to_owned())
    }
}

fn strip_postgres_cast(value: &str) -> &str {
    let mut in_string = false;
    let bytes = value.as_bytes();
    let mut index = 0;
    while index + 1 < bytes.len() {
        if bytes[index] == b'\'' {
            if in_string && bytes[index + 1] == b'\'' {
                index += 2;
                continue;
            }
            in_string = !in_string;
        } else if !in_string && bytes[index] == b':' && bytes[index + 1] == b':' {
            return value[..index].trim();
        }
        index += 1;
    }
    value.trim()
}

fn unquote_postgres_string(value: &str) -> Option<String> {
    let inner = value.strip_prefix('\'')?.strip_suffix('\'')?;
    Some(inner.replace("''", "'"))
}

fn referential_action(action: &str) -> Result<&'static str, String> {
    match action {
        "a" => Ok("NoAction"),
        "r" => Ok("Restrict"),
        "c" => Ok("Cascade"),
        "n" => Ok("SetNull"),
        "d" => Ok("SetDefault"),
        other => Err(format!("unknown PostgreSQL referential action `{other}`")),
    }
}

fn render_named_block(kind: &str, block: &NamedBlock) -> String {
    let mut output = format!("{kind} {} {{\n", block.name);
    for property in &block.properties {
        output.push_str(&format!(
            "  {} = {}\n",
            property.name,
            render_value(&property.value)
        ));
    }
    output.push_str("}\n");
    output
}

fn render_value(value: &SchemaValue) -> String {
    match value {
        SchemaValue::String(value) => quote_schema_string(value),
        SchemaValue::Number(value) | SchemaValue::Identifier(value) => value.clone(),
        SchemaValue::Boolean(value) => value.to_string(),
        SchemaValue::List(values) => format!(
            "[{}]",
            values
                .iter()
                .map(render_value)
                .collect::<Vec<_>>()
                .join(", ")
        ),
        SchemaValue::Call { name, arguments } => format!(
            "{name}({})",
            arguments
                .iter()
                .map(render_value)
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn quote_schema_string(value: &str) -> String {
    let mut quoted = String::from("\"");
    for character in value.chars() {
        match character {
            '\\' => quoted.push_str("\\\\"),
            '\"' => quoted.push_str("\\\""),
            '\n' => quoted.push_str("\\n"),
            '\r' => quoted.push_str("\\r"),
            '\t' => quoted.push_str("\\t"),
            character => quoted.push(character),
        }
    }
    quoted.push('\"');
    quoted
}

fn pascal_identifier(value: &str, prefix: &str) -> Result<String, String> {
    let mut result = identifier_words(value)
        .into_iter()
        .map(|word| capitalize(&word))
        .collect::<String>();
    if result.is_empty() {
        return Err(format!(
            "database identifier `{value}` cannot be converted to a schema name"
        ));
    }
    if result.as_bytes()[0].is_ascii_digit() {
        result.insert_str(0, prefix);
    }
    if rust_keyword(&result) {
        result.push('_');
    }
    Ok(result)
}

fn camel_identifier(value: &str, prefix: &str) -> Result<String, String> {
    let words = identifier_words(value);
    let Some((first, rest)) = words.split_first() else {
        return Err(format!(
            "database identifier `{value}` cannot be converted to a schema name"
        ));
    };
    let mut result = first.to_ascii_lowercase();
    result.push_str(&rest.iter().map(|word| capitalize(word)).collect::<String>());
    if result.as_bytes()[0].is_ascii_digit() {
        result.insert_str(0, prefix);
    }
    if rust_keyword(&result) {
        result.push('_');
    }
    Ok(result)
}

fn lower_camel(value: &str) -> String {
    let mut result = value.to_owned();
    if let Some(first) = result.get_mut(0..1) {
        first.make_ascii_lowercase();
    }
    result
}

fn relation_owner_name(local_field: &str, target_model: &str) -> String {
    let mut name = local_field.to_owned();
    if let Some(stripped) = name.strip_suffix("Id") {
        name = stripped.to_owned();
    }
    if name.is_empty() || name == "id" {
        lower_camel(target_model)
    } else {
        name
    }
}

fn choose_relation_field(base: &str, suffix: &str, used: &mut BTreeSet<String>) -> String {
    let candidate = if used.insert(base.to_owned()) {
        return base.to_owned();
    } else {
        format!("{base}{suffix}")
    };
    if used.insert(candidate.clone()) {
        return candidate;
    }
    let mut index = 2;
    loop {
        let candidate = format!("{base}{suffix}{index}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        index += 1;
    }
}

fn pluralize(value: &str) -> String {
    if value.ends_with('s') {
        value.to_owned()
    } else if let Some(stem) = value.strip_suffix('y') {
        format!("{stem}ies")
    } else if value.ends_with(['s', 'x']) || value.ends_with("ch") || value.ends_with("sh") {
        format!("{value}es")
    } else {
        format!("{value}s")
    }
}

fn singularize(value: &str) -> String {
    if let Some(stem) = value.strip_suffix("ies") {
        format!("{stem}y")
    } else if let Some(stem) = value.strip_suffix("ses") {
        stem.to_owned()
    } else if let Some(stem) = value.strip_suffix('s') {
        stem.to_owned()
    } else {
        value.to_owned()
    }
}

fn identifier_words(value: &str) -> Vec<String> {
    value
        .split(|character: char| !character.is_ascii_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect()
}

fn capitalize(value: &str) -> String {
    let mut characters = value.chars();
    let Some(first) = characters.next() else {
        return String::new();
    };
    first.to_ascii_uppercase().to_string() + characters.as_str()
}

fn is_identifier(value: &str) -> bool {
    let mut characters = value.chars();
    matches!(characters.next(), Some(character) if character == '_' || character.is_ascii_alphabetic())
        && characters.all(|character| character == '_' || character.is_ascii_alphanumeric())
}

fn rust_keyword(value: &str) -> bool {
    matches!(
        value,
        "as" | "break"
            | "const"
            | "continue"
            | "crate"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "fn"
            | "for"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "type"
            | "unsafe"
            | "use"
            | "where"
            | "while"
            | "async"
            | "await"
            | "dyn"
    )
}

#[cfg(test)]
mod tests {
    use super::{Catalog, Column, Constraint, ForeignKey, Table, column_default, scalar_type};
    use rustprisma::{parse, parse_and_validate};
    use std::collections::BTreeMap;

    #[test]
    fn renders_mapped_models_enums_and_supported_relations() {
        let schema = parse(
            r#"
generator client {
  provider = "rustprisma"
}
datasource db {
  provider = "postgresql"
  url = env("DATABASE_URL")
}
"#,
            "schema.prisma",
        )
        .unwrap();
        let mut catalog = Catalog {
            namespace: "public".to_owned(),
            ..Catalog::default()
        };
        catalog.enums.insert(
            "role".to_owned(),
            vec!["user".to_owned(), "admin".to_owned()],
        );
        catalog.tables.insert(
            "posts".to_owned(),
            Table {
                columns: vec![
                    column(
                        "id",
                        "int4",
                        false,
                        Some("nextval('posts_id_seq'::regclass)"),
                    ),
                    column("author_id", "int4", false, None),
                    column("role", "role", false, None),
                ],
                primary_key: vec!["id".to_owned()],
                unique_constraints: Vec::new(),
                foreign_keys: vec![ForeignKey {
                    name: "posts_author_id_fkey".to_owned(),
                    columns: vec!["author_id".to_owned()],
                    target_schema: "public".to_owned(),
                    target_table: "users".to_owned(),
                    target_columns: vec!["id".to_owned()],
                    on_delete: "c".to_owned(),
                    on_update: "a".to_owned(),
                }],
            },
        );
        catalog.tables.insert(
            "users".to_owned(),
            Table {
                columns: vec![
                    column(
                        "id",
                        "int4",
                        false,
                        Some("nextval('users_id_seq'::regclass)"),
                    ),
                    column("display_name", "text", true, None),
                    column("created_at", "timestamp", false, Some("now()")),
                ],
                primary_key: vec!["id".to_owned()],
                unique_constraints: vec![Constraint {
                    name: "users_display_name_key".to_owned(),
                    columns: vec!["display_name".to_owned()],
                }],
                foreign_keys: Vec::new(),
            },
        );
        catalog.tables.insert(
            "profiles".to_owned(),
            Table {
                columns: vec![
                    column(
                        "id",
                        "int4",
                        false,
                        Some("nextval('profiles_id_seq'::regclass)"),
                    ),
                    column("user_id", "int4", false, None),
                ],
                primary_key: vec!["id".to_owned()],
                unique_constraints: vec![Constraint {
                    name: "profiles_user_id_key".to_owned(),
                    columns: vec!["user_id".to_owned()],
                }],
                foreign_keys: vec![ForeignKey {
                    name: "profiles_user_id_fkey".to_owned(),
                    columns: vec!["user_id".to_owned()],
                    target_schema: "public".to_owned(),
                    target_table: "users".to_owned(),
                    target_columns: vec!["id".to_owned()],
                    on_delete: "c".to_owned(),
                    on_update: "a".to_owned(),
                }],
            },
        );

        let output = catalog.render(&schema).unwrap();
        let parsed = parse_and_validate(&output, "introspected.prisma").unwrap();

        assert_eq!(parsed.models.len(), 3);
        assert_eq!(parsed.enums[0].name, "role");
        assert!(output.contains("authorId Int @map(\"author_id\")"));
        assert!(output.contains("displayName String? @unique(map: \"users_display_name_key\")"));
        assert!(output.contains("createdAt LocalDateTime @default(now()) @map(\"created_at\")"));
        assert!(output.contains("author Users @relation(name:"));
        assert!(output.contains("posts Posts[] @relation(name:"));
        assert!(output.contains("profile Profiles? @relation(name:"));
        assert!(output.contains("@@map(\"posts\")"));
        let files = rustprisma::generate(&parsed, "introspected.prisma").unwrap();
        assert!(files.contains_key("posts.rs"));
        assert!(files.contains_key("profiles.rs"));
        assert!(files.contains_key("users.rs"));
    }

    #[test]
    fn maps_postgres_scalars_and_rejects_unrepresentable_types() {
        let enums = BTreeMap::new();
        assert_eq!(
            scalar_type(&column("id", "int2", false, None), &enums).unwrap(),
            "Int"
        );
        assert_eq!(
            scalar_type(&column("price", "numeric", false, None), &enums).unwrap(),
            "Decimal"
        );
        assert_eq!(
            scalar_type(&column("created_at", "timestamp", false, None), &enums).unwrap(),
            "LocalDateTime"
        );
        assert!(scalar_type(&column("uuid", "uuid", false, None), &enums).is_err());
    }

    #[test]
    fn maps_common_postgres_defaults_and_rejects_unknown_expressions() {
        let identity_column = column(
            "id",
            "int4",
            false,
            Some("nextval('users_id_seq'::regclass)"),
        );
        assert_eq!(
            column_default(&identity_column, "Int", true, &BTreeMap::new()).unwrap(),
            Some("autoincrement()".to_owned())
        );
        let created = column("created_at", "timestamptz", false, Some("now()"));
        assert_eq!(
            column_default(&created, "DateTime", false, &BTreeMap::new()).unwrap(),
            Some("now()".to_owned())
        );
        let local_created = column("local_created_at", "timestamp", false, Some("now()"));
        assert_eq!(
            column_default(&local_created, "LocalDateTime", false, &BTreeMap::new()).unwrap(),
            Some("now()".to_owned())
        );
        let custom = column(
            "created_at",
            "timestamptz",
            false,
            Some("clock_timestamp()"),
        );
        assert!(column_default(&custom, "DateTime", false, &BTreeMap::new()).is_err());
    }

    fn column(name: &str, udt_name: &str, nullable: bool, default: Option<&str>) -> Column {
        Column {
            name: name.to_owned(),
            data_type: udt_name.to_owned(),
            udt_name: udt_name.to_owned(),
            nullable,
            default: default.map(str::to_owned),
            identity: false,
            identity_generation: None,
        }
    }
}
