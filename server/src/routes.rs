//! The two routers: the app (API, sign-in and the built frontend) and the
//! internal one for metrics and readiness.

use std::time::Instant;

use axum::{
    Router,
    extract::{MatchedPath, Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use metrics::{counter, gauge, histogram};
use metrics_exporter_prometheus::PrometheusHandle;
use sqlx::PgPool;
use tower_http::services::{ServeDir, ServeFile};

use crate::{
    AppState, auth,
    error::AppError,
    telemetry::{DB_CONNECTIONS, HTTP_DURATION, HTTP_REQUESTS},
};

pub fn app(state: AppState) -> Router {
    let api = Router::new()
        .route("/me", get(auth::me))
        // An unknown API path is a JSON 404, never the frontend's index.html,
        // which a client would otherwise try to parse as data.
        .fallback(|| async { AppError::NotFound });

    let dir = &state.config.static_dir;
    // Unknown non-API paths get index.html, so a reload on any client-side
    // route still loads the app.
    let frontend = ServeDir::new(dir).fallback(ServeFile::new(dir.join("index.html")));

    Router::new()
        .nest("/api", api)
        .route("/auth/login", get(auth::login))
        .route("/auth/callback", get(auth::callback))
        .route("/auth/logout", post(auth::logout))
        .route("/healthz", get(|| async { "ok" }))
        .fallback_service(frontend)
        .layer(middleware::from_fn(track_requests))
        .with_state(state)
}

/// Counts and times every request.
///
/// The route label is the matched route template ("/api/doses/{id}"), never
/// the raw path. Anything served by the frontend fallback is labelled
/// "static", so random paths can't create unbounded series.
async fn track_requests(req: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = req.method().to_string();
    let route = req.extensions().get::<MatchedPath>().map_or_else(|| "static".to_owned(), |p| p.as_str().to_owned());

    let response = next.run(req).await;

    let status = response.status().as_u16().to_string();
    counter!(HTTP_REQUESTS, "method" => method.clone(), "route" => route.clone(), "status" => status).increment(1);
    histogram!(HTTP_DURATION, "method" => method, "route" => route).record(started.elapsed().as_secs_f64());
    response
}

#[derive(Clone)]
pub struct InternalState {
    pub db: PgPool,
    pub metrics: PrometheusHandle,
}

pub fn internal(state: InternalState) -> Router {
    Router::new().route("/metrics", get(render_metrics)).route("/readyz", get(readyz)).with_state(state)
}

async fn render_metrics(State(state): State<InternalState>) -> String {
    // Sampled at scrape time, which is the only time anyone looks.
    let total = state.db.size() as f64;
    let idle = state.db.num_idle() as f64;
    gauge!(DB_CONNECTIONS, "state" => "idle").set(idle);
    gauge!(DB_CONNECTIONS, "state" => "active").set(total - idle);
    state.metrics.render()
}

/// Ready means able to serve data, which needs the database.
async fn readyz(State(state): State<InternalState>) -> Response {
    match sqlx::query("SELECT 1").execute(&state.db).await {
        Ok(_) => "ready".into_response(),
        Err(err) => {
            tracing::warn!(error = %err, "readiness check failed");
            (StatusCode::SERVICE_UNAVAILABLE, "database unavailable").into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use axum::{body::Body, http::Request};
    use http_body_util::BodyExt;
    use sqlx::postgres::PgPoolOptions;
    use tower::ServiceExt;

    use super::*;
    use crate::config::Config;

    /// A router whose pool never connects: none of these requests should
    /// reach the database, and if one did it would fail, not hang.
    fn test_app(static_dir: &std::path::Path) -> Router {
        let dir = static_dir.to_string_lossy().into_owned();
        let config = Config::from_lookup(|key| {
            match key {
                "DATABASE_URL" => Some("postgres://nobody@127.0.0.1:1/none"),
                "PUBLIC_URL" => Some("http://localhost:8080"),
                "OIDC_ISSUER" => Some("http://127.0.0.1:1"),
                "OIDC_CLIENT_ID" => Some("halflife"),
                "OIDC_CLIENT_SECRET" => Some("secret"),
                "STATIC_DIR" => Some(dir.as_str()),
                _ => None,
            }
            .map(str::to_owned)
        })
        .unwrap();
        let db = PgPoolOptions::new().connect_lazy(&config.database_url).unwrap();
        let oidc = Arc::new(auth::Oidc::new(&config).unwrap());
        app(AppState { db, config: Arc::new(config), oidc })
    }

    fn static_dir() -> tempdir::Dir {
        let dir = tempdir::Dir::new();
        std::fs::write(dir.path().join("index.html"), "<!doctype html>app").unwrap();
        std::fs::write(dir.path().join("app.js"), "console.log(1)").unwrap();
        dir
    }

    async fn get(app: Router, uri: &str) -> (StatusCode, String) {
        let response = app.oneshot(Request::get(uri).body(Body::empty()).unwrap()).await.unwrap();
        let status = response.status();
        let body = response.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8_lossy(&body).into_owned())
    }

    #[tokio::test]
    async fn healthz_answers_without_a_database() {
        let dir = static_dir();
        assert_eq!(get(test_app(dir.path()), "/healthz").await, (StatusCode::OK, "ok".to_owned()));
    }

    #[tokio::test]
    async fn the_api_says_401_in_json_without_a_session() {
        let dir = static_dir();
        let (status, body) = get(test_app(dir.path()), "/api/me").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert!(body.contains(r#""error":"unauthorized""#), "{body}");
    }

    #[tokio::test]
    async fn an_unknown_api_path_is_a_json_404_not_the_app() {
        let dir = static_dir();
        let (status, body) = get(test_app(dir.path()), "/api/nothing-here").await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert!(body.contains(r#""error":"not_found""#), "{body}");
    }

    #[tokio::test]
    async fn static_files_are_served_and_unknown_paths_get_the_app() {
        let dir = static_dir();
        assert_eq!(get(test_app(dir.path()), "/app.js").await.1, "console.log(1)");
        let (status, body) = get(test_app(dir.path()), "/some/client/route").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body, "<!doctype html>app");
    }

    /// A throwaway directory, removed on drop.
    mod tempdir {
        use std::path::{Path, PathBuf};

        pub struct Dir(PathBuf);

        impl Dir {
            pub fn new() -> Self {
                let path = std::env::temp_dir().join(format!("halflife-test-{}", uuid::Uuid::new_v4()));
                std::fs::create_dir_all(&path).unwrap();
                Self(path)
            }

            pub fn path(&self) -> &Path {
                &self.0
            }
        }

        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }
}
