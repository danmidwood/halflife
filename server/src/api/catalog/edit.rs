//! Editing the catalog: substances, products and their variants.
//!
//! Nothing here is ever deleted. Archiving hides an entry from the pickers
//! while leaving it resolvable, so a dose logged years ago still says what
//! it was. The rules that refuse an archive all protect the same thing:
//! never leave yourself unable to log what you take.

use axum::{
    Json,
    extract::{Path, State},
};
use serde::Deserialize;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use super::{Product, Substance, Variant, load};
use crate::{AppState, api::JsonBody, auth::CurrentUser, error::AppError};

#[derive(Deserialize)]
pub struct NewSubstance {
    name: String,
    color: String,
    display_unit: String,
    #[serde(default = "first_order")]
    elimination_model: String,
    half_life_minutes: Option<f64>,
    vd_l_per_kg: f64,
    ec50_ng_per_ml: f64,
    #[serde(default = "one")]
    hill_coefficient: f64,
}

#[derive(Deserialize)]
pub struct SubstanceEdit {
    name: Option<String>,
    color: Option<String>,
    display_unit: Option<String>,
    elimination_model: Option<String>,
    half_life_minutes: Option<f64>,
    vd_l_per_kg: Option<f64>,
    ec50_ng_per_ml: Option<f64>,
    hill_coefficient: Option<f64>,
    archived: Option<bool>,
}

#[derive(Deserialize)]
pub struct NewProduct {
    name: String,
    components: Vec<NewComponent>,
}

#[derive(Deserialize, Clone)]
pub struct NewComponent {
    substance_id: Uuid,
    absorption_model: String,
    absorption_minutes: f64,
    bioavailability: f64,
}

#[derive(Deserialize)]
pub struct ProductEdit {
    name: Option<String>,
    archived: Option<bool>,
    /// Given, this replaces the whole set.
    components: Option<Vec<NewComponent>>,
}

#[derive(Deserialize)]
pub struct NewVariant {
    product_id: Uuid,
    name: String,
    sort_order: Option<i32>,
    amounts: Vec<NewAmount>,
}

#[derive(Deserialize, Clone)]
pub struct NewAmount {
    substance_id: Uuid,
    amount_mg: f64,
}

#[derive(Deserialize)]
pub struct VariantEdit {
    name: Option<String>,
    sort_order: Option<i32>,
    archived: Option<bool>,
    amounts: Option<Vec<NewAmount>>,
}

fn first_order() -> String {
    "first_order".to_owned()
}

fn one() -> f64 {
    1.0
}

pub async fn add_substance(
    State(state): State<AppState>,
    user: CurrentUser,
    JsonBody(new): JsonBody<NewSubstance>,
) -> Result<Json<Substance>, AppError> {
    check_name(&new.name)?;
    check_color(&new.color)?;
    check_unit(&new.display_unit)?;
    check_elimination(&new.elimination_model, new.half_life_minutes)?;
    for (value, what) in [
        (new.vd_l_per_kg, "vd_l_per_kg"),
        (new.ec50_ng_per_ml, "ec50_ng_per_ml"),
        (new.hill_coefficient, "hill_coefficient"),
    ] {
        check_positive(value, what)?;
    }

    let substance = sqlx::query_as(
        "INSERT INTO substances (id, user_id, name, color, display_unit, elimination_model,
                                 half_life_minutes, vd_l_per_kg, ec50_ng_per_ml, hill_coefficient)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         RETURNING id, name, color, display_unit, elimination_model, half_life_minutes, vd_l_per_kg,
                   ec50_ng_per_ml, hill_coefficient, archived_at IS NOT NULL AS archived",
    )
    .bind(Uuid::new_v4())
    .bind(user.id)
    .bind(&new.name)
    .bind(&new.color)
    .bind(&new.display_unit)
    .bind(&new.elimination_model)
    .bind(new.half_life_minutes)
    .bind(new.vd_l_per_kg)
    .bind(new.ec50_ng_per_ml)
    .bind(new.hill_coefficient)
    .fetch_one(&state.db)
    .await?;
    Ok(Json(substance))
}

