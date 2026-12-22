//! The pharmacokinetic model: from a log of doses to the amount in the body,
//! its concentration and its effect, at any moment.
//!
//! Pure, with no database access, so it can be tested in isolation. The
//! equations and the reasons behind them are in docs/design.md.
//!
//! Inside this module time is in minutes, mass in milligrams and rates are
//! per minute.

use std::{collections::HashMap, f64::consts::LN_2};

use chrono::{DateTime, Utc};

/// Doses are ignored once this many half-lives have passed since they were
/// fully absorbed. Seven sounds like plenty, but many negligible tails still
/// add up to something visible at the overnight trough.
const CUTOFF_HALF_LIVES: f64 = 20.0;

/// How a substance clears.
#[derive(Clone, Copy, Debug)]
pub enum Elimination {
    /// A constant fraction per unit of time.
    FirstOrder { half_life_minutes: f64 },
}

/// How a substance gets in.
#[derive(Clone, Copy, Debug)]
pub enum Absorption {
    /// At a constant rate for a duration.
    ZeroOrder { duration_minutes: f64 },
    /// At a tapering rate, with the amount in the body peaking at this time.
    FirstOrder { time_to_peak_minutes: f64 },
}

#[derive(Clone, Copy, Debug)]
pub struct Substance {
    pub elimination: Elimination,
    pub vd_l_per_kg: f64,
    pub ec50_ng_per_ml: f64,
    pub hill_coefficient: f64,
}

/// One dose's worth of one substance.
#[derive(Clone, Copy, Debug)]
pub struct Dose {
    pub taken_at: DateTime<Utc>,
    pub amount_mg: f64,
    pub bioavailability: f64,
    pub absorption: Absorption,
}

/// The state of one substance at one moment.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Level {
    pub amount_mg: f64,
    /// Absent when no body weight is known, as is the effect.
    pub concentration_ng_per_ml: Option<f64>,
    pub effect_percent: Option<f64>,
}

/// Dated body weights.
#[derive(Clone, Debug)]
pub struct Weights(Vec<(DateTime<Utc>, f64)>);

impl Weights {
    pub fn new(mut measurements: Vec<(DateTime<Utc>, f64)>) -> Self {
        measurements.sort_by_key(|(at, _)| *at);
        Self(measurements)
    }

    /// Interpolated between the measurements either side, and held flat
    /// before the first and after the last. None if there are none at all.
    pub fn at(&self, t: DateTime<Utc>) -> Option<f64> {
        let next = self.0.partition_point(|(at, _)| *at <= t);
        let before = next.checked_sub(1).map(|i| self.0[i]);
        match (before, self.0.get(next).copied()) {
            (Some((t0, kg0)), Some((t1, kg1))) => {
                Some(kg0 + (kg1 - kg0) * minutes_between(t0, t) / minutes_between(t0, t1))
            }
            (Some((_, kg)), None) | (None, Some((_, kg))) => Some(kg),
            (None, None) => None,
        }
    }
}

/// One substance, ready to be asked for its level at any number of moments.
pub struct Model {
    substance: Substance,
    /// The elimination rate, kₑ.
    ke: f64,
    /// Oldest first.
    doses: Vec<PreparedDose>,
    cutoff_minutes: f64,
    weights: Weights,
}

struct PreparedDose {
    taken_at: DateTime<Utc>,
    /// The amount that reaches the body: dose × bioavailability.
    absorbed_mg: f64,
    uptake: Uptake,
}

/// `Absorption` with its rate worked out, so sampling a chart doesn't solve
/// for kₐ again at every point.
#[derive(Clone, Copy)]
enum Uptake {
    Constant { duration: f64 },
    Tapering { ka: f64 },
}

impl Model {
    pub fn new(substance: Substance, doses: &[Dose], weights: Weights) -> Self {
        let Elimination::FirstOrder { half_life_minutes } = substance.elimination;
        let ke = LN_2 / half_life_minutes;

        // Nearly every dose shares one of a handful of absorption times.
        let mut solved: HashMap<u64, f64> = HashMap::new();
        let mut longest_absorption: f64 = 0.0;
        let mut prepared: Vec<_> = doses
            .iter()
            .map(|dose| {
                let (minutes, uptake) = match dose.absorption {
                    Absorption::ZeroOrder { duration_minutes } => {
                        (duration_minutes, Uptake::Constant { duration: duration_minutes })
                    }
                    Absorption::FirstOrder { time_to_peak_minutes: tmax } => {
                        let ka = *solved.entry(tmax.to_bits()).or_insert_with(|| absorption_rate(ke, tmax));
                        (tmax, Uptake::Tapering { ka })
                    }
                };
                longest_absorption = longest_absorption.max(minutes);
                PreparedDose { taken_at: dose.taken_at, absorbed_mg: dose.amount_mg * dose.bioavailability, uptake }
            })
            .collect();
        prepared.sort_by_key(|dose| dose.taken_at);

        Self {
            substance,
            ke,
            doses: prepared,
            cutoff_minutes: longest_absorption + CUTOFF_HALF_LIVES * half_life_minutes,
            weights,
        }
    }

