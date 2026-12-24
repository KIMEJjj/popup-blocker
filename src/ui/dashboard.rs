use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    GetDC, GetSysColorBrush, GetTextExtentPoint32W, ReleaseDC, SelectObject, SetBkMode, COLOR_BTNFACE,
    HDC, TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::AdjustWindowRectExForDpi;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, IsIconic, IsWindow, IsWindowVisible, MoveWindow,
    RegisterClassW, SendMessageW, SetForegroundWindow, SetWindowPos, SetWindowTextW, ShowWindow,
    BM_SETCHECK, BN_CLICKED, BS_CHECKBOX, BS_PUSHBUTTON, HICON, ICON_BIG, ICON_SMALL, IDCANCEL,
    LBS_NOINTEGRALHEIGHT, LB_ADDSTRING, LB_RESETCONTENT, LB_SETHORIZONTALEXTENT, SWP_NOACTIVATE,
    SWP_NOZORDER, SW_HIDE, SW_RESTORE, SW_SHOWNORMAL, WM_CLOSE, WM_COMMAND, WM_CTLCOLORBTN,
    WM_CTLCOLORSTATIC, WM_DPICHANGED, WM_SETFONT, WM_SETICON, WM_SETREDRAW, WNDCLASSW, WS_BORDER,
    WS_CAPTION, WS_CHILD, WS_HSCROLL, WS_MINIMIZEBOX, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    WS_VSCROLL,
};

const BST_UNCHECKED: usize = 0;
const BST_CHECKED: usize = 1;

use crate::app::controller::{AppCommand, UiSnapshot};
use crate::ui::icon::{create_ui_font, OwnedFont};
use crate::win32::{get_dpi_for_window, get_system_dpi, scale_for_dpi, to_wide_null};

pub const DASHBOARD_WINDOW_CLASS: &str = "PopupBlockerDashboardWindowClass";

const CLIENT_BASE_W: i32 = 520;
const CLIENT_BASE_H: i32 = 430;

// Child control IDs
const ID_STATUS_LABEL: i32 = 2001;
const ID_BTN_PAUSE: i32 = 2002;
const ID_CHK_KAKAO_AD: i32 = 2010;
const ID_CHK_KAKAO_BANNER: i32 = 2011;
const ID_CHK_KAKAO_TOAST: i32 = 2012;
const ID_CHK_STARTUP: i32 = 2020;
const ID_CHK_DRY_RUN: i32 = 2021;
const ID_LIST_LOGS: i32 = 2030;
const ID_BTN_RESTORE_LATEST: i32 = 2040;
const ID_BTN_RESTORE_ALL: i32 = 2041;
const ID_BTN_OPEN_CONFIG: i32 = 2042;
const ID_BTN_DUMP: i32 = 2043;
const ID_BTN_EXIT: i32 = 2044;

type CommandCallback = fn(AppCommand);

struct DashboardControls {
    hwnd: HWND,
    dpi: u32,
    font: OwnedFont,
    last_log_revision: u64,
    status_label: HWND,
    btn_pause: HWND,
    lbl_kakao_group: HWND,
    chk_kakao_ad: HWND,
    chk_kakao_banner: HWND,
    chk_kakao_toast: HWND,
    lbl_general_group: HWND,
    chk_startup: HWND,
    chk_dry_run: HWND,
    lbl_log_group: HWND,
    list_logs: HWND,
    btn_restore_latest: HWND,
    btn_restore_all: HWND,
    btn_open_config: HWND,
    btn_dump: HWND,
    btn_exit: HWND,
    on_command: Option<CommandCallback>,
}

impl DashboardControls {
    fn all_children(&self) -> [HWND; 15] {
        [
            self.status_label,
            self.btn_pause,
            self.lbl_kakao_group,
            self.chk_kakao_ad,
            self.chk_kakao_banner,
            self.chk_kakao_toast,
            self.lbl_general_group,
            self.chk_startup,
            self.chk_dry_run,
            self.lbl_log_group,
            self.list_logs,
            self.btn_restore_latest,
            self.btn_restore_all,
            self.btn_open_config,
            self.btn_dump,
        ]
    }

    fn apply_font_to_all(&self) {
        let hfont = self.font.0 as WPARAM;
        unsafe {
            for ch in self.all_children() {
                SendMessageW(ch, WM_SETFONT, hfont, 1);
            }
            SendMessageW(self.btn_exit, WM_SETFONT, hfont, 1);
        }
    }

