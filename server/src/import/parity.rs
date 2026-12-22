//! The parity check against NicTak, described in docs/design.md.
//!
//! It reads a real export, so it is ignored by default and takes everything
//! from the environment; none of its input or output belongs in git:
//!
//! ```text
//! HALFLIFE_PARITY_EXPORT=/path/outside/the/repo/export.json \
//! HALFLIFE_PARITY_AT=2026-01-01T12:00:00Z,2026-01-01T12:00:30Z \
//!   cargo test parity -- --ignored --nocapture
//! ```
//!
//! For each time it prints every substance's level, to compare with what
//! NicTak showed at that moment.

use chrono::{DateTime, Duration, Utc};

use super::{Absorption as Uptake, Export};
use crate::model::{Absorption, Dose, Elimination, Model, Substance, Weights};

#[test]
#[ignore = "needs a real export; see the module documentation"]
fn levels_at_the_given_times() {
    let path = std::env::var("HALFLIFE_PARITY_EXPORT").expect("HALFLIFE_PARITY_EXPORT");
    let times = std::env::var("HALFLIFE_PARITY_AT").expect("HALFLIFE_PARITY_AT");
    let export: Export = serde_json::from_reader(std::fs::File::open(path).unwrap()).unwrap();
    // NicTak had one weight, which it applied to every moment.
    let weights = Weights::new(vec![(export.exported_at, export.weight_kg)]);

    for substance in &export.substances {
        let doses: Vec<Dose> = export
            .doses
            .iter()
            .filter(|dose| dose.substance_id == substance.id)
            .map(|dose| {
                let form = substance.forms.iter().find(|form| form.id == dose.form_id).expect("a dose's form");
                Dose {
                    taken_at: dose.time,
                    amount_mg: dose.mg,
                    bioavailability: form.bioavailability,
                    absorption: match form.absorption {
                        Uptake::Dissolved => Absorption::ZeroOrder { duration_minutes: form.release_minutes },
                        Uptake::Swallowed => Absorption::FirstOrder { time_to_peak_minutes: form.release_minutes },
                    },
                }
            })
            .collect();
        let model = Model::new(
            Substance {
                elimination: Elimination::FirstOrder { half_life_minutes: substance.half_life_hours * 60.0 },
                vd_l_per_kg: substance.volume_of_distribution_per_kg,
                ec50_ng_per_ml: substance.ec50_ng_per_ml,
                hill_coefficient: 1.0,
            },
            &doses,
            weights.clone(),
        );

        for at in times.split(',') {
            let at: DateTime<Utc> = at.trim().parse().expect("an RFC 3339 time");
            let level = model.at(at);
            // NicTak's trend: now against six minutes earlier.
            let trend =
                if level.amount_mg > model.at(at - Duration::minutes(6)).amount_mg { "rising" } else { "clearing" };
            println!(
                "{:<12} {at}  {:>10.2} mg  {:>9.1} ng/mL  {:>5.1} %  {trend}",
                substance.name,
                level.amount_mg,
                level.concentration_ng_per_ml.unwrap(),
                level.effect_percent.unwrap(),
            );
        }
    }
}
