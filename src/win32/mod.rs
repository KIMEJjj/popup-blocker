pub mod actions;
pub mod process_cache;

use std::ffi::c_void;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, POINT, RECT, SYSTEMTIME,
};
use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
use windows_sys::Win32::System::Console::{
    AttachConsole, GetStdHandle, ATTACH_PARENT_PROCESS, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Accessibility::{UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AllowSetForegroundWindow, EnumChildWindows, EnumWindows, FindWindowW, GetClassNameW,
    GetClientRect, GetSystemMetrics, GetWindow, GetWindowLongPtrW, GetWindowRect,
    GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible, IsZoomed, PostMessageW,
    SendMessageTimeoutW, GWL_EXSTYLE, GWL_STYLE, GW_OWNER, SMTO_ABORTIFHUNG, SM_CXVIRTUALSCREEN,
    SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOWNORMAL, WM_GETTEXT,
};

pub const BASE_DPI: u32 = 96;
pub const WM_GETTEXT_TIMEOUT_MS: u32 = 50;
pub const SHELL_EXECUTE_SUCCESS_THRESHOLD: isize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WinRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl WinRect {
    pub fn width(&self) -> i32 {
        (self.right - self.left).max(0)
    }

    pub fn height(&self) -> i32 {
        (self.bottom - self.top).max(0)
    }
}

impl From<RECT> for WinRect {
    fn from(r: RECT) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

pub fn hwnd_to_isize(hwnd: HWND) -> isize {
    hwnd as isize
}

pub fn isize_to_hwnd(val: isize) -> HWND {
    val as *mut c_void
}

pub fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn from_wide_slice(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Formats current local wall-clock time as `HH:MM:SS` using Win32 `GetLocalTime` (zero extra crates).
pub fn get_local_time_hms() -> String {
    unsafe {
        let mut st: SYSTEMTIME = std::mem::zeroed();
        GetLocalTime(&mut st);
        format!("{:02}:{:02}:{:02}", st.wHour, st.wMinute, st.wSecond)
    }
}

/// Scales a 96-DPI logical pixel value to the target monitor DPI (rounded).
pub fn scale_for_dpi(px: i32, dpi: u32) -> i32 {
    let effective = if dpi == 0 { BASE_DPI } else { dpi } as i64;
    let base = BASE_DPI as i64;
    let numer = px as i64 * effective;
    if numer >= 0 {
        ((numer + base / 2) / base) as i32
    } else {
        ((numer - base / 2) / base) as i32
    }
}

/// RAII wrapper for Win32 `HANDLE`.
pub struct OwnedHandle(pub HANDLE);

impl OwnedHandle {
    pub fn is_valid(&self) -> bool {
        !self.0.is_null() && self.0 != (-1isize as HANDLE)
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if self.is_valid() {
            unsafe {
                CloseHandle(self.0);
            }
            self.0 = null_mut();
        }
    }
}

/// RAII wrapper for `HWINEVENTHOOK`.
pub struct WinEventHook(pub HWINEVENTHOOK);

impl Drop for WinEventHook {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                UnhookWinEvent(self.0);
            }
            self.0 = null_mut();
        }
    }
}

/// Single-instance named mutex.
pub struct SingleInstanceMutex {
    _handle: OwnedHandle,
}

impl SingleInstanceMutex {
    pub fn acquire(name: &str) -> Option<Self> {
        let wide = to_wide_null(name);
        unsafe {
            let h = CreateMutexW(null(), 0, wide.as_ptr());
            if h.is_null() {
                return None;
            }
            let owned = OwnedHandle(h);
            if GetLastError() == ERROR_ALREADY_EXISTS {
                return None;
            }
            Some(Self { _handle: owned })
        }
    }
}

