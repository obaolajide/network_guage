# Live per-app download/upload speeds with a resizable pop-out usage panel

## Problem

DataTrace currently shows measured adapter rates alongside Windows-reported app usage for a requested time window. The app records can arrive late. Users need to see what each app is downloading and uploading as traffic happens, and need more space to inspect the apps table.

For example, selecting Brave should show its current download and upload speeds, while a separate totals view shows how much it has downloaded and uploaded during the selected period or session.

## Requested behavior

### Live per-app traffic

- Show separate download and upload speeds for every app, using clearly labeled B/s, KB/s, MB/s or GB/s as appropriate.
- Group traffic from an app's multiple processes under a consistent app identity, without combining unrelated executables merely because they share a filename.
- Refresh at a documented near-real-time cadence, targeting approximately once per second when supported by the collector.
- Default to descending combined download + upload speed in live mode. Preserve useful row selection as rates change.
- Keep measured zero distinct from missing, stale, unsupported or inaccessible data.
- Evaluate and validate a suitable per-app collector. Polling delayed historical Windows accounting more frequently must not be presented as live measurement. Document any permissions and accounting limitations; do not silently elevate privileges.

### Switch between totals and live speeds

- Add an obvious mode switch to the apps panel: **Usage totals** / **Live speeds**.
- Totals mode shows Downloaded, Uploaded and Total for the selected period/session.
- Live mode shows Download/s, Upload/s and Combined/s for the current measurement interval; historical period selectors must not imply that these rates describe a historical window.
- Keep the existing descending combined-byte ordering in totals mode, with sorting options appropriate to each mode.
- Preserve session reset, pause/resume, network scope, gaps and stale-result protection. Do not mix rate values with accumulated byte totals.

### Expandable and detachable apps panel

- Let users enlarge the embedded apps panel and pop it out into a separate native window.
- Support resizing, maximizing, full-screen viewing and returning to the embedded panel. Provide an obvious way to leave full screen, including Escape.
- Support different screen sizes, Windows snapping, moving between monitors and DPI changes. Preserve usable columns/scrolling at small sizes and keep restored window bounds on an available screen.
- Both views share the same state and collector. Opening a pop-out must not start duplicate measurement or double-count data.
- Closing the pop-out returns to the main panel without stopping background monitoring.
- Keep the interface concise, with keyboard-accessible controls and source/freshness information where it affects interpretation.

## Acceptance criteria

- [ ] A controlled Brave transfer shows changing app-specific download and upload rates, rather than adapter-wide speeds or delayed historical totals labeled as live.
- [ ] Validate known download/upload transfers, idle traffic, multiple app processes, process exit, and TCP/UDP coverage where supported. Record measurement scope, overhead and observed error instead of claiming unqualified billing accuracy.
- [ ] Switching modes changes the displayed quantities and units correctly; existing totals are retained.
- [ ] Combined-usage sorting works in both modes without losing the selected app unnecessarily.
- [ ] The panel can be enlarged, detached, resized, maximized, viewed full screen and docked back.
- [ ] Multi-monitor/DPI changes and small screens do not strand controls or windows off-screen.
- [ ] Embedded and pop-out views agree and do not duplicate collection.
- [ ] Pause/resume, session reset, network changes and background recording continue to work.
- [ ] Missing/stale data and permission failures remain visible and are never fabricated as zero traffic.
