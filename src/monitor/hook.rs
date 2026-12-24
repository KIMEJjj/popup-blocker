use std::ptr::null_mut;

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, HWINEVENTHOOK};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, EVENT_SYSTEM_MOVESIZEEND, OBJID_WINDOW,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

use crate::win32::{hwnd_to_isize, WinEventHook};

use super::{evaluate_and_act_on_top_level, handle_movesize_end};

const CHILDID_SELF: i32 = 0;

/// Installs individual `SetWinEventHook` hooks (`EVENT_OBJECT_SHOW`, `EVENT_OBJECT_CREATE`, `EVENT_SYSTEM_MOVESIZEEND`).
/// Avoids global `EVENT_OBJECT_NAMECHANGE` to prevent event floods.
pub fn install_win_event_hooks(skip_own_process: bool) -> Vec<WinEventHook> {
    let flags = if skip_own_process {
        WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS
    } else {
        WINEVENT_OUTOFCONTEXT
    };

    let events = [
        EVENT_OBJECT_SHOW,
        EVENT_OBJECT_CREATE,
        EVENT_SYSTEM_MOVESIZEEND,
    ];
    let mut hooks = Vec::with_capacity(events.len());
    for ev in events {
        let h = unsafe { SetWinEventHook(ev, ev, null_mut(), Some(win_event_proc), 0, 0, flags) };
        if !h.is_null() {
            hooks.push(WinEventHook(h));
        }
    }
    hooks
}

unsafe extern "system" fn win_event_proc(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _event_thread: u32,
    _event_time: u32,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if id_object != OBJID_WINDOW || id_child != CHILDID_SELF || hwnd.is_null() {
            return;
        }
        let hwnd_val = hwnd_to_isize(hwnd);
        if event == EVENT_SYSTEM_MOVESIZEEND {
            handle_movesize_end(hwnd_val);
        } else {
            evaluate_and_act_on_top_level(hwnd_val);
        }
    }));
}
