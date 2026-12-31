# DataTrace desktop preview

The desktop app and shared collector are on the `main` branch.

## Design

The palette comes from the [user-supplied Color Hunt reference](https://colorhunt.co/palette/f4be38edda5e71951e587529): `#F4BE38`, `#EDDA5E`, `#71951E`, and `#587529`. Warm neutral surfaces keep the page quiet; olive marks download traffic and primary actions, and gold marks upload traffic. The window uses Segoe UI, standard Windows controls, a native title bar, and a matching app icon.

The completed 0.1.1 design uses one total-first summary with quieter download/upload breakdowns. Live rates sit beside the chart, upload uses a darker dashed gold line, filters have persistent labels, and metadata wraps within the native layout. Refresh is beside application usage, and keyboard traversal follows the visible reading order. The minimum outer height is 780 logical pixels. See [UI_DESIGN_REVIEW.md](UI_DESIGN_REVIEW.md) for the presentation handoff and verification limits.

The 0.1.2 copy cleanup removes the subtitle and repeated measurement captions, shortens routine labels and notes, and moves the table upward for more visible app rows. Periods, profile/window details, coverage gaps and actionable errors remain visible. Rates still distinguish measured zero from unavailable data. See [UI_COPY_REVIEW.md](UI_COPY_REVIEW.md).

This app uses Rust and Windows controls directly, with bundled SQLite through `rusqlite` for local persistence. It requires no Tauri shell, JavaScript toolchain, browser runtime, cloud service, or separate SQLite installation. The original DOCX references are unchanged.

## Behaviour

- The cards default to saved, measured usage in the last 24 hours. The selector also offers the last hour, last seven days, and this session. Historical totals include only valid recorded intervals for the selected network; they do not display lifetime counters as usage for the selected period.
- The connection badge shows the connected Wi-Fi name (SSID). Wi-Fi measurements are stored separately by that name, including when reconnecting later or using another adapter. Networks with the same SSID share a record; this does not distinguish routers with identical names. Non-Wi-Fi measurements remain grouped by adapter.
- The history selector below the chart defaults to the current connection. Choose a saved network to view its measured totals for the selected time window. Live rates, the chart, and Windows application records continue to describe the live connection; the history selector affects the saved total cards. It is disabled for This session.
- Switching Wi-Fi names starts a fresh baseline and session, excluding the interval spanning the switch. If Windows cannot supply the name, records are explicitly labeled as network name unavailable and kept apart from identified Wi-Fi records. Earlier records are preserved as older history with the network unknown; they cannot be retrospectively assigned to an SSID.
- The coverage label identifies when recorded intervals start. Newly installed DataTrace cannot reconstruct adapter measurements from before collection started. Gaps, paused periods, and intervals straddling the requested boundary are excluded; a 24-hour selection does not imply 24 hours of uninterrupted coverage.
- Live rate labels and the recent-interval chart remain separate from the selected-period totals. The chart is live, not a reconstructed chart of the entire historical period.
- Automatic mode chooses the first operational adapter with a reported default route. This is a route candidate, not an Internet reachability check. The selector also allows an explicit adapter.
- Adapter changes start a new session. An unavailable manually selected adapter is not silently replaced.
- Pause stops measurement accumulation and local sample writes. Resume establishes a fresh baseline. Traffic while paused or across an invalid sampling gap is not estimated. Windows app accounting continues independently of this app's pause button.
- Reset session clears this window's in-memory totals, chart, session app-query intervals, and old app rows. It does not delete saved usage or Windows accounting records. Choose This session to view session totals.
- Delete history is a separate action that asks for confirmation before deleting local samples, measured intervals, and saved app-report snapshots. It does not modify Windows accounting records. Monitoring then begins a new saved history.
- The chart contains up to 60 measured sampling intervals, with gaps left blank. It is not a saved timeline or a guaranteed two-minute wall-clock history.
- App usage is queried in a background worker for the current Windows Internet profile over the selected one-hour, 24-hour, or seven-day window. This session instead queries only the selected adapter/network's valid measured session intervals, excluding pauses and sampling gaps. Reset and adapter/Wi-Fi changes start a new session and discard stale query results. Session queries never substitute a 24-hour or cached historical report. The actual profile and UTC range are displayed; a range with gaps contains only the included measured intervals.
- App labels distinguish OS display names from labels derived from attribution IDs. Selecting a row exposes its full Windows identity. The aggregate-versus-attributed difference remains explicit.
- App records are always sorted by downloaded plus uploaded bytes, descending, with stable attribution-ID tie ordering. This applies to fresh, merged-session, and cached reports. Session reports refresh automatically every ten seconds; Windows accounting can still arrive late, and empty reports are explicitly described as waiting for Windows records rather than proof of zero traffic.
- Refresh apps runs initially and when the selected period changes, and can be requested manually. For historical periods only, a failed fresh query may fall back to a stored report of the same requested duration; saved results retain their original profile/window and are labelled as saved. Overlapping reports are stored as snapshots, never summed. Session results combine disjoint measured windows by full attribution ID. An error exposes a retry action, and previous records from the same session retain their original window.
- Console and UI values use decimal B/KB/MB/GB units. Collectors retain exact bytes.

Nothing is uploaded by the application. Minimize or close the window to keep recording in the notification area. Click the tray icon, choose Show DataTrace, or open the shortcut again to restore the running instance. Choose Exit in the tray menu or Exit app in the window to stop recording. If the tray cannot be created, the window stays accessible and closing it exits. Explorer restarts trigger tray re-registration, with the window restored if that fails.

`DataTrace.exe --background` starts directly in the notification area. The installer offers an unchecked option to start this way at Windows sign-in. This is a per-user tray application: it records while the user session runs and the computer is awake; it is not a service and cannot measure during sleep, sign-out, or shutdown. There is no packet inspection or app blocking.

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

The current portable `dist\DataTrace.exe` can be opened directly. Versioned release artifacts are under `dist\release`: a Windows x64 installer, a portable ZIP, and `SHA256SUMS.txt`. The installer installs to `%LOCALAPPDATA%\Programs\DataTrace` without administrator access; desktop and sign-in shortcuts are optional. Uninstall preserves saved usage history. Releases are unsigned. Rebuild using `packaging\package.ps1` with the Inno Setup compiler; see [PACKAGING.md](PACKAGING.md). The older preview is preserved as `dist\legacy\DataTrace-preview.exe`.

## Validation

The initial native window was opened and visually inspected on the target computer. It showed real changing adapter counters, a live chart, 26 OS-attributed application records, their requested UTC window, and the aggregate discrepancy. The accessibility tree exposed metric text, buttons, the adapter selector, table headers, and all application rows. Keyboard Tab navigation and Space activation verified Pause and Resume, including the fresh-baseline state.

The automated desktop build runs the existing collector tests plus session-model regressions for switching adapters, pause/resume, and missing manual selections. These are distinct from physical reconnect or sleep/resume tests, which remain outstanding from the CLI validation.

Window resizing, final pointer interactions, and release-build visual checks are recorded below when completed. Screen reader behaviour beyond the inspected accessibility tree, multiple-monitor DPI transitions, and long-duration monitoring have not been proven by these checks.

## History implementation validation on 14 December 2026

Wi-Fi history update: 36 test invocations passed across the three binaries (7 CLI, 7 attribution, 22 desktop). New regressions cover switching SSIDs on one adapter, session reset, distinct saved totals across restart, the same SSID on another adapter, preserving version-one records without assigning an SSID, and opening history while another connection holds a write transaction. The final release displayed the actual connected SSID, its saved-history choice, and retained totals after restart. Windows application reports saved successfully after removing schema writes from ordinary database opens. A physical switch between two real access points remains unverified.

The release was launched with an isolated database under `target/validation/desktop-history-data`. The native controls exposed Last 24 hours as the default, real measured totals, live rates, a coverage start timestamp, and 23 Windows app records with an exact 24-hour query window. Switching to Last hour produced a one-hour Windows query and 13 records. Restarting the app retained recorded usage while the live sampler established a fresh baseline.

Database regression tests cover exact counter preservation, adapter/time-window filtering, reopening a database, overlapping attribution snapshots, retention, deletion, and failed-batch rollback. Physical reconnect, sleep/resume, complete overnight coverage, and Windows Settings attribution reconciliation remain unverified.

The final packaged executable was inspected at restored and maximized sizes; the full first app-name column and period selector rendered cleanly after layout. Pause was checked against the actual SQLite file: the saved sample count stayed at 66 during a four-second paused interval. Resume increased it from 67 to 69 in four seconds, and the first resumed record was a new baseline. The final test run passed 30 invocations across binaries (6 CLI, 7 attribution, 17 desktop, including shared tests). Final-window checks used `target/validation/desktop-final-data`, keeping test data separate from the normal user history directory.

## Version 0.1.1 session app-usage correction

The old This session view incorrectly retained a 24-hour app report. It now queries disjoint valid measured intervals for the session's adapter and Wi-Fi name, merges full attribution IDs, and sorts by combined received/sent bytes. Automatic refresh uses a ten-second cadence; old responses are rejected after a reset, network switch, or period change. A historical cache cannot satisfy a session query.

All 44 test invocations passed (7 CLI, 10 attribution, 27 desktop), including combined-usage sorting with ties and large counters, disjoint range validation/merging, pause/read-failure gaps, session resets, and network changes while paused. The isolated native release under `target/validation/session-app-data` showed a minutes-long query window and Brave at 117.75 KB received / 101.72 KB sent; the 24-hour report for the same connection had shown 805.08 MB / 63.55 MB. The window advanced automatically on later reads. This verifies session scoping and refresh, not exact real-time reconciliation: Windows accounting remains potentially delayed and partial, and measurement cards continue to use independent adapter counters.
