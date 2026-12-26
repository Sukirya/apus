use std::ffi::{c_void, CStr};

use crate::{ComputeBackend, ComputeDeviceInfo, ComputeError, ShadowParams, WorkgroupSize};

const RTLD_LAZY: i32 = 1;

extern "C" {
    fn dlopen(filename: *const u8, flag: i32) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const u8) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> i32;
}

type FnCreateSystemDefaultDevice = unsafe extern "C" fn() -> *mut c_void;

struct MetalLib(*mut c_void);

impl MetalLib {
    fn open() -> Option<Self> {
        // SAFETY: Static NUL-terminated framework path; handle is closed in `Drop`.
        let h = unsafe { dlopen(c"/System/Library/Frameworks/Metal.framework/Metal".as_ptr().cast(), RTLD_LAZY) };
        (!h.is_null()).then_some(Self(h))
    }

    fn sym(&self, name: &CStr) -> Option<*mut c_void> {
        // SAFETY: `self.0` is an open dylib handle and `name` is a NUL-terminated C string.
        let p = unsafe { dlsym(self.0, name.as_ptr().cast()) };
        (!p.is_null()).then_some(p)
    }
}

impl Drop for MetalLib {
    fn drop(&mut self) {
        // SAFETY: `self.0` was opened with `dlopen`.
        unsafe { dlclose(self.0) };
    }
}

pub struct MetalComputeBackend {
    _lib: MetalLib,
    _device: *mut c_void,
}

// SAFETY: Metal device handles are thread-safe immutable objects; backend methods take `&mut self`.
unsafe impl Send for MetalComputeBackend {}

impl MetalComputeBackend {
    pub fn try_new() -> Option<Self> {
        let lib = MetalLib::open()?;
        // SAFETY: `MTLCreateSystemDefaultDevice` is Metal framework's C entry point with this exact ABI.
        let create_fn: FnCreateSystemDefaultDevice =
            unsafe { std::mem::transmute(lib.sym(c"MTLCreateSystemDefaultDevice")?) };
        // SAFETY: Calling the framework function with no arguments; returns a retained device or null.
        let device = unsafe { create_fn() };
        (!device.is_null()).then_some(Self { _lib: lib, _device: device })
    }
}

impl ComputeBackend for MetalComputeBackend {
    fn info(&self) -> ComputeDeviceInfo {
        ComputeDeviceInfo { backend: "metal (Metal.framework)", workgroup_size: WorkgroupSize { x: 16, y: 16 } }
    }

    fn render_box_shadow(&mut self, _: ShadowParams, _: &mut [u8]) -> Result<(), ComputeError> {
        Err(metal_unsupported())
    }

    fn gaussian_blur(&mut self, _: u32, _: u32, _: u32, _: &[u8], _: &mut [u8]) -> Result<(), ComputeError> {
        Err(metal_unsupported())
    }

    fn scale_bilinear(&mut self, _: u32, _: u32, _: u32, _: u32, _: &[u8], _: &mut [u8]) -> Result<(), ComputeError> {
        Err(metal_unsupported())
    }
}

fn metal_unsupported() -> ComputeError {
    ComputeError("Metal MSL dispatch not yet verified on macOS host; falling back to CPU".into())
}