/// Every field is optional; an absent one is left alone. Tuning a
/// parameter here recalculates the past, which is the point of tuning.
pub async fn edit_substance(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    JsonBody(edit): JsonBody<SubstanceEdit>,
) -> Result<Json<Substance>, AppError> {
    if let Some(name) = &edit.name {
        check_name(name)?;
    }
    if let Some(color) = &edit.color {
        check_color(color)?;
    }
    if let Some(unit) = &edit.display_unit {
        check_unit(unit)?;
    }
    for (value, what) in [
        (edit.half_life_minutes, "half_life_minutes"),
        (edit.vd_l_per_kg, "vd_l_per_kg"),
        (edit.ec50_ng_per_ml, "ec50_ng_per_ml"),
        (edit.hill_coefficient, "hill_coefficient"),
    ] {
        if let Some(value) = value {
            check_positive(value, what)?;
        }
    }
    if let Some(model) = &edit.elimination_model {
        // Only the name, because first_order is the one model there is and
        // a stored row always has its half-life. A second model will have
        // to check that its own parameters are there after the update.
        check_known_elimination(model)?;
    }

    let substance: Option<Substance> = sqlx::query_as(
        "UPDATE substances SET
            name = coalesce($3, name),
            color = coalesce($4, color),
            display_unit = coalesce($5, display_unit),
            elimination_model = coalesce($6, elimination_model),
            half_life_minutes = coalesce($7, half_life_minutes),
            vd_l_per_kg = coalesce($8, vd_l_per_kg),
            ec50_ng_per_ml = coalesce($9, ec50_ng_per_ml),
            hill_coefficient = coalesce($10, hill_coefficient),
            archived_at = CASE WHEN $11::boolean IS NULL THEN archived_at
                               WHEN $11 THEN coalesce(archived_at, now()) ELSE NULL END,
            updated_at = now()
          WHERE id = $1 AND user_id = $2
         RETURNING id, name, color, display_unit, elimination_model, half_life_minutes, vd_l_per_kg,
                   ec50_ng_per_ml, hill_coefficient, archived_at IS NOT NULL AS archived",
    )
    .bind(id)
    .bind(user.id)
    .bind(&edit.name)
    .bind(&edit.color)
    .bind(&edit.display_unit)
    .bind(&edit.elimination_model)
    .bind(edit.half_life_minutes)
    .bind(edit.vd_l_per_kg)
    .bind(edit.ec50_ng_per_ml)
    .bind(edit.hill_coefficient)
    .bind(edit.archived)
    .fetch_optional(&state.db)
    .await?;
    substance.map(Json).ok_or(AppError::NotFound)
}

pub async fn add_product(
    State(state): State<AppState>,
    user: CurrentUser,
    JsonBody(new): JsonBody<NewProduct>,
) -> Result<Json<Product>, AppError> {
    check_name(&new.name)?;
    check_components(&new.components)?;

    let mut tx = state.db.begin().await?;
    owns_substances(&mut tx, user.id, new.components.iter().map(|c| c.substance_id)).await?;

    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO products (id, user_id, name) VALUES ($1, $2, $3)")
        .bind(id)
        .bind(user.id)
        .bind(&new.name)
        .execute(&mut *tx)
        .await?;
    write_components(&mut tx, user.id, id, &new.components).await?;
    tx.commit().await?;

    one_product(&state.db, user.id, id).await
}

pub async fn edit_product(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    JsonBody(edit): JsonBody<ProductEdit>,
) -> Result<Json<Product>, AppError> {
    if let Some(name) = &edit.name {
        check_name(name)?;
    }
    if let Some(components) = &edit.components {
        check_components(components)?;
    }

    let mut tx = state.db.begin().await?;
    let exists: Option<Uuid> = sqlx::query_scalar("SELECT id FROM products WHERE id = $1 AND user_id = $2 FOR UPDATE")
        .bind(id)
        .bind(user.id)
        .fetch_optional(&mut *tx)
        .await?;
    if exists.is_none() {
        return Err(AppError::NotFound);
    }

    if edit.archived == Some(true) {
        last_product_of_a_substance(&mut tx, id).await?;
    }

    if let Some(components) = &edit.components {
        owns_substances(&mut tx, user.id, components.iter().map(|c| c.substance_id)).await?;
        // A component a variant still names cannot go: the amount would
        // have nothing left to describe how it is taken up.
        let keeping: Vec<Uuid> = components.iter().map(|c| c.substance_id).collect();
        let in_use: Option<Uuid> = sqlx::query_scalar(
            "SELECT substance_id FROM variant_amounts
              WHERE product_id = $1 AND NOT (substance_id = ANY($2)) LIMIT 1",
        )
        .bind(id)
        .bind(&keeping)
        .fetch_optional(&mut *tx)
        .await?;
        if in_use.is_some() {
            return Err(AppError::BadRequest(
                "a substance can't be taken out of a product while one of its sizes still gives an amount of it"
                    .to_owned(),
            ));
        }
        // Only the ones actually going, so a kept component is never
        // momentarily absent from under a size that names it.
        sqlx::query("DELETE FROM product_components WHERE product_id = $1 AND NOT (substance_id = ANY($2))")
            .bind(id)
            .bind(&keeping)
            .execute(&mut *tx)
            .await?;
        write_components(&mut tx, user.id, id, components).await?;
    }

    sqlx::query(
        "UPDATE products SET
            name = coalesce($2, name),
            archived_at = CASE WHEN $3::boolean IS NULL THEN archived_at
                               WHEN $3 THEN coalesce(archived_at, now()) ELSE NULL END,
            updated_at = now()
          WHERE id = $1",
    )
    .bind(id)
    .bind(&edit.name)
    .bind(edit.archived)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    one_product(&state.db, user.id, id).await
}

