use monitor_core::scene::parse_hex_rgba;
use monitor_core::{MetricKind, SceneProfile, TelemetrySnapshot};
use std::collections::HashMap;
use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D1_ALPHA_MODE_PREMULTIPLIED, D2D1_COLOR_F, D2D1_PIXEL_FORMAT, D2D_POINT_2F, D2D_RECT_F,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1CreateFactory, ID2D1DCRenderTarget, ID2D1Factory, ID2D1SolidColorBrush,
    D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_FACTORY_TYPE_SINGLE_THREADED,
    D2D1_RENDER_TARGET_PROPERTIES, D2D1_ROUNDED_RECT,
};
use windows::Win32::Graphics::DirectWrite::{
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat, DWRITE_FACTORY_TYPE_SHARED,
    DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ,
};

/// Renderizador reutilizable basado en Direct2D + DirectWrite sobre un DIB 32-bit BGRA.
/// Evita asignaciones por frame durante el juego y alimenta tanto al overlay transparente
/// como al buffer compartido del hook DX11.
pub struct SceneD2DRenderer {
    d2d_factory: ID2D1Factory,
    dwrite_factory: IDWriteFactory,
    render_target: ID2D1DCRenderTarget,
    mem_dc: HDC,
    bitmap: HBITMAP,
    old_obj: HGDIOBJ,
    bits_ptr: *mut u8,
    width: u32,
    height: u32,
    text_formats: HashMap<(String, u32), IDWriteTextFormat>,
}

unsafe impl Send for SceneD2DRenderer {}

impl SceneD2DRenderer {
    pub fn new(initial_w: u32, initial_h: u32) -> Result<Self, String> {
        let d2d_factory: ID2D1Factory = unsafe {
            D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)
        }
        .map_err(|e| format!("D2D1CreateFactory falló: {e}"))?;

        let dwrite_factory: IDWriteFactory =
            unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
                .map_err(|e| format!("DWriteCreateFactory falló: {e}"))?;

