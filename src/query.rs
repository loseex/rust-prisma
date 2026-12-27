use std::{future::Future, marker::PhantomData, pin::Pin};

use sqlx::{FromRow, Postgres, postgres::PgArguments};

use crate::{Client, Error, IntoFieldValue, Result, Value, ValueKind};

pub struct Field<T> {
    column: &'static str,
    marker: PhantomData<fn() -> T>,
}

impl<T> Copy for Field<T> {}

impl<T> Clone for Field<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Field<T> {
    #[doc(hidden)]
    pub const fn new(column: &'static str) -> Self {
        Self {
            column,
            marker: PhantomData,
        }
    }

    pub fn eq<V: IntoFieldValue<T>>(self, value: V) -> Filter {
        Filter::comparison(self.column, "=", value.into_field_value())
    }

    pub fn ne<V: IntoFieldValue<T>>(self, value: V) -> Filter {
        Filter::comparison(self.column, "<>", value.into_field_value())
    }

    pub fn gt<V: IntoFieldValue<T>>(self, value: V) -> Filter {
        Filter::comparison(self.column, ">", value.into_field_value())
    }

    pub fn gte<V: IntoFieldValue<T>>(self, value: V) -> Filter {
        Filter::comparison(self.column, ">=", value.into_field_value())
    }

    pub fn lt<V: IntoFieldValue<T>>(self, value: V) -> Filter {
        Filter::comparison(self.column, "<", value.into_field_value())
    }

    pub fn lte<V: IntoFieldValue<T>>(self, value: V) -> Filter {
        Filter::comparison(self.column, "<=", value.into_field_value())
    }

    pub fn is_null(self) -> Filter {
        Filter(FilterExpression::IsNull(self.column))
    }

    pub fn in_values<V: IntoFieldValue<T>>(self, values: impl IntoIterator<Item = V>) -> Filter {
        Filter(FilterExpression::In {
            column: self.column,
            values: values
                .into_iter()
                .map(IntoFieldValue::into_field_value)
                .collect(),
            negated: false,
        })
    }

    pub fn not_in<V: IntoFieldValue<T>>(self, values: impl IntoIterator<Item = V>) -> Filter {
        Filter(FilterExpression::In {
            column: self.column,
            values: values
                .into_iter()
                .map(IntoFieldValue::into_field_value)
                .collect(),
            negated: true,
        })
    }

    pub fn asc(self) -> OrderBy {
        OrderBy {
            column: self.column,
            direction: Direction::Ascending,
        }
    }

    pub fn desc(self) -> OrderBy {
        OrderBy {
            column: self.column,
            direction: Direction::Descending,
        }
    }
}

impl Field<String> {
    pub fn contains(self, value: impl Into<String>) -> Filter {
        Filter::comparison(
            self.column,
            "LIKE",
            Value::String(format!("%{}%", value.into())),
        )
    }

    pub fn starts_with(self, value: impl Into<String>) -> Filter {
        Filter::comparison(
            self.column,
            "LIKE",
            Value::String(format!("{}%", value.into())),
        )
    }

    pub fn ends_with(self, value: impl Into<String>) -> Filter {
        Filter::comparison(
            self.column,
            "LIKE",
            Value::String(format!("%{}", value.into())),
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Filter(FilterExpression);

#[derive(Clone, Debug, PartialEq)]
enum FilterExpression {
    Comparison {
        column: &'static str,
        operator: &'static str,
        value: Value,
    },
    In {
        column: &'static str,
        values: Vec<Value>,
        negated: bool,
    },
    IsNull(&'static str),
    And(Vec<FilterExpression>),
    Or(Vec<FilterExpression>),
    Not(Box<FilterExpression>),
}

impl Filter {
    fn comparison(column: &'static str, operator: &'static str, value: Value) -> Self {
        Self(FilterExpression::Comparison {
            column,
            operator,
            value,
        })
    }

    pub fn and(self, other: Self) -> Self {
        match (self.0, other.0) {
            (FilterExpression::And(mut left), FilterExpression::And(right)) => {
                left.extend(right);
                Self(FilterExpression::And(left))
            }
            (FilterExpression::And(mut left), right) => {
                left.push(right);
                Self(FilterExpression::And(left))
            }
            (left, FilterExpression::And(mut right)) => {
                right.insert(0, left);
                Self(FilterExpression::And(right))
            }
            (left, right) => Self(FilterExpression::And(vec![left, right])),
        }
    }

    pub fn or(self, other: Self) -> Self {
        match (self.0, other.0) {
            (FilterExpression::Or(mut left), FilterExpression::Or(right)) => {
                left.extend(right);
                Self(FilterExpression::Or(left))
            }
            (FilterExpression::Or(mut left), right) => {
                left.push(right);
                Self(FilterExpression::Or(left))
            }
            (left, FilterExpression::Or(mut right)) => {
                right.insert(0, left);
                Self(FilterExpression::Or(right))
            }
            (left, right) => Self(FilterExpression::Or(vec![left, right])),
        }
    }

    pub fn negate(self) -> Self {
        Self(FilterExpression::Not(Box::new(self.0)))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Direction {
    Ascending,
    Descending,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OrderBy {
    column: &'static str,
    direction: Direction,
}

pub struct ModelClient<'a, T> {
    client: &'a Client,
    table: &'static str,
    columns: &'static [&'static str],
    marker: PhantomData<fn() -> T>,
}

pub struct NoInclude;

type RelationLoadFuture<'a, T> = Pin<Box<dyn Future<Output = Result<Vec<T>>> + Send + 'a>>;

pub trait RelationInclude<T>: Send + Sync {
    type Output: Send;

    fn load<'a>(
        &'a self,
        client: &'a Client,
        records: Vec<T>,
    ) -> RelationLoadFuture<'a, Self::Output>;
}

impl<T: Send + 'static> RelationInclude<T> for NoInclude {
    type Output = T;

    fn load<'a>(
        &'a self,
        _client: &'a Client,
        records: Vec<T>,
    ) -> RelationLoadFuture<'a, Self::Output> {
        Box::pin(async move { Ok(records) })
    }
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct ModelMetadata {
    pub table: &'static str,
    pub columns: &'static [&'static str],
    pub id_column: &'static str,
    pub id_kind: ValueKind,
}

#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct RelationMetadata {
    pub target: ModelMetadata,
    pub foreign_key_column: &'static str,
    pub foreign_key_kind: ValueKind,
    pub foreign_key_on_parent: bool,
    pub foreign_key_nullable: bool,
    pub singular: bool,
    pub join_model: bool,
}

