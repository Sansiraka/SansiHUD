$ErrorActionPreference = "Stop"

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    $psExe = Join-Path $env:SystemRoot "System32\WindowsPowerShell\v1.0\powershell.exe"
    $proc = Start-Process -FilePath $psExe -Verb RunAs -WorkingDirectory $env:TEMP -ArgumentList @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`"") -Wait -PassThru
    exit $proc.ExitCode
}

function Invoke-NativeQuiet {
    param(
        [Parameter(Mandatory = $true)]
        [string]$CommandLine
    )
    $prev = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    try {
        & cmd.exe /c "$CommandLine >nul 2>&1" | Out-Null
        return $LASTEXITCODE
    } finally {
        $ErrorActionPreference = $prev
    }
}

try {
    $sourceDir = Split-Path -Parent $MyInvocation.MyCommand.Path
    $installDir = Join-Path $env:ProgramFiles "SansiHUD"
    $psExe = Join-Path $env:SystemRoot "System32\WindowsPowerShell\v1.0\powershell.exe"

    Write-Host "=============================================" -ForegroundColor Cyan
    Write-Host "   Instalador de SansiHUD (Windows x64)      " -ForegroundColor Cyan
    Write-Host "=============================================" -ForegroundColor Cyan
    Write-Host ""

    # 1. Cerrar instancia previa si estuviera abierta
    Write-Host "[1/5] Verificando procesos en ejecucion..."
    foreach ($procName in @("sansihud", "pulsehud")) {
        $running = Get-Process -Name $procName -ErrorAction SilentlyContinue
        if ($running) {
            Write-Host "      Cerrando instancia anterior ($procName)..."
            $running | Stop-Process -Force -ErrorAction SilentlyContinue
            Start-Sleep -Milliseconds 500
        }
    }

    # 2. Copiar binarios y módulos LGPL externos
    Write-Host "[2/5] Copiando archivos en $installDir..."
    New-Item -ItemType Directory -Force -Path $installDir | Out-Null
    New-Item -ItemType Directory -Force -Path (Join-Path $installDir "modules") | Out-Null

    foreach ($file in @("sansihud.exe", "sansihud_hook.dll", "LEEME.txt", "LICENSE", "LICENCIAS.txt", "Desinstalar.ps1", "Desinstalar_SansiHUD.bat")) {
        $src = Join-Path $sourceDir $file
        if (Test-Path $src) {
            Copy-Item -Path $src -Destination (Join-Path $installDir $file) -Force
        }
    }

    $srcModules = Join-Path $sourceDir "modules"
    if (Test-Path $srcModules) {
        Copy-Item -Path (Join-Path $srcModules "*") -Destination (Join-Path $installDir "modules") -Force
    }

    # 3. Verificar e instalar driver firmado PawnIO para temperatura nativa de CPU
    Write-Host "[3/5] Verificando driver PawnIO..."
    $pawnIoDll = Join-Path $env:ProgramFiles "PawnIO\PawnIOLib.dll"
    if (-not (Test-Path $pawnIoDll)) {
        $winget = Get-Command winget -ErrorAction SilentlyContinue
        if ($winget) {
            Write-Host "      PawnIO no detectado. Instalando via winget (namazso.PawnIO)..." -ForegroundColor Yellow
            $prev = $ErrorActionPreference
            $ErrorActionPreference = "Continue"
            & winget install --id namazso.PawnIO -e --accept-package-agreements --accept-source-agreements
            $ErrorActionPreference = $prev
            if (-not (Test-Path $pawnIoDll)) {
                Write-Warning "No se pudo completar la instalacion automatica de PawnIO. Puedes instalarlo manualmente desde https://pawnio.eu/"
            }
        } else {
            Write-Warning "PawnIO no esta instalado y winget no esta disponible. Instala PawnIO desde https://pawnio.eu/ para leer temperatura CPU nativa."
        }
    } else {
        Write-Host "      PawnIO ya esta instalado correctamente." -ForegroundColor Green
    }

    # 4. Crear accesos directos y registro en Aplicaciones instaladas de Windows
    Write-Host "[4/5] Creando accesos directos y registro de desinstalacion..."
    $shell = New-Object -ComObject WScript.Shell
    $exePath = Join-Path $installDir "sansihud.exe"

    $startMenuDir = Join-Path $env:ProgramData "Microsoft\Windows\Start Menu\Programs\SansiHUD"
    New-Item -ItemType Directory -Force -Path $startMenuDir | Out-Null

    $scStart = $shell.CreateShortcut((Join-Path $startMenuDir "SansiHUD.lnk"))
    $scStart.TargetPath = $exePath
    $scStart.Arguments = "--open"
    $scStart.WorkingDirectory = $installDir
    $scStart.IconLocation = "$exePath,0"
    $scStart.Description = "Monitor de rendimiento SansiHUD"
    $scStart.Save()

    $scUninst = $shell.CreateShortcut((Join-Path $startMenuDir "Desinstalar SansiHUD.lnk"))
    $scUninst.TargetPath = Join-Path $installDir "Desinstalar_SansiHUD.bat"
    $scUninst.WorkingDirectory = $env:TEMP
    $scUninst.Save()

    $desktopAns = Read-Host "Crear acceso directo en el Escritorio? [S/N] (Enter = S)"
    if ($desktopAns -eq "" -or $desktopAns -match "^[sSyY]") {
        $desktopPath = [Environment]::GetFolderPath("CommonDesktopDirectory")
        $scDesk = $shell.CreateShortcut((Join-Path $desktopPath "SansiHUD.lnk"))
        $scDesk.TargetPath = $exePath
        $scDesk.Arguments = "--open"
        $scDesk.WorkingDirectory = $installDir
        $scDesk.IconLocation = "$exePath,0"
        $scDesk.Save()
    }

    $uninstKey = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\SansiHUD"
    New-Item -Path $uninstKey -Force | Out-Null
    $totalBytes = (Get-ChildItem -Path $installDir -Recurse -File -ErrorAction SilentlyContinue | Measure-Object -Property Length -Sum).Sum
    $estKb = [int][Math]::Max(1, [Math]::Round($totalBytes / 1024))
    $appVersion = (Get-Item $exePath).VersionInfo.ProductVersion
    if (-not $appVersion) { $appVersion = "1.2.0" }
    Set-ItemProperty -Path $uninstKey -Name "DisplayName" -Value "SansiHUD"
    Set-ItemProperty -Path $uninstKey -Name "DisplayVersion" -Value $appVersion
    Set-ItemProperty -Path $uninstKey -Name "Publisher" -Value "Sansiraka"
    Set-ItemProperty -Path $uninstKey -Name "InstallLocation" -Value $installDir
    Set-ItemProperty -Path $uninstKey -Name "DisplayIcon" -Value "$exePath,0"
    Set-ItemProperty -Path $uninstKey -Name "UninstallString" -Value "`"$psExe`" -NoProfile -ExecutionPolicy Bypass -File `"$installDir\Desinstalar.ps1`""
    Set-ItemProperty -Path $uninstKey -Name "QuietUninstallString" -Value "`"$psExe`" -NoProfile -ExecutionPolicy Bypass -File `"$installDir\Desinstalar.ps1`" -Silent"
    Set-ItemProperty -Path $uninstKey -Name "EstimatedSize" -Value $estKb -Type DWord
    Set-ItemProperty -Path $uninstKey -Name "NoModify" -Value 1 -Type DWord
    Set-ItemProperty -Path $uninstKey -Name "NoRepair" -Value 1 -Type DWord

    # 5. Inicio automático al iniciar sesión en Windows
    Write-Host "[5/5] Configuracion de inicio con Windows..."
    $autoAns = Read-Host "Iniciar SansiHUD automaticamente al iniciar sesion en Windows? [S/N] (Enter = S)"
    if ($autoAns -eq "" -or $autoAns -match "^[sSyY]") {
        $prev = $ErrorActionPreference
        $ErrorActionPreference = "Continue"
        & schtasks.exe /Create /TN "SansiHUD_Autostart" /TR "`"$exePath`"" /SC ONLOGON /RL HIGHEST /F 2>&1 | Out-Null
        $code = $LASTEXITCODE
        $ErrorActionPreference = $prev
        if ($code -eq 0) {
            foreach ($regRun in @("HKCU:\Software\Microsoft\Windows\CurrentVersion\Run", "HKLM:\Software\Microsoft\Windows\CurrentVersion\Run")) {
                if (Test-Path $regRun) {
                    foreach ($valName in @("SansiHUD", "PulseHUD")) {
                        Remove-ItemProperty -Path $regRun -Name $valName -ErrorAction SilentlyContinue
                    }
                }
            }
            Write-Host "      Inicio automatico habilitado (con permisos elevados)." -ForegroundColor Green
        } else {
            Write-Warning "No se pudo crear la tarea programada. Puedes activarlo desde el icono de la bandeja o el editor web."
        }
    }

    Write-Host ""
    Write-Host "Instalacion completada en: $installDir" -ForegroundColor Green
    $launchAns = Read-Host "Deseas abrir SansiHUD ahora? [S/N] (Enter = S)"
    if ($launchAns -eq "" -or $launchAns -match "^[sSyY]") {
        Start-Process -FilePath $exePath -ArgumentList "--open" -WorkingDirectory $installDir
    }
    exit 0
} catch {
    Write-Host ""
    Write-Host "Error durante la instalacion: $($_.Exception.Message)" -ForegroundColor Red
    Read-Host "Presiona Enter para cerrar"
    exit 1
}
