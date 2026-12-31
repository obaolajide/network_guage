# Text cleanup

The user requested less text. This follow-up removes the tray subtitle, saved-measurement caption and chart sampling paragraph; suppresses routine measurement/paused explanations already conveyed by the readouts and controls; and shortens headings, rate strings, identity labels and Windows accounting notes. Periods, profiles, UTC windows, coverage gaps, cached-result labels and actionable errors remain available. The original collection, history, session, refresh and tray behavior is preserved.

Removed static text controls 201, 208 and 225 and their now-unused layout/traversal entries. Reclaimed their space rather than leaving empty bands: the app table starts 52 logical pixels higher at restored size. Compact chart sizing retains room for the legend and rate labels. No interactive controls or measured metrics were removed.

Validation: all 27 desktop tests passed, including measured-zero versus unavailable-rate regressions. Offline optimized build succeeded. Real native windows checked at captured sizes 1026 by 853 and 856 by 780. Pointer Pause showed dashes and the Paused indicator; keyboard Space showed Resuming, then normal rates. The final copy uses "may lag" rather than asserting every Windows result is delayed. The preview used `target/validation/ui-copy-data` and was exited normally.

Frozen patch: `target/ui-design/copy-cleanup.patch`, affecting only `src/desktop.rs` and `src/ui_presentation.rs`. Exact baseline copies are `target/ui-copy-baseline-desktop.rs` and `target/ui-copy-baseline-presentation.rs`. `git apply --check --ignore-space-change target/ui-design/copy-cleanup.patch` passes against root. Use this patch rather than copying the worktree's Cargo, resources or packaging; main is preparing 0.1.2 metadata independently.

The UI work remains isolated on `ui`. Root source and the installed app were left for main's integration and release workflow. Runtime error injection, enlarged Windows text and additional DPI transitions were not exercised in this copy-only pass; unrecognized error/recovery messages pass through the presentation helper unchanged. No performance claim is made.

## Integrated release

The frozen patch is now integrated in main as 0.1.2. The collector worker, app totals/sort loop, command handlers and lifecycle were verified unchanged. All 44 test invocations passed, both packages rebuilt, and the installed executable matched the release hash. Installation preserved saved history exactly with integrity `ok`; the app restarted and its reduced text, larger table area and live readouts were inspected in the installed native window.
