; The Windows installer of NimbusCraft, for Inno Setup 6.3 or later.
; scripts/windows-installer.sh builds it from a release zip:
;
;   iscc /DVersion=0.1.2 /DArch=x64 /DSource=<folder with NimbusCraft.exe> /DOutput=dist nimbuscraft.iss
;
; It installs for the current user (no administrator rights), into
; %LOCALAPPDATA%\Programs\NimbusCraft, with a shortcut in the Start menu.
; It never touches the synced folders or the settings.

#ifndef Version
  #error Give the version, for example /DVersion=0.1.2
#endif
#ifndef Arch
  #error Give the architecture: /DArch=x64 or /DArch=arm64
#endif
#ifndef Source
  #error Give the folder with NimbusCraft.exe: /DSource=...
#endif
#ifndef Output
  #define Output "."
#endif

[Setup]
AppId={{3A7893EC-F309-4316-BD01-E6193C68A893}
AppName=NimbusCraft
AppVersion={#Version}
AppVerName=NimbusCraft {#Version}
AppPublisher=Fabrizio Balliano
AppPublisherURL=https://nimbuscraft.fabrizioballiano.com/
AppSupportURL=https://github.com/cece46/nimbuscraft/issues
AppUpdatesURL=https://github.com/cece46/nimbuscraft/releases
DefaultDirName={autopf}\NimbusCraft
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
OutputDir={#Output}
OutputBaseFilename=NimbusCraft-{#Version}-windows-{#Arch}-setup
SetupIconFile=..\..\crates\app\assets\NimbusCraft.ico
UninstallDisplayIcon={app}\NimbusCraft.ico
UninstallDisplayName=NimbusCraft
WizardStyle=modern
Compression=lzma2/max
SolidCompression=yes

[Files]
Source: "{#Source}\NimbusCraft.exe"; DestDir: "{app}"; Flags: ignoreversion
; NimbusCraft looks for rclone next to its own executable.
Source: "{#Source}\rclone.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs
Source: "..\..\crates\app\assets\NimbusCraft.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\NimbusCraft"; Filename: "{app}\NimbusCraft.exe"; IconFilename: "{app}\NimbusCraft.ico"

[Run]
Filename: "{app}\NimbusCraft.exe"; Description: "Start NimbusCraft"; Flags: nowait postinstall skipifsilent

[Code]
{ Stops NimbusCraft and its rclone in the folder Dir. The filter on the path
  never stops a different rclone of the user. A stop during a sync is like a
  crash: the next start of NimbusCraft cleans up. }
procedure StopNimbusCraft(Dir: String);
var
  ResultCode: Integer;
begin
  Exec(ExpandConstant('{sys}\WindowsPowerShell\v1.0\powershell.exe'),
    '-NoProfile -NonInteractive -Command "Get-Process -Name NimbusCraft,rclone -ErrorAction SilentlyContinue | ' +
    'Where-Object { $_.Path -like ''' + AddBackslash(Dir) + '*'' } | Stop-Process -Force"',
    '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopNimbusCraft(WizardDirValue());
  Result := '';
end;

function InitializeUninstall(): Boolean;
begin
  StopNimbusCraft(ExpandConstant('{app}'));
  { The start at login (autostart.rs). }
  RegDeleteValue(HKEY_CURRENT_USER, 'Software\Microsoft\Windows\CurrentVersion\Run', 'NimbusCraft');
  Result := True;
end;
