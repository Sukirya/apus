use std::ffi::c_void;
use std::ptr;

use crate::effects::gaussian_weights;
use crate::{pack_rgba, ComputeBackend, ComputeDeviceInfo, ComputeError, ShadowParams, WorkgroupSize};

type HModule = *mut c_void;
type HResult = i32;

const D3D_DRIVER_TYPE_HARDWARE: u32 = 1;
const D3D_FEATURE_LEVEL_11_0: u32 = 0xb000;
const D3D11_SDK_VERSION: u32 = 7;
const D3D11_CREATE_DEVICE_SINGLETHREADED: u32 = 1;
const D3D11_USAGE_DEFAULT: u32 = 0;
const D3D11_USAGE_STAGING: u32 = 3;
const D3D11_BIND_CONSTANT_BUFFER: u32 = 4;
const D3D11_BIND_SHADER_RESOURCE: u32 = 8;
const D3D11_BIND_UNORDERED_ACCESS: u32 = 128;
const D3D11_CPU_ACCESS_READ: u32 = 0x20000;
const D3D11_RESOURCE_MISC_BUFFER_STRUCTURED: u32 = 0x40;
const D3D_SRV_DIMENSION_BUFFER: u32 = 1;
const D3D11_UAV_DIMENSION_BUFFER: u32 = 1;
const D3D11_MAP_READ: u32 = 1;

const HLSL_KERNELS: &str = r#"
cbuffer ShadowParams : register(b0) {
    uint s_width;
    uint s_height;
    uint s_color;
    float s_blur;
    float s_cx;
    float s_cy;
    float s_hx;
    float s_hy;
    float s_radius;
    float3 _s_pad;
};

RWStructuredBuffer<uint> g_out : register(u0);

[numthreads(16, 16, 1)]
void box_shadow_cs(uint3 tid : SV_DispatchThreadID) {
    if (tid.x >= s_width || tid.y >= s_height) return;
    float px = float(tid.x) + 0.5;
    float py = float(tid.y) + 0.5;
    float qx = abs(px - s_cx) - (s_hx - s_radius);
    float qy = abs(py - s_cy) - (s_hy - s_radius);
    float2 qp = max(float2(qx, qy), 0.0);
    float d = length(qp) + min(max(qx, qy), 0.0) - s_radius;
    float spread = max(s_blur, 1.0);
    uint a = 0u;
    if (d < spread) {
        float t = saturate(1.0 - max(d, 0.0) / spread);
        float base_a = float((s_color >> 24u) & 255u);
        a = uint(base_a * (t * t * (3.0 - 2.0 * t)) + 0.5);
    }
    g_out[tid.y * s_width + tid.x] = (s_color & 0x00FFFFFFu) | (a << 24u);
}

cbuffer BlurParams : register(b0) {
    uint b_width;
    uint b_height;
    int b_radius;
    uint _b_pad;
    float4 b_weights[9];
};

StructuredBuffer<uint> g_in : register(t0);

float blur_weight(int idx) {
    uint u = uint(idx);
    uint vec_i = u >> 2u;
    uint lane = u & 3u;
    float4 v = b_weights[vec_i];
    if (lane == 0u) return v.x;
    if (lane == 1u) return v.y;
    if (lane == 2u) return v.z;
    return v.w;
}

float4 unpack_u32(uint p) {
    return float4(
        float(p & 255u),
        float((p >> 8u) & 255u),
        float((p >> 16u) & 255u),
        float((p >> 24u) & 255u)
    );
}

uint pack_u32(float4 c) {
    uint4 q = uint4(clamp(c + 0.5, 0.0, 255.0));
    return q.x | (q.y << 8u) | (q.z << 16u) | (q.w << 24u);
}

[numthreads(16, 16, 1)]
void blur_h_cs(uint3 tid : SV_DispatchThreadID) {
    if (tid.x >= b_width || tid.y >= b_height) return;
    float4 acc = 0.0;
    int max_x = int(b_width) - 1;
    uint row = tid.y * b_width;
    for (int dx = -b_radius; dx <= b_radius; ++dx) {
        int sx = clamp(int(tid.x) + dx, 0, max_x);
        acc += unpack_u32(g_in[row + uint(sx)]) * blur_weight(abs(dx));
    }
    g_out[row + tid.x] = pack_u32(acc);
}

