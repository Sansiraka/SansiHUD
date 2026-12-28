; Instalador gráfico de SansiHUD para Windows x64 (Inno Setup 6)
#define MyAppName "SansiHUD"
#define MyAppPublisher "Sansiraka"
#define MyAppURL "https://github.com/Sansiraka/SansiHUD"
#define MyAppExeName "sansihud.exe"

#ifndef MyAppVersion
  #define MyAppVersion "1.0.1"
#endif
#ifndef MyAppVersionQuad
  #define MyAppVersionQuad "1.0.1.0"
#endif

[Setup]
AppId={{D64E5C7A-8B41-4A9E-9F23-7C5A8E1B4D20}
AppName={#MyAppName}
AppVersion={#MyAppVersion}
AppVerName={#MyAppName} v{#MyAppVersion}
AppPublisher={#MyAppPublisher}
AppPublisherURL={#MyAppURL}
AppSupportURL={#MyAppURL}/issues
AppUpdatesURL={#MyAppURL}/releases
VersionInfoVersion={#MyAppVersionQuad}
VersionInfoCompany={#MyAppPublisher}
VersionInfoProductName={#MyAppName}
VersionInfoDescription=Instalador de {#MyAppName}
UninstallDisplayName={#MyAppName}
UninstallDisplayIcon={app}\{#MyAppExeName}
DefaultDirName={autopf}\{#MyAppName}
DefaultGroupName={#MyAppName}
LicenseFile=LICENCIAS.txt
OutputDir=..\dist
OutputBaseFilename=SansiHUD-Setup-v{#MyAppVersion}
SetupIconFile=..\crates\monitor-app\resources\sansihud.ico
Compression=lzma2
SolidCompression=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
AppMutex=Local\SansiHUD_SingleInstance_Mutex
CloseApplications=yes
CloseApplicationsFilter=sansihud.exe,sansihud_hook.dll
RestartApplications=no
WizardStyle=modern

[Languages]
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"

[Types]
Name: "standard"; Description: "Instalación recomendada (sin inyección, compatible con Anti-Cheat)"
Name: "full"; Description: "Completa (incluye Hook DX11 opcional para Fullscreen Exclusivo x64)"
Name: "custom"; Description: "Personalizada"; Flags: iscustom

[Components]
Name: "core"; Description: "SansiHUD (Overlay ETW, Editor Web, vista OBS y módulos PawnIO)"; Types: standard full custom; Flags: fixed
Name: "dx11hook"; Description: "Hook DX11 opcional (solo juegos x64 sin Anti-Cheat en Fullscreen Exclusivo)"; Types: full

[Files]
Source: "..\dist\SansiHUD\sansihud.exe"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\dist\SansiHUD\LEEME.txt"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\dist\SansiHUD\LICENSE"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\dist\SansiHUD\LICENCIAS.txt"; DestDir: "{app}"; Components: core; Flags: ignoreversion
Source: "..\dist\SansiHUD\modules\*"; DestDir: "{app}\modules"; Components: core; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "..\dist\SansiHUD\sansihud_hook.dll"; DestDir: "{app}"; Components: dx11hook; Flags: ignoreversion

[Icons]
Name: "{group}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Parameters: "--open"; WorkingDir: "{app}"
Name: "{group}\Licencias y créditos"; Filename: "{app}\LICENCIAS.txt"
Name: "{group}\Desinstalar {#MyAppName}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\{#MyAppName}"; Filename: "{app}\{#MyAppExeName}"; Parameters: "--open"; WorkingDir: "{app}"; Tasks: desktopicon

[Tasks]
Name: "desktopicon"; Description: "Crear acceso directo en el Escritorio"; GroupDescription: "Accesos adicionales:"
Name: "autostart"; Description: "Iniciar SansiHUD automáticamente al iniciar sesión en Windows (con permisos elevados)"; GroupDescription: "Integración con Windows:"
Name: "pawnio"; Description: "Instalar driver firmado PawnIO si falta (temperatura nativa de CPU)"; GroupDescription: "Sensores opcionales:"

[Run]
Filename: "{app}\{#MyAppExeName}"; Parameters: "--open"; WorkingDir: "{app}"; Description: "Abrir SansiHUD ahora"; Flags: nowait postinstall skipifsilent

[UninstallRun]
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM sansihud.exe"; Flags: runhidden; RunOnceId: "KillSansiHUD"
Filename: "{sys}\taskkill.exe"; Parameters: "/F /IM pulsehud.exe"; Flags: runhidden; RunOnceId: "KillLegacyPulseHUD"
Filename: "{sys}\logman.exe"; Parameters: "stop ""SansiHUD_ETW_PresentTrace"" -ets"; Flags: runhidden; RunOnceId: "StopSansiEtw"
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /TN ""SansiHUD_Autostart"" /F"; Flags: runhidden; RunOnceId: "DelSansiTask"
Filename: "{sys}\schtasks.exe"; Parameters: "/Delete /TN ""PulseHUD_Autostart"" /F"; Flags: runhidden; RunOnceId: "DelLegacyTask"
Filename: "{sys}\reg.exe"; Parameters: "delete ""HKCU\Software\Microsoft\Windows\CurrentVersion\Run"" /v ""SansiHUD"" /f"; Flags: runhidden; RunOnceId: "DelRegHKCU"
Filename: "{sys}\reg.exe"; Parameters: "delete ""HKCU\Software\Microsoft\Windows\CurrentVersion\Run"" /v ""PulseHUD"" /f"; Flags: runhidden; RunOnceId: "DelRegLegacyHKCU"
Filename: "{sys}\reg.exe"; Parameters: "delete ""HKLM\Software\Microsoft\Windows\CurrentVersion\Run"" /v ""SansiHUD"" /f"; Flags: runhidden; RunOnceId: "DelRegHKLM"

[Code]
function PawnIoInstalled(): Boolean;
begin
  Result := FileExists(ExpandConstant('{commonpf}\PawnIO\PawnIOLib.dll'));
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ResultCode: Integer;
begin
  { Cerrar suavemente/forzado instancia previa antes de sobrescribir binarios en actualización }
  Exec(ExpandConstant('{sys}\taskkill.exe'), '/F /IM sansihud.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  Sleep(250);
  Result := '';
end;

procedure InstallPawnIoIfNeeded();
var
  ResultCode: Integer;
  WingetOk: Boolean;
begin
  if PawnIoInstalled() then
    Exit;

  WingetOk := Exec(
    'cmd.exe',
    '/c winget install --id namazso.PawnIO -e --accept-package-agreements --accept-source-agreements',
    '',
    SW_SHOWNORMAL,
    ewWaitUntilTerminated,
    ResultCode
  );

  if (not WingetOk) or (not PawnIoInstalled()) then
  begin
    if not WizardSilent() then
    begin
      MsgBox(
        'No se pudo instalar automáticamente el driver PawnIO (puede faltar conexión a Internet o winget).' + #13#10 + #13#10 +
        'SansiHUD quedó instalado igualmente y funciona con todos los demás sensores.' + #13#10 +
        'Cuando quieras activar la temperatura nativa de CPU, instala PawnIO desde:' + #13#10 +
        'https://pawnio.eu/',
        mbInformation,
        MB_OK
      );
    end;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  ResultCode: Integer;
begin
  if CurStep = ssPostInstall then
  begin
    if WizardIsTaskSelected('autostart') then
    begin
      Exec(
        ExpandConstant('{sys}\schtasks.exe'),
        '/Create /TN "SansiHUD_Autostart" /TR "\"' + ExpandConstant('{app}\{#MyAppExeName}') + '\"" /SC ONLOGON /RL HIGHEST /F',
        '',
        SW_HIDE,
        ewWaitUntilTerminated,
        ResultCode
      );
      { Evitar entradas duplicadas en Run si antes se usaba sin elevación }
      Exec(ExpandConstant('{sys}\reg.exe'), 'delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v "SansiHUD" /f', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
      Exec(ExpandConstant('{sys}\reg.exe'), 'delete "HKCU\Software\Microsoft\Windows\CurrentVersion\Run" /v "PulseHUD" /f', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
      Exec(ExpandConstant('{sys}\schtasks.exe'), '/Delete /TN "PulseHUD_Autostart" /F', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    end;

    if WizardIsTaskSelected('pawnio') then
      InstallPawnIoIfNeeded();
  end;
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  CfgDir: String;
begin
  if CurUninstallStep = usPostUninstall then
  begin
    CfgDir := ExpandConstant('{localappdata}\SansiHUD');
    if (not UninstallSilent()) and DirExists(CfgDir) then
    begin
      if MsgBox(
        '¿Deseas eliminar también tus escenas guardadas y registros de SansiHUD en:' + #13#10 + CfgDir + '?',
        mbConfirmation,
        MB_YESNO or MB_DEFBUTTON2
      ) = IDYES then
      begin
        DelTree(CfgDir, True, True, True);
      end;
    end;
  end;
end;
