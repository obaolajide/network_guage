//! Exact local measurements and independent OS report snapshots. Overlapping
//! attribution windows are never added together.
use crate::{
    attribution::Record,
    attribution_windows::Report,
    sampler::{Adapter, Measurement},
};
use rusqlite::{Connection, OptionalExtension, params};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub const RETENTION_MS: i64 = 7 * 24 * 3600 * 1000;
// The collector and attribution worker may open the database at the same time.
static SCHEMA_LOCK: Mutex<()> = Mutex::new(());
pub const PERIODS: [(u32, &str); 4] = [
    (0, "This session"),
    (1, "Last hour"),
    (24, "Last 24 hours"),
    (168, "Last 7 days"),
];

pub fn data_path() -> io::Result<PathBuf> {
    if let Some(root) = std::env::var_os("DATATRACE_DATA_DIR") {
        return Ok(PathBuf::from(root).join("history.sqlite3"));
    }
    std::env::var_os("LOCALAPPDATA")
        .map(|root| PathBuf::from(root).join("DataTrace/history.sqlite3"))
        .ok_or_else(|| io::Error::other("Windows local application data directory unavailable"))
}
pub fn writer_lock(path: &Path) -> io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).share_mode(0)
        .open(path.with_extension("lock"))
        .map_err(|error|io::Error::other(format!("Cannot lock local history. Close any other DataTrace history window, or check the data folder: {error}")))
}
pub fn millis(time: SystemTime) -> io::Result<i64> {
    i64::try_from(
        time.duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_millis(),
    )
    .map_err(io::Error::other)
}
fn db_error(error: rusqlite::Error) -> io::Error {
    io::Error::other(error)
}
fn number(value: u64) -> io::Result<i64> {
    i64::try_from(value).map_err(io::Error::other)
}
fn unsigned(value: String) -> io::Result<u64> {
    value.parse().map_err(io::Error::other)
}

#[derive(Default, Clone, Debug)]
pub struct Summary {
    pub hours: u32,
    pub adapter_name: String,
    pub adapter_guid: String,
    pub received: u128,
    pub sent: u128,
    pub intervals: usize,
    pub first_utc_ms: Option<i64>,
    pub last_utc_ms: Option<i64>,
}

