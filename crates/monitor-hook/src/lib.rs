use monitor_core::ipc::{
    SharedFrameHeader, SharedHookTelemetry, SHARED_FRAME_MAGIC, SHARED_FRAME_MAP_NAME,
    SHARED_FRAME_TOTAL_BYTES, SHARED_TELEMETRY_MAGIC, SHARED_TELEMETRY_MAP_NAME,
};
use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{fence, AtomicPtr, AtomicU64, Ordering};
use std::sync::Mutex;
use windows::core::{Interface, PCSTR, PCWSTR, HRESULT};
use windows::Win32::Foundation::{CloseHandle, BOOL, HINSTANCE, HMODULE, HWND, LRESULT, WPARAM, LPARAM};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{ID3DBlob, D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11CreateDeviceAndSwapChain, ID3D11BlendState, ID3D11DepthStencilState, ID3D11Device,
    ID3D11DeviceContext, ID3D11PixelShader, ID3D11RasterizerState, ID3D11RenderTargetView,
    ID3D11SamplerState, ID3D11ShaderResourceView, ID3D11Texture2D, ID3D11VertexShader,
    D3D11_BIND_SHADER_RESOURCE, D3D11_BLEND_DESC, D3D11_BLEND_INV_SRC_ALPHA, D3D11_BLEND_ONE,
    D3D11_BLEND_OP_ADD, D3D11_COLOR_WRITE_ENABLE_ALL, D3D11_COMPARISON_NEVER,
    D3D11_CPU_ACCESS_WRITE, D3D11_CULL_NONE, D3D11_DEPTH_STENCIL_DESC, D3D11_DEPTH_WRITE_MASK_ZERO,
    D3D11_FILL_SOLID, D3D11_FILTER_MIN_MAG_MIP_LINEAR, D3D11_MAPPED_SUBRESOURCE, D3D11_MAP_WRITE_DISCARD,
    D3D11_RASTERIZER_DESC, D3D11_RENDER_TARGET_BLEND_DESC, D3D11_SAMPLER_DESC, D3D11_SDK_VERSION,
    D3D11_SUBRESOURCE_DATA, D3D11_TEXTURE2D_DESC, D3D11_TEXTURE_ADDRESS_CLAMP,
    D3D11_USAGE_DYNAMIC, D3D11_VIEWPORT,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_MODE_DESC, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    IDXGISwapChain, DXGI_PRESENT, DXGI_SWAP_CHAIN_DESC, DXGI_SWAP_EFFECT_DISCARD,
    DXGI_USAGE_RENDER_TARGET_OUTPUT,
};
use windows::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows::Win32::System::LibraryLoader::{DisableThreadLibraryCalls, GetModuleHandleW};
use windows::Win32::System::Memory::{
    CreateFileMappingW, MapViewOfFile, OpenFileMappingW, UnmapViewOfFile, VirtualProtect,
    FILE_MAP_READ, FILE_MAP_WRITE, MEMORY_MAPPED_VIEW_ADDRESS, PAGE_EXECUTE_READWRITE,
    PAGE_PROTECTION_FLAGS, PAGE_READWRITE,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Threading::{CreateThread, GetCurrentProcess, GetCurrentProcessId, THREAD_CREATION_FLAGS};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, WNDCLASSW, WS_OVERLAPPEDWINDOW,
};

type PresentFn = unsafe extern "system" fn(*mut c_void, u32, DXGI_PRESENT) -> HRESULT;
type ResizeBuffersFn =
    unsafe extern "system" fn(*mut c_void, u32, u32, u32, u32, u32) -> HRESULT;

static ORIG_PRESENT: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static ORIG_RESIZE: AtomicPtr<c_void> = AtomicPtr::new(null_mut());
static VTABLE_ADDR: AtomicPtr<usize> = AtomicPtr::new(null_mut());
static LAST_QPC: AtomicU64 = AtomicU64::new(0);

static HOOK_STATE: Mutex<Option<HookRuntime>> = Mutex::new(None);

const HLSL_SHADER: &str = r#"
struct VSOut {
    float4 pos : SV_POSITION;
    float2 uv  : TEXCOORD0;
};

