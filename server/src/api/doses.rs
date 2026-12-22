//! Logging doses, correcting them, and the recent-doses list.
//!
//! The id comes from the client, which is what makes logging idempotent: a
//! write replayed from the offline queue after a lost response is
//! recognised rather than duplicated.

use axum::{
    Json,
    extract::{Path, Query, State},
    http::StatusCode,
};
use chrono::{DateTime, Utc};
use metrics::histogram;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::{AppState, api::JsonBody, auth::CurrentUser, error::AppError, telemetry::DOSE_SYNC_DELAY};

/// Newest first, so the page a correction starts from is the first one.
const DEFAULT_LIMIT: i64 = 50;
const MAX_LIMIT: i64 = 200;

#[derive(Serialize)]
pub struct Dose {
    pub id: Uuid,
    pub taken_at: DateTime<Utc>,
    /// When the server received it. A long gap means it sat in the offline
    /// queue.
    pub received_at: DateTime<Utc>,
    pub product_id: Uuid,
    pub product_name: String,
    pub variant_id: Uuid,
    pub variant_name: String,
    /// What was taken, copied from the variant when it was logged.
    pub amounts: Vec<Amount>,
}

#[derive(Serialize, FromRow, Clone)]
pub struct Amount {
    #[serde(skip)]
    dose_id: Uuid,
    pub substance_id: Uuid,
    pub amount_mg: f64,
}

#[derive(FromRow)]
struct Row {
    id: Uuid,
    taken_at: DateTime<Utc>,
    received_at: DateTime<Utc>,
    product_id: Uuid,
    product_name: String,
    variant_id: Uuid,
    variant_name: String,
}

#[derive(Deserialize)]
pub struct NewDose {
    pub id: Uuid,
    pub variant_id: Uuid,
    pub taken_at: DateTime<Utc>,
}

#[derive(Deserialize)]
pub struct Correction {
    pub taken_at: DateTime<Utc>,
}

#[derive(Deserialize)]
pub struct Page {
    pub before: Option<DateTime<Utc>>,
    pub limit: Option<i64>,
}

/// Logs a dose, or returns the one already stored under that id.
///
/// The amounts are copied from the variant here, because what was taken is
/// a fact: correcting the product's recipe later must not rewrite it.
pub async fn log(
    State(state): State<AppState>,
    user: CurrentUser,
    JsonBody(new): JsonBody<NewDose>,
) -> Result<Json<Dose>, AppError> {
    let mut tx = state.db.begin().await?;

    // The variant has to be the user's own; the join through products is
    // what proves it.
    let product: Option<Uuid> = sqlx::query_scalar(
        "SELECT p.id FROM variants v JOIN products p ON p.id = v.product_id
          WHERE v.id = $1 AND p.user_id = $2",
    )
    .bind(new.variant_id)
    .bind(user.id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(product) = product else {
        return Err(AppError::NotFound);
    };

    // A clock that is ahead would otherwise park a dose in the future,
    // where it would sit above "now" on the chart until real time caught
    // up. Rejecting it instead would strand it in the offline queue.
    let received_at = Utc::now();
    let taken_at = if new.taken_at > received_at {
        tracing::warn!(dose = %new.id, "a dose was logged in the future; clamped to now");
        received_at
    } else {
        new.taken_at
    };

    let inserted: Option<DateTime<Utc>> = sqlx::query_scalar(
        "INSERT INTO doses (id, user_id, product_id, variant_id, taken_at, received_at)
         VALUES ($1, $2, $3, $4, $5, $6) ON CONFLICT (id) DO NOTHING RETURNING taken_at",
    )
    .bind(new.id)
    .bind(user.id)
    .bind(product)
    .bind(new.variant_id)
    .bind(taken_at)
    .bind(received_at)
    .fetch_optional(&mut *tx)
    .await?;

    if inserted.is_some() {
        sqlx::query(
            "INSERT INTO dose_amounts (dose_id, product_id, substance_id, amount_mg)
             SELECT $1, product_id, substance_id, amount_mg FROM variant_amounts WHERE variant_id = $2",
        )
        .bind(new.id)
        .bind(new.variant_id)
        .execute(&mut *tx)
        .await?;
        // Only for a dose we have not seen before: a replay would otherwise
        // report the queue as slower than it was.
        histogram!(DOSE_SYNC_DELAY).record((received_at - taken_at).as_seconds_f64().max(0.0));
    }

    tx.commit().await?;
    one(&state.db, user.id, new.id).await
}

/// Corrects when a dose was taken. Nothing else about a dose can change:
/// to fix the wrong variant, delete it and log the right one.
pub async fn correct(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    JsonBody(correction): JsonBody<Correction>,
) -> Result<Json<Dose>, AppError> {
    let now = Utc::now();
    let taken_at = correction.taken_at.min(now);
    let updated = sqlx::query("UPDATE doses SET taken_at = $1 WHERE id = $2 AND user_id = $3")
        .bind(taken_at)
        .bind(id)
        .bind(user.id)
        .execute(&state.db)
        .await?
        .rows_affected();
    if updated == 0 {
        return Err(AppError::NotFound);
    }
    one(&state.db, user.id, id).await
}

pub async fn remove(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, AppError> {
    let deleted = sqlx::query("DELETE FROM doses WHERE id = $1 AND user_id = $2")
        .bind(id)
        .bind(user.id)
        .execute(&state.db)
        .await?
        .rows_affected();
    if deleted == 0 { Err(AppError::NotFound) } else { Ok(StatusCode::NO_CONTENT) }
}

/// Recent doses, newest first. `before` takes the next page: pass the
/// `taken_at` of the last dose you were given.
pub async fn list(
    State(state): State<AppState>,
    user: CurrentUser,
    Query(page): Query<Page>,
) -> Result<Json<Vec<Dose>>, AppError> {
    let limit = page.limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    let rows: Vec<Row> = sqlx::query_as(
        "SELECT d.id, d.taken_at, d.received_at, d.product_id, p.name AS product_name,
                d.variant_id, v.name AS variant_name
           FROM doses d JOIN products p ON p.id = d.product_id JOIN variants v ON v.id = d.variant_id
          WHERE d.user_id = $1 AND ($2::timestamptz IS NULL OR d.taken_at < $2)
          ORDER BY d.taken_at DESC, d.id DESC LIMIT $3",
    )
    .bind(user.id)
    .bind(page.before)
    .bind(limit)
    .fetch_all(&state.db)
    .await?;

    Ok(Json(with_amounts(&state.db, rows).await?))
}

async fn one(db: &PgPool, user: Uuid, id: Uuid) -> Result<Json<Dose>, AppError> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT d.id, d.taken_at, d.received_at, d.product_id, p.name AS product_name,
                d.variant_id, v.name AS variant_name
           FROM doses d JOIN products p ON p.id = d.product_id JOIN variants v ON v.id = d.variant_id
          WHERE d.id = $1 AND d.user_id = $2",
    )
    .bind(id)
    .bind(user)
    .fetch_optional(db)
    .await?;

    let row = row.ok_or(AppError::NotFound)?;
    let mut doses = with_amounts(db, vec![row]).await?;
    Ok(Json(doses.remove(0)))
}