[numthreads(16, 16, 1)]
void blur_v_cs(uint3 tid : SV_DispatchThreadID) {
    if (tid.x >= b_width || tid.y >= b_height) return;
    float4 acc = 0.0;
    int max_y = int(b_height) - 1;
    for (int dy = -b_radius; dy <= b_radius; ++dy) {
        int sy = clamp(int(tid.y) + dy, 0, max_y);
        acc += unpack_u32(g_in[uint(sy) * b_width + tid.x]) * blur_weight(abs(dy));
    }
    g_out[tid.y * b_width + tid.x] = pack_u32(acc);
}

cbuffer ScaleParams : register(b0) {
    uint sc_src_w;
    uint sc_src_h;
    uint sc_dst_w;
    uint sc_dst_h;
};

[numthreads(16, 16, 1)]
void scale_bilinear_cs(uint3 tid : SV_DispatchThreadID) {
    if (tid.x >= sc_dst_w || tid.y >= sc_dst_h) return;
    float fx = clamp((float(tid.x) + 0.5) * (float(sc_src_w) / float(sc_dst_w)) - 0.5, 0.0, float(sc_src_w - 1u));
    float fy = clamp((float(tid.y) + 0.5) * (float(sc_src_h) / float(sc_dst_h)) - 0.5, 0.0, float(sc_src_h - 1u));
    uint x0 = uint(floor(fx));
    uint y0 = uint(floor(fy));
    uint x1 = min(x0 + 1u, sc_src_w - 1u);
    uint y1 = min(y0 + 1u, sc_src_h - 1u);
    float wx = fx - float(x0);
    float wy = fy - float(y0);
    float4 c00 = unpack_u32(g_in[y0 * sc_src_w + x0]);
    float4 c10 = unpack_u32(g_in[y0 * sc_src_w + x1]);
    float4 c01 = unpack_u32(g_in[y1 * sc_src_w + x0]);
    float4 c11 = unpack_u32(g_in[y1 * sc_src_w + x1]);
    float4 top = lerp(c00, c10, wx);
    float4 bot = lerp(c01, c11, wx);
    g_out[tid.y * sc_dst_w + tid.x] = pack_u32(lerp(top, bot, wy));
}
"#;

#[repr(C)]
struct BufferDesc {
    byte_width: u32,
    usage: u32,
    bind_flags: u32,
    cpu_access_flags: u32,
    misc_flags: u32,
    structure_byte_stride: u32,
}

#[repr(C)]
struct SrvDesc {
    format: u32,
    view_dimension: u32,
    first_element: u32,
    num_elements: u32,
    _pad: [u32; 2],
}

#[repr(C)]
struct UavDesc {
    format: u32,
    view_dimension: u32,
    first_element: u32,
    num_elements: u32,
    flags: u32,
}

#[repr(C)]
struct MappedSubresource {
    data: *mut c_void,
    row_pitch: u32,
    depth_pitch: u32,
}

#[repr(C)]
struct ShadowCb {
    width: u32,
    height: u32,
    color: u32,
    blur: f32,
    cx: f32,
    cy: f32,
    hx: f32,
    hy: f32,
    radius: f32,
    _pad: [f32; 3],
}

#[repr(C)]
struct BlurCb {
    width: u32,
    height: u32,
    radius: i32,
    _pad: u32,
    weights: [[f32; 4]; 9],
}

#[repr(C)]
struct ScaleCb {
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
}

extern "system" {
    fn LoadLibraryA(name: *const u8) -> HModule;
    fn GetProcAddress(module: HModule, name: *const u8) -> *const c_void;
    fn FreeLibrary(module: HModule) -> i32;
}

type FnD3D11CreateDevice = unsafe extern "system" fn(
    *mut c_void,
    u32,
    HModule,
    u32,
    *const u32,
    u32,
    u32,
    *mut *mut c_void,
    *mut u32,
    *mut *mut c_void,
) -> HResult;

type FnD3DCompile = unsafe extern "system" fn(
    *const c_void,
    usize,
    *const u8,
    *const c_void,
    *mut c_void,
    *const u8,
    *const u8,
    u32,
    u32,
    *mut *mut c_void,
    *mut *mut c_void,
) -> HResult;

struct ComPtr(*mut c_void);

// SAFETY: `DirectComputeBackend` is constructed with single-threaded device creation and accessed exclusively via `&mut self`.
unsafe impl Send for ComPtr {}

impl ComPtr {
    fn raw(&self) -> *mut c_void {
        self.0
    }