VSOut VSMain(uint id : SV_VertexID) {
    float2 uv = float2((id << 1) & 2, id & 2);
    VSOut o;
    o.uv = uv;
    o.pos = float4(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    return o;
}

Texture2D hudTex : register(t0);
SamplerState hudSamp : register(s0);

float4 PSMain(VSOut i) : SV_TARGET {
    return hudTex.Sample(hudSamp, i.uv);
}
"#;

struct HookRuntime {
    frame_map_handle: Option<windows::Win32::Foundation::HANDLE>,
    frame_map_view: Option<MEMORY_MAPPED_VIEW_ADDRESS>,
    telem_map_handle: Option<windows::Win32::Foundation::HANDLE>,
    telem_map_view: Option<MEMORY_MAPPED_VIEW_ADDRESS>,
    qpc_freq: u64,
    last_frame_seq: u64,
    device: Option<ID3D11Device>,
    context: Option<ID3D11DeviceContext>,
    rtv: Option<ID3D11RenderTargetView>,
    vs: Option<ID3D11VertexShader>,
    ps: Option<ID3D11PixelShader>,
    blend: Option<ID3D11BlendState>,
    sampler: Option<ID3D11SamplerState>,
    raster: Option<ID3D11RasterizerState>,
    depth: Option<ID3D11DepthStencilState>,
    tex: Option<ID3D11Texture2D>,
    srv: Option<ID3D11ShaderResourceView>,
    tex_w: u32,
    tex_h: u32,
}

unsafe impl Send for HookRuntime {}

impl HookRuntime {
    fn new() -> Self {
        let mut freq = 10_000_000i64;
        unsafe {
            let _ = QueryPerformanceFrequency(&mut freq);
        }
        Self {
            frame_map_handle: None,
            frame_map_view: None,
            telem_map_handle: None,
            telem_map_view: None,
            qpc_freq: freq.max(1) as u64,
            last_frame_seq: 0,
            device: None,
            context: None,
            rtv: None,
            vs: None,
            ps: None,
            blend: None,
            sampler: None,
            raster: None,
            depth: None,
            tex: None,
            srv: None,
            tex_w: 0,
            tex_h: 0,
        }
    }

    fn record_present_telemetry(&mut self, swap_w: u32, swap_h: u32) {
        if self.telem_map_view.is_none() {
            let name: Vec<u16> = SHARED_TELEMETRY_MAP_NAME
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            if let Ok(h) = unsafe {
                CreateFileMappingW(
                    windows::Win32::Foundation::INVALID_HANDLE_VALUE,
                    None,
                    PAGE_READWRITE,
                    0,
                    std::mem::size_of::<SharedHookTelemetry>() as u32,
                    PCWSTR(name.as_ptr()),
                )
            } {
                let view = unsafe {
                    MapViewOfFile(
                        h,
                        FILE_MAP_WRITE,
                        0,
                        0,
                        std::mem::size_of::<SharedHookTelemetry>(),
                    )
                };
                if !view.Value.is_null() {
                    let init = SharedHookTelemetry {
                        magic: SHARED_TELEMETRY_MAGIC,
                        version: 1,
                        pid: unsafe { GetCurrentProcessId() },
                        qpc_freq: self.qpc_freq,
                        ..Default::default()
                    };
                    unsafe {
                        std::ptr::write_volatile(view.Value as *mut SharedHookTelemetry, init);
                    }
                    self.telem_map_handle = Some(h);
                    self.telem_map_view = Some(view);
                } else {
                    unsafe {
                        let _ = CloseHandle(h);
                    }
                }
            }
        }

        let mut now_qpc = 0i64;
        unsafe {
            let _ = QueryPerformanceCounter(&mut now_qpc);
        }
        let now_u64 = now_qpc.max(0) as u64;
        let prev = LAST_QPC.swap(now_u64, Ordering::Relaxed);
        if prev == 0 || now_u64 <= prev {
            return;
        }
        let dt_us = (((now_u64 - prev) as u128 * 1_000_000) / (self.qpc_freq as u128)) as u32;

        if let Some(view) = self.telem_map_view {
            unsafe {
                let ptr = view.Value as *mut SharedHookTelemetry;
                let mut cur = std::ptr::read_volatile(ptr);
                let idx = (cur.ring_head as usize) % cur.frame_times_us.len();
                cur.frame_times_us[idx] = dt_us;
                cur.ring_head = ((idx + 1) % cur.frame_times_us.len()) as u32;
                cur.pid = GetCurrentProcessId();
                cur.swapchain_width = swap_w;
                cur.swapchain_height = swap_h;
                cur.last_present_qpc = now_u64;
                cur.frame_count = cur.frame_count.wrapping_add(1);
                cur.seq = cur.seq.wrapping_add(1);
                std::ptr::write_volatile(ptr, cur);
            }
        }
    }

    fn ensure_frame_mapping(&mut self) -> bool {
        if self.frame_map_view.is_some() {
            return true;
        }
        let name: Vec<u16> = SHARED_FRAME_MAP_NAME
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();
        let Ok(h) = (unsafe { OpenFileMappingW(FILE_MAP_READ.0, false, PCWSTR(name.as_ptr())) }) else {
            return false;
        };
        let view = unsafe { MapViewOfFile(h, FILE_MAP_READ, 0, 0, SHARED_FRAME_TOTAL_BYTES) };
        if view.Value.is_null() {
            unsafe {
                let _ = CloseHandle(h);
            }
            return false;
        }
        self.frame_map_handle = Some(h);
        self.frame_map_view = Some(view);
        true
    }

    fn render_hud(&mut self, swapchain: &IDXGISwapChain) {
        let Ok(desc) = (unsafe { swapchain.GetDesc() }) else {
            return;
        };
        let back_w = desc.BufferDesc.Width.max(1);
        let back_h = desc.BufferDesc.Height.max(1);
        self.record_present_telemetry(back_w, back_h);

        if !self.ensure_frame_mapping() {
            return;
        }
        let Some(view) = self.frame_map_view else {
            return;
        };
        let hdr = unsafe { std::ptr::read_volatile(view.Value as *const SharedFrameHeader) };
        fence(Ordering::Acquire);
        if hdr.magic != SHARED_FRAME_MAGIC || hdr.visible == 0 || hdr.width == 0 || hdr.height == 0 {
            return;
        }

        if self.device.is_none() && !self.init_d3d11(swapchain) {
            return;
        }
        if self.rtv.is_none() {
            if let (Some(dev), Ok(backbuf)) = (&self.device, unsafe { swapchain.GetBuffer::<ID3D11Texture2D>(0) }) {
                let mut rtv = None;
                if unsafe { dev.CreateRenderTargetView(&backbuf, None, Some(&mut rtv)) }.is_ok() {
                    self.rtv = rtv;
                }
            }
        }

        if self.tex_w != hdr.width || self.tex_h != hdr.height || self.tex.is_none() {
            if !self.recreate_hud_texture(hdr.width, hdr.height) {
                return;
            }
            self.last_frame_seq = 0;
        }

        let (Some(ctx), Some(rtv), Some(vs), Some(ps), Some(blend), Some(samp), Some(rast), Some(depth), Some(tex), Some(srv)) = (
            &self.context,
            &self.rtv,
            &self.vs,
            &self.ps,
            &self.blend,
            &self.sampler,
            &self.raster,
            &self.depth,
            &self.tex,
            &self.srv,
        ) else {
            return;
        };

        if hdr.seq != self.last_frame_seq {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            if unsafe { ctx.Map(tex, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped)) }.is_ok() {
                let src_base = unsafe { (view.Value as *const u8).add(std::mem::size_of::<SharedFrameHeader>()) };
                let row_bytes = (hdr.width as usize) * 4;
                let src_stride = hdr.stride_bytes as usize;
                let dst_stride = mapped.RowPitch as usize;
                for row in 0..(hdr.height as usize) {
                    unsafe {
                        std::ptr::copy_nonoverlapping(
                            src_base.add(row * src_stride),
                            (mapped.pData as *mut u8).add(row * dst_stride),
                            row_bytes,
                        );
                    }
                }
                unsafe { ctx.Unmap(tex, 0) };
                self.last_frame_seq = hdr.seq;
            }
        }

        let (px, py) = compute_anchor_xy(back_w as i32, back_h as i32, hdr.width as i32, hdr.height as i32, hdr.anchor, hdr.offset_x, hdr.offset_y);
        let vp = D3D11_VIEWPORT {
            TopLeftX: px as f32,
            TopLeftY: py as f32,
            Width: hdr.width as f32,
            Height: hdr.height as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };

        unsafe {
            // Guardar estado mínimo de pipeline del juego para no alterar su renderizado posterior.
            let mut prev_rtv: [Option<ID3D11RenderTargetView>; 1] = [None];
            let mut prev_dsv = None;
            ctx.OMGetRenderTargets(Some(&mut prev_rtv), Some(&mut prev_dsv));
            let mut prev_blend = None;
            let mut prev_blend_factor = [0.0f32; 4];
            let mut prev_sample_mask = 0u32;
            ctx.OMGetBlendState(
                Some(&mut prev_blend),
                Some(&mut prev_blend_factor),
                Some(&mut prev_sample_mask),
            );
            let mut prev_depth = None;
            let mut prev_stencil_ref = 0u32;
            ctx.OMGetDepthStencilState(Some(&mut prev_depth), Some(&mut prev_stencil_ref));
            let prev_rast = ctx.RSGetState().ok();
            let mut vp_count = 1u32;
            let mut prev_vp = [D3D11_VIEWPORT::default()];
            ctx.RSGetViewports(&mut vp_count, Some(prev_vp.as_mut_ptr()));
            let prev_topo = ctx.IAGetPrimitiveTopology();

            let rtvs = [Some(rtv.clone())];
            ctx.OMSetRenderTargets(Some(&rtvs), None);
            ctx.OMSetBlendState(blend, None, 0xFFFF_FFFF);
            ctx.OMSetDepthStencilState(depth, 0);
            ctx.RSSetState(rast);
            ctx.RSSetViewports(Some(&[vp]));
            ctx.IASetInputLayout(None);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.VSSetShader(vs, None);
            ctx.PSSetShader(ps, None);
            ctx.PSSetShaderResources(0, Some(&[Some(srv.clone())]));
            ctx.PSSetSamplers(0, Some(&[Some(samp.clone())]));
            ctx.Draw(4, 0);

            // Restaurar estado previo del juego
            ctx.OMSetRenderTargets(Some(&prev_rtv), prev_dsv.as_ref());
            ctx.OMSetBlendState(prev_blend.as_ref(), Some(&prev_blend_factor), prev_sample_mask);
            ctx.OMSetDepthStencilState(prev_depth.as_ref(), prev_stencil_ref);
            ctx.RSSetState(prev_rast.as_ref());
            if vp_count > 0 {
                ctx.RSSetViewports(Some(&prev_vp[..1]));
            }
            ctx.IASetPrimitiveTopology(prev_topo);
        }
    }

    fn init_d3d11(&mut self, swapchain: &IDXGISwapChain) -> bool {
        let Ok(dev) = (unsafe { swapchain.GetDevice::<ID3D11Device>() }) else {
            return false;
        };
        let Ok(ctx) = (unsafe { dev.GetImmediateContext() }) else {
            return false;
        };

        let vs_blob = compile_shader(HLSL_SHADER, "VSMain", "vs_4_0");
        let ps_blob = compile_shader(HLSL_SHADER, "PSMain", "ps_4_0");
        let (Some(vsb), Some(psb)) = (vs_blob, ps_blob) else {
            return false;
        };

        let mut vs = None;
        let mut ps = None;
        unsafe {
            let vs_slice = std::slice::from_raw_parts(vsb.GetBufferPointer() as *const u8, vsb.GetBufferSize());
            let ps_slice = std::slice::from_raw_parts(psb.GetBufferPointer() as *const u8, psb.GetBufferSize());
            if dev.CreateVertexShader(vs_slice, None, Some(&mut vs)).is_err() {
                return false;
            }
            if dev.CreatePixelShader(ps_slice, None, Some(&mut ps)).is_err() {
                return false;
            }
        }

        let mut blend_desc = D3D11_BLEND_DESC::default();
        blend_desc.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: BOOL(1),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let mut blend = None;
        if unsafe { dev.CreateBlendState(&blend_desc, Some(&mut blend)) }.is_err() {
            return false;
        }

        let samp_desc = D3D11_SAMPLER_DESC {
            Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR,
            AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
            AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
            ComparisonFunc: D3D11_COMPARISON_NEVER,
            MaxLOD: f32::MAX,
            ..Default::default()
        };
        let mut sampler = None;
        if unsafe { dev.CreateSamplerState(&samp_desc, Some(&mut sampler)) }.is_err() {
            return false;
        }

        let rast_desc = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            DepthClipEnable: BOOL(0),
            ..Default::default()
        };
        let mut raster = None;
        if unsafe { dev.CreateRasterizerState(&rast_desc, Some(&mut raster)) }.is_err() {
            return false;
        }

        let depth_desc = D3D11_DEPTH_STENCIL_DESC {
            DepthEnable: BOOL(0),
            DepthWriteMask: D3D11_DEPTH_WRITE_MASK_ZERO,
            ..Default::default()
        };
        let mut depth = None;
        if unsafe { dev.CreateDepthStencilState(&depth_desc, Some(&mut depth)) }.is_err() {
            return false;
        }

        self.device = Some(dev);
        self.context = Some(ctx);
        self.vs = vs;
        self.ps = ps;
        self.blend = blend;
        self.sampler = sampler;
        self.raster = raster;
        self.depth = depth;
        true
    }

    fn recreate_hud_texture(&mut self, w: u32, h: u32) -> bool {
        let Some(dev) = &self.device else {
            return false;
        };
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            MiscFlags: 0,
        };
        let zero_data = vec![0u8; (w as usize) * (h as usize) * 4];
        let init_sub = D3D11_SUBRESOURCE_DATA {
            pSysMem: zero_data.as_ptr() as *const c_void,
            SysMemPitch: w * 4,
            SysMemSlicePitch: 0,
        };
        let mut tex = None;
        if unsafe { dev.CreateTexture2D(&desc, Some(&init_sub), Some(&mut tex)) }.is_err() {
            return false;
        }
        let Some(t) = tex else {
            return false;
        };
        let mut srv = None;
        if unsafe { dev.CreateShaderResourceView(&t, None, Some(&mut srv)) }.is_err() {
            return false;
        }
        self.tex = Some(t);
        self.srv = srv;
        self.tex_w = w;
        self.tex_h = h;
        true
    }

    fn reset_rtv(&mut self) {
        self.rtv = None;
    }
}

