use chrono::{DateTime, NaiveDateTime, Utc};
use rust_decimal::Decimal;
use serde_json::Value as JsonValue;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ValueKind {
    Int,
    BigInt,
    Float,
    Decimal,
    Boolean,
    String,
    DateTime,
    LocalDateTime,
    Json,
    Bytes,
    Enum(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null(ValueKind),
    Int(i32),
    BigInt(i64),
    Float(f64),
    Decimal(Decimal),
    Boolean(bool),
    String(String),
    DateTime(DateTime<Utc>),
    LocalDateTime(NaiveDateTime),
    Json(JsonValue),
    Bytes(Vec<u8>),
    Enum {
        type_name: &'static str,
        value: String,
    },
}

pub trait IntoValue: Sized {
    const KIND: ValueKind;

    fn into_value(self) -> Value;
}

pub trait IntoFieldValue<T> {
    fn into_field_value(self) -> Value;
}

impl<T: IntoValue> IntoFieldValue<T> for T {
    fn into_field_value(self) -> Value {
        self.into_value()
    }
}

impl IntoValue for i32 {
    const KIND: ValueKind = ValueKind::Int;

    fn into_value(self) -> Value {
        Value::Int(self)
    }
}

impl IntoValue for i64 {
    const KIND: ValueKind = ValueKind::BigInt;

    fn into_value(self) -> Value {
        Value::BigInt(self)
    }
}

impl IntoValue for f64 {
    const KIND: ValueKind = ValueKind::Float;

    fn into_value(self) -> Value {
        Value::Float(self)
    }
}

impl IntoValue for Decimal {
    const KIND: ValueKind = ValueKind::Decimal;

    fn into_value(self) -> Value {
        Value::Decimal(self)
    }
}

impl IntoValue for bool {
    const KIND: ValueKind = ValueKind::Boolean;

    fn into_value(self) -> Value {
        Value::Boolean(self)
    }
}

impl IntoValue for String {
    const KIND: ValueKind = ValueKind::String;

    fn into_value(self) -> Value {
        Value::String(self)
    }
}

impl IntoValue for &str {
    const KIND: ValueKind = ValueKind::String;

    fn into_value(self) -> Value {
        Value::String(self.to_owned())
    }
}

impl IntoFieldValue<String> for &str {
    fn into_field_value(self) -> Value {
        Value::String(self.to_owned())
    }
}

impl IntoValue for DateTime<Utc> {
    const KIND: ValueKind = ValueKind::DateTime;

    fn into_value(self) -> Value {
        Value::DateTime(self)
    }
}

impl IntoValue for NaiveDateTime {
    const KIND: ValueKind = ValueKind::LocalDateTime;

    fn into_value(self) -> Value {
        Value::LocalDateTime(self)
    }
}

impl IntoValue for JsonValue {
    const KIND: ValueKind = ValueKind::Json;

    fn into_value(self) -> Value {
        Value::Json(self)
    }
}

impl IntoValue for Vec<u8> {
    const KIND: ValueKind = ValueKind::Bytes;

    fn into_value(self) -> Value {
        Value::Bytes(self)
    }
}

impl<T: IntoValue> IntoValue for Option<T> {
    const KIND: ValueKind = T::KIND;

    fn into_value(self) -> Value {
        self.map_or(Value::Null(T::KIND), IntoValue::into_value)
    }
}

impl<T: IntoValue> IntoFieldValue<Option<T>> for T {
    fn into_field_value(self) -> Value {
        self.into_value()
    }
}

impl IntoFieldValue<Option<String>> for &str {
    fn into_field_value(self) -> Value {
        Value::String(self.to_owned())
    }
}