    unsafe fn vtbl(&self) -> *const *const c_void {
        // SAFETY: Caller ensures `self.0` points to a live COM interface whose first word is its vtable pointer.
        unsafe { *(self.0 as *const *const *const c_void) }
    }
}

impl Drop for ComPtr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: Slot 2 on every COM interface is `IUnknown::Release`.
            unsafe {
                let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(*self.vtbl().add(2));
                release(self.0);
            }
        }
    }
}

struct DynLib(HModule);

// SAFETY: OS module handles are process-global identifiers safe to hold and free across threads.
unsafe impl Send for DynLib {}

impl DynLib {
    fn load(name: &[u8]) -> Option<Self> {
        // SAFETY: `name` is a NUL-terminated static ASCII DLL name.
        let h = unsafe { LoadLibraryA(name.as_ptr()) };
        (!h.is_null()).then_some(Self(h))
    }

    fn sym(&self, name: &[u8]) -> Option<*const c_void> {
        // SAFETY: `self.0` is a loaded HMODULE and `name` is a NUL-terminated ASCII symbol name.
        let p = unsafe { GetProcAddress(self.0, name.as_ptr()) };
        (!p.is_null()).then_some(p)
    }
}

impl Drop for DynLib {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: `self.0` was returned by `LoadLibraryA`.
            unsafe { FreeLibrary(self.0) };
        }
    }
}

struct GpuBuf {
    buf: ComPtr,
    srv: Option<ComPtr>,
    uav: Option<ComPtr>,
    elems: u32,
}

pub struct DirectComputeBackend {
    buf_a: Option<GpuBuf>,
    buf_b: Option<GpuBuf>,
    staging: Option<GpuBuf>,
    shadow_cb: ComPtr,
    blur_cb: ComPtr,
    scale_cb: ComPtr,
    shadow_cs: ComPtr,
    blur_h_cs: ComPtr,
    blur_v_cs: ComPtr,
    scale_cs: ComPtr,
    ctx: ComPtr,
    device: ComPtr,
    _compiler_lib: DynLib,
    _d3d11_lib: DynLib,
}

impl DirectComputeBackend {
    pub fn try_new() -> Option<Self> {
        let d3d11_lib = DynLib::load(b"d3d11.dll\0")?;
        let compiler_lib = DynLib::load(b"d3dcompiler_47.dll\0")?;
        let create_device: FnD3D11CreateDevice =
            // SAFETY: `D3D11CreateDevice` exported by `d3d11.dll` has the exact Win32 ABI signature.
            unsafe { std::mem::transmute(d3d11_lib.sym(b"D3D11CreateDevice\0")?) };
        let compile_fn: FnD3DCompile =
            // SAFETY: `D3DCompile` exported by `d3dcompiler_47.dll` has the exact Win32 ABI signature.
            unsafe { std::mem::transmute(compiler_lib.sym(b"D3DCompile\0")?) };

        let levels = [D3D_FEATURE_LEVEL_11_0];
        let mut device_ptr: *mut c_void = ptr::null_mut();
        let mut ctx_ptr: *mut c_void = ptr::null_mut();
        let mut achieved = 0u32;
        // SAFETY: Output pointers are valid stack locals; `levels` has length 1.
        let hr = unsafe {
            create_device(
                ptr::null_mut(),
                D3D_DRIVER_TYPE_HARDWARE,
                ptr::null_mut(),
                D3D11_CREATE_DEVICE_SINGLETHREADED,
                levels.as_ptr(),
                levels.len() as u32,
                D3D11_SDK_VERSION,
                &mut device_ptr,
                &mut achieved,
                &mut ctx_ptr,
            )
        };
        if hr < 0 || device_ptr.is_null() || ctx_ptr.is_null() || achieved < D3D_FEATURE_LEVEL_11_0 {
            return None;
        }
        let device = ComPtr(device_ptr);
        let ctx = ComPtr(ctx_ptr);

        let shadow_cs = compile_cs(&device, compile_fn, b"box_shadow_cs\0").ok()?;
        let blur_h_cs = compile_cs(&device, compile_fn, b"blur_h_cs\0").ok()?;
        let blur_v_cs = compile_cs(&device, compile_fn, b"blur_v_cs\0").ok()?;
        let scale_cs = compile_cs(&device, compile_fn, b"scale_bilinear_cs\0").ok()?;

        let shadow_cb = create_cb(&device, std::mem::size_of::<ShadowCb>() as u32).ok()?;
        let blur_cb = create_cb(&device, std::mem::size_of::<BlurCb>() as u32).ok()?;
        let scale_cb = create_cb(&device, std::mem::size_of::<ScaleCb>() as u32).ok()?;

        Some(Self {
            _d3d11_lib: d3d11_lib,
            _compiler_lib: compiler_lib,
            device,
            ctx,
            shadow_cs,
            blur_h_cs,
            blur_v_cs,
            scale_cs,
            shadow_cb,
            blur_cb,
            scale_cb,
            buf_a: None,
            buf_b: None,
            staging: None,
        })
    }

