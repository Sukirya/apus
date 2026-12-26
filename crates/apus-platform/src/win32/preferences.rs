use super::WindowHandle;
use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowRect, SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION};

impl WindowHandle {
    pub fn locale(&self) -> Option<String> {
        let mut buf = [0u16; 85];
        // SAFETY: The buffer holds the supplied count of UTF-16 units including the terminator.
        let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
        (n > 0).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
    }

    pub fn reduced_motion(&self) -> Option<bool> {
        let mut enabled = 0i32;
        // SAFETY: SPI_GETCLIENTAREAANIMATION writes one BOOL into the supplied pointer.
        let ok = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut enabled).cast(), 0) };
        (ok != 0).then_some(enabled == 0)
    }

    pub fn is_fullscreen(&self) -> Option<bool> {
        // SAFETY: RECT and MONITORINFO are integer records. The handle remains live during the queries.
        unsafe {
            let mut info: MONITORINFO = std::mem::zeroed();
            info.cbSize = size_of::<MONITORINFO>() as u32;
            let mut r: RECT = std::mem::zeroed();
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            if GetWindowRect(self.hwnd, &mut r) == 0 || GetMonitorInfoW(monitor, &mut info) == 0 {
                return None;
            }
            let m = info.rcMonitor;
            Some((r.left, r.top, r.right, r.bottom) == (m.left, m.top, m.right, m.bottom))
        }
    }
}
