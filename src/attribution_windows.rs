use crate::attribution::{Options, Record, csv_field};
use crate::units::bytes;
use std::{
    fs::OpenOptions,
    io::{self, Write},
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    Foundation::DateTime,
    Networking::Connectivity::{
        DataUsageGranularity, NetworkInformation, NetworkUsageStates, TriStates,
    },
    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
};
use windows_sys::Win32::{
    Foundation::{FILETIME, SYSTEMTIME},
    System::Time::{FileTimeToSystemTime, SystemTimeToFileTime},
};

const SOURCE: &str = "ConnectionProfile.GetAttributedNetworkUsageAsync";
const QUALITY: &str = "OS-attributed; potentially delayed and partial";
const EPOCH_TICKS: i64 = 116_444_736_000_000_000;

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        // SAFETY: exactly balances this thread's successful RoInitialize call.
        unsafe { RoUninitialize() };
    }
}

fn win_error(error: windows::core::Error) -> io::Error {
    io::Error::other(format!(
        "{} (HRESULT 0x{:08x})",
        error.message(),
        error.code().0 as u32
    ))
}

fn wait_until_ready(
    timeout: Duration,
    started: impl Fn() -> io::Result<bool>,
    cancel: impl Fn(),
) -> io::Result<()> {
    let began = Instant::now();
    while started()? {
        if began.elapsed() >= timeout {
            cancel();
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Windows usage query timed out; cancellation requested",
            ));
        }
        thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

fn utc(time: DateTime) -> io::Result<String> {
    let file_time = FILETIME {
        dwLowDateTime: time.UniversalTime as u32,
        dwHighDateTime: (time.UniversalTime >> 32) as u32,
    };
    let mut system = SYSTEMTIME::default();
    // SAFETY: both pointers reference initialized, correctly aligned API structures.
    if unsafe { FileTimeToSystemTime(&file_time, &mut system) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        system.wYear,
        system.wMonth,
        system.wDay,
        system.wHour,
        system.wMinute,
        system.wSecond,
        system.wMilliseconds
    ))
}

pub struct Report {
    pub profile_name: String,
    pub adapter_guid: String,
    pub start_utc: String,
    pub end_utc: String,
    pub records: Vec<Record>,
    pub aggregate: io::Result<(u128, u128)>,
}
pub fn unix_millis_utc(value: i64) -> io::Result<String> {
    let ticks = value
        .checked_mul(10_000)
        .and_then(|value| value.checked_add(EPOCH_TICKS))
        .ok_or_else(|| io::Error::other("Timestamp overflow"))?;
    utc(DateTime {
        UniversalTime: ticks,
    })
}
pub fn collect(options: &Options) -> io::Result<Report> {
    collect_range(options, None, None)
}