    fn layout(&self) {
        let d = self.dpi;
        let s = |px: i32| scale_for_dpi(px, d);
        unsafe {
            // Row 1: Status + Pause button
            MoveWindow(self.status_label, s(14), s(16), s(385), s(24), 1);
            MoveWindow(self.btn_pause, s(406), s(12), s(100), s(28), 1);

            // Row 2: KakaoTalk presets
            MoveWindow(self.lbl_kakao_group, s(14), s(50), s(492), s(20), 1);
            MoveWindow(self.chk_kakao_ad, s(22), s(74), s(240), s(22), 1);
            MoveWindow(self.chk_kakao_banner, s(270), s(74), s(236), s(22), 1);
            MoveWindow(self.chk_kakao_toast, s(22), s(100), s(260), s(22), 1);

            // Row 3: General options
            MoveWindow(self.lbl_general_group, s(14), s(134), s(492), s(20), 1);
            MoveWindow(self.chk_startup, s(22), s(158), s(240), s(22), 1);
            MoveWindow(self.chk_dry_run, s(270), s(158), s(236), s(22), 1);

            // Row 4: Recent block logs
            MoveWindow(self.lbl_log_group, s(14), s(192), s(492), s(20), 1);
            MoveWindow(self.list_logs, s(14), s(216), s(492), s(162), 1);

            // Row 5: Action buttons
            MoveWindow(self.btn_restore_latest, s(14), s(388), s(122), s(28), 1);
            MoveWindow(self.btn_restore_all, s(142), s(388), s(88), s(28), 1);
            MoveWindow(self.btn_open_config, s(236), s(388), s(86), s(28), 1);
            MoveWindow(self.btn_dump, s(328), s(388), s(84), s(28), 1);
            MoveWindow(self.btn_exit, s(418), s(388), s(88), s(28), 1);
        }
    }
}

thread_local! {
    static DASHBOARD: RefCell<Option<DashboardControls>> = const { RefCell::new(None) };
    static SYNCING_UI: Cell<bool> = const { Cell::new(false) };
}

pub fn create_dashboard_window(
    small_icon: HICON,
    large_icon: HICON,
    on_command: Option<CommandCallback>,
) -> Result<HWND, String> {
    unsafe {
        let hinst = GetModuleHandleW(null());
        let cls = to_wide_null(DASHBOARD_WINDOW_CLASS);
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(dashboard_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: large_icon,
            hCursor: null_mut(),
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
        };
        RegisterClassW(&wc);

        let initial_dpi = get_system_dpi();
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: scale_for_dpi(CLIENT_BASE_W, initial_dpi),
            bottom: scale_for_dpi(CLIENT_BASE_H, initial_dpi),
        };
        AdjustWindowRectExForDpi(&mut rect, style, 0, 0, initial_dpi);

        let title = to_wide_null("PopupBlocker — 범용 팝업 차단기");
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            style,
            scale_for_dpi(160, initial_dpi),
            scale_for_dpi(120, initial_dpi),
            rect.right - rect.left,
            rect.bottom - rect.top,
            null_mut(),
            null_mut(),
            hinst,
            null(),
        );
        if hwnd.is_null() {
            return Err("대시보드 창 생성 실패".to_string());
        }

        if !small_icon.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small_icon as isize);
        }
        if !large_icon.is_null() {
            SendMessageW(hwnd, WM_SETICON, ICON_BIG as usize, large_icon as isize);
        }

        let actual_dpi = get_dpi_for_window(hwnd as isize);
        let font = create_ui_font(actual_dpi);

        let status_label = create_static(hwnd, hinst, ID_STATUS_LABEL, "상태: 실행 중");
        let btn_pause = create_button(hwnd, hinst, ID_BTN_PAUSE, "일시중지");

        let lbl_kakao_group = create_static(hwnd, hinst, 0, "■ 카카오톡 차단 설정");
        let chk_kakao_ad = create_checkbox(hwnd, hinst, ID_CHK_KAKAO_AD, "독립 광고 팝업 차단");
        let chk_kakao_banner =
            create_checkbox(hwnd, hinst, ID_CHK_KAKAO_BANNER, "하단 배너 광고 제거");
        let chk_kakao_toast =
            create_checkbox(hwnd, hinst, ID_CHK_KAKAO_TOAST, "메시지 알림 팝업 차단");

        let lbl_general_group = create_static(hwnd, hinst, 0, "■ 일반 설정");
        let chk_startup = create_checkbox(hwnd, hinst, ID_CHK_STARTUP, "윈도우 시작 시 자동 실행");
        let chk_dry_run = create_checkbox(hwnd, hinst, ID_CHK_DRY_RUN, "테스트 모드 (Dry-Run)");

        let lbl_log_group = create_static(hwnd, hinst, 0, "■ 최근 차단 로그");
        let list_logs = create_listbox(hwnd, hinst, ID_LIST_LOGS);

        let btn_restore_latest = create_button(hwnd, hinst, ID_BTN_RESTORE_LATEST, "방금 숨긴 창 복구");
        let btn_restore_all = create_button(hwnd, hinst, ID_BTN_RESTORE_ALL, "모두 복구");
        let btn_open_config = create_button(hwnd, hinst, ID_BTN_OPEN_CONFIG, "설정 파일");
        let btn_dump = create_button(hwnd, hinst, ID_BTN_DUMP, "창 덤프");
        let btn_exit = create_button(hwnd, hinst, ID_BTN_EXIT, "완전 종료");

        let controls = DashboardControls {
            hwnd,
            dpi: actual_dpi,
            font,
            last_log_revision: u64::MAX,
            status_label,
            btn_pause,
            lbl_kakao_group,
            chk_kakao_ad,
            chk_kakao_banner,
            chk_kakao_toast,
            lbl_general_group,
            chk_startup,
            chk_dry_run,
            lbl_log_group,
            list_logs,
            btn_restore_latest,
            btn_restore_all,
            btn_open_config,
            btn_dump,
            btn_exit,
            on_command,
        };
        controls.apply_font_to_all();
        controls.layout();

        DASHBOARD.with(|cell| {
            *cell.borrow_mut() = Some(controls);
        });

        Ok(hwnd)
    }
}

