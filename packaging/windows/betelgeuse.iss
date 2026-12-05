[Setup]
AppId=Betelgeuse
AppName=Betelgeuse
AppVersion={#AppVersion}
DefaultDirName={localappdata}\Programs\Betelgeuse
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
DisableProgramGroupPage=yes
OutputDir=..\..
OutputBaseFilename=betelgeuse-windows-x86_64-setup
Compression=lzma2
SolidCompression=yes
UninstallDisplayIcon={app}\betelgeuse.exe

[Files]
Source: "..\..\dist\betelgeuse\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{userprograms}\Betelgeuse"; Filename: "{app}\betelgeuse.exe"

[Run]
Filename: "{app}\betelgeuse.exe"; Description: "Open Betelgeuse"; Flags: nowait postinstall skipifsilent
