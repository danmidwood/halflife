//! The one error type handlers return.
//!
//! Every response body is JSON, including errors, so the client never has to
//! guess whether it got data or an HTML page. A 401 in particular must be
//! unmistakable: the client treats it as "offline until signed in" and keeps
//! queueing.

use axum::{
    Json,
    http::StatusCode,
    response::{IntoResponse, Response},
};
use metrics::counter;
use serde_json::json;

use crate::telemetry::DB_ERRORS;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("not signed in")]
    Unauthorized,
    #[error("not found")]
    NotFound,
    #[error("{0}")]
    BadRequest(String),
    /// A write without a JSON content type; see api::require_json.
    #[error("this endpoint only accepts application/json")]
    UnsupportedMediaType,
    /// Something we depend on (the identity provider) is unreachable.
    #[error("{0}")]
    Unavailable(String),
    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl From<sqlx::Error> for AppError {
    fn from(err: sqlx::Error) -> Self {
        counter!(DB_ERRORS).increment(1);
        Self::Internal(err.into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, code) = match &self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "unauthorized"),
            Self::NotFound => (StatusCode::NOT_FOUND, "not_found"),
            Self::BadRequest(_) => (StatusCode::BAD_REQUEST, "bad_request"),
            Self::UnsupportedMediaType => (StatusCode::UNSUPPORTED_MEDIA_TYPE, "unsupported_media_type"),
            Self::Unavailable(_) => (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
            Self::Internal(_) => (StatusCode::INTERNAL_SERVER_ERROR, "internal"),
        };
        // Logged here, once, rather than at every site that can fail. ERROR is
        // reserved for faults on our side: it is what errors_total counts.
        let message = match &self {
            Self::Internal(err) => {
                tracing::error!(error = format!("{err:#}"), "request failed");
                // Internal detail stays in the log, not the response.
                "internal error".to_owned()
            }
            Self::Unavailable(reason) => {
                tracing::error!(reason, "dependency unavailable");
                self.to_string()
            }
            _ => self.to_string(),
        };
        (status, Json(json!({ "error": code, "message": message }))).into_response()
    }
}
