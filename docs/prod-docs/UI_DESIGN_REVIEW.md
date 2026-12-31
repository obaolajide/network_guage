# DataTrace design refinement

Applied the user-supplied `C:/Users/Administrator/Documents/designer/unslop-ai-design/SKILL.md` to the native desktop surface. The isolated checkout is `target/ui-design`, on branch `ui`. The root checkout remains the main chat's property. The current main source, dependencies, native resources, runtime guard, tray and session fixes were copied as a compatibility baseline; the UI contribution is the presentation-only patch below.

## Changes

| Component | Rules | Result |
| --- | --- | --- |
| Usage summary | C01, S02, C08 | One summary surface, prominent total on the left, quieter download/upload breakdowns. Removed three competing card frames. |
| Live measurements | S03, S06 | Live rates moved into the chart header; saved/session totals retain distinct captions and selected-window context. |
| Filters and actions | S05, C06, S10 | Persistent Usage window, Live adapter and Saved network labels. Refresh sits beside application usage. Native controls, IDs and handlers preserved. |
| Typography and metadata | C05, S01, S12 | Larger 13 px supporting text, consistent DPI font mapping, more space for source/coverage/error text and wrapped footers. |
| Chart | S06, S01 | Reduced grid framing, solid green download and dashed darker-gold upload. Isolated samples remain visible; gaps remain unconnected. Original brand palette remains the basis; upload ink is a darker gold shade for contrast on white. |
| Interaction | A07, S10 | Stable button widths, visible keyboard focus, secondary pressed feedback and native Tab order matching the visual sequence. Static text is also ordered with its related controls for accessibility traversal. |

## Validation

- `cargo test --offline --features desktop --bin datatrace-desktop --manifest-path target/ui-design/Cargo.toml --target-dir target/ui-design-build`: 27 passed.
- Offline optimized Windows release build succeeded. The final executable is `target/ui-design-build/release/datatrace-desktop.exe`.
- Real Windows release rendering inspected at restored size (captured 1026 by 853), compact size (856 by 780), and maximized (1920 by 1032). Coverage wrapped at compact width without overlapping the history/Exit buttons; the table retained native scrolling and full columns.
- Pointer Pause showed no current measurement and Monitoring paused. Keyboard Space resumed with a fresh baseline. Tab from Pause reached Usage window, then Live adapter. Refresh updated the UTC result window in place without moving its button.
- The final source additionally puts static labels into the same native traversal sequence; interactive Tab order is unchanged by this final refinement. The final source passed the 27-test suite and release build.
- Test history was isolated in `target/validation/ui-design-data`; the preview was exited normally. No installed executable, root source, root release package or user's history was replaced by this chat.
- `git apply --check --ignore-space-change target/ui-design/presentation.patch` passed against the root source. This option accommodates the repository's Windows line-ending conversion.

## Handoff

Presentation patch: `target/ui-design/presentation.patch` (only `src/desktop.rs`). Baseline copy: `target/ui-design-handoff-baseline.rs`. Normalized UTF-8 baseline SHA-256: `cd8078e078686abef85a4f38bb83c911aaae5ff0fbde0cd35b6d2848ebedc8d4`.

The main chat owns final integration, package checks and the separately authorized installation/restart. Apply the patch with `git apply --ignore-space-change target/ui-design/presentation.patch`; do not replace the complete root desktop source with the worktree file if core work has continued.

The minimum outer height is now 780 logical pixels (previously 720) so the larger metadata and table remain usable. No cosmetic animations were added. Collection, history schema, session windows, app requests, stale-response filtering, deletion confirmation, tray and lifecycle behavior are preserved.

Performance was not profiled. Enlarged Windows text, multiple-monitor DPI transitions, high-contrast mode and runtime error injection were not exercised. Source/error distinctions and sampler/session regressions remain covered by the existing automated suite; screenshots do not prove those paths.

## Combined release integration

The frozen presentation patch was applied to main after handoff. An exact source comparison confirmed that session clearing/synchronization, app queries, app rendering/order, event polling, command handling and application lifecycle logic were preserved. All 44 test invocations passed in the combined source, and the installer and portable ZIP were rebuilt as 0.1.1.

The combined executable was installed and restarted with user authorization. Its file hash matched the release, and installation left saved history unchanged with SQLite integrity `ok`. The installed native window exposed the total-first summary, named filters and application table. This session was selected and displayed a short query window and descending session app totals. Remaining visual/device limitations above still apply.
