//! The JSON API: everything under `/api`.
//!
//! Every route here needs a session, which the `CurrentUser` argument
//! enforces. The server owns all calculation and aggregation; see
//! docs/design.md.

use axum::{
    Router,
    extract::{FromRequest, FromRequestParts, Request},
    http::{Method, header::CONTENT_TYPE, request::Parts},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, patch, post},
};
use chrono_tz::Tz;
use serde::de::DeserializeOwned;

use crate::{AppState, auth, error::AppError};

pub mod catalog;
pub mod doses;
pub mod snapshot;
pub mod weights;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/me", get(auth::me))
        .route("/catalog", get(catalog::list))
        .route("/substances", post(catalog::edit::add_substance))
        .route("/substances/{id}", patch(catalog::edit::edit_substance))
        .route("/products", post(catalog::edit::add_product))
        .route("/products/{id}", patch(catalog::edit::edit_product))
        .route("/variants", post(catalog::edit::add_variant))
        .route("/variants/{id}", patch(catalog::edit::edit_variant))
        .route("/doses", get(doses::list).post(doses::log))
        .route("/doses/{id}", patch(doses::correct).delete(doses::remove))
        .route("/snapshot", get(snapshot::get))
        .route("/weights", get(weights::list).post(weights::add))
        .route("/weights/{id}", delete(weights::remove))
        // An unknown API path is a JSON 404, never the frontend's index.html,
        // which a client would otherwise try to parse as data.
        .fallback(|| async { AppError::NotFound })
        .layer(middleware::from_fn(require_json))
}

/// Requires a JSON content type on anything carrying a body.
///
/// The session cookie is `SameSite=Lax`, which already withholds it from
/// cross-site POSTs. This is the second lock: a form on another site can
/// only send `application/x-www-form-urlencoded`, `multipart/form-data` or
/// `text/plain`, so demanding JSON means no cross-site form can reach a
/// write endpoint even if the cookie policy is ever relaxed or bypassed.
async fn require_json(req: Request, next: Next) -> Response {
    let has_body = matches!(*req.method(), Method::POST | Method::PATCH | Method::PUT);
    let json = req
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        // "application/json; charset=utf-8" counts.
        .is_some_and(|value| {
            value.split(';').next().unwrap_or_default().trim().eq_ignore_ascii_case("application/json")
        });

    if has_body && !json {
        return AppError::UnsupportedMediaType.into_response();
    }
    next.run(req).await
}

/// A JSON request body.
///
/// `axum::Json` answers a malformed one with plain text, which would leave
/// the client parsing a response it was promised was JSON. This maps every
/// rejection onto the one error type, so every body from the API is JSON.
pub struct JsonBody<T>(pub T);

impl<T: DeserializeOwned, S: Send + Sync> FromRequest<S> for JsonBody<T> {
    type Rejection = AppError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match axum::Json::<T>::from_request(req, state).await {
            Ok(axum::Json(value)) => Ok(Self(value)),
            Err(rejection) => Err(AppError::BadRequest(rejection.body_text())),
        }
    }
}

/// The client's time zone, from `X-Timezone`, which decides when "today"
/// starts and ends. Absent, it is UTC: a wrong day boundary is a better
/// failure than a rejected request.
pub struct Timezone(pub Tz);

impl<S: Send + Sync> FromRequestParts<S> for Timezone {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let Some(header) = parts.headers.get("x-timezone") else {
            return Ok(Self(Tz::UTC));
        };
        let name = header.to_str().map_err(|_| AppError::BadRequest("X-Timezone is not text".to_owned()))?;
        name.parse().map(Self).map_err(|_| AppError::BadRequest(format!("unknown time zone: {name}")))
    }
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::json;
    use sqlx::PgPool;

    use crate::test_support::TestApp;

    #[sqlx::test]
    async fn a_write_without_a_json_content_type_is_refused(db: PgPool) {
        let app = TestApp::new(db).await;
        let body = json!({ "measured_at": "2026-01-01T00:00:00Z", "kg": 70 });

        let (status, _) = app.request(axum::http::Method::POST, "/api/weights", Some(body.clone()), None).await;
        assert_eq!(status, StatusCode::OK);

        let (status, body) =
            app.request(axum::http::Method::POST, "/api/weights", Some(body), Some("text/plain")).await;
        assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE);
        assert_eq!(body["error"], "unsupported_media_type");
    }

    #[sqlx::test]
    async fn a_malformed_body_is_refused_in_json_too(db: PgPool) {
        let app = TestApp::new(db).await;
        let (status, body) =
            app.request(axum::http::Method::POST, "/api/weights", Some(json!({ "kg": "heavy" })), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(body["error"], "bad_request");
    }
}