#[doc(hidden)]
#[derive(Debug)]
pub enum RelationOperation {
    Create {
        fields: Vec<(&'static str, Value)>,
        relations: Vec<RelationWrite>,
    },
    Connect(Value),
    Disconnect(Option<Value>),
    Update {
        id: Value,
        fields: Vec<(&'static str, Value)>,
        relations: Vec<RelationWrite>,
    },
    Delete(Value),
}

#[doc(hidden)]
#[derive(Debug)]
pub struct RelationWrite {
    pub metadata: RelationMetadata,
    pub operations: Vec<RelationOperation>,
}

impl RelationWrite {
    #[doc(hidden)]
    pub fn new(metadata: RelationMetadata, operations: Vec<RelationOperation>) -> Self {
        Self {
            metadata,
            operations,
        }
    }
}

impl<'a, T> ModelClient<'a, T> {
    pub(crate) fn new(
        client: &'a Client,
        table: &'static str,
        columns: &'static [&'static str],
    ) -> Self {
        Self {
            client,
            table,
            columns,
            marker: PhantomData,
        }
    }

    pub fn find_many(&self) -> FindManyQuery<'a, T> {
        FindManyQuery {
            client: self.client,
            table: self.table,
            columns: self.columns,
            filter: None,
            order_by: Vec::new(),
            limit: None,
            offset: None,
            include: NoInclude,
            marker: PhantomData,
        }
    }

    pub fn find_first(&self) -> FindFirstQuery<'a, T> {
        FindFirstQuery(self.find_many())
    }

    pub async fn count(&self) -> Result<i64> {
        let sql = format!("SELECT COUNT(*) FROM {}", quote_identifier(self.table));
        let count = sqlx::query_scalar::<_, i64>(&sql)
            .fetch_one(self.client.pool())
            .await?;
        Ok(count)
    }
}

