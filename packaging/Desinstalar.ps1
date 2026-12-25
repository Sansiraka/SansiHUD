param(
    [switch]$Silent
)

$ErrorActionPreference = "Stop"

$isAdmin = ([Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    $psExe = Join-Path $env:SystemRoot "System32\WindowsPowerShell\v1.0\powershell.exe"
    $argList = @("-NoProfile", "-ExecutionPolicy", "Bypass", "-File", "`"$PSCommandPath`"")
    if ($Silent) {
        $argList += "-Silent"
    }
    $proc = Start-Process -FilePath $psExe -Verb RunAs -WorkingDirectory $env:TEMP -ArgumentList $argList -Wait -PassThru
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
    } finally {
        $ErrorActionPreference = $prev
    }
}

try {
    # Salir del directorio de instalacion para no mantener bloqueos sobre la carpeta
    $scriptDir = Split-Path -Parent $MyInvocation.MyCommand.Path
    Set-Location $env:TEMP
    [Environment]::CurrentDirectory = $env:TEMP

    $defaultInstallDir = Join-Path $env:ProgramFiles "SansiHUD"
    $uninstallKeyPath = "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\SansiHUD"

    $candidateDirs = New-Object System.Collections.Generic.List[string]
    $candidateDirs.Add($defaultInstallDir)

    if (Test-Path $uninstallKeyPath) {
        try {
            $regLoc = (Get-ItemProperty -Path $uninstallKeyPath -ErrorAction SilentlyContinue).InstallLocation
            if ($regLoc -and -not ($candidateDirs -contains $regLoc)) {
                $candidateDirs.Add($regLoc)
            }
        } catch {}
    }

    # Si este script corre desde una carpeta instalada (donde no esta Instalar_SansiHUD.bat), incluirla
    if (-not (Test-Path (Join-Path $scriptDir "Instalar_SansiHUD.bat"))) {
        if (-not ($candidateDirs -contains $scriptDir)) {
            $candidateDirs.Add($scriptDir)
        }
    }

    Write-Host "=============================================" -ForegroundColor Yellow
    Write-Host "   Desinstalador de SansiHUD (Windows x64)   " -ForegroundColor Yellow
    Write-Host "=============================================" -ForegroundColor Yellow
    Write-Host ""

    Write-Host "[1/5] Cerrando procesos activos de SansiHUD..."
    foreach ($procName in @("sansihud", "pulsehud")) {
        $procs = Get-Process -Name $procName -ErrorAction SilentlyContinue
        if ($procs) {
            $procs | Stop-Process -Force -ErrorAction SilentlyContinue
            foreach ($p in $procs) {
                try { $p.WaitForExit(3000) | Out-Null } catch {}
            }
        }
    }
    Start-Sleep -Milliseconds 350

    Write-Host "[2/5] Eliminando inicio automatico y sesiones ETW..."
    Invoke-NativeQuiet 'logman stop "SansiHUD_ETW_PresentTrace" -ets'
    Invoke-NativeQuiet 'schtasks /Delete /TN "SansiHUD_Autostart" /F'
    Invoke-NativeQuiet 'schtasks /Delete /TN "PulseHUD_Autostart" /F'

    foreach ($regRun in @(
        "HKCU:\Software\Microsoft\Windows\CurrentVersion\Run",
        "HKLM:\Software\Microsoft\Windows\CurrentVersion\Run"
    )) {
        if (Test-Path $regRun) {
            foreach ($valName in @("SansiHUD", "PulseHUD")) {
                Remove-ItemProperty -Path $regRun -Name $valName -ErrorAction SilentlyContinue
            }
        }
    }

    Write-Host "[3/5] Eliminando accesos directos y registro de Windows..."
    foreach ($smDir in @(
        (Join-Path $env:ProgramData "Microsoft\Windows\Start Menu\Programs\SansiHUD"),
        (Join-Path $env:APPDATA "Microsoft\Windows\Start Menu\Programs\SansiHUD")
    )) {
        if (Test-Path $smDir) {
            Remove-Item -Path $smDir -Recurse -Force -ErrorAction SilentlyContinue
        }
    }

    foreach ($deskDir in @(
        [Environment]::GetFolderPath("CommonDesktopDirectory"),
        [Environment]::GetFolderPath("Desktop")
    )) {
        if ($deskDir) {
            $deskLink = Join-Path $deskDir "SansiHUD.lnk"
            if (Test-Path $deskLink) {
                Remove-Item -Path $deskLink -Force -ErrorAction SilentlyContinue
            }
        }
    }

    foreach ($uninstKey in @(
        "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\SansiHUD",
        "HKCU:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\SansiHUD"
    )) {
        if (Test-Path $uninstKey) {
            Remove-Item -Path $uninstKey -Recurse -Force -ErrorAction SilentlyContinue
        }
    }

    Write-Host "[4/5] Configuracion y escenas de usuario..."
    $cfgDir = Join-Path $env:LOCALAPPDATA "SansiHUD"
    if (Test-Path $cfgDir) {
        if (-not $Silent) {
            $delCfg = Read-Host "Eliminar tambien tus escenas guardadas en $cfgDir? [S/N] (Enter = N)"
            if ($delCfg -match "^[sSyY]") {
                Remove-Item -Path $cfgDir -Recurse -Force -ErrorAction SilentlyContinue
                Write-Host "      Configuracion eliminada."
            }
        }
    }

    Write-Host "[5/5] Eliminando archivos de instalacion..."
    $normalizedScriptDir = $scriptDir.TrimEnd('\')
    $deferredDeleteDirs = New-Object System.Collections.Generic.List[string]
    foreach ($dir in $candidateDirs) {
        if (-not $dir -or -not (Test-Path $dir)) { continue }
        $normalizedTarget = $dir.TrimEnd('\')

        # Si existe desinstalador de Inno Setup, ejecutarlo silenciosamente primero
        $innoUninst = Join-Path $normalizedTarget "unins000.exe"
        if (Test-Path $innoUninst) {
            try {
                Start-Process -FilePath $innoUninst -ArgumentList "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART" -WorkingDirectory $env:TEMP -Wait | Out-Null
            } catch {}
        }

        if (-not (Test-Path $normalizedTarget)) { continue }

        if ($normalizedScriptDir.Equals($normalizedTarget, [System.StringComparison]::OrdinalIgnoreCase)) {
            # El script corre desde dentro de la carpeta instalada: programar borrado tras salir de este proceso y del .bat
            $deferredDeleteDirs.Add($normalizedTarget)
        } else {
            $removed = $false
            for ($try = 0; $try -lt 4; $try++) {
                try {
                    Remove-Item -Path $normalizedTarget -Recurse -Force -ErrorAction Stop
                    $removed = $true
                    break
                } catch {
                    Start-Sleep -Milliseconds 400
                }
            }
            if (-not $removed -and (Test-Path $normalizedTarget)) {
                Write-Warning "Algunos archivos en '$normalizedTarget' estan en uso (cierra cualquier juego abierto e intenta de nuevo)."
            }
        }
    }

    Write-Host ""
    Write-Host "SansiHUD se ha desinstalado correctamente." -ForegroundColor Green
    if (-not $Silent) {
        Read-Host "Presiona Enter para cerrar"
    }

    foreach ($target in $deferredDeleteDirs) {
        $cmdArgs = "/c for /L %i in (1,1,12) do (rmdir /s /q `"$target`" >nul 2>&1 & if not exist `"$target`" exit /b 0 & ping -n 2 127.0.0.1 >nul)"
        Start-Process -FilePath "cmd.exe" -WindowStyle Hidden -WorkingDirectory $env:TEMP -ArgumentList $cmdArgs
    }
    exit 0
} catch {
    Write-Host ""
    Write-Host "Error durante la desinstalacion: $($_.Exception.Message)" -ForegroundColor Red
    if (-not $Silent) {
        Read-Host "Presiona Enter para cerrar"
    }
    exit 1
}
