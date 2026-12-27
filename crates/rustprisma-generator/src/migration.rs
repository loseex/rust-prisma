use std::collections::{BTreeMap, BTreeSet};

use rustprisma_schema::{Attribute, Diagnostic, Field, Model, Schema, Value, validate};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MigrationPlan {
    pub sql: String,
    pub destructive: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MigrationSource {
    pub version: String,
    pub sql: String,
    pub destructive: bool,
}

pub fn plan_migration(
    previous: Option<&Schema>,
    current: &Schema,
    file: impl Into<String>,
) -> Result<MigrationPlan, Vec<Diagnostic>> {
    let file = file.into();
    validate(current, file.clone())?;
    if let Some(previous) = previous {
        validate(previous, file.clone())?;
    }

    let current = DatabaseSchema::from_schema(current).map_err(|message| {
        vec![Diagnostic {
            file: file.clone(),
            span: rustprisma_schema::Span {
                offset: 0,
                line: 1,
                column: 1,
            },
            message,
        }]
    })?;
    let previous = previous
        .map(DatabaseSchema::from_schema)
        .transpose()
        .map_err(|message| {
            vec![Diagnostic {
                file: format!("{file} (previous snapshot)"),
                span: rustprisma_schema::Span {
                    offset: 0,
                    line: 1,
                    column: 1,
                },
                message,
            }]
        })?
        .unwrap_or_default();

    current.diff(&previous).map_err(|message| {
        vec![Diagnostic {
            file,
            span: rustprisma_schema::Span {
                offset: 0,
                line: 1,
                column: 1,
            },
            message,
        }]
    })
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct DatabaseSchema {
    enums: BTreeMap<String, Vec<String>>,
    models: BTreeMap<String, DatabaseModel>,
    foreign_keys: BTreeMap<String, ForeignKey>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
struct DatabaseModel {
    columns: BTreeMap<String, DatabaseColumn>,
    primary_key: Vec<String>,
    unique_constraints: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct DatabaseColumn {
    type_name: String,
    nullable: bool,
    default: Option<String>,
    identity: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct ForeignKey {
    table: String,
    columns: Vec<String>,
    target_table: String,
    target_columns: Vec<String>,
    on_delete: Option<String>,
    on_update: Option<String>,
}

impl DatabaseSchema {
    fn from_schema(schema: &Schema) -> Result<Self, String> {
        let enum_names = schema
            .enums
            .iter()
            .map(|enumeration| enumeration.name.as_str())
            .collect::<BTreeSet<_>>();
        let enum_values = schema
            .enums
            .iter()
            .map(|enumeration| (enumeration.name.as_str(), enumeration.values.as_slice()))
            .collect::<BTreeMap<_, _>>();
        let mut database = Self::default();

        for enumeration in &schema.enums {
            database
                .enums
                .insert(enumeration.name.clone(), enumeration.values.clone());
        }

        for model in &schema.models {
            let table = mapped_name(&model.attributes, "@@map").unwrap_or(&model.name);
            if table == "_rustprisma_migrations" {
                return Err(format!(
                    "model `{}` maps to the reserved RustPrisma migration table",
                    model.name
                ));
            }
            let mut database_model = DatabaseModel::default();
            for field in model
                .fields
                .iter()
                .filter(|field| !is_relation(field, schema))
            {
                let mapped_column = mapped_name(&field.attributes, "map").unwrap_or(&field.name);
                let identity = is_autoincrement(field);
                if identity
                    && (!has_attribute(field, "id")
                        || !matches!(field.field_type.as_str(), "Int" | "BigInt"))
                {
                    return Err(format!(
                        "`@default(autoincrement())` on `{}.{}` requires an Int or BigInt primary key",
                        model.name, field.name
                    ));
                }
                let type_name = sql_type(field, &enum_names)?;
                let default = default_expression(field, &enum_values)?;
                let column = DatabaseColumn {
                    type_name,
                    nullable: field.optional,
                    default,
                    identity,
                };
                if database_model
                    .columns
                    .insert(mapped_column.to_owned(), column)
                    .is_some()
                {
                    return Err(format!(
                        "model `{}` maps more than one field to the same database column",
                        model.name
                    ));
                }
                if has_attribute(field, "id") {
                    database_model
                        .primary_key
                        .push(column_name(field).to_owned());
                }
                if has_attribute(field, "unique") {
                    let name = mapped_name(&field.attributes, "unique")
                        .map(str::to_owned)
                        .unwrap_or_else(|| {
                            constraint_name("uq", table, &[column_name(field).to_owned()])
                        });
                    if database_model
                        .unique_constraints
                        .insert(name, vec![column_name(field).to_owned()])
                        .is_some()
                    {
                        return Err(format!(
                            "model `{}` has duplicate unique constraint names",
                            model.name
                        ));
                    }
                }
            }

            for attribute in &model.attributes {
                if attribute.name != "@@unique" {
                    continue;
                }
                let columns = unique_fields(attribute)
                    .into_iter()
                    .map(|field_name| {
                        model
                            .fields
                            .iter()
                            .find(|field| field.name == field_name)
                            .map(|field| column_name(field).to_owned())
                            .ok_or_else(|| {
                                format!(
                                    "unique constraint on `{}` refers to unknown scalar field `{field_name}`",
                                    model.name
                                )
                            })
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                if columns.is_empty() {
                    return Err(format!(
                        "unique constraint on `{}` has no scalar fields",
                        model.name
                    ));
                }
                let name = named_string_argument(attribute, "map")
                    .map(str::to_owned)
                    .unwrap_or_else(|| constraint_name("uq", table, &columns));
                if database_model
                    .unique_constraints
                    .insert(name, columns)
                    .is_some()
                {
                    return Err(format!(
                        "model `{}` has duplicate unique constraint names",
                        model.name
                    ));
                }
            }

            if database
                .models
                .insert(table.to_owned(), database_model)
                .is_some()
            {
                return Err(format!("multiple models map to database table `{table}`"));
            }
        }

        for model in &schema.models {
            let table = mapped_name(&model.attributes, "@@map").unwrap_or(&model.name);
            for field in &model.fields {
                let Some(relation) = field
                    .attributes
                    .iter()
                    .find(|attribute| attribute.name == "relation")
                else {
                    continue;
                };
                let local_fields = relation_fields(relation, "fields");
                let target_fields = relation_fields(relation, "references");
                if local_fields.is_empty() && target_fields.is_empty() {
                    if has_relation_action(relation, "onDelete")
                        || has_relation_action(relation, "onUpdate")
                    {
                        return Err(format!(
                            "referential actions on `{}.{}` must be declared with the foreign-key fields",
                            model.name, field.name
                        ));
                    }
                    continue;
                }
                if local_fields.len() != target_fields.len() || local_fields.is_empty() {
                    return Err(format!(
                        "relation `{}.{}` must provide matching `fields` and `references`",
                        model.name, field.name
                    ));
                }
                let target_model = schema
                    .models
                    .iter()
                    .find(|candidate| candidate.name == field.field_type)
                    .ok_or_else(|| format!("unknown relation model `{}`", field.field_type))?;
                let target_table =
                    mapped_name(&target_model.attributes, "@@map").unwrap_or(&target_model.name);
                let local_columns = local_fields
                    .iter()
                    .map(|name| mapped_field_name(model, name))
                    .collect::<Result<Vec<_>, _>>()?;
                let target_columns = target_fields
                    .iter()
                    .map(|name| mapped_field_name(target_model, name))
                    .collect::<Result<Vec<_>, _>>()?;
                let on_delete = referential_action(relation, "onDelete")?;
                let on_update = referential_action(relation, "onUpdate")?;
                for field_name in &local_fields {
                    let local_field = model
                        .fields
                        .iter()
                        .find(|candidate| candidate.name == *field_name)
                        .ok_or_else(|| {
                            format!(
                                "relation refers to unknown scalar field `{}.{field_name}`",
                                model.name
                            )
                        })?;
                    let uses_set_null = on_delete.as_deref() == Some("SET NULL")
                        || on_update.as_deref() == Some("SET NULL");
                    let uses_set_default = on_delete.as_deref() == Some("SET DEFAULT")
                        || on_update.as_deref() == Some("SET DEFAULT");
                    if uses_set_null && !local_field.optional {
                        return Err(format!(
                            "referential action SET NULL requires nullable foreign-key field `{}.{}`",
                            model.name, field_name
                        ));
                    }
                    if uses_set_default
                        && !local_field.optional
                        && default_expression(local_field, &enum_values)?.is_none()
                    {
                        return Err(format!(
                            "referential action SET DEFAULT requires a default on foreign-key field `{}.{}`",
                            model.name, field_name
                        ));
                    }
                }
                let mut constraint_columns = local_columns.clone();
                constraint_columns.push(target_table.to_owned());
                constraint_columns.extend(target_columns.iter().cloned());
                let name = constraint_name("fk", table, &constraint_columns);
                if database
                    .foreign_keys
                    .insert(
                        name,
                        ForeignKey {
                            table: table.to_owned(),
                            columns: local_columns,
                            target_table: target_table.to_owned(),
                            target_columns,
                            on_delete,
                            on_update,
                        },
                    )
                    .is_some()
                {
                    return Err(format!(
                        "model `{}` has duplicate relation constraint names",
                        model.name
                    ));
                }
            }
        }

        Ok(database)
    }

    fn diff(&self, previous: &Self) -> Result<MigrationPlan, String> {
        let mut statements = Vec::new();
        let mut destructive = false;

        for (name, values) in &self.enums {
            match previous.enums.get(name) {
                None => statements.push(format!(
                    "CREATE TYPE {} AS ENUM ({});",
                    quote_identifier(name),
                    values
                        .iter()
                        .map(|value| quote_literal(value))
                        .collect::<Vec<_>>()
                        .join(", ")
                )),
                Some(old_values) => {
                    if old_values.iter().any(|old| !values.contains(old)) {
                        return Err(format!(
                            "removing PostgreSQL enum labels from {} requires a manual migration",
                            quote_identifier(name)
                        ));
                    }
                    let retained_values = values
                        .iter()
                        .filter(|value| old_values.contains(value))
                        .cloned()
                        .collect::<Vec<_>>();
                    if &retained_values != old_values {
                        return Err(format!(
                            "reordering PostgreSQL enum labels for {} requires a manual migration",
                            quote_identifier(name)
                        ));
                    }
                    for (index, value) in values.iter().enumerate() {
                        if old_values.contains(value) {
                            continue;
                        }
                        let before = values
                            .iter()
                            .skip(index + 1)
                            .find(|candidate| old_values.contains(candidate));
                        match before {
                            Some(before) => statements.push(format!(
                                "ALTER TYPE {} ADD VALUE IF NOT EXISTS {} BEFORE {};",
                                quote_identifier(name),
                                quote_literal(value),
                                quote_literal(before)
                            )),
                            None => statements.push(format!(
                                "ALTER TYPE {} ADD VALUE IF NOT EXISTS {};",
                                quote_identifier(name),
                                quote_literal(value)
                            )),
                        }
                    }
                }
            }
        }

        for (enum_name, new_values) in &self.enums {
            let Some(old_values) = previous.enums.get(enum_name) else {
                continue;
            };
            let added_values = new_values
                .iter()
                .filter(|value| !old_values.contains(value))
                .map(|value| quote_literal(value))
                .collect::<BTreeSet<_>>();
            if self.models.iter().any(|(_, model)| {
                model.columns.values().any(|column| {
                    column.type_name == quote_identifier(enum_name)
                        && column
                            .default
                            .as_ref()
                            .is_some_and(|default| added_values.contains(default))
                })
            }) {
                return Err(format!(
                    "a newly added PostgreSQL enum value for `{enum_name}` cannot be used as a default in the same migration"
                ));
            }
        }

        for (name, foreign_key) in &previous.foreign_keys {
            if self.foreign_keys.get(name) != Some(foreign_key)
                && self.models.contains_key(&foreign_key.table)
            {
                statements.push(format!(
                    "ALTER TABLE {} DROP CONSTRAINT {};",
                    quote_identifier(&foreign_key.table),
                    quote_identifier(name)
                ));
                destructive = true;
            }
        }

        for (table, old_model) in &previous.models {
            if !self.models.contains_key(table) {
                continue;
            }
            if let Some(new_model) = self.models.get(table) {
                for (name, columns) in &old_model.unique_constraints {
                    if new_model.unique_constraints.get(name) != Some(columns) {
                        statements.push(format!(
                            "ALTER TABLE {} DROP CONSTRAINT {};",
                            quote_identifier(table),
                            quote_identifier(name)
                        ));
                        destructive = true;
                    }
                }
                if old_model.primary_key != new_model.primary_key
                    && !old_model.primary_key.is_empty()
                {
                    statements.push(format!(
                        "ALTER TABLE {} DROP CONSTRAINT {};",
                        quote_identifier(table),
                        quote_identifier(&primary_key_name(table, &old_model.primary_key))
                    ));
                    destructive = true;
                }
            }
        }

        for table in previous.models.keys() {
            if !self.models.contains_key(table) {
                statements.push(format!("DROP TABLE {};", quote_identifier(table)));
                destructive = true;
            }
        }

        for (table, new_model) in &self.models {
            let Some(old_model) = previous.models.get(table) else {
                statements.push(create_table(table, new_model));
                continue;
            };

            for column in old_model.columns.keys() {
                if !new_model.columns.contains_key(column) {
                    statements.push(format!(
                        "ALTER TABLE {} DROP COLUMN {};",
                        quote_identifier(table),
                        quote_identifier(column)
                    ));
                    destructive = true;
                }
            }

            for (column, new) in &new_model.columns {
                match old_model.columns.get(column) {
                    None => {
                        if !new.nullable && new.default.is_none() && !new.identity {
                            return Err(format!(
                                "adding required column {}.{} needs a database default or a manual backfill",
                                quote_identifier(table),
                                quote_identifier(column)
                            ));
                        } else {
                            statements.push(format!(
                                "ALTER TABLE {} ADD COLUMN {};",
                                quote_identifier(table),
                                column_definition(column, new)
                            ));
                        }
                    }
                    Some(old) => {
                        if old.identity != new.identity {
                            return Err(format!(
                                "changing identity generation for {}.{} requires a manual migration",
                                quote_identifier(table),
                                quote_identifier(column)
                            ));
                        }
                        let type_changed = old.type_name != new.type_name;
                        if type_changed {
                            if old.default.is_some() {
                                statements.push(format!(
                                    "ALTER TABLE {} ALTER COLUMN {} DROP DEFAULT;",
                                    quote_identifier(table),
                                    quote_identifier(column)
                                ));
                            }
                            statements.push(format!(
                                "ALTER TABLE {} ALTER COLUMN {} TYPE {} USING {}::{};",
                                quote_identifier(table),
                                quote_identifier(column),
                                new.type_name,
                                quote_identifier(column),
                                new.type_name
                            ));
                            destructive = true;
                            if let Some(default) = &new.default {
                                statements.push(format!(
                                    "ALTER TABLE {} ALTER COLUMN {} SET DEFAULT {};",
                                    quote_identifier(table),
                                    quote_identifier(column),
                                    default
                                ));
                            }
                        }
                        if old.nullable != new.nullable {
                            statements.push(format!(
                                "ALTER TABLE {} ALTER COLUMN {} {};",
                                quote_identifier(table),
                                quote_identifier(column),
                                if new.nullable {
                                    "DROP NOT NULL"
                                } else {
                                    destructive = true;
                                    "SET NOT NULL"
                                }
                            ));
                        }
                        if !type_changed && old.default != new.default {
                            match &new.default {
                                Some(default) => statements.push(format!(
                                    "ALTER TABLE {} ALTER COLUMN {} SET DEFAULT {};",
                                    quote_identifier(table),
                                    quote_identifier(column),
                                    default
                                )),
                                None => statements.push(format!(
                                    "ALTER TABLE {} ALTER COLUMN {} DROP DEFAULT;",
                                    quote_identifier(table),
                                    quote_identifier(column)
                                )),
                            }
                        }
                    }
                }
            }
        }

        for (table, model) in &self.models {
            let previous_model = previous.models.get(table);
            for (name, columns) in &model.unique_constraints {
                if previous_model
                    .is_none_or(|old| old.unique_constraints.get(name) != Some(columns))
                {
                    statements.push(format!(
                        "ALTER TABLE {} ADD CONSTRAINT {} UNIQUE ({});",
                        quote_identifier(table),
                        quote_identifier(name),
                        quote_identifiers(columns)
                    ));
                }
            }
            if !model.primary_key.is_empty()
                && previous_model.is_some_and(|old| old.primary_key != model.primary_key)
            {
                statements.push(format!(
                    "ALTER TABLE {} ADD CONSTRAINT {} PRIMARY KEY ({});",
                    quote_identifier(table),
                    quote_identifier(&primary_key_name(table, &model.primary_key)),
                    quote_identifiers(&model.primary_key)
                ));
            }
        }

        for (name, foreign_key) in &self.foreign_keys {
            if previous.foreign_keys.get(name) != Some(foreign_key) {
                let mut statement = format!(
                    "ALTER TABLE {} ADD CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {} ({})",
                    quote_identifier(&foreign_key.table),
                    quote_identifier(name),
                    quote_identifiers(&foreign_key.columns),
                    quote_identifier(&foreign_key.target_table),
                    quote_identifiers(&foreign_key.target_columns)
                );
                if let Some(action) = &foreign_key.on_delete {
                    statement.push_str(&format!(" ON DELETE {action}"));
                }
                if let Some(action) = &foreign_key.on_update {
                    statement.push_str(&format!(" ON UPDATE {action}"));
                }
                statement.push(';');
                statements.push(statement);
            }
        }

        for name in previous.enums.keys() {
            if !self.enums.contains_key(name) {
                statements.push(format!("DROP TYPE {};", quote_identifier(name)));
                destructive = true;
            }
        }

        Ok(MigrationPlan {
            sql: statements.join("\n"),
            destructive,
        })
    }
}

fn create_table(table: &str, model: &DatabaseModel) -> String {
    let mut definitions = model
        .columns
        .iter()
        .map(|(name, column)| column_definition(name, column))
        .collect::<Vec<_>>();
    if !model.primary_key.is_empty() {
        definitions.push(format!(
            "CONSTRAINT {} PRIMARY KEY ({})",
            quote_identifier(&primary_key_name(table, &model.primary_key)),
            quote_identifiers(&model.primary_key)
        ));
    }
    format!(
        "CREATE TABLE {} (\n    {}\n);",
        quote_identifier(table),
        definitions.join(",\n    ")
    )
}

fn column_definition(name: &str, column: &DatabaseColumn) -> String {
    let mut definition = format!("{} {}", quote_identifier(name), column.type_name);
    if column.identity {
        definition.push_str(" GENERATED BY DEFAULT AS IDENTITY");
    }
    if !column.nullable {
        definition.push_str(" NOT NULL");
    }
    if let Some(default) = &column.default {
        definition.push_str(&format!(" DEFAULT {default}"));
    }
    definition
}

fn sql_type(field: &Field, enum_names: &BTreeSet<&str>) -> Result<String, String> {
    let sql_type = match field.field_type.as_str() {
        "Int" => "INTEGER".to_owned(),
        "BigInt" => "BIGINT".to_owned(),
        "Float" => "DOUBLE PRECISION".to_owned(),
        "Decimal" => "NUMERIC".to_owned(),
        "Boolean" => "BOOLEAN".to_owned(),
        "String" => "TEXT".to_owned(),
        "DateTime" => "TIMESTAMPTZ".to_owned(),
        "LocalDateTime" => "TIMESTAMP WITHOUT TIME ZONE".to_owned(),
        "Json" => "JSONB".to_owned(),
        "Bytes" => "BYTEA".to_owned(),
        enumeration if enum_names.contains(enumeration) => quote_identifier(enumeration),
        other => return Err(format!("unsupported database field type `{other}`")),
    };
    Ok(sql_type)
}

fn default_expression(
    field: &Field,
    enum_values: &BTreeMap<&str, &[String]>,
) -> Result<Option<String>, String> {
    if has_attribute(field, "updatedAt")
        && !matches!(field.field_type.as_str(), "DateTime" | "LocalDateTime")
    {
        return Err(format!(
            "`@updatedAt` on `{}` requires a date-time field",
            field.name
        ));
    }
    let Some(default) = field
        .attributes
        .iter()
        .find(|attribute| attribute.name == "default")
    else {
        if has_attribute(field, "updatedAt") {
            return Ok(Some("CURRENT_TIMESTAMP".to_owned()));
        }
        return Ok(None);
    };
    if default.arguments.len() != 1 {
        return Err(format!(
            "invalid default argument on field `{}`",
            field.name
        ));
    }
    let Some(value) = default.arguments.first().map(|argument| &argument.value) else {
        return Err(format!("empty default on field `{}`", field.name));
    };
    match value {
        Value::String(value)
            if matches!(
                field.field_type.as_str(),
                "String" | "DateTime" | "LocalDateTime" | "Json" | "Bytes"
            ) =>
        {
            Ok(Some(quote_literal(value)))
        }
        Value::String(_) => Err(format!(
            "string default is incompatible with field `{}` of type `{}`",
            field.name, field.field_type
        )),
        Value::Number(value) => {
            match field.field_type.as_str() {
                "Int" => {
                    value.parse::<i32>().map_err(|_| {
                        format!(
                            "integer default `{value}` is invalid for Int field `{}`",
                            field.name
                        )
                    })?;
                }
                "BigInt" => {
                    value.parse::<i64>().map_err(|_| {
                        format!(
                            "integer default `{value}` is invalid for BigInt field `{}`",
                            field.name
                        )
                    })?;
                }
                "Float" | "Decimal" => {
                    let parsed = value
                        .parse::<f64>()
                        .map_err(|_| format!("invalid numeric default `{value}`"))?;
                    if !parsed.is_finite() {
                        return Err(format!(
                            "non-finite numeric default `{value}` is unsupported"
                        ));
                    }
                }
                _ => {
                    return Err(format!(
                        "numeric default is incompatible with field `{}` of type `{}`",
                        field.name, field.field_type
                    ));
                }
            }
            Ok(Some(value.clone()))
        }
        Value::Boolean(value) if field.field_type == "Boolean" => {
            Ok(Some(value.to_string().to_uppercase()))
        }
        Value::Boolean(_) => Err(format!(
            "boolean default is incompatible with field `{}` of type `{}`",
            field.name, field.field_type
        )),
        Value::Identifier(value) => {
            let values = enum_values.get(field.field_type.as_str()).ok_or_else(|| {
                format!(
                    "identifier default `{value}` requires an enum field, not `{}`",
                    field.field_type
                )
            })?;
            if !values.contains(value) {
                return Err(format!(
                    "enum default `{value}` is not a label of `{}`",
                    field.field_type
                ));
            }
            Ok(Some(quote_literal(value)))
        }
        Value::Call { name, arguments } => {
            if !arguments.is_empty() {
                return Err(format!(
                    "default function `{name}` takes no arguments in migrations"
                ));
            }
            match name.as_str() {
                "autoincrement" => Ok(None),
                "now" if matches!(field.field_type.as_str(), "DateTime" | "LocalDateTime") => {
                    Ok(Some("CURRENT_TIMESTAMP".to_owned()))
                }
                "now" => Err(format!(
                    "`now()` requires a date-time field, not `{}`",
                    field.field_type
                )),
                "uuid" if field.field_type == "String" => {
                    Ok(Some("gen_random_uuid()::text".to_owned()))
                }
                "uuid" => Err(format!(
                    "`uuid()` requires a String field, not `{}`",
                    field.field_type
                )),
                "cuid" => Err(format!(
                    "`cuid()` has no PostgreSQL server-side default; add a manual migration for field `{}`",
                    field.name
                )),
                other => Err(format!("unsupported SQL default function `{other}`")),
            }
        }
        Value::List(_) => Err(format!(
            "list default on field `{}` is unsupported",
            field.name
        )),
    }
}

fn is_autoincrement(field: &Field) -> bool {
    field.attributes.iter().any(|attribute| {
        attribute.name == "default"
            && matches!(
                attribute.arguments.first().map(|argument| &argument.value),
                Some(Value::Call { name, .. }) if name == "autoincrement"
            )
    })
}

fn is_relation(field: &Field, schema: &Schema) -> bool {
    schema
        .models
        .iter()
        .any(|model| model.name == field.field_type)
}

fn has_attribute(field: &Field, name: &str) -> bool {
    field
        .attributes
        .iter()
        .any(|attribute| attribute.name == name)
}

fn mapped_name<'a>(attributes: &'a [Attribute], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|attribute| attribute.name == name)
        .and_then(|attribute| attribute.arguments.first())
        .and_then(|argument| match &argument.value {
            Value::String(value) => Some(value.as_str()),
            _ => None,
        })
}

fn column_name(field: &Field) -> &str {
    mapped_name(&field.attributes, "map").unwrap_or(&field.name)
}

fn mapped_field_name(model: &Model, field_name: &str) -> Result<String, String> {
    model
        .fields
        .iter()
        .find(|field| field.name == field_name)
        .map(|field| column_name(field).to_owned())
        .ok_or_else(|| {
            format!(
                "relation refers to unknown scalar field `{}.{field_name}`",
                model.name
            )
        })
}

fn relation_fields(attribute: &Attribute, name: &str) -> Vec<String> {
    attribute
        .arguments
        .iter()
        .find(|argument| argument.name.as_deref() == Some(name))
        .and_then(|argument| match &argument.value {
            Value::List(values) => Some(
                values
                    .iter()
                    .filter_map(|value| match value {
                        Value::Identifier(name) => Some(name.clone()),
                        _ => None,
                    })
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_default()
}

fn has_relation_action(attribute: &Attribute, name: &str) -> bool {
    attribute
        .arguments
        .iter()
        .any(|argument| argument.name.as_deref() == Some(name))
}

fn referential_action(attribute: &Attribute, name: &str) -> Result<Option<String>, String> {
    let Some(argument) = attribute
        .arguments
        .iter()
        .find(|argument| argument.name.as_deref() == Some(name))
    else {
        return Ok(None);
    };
    let Value::Identifier(action) = &argument.value else {
        return Err(format!("relation action `{name}` must be an identifier"));
    };
    let sql = match action.as_str() {
        "Cascade" => "CASCADE",
        "Restrict" => "RESTRICT",
        "NoAction" => "NO ACTION",
        "SetNull" => "SET NULL",
        "SetDefault" => "SET DEFAULT",
        other => {
            return Err(format!("unsupported relation action `{other}` in `{name}`"));
        }
    };
    Ok(Some(sql.to_owned()))
}

fn unique_fields(attribute: &Attribute) -> Vec<String> {
    attribute
        .arguments
        .iter()
        .find_map(|argument| match &argument.value {
            Value::List(values) => Some(
                values
                    .iter()
                    .filter_map(|value| match value {
                        Value::Identifier(name) => Some(name.clone()),
                        _ => None,
                    })
                    .collect(),
            ),
            _ => None,
        })
        .unwrap_or_default()
}

fn named_string_argument<'a>(attribute: &'a Attribute, name: &str) -> Option<&'a str> {
    attribute
        .arguments
        .iter()
        .find(|argument| argument.name.as_deref() == Some(name))
        .and_then(|argument| match &argument.value {
            Value::String(value) => Some(value.as_str()),
            _ => None,
        })
}

fn primary_key_name(table: &str, columns: &[String]) -> String {
    constraint_name("pk", table, columns)
}

fn constraint_name(prefix: &str, table: &str, columns: &[String]) -> String {
    let source = format!("{prefix}:{table}:{}", columns.join(":"));
    let hash = stable_hash(source.as_bytes());
    format!("rustprisma_{prefix}_{hash:016x}")
}

fn stable_hash(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    })
}

fn quote_identifier(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

fn quote_identifiers(values: &[String]) -> String {
    values
        .iter()
        .map(|value| quote_identifier(value))
        .collect::<Vec<_>>()
        .join(", ")
}

fn quote_literal(value: &str) -> String {
    format!("'{}'", value.replace('\'', "''"))
}

#[cfg(test)]
mod tests {
    use rustprisma_schema::parse_and_validate;

    use super::plan_migration;

    const BASE_SCHEMA: &str = r#"
datasource db {
  provider = "postgresql"
  url = env("DATABASE_URL")
}
enum Role {
  USER
  ADMIN
}
model User {
  id Int @id @default(autoincrement())
  email String @unique @map("email_address")
  role Role @default(USER)
  posts Post[]
  @@map("app_users")
}
model Post {
  id Int @id @default(autoincrement())
  title String
  authorId Int
  author User @relation(fields: [authorId], references: [id], onDelete: Cascade, onUpdate: Restrict)
}
"#;

    #[test]
    fn initial_migration_creates_enums_mapped_tables_and_relation_constraints() {
        let schema = parse_and_validate(BASE_SCHEMA, "schema.prisma").unwrap();
        let plan = plan_migration(None, &schema, "schema.prisma").unwrap();

        assert!(
            plan.sql
                .contains("CREATE TYPE \"Role\" AS ENUM ('USER', 'ADMIN')")
        );
        assert!(plan.sql.contains("CREATE TABLE \"app_users\""));
        assert!(plan.sql.contains("\"email_address\" TEXT NOT NULL"));
        assert!(plan.sql.contains("GENERATED BY DEFAULT AS IDENTITY"));
        assert!(
            plan.sql
                .contains("FOREIGN KEY (\"authorId\") REFERENCES \"app_users\" (\"id\")")
        );
        assert!(plan.sql.contains("ON DELETE CASCADE ON UPDATE RESTRICT"));
        assert!(!plan.destructive);
    }

    #[test]
    fn local_datetime_fields_use_timestamp_without_time_zone() {
        let schema = parse_and_validate(
            &BASE_SCHEMA.replace(
                "  title String\n",
                "  title String\n  createdAt LocalDateTime @default(now())\n",
            ),
            "schema.prisma",
        )
        .unwrap();
        let plan = plan_migration(None, &schema, "schema.prisma").unwrap();

        assert!(plan.sql.contains(
            "\"createdAt\" TIMESTAMP WITHOUT TIME ZONE NOT NULL DEFAULT CURRENT_TIMESTAMP"
        ));
    }

    #[test]
    fn additive_column_and_enum_changes_are_non_destructive() {
        let previous = parse_and_validate(BASE_SCHEMA, "schema.prisma").unwrap();
        let current = parse_and_validate(
            &BASE_SCHEMA.replace(
                "  ADMIN\n}",
                "  ADMIN\n  GUEST\n}",
            ).replace("  email String @unique @map(\"email_address\")", "  email String @unique @map(\"email_address\")\n  active Boolean @default(true)"),
            "schema.prisma",
        )
        .unwrap();
        let plan = plan_migration(Some(&previous), &current, "schema.prisma").unwrap();

        assert!(
            plan.sql
                .contains("ALTER TYPE \"Role\" ADD VALUE IF NOT EXISTS 'GUEST'")
        );
        assert!(
            plan.sql
                .contains("ADD COLUMN \"active\" BOOLEAN NOT NULL DEFAULT TRUE")
        );
        assert!(!plan.destructive);
    }

    #[test]
    fn removed_columns_are_marked_destructive() {
        let previous = parse_and_validate(BASE_SCHEMA, "schema.prisma").unwrap();
        let current = parse_and_validate(
            &BASE_SCHEMA.replace("  email String @unique @map(\"email_address\")\n", ""),
            "schema.prisma",
        )
        .unwrap();
        let plan = plan_migration(Some(&previous), &current, "schema.prisma").unwrap();

        assert!(plan.destructive);
        assert!(plan.sql.contains("DROP COLUMN \"email_address\""));
    }

    #[test]
    fn enum_label_removal_requires_a_manual_migration() {
        let previous = parse_and_validate(BASE_SCHEMA, "schema.prisma").unwrap();
        let current =
            parse_and_validate(&BASE_SCHEMA.replace("  ADMIN\n", ""), "schema.prisma").unwrap();

        let errors = plan_migration(Some(&previous), &current, "schema.prisma").unwrap_err();

        assert!(
            errors[0]
                .message
                .contains("removing PostgreSQL enum labels")
        );
    }

    #[test]
    fn newly_added_enum_label_cannot_be_used_as_default_in_same_migration() {
        let previous = parse_and_validate(BASE_SCHEMA, "schema.prisma").unwrap();
        let current = parse_and_validate(
            &BASE_SCHEMA
                .replace("  ADMIN\n}", "  ADMIN\n  GUEST\n}")
                .replace("@default(USER)", "@default(GUEST)"),
            "schema.prisma",
        )
        .unwrap();

        let errors = plan_migration(Some(&previous), &current, "schema.prisma").unwrap_err();

        assert!(errors[0].message.contains("cannot be used as a default"));
    }

    #[test]
    fn invalid_default_function_type_is_rejected_before_sql_generation() {
        let schema = parse_and_validate(
            r#"
datasource db {
  provider = "postgresql"
  url = env("DATABASE_URL")
}
model Item {
  id Int @id
  count Int @default(now())
}
"#,
            "schema.prisma",
        )
        .unwrap();

        let errors = plan_migration(None, &schema, "schema.prisma").unwrap_err();

        assert!(errors[0].message.contains("requires a date-time field"));
    }

    #[test]
    fn set_null_referential_action_requires_nullable_foreign_key() {
        let schema = parse_and_validate(
            &BASE_SCHEMA.replace("onDelete: Cascade", "onDelete: SetNull"),
            "schema.prisma",
        )
        .unwrap();

        let errors = plan_migration(None, &schema, "schema.prisma").unwrap_err();

        assert!(
            errors[0]
                .message
                .contains("requires nullable foreign-key field")
        );
    }

    #[test]
    fn unknown_referential_action_is_rejected() {
        let schema = parse_and_validate(
            &BASE_SCHEMA.replace("onDelete: Cascade", "onDelete: DoSomething"),
            "schema.prisma",
        )
        .unwrap();

        let errors = plan_migration(None, &schema, "schema.prisma").unwrap_err();

        assert!(errors[0].message.contains("unsupported relation action"));
    }
}