impl<'a, T> ModelClient<'a, T>
where
    T: for<'row> FromRow<'row, sqlx::postgres::PgRow> + Send + Unpin,
{
    #[doc(hidden)]
    pub async fn find_by_id(&self, column: &str, value: Value) -> Result<Option<T>> {
        let mut writer = SqlWriter::default();
        writer.push("SELECT ");
        writer.push_columns(self.columns);
        writer.push(" FROM ");
        writer.push_identifier(self.table);
        writer.push(" WHERE ");
        writer.push_identifier(column);
        writer.push(" = ");
        writer.bind(value);
        writer.push(" LIMIT 1");
        execute_query_as(&writer)
            .fetch_optional(self.client.pool())
            .await
            .map_err(Into::into)
    }

    #[doc(hidden)]
    pub async fn create_record(&self, fields: Vec<(&'static str, Value)>) -> Result<T> {
        let mut writer = SqlWriter::default();
        writer.push("INSERT INTO ");
        writer.push_identifier(self.table);
        if fields.is_empty() {
            writer.push(" DEFAULT VALUES");
        } else {
            writer.push(" (");
            for (index, (column, _)) in fields.iter().enumerate() {
                if index > 0 {
                    writer.push(", ");
                }
                writer.push_identifier(column);
            }
            writer.push(") VALUES (");
            for (index, (_, value)) in fields.into_iter().enumerate() {
                if index > 0 {
                    writer.push(", ");
                }
                writer.bind(value);
            }
            writer.push(")");
        }
        writer.push(" RETURNING ");
        writer.push_columns(self.columns);
        execute_query_as(&writer)
            .fetch_one(self.client.pool())
            .await
            .map_err(Into::into)
    }

    #[doc(hidden)]
    pub async fn create_with_relations<F>(
        &self,
        id_column: &'static str,
        id_kind: ValueKind,
        fields: Vec<(&'static str, Value)>,
        relations: Vec<RelationWrite>,
        get_id: F,
    ) -> Result<T>
    where
        F: Fn(&T) -> Value,
    {
        let model = ModelMetadata {
            table: self.table,
            columns: self.columns,
            id_column,
            id_kind,
        };
        let mut transaction = self.client.pool().begin().await?;
        let mut fields = fields;
        prepare_parent_foreign_keys(&mut transaction, model, None, &mut fields, &relations).await?;
        let record = insert_record(&mut transaction, self.table, self.columns, fields).await?;
        let id = get_id(&record);
        execute_relation_writes(&mut transaction, model, &id, &relations).await?;
        transaction.commit().await?;
        Ok(record)
    }

    #[doc(hidden)]
    pub async fn update_by_id(
        &self,
        id_column: &str,
        id: Value,
        fields: Vec<(&'static str, Value)>,
    ) -> Result<Option<T>> {
        if fields.is_empty() {
            return self.find_by_id(id_column, id).await;
        }
        let mut writer = SqlWriter::default();
        writer.push("UPDATE ");
        writer.push_identifier(self.table);
        writer.push(" SET ");
        for (index, (column, value)) in fields.into_iter().enumerate() {
            if index > 0 {
                writer.push(", ");
            }
            writer.push_identifier(column);
            writer.push(" = ");
            writer.bind(value);
        }
        writer.push(" WHERE ");
        writer.push_identifier(id_column);
        writer.push(" = ");
        writer.bind(id);
        writer.push(" RETURNING ");
        writer.push_columns(self.columns);
        execute_query_as(&writer)
            .fetch_optional(self.client.pool())
            .await
            .map_err(Into::into)
    }

    #[doc(hidden)]
    pub async fn update_with_relations(
        &self,
        id_column: &'static str,
        id_kind: ValueKind,
        id: Value,
        fields: Vec<(&'static str, Value)>,
        relations: Vec<RelationWrite>,
    ) -> Result<Option<T>> {
        let model = ModelMetadata {
            table: self.table,
            columns: self.columns,
            id_column,
            id_kind,
        };
        let mut transaction = self.client.pool().begin().await?;
        if !record_exists(&mut transaction, model, &id).await? {
            return Ok(None);
        }
        let mut fields = fields;
        prepare_parent_foreign_keys(
            &mut transaction,
            model,
            Some(id.clone()),
            &mut fields,
            &relations,
        )
        .await?;
        let Some(record) = update_record(
            &mut transaction,
            self.table,
            self.columns,
            id_column,
            id.clone(),
            fields,
        )
        .await?
        else {
            return Ok(None);
        };
        execute_relation_writes(&mut transaction, model, &id, &relations).await?;
        transaction.commit().await?;
        Ok(Some(record))
    }

    #[doc(hidden)]
    pub async fn delete_by_id(&self, id_column: &str, id: Value) -> Result<Option<T>> {
        let mut writer = SqlWriter::default();
        writer.push("DELETE FROM ");
        writer.push_identifier(self.table);
        writer.push(" WHERE ");
        writer.push_identifier(id_column);
        writer.push(" = ");
        writer.bind(id);
        writer.push(" RETURNING ");
        writer.push_columns(self.columns);
        execute_query_as(&writer)
            .fetch_optional(self.client.pool())
            .await
            .map_err(Into::into)
    }

    #[doc(hidden)]
    pub async fn create_many_records(&self, rows: Vec<Vec<(&'static str, Value)>>) -> Result<u64> {
        if rows.is_empty() {
            return Ok(0);
        }
        if rows[0].is_empty() {
            let mut inserted = 0;
            for row in rows {
                if !row.is_empty() {
                    return Err(Error::InvalidQuery(
                        "bulk create rows must contain the same fields".to_owned(),
                    ));
                }
                self.create_record(row).await?;
                inserted += 1;
            }
            return Ok(inserted);
        }
        let writer = render_bulk_insert(self.table, &rows)?;
        let result = execute_command(&writer).execute(self.client.pool()).await?;
        Ok(result.rows_affected())
    }

    #[doc(hidden)]
    pub async fn update_many(
        &self,
        filter: Filter,
        fields: Vec<(&'static str, Value)>,
    ) -> Result<u64> {
        if fields.is_empty() {
            return Ok(0);
        }
        let mut writer = SqlWriter::default();
        writer.push("UPDATE ");
        writer.push_identifier(self.table);
        writer.push(" SET ");
        for (index, (column, value)) in fields.into_iter().enumerate() {
            if index > 0 {
                writer.push(", ");
            }
            writer.push_identifier(column);
            writer.push(" = ");
            writer.bind(value);
        }
        writer.push(" WHERE ");
        writer.filter(&filter.0);
        let result = execute_command(&writer).execute(self.client.pool()).await?;
        Ok(result.rows_affected())
    }

    #[doc(hidden)]
    pub async fn delete_many(&self, filter: Filter) -> Result<u64> {
        let mut writer = SqlWriter::default();
        writer.push("DELETE FROM ");
        writer.push_identifier(self.table);
        writer.push(" WHERE ");
        writer.filter(&filter.0);
        let result = execute_command(&writer).execute(self.client.pool()).await?;
        Ok(result.rows_affected())
    }
}

type NestedWriteFuture<'a, T> = Pin<Box<dyn Future<Output = Result<T>> + Send + 'a>>;

fn prepare_parent_foreign_keys<'a>(
    transaction: &'a mut sqlx::Transaction<'_, Postgres>,
    model: ModelMetadata,
    model_id: Option<Value>,
    fields: &'a mut Vec<(&'static str, Value)>,
    relations: &'a [RelationWrite],
) -> NestedWriteFuture<'a, ()> {
    Box::pin(async move {
        for relation in relations {
            let metadata = relation.metadata;
            if !metadata.foreign_key_on_parent {
                continue;
            }
            if metadata.singular && relation.operations.len() > 1 {
                return Err(Error::InvalidQuery(
                    "a singular relation accepts at most one nested operation".to_owned(),
                ));
            }
            for operation in &relation.operations {
                match operation {
                    RelationOperation::Create {
                        fields: nested_fields,
                        relations: nested_relations,
                    } => {
                        let id = create_dynamic(
                            transaction,
                            metadata.target,
                            nested_fields.clone(),
                            nested_relations,
                        )
                        .await?;
                        set_field(fields, metadata.foreign_key_column, id);
                    }
                    RelationOperation::Connect(id) => {
                        if !record_exists(transaction, metadata.target, id).await? {
                            return Err(nested_record_not_found());
                        }
                        set_field(fields, metadata.foreign_key_column, id.clone());
                    }
                    RelationOperation::Disconnect(expected_id) => {
                        if !metadata.foreign_key_nullable {
                            return Err(Error::InvalidQuery(
                                "cannot disconnect a required relation".to_owned(),
                            ));
                        }
                        if let (Some(parent_id), Some(expected_id)) =
                            (model_id.as_ref(), expected_id.as_ref())
                        {
                            let mut writer = SqlWriter::default();
                            writer.push("SELECT ");
                            writer.push_identifier(metadata.foreign_key_column);
                            writer.push(" FROM ");
                            writer.push_identifier(model.table);
                            writer.push(" WHERE ");
                            writer.push_identifier(model.id_column);
                            writer.push(" = ");
                            writer.bind(parent_id.clone());
                            writer.push(" FOR UPDATE");
                            if fetch_value(transaction, &writer, metadata.foreign_key_kind)
                                .await?
                                .as_ref()
                                != Some(expected_id)
                            {
                                return Err(nested_record_not_found());
                            }
                        }
                        set_field(
                            fields,
                            metadata.foreign_key_column,
                            Value::Null(metadata.foreign_key_kind),
                        );
                    }
                    RelationOperation::Update { .. } | RelationOperation::Delete(_) => {}
                }
            }
        }
        Ok(())
    })
}

fn create_dynamic<'a>(
    transaction: &'a mut sqlx::Transaction<'_, Postgres>,
    model: ModelMetadata,
    mut fields: Vec<(&'static str, Value)>,
    relations: &'a [RelationWrite],
) -> NestedWriteFuture<'a, Value> {
    Box::pin(async move {
        prepare_parent_foreign_keys(transaction, model, None, &mut fields, relations).await?;
        let id = insert_value(transaction, model, fields).await?;
        execute_relation_writes(transaction, model, &id, relations).await?;
        Ok(id)
    })
}

fn update_dynamic<'a>(
    transaction: &'a mut sqlx::Transaction<'_, Postgres>,
    model: ModelMetadata,
    id: Value,
    mut fields: Vec<(&'static str, Value)>,
    relations: &'a [RelationWrite],
) -> NestedWriteFuture<'a, ()> {
    Box::pin(async move {
        if !record_exists(transaction, model, &id).await? {
            return Err(nested_record_not_found());
        }
        prepare_parent_foreign_keys(transaction, model, Some(id.clone()), &mut fields, relations)
            .await?;
        update_fields(transaction, model, &id, fields).await?;
        execute_relation_writes(transaction, model, &id, relations).await
    })
}

fn execute_relation_writes<'a>(
    transaction: &'a mut sqlx::Transaction<'_, Postgres>,
    model: ModelMetadata,
    model_id: &'a Value,
    relations: &'a [RelationWrite],
) -> NestedWriteFuture<'a, ()> {
    Box::pin(async move {
        for relation in relations {
            let metadata = relation.metadata;
            if metadata.singular && relation.operations.len() > 1 {
                return Err(Error::InvalidQuery(
                    "a singular relation accepts at most one nested operation".to_owned(),
                ));
            }
            for operation in &relation.operations {
                if metadata.foreign_key_on_parent {
                    match operation {
                        RelationOperation::Create { .. }
                        | RelationOperation::Connect(_)
                        | RelationOperation::Disconnect(_) => continue,
                        RelationOperation::Update {
                            id,
                            fields,
                            relations,
                        } => {
                            ensure_related_record(transaction, model, model_id, metadata, id)
                                .await?;
                            update_dynamic(
                                transaction,
                                metadata.target,
                                id.clone(),
                                fields.clone(),
                                relations,
                            )
                            .await?;
                        }
                        RelationOperation::Delete(id) => {
                            ensure_related_record(transaction, model, model_id, metadata, id)
                                .await?;
                            if !metadata.foreign_key_nullable {
                                return Err(Error::InvalidQuery(
                                    "cannot delete a related record through a required relation"
                                        .to_owned(),
                                ));
                            }
                            let mut unlink = SqlWriter::default();
                            unlink.push("UPDATE ");
                            unlink.push_identifier(model.table);
                            unlink.push(" SET ");
                            unlink.push_identifier(metadata.foreign_key_column);
                            unlink.push(" = ");
                            unlink.bind(Value::Null(metadata.foreign_key_kind));
                            unlink.push(" WHERE ");
                            unlink.push_identifier(model.id_column);
                            unlink.push(" = ");
                            unlink.bind(model_id.clone());
                            unlink.push(" AND ");
                            unlink.push_identifier(metadata.foreign_key_column);
                            unlink.push(" = ");
                            unlink.bind(id.clone());
                            require_one_affected(
                                execute_command(&unlink)
                                    .execute(&mut **transaction)
                                    .await?
                                    .rows_affected(),
                            )?;
                            delete_by_id(transaction, metadata.target, id).await?;
                        }
                    }
                } else {
                    match operation {
                        RelationOperation::Create { fields, relations } => {
                            let mut child_fields = fields.clone();
                            set_field(
                                &mut child_fields,
                                metadata.foreign_key_column,
                                model_id.clone(),
                            );
                            create_dynamic(transaction, metadata.target, child_fields, relations)
                                .await?;
                        }
                        RelationOperation::Connect(id) => {
                            let mut writer = SqlWriter::default();
                            writer.push("UPDATE ");
                            writer.push_identifier(metadata.target.table);
                            writer.push(" SET ");
                            writer.push_identifier(metadata.foreign_key_column);
                            writer.push(" = ");
                            writer.bind(model_id.clone());
                            writer.push(" WHERE ");
                            writer.push_identifier(metadata.target.id_column);
                            writer.push(" = ");
                            writer.bind(id.clone());
                            require_one_affected(
                                execute_command(&writer)
                                    .execute(&mut **transaction)
                                    .await?
                                    .rows_affected(),
                            )?;
                        }
                        RelationOperation::Disconnect(id) => {
                            if metadata.join_model {
                                let writer =
                                    join_disconnect_writer(metadata, model_id, id.as_ref())?;
                                require_at_least_one_affected(
                                    execute_command(&writer)
                                        .execute(&mut **transaction)
                                        .await?
                                        .rows_affected(),
                                )?;
                                continue;
                            }
                            if !metadata.foreign_key_nullable {
                                return Err(Error::InvalidQuery(
                                    "cannot disconnect a required relation".to_owned(),
                                ));
                            }
                            if id.is_none() && !metadata.singular {
                                return Err(Error::InvalidQuery(
                                    "disconnecting a list relation requires a related record id"
                                        .to_owned(),
                                ));
                            }
                            let mut writer = SqlWriter::default();
                            writer.push("UPDATE ");
                            writer.push_identifier(metadata.target.table);
                            writer.push(" SET ");
                            writer.push_identifier(metadata.foreign_key_column);
                            writer.push(" = ");
                            writer.bind(Value::Null(metadata.foreign_key_kind));
                            writer.push(" WHERE ");
                            writer.push_identifier(metadata.foreign_key_column);
                            writer.push(" = ");
                            writer.bind(model_id.clone());
                            if let Some(id) = id {
                                writer.push(" AND ");
                                writer.push_identifier(metadata.target.id_column);
                                writer.push(" = ");
                                writer.bind(id.clone());
                            }
                            require_at_least_one_affected(
                                execute_command(&writer)
                                    .execute(&mut **transaction)
                                    .await?
                                    .rows_affected(),
                            )?;
                        }
                        RelationOperation::Update {
                            id,
                            fields,
                            relations,
                        } => {
                            ensure_related_record(transaction, model, model_id, metadata, id)
                                .await?;
                            update_dynamic(
                                transaction,
                                metadata.target,
                                id.clone(),
                                fields.clone(),
                                relations,
                            )
                            .await?;
                        }
                        RelationOperation::Delete(id) => {
                            ensure_related_record(transaction, model, model_id, metadata, id)
                                .await?;
                            let mut writer = SqlWriter::default();
                            writer.push("DELETE FROM ");
                            writer.push_identifier(metadata.target.table);
                            writer.push(" WHERE ");
                            writer.push_identifier(metadata.target.id_column);
                            writer.push(" = ");
                            writer.bind(id.clone());
                            writer.push(" AND ");
                            writer.push_identifier(metadata.foreign_key_column);
                            writer.push(" = ");
                            writer.bind(model_id.clone());
                            require_one_affected(
                                execute_command(&writer)
                                    .execute(&mut **transaction)
                                    .await?
                                    .rows_affected(),
                            )?;
                        }
                    }
                }
            }
        }
        Ok(())
    })
}

