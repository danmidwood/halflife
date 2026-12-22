//! `GET /api/snapshot`: everything the main page shows, in one response.
//!
//! One request per view of the page. The chart carries 24 hours either side
//! of now, so the drag-ahead gesture pans through the future half without
//! asking for anything more, and still works offline.

use axum::{
    Json,
    extract::{Query, State},
};
use chrono::{DateTime, Duration, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::{
    AppState,
    api::Timezone,
    auth::CurrentUser,
    error::AppError,
    model::{Absorption, Dose, Elimination, Level, Model, Substance, Weights},
};

/// The chart window, and how finely it is sampled. 4 minutes over 48 hours
/// is 721 points: finer than a phone screen can show, coarse enough to send.
const WINDOW_HOURS: i64 = 24;
const STEP_MINUTES: i64 = 4;

/// NicTak compared the level with six minutes earlier to decide this, and
/// the same interval keeps the label as steady here as it was there.
const TREND_MINUTES: i64 = 6;

#[derive(Deserialize)]
pub struct Params {
    /// Which substance the headline numbers are for. Omitted, it is
    /// whichever was last taken, so a cold start has something to show.
    pub substance: Option<Uuid>,
}

#[derive(Serialize)]
pub struct Snapshot {
    pub generated_at: DateTime<Utc>,
    pub substance_id: Uuid,
    pub amount_mg: f64,
    /// Null until a body weight is recorded; so is the effect.
    pub concentration_ng_per_ml: Option<f64>,
    pub effect_percent: Option<f64>,
    pub trend: Trend,
    pub today: Today,
    pub last_dose_at: Option<DateTime<Utc>>,
    pub series: Series,
}

#[derive(Serialize, PartialEq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Trend {
    Rising,
    Clearing,
}

#[derive(Serialize)]
pub struct Today {
    pub doses: i64,
    pub total_mg: f64,
}

#[derive(Serialize)]
pub struct Series {
    pub from: DateTime<Utc>,
    pub to: DateTime<Utc>,
    pub step_minutes: i64,
    /// Every substance with a dose in the window, plus the one asked for.
    /// The effect view overlays them; the other two show one at a time.
    pub substances: Vec<SubstanceSeries>,
}

#[derive(Serialize)]
pub struct SubstanceSeries {
    pub substance_id: Uuid,
    pub amount_mg: Vec<f64>,
    pub concentration_ng_per_ml: Vec<Option<f64>>,
    pub effect_percent: Vec<Option<f64>>,
    /// Where the doses fall, for the ticks along the foot of the chart.
    pub marks: Vec<Mark>,
}

/// One dose, as the chart draws it. Whether it was a large one is decided
/// here because it is a comparison across doses, and the client does no
/// aggregating; the chart only has to pick a tick height.
#[derive(Serialize)]
pub struct Mark {
    pub at: DateTime<Utc>,
    /// At or above the median dose of this substance within the window.
    pub large: bool,
}

#[derive(FromRow)]
struct SubstanceRow {
    id: Uuid,
    elimination_model: String,
    half_life_minutes: Option<f64>,
    vd_l_per_kg: f64,
    ec50_ng_per_ml: f64,
    hill_coefficient: f64,
}

#[derive(FromRow)]
struct DoseRow {
    substance_id: Uuid,
    taken_at: DateTime<Utc>,
    amount_mg: f64,
    absorption_model: String,
    absorption_minutes: f64,
    bioavailability: f64,
}

