# DataTrace

A lightweight, local-first Windows 11 network usage monitor written in Rust.

DataTrace will record adapter-level network counters and timestamped usage history to help investigate unexpected data consumption. Per-application usage will be evaluated separately and shown only with clear source and quality labels.

## Project status

Phase 1 command-line diagnostic implemented, with a separate experimental application-attribution query in Phase 2. Build and device validation results are recorded in [VALIDATION.md](VALIDATION.md), and the attribution workflow is in [ATTRIBUTION.md](ATTRIBUTION.md). The supplied product brief and technical build plan are the requirements references:

- [Product brief](DataTrace_Product_Brief_Windows11.docx)
- [Technical build plan](DataTrace_Technical_Build_Plan_Windows11.docx)

The project name is **DataTrace**; the Rust package and executable name is `datatrace`. The workspace folder remains `network_guage`.

## Desktop preview

A native Windows desktop interface is available on `main`, written in Rust using Windows controls. It uses the supplied yellow-and-olive palette, SQLite usage history, a period selector defaulting to the last 24 hours, a live traffic chart, adapter selection, pause/resume, session reset, and a separate Windows application-usage table. It displays the connected Wi-Fi name and keeps measured history separate for each Wi-Fi name, with a selector for saved networks. Tauri and a browser runtime are not required.

```powershell
cargo run --locked --offline --features desktop --bin datatrace-desktop
```

For an optimized build, use `cargo build --release --locked --offline --features desktop --bin datatrace-desktop`. The executable is `target\release\datatrace-desktop.exe`, and the current portable copy is `dist\DataTrace.exe`. The earlier preview is preserved as `dist\legacy\DataTrace-preview.exe`. Build output is ignored by Git. See [DESKTOP.md](DESKTOP.md) for design, behaviour, and verification boundaries.

The app continues recording in the notification area when minimized or closed. Restore it through the tray icon or by opening it again; Exit app stops recording. Run with `--background` to start hidden. The Windows installer and portable ZIP are in `dist\release`; the installer offers optional startup at sign-in. See [PACKAGING.md](PACKAGING.md) for building and validation.

## First milestone

The minimal Rust command-line diagnostic:

- Enumerates Windows network adapters with names, descriptions, interface indexes, LUIDs, GUIDs, adapter types, and operational states.
- Reads cumulative received and sent byte counters using `GetIfTable2`.
- Prints UTC timestamps, cumulative counters, and interval deltas every few seconds.
- Marks operationally up adapters with default IPv4/IPv6 routes as candidates using `GetIpForwardTable2`. Multiple candidates can exist; this is not an Internet connectivity test or a guarantee that all traffic uses a particular adapter.
- Starts a fresh baseline after an observed down state, missing adapter, changed identity, decreasing counter, read failure, or sampling gap exceeding three polling intervals. Backward wall-clock changes also reset the baseline.

## Build and run

Console byte values scale automatically through B, KB, MB, and GB using decimal units (1 KB = 1,000 bytes), with two decimal places for KB and larger. CSV exports retain exact integer bytes.

Prerequisites: Windows, stable Rust MSVC, and Microsoft C++ Build Tools with a Windows SDK. No special Windows feature or administrator rights are expected for these read-only APIs; restricted execution environments can still prevent access.

```powershell
cd C:\Users\Administrator\Documents\network_guage
cargo build --locked
cargo run --locked -- --once
cargo run --locked -- --interval 3 --samples 5
cargo run --locked -- --interval 2 --interface 7
```

Replace `7` with an interface index from your own enumeration. If it disappears, DataTrace prints that no matching interface is present; it does not silently switch adapters. Run without `--samples` to continue until Ctrl+C. Intervals must be whole seconds from 1 to 3600; sample counts must be positive. Finite sampling returns failure if every adapter read fails. Invalid arguments return exit code 2.

The executable is `target\debug\datatrace.exe`. Use `cargo build --release --locked` for an optimized executable under `target\release`. The program does not initiate transfers, modify adapters, or persist usage history.

The default adapter binary depends on Microsoft's low-level Rust Windows bindings (`windows-sys`) and `windows-link`. The optional `attribution` feature enables Microsoft's `windows` WinRT bindings for the separate experimental binary. The `desktop` feature adds native Windows controls and bundled SQLite history. No packet capture is included. Cargo may download dependencies on the first build; subsequent builds can use `--offline --locked`.

## Check the implementation

```powershell
cargo test --locked --offline
cargo test --locked --offline --features attribution
```

Tests cover transfer deltas, counter resets, interface disappearance, read-failure recovery, identity changes, down states, long sampling gaps, clock reversal, and CLI validation. They do not replace reconnect, transfer, and sleep/resume tests on the target machine. See the manual plan in [VALIDATION.md](VALIDATION.md).

Native desktop UI and SQLite history are now implemented on `ui`; Tauri is not required. Application attribution is evaluated separately from adapter measurements; see [ATTRIBUTION.md](ATTRIBUTION.md) and [DESKTOP.md](DESKTOP.md).

## Environment check

Initial check on 2026-11-09:

- Host architecture: x64.
- Registry reports display version 25H2, build 26200.9457.
- Git is available.
- Rust 1.99.1 and Cargo 1.99.1 are installed through Rustup, using the minimal stable `x86_64-pc-windows-msvc` toolchain.
- `C:\Users\Administrator\.cargo\bin` is on the persistent user PATH, making Rust available across projects in new terminals.
- The existing Visual Studio Build Tools 2019 C++ compiler and Windows SDK were sufficient: a direct Rust compilation and an offline Cargo build both produced runnable executables.
- Adapter inspection through PowerShell CIM was initially denied in the restricted session. The implemented CLI subsequently read real counters without elevation and identified Wi-Fi (interface 11) as the operationally up IPv4 default-route candidate.

Rust setup is complete; no UI framework has been installed. Reopen existing terminals to pick up the updated PATH. Verify the installation with `rustc --version`, `cargo --version`, and `rustup show active-toolchain`.

## Measurement boundaries

Adapter totals measure interface traffic and do not identify the application responsible. OS-attributed application records may be delayed, partial, or unavailable. Neither source guarantees agreement with carrier billing, and DataTrace cannot recover usage from before monitoring began.

Usage history stays local. The MVP excludes packet payload inspection, remote telemetry, application blocking, and kernel drivers.

Cumulative counters may include traffic from before DataTrace started. Only consecutive validated samples produce deltas. A reconnect that completes entirely between polls, with unchanged identity and nondecreasing counters, cannot be detected by this polling PoC. Traffic during a detected sampling gap is deliberately omitted from deltas. Do not sum virtual, loopback, and physical interfaces as a single device total because traffic can be counted on multiple interfaces.

## API references

- [GetIfTable2](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-getiftable2)
- [GetIpForwardTable2 and table layout](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/ns-netioapi-mib_ipforward_table2)
- [Microsoft Rust Windows bindings](https://github.com/microsoft/windows-rs)
