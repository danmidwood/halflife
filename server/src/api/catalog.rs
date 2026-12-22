//! `GET /api/catalog`: everything needed to log a dose.
//!
//! The client caches this so it can show the dose sheet offline. Archived
//! entries are included, with a flag, because an old dose still has to be
//! labelled with whatever it was taken as; the client hides them from
//! pickers.

use axum::{Json, extract::State};
use serde::Serialize;
use sqlx::{FromRow, PgPool};
use uuid::Uuid;

use crate::{AppState, auth::CurrentUser, error::AppError};

pub mod edit;

#[derive(Serialize)]
pub struct Catalog {
    pub substances: Vec<Substance>,
    pub products: Vec<Product>,
}

#[derive(Serialize, FromRow)]
pub struct Substance {
    pub id: Uuid,
    pub name: String,
    pub color: String,
    pub display_unit: String,
    pub elimination_model: String,
    /// The parameter for `first_order`, and null for a model that has none.
    pub half_life_minutes: Option<f64>,
    pub vd_l_per_kg: f64,
    pub ec50_ng_per_ml: f64,
    pub hill_coefficient: f64,
    pub archived: bool,
}

#[derive(Serialize)]
pub struct Product {
    pub id: Uuid,
    pub name: String,
    pub archived: bool,
    /// How each of its substances is taken up from it.
    pub components: Vec<Component>,
    pub variants: Vec<Variant>,
}

#[derive(Serialize, FromRow, Clone)]
pub struct Component {
    #[serde(skip)]
    #[sqlx(default)]
    product_id: Uuid,
    pub substance_id: Uuid,
    pub absorption_model: String,
    pub absorption_minutes: f64,
    pub bioavailability: f64,
}

#[derive(Serialize)]
pub struct Variant {
    pub id: Uuid,
    pub name: String,
    pub sort_order: i32,
    pub archived: bool,
    pub amounts: Vec<Amount>,
}

#[derive(Serialize, FromRow, Clone)]
pub struct Amount {
    #[serde(skip)]
    #[sqlx(default)]
    variant_id: Uuid,
    pub substance_id: Uuid,
    pub amount_mg: f64,
}

pub async fn list(State(state): State<AppState>, user: CurrentUser) -> Result<Json<Catalog>, AppError> {
    Ok(Json(load(&state.db, user.id).await?))
}

/// Read in five flat queries and assembled here. Nesting it in SQL would
/// mean either a cartesian product to untangle or a query per product.
pub async fn load(db: &PgPool, user: Uuid) -> Result<Catalog, AppError> {
    let substances: Vec<Substance> = sqlx::query_as(
        "SELECT id, name, color, display_unit, elimination_model, half_life_minutes, vd_l_per_kg,
                ec50_ng_per_ml, hill_coefficient, archived_at IS NOT NULL AS archived
           FROM substances WHERE user_id = $1 ORDER BY name, id",
    )
    .bind(user)
    .fetch_all(db)
    .await?;

    let products: Vec<(Uuid, String, bool)> =
        sqlx::query_as("SELECT id, name, archived_at IS NOT NULL FROM products WHERE user_id = $1 ORDER BY name, id")
            .bind(user)
            .fetch_all(db)
            .await?;

    let components: Vec<Component> = sqlx::query_as(
        "SELECT product_id, substance_id, absorption_model, absorption_minutes, bioavailability
           FROM product_components WHERE user_id = $1 ORDER BY product_id, substance_id",
    )
    .bind(user)
    .fetch_all(db)
    .await?;

    let variants: Vec<(Uuid, Uuid, String, i32, bool)> = sqlx::query_as(
        "SELECT v.id, v.product_id, v.name, v.sort_order, v.archived_at IS NOT NULL
           FROM variants v JOIN products p ON p.id = v.product_id
          WHERE p.user_id = $1 ORDER BY v.product_id, v.sort_order, v.name, v.id",
    )
    .bind(user)
    .fetch_all(db)
    .await?;

    let amounts: Vec<Amount> = sqlx::query_as(
        "SELECT a.variant_id, a.substance_id, a.amount_mg
           FROM variant_amounts a JOIN products p ON p.id = a.product_id
          WHERE p.user_id = $1 ORDER BY a.variant_id, a.substance_id",
    )
    .bind(user)
    .fetch_all(db)
    .await?;

    let products = products
        .into_iter()
        .map(|(id, name, archived)| Product {
            id,
            name,
            archived,
            components: components.iter().filter(|c| c.product_id == id).cloned().collect(),
            variants: variants
                .iter()
                .filter(|(_, product_id, ..)| *product_id == id)
                .map(|(variant_id, _, name, sort_order, archived)| Variant {
                    id: *variant_id,
                    name: name.clone(),
                    sort_order: *sort_order,
                    archived: *archived,
                    amounts: amounts.iter().filter(|a| a.variant_id == *variant_id).cloned().collect(),
                })
                .collect(),
        })
        .collect();

    Ok(Catalog { substances, products })
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use sqlx::PgPool;

    use crate::test_support::TestApp;

    #[sqlx::test]
    async fn a_new_account_has_an_empty_catalog(db: PgPool) {
        let app = TestApp::new(db).await;
        let (status, body) = app.get("/api/catalog").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["substances"].as_array().unwrap().len(), 0);
        assert_eq!(body["products"].as_array().unwrap().len(), 0);
    }

    #[sqlx::test]
    async fn products_carry_their_components_and_variants(db: PgPool) {
        let app = TestApp::new(db).await;
        let fixture = app.fixture().await;

        let (status, body) = app.get("/api/catalog").await;
        assert_eq!(status, StatusCode::OK);

        let substances = body["substances"].as_array().unwrap();
        assert_eq!(substances.len(), 2);
        assert_eq!(substances[0]["name"], "Alpha");
        assert_eq!(substances[0]["half_life_minutes"], 120.0);
        assert_eq!(substances[0]["archived"], false);
        // Archived entries are listed, flagged, so old doses still resolve.
        assert_eq!(substances[1]["name"], "Beta");
        assert_eq!(substances[1]["archived"], true);

        let product = &body["products"][0];
        assert_eq!(product["name"], "Lozenge");
        assert_eq!(product["components"][0]["substance_id"], fixture.alpha.to_string());
        assert_eq!(product["components"][0]["absorption_model"], "zero_order");
        assert_eq!(product["components"][0]["bioavailability"], 0.5);

        let variants = product["variants"].as_array().unwrap();
        assert_eq!(variants.len(), 2);
        assert_eq!(variants[0]["name"], "2 mg");
        assert_eq!(variants[0]["amounts"][0]["amount_mg"], 2.0);
        assert_eq!(variants[1]["name"], "4 mg");
    }

    #[sqlx::test]
    async fn one_account_never_sees_another(db: PgPool) {
        let app = TestApp::new(db.clone()).await;
        app.fixture().await;
        let other = TestApp::new(db).await;

        let (_, body) = other.get("/api/catalog").await;
        assert_eq!(body["substances"].as_array().unwrap().len(), 0);
        assert_eq!(body["products"].as_array().unwrap().len(), 0);
    }

    #[sqlx::test]
    async fn without_a_session_it_is_a_401(db: PgPool) {
        let app = TestApp::new(db).await;
        let (status, body) = app.get_anonymous("/api/catalog").await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(body["error"], "unauthorized");
    }
}
