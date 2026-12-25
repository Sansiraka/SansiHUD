use monitor_core::PawnIoStatus;
use std::ffi::CString;
use std::fs;
use std::path::PathBuf;
use tracing::{debug, info, warn};
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, FreeLibrary, HANDLE, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

type PawnioOpenFn = unsafe extern "system" fn(*mut HANDLE) -> i32;
type PawnioCloseFn = unsafe extern "system" fn(HANDLE) -> i32;
type PawnioLoadFn = unsafe extern "system" fn(HANDLE, *const u8, usize) -> i32;
type PawnioExecuteFn =
    unsafe extern "system" fn(HANDLE, PCSTR, *const u64, usize, *mut u64, usize, *mut usize) -> i32;

const MSR_IA32_THERM_STATUS: u64 = 0x0000_019C;
const MSR_IA32_TEMPERATURE_TARGET: u64 = 0x0000_01A2;
const MSR_IA32_PACKAGE_THERM_STATUS: u64 = 0x0000_01B1;
const AMD_SMN_THM_TCON_CUR_TMP: u64 = 0x0005_9800;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CpuBackend {
    IntelMsr { tj_max_c: u32 },
    AmdFamily17,
}

/// Lector nativo de temperatura de CPU usando el driver firmado PawnIO (`PawnIOLib.dll`)
/// y los módulos oficiales externos (`modules/IntelMSR.bin` o `modules/AMDFamily17.bin`).
pub struct PawnIoCpuReader {
    dll: HMODULE,
    handle: HANDLE,
    close_fn: PawnioCloseFn,
    execute_fn: PawnioExecuteFn,
    backend: CpuBackend,
    pci_mutex: Option<HANDLE>,
}

unsafe impl Send for PawnIoCpuReader {}

impl PawnIoCpuReader {
    pub fn try_new() -> Option<Self> {
        Self::try_probe().0
    }

    pub fn try_probe() -> (Option<Self>, PawnIoStatus) {
        let vendor = detect_cpu_vendor();
        let (module_file, is_intel) = match vendor.as_str() {
            "GenuineIntel" => ("IntelMSR.bin", true),
            "AuthenticAMD" => ("AMDFamily17.bin", false),
            other => {
                debug!("Proveedor CPU no soportado para PawnIO: {other}");
                return (None, PawnIoStatus::UnsupportedCpu);
            }
        };

        let Some(blob_path) = find_module_blob(module_file) else {
            return (None, PawnIoStatus::MissingModules);
        };
        let Ok(blob) = fs::read(&blob_path) else {
            return (None, PawnIoStatus::MissingModules);
        };
        let Some(dll) = load_pawnio_dll() else {
            return (None, PawnIoStatus::DriverNotInstalled);
        };

        unsafe {
            let Some(open_fn): Option<PawnioOpenFn> = load_proc(dll, "pawnio_open") else {
                let _ = FreeLibrary(dll);
                return (None, PawnIoStatus::DriverNotInstalled);
            };
            let Some(close_fn): Option<PawnioCloseFn> = load_proc(dll, "pawnio_close") else {
                let _ = FreeLibrary(dll);
                return (None, PawnIoStatus::DriverNotInstalled);
            };
            let Some(load_fn): Option<PawnioLoadFn> = load_proc(dll, "pawnio_load") else {
                let _ = FreeLibrary(dll);
                return (None, PawnIoStatus::DriverNotInstalled);
            };
            let Some(execute_fn): Option<PawnioExecuteFn> = load_proc(dll, "pawnio_execute") else {
                let _ = FreeLibrary(dll);
                return (None, PawnIoStatus::DriverNotInstalled);
            };

            let mut handle = HANDLE::default();
            let hr_open = open_fn(&mut handle);
            if hr_open < 0 || handle.is_invalid() {
                debug!("pawnio_open no disponible o requiere elevación (HRESULT=0x{:08X})", hr_open as u32);
                let _ = FreeLibrary(dll);
                let status = if (hr_open as u32) == 0x8007_0005 {
                    PawnIoStatus::NeedsElevation
                } else {
                    PawnIoStatus::DriverNotInstalled
                };
                return (None, status);
            }

            let hr_load = load_fn(handle, blob.as_ptr(), blob.len());
            if hr_load < 0 {
                warn!("pawnio_load({}) falló con HRESULT=0x{:08X}", module_file, hr_load as u32);
                let _ = close_fn(handle);
                let _ = FreeLibrary(dll);
                return (None, PawnIoStatus::LoadError);
            }

            let backend = if is_intel {
                let mut target_msr = 0u64;
                let mut ret = 0usize;
                let fn_name = b"ioctl_read_msr\0";
                let in_buf = [MSR_IA32_TEMPERATURE_TARGET];
                let hr = execute_fn(
                    handle,
                    PCSTR(fn_name.as_ptr()),
                    in_buf.as_ptr(),
                    1,
                    &mut target_msr,
                    1,
                    &mut ret,
                );
                let tj_max = if hr >= 0 && ret >= 1 {
                    let t = ((target_msr >> 16) & 0xFF) as u32;
                    if (60..=125).contains(&t) { t } else { 100 }
                } else {
                    100
                };
                CpuBackend::IntelMsr { tj_max_c: tj_max }
            } else {
                CpuBackend::AmdFamily17
            };

            let pci_mutex = if !is_intel {
                let mtx_name: Vec<u16> = "Global\\Access_PCI\0".encode_utf16().collect();
                CreateMutexW(None, false, PCWSTR(mtx_name.as_ptr())).ok()
            } else {
                None
            };

            info!("PawnIO CPU activo ({}, módulo {})", vendor, blob_path.display());

            (
                Some(Self {
                    dll,
                    handle,
                    close_fn,
                    execute_fn,
                    backend,
                    pci_mutex,
                }),
                PawnIoStatus::Active,
            )
        }
    }