    fn ensure_rw_buf(device: &ComPtr, slot: &mut Option<GpuBuf>, elems: u32) -> Result<(), ComputeError> {
        let needed = elems.max(64);
        if slot.as_ref().is_some_and(|b| b.elems >= needed) {
            return Ok(());
        }
        let cap = needed.next_power_of_two();
        let desc = BufferDesc {
            byte_width: cap * 4,
            usage: D3D11_USAGE_DEFAULT,
            bind_flags: D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_UNORDERED_ACCESS,
            cpu_access_flags: 0,
            misc_flags: D3D11_RESOURCE_MISC_BUFFER_STRUCTURED,
            structure_byte_stride: 4,
        };
        let buf = create_buffer(device, &desc)?;
        let srv_desc = SrvDesc {
            format: 0,
            view_dimension: D3D_SRV_DIMENSION_BUFFER,
            first_element: 0,
            num_elements: cap,
            _pad: [0; 2],
        };
        let srv = create_srv(device, &buf, &srv_desc)?;
        let uav_desc = UavDesc {
            format: 0,
            view_dimension: D3D11_UAV_DIMENSION_BUFFER,
            first_element: 0,
            num_elements: cap,
            flags: 0,
        };
        let uav = create_uav(device, &buf, &uav_desc)?;
        *slot = Some(GpuBuf { buf, srv: Some(srv), uav: Some(uav), elems: cap });
        Ok(())
    }

    fn ensure_staging(device: &ComPtr, slot: &mut Option<GpuBuf>, elems: u32) -> Result<(), ComputeError> {
        let needed = elems.max(64);
        if slot.as_ref().is_some_and(|b| b.elems >= needed) {
            return Ok(());
        }
        let cap = needed.next_power_of_two();
        let desc = BufferDesc {
            byte_width: cap * 4,
            usage: D3D11_USAGE_STAGING,
            bind_flags: 0,
            cpu_access_flags: D3D11_CPU_ACCESS_READ,
            misc_flags: 0,
            structure_byte_stride: 0,
        };
        let buf = create_buffer(device, &desc)?;
        *slot = Some(GpuBuf { buf, srv: None, uav: None, elems: cap });
        Ok(())
    }

