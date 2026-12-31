use std::{
    collections::HashMap,
    fmt,
    time::{Duration, Instant, SystemTime},
};

#[derive(Clone, Debug)]
pub struct Adapter {
    pub id: u64,
    pub guid: String,
    pub index: u32,
    pub name: String,
    pub wifi_ssid: Option<String>,
    pub description: String,
    pub kind: &'static str,
    pub state: &'static str,
    pub up: bool,
    pub default_route: &'static str,
    pub received: u64,
    pub sent: u64,
}

impl Adapter {
    pub fn history_key(&self) -> String {
        match &self.wifi_ssid {
            Some(ssid) => format!(
                "wifi:{}",
                ssid.as_bytes()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            ),
            None if self.kind == "Wi-Fi" => format!("unknown-wifi:{}", self.guid.to_lowercase()),
            None => self.guid.to_lowercase(),
        }
    }
    #[cfg(feature = "desktop")]
    pub fn history_name(&self) -> String {
        self.wifi_ssid
            .as_ref()
            .map(|ssid| format!("Wi-Fi · {ssid}"))
            .unwrap_or_else(|| {
                if self.kind == "Wi-Fi" {
                    format!("{} · network name unavailable", self.name)
                } else {
                    self.name.clone()
                }
            })
    }
}

#[derive(Debug, PartialEq)]
pub enum Measurement {
    Baseline(&'static str),
    Delta {
        received: u64,
        sent: u64,
        elapsed: Duration,
    },
}

impl fmt::Display for Measurement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Baseline(reason) => write!(f, "delta=unavailable | baseline={reason}"),
            Self::Delta {
                received,
                sent,
                elapsed,
            } => write!(
                f,
                "rx_delta={} | tx_delta={} | interval={:.3}s",
                crate::units::bytes((*received).into()),
                crate::units::bytes((*sent).into()),
                elapsed.as_secs_f64()
            ),
        }
    }
}

struct Previous {
    guid: String,
    network: String,
    index: u32,
    up: bool,
    received: u64,
    sent: u64,
}

pub struct Tracker {
    previous: HashMap<u64, Previous>,
    time: Option<(Instant, SystemTime)>,
    maximum_gap: Duration,
}

impl Tracker {
    pub fn new(interval: Duration) -> Self {
        Self {
            previous: HashMap::new(),
            time: None,
            maximum_gap: interval * 3,
        }
    }

    pub fn clear(&mut self) {
        self.previous.clear();
        self.time = None;
    }

