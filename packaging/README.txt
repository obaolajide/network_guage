DataTrace 0.1.2 - Windows 11 x64

Open DataTrace.exe. No Rust, SQLite, or browser runtime installation is required.

BACKGROUND RECORDING
Minimize or close the window to keep recording in the Windows notification area.
Click the DataTrace tray icon to restore the window. Right-click it for Show or
Exit (stop recording), or use Exit app in the window. The icon may be inside
the hidden-icons overflow. Opening DataTrace again restores the running app.
Start directly in the tray with: DataTrace.exe --background
Pause still stops local recording. Exit, sign-out, shutdown, and sleep stop
collection; gaps are excluded rather than estimated. This is a user-session
tray app, not a Windows service. It cannot collect while the PC is asleep.
If Windows cannot create the tray icon, the window stays available instead.

INSTALLATION
The setup executable installs for the current user without administrator access.
Start at sign-in and a desktop shortcut are optional installer choices.
For portable use, extract the ZIP and open DataTrace.exe.
Before updating, right-click the tray icon and choose Exit.

HISTORY
Default window: last 24 hours. Records are retained for seven days.
This session queries only measured session intervals for the selected network.
App download and upload totals refresh every 10 seconds in that view and are
sorted by their combined total, highest first. Windows accounting can be delayed;
an empty session report does not prove zero traffic. Pauses and gaps are excluded.
Wi-Fi measurements are grouped by network name (SSID); identical names share a
record. The history selector changes measured totals. Live rates, the chart,
and Windows application records describe the current connection.
Data is stored at %LOCALAPPDATA%\DataTrace\history.sqlite3.
Uninstalling the app preserves history. Delete history in the app to erase it.

This release is unsigned. Installer and executable SHA-256 hashes are supplied
in SHA256SUMS.txt alongside the release artifacts.