    fn update_subresource(&self, dst: &ComPtr, data: *const c_void) {
        // SAFETY: Slot 48 on `ID3D11DeviceContext` is `UpdateSubresource`; `dst` and `data` match buffer size.
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *const c_void, *const c_void, u32, u32) =
                std::mem::transmute(*self.ctx.vtbl().add(48));
            f(self.ctx.raw(), dst.raw(), 0, ptr::null(), data, 0, 0);
        }
    }

    fn update_buffer_region(&self, dst: &ComPtr, src_bytes: &[u8]) {
        #[repr(C)]
        struct D3d11Box {
            left: u32,
            top: u32,
            front: u32,
            right: u32,
            bottom: u32,
            back: u32,
        }
        let region = D3d11Box { left: 0, top: 0, front: 0, right: src_bytes.len() as u32, bottom: 1, back: 1 };
        // SAFETY: Slot 48 on `ID3D11DeviceContext` is `UpdateSubresource`; `region.right == src_bytes.len()`.
        unsafe {
            let f: unsafe extern "system" fn(*mut c_void, *mut c_void, u32, *const D3d11Box, *const c_void, u32, u32) =
                std::mem::transmute(*self.ctx.vtbl().add(48));
            f(self.ctx.raw(), dst.raw(), 0, &region, src_bytes.as_ptr().cast(), src_bytes.len() as u32, 0);
        }
    }

    fn dispatch_kernel(&self, cs: &ComPtr, cb: &ComPtr, srv: Option<&ComPtr>, uav: &ComPtr, gx: u32, gy: u32) {
        let null_ptr: *mut c_void = ptr::null_mut();
        let cb_raw = cb.raw();
        let uav_raw = uav.raw();
        let srv_raw = srv.map_or(ptr::null_mut(), ComPtr::raw);
        let zero = 0u32;
        // SAFETY: Slots 67 (`CSSetShaderResources`), 68 (`CSSetUnorderedAccessViews`), 69 (`CSSetShader`),
        // 71 (`CSSetConstantBuffers`), and 41 (`Dispatch`) on `ID3D11DeviceContext`.
        unsafe {
            let set_srv: unsafe extern "system" fn(*mut c_void, u32, u32, *const *mut c_void) =
                std::mem::transmute(*self.ctx.vtbl().add(67));
            let set_uav: unsafe extern "system" fn(*mut c_void, u32, u32, *const *mut c_void, *const u32) =
                std::mem::transmute(*self.ctx.vtbl().add(68));
            let set_cs: unsafe extern "system" fn(*mut c_void, *mut c_void, *const *mut c_void, u32) =
                std::mem::transmute(*self.ctx.vtbl().add(69));
            let set_cb: unsafe extern "system" fn(*mut c_void, u32, u32, *const *mut c_void) =
                std::mem::transmute(*self.ctx.vtbl().add(71));
            let dispatch: unsafe extern "system" fn(*mut c_void, u32, u32, u32) =
                std::mem::transmute(*self.ctx.vtbl().add(41));

            set_cs(self.ctx.raw(), cs.raw(), ptr::null(), 0);
            set_cb(self.ctx.raw(), 0, 1, &cb_raw);
            set_srv(self.ctx.raw(), 0, 1, &srv_raw);
            set_uav(self.ctx.raw(), 0, 1, &uav_raw, &zero);
            dispatch(self.ctx.raw(), gx, gy, 1);
            set_uav(self.ctx.raw(), 0, 1, &null_ptr, &zero);
            set_srv(self.ctx.raw(), 0, 1, &null_ptr);
        }
    }

    fn readback_bytes(&self, src: &ComPtr, staging: &ComPtr, out: &mut [u8]) -> Result<(), ComputeError> {
        #[repr(C)]
        struct D3d11Box {
            left: u32,
            top: u32,
            front: u32,
            right: u32,
            bottom: u32,
            back: u32,
        }
        let region = D3d11Box { left: 0, top: 0, front: 0, right: out.len() as u32, bottom: 1, back: 1 };
        let mut mapped = MappedSubresource { data: ptr::null_mut(), row_pitch: 0, depth_pitch: 0 };
        // SAFETY: Slots 46 (`CopySubresourceRegion`), 14 (`Map`), 15 (`Unmap`) on `ID3D11DeviceContext`.
        unsafe {
            let copy_region: unsafe extern "system" fn(
                *mut c_void,
                *mut c_void,
                u32,
                u32,
                u32,
                u32,
                *mut c_void,
                u32,
                *const D3d11Box,
            ) = std::mem::transmute(*self.ctx.vtbl().add(46));
            let map: unsafe extern "system" fn(
                *mut c_void,
                *mut c_void,
                u32,
                u32,
                u32,
                *mut MappedSubresource,
            ) -> HResult = std::mem::transmute(*self.ctx.vtbl().add(14));
            let unmap: unsafe extern "system" fn(*mut c_void, *mut c_void, u32) =
                std::mem::transmute(*self.ctx.vtbl().add(15));

            copy_region(self.ctx.raw(), staging.raw(), 0, 0, 0, 0, src.raw(), 0, &region);
            let hr = map(self.ctx.raw(), staging.raw(), 0, D3D11_MAP_READ, 0, &mut mapped);
            if hr < 0 || mapped.data.is_null() {
                return Err(ComputeError(format!("D3D11 Map failed: 0x{:08x}", hr as u32)));
            }
            ptr::copy_nonoverlapping(mapped.data.cast::<u8>(), out.as_mut_ptr(), out.len());
            unmap(self.ctx.raw(), staging.raw(), 0);
        }
        Ok(())
    }
}

impl ComputeBackend for DirectComputeBackend {
    fn info(&self) -> ComputeDeviceInfo {
        ComputeDeviceInfo { backend: "directcompute (d3d11.dll)", workgroup_size: WorkgroupSize { x: 16, y: 16 } }
    }

