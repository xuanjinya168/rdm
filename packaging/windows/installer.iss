#ifndef AppVersion
  #define AppVersion "0.3.1"
#endif
#ifndef SourceDir
  #define SourceDir "..\..\dist\stage"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif
#ifndef OutputBaseName
  #define OutputBaseName "rdm-v" + AppVersion + "-windows-x64-setup"
#endif

[Setup]
AppId={{C4E91A73-6D52-4F8B-9A2E-1E7B4C93F2D0}
AppName=RDM
AppVerName=RDM v{#AppVersion}
AppVersion={#AppVersion}
AppPublisher=RDM
AppPublisherURL=https://github.com/xuanjinya168/rdm
AppSupportURL=https://github.com/xuanjinya168/rdm/issues
AppUpdatesURL=https://github.com/xuanjinya168/rdm/releases
DefaultDirName={autopf}\RDM
DefaultGroupName=RDM
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
CloseApplications=force
CloseApplicationsFilter=*.exe
RestartApplications=no
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseName}
SetupIconFile=..\..\apps\rdm-desktop\assets\app.ico
UninstallDisplayIcon={app}\rdm-desktop.exe
UninstallDisplayName=RDM

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#SourceDir}\rdm-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceDir}\README.md"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist

[Icons]
Name: "{group}\RDM"; Filename: "{app}\rdm-desktop.exe"
Name: "{group}\Uninstall RDM"; Filename: "{uninstallexe}"
Name: "{autodesktop}\RDM"; Filename: "{app}\rdm-desktop.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\rdm-desktop.exe"; Description: "{cm:LaunchProgram,RDM}"; Flags: nowait postinstall skipifsilent shellexec
; 软件内自动更新会携带 /SILENT 调用安装程序：升级完成后自动重新启动新版本。
Filename: "{app}\rdm-desktop.exe"; Flags: nowait shellexec; Check: WizardSilent
