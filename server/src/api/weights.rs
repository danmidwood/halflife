//! Body weight history.
//!
//! Weight at any moment is interpolated between the measurements either
//! side of it, so adding one changes how the past is calculated. That is
//! intended: a gain since the last entry is spread over the interval rather
//! than applied on the day it was noticed.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

use crate::{AppState, api::JsonBody, auth::CurrentUser, error::AppError};

#[derive(Serialize, FromRow)]
pub struct Weight {
    pub id: Uuid,
    pub measured_at: DateTime<Utc>,
    pub kg: f64,
}

#[derive(Deserialize)]
pub struct NewWeight {
    pub measured_at: DateTime<Utc>,
    pub kg: f64,
}

pub async fn list(State(state): State<AppState>, user: CurrentUser) -> Result<Json<Vec<Weight>>, AppError> {
    let weights =
        sqlx::query_as("SELECT id, measured_at, kg FROM body_weights WHERE user_id = $1 ORDER BY measured_at")
            .bind(user.id)
            .fetch_all(&state.db)
            .await?;
    Ok(Json(weights))
}

/// Recording a weight twice for the same moment corrects it, rather than
/// failing: the client may be retrying a write it never saw the answer to.
pub async fn add(
    State(state): State<AppState>,
    user: CurrentUser,
    JsonBody(new): JsonBody<NewWeight>,
) -> Result<Json<Weight>, AppError> {
    // Checked here so a mistake is a 400 and not a constraint violation,
    // which would be logged as a fault of ours.
    if !(new.kg.is_finite() && new.kg > 0.0) {
        return Err(AppError::BadRequest("kg must be a positive number".to_owned()));
    }

    let weight = sqlx::query_as(
        "INSERT INTO body_weights (id, user_id, measured_at, kg) VALUES ($1, $2, $3, $4)
         ON CONFLICT (user_id, measured_at) DO UPDATE SET kg = EXCLUDED.kg
         RETURNING id, measured_at, kg",
    )
    .bind(Uuid::new_v4())
    .bind(user.id)
    .bind(new.measured_at)
    .bind(new.kg)
    .fetch_one(&state.db)
    .await?;
    Ok(Json(weight))
}

pub async fn remove(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    let deleted = sqlx::query("DELETE FROM body_weights WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user.id)
        .execute(&state.db)
        .await?
        .rows_affected();
    if deleted == 0 { Err(AppError::NotFound) } else { Ok(StatusCode::NO_CONTENT) }
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::json;
    use sqlx::PgPool;

    use crate::test_support::TestApp;

    #[sqlx::test]
    async fn weights_are_listed_oldest_first(db: PgPool) {
        let app = TestApp::new(db).await;
        for (at, kg) in [("2026-02-01T08:00:00Z", 81.0), ("2026-01-01T08:00:00Z", 80.0)] {
            let (status, _) = app.post("/api/weights", json!({ "measured_at": at, "kg": kg })).await;
            assert_eq!(status, StatusCode::OK);
        }

        let (status, body) = app.get("/api/weights").await;
        assert_eq!(status, StatusCode::OK);
        let weights = body.as_array().unwrap();
        assert_eq!(weights.len(), 2);
        assert_eq!(weights[0]["kg"], 80.0);
        assert_eq!(weights[1]["kg"], 81.0);
    }

    #[sqlx::test]
    async fn recording_the_same_moment_twice_corrects_it(db: PgPool) {
        let app = TestApp::new(db).await;
        let at = "2026-01-01T08:00:00Z";
        app.post("/api/weights", json!({ "measured_at": at, "kg": 80 })).await;
        let (status, body) = app.post("/api/weights", json!({ "measured_at": at, "kg": 82 })).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["kg"], 82.0);

        let (_, body) = app.get("/api/weights").await;
        assert_eq!(body.as_array().unwrap().len(), 1);
    }

    #[sqlx::test]
    async fn a_weight_that_is_not_a_positive_number_is_a_400(db: PgPool) {
        let app = TestApp::new(db).await;
        for kg in [json!(0), json!(-5), json!(f64::MAX * 2.0)] {
            let (status, _) =
                app.post("/api/weights", json!({ "measured_at": "2026-01-01T08:00:00Z", "kg": kg })).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{kg}");
        }
    }

    #[sqlx::test]
    async fn a_weight_can_be_deleted_but_only_your_own(db: PgPool) {
        let app = TestApp::new(db.clone()).await;
        let (_, body) = app.post("/api/weights", json!({ "measured_at": "2026-01-01T08:00:00Z", "kg": 80 })).await;
        let id = body["id"].as_str().unwrap().to_owned();

        let other = TestApp::new(db).await;
        assert_eq!(other.delete(&format!("/api/weights/{id}")).await.0, StatusCode::NOT_FOUND);

        assert_eq!(app.delete(&format!("/api/weights/{id}")).await.0, StatusCode::NO_CONTENT);
        assert_eq!(app.delete(&format!("/api/weights/{id}")).await.0, StatusCode::NOT_FOUND);
        assert_eq!(app.get("/api/weights").await.1.as_array().unwrap().len(), 0);
    }
}