async fn ensure_related_record(
    transaction: &mut sqlx::Transaction<'_, Postgres>,
    parent: ModelMetadata,
    parent_id: &Value,
    relation: RelationMetadata,
    target_id: &Value,
) -> Result<()> {
    let value = if relation.foreign_key_on_parent {
        let mut writer = SqlWriter::default();
        writer.push("SELECT ");
        writer.push_identifier(relation.foreign_key_column);
        writer.push(" FROM ");
        writer.push_identifier(parent.table);
        writer.push(" WHERE ");
        writer.push_identifier(parent.id_column);
        writer.push(" = ");
        writer.bind(parent_id.clone());
        writer.push(" FOR UPDATE");
        fetch_value(transaction, &writer, relation.foreign_key_kind).await?
    } else {
        let mut writer = SqlWriter::default();
        writer.push("SELECT ");
        writer.push_identifier(relation.target.id_column);
        writer.push(" FROM ");
        writer.push_identifier(relation.target.table);
        writer.push(" WHERE ");
        writer.push_identifier(relation.target.id_column);
        writer.push(" = ");
        writer.bind(target_id.clone());
        writer.push(" AND ");
        writer.push_identifier(relation.foreign_key_column);
        writer.push(" = ");
        writer.bind(parent_id.clone());
        writer.push(" FOR UPDATE");
        fetch_value(transaction, &writer, relation.target.id_kind).await?
    };
    if value.as_ref() != Some(target_id) {
        return Err(nested_record_not_found());
    }
    Ok(())
}

