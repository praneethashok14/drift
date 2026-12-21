; Drift for Windows: builds DriftSetup-<version>.exe with Inno Setup 6.
;
;   iscc /DVersion=1.0.0 /DSource=..\..\target\release packaging\windows\drift.iss
;
; Installs for the current user by default (no admin needed), or for everyone.

#ifndef Version
  #define Version "1.0.0"
#endif
#ifndef Source
  #define Source "..\..\target\release"
#endif

[Setup]
AppId={{8C6F2E4A-3D7B-4B8E-9A61-D51F7C0B2E19}
AppName=Drift
AppVersion={#Version}
AppVerName=Drift {#Version}
AppPublisher=Drift
AppPublisherURL=https://github.com/praneethashok14/drift
AppSupportURL=https://github.com/praneethashok14/drift/issues
DefaultDirName={autopf}\Drift
DefaultGroupName=Drift
DisableProgramGroupPage=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir=..\..\dist
OutputBaseFilename=DriftSetup-{#Version}
SetupIconFile=..\..\assets\logo\drift.ico
UninstallDisplayIcon={app}\drift.exe
LicenseFile=..\..\LICENSE
WizardStyle=modern
Compression=lzma2/ultra
SolidCompression=yes
ChangesAssociations=yes

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "{#Source}\drift.exe"; DestDir: "{app}"; Flags: ignoreversion
; libraries Servo's build leaves next to drift.exe, if any
Source: "{#Source}\*.dll"; DestDir: "{app}"; Flags: ignoreversion skipifsourcedoesntexist
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"
Source: "..\..\README.md"; DestDir: "{app}"

[Icons]
Name: "{autoprograms}\Drift"; Filename: "{app}\drift.exe"
Name: "{autodesktop}\Drift"; Filename: "{app}\drift.exe"; Tasks: desktopicon

[Registry]
; Offer Drift in Settings > Default apps, as a web browser
Root: HKA; Subkey: "Software\Classes\DriftHTML"; ValueType: string; ValueName: ""; ValueData: "Drift HTML Document"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\DriftHTML\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\drift.exe,0"
Root: HKA; Subkey: "Software\Classes\DriftHTML\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\drift.exe"" ""%1"""
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Drift"; ValueType: string; ValueName: ""; ValueData: "Drift"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Drift\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\drift.exe,0"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Drift\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\drift.exe"""
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Drift\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "Drift"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Drift\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "An Arc-inspired browser"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Drift\Capabilities\FileAssociations"; ValueType: string; ValueName: ".html"; ValueData: "DriftHTML"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Drift\Capabilities\FileAssociations"; ValueType: string; ValueName: ".htm"; ValueData: "DriftHTML"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Drift\Capabilities\URLAssociations"; ValueType: string; ValueName: "http"; ValueData: "DriftHTML"
Root: HKA; Subkey: "Software\Clients\StartMenuInternet\Drift\Capabilities\URLAssociations"; ValueType: string; ValueName: "https"; ValueData: "DriftHTML"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Drift"; ValueData: "Software\Clients\StartMenuInternet\Drift\Capabilities"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\drift.exe"; Description: "{cm:LaunchProgram,Drift}"; Flags: nowait postinstall skipifsilent
