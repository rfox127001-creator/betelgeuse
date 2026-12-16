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
SetupIconFile=..\..\assets\betelgeuse.ico
ChangesAssociations=yes
UninstallDisplayIcon={app}\betelgeuse.exe

[Files]
Source: "..\..\dist\betelgeuse\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{userprograms}\Betelgeuse"; Filename: "{app}\betelgeuse.exe"

; Offers Betelgeuse under "Open with" without changing the default program.
[Registry]
Root: HKCU; Subkey: "Software\Classes\Betelgeuse.Book"; ValueType: string; ValueData: "Book"; Flags: uninsdeletekey
Root: HKCU; Subkey: "Software\Classes\Betelgeuse.Book\DefaultIcon"; ValueType: string; ValueData: "{app}\betelgeuse.exe,0"
Root: HKCU; Subkey: "Software\Classes\Betelgeuse.Book\shell\open\command"; ValueType: string; ValueData: """{app}\betelgeuse.exe"" ""%1"""
Root: HKCU; Subkey: "Software\Classes\.pdf\OpenWithProgids"; ValueType: string; ValueName: "Betelgeuse.Book"; ValueData: ""; Flags: uninsdeletevalue
Root: HKCU; Subkey: "Software\Classes\.epub\OpenWithProgids"; ValueType: string; ValueName: "Betelgeuse.Book"; ValueData: ""; Flags: uninsdeletevalue

[Run]
Filename: "{app}\betelgeuse.exe"; Description: "Open Betelgeuse"; Flags: nowait postinstall skipifsilent
