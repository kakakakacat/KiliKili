; Slint 版 Windows 安装包（#450），由 .github/workflows/win_x64.yml 调 ISCC 编译：
;
;   iscc /DAppVersion=0.1.0 /DSourceDir=<装好的目录> /DOutputDir=<输出目录> ^
;        /DOutputName=<不带 .exe 的文件名> kilikili.iss
;
; - AppId 固定不变：后续版本装上去会被 Windows 当成同一个程序的升级，
;   「应用和功能」里只剩一条，默认装到同一个目录；
; - 默认要管理员权限、只装 x64；
; - 不注册 bilibili:// 协议：宿主还不处理启动参数里的链接，注册了只会把应用
;   打开到首页，看起来像是坏了。等宿主接上深链再加。

#ifndef AppVersion
  #error 需要 /DAppVersion=...
#endif
#ifndef SourceDir
  #error 需要 /DSourceDir=...
#endif
#ifndef OutputDir
  #define OutputDir "."
#endif
#ifndef OutputName
  #define OutputName "KiliKili_windows_" + AppVersion + "_x64_setup"
#endif

#define AppName "KiliKili"
#define AppExe "kilikili.exe"
#define AppUrl "https://github.com/kakakakacat/KiliKili"

[Setup]
; 不带花括号：卸载项的注册表键是「<AppId>_is1」，已发布的版本都按这个值写的。
AppId=be2f5971-3b82-5335-9be6-f26a888f620d
AppVersion={#AppVersion}
AppName={#AppName}
AppPublisher=dom
AppPublisherURL={#AppUrl}
AppSupportURL={#AppUrl}
AppUpdatesURL={#AppUrl}
DefaultDirName={autopf}\{#AppName}
DisableProgramGroupPage=yes
OutputDir={#OutputDir}
OutputBaseFilename={#OutputName}
Compression=lzma2
SolidCompression=yes
SetupIconFile=kilikili.ico
UninstallDisplayIcon={app}\{#AppExe}
WizardStyle=modern
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; 升级时关掉正在运行的旧版本（下面 [Code] 里还有一道 taskkill 兜底）。
CloseApplications=yes

[Code]
procedure KillOldProcess;
var ResultCode: Integer;
begin
  Exec('taskkill', '/F /IM {#AppExe}', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
end;

function InitializeSetup(): Boolean;
begin
  KillOldProcess;
  Result := True;
end;

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
; 相对本脚本所在目录。Inno Setup 自带的语言包里没有简体中文。
Name: "chinesesimplified"; MessagesFile: "ChineseSimplified.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: checkedonce
Name: "launchAtStartup"; Description: "{cm:AutoStartProgram,{#AppName}}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon
Name: "{userstartup}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"; Tasks: launchAtStartup

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: runascurrentuser nowait postinstall skipifsilent
