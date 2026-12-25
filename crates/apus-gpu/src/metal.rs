use std::ffi::c_void;
use std::ptr;

use crate::{ComputeBackend, ComputeDeviceInfo, ComputeError, ShadowParams, WorkgroupSize};

const RTLD_LAZY: i32 = 1;

extern "C" {
    fn dlopen(filename: *const u8, flag: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const u8) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> i32;
}

type FnCreateSystemDefaultDevice = unsafe extern "C" fn() -> *mut c_void;

pub struct MetalComputeBackend {
    metal_lib: *mut c_void,
    device: *mut c_void,
}

// SAFETY: Metal device handles are thread-safe immutable objects; backend methods take `&mut self`.
unsafe impl Send for MetalComputeBackend {}

impl MetalComputeBackend {
    pub fn try_new() -> Option<Self> {
        // SAFETY: Static NUL-terminated framework path; handle is released in `Drop`.
        let metal_lib = unsafe { dlopen(b"/System/Library/Frameworks/Metal.framework/Metal\0".as_ptr(), RTLD_LAZY) };
        if metal_lib.is_null() {
            return None;
        }
        // SAFETY: `MTLCreateSystemDefaultDevice` is the standard Metal framework C entry point.
        let sym = unsafe { dlsym(metal_lib, b"MTLCreateSystemDefaultDevice\0".as_ptr()) };
        if sym.is_null() {
            unsafe { dlclose(metal_lib) };
            return None;
        }
        let create_fn: FnCreateSystemDefaultDevice = unsafe { std::mem::transmute(sym) };
        let device = unsafe { create_fn() };
        if device.is_null() {
            unsafe { dlclose(metal_lib) };
            return None;
        }
        Some(Self { metal_lib, device })
    }
}

impl Drop for MetalComputeBackend {
    fn drop(&mut self) {
        let _ = self.device;
        if !self.metal_lib.is_null() {
            // SAFETY: `self.metal_lib` was opened with `dlopen`.
            unsafe { dlclose(self.metal_lib) };
        }
        self.device = ptr::null_mut();
        self.metal_lib = ptr::null_mut();
    }
}

impl ComputeBackend for MetalComputeBackend {
    fn info(&self) -> ComputeDeviceInfo {
        ComputeDeviceInfo { backend: "metal (Metal.framework)", workgroup_size: WorkgroupSize { x: 16, y: 16 } }
    }

    fn render_box_shadow(&mut self, _params: ShadowParams, _out_rgba: &mut [u8]) -> Result<(), ComputeError> {
        Err(ComputeError("Metal MSL dispatch not yet verified on macOS host; falling back to CPU".into()))
    }

    fn gaussian_blur(
        &mut self,
        _width: u32,
        _height: u32,
        _radius: u32,
        _src_rgba: &[u8],
        _out_rgba: &mut [u8],
    ) -> Result<(), ComputeError> {
        Err(ComputeError("Metal MSL dispatch not yet verified on macOS host; falling back to CPU".into()))
    }

    fn scale_bilinear(
        &mut self,
        _src_w: u32,
        _src_h: u32,
        _dst_w: u32,
        _dst_h: u32,
        _src_rgba: &[u8],
        _out_rgba: &mut [u8],
    ) -> Result<(), ComputeError> {
        Err(ComputeError("Metal MSL dispatch not yet verified on macOS host; falling back to CPU".into()))
    }
}