pub fn dashboard_hwnd() -> HWND {
    DASHBOARD.with(|cell| {
        cell.borrow()
            .as_ref()
            .map(|c| c.hwnd)
            .unwrap_or(null_mut())
    })
}

pub fn show_and_focus() {
    let hwnd = dashboard_hwnd();
    if hwnd.is_null() {
        return;
    }
    unsafe {
        if IsWindow(hwnd) == 0 {
            return;
        }
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        } else {
            ShowWindow(hwnd, SW_SHOWNORMAL);
        }
        SetForegroundWindow(hwnd);
    }
}

pub fn is_dashboard_visible() -> bool {
    let hwnd = dashboard_hwnd();
    if hwnd.is_null() {
        return false;
    }
    unsafe { IsWindowVisible(hwnd) != 0 }
}

/// Synchronizes dashboard controls from `UiSnapshot` outside any `AppController` borrow.
/// Skips work when the dashboard is hidden unless `force` is true.
pub fn sync_dashboard(snapshot: &UiSnapshot, log_lines: Option<&[String]>, force: bool) {
    if !force && !is_dashboard_visible() {
        return;
    }

    // Extract handles and check if log list needs refresh without holding RefMut across SendMessageW.
    let extracted = DASHBOARD.with(|cell| {
        let borrow = cell.try_borrow().ok()?;
        let c = borrow.as_ref()?;
        let needs_log_update = c.last_log_revision != snapshot.log_revision;
        Some((
            c.status_label,
            c.btn_pause,
            c.chk_kakao_ad,
            c.chk_kakao_banner,
            c.chk_kakao_toast,
            c.chk_startup,
            c.chk_dry_run,
            c.list_logs,
            c.font.0,
            needs_log_update,
        ))
    });

    let Some((
        status_label,
        btn_pause,
        chk_kakao_ad,
        chk_kakao_banner,
        chk_kakao_toast,
        chk_startup,
        chk_dry_run,
        list_logs,
        hfont,
        needs_log_update,
    )) = extracted
    else {
        return;
    };

    SYNCING_UI.with(|flag| flag.set(true));

    let state_text = if snapshot.is_paused {
        "일시중지"
    } else if snapshot.dry_run {
        "테스트(Dry-Run)"
    } else {
        "실행 중"
    };
    let status = format!(
        "상태: {}  |  차단: {}건  |  복구 가능: {}건",
        state_text, snapshot.total_blocked, snapshot.restorable_count
    );
    let pause_btn_text = if snapshot.is_paused {
        "차단 재개"
    } else {
        "일시중지"
    };

    unsafe {
        let w_status = to_wide_null(&status);
        SetWindowTextW(status_label, w_status.as_ptr());

        let w_pause = to_wide_null(pause_btn_text);
        SetWindowTextW(btn_pause, w_pause.as_ptr());

        set_check(chk_kakao_ad, snapshot.kakao.block_ad_popup);
        set_check(chk_kakao_banner, snapshot.kakao.collapse_bottom_banner);
        set_check(chk_kakao_toast, snapshot.kakao.block_message_toast);
        set_check(chk_startup, snapshot.run_at_startup);
        set_check(chk_dry_run, snapshot.dry_run);
    }

    if needs_log_update {
        if let Some(lines) = log_lines {
            update_log_listbox(list_logs, hfont, lines);
            DASHBOARD.with(|cell| {
                if let Ok(mut b) = cell.try_borrow_mut() {
                    if let Some(c) = b.as_mut() {
                        c.last_log_revision = snapshot.log_revision;
                    }
                }
            });
        }
    }

    SYNCING_UI.with(|flag| flag.set(false));
}