    pub fn sample_cpu_temp(&self) -> Option<f32> {
        match self.backend {
            CpuBackend::IntelMsr { tj_max_c } => {
                // Intentar Package Thermal Status (0x1B1) primero; fallback a Core Thermal Status (0x19C).
                if let Some(val) = self.exec_single("ioctl_read_msr", MSR_IA32_PACKAGE_THERM_STATUS) {
                    if let Some(t) = decode_intel_therm_msr(val, tj_max_c, false) {
                        return Some(t);
                    }
                }
                let core_val = self.exec_single("ioctl_read_msr", MSR_IA32_THERM_STATUS)?;
                decode_intel_therm_msr(core_val, tj_max_c, true)
            }
            CpuBackend::AmdFamily17 => {
                if let Some(mtx) = self.pci_mutex {
                    unsafe {
                        let _ = WaitForSingleObject(mtx, 20);
                    }
                }
                let raw = self.exec_single("ioctl_read_smn", AMD_SMN_THM_TCON_CUR_TMP);
                if let Some(mtx) = self.pci_mutex {
                    unsafe {
                        let _ = ReleaseMutex(mtx);
                    }
                }
                raw.and_then(decode_amd_smn_cur_tmp)
            }
        }
    }

    fn exec_single(&self, func_name: &str, arg: u64) -> Option<u64> {
        let c_name = CString::new(func_name).ok()?;
        let mut out_val = 0u64;
        let mut ret_len = 0usize;
        let hr = unsafe {
            (self.execute_fn)(
                self.handle,
                PCSTR(c_name.as_ptr() as *const u8),
                &arg,
                1,
                &mut out_val,
                1,
                &mut ret_len,
            )
        };
        (hr >= 0 && ret_len >= 1).then_some(out_val)
    }
}