fn collect_range(
    options: &Options,
    interval: Option<(i64, i64)>,
    scope: Option<(&str, Option<&str>)>,
) -> io::Result<Report> {
    // SAFETY: initialize WinRT on the CLI thread; the guard balances successful calls.
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.map_err(win_error)?;
    let _apartment = Apartment;
    let profile = if let Some((guid, ssid)) = scope {
        let profiles = NetworkInformation::GetConnectionProfiles().map_err(win_error)?;
        profiles
            .into_iter()
            .find(|profile| {
                profile
                    .NetworkAdapter()
                    .and_then(|adapter| adapter.NetworkAdapterId())
                    .is_ok_and(|id| format!("{id:?}").eq_ignore_ascii_case(guid))
                    && ssid.is_none_or(|ssid| {
                        profile
                            .WlanConnectionProfileDetails()
                            .and_then(|details| details.GetConnectedSsid())
                            .is_ok_and(|name| name.to_string() == ssid)
                    })
            })
            .ok_or_else(|| {
                io::Error::other(
                    "Selected session network is unavailable; no other connection substituted",
                )
            })?
    } else {
        NetworkInformation::GetInternetConnectionProfile().map_err(win_error)?
    };
    let profile_name = profile.ProfileName().map_err(win_error)?.to_string();
    let adapter_guid = profile
        .NetworkAdapter()
        .and_then(|adapter| adapter.NetworkAdapterId())
        .map(|id| format!("{id:?}"))
        .unwrap_or_else(|_| "unavailable".into());
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    let ticks = i64::try_from(now.as_nanos() / 100).map_err(io::Error::other)?;
    let current = DateTime {
        UniversalTime: EPOCH_TICKS
            .checked_add(ticks)
            .ok_or_else(|| io::Error::other("Time overflow"))?,
    };
    let end = match interval {
        Some((_, end)) => parse_utc(&unix_millis_utc(end)?)?,
        None => match options.end_utc.as_deref() {
            Some(value) => parse_utc(value)?,
            None => current,
        },
    };
    if end.UniversalTime > current.UniversalTime {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "The requested window ends in the future",
        ));
    }
    let start = if let Some((start, _)) = interval {
        parse_utc(&unix_millis_utc(start)?)?
    } else {
        DateTime {
            UniversalTime: end.UniversalTime - i64::from(options.hours) * 3600 * 10_000_000,
        }
    };
    if start.UniversalTime >= end.UniversalTime {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Usage window must have a positive duration",
        ));
    }
    if start.UniversalTime < EPOCH_TICKS {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "The requested window starts before the Unix epoch",
        ));
    }
    let (start_utc, end_utc) = (
        unix_millis_utc((start.UniversalTime - EPOCH_TICKS) / 10_000)?,
        unix_millis_utc((end.UniversalTime - EPOCH_TICKS) / 10_000)?,
    );
    let states = NetworkUsageStates {
        Roaming: TriStates::DoNotCare,
        Shared: TriStates::DoNotCare,
    };
    let operation = profile
        .GetAttributedNetworkUsageAsync(start, end, states)
        .map_err(win_error)?;
    wait_until_ready(
        options.timeout,
        || {
            operation
                .Status()
                .map(|status| status.0 == 0)
                .map_err(win_error)
        },
        || {
            let _ = operation.Cancel();
        },
    )?;
    let usages = operation.GetResults().map_err(win_error)?;
    let mut records = Vec::new();
    for index in 0..usages.Size().map_err(win_error)? {
        let usage = usages.GetAt(index).map_err(win_error)?;
        records.push(Record {
            id: usage.AttributionId().map_err(win_error)?.to_string(),
            os_name: usage
                .AttributionName()
                .map(|name| name.to_string())
                .unwrap_or_default(),
            received: usage.BytesReceived().map_err(win_error)?,
            sent: usage.BytesSent().map_err(win_error)?,
        });
    }
    crate::attribution::sort_records(&mut records);
    let aggregate: io::Result<(u128, u128)> = (|| {
        let operation = profile
            .GetNetworkUsageAsync(start, end, DataUsageGranularity::Total, states)
            .map_err(win_error)?;
        wait_until_ready(
            options.timeout,
            || {
                operation
                    .Status()
                    .map(|status| status.0 == 0)
                    .map_err(win_error)
            },
            || {
                let _ = operation.Cancel();
            },
        )?;
        let values = operation.GetResults().map_err(win_error)?;
        if values.Size().map_err(win_error)? == 0 {
            return Err(io::Error::other("No OS aggregate records returned"));
        }
        let (mut received, mut sent) = (0_u128, 0_u128);
        for index in 0..values.Size().map_err(win_error)? {
            let value = values.GetAt(index).map_err(win_error)?;
            received += value.BytesReceived().map_err(win_error)? as u128;
            sent += value.BytesSent().map_err(win_error)? as u128;
        }
        Ok((received, sent))
    })();
    Ok(Report {
        profile_name,
        adapter_guid,
        start_utc,
        end_utc,
        records,
        aggregate,
    })
}

/// Query disjoint measured session windows; never subtract overlapping rolling
/// historical reports, use a whole-day fallback, or include paused/gap traffic.
pub fn collect_session(
    intervals: &[(i64, i64)],
    guid: &str,
    ssid: Option<&str>,
    timeout: Duration,
) -> io::Result<Report> {
    validate_session_intervals(intervals)?;
    let started = Instant::now();
    let mut reports = Vec::new();
    for interval in intervals {
        let remaining = timeout
            .checked_sub(started.elapsed())
            .filter(|time| !time.is_zero())
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::TimedOut, "Session app query timed out")
            })?;
        reports.push(collect_range(
            &Options {
                hours: 0,
                timeout: remaining / 2,
                csv: None,
                end_utc: None,
            },
            Some(*interval),
            Some((guid, ssid)),
        )?);
    }
    merge_session_reports(reports)
}

fn validate_session_intervals(intervals: &[(i64, i64)]) -> io::Result<()> {
    if intervals.is_empty()
        || intervals
            .iter()
            .any(|(start, end)| *start < 0 || start >= end)
        || intervals.windows(2).any(|pair| pair[0].1 > pair[1].0)
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Session windows must be nonempty, ordered and non-overlapping",
        ));
    }
    Ok(())
}

