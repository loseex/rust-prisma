#[allow(non_upper_case_globals)]
pub const id: ::rustprisma::Field<i32> = ::rustprisma::Field::new("id");
#[allow(non_upper_case_globals)]
pub const title: ::rustprisma::Field<String> = ::rustprisma::Field::new("title");
#[allow(non_upper_case_globals)]
pub const published: ::rustprisma::Field<bool> = ::rustprisma::Field::new("published");
#[allow(non_upper_case_globals)]
pub const author_id: ::rustprisma::Field<i32> = ::rustprisma::Field::new("authorId");

mod model {
    use super::super::user::User;
    #[derive(Clone, Debug, ::sqlx::FromRow)]
    pub struct Post {
        #[sqlx(rename = "id")]
        pub id: i32,
        #[sqlx(rename = "title")]
        pub title: String,
        #[sqlx(rename = "published")]
        pub published: bool,
        #[sqlx(rename = "authorId")]
        pub author_id: i32,
    }

    #[derive(Clone, Debug)]
    pub struct PostCreate {
        pub title: String,
        pub author_id: i32,
    }
    impl PostCreate {
        fn into_fields(self) -> Vec<(&'static str, ::rustprisma::Value)> {
            vec![
                ("title", ::rustprisma::IntoValue::into_value(self.title)),
                (
                    "authorId",
                    ::rustprisma::IntoValue::into_value(self.author_id),
                ),
            ]
        }
    }

    #[derive(Clone, Debug, Default)]
    pub struct PostUpdate {
        pub title: Option<String>,
        pub published: Option<bool>,
        pub author_id: Option<i32>,
    }
    impl PostUpdate {
        fn into_fields(self) -> Vec<(&'static str, ::rustprisma::Value)> {
            let mut fields = Vec::new();
            if let Some(value) = self.title {
                fields.push(("title", ::rustprisma::IntoValue::into_value(value)));
            }
            if let Some(value) = self.published {
                fields.push(("published", ::rustprisma::IntoValue::into_value(value)));
            }
            if let Some(value) = self.author_id {
                fields.push(("authorId", ::rustprisma::IntoValue::into_value(value)));
            }
            fields
        }
    }

    pub struct PostClient<'a> {
        inner: ::rustprisma::ModelClient<'a, Post>,
    }

    impl<'a> PostClient<'a> {
        #[doc(hidden)]
        pub fn new(inner: ::rustprisma::ModelClient<'a, Post>) -> Self {
            Self { inner }
        }

        pub fn find_many(&self) -> ::rustprisma::FindManyQuery<'a, Post> {
            self.inner.find_many()
        }

        pub fn find_first(&self) -> ::rustprisma::FindFirstQuery<'a, Post> {
            self.inner.find_first()
        }

        pub async fn count(&self) -> ::rustprisma::Result<i64> {
            self.inner.count().await
        }
        pub async fn find_unique(&self, id: i32) -> ::rustprisma::Result<Option<Post>> {
            self.inner
                .find_by_id("id", ::rustprisma::IntoValue::into_value(id))
                .await
        }
        pub async fn create(&self, data: PostCreate) -> ::rustprisma::Result<Post> {
            self.inner.create_record(data.into_fields()).await
        }
        pub async fn create_many(
            &self,
            data: impl IntoIterator<Item = PostCreate>,
        ) -> ::rustprisma::Result<u64> {
            let rows = data.into_iter().map(PostCreate::into_fields).collect();
            self.inner.create_many_records(rows).await
        }
        pub async fn update(
            &self,
            id: i32,
            data: PostUpdate,
        ) -> ::rustprisma::Result<Option<Post>> {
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
            data: PostUpdate,
        ) -> ::rustprisma::Result<u64> {
            self.inner.update_many(filter, data.into_fields()).await
        }
        pub async fn delete(&self, id: i32) -> ::rustprisma::Result<Option<Post>> {
            self.inner
                .delete_by_id("id", ::rustprisma::IntoValue::into_value(id))
                .await
        }
        pub async fn delete_many(&self, filter: ::rustprisma::Filter) -> ::rustprisma::Result<u64> {
            self.inner.delete_many(filter).await
        }
    }
    #[derive(Clone, Debug, Default)]
    pub struct PostInclude {
        include_author: bool,
    }

    impl PostInclude {
        pub fn new() -> Self {
            Self::default()
        }
        pub fn author(mut self) -> Self {
            self.include_author = true;
            self
        }
    }

    #[derive(Clone, Debug)]
    pub struct PostWithRelations {
        pub post: Post,
        pub author: Option<User>,
    }

    impl ::rustprisma::RelationInclude<Post> for PostInclude {
        type Output = PostWithRelations;

        fn load<'a>(
            &'a self,
            client: &'a ::rustprisma::Client,
            records: Vec<Post>,
        ) -> ::std::pin::Pin<
            Box<
                dyn ::std::future::Future<Output = ::rustprisma::Result<Vec<Self::Output>>>
                    + Send
                    + 'a,
            >,
        > {
            Box::pin(async move {
                let mut included = records
                    .iter()
                    .cloned()
                    .map(|record| PostWithRelations {
                        post: record,
                        author: None,
                    })
                    .collect::<Vec<_>>();
                if self.include_author {
                    let keys = records
                        .iter()
                        .map(|record| record.author_id.clone())
                        .collect::<Vec<_>>();
                    if !keys.is_empty() {
                        let related = client
                            .model::<super::super::user::User>(
                                "User",
                                &["id", "email", "name", "role", "createdAt"],
                            )
                            .find_many()
                            .filter(super::super::user::id.in_values(keys))
                            .exec()
                            .await?;
                        for (index, record) in records.iter().enumerate() {
                            included[index].author = related
                                .iter()
                                .find(|item| item.id == record.author_id)
                                .cloned();
                        }
                    }
                }
                Ok(included)
            })
        }
    }
}

pub use model::{Post, PostClient, PostCreate, PostInclude, PostUpdate, PostWithRelations};
