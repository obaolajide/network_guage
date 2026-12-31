# Windows release

DataTrace 0.1.2 targets Windows 11 x64. The installer and portable executable embed SQLite and need no Rust or browser runtime on the destination computer. This build is unsigned.

Run `packaging/package.ps1` from PowerShell 7. It builds the release executable, creates the portable ZIP, compiles the Inno Setup installer, and writes SHA-256 checksums under `dist/release`. The default compiler path is `target/packaging-tools/inno/ISCC.exe`; pass `-Compiler <path-to-ISCC.exe>` to use another installation. The packaging tool used here was Inno Setup 7.1.1, downloaded from its official release and verified with a valid Pyrsys B.V. signature. Observe the compiler's license for your intended use.

The setup installs for the current user, with optional desktop and sign-in shortcuts disabled by default. The sign-in shortcut passes `--background`. Close DataTrace through its tray Exit command or Exit app before updating. Uninstall retains `%LOCALAPPDATA%/DataTrace/history.sqlite3`; deleting history is a separate action inside the app.

## Background verification on 14 December 2026

- Closing the window removed it from the open-window list while SQLite samples rose from 407 to 415; valid measured intervals rose from 403 to 411. Opening the shortcut again restored the same window and process.
- A direct `--background` launch used an isolated database under `target/validation/background-runtime-data`. At the initial checkpoint it had five samples and four valid intervals, then continued to 36 samples. Restoring the same instance and clicking Exit app returned process exit code 0; SQLite `integrity_check` returned `ok`.
- Hidden-start testing exposed a Windows Runtime activation-factory lifetime crash. The desktop now keeps its multithreaded runtime initialized for the full application lifetime, while each worker balances its own initialization. The repeat hidden-start test above succeeded with that correction. Controls are explicitly laid out before hidden collection starts.
- The final installer was run silently into `target/validation/installed-app`, with optional startup and desktop tasks disabled. Its executable matched the release SHA-256 and reported version 0.1.0; the sign-in shortcut was absent. Launching the installed background shortcut produced a process with no visible main window while samples rose from 649 to 658. Opening the executable restored that instance. Extracting the portable ZIP produced an executable matching the release hash as well.
- The uninstaller invokes `DataTrace.exe --exit` and waits for the existing instance to end. A final isolated install/background/uninstall run saved five samples, returned exit code 0 from both app and uninstaller, removed the executable, and retained all five samples with SQLite integrity `ok`. The app also accepts Windows session-end shutdown messages.
- All 36 test invocations passed after the runtime change. A real sign-out/sign-in, Explorer restart, overnight recording, and an independent clean Windows machine remain untested.

Background recording means the tray app runs in the current user session while the PC is awake. Pause, Exit, sign-out, shutdown, and sleep stop measurement; unavailable intervals are excluded.

## Version 0.1.1

The installer and portable ZIP under `dist/release` include the completed UI refinement, corrected session app-usage window, automatic session refresh, reset/network generation checks, and consistent descending total-usage ordering. The combined release passed 44 test invocations and was installed after the UI handoff and the user's approval. The installed executable matched the combined release hash. Installation preserved all 42,935 samples, 42,872 measured intervals, and eight saved app reports exactly; SQLite integrity remained `ok`.

The installed app was restarted as DataTrace 0.1.1 and left recording with This session selected. Its native controls showed the new total-first summary and a minutes-long app query; Brave appeared with session-only download/upload figures in descending combined-usage order. A restart starts a fresh session; saved history remains available.

## Version 0.1.2

Integrated the frozen text-cleanup patch from the UI worktree. Repeated captions and routine notes are removed, labels are shorter, and the app table has more space. Session collection, sorting, command handling and application lifecycle remain unchanged. The combined source passed all 44 test invocations and rebuilt both the installer and portable ZIP.

The installed executable was updated to 0.1.2, verified against the release hash, and restarted. Installation preserved exactly 55,695 samples, 55,193 measured intervals and 11 app reports; schema stayed at 2 and integrity was `ok`. The installed native window was inspected with the concise labels and live counters. The review is retained in `UI_COPY_REVIEW.md`.
