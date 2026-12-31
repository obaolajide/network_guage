use std::{path::PathBuf, time::Duration};

#[derive(Debug, PartialEq)]
pub struct Options {
    pub hours: u32,
    pub timeout: Duration,
    pub csv: Option<PathBuf>,
    pub end_utc: Option<String>,
}

pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Option<Options>, String> {
    let mut options = Options {
        hours: 24,
        timeout: Duration::from_secs(20),
        csv: None,
        end_utc: None,
    };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--help" | "-h" => return Ok(None),
            "--hours" | "--timeout" => {
                let value: u32 = args
                    .next()
                    .ok_or(format!("Missing value for {arg}"))?
                    .parse()
                    .map_err(|_| format!("Invalid value for {arg}"))?;
                match arg.as_str() {
                    "--hours" if (1..=720).contains(&value) => options.hours = value,
                    "--timeout" if (1..=60).contains(&value) => {
                        options.timeout = Duration::from_secs(value.into())
                    }
                    _ => return Err(format!("Out-of-range value for {arg}")),
                }
            }
            "--csv" => {
                let value = args.next().ok_or("Missing path for --csv")?;
                if value.is_empty() {
                    return Err("Empty CSV path".into());
                }
                options.csv = Some(value.into());
            }
            "--end" => {
                let value = args.next().ok_or("Missing UTC timestamp for --end")?;
                if !valid_utc_shape(&value) {
                    return Err(
                        "--end requires YYYY-MM-DDTHH:MM:SSZ or YYYY-MM-DDTHH:MM:SS.mmmZ".into(),
                    );
                }
                options.end_utc = Some(value);
            }
            _ => return Err(format!("Unknown option: {arg}. Use --help.")),
        }
    }
    Ok(Some(options))
}

pub fn valid_utc_shape(value: &str) -> bool {
    if !value.is_ascii() || ![20, 24].contains(&value.len()) {
        return false;
    }
    value.bytes().enumerate().all(|(index, byte)| match index {
        4 | 7 => byte == b'-',
        10 => byte == b'T',
        13 | 16 => byte == b':',
        19 if value.len() == 24 => byte == b'.',
        i if i == value.len() - 1 => byte == b'Z',
        _ => byte.is_ascii_digit(),
    })
}

#[derive(Debug)]
pub struct Record {
    pub id: String,
    pub os_name: String,
    pub received: u64,
    pub sent: u64,
}

pub fn sort_records(records: &mut [Record]) {
    records.sort_by(|a, b| b.total().cmp(&a.total()).then_with(|| a.id.cmp(&b.id)));
}

impl Record {
    pub fn label(&self) -> (&str, &'static str) {
        if !self.os_name.trim().is_empty() {
            (&self.os_name, "OS-display-name")
        } else if let Some(file) = self
            .id
            .rsplit(['\\', '/'])
            .next()
            .filter(|name| !name.is_empty())
        {
            (file, "derived-from-attribution-id")
        } else {
            ("Unknown attribution bucket", "unavailable")
        }
    }
    pub fn total(&self) -> u128 {
        self.received as u128 + self.sent as u128
    }
}

pub fn csv_field(value: &str) -> String {
    format!("\"{}\"", value.replace('"', "\"\""))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ranks_combined_download_and_upload_descending_with_stable_ties() {
        let row = |id: &str, rx, tx| Record {
            id: id.into(),
            os_name: String::new(),
            received: rx,
            sent: tx,
        };
        let mut rows = vec![
            row("small", 3, 2),
            row("brave", 80, 50),
            row("download", 100, 0),
            row("a-tie", 50, 50),
            row("large", u64::MAX, u64::MAX),
        ];
        sort_records(&mut rows);
        assert_eq!(
            rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
            vec!["large", "brave", "a-tie", "download", "small"]
        );
    }
    #[test]
    fn fixed_windows_require_explicit_utc_and_safe_ascii_boundaries() {
        for value in ["2026-11-09T19:38:04Z", "2026-11-09T19:38:04.123Z"] {
            assert!(valid_utc_shape(value));
        }
        for value in [
            "2026-11-09",
            "2026-11-09T19:38:04+01:00",
            "2026-11-09T19:38:04.12Z",
            "2026-11-09T19:38:04🦀",
        ] {
            assert!(!valid_utc_shape(value));
        }
    }
    #[test]
    fn labels_keep_os_identity_separate_from_derived_names() {
        let mut record = Record {
            id: "\\device\\volume\\browser.exe".into(),
            os_name: String::new(),
            received: u64::MAX,
            sent: u64::MAX,
        };
        assert_eq!(
            record.label(),
            ("browser.exe", "derived-from-attribution-id")
        );
        assert_eq!(record.total(), 2 * u64::MAX as u128);
        record.os_name = "Browser".into();
        assert_eq!(record.label(), ("Browser", "OS-display-name"));
        record.os_name.clear();
        record.id.clear();
        assert_eq!(
            record.label(),
            ("Unknown attribution bucket", "unavailable")
        );
    }
    #[test]
    fn csv_preserves_quotes_commas_and_newlines() {
        assert_eq!(
            csv_field("app, \"name\"\nnext"),
            "\"app, \"\"name\"\"\nnext\""
        );
    }
    #[test]
    fn usage_queries_have_bounded_windows_and_timeouts() {
        for args in [
            ["--hours", "0"],
            ["--hours", "721"],
            ["--timeout", "0"],
            ["--timeout", "61"],
        ] {
            assert!(parse(args.map(String::from)).is_err());
        }
        assert!(parse(["--csv".into()]).is_err());
        assert_eq!(
            parse(["--hours", "1", "--timeout", "5"].map(String::from))
                .unwrap()
                .unwrap()
                .hours,
            1
        );
    }
}
