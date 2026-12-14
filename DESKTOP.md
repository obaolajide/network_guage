# DataTrace desktop preview

All desktop work is on the `ui` branch, including the small shared-collector refactor needed to return owned application-usage records to the interface.

## Design

The palette comes from the [user-supplied Color Hunt reference](https://colorhunt.co/palette/f4be38edda5e71951e587529): `#F4BE38`, `#EDDA5E`, `#71951E`, and `#587529`. Warm neutral surfaces keep the page quiet; olive marks download traffic and primary actions, and gold marks upload traffic. The window uses Segoe UI, standard Windows controls, a native title bar, and a matching app icon.

This app uses Rust and Windows controls directly, with bundled SQLite through `rusqlite` for local persistence. It requires no Tauri shell, JavaScript toolchain, browser runtime, cloud service, or separate SQLite installation. The original DOCX references are unchanged.

## Behaviour

- The cards default to saved, measured usage in the last 24 hours. The selector also offers the last hour, last seven days, and this session. Historical totals include only valid recorded intervals for one adapter; they do not display lifetime counters as usage for the selected period.
- The coverage label identifies when recorded intervals start. Newly installed DataTrace cannot reconstruct adapter measurements from before collection started. Gaps, paused periods, and intervals straddling the requested boundary are excluded; a 24-hour selection does not imply 24 hours of uninterrupted coverage.
- Live rate labels and the recent-interval chart remain separate from the selected-period totals. The chart is live, not a reconstructed chart of the entire historical period.
- Automatic mode chooses the first operational adapter with a reported default route. This is a route candidate, not an Internet reachability check. The selector also allows an explicit adapter.
- Adapter changes start a new session. An unavailable manually selected adapter is not silently replaced.
- Pause stops measurement accumulation and local sample writes. Resume establishes a fresh baseline. Traffic while paused or across an invalid sampling gap is not estimated. Windows app accounting continues independently of this app's pause button.
- Reset session clears only this window's in-memory session totals and chart. It does not delete saved usage or Windows accounting records. Choose This session to view session totals.
- Delete history is a separate action that asks for confirmation before deleting local samples, measured intervals, and saved app-report snapshots. It does not modify Windows accounting records. Monitoring then begins a new saved history.
- The chart contains up to 60 measured sampling intervals, with gaps left blank. It is not a saved timeline or a guaranteed two-minute wall-clock history.
- App usage is queried in a background worker for the current Windows Internet profile over the selected one-hour, 24-hour, or seven-day window. This session has no OS-attributed equivalent and shows an explicitly labelled 24-hour Windows report. The actual profile and UTC query window are displayed separately from the live adapter selection.
- App labels distinguish OS display names from labels derived from attribution IDs. Selecting a row exposes its full Windows identity. The aggregate-versus-attributed difference remains explicit.
- Refresh apps runs initially and when the selected period changes, and can be requested manually. A failed fresh query may fall back to a stored report of the same requested duration; saved results retain their original profile/window and are labelled as saved. Overlapping reports are stored as snapshots, never summed. An error exposes a retry action, and previous records retain their original window.
- Console and UI values use decimal B/KB/MB/GB units. Collectors retain exact bytes.

Nothing is uploaded by the application. There is no tray mode, installer, app blocking, packet inspection, or automatic startup in this version. Keep the app open or minimized for recording; closing it stops collection.

## Local storage

History is stored at `%LOCALAPPDATA%\DataTrace\history.sqlite3`, with SQLite WAL/SHM sidecars while open. `DATATRACE_DATA_DIR` can override the directory for an isolated test or portable setup. Exact cumulative counters and OS record byte counts are retained as decimal integers, and measured deltas are summed as integers.

The collector stores operational default-route candidates plus an explicitly selected adapter. Queries filter by one adapter GUID so virtual layers are not added together. Samples and report snapshots older than seven days are pruned on startup and approximately hourly while running. Snapshots retain their own requested historical windows; they are not continuous per-process accounting.

An OS-held file lock prevents two app instances from recording into the same history directory. A crash releases the lock automatically. There is no measurement bridging across app restarts: stored history survives, while the new process establishes its own live baseline. Failures to read/write history are displayed as unavailable rather than zero usage.

## Build and run

The stable Rust MSVC toolchain, C++ linker, Windows SDK, and SQLite dependencies are required. Dependencies have been downloaded and cached on this machine:

```powershell
cargo test --features desktop --locked --offline
cargo build --release --features desktop --bin datatrace-desktop --locked --offline
.\target\release\datatrace-desktop.exe
```

The Windows SDK resource compiler embeds the icon, common-controls manifest, per-monitor DPI awareness, and an `asInvoker` privilege declaration. The app does not request administrator rights. Some restricted execution environments can still deny Windows attribution queries; those errors remain visible.

The current portable `dist\DataTrace.exe` can be opened directly. It is a standalone executable for Windows x64 with embedded SQLite, not an installer or signed public release. The older preview is preserved as `dist\legacy\DataTrace-preview.exe`. The intermediate `dist\native\DataTrace.exe` build was used for isolated testing.

## Validation

The initial native window was opened and visually inspected on the target computer. It showed real changing adapter counters, a live chart, 26 OS-attributed application records, their requested UTC window, and the aggregate discrepancy. The accessibility tree exposed metric text, buttons, the adapter selector, table headers, and all application rows. Keyboard Tab navigation and Space activation verified Pause and Resume, including the fresh-baseline state.

The automated desktop build runs the existing collector tests plus session-model regressions for switching adapters, pause/resume, and missing manual selections. These are distinct from physical reconnect or sleep/resume tests, which remain outstanding from the CLI validation.

Window resizing, final pointer interactions, and release-build visual checks are recorded below when completed. Screen reader behaviour beyond the inspected accessibility tree, multiple-monitor DPI transitions, and long-duration monitoring have not been proven by these checks.

## History implementation validation on 14 December 2026

The release was launched with an isolated database under `target/validation/desktop-history-data`. The native controls exposed Last 24 hours as the default, real measured totals, live rates, a coverage start timestamp, and 23 Windows app records with an exact 24-hour query window. Switching to Last hour produced a one-hour Windows query and 13 records. Restarting the app retained recorded usage while the live sampler established a fresh baseline.

Database regression tests cover exact counter preservation, adapter/time-window filtering, reopening a database, overlapping attribution snapshots, retention, deletion, and failed-batch rollback. Physical reconnect, sleep/resume, complete overnight coverage, and Windows Settings attribution reconciliation remain unverified.

The final packaged executable was inspected at restored and maximized sizes; the full first app-name column and period selector rendered cleanly after layout. Pause was checked against the actual SQLite file: the saved sample count stayed at 66 during a four-second paused interval. Resume increased it from 67 to 69 in four seconds, and the first resumed record was a new baseline. The final test run passed 30 invocations across binaries (6 CLI, 7 attribution, 17 desktop, including shared tests). Final-window checks used `target/validation/desktop-final-data`, keeping test data separate from the normal user history directory.
