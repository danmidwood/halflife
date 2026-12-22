//! `halflife import --user <oidc-subject>`: loads a NicTak JSON export from
//! stdin.
//!
//! This runs once, into an empty database, before the app is first used. It
//! does no more checking than that needs: everything happens in one
//! transaction, so a bad export changes nothing and can simply be retried.

use std::collections::HashMap;

use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use sqlx::PgPool;
use uuid::Uuid;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Export {
    exported_at: DateTime<Utc>,
    weight_kg: f64,
    substances: Vec<Substance>,
    doses: Vec<Dose>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Substance {
    id: String,
    name: String,
    half_life_hours: f64,
    volume_of_distribution_per_kg: f64,
    #[serde(rename = "ec50NgPerML")]
    ec50_ng_per_ml: f64,
    tint_hex: u32,
    is_archived: bool,
    forms: Vec<Form>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Form {
    id: String,
    name: String,
    release_minutes: f64,
    bioavailability: f64,
    mg_options: Vec<f64>,
    default_mg: f64,
    is_archived: bool,
    /// Exports from before NicTak had a choice leave this out.
    #[serde(default)]
    absorption: Absorption,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
enum Absorption {
    #[default]
    Dissolved,
    Swallowed,
}

#[derive(Deserialize)]
struct Dose {
    id: Uuid,
    time: DateTime<Utc>,
    mg: f64,
    #[serde(rename = "substanceID")]
    substance_id: String,
    #[serde(rename = "formID")]
    form_id: String,
}

/// Where a NicTak form ended up. NicTak's own ids aren't all UUIDs, so each
/// is replaced, and this mapping is only needed while the doses go in.
struct Imported {
    substance: Uuid,
    product: Uuid,
    variants: Vec<(f64, Uuid)>,
}

/// Imports everything for one user, creating the user if they have yet to
/// sign in. The first sign-in then finds the row by issuer and subject.
pub async fn run(db: &PgPool, issuer: &str, subject: &str, export: &Export) -> Result<()> {
    let mut tx = db.begin().await?;

    let user: Uuid = sqlx::query_scalar(
        "INSERT INTO users (id, oidc_issuer, oidc_subject) VALUES ($1, $2, $3)
         ON CONFLICT (oidc_issuer, oidc_subject) DO UPDATE SET oidc_subject = EXCLUDED.oidc_subject
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(issuer)
    .bind(subject)
    .fetch_one(&mut *tx)
    .await?;

    let mut forms = HashMap::new();
    for substance in &export.substances {
        let substance_id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO substances (id, user_id, name, color, display_unit, elimination_model,
                                     half_life_minutes, vd_l_per_kg, ec50_ng_per_ml, archived_at)
             VALUES ($1, $2, $3, $4, 'mg', 'first_order', $5, $6, $7, CASE WHEN $8 THEN now() END)",
        )
        .bind(substance_id)
        .bind(user)
        .bind(&substance.name)
        .bind(format!("#{:06x}", substance.tint_hex))
        .bind(substance.half_life_hours * 60.0)
        .bind(substance.volume_of_distribution_per_kg)
        .bind(substance.ec50_ng_per_ml)
        .bind(substance.is_archived)
        .execute(&mut *tx)
        .await
        .with_context(|| format!("substance {}", substance.name))?;

        for form in &substance.forms {
            let product = Uuid::new_v4();
            sqlx::query(
                "INSERT INTO products (id, user_id, name, archived_at)
                 VALUES ($1, $2, $3, CASE WHEN $4 THEN now() END)",
            )
            .bind(product)
            .bind(user)
            .bind(&form.name)
            .bind(form.is_archived)
            .execute(&mut *tx)
            .await
            .with_context(|| format!("form {}", form.name))?;
            sqlx::query(
                "INSERT INTO product_components (product_id, substance_id, user_id, absorption_model,
                                                 absorption_minutes, bioavailability)
                 VALUES ($1, $2, $3, $4, $5, $6)",
            )
            .bind(product)
            .bind(substance_id)
            .bind(user)
            .bind(match form.absorption {
                Absorption::Dissolved => "zero_order",
                Absorption::Swallowed => "first_order",
            })
            .bind(form.release_minutes)
            .bind(form.bioavailability)
            .execute(&mut *tx)
            .await
            .with_context(|| format!("absorption of form {}", form.name))?;

            // The default size leads the dose sheet; the rest keep their order.
            let mut sizes = form.mg_options.clone();
            sizes.sort_by_key(|mg| *mg != form.default_mg);
            let mut imported = Imported { substance: substance_id, product, variants: Vec::new() };
            for mg in sizes {
                add_variant(&mut tx, &mut imported, mg, false).await?;
            }
            forms.insert((substance.id.as_str(), form.id.as_str()), imported);
        }
    }

    for dose in &export.doses {
        let form = forms
            .get_mut(&(dose.substance_id.as_str(), dose.form_id.as_str()))
            .with_context(|| format!("dose {} is of a form that isn't in the export", dose.id))?;
        let variant = match form.variants.iter().find(|(mg, _)| *mg == dose.mg) {
            Some((_, id)) => *id,
            // A size no longer offered: archived, so the dose still resolves.
            None => add_variant(&mut tx, form, dose.mg, true).await?,
        };
        sqlx::query("INSERT INTO doses (id, user_id, product_id, variant_id, taken_at) VALUES ($1, $2, $3, $4, $5)")
            .bind(dose.id)
            .bind(user)
            .bind(form.product)
            .bind(variant)
            .bind(dose.time)
            .execute(&mut *tx)
            .await
            .with_context(|| format!("dose {}", dose.id))?;
        sqlx::query("INSERT INTO dose_amounts (dose_id, product_id, substance_id, amount_mg) VALUES ($1, $2, $3, $4)")
            .bind(dose.id)
            .bind(form.product)
            .bind(form.substance)
            .bind(dose.mg)
            .execute(&mut *tx)
            .await
            .with_context(|| format!("amount of dose {}", dose.id))?;
    }

    sqlx::query("INSERT INTO body_weights (id, user_id, measured_at, kg) VALUES ($1, $2, $3, $4)")
        .bind(Uuid::new_v4())
        .bind(user)
        .bind(export.exported_at)
        .bind(export.weight_kg)
        .execute(&mut *tx)
        .await
        .context("body weight")?;

    tx.commit().await?;
    println!("imported {} substances and {} doses", export.substances.len(), export.doses.len());
    Ok(())
}

/// Adds one size of a form, after those it already has.
async fn add_variant(tx: &mut sqlx::PgConnection, form: &mut Imported, mg: f64, archived: bool) -> Result<Uuid> {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO variants (id, product_id, name, sort_order, archived_at)
         VALUES ($1, $2, $3, $4, CASE WHEN $5 THEN now() END)",
    )
    .bind(id)
    .bind(form.product)
    .bind(format!("{mg} mg"))
    .bind(form.variants.len() as i32)
    .bind(archived)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO variant_amounts (variant_id, product_id, substance_id, amount_mg) VALUES ($1, $2, $3, $4)",
    )
    .bind(id)
    .bind(form.product)
    .bind(form.substance)
    .bind(mg)
    .execute(&mut *tx)
    .await
    .with_context(|| format!("a size of {mg} mg"))?;
    form.variants.push((mg, id));
    Ok(id)
}

