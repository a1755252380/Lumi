; Lumi (微光) Inno Setup 6 安装脚本（方案 A：免管理员用户级安装，所有数据与缓存保留在安装目录）
; 可通过 build/build_installer.bat 一键编译打包

#ifndef AppVersion
  #define AppVersion "3.2.7"
#endif

#define MyAppName "Lumi"
#define MyAppDisplayName "Lumi 微光"
#define MyAppPublisher "Lumi"
#define MyAppExeName "lumi.exe"

[Setup]
; 保持与旧版 AetherBar 一致的 AppId，便于覆盖升级并平滑迁移安装目录
AppId={{8F9B3C4E-6A12-4D58-9C71-3E2A6B8F4A01}
AppName={#MyAppDisplayName}
AppVersion={#AppVersion}
AppVerName={#MyAppDisplayName} {#AppVersion}
AppPublisher={#MyAppPublisher}

; 方案 A：免管理员安装，当前用户对安装目录拥有完全读写权限，避免 UAC 与 VirtualStore 重定向
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppDisplayName}
DisableProgramGroupPage=yes
DisableDirPage=no
UsePreviousAppDir=yes
DirExistsWarning=auto

; 安装程序输出配置
OutputDir=..\dist
#ifdef FastTest
#define BuildDir "release-fast"
OutputBaseFilename=Lumi-Setup-{#AppVersion}-test
#else
#define BuildDir "release"
OutputBaseFilename=Lumi-Setup-{#AppVersion}
#endif
SetupIconFile=..\assets\Lumi_Glass_Icons\01_windows_app_icon\lumi.ico
WizardSmallImageFile=..\assets\Lumi_Glass_Icons\inno_setup\wizard_small_55x55.bmp,..\assets\Lumi_Glass_Icons\inno_setup\wizard_small_110x110.bmp,..\assets\Lumi_Glass_Icons\inno_setup\wizard_small_138x138.bmp
UninstallDisplayIcon={app}\{#MyAppExeName}
UninstallDisplayName={#MyAppDisplayName}

; 压缩与外观
#ifdef FastTest
Compression=zip/1
SolidCompression=no
#else
Compression=lzma2/ultra64
SolidCompression=yes
#endif
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

; 升级/卸载时自动关闭正在运行的程序
CloseApplications=force
CloseApplicationsFilter=*.exe,*.dll
RestartApplications=no

[Languages]
#ifdef HasChineseIsl
Name: "chinesesimplified"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
#else
Name: "english"; MessagesFile: "compiler:Default.isl"
#endif

[CustomMessages]
DesktopIconTask=创建桌面快捷方式
AutoStartTask=开机自动启动 {#MyAppDisplayName}
AdditionalIconsGroup=附加选项：
LaunchAfterInstall=立即启动 {#MyAppDisplayName}
ProgramFilesWarn=检测到您选择了系统受保护目录（Program Files）。%n%n本安装程序采用免管理员模式，若安装在该目录，软件将无法直接保存配置与缓存，可能被系统重定向到其他位置。%n%n建议改为非系统受保护目录（例如 D:\Lumi 或默认用户目录）。是否仍要继续使用当前目录？
UninstallCleanData=是否同时删除所有本地配置与缓存数据（{app}\config）？%n%n选择“是”将彻底清空安装目录，不留任何残留；%n选择“否”将保留您的配置，便于后续重装恢复。

[Tasks]
Name: "desktopicon"; Description: "{cm:DesktopIconTask}"; GroupDescription: "{cm:AdditionalIconsGroup}"
Name: "autostart"; Description: "{cm:AutoStartTask}"; GroupDescription: "{cm:AdditionalIconsGroup}"; Flags: unchecked

[Dirs]
; 预先创建安装目录内的统一数据目录（配置、图标缓存、歌词、日志、任务栏 DLL 缓存均存放于此）
Name: "{app}\config"

[Files]
Source: "..\target\{#BuildDir}\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\{#BuildDir}\lumi-settings.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\{#BuildDir}\lumi_taskbar_tap.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\THIRD_PARTY_NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\assets\themes\*"; DestDir: "{app}\assets\themes"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist
Source: "..\assets\protocols\*"; DestDir: "{app}\assets\protocols"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist
Source: "..\assets\fonts\*"; DestDir: "{app}\assets\fonts"; Flags: ignoreversion recursesubdirs createallsubdirs skipifsourcedoesntexist

[Icons]
Name: "{autoprograms}\{#MyAppDisplayName}"; Filename: "{app}\{#MyAppExeName}"
Name: "{autoprograms}\卸载 {#MyAppDisplayName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppDisplayName}"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
; 与 src/host/autostart.rs 保持完全一致的开机自启注册表项，并清理更名前旧版 AetherBar 键
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueName: "AetherBar"; Flags: deletevalue
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "Lumi"; ValueData: """{app}\{#MyAppExeName}"""; Flags: uninsdeletevalue; Tasks: autostart

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchAfterInstall}"; Flags: nowait postinstall skipifsilent

; 仅响应新版客户端的显式重启请求，避免旧版更新脚本重复启动。
Filename: "{app}\{#MyAppExeName}"; WorkingDir: "{app}"; Flags: nowait skipifnotsilent; Check: ShouldRestartLumi

[Code]
function ShouldRestartLumi(): Boolean;
begin
  Result := ExpandConstant('{param:LUMIRESTART|0}') = '1';
end;

procedure StopRunningApp();
var
  ResultCode: Integer;
begin
  Exec(
    ExpandConstant('{sys}\taskkill.exe'),
    '/IM {#MyAppExeName} /F',
    '',
    SW_HIDE,
    ewWaitUntilTerminated,
    ResultCode
  );
  Exec(
    ExpandConstant('{sys}\taskkill.exe'),
    '/IM lumi-settings.exe /F',
    '',
    SW_HIDE,
    ewWaitUntilTerminated,
    ResultCode
  );
  // 兼容清理旧版 AetherBar 进程
  Exec(
    ExpandConstant('{sys}\taskkill.exe'),
    '/IM aetherbar.exe /F',
    '',
    SW_HIDE,
    ewWaitUntilTerminated,
    ResultCode
  );
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  StopRunningApp();
  Result := '';
end;

function NextButtonClick(CurPageID: Integer): Boolean;
var
  SelectedDir: String;
  PfDir: String;
  Pf32Dir: String;
begin
  Result := True;
  if CurPageID = wpSelectDir then
  begin
    SelectedDir := LowerCase(AddBackslash(WizardDirValue));
    PfDir := LowerCase(AddBackslash(ExpandConstant('{commonpf}')));
    Pf32Dir := LowerCase(AddBackslash(ExpandConstant('{commonpf32}')));
    if (Pos(PfDir, SelectedDir) = 1) or (Pos(Pf32Dir, SelectedDir) = 1) then
    begin
      if MsgBox(CustomMessage('ProgramFilesWarn'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDNO then
        Result := False;
    end;
  end;
end;

function InitializeUninstall(): Boolean;
begin
  StopRunningApp();
  Result := True;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ConfigDir: String;
  ResultCode: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    // 无论开机自启是在安装器还是软件设置中开启的，卸载时统一清理（含高优先级计划任务）
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Lumi');
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'AetherBar');
    Exec(
      ExpandConstant('{sys}\schtasks.exe'),
      '/Delete /TN "LumiAutoStart" /F',
      '',
      SW_HIDE,
      ewWaitUntilTerminated,
      ResultCode
    );
  end
  else if CurUninstallStep = usPostUninstall then
  begin
    ConfigDir := ExpandConstant('{app}\config');
    if (not UninstallSilent) and DirExists(ConfigDir) then
    begin
      if MsgBox(CustomMessage('UninstallCleanData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
      begin
        DelTree(ConfigDir, True, True, True);
        RemoveDir(ExpandConstant('{app}'));
      end;
    end;
  end;
end;
