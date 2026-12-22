//! Logs and metrics.
//!
//! The app's job is to expose its state. Deciding what is worth an alert, and
//! delivering it, belongs to whatever scrapes /metrics. None of the metrics
//! here carries user data: no substance names, amounts or dose times.

use anyhow::Result;
use metrics::{counter, describe_counter, describe_gauge, describe_histogram, gauge};
use metrics_exporter_prometheus::{Matcher, PrometheusBuilder, PrometheusHandle};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::{EnvFilter, Layer, layer::Context, prelude::*};

pub const HTTP_REQUESTS: &str = "http_requests_total";
pub const HTTP_DURATION: &str = "http_request_duration_seconds";
pub const ERRORS: &str = "errors_total";
pub const DB_ERRORS: &str = "db_errors_total";
pub const DB_CONNECTIONS: &str = "db_pool_connections";
pub const DOSE_SYNC_DELAY: &str = "dose_sync_delay_seconds";

/// Installs the metrics recorder, then JSON logging to stdout.
///
/// The recorder goes first so that an error logged during startup is already
/// counted.
pub fn init() -> Result<PrometheusHandle> {
    let handle = PrometheusBuilder::new()
        .set_buckets_for_metric(
            Matcher::Full(HTTP_DURATION.to_owned()),
            &[0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0],
        )?
        // From a dose logged online (well under a second) to one that sat in
        // the offline queue for days.
        .set_buckets_for_metric(
            Matcher::Full(DOSE_SYNC_DELAY.to_owned()),
            &[1.0, 10.0, 60.0, 600.0, 3600.0, 6.0 * 3600.0, 86400.0, 7.0 * 86400.0],
        )?
        .install_recorder()?;

    describe_counter!(HTTP_REQUESTS, "HTTP requests handled, by method, route and status.");
    describe_histogram!(HTTP_DURATION, "HTTP request latency, by method and route.");
    describe_counter!(ERRORS, "Events logged at ERROR level. Any increase is worth looking at.");
    describe_counter!(DB_ERRORS, "Database operations that failed.");
    describe_gauge!(DB_CONNECTIONS, "Database pool connections, by state.");
    describe_histogram!(
        DOSE_SYNC_DELAY,
        "Time from a dose being taken to the server receiving it. Long tails mean the offline queue is slow to drain."
    );
    describe_gauge!("build_info", "Always 1; the labels carry the build's version.");
    gauge!("build_info", "version" => env!("CARGO_PKG_VERSION")).set(1.0);
    // Registered at zero so the series exists before the first error, and a
    // rate() over it is never "no data".
    counter!(ERRORS).absolute(0);
    counter!(DB_ERRORS).absolute(0);

    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().json().flatten_event(true))
        .with(ErrorCounter)
        .init();

    Ok(handle)
}

/// Counts every ERROR event, so "something went wrong" becomes one metric to
/// alert on, with no log shipping needed.
pub struct ErrorCounter;

impl<S: Subscriber> Layer<S> for ErrorCounter {
    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        if *event.metadata().level() == Level::ERROR {
            counter!(ERRORS).increment(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use metrics_exporter_prometheus::PrometheusBuilder;

    use super::*;

    #[test]
    fn error_events_are_counted_and_others_are_not() {
        let recorder = PrometheusBuilder::new().build_recorder();
        let handle = recorder.handle();
        let subscriber = tracing_subscriber::registry().with(ErrorCounter);

        metrics::with_local_recorder(&recorder, || {
            tracing::subscriber::with_default(subscriber, || {
                tracing::warn!("not counted");
                tracing::error!("counted");
                tracing::error!("counted");
            });
        });

        assert!(handle.render().contains("errors_total 2"), "{}", handle.render());
    }
}