fn join_disconnect_writer(
    relation: RelationMetadata,
    parent_id: &Value,
    target_id: Option<&Value>,
) -> Result<SqlWriter> {
    if target_id.is_none() && !relation.singular {
        return Err(Error::InvalidQuery(
            "disconnecting a list relation requires a related record id".to_owned(),
        ));
    }
    let mut writer = SqlWriter::default();
    writer.push("DELETE FROM ");
    writer.push_identifier(relation.target.table);
    writer.push(" WHERE ");
    writer.push_identifier(relation.foreign_key_column);
    writer.push(" = ");
    writer.bind(parent_id.clone());
    if let Some(target_id) = target_id {
        writer.push(" AND ");
        writer.push_identifier(relation.target.id_column);
        writer.push(" = ");
        writer.bind(target_id.clone());
    }
    Ok(writer)
}

async fn insert_record<T>(
    transaction: &mut sqlx::Transaction<'_, Postgres>,
    table: &'static str,
    columns: &'static [&'static str],
    fields: Vec<(&'static str, Value)>,
) -> Result<T>
where
    T: for<'row> FromRow<'row, sqlx::postgres::PgRow> + Send + Unpin,
{
    let mut writer = insert_writer(table, fields);
    writer.push(" RETURNING ");
    writer.push_columns(columns);
    execute_query_as(&writer)
        .fetch_one(&mut **transaction)
        .await
        .map_err(Into::into)
}

async fn insert_value(
    transaction: &mut sqlx::Transaction<'_, Postgres>,
    model: ModelMetadata,
    fields: Vec<(&'static str, Value)>,
) -> Result<Value> {
    let mut writer = insert_writer(model.table, fields);
    writer.push(" RETURNING ");
    writer.push_identifier(model.id_column);
    fetch_value(transaction, &writer, model.id_kind)
        .await?
        .ok_or_else(nested_record_not_found)
}

fn insert_writer(table: &'static str, fields: Vec<(&'static str, Value)>) -> SqlWriter {
    let mut writer = SqlWriter::default();
    writer.push("INSERT INTO ");
    writer.push_identifier(table);
    if fields.is_empty() {
        writer.push(" DEFAULT VALUES");
    } else {
        writer.push(" (");
        for (index, (column, _)) in fields.iter().enumerate() {
            if index > 0 {
                writer.push(", ");
            }
            writer.push_identifier(column);
        }
        writer.push(") VALUES (");
        for (index, (_, value)) in fields.into_iter().enumerate() {
            if index > 0 {
                writer.push(", ");
            }
            writer.bind(value);
        }
        writer.push(")");
    }
    writer
}

async fn update_record<T>(
    transaction: &mut sqlx::Transaction<'_, Postgres>,
    table: &'static str,
    columns: &'static [&'static str],
    id_column: &'static str,
    id: Value,
    fields: Vec<(&'static str, Value)>,
) -> Result<Option<T>>
where
    T: for<'row> FromRow<'row, sqlx::postgres::PgRow> + Send + Unpin,
{
    if fields.is_empty() {
        let mut writer = SqlWriter::default();
        writer.push("SELECT ");
        writer.push_columns(columns);
        writer.push(" FROM ");
        writer.push_identifier(table);
        writer.push(" WHERE ");
        writer.push_identifier(id_column);
        writer.push(" = ");
        writer.bind(id);
        return execute_query_as(&writer)
            .fetch_optional(&mut **transaction)
            .await
            .map_err(Into::into);
    }
    let mut writer = update_writer(table, id_column, id, fields);
    writer.push(" RETURNING ");
    writer.push_columns(columns);
    execute_query_as(&writer)
        .fetch_optional(&mut **transaction)
        .await
        .map_err(Into::into)
}

