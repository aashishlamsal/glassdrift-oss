#ifndef Version
  #define Version "0.3.3"
#endif
#ifndef PublishUrl
  #define PublishUrl "https://github.com/Rajsitaula/glassdrift-oss"
#endif

[Setup]
AppId={{2369A42D-4B81-4C56-8DAE-CA36310D424D}
AppName=GlassDrift
AppVersion={#Version}
AppPublisher=GlassDrift contributors
AppPublisherURL={#PublishUrl}
AppSupportURL={#PublishUrl}/issues
AppUpdatesURL={#PublishUrl}/releases
DefaultDirName={localappdata}\Programs\GlassDrift OSS
DefaultGroupName=GlassDrift
DisableProgramGroupPage=yes
MinVersion=10.0.19041
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=lowest
CloseApplications=yes
CloseApplicationsFilter=glassdrift.exe
RestartApplications=no
SetupIconFile=..\assets\glassdrift.ico
UninstallDisplayIcon={app}\glassdrift.exe
LicenseFile=..\LICENSE
VersionInfoVersion={#Version}
VersionInfoProductName=GlassDrift
OutputBaseFilename=GlassDrift-{#Version}-Windows-x64-Setup
Compression=lzma2
SolidCompression=yes
TimeStampsInUTC=yes

[Tasks]
Name: startup; Description: "Start GlassDrift when I sign in"; Flags: unchecked

[Files]
Source: "{#StageDir}\glassdrift.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\THIRD_PARTY_NOTICES.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#StageDir}\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs
Source: "{#StageDir}\scripts\claude-usage.ps1"; DestDir: "{app}\scripts"; Flags: ignoreversion

[Icons]
Name: "{userprograms}\GlassDrift"; Filename: "{app}\glassdrift.exe"; WorkingDir: "{app}"; AppUserModelID: "GlassDrift.OpenSource"
Name: "{userstartup}\GlassDrift OSS"; Filename: "{app}\glassdrift.exe"; WorkingDir: "{app}"; AppUserModelID: "GlassDrift.OpenSource"; Tasks: startup

[InstallDelete]
Type: files; Name: "{userstartup}\GlassDrift OSS.lnk"; Tasks: not startup

[Run]
Filename: "{app}\glassdrift.exe"; WorkingDir: "{app}"; Description: "Launch GlassDrift"; Flags: nowait postinstall skipifsilent