    pub fn at(&self, t: DateTime<Utc>) -> Level {
        let amount_mg = self.amount_at(t);
        let concentration = self.weights.at(t).map(|kg| 1000.0 * amount_mg / (self.substance.vd_l_per_kg * kg));
        Level {
            amount_mg,
            concentration_ng_per_ml: concentration,
            effect_percent: concentration.map(|c| self.substance.effect(c)),
        }
    }

    fn amount_at(&self, t: DateTime<Utc>) -> f64 {
        let taken = self.doses.partition_point(|dose| dose.taken_at <= t);
        self.doses[..taken]
            .iter()
            .rev()
            .map(|dose| (dose, minutes_between(dose.taken_at, t)))
            .take_while(|(_, elapsed)| *elapsed <= self.cutoff_minutes)
            .map(|(dose, elapsed)| dose.amount_after(elapsed, self.ke))
            .sum()
    }
}

impl PreparedDose {
    /// What is left in the body this long after the dose. `exp_m1` keeps the
    /// differences of nearly equal exponentials accurate.
    fn amount_after(&self, elapsed: f64, ke: f64) -> f64 {
        match self.uptake {
            Uptake::Constant { duration } => {
                let rate = self.absorbed_mg / duration;
                let entering = elapsed.min(duration);
                let at_end_of_entry = rate / ke * -(-ke * entering).exp_m1();
                at_end_of_entry * (-ke * (elapsed - entering)).exp()
            }
            Uptake::Tapering { ka } => {
                let gap = ka - ke;
                self.absorbed_mg * ka / gap * (-ke * elapsed).exp() * -(-gap * elapsed).exp_m1()
            }
        }
    }
}

impl Substance {
    /// The Hill equation, as a percentage of the maximal effect.
    fn effect(&self, concentration: f64) -> f64 {
        if concentration <= 0.0 {
            return 0.0;
        }
        100.0 / (1.0 + (self.ec50_ng_per_ml / concentration).powf(self.hill_coefficient))
    }
}

/// The absorption rate kₐ that puts the peak at `tmax`: the solution of
/// tmax = ln(kₐ/kₑ) / (kₐ − kₑ), which has no closed-form inverse.
///
/// The right-hand side falls from 1/kₑ towards zero as kₐ grows from kₑ, so
/// there is exactly one solution for any peak earlier than 1/kₑ, and none
/// after. Later peaks are treated as just before it.
fn absorption_rate(ke: f64, tmax: f64) -> f64 {
    let tmax = tmax.min(0.999 / ke);
    let peak = |ka: f64| (ka / ke).ln() / (ka - ke);

    let mut low = ke * 1.0001;
    let mut high = ke * 10_000.0;
    // Slow substances taken up quickly can need a ratio beyond that.
    while peak(high) > tmax {
        high *= 10.0;
    }
    for _ in 0..100 {
        let mid = (low + high) / 2.0;
        if peak(mid) > tmax { low = mid } else { high = mid }
    }
    (low + high) / 2.0
}