async fn update_fields(
    transaction: &mut sqlx::Transaction<'_, Postgres>,
    model: ModelMetadata,
    id: &Value,
    fields: Vec<(&'static str, Value)>,
) -> Result<()> {
    if fields.is_empty() {
        return Ok(());
    }
    let writer = update_writer(model.table, model.id_column, id.clone(), fields);
    require_one_affected(
        execute_command(&writer)
            .execute(&mut **transaction)
            .await?
            .rows_affected(),
    )
}

fn update_writer(
    table: &'static str,
    id_column: &'static str,
    id: Value,
    fields: Vec<(&'static str, Value)>,
) -> SqlWriter {
    let mut writer = SqlWriter::default();
    writer.push("UPDATE ");
    writer.push_identifier(table);
    writer.push(" SET ");
    for (index, (column, value)) in fields.into_iter().enumerate() {
        if index > 0 {
            writer.push(", ");
        }
        writer.push_identifier(column);
        writer.push(" = ");
        writer.bind(value);
    }
    writer.push(" WHERE ");
    writer.push_identifier(id_column);
    writer.push(" = ");
    writer.bind(id);
    writer
}

async fn delete_by_id(
    transaction: &mut sqlx::Transaction<'_, Postgres>,
    model: ModelMetadata,
    id: &Value,
) -> Result<()> {
    let mut writer = SqlWriter::default();
    writer.push("DELETE FROM ");
    writer.push_identifier(model.table);
    writer.push(" WHERE ");
    writer.push_identifier(model.id_column);
    writer.push(" = ");
    writer.bind(id.clone());
    require_one_affected(
        execute_command(&writer)
            .execute(&mut **transaction)
            .await?
            .rows_affected(),
    )
}

async fn record_exists(
    transaction: &mut sqlx::Transaction<'_, Postgres>,
    model: ModelMetadata,
    id: &Value,
) -> Result<bool> {
    let mut writer = SqlWriter::default();
    writer.push("SELECT ");
    writer.push_identifier(model.id_column);
    writer.push(" FROM ");
    writer.push_identifier(model.table);
    writer.push(" WHERE ");
    writer.push_identifier(model.id_column);
    writer.push(" = ");
    writer.bind(id.clone());
    Ok(fetch_value(transaction, &writer, model.id_kind)
        .await?
        .is_some())
}

async fn fetch_value(
    transaction: &mut sqlx::Transaction<'_, Postgres>,
    writer: &SqlWriter,
    kind: ValueKind,
) -> Result<Option<Value>> {
    macro_rules! fetch_typed {
        ($type:ty, $map:expr) => {
            execute_query_as::<(Option<$type>,)>(writer)
                .fetch_optional(&mut **transaction)
                .await?
                .map(|(value,)| value.map($map).unwrap_or(Value::Null(kind)))
        };
    }
    let value = match kind {
        ValueKind::Int => fetch_typed!(i32, Value::Int),
        ValueKind::BigInt => fetch_typed!(i64, Value::BigInt),
        ValueKind::Float => fetch_typed!(f64, Value::Float),
        ValueKind::Decimal => fetch_typed!(rust_decimal::Decimal, Value::Decimal),
        ValueKind::Boolean => fetch_typed!(bool, Value::Boolean),
        ValueKind::String => fetch_typed!(String, Value::String),
        ValueKind::DateTime => fetch_typed!(chrono::DateTime<chrono::Utc>, Value::DateTime),
        ValueKind::LocalDateTime => fetch_typed!(chrono::NaiveDateTime, Value::LocalDateTime),
        ValueKind::Json => fetch_typed!(serde_json::Value, Value::Json),
        ValueKind::Bytes => fetch_typed!(Vec<u8>, Value::Bytes),
        ValueKind::Enum(type_name) => {
            fetch_typed!(String, |value| Value::Enum { type_name, value })
        }
    };
    Ok(value)
}

fn set_field(fields: &mut Vec<(&'static str, Value)>, column: &'static str, value: Value) {
    if let Some((_, current)) = fields.iter_mut().find(|(name, _)| *name == column) {
        *current = value;
    } else {
        fields.push((column, value));
    }
}

fn require_one_affected(rows_affected: u64) -> Result<()> {
    if rows_affected != 1 {
        return Err(nested_record_not_found());
    }
    Ok(())
}

fn require_at_least_one_affected(rows_affected: u64) -> Result<()> {
    if rows_affected == 0 {
        return Err(nested_record_not_found());
    }
    Ok(())
}

fn nested_record_not_found() -> Error {
    Error::InvalidQuery("nested relation operation did not match a related record".to_owned())
}

pub struct FindManyQuery<'a, T, I = NoInclude> {
    client: &'a Client,
    table: &'static str,
    columns: &'static [&'static str],
    filter: Option<Filter>,
    order_by: Vec<OrderBy>,
    limit: Option<u64>,
    offset: Option<u64>,
    include: I,
    marker: PhantomData<fn() -> T>,
}

impl<'a, T, I> FindManyQuery<'a, T, I> {
    pub fn filter(mut self, filter: Filter) -> Self {
        self.filter = Some(match self.filter.take() {
            Some(existing) => existing.and(filter),
            None => filter,
        });
        self
    }

    pub fn order_by(mut self, order_by: OrderBy) -> Self {
        self.order_by.push(order_by);
        self
    }

    pub fn limit(mut self, limit: u64) -> Self {
        self.limit = Some(limit);
        self
    }

    pub fn offset(mut self, offset: u64) -> Self {
        self.offset = Some(offset);
        self
    }

    pub fn include<R>(self, include: R) -> FindManyQuery<'a, T, R> {
        FindManyQuery {
            client: self.client,
            table: self.table,
            columns: self.columns,
            filter: self.filter,
            order_by: self.order_by,
            limit: self.limit,
            offset: self.offset,
            include,
            marker: PhantomData,
        }
    }
}

impl<'a, T, I> FindManyQuery<'a, T, I>
where
    T: for<'row> FromRow<'row, sqlx::postgres::PgRow> + Send + Unpin,
    I: RelationInclude<T>,
{
    pub async fn exec(self) -> Result<Vec<I::Output>> {
        let writer = self.render()?;
        let records = execute_query_as(&writer)
            .fetch_all(self.client.pool())
            .await
            .map_err(Error::from)?;
        self.include.load(self.client, records).await
    }
}

impl<'a, T, I> FindManyQuery<'a, T, I> {
    fn render(&self) -> Result<SqlWriter> {
        let mut writer = SqlWriter::default();
        writer.push("SELECT ");
        writer.push_columns(self.columns);
        writer.push(" FROM ");
        writer.push_identifier(self.table);
        if let Some(filter) = &self.filter {
            writer.push(" WHERE ");
            writer.filter(&filter.0);
        }
        if !self.order_by.is_empty() {
            writer.push(" ORDER BY ");
            for (index, order) in self.order_by.iter().enumerate() {
                if index > 0 {
                    writer.push(", ");
                }
                writer.push_identifier(order.column);
                writer.push(match order.direction {
                    Direction::Ascending => " ASC",
                    Direction::Descending => " DESC",
                });
            }
        }
        push_pagination(&mut writer, self.limit, self.offset)?;
        Ok(writer)
    }
}

pub struct FindFirstQuery<'a, T, I = NoInclude>(FindManyQuery<'a, T, I>);

impl<'a, T, I> FindFirstQuery<'a, T, I> {
    pub fn filter(mut self, filter: Filter) -> Self {
        self.0 = self.0.filter(filter);
        self
    }

    pub fn order_by(mut self, order_by: OrderBy) -> Self {
        self.0 = self.0.order_by(order_by);
        self
    }

    pub fn include<R>(self, include: R) -> FindFirstQuery<'a, T, R> {
        FindFirstQuery(self.0.include(include))
    }
}

impl<'a, T, I> FindFirstQuery<'a, T, I>
where
    T: for<'row> FromRow<'row, sqlx::postgres::PgRow> + Send + Unpin,
    I: RelationInclude<T>,
{
    pub async fn exec(mut self) -> Result<Option<I::Output>> {
        self.0.limit = Some(1);
        Ok(self.0.exec().await?.into_iter().next())
    }
}

#[derive(Default)]
struct SqlWriter {
    sql: String,
    values: Vec<Value>,
}

impl SqlWriter {
    fn push(&mut self, sql: &str) {
        self.sql.push_str(sql);
    }

    fn push_identifier(&mut self, identifier: &str) {
        self.sql.push_str(&quote_identifier(identifier));
    }

    fn push_columns(&mut self, columns: &[&str]) {
        for (index, column) in columns.iter().enumerate() {
            if index > 0 {
                self.push(", ");
            }
            self.push_identifier(column);
        }
    }

    fn bind(&mut self, value: Value) {
        let parameter = self.values.len() + 1;
        self.values.push(value);
        self.sql.push('$');
        self.sql.push_str(&parameter.to_string());
        let enum_type = match self.values.last() {
            Some(Value::Enum { type_name, .. } | Value::Null(ValueKind::Enum(type_name))) => {
                Some(*type_name)
            }
            _ => None,
        };
        if let Some(type_name) = enum_type {
            self.push("::");
            self.push_identifier(type_name);
        }
    }

