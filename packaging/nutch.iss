; The per-user installer that winget runs (Inno Setup 6). tools/release.ps1
; compiles it from a release stage folder:
;
;   iscc /DVersion=0.5.0 /DStage=<stage> /O<out> packaging\nutch.iss
;
; It does what install.ps1 does, without an administrator prompt: copies the
; programs, adds Nutch to the Start menu, starts it with Windows and starts it
; now. It registers the sparse package only when Windows already trusts its
; certificate (see tools/identity.ps1); it never trusts one itself.

#ifndef Version
  #define Version "0.0.0"
#endif
; A release candidate is 1.0.0-rc.1; the file's own version takes numbers only.
#define Numbers Pos("-", Version) ? Copy(Version, 1, Pos("-", Version) - 1) : Version
#ifndef Stage
  #error Pass /DStage=<folder with the release files>
#endif

[Setup]
; Never change: winget and Windows find the installed Nutch by it.
AppId={{6B0E3C1D-8A4F-4E8B-9C57-2F1D0A7E5B93}
AppName=Nutch
AppVersion={#Version}
AppVerName=Nutch {#Version}
AppPublisher=The Nutch contributors
AppPublisherURL=https://github.com/fmgoliveira/nutch
AppSupportURL=https://github.com/fmgoliveira/nutch/issues
AppUpdatesURL=https://github.com/fmgoliveira/nutch/releases
VersionInfoVersion={#Numbers}
; The folder install.ps1 uses, so either one updates the other's install.
DefaultDirName={localappdata}\Programs\nutch
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22631
UninstallDisplayIcon={app}\nutch.exe
UninstallDisplayName=Nutch
; Relative to this file.
SetupIconFile=..\crates\nutch\assets\nutch.ico
OutputBaseFilename=nutch-{#Version}-setup
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
; Restart Manager closes the running island and settings app, and the
; [Run] entry starts the island again, also after a silent winget upgrade.
CloseApplications=force
; Never Explorer, which holds the tray hook: PrepareToInstall moves that aside.
CloseApplicationsFilter=nutch.exe,nutch-settings.exe
RestartApplications=no

[Files]
Source: "{#Stage}\nutch.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\nutch-settings.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\nutch_trayhook.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\nutch.msix"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\nutch.cer"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\identity.ps1"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Stage}\assets\*"; DestDir: "{app}\assets"; Flags: ignoreversion recursesubdirs

[Icons]
; Starting it again while it runs opens the settings.
Name: "{userprograms}\Nutch"; Filename: "{app}\nutch.exe"; WorkingDir: "{app}"; Comment: "A notch for Windows"

[Registry]
; The same value the settings app's "Start with Windows" switch writes. Only a
; fresh install sets it, so an update keeps the user's choice.
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Nutch"; ValueData: """{app}\nutch.exe"""; Flags: uninsdeletevalue; Check: IsFreshInstall

[Run]
; Keeps the identity of a machine that already trusts this release's
; certificate; otherwise does nothing and asks nothing.
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File ""{app}\identity.ps1"" -IfTrusted"; Flags: runhidden waituntilterminated
Filename: "{app}\nutch.exe"; WorkingDir: "{app}"; Flags: nowait

[UninstallRun]
Filename: "taskkill.exe"; Parameters: "/F /IM nutch.exe /IM nutch-settings.exe"; Flags: runhidden; RunOnceId: "StopNutch"
; Takes Nutch's hooks out of Claude Code's settings, if they are there.
Filename: "{app}\nutch-settings.exe"; Parameters: "--disconnect-claude"; Flags: runhidden skipifdoesntexist; RunOnceId: "DisconnectClaude"
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -Command ""Get-AppxPackage Nutch.Island | Remove-AppxPackage"""; Flags: runhidden; RunOnceId: "RemovePackage"

[UninstallDelete]
; Tray hooks Explorer still held when they were replaced.
Type: files; Name: "{app}\nutch_trayhook.old*"

[Code]
var
  Fresh, Replacing, Finished: Boolean;

function IsFreshInstall: Boolean;
begin
  Result := Fresh;
end;

function InitializeSetup: Boolean;
begin
  Fresh := not FileExists(ExpandConstant('{localappdata}\Programs\nutch\nutch.exe'));
  Result := True;
end;

// Explorer may hold the old tray hook: it can be renamed but not replaced.
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Hook, Old: String;
begin
  Result := '';
  DelTree(ExpandConstant('{app}\nutch_trayhook.old*'), False, True, False);
  Hook := ExpandConstant('{app}\nutch_trayhook.dll');
  if FileExists(Hook) and not DeleteFile(Hook) then
  begin
    Old := ExpandConstant('{app}\nutch_trayhook.old-') + GetDateTimeString('yyyymmddhhnnss', #0, #0);
    if not RenameFile(Hook, Old) then
      Result := 'The old tray hook is in use and could not be moved aside.';
  end;
end;

// An install made by install.ps1 has its own entry in the installed apps.
procedure CurStepChanged(CurStep: TSetupStep);
begin
  if CurStep = ssInstall then
    Replacing := True;
  if CurStep = ssDone then
    Finished := True;
  if CurStep = ssPostInstall then
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Uninstall\Nutch');
end;

// Nutch updates itself with a silent install. One that fails after closing the
// island must not leave the user without it.
procedure DeinitializeSetup;
var
  Code: Integer;
begin
  if Replacing and not Finished and WizardSilent then
    Exec(ExpandConstant('{localappdata}\Programs\nutch\nutch.exe'), '', '', SW_SHOWNORMAL, ewNoWait, Code);
end;

// "Allow notifications" trusted the release's certificate for the whole machine;
// taking it out again needs an administrator. Asks only when there is one, and
// never in a silent uninstall, which must not stop at a prompt.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  Code: Integer;
  Find: String;
begin
  if (CurUninstallStep <> usPostUninstall) or UninstallSilent then
    exit;
  Find := 'Get-ChildItem Cert:\LocalMachine\TrustedPeople | Where-Object { $_.Subject -eq ''CN=Nutch Dev'' }';
  if not Exec('powershell.exe', '-NoProfile -Command "if (' + Find + ') { exit 3 }"', '', SW_HIDE, ewWaitUntilTerminated, Code) then
    exit;
  if Code <> 3 then
    exit;
  if MsgBox('Nutch''s certificate, which let it read your notifications, is still trusted on this PC. Remove it? Windows will ask for administrator rights.', mbConfirmation, MB_YESNO) = IDYES then
    ShellExec('runas', 'powershell.exe', '-NoProfile -Command "' + Find + ' | Remove-Item"', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;
