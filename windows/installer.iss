; Inno Setup script (stub) for 注音雙拼. Build the package first (windows/package.sh),
; then on Windows: iscc windows\installer.iss  → target\windows-package\..\ZhuyinShuangpin-Setup.exe
; Not tested yet; install.ps1 is the tested-by-reading path.

#define AppName "注音雙拼"
#define AppVersion "0.1.0"
#define Pkg "..\target\windows-package"

[Setup]
AppId={{6ECEEF17-1DCF-4624-9BBA-EDDE87CA8ED8}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=chi wang
DefaultDirName={autopf64}\ZhuyinShuangpin
DisableDirPage=yes
DisableProgramGroupPage=yes
PrivilegesRequired=admin
ArchitecturesAllowed=x64compatible arm64
ArchitecturesInstallIn64BitMode=x64compatible arm64
OutputDir=..\target
OutputBaseFilename=ZhuyinShuangpin-Setup-{#AppVersion}
SetupIconFile=zhuyin.ico
UninstallDisplayIcon={app}\zhuyin.ico
Compression=lzma2
SolidCompression=yes
; the DLL stays loaded in running apps: replace on reboot if needed
RestartIfNeededByRun=no
CloseApplications=no

[Files]
Source: "{#Pkg}\x64\zhuyin_shuangpin.dll"; DestDir: "{app}\x64"; Check: not IsArm64; Flags: ignoreversion restartreplace uninsrestartdelete regserver 64bit
Source: "{#Pkg}\arm64\zhuyin_shuangpin.dll"; DestDir: "{app}\arm64"; Check: IsArm64; Flags: ignoreversion restartreplace uninsrestartdelete regserver 64bit
Source: "{#Pkg}\x86\zhuyin_shuangpin.dll"; DestDir: "{app}\x86"; Flags: ignoreversion restartreplace uninsrestartdelete regserver 32bit
Source: "{#Pkg}\data\*.bin"; DestDir: "{app}\data"; Flags: ignoreversion restartreplace uninsrestartdelete skipifsourcedoesntexist
Source: "{#Pkg}\zhuyin.ico"; DestDir: "{app}"; Flags: ignoreversion

[Run]
; add the keyboard to the user's 中文(台灣) language (same as install.ps1)
Filename: "powershell.exe"; Parameters: "-NoProfile -ExecutionPolicy Bypass -Command ""$l=Get-WinUserLanguageList; $z=$l|?{{$_.LanguageTag -eq 'zh-Hant-TW'}; if(-not $z){{$l.Add('zh-Hant-TW'); $z=$l|?{{$_.LanguageTag -eq 'zh-Hant-TW'}}; $t='0404:{{6ECEEF17-1DCF-4624-9BBA-EDDE87CA8ED8}{{89030A7F-FB50-43B9-AEF0-2516E6576EE1}'; if($z.InputMethodTips -notcontains $t){{$z.InputMethodTips.Add($t)}; Set-WinUserLanguageList $l -Force"""; Flags: runhidden runasoriginaluser