/// Signals an already-running instance (by exact hidden tray window class name) to show its GUI.
pub fn signal_existing_instance(tray_class_name: &str, show_gui_msg: u32) -> bool {
    let wide_cls = to_wide_null(tray_class_name);
    unsafe {
        let existing_hwnd = FindWindowW(wide_cls.as_ptr(), null());
        if existing_hwnd.is_null() {
            return false;
        }
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(existing_hwnd, &mut pid);
        if pid != 0 {
            let _ = AllowSetForegroundWindow(pid);
        }
        PostMessageW(existing_hwnd, show_gui_msg, 0, 0) != 0
    }
}

pub fn enable_per_monitor_dpi_awareness() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

pub fn get_system_dpi() -> u32 {
    let dpi = unsafe { GetDpiForSystem() };
    if dpi == 0 {
        BASE_DPI
    } else {
        dpi
    }
}

/// Attach to parent console only when stdout is not already redirected.
pub fn attach_parent_console_if_needed() {
    unsafe {
        let h = GetStdHandle(STD_OUTPUT_HANDLE);
        if h.is_null() || h == (-1isize as HANDLE) {
            let _ = AttachConsole(ATTACH_PARENT_PROCESS);
        }
    }
}

pub fn is_window_valid(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    unsafe { IsWindow(isize_to_hwnd(hwnd)) != 0 }
}

pub fn is_window_visible(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    unsafe { IsWindowVisible(isize_to_hwnd(hwnd)) != 0 }
}

pub fn is_window_iconic(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    unsafe { IsIconic(isize_to_hwnd(hwnd)) != 0 }
}

pub fn is_window_zoomed(hwnd: isize) -> bool {
    if hwnd == 0 {
        return false;
    }
    unsafe { IsZoomed(isize_to_hwnd(hwnd)) != 0 }
}

pub fn get_window_pid(hwnd: isize) -> u32 {
    if hwnd == 0 {
        return 0;
    }
    let mut pid: u32 = 0;
    unsafe {
        GetWindowThreadProcessId(isize_to_hwnd(hwnd), &mut pid);
    }
    pid
}

pub fn get_class_name(hwnd: isize) -> String {
    if hwnd == 0 {
        return String::new();
    }
    let mut buf = [0u16; 256];
    let len = unsafe { GetClassNameW(isize_to_hwnd(hwnd), buf.as_mut_ptr(), buf.len() as i32) };
    if len <= 0 {
        return String::new();
    }
    let len = (len as usize).min(buf.len());
    from_wide_slice(&buf[..len])
}

/// Deadlock-safe cross-process window text lookup using `SendMessageTimeoutW`.
pub fn get_window_text_safe(hwnd: isize) -> String {
    if hwnd == 0 {
        return String::new();
    }
    let mut buf = [0u16; 512];
    let mut result: usize = 0;
    let ok = unsafe {
        SendMessageTimeoutW(
            isize_to_hwnd(hwnd),
            WM_GETTEXT,
            buf.len(),
            buf.as_mut_ptr() as isize,
            SMTO_ABORTIFHUNG,
            WM_GETTEXT_TIMEOUT_MS,
            &mut result,
        )
    };
    if ok == 0 {
        return String::new();
    }
    let len = result.min(buf.len());
    from_wide_slice(&buf[..len])
}

pub fn get_window_rect(hwnd: isize) -> Option<WinRect> {
    if hwnd == 0 {
        return None;
    }
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let ok = unsafe { GetWindowRect(isize_to_hwnd(hwnd), &mut r) };
    if ok == 0 {
        None
    } else {
        Some(WinRect::from(r))
    }
}

pub fn get_client_rect(hwnd: isize) -> Option<WinRect> {
    if hwnd == 0 {
        return None;
    }
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let ok = unsafe { GetClientRect(isize_to_hwnd(hwnd), &mut r) };
    if ok == 0 {
        None
    } else {
        Some(WinRect::from(r))
    }
}

pub fn screen_point_to_client(parent_hwnd: isize, x: i32, y: i32) -> Option<(i32, i32)> {
    if parent_hwnd == 0 {
        return None;
    }
    let mut pt = POINT { x, y };
    let ok = unsafe { ScreenToClient(isize_to_hwnd(parent_hwnd), &mut pt) };
    if ok == 0 {
        None
    } else {
        Some((pt.x, pt.y))
    }
}

