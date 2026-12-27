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

pub trait RelationInclude<T>: Send + Sync {
    type Output: Send;

    fn load<'a>(
        &'a self,
        client: &'a Client,
        records: Vec<T>,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Self::Output>>> + Send + 'a>>;
}

impl<T: Send + 'static> RelationInclude<T> for NoInclude {
    type Output = T;

    fn load<'a>(
        &'a self,
        _client: &'a Client,
        records: Vec<T>,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<Self::Output>>> + Send + 'a>> {
        Box::pin(async move { Ok(records) })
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
        Value::Null(ValueKind::Json) => query.bind(Option::<serde_json::Value>::None),
        Value::Null(ValueKind::Bytes) => query.bind(Option::<Vec<u8>>::None),
        Value::Int(value) => query.bind(value),
        Value::BigInt(value) => query.bind(value),
        Value::Float(value) => query.bind(value),
        Value::Decimal(value) => query.bind(value),
        Value::Boolean(value) => query.bind(value),
        Value::String(value) => query.bind(value),
        Value::DateTime(value) => query.bind(value),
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
        Value::Null(ValueKind::Json) => query.bind(Option::<serde_json::Value>::None),
        Value::Null(ValueKind::Bytes) => query.bind(Option::<Vec<u8>>::None),
        Value::Int(value) => query.bind(value),
        Value::BigInt(value) => query.bind(value),
        Value::Float(value) => query.bind(value),
        Value::Decimal(value) => query.bind(value),
        Value::Boolean(value) => query.bind(value),
        Value::String(value) => query.bind(value),
        Value::DateTime(value) => query.bind(value),
        Value::Json(value) => query.bind(value),
        Value::Bytes(value) => query.bind(value),
        Value::Enum { value, .. } => query.bind(value),
    }
}

#[cfg(test)]
mod tests {
    use super::{Field, SqlWriter, push_pagination, render_bulk_insert};
    use crate::{Error, Value};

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
}