fn compile_shader(source: &str, entry: &str, target: &str) -> Option<ID3DBlob> {
    let entry_c = std::ffi::CString::new(entry).ok()?;
    let target_c = std::ffi::CString::new(target).ok()?;
    let mut blob = None;
    let res = unsafe {
        D3DCompile(
            source.as_ptr() as *const c_void,
            source.len(),
            PCSTR::null(),
            None,
            None,
            PCSTR(entry_c.as_ptr() as *const u8),
            PCSTR(target_c.as_ptr() as *const u8),
            0,
            0,
            &mut blob,
            None,
        )
    };
    res.ok().and(blob)
}

fn compute_anchor_xy(
    screen_w: i32,
    screen_h: i32,
    w: i32,
    h: i32,
    anchor: u32,
    ox: i32,
    oy: i32,
) -> (i32, i32) {
    match anchor {
        1 => (screen_w - w - ox, oy),
        2 => (ox, screen_h - h - oy),
        3 => (screen_w - w - ox, screen_h - h - oy),
        _ => (ox, oy),
    }
}

unsafe extern "system" fn hooked_present(
    this: *mut c_void,
    sync_interval: u32,
    flags: DXGI_PRESENT,
) -> HRESULT {
    if !this.is_null() {
        let borrowed = IDXGISwapChain::from_raw_borrowed(&this);
        if let Some(sc) = borrowed {
            if let Ok(mut guard) = HOOK_STATE.lock() {
                let rt = guard.get_or_insert_with(HookRuntime::new);
                rt.render_hud(sc);
            }
        }
    }
    let orig: PresentFn = std::mem::transmute(ORIG_PRESENT.load(Ordering::Acquire));
    orig(this, sync_interval, flags)
}

