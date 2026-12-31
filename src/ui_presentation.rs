//! Source-aware display text shared by native GUI rendering paths.
//! This module formats collector values; it does not calculate usage history.

use crate::units::bytes;

fn valid_rate(value: f64) -> bool {
    value.is_finite() && value >= 0.0
}

pub fn rate(value: Option<f64>) -> String {
    match value.filter(|value| valid_rate(*value)) {
        Some(value) => format!("{}/s", bytes(value as u128)),
        None => "—".into(),
    }
}

pub fn chart_scale(points: impl IntoIterator<Item = Option<(f64, f64)>>) -> String {
    let maximum = points
        .into_iter()
        .flatten()
        .filter(|(received, sent)| valid_rate(*received) && valid_rate(*sent))
        .map(|(received, sent)| received.max(sent))
        .reduce(f64::max);
    match maximum {
        Some(value) => format!("Scale: {}/s", bytes(value.ceil() as u128)),
        None => "Waiting for samples".into(),
    }
}

pub fn identity_source(source: &str) -> &'static str {
    match source {
        "OS-display-name" => "Windows name",
        "derived-from-attribution-id" => "Windows ID",
        _ => "Unavailable",
    }
}

/// Routine measurement status is already conveyed by the live readouts and
/// Pause button. Keep exception and recovery messages visible.
pub fn measurement_note(note: &str) -> &str {
    match note {
        "Measured on this adapter · updates every 2 seconds" | "Monitoring paused" => "",
        "Establishing a baseline · the next sample starts measuring" => "Starting measurement…",
        "Resuming with a fresh baseline" => "Resuming…",
        _ => note,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_measurements_remain_distinct_from_missing_or_invalid_samples() {
        assert_eq!(rate(Some(0.0)), "0 B/s");
        assert_eq!(chart_scale([None, Some((0.0, 0.0))]), "Scale: 0 B/s");
        assert_eq!(chart_scale([None, None]), "Waiting for samples");
        for invalid in [f64::NAN, f64::INFINITY, -1.0] {
            assert_eq!(rate(Some(invalid)), rate(None));
            assert_eq!(chart_scale([Some((invalid, 0.0))]), chart_scale([None]));
        }
    }
}
