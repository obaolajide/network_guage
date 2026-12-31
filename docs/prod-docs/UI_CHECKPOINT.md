# UI work checkpoint

## Current integrated release 0.1.2

The completed native UI presentation and text-cleanup patches are integrated into `main` with the session app-usage correction, Wi-Fi-specific saved totals, tray operation and installer. Root changes remain uncommitted. The independent UI worktree under `target/ui-design` remains available; integrate future changes as scoped patches rather than overwriting current core files.

The installed app at `%LOCALAPPDATA%\Programs\DataTrace\DataTrace.exe` is 0.1.2 and has been restarted after the text cleanup completed. The installed file matched the combined release hash. Saved history was unchanged through installation: 55,695 samples, 55,193 intervals, 11 app reports, schema 2, integrity `ok`. It is recording; this restart starts a new in-memory session.

This session queries only valid measured session intervals for the selected adapter/network, refreshes app figures every ten seconds, excludes pause/gap intervals, and never falls back to a 24-hour historical report. App records are sorted by download plus upload bytes, descending. Windows per-app accounting can still arrive late. Combined validation passed 44 test invocations (7 CLI, 10 attribution, 27 desktop).

Current packages are `dist/release/DataTrace-0.1.2-windows-x64-setup.exe` and `dist/release/DataTrace-0.1.2-windows-x64.zip`, with checksums alongside. `dist/DataTrace.exe` is the matching portable copy. UI review and remaining display-test limitations are in `UI_DESIGN_REVIEW.md` and `UI_COPY_REVIEW.md`; installation and background validation are in `PACKAGING.md`.

## Previous checkpoint 14 December 2026

Work resumed on `ui`. The app remains native Rust using Windows controls and preserves the supplied palette. SQLite history, seven-day retention, app-report snapshot caching, one-writer locking, explicit coverage/error labels, a shared period selector (default Last 24 hours), and a separate confirmed Delete history action are implemented. Reset session retains its original in-memory meaning.

Current portable artifact: `dist/DataTrace.exe` (2,241,536 bytes). Earlier preview: `dist/legacy/DataTrace-preview.exe`. The intermediate `dist/native/DataTrace.exe` was used for initial isolated checks.

Tests passed: 6 CLI, 7 attribution, 17 desktop invocations. Real-window checks verified default 24-hour selection, a one-hour app query, recorded coverage, restored/maximized layout, and SQLite writes stopping/resuming with Pause/Resume. Restart persistence and nonoverlapping report accounting have database regressions. Test data lives under `target/validation/desktop-history-data` and `target/validation/desktop-final-data`.

Changes remain uncommitted in the shared `ui` working tree. Do not discard the earlier UI draft. The `ui` chat contributed `src/ui_presentation.rs`; main integrated it and retained persistence/core ownership. No tray mode, installer, automatic startup, full overnight test, physical reconnect/sleep test, or Windows Settings attribution reconciliation is complete. Keep the app open or minimized to record.

## Previous checkpoint 10 November 2026

Paused at the user's request on 10 November 2026. Current branch: `ui`.

## Saved work

- Native Rust Windows desktop GUI, using the supplied palette: `#F4BE38`, `#EDDA5E`, `#71951E`, `#587529`.
- Session download/upload/combined totals with automatic B/KB/MB/GB units, live traffic chart, adapter selection, Pause/Resume, Reset session, and application usage with manual refresh.
- Shared attribution collector now returns owned records to both CLI and GUI. OS history remains separate from session measurements.
- Embedded icon, standard Windows controls, per-monitor DPI manifest, and as-invoker execution.
- Documentation: `DESKTOP.md` and updated `README.md`.
- Latest optimized portable build: `dist/DataTrace.exe` (346,112 bytes). Source build: `target/release/datatrace-desktop.exe`.
- All desktop-feature test invocations passed: main CLI 6, attribution CLI 7, desktop 13 (some shared tests run in more than one binary).
- The release includes chart-legend spacing, narrower table columns, compact layout, and retention of the previous app-record time window when refresh fails.

## Verification completed

- Initial native window visually inspected with real counters, chart, and application records.
- Accessibility tree exposes metrics, buttons, selector, headers, and records.
- Tab navigation and Space activation verified Pause and Resume with a fresh baseline.
- Optimized executable built offline and opened. Current Windows records returned 30 attribution buckets during the latest release run.

## Resume here

1. Review Git status; UI changes are saved in the working tree but not yet committed. Keep all UI work on `ui`.
2. Complete final pointer and compact-resize checks. Two DataTrace windows were present: the old debug preview and the portable release. Screen captures appeared to include the overlapping preview, so avoid treating those images as proof of the final release layout.
3. The attempts to close only the old debug preview were not executed: automatic permission review timed out twice. It may still be running. Do not interrupt any unrelated user application.
4. Verify table first-column rendering and absence of unnecessary horizontal scrolling in an unobscured release window.
5. Consider surfacing `Snapshot.route_warning` explicitly in the GUI. Also distinguish valid zero-rate chart samples from the initial waiting state in the scale label.
6. Update `DESKTOP.md` with final interaction results and commit the UI checkpoint on `ui` when work resumes.

No persistent SQLite history, installer, tray mode, or automatic startup is implemented. Physical reconnect, sleep/resume, and multi-monitor DPI transitions remain unverified.