    fn render_box_shadow(&mut self, params: ShadowParams, out_rgba: &mut [u8]) -> Result<(), ComputeError> {
        let count =
            params.width.checked_mul(params.height).ok_or_else(|| ComputeError("dimensions overflow".into()))?;
        let byte_len = (count as usize) * 4;
        if count == 0 || out_rgba.len() < byte_len {
            return Err(ComputeError("invalid box shadow output buffer".into()));
        }
        Self::ensure_rw_buf(&self.device, &mut self.buf_a, count)?;
        Self::ensure_staging(&self.device, &mut self.staging, count)?;
        let hx = params.rect.w * 0.5;
        let hy = params.rect.h * 0.5;
        let cb = ShadowCb {
            width: params.width,
            height: params.height,
            color: pack_rgba(params.color),
            blur: params.blur,
            cx: params.rect.x + hx,
            cy: params.rect.y + hy,
            hx,
            hy,
            radius: params.radius.max(0.0).min(hx).min(hy),
            _pad: [0.0; 3],
        };
        self.update_subresource(&self.shadow_cb, (&cb as *const ShadowCb).cast());
        let dst = self.buf_a.as_ref().unwrap();
        self.dispatch_kernel(
            &self.shadow_cs,
            &self.shadow_cb,
            None,
            dst.uav.as_ref().unwrap(),
            params.width.div_ceil(16),
            params.height.div_ceil(16),
        );
        self.readback_bytes(&dst.buf, &self.staging.as_ref().unwrap().buf, &mut out_rgba[..byte_len])
    }

    fn gaussian_blur(
        &mut self,
        width: u32,
        height: u32,
        radius: u32,
        src_rgba: &[u8],
        out_rgba: &mut [u8],
    ) -> Result<(), ComputeError> {
        let count = width.checked_mul(height).ok_or_else(|| ComputeError("dimensions overflow".into()))?;
        let byte_len = (count as usize) * 4;
        if count == 0 || src_rgba.len() < byte_len || out_rgba.len() < byte_len {
            return Err(ComputeError("invalid blur buffer".into()));
        }
        if radius == 0 {
            out_rgba[..byte_len].copy_from_slice(&src_rgba[..byte_len]);
            return Ok(());
        }
        Self::ensure_rw_buf(&self.device, &mut self.buf_a, count)?;
        Self::ensure_rw_buf(&self.device, &mut self.buf_b, count)?;
        Self::ensure_staging(&self.device, &mut self.staging, count)?;

        let r = radius.min(32);
        let weights = gaussian_weights(r);
        let mut packed_w = [[0.0f32; 4]; 9];
        for (i, &w) in weights.iter().enumerate() {
            packed_w[i / 4][i % 4] = w;
        }
        let cb = BlurCb { width, height, radius: r as i32, _pad: 0, weights: packed_w };
        self.update_subresource(&self.blur_cb, (&cb as *const BlurCb).cast());
        let buf_a = self.buf_a.as_ref().unwrap();
        let buf_b = self.buf_b.as_ref().unwrap();
        self.update_buffer_region(&buf_a.buf, &src_rgba[..byte_len]);

        let (gx, gy) = (width.div_ceil(16), height.div_ceil(16));
        self.dispatch_kernel(&self.blur_h_cs, &self.blur_cb, buf_a.srv.as_ref(), buf_b.uav.as_ref().unwrap(), gx, gy);
        self.dispatch_kernel(&self.blur_v_cs, &self.blur_cb, buf_b.srv.as_ref(), buf_a.uav.as_ref().unwrap(), gx, gy);
        self.readback_bytes(&buf_a.buf, &self.staging.as_ref().unwrap().buf, &mut out_rgba[..byte_len])
    }

