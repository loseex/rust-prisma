#[derive(Clone, Debug, PartialEq, Eq, ::sqlx::Type)]
#[sqlx(type_name = "Role", rename_all = "snake_case")]
pub enum Role {
    User,
    Admin,
}

impl ::rustprisma::IntoValue for Role {
    const KIND: ::rustprisma::ValueKind = ::rustprisma::ValueKind::Enum("Role");

    fn into_value(self) -> ::rustprisma::Value {
        let value = match self {
            Self::User => "user",
            Self::Admin => "admin",
        };
        ::rustprisma::Value::Enum {
            type_name: "Role",
            value: value.to_owned(),
        }
    }
}