#[cfg(test)]
mod parity;

#[cfg(test)]
mod tests {
    use super::*;

    /// Synthetic. The two forms share an id across substances, one leaves out
    /// `absorption`, and one dose is of a size no longer offered.
    const EXPORT: &str = r#"{
      "exportedAt": "2026-01-10T12:00:00Z", "schema": 1, "weightKg": 70,
      "substances": [
        { "id": "builtin-a", "name": "Alpha", "halfLifeHours": 2, "volumeOfDistributionPerKg": 2.5,
          "ec50NgPerML": 10, "tintHex": 255, "isArchived": false,
          "forms": [{ "id": "form", "name": "Lozenge", "releaseMinutes": 30, "bioavailability": 0.5,
                      "mgOptions": [1, 2, 4], "defaultMg": 2, "isArchived": false }] },
        { "id": "builtin-b", "name": "Beta", "halfLifeHours": 5, "volumeOfDistributionPerKg": 0.6,
          "ec50NgPerML": 900, "tintHex": 16098851, "isArchived": true,
          "forms": [{ "id": "form", "name": "Tablet", "releaseMinutes": 45, "bioavailability": 1,
                      "mgOptions": [50], "defaultMg": 50, "isArchived": true, "absorption": "swallowed" }] }
      ],
      "doses": [
        { "id": "00000000-0000-4000-8000-000000000001", "time": "2026-01-09T08:00:00Z", "mg": 2,
          "substanceID": "builtin-a", "formID": "form" },
        { "id": "00000000-0000-4000-8000-000000000002", "time": "2026-01-09T09:00:00Z", "mg": 1.5,
          "substanceID": "builtin-a", "formID": "form" },
        { "id": "00000000-0000-4000-8000-000000000003", "time": "2026-01-09T10:00:00Z", "mg": 50,
          "substanceID": "builtin-b", "formID": "form" }
      ] }"#;

    #[sqlx::test]
    async fn an_export_arrives_whole(db: PgPool) {
        run(&db, "https://auth.example", "someone", &serde_json::from_str(EXPORT).unwrap()).await.unwrap();

        let substances: Vec<(String, String, f64, bool, String, f64)> = sqlx::query_as(
            "SELECT s.name, s.color, s.half_life_minutes, s.archived_at IS NOT NULL,
                    c.absorption_model, c.absorption_minutes
               FROM substances s JOIN product_components c ON c.substance_id = s.id ORDER BY s.name",
        )
        .fetch_all(&db)
        .await
        .unwrap();
        assert_eq!(
            substances,
            [
                ("Alpha".into(), "#0000ff".into(), 120.0, false, "zero_order".into(), 30.0),
                ("Beta".into(), "#f5a623".into(), 300.0, true, "first_order".into(), 45.0),
            ]
        );

        let variants: Vec<(String, bool)> = sqlx::query_as(
            "SELECT v.name, v.archived_at IS NOT NULL FROM variants v JOIN products p ON p.id = v.product_id
              WHERE p.name = 'Lozenge' ORDER BY v.sort_order",
        )
        .fetch_all(&db)
        .await
        .unwrap();
        assert_eq!(
            variants,
            [("2 mg".into(), false), ("1 mg".into(), false), ("4 mg".into(), false), ("1.5 mg".into(), true)]
        );

        let doses: Vec<(Uuid, String, String, f64)> = sqlx::query_as(
            "SELECT d.id, p.name, v.name, a.amount_mg
               FROM doses d JOIN products p ON p.id = d.product_id JOIN variants v ON v.id = d.variant_id
               JOIN dose_amounts a ON a.dose_id = d.id ORDER BY d.taken_at",
        )
        .fetch_all(&db)
        .await
        .unwrap();
        assert_eq!(
            doses,
            [
                (Uuid::from_u128(0x4000_8000_0000_0000_0001), "Lozenge".into(), "2 mg".into(), 2.0),
                (Uuid::from_u128(0x4000_8000_0000_0000_0002), "Lozenge".into(), "1.5 mg".into(), 1.5),
                (Uuid::from_u128(0x4000_8000_0000_0000_0003), "Tablet".into(), "50 mg".into(), 50.0),
            ]
        );

        let kg: f64 = sqlx::query_scalar("SELECT kg FROM body_weights").fetch_one(&db).await.unwrap();
        assert_eq!(kg, 70.0);
    }
}