fn minutes_between(from: DateTime<Utc>, to: DateTime<Utc>) -> f64 {
    (to - from).num_milliseconds() as f64 / 60_000.0
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};

    use super::*;

    const HALF_LIFE: f64 = 120.0;
    const KE: f64 = LN_2 / HALF_LIFE;

    fn at(minutes: f64) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 1, 1, 0, 0, 0).unwrap() + Duration::milliseconds((minutes * 60_000.0) as i64)
    }

    fn substance() -> Substance {
        Substance {
            elimination: Elimination::FirstOrder { half_life_minutes: HALF_LIFE },
            vd_l_per_kg: 2.5,
            ec50_ng_per_ml: 10.0,
            hill_coefficient: 1.0,
        }
    }

    fn dose(minutes: f64, amount_mg: f64, absorption: Absorption) -> Dose {
        Dose { taken_at: at(minutes), amount_mg, bioavailability: 1.0, absorption }
    }

    fn model(doses: &[Dose]) -> Model {
        Model::new(substance(), doses, Weights::new(vec![(at(0.0), 70.0)]))
    }

    #[track_caller]
    fn assert_close(actual: f64, expected: f64) {
        assert!((actual - expected).abs() <= 1e-6 * expected.abs().max(1e-6), "{actual} is not {expected}");
    }

    const ZERO: Absorption = Absorption::ZeroOrder { duration_minutes: 30.0 };
    const FIRST: Absorption = Absorption::FirstOrder { time_to_peak_minutes: 45.0 };

    #[test]
    fn a_long_infusion_approaches_the_steady_state() {
        let day = Absorption::ZeroOrder { duration_minutes: 1440.0 };
        let level = model(&[dose(0.0, 21.0, day)]).at(at(1440.0));
        // R / (ke · Vd · weight), short of it by the 12 half-lives elapsed.
        let steady = 1000.0 * (21.0 / 1440.0) / (KE * 2.5 * 70.0);
        assert_close(level.concentration_ng_per_ml.unwrap(), steady * (1.0 - 0.5_f64.powi(12)));
    }

    #[test]
    fn a_zero_order_dose_halves_every_half_life_once_absorbed() {
        let model = model(&[dose(0.0, 2.0, ZERO)]);
        let end = model.at(at(30.0)).amount_mg;
        assert_close(end, 2.0 / 30.0 / KE * (1.0 - (-KE * 30.0).exp()));
        assert_close(model.at(at(30.0 + HALF_LIFE)).amount_mg, end / 2.0);
    }

    #[test]
    fn a_near_instant_dose_is_simple_decay() {
        let quick = Absorption::ZeroOrder { duration_minutes: 1e-6 };
        assert_close(model(&[dose(0.0, 8.0, quick)]).at(at(3.0 * HALF_LIFE)).amount_mg, 1.0);
    }

    #[test]
    fn a_first_order_dose_peaks_when_it_should() {
        for tmax in [5.0, 45.0, 170.0] {
            let absorption = Absorption::FirstOrder { time_to_peak_minutes: tmax };
            let model = model(&[dose(0.0, 100.0, absorption)]);
            let peak = model.at(at(tmax)).amount_mg;
            // At the peak, uptake balances clearance, which fixes its height.
            assert_close(peak, 100.0 * (-KE * tmax).exp());
            assert!(peak > model.at(at(tmax - 1.0)).amount_mg);
            assert!(peak > model.at(at(tmax + 1.0)).amount_mg);
        }
    }

    #[test]
    fn everything_absorbed_is_eventually_cleared() {
        // The area under the curve is F · A / ke, however the dose got in.
        for absorption in [ZERO, FIRST] {
            let model = model(&[Dose { bioavailability: 0.5, ..dose(0.0, 10.0, absorption) }]);
            let area: f64 = (0..4000).map(|m| model.at(at(m as f64 + 0.5)).amount_mg).sum();
            let expected = 0.5 * 10.0 / KE;
            assert!((area / expected - 1.0).abs() < 1e-4, "{area} is not {expected}");
        }
    }

    #[test]
    fn the_absorption_rate_solves_its_equation() {
        // The last needs a ratio far beyond the initial bracket.
        for (ke, tmax) in [(KE, 45.0), (KE, 1.0), (1e-6, 5.0)] {
            let ka = absorption_rate(ke, tmax);
            assert_close((ka / ke).ln() / (ka - ke), tmax);
        }
    }

    #[test]
    fn a_peak_later_than_possible_is_clamped() {
        let level = |tmax| {
            let absorption = Absorption::FirstOrder { time_to_peak_minutes: tmax };
            model(&[dose(0.0, 10.0, absorption)]).at(at(200.0)).amount_mg
        };
        assert!(level(1e6).is_finite());
        assert_close(level(1e6), level(0.999 / KE));
    }

    #[test]
    fn doses_add_up_in_any_order_and_future_ones_do_not_count() {
        let (a, b, later) = (dose(0.0, 2.0, ZERO), dose(60.0, 5.0, FIRST), dose(500.0, 9.0, ZERO));
        let amount = |doses: &[Dose]| model(doses).at(at(100.0)).amount_mg;
        assert_close(amount(&[later, b, a]), amount(&[a]) + amount(&[b]));
    }

    #[test]
    fn a_dose_counts_until_twenty_half_lives_after_absorption() {
        let model = model(&[dose(0.0, 2.0, ZERO)]);
        let cutoff = 30.0 + 20.0 * HALF_LIFE;
        assert!(model.at(at(cutoff)).amount_mg > 0.0);
        assert_eq!(model.at(at(cutoff + 1.0)).amount_mg, 0.0);
    }

    #[test]
    fn effect_is_half_at_the_ec50_and_steeper_with_a_higher_hill_coefficient() {
        let steep = Substance { hill_coefficient: 3.0, ..substance() };
        assert_close(substance().effect(10.0), 50.0);
        assert_close(steep.effect(10.0), 50.0);
        assert_close(substance().effect(20.0), 100.0 * 2.0 / 3.0);
        assert_close(steep.effect(20.0), 100.0 * 8.0 / 9.0);
        assert_eq!(substance().effect(0.0), 0.0);
    }

    #[test]
    fn weight_is_interpolated_between_measurements_and_flat_outside_them() {
        let weights = Weights::new(vec![(at(100.0), 80.0), (at(0.0), 70.0)]);
        let expected = [(-50.0, 70.0), (0.0, 70.0), (25.0, 72.5), (100.0, 80.0), (900.0, 80.0)];
        for (minutes, kg) in expected {
            assert_close(weights.at(at(minutes)).unwrap(), kg);
        }
    }

    #[test]
    fn without_a_weight_only_the_amount_is_known() {
        let level = Model::new(substance(), &[dose(0.0, 2.0, ZERO)], Weights::new(vec![])).at(at(30.0));
        assert!(level.amount_mg > 0.0);
        assert_eq!((level.concentration_ng_per_ml, level.effect_percent), (None, None));
    }
}