    pub fn observe(
        &mut self,
        rows: &[Adapter],
        now: Instant,
        wall: SystemTime,
    ) -> Vec<Measurement> {
        let continuity = self.time.and_then(|(old, old_wall)| {
            let elapsed = now.checked_duration_since(old)?;
            let wall_elapsed = wall.duration_since(old_wall).ok()?;
            (elapsed > Duration::ZERO
                && elapsed <= self.maximum_gap
                && wall_elapsed <= self.maximum_gap)
                .then_some(elapsed)
        });
        let measurements = rows
            .iter()
            .map(|row| {
                let Some(old) = self.previous.get(&row.id) else {
                    return Measurement::Baseline("new-or-returned-interface");
                };
                if old.guid != row.guid || old.index != row.index {
                    return Measurement::Baseline("identity-changed");
                }
                if old.network != row.history_key() {
                    return Measurement::Baseline("network-changed");
                }
                if !row.up || !old.up {
                    return Measurement::Baseline("interface-not-continuously-up");
                }
                let Some(elapsed) = continuity else {
                    return Measurement::Baseline("sampling-gap-or-clock-change");
                };
                match (
                    row.received.checked_sub(old.received),
                    row.sent.checked_sub(old.sent),
                ) {
                    (Some(received), Some(sent)) => Measurement::Delta {
                        received,
                        sent,
                        elapsed,
                    },
                    _ => Measurement::Baseline("counter-decreased"),
                }
            })
            .collect();
        // Replacing the map drops disappeared interfaces instead of reusing stale counters.
        self.previous = rows
            .iter()
            .map(|row| {
                (
                    row.id,
                    Previous {
                        guid: row.guid.clone(),
                        network: row.history_key(),
                        index: row.index,
                        up: row.up,
                        received: row.received,
                        sent: row.sent,
                    },
                )
            })
            .collect();
        self.time = Some((now, wall));
        measurements
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(received: u64, sent: u64) -> Adapter {
        Adapter {
            id: 1,
            guid: "test-guid".into(),
            index: 7,
            name: "Wi-Fi".into(),
            wifi_ssid: None,
            description: "test".into(),
            kind: "Wi-Fi",
            state: "up",
            up: true,
            default_route: "IPv4",
            received,
            sent,
        }
    }
    fn sample(tracker: &mut Tracker, row: Adapter, t: Instant, w: SystemTime) -> Measurement {
        tracker.observe(&[row], t, w).remove(0)
    }
    #[test]
    fn changing_wifi_on_same_adapter_discards_the_transition_interval() {
        let mut tracker = Tracker::new(Duration::from_secs(2));
        let (t, w) = (Instant::now(), SystemTime::now());
        let dt = Duration::from_secs(2);
        let mut home = row(100, 0);
        home.wifi_ssid = Some("Home".into());
        sample(&mut tracker, home.clone(), t, w);
        let mut work = row(10000, 0);
        work.wifi_ssid = Some("Work".into());
        assert_eq!(
            sample(&mut tracker, work.clone(), t + dt, w + dt),
            Measurement::Baseline("network-changed")
        );
        work.received += 25;
        assert!(matches!(
            sample(&mut tracker, work, t + dt * 2, w + dt * 2),
            Measurement::Delta { received: 25, .. }
        ));
        assert_eq!(
            sample(&mut tracker, home, t + dt * 3, w + dt * 3),
            Measurement::Baseline("network-changed")
        );
    }

    #[test]
    fn measures_transfer_and_handles_counter_reset_without_underflow() {
        let mut tracker = Tracker::new(Duration::from_secs(3));
        let (t, w) = (Instant::now(), SystemTime::now());
        assert!(matches!(
            sample(&mut tracker, row(100, 50), t, w),
            Measurement::Baseline(_)
        ));
        let dt = Duration::from_secs(3);
        assert_eq!(
            sample(&mut tracker, row(1100, 250), t + dt, w + dt),
            Measurement::Delta {
                received: 1000,
                sent: 200,
                elapsed: dt
            }
        );
        assert_eq!(
            sample(&mut tracker, row(1, 2), t + dt * 2, w + dt * 2),
            Measurement::Baseline("counter-decreased")
        );
        assert_eq!(
            sample(&mut tracker, row(11, 7), t + dt * 3, w + dt * 3),
            Measurement::Delta {
                received: 10,
                sent: 5,
                elapsed: dt
            }
        );
    }
    #[test]
    fn disappearance_and_read_failure_discard_old_baselines() {
        let mut tracker = Tracker::new(Duration::from_secs(3));
        let (t, w) = (Instant::now(), SystemTime::now());
        sample(&mut tracker, row(100, 100), t, w);
        tracker.observe(&[], t + Duration::from_secs(3), w + Duration::from_secs(3));
        assert!(matches!(
            sample(
                &mut tracker,
                row(10000, 10000),
                t + Duration::from_secs(6),
                w + Duration::from_secs(6)
            ),
            Measurement::Baseline(_)
        ));
        tracker.clear();
        assert!(matches!(
            sample(
                &mut tracker,
                row(20000, 20000),
                t + Duration::from_secs(9),
                w + Duration::from_secs(9)
            ),
            Measurement::Baseline(_)
        ));
    }
    #[test]
    fn reconnect_does_not_count_traffic_across_down_and_up_samples() {
        let mut tracker = Tracker::new(Duration::from_secs(3));
        let (t, w) = (Instant::now(), SystemTime::now());
        let dt = Duration::from_secs(3);
        sample(&mut tracker, row(100, 100), t, w);
        let mut down = row(500, 500);
        down.up = false;
        assert!(matches!(
            sample(&mut tracker, down, t + dt, w + dt),
            Measurement::Baseline(_)
        ));
        assert!(matches!(
            sample(&mut tracker, row(2000, 2000), t + dt * 2, w + dt * 2),
            Measurement::Baseline(_)
        ));
        assert_eq!(
            sample(&mut tracker, row(2010, 2020), t + dt * 3, w + dt * 3),
            Measurement::Delta {
                received: 10,
                sent: 20,
                elapsed: dt
            }
        );
    }
    #[test]
    fn sleep_clock_reversal_and_adapter_state_changes_reset_baseline() {
        let (t, w) = (Instant::now(), SystemTime::now());
        for (elapsed, wall_delta, up, index, guid) in [
            (60, 60, true, 7, "test-guid"),
            (3, -1, true, 7, "test-guid"),
            (3, 3, false, 7, "test-guid"),
            (3, 3, true, 8, "test-guid"),
            (3, 3, true, 7, "replacement"),
        ] {
            let mut tracker = Tracker::new(Duration::from_secs(3));
            sample(&mut tracker, row(100, 100), t, w);
            let mut changed = row(u64::MAX, u64::MAX);
            changed.up = up;
            changed.index = index;
            changed.guid = guid.into();
            let wall = if wall_delta < 0 {
                w - Duration::from_secs(1)
            } else {
                w + Duration::from_secs(wall_delta as u64)
            };
            assert!(matches!(
                sample(
                    &mut tracker,
                    changed,
                    t + Duration::from_secs(elapsed),
                    wall
                ),
                Measurement::Baseline(_)
            ));
        }
    }
}
