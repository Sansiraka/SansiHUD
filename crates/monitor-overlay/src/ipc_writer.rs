use monitor_core::ipc::{SharedFrameHeader, SHARED_FRAME_MAGIC, SHARED_FRAME_MAP_NAME, SHARED_FRAME_TOTAL_BYTES};
use monitor_core::SceneProfile;
use std::sync::atomic::{fence, Ordering};
use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, UnmapViewOfFile, FILE_MAP_WRITE,
    MEMORY_MAPPED_VIEW_ADDRESS, PAGE_READWRITE,
};

/// Publica los frames BGRA renderizados hacia memoria compartida para que `sansihud_hook.dll`
/// los muestre dentro de juegos DX11 en pantalla completa exclusiva.
pub struct SharedFramePublisher {
    handle: HANDLE,
    view: MEMORY_MAPPED_VIEW_ADDRESS,
    seq: u64,
}

unsafe impl Send for SharedFramePublisher {}

impl SharedFramePublisher {
    pub fn try_new() -> Option<Self> {
        let name: Vec<u16> = SHARED_FRAME_MAP_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let handle = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                None,
                PAGE_READWRITE,
                0,
                SHARED_FRAME_TOTAL_BYTES as u32,
                PCWSTR(name.as_ptr()),
            )
        }
        .ok()?;

        let view = unsafe { MapViewOfFile(handle, FILE_MAP_WRITE, 0, 0, SHARED_FRAME_TOTAL_BYTES) };
        if view.Value.is_null() {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return None;
        }

        Some(Self {
            handle,
            view,
            seq: 1,
        })
    }

    pub fn publish(&mut self, scene: &SceneProfile, visible: bool, bgra_pixels: &[u8]) {
        if self.view.Value.is_null() {
            return;
        }
        let header_size = std::mem::size_of::<SharedFrameHeader>();
        let expected_bytes = (scene.width as usize) * (scene.height as usize) * 4;
        if visible
            && (bgra_pixels.len() < expected_bytes
                || header_size + expected_bytes > SHARED_FRAME_TOTAL_BYTES)
        {
            return;
        }

        self.seq = self.seq.wrapping_add(1);
        let anchor_code = match scene.anchor {
            monitor_core::ScreenAnchor::TopLeft | monitor_core::ScreenAnchor::Custom => 0,
            monitor_core::ScreenAnchor::TopRight => 1,
            monitor_core::ScreenAnchor::BottomLeft => 2,
            monitor_core::ScreenAnchor::BottomRight => 3,
        };

        unsafe {
            let pixel_dst = (self.view.Value as *mut u8).add(header_size);
            if visible {
                std::ptr::copy_nonoverlapping(bgra_pixels.as_ptr(), pixel_dst, expected_bytes);
            }
            fence(Ordering::Release);

            let hdr = SharedFrameHeader {
                magic: SHARED_FRAME_MAGIC,
                version: 1,
                seq: self.seq,
                visible: u32::from(visible),
                anchor: anchor_code,
                offset_x: scene.offset_x,
                offset_y: scene.offset_y,
                width: scene.width,
                height: scene.height,
                stride_bytes: scene.width * 4,
                _reserved: 0,
            };
            std::ptr::write_volatile(self.view.Value as *mut SharedFrameHeader, hdr);
        }
    }
}

impl Drop for SharedFramePublisher {
    fn drop(&mut self) {
        unsafe {
            let _ = UnmapViewOfFile(self.view);
            let _ = CloseHandle(self.handle);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publish_hidden_frame_clears_visible_flag_with_empty_pixels() {
        let Some(mut publisher) = SharedFramePublisher::try_new() else {
            return;
        };
        let scene = SceneProfile::default();
        publisher.publish(&scene, false, &[]);

        let hdr = unsafe {
            std::ptr::read_volatile(publisher.view.Value as *const SharedFrameHeader)
        };
        assert_eq!(hdr.magic, SHARED_FRAME_MAGIC);
        assert_eq!(hdr.visible, 0);
    }
}
