//! Shared scaffolding for the API tests: a router over a real database,
//! with a signed-in user, and a small synthetic catalog to act on.

use std::sync::Arc;

use axum::{
    Router,
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

use crate::{AppState, auth, config::Config, routes};

pub struct TestApp {
    router: Router,
    pub db: PgPool,
    pub user: Uuid,
    cookie: String,
}

/// The ids of everything `TestApp::fixture` creates.
pub struct Fixture {
    pub alpha: Uuid,
    pub two_mg: Uuid,
    pub four_mg: Uuid,
}

impl TestApp {
    /// A router over `db`, with a fresh user and a session for them. Called
    /// twice on one pool it gives two unrelated accounts, which is how the
    /// tests check that neither can see the other.
    pub async fn new(db: PgPool) -> Self {
        let config = Config::from_lookup(|key| {
            match key {
                "DATABASE_URL" => Some("postgres://unused"),
                "PUBLIC_URL" => Some("http://localhost:8080"),
                "OIDC_ISSUER" => Some("http://127.0.0.1:1"),
                "OIDC_CLIENT_ID" => Some("halflife"),
                "OIDC_CLIENT_SECRET" => Some("secret"),
                "STATIC_DIR" => Some("/nonexistent"),
                _ => None,
            }
            .map(str::to_owned)
        })
        .unwrap();

        let user: Uuid = sqlx::query_scalar(
            "INSERT INTO users (id, oidc_issuer, oidc_subject) VALUES ($1, 'https://auth.test', $2) RETURNING id",
        )
        .bind(Uuid::new_v4())
        .bind(Uuid::new_v4().to_string())
        .fetch_one(&db)
        .await
        .unwrap();

        let token = Uuid::new_v4().to_string();
        sqlx::query("INSERT INTO sessions (token_hash, user_id, expires_at) VALUES ($1, $2, now() + interval '1 day')")
            .bind(auth::hash_token(&token))
            .bind(user)
            .execute(&db)
            .await
            .unwrap();

        let oidc = Arc::new(auth::Oidc::new(&config).unwrap());
        let router = routes::app(AppState { db: db.clone(), config: Arc::new(config), oidc });
        Self { router, db, user, cookie: format!("{}={token}", auth::SESSION_COOKIE) }
    }

    /// Two substances, one of them archived, and a product of the first
    /// with two sizes.
    pub async fn fixture(&self) -> Fixture {
        let substance = async |name: &str, archived: bool| -> Uuid {
            sqlx::query_scalar(
                "INSERT INTO substances (id, user_id, name, color, display_unit, elimination_model,
                                         half_life_minutes, vd_l_per_kg, ec50_ng_per_ml, archived_at)
                 VALUES ($1, $2, $3, '#3fd9a4', 'mg', 'first_order', 120, 2.5, 10, CASE WHEN $4 THEN now() END)
                 RETURNING id",
            )
            .bind(Uuid::new_v4())
            .bind(self.user)
            .bind(name)
            .bind(archived)
            .fetch_one(&self.db)
            .await
            .unwrap()
        };
        let alpha = substance("Alpha", false).await;
        substance("Beta", true).await;

        let lozenge: Uuid =
            sqlx::query_scalar("INSERT INTO products (id, user_id, name) VALUES ($1, $2, 'Lozenge') RETURNING id")
                .bind(Uuid::new_v4())
                .bind(self.user)
                .fetch_one(&self.db)
                .await
                .unwrap();
        sqlx::query(
            "INSERT INTO product_components (product_id, substance_id, user_id, absorption_model,
                                             absorption_minutes, bioavailability)
             VALUES ($1, $2, $3, 'zero_order', 30, 0.5)",
        )
        .bind(lozenge)
        .bind(alpha)
        .bind(self.user)
        .execute(&self.db)
        .await
        .unwrap();

        let variant = async |name: &str, sort: i32, mg: f64| -> Uuid {
            let id: Uuid = sqlx::query_scalar(
                "INSERT INTO variants (id, product_id, name, sort_order) VALUES ($1, $2, $3, $4) RETURNING id",
            )
            .bind(Uuid::new_v4())
            .bind(lozenge)
            .bind(name)
            .bind(sort)
            .fetch_one(&self.db)
            .await
            .unwrap();
            sqlx::query(
                "INSERT INTO variant_amounts (variant_id, product_id, substance_id, amount_mg) VALUES ($1, $2, $3, $4)",
            )
            .bind(id)
            .bind(lozenge)
            .bind(alpha)
            .bind(mg)
            .execute(&self.db)
            .await
            .unwrap();
            id
        };
        let two_mg = variant("2 mg", 0, 2.0).await;
        let four_mg = variant("4 mg", 1, 4.0).await;

        Fixture { alpha, two_mg, four_mg }
    }

    pub async fn get(&self, uri: &str) -> (StatusCode, Value) {
        self.request(Method::GET, uri, None, None).await
    }

    pub async fn post(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        self.request(Method::POST, uri, Some(body), None).await
    }

    pub async fn patch(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        self.request(Method::PATCH, uri, Some(body), None).await
    }

    pub async fn delete(&self, uri: &str) -> (StatusCode, Value) {
        self.request(Method::DELETE, uri, None, None).await
    }

    /// With an `X-Timezone`, which decides where "today" begins.
    pub async fn get_tz(&self, uri: &str, timezone: &str) -> (StatusCode, Value) {
        self.send(Request::get(uri).header("x-timezone", timezone).header(header::COOKIE, &self.cookie)).await
    }

    pub async fn get_anonymous(&self, uri: &str) -> (StatusCode, Value) {
        self.send(Request::get(uri)).await
    }

    /// `content_type` overrides the default of `application/json`, to test
    /// what the API refuses.
    pub async fn request(
        &self,
        method: Method,
        uri: &str,
        body: Option<Value>,
        content_type: Option<&str>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(uri).header(header::COOKIE, &self.cookie);
        if body.is_some() || content_type.is_some() {
            builder = builder.header(header::CONTENT_TYPE, content_type.unwrap_or("application/json"));
        }
        let body = body.map_or_else(Body::empty, |value| Body::from(value.to_string()));
        self.run(builder.body(body).unwrap()).await
    }

    async fn send(&self, builder: axum::http::request::Builder) -> (StatusCode, Value) {
        self.run(builder.body(Body::empty()).unwrap()).await
    }

    async fn run(&self, request: Request<Body>) -> (StatusCode, Value) {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        // A 204 and a served file are both bodies that aren't JSON.
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }
}