pub struct Store {
    connection: Connection,
}
impl Store {
    pub fn open(path: &Path) -> io::Result<Self> {
        let _schema_guard = SCHEMA_LOCK
            .lock()
            .map_err(|_| io::Error::other("History initialization lock failed"))?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let connection = Connection::open(path).map_err(db_error)?;
        connection
            .busy_timeout(Duration::from_secs(2))
            .map_err(db_error)?;
        let version: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .map_err(db_error)?;
        if version > 2 {
            return Err(io::Error::other(
                "History database was created by a newer DataTrace version",
            ));
        }
        if version == 2 {
            connection
                .execute_batch("PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;")
                .map_err(db_error)?;
            return Ok(Self { connection });
        }
        connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON;
            BEGIN;
            CREATE TABLE IF NOT EXISTS adapter_samples (
              id INTEGER PRIMARY KEY, timestamp_ms INTEGER NOT NULL, guid TEXT NOT NULL,
              luid TEXT NOT NULL, name TEXT NOT NULL, received_total TEXT NOT NULL, sent_total TEXT NOT NULL,
              quality TEXT NOT NULL, source TEXT NOT NULL DEFAULT 'GetIfTable2');
            CREATE INDEX IF NOT EXISTS sample_time ON adapter_samples(timestamp_ms);
            CREATE TABLE IF NOT EXISTS usage_intervals (
              id INTEGER PRIMARY KEY, start_ms INTEGER NOT NULL, end_ms INTEGER NOT NULL,
              guid TEXT NOT NULL, name TEXT NOT NULL, received INTEGER NOT NULL CHECK(received>=0),
              sent INTEGER NOT NULL CHECK(sent>=0), source TEXT NOT NULL DEFAULT 'GetIfTable2',
              quality TEXT NOT NULL DEFAULT 'interface-measured', CHECK(end_ms>start_ms));
            CREATE INDEX IF NOT EXISTS interval_adapter_time ON usage_intervals(guid,end_ms);
            CREATE TABLE IF NOT EXISTS app_reports (
              id INTEGER PRIMARY KEY, collected_ms INTEGER NOT NULL, hours INTEGER NOT NULL,
              profile TEXT NOT NULL, guid TEXT NOT NULL, start_utc TEXT NOT NULL, end_utc TEXT NOT NULL,
              aggregate_rx TEXT, aggregate_tx TEXT, aggregate_error TEXT,
              source TEXT NOT NULL DEFAULT 'ConnectionProfile.GetAttributedNetworkUsageAsync',
              quality TEXT NOT NULL DEFAULT 'OS-attributed; potentially delayed and partial');
            CREATE TABLE IF NOT EXISTS app_records (
              report_id INTEGER NOT NULL REFERENCES app_reports(id) ON DELETE CASCADE,
              app_id TEXT NOT NULL, os_name TEXT NOT NULL, received TEXT NOT NULL, sent TEXT NOT NULL);
            CREATE INDEX IF NOT EXISTS app_record_report ON app_records(report_id);
            COMMIT;").map_err(db_error)?;
        if version < 2 {
            connection.execute_batch("BEGIN;
                ALTER TABLE adapter_samples ADD COLUMN network_key TEXT NOT NULL DEFAULT '';
                ALTER TABLE adapter_samples ADD COLUMN network_name TEXT NOT NULL DEFAULT '';
                ALTER TABLE usage_intervals ADD COLUMN network_key TEXT NOT NULL DEFAULT '';
                ALTER TABLE usage_intervals ADD COLUMN network_name TEXT NOT NULL DEFAULT '';
                UPDATE adapter_samples SET network_key=guid, network_name=name || ' · older history (network unknown)';
                UPDATE usage_intervals SET network_key=guid, network_name=name || ' · older history (network unknown)';
                CREATE INDEX interval_network_time ON usage_intervals(network_key,end_ms);
                PRAGMA user_version=2; COMMIT;").map_err(db_error)?;
        }
        Ok(Self { connection })
    }

    pub fn record(
        &mut self,
        rows: &[Adapter],
        values: &[Measurement],
        start: Option<i64>,
        end: i64,
    ) -> io::Result<()> {
        if rows.len() != values.len() {
            return Err(io::Error::other("Measurement count mismatch"));
        }
        let tx = self.connection.transaction().map_err(db_error)?;
        for (row, value) in rows.iter().zip(values) {
            let quality = match value {
                Measurement::Baseline(reason) => *reason,
                _ => "interface-measured",
            };
            tx.execute("INSERT INTO adapter_samples(timestamp_ms,guid,luid,name,received_total,sent_total,quality,network_key,network_name) VALUES(?,?,?,?,?,?,?,?,?)",
                params![end, row.guid.to_lowercase(), row.id.to_string(), row.name, row.received.to_string(), row.sent.to_string(), quality,row.history_key(),row.history_name()]).map_err(db_error)?;
            if let Measurement::Delta { received, sent, .. } = value {
                let start = start
                    .filter(|start| *start < end)
                    .ok_or_else(|| io::Error::other("Invalid interval boundaries"))?;
                tx.execute("INSERT INTO usage_intervals(start_ms,end_ms,guid,name,received,sent,network_key,network_name) VALUES(?,?,?,?,?,?,?,?)",
                    params![start,end,row.guid.to_lowercase(),row.name,number(*received)?,number(*sent)?,row.history_key(),row.history_name()]).map_err(db_error)?;
            }
        }
        tx.commit().map_err(db_error)
    }

    pub fn latest_adapter(&self) -> io::Result<Option<(String, String)>> {
        self.connection
            .query_row(
                "SELECT network_key,network_name FROM adapter_samples ORDER BY timestamp_ms DESC,id DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(db_error)
    }

    pub fn networks(&self) -> io::Result<Vec<(String, String)>> {
        let mut stmt = self.connection.prepare("SELECT network_key,network_name FROM adapter_samples GROUP BY network_key ORDER BY MAX(timestamp_ms) DESC,network_key").map_err(db_error)?;
        let rows = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .map_err(db_error)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(db_error)
    }

    pub fn summary(&self, guid: &str, name: &str, hours: u32, now: i64) -> io::Result<Summary> {
        let cutoff = now - i64::from(hours) * 3600 * 1000;
        let mut summary = Summary {
            hours,
            adapter_name: name.into(),
            adapter_guid: guid.to_lowercase(),
            ..Summary::default()
        };
        // Sum integers in Rust to retain u128 totals rather than SQLite floating-point sums.
        let mut stmt = self.connection.prepare("SELECT start_ms,end_ms,received,sent FROM usage_intervals WHERE network_key=? AND start_ms>=? AND end_ms<=? ORDER BY end_ms").map_err(db_error)?;
        let rows = stmt
            .query_map(params![guid.to_lowercase(), cutoff, now], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
            .map_err(db_error)?;
        for row in rows {
            let (start, end, rx, tx) = row.map_err(db_error)?;
            summary.first_utc_ms = Some(summary.first_utc_ms.map_or(start, |old| old.min(start)));
            summary.last_utc_ms = Some(summary.last_utc_ms.map_or(end, |old| old.max(end)));
            summary.received += rx as u128;
            summary.sent += tx as u128;
            summary.intervals += 1;
        }
        Ok(summary)
    }

    pub fn save_report(&mut self, hours: u32, report: &Report, now: i64) -> io::Result<()> {
        let tx = self.connection.transaction().map_err(db_error)?;
        let (rx, sent, error) = match &report.aggregate {
            Ok((rx, sent)) => (Some(rx.to_string()), Some(sent.to_string()), None),
            Err(error) => (None, None, Some(error.to_string())),
        };
        tx.execute("INSERT INTO app_reports(collected_ms,hours,profile,guid,start_utc,end_utc,aggregate_rx,aggregate_tx,aggregate_error) VALUES(?,?,?,?,?,?,?,?,?)",
            params![now,hours,report.profile_name,report.adapter_guid,report.start_utc,report.end_utc,rx,sent,error]).map_err(db_error)?;
        let id = tx.last_insert_rowid();
        for row in &report.records {
            tx.execute(
                "INSERT INTO app_records(report_id,app_id,os_name,received,sent) VALUES(?,?,?,?,?)",
                params![
                    id,
                    row.id,
                    row.os_name,
                    row.received.to_string(),
                    row.sent.to_string()
                ],
            )
            .map_err(db_error)?;
        }
        tx.commit().map_err(db_error)
    }

    pub fn cached_report(&self, hours: u32, now: i64) -> io::Result<Option<Report>> {
        let raw = self.connection.query_row("SELECT id,profile,guid,start_utc,end_utc,aggregate_rx,aggregate_tx,aggregate_error FROM app_reports WHERE hours=? AND collected_ms>=? ORDER BY collected_ms DESC,id DESC LIMIT 1",
            params![hours,now-RETENTION_MS], |row| Ok((row.get::<_,i64>(0)?,row.get::<_,String>(1)?,row.get::<_,String>(2)?,row.get::<_,String>(3)?,row.get::<_,String>(4)?,row.get::<_,Option<String>>(5)?,row.get::<_,Option<String>>(6)?,row.get::<_,Option<String>>(7)?))).optional().map_err(db_error)?;
        let Some((id, profile_name, adapter_guid, start_utc, end_utc, rx, tx, error)) = raw else {
            return Ok(None);
        };
        let aggregate = match (rx, tx) {
            (Some(rx), Some(tx)) => Ok((
                rx.parse::<u128>().map_err(io::Error::other)?,
                tx.parse::<u128>().map_err(io::Error::other)?,
            )),
            _ => Err(io::Error::other(
                error.unwrap_or_else(|| "OS aggregate unavailable".into()),
            )),
        };
        let mut stmt = self.connection.prepare("SELECT app_id,os_name,received,sent FROM app_records WHERE report_id=? ORDER BY rowid").map_err(db_error)?;
        let rows = stmt
            .query_map([id], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                ))
            })
            .map_err(db_error)?;
        let mut records = Vec::new();
        for row in rows {
            let (id, os_name, rx, tx) = row.map_err(db_error)?;
            records.push(Record {
                id,
                os_name,
                received: unsigned(rx)?,
                sent: unsigned(tx)?,
            });
        }
        Ok(Some(Report {
            profile_name,
            adapter_guid,
            start_utc,
            end_utc,
            records,
            aggregate,
        }))
    }

