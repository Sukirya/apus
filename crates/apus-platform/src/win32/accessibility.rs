//! MSAA dynamic annotation of the standard client object, preserving the window caption.
use super::{to_wide, ComScope, WindowHandle};
use std::ffi::c_void;
use std::ptr::null_mut;
use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows_sys::Win32::UI::Accessibility::{CLSID_AccPropServices, NotifyWinEvent, PROPID_ACC_NAME};
use windows_sys::Win32::UI::WindowsAndMessaging::{CHILDID_SELF, EVENT_OBJECT_NAMECHANGE, OBJID_CLIENT};

const IID_ACC_PROP_SERVICES: GUID = GUID::from_u128(0x6e26e776_04f0_495d_80e4_3330352e3169);
const CLIENT: u32 = OBJID_CLIENT as u32;

// windows-sys exposes IDs but no IAccPropServices binding. Prefix of IAccPropServicesVtbl in oleacc.h.
#[repr(C)]
struct PropServices {
    query_and_add_ref: [usize; 2],
    release: unsafe extern "system" fn(*mut c_void) -> u32,
    set_value_server_clear_and_set_hwnd: [usize; 4],
    set_string: unsafe extern "system" fn(*mut c_void, HWND, u32, u32, GUID, *const u16) -> i32,
    set_hwnd_server: usize,
    clear: unsafe extern "system" fn(*mut c_void, HWND, u32, u32, *const GUID, i32) -> i32,
}

impl WindowHandle {
    /// Override the MSAA client name. None restores the default name.
    pub fn set_accessible_name(&self, name: Option<&str>) -> bool {
        let name = name.filter(|s| !s.is_empty());
        if self.accessible_name.borrow().as_deref() == name {
            return true;
        }
        if !self.annotate(name) {
            return false;
        }
        self.accessible_name.replace(name.map(str::to_owned));
        // SAFETY: Live window and no borrows held across WinEvent hooks.
        unsafe { NotifyWinEvent(EVENT_OBJECT_NAMECHANGE, self.hwnd, OBJID_CLIENT, CHILDID_SELF as i32) };
        true
    }

    pub(super) fn clear_accessible_name(&self) {
        if self.accessible_name.take().is_some() {
            self.annotate(None);
        }
    }

    fn annotate(&self, name: Option<&str>) -> bool {
        let _com = ComScope::new();
        let mut service = null_mut();
        let wide = name.map(to_wide);
        // SAFETY: The IID guarantees the vtable layout. Buffers live through the call and we
        // release the owned interface before leaving the COM apartment.
        unsafe {
            if CoCreateInstance(
                &CLSID_AccPropServices,
                null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ACC_PROP_SERVICES,
                &mut service,
            ) < 0
            {
                return false;
            }
            let v = &**service.cast::<*const PropServices>();
            let hr = match wide {
                Some(s) => (v.set_string)(service, self.hwnd, CLIENT, CHILDID_SELF, PROPID_ACC_NAME, s.as_ptr()),
                None => (v.clear)(service, self.hwnd, CLIENT, CHILDID_SELF, &PROPID_ACC_NAME, 1),
            };
            (v.release)(service);
            hr >= 0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Window, WindowConfig};
    use windows_sys::Win32::Foundation::{SysFreeString, SysStringLen};
    use windows_sys::Win32::UI::Accessibility::AccessibleObjectFromWindow;

    #[repr(C)]
    struct Accessible {
        query_and_add_ref: [usize; 2],
        release: unsafe extern "system" fn(*mut c_void) -> u32,
        dispatch_and_children: [usize; 7],
        name: unsafe extern "system" fn(*mut c_void, ChildVariant, *mut windows_sys::core::BSTR) -> i32,
    }
    #[repr(C, align(8))]
    struct ChildVariant {
        tag: u64,
        value: [usize; 2],
    }

    fn read_name(hwnd: HWND) -> String {
        let _com = ComScope::new();
        let iid = GUID::from_u128(0x618736e0_3c3d_11cf_810c_00aa00389b71);
        let mut object = null_mut();
        // SAFETY: Request IAccessible, pass VT_I4 with CHILDID_SELF and free the returned BSTR.
        unsafe {
            assert_eq!(AccessibleObjectFromWindow(hwnd, CLIENT, &iid, &mut object), 0);
            let v = &**object.cast::<*const Accessible>();
            let mut name = std::ptr::null();
            let hr = (v.name)(object, ChildVariant { tag: 3, value: [0; 2] }, &mut name);
            (v.release)(object);
            assert!(hr >= 0);
            if name.is_null() {
                return String::new();
            }
            let result = String::from_utf16_lossy(std::slice::from_raw_parts(name, SysStringLen(name) as usize));
            SysFreeString(name);
            result
        }
    }

    #[test]
    fn msaa_client_name_round_trip() {
        let window =
            Window::create(WindowConfig { title: "caption".into(), width: 160, height: 100, visible: false }).unwrap();
        let original = read_name(window.hwnd);
        for label in ["保存", "保存", "Open 📂"] {
            assert!(window.set_accessible_name(Some(label)));
            assert_eq!(read_name(window.hwnd), label);
        }
        assert!(window.set_accessible_name(None));
        assert_eq!(read_name(window.hwnd), original);
    }
}