pub async fn get(
    State(state): State<AppState>,
    user: CurrentUser,
    Timezone(tz): Timezone,
    Query(params): Query<Params>,
) -> Result<Json<Snapshot>, AppError> {
    let now = Utc::now();
    let db = &state.db;

    let substances: Vec<SubstanceRow> = sqlx::query_as(
        "SELECT id, elimination_model, half_life_minutes, vd_l_per_kg, ec50_ng_per_ml, hill_coefficient
           FROM substances WHERE user_id = $1 ORDER BY name, id",
    )
    .bind(user.id)
    .fetch_all(db)
    .await?;
    if substances.is_empty() {
        // A new account, whose catalog is still empty. The client has the
        // catalog too, so it knows to offer the setup screen rather than
        // treat this as a failure.
        return Err(AppError::NotFound);
    }

    let chosen = match params.substance {
        Some(id) => id,
        None => default_substance(db, user.id).await?.unwrap_or(substances[0].id),
    };
    if !substances.iter().any(|s| s.id == chosen) {
        return Err(AppError::NotFound);
    }

    let from = now - Duration::hours(WINDOW_HOURS);
    let to = now + Duration::hours(WINDOW_HOURS);

    // Everything still contributing at the left edge of the chart. The
    // model drops what is past its own cutoff, so asking for the longest
    // one costs only the rows it then ignores.
    let oldest = from - Duration::minutes(longest_reach_minutes(&substances) as i64);
    let doses: Vec<DoseRow> = sqlx::query_as(
        "SELECT a.substance_id, d.taken_at, a.amount_mg,
                c.absorption_model, c.absorption_minutes, c.bioavailability
           FROM doses d
           JOIN dose_amounts a ON a.dose_id = d.id
           JOIN product_components c ON c.product_id = d.product_id AND c.substance_id = a.substance_id
          WHERE d.user_id = $1 AND d.taken_at >= $2
          ORDER BY d.taken_at",
    )
    .bind(user.id)
    .bind(oldest)
    .fetch_all(db)
    .await?;

    let measurements: Vec<(DateTime<Utc>, f64)> =
        sqlx::query_as("SELECT measured_at, kg FROM body_weights WHERE user_id = $1")
            .bind(user.id)
            .fetch_all(db)
            .await?;
    let weights = Weights::new(measurements);

    // A substance is drawn if it was taken inside the window, and the one
    // asked for is always drawn, even if nothing has been taken for days.
    let drawn: Vec<&SubstanceRow> = substances
        .iter()
        .filter(|s| s.id == chosen || doses.iter().any(|d| d.substance_id == s.id && d.taken_at >= from))
        .collect();

    let mut series = Vec::with_capacity(drawn.len());
    let mut headline = None;
    for substance in drawn {
        let model = build(substance, &doses, weights.clone())?;

        let points = (0..=(WINDOW_HOURS * 2 * 60 / STEP_MINUTES))
            .map(|step| model.at(from + Duration::minutes(step * STEP_MINUTES)))
            .collect::<Vec<_>>();
        series.push(SubstanceSeries {
            substance_id: substance.id,
            amount_mg: points.iter().map(|level| significant(level.amount_mg)).collect(),
            concentration_ng_per_ml: points
                .iter()
                .map(|level| level.concentration_ng_per_ml.map(significant))
                .collect(),
            effect_percent: points.iter().map(|level| level.effect_percent.map(significant)).collect(),
            marks: marks(&doses, substance.id, from),
        });

        if substance.id == chosen {
            headline = Some((model.at(now), model.at(now - Duration::minutes(TREND_MINUTES))));
        }
    }

    let (level, earlier): (Level, Level) = headline.expect("the chosen substance is always drawn");
    let (doses_today, total_mg) = today(db, user.id, chosen, start_of_day(tz, now)).await?;

    let last_dose_at: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT max(d.taken_at) FROM doses d JOIN dose_amounts a ON a.dose_id = d.id
          WHERE d.user_id = $1 AND a.substance_id = $2",
    )
    .bind(user.id)
    .bind(chosen)
    .fetch_one(db)
    .await?;

    Ok(Json(Snapshot {
        generated_at: now,
        substance_id: chosen,
        amount_mg: level.amount_mg,
        concentration_ng_per_ml: level.concentration_ng_per_ml,
        effect_percent: level.effect_percent,
        trend: if level.amount_mg > earlier.amount_mg { Trend::Rising } else { Trend::Clearing },
        today: Today { doses: doses_today, total_mg },
        last_dose_at,
        series: Series { from, to, step_minutes: STEP_MINUTES, substances: series },
    }))
}

