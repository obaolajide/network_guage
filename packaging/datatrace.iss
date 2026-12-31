#define AppVersion "0.1.2"
[Setup]
AppId={{8413E140-124A-4E99-9152-D11AEAD5C009}
AppName=DataTrace
AppVersion={#AppVersion}
AppPublisher=DataTrace
DefaultDirName={localappdata}\Programs\DataTrace
DefaultGroupName=DataTrace
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
OutputDir=..\dist\release
OutputBaseFilename=DataTrace-{#AppVersion}-windows-x64-setup
SetupIconFile=..\assets\datatrace.ico
UninstallDisplayIcon={app}\DataTrace.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
CloseApplicationsFilter=DataTrace.exe
RestartApplications=no
UninstallDisplayName=DataTrace

[Tasks]
Name: "desktopicon"; Description: "Create a desktop shortcut"; Flags: unchecked
Name: "startup"; Description: "Start DataTrace in the background when I sign in"; Flags: unchecked

[Files]
Source: "..\target\release\datatrace-desktop.exe"; DestDir: "{app}"; DestName: "DataTrace.exe"; Flags: ignoreversion
Source: "README.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\DataTrace"; Filename: "{app}\DataTrace.exe"
Name: "{group}\DataTrace in background"; Filename: "{app}\DataTrace.exe"; Parameters: "--background"
Name: "{autodesktop}\DataTrace"; Filename: "{app}\DataTrace.exe"; Tasks: desktopicon
Name: "{userstartup}\DataTrace"; Filename: "{app}\DataTrace.exe"; Parameters: "--background"; Tasks: startup

[Run]
Filename: "{app}\DataTrace.exe"; Description: "Open DataTrace"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\DataTrace.exe"; Parameters: "--exit"; Flags: runhidden waituntilterminated; RunOnceId: "StopDataTrace"

; Usage history is deliberately retained during uninstall.