pub fn destroy_and_release_dashboard() {
    let hwnd = dashboard_hwnd();
    if !hwnd.is_null() {
        unsafe {
            if IsWindow(hwnd) != 0 {
                windows_sys::Win32::UI::WindowsAndMessaging::DestroyWindow(hwnd);
            }
        }
    }
    // Drops `OwnedFont` AFTER `DestroyWindow`.
    DASHBOARD.with(|cell| {
        let _ = cell.borrow_mut().take();
    });
}

fn update_log_listbox(listbox: HWND, hfont: *mut core::ffi::c_void, lines: &[String]) {
    unsafe {
        SendMessageW(listbox, WM_SETREDRAW, 0, 0);
        SendMessageW(listbox, LB_RESETCONTENT, 0, 0);

        let hdc = GetDC(listbox);
        let old_font = if !hdc.is_null() && !hfont.is_null() {
            SelectObject(hdc, hfont)
        } else {
            null_mut()
        };

        let mut max_width: i32 = 0;
        if lines.is_empty() {
            let empty = to_wide_null("(기록된 차단 로그가 없습니다)");
            SendMessageW(listbox, LB_ADDSTRING, 0, empty.as_ptr() as isize);
        } else {
            for line in lines {
                let wide = to_wide_null(line);
                SendMessageW(listbox, LB_ADDSTRING, 0, wide.as_ptr() as isize);
                if !hdc.is_null() {
                    let mut sz = windows_sys::Win32::Foundation::SIZE { cx: 0, cy: 0 };
                    let char_len = (wide.len().saturating_sub(1)) as i32;
                    if GetTextExtentPoint32W(hdc, wide.as_ptr(), char_len, &mut sz) != 0 {
                        max_width = max_width.max(sz.cx + 16);
                    }
                }
            }
        }

        if !hdc.is_null() {
            if !old_font.is_null() {
                SelectObject(hdc, old_font);
            }
            ReleaseDC(listbox, hdc);
        }

        SendMessageW(listbox, LB_SETHORIZONTALEXTENT, max_width as usize, 0);
        SendMessageW(listbox, WM_SETREDRAW, 1, 0);
    }
}

unsafe fn set_check(hwnd: HWND, checked: bool) {
    let state = if checked { BST_CHECKED } else { BST_UNCHECKED };
    SendMessageW(hwnd, BM_SETCHECK, state, 0);
}

unsafe fn create_static(parent: HWND, hinst: *mut core::ffi::c_void, id: i32, text: &str) -> HWND {
    let cls = to_wide_null("STATIC");
    let w = to_wide_null(text);
    CreateWindowExW(
        0,
        cls.as_ptr(),
        w.as_ptr(),
        WS_CHILD | WS_VISIBLE,
        0,
        0,
        10,
        10,
        parent,
        id as isize as *mut core::ffi::c_void,
        hinst,
        null(),
    )
}

unsafe fn create_button(parent: HWND, hinst: *mut core::ffi::c_void, id: i32, text: &str) -> HWND {
    let cls = to_wide_null("BUTTON");
    let w = to_wide_null(text);
    CreateWindowExW(
        0,
        cls.as_ptr(),
        w.as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
        0,
        0,
        10,
        10,
        parent,
        id as isize as *mut core::ffi::c_void,
        hinst,
        null(),
    )
}