pub fn get_window_ex_style(hwnd: isize) -> u32 {
    if hwnd == 0 {
        return 0;
    }
    unsafe { GetWindowLongPtrW(isize_to_hwnd(hwnd), GWL_EXSTYLE) as u32 }
}

pub fn get_window_style(hwnd: isize) -> u32 {
    if hwnd == 0 {
        return 0;
    }
    unsafe { GetWindowLongPtrW(isize_to_hwnd(hwnd), GWL_STYLE) as u32 }
}

pub fn get_owner_hwnd(hwnd: isize) -> isize {
    if hwnd == 0 {
        return 0;
    }
    unsafe { hwnd_to_isize(GetWindow(isize_to_hwnd(hwnd), GW_OWNER)) }
}

pub fn get_dpi_for_window(hwnd: isize) -> u32 {
    if hwnd == 0 {
        return BASE_DPI;
    }
    let dpi = unsafe { GetDpiForWindow(isize_to_hwnd(hwnd)) };
    if dpi == 0 {
        BASE_DPI
    } else {
        dpi
    }
}

pub fn normalize_to_96_dpi(px: i32, dpi: u32) -> i32 {
    let effective_dpi = if dpi == 0 { BASE_DPI } else { dpi } as i64;
    ((px as i64 * BASE_DPI as i64) / effective_dpi) as i32
}

pub fn get_virtual_screen() -> WinRect {
    unsafe {
        let left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);
        WinRect {
            left,
            top,
            right: left + width,
            bottom: top + height,
        }
    }
}

pub fn enum_top_level_windows() -> Vec<isize> {
    unsafe extern "system" fn callback(hwnd: HWND, lparam: isize) -> i32 {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let list = &mut *(lparam as *mut Vec<isize>);
            list.push(hwnd_to_isize(hwnd));
        }));
        i32::from(res.is_ok())
    }

    let mut list: Vec<isize> = Vec::with_capacity(256);
    unsafe {
        EnumWindows(Some(callback), (&mut list as *mut Vec<isize>) as isize);
    }
    list
}

pub fn enum_child_windows(parent_hwnd: isize) -> Vec<isize> {
    if parent_hwnd == 0 {
        return Vec::new();
    }

    unsafe extern "system" fn callback(hwnd: HWND, lparam: isize) -> i32 {
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let list = &mut *(lparam as *mut Vec<isize>);
            list.push(hwnd_to_isize(hwnd));
        }));
        i32::from(res.is_ok())
    }

    let mut list: Vec<isize> = Vec::with_capacity(16);
    unsafe {
        EnumChildWindows(
            isize_to_hwnd(parent_hwnd),
            Some(callback),
            (&mut list as *mut Vec<isize>) as isize,
        );
    }
    list
}

pub fn open_with_shell(path: &std::path::Path) -> Result<(), crate::error::AppError> {
    let op = to_wide_null("open");
    let file = to_wide_null(&path.to_string_lossy());
    unsafe {
        let res = ShellExecuteW(
            null_mut(),
            op.as_ptr(),
            file.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
        if (res as isize) > SHELL_EXECUTE_SUCCESS_THRESHOLD {
            Ok(())
        } else {
            Err(crate::error::AppError::Win32(format!(
                "파일 열기 실패: {} (code {})",
                path.display(),
                res as isize
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpi_scaling_and_normalization_work() {
        assert_eq!(scale_for_dpi(100, 96), 100);
        assert_eq!(scale_for_dpi(100, 144), 150);
        assert_eq!(scale_for_dpi(100, 192), 200);
        assert_eq!(scale_for_dpi(100, 0), 100);
        assert_eq!(normalize_to_96_dpi(150, 144), 100);
        assert_eq!(normalize_to_96_dpi(150, 0), 150);
    }
}
