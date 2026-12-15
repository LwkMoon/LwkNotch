; LwkNotch installer (Inno Setup 6). Per-user: no admin rights needed.
; Build: ISCC /DAppVersion=0.2.0 packaging\installer\lwknotch.iss
; Output: dist\LwkNotch-Setup-<version>.exe
;
; Silent install / update: LwkNotch-Setup-x.y.z.exe /VERYSILENT /SUPPRESSMSGBOXES /NORESTART

#ifndef AppVersion
  #define AppVersion "0.0.0"
#endif

[Setup]
AppId={{C955583E-B86E-4E90-B950-BE5A498F6D42}
AppName=LwkNotch
AppVersion={#AppVersion}
AppVerName=LwkNotch {#AppVersion}
AppPublisher=LwkMoon
AppPublisherURL=https://github.com/LwkMoon/LwkNotch
AppSupportURL=https://github.com/LwkMoon/LwkNotch/issues
AppUpdatesURL=https://github.com/LwkMoon/LwkNotch/releases
DefaultDirName={localappdata}\Programs\LwkNotch
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
OutputDir=..\..\dist
OutputBaseFilename=LwkNotch-Setup-{#AppVersion}
SetupIconFile=..\..\assets\lwknotch.ico
UninstallDisplayIcon={app}\lwknotch.exe
UninstallDisplayName=LwkNotch
VersionInfoVersion={#AppVersion}
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
; The app is closed by [Code] below (cleanly, so Windows' volume pop-up comes back).
CloseApplications=no
RestartApplications=no

[Tasks]
Name: "autostart"; Description: "Start LwkNotch with Windows"

[Files]
Source: "..\..\target\release\lwknotch.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\LwkNotch"; Filename: "{app}\lwknotch.exe"; Comment: "A notch for Windows that gets out of your way"

[Registry]
; The same value the app's own "Start with Windows" switch uses.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "LwkNotch"; ValueData: """{app}\lwknotch.exe"""; Tasks: autostart

[Run]
; The "Start LwkNotch now" box at the end of a normal install.
Filename: "{app}\lwknotch.exe"; Description: "Start LwkNotch now"; Flags: nowait postinstall skipifsilent
; A silent install (one-click update, winget upgrade) only starts it again if it was running.
Filename: "{app}\lwknotch.exe"; Flags: nowait; Check: ShouldRelaunch

[UninstallRun]
Filename: "{app}\lwknotch.exe"; Parameters: "--quit"; Flags: runhidden waituntilterminated; RunOnceId: "QuitApp"
Filename: "{app}\lwknotch.exe"; Parameters: "setup-claude --remove"; Flags: runhidden waituntilterminated; RunOnceId: "RemoveClaudeHooks"
; Anything still running (an old version, the volume pop-up watchdog) keeps the exe locked.
Filename: "{sys}\taskkill.exe"; Parameters: "/IM lwknotch.exe /F"; Flags: runhidden waituntilterminated; RunOnceId: "StopLeftovers"

[Code]
const
  RunKey = 'Software\Microsoft\Windows\CurrentVersion\Run';
  WindowClass = 'LwkNotchWindow';

var
  WasRunning: Boolean;

{ Close any running copy (installed or portable): first politely, so it can
  give Windows its volume pop-up back, then by force if it's an old version
  that doesn't know --quit. }
procedure StopRunningApp(Exe: String);
var
  Code: Integer;
begin
  WasRunning := FindWindowByClassName(WindowClass) <> 0;
  if FileExists(Exe) then
    Exec(Exe, '--quit', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/IM lwknotch.exe /F', '', SW_HIDE, ewWaitUntilTerminated, Code);
  Sleep(300);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  ExtractTemporaryFile('lwknotch.exe');
  StopRunningApp(ExpandConstant('{tmp}\lwknotch.exe'));
  Result := '';
end;

function ShouldRelaunch: Boolean;
begin
  Result := WizardSilent and WasRunning;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usPostUninstall then
    { Whether the installer or the app's own switch set it. }
    RegDeleteValue(HKEY_CURRENT_USER, RunKey, 'LwkNotch');
end;