/// Uses manual `BS_CHECKBOX` (not `BS_AUTOCHECKBOX`) so `AppController` remains SSOT.
unsafe fn create_checkbox(parent: HWND, hinst: *mut core::ffi::c_void, id: i32, text: &str) -> HWND {
    let cls = to_wide_null("BUTTON");
    let w = to_wide_null(text);
    CreateWindowExW(
        0,
        cls.as_ptr(),
        w.as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_CHECKBOX as u32,
        0,
        0,
        10,
        10,
        parent,
        id as isize as *mut core::ffi::c_void,
        hinst,
        null(),
    )
}

unsafe fn create_listbox(parent: HWND, hinst: *mut core::ffi::c_void, id: i32) -> HWND {
    let cls = to_wide_null("LISTBOX");
    let empty = to_wide_null("");
    CreateWindowExW(
        0,
        cls.as_ptr(),
        empty.as_ptr(),
        WS_CHILD
            | WS_VISIBLE
            | WS_TABSTOP
            | WS_BORDER
            | WS_VSCROLL
            | WS_HSCROLL
            | LBS_NOINTEGRALHEIGHT as u32,
        0,
        0,
        10,
        10,
        parent,
        id as isize as *mut core::ffi::c_void,
        hinst,
        null(),
    )
}

unsafe extern "system" fn dashboard_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match msg {
        WM_CTLCOLORSTATIC | WM_CTLCOLORBTN => {
            let hdc = wparam as HDC;
            SetBkMode(hdc, TRANSPARENT as i32);
            GetSysColorBrush(COLOR_BTNFACE) as LRESULT
        }
        WM_DPICHANGED => {
            let new_dpi = (wparam & 0xFFFF) as u32;
            let suggested = lparam as *const RECT;
            if !suggested.is_null() {
                let r = *suggested;
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            let new_font = create_ui_font(new_dpi);
            DASHBOARD.with(|cell| {
                if let Ok(mut b) = cell.try_borrow_mut() {
                    if let Some(c) = b.as_mut() {
                        c.dpi = new_dpi;
                        c.font = new_font;
                        c.apply_font_to_all();
                        c.layout();
                    }
                }
            });
            0
        }
        WM_COMMAND => {
            if SYNCING_UI.with(|f| f.get()) {
                return 0;
            }
            let id = (wparam & 0xFFFF) as i32;
            let code = ((wparam >> 16) & 0xFFFF) as u32;

            // Esc via IsDialogMessageW arrives as IDCANCEL.
            if id == IDCANCEL {
                ShowWindow(hwnd, SW_HIDE);
                return 0;
            }

            if code != BN_CLICKED {
                return DefWindowProcW(hwnd, msg, wparam, lparam);
            }

            let cmd = match id {
                ID_BTN_PAUSE => Some(AppCommand::TogglePause),
                ID_CHK_KAKAO_AD => Some(AppCommand::ToggleKakaoAdPopup),
                ID_CHK_KAKAO_BANNER => Some(AppCommand::ToggleKakaoBottomBanner),
                ID_CHK_KAKAO_TOAST => Some(AppCommand::ToggleKakaoMessageToast),
                ID_CHK_STARTUP => Some(AppCommand::ToggleStartup),
                ID_CHK_DRY_RUN => Some(AppCommand::ToggleDryRun),
                ID_BTN_RESTORE_LATEST => Some(AppCommand::RestoreLatest),
                ID_BTN_RESTORE_ALL => Some(AppCommand::RestoreAll),
                ID_BTN_OPEN_CONFIG => Some(AppCommand::OpenConfig),
                ID_BTN_DUMP => Some(AppCommand::DumpWindows),
                ID_BTN_EXIT => Some(AppCommand::Exit),
                _ => None,
            };

            if let Some(cmd) = cmd {
                let cb = DASHBOARD.with(|cell| {
                    cell.try_borrow()
                        .ok()
                        .and_then(|b| b.as_ref().and_then(|c| c.on_command))
                });
                if let Some(callback) = cb {
                    callback(cmd);
                }
            }
            0
        }
        // Close button hides to tray instead of exiting the app.
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }));

    res.unwrap_or_else(|_| DefWindowProcW(hwnd, msg, wparam, lparam))
}