fn merge_session_reports(reports: Vec<Report>) -> io::Result<Report> {
    let mut iter = reports.into_iter();
    let mut merged = iter
        .next()
        .ok_or_else(|| io::Error::other("No measured session intervals yet"))?;
    let mut records = std::collections::BTreeMap::new();
    for report in std::iter::once(Report {
        profile_name: merged.profile_name.clone(),
        adapter_guid: merged.adapter_guid.clone(),
        start_utc: merged.start_utc.clone(),
        end_utc: merged.end_utc.clone(),
        records: std::mem::take(&mut merged.records),
        aggregate: std::mem::replace(&mut merged.aggregate, Ok((0, 0))),
    })
    .chain(iter)
    {
        if !report
            .adapter_guid
            .eq_ignore_ascii_case(&merged.adapter_guid)
            || report.profile_name != merged.profile_name
        {
            return Err(io::Error::other(
                "Session connection changed during app query; refresh to retry",
            ));
        }
        merged.end_utc = report.end_utc;
        merged.aggregate = match (merged.aggregate, report.aggregate) {
            (Ok((rx, tx)), Ok((next_rx, next_tx))) => Ok((rx + next_rx, tx + next_tx)),
            _ => Err(io::Error::other(
                "OS aggregate unavailable for one or more session intervals",
            )),
        };
        for row in report.records {
            let total: &mut Record = records.entry(row.id.clone()).or_insert_with(|| Record {
                id: row.id,
                os_name: row.os_name.clone(),
                received: 0,
                sent: 0,
            });
            if !row.os_name.trim().is_empty() {
                total.os_name = row.os_name;
            }
            total.received = total
                .received
                .checked_add(row.received)
                .ok_or_else(|| io::Error::other("Session received-byte overflow"))?;
            total.sent = total
                .sent
                .checked_add(row.sent)
                .ok_or_else(|| io::Error::other("Session sent-byte overflow"))?;
        }
    }
    merged.records = records.into_values().collect();
    crate::attribution::sort_records(&mut merged.records);
    Ok(merged)
}

pub fn run(options: Options) -> io::Result<()> {
    let Report {
        profile_name,
        adapter_guid,
        start_utc,
        end_utc,
        records,
        aggregate,
    } = collect(&options)?;
    let mut output = io::BufWriter::new(io::stdout().lock());
    writeln!(
        output,
        "DataTrace attribution experiment | source={SOURCE}\nquality={QUALITY}\nprofile={profile_name:?} | adapter_guid={adapter_guid}\nperiod_start_utc={start_utc} | period_end_utc={end_utc}"
    )?;
    writeln!(
        output,
        "Records describe OS accounting for the requested window; recent values can change.\nA bucket may identify an executable, package, service, or aggregate; it is not a live PID."
    )?;
    output.flush()?;
    if records.is_empty() {
        writeln!(
            output,
            "status=empty | No attributed records returned; this does not prove zero traffic."
        )?;
    } else {
        writeln!(output, "status=records-returned | count={}", records.len())?;
    }
    let (mut received, mut sent) = (0_u128, 0_u128);
    for record in &records {
        received += record.received as u128;
        sent += record.sent as u128;
        let (label, label_source) = record.label();
        writeln!(
            output,
            "\n  label={label:?} | label_source={label_source}\n    attribution_id={:?}\n    rx={} | tx={}",
            record.id,
            bytes(record.received.into()),
            bytes(record.sent.into())
        )?;
    }
    writeln!(
        output,
        "\nAttributed sum: rx={} | tx={}",
        bytes(received),
        bytes(sent)
    )?;
    // Compare only OS sources with the same requested profile/window, never adapter lifetime totals.
    match aggregate {
        Ok((total_rx, total_tx)) => {
            writeln!(
                output,
                "OS aggregate (GetNetworkUsageAsync, same window): rx={} | tx={}",
                bytes(total_rx),
                bytes(total_tx)
            )?;
            writeln!(
                output,
                "OS aggregate minus attributed sum: rx={} | tx={}",
                signed_bytes(total_rx as i128 - received as i128),
                signed_bytes(total_tx as i128 - sent as i128)
            )?;
            writeln!(
                output,
                "A positive difference may be unattributed traffic; a negative difference is a source discrepancy. Neither is adjusted to force agreement."
            )?;
        }
        Err(error) => writeln!(
            output,
            "OS aggregate comparison: quality=unavailable | {error}"
        )?,
    }
    if let Some(path) = options.csv {
        let mut csv = io::BufWriter::new(
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)?,
        );
        writeln!(
            csv,
            "attribution_id,os_display_name,label,label_source,bytes_received,bytes_sent,period_start_utc,period_end_utc,profile_name,adapter_guid,source,quality"
        )?;
        for record in &records {
            let (label, label_source) = record.label();
            let values = [
                &record.id,
                &record.os_name,
                label,
                label_source,
                &record.received.to_string(),
                &record.sent.to_string(),
                &start_utc,
                &end_utc,
                &profile_name,
                &adapter_guid,
                SOURCE,
                QUALITY,
            ]
            .map(csv_field)
            .join(",");
            writeln!(csv, "{values}")?;
        }
        csv.flush()?;
        writeln!(
            output,
            "CSV saved: {} ({} attributed records)",
            path.display(),
            records.len()
        )?;
    }
    output.flush()
}

