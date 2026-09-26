; 作业统计系统（hw-tracker）Inno Setup 安装脚本
; 编译：右键本文件 → Compile，或命令行：
;   "C:\Program Files (x86)\Inno Setup 6\ISCC.exe" installer.iss
; 产物：installer\作业统计系统-安装包.exe
;
; 设计要点：
; - PrivilegesRequired=lowest：不需要管理员权限，学校机房老师账号可直接安装，
;   默认装到老师自己的 AppData\Local\Programs\HWTracker；
; - 所有快捷方式都设了 WorkingDir={app}：程序用 ./data 相对路径存数据
;   （hw.db / hub.db / identity.key 都在工作目录的 data 下），不设的话
;   从开始菜单启动会把 data 建到系统目录去；
; - 卸载默认保留 data 数据目录（成绩是老师的命根子，宁多勿少）；
; - 中文界面用 packaging\ChineseSimplified.isl（官方非内置语言包，随仓库走）。

#define MyAppName "作业统计系统"
#define MyAppExe "hw-tracker.exe"
#define MyAppVersion "0.1.0"

[Setup]
AppId={{FBE96B76-D206-4EBA-9EFB-810A18C40172}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppPublisher=hw-tracker
DefaultDirName={userpf}\HWTracker
DefaultGroupName={#MyAppName}
DisableProgramGroupPage=yes
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
OutputDir=installer
OutputBaseFilename=作业统计系统-安装包
; 安装器自身也用应用图标（exe 内已嵌同款图标，快捷方式自动继承）
SetupIconFile=apps\desktop\assets\app.ico

[Languages]
Name: "chinesesimplified"; MessagesFile: "packaging\ChineseSimplified.isl"

[Files]
Source: "target\release\hw-tracker.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "packaging\使用说明.txt"; DestDir: "{app}"; Flags: ignoreversion

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式(&D)"; GroupDescription: "附加任务："

[Icons]
; 开始菜单快捷方式（WorkingDir 必须是 {app}，见文件头说明）
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExe}"; WorkingDir: "{app}"
; 桌面快捷方式
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExe}"; WorkingDir: "{app}"; Tasks: desktopicon

[Run]
Filename: "{app}\{#MyAppExe}"; Description: "立即运行 {#MyAppName}"; WorkingDir: "{app}"; Flags: nowait postinstall skipifsilent

[UninstallDelete]
; 显式只删程序自身；{app}\data（成绩库、密钥）默认保留，老师可手动清理
Type: files; Name: "{app}\{#MyAppExe}"
Type: files; Name: "{app}\使用说明.txt"
