use std::ptr::{null, null_mut};

use popup_blocker::win32::actions::{
    capture_restorable_rect, close_window_async, hide_window_async, move_window_offscreen,
    restore_window, ActionResult,
};
use popup_blocker::win32::{
    get_virtual_screen, get_window_rect, hwnd_to_isize, is_window_valid, is_window_visible,
    isize_to_hwnd, to_wide_null,
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW,
    RegisterClassW, ShowWindow, TranslateMessage, MSG, PM_REMOVE, SW_SHOWNOACTIVATE, WM_CLOSE,
    WNDCLASSW, WS_OVERLAPPEDWINDOW,
};

unsafe extern "system" fn dummy_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_CLOSE {
        DestroyWindow(hwnd);
        return 0;
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

fn pump_messages() {
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        for _ in 0..50 {
            if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) == 0 {
                break;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[test]
fn real_win32_window_hide_move_restore_and_close() {
    unsafe {
        let hinst = GetModuleHandleW(null());
        let cls = to_wide_null("PopupBlockerDummyTestWindowClass");
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(dummy_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
        };
        RegisterClassW(&wc);

        let title = to_wide_null("DummyPopupTest");
        let raw_hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW,
            120,
            120,
            320,
            240,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        assert!(!raw_hwnd.is_null(), "failed to create dummy Win32 window");
        ShowWindow(raw_hwnd, SW_SHOWNOACTIVATE);
        pump_messages();

        let hwnd = hwnd_to_isize(raw_hwnd);
        assert!(is_window_valid(hwnd));
        assert!(is_window_visible(hwnd));

        let orig_rect = capture_restorable_rect(hwnd);
        assert!(orig_rect.is_some());

        // 1. Hide -> invisible
        assert_eq!(hide_window_async(hwnd), ActionResult::Executed);
        pump_messages();
        assert!(!is_window_visible(hwnd));

        // 2. Restore -> visible again
        assert_eq!(restore_window(hwnd, orig_rect), ActionResult::Executed);
        pump_messages();
        assert!(is_window_visible(hwnd));

        // 3. MoveOffscreen -> outside virtual screen, then restore back inside
        let vs = get_virtual_screen();
        assert_eq!(move_window_offscreen(hwnd), ActionResult::Executed);
        pump_messages();
        let moved_rect = get_window_rect(hwnd).unwrap();
        assert!(moved_rect.left > vs.right);

        assert_eq!(restore_window(hwnd, orig_rect), ActionResult::Executed);
        pump_messages();
        let restored_rect = get_window_rect(hwnd).unwrap();
        assert!(restored_rect.left < vs.right);

        // 4. Close -> WM_CLOSE destroys window
        assert_eq!(close_window_async(hwnd), ActionResult::Executed);
        pump_messages();
        assert!(!is_window_valid(hwnd));

        // Cleanup safety if still alive
        if is_window_valid(hwnd) {
            DestroyWindow(isize_to_hwnd(hwnd));
        }
    }
}