fn build(substance: &SubstanceRow, doses: &[DoseRow], weights: Weights) -> Result<Model, AppError> {
    let elimination = match substance.elimination_model.as_str() {
        "first_order" => Elimination::FirstOrder {
            half_life_minutes: substance
                .half_life_minutes
                .ok_or_else(|| anyhow::anyhow!("a first_order substance without a half-life"))?,
        },
        other => return Err(anyhow::anyhow!("unknown elimination model: {other}").into()),
    };

    let of_this_substance: Vec<Dose> = doses
        .iter()
        .filter(|dose| dose.substance_id == substance.id)
        .map(|dose| {
            Ok(Dose {
                taken_at: dose.taken_at,
                amount_mg: dose.amount_mg,
                bioavailability: dose.bioavailability,
                absorption: match dose.absorption_model.as_str() {
                    "zero_order" => Absorption::ZeroOrder { duration_minutes: dose.absorption_minutes },
                    "first_order" => Absorption::FirstOrder { time_to_peak_minutes: dose.absorption_minutes },
                    other => return Err(anyhow::anyhow!("unknown absorption model: {other}")),
                },
            })
        })
        .collect::<Result<_, _>>()?;

    Ok(Model::new(
        Substance {
            elimination,
            vd_l_per_kg: substance.vd_l_per_kg,
            ec50_ng_per_ml: substance.ec50_ng_per_ml,
            hill_coefficient: substance.hill_coefficient,
        },
        &of_this_substance,
        weights,
    ))
}

/// The doses of one substance inside the window, each told whether it is
/// at or above the median of them. An even count takes the midpoint of the
/// two middle doses, so two doses of different sizes leave only the larger
/// one tall.
fn marks(doses: &[DoseRow], substance: Uuid, from: DateTime<Utc>) -> Vec<Mark> {
    let inside: Vec<&DoseRow> =
        doses.iter().filter(|dose| dose.substance_id == substance && dose.taken_at >= from).collect();

    let mut sizes: Vec<f64> = inside.iter().map(|dose| dose.amount_mg).collect();
    sizes.sort_by(f64::total_cmp);
    let median = match sizes.len() {
        0 => return Vec::new(),
        even if even % 2 == 0 => (sizes[even / 2 - 1] + sizes[even / 2]) / 2.0,
        odd => sizes[odd / 2],
    };

    inside.iter().map(|dose| Mark { at: dose.taken_at, large: dose.amount_mg >= median }).collect()
}

/// How far back a dose can still matter, over every substance: the model's
/// own cutoff, before any absorption time, which is not known here.
fn longest_reach_minutes(substances: &[SubstanceRow]) -> f64 {
    const CUTOFF_HALF_LIVES: f64 = 20.0;
    let longest = substances.iter().filter_map(|s| s.half_life_minutes).fold(0.0_f64, f64::max);
    // A day's headroom covers the absorption of even the slowest product.
    longest * CUTOFF_HALF_LIVES + 24.0 * 60.0
}

/// Whatever was taken most recently, as the page's opening view.
async fn default_substance(db: &PgPool, user: Uuid) -> Result<Option<Uuid>, AppError> {
    let id = sqlx::query_scalar(
        "SELECT a.substance_id FROM doses d
           JOIN dose_amounts a ON a.dose_id = d.id
           JOIN substances s ON s.id = a.substance_id
          WHERE d.user_id = $1 AND s.archived_at IS NULL
          ORDER BY d.taken_at DESC LIMIT 1",
    )
    .bind(user)
    .fetch_optional(db)
    .await?;
    Ok(id)
}

/// Doses of one substance since the local day began. Nothing is stored in
/// the future, so the day needs no upper bound.
async fn today(db: &PgPool, user: Uuid, substance: Uuid, since: DateTime<Utc>) -> Result<(i64, f64), AppError> {
    let row: (i64, f64) = sqlx::query_as(
        "SELECT count(*), coalesce(sum(a.amount_mg), 0)
           FROM doses d JOIN dose_amounts a ON a.dose_id = d.id
          WHERE d.user_id = $1 AND a.substance_id = $2 AND d.taken_at >= $3",
    )
    .bind(user)
    .bind(substance)
    .bind(since)
    .fetch_one(db)
    .await?;
    Ok(row)
}

