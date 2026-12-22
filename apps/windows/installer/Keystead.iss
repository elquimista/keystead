; Keystead's installer for Windows, made with Inno Setup (https://jrsoftware.org/isinfo.php)
; by scripts\package.ps1, beside the portable zip:
;
;   ISCC.exe /DVersion=0.50.0 /DFileVersion=0.50.0.0 /DArch=x64 /DSource=<published folder> /DOutputDir=<folder> Keystead.iss
;
; makes Keystead-<version>-windows-<arch>-setup.exe. It installs for the Windows user alone,
; without asking for an administrator, to %LOCALAPPDATA%\Programs\Keystead: the app as a
; folder, so it doesn't unpack itself to %TEMP% as the portable exe does, with a Start menu
; shortcut and an entry in Settings > Apps to uninstall it. The next version's setup installs
; over it, and one uninstaller removes every file each version put there. The account isn't
; in the app's folder but in %LOCALAPPDATA%\Keystead, so updating
; or uninstalling keeps it, as the portable exe does.
;
; A Keystead that's running, installed or portable, holds a mutex while it runs. Setup says so
; on its one page, Ready to Install, and once you choose Install, asks it to quit, as its
; notification icon's Quit does, which asks about anything being edited, and waits for it; the
; uninstaller does the same once you've said to remove it.
;
; With /DDev, and /DSource a Debug build's folder, it installs Keystead Dev instead, with its
; own name, folder and account, to try updating and uninstalling without touching Keystead's.

#ifndef Version
  #error Pass /DVersion, /DFileVersion, /DArch (x64 or arm64), /DSource and /DOutputDir: see the top of this file
#endif

#ifdef Dev
  #define AppTitle "Keystead Dev"
  #define AppGuid "{{136249A3-EED5-4C4E-ABDF-A5505166FCA1}"
  #define AppModelId "io.github.elquimista.Keystead.Dev"
  #define Icon "Keystead-Dev.ico"
#else
  #define AppTitle "Keystead"
  ; The same for every version, so each installs over the last: never change it.
  #define AppGuid "{{ADD82E83-5C41-419E-AD0E-668AE4B6416C}"
  #define AppModelId "io.github.elquimista.Keystead"
  #define Icon "Keystead.ico"
#endif

[Setup]
AppId={#AppGuid}
AppName={#AppTitle}
AppVersion={#Version}
AppVerName={#AppTitle} {#Version}
AppPublisher=Keystead
AppPublisherURL=https://github.com/elquimista/keystead
AppSupportURL=https://github.com/elquimista/keystead/issues
AppUpdatesURL=https://github.com/elquimista/keystead/releases
VersionInfoVersion={#FileVersion}
VersionInfoProductName={#AppTitle}
VersionInfoDescription={#AppTitle} setup
; For this Windows user alone: {autopf} is then %LOCALAPPDATA%\Programs.
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#AppTitle}
DisableDirPage=yes
DisableProgramGroupPage=yes
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
; Windows 10 version 2004 or later, as the app needs.
MinVersion=10.0.19041
SetupIconFile=..\Keystead\Assets\{#Icon}
UninstallDisplayIcon={app}\Keystead.exe
UninstallDisplayName={#AppTitle}
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes
OutputDir={#OutputDir}
#ifdef Dev
OutputBaseFilename=Keystead-Dev-{#Version}-windows-{#Arch}-setup
#else
OutputBaseFilename=Keystead-{#Version}-windows-{#Arch}-setup
#endif

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
; With the app's own id, which its notifications use, so a pinned shortcut and the running
; app are one button on the taskbar.
Name: "{autoprograms}\{#AppTitle}"; Filename: "{app}\Keystead.exe"; AppUserModelID: "{#AppModelId}"

[Run]
Filename: "{app}\Keystead.exe"; Description: "Open {#AppTitle}"; Flags: nowait postinstall skipifsilent
; Keystead's own Install and restart runs Setup without its pages, with /relaunch=yes: it
; opens Keystead again once it's installed.
Filename: "{app}\Keystead.exe"; Flags: nowait; Check: RelaunchAfterUpdate

[Code]
const
  EventModifyState = $0002;
  RunningMutex = '{#AppTitle} running';

function OpenEvent(Access: DWORD; Inherit: BOOL; Name: String): THandle;
  external 'OpenEventW@kernel32.dll stdcall';
function SetEvent(Event: THandle): BOOL;
  external 'SetEvent@kernel32.dll stdcall';
function CloseHandle(Handle: THandle): BOOL;
  external 'CloseHandle@kernel32.dll stdcall';

{ Asks a running Keystead to quit, as its icon's Quit does, and waits up to 15 seconds, or
  longer while it asks about something being edited: false if it's still running. }
function QuitKeystead(): Boolean;
var
  Quit: THandle;
  Waited: Integer;
begin
  Quit := OpenEvent(EventModifyState, False, 'Local\{#AppTitle} quit');
  if Quit <> 0 then
  begin
    SetEvent(Quit);
    CloseHandle(Quit);
  end;
  Waited := 0;
  while CheckForMutexes(RunningMutex) and (Waited < 15000) do
  begin
    Sleep(250);
    Waited := Waited + 250;
  end;
  Result := not CheckForMutexes(RunningMutex);
end;

{ Started by Keystead's Install and restart (Updates.cs), which quit to let it install. }
function RelaunchAfterUpdate(): Boolean;
begin
  Result := WizardSilent and (ExpandConstant('{param:relaunch|no}') = 'yes');
end;

{ Says on Ready to Install, Setup's one page, that Keystead is open and will be closed. }
procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID = wpReady) and CheckForMutexes(RunningMutex) then
  begin
    WizardForm.ReadyLabel.Caption := WizardForm.ReadyLabel.Caption + #13#10#13#10 +
      '{#AppTitle} is open: Setup closes it first, as its Quit does, which asks about anything ' +
      'you''re editing and haven''t saved.';
    WizardForm.ReadyLabel.AdjustHeight;
  end;
end;

{ While Keystead runs, its files can't be replaced, and the version just installed would only
  show its window: it's closed once you choose Install. }
function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if CheckForMutexes(RunningMutex) and not QuitKeystead() then
    Result := '{#AppTitle} is still open. Quit it from its icon by the clock, then run Setup again.';
end;

{ Once you've said to remove it: a Keystead that won't quit keeps its files, which Windows then
  removes when it next restarts. }
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if (CurUninstallStep = usUninstall) and CheckForMutexes(RunningMutex) then
    QuitKeystead();
end;
