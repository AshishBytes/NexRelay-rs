; Original Inno Setup installer script for NexRelay (MIT License)
; Required defines via /D:
;   AppVersion - semantic version without leading 'v' (e.g. 0.2.0)
;   Tag        - git tag including leading 'v' (e.g. v0.2.0)
;   Arch       - target architecture ("x64" or "arm64")
;   BinDir     - directory containing nexrelay.exe and nexrelay-desktop.exe
;   RepoRoot   - repository root containing README.md and LICENSE
;   OutDir     - output directory for setup executable

#ifndef AppVersion
  #define AppVersion "0.1.0"
#endif
#ifndef Tag
  #define Tag "v0.1.0"
#endif
#ifndef Arch
  #define Arch "x64"
#endif
#ifndef BinDir
  #define BinDir "..\target\release"
#endif
#ifndef RepoRoot
  #define RepoRoot ".."
#endif
#ifndef OutDir
  #define OutDir "..\dist"
#endif

#if Arch == "arm64"
  #define AllowedArch "arm64"
  #define ArchMode "arm64"
#else
  #define AllowedArch "x64compatible"
  #define ArchMode "x64compatible"
#endif

[Setup]
AppId={{8D6D473A-89F1-4E53-A1C9-6F7204D4890B}
AppName=NexRelay
AppVersion={#AppVersion}
AppVerName=NexRelay {#AppVersion}
AppPublisher=Ashish Singh
AppPublisherURL=https://github.com/AshishBytes/NexRelay-rs
AppSupportURL=https://github.com/AshishBytes/NexRelay-rs/discussions
AppUpdatesURL=https://github.com/AshishBytes/NexRelay-rs/releases
DefaultDirName={localappdata}\Programs\NexRelay
DefaultGroupName=NexRelay
DisableProgramGroupPage=yes
DirExistsWarning=no
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed={#AllowedArch}
ArchitecturesInstallIn64BitMode={#ArchMode}
OutputDir={#OutDir}
OutputBaseFilename=nexrelay-windows-{#Arch}-{#Tag}-setup
LicenseFile={#RepoRoot}\LICENSE
SetupIconFile={#RepoRoot}\assets\nexrelay.ico
UninstallDisplayName=NexRelay
UninstallDisplayIcon={app}\nexrelay-desktop.exe
Compression=lzma2/ultra64
SolidCompression=yes
WizardStyle=modern

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#BinDir}\nexrelay-desktop.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BinDir}\nexrelay.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#RepoRoot}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{group}\NexRelay"; Filename: "{app}\nexrelay-desktop.exe"
Name: "{group}\Uninstall NexRelay"; Filename: "{uninstallexe}"
Name: "{autodesktop}\NexRelay"; Filename: "{app}\nexrelay-desktop.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\nexrelay-desktop.exe"; Description: "{cm:LaunchProgram,NexRelay}"; Flags: nowait postinstall skipifsilent
