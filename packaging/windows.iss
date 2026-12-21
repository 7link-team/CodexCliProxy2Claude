#define AppName "Codex Proxy"
[Setup]
AppId={{AE4E7D48-2F3B-4B7A-A1B4-8D6AC7D25E13}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=7link-team
DefaultDirName={localappdata}\Programs\Codex Proxy
DefaultGroupName={#AppName}
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#AssetDir}
OutputBaseFilename=codex-proxy-setup-x86_64-pc-windows-msvc
SetupIconFile=..\assets\app.ico
UninstallDisplayIcon={app}\codex-proxy-desktop.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; Flags: unchecked

[Files]
Source: "{#BinDir}\codex-proxy.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\codex-proxy-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\Codex Proxy"; Filename: "{app}\codex-proxy-desktop.exe"
Name: "{group}\Uninstall Codex Proxy"; Filename: "{uninstallexe}"
Name: "{autodesktop}\Codex Proxy"; Filename: "{app}\codex-proxy-desktop.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\codex-proxy-desktop.exe"; Description: "{cm:LaunchProgram,Codex Proxy}"; Flags: nowait postinstall skipifsilent

[Code]
var
  RestartTask: Boolean;

function ManageTask(Action: String): Boolean;
var
  Script, AppExe: String;
  ResultCode: Integer;
begin
  AppExe := ExpandConstant('{app}\codex-proxy-desktop.exe');
  StringChangeEx(AppExe, '''', '''''', True);
  Script := '$ErrorActionPreference=''Stop''; $t=Get-ScheduledTask -TaskName ''CodexCliProxy2Claude'' -ErrorAction SilentlyContinue; ' +
    'if ($t -and ($t.Actions | Where-Object { $_.Execute -eq ''' + AppExe + ''' })) { ' +
    'if (''' + Action + ''' -eq ''stop'') { if ($t.State -eq ''Running'') { Stop-ScheduledTask -TaskName $t.TaskName; exit 10 } } ' +
    'elseif (''' + Action + ''' -eq ''start'') { Start-ScheduledTask -TaskName $t.TaskName } ' +
    'elseif (''' + Action + ''' -eq ''uninstall'') { if ($t.State -eq ''Running'') { Stop-ScheduledTask -TaskName $t.TaskName }; Unregister-ScheduledTask -TaskName $t.TaskName -Confirm:$false } }';
  Result := Exec('powershell.exe', '-NoProfile -NonInteractive -Command "' + Script + '"',
    '', SW_HIDE, ewWaitUntilTerminated, ResultCode) and ((ResultCode = 0) or (ResultCode = 10));
  if Action = 'stop' then
    RestartTask := Result and (ResultCode = 10);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  if not ManageTask('stop') then
    Result := 'Unable to stop the installed Codex Proxy service.'
  else
    Result := '';
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and RestartTask then
    ManageTask('start');
end;

function InitializeUninstall(): Boolean;
begin
  Result := ManageTask('uninstall');
end;
