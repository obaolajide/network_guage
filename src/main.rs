mod sampler;
mod units;
#[cfg(windows)]
mod windows;

use std::{io, io::Write, process::ExitCode, time::Duration};

#[derive(Debug, PartialEq)]
struct Options {
    interval: Duration,
    samples: Option<u64>,
    interface: Option<u32>,
}

fn parse(args: impl IntoIterator<Item = String>) -> Result<Option<Options>, String> {
    let mut options = Options {
        interval: Duration::from_secs(3),
        samples: None,
        interface: None,
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--once" => options.samples = Some(1),
            "--interval" | "--samples" | "--interface" => {
                let value = args.next().ok_or(format!("Missing value for {arg}"))?;
                let value: u64 = value
                    .parse()
                    .map_err(|_| format!("Invalid value for {arg}"))?;
                match arg.as_str() {
                    "--interval" if (1..=3600).contains(&value) => {
                        options.interval = Duration::from_secs(value)
                    }
                    "--samples" if value > 0 => options.samples = Some(value),
                    "--interface" if value > 0 && value <= u32::MAX as u64 => {
                        options.interface = Some(value as u32)
                    }
                    _ => return Err(format!("Out-of-range value for {arg}")),
                }
            }
            _ => return Err(format!("Unknown option: {arg}. Use --help.")),
        }
    }
    Ok(Some(options))
}

fn main() -> ExitCode {
    match parse(std::env::args().skip(1)) {
        Ok(None) => {
            println!(
                "DataTrace 0.1.0\nUsage: datatrace [--interval SECONDS] [--samples COUNT | --once] [--interface INDEX]\n\nDefault: sample all adapters every 3 seconds until Ctrl+C.\nInterval: 1..3600 seconds. Samples: positive count.\n--interface restricts output to the current Windows interface index.\nAll measurements are local; no test transfers are initiated."
            );
            ExitCode::SUCCESS
        }
        Ok(Some(options)) => match run(options) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("DataTrace: {error}");
                ExitCode::FAILURE
            }
        },
        Err(error) => {
            eprintln!("DataTrace: {error}");
            ExitCode::from(2)
        }
    }
}

#[cfg(not(windows))]
fn run(_: Options) -> io::Result<()> {
    Err(io::Error::other("This diagnostic requires Windows."))
}

#[cfg(windows)]
fn run(options: Options) -> io::Result<()> {
    #[cfg(feature = "desktop")]
    let _runtime = windows::initialize_runtime()?;
    use std::time::{Instant, SystemTime};
    let mut output = io::BufWriter::new(io::stdout().lock());
    writeln!(
        output,
        "DataTrace | source=GetIfTable2 | cumulative interface counters | 1 KB = 1000 B"
    )?;
    writeln!(
        output,
        "Default-route candidates come from GetIpForwardTable2; multiple adapters may qualify.\nThey do not prove Internet access. Ctrl+C stops monitoring."
    )?;
    let mut tracker = sampler::Tracker::new(options.interval);
    let mut attempts = 0_u64;
    let mut successful = 0_u64;
    loop {
        attempts += 1;
        let tick = Instant::now();
        let wall = SystemTime::now();
        let timestamp = windows::timestamp();
        match windows::snapshot() {
            Ok(snapshot) => {
                successful += 1;
                if let Some(warning) = snapshot.route_warning {
                    writeln!(output, "WARNING: route status unavailable: {warning}")?;
                }
                let rows = snapshot
                    .adapters
                    .into_iter()
                    .filter(|row| options.interface.is_none_or(|index| row.index == index))
                    .collect::<Vec<_>>();
                let measurements = tracker.observe(&rows, tick, wall);
                writeln!(
                    output,
                    "\n{timestamp} | sample={attempts} | quality=interface-measured"
                )?;
                if rows.is_empty() {
                    writeln!(
                        output,
                        "No matching interfaces present; no adapter substituted."
                    )?;
                }
                for (row, measurement) in rows.iter().zip(measurements) {
                    writeln!(
                        output,
                        "  {:?} | {} | ifIndex={} | LUID={:016x} | GUID={}",
                        row.name, row.kind, row.index, row.id, row.guid
                    )?;
                    writeln!(
                        output,
                        "    description={:?} | state={} | default-route={}",
                        row.description, row.state, row.default_route
                    )?;
                    writeln!(
                        output,
                        "    rx_total={} | tx_total={} | {measurement}",
                        units::bytes(row.received.into()),
                        units::bytes(row.sent.into())
                    )?;
                }
            }
            Err(error) => {
                tracker.clear();
                writeln!(
                    output,
                    "\n{timestamp} | sample={attempts} | quality=unavailable | {error}\nBaselines cleared; next successful read starts fresh."
                )?;
            }
        }
        output.flush()?;
        if options.samples.is_some_and(|count| attempts >= count) {
            break;
        }
        std::thread::sleep(options.interval);
    }
    if successful == 0 {
        return Err(io::Error::other("No successful adapter samples collected."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_cli_without_starting_monitoring() {
        for args in [
            vec!["--interval", "0"],
            vec!["--samples", "0"],
            vec!["--interval"],
            vec!["--interface", "4294967296"],
            vec!["--unknown"],
        ] {
            assert!(parse(args.into_iter().map(String::from)).is_err());
        }
    }

    #[test]
    fn bounded_sampling_and_interface_selection() {
        let result =
            parse(["--interval", "2", "--samples", "3", "--interface", "7"].map(String::from))
                .unwrap()
                .unwrap();
        assert_eq!(
            result,
            Options {
                interval: Duration::from_secs(2),
                samples: Some(3),
                interface: Some(7)
            }
        );
    }
}