pub async fn add_variant(
    State(state): State<AppState>,
    user: CurrentUser,
    JsonBody(new): JsonBody<NewVariant>,
) -> Result<Json<Variant>, AppError> {
    check_name(&new.name)?;
    check_amounts(&new.amounts)?;

    let mut tx = state.db.begin().await?;
    let owned: Option<Uuid> = sqlx::query_scalar("SELECT id FROM products WHERE id = $1 AND user_id = $2")
        .bind(new.product_id)
        .bind(user.id)
        .fetch_optional(&mut *tx)
        .await?;
    if owned.is_none() {
        return Err(AppError::NotFound);
    }

    let id = Uuid::new_v4();
    let sort_order = match new.sort_order {
        Some(order) => order,
        // Last in the sheet, which is where a new size belongs.
        None => sqlx::query_scalar::<_, Option<i32>>("SELECT max(sort_order) + 1 FROM variants WHERE product_id = $1")
            .bind(new.product_id)
            .fetch_one(&mut *tx)
            .await?
            .unwrap_or(0),
    };

    sqlx::query("INSERT INTO variants (id, product_id, name, sort_order) VALUES ($1, $2, $3, $4)")
        .bind(id)
        .bind(new.product_id)
        .bind(&new.name)
        .bind(sort_order)
        .execute(&mut *tx)
        .await?;
    write_amounts(&mut tx, new.product_id, id, &new.amounts).await?;
    tx.commit().await?;

    one_variant(&state.db, user.id, id).await
}

pub async fn edit_variant(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<Uuid>,
    JsonBody(edit): JsonBody<VariantEdit>,
) -> Result<Json<Variant>, AppError> {
    if let Some(name) = &edit.name {
        check_name(name)?;
    }
    if let Some(amounts) = &edit.amounts {
        check_amounts(amounts)?;
    }

    let mut tx = state.db.begin().await?;
    let product: Option<Uuid> = sqlx::query_scalar(
        "SELECT v.product_id FROM variants v JOIN products p ON p.id = v.product_id
          WHERE v.id = $1 AND p.user_id = $2 FOR UPDATE OF v",
    )
    .bind(id)
    .bind(user.id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(product) = product else {
        return Err(AppError::NotFound);
    };

    if edit.archived == Some(true) {
        last_active_variant(&mut tx, product, id).await?;
    }

    if let Some(amounts) = &edit.amounts {
        sqlx::query("DELETE FROM variant_amounts WHERE variant_id = $1").bind(id).execute(&mut *tx).await?;
        write_amounts(&mut tx, product, id, amounts).await?;
    }

    sqlx::query(
        "UPDATE variants SET
            name = coalesce($2, name),
            sort_order = coalesce($3, sort_order),
            archived_at = CASE WHEN $4::boolean IS NULL THEN archived_at
                               WHEN $4 THEN coalesce(archived_at, now()) ELSE NULL END
          WHERE id = $1",
    )
    .bind(id)
    .bind(&edit.name)
    .bind(edit.sort_order)
    .bind(edit.archived)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;

    one_variant(&state.db, user.id, id).await
}

/// Refuses to archive a product that is the only active one left for a
/// substance still in use: archiving it would leave that substance with
/// nothing to log.
async fn last_product_of_a_substance(tx: &mut Transaction<'_, Postgres>, product: Uuid) -> Result<(), AppError> {
    let stranded: Option<String> = sqlx::query_scalar(
        "SELECT s.name FROM product_components c
           JOIN substances s ON s.id = c.substance_id
          WHERE c.product_id = $1 AND s.archived_at IS NULL
            AND NOT EXISTS (
                SELECT 1 FROM product_components other
                  JOIN products p ON p.id = other.product_id
                 WHERE other.substance_id = c.substance_id
                   AND other.product_id <> $1 AND p.archived_at IS NULL)
          LIMIT 1",
    )
    .bind(product)
    .fetch_optional(&mut **tx)
    .await?;

    match stranded {
        Some(name) => Err(AppError::BadRequest(format!(
            "this is the last active product for {name}; add another, or archive {name} first"
        ))),
        None => Ok(()),
    }
}

/// Refuses to archive an active product's last active size.
async fn last_active_variant(tx: &mut Transaction<'_, Postgres>, product: Uuid, variant: Uuid) -> Result<(), AppError> {
    let others: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM variants v JOIN products p ON p.id = v.product_id
          WHERE v.product_id = $1 AND v.id <> $2 AND v.archived_at IS NULL AND p.archived_at IS NULL",
    )
    .bind(product)
    .bind(variant)
    .fetch_one(&mut **tx)
    .await?;

    // Zero is also what an already archived product gives, which is why
    // the product's own state is part of the count.
    let product_active: bool = sqlx::query_scalar("SELECT archived_at IS NULL FROM products WHERE id = $1")
        .bind(product)
        .fetch_one(&mut **tx)
        .await?;

    if product_active && others == 0 {
        return Err(AppError::BadRequest(
            "this is the product's last active size; add another, or archive the product itself".to_owned(),
        ));
    }
    Ok(())
}

