; Per-user installer: no admin rights, installs under %LOCALAPPDATA%\Programs.
; iscc /DVersion=0.2.1 /DSource=<folder with Spatial360.exe> /DOutputName=<name> spatial360.iss
#define AppName "Spatial360"

[Setup]
AppId={{6E3C4B1A-6F1D-4F6B-9C0E-3A1B2C3D4E5F}
AppName={#AppName}
AppVersion={#Version}
AppPublisher=Paul-Emile Miny
AppPublisherURL=https://github.com/polem/spatial360
DefaultDirName={localappdata}\Programs\{#AppName}
DefaultGroupName={#AppName}
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
OutputDir=.
OutputBaseFilename={#OutputName}
SetupIconFile=..\..\assets\icon.ico
UninstallDisplayIcon={app}\Spatial360.exe
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Source}\*"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\{#AppName}"; Filename: "{app}\Spatial360.exe"
Name: "{userdesktop}\{#AppName}"; Filename: "{app}\Spatial360.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\Spatial360.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
