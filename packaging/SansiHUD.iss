; Script opcional para compilar un instalador grafico SansiHUD-Setup.exe con Inno Setup 6
#define MyAppName "SansiHUD"
#define MyAppVersion "0.2.0"
#define MyAppExeName "sansihud.exe"

[Setup]
AppName={#MyAppName}
AppVersion={#MyAppVersion}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
OutputDir=..\dist
OutputBaseFilename=SansiHUD-Setup-v{#MyAppVersion}
SetupIconFile=..\crates\monitor-app\resources\sansihud.ico
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
AppMutex=Local\SansiHUD_SingleInstance_Mutex
UninstallDisplayIcon={app}\{#MyAppExeName}

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[Files]
Source: "..\dist\SansiHUD\sansihud.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\SansiHUD\sansihud_hook.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\SansiHUD\LEEME.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\dist\SansiHUD\modules\*"; DestDir: "{app}\modules"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Parameters: "--open"
Name: "{group}\Desinstalar {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Parameters: "--open"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Crear acceso directo en el Escritorio"; GroupDescription: "Accesos adicionales:"

[Run]
Filename: "winget"; Parameters: "install --id namazso.PawnIO -e --accept-package-agreements --accept-source-agreements"; Flags: runhidden skipifdoesntexist; Check: NeedsPawnIo
Filename: "{app}\{#MyAppExeName}"; Parameters: "--open"; Description: "Abrir SansiHUD"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "taskkill"; Parameters: "/F /IM sansihud.exe"; Flags: runhidden
Filename: "schtasks"; Parameters: "/Delete /TN ""SansiHUD_Autostart"" /F"; Flags: runhidden
Filename: "reg"; Parameters: "delete ""HKCU\Software\Microsoft\Windows\CurrentVersion\Run"" /v ""SansiHUD"" /f"; Flags: runhidden

[Code]
function NeedsPawnIo(): Boolean;
begin
  Result := not FileExists(ExpandConstant('{commonpf}\PawnIO\PawnIOLib.dll'));
end;