async fn owns_substances(
    tx: &mut Transaction<'_, Postgres>,
    user: Uuid,
    ids: impl Iterator<Item = Uuid>,
) -> Result<(), AppError> {
    let ids: Vec<Uuid> = ids.collect();
    let owned: i64 =
        sqlx::query_scalar("SELECT count(DISTINCT id) FROM substances WHERE user_id = $1 AND id = ANY($2)")
            .bind(user)
            .bind(&ids)
            .fetch_one(&mut **tx)
            .await?;
    let wanted = {
        let mut unique = ids.clone();
        unique.sort_unstable();
        unique.dedup();
        unique.len() as i64
    };
    if owned == wanted { Ok(()) } else { Err(AppError::NotFound) }
}

/// Writes components, correcting any the product already has: a product
/// being edited keeps the ones it is keeping.
async fn write_components(
    tx: &mut Transaction<'_, Postgres>,
    user: Uuid,
    product: Uuid,
    components: &[NewComponent],
) -> Result<(), AppError> {
    for component in components {
        sqlx::query(
            "INSERT INTO product_components (product_id, substance_id, user_id, absorption_model,
                                             absorption_minutes, bioavailability)
             VALUES ($1, $2, $3, $4, $5, $6)
             ON CONFLICT (product_id, substance_id) DO UPDATE SET
                 absorption_model = EXCLUDED.absorption_model,
                 absorption_minutes = EXCLUDED.absorption_minutes,
                 bioavailability = EXCLUDED.bioavailability",
        )
        .bind(product)
        .bind(component.substance_id)
        .bind(user)
        .bind(&component.absorption_model)
        .bind(component.absorption_minutes)
        .bind(component.bioavailability)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}

async fn write_amounts(
    tx: &mut Transaction<'_, Postgres>,
    product: Uuid,
    variant: Uuid,
    amounts: &[NewAmount],
) -> Result<(), AppError> {
    for amount in amounts {
        // The foreign key here is what stops a size naming a substance the
        // product doesn't contain.
        let written = sqlx::query(
            "INSERT INTO variant_amounts (variant_id, product_id, substance_id, amount_mg)
             SELECT $1, $2, $3, $4 WHERE EXISTS (
                 SELECT 1 FROM product_components WHERE product_id = $2 AND substance_id = $3)",
        )
        .bind(variant)
        .bind(product)
        .bind(amount.substance_id)
        .bind(amount.amount_mg)
        .execute(&mut **tx)
        .await?
        .rows_affected();
        if written == 0 {
            return Err(AppError::BadRequest(
                "a size can only give an amount of a substance its product contains".to_owned(),
            ));
        }
    }
    Ok(())
}

