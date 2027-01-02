use crate::frame_stats::FrameStatsAccumulator;
use crate::sensors::process_name_by_pid;
use monitor_core::ipc::{SharedHookTelemetry, SHARED_TELEMETRY_MAGIC, SHARED_TELEMETRY_MAP_NAME};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Memory::{
    MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS,
};

pub struct HookTelemetryReader {
    handle: Option<HANDLE>,
    view: Option<MEMORY_MAPPED_VIEW_ADDRESS>,
    last_seq: u64,
    last_pid: u32,
    last_activity_ms: u64,
}

unsafe impl Send for HookTelemetryReader {}

impl HookTelemetryReader {
    pub fn new() -> Self {
        Self {
            handle: None,
            view: None,
            last_seq: 0,
            last_pid: 0,
            last_activity_ms: 0,
        }
    }

    pub fn last_pid(&self) -> u32 {
        self.last_pid
    }

    pub fn last_process_name(&self) -> Option<String> {
        (self.last_pid > 0).then(|| process_name_by_pid(self.last_pid)).flatten()
    }

    fn ensure_mapped(&mut self) -> bool {
        if self.view.is_some() {
            return true;
        }
        let name: Vec<u16> = SHARED_TELEMETRY_MAP_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let Ok(handle) = (unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(name.as_ptr())) })
        else {
            return false;
        };
        let view = unsafe {
            MapViewOfFile(
                handle,
                FILE_MAP_READ,
                0,
                0,
                std::mem::size_of::<SharedHookTelemetry>(),
            )
        };
        if view.Value.is_null() {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return false;
        }
        self.handle = Some(handle);
        self.view = Some(view);
        true
    }

    pub fn poll(&mut self, acc: &mut FrameStatsAccumulator, now_ms: u64) -> bool {
        if !self.ensure_mapped() {
            return false;
        }
        let Some(view) = self.view else {
            return false;
        };

        let snapshot = unsafe { std::ptr::read_volatile(view.Value as *const SharedHookTelemetry) };
        if snapshot.magic != SHARED_TELEMETRY_MAGIC || snapshot.pid == 0 {
            return false;
        }

        if snapshot.pid != self.last_pid {
            acc.clear();
            self.last_pid = snapshot.pid;
            self.last_seq = 0;
            self.last_activity_ms = 0;
        }

        let delta = snapshot.seq.saturating_sub(self.last_seq);
        if delta > 0 {
            let count = delta.min(snapshot.frame_times_us.len() as u64) as usize;
            let len = snapshot.frame_times_us.len();
            let head = (snapshot.ring_head as usize) % len;
            for back in (0..count).rev() {
                let idx = (head + len - 1 - back) % len;
                acc.push_frame(now_ms, snapshot.frame_times_us[idx]);
            }
            self.last_seq = snapshot.seq;
            self.last_activity_ms = now_ms;
            return true;
        }

        self.last_pid != 0
            && self.last_activity_ms > 0
            && now_ms.saturating_sub(self.last_activity_ms) <= 1_500
    }
}

impl Default for HookTelemetryReader {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for HookTelemetryReader {
    fn drop(&mut self) {
        if let Some(view) = self.view.take() {
            unsafe {
                let _ = UnmapViewOfFile(view);
            }
        }
        if let Some(h) = self.handle.take() {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
}
