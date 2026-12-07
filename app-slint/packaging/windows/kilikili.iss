; Slint 版 Windows 安装包（#450），由 .github/workflows/win_x64.yml 调 ISCC 编译：
;
;   iscc /DAppVersion=0.1.0 /DSourceDir=<装好的目录> /DOutputDir=<输出目录> ^
;        /DOutputName=<不带 .exe 的文件名> kilikili.iss
;
; 从 Flutter 时代的 windows/packaging/exe/inno_setup.iss 改来。刻意保持不变的几项：
; - AppId 与 Flutter 版同一个：装 Slint 版会被 Windows 当成同一个程序的升级，
;   「应用和功能」里只剩一条，默认装到同一个目录；
; - 可执行文件仍叫 kilikili.exe：开始菜单、桌面快捷方式与开机自启的目标不变；
; - 默认要管理员权限、只装 x64。
;
; 与 Flutter 版的差别：
; - 升级时先删 Flutter 留下的引擎与资源（[InstallDelete]），否则它们会一直躺在
;   安装目录里，卸载时也不会被当成这一版的文件删掉；
; - 不再注册 bilibili:// 协议：Slint 宿主还不处理启动参数里的链接，注册了只会
;   把应用打开到首页，看起来像是坏了。等宿主接上深链再加回来。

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
; 与 Flutter 版（windows/packaging/exe/make_config.yaml 的 app_id）一致，见文件头。
; 那边的模板写的是 `AppId={{APP_ID}}`，fastforge 按 mustache 整个替换掉，
; 实际值不带花括号——卸载项的注册表键是「<AppId>_is1」，多一对括号就对不上。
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

[InstallDelete]
; Flutter 版留下的文件（见文件头）。Slint 版的 dll 只有 libmpv-2.dll，
; 每次安装都会重新拷进来，所以按通配删掉旧 dll 是安全的。
Type: filesandordirs; Name: "{app}\data"
Type: files; Name: "{app}\*.dll"

[Files]
Source: "{#SourceDir}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; Tasks: desktopicon
Name: "{userstartup}\{#AppName}"; Filename: "{app}\{#AppExe}"; WorkingDir: "{app}"; Tasks: launchAtStartup

[Registry]
; Flutter 版写在 HKCU 的 bilibili:// 协议指向的仍是 kilikili.exe，Slint 版打开后
; 只会停在首页。升级时删掉，卸载时也删（见文件头）。
Root: HKCU; Subkey: "Software\Classes\bilibili"; ValueType: none; Flags: deletekey uninsdeletekey

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: runascurrentuser nowait postinstall skipifsilent
