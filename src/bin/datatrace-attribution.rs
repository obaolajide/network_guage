#[path = "../attribution.rs"]
mod attribution;
#[cfg(windows)]
#[path = "../attribution_windows.rs"]
mod attribution_windows;
#[path = "../units.rs"]
mod units;

use std::{io, process::ExitCode};

fn main() -> ExitCode {
    match attribution::parse(std::env::args().skip(1)) {
        Ok(None) => {
            println!(
                "DataTrace attribution experiment\nUsage: datatrace-attribution [--hours 24] [--end UTC_TIMESTAMP] [--timeout 20] [--csv NEW_PATH]\n\nQueries the current Windows Internet connection profile once.\nHours: 1..720. Timeout per async query: 1..60 seconds.\n--end accepts YYYY-MM-DDTHH:MM:SSZ or YYYY-MM-DDTHH:MM:SS.mmmZ for repeatable windows.\nCSV export requires a new file; existing files are preserved.\nSource: Windows OS-attributed records, potentially delayed and partial.\nThis is not live process accounting or carrier billing data."
            );
            ExitCode::SUCCESS
        }
        Ok(Some(options)) => match run(options) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("DataTrace attribution: status=failed | {error}");
                ExitCode::FAILURE
            }
        },
        Err(error) => {
            eprintln!("DataTrace attribution: {error}");
            ExitCode::from(2)
        }
    }
}

#[cfg(windows)]
fn run(options: attribution::Options) -> io::Result<()> {
    attribution_windows::run(options)
}
#[cfg(not(windows))]
fn run(_: attribution::Options) -> io::Result<()> {
    Err(io::Error::other("This experiment requires Windows."))
}
