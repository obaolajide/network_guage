# Windows application attribution experiment

## What this diagnostic measures

`datatrace-attribution` requests Windows accounting records for the current Internet connection profile over the previous 24 hours by default. It is a one-shot diagnostic, separate from the adapter sampler.

Each record preserves the original attribution ID, OS display name when supplied, received/sent byte counts, and requested UTC window. A label derived from an executable filename or package ID is explicitly marked as derived. An attribution ID can represent an application or a broader OS bucket; it does not identify a currently running process.

These are OS-attributed, potentially delayed and partial records. Missing records do not prove an application used no data. Recent results may change as Windows updates accounting. The diagnostic does not inspect payloads, contact remote services, change network configuration, install capabilities, or enable a driver.

## Run the Rust diagnostic

From the project directory:

```powershell
cargo run --locked --features attribution --bin datatrace-attribution -- --hours 24
```

`--hours` accepts 1 through 720. `--timeout` accepts 1 through 60 seconds and applies separately to each asynchronous usage query (default 20). Profile acquisition and synchronous COM calls are not covered by this timeout. The normal `datatrace` adapter command remains the default binary and does not enable the WinRT dependency.

For repeatable historical windows, pass `--end` with a UTC timestamp, such as `--end 2026-11-09T19:38:04.852Z`. It accepts seconds or exactly three fractional digits, requires the `Z` suffix, validates calendar dates, and rejects future window ends. The requested start is the end minus `--hours`. Omit `--end` to use the current time. Copy the printed end timestamp when repeating a query on the same profile.

For CSV export, create a local exports directory and supply a new filename:

```powershell
mkdir exports
cargo run --locked --features attribution --bin datatrace-attribution -- --hours 24 --csv exports/attribution-24h.csv
```

An existing export is preserved; choose a different filename for a later query. The CSV includes source and quality labels and both requested window boundaries on every record. A header-only export means the API returned no records, not that traffic was zero. Raw IDs may include local executable paths. Exports stay local and the `exports` directory is ignored by Git.

The optional Microsoft `windows` bindings add WinRT dependencies only when building this experiment. No UI framework or database is required.

## Compare sources correctly

After collecting attributed records, the diagnostic separately queries `GetNetworkUsageAsync` with total granularity for the same profile and requested window. It reports both sums and their signed difference. A positive difference can represent unattributed usage; a negative difference is preserved as a discrepancy. A failed aggregate query leaves the attributed records available and reports the comparison as unavailable.

The sources are queried sequentially, so accounting updates during collection can affect their agreement. Adapter cumulative counters have a different lifetime and are never subtracted from historical application records. No bucket is inflated to force agreement.

## Built-in PowerShell preflight

The read-only research script requires Windows PowerShell 5.1 (`powershell.exe`, rather than PowerShell 7's `pwsh.exe`) and uses built-in assemblies:

```powershell
powershell.exe -NoProfile -File scripts/probe-attribution.ps1 -Hours 24
```

Optional `-OutputPath` writes a local JSON report to a path whose parent already exists. `-TimeoutSeconds` bounds the async query. The report distinguishes unavailable, empty, and returned-record states. This preflight is a research tool, not a subprocess dependency of the Rust diagnostic.

## Evidence from this machine

The PowerShell preflight succeeded outside the restricted execution session on 9 November 2026. It queried the current hotspot profile for `2026-11-08T19:38:04.8527250Z` through `2026-11-09T19:38:04.8527250Z` and returned:

- 26 attributed records, all with blank OS display names but usable attribution IDs.
- 497,384,318 received bytes and 197,047,052 sent bytes across those records.
- Executable/package identities including Python, Codex, curl, Rustup, and Brave.
- An adapter GUID matching the Wi-Fi adapter previously sampled by DataTrace.

The restricted PowerShell profile query failed with "The process has no package identity." The same profile query outside that restriction succeeded. This is evidence of an execution-context limitation, not proof that packaging or administrator privilege is required on every machine. The target APIs must still be validated in the final desktop packaging context. No Windows capabilities or device permissions were changed.

Raw preflight output is in `target/validation/attribution-preflight.json` (ignored local test data).

The native Rust query was also verified outside the restricted session for the fixed window ending `2026-11-09T19:38:04.852Z`. All 26 exported identities and byte counts matched the preflight. It reported:

- Attributed sum: 497,384,318 received bytes and 197,047,052 sent bytes.
- Windows aggregate for the same requested window: 504,653,975 received bytes and 198,403,724 sent bytes.
- Aggregate minus attributed: 7,269,657 received bytes and 1,356,672 sent bytes. This residual is preserved rather than assigned to an application.

The native query inside the restricted session identified the profile but returned access denied (`0x80070005`) for attributed usage. This is reported as a failed query, not zero usage. Outside that restriction, retrieval and CSV export succeeded. The existing-file export test confirmed that an existing CSV is preserved byte-for-byte and the command returns failure instead of overwriting it.

All 13 automated tests passed (six adapter tests and seven attribution tests). Attribution tests cover fallback label provenance, full-width byte sums, CSV escaping, bounded argument values, UTC window validation, calendar-date round trips, and async timeout/error handling. The source passes `cargo fmt --check`. Native output and CSV are in `target/validation/attribution-native.log` and `target/validation/attribution-native.csv`.

## Validation still required

1. Compare a fixed network/profile and matching time period with Windows Settings > Network & internet > Data usage. Record the exact period and refresh time; do not compare unrelated windows.
2. Run one small controlled browser download, then a separate downloader transfer. Capture pre-transfer and post-transfer records, wait for OS accounting, and query again. Keep file size and timestamps alongside any application delta.
3. Repeat a frozen window after a delay using the Rust command's `--end` option to characterize late adjustments. Use the same hours, end timestamp, and profile for both queries. The PowerShell preflight always uses a moving window.
4. Record missing IDs, aggregate discrepancies, attribution delay, and errors. Successful retrieval alone does not prove completeness, real-time accounting, or Windows Settings agreement.

The native desktop app now saves adapter measurements and OS report snapshots to SQLite; see [DESKTOP.md](DESKTOP.md). Application attribution remains experimental until the controlled comparisons are complete. Historical app snapshots are not summed across overlapping windows.

## Microsoft references

- [GetAttributedNetworkUsageAsync](https://learn.microsoft.com/en-us/uwp/api/windows.networking.connectivity.connectionprofile.getattributednetworkusageasync?view=winrt-28000)
- [AttributedNetworkUsage identity and accounting limits](https://learn.microsoft.com/en-us/uwp/api/windows.networking.connectivity.attributednetworkusage?view=winrt-28000)
- [Microsoft desktop usage example](https://devblogs.microsoft.com/oldnewthing/20210521-00/?p=105234)
- [Microsoft Rust Windows bindings](https://github.com/microsoft/windows-rs)