    fn filter(&mut self, expression: &FilterExpression) {
        match expression {
            FilterExpression::Comparison {
                column,
                operator,
                value,
            } => {
                self.push_identifier(column);
                self.push(" ");
                self.push(operator);
                self.push(" ");
                self.bind(value.clone());
            }
            FilterExpression::In {
                column,
                values,
                negated,
            } => {
                if values.is_empty() {
                    self.push(if *negated { "TRUE" } else { "FALSE" });
                    return;
                }
                self.push_identifier(column);
                self.push(if *negated { " NOT IN (" } else { " IN (" });
                for (index, value) in values.iter().enumerate() {
                    if index > 0 {
                        self.push(", ");
                    }
                    self.bind(value.clone());
                }
                self.push(")");
            }
            FilterExpression::IsNull(column) => {
                self.push_identifier(column);
                self.push(" IS NULL");
            }
            FilterExpression::And(filters) => self.filter_group(filters, " AND "),
            FilterExpression::Or(filters) => self.filter_group(filters, " OR "),
            FilterExpression::Not(filter) => {
                self.push("NOT (");
                self.filter(filter);
                self.push(")");
            }
        }
    }

    fn filter_group(&mut self, filters: &[FilterExpression], separator: &str) {
        self.push("(");
        for (index, filter) in filters.iter().enumerate() {
            if index > 0 {
                self.push(separator);
            }
            self.filter(filter);
        }
        self.push(")");
    }
}

fn quote_identifier(identifier: &str) -> String {
    format!("\"{}\"", identifier.replace('"', "\"\""))
}

fn render_bulk_insert(table: &str, rows: &[Vec<(&'static str, Value)>]) -> Result<SqlWriter> {
    let Some(first_row) = rows.first() else {
        return Ok(SqlWriter::default());
    };
    let columns = first_row
        .iter()
        .map(|(column, _)| *column)
        .collect::<Vec<_>>();
    if columns.is_empty() {
        return Err(Error::InvalidQuery(
            "bulk insert requires at least one field".to_owned(),
        ));
    }
    if rows
        .iter()
        .any(|row| row.iter().map(|(column, _)| *column).collect::<Vec<_>>() != columns)
    {
        return Err(Error::InvalidQuery(
            "bulk create rows must contain the same fields in the same order".to_owned(),
        ));
    }

    let mut writer = SqlWriter::default();
    writer.push("INSERT INTO ");
    writer.push_identifier(table);
    writer.push(" (");
    for (index, column) in columns.iter().enumerate() {
        if index > 0 {
            writer.push(", ");
        }
        writer.push_identifier(column);
    }
    writer.push(") VALUES ");
    for (row_index, row) in rows.iter().enumerate() {
        if row_index > 0 {
            writer.push(", ");
        }
        writer.push("(");
        for (column_index, (_, value)) in row.iter().enumerate() {
            if column_index > 0 {
                writer.push(", ");
            }
            writer.bind(value.clone());
        }
        writer.push(")");
    }
    Ok(writer)
}

fn push_pagination(writer: &mut SqlWriter, limit: Option<u64>, offset: Option<u64>) -> Result<()> {
    if let Some(limit) = limit {
        let limit = i64::try_from(limit)
            .map_err(|_| Error::InvalidQuery("limit exceeds PostgreSQL BIGINT range".to_owned()))?;
        writer.push(" LIMIT ");
        writer.bind(Value::BigInt(limit));
    }
    if let Some(offset) = offset {
        let offset = i64::try_from(offset).map_err(|_| {
            Error::InvalidQuery("offset exceeds PostgreSQL BIGINT range".to_owned())
        })?;
        writer.push(" OFFSET ");
        writer.bind(Value::BigInt(offset));
    }
    Ok(())
}

fn execute_command<'query>(
    writer: &'query SqlWriter,
) -> sqlx::query::Query<'query, Postgres, PgArguments> {
    let mut query = sqlx::query(&writer.sql);
    for value in writer.values.iter().cloned() {
        query = bind_command(query, value);
    }
    query
}

fn bind_command<'query>(
    query: sqlx::query::Query<'query, Postgres, PgArguments>,
    value: Value,
) -> sqlx::query::Query<'query, Postgres, PgArguments> {
    match value {
        Value::Null(ValueKind::Int) => query.bind(Option::<i32>::None),
        Value::Null(ValueKind::BigInt) => query.bind(Option::<i64>::None),
        Value::Null(ValueKind::Float) => query.bind(Option::<f64>::None),
        Value::Null(ValueKind::Decimal) => query.bind(Option::<rust_decimal::Decimal>::None),
        Value::Null(ValueKind::Boolean) => query.bind(Option::<bool>::None),
        Value::Null(ValueKind::String | ValueKind::Enum(_)) => query.bind(Option::<String>::None),
        Value::Null(ValueKind::DateTime) => {
            query.bind(Option::<chrono::DateTime<chrono::Utc>>::None)
        }
        Value::Null(ValueKind::LocalDateTime) => query.bind(Option::<chrono::NaiveDateTime>::None),
        Value::Null(ValueKind::Json) => query.bind(Option::<serde_json::Value>::None),
        Value::Null(ValueKind::Bytes) => query.bind(Option::<Vec<u8>>::None),
        Value::Int(value) => query.bind(value),
        Value::BigInt(value) => query.bind(value),
        Value::Float(value) => query.bind(value),
        Value::Decimal(value) => query.bind(value),
        Value::Boolean(value) => query.bind(value),
        Value::String(value) => query.bind(value),
        Value::DateTime(value) => query.bind(value),
        Value::LocalDateTime(value) => query.bind(value),
        Value::Json(value) => query.bind(value),
        Value::Bytes(value) => query.bind(value),
        Value::Enum { value, .. } => query.bind(value),
    }
}

fn execute_query_as<'query, T>(
    writer: &'query SqlWriter,
) -> sqlx::query::QueryAs<'query, Postgres, T, PgArguments>
where
    T: for<'row> FromRow<'row, sqlx::postgres::PgRow>,
{
    let mut query = sqlx::query_as::<_, T>(&writer.sql);
    for value in writer.values.iter().cloned() {
        query = bind_query_as(query, value);
    }
    query
}

