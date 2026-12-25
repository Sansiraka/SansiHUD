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
        Write-Host "[0/5] Intentando cerrar instancia previa de SansiHUD..." -ForegroundColor Yellow
        try {
            $running | Stop-Process -Force -ErrorAction Stop
            Start-Sleep -Milliseconds 300
        } catch {
            throw "SansiHUD esta abierto con permisos de Administrador (PID: $($running.Id -join ', ')). Cierralo desde el icono de la bandeja del sistema ('Salir de SansiHUD') y vuelve a ejecutar .\scripts\package.ps1."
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
    $appVersion = if ($cargoToml -match '(?m)^version\s*=\s*"([^"]+)"') { $Matches[1] } else { "0.2.0" }
    $distRoot = Join-Path $repoRoot "dist"
    $stageDir = Join-Path $distRoot "SansiHUD"
    $zipPath = Join-Path $distRoot "SansiHUD-v$appVersion-Windows-x64.zip"
    $sumsPath = Join-Path $distRoot "SHA256SUMS.txt"

    if (Test-Path $stageDir) { Remove-Item -Path $stageDir -Recurse -Force }
    Get-ChildItem -Path $distRoot -Filter "SansiHUD-v*-Windows-x64.zip" -ErrorAction SilentlyContinue | Remove-Item -Force
    New-Item -ItemType Directory -Force -Path (Join-Path $stageDir "modules") | Out-Null

    Copy-Item "target\release\sansihud.exe" -Destination $stageDir -Force
    Copy-Item "target\release\sansihud_hook.dll" -Destination $stageDir -Force
    Copy-Item "target\release\modules\*" -Destination (Join-Path $stageDir "modules") -Force
    Copy-Item "packaging\Instalar.ps1" -Destination $stageDir -Force
    Copy-Item "packaging\Instalar_SansiHUD.bat" -Destination $stageDir -Force
    Copy-Item "packaging\Desinstalar.ps1" -Destination $stageDir -Force
    Copy-Item "packaging\Desinstalar_SansiHUD.bat" -Destination $stageDir -Force
    Copy-Item "packaging\LEEME.txt" -Destination $stageDir -Force

    # Reemplazar el manifiesto embebido por rustc con sansihud.manifest (asInvoker + ComCtl32 v6 + PerMonitorV2)
    $manifestPath = Join-Path $repoRoot "crates\monitor-app\resources\sansihud.manifest"
    $stagedExe = Join-Path $stageDir "sansihud.exe"
    $manifestBytes = [System.IO.File]::ReadAllBytes($manifestPath)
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

    Write-Host "[5/5] Generando ZIP distribuible y SHA256SUMS.txt..." -ForegroundColor Cyan
    Compress-Archive -Path "$stageDir\*" -DestinationPath $zipPath -Force

    $hashTargets = @(
        (Join-Path $stageDir "sansihud.exe"),
        (Join-Path $stageDir "sansihud_hook.dll"),
        (Join-Path $stageDir "modules\IntelMSR.bin"),
        (Join-Path $stageDir "modules\AMDFamily17.bin"),
        $zipPath
    )
    $lines = foreach ($target in $hashTargets) {
        if (Test-Path $target) {
            $h = Get-FileHash -Path $target -Algorithm SHA256
            $rel = $target.Replace("$distRoot\", "")
            "$($h.Hash.ToLowerInvariant())  $rel"
        }
    }
    Set-Content -Path $sumsPath -Value $lines -Encoding UTF8

    $iscc = Get-Command ISCC -ErrorAction SilentlyContinue
    if ($iscc) {
        Write-Host "Compilando instalador Inno Setup opcional..." -ForegroundColor Cyan
        & $iscc.Source "packaging\SansiHUD.iss"
    }

    Write-Host ""
    Write-Host "Paquete listo en: $zipPath" -ForegroundColor Green
    Get-Content $sumsPath
} finally {
    Pop-Location
}