        let rt_props = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            ..Default::default()
        };
        let render_target = unsafe { d2d_factory.CreateDCRenderTarget(&rt_props) }
            .map_err(|e| format!("CreateDCRenderTarget falló: {e}"))?;

        let mem_dc = unsafe { CreateCompatibleDC(HDC::default()) };
        if mem_dc.is_invalid() {
            return Err("CreateCompatibleDC falló".to_string());
        }

        let w = initial_w.max(64);
        let h = initial_h.max(24);
        let (bitmap, bits_ptr) = create_argb_dib(mem_dc, w, h)?;
        let old_obj = unsafe { SelectObject(mem_dc, bitmap) };

        let rc = RECT {
            left: 0,
            top: 0,
            right: w as i32,
            bottom: h as i32,
        };
        unsafe { render_target.BindDC(mem_dc, &rc) }
            .map_err(|e| format!("BindDC falló: {e}"))?;

        Ok(Self {
            d2d_factory,
            dwrite_factory,
            render_target,
            mem_dc,
            bitmap,
            old_obj,
            bits_ptr,
            width: w,
            height: h,
            text_formats: HashMap::new(),
        })
    }

    pub fn mem_dc(&self) -> HDC {
        self.mem_dc
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub fn pixel_bytes(&self) -> &[u8] {
        let len = (self.width as usize) * (self.height as usize) * 4;
        unsafe { std::slice::from_raw_parts(self.bits_ptr, len) }
    }

    pub fn ensure_size(&mut self, w: u32, h: u32) -> Result<(), String> {
        let w = w.max(64);
        let h = h.max(24);
        if self.width == w && self.height == h {
            return Ok(());
        }
        let (new_bmp, new_bits) = create_argb_dib(self.mem_dc, w, h)?;
        unsafe {
            SelectObject(self.mem_dc, new_bmp);
            let _ = DeleteObject(self.bitmap);
        }
        self.bitmap = new_bmp;
        self.bits_ptr = new_bits;
        self.width = w;
        self.height = h;

        let rc = RECT {
            left: 0,
            top: 0,
            right: w as i32,
            bottom: h as i32,
        };
        unsafe { self.render_target.BindDC(self.mem_dc, &rc) }
            .map_err(|e| format!("BindDC resize falló: {e}"))?;
        Ok(())
    }

    pub fn render(
        &mut self,
        scene: &SceneProfile,
        telemetry: &TelemetrySnapshot,
    ) -> Result<(), String> {
        self.ensure_size(scene.width, scene.height)?;
        let rt = self.render_target.clone();

        unsafe {
            rt.BeginDraw();
            rt.Clear(Some(&D2D1_COLOR_F {
                r: 0.0,
                g: 0.0,
                b: 0.0,
                a: 0.0,
            }));
        }

        let bg_rgba = parse_hex_rgba(&scene.background_color);
        let border_rgba = parse_hex_rgba(&scene.border_color);
        let fw = scene.width as f32;
        let fh = scene.height as f32;
        let inset = (scene.border_width * 0.5).max(0.5);

        let panel_rect = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: inset,
                top: inset,
                right: fw - inset,
                bottom: fh - inset,
            },
            radiusX: scene.corner_radius,
            radiusY: scene.corner_radius,
        };

        if bg_rgba[3] > 0.001 {
            if let Ok(bg_brush) = create_brush(&rt, bg_rgba, scene.opacity) {
                unsafe { rt.FillRoundedRectangle(&panel_rect, &bg_brush) };
            }
        }
        if scene.border_width > 0.0 && border_rgba[3] > 0.001 {
            if let Ok(border_brush) = create_brush(&rt, border_rgba, scene.opacity) {
                unsafe { rt.DrawRoundedRectangle(&panel_rect, &border_brush, scene.border_width, None) };
            }
        }

        for widget in &scene.widgets {
            if !widget.visible {
                continue;
            }
            let wx = widget.x as f32;
            let wy = widget.y as f32;
            let ww = widget.width as f32;
            let wh = widget.height as f32;

            let metric_val = telemetry.metric_value(widget.metric);
            let resolved_hex = scene.resolve_widget_color(widget, metric_val);
            let text_rgba = parse_hex_rgba(resolved_hex);

            if widget.metric == MetricKind::FrametimeGraph {
                self.draw_frametime_graph(
                    wx,
                    wy,
                    ww,
                    wh,
                    scene.opacity,
                    widget.accent_color.as_str(),
                    &telemetry.frametime_history,
                );
                continue;
            }

            if widget.metric == MetricKind::Separator {
                let line_x = wx + (ww * 0.5);
                let top_y = wy + 2.0;
                let bot_y = wy + (wh - 2.0).max(4.0);
                if scene.text_shadow {
                    if let Ok(sh_brush) = create_brush(&rt, [0.0, 0.0, 0.0, 0.85], scene.opacity) {
                        unsafe {
                            rt.DrawLine(
                                D2D_POINT_2F { x: line_x + 1.0, y: top_y + 1.0 },
                                D2D_POINT_2F { x: line_x + 1.0, y: bot_y + 1.0 },
                                &sh_brush,
                                1.4,
                                None,
                            );
                        }
                    }
                }
                if let Ok(sep_brush) = create_brush(&rt, text_rgba, scene.opacity) {
                    unsafe {
                        rt.DrawLine(
                            D2D_POINT_2F { x: line_x, y: top_y },
                            D2D_POINT_2F { x: line_x, y: bot_y },
                            &sep_brush,
                            1.4,
                            None,
                        );
                    }
                }
                continue;
            }

            let text = telemetry.format_widget_text(widget);
            if let (Ok(brush), Ok(format)) = (
                create_brush(&rt, text_rgba, scene.opacity),
                self.get_text_format(&scene.font_family, widget.font_size),
            ) {
                let wide: Vec<u16> = text.encode_utf16().collect();
                if scene.text_shadow {
                    if let Ok(shadow_brush) = create_brush(&rt, [0.0, 0.0, 0.0, 0.92], scene.opacity) {
                        let s_rect = D2D_RECT_F {
                            left: wx + 1.3,
                            top: wy + 1.3,
                            right: wx + ww + 1.3,
                            bottom: wy + wh + 1.3,
                        };
                        unsafe {
                            rt.DrawText(
                                &wide,
                                &format,
                                &s_rect,
                                &shadow_brush,
                                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                                windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                            );
                        }
                    }
                }
                let rect = D2D_RECT_F {
                    left: wx,
                    top: wy,
                    right: wx + ww,
                    bottom: wy + wh,
                };
                unsafe {
                    rt.DrawText(
                        &wide,
                        &format,
                        &rect,
                        &brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        windows::Win32::Graphics::DirectWrite::DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }

            if widget.show_bar {
                if let Some(ratio) = telemetry.metric_ratio(widget.metric) {
                    let bar_h = 3.5f32;
                    let bar_y = wy + wh - bar_h - 1.0;
                    let track_rect = D2D_RECT_F {
                        left: wx,
                        top: bar_y,
                        right: wx + ww,
                        bottom: bar_y + bar_h,
                    };
                    if let Ok(track_brush) = create_brush(&rt, [0.22, 0.27, 0.35, 0.55], scene.opacity) {
                        unsafe { rt.FillRectangle(&track_rect, &track_brush) };
                    }
                    let fill_rect = D2D_RECT_F {
                        left: wx,
                        top: bar_y,
                        right: wx + (ww * ratio),
                        bottom: bar_y + bar_h,
                    };
                    let bar_rgba = parse_hex_rgba(&widget.accent_color);
                    if let Ok(fill_brush) = create_brush(&rt, bar_rgba, scene.opacity) {
                        unsafe { rt.FillRectangle(&fill_rect, &fill_brush) };
                    }
                }
            }
        }

        let _ = &self.d2d_factory;
        unsafe { rt.EndDraw(None, None) }.map_err(|e| format!("EndDraw falló: {e}"))
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_frametime_graph(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        opacity: f32,
        color_hex: &str,
        history: &[f32],
    ) {
        let rt = &self.render_target;
        let bg = D2D_RECT_F {
            left: x,
            top: y,
            right: x + w,
            bottom: y + h,
        };
        if let Ok(bg_brush) = create_brush(rt, [0.06, 0.09, 0.16, 0.65], opacity) {
            unsafe { rt.FillRectangle(&bg, &bg_brush) };
        }
        if let Ok(grid_brush) = create_brush(rt, [0.35, 0.45, 0.6, 0.25], opacity) {
            let mid_y = y + h * 0.5;
            unsafe {
                rt.DrawLine(
                    D2D_POINT_2F { x, y: mid_y },
                    D2D_POINT_2F { x: x + w, y: mid_y },
                    &grid_brush,
                    1.0,
                    None,
                );
            }
        }

        if history.len() < 2 {
            return;
        }

        let max_ft = history
            .iter()
            .copied()
            .fold(16.7f32, f32::max)
            .clamp(16.7, 100.0);
        let line_rgba = parse_hex_rgba(color_hex);
        let Ok(line_brush) = create_brush(rt, line_rgba, opacity) else {
            return;
        };

        let n = history.len();
        let step_x = w / (n.saturating_sub(1).max(1) as f32);
        let mut prev_pt = D2D_POINT_2F {
            x,
            y: y + h - ((history[0] / max_ft).clamp(0.0, 1.0) * (h - 4.0)) - 2.0,
        };
        for (i, &ft) in history.iter().enumerate().skip(1) {
            let px = x + (i as f32) * step_x;
            let py = y + h - ((ft / max_ft).clamp(0.0, 1.0) * (h - 4.0)) - 2.0;
            let next_pt = D2D_POINT_2F { x: px, y: py };
            unsafe {
                rt.DrawLine(prev_pt, next_pt, &line_brush, 1.5, None);
            }
            prev_pt = next_pt;
        }
    }

    fn get_text_format(&mut self, font_family: &str, font_size: f32) -> Result<IDWriteTextFormat, String> {
        let key_size = (font_size * 10.0).round() as u32;
        let key = (font_family.to_string(), key_size);
        if let Some(fmt) = self.text_formats.get(&key) {
            return Ok(fmt.clone());
        }

        let fam_w: Vec<u16> = font_family.encode_utf16().chain(std::iter::once(0)).collect();
        let locale_w: Vec<u16> = "es-ES\0".encode_utf16().collect();
        let fmt = unsafe {
            self.dwrite_factory.CreateTextFormat(
                PCWSTR(fam_w.as_ptr()),
                None,
                DWRITE_FONT_WEIGHT_SEMI_BOLD,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                font_size,
                PCWSTR(locale_w.as_ptr()),
            )
        }
        .map_err(|e| format!("CreateTextFormat falló: {e}"))?;

        self.text_formats.insert(key, fmt.clone());
        Ok(fmt)
    }
}

impl Drop for SceneD2DRenderer {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.mem_dc, self.old_obj);
            let _ = DeleteObject(self.bitmap);
            let _ = DeleteDC(self.mem_dc);
        }
    }
}