/// One more query for the amounts of every dose in the page, rather than
/// one per dose.
async fn with_amounts(db: &PgPool, rows: Vec<Row>) -> Result<Vec<Dose>, AppError> {
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let amounts: Vec<Amount> = sqlx::query_as(
        "SELECT dose_id, substance_id, amount_mg FROM dose_amounts
          WHERE dose_id = ANY($1) ORDER BY dose_id, substance_id",
    )
    .bind(&ids)
    .fetch_all(db)
    .await?;

    Ok(rows
        .into_iter()
        .map(|row| Dose {
            amounts: amounts.iter().filter(|a| a.dose_id == row.id).cloned().collect(),
            id: row.id,
            taken_at: row.taken_at,
            received_at: row.received_at,
            product_id: row.product_id,
            product_name: row.product_name,
            variant_id: row.variant_id,
            variant_name: row.variant_name,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use chrono::{Duration, Utc};
    use serde_json::json;
    use sqlx::PgPool;
    use uuid::Uuid;

    use crate::test_support::TestApp;

    #[sqlx::test]
    async fn logging_a_dose_copies_the_variant_amounts(db: PgPool) {
        let app = TestApp::new(db).await;
        let fixture = app.fixture().await;
        let id = Uuid::new_v4();
        let taken_at = "2026-01-01T08:00:00Z";

        let (status, body) =
            app.post("/api/doses", json!({ "id": id, "variant_id": fixture.two_mg, "taken_at": taken_at })).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["id"], id.to_string());
        assert_eq!(body["product_name"], "Lozenge");
        assert_eq!(body["variant_name"], "2 mg");
        assert_eq!(body["taken_at"], "2026-01-01T08:00:00Z");
        assert_eq!(body["amounts"][0]["substance_id"], fixture.alpha.to_string());
        assert_eq!(body["amounts"][0]["amount_mg"], 2.0);
    }

    #[sqlx::test]
    async fn the_same_dose_sent_twice_is_logged_once(db: PgPool) {
        let app = TestApp::new(db).await;
        let fixture = app.fixture().await;
        let dose = json!({ "id": Uuid::new_v4(), "variant_id": fixture.two_mg, "taken_at": "2026-01-01T08:00:00Z" });

        let (first, body) = app.post("/api/doses", dose.clone()).await;
        let (second, repeat) = app.post("/api/doses", dose).await;
        assert_eq!((first, second), (StatusCode::OK, StatusCode::OK));
        assert_eq!(body["id"], repeat["id"]);
        assert_eq!(body["received_at"], repeat["received_at"]);
        assert_eq!(app.get("/api/doses").await.1.as_array().unwrap().len(), 1);
    }

    #[sqlx::test]
    async fn a_dose_in_the_future_is_clamped_rather_than_refused(db: PgPool) {
        let app = TestApp::new(db).await;
        let fixture = app.fixture().await;
        let ahead = Utc::now() + Duration::hours(3);

        let (status, body) = app
            .post("/api/doses", json!({ "id": Uuid::new_v4(), "variant_id": fixture.two_mg, "taken_at": ahead }))
            .await;
        assert_eq!(status, StatusCode::OK);
        let taken_at: chrono::DateTime<Utc> = body["taken_at"].as_str().unwrap().parse().unwrap();
        assert!(taken_at <= Utc::now(), "{taken_at} is still in the future");
    }

    #[sqlx::test]
    async fn a_variant_that_is_not_yours_is_a_404(db: PgPool) {
        let app = TestApp::new(db.clone()).await;
        let fixture = app.fixture().await;
        let other = TestApp::new(db).await;

        let dose = json!({ "id": Uuid::new_v4(), "variant_id": fixture.two_mg, "taken_at": "2026-01-01T08:00:00Z" });
        assert_eq!(other.post("/api/doses", dose).await.0, StatusCode::NOT_FOUND);

        let unknown = json!({ "id": Uuid::new_v4(), "variant_id": Uuid::new_v4(), "taken_at": "2026-01-01T08:00:00Z" });
        assert_eq!(app.post("/api/doses", unknown).await.0, StatusCode::NOT_FOUND);
    }

    #[sqlx::test]
    async fn doses_are_listed_newest_first_and_paged(db: PgPool) {
        let app = TestApp::new(db).await;
        let fixture = app.fixture().await;
        for hour in ["06", "07", "08"] {
            let dose = json!({ "id": Uuid::new_v4(), "variant_id": fixture.two_mg,
                               "taken_at": format!("2026-01-01T{hour}:00:00Z") });
            app.post("/api/doses", dose).await;
        }

        let (status, body) = app.get("/api/doses?limit=2").await;
        assert_eq!(status, StatusCode::OK);
        let page = body.as_array().unwrap();
        assert_eq!(page.len(), 2);
        assert_eq!(page[0]["taken_at"], "2026-01-01T08:00:00Z");
        assert_eq!(page[1]["taken_at"], "2026-01-01T07:00:00Z");

        let (_, body) = app.get("/api/doses?before=2026-01-01T07:00:00Z").await;
        let page = body.as_array().unwrap();
        assert_eq!(page.len(), 1);
        assert_eq!(page[0]["taken_at"], "2026-01-01T06:00:00Z");
    }

    #[sqlx::test]
    async fn a_dose_time_can_be_corrected(db: PgPool) {
        let app = TestApp::new(db).await;
        let fixture = app.fixture().await;
        let id = Uuid::new_v4();
        app.post("/api/doses", json!({ "id": id, "variant_id": fixture.two_mg, "taken_at": "2026-01-01T08:00:00Z" }))
            .await;

        let (status, body) =
            app.patch(&format!("/api/doses/{id}"), json!({ "taken_at": "2026-01-01T07:30:00Z" })).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["taken_at"], "2026-01-01T07:30:00Z");
        assert_eq!(body["amounts"][0]["amount_mg"], 2.0);

        let missing = format!("/api/doses/{}", Uuid::new_v4());
        let correction = json!({ "taken_at": "2026-01-01T07:00:00Z" });
        assert_eq!(app.patch(&missing, correction).await.0, StatusCode::NOT_FOUND);
    }

    #[sqlx::test]
    async fn a_dose_can_be_deleted_but_only_your_own(db: PgPool) {
        let app = TestApp::new(db.clone()).await;
        let fixture = app.fixture().await;
        let id = Uuid::new_v4();
        app.post("/api/doses", json!({ "id": id, "variant_id": fixture.two_mg, "taken_at": "2026-01-01T08:00:00Z" }))
            .await;

        let other = TestApp::new(db).await;
        assert_eq!(other.delete(&format!("/api/doses/{id}")).await.0, StatusCode::NOT_FOUND);

        assert_eq!(app.delete(&format!("/api/doses/{id}")).await.0, StatusCode::NO_CONTENT);
        assert_eq!(app.get("/api/doses").await.1.as_array().unwrap().len(), 0);
    }
}
