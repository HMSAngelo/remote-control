#define MyAppName "Royal Air Force"
#ifndef MyAppVersion
#define MyAppVersion "1.9.13"
#endif
#define MyAppPublisher "HMSAngelo"
#define MyAppExeName "remote-control.exe"
#define MyAppSourceExe "..\dist\remote-control-v" + MyAppVersion + "-windows-x64.exe"

[Setup]
AppId={{7E8E7A2B-4F31-4B62-9C7C-9A0E8B3D2C10}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
VersionInfoVersion={#MyAppVersion}
VersionInfoProductVersion={#MyAppVersion}
AppVerName={#MyAppName} v{#MyAppVersion}
AppPublisher={#MyAppPublisher}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
OutputDir=..\dist
OutputBaseFilename=RoyalAirForce-v{#MyAppVersion}-Setup-x64
SetupIconFile=..\apps\remote-control\assets\icon.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppName}
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern dynamic
CloseApplications=force
RestartApplications=no
ShowLanguageDialog=auto

[Languages]
Name: "chinesesimplified"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
chinesesimplified.TaskDesktop=创建桌面快捷方式
chinesesimplified.TaskService=安装后台服务（支持开机自启、锁屏 / UAC 远程与 Ctrl+Alt+Del）
chinesesimplified.TaskVdisplay=安装 SudoVDA 虚拟屏驱动（支持无线副屏、自适应分辨率虚拟屏与隐私屏）
chinesesimplified.InstallingService=正在注册并启动 Royal Air Force 后台服务...
chinesesimplified.InstallingVdisplay=正在安装 SudoVDA 虚拟屏驱动...
chinesesimplified.GroupOptions=安装选项：
english.TaskDesktop=Create a desktop shortcut
english.TaskService=Install background service (auto-start, lock/UAC screen & Ctrl+Alt+Del)
english.TaskVdisplay=Install SudoVDA virtual display driver (wireless secondary display & privacy screen)
english.InstallingService=Installing and starting Royal Air Force background service...
english.InstallingVdisplay=Installing SudoVDA virtual display driver...
english.GroupOptions=Installation options:

[Tasks]
Name: "desktopicon"; Description: "{cm:TaskDesktop}"; GroupDescription: "{cm:GroupOptions}"
Name: "installservice"; Description: "{cm:TaskService}"; GroupDescription: "{cm:GroupOptions}"
Name: "installvdisplay"; Description: "{cm:TaskVdisplay}"; GroupDescription: "{cm:GroupOptions}"

[Files]
Source: "{#MyAppSourceExe}"; DestDir: "{app}"; DestName: "{#MyAppExeName}"; Flags: ignoreversion

[InstallDelete]
Type: files; Name: "{autoprograms}\Remote Control\Remote Control.lnk"; Check: PreviousInstallation
Type: files; Name: "{autodesktop}\Remote Control.lnk"; Check: PreviousInstallation

[Icons]
Name: "{autoprograms}\{#MyAppName}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autoprograms}\{#MyAppName}\{cm:UninstallProgram,{#MyAppName}}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExeName}"; Parameters: "install-service"; StatusMsg: "{cm:InstallingService}"; Flags: runhidden waituntilterminated; Tasks: installservice; Check: IsInteractiveInstall
Filename: "{app}\{#MyAppExeName}"; Parameters: "vdisplay install"; StatusMsg: "{cm:InstallingVdisplay}"; Flags: runhidden waituntilterminated; Tasks: installvdisplay; Check: IsInteractiveInstall
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,{#StringChange(MyAppName, '&', '&&')}}"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{app}\{#MyAppExeName}"; Parameters: "uninstall-service"; RunOnceId: "UninstallRCService"; Flags: runhidden waituntilterminated
Filename: "{sys}\sc.exe"; Parameters: "stop remote-control"; RunOnceId: "StopRCService"; Flags: runhidden waituntilterminated

[Code]
var
  RestartUpdateService: Boolean;

function IsInteractiveInstall(): Boolean;
begin
  Result := ExpandConstant('{param:RAFUPDATE|0}') <> '1';
end;

procedure DeinitializeSetup();
var
  Code: Integer;
begin
  if RestartUpdateService then
    Exec(ExpandConstant('{sys}\sc.exe'), 'start remote-control', '', SW_HIDE, ewWaitUntilTerminated, Code);
end;

function PreviousInstallation(): Boolean;
begin
  Result := FileExists(ExpandConstant('{app}\{#MyAppExeName}'));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
  RegisteredDir: String;
begin
  Result := '';
  if not IsInteractiveInstall() then
  begin
    if (not RegQueryStringValue(HKLM64, 'SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\{7E8E7A2B-4F31-4B62-9C7C-9A0E8B3D2C10}_is1', 'Inno Setup: App Path', RegisteredDir)) or
       (CompareText(RemoveBackslashUnlessRoot(RegisteredDir), RemoveBackslashUnlessRoot(ExpandConstant('{app}'))) <> 0) or
       (not PreviousInstallation()) then
    begin
      Result := 'The registered Royal Air Force installation was not found. Update cancelled.';
      exit;
    end;
    if ExpandConstant('{param:RAFRESTARTSERVICE|0}') <> '1' then
      exit;
    RestartUpdateService := True;
  end;
  // Stop any previously installed remote-control Windows service cleanly so
  // upgrades from portable or older versions never fail on locked binaries.
  if Exec(ExpandConstant('{sys}\sc.exe'), 'stop remote-control', '', SW_HIDE, ewWaitUntilTerminated, ResultCode) then
  begin
    Sleep(1500);
  end;
end;
