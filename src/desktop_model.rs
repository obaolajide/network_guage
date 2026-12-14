use crate::sampler::{Adapter, Measurement, Tracker};
use std::{
    collections::VecDeque,
    time::{Duration, Instant, SystemTime},
};

pub struct Model {
    pub adapters: Vec<Adapter>,
    pub selected: Option<u64>,
    pub manual: Option<u64>,
    pub paused: bool,
    pub received: u128,
    pub sent: u128,
    pub rates: Option<(f64, f64)>,
    pub history: VecDeque<Option<(f64, f64)>>,
    pub quality: String,
    tracker: Tracker,
}

impl Model {
    pub fn new() -> Self {
        Self {
            adapters: Vec::new(),
            selected: None,
            manual: None,
            paused: false,
            received: 0,
            sent: 0,
            rates: None,
            history: VecDeque::new(),
            quality: "Waiting for the first sample".into(),
            tracker: Tracker::new(Duration::from_secs(2)),
        }
    }
    pub fn reset(&mut self) {
        self.received = 0;
        self.sent = 0;
        self.rates = None;
        self.history.clear();
        self.tracker.clear();
        self.quality = "Starting a new session".into();
    }
    pub fn select(&mut self, id: Option<u64>) {
        self.manual = id;
        self.selected = None;
        self.reset();
    }
    pub fn pause(&mut self) {
        self.paused = !self.paused;
        self.rates = None;
        self.tracker.clear();
        self.quality = if self.paused {
            "Monitoring paused"
        } else {
            "Resuming with a fresh baseline"
        }
        .into();
    }
    pub fn failed(&mut self, error: String) {
        self.rates = None;
        self.tracker.clear();
        self.quality = error;
        self.push(None);
    }
    fn push(&mut self, point: Option<(f64, f64)>) {
        self.history.push_back(point);
        if self.history.len() > 60 {
            self.history.pop_front();
        }
    }
    pub fn observe(&mut self, adapters: Vec<Adapter>, now: Instant, wall: SystemTime) {
        self.adapters = adapters;
        if self.paused {
            return;
        }
        let next = self.manual.or_else(|| {
            self.adapters
                .iter()
                .find(|row| row.up && row.default_route.contains("candidate"))
                .map(|row| row.id)
        });
        if next != self.selected {
            self.reset();
            self.selected = next;
        }
        let row = self
            .adapters
            .iter()
            .find(|row| Some(row.id) == self.selected)
            .cloned();
        let rows = row.into_iter().collect::<Vec<_>>();
        let value = self.tracker.observe(&rows, now, wall).into_iter().next();
        match value {
            Some(Measurement::Delta {
                received,
                sent,
                elapsed,
            }) => {
                self.received += received as u128;
                self.sent += sent as u128;
                let rates = (
                    received as f64 / elapsed.as_secs_f64(),
                    sent as f64 / elapsed.as_secs_f64(),
                );
                self.rates = Some(rates);
                self.push(Some(rates));
                self.quality = "Measured on this adapter · updates every 2 seconds".into();
            }
            Some(Measurement::Baseline(reason)) => {
                self.rates = None;
                self.push(None);
                self.quality = match reason {
                    "interface-not-continuously-up" => {
                        "Adapter disconnected · waiting to reconnect"
                    }
                    "counter-decreased" => "Counter reset · a fresh baseline was established",
                    "sampling-gap-or-clock-change" => {
                        "Sampling gap · a fresh baseline was established"
                    }
                    _ => "Establishing a baseline · the next sample starts measuring",
                }
                .into();
            }
            None => {
                self.rates = None;
                self.push(None);
                self.quality = if self.manual.is_some() {
                    "Selected adapter unavailable · no substitute selected"
                } else {
                    "No active default-route adapter · waiting for a connection"
                }
                .into();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn adapter(id: u64, received: u64) -> Adapter {
        Adapter {
            id,
            guid: id.to_string(),
            index: id as u32,
            name: "Wi-Fi".into(),
            description: "Test".into(),
            kind: "Wi-Fi",
            state: "up",
            up: true,
            default_route: "IPv4 candidate",
            received,
            sent: 0,
        }
    }
    #[test]
    fn switching_adapters_never_combines_session_counters() {
        let (t, w) = (Instant::now(), SystemTime::now());
        let dt = Duration::from_secs(2);
        let mut model = Model::new();
        model.observe(vec![adapter(1, 100)], t, w);
        model.observe(vec![adapter(1, 300)], t + dt, w + dt);
        assert_eq!(model.received, 200);
        model.observe(vec![adapter(2, 90000)], t + dt * 2, w + dt * 2);
        assert_eq!(model.received, 0);
        assert!(model.rates.is_none());
    }
    #[test]
    fn pause_and_missing_manual_selection_do_not_fabricate_traffic() {
        let (t, w) = (Instant::now(), SystemTime::now());
        let dt = Duration::from_secs(2);
        let mut model = Model::new();
        model.observe(vec![adapter(1, 100)], t, w);
        model.pause();
        model.observe(vec![adapter(1, 10000)], t + dt, w + dt);
        model.pause();
        model.observe(vec![adapter(1, 20000)], t + dt * 2, w + dt * 2);
        assert_eq!(model.received, 0);
        model.select(Some(99));
        model.observe(vec![adapter(1, 30000)], t + dt * 3, w + dt * 3);
        assert_eq!(model.selected, Some(99));
        assert!(model.rates.is_none());
        assert!(model.quality.contains("unavailable"));
    }
}