unsafe extern "system" fn hooked_resize_buffers(
    this: *mut c_void,
    buffer_count: u32,
    width: u32,
    height: u32,
    new_format: u32,
    swapchain_flags: u32,
) -> HRESULT {
    if let Ok(mut guard) = HOOK_STATE.lock() {
        if let Some(rt) = guard.as_mut() {
            rt.reset_rtv();
        }
    }
    let orig: ResizeBuffersFn = std::mem::transmute(ORIG_RESIZE.load(Ordering::Acquire));
    orig(this, buffer_count, width, height, new_format, swapchain_flags)
}

unsafe extern "system" fn dummy_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

unsafe extern "system" fn init_hook_thread(_: *mut c_void) -> u32 {
    let class_name: Vec<u16> = "SansiHUDDummyDX11\0".encode_utf16().collect();
    let hinst: HINSTANCE = GetModuleHandleW(PCWSTR::null()).unwrap_or_default().into();
    let wc = WNDCLASSW {
        lpfnWndProc: Some(dummy_wnd_proc),
        hInstance: hinst,
        lpszClassName: PCWSTR(class_name.as_ptr()),
        ..Default::default()
    };
    RegisterClassW(&wc);

    let Ok(hwnd) = CreateWindowExW(
        Default::default(),
        PCWSTR(class_name.as_ptr()),
        PCWSTR(class_name.as_ptr()),
        WS_OVERLAPPEDWINDOW,
        0,
        0,
        64,
        64,
        None,
        None,
        hinst,
        None,
    ) else {
        return 1;
    };

    let sc_desc = DXGI_SWAP_CHAIN_DESC {
        BufferDesc: DXGI_MODE_DESC {
            Width: 64,
            Height: 64,
            Format: DXGI_FORMAT_R8G8B8A8_UNORM,
            ..Default::default()
        },
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        BufferCount: 1,
        OutputWindow: hwnd,
        Windowed: BOOL(1),
        SwapEffect: DXGI_SWAP_EFFECT_DISCARD,
        ..Default::default()
    };

    let mut swapchain: Option<IDXGISwapChain> = None;
    let mut device = None;
    let mut context = None;
    let levels = [D3D_FEATURE_LEVEL_11_0];
    let res = D3D11CreateDeviceAndSwapChain(
        None,
        D3D_DRIVER_TYPE_HARDWARE,
        HMODULE::default(),
        Default::default(),
        Some(&levels),
        D3D11_SDK_VERSION,
        Some(&sc_desc),
        Some(&mut swapchain),
        Some(&mut device),
        None,
        Some(&mut context),
    );

    if res.is_ok() {
        if let Some(sc) = swapchain {
            let vtable = *(sc.as_raw() as *const *mut usize);
            VTABLE_ADDR.store(vtable, Ordering::Release);
            patch_vtable_slot(vtable, 8, hooked_present as *mut c_void, &ORIG_PRESENT);
            patch_vtable_slot(vtable, 13, hooked_resize_buffers as *mut c_void, &ORIG_RESIZE);
        }
    }

    let _ = DestroyWindow(hwnd);
    0
}