    pub fn prune(&mut self, now: i64) -> io::Result<()> {
        let cutoff = now - RETENTION_MS;
        let tx = self.connection.transaction().map_err(db_error)?;
        tx.execute("DELETE FROM usage_intervals WHERE end_ms<?", [cutoff])
            .map_err(db_error)?;
        tx.execute("DELETE FROM adapter_samples WHERE timestamp_ms<?", [cutoff])
            .map_err(db_error)?;
        tx.execute("DELETE FROM app_reports WHERE collected_ms<?", [cutoff])
            .map_err(db_error)?;
        tx.commit().map_err(db_error)
    }
    pub fn clear(&mut self) -> io::Result<()> {
        let tx = self.connection.transaction().map_err(db_error)?;
        tx.execute("DELETE FROM app_reports", [])
            .map_err(db_error)?;
        tx.execute("DELETE FROM usage_intervals", [])
            .map_err(db_error)?;
        tx.execute("DELETE FROM adapter_samples", [])
            .map_err(db_error)?;
        tx.commit().map_err(db_error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_writer_per_database_and_failed_batches_are_atomic() {
        let (mut db, path) = database();
        let lock = writer_lock(&path).unwrap();
        assert!(writer_lock(&path).is_err());
        drop(lock);
        assert!(writer_lock(&path).is_ok());
        let values = [
            Measurement::Baseline("new"),
            Measurement::Delta {
                received: u64::MAX,
                sent: 0,
                elapsed: Duration::from_secs(2),
            },
        ];
        assert!(
            db.record(&[row("a"), row("b")], &values, Some(1000), 3000)
                .is_err()
        );
        let count: i64 = db
            .connection
            .query_row("SELECT count(*) FROM adapter_samples", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
        drop(db);
        let _ = std::fs::remove_file(path.with_extension("lock"));
        let _ = std::fs::remove_file(path);
    }
    fn row(guid: &str) -> Adapter {
        Adapter {
            id: 1,
            guid: guid.into(),
            index: 1,
            name: "Wi-Fi".into(),
            wifi_ssid: None,
            description: String::new(),
            kind: "Wi-Fi",
            state: "up",
            up: true,
            default_route: "IPv4 candidate",
            received: u64::MAX,
            sent: 10,
        }
    }
    fn database() -> (Store, PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "datatrace-history-{}-{}.sqlite3",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        (Store::open(&path).unwrap(), path)
    }
    #[test]
    fn restart_preserves_exact_samples_and_filters_adapter_and_time_window() {
        let (mut db, path) = database();
        db.record(&[row("a")], &[Measurement::Baseline("new")], None, 1000)
            .unwrap();
        let delta = || Measurement::Delta {
            received: 42,
            sent: 8,
            elapsed: Duration::from_secs(2),
        };
        db.record(&[row("a"), row("b")], &[delta(), delta()], Some(1000), 3000)
            .unwrap();
        drop(db);
        let db = Store::open(&path).unwrap();
        let summary = db
            .summary(&row("a").history_key(), "Wi-Fi", 24, 4000)
            .unwrap();
        assert_eq!(
            (summary.received, summary.sent, summary.intervals),
            (42, 8, 1)
        );
        assert_eq!(
            db.summary(&row("a").history_key(), "Wi-Fi", 1, 3_603_000)
                .unwrap()
                .intervals,
            0
        );
        let raw: String = db
            .connection
            .query_row(
                "SELECT received_total FROM adapter_samples LIMIT 1",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(raw, u64::MAX.to_string());
        drop(db);
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn opening_current_schema_does_not_compete_with_an_active_writer() {
        let (db, path) = database();
        db.connection.execute_batch("BEGIN IMMEDIATE;").unwrap();
        let reader = Store::open(&path).unwrap();
        assert!(reader.networks().unwrap().is_empty());
        db.connection.execute_batch("ROLLBACK;").unwrap();
        drop(reader);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn wifi_networks_stay_separate_across_restarts_and_adapters() {
        let (mut db, path) = database();
        let mut home = row("a");
        home.wifi_ssid = Some("Home".into());
        let mut work = home.clone();
        work.wifi_ssid = Some("Work".into());
        let mut other_adapter = home.clone();
        other_adapter.guid = "b".into();
        let delta = || Measurement::Delta {
            received: 42,
            sent: 8,
            elapsed: Duration::from_secs(2),
        };
        db.record(&[home.clone()], &[delta()], Some(1000), 3000)
            .unwrap();
        db.record(&[work.clone()], &[delta()], Some(3000), 5000)
            .unwrap();
        db.record(&[other_adapter], &[delta()], Some(5000), 7000)
            .unwrap();
        drop(db);
        let db = Store::open(&path).unwrap();
        let home_summary = db
            .summary(&home.history_key(), &home.history_name(), 24, 8000)
            .unwrap();
        assert_eq!(
            (
                home_summary.received,
                home_summary.sent,
                home_summary.intervals
            ),
            (84, 16, 2)
        );
        assert_eq!(
            db.summary(&work.history_key(), &work.history_name(), 24, 8000)
                .unwrap()
                .received,
            42
        );
        assert_eq!(db.networks().unwrap().len(), 2);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn version_one_migrates_without_assigning_old_traffic_to_a_wifi() {
        let path = std::env::temp_dir().join(format!(
            "datatrace-v1-{}-{}.sqlite3",
            std::process::id(),
            millis(SystemTime::now()).unwrap()
        ));
        let old = Connection::open(&path).unwrap();
        old.execute_batch("CREATE TABLE adapter_samples (
            id INTEGER PRIMARY KEY, timestamp_ms INTEGER NOT NULL, guid TEXT NOT NULL,
            luid TEXT NOT NULL, name TEXT NOT NULL, received_total TEXT NOT NULL, sent_total TEXT NOT NULL,
            quality TEXT NOT NULL, source TEXT NOT NULL DEFAULT 'GetIfTable2');
            CREATE TABLE usage_intervals (
            id INTEGER PRIMARY KEY, start_ms INTEGER NOT NULL, end_ms INTEGER NOT NULL,
            guid TEXT NOT NULL, name TEXT NOT NULL, received INTEGER NOT NULL, sent INTEGER NOT NULL,
            source TEXT NOT NULL DEFAULT 'GetIfTable2', quality TEXT NOT NULL DEFAULT 'interface-measured');
            INSERT INTO adapter_samples(timestamp_ms,guid,luid,name,received_total,sent_total,quality) VALUES(3000,'a','1','Wi-Fi','100','20','interface-measured');
            INSERT INTO usage_intervals(start_ms,end_ms,guid,name,received,sent) VALUES(1000,3000,'a','Wi-Fi',42,8);
            PRAGMA user_version=1;").unwrap();
        drop(old);
        let mut db = Store::open(&path).unwrap();
        assert_eq!(db.summary("a", "old", 24, 4000).unwrap().received, 42);
        assert!(db.networks().unwrap()[0].1.contains("older history"));
        let mut home = row("a");
        home.wifi_ssid = Some("Home".into());
        db.record(
            &[home.clone()],
            &[Measurement::Delta {
                received: 5,
                sent: 1,
                elapsed: Duration::from_secs(2),
            }],
            Some(3000),
            5000,
        )
        .unwrap();
        assert_eq!(
            db.summary(&home.history_key(), "Home", 24, 6000)
                .unwrap()
                .received,
            5
        );
        drop(db);
        let db = Store::open(&path).unwrap();
        assert_eq!(db.networks().unwrap().len(), 2);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn overlapping_app_reports_remain_snapshots_and_clear_and_retention_work() {
        let (mut db, path) = database();
        let report = Report {
            profile_name: "Network".into(),
            adapter_guid: "a".into(),
            start_utc: "start".into(),
            end_utc: "end".into(),
            records: vec![Record {
                id: "app".into(),
                os_name: String::new(),
                received: u64::MAX,
                sent: 7,
            }],
            aggregate: Err(io::Error::other("unavailable")),
        };
        db.save_report(24, &report, 100).unwrap();
        db.save_report(24, &report, 200).unwrap();
        let cached = db.cached_report(24, 300).unwrap().unwrap();
        assert_eq!(cached.records.len(), 1);
        assert_eq!(cached.records[0].received, u64::MAX);
        assert!(cached.aggregate.is_err());
        assert!(db.cached_report(1, 300).unwrap().is_none());
        db.prune(RETENTION_MS + 201).unwrap();
        assert!(db.cached_report(24, RETENTION_MS + 201).unwrap().is_none());
        db.save_report(24, &report, 400).unwrap();
        db.clear().unwrap();
        assert!(db.cached_report(24, 500).unwrap().is_none());
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
