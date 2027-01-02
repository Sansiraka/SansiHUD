param(
    [switch]$SkipTests
)

$ErrorActionPreference = "Stop"

$repoRoot = Split-Path -Parent $PSScriptRoot
Push-Location $repoRoot

try {
    $winlibsPkg = Get-ChildItem "$env:LOCALAPPDATA\Microsoft\WinGet\Packages" -Recurse -Filter "dlltool.exe" -ErrorAction SilentlyContinue | Select-Object -First 1
    $winlibsBin = if ($winlibsPkg) { $winlibsPkg.DirectoryName } else { "" }
    $env:PATH = "$env:USERPROFILE\.cargo\bin;$winlibsBin;$env:LOCALAPPDATA\Microsoft\WinGet\Links;$env:PATH"

    $running = Get-Process -Name "sansihud", "pulsehud" -ErrorAction SilentlyContinue
    if ($running) {
        $releaseExe = Join-Path $repoRoot "target\release\sansihud.exe"
        $releaseLocked = $false
        if (Test-Path $releaseExe) {
            try {
                $fs = [System.IO.File]::Open($releaseExe, [System.IO.FileMode]::Open, [System.IO.FileAccess]::ReadWrite, [System.IO.FileShare]::None)
                $fs.Close()
            } catch {
                $releaseLocked = $true
            }
        }
        if ($releaseLocked) {
            Write-Host "[0/5] Intentando cerrar instancia previa de SansiHUD que bloquea target\release..." -ForegroundColor Yellow
            try {
                $running | Stop-Process -Force -ErrorAction Stop
                Start-Sleep -Milliseconds 300
            } catch {
                throw "SansiHUD esta abierto con permisos de Administrador y bloquea target\release (PID: $($running.Id -join ', ')). Cierralo desde la bandeja del sistema ('Salir de SansiHUD') y vuelve a ejecutar .\scripts\package.ps1."
            }
        } else {
            Write-Host "[0/5] SansiHUD instalado esta activo (PID: $($running.Id -join ', ')), pero target\release esta libre; continuando..." -ForegroundColor Yellow
        }
    }

    if (-not $SkipTests) {
        Write-Host "[1/5] Ejecutando pruebas del workspace..." -ForegroundColor Cyan
        & cargo test --workspace
        if ($LASTEXITCODE -ne 0) { throw "cargo test fallo" }
    }

    Write-Host "[2/5] Compilando binarios release..." -ForegroundColor Cyan
    & cargo build --release --workspace
    if ($LASTEXITCODE -ne 0) { throw "cargo build --release fallo" }

    Write-Host "[3/5] Verificando portabilidad de DLLs..." -ForegroundColor Cyan
    $objdump = Get-Command objdump -ErrorAction SilentlyContinue
    if ($objdump) {
        foreach ($bin in @("target\release\sansihud.exe", "target\release\sansihud_hook.dll")) {
            $imports = & $objdump.Source -p $bin | Select-String "DLL Name"
            $forbidden = $imports | Select-String -Pattern "libgcc|libwinpthread|libstdc"
            if ($forbidden) {
                throw "Dependencia no portable detectada en ${bin}: $($forbidden -join ', ')"
            }
        }
        Write-Host "      OK: Solo DLLs nativas de Windows." -ForegroundColor Green
    } else {
        Write-Warning "objdump no encontrado; se omitio la verificacion de imports."
    }

    Write-Host "[4/5] Ensamblando paquete en dist\SansiHUD..." -ForegroundColor Cyan
    $cargoToml = Get-Content (Join-Path $repoRoot "Cargo.toml") -Raw
    $appVersion = if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') { $Matches[1] } else { "1.2.0" }

    # Verificar que la sección "Acerca de y Licencias" de la UI y LEEME.txt estén actualizadas a la versión actual
    $indexHtml = Get-Content (Join-Path $repoRoot "crates\monitor-web\static\index.html") -Raw
    if ($indexHtml -notmatch [regex]::Escape("Novedades en v$appVersion")) {
        throw "Falta actualizar 'Acerca de y Licencias' (Novedades en v$appVersion) en crates\monitor-web\static\index.html antes de empaquetar."
    }
    $leemeTxt = Get-Content (Join-Path $repoRoot "packaging\LEEME.txt") -Raw
    if ($leemeTxt -notmatch [regex]::Escape("v$appVersion")) {
        throw "Falta actualizar la versión v$appVersion en packaging\LEEME.txt antes de empaquetar."
    }
    $verBase = ($appVersion -split '-')[0]
    $verParts = @($verBase.Split('.'))
    while ($verParts.Count -lt 4) { $verParts += "0" }
    $appVersionQuad = ($verParts[0..3] -join '.')
    $distRoot = Join-Path $repoRoot "dist"
    $stageDir = Join-Path $distRoot "SansiHUD"
    $zipPath = Join-Path $distRoot "SansiHUD-v$appVersion-Windows-x64.zip"
    $setupExePath = Join-Path $distRoot "SansiHUD-Setup-v$appVersion.exe"
    $sumsPath = Join-Path $distRoot "SHA256SUMS.txt"

    if (Test-Path $stageDir) { Remove-Item -Path $stageDir -Recurse -Force }
    Get-ChildItem -Path $distRoot -Filter "SansiHUD-v*-Windows-x64.zip" -ErrorAction SilentlyContinue | Remove-Item -Force
    Get-ChildItem -Path $distRoot -Filter "SansiHUD-Setup-v*.exe" -ErrorAction SilentlyContinue | Remove-Item -Force
    New-Item -ItemType Directory -Force -Path (Join-Path $stageDir "modules") | Out-Null

    Copy-Item "target\release\sansihud.exe" -Destination $stageDir -Force
    Copy-Item "target\release\sansihud_hook.dll" -Destination $stageDir -Force
    Copy-Item "target\release\modules\*" -Destination (Join-Path $stageDir "modules") -Force
    Copy-Item "packaging\Instalar.ps1" -Destination $stageDir -Force
    Copy-Item "packaging\Instalar_SansiHUD.bat" -Destination $stageDir -Force
    Copy-Item "packaging\Desinstalar.ps1" -Destination $stageDir -Force
    Copy-Item "packaging\Desinstalar_SansiHUD.bat" -Destination $stageDir -Force
    Copy-Item "packaging\LEEME.txt" -Destination $stageDir -Force
    Copy-Item "LICENSE" -Destination $stageDir -Force
    Copy-Item "packaging\LICENCIAS.txt" -Destination $stageDir -Force

    # Reemplazar el manifiesto embebido por rustc con sansihud.manifest (asInvoker + ComCtl32 v6 + PerMonitorV2)
    # inyectando dinámicamente la versión leída de Cargo.toml.
    $manifestPath = Join-Path $repoRoot "crates\monitor-app\resources\sansihud.manifest"
    $stagedExe = Join-Path $stageDir "sansihud.exe"
    $manifestText = [System.IO.File]::ReadAllText($manifestPath, [System.Text.Encoding]::UTF8)
    $manifestText = [regex]::Replace(
        $manifestText,
        '(?s)(version=")[^"]+("[^>]*name="SansiHUD\.App")',
        "`${1}$appVersionQuad`${2}"
    )
    $manifestBytes = [System.Text.Encoding]::UTF8.GetBytes($manifestText)
    Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

public static class Win32ManifestUpdater {
    private delegate bool EnumResLangProc(IntPtr hModule, IntPtr lpszType, IntPtr lpszName, ushort wIDLanguage, IntPtr lParam);

    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    private static extern IntPtr LoadLibraryEx(string lpFileName, IntPtr hFile, uint dwFlags);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool FreeLibrary(IntPtr hModule);

    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    private static extern bool EnumResourceLanguages(IntPtr hModule, IntPtr lpType, IntPtr lpName, EnumResLangProc lpEnumFunc, IntPtr lParam);

    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    private static extern IntPtr BeginUpdateResource(string pFileName, bool bDeleteExistingResources);

    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    private static extern bool UpdateResource(IntPtr hUpdate, IntPtr lpType, IntPtr lpName, ushort wLanguage, byte[] lpData, uint cbData);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool EndUpdateResource(IntPtr hUpdate, bool fDiscard);

    public static void ReplaceManifest(string exePath, byte[] manifestBytes) {
        var langs = new List<ushort>();
        IntPtr hMod = LoadLibraryEx(exePath, IntPtr.Zero, 0x00000002); // LOAD_LIBRARY_AS_DATAFILE
        if (hMod != IntPtr.Zero) {
            try {
                EnumResourceLanguages(hMod, (IntPtr)24, (IntPtr)1, (m, t, n, lang, lp) => {
                    langs.Add(lang);
                    return true;
                }, IntPtr.Zero);
            } finally {
                FreeLibrary(hMod);
            }
        }

        IntPtr hUpd = BeginUpdateResource(exePath, false);
        if (hUpd == IntPtr.Zero) throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
        try {
            foreach (ushort oldLang in langs) {
                if (oldLang != 1033) {
                    UpdateResource(hUpd, (IntPtr)24, (IntPtr)1, oldLang, null, 0);
                }
            }
            if (!UpdateResource(hUpd, (IntPtr)24, (IntPtr)1, 1033, manifestBytes, (uint)manifestBytes.Length)) {
                throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
            }
            if (!EndUpdateResource(hUpd, false)) {
                throw new System.ComponentModel.Win32Exception(Marshal.GetLastWin32Error());
            }
        } catch {
            EndUpdateResource(hUpd, true);
            throw;
        }
    }
}
"@
    [Win32ManifestUpdater]::ReplaceManifest($stagedExe, $manifestBytes)
    # Actualizar tambien target\release\sansihud.exe si se desea probar directamente desde target\release
    try { [Win32ManifestUpdater]::ReplaceManifest((Join-Path $repoRoot "target\release\sansihud.exe"), $manifestBytes) } catch {}

    Write-Host "[5/5] Generando ZIP distribuible, instalador .exe (si Inno Setup 6 está disponible) y SHA256SUMS.txt..." -ForegroundColor Cyan
    Compress-Archive -Path "$stageDir\*" -DestinationPath $zipPath -Force

    $isccPath = $null
    $isccCmd = Get-Command ISCC -ErrorAction SilentlyContinue
    if ($isccCmd) {
        $isccPath = $isccCmd.Source
    } else {
        foreach ($candidate in @(
            "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
            "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
        )) {
            if ($candidate -and (Test-Path $candidate)) {
                $isccPath = $candidate
                break
            }
        }
    }

    if ($isccPath) {
        Write-Host "      Compilando instalador Inno Setup con $isccPath..." -ForegroundColor Cyan
        & $isccPath "/DMyAppVersion=$appVersion" "/DMyAppVersionQuad=$appVersionQuad" "packaging\SansiHUD.iss"
        if ($LASTEXITCODE -ne 0) { throw "ISCC.exe falló al compilar packaging\SansiHUD.iss" }
    } else {
        Write-Warning "Inno Setup 6 (ISCC.exe) no encontrado; se omitió la generación de SansiHUD-Setup-v$appVersion.exe."
    }

    $hashTargets = @(
        (Join-Path $stageDir "sansihud.exe"),
        (Join-Path $stageDir "sansihud_hook.dll"),
        (Join-Path $stageDir "modules\IntelMSR.bin"),
        (Join-Path $stageDir "modules\AMDFamily17.bin"),
        $zipPath,
        $setupExePath
    )
    $lines = foreach ($target in $hashTargets) {
        if (Test-Path $target) {
            $h = Get-FileHash -Path $target -Algorithm SHA256
            $rel = $target.Replace("$distRoot\", "")
            "$($h.Hash.ToLowerInvariant())  $rel"
        }
    }
    Set-Content -Path $sumsPath -Value $lines -Encoding UTF8

    Write-Host ""
    Write-Host "Paquete portátil listo en: $zipPath" -ForegroundColor Green
    if (Test-Path $setupExePath) {
        Write-Host "Instalador .exe listo en: $setupExePath" -ForegroundColor Green
    }
    Get-Content $sumsPath
} finally {
    Pop-Location
}