fn bind_query_as<'query, T>(
    query: sqlx::query::QueryAs<'query, Postgres, T, PgArguments>,
    value: Value,
) -> sqlx::query::QueryAs<'query, Postgres, T, PgArguments> {
    match value {
        Value::Null(ValueKind::Int) => query.bind(Option::<i32>::None),
        Value::Null(ValueKind::BigInt) => query.bind(Option::<i64>::None),
        Value::Null(ValueKind::Float) => query.bind(Option::<f64>::None),
        Value::Null(ValueKind::Decimal) => query.bind(Option::<rust_decimal::Decimal>::None),
        Value::Null(ValueKind::Boolean) => query.bind(Option::<bool>::None),
        Value::Null(ValueKind::String | ValueKind::Enum(_)) => query.bind(Option::<String>::None),
        Value::Null(ValueKind::DateTime) => {
            query.bind(Option::<chrono::DateTime<chrono::Utc>>::None)
        }
        Value::Null(ValueKind::LocalDateTime) => query.bind(Option::<chrono::NaiveDateTime>::None),
        Value::Null(ValueKind::Json) => query.bind(Option::<serde_json::Value>::None),
        Value::Null(ValueKind::Bytes) => query.bind(Option::<Vec<u8>>::None),
        Value::Int(value) => query.bind(value),
        Value::BigInt(value) => query.bind(value),
        Value::Float(value) => query.bind(value),
        Value::Decimal(value) => query.bind(value),
        Value::Boolean(value) => query.bind(value),
        Value::String(value) => query.bind(value),
        Value::DateTime(value) => query.bind(value),
        Value::LocalDateTime(value) => query.bind(value),
        Value::Json(value) => query.bind(value),
        Value::Bytes(value) => query.bind(value),
        Value::Enum { value, .. } => query.bind(value),
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Field, ModelMetadata, RelationMetadata, SqlWriter, insert_writer, join_disconnect_writer,
        push_pagination, render_bulk_insert, set_field,
    };
    use crate::{Error, Value, ValueKind};

    #[allow(non_upper_case_globals)]
    const email: Field<String> = Field::new("email");
    #[allow(non_upper_case_globals)]
    const age: Field<i32> = Field::new("age");

    #[test]
    fn filters_keep_values_out_of_sql_and_bind_them_in_order() {
        let filter = email
            .eq("dev@example.com")
            .and(age.gte(18))
            .or(email.contains("%'; DROP TABLE users; --"));
        let mut writer = SqlWriter::default();
        writer.filter(&filter.0);

        assert_eq!(
            writer.sql,
            "((\"email\" = $1 AND \"age\" >= $2) OR \"email\" LIKE $3)"
        );
        assert_eq!(writer.values.len(), 3);
        assert!(!writer.sql.contains("dev@example.com"));
        assert!(!writer.sql.contains("DROP TABLE"));
    }

    #[test]
    fn empty_in_filters_have_defined_boolean_semantics() {
        let mut include = SqlWriter::default();
        include.filter(&age.in_values(std::iter::empty::<i32>()).0);
        let mut exclude = SqlWriter::default();
        exclude.filter(&age.not_in(std::iter::empty::<i32>()).0);

        assert_eq!(include.sql, "FALSE");
        assert_eq!(exclude.sql, "TRUE");
    }

    #[test]
    fn identifiers_are_quoted_and_escaped() {
        let filter = Field::<String>::new("name\" OR TRUE --").eq("value");
        let mut writer = SqlWriter::default();
        writer.filter(&filter.0);

        assert_eq!(writer.sql, "\"name\"\" OR TRUE --\" = $1");
    }

    #[test]
    fn local_datetime_filters_bind_naive_datetime_values() {
        let value = chrono::NaiveDate::from_ymd_opt(2025, 1, 2)
            .unwrap()
            .and_hms_opt(3, 4, 5)
            .unwrap();
        let filter = Field::<chrono::NaiveDateTime>::new("created_at").eq(value);
        let mut writer = SqlWriter::default();
        writer.filter(&filter.0);

        assert_eq!(writer.values, vec![Value::LocalDateTime(value)]);
    }

    #[test]
    fn pagination_uses_bind_parameters_and_rejects_overflow() {
        let mut writer = SqlWriter::default();
        push_pagination(&mut writer, Some(50), Some(10)).unwrap();

        assert_eq!(writer.sql, " LIMIT $1 OFFSET $2");
        assert_eq!(writer.values, vec![Value::BigInt(50), Value::BigInt(10)]);
        assert!(matches!(
            push_pagination(&mut SqlWriter::default(), Some(u64::MAX), None),
            Err(Error::InvalidQuery(_))
        ));
    }

    #[test]
    fn bulk_insert_binds_every_value_and_rejects_inconsistent_rows() {
        let rows = vec![
            vec![("email", Value::String("first@example.com".to_owned()))],
            vec![("email", Value::String("second@example.com".to_owned()))],
        ];
        let writer = render_bulk_insert("User", &rows).unwrap();

        assert_eq!(
            writer.sql,
            "INSERT INTO \"User\" (\"email\") VALUES ($1), ($2)"
        );
        assert_eq!(writer.values.len(), 2);
        assert!(!writer.sql.contains("first@example.com"));

        let inconsistent = vec![
            vec![("email", Value::String("first@example.com".to_owned()))],
            vec![("name", Value::String("second".to_owned()))],
        ];
        assert!(render_bulk_insert("User", &inconsistent).is_err());
    }

    #[test]
    fn nested_create_overrides_foreign_key_with_the_parent_id() {
        let mut fields = vec![
            ("title", Value::String("nested".to_owned())),
            ("authorId", Value::Int(1)),
        ];
        set_field(&mut fields, "authorId", Value::Int(42));

        let writer = insert_writer("Post", fields);

        assert_eq!(
            writer.sql,
            "INSERT INTO \"Post\" (\"title\", \"authorId\") VALUES ($1, $2)"
        );
        assert_eq!(
            writer.values,
            vec![Value::String("nested".to_owned()), Value::Int(42)]
        );
    }

    #[test]
    fn nested_disconnect_uses_a_typed_null_foreign_key() {
        let mut fields = vec![("authorId", Value::Int(42))];
        set_field(&mut fields, "authorId", Value::Null(ValueKind::Int));

        assert_eq!(fields, vec![("authorId", Value::Null(ValueKind::Int))]);
    }

    #[test]
    fn join_model_disconnect_deletes_only_the_selected_link() {
        let relation = RelationMetadata {
            target: ModelMetadata {
                table: "Membership",
                columns: &["id", "userId", "roleId"],
                id_column: "id",
                id_kind: ValueKind::Int,
            },
            foreign_key_column: "userId",
            foreign_key_kind: ValueKind::Int,
            foreign_key_on_parent: false,
            foreign_key_nullable: false,
            singular: false,
            join_model: true,
        };
        let writer =
            join_disconnect_writer(relation, &Value::Int(7), Some(&Value::Int(23))).unwrap();

        assert_eq!(
            writer.sql,
            "DELETE FROM \"Membership\" WHERE \"userId\" = $1 AND \"id\" = $2"
        );
        assert_eq!(writer.values, vec![Value::Int(7), Value::Int(23)]);
        assert!(join_disconnect_writer(relation, &Value::Int(7), None).is_err());
    }
}
