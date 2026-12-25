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

fn embed_windows_resources(manifest_dir: &Path, out_dir: &Path) {
    let res_dir = manifest_dir.join("resources");
    let rc_file = res_dir.join("sansihud.rc");
    let manifest_file = res_dir.join("sansihud.manifest");
    let ico_file = res_dir.join("sansihud.ico");

    println!("cargo:rerun-if-changed={}", rc_file.display());
    println!("cargo:rerun-if-changed={}", manifest_file.display());
    println!("cargo:rerun-if-changed={}", ico_file.display());

    if !rc_file.is_file() {
        return;
    }

    let res_obj = out_dir.join("sansihud_res.o");
    let windres = find_windres_executable();
    let status = Command::new(&windres)
        .current_dir(&res_dir)
        .args(["sansihud.rc", "-O", "coff", "-o"])
        .arg(&res_obj)
        .status();

    match status {
        Ok(s) if s.success() && res_obj.is_file() => {
            println!("cargo:rustc-link-arg-bin=sansihud={}", res_obj.display());
        }
        Ok(s) => {
            println!(
                "cargo:warning=windres falló al compilar sansihud.rc (código {s:?}); se omitió el icono"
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