fn create_brush(
    rt: &ID2D1DCRenderTarget,
    rgba: [f32; 4],
    scene_opacity: f32,
) -> windows::core::Result<ID2D1SolidColorBrush> {
    let color = D2D1_COLOR_F {
        r: rgba[0],
        g: rgba[1],
        b: rgba[2],
        a: (rgba[3] * scene_opacity).clamp(0.0, 1.0),
    };
    unsafe { rt.CreateSolidColorBrush(&color, None) }
}

fn create_argb_dib(mem_dc: HDC, w: u32, h: u32) -> Result<(HBITMAP, *mut u8), String> {
    let bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w as i32,
            biHeight: -(h as i32), // Top-down para coincidir 1:1 con textura DX11
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };

    let mut bits_ptr: *mut c_void = std::ptr::null_mut();
    let bmp = unsafe { CreateDIBSection(mem_dc, &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) }
        .map_err(|e| format!("CreateDIBSection falló: {e}"))?;

    if bits_ptr.is_null() {
        return Err("CreateDIBSection devolvió puntero nulo".to_string());
    }
    Ok((bmp, bits_ptr as *mut u8))
}

#[cfg(test)]
mod tests {
    use super::*;
    use monitor_core::builtin_presets;

    #[test]
    fn renders_preset_scene_into_bgra_pixels() {
        let scene = builtin_presets().into_iter().next().unwrap();
        let mut tel = TelemetrySnapshot::default();
        tel.fps = 144.0;
        tel.frametime_ms = 6.9;
        tel.fps_1_low = 110.0;
        tel.frametime_history = vec![6.8, 7.1, 6.9, 10.2, 6.7];

        let mut renderer = SceneD2DRenderer::new(scene.width, scene.height).unwrap();
        renderer.render(&scene, &tel).unwrap();
        let px = renderer.pixel_bytes();
        assert_eq!(px.len(), (scene.width * scene.height * 4) as usize);
        // Verificar que se dibujaron píxeles con alfa > 0
        assert!(px.chunks_exact(4).any(|bgra| bgra[3] > 0));
    }
}
