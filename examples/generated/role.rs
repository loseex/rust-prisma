#[derive(Clone, Debug, PartialEq, Eq, ::sqlx::Type)]
#[sqlx(type_name = "Role")]
pub enum Role {
    #[sqlx(rename = "USER")]
    User,
    #[sqlx(rename = "ADMIN")]
    Admin,
}

impl ::rustprisma::IntoValue for Role {
    const KIND: ::rustprisma::ValueKind = ::rustprisma::ValueKind::Enum("Role");

    fn into_value(self) -> ::rustprisma::Value {
        let value = match self {
            Self::User => "USER",
            Self::Admin => "ADMIN",
        };
        ::rustprisma::Value::Enum {
            type_name: "Role",
            value: value.to_owned(),
        }
    }
}
