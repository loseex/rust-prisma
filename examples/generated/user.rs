#[allow(non_upper_case_globals)]
pub const id: ::rustprisma::Field<i32> = ::rustprisma::Field::new("id");
#[allow(non_upper_case_globals)]
pub const email: ::rustprisma::Field<String> = ::rustprisma::Field::new("email");
#[allow(non_upper_case_globals)]
pub const name: ::rustprisma::Field<String> = ::rustprisma::Field::new("name");
#[allow(non_upper_case_globals)]
pub const role: ::rustprisma::Field<super::role::Role> = ::rustprisma::Field::new("role");
#[allow(non_upper_case_globals)]
pub const created_at: ::rustprisma::Field<::chrono::DateTime<::chrono::Utc>> =
    ::rustprisma::Field::new("createdAt");

mod model {
    use super::super::role::Role;
    #[derive(Clone, Debug, ::sqlx::FromRow)]
    pub struct User {
        #[sqlx(rename = "id")]
        pub id: i32,
        #[sqlx(rename = "email")]
        pub email: String,
        #[sqlx(rename = "name")]
        pub name: Option<String>,
        #[sqlx(rename = "role")]
        pub role: Role,
        #[sqlx(rename = "createdAt")]
        pub created_at: ::chrono::DateTime<::chrono::Utc>,
    }

    #[derive(Clone, Debug)]
    pub struct UserCreate {
        pub email: String,
        pub name: Option<String>,
    }
    impl UserCreate {
        fn into_fields(self) -> Vec<(&'static str, ::rustprisma::Value)> {
            vec![
                ("email", ::rustprisma::IntoValue::into_value(self.email)),
                ("name", ::rustprisma::IntoValue::into_value(self.name)),
            ]
        }
    }

    #[derive(Clone, Debug, Default)]
    pub struct UserUpdate {
        pub email: Option<String>,
        pub name: Option<Option<String>>,
        pub role: Option<Role>,
        pub created_at: Option<::chrono::DateTime<::chrono::Utc>>,
    }
    impl UserUpdate {
        fn into_fields(self) -> Vec<(&'static str, ::rustprisma::Value)> {
            let mut fields = Vec::new();
            if let Some(value) = self.email {
                fields.push(("email", ::rustprisma::IntoValue::into_value(value)));
            }
            if let Some(value) = self.name {
                fields.push(("name", ::rustprisma::IntoValue::into_value(value)));
            }
            if let Some(value) = self.role {
                fields.push(("role", ::rustprisma::IntoValue::into_value(value)));
            }
            if let Some(value) = self.created_at {
                fields.push(("createdAt", ::rustprisma::IntoValue::into_value(value)));
            }
            fields
        }
    }

    pub struct UserClient<'a> {
        inner: ::rustprisma::ModelClient<'a, User>,
    }

    impl<'a> UserClient<'a> {
        #[doc(hidden)]
        pub fn new(inner: ::rustprisma::ModelClient<'a, User>) -> Self {
            Self { inner }
        }

        pub fn find_many(&self) -> ::rustprisma::FindManyQuery<'a, User> {
            self.inner.find_many()
        }

        pub fn find_first(&self) -> ::rustprisma::FindFirstQuery<'a, User> {
            self.inner.find_first()
        }

        pub async fn count(&self) -> ::rustprisma::Result<i64> {
            self.inner.count().await
        }
        pub async fn find_unique(&self, id: i32) -> ::rustprisma::Result<Option<User>> {
            self.inner
                .find_by_id("id", ::rustprisma::IntoValue::into_value(id))
                .await
        }
        pub async fn create(&self, data: UserCreate) -> ::rustprisma::Result<User> {
            self.inner.create_record(data.into_fields()).await
        }
        pub async fn create_many(
            &self,
            data: impl IntoIterator<Item = UserCreate>,
        ) -> ::rustprisma::Result<u64> {
            let rows = data.into_iter().map(UserCreate::into_fields).collect();
            self.inner.create_many_records(rows).await
        }
        pub async fn update(
            &self,
            id: i32,
            data: UserUpdate,
        ) -> ::rustprisma::Result<Option<User>> {
            self.inner
                .update_by_id(
                    "id",
                    ::rustprisma::IntoValue::into_value(id),
                    data.into_fields(),
                )
                .await
        }
        pub async fn update_many(
            &self,
            filter: ::rustprisma::Filter,
            data: UserUpdate,
        ) -> ::rustprisma::Result<u64> {
            self.inner.update_many(filter, data.into_fields()).await
        }
        pub async fn delete(&self, id: i32) -> ::rustprisma::Result<Option<User>> {
            self.inner
                .delete_by_id("id", ::rustprisma::IntoValue::into_value(id))
                .await
        }
        pub async fn delete_many(&self, filter: ::rustprisma::Filter) -> ::rustprisma::Result<u64> {
            self.inner.delete_many(filter).await
        }
    }
}

pub use model::{User, UserClient, UserCreate, UserUpdate};
