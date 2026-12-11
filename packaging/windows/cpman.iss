; CPMan Windows installer (Inno Setup 6).
;
; scripts/installer.ps1 passes absolute paths for the version, binary directory,
; repository root and output directory. The defaults below keep the script
; usable if it is compiled directly from this directory.

#define MyAppName "CPMan"
#define MyAppPublisher "CPMan contributors"
#define MyAppURL "https://github.com/lexingsen/cpman"
#define MyAppExeName "cpman.exe"

#ifndef CPMAN_VERSION
  #define CPMAN_VERSION "0.1.1"
#endif
#ifndef CPMAN_SOURCE
  #define CPMAN_SOURCE "..\..\target\release"
#endif
#ifndef CPMAN_ROOT
  #define CPMAN_ROOT "..\.."
#endif
#ifndef CPMAN_OUTPUT
  #define CPMAN_OUTPUT "..\..\dist"
#endif

[Setup]
AppId={{6C7E2B1A-9D4F-4A3E-8B5C-2F1D7E9A4C60}
AppName={#MyAppName}
AppVersion={#CPMAN_VERSION}
AppVerName={#MyAppName} {#CPMAN_VERSION}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
VersionInfoVersion={#CPMAN_VERSION}
VersionInfoCompany={#MyAppPublisher}
VersionInfoDescription={#MyAppName} Setup
VersionInfoProductName={#MyAppName}
DefaultDirName={autopf}\CPMan
DefaultGroupName=CPMan
DisableProgramGroupPage=yes
LicenseFile={#CPMAN_ROOT}\LICENSE
OutputDir={#CPMAN_OUTPUT}
OutputBaseFilename=cpman-{#CPMAN_VERSION}-windows-x86_64-setup
SetupIconFile={#CPMAN_ROOT}\assets\icons\cpman.ico
UninstallDisplayIcon={app}\{#MyAppExeName}
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
CloseApplications=yes
RestartApplications=no
ChangesEnvironment=yes
MinVersion=10.0

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "addtopath"; Description: "Add CPMan to PATH (for the cpman CLI and MCP server)"; GroupDescription: "Integration:"

[Files]
Source: "{#CPMAN_SOURCE}\{#MyAppExeName}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#CPMAN_ROOT}\README.md"; DestDir: "{app}"; Flags: ignoreversion isreadme
Source: "{#CPMAN_ROOT}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#CPMAN_ROOT}\skills\cpman\SKILL.md"; DestDir: "{app}\skills\cpman"; Flags: ignoreversion
Source: "{#CPMAN_ROOT}\assets\icons\cpman.ico"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\CPMan"; Filename: "{app}\{#MyAppExeName}"
Name: "{autodesktop}\CPMan"; Filename: "{app}\{#MyAppExeName}"; Tasks: desktopicon

[Registry]
Root: HKCU; Subkey: "Environment"; ValueType: expandsz; ValueName: "Path"; ValueData: "{olddata};{app}"; Tasks: addtopath; Check: NeedsAddPath(ExpandConstant('{app}'))

[Run]
Filename: "{app}\{#MyAppExeName}"; Description: "{cm:LaunchProgram,CPMan}"; Flags: nowait postinstall skipifsilent

[Code]
function NeedsAddPath(Param: string): Boolean;
var
  ExistingPath: string;
  UpperParam: string;
begin
  UpperParam := Uppercase(Param);
  if not RegQueryStringValue(HKCU, 'Environment', 'Path', ExistingPath) then
  begin
    Result := True;
    Exit;
  end;
  Result := Pos(';' + UpperParam + ';', ';' + Uppercase(ExistingPath) + ';') = 0;
end;
