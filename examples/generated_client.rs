#[path = "generated/mod.rs"]
mod generated;

fn main() {
    let _query_users = query_users;
    let _query = generated::user::UserCreate {
        email: "dev@example.com".to_owned(),
        name: Some("Developer".to_owned()),
    };
    let _nested_relations =
        generated::user::UserNestedWrites::new().posts(generated::post::PostNestedWrite::Create(
            generated::post::PostNestedCreate::new(generated::post::PostNestedCreateData {
                title: "Nested post".to_owned(),
            }),
        ));
}

async fn query_users(db: &generated::PrismaClient) {
    let _users = db
        .user()
        .find_many()
        .filter(generated::user::email.eq("dev@example.com"))
        .include(generated::user::UserInclude::new().posts())
        .order_by(generated::user::created_at.desc())
        .limit(50)
        .offset(0)
        .exec()
        .await;
}