    fn scale_bilinear(
        &mut self,
        src_w: u32,
        src_h: u32,
        dst_w: u32,
        dst_h: u32,
        src_rgba: &[u8],
        out_rgba: &mut [u8],
    ) -> Result<(), ComputeError> {
        let src_count = src_w.checked_mul(src_h).ok_or_else(|| ComputeError("src overflow".into()))?;
        let dst_count = dst_w.checked_mul(dst_h).ok_or_else(|| ComputeError("dst overflow".into()))?;
        let (src_bytes, dst_bytes) = ((src_count as usize) * 4, (dst_count as usize) * 4);
        if src_count == 0 || dst_count == 0 || src_rgba.len() < src_bytes || out_rgba.len() < dst_bytes {
            return Err(ComputeError("invalid scale buffer".into()));
        }
        Self::ensure_rw_buf(&self.device, &mut self.buf_a, src_count)?;
        Self::ensure_rw_buf(&self.device, &mut self.buf_b, dst_count)?;
        Self::ensure_staging(&self.device, &mut self.staging, dst_count)?;

        let cb = ScaleCb { src_w, src_h, dst_w, dst_h };
        self.update_subresource(&self.scale_cb, (&cb as *const ScaleCb).cast());
        let buf_a = self.buf_a.as_ref().unwrap();
        let buf_b = self.buf_b.as_ref().unwrap();
        self.update_buffer_region(&buf_a.buf, &src_rgba[..src_bytes]);
        self.dispatch_kernel(
            &self.scale_cs,
            &self.scale_cb,
            buf_a.srv.as_ref(),
            buf_b.uav.as_ref().unwrap(),
            dst_w.div_ceil(16),
            dst_h.div_ceil(16),
        );
        self.readback_bytes(&buf_b.buf, &self.staging.as_ref().unwrap().buf, &mut out_rgba[..dst_bytes])
    }
}

fn compile_cs(device: &ComPtr, compile_fn: FnD3DCompile, entry: &[u8]) -> Result<ComPtr, ComputeError> {
    let mut blob_ptr: *mut c_void = ptr::null_mut();
    let mut err_ptr: *mut c_void = ptr::null_mut();
    // SAFETY: `HLSL_KERNELS` is valid UTF-8 HLSL source and `entry`/`cs_5_0` are NUL-terminated ASCII strings.
    let hr = unsafe {
        compile_fn(
            HLSL_KERNELS.as_ptr().cast(),
            HLSL_KERNELS.len(),
            ptr::null(),
            ptr::null(),
            ptr::null_mut(),
            entry.as_ptr(),
            c"cs_5_0".as_ptr().cast(),
            0,
            0,
            &mut blob_ptr,
            &mut err_ptr,
        )
    };
    let _err_guard = (!err_ptr.is_null()).then_some(ComPtr(err_ptr));
    if hr < 0 || blob_ptr.is_null() {
        return Err(ComputeError(format!("D3DCompile failed: 0x{:08x}", hr as u32)));
    }
    let blob = ComPtr(blob_ptr);
    // SAFETY: Slots 3 (`GetBufferPointer`) and 4 (`GetBufferSize`) on `ID3DBlob`, slot 18 (`CreateComputeShader`) on `ID3D11Device`.
    unsafe {
        let get_ptr: unsafe extern "system" fn(*mut c_void) -> *const c_void = std::mem::transmute(*blob.vtbl().add(3));
        let get_size: unsafe extern "system" fn(*mut c_void) -> usize = std::mem::transmute(*blob.vtbl().add(4));
        let create_cs: unsafe extern "system" fn(
            *mut c_void,
            *const c_void,
            usize,
            *mut c_void,
            *mut *mut c_void,
        ) -> HResult = std::mem::transmute(*device.vtbl().add(18));
        let mut cs_ptr: *mut c_void = ptr::null_mut();
        let hr = create_cs(device.raw(), get_ptr(blob.raw()), get_size(blob.raw()), ptr::null_mut(), &mut cs_ptr);
        if hr < 0 || cs_ptr.is_null() {
            return Err(ComputeError(format!("CreateComputeShader failed: 0x{:08x}", hr as u32)));
        }
        Ok(ComPtr(cs_ptr))
    }
}

fn create_cb(device: &ComPtr, byte_width: u32) -> Result<ComPtr, ComputeError> {
    let aligned = (byte_width + 15) & !15;
    let desc = BufferDesc {
        byte_width: aligned,
        usage: D3D11_USAGE_DEFAULT,
        bind_flags: D3D11_BIND_CONSTANT_BUFFER,
        cpu_access_flags: 0,
        misc_flags: 0,
        structure_byte_stride: 0,
    };
    create_buffer(device, &desc)
}

fn create_buffer(device: &ComPtr, desc: &BufferDesc) -> Result<ComPtr, ComputeError> {
    let mut ptr_out: *mut c_void = ptr::null_mut();
    // SAFETY: Slot 3 on `ID3D11Device` is `CreateBuffer`.
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *const BufferDesc, *const c_void, *mut *mut c_void) -> HResult =
            std::mem::transmute(*device.vtbl().add(3));
        f(device.raw(), desc, ptr::null(), &mut ptr_out)
    };
    if hr < 0 || ptr_out.is_null() {
        return Err(ComputeError(format!("CreateBuffer failed: 0x{:08x}", hr as u32)));
    }
    Ok(ComPtr(ptr_out))
}

