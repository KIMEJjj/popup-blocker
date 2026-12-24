use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{GetLastError, ERROR_ACCESS_DENIED};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    PostMessageW, SetWindowPos, ShowWindowAsync, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SW_HIDE, SW_SHOWNOACTIVATE, WM_CLOSE,
};

use crate::engine::rule::RuleAction;

use super::{
    get_virtual_screen, get_window_rect, is_window_iconic, is_window_zoomed, isize_to_hwnd, WinRect,
};

pub const OFFSCREEN_MARGIN_PX: i32 = 5000;
pub const MINIMIZED_COORD_THRESHOLD: i32 = -30000;
pub const RESTORE_SCREEN_MARGIN_PX: i32 = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActionResult {
    Executed,
    AccessDenied,
    Failed(u32),
}

/// DIP abstraction for window mutation side-effects so orchestration logic can be unit-tested.
pub trait ActionExecutor {
    fn execute_rule_action(&self, hwnd: isize, action: RuleAction) -> ActionResult;
    fn restore(&self, hwnd: isize, original_rect: Option<WinRect>) -> ActionResult;
    fn hide_and_zero_child(&self, hwnd: isize) -> ActionResult;
    fn resize_child_view(&self, hwnd: isize, width: i32, height: i32) -> ActionResult;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Win32ActionExecutor;

impl ActionExecutor for Win32ActionExecutor {
    fn execute_rule_action(&self, hwnd: isize, action: RuleAction) -> ActionResult {
        match action {
            RuleAction::Allow => ActionResult::Executed,
            RuleAction::Hide => hide_window_async(hwnd),
            RuleAction::Close => close_window_async(hwnd),
            RuleAction::MoveOffscreen => move_window_offscreen(hwnd),
        }
    }

    fn restore(&self, hwnd: isize, original_rect: Option<WinRect>) -> ActionResult {
        restore_window(hwnd, original_rect)
    }

    fn hide_and_zero_child(&self, hwnd: isize) -> ActionResult {
        hide_and_zero_child(hwnd)
    }

    fn resize_child_view(&self, hwnd: isize, width: i32, height: i32) -> ActionResult {
        resize_child_view(hwnd, width, height)
    }
}

fn classify_win32_result(ok: i32) -> ActionResult {
    if ok != 0 {
        ActionResult::Executed
    } else {
        let err = unsafe { GetLastError() };
        if err == ERROR_ACCESS_DENIED {
            ActionResult::AccessDenied
        } else {
            ActionResult::Failed(err)
        }
    }
}

/// Async hide to avoid blocking our UI/hook thread on hung target windows.
pub fn hide_window_async(hwnd: isize) -> ActionResult {
    let ok = unsafe { ShowWindowAsync(isize_to_hwnd(hwnd), SW_HIDE) };
    classify_win32_result(ok)
}

pub fn show_window_async(hwnd: isize) -> ActionResult {
    let ok = unsafe { ShowWindowAsync(isize_to_hwnd(hwnd), SW_SHOWNOACTIVATE) };
    classify_win32_result(ok)
}

pub fn close_window_async(hwnd: isize) -> ActionResult {
    let ok = unsafe { PostMessageW(isize_to_hwnd(hwnd), WM_CLOSE, 0, 0) };
    classify_win32_result(ok)
}

/// Moves window outside the virtual screen without using Windows' reserved `-32000` coordinate
/// and without mutating `WS_EX_LAYERED`.
pub fn move_window_offscreen(hwnd: isize) -> ActionResult {
    let vs = get_virtual_screen();
    let target_x = vs.right + OFFSCREEN_MARGIN_PX;
    let target_y = vs.top;
    let ok = unsafe {
        SetWindowPos(
            isize_to_hwnd(hwnd),
            null_mut(),
            target_x,
            target_y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        )
    };
    classify_win32_result(ok)
}

/// Returns a safe restorable rect (skips saving bogus minimized `-32000` coords).
pub fn capture_restorable_rect(hwnd: isize) -> Option<WinRect> {
    if is_window_iconic(hwnd) || is_window_zoomed(hwnd) {
        return None;
    }
    let rect = get_window_rect(hwnd)?;
    if rect.left <= MINIMIZED_COORD_THRESHOLD || rect.top <= MINIMIZED_COORD_THRESHOLD {
        return None;
    }
    Some(rect)
}

/// Clamps restored coordinates into the current virtual screen and restores position + visibility.
pub fn restore_window(hwnd: isize, original_rect: Option<WinRect>) -> ActionResult {
    if let Some(rect) = original_rect {
        let vs = get_virtual_screen();
        let x = rect
            .left
            .clamp(vs.left, (vs.right - RESTORE_SCREEN_MARGIN_PX).max(vs.left));
        let y = rect
            .top
            .clamp(vs.top, (vs.bottom - RESTORE_SCREEN_MARGIN_PX).max(vs.top));
        let _ = unsafe {
            SetWindowPos(
                isize_to_hwnd(hwnd),
                null_mut(),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
            )
        };
    }
    show_window_async(hwnd)
}

/// Collapses a child banner window to 0x0 and hides it asynchronously.
pub fn hide_and_zero_child(hwnd: isize) -> ActionResult {
    let _ = hide_window_async(hwnd);
    let ok = unsafe {
        SetWindowPos(
            isize_to_hwnd(hwnd),
            null_mut(),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        )
    };
    classify_win32_result(ok)
}

/// Resizes a child view in parent-client coordinates with `SWP_NOMOVE | SWP_ASYNCWINDOWPOS`.
pub fn resize_child_view(hwnd: isize, width: i32, height: i32) -> ActionResult {
    let ok = unsafe {
        SetWindowPos(
            isize_to_hwnd(hwnd),
            null_mut(),
            0,
            0,
            width,
            height,
            SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
        )
    };
    classify_win32_result(ok)
}