fn signed_bytes(value: i128) -> String {
    format!(
        "{}{}",
        if value < 0 { "-" } else { "" },
        bytes(value.unsigned_abs())
    )
}

fn parse_utc(value: &str) -> io::Result<DateTime> {
    if !crate::attribution::valid_utc_shape(value) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid UTC timestamp shape",
        ));
    }
    let part =
        |start: usize, end: usize| value[start..end].parse::<u16>().map_err(io::Error::other);
    let system = SYSTEMTIME {
        wYear: part(0, 4)?,
        wMonth: part(5, 7)?,
        wDay: part(8, 10)?,
        wHour: part(11, 13)?,
        wMinute: part(14, 16)?,
        wSecond: part(17, 19)?,
        wMilliseconds: if value.len() == 24 { part(20, 23)? } else { 0 },
        wDayOfWeek: 0,
    };
    let mut file_time = FILETIME::default();
    // SAFETY: both pointers reference initialized API structures; Windows validates the date.
    if unsafe { SystemTimeToFileTime(&system, &mut file_time) } == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Invalid UTC calendar date",
        ));
    }
    Ok(DateTime {
        UniversalTime: ((file_time.dwHighDateTime as u64) << 32 | file_time.dwLowDateTime as u64)
            as i64,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    #[test]
    fn session_windows_reject_overlap_empty_and_reversed_ranges() {
        assert!(validate_session_intervals(&[(1000, 2000), (3000, 4000)]).is_ok());
        for windows in [
            vec![],
            vec![(1000, 1000)],
            vec![(2000, 1000)],
            vec![(1000, 3000), (2000, 4000)],
        ] {
            assert!(validate_session_intervals(&windows).is_err());
        }
    }
    #[test]
    fn disjoint_session_reports_merge_app_identities_and_sort_by_combined_usage() {
        let row = |id: &str, rx, tx| Record {
            id: id.into(),
            os_name: String::new(),
            received: rx,
            sent: tx,
        };
        let report = |end: &str, records, aggregate| Report {
            profile_name: "Home".into(),
            adapter_guid: "a".into(),
            start_utc: "start".into(),
            end_utc: end.into(),
            records,
            aggregate,
        };
        let merged = merge_session_reports(vec![
            report(
                "first",
                vec![row("brave", 10, 20), row("other", 25, 0)],
                Ok((35, 20)),
            ),
            report(
                "last",
                vec![row("brave", 30, 40), row("other", 1, 1)],
                Ok((31, 41)),
            ),
        ])
        .unwrap();
        assert_eq!(merged.records.len(), 2);
        assert_eq!(merged.records[0].id, "brave");
        assert_eq!(
            (merged.records[0].received, merged.records[0].sent),
            (40, 60)
        );
        assert_eq!(merged.aggregate.unwrap(), (66, 61));
        assert_eq!(merged.end_utc, "last");
        let mut changed = report("other", vec![], Ok((0, 0)));
        changed.profile_name = "Work".into();
        assert!(merge_session_reports(vec![report("first", vec![], Ok((0, 0))), changed]).is_err());
        let mut unavailable = report("first", vec![], Err(io::Error::other("No OS aggregate")));
        unavailable =
            merge_session_reports(vec![unavailable, report("last", vec![], Ok((2, 3)))]).unwrap();
        assert!(unavailable.aggregate.is_err());
    }
    #[test]
    fn fixed_utc_windows_round_trip_and_reject_impossible_dates() {
        let text = "2026-11-09T19:38:04.123Z";
        assert_eq!(utc(parse_utc(text).unwrap()).unwrap(), text);
        assert!(parse_utc("2026-13-09T19:38:04Z").is_err());
        assert!(parse_utc("2026-02-30T19:38:04Z").is_err());
    }

    #[test]
    fn timeout_requests_cancellation_and_returns_an_error() {
        let cancelled = Cell::new(false);
        let result = wait_until_ready(Duration::ZERO, || Ok(true), || cancelled.set(true));
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(cancelled.get());
    }

    #[test]
    fn ready_and_failed_queries_do_not_report_a_timeout() {
        assert!(
            wait_until_ready(Duration::ZERO, || Ok(false), || panic!("Unexpected cancel")).is_ok()
        );
        let result = wait_until_ready(
            Duration::ZERO,
            || Err(io::Error::other("OS failure")),
            || panic!("Unexpected cancel"),
        );
        assert_eq!(result.unwrap_err().to_string(), "OS failure");
    }
}