/// Midnight where the client is. Where the clocks go forward at midnight
/// that moment doesn't exist, so the day starts at the first hour that does.
fn start_of_day(tz: Tz, now: DateTime<Utc>) -> DateTime<Utc> {
    use chrono::TimeZone as _;

    let date = now.with_timezone(&tz).date_naive();
    (0..4)
        .find_map(|hour| {
            date.and_hms_opt(hour, 0, 0).and_then(|local| tz.from_local_datetime(&local).earliest()).map(|t| t.to_utc())
        })
        .unwrap_or(now)
}

/// Six significant digits, which is finer than any display and keeps the
/// 721-point series from being mostly noise digits.
fn significant(value: f64) -> f64 {
    if value == 0.0 || !value.is_finite() {
        return value;
    }
    let factor = 10f64.powi(5 - value.abs().log10().floor() as i32);
    (value * factor).round() / factor
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use chrono::{Duration, Utc};
    use serde_json::json;
    use sqlx::PgPool;
    use uuid::Uuid;

    use super::*;
    use crate::test_support::TestApp;

    /// Logs a dose this many minutes ago, so "now" is always inside the
    /// chart window.
    async fn log(app: &TestApp, variant: Uuid, minutes_ago: i64) {
        let taken_at = Utc::now() - Duration::minutes(minutes_ago);
        let dose = json!({ "id": Uuid::new_v4(), "variant_id": variant, "taken_at": taken_at });
        assert_eq!(app.post("/api/doses", dose).await.0, StatusCode::OK);
    }

    #[sqlx::test]
    async fn an_empty_catalog_has_no_snapshot(db: PgPool) {
        let app = TestApp::new(db).await;
        assert_eq!(app.get("/api/snapshot").await.0, StatusCode::NOT_FOUND);
    }

    #[sqlx::test]
    async fn the_level_follows_the_doses_and_the_series_spans_two_days(db: PgPool) {
        let app = TestApp::new(db).await;
        let fixture = app.fixture().await;
        app.post("/api/weights", json!({ "measured_at": "2026-01-01T00:00:00Z", "kg": 70 })).await;
        log(&app, fixture.two_mg, 90).await;

        let (status, body) = app.get(&format!("/api/snapshot?substance={}", fixture.alpha)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["substance_id"], fixture.alpha.to_string());

        // 2 mg at 50% bioavailability, all absorbed over the first 30 of
        // the 90 minutes, then half an hour of a two hour half-life.
        let amount = body["amount_mg"].as_f64().unwrap();
        assert!((0.6..0.7).contains(&amount), "{amount}");
        let expected = 1000.0 * amount / (2.5 * 70.0);
        assert!((body["concentration_ng_per_ml"].as_f64().unwrap() - expected).abs() < 0.01);
        assert_eq!(body["trend"], "clearing");

        let series = &body["series"];
        assert_eq!(series["step_minutes"], 4);
        assert_eq!(series["substances"][0]["amount_mg"].as_array().unwrap().len(), 721);
        // Nothing was taken before the dose, and it clears towards the end.
        let amounts = series["substances"][0]["amount_mg"].as_array().unwrap();
        assert_eq!(amounts[0].as_f64().unwrap(), 0.0);
        assert!(amounts[720].as_f64().unwrap() < 0.01, "{}", amounts[720]);
    }

    #[sqlx::test]
    async fn a_dose_still_coming_up_reads_as_rising(db: PgPool) {
        let app = TestApp::new(db).await;
        let fixture = app.fixture().await;
        log(&app, fixture.two_mg, 2).await;

        let (_, body) = app.get(&format!("/api/snapshot?substance={}", fixture.alpha)).await;
        assert_eq!(body["trend"], "rising");
    }

    #[sqlx::test]
    async fn without_a_weight_only_the_amount_is_reported(db: PgPool) {
        let app = TestApp::new(db).await;
        let fixture = app.fixture().await;
        log(&app, fixture.two_mg, 30).await;

        let (_, body) = app.get(&format!("/api/snapshot?substance={}", fixture.alpha)).await;
        assert!(body["amount_mg"].as_f64().unwrap() > 0.0);
        assert!(body["concentration_ng_per_ml"].is_null());
        assert!(body["effect_percent"].is_null());
    }

    #[sqlx::test]
    async fn todays_totals_follow_the_requested_time_zone(db: PgPool) {
        let app = TestApp::new(db).await;
        let fixture = app.fixture().await;
        log(&app, fixture.two_mg, 30).await;
        log(&app, fixture.four_mg, 90).await;

        // Far enough east that the local day began after both doses.
        let (status, body) = app.get_tz("/api/snapshot", "Pacific/Kiritimati").await;
        assert_eq!(status, StatusCode::OK);
        let east = body["today"]["doses"].as_i64().unwrap();

        let (_, body) = app.get_tz("/api/snapshot", "Etc/UTC").await;
        let utc = &body["today"];
        assert!(utc["doses"].as_i64().unwrap() >= east, "a later day boundary cannot count more doses");
        if utc["doses"] == 2 {
            assert_eq!(utc["total_mg"], 6.0);
        }
    }

    #[sqlx::test]
    async fn the_substance_defaults_to_whatever_was_taken_last(db: PgPool) {
        let app = TestApp::new(db).await;
        let fixture = app.fixture().await;
        log(&app, fixture.two_mg, 10).await;

        let (status, body) = app.get("/api/snapshot").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["substance_id"], fixture.alpha.to_string());
        assert!(body["last_dose_at"].is_string());
    }

    #[sqlx::test]
    async fn a_substance_that_is_not_yours_is_a_404(db: PgPool) {
        let app = TestApp::new(db.clone()).await;
        let fixture = app.fixture().await;
        let other = TestApp::new(db).await;
        other.fixture().await;

        let (status, _) = other.get(&format!("/api/snapshot?substance={}", fixture.alpha)).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
    }

    #[sqlx::test]
    async fn an_unknown_time_zone_is_rejected(db: PgPool) {
        let app = TestApp::new(db).await;
        app.fixture().await;
        assert_eq!(app.get_tz("/api/snapshot", "Pacific/Auckland").await.0, StatusCode::OK);

        let (status, body) = app.get_tz("/api/snapshot", "Mars/Olympus_Mons").await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["message"].as_str().unwrap().contains("Mars/Olympus_Mons"), "{body}");
    }

    #[sqlx::test]
    async fn the_marks_say_which_doses_were_the_large_ones(db: PgPool) {
        let app = TestApp::new(db).await;
        let fixture = app.fixture().await;
        log(&app, fixture.two_mg, 200).await;
        log(&app, fixture.four_mg, 100).await;

        let (_, body) = app.get(&format!("/api/snapshot?substance={}", fixture.alpha)).await;
        let marks = body["series"]["substances"][0]["marks"].as_array().unwrap();
        assert_eq!(marks.len(), 2);
        // Oldest first, as the doses were read, and 4 mg is the larger half.
        assert_eq!(marks[0]["large"], false);
        assert_eq!(marks[1]["large"], true);
    }

    #[sqlx::test]
    async fn a_dose_older_than_the_window_leaves_no_mark(db: PgPool) {
        let app = TestApp::new(db).await;
        let fixture = app.fixture().await;
        log(&app, fixture.two_mg, 25 * 60).await;
        log(&app, fixture.two_mg, 30).await;

        let (_, body) = app.get(&format!("/api/snapshot?substance={}", fixture.alpha)).await;
        let marks = body["series"]["substances"][0]["marks"].as_array().unwrap();
        assert_eq!(marks.len(), 1);
    }

    #[test]
    fn rounding_keeps_six_digits_at_any_size() {
        assert_eq!(significant(0.0), 0.0);
        assert_eq!(significant(123.456_789), 123.457);
        assert_eq!(significant(0.000_012_345_678), 0.0000123457);
        assert_eq!(significant(7_900_321.4), 7_900_320.0);
    }
}