fn create_srv(device: &ComPtr, buf: &ComPtr, desc: &SrvDesc) -> Result<ComPtr, ComputeError> {
    let mut ptr_out: *mut c_void = ptr::null_mut();
    // SAFETY: Slot 7 on `ID3D11Device` is `CreateShaderResourceView`.
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *const SrvDesc, *mut *mut c_void) -> HResult =
            std::mem::transmute(*device.vtbl().add(7));
        f(device.raw(), buf.raw(), desc, &mut ptr_out)
    };
    if hr < 0 || ptr_out.is_null() {
        return Err(ComputeError(format!("CreateShaderResourceView failed: 0x{:08x}", hr as u32)));
    }
    Ok(ComPtr(ptr_out))
}

fn create_uav(device: &ComPtr, buf: &ComPtr, desc: &UavDesc) -> Result<ComPtr, ComputeError> {
    let mut ptr_out: *mut c_void = ptr::null_mut();
    // SAFETY: Slot 8 on `ID3D11Device` is `CreateUnorderedAccessView`.
    let hr = unsafe {
        let f: unsafe extern "system" fn(*mut c_void, *mut c_void, *const UavDesc, *mut *mut c_void) -> HResult =
            std::mem::transmute(*device.vtbl().add(8));
        f(device.raw(), buf.raw(), desc, &mut ptr_out)
    };
    if hr < 0 || ptr_out.is_null() {
        return Err(ComputeError(format!("CreateUnorderedAccessView failed: 0x{:08x}", hr as u32)));
    }
    Ok(ComPtr(ptr_out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::{cpu_box_shadow, cpu_gaussian_blur, cpu_scale_bilinear};

    fn max_channel_diff(a: &[u8], b: &[u8]) -> u8 {
        a.iter().zip(b.iter()).map(|(&x, &y)| x.abs_diff(y)).max().unwrap_or(0)
    }

    #[test]
    fn directcompute_effects_match_cpu_reference() {
        let Some(mut gpu) = DirectComputeBackend::try_new() else {
            return;
        };

        let (w, h) = (96u32, 72u32);
        let params = ShadowParams {
            width: w,
            height: h,
            rect: crate::Rect { x: 18.0, y: 14.0, w: 60.0, h: 40.0 },
            radius: 10.0,
            blur: 12.0,
            color: [15, 23, 42, 180],
        };
        let mut cpu_shadow = vec![0u8; (w * h * 4) as usize];
        let mut gpu_shadow = vec![0u8; (w * h * 4) as usize];
        cpu_box_shadow(params, &mut cpu_shadow);
        gpu.render_box_shadow(params, &mut gpu_shadow).unwrap();
        assert!(max_channel_diff(&cpu_shadow, &gpu_shadow) <= 1, "box shadow parity exceeded 1 LSB");

        let mut src = vec![0u8; (w * h * 4) as usize];
        for y in 0..h as usize {
            for x in 0..w as usize {
                let i = (y * w as usize + x) * 4;
                src[i] = ((x * 5) % 256) as u8;
                src[i + 1] = ((y * 7) % 256) as u8;
                src[i + 2] = (((x + y) * 3) % 256) as u8;
                src[i + 3] = 255;
            }
        }
        let mut cpu_blur = vec![0u8; src.len()];
        let mut gpu_blur = vec![0u8; src.len()];
        cpu_gaussian_blur(w, h, 8, &src, &mut cpu_blur);
        gpu.gaussian_blur(w, h, 8, &src, &mut gpu_blur).unwrap();
        assert!(max_channel_diff(&cpu_blur, &gpu_blur) <= 1, "gaussian blur parity exceeded 1 LSB");

        let (dw, dh) = (144u32, 108u32);
        let mut cpu_scaled = vec![0u8; (dw * dh * 4) as usize];
        let mut gpu_scaled = vec![0u8; (dw * dh * 4) as usize];
        cpu_scale_bilinear(w, h, dw, dh, &src, &mut cpu_scaled);
        gpu.scale_bilinear(w, h, dw, dh, &src, &mut gpu_scaled).unwrap();
        assert!(max_channel_diff(&cpu_scaled, &gpu_scaled) <= 1, "bilinear scale parity exceeded 1 LSB");
    }
}
