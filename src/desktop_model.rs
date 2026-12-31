use crate::sampler::{Adapter, Measurement, Tracker};
use std::{
    collections::VecDeque,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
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
    pub session_id: u64,
    pub app_intervals: Vec<(i64, i64)>,
    pub app_scope: Option<(String, Option<String>)>,
    sample_wall: Option<SystemTime>,
    network: Option<String>,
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
            session_id: 0,
            app_intervals: Vec::new(),
            app_scope: None,
            sample_wall: None,
            network: None,
            tracker: Tracker::new(Duration::from_secs(2)),
        }
    }
    pub fn reset(&mut self) {
        self.session_id = self.session_id.wrapping_add(1);
        self.app_intervals.clear();
        self.app_scope = None;
        self.sample_wall = None;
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
        self.sample_wall = None;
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
        self.sample_wall = None;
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
        let network = row.as_ref().map(Adapter::history_key);
        if network != self.network {
            self.reset();
            self.network = network;
        }
        self.app_scope = row
            .as_ref()
            .map(|row| (row.guid.clone(), row.wifi_ssid.clone()));
        let rows = row.into_iter().collect::<Vec<_>>();
        let value = self.tracker.observe(&rows, now, wall).into_iter().next();
        let previous_wall = self.sample_wall.replace(wall);
        if rows.is_empty() {
            self.sample_wall = None;
        }
        match value {
            Some(Measurement::Delta {
                received,
                sent,
                elapsed,
            }) => {
                if let Some((start, end)) = previous_wall
                    .and_then(|start| {
                        Some((
                            i64::try_from(start.duration_since(UNIX_EPOCH).ok()?.as_millis())
                                .ok()?,
                            i64::try_from(wall.duration_since(UNIX_EPOCH).ok()?.as_millis())
                                .ok()?,
                        ))
                    })
                    .filter(|(start, end)| start < end)
                {
                    if let Some(last) = self.app_intervals.last_mut().filter(|last| last.1 == start)
                    {
                        last.1 = end;
                    } else {
                        self.app_intervals.push((start, end));
                    }
                }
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
    #[test]
    fn app_windows_cover_only_measured_intervals_and_reset_with_the_session() {
        let (t, w) = (Instant::now(), UNIX_EPOCH + Duration::from_secs(1000));
        let dt = Duration::from_secs(2);
        let mut model = Model::new();
        model.observe(vec![adapter(1, 100)], t, w);
        model.observe(vec![adapter(1, 300)], t + dt, w + dt);
        model.observe(vec![adapter(1, 400)], t + dt * 2, w + dt * 2);
        assert_eq!(model.app_intervals, vec![(1_000_000, 1_004_000)]);
        model.pause();
        model.observe(vec![adapter(1, 5000)], t + dt * 3, w + dt * 3);
        model.pause();
        model.observe(vec![adapter(1, 6000)], t + dt * 4, w + dt * 4);
        model.observe(vec![adapter(1, 6100)], t + dt * 5, w + dt * 5);
        assert_eq!(
            model.app_intervals,
            vec![(1_000_000, 1_004_000), (1_008_000, 1_010_000)]
        );
        model.failed("read failure".into());
        model.observe(vec![adapter(1, 8000)], t + dt * 6, w + dt * 6);
        model.observe(vec![adapter(1, 8100)], t + dt * 7, w + dt * 7);
        assert_eq!(model.app_intervals.last(), Some(&(1_012_000, 1_014_000)));
        let previous = model.session_id;
        model.reset();
        assert_ne!(previous, model.session_id);
        assert!(model.app_intervals.is_empty());
        assert!(model.app_scope.is_none());
    }
    #[test]
    fn network_change_during_pause_never_reassigns_old_session_intervals() {
        let (t, w) = (Instant::now(), SystemTime::now());
        let dt = Duration::from_secs(2);
        let mut model = Model::new();
        let mut home = adapter(1, 100);
        home.wifi_ssid = Some("Home".into());
        model.observe(vec![home.clone()], t, w);
        home.received = 200;
        model.observe(vec![home.clone()], t + dt, w + dt);
        model.pause();
        home.wifi_ssid = Some("Work".into());
        model.observe(vec![home.clone()], t + dt * 2, w + dt * 2);
        assert_eq!(model.app_scope, Some(("1".into(), Some("Home".into()))));
        assert!(!model.app_intervals.is_empty());
        model.pause();
        model.observe(vec![home], t + dt * 3, w + dt * 3);
        assert!(model.app_intervals.is_empty());
        assert_eq!(model.app_scope, Some(("1".into(), Some("Work".into()))));
    }
    fn adapter(id: u64, received: u64) -> Adapter {
        Adapter {
            id,
            guid: id.to_string(),
            index: id as u32,
            name: "Wi-Fi".into(),
            wifi_ssid: None,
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
    fn wifi_switch_resets_session_on_the_same_adapter() {
        let (t, w) = (Instant::now(), SystemTime::now());
        let dt = Duration::from_secs(2);
        let mut model = Model::new();
        let mut home = adapter(1, 100);
        home.wifi_ssid = Some("Home".into());
        model.observe(vec![home.clone()], t, w);
        home.received = 300;
        model.observe(vec![home], t + dt, w + dt);
        assert_eq!(model.received, 200);
        let mut work = adapter(1, 5000);
        work.wifi_ssid = Some("Work".into());
        model.observe(vec![work.clone()], t + dt * 2, w + dt * 2);
        assert_eq!(model.received, 0);
        assert!(model.rates.is_none());
        work.received += 50;
        model.observe(vec![work], t + dt * 3, w + dt * 3);
        assert_eq!(model.received, 50);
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