async fn one_product(db: &PgPool, user: Uuid, id: Uuid) -> Result<Json<Product>, AppError> {
    let catalog = load(db, user).await?;
    catalog.products.into_iter().find(|product| product.id == id).map(Json).ok_or(AppError::NotFound)
}

async fn one_variant(db: &PgPool, user: Uuid, id: Uuid) -> Result<Json<Variant>, AppError> {
    let catalog = load(db, user).await?;
    catalog
        .products
        .into_iter()
        .flat_map(|product| product.variants)
        .find(|variant| variant.id == id)
        .map(Json)
        .ok_or(AppError::NotFound)
}

fn check_name(name: &str) -> Result<(), AppError> {
    if name.trim().is_empty() { Err(AppError::BadRequest("a name can't be empty".to_owned())) } else { Ok(()) }
}

/// The schema stores colours as `#rrggbb` in lower case, so that a colour
/// is only ever written one way.
fn check_color(color: &str) -> Result<(), AppError> {
    let valid = color.len() == 7
        && color.starts_with('#')
        && color[1..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if valid { Ok(()) } else { Err(AppError::BadRequest(format!("{color} is not a colour like #3fd9a4"))) }
}

fn check_unit(unit: &str) -> Result<(), AppError> {
    if matches!(unit, "ug" | "mg" | "g") {
        Ok(())
    } else {
        Err(AppError::BadRequest(format!("{unit} is not one of ug, mg or g")))
    }
}

fn check_elimination(model: &str, half_life_minutes: Option<f64>) -> Result<(), AppError> {
    check_known_elimination(model)?;
    match half_life_minutes {
        Some(minutes) => check_positive(minutes, "half_life_minutes"),
        None => Err(AppError::BadRequest("a first_order substance needs a half_life_minutes".to_owned())),
    }
}

fn check_known_elimination(model: &str) -> Result<(), AppError> {
    if model == "first_order" {
        Ok(())
    } else {
        Err(AppError::BadRequest(format!("{model} is not an elimination model this version knows")))
    }
}

fn check_positive(value: f64, what: &str) -> Result<(), AppError> {
    if value.is_finite() && value > 0.0 {
        Ok(())
    } else {
        Err(AppError::BadRequest(format!("{what} must be a positive number")))
    }
}

fn check_components(components: &[NewComponent]) -> Result<(), AppError> {
    if components.is_empty() {
        return Err(AppError::BadRequest("a product needs at least one substance".to_owned()));
    }
    for component in components {
        if !matches!(component.absorption_model.as_str(), "zero_order" | "first_order") {
            return Err(AppError::BadRequest(format!(
                "{} is not an absorption model this version knows",
                component.absorption_model
            )));
        }
        check_positive(component.absorption_minutes, "absorption_minutes")?;
        if !(component.bioavailability.is_finite()
            && component.bioavailability > 0.0
            && component.bioavailability <= 1.0)
        {
            return Err(AppError::BadRequest("bioavailability must be above 0 and at most 1".to_owned()));
        }
    }
    Ok(())
}

fn check_amounts(amounts: &[NewAmount]) -> Result<(), AppError> {
    if amounts.is_empty() {
        return Err(AppError::BadRequest("a size needs at least one amount".to_owned()));
    }
    for amount in amounts {
        check_positive(amount.amount_mg, "amount_mg")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use serde_json::{Value, json};
    use sqlx::PgPool;
    use uuid::Uuid;

    use crate::test_support::TestApp;

    fn a_substance() -> Value {
        json!({ "name": "Alpha", "color": "#3fd9a4", "display_unit": "mg",
                "half_life_minutes": 120, "vd_l_per_kg": 2.5, "ec50_ng_per_ml": 10 })
    }

    fn a_product(substance: &str) -> Value {
        json!({ "name": "Lozenge", "components": [
            { "substance_id": substance, "absorption_model": "zero_order",
              "absorption_minutes": 30, "bioavailability": 0.5 }] })
    }

    #[sqlx::test]
    async fn a_substance_a_product_and_a_size_can_be_created(db: PgPool) {
        let app = TestApp::new(db).await;

        let (status, substance) = app.post("/api/substances", a_substance()).await;
        assert_eq!(status, StatusCode::OK);
        // Defaulted rather than demanded of every caller.
        assert_eq!(substance["elimination_model"], "first_order");
        assert_eq!(substance["hill_coefficient"], 1.0);
        let id = substance["id"].as_str().unwrap().to_owned();

        let (status, product) = app.post("/api/products", a_product(&id)).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(product["components"][0]["absorption_minutes"], 30.0);
        let product_id = product["id"].as_str().unwrap().to_owned();

        let size = json!({ "product_id": product_id, "name": "2 mg",
                           "amounts": [{ "substance_id": id, "amount_mg": 2 }] });
        let (status, variant) = app.post("/api/variants", size).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(variant["sort_order"], 0);
        assert_eq!(variant["amounts"][0]["amount_mg"], 2.0);

        // All of it comes back through the catalog the client caches.
        let (_, catalog) = app.get("/api/catalog").await;
        assert_eq!(catalog["substances"].as_array().unwrap().len(), 1);
        assert_eq!(catalog["products"][0]["variants"].as_array().unwrap().len(), 1);
    }

    #[sqlx::test]
    async fn what_a_substance_will_not_accept(db: PgPool) {
        let app = TestApp::new(db).await;
        let cases = [
            ("name", json!("")),
            ("color", json!("red")),
            ("color", json!("#3FD9A4")),
            ("display_unit", json!("kg")),
            ("half_life_minutes", json!(0)),
            ("vd_l_per_kg", json!(-1)),
            ("elimination_model", json!("zero_order")),
        ];
        for (field, value) in cases {
            let mut body = a_substance();
            body[field] = value.clone();
            let (status, _) = app.post("/api/substances", body).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{field} = {value}");
        }

        let mut missing = a_substance();
        missing["half_life_minutes"] = Value::Null;
        assert_eq!(app.post("/api/substances", missing).await.0, StatusCode::BAD_REQUEST);
    }

    #[sqlx::test]
    async fn editing_leaves_the_fields_that_were_not_sent(db: PgPool) {
        let app = TestApp::new(db).await;
        let (_, substance) = app.post("/api/substances", a_substance()).await;
        let id = substance["id"].as_str().unwrap().to_owned();

        let (status, edited) = app.patch(&format!("/api/substances/{id}"), json!({ "half_life_minutes": 90 })).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(edited["half_life_minutes"], 90.0);
        assert_eq!(edited["name"], "Alpha");
        assert_eq!(edited["vd_l_per_kg"], 2.5);
        assert_eq!(edited["archived"], false);

        let (_, archived) = app.patch(&format!("/api/substances/{id}"), json!({ "archived": true })).await;
        assert_eq!(archived["archived"], true);
        assert_eq!(archived["half_life_minutes"], 90.0);
        let (_, back) = app.patch(&format!("/api/substances/{id}"), json!({ "archived": false })).await;
        assert_eq!(back["archived"], false);
    }

    #[sqlx::test]
    async fn a_size_can_only_name_a_substance_its_product_contains(db: PgPool) {
        let app = TestApp::new(db).await;
        let (_, alpha) = app.post("/api/substances", a_substance()).await;
        let mut other = a_substance();
        other["name"] = json!("Beta");
        let (_, beta) = app.post("/api/substances", other).await;
        let (_, product) = app.post("/api/products", a_product(alpha["id"].as_str().unwrap())).await;

        let wrong = json!({ "product_id": product["id"], "name": "2 mg",
                            "amounts": [{ "substance_id": beta["id"], "amount_mg": 2 }] });
        let (status, body) = app.post("/api/variants", wrong).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["message"].as_str().unwrap().contains("its product contains"), "{body}");
    }

    #[sqlx::test]
    async fn a_substance_in_use_by_a_size_cannot_leave_its_product(db: PgPool) {
        let app = TestApp::new(db).await;
        let (_, alpha) = app.post("/api/substances", a_substance()).await;
        let mut other = a_substance();
        other["name"] = json!("Beta");
        let (_, beta) = app.post("/api/substances", other).await;
        let (_, product) = app.post("/api/products", a_product(alpha["id"].as_str().unwrap())).await;
        let id = product["id"].as_str().unwrap().to_owned();
        app.post(
            "/api/variants",
            json!({ "product_id": id, "name": "2 mg",
                    "amounts": [{ "substance_id": alpha["id"], "amount_mg": 2 }] }),
        )
        .await;

        let replace = json!({ "components": [
            { "substance_id": beta["id"], "absorption_model": "first_order",
              "absorption_minutes": 45, "bioavailability": 1 }] });
        let (status, body) = app.patch(&format!("/api/products/{id}"), replace).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["message"].as_str().unwrap().contains("still gives an amount"), "{body}");

        // Adding one alongside is fine.
        let add = json!({ "components": [
            { "substance_id": alpha["id"], "absorption_model": "zero_order",
              "absorption_minutes": 30, "bioavailability": 0.5 },
            { "substance_id": beta["id"], "absorption_model": "first_order",
              "absorption_minutes": 45, "bioavailability": 1 }] });
        let (status, product) = app.patch(&format!("/api/products/{id}"), add).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(product["components"].as_array().unwrap().len(), 2);
    }

    #[sqlx::test]
    async fn you_cannot_archive_the_last_way_of_taking_a_substance(db: PgPool) {
        let app = TestApp::new(db).await;
        let (_, alpha) = app.post("/api/substances", a_substance()).await;
        let id = alpha["id"].as_str().unwrap().to_owned();
        let (_, first) = app.post("/api/products", a_product(&id)).await;
        let first_id = first["id"].as_str().unwrap().to_owned();

        let (status, body) = app.patch(&format!("/api/products/{first_id}"), json!({ "archived": true })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["message"].as_str().unwrap().contains("last active product"), "{body}");

        // With a second way of taking it, the first can go.
        let mut second = a_product(&id);
        second["name"] = json!("Gum");
        app.post("/api/products", second).await;
        assert_eq!(
            app.patch(&format!("/api/products/{first_id}"), json!({ "archived": true })).await.0,
            StatusCode::OK
        );

        // And once the substance itself is archived, so can the last one.
        app.patch(&format!("/api/substances/{id}"), json!({ "archived": true })).await;
        let (_, products) = app.get("/api/catalog").await;
        let gum = products["products"].as_array().unwrap().iter().find(|p| p["name"] == "Gum").unwrap()["id"].clone();
        let gum = gum.as_str().unwrap();
        assert_eq!(app.patch(&format!("/api/products/{gum}"), json!({ "archived": true })).await.0, StatusCode::OK);
    }

    #[sqlx::test]
    async fn you_cannot_archive_a_products_last_size(db: PgPool) {
        let app = TestApp::new(db).await;
        let (_, alpha) = app.post("/api/substances", a_substance()).await;
        let (_, product) = app.post("/api/products", a_product(alpha["id"].as_str().unwrap())).await;
        let product_id = product["id"].as_str().unwrap().to_owned();
        let size = |name: &str| {
            json!({ "product_id": product_id, "name": name,
                    "amounts": [{ "substance_id": alpha["id"], "amount_mg": 2 }] })
        };
        let (_, only) = app.post("/api/variants", size("2 mg")).await;
        let only_id = only["id"].as_str().unwrap().to_owned();

        let (status, body) = app.patch(&format!("/api/variants/{only_id}"), json!({ "archived": true })).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(body["message"].as_str().unwrap().contains("last active size"), "{body}");

        let (_, second) = app.post("/api/variants", size("4 mg")).await;
        assert_eq!(second["sort_order"], 1);
        assert_eq!(app.patch(&format!("/api/variants/{only_id}"), json!({ "archived": true })).await.0, StatusCode::OK);
    }

    #[sqlx::test]
    async fn you_can_only_edit_your_own(db: PgPool) {
        let app = TestApp::new(db.clone()).await;
        let (_, alpha) = app.post("/api/substances", a_substance()).await;
        let id = alpha["id"].as_str().unwrap().to_owned();
        let (_, product) = app.post("/api/products", a_product(&id)).await;

        let other = TestApp::new(db).await;
        assert_eq!(
            other.patch(&format!("/api/substances/{id}"), json!({ "name": "Mine" })).await.0,
            StatusCode::NOT_FOUND
        );
        let product_id = product["id"].as_str().unwrap();
        assert_eq!(
            other.patch(&format!("/api/products/{product_id}"), json!({ "name": "Mine" })).await.0,
            StatusCode::NOT_FOUND
        );
        // Nor can a product be built out of someone else's substance.
        assert_eq!(other.post("/api/products", a_product(&id)).await.0, StatusCode::NOT_FOUND);

        let missing = format!("/api/substances/{}", Uuid::new_v4());
        assert_eq!(app.patch(&missing, json!({ "name": "Ghost" })).await.0, StatusCode::NOT_FOUND);
    }
}
