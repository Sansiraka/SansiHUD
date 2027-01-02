use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    copy_pawnio_modules(&manifest_dir, &out_dir);
    embed_windows_resources(&manifest_dir, &out_dir);
}

fn copy_pawnio_modules(manifest_dir: &Path, out_dir: &Path) {
    let src_modules = manifest_dir.join("..").join("..").join("modules");
    println!("cargo:rerun-if-changed={}", src_modules.display());

    if !src_modules.is_dir() {
        return;
    }

    let profile = env::var("PROFILE").unwrap_or_else(|_| "debug".to_string());
    // Soporta tanto target/<profile>/build/<crate>-<hash>/out como build/<crate>/<hash>/out.
    let profile_dir = out_dir
        .ancestors()
        .find(|p| p.file_name().and_then(|n| n.to_str()) == Some("build"))
        .and_then(|b| b.parent())
        .or_else(|| {
            out_dir
                .ancestors()
                .find(|p| p.file_name().and_then(|n| n.to_str()) == Some(profile.as_str()))
        });

    if let Some(profile_dir) = profile_dir {
        let dst_modules = profile_dir.join("modules");
        let _ = fs::create_dir_all(&dst_modules);
        if let Ok(entries) = fs::read_dir(&src_modules) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file() {
                    if let Some(name) = path.file_name() {
                        let _ = fs::copy(&path, dst_modules.join(name));
                    }
                }
            }
        }
    }
}

fn parse_version_quad(version: &str) -> (u16, u16, u16, u16) {
    let clean = version.split('-').next().unwrap_or(version);
    let mut parts = clean.split('.').map(|s| s.parse::<u16>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn embed_windows_resources(manifest_dir: &Path, out_dir: &Path) {
    let res_dir = manifest_dir.join("resources");
    let rc_file = res_dir.join("sansihud.rc");
    let manifest_file = res_dir.join("sansihud.manifest");
    let ico_file = res_dir.join("sansihud.ico");

    println!("cargo:rerun-if-changed={}", rc_file.display());
    println!("cargo:rerun-if-changed={}", manifest_file.display());
    println!("cargo:rerun-if-changed={}", ico_file.display());

    if !ico_file.is_file() {
        return;
    }

    let pkg_version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "1.2.0".to_string());
    let quad = parse_version_quad(&pkg_version);
    let quad_comma = format!("{},{},{},{}", quad.0, quad.1, quad.2, quad.3);
    let quad_dot = format!("{}.{}.{}.{}", quad.0, quad.1, quad.2, quad.3);

    // Copiar recursos a OUT_DIR para evitar problemas de espacios en rutas con windres.
    let staged_ico = out_dir.join("sansihud.ico");
    let _ = fs::copy(&ico_file, &staged_ico);

    // Nota: el manifiesto RT_MANIFEST (asInvoker + ComCtl32 v6 + PerMonitorV2) lo reemplaza
    // scripts/package.ps1 con UpdateResource porque MinGW ld ya enlaza default-manifest.o
    // y embeber otro recurso tipo 24 produce ".rsrc merge failure: multiple non-default manifests".
    let rc_contents = format!(
        "1 ICON \"sansihud.ico\"\n\
         1 VERSIONINFO\n\
         FILEVERSION {quad_comma}\n\
         PRODUCTVERSION {quad_comma}\n\
         FILEFLAGSMASK 0x3fL\n\
         FILEFLAGS 0x0L\n\
         FILEOS 0x40004L\n\
         FILETYPE 0x1L\n\
         FILESUBTYPE 0x0L\n\
         BEGIN\n\
           BLOCK \"StringFileInfo\"\n\
           BEGIN\n\
             BLOCK \"0C0A04B0\"\n\
             BEGIN\n\
               VALUE \"CompanyName\", \"Sansiraka\"\n\
               VALUE \"FileDescription\", \"SansiHUD - Monitor de Rendimiento\"\n\
               VALUE \"FileVersion\", \"{quad_dot}\"\n\
               VALUE \"InternalName\", \"sansihud\"\n\
               VALUE \"LegalCopyright\", \"Copyright (c) 2026 Sansiraka (MIT). PawnIO.Modules (LGPL-2.1-or-later).\"\n\
               VALUE \"OriginalFilename\", \"sansihud.exe\"\n\
               VALUE \"ProductName\", \"SansiHUD\"\n\
               VALUE \"ProductVersion\", \"{pkg_version}\"\n\
             END\n\
           END\n\
           BLOCK \"VarFileInfo\"\n\
           BEGIN\n\
             VALUE \"Translation\", 0x0C0A, 1200\n\
           END\n\
         END\n"
    );

    let gen_rc = out_dir.join("sansihud_gen.rc");
    if fs::write(&gen_rc, rc_contents).is_err() {
        return;
    }

    let res_obj = out_dir.join("sansihud_res.o");
    let windres = find_windres_executable();
    let status = Command::new(&windres)
        .current_dir(out_dir)
        .args(["-c", "65001", "sansihud_gen.rc", "-O", "coff", "-o"])
        .arg(&res_obj)
        .status();

    match status {
        Ok(s) if s.success() && res_obj.is_file() => {
            println!("cargo:rustc-link-arg-bin=sansihud={}", res_obj.display());
        }
        Ok(s) => {
            println!(
                "cargo:warning=windres falló al compilar sansihud_gen.rc (código {s:?}); se omitió el recurso Win32"
            );
        }
        Err(e) => {
            println!(
                "cargo:warning=No se encontró windres ({e}); se omitió el recurso Win32"
            );
        }
    }
}

fn find_windres_executable() -> PathBuf {
    if let Ok(status) = Command::new("windres").arg("--version").status() {
        if status.success() {
            return PathBuf::from("windres");
        }
    }
    if let Ok(local) = env::var("LOCALAPPDATA") {
        let winget_pkgs = PathBuf::from(local).join("Microsoft").join("WinGet").join("Packages");
        if let Some(found) = find_file_recursive(&winget_pkgs, "windres.exe", 4) {
            return found;
        }
    }
    PathBuf::from("windres")
}

fn find_file_recursive(dir: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    if depth == 0 || !dir.is_dir() {
        return None;
    }
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.is_file() && p.file_name().and_then(|n| n.to_str()) == Some(name) {
            return Some(p);
        }
        if p.is_dir() {
            if let Some(hit) = find_file_recursive(&p, name, depth - 1) {
                return Some(hit);
            }
        }
    }
    None
}