impl Drop for PawnIoCpuReader {
    fn drop(&mut self) {
        unsafe {
            if let Some(mtx) = self.pci_mutex.take() {
                let _ = CloseHandle(mtx);
            }
            let _ = (self.close_fn)(self.handle);
            let _ = FreeLibrary(self.dll);
        }
    }
}

pub fn decode_intel_therm_msr(val: u64, tj_max_c: u32, require_valid_bit: bool) -> Option<f32> {
    let valid = (val & (1 << 31)) != 0;
    if require_valid_bit && !valid {
        return None;
    }
    let delta = ((val >> 16) & 0x7F) as i32;
    let temp = (tj_max_c as i32) - delta;
    (0..=125).contains(&temp).then_some(temp as f32)
}

pub fn decode_amd_smn_cur_tmp(raw: u64) -> Option<f32> {
    let cur_tmp = ((raw >> 21) & 0x7FF) as f32 * 0.125;
    let temp = if (raw & (1 << 19)) != 0 {
        cur_tmp - 49.0
    } else {
        cur_tmp
    };
    (-10.0..=130.0).contains(&temp).then_some(temp)
}

fn detect_cpu_vendor() -> String {
    #[cfg(target_arch = "x86_64")]
    {
        let res = std::arch::x86_64::__cpuid(0);
        let mut bytes = [0u8; 12];
        bytes[0..4].copy_from_slice(&res.ebx.to_le_bytes());
        bytes[4..8].copy_from_slice(&res.edx.to_le_bytes());
        bytes[8..12].copy_from_slice(&res.ecx.to_le_bytes());
        String::from_utf8_lossy(&bytes).into_owned()
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        String::new()
    }
}

fn load_pawnio_dll() -> Option<HMODULE> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("PawnIOLib.dll"));
        }
    }
    candidates.push(PathBuf::from("C:\\Program Files\\PawnIO\\PawnIOLib.dll"));
    candidates.push(PathBuf::from("PawnIOLib.dll"));

    for path in candidates {
        let w: Vec<u16> = path
            .to_string_lossy()
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        if let Ok(h) = unsafe { LoadLibraryW(PCWSTR(w.as_ptr())) } {
            if !h.is_invalid() {
                return Some(h);
            }
        }
    }
    None
}

fn find_module_blob(file_name: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("modules").join(file_name));
        }
    }
    candidates.push(PathBuf::from("modules").join(file_name));
    candidates.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("modules")
            .join(file_name),
    );
    candidates.into_iter().find(|p| p.is_file())
}

unsafe fn load_proc<T>(dll: HMODULE, name: &str) -> Option<T> {
    let c_name = CString::new(name).ok()?;
    let ptr = GetProcAddress(dll, PCSTR(c_name.as_ptr() as *const u8))?;
    Some(std::mem::transmute_copy(&ptr))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_intel_msr_and_amd_smn_temperatures() {
        // TjMax=100, DigitalReadout=42 (0x2A), Valid bit 31 = 1 -> 58°C
        let raw_intel = (1u64 << 31) | (42u64 << 16);
        assert_eq!(decode_intel_therm_msr(raw_intel, 100, true), Some(58.0));

        // AMD CUR_TMP = 800 * 0.125 = 100°C, RANGE_SEL (bit 19) = 1 -> 51.0°C
        let raw_amd = (800u64 << 21) | (1u64 << 19);
        assert_eq!(decode_amd_smn_cur_tmp(raw_amd), Some(51.0));
    }

    #[test]
    fn locates_official_pawnio_modules_and_probes_safely() {
        assert!(find_module_blob("IntelMSR.bin").is_some());
        assert!(find_module_blob("AMDFamily17.bin").is_some());
        // Si PawnIO permite abrir sesión en este contexto, debe devolver temperatura válida.
        if let Some(reader) = PawnIoCpuReader::try_new() {
            if let Some(t) = reader.sample_cpu_temp() {
                assert!(t > 10.0 && t < 115.0, "temp={t}");
            }
        }
    }
}