unsafe fn patch_vtable_slot(
    vtable: *mut usize,
    index: usize,
    hook_fn: *mut c_void,
    save_orig: &AtomicPtr<c_void>,
) {
    let slot = vtable.add(index);
    let mut old_prot = PAGE_PROTECTION_FLAGS(0);
    if VirtualProtect(
        slot as *const c_void,
        std::mem::size_of::<usize>(),
        PAGE_EXECUTE_READWRITE,
        &mut old_prot,
    )
    .is_ok()
    {
        save_orig.store(*slot as *mut c_void, Ordering::Release);
        *slot = hook_fn as usize;
        let _ = VirtualProtect(
            slot as *const c_void,
            std::mem::size_of::<usize>(),
            old_prot,
            &mut old_prot,
        );
        let _ = FlushInstructionCache(
            GetCurrentProcess(),
            Some(slot as *const c_void),
            std::mem::size_of::<usize>(),
        );
    }
}

unsafe fn unpatch_vtable() {
    let vtable = VTABLE_ADDR.load(Ordering::Acquire);
    if vtable.is_null() {
        return;
    }
    let orig_p = ORIG_PRESENT.load(Ordering::Acquire);
    if !orig_p.is_null() {
        let mut dummy = AtomicPtr::new(null_mut());
        patch_vtable_slot(vtable, 8, orig_p, &mut dummy);
    }
    let orig_r = ORIG_RESIZE.load(Ordering::Acquire);
    if !orig_r.is_null() {
        let mut dummy = AtomicPtr::new(null_mut());
        patch_vtable_slot(vtable, 13, orig_r, &mut dummy);
    }
}

#[no_mangle]
pub unsafe extern "system" fn DllMain(
    hinst: HINSTANCE,
    reason: u32,
    _reserved: *mut c_void,
) -> BOOL {
    match reason {
        1 => {
            // DLL_PROCESS_ATTACH
            let _ = DisableThreadLibraryCalls(hinst);
            let _ = CreateThread(
                None,
                0,
                Some(init_hook_thread),
                None,
                THREAD_CREATION_FLAGS(0),
                None,
            );
        }
        0 => {
            // DLL_PROCESS_DETACH
            unpatch_vtable();
            if let Ok(mut guard) = HOOK_STATE.lock() {
                if let Some(rt) = guard.take() {
                    if let Some(view) = rt.frame_map_view {
                        let _ = UnmapViewOfFile(view);
                    }
                    if let Some(h) = rt.frame_map_handle {
                        let _ = CloseHandle(h);
                    }
                    if let Some(view) = rt.telem_map_view {
                        let _ = UnmapViewOfFile(view);
                    }
                    if let Some(h) = rt.telem_map_handle {
                        let _ = CloseHandle(h);
                    }
                }
            }
        }
        _ => {}
    }
    BOOL(1)
}
