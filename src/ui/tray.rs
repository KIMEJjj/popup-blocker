use std::cell::Cell;
use std::fs;
use std::mem::size_of;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIIF_WARNING, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, IsDialogMessageW, IsWindowVisible, KillTimer,
    LoadIconW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    SetForegroundWindow, SetTimer, TrackPopupMenuEx, TranslateMessage, HICON, IDI_APPLICATION,
    MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, TPM_BOTTOMALIGN,
    TPM_LEFTALIGN, TPM_RETURNCMD, WM_APP, WM_DESTROY, WM_ENDSESSION, WM_LBUTTONUP, WM_NULL,
    WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_OVERLAPPED,
};

use crate::app::controller::{
    execute_restore_effects, AppCommand, AppController, CommandEffect, UiSnapshot,
};
use crate::config::{
    ConfigStore, FileConfigStore, LoadOutcome, RegistryStartupRegistrar, StartupRegistrar,
};
use crate::monitor::diagnostic::dump_windows_report;
use crate::monitor::hook::install_win_event_hooks;
use crate::monitor::{
    clear_thread_controller, init_thread_controller, run_periodic_sweep, with_controller,
};
use crate::tracker::LiveWindowVerifier;
use crate::ui::dashboard;
use crate::ui::icon::{create_small_and_large_icons, OwnedIcon};
use crate::win32::actions::Win32ActionExecutor;
use crate::win32::{get_system_dpi, open_with_shell, to_wide_null};

pub const TRAY_WINDOW_CLASS: &str = "PopupBlockerTrayWindowClass";
pub const WM_APP_SHOW_GUI: u32 = WM_APP + 2;

const WM_TRAY_ICON: u32 = WM_APP + 1;
const TRAY_ICON_ID: u32 = 1;
const SWEEP_TIMER_ID: usize = 1;
const SWEEP_INTERVAL_MS: u32 = 1500;

// Menu command IDs
const CMD_SHOW_DASHBOARD: u32 = 1000;
const CMD_RESUME: u32 = 1001;
const CMD_PAUSE_10M: u32 = 1002;
const CMD_PAUSE_FOREVER: u32 = 1003;
const CMD_RESTORE_LATEST: u32 = 1010;
const CMD_RESTORE_ALL: u32 = 1011;
const CMD_KAKAO_AD: u32 = 1020;
const CMD_KAKAO_BANNER: u32 = 1021;
const CMD_KAKAO_TOAST: u32 = 1022;
const CMD_OPEN_CONFIG: u32 = 1030;
const CMD_RELOAD_CONFIG: u32 = 1031;
const CMD_OPEN_LOG: u32 = 1032;
const CMD_DUMP_WINDOWS: u32 = 1033;
const CMD_TOGGLE_STARTUP: u32 = 1034;
const CMD_TOGGLE_DRY_RUN: u32 = 1035;
const CMD_EXIT: u32 = 1099;

thread_local! {
    static TASKBAR_CREATED_MSG: Cell<u32> = const { Cell::new(0) };
    static TRAY_HWND: Cell<HWND> = const { Cell::new(null_mut()) };
    static TRAY_ICON_HANDLE: Cell<HICON> = const { Cell::new(null_mut()) };
    static LAST_TOOLTIP_KEY: Cell<(bool, bool, u64, usize)> = const { Cell::new((false, false, u64::MAX, usize::MAX)) };
}

pub fn run_tray_app(start_minimized: bool) -> Result<(), String> {
    let store = FileConfigStore::default();
    let (config, startup_warning) = match store.load_or_create() {
        LoadOutcome::Loaded(c) | LoadOutcome::CreatedDefault(c) => (c, None),
        LoadOutcome::Corrupted { fallback, error } => (fallback, Some(error)),
    };

    let registrar = RegistryStartupRegistrar;
    registrar.sync_if_enabled(config.run_at_startup);

    let mut controller = AppController::new(config, Box::new(store), Box::new(registrar))
        .map_err(|e| e.to_string())?;
    controller.active_hooks = install_win_event_hooks(true);
    init_thread_controller(controller);

    // Keep OwnedIcons alive until AFTER NIM_DELETE and DestroyWindow at function end.
    let dpi = get_system_dpi();
    let (small_icon_guard, large_icon_guard): (Option<OwnedIcon>, Option<OwnedIcon>) =
        create_small_and_large_icons(dpi);
    let fallback_icon = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) };
    let small_hicon = small_icon_guard
        .as_ref()
        .map(|i| i.0)
        .unwrap_or(fallback_icon);
    let large_hicon = large_icon_guard
        .as_ref()
        .map(|i| i.0)
        .unwrap_or(fallback_icon);

    TRAY_ICON_HANDLE.with(|c| c.set(small_hicon));

    let tray_hwnd = create_hidden_tray_window(small_hicon)?;
    TRAY_HWND.with(|c| c.set(tray_hwnd));

    let _dash_hwnd = dashboard::create_dashboard_window(
        small_hicon,
        large_hicon,
        Some(dispatch_command_from_ui),
    )?;

    add_tray_icon(tray_hwnd, small_hicon);
    sync_all_ui(tray_hwnd, true);

    if !start_minimized {
        dashboard::show_and_focus();
        sync_all_ui(tray_hwnd, true);
    }

    if let Some(warn) = startup_warning {
        show_balloon(tray_hwnd, "설정 파일 오류 (기본값 사용)", &warn, true);
    }

    run_periodic_sweep();
    sync_all_ui(tray_hwnd, false);

    unsafe {
        SetTimer(tray_hwnd, SWEEP_TIMER_ID, SWEEP_INTERVAL_MS, None);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            let dash = dashboard::dashboard_hwnd();
            if !dash.is_null() && IsWindowVisible(dash) != 0 && IsDialogMessageW(dash, &msg) != 0 {
                continue;
            }
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }

    // Explicit shutdown ordering: destroy windows & tray icon BEFORE OwnedIcon/OwnedFont drop.
    cleanup_and_shutdown(tray_hwnd);
    drop(small_icon_guard);
    drop(large_icon_guard);
    Ok(())
}

fn dispatch_command_from_ui(cmd: AppCommand) {
    let tray_hwnd = TRAY_HWND.with(|c| c.get());
    if tray_hwnd.is_null() {
        return;
    }

    // 1. Pure state transition inside short RefCell borrow.
    let effects = with_controller(|c| c.dispatch(cmd, &LiveWindowVerifier)).unwrap_or_default();

    // 2. Execute all Win32/file/UI effects OUTSIDE RefCell borrow.
    let _ = execute_restore_effects(&effects, &Win32ActionExecutor);

    let mut need_sync = false;
    for effect in effects {
        match effect {
            CommandEffect::ShowDashboard => {
                dashboard::show_and_focus();
                need_sync = true;
            }
            CommandEffect::SyncUi => {
                need_sync = true;
            }
            CommandEffect::NotifyBalloon {
                title,
                body,
                is_warning,
            } => {
                show_balloon(tray_hwnd, &title, &body, is_warning);
            }
            CommandEffect::RestoreWindows(_) => {}
            CommandEffect::OpenFile(path) => {
                if let Err(e) = open_with_shell(&path) {
                    show_balloon(tray_hwnd, "파일 열기 실패", &e.to_string(), true);
                }
            }
            CommandEffect::WriteAndOpenWindowDump(path) => {
                let report = dump_windows_report(None);
                if let Some(parent) = path.parent() {
                    let _ = fs::create_dir_all(parent);
                }
                match fs::write(&path, report) {
                    Ok(()) => {
                        if let Err(e) = open_with_shell(&path) {
                            show_balloon(tray_hwnd, "덤프 파일 열기 실패", &e.to_string(), true);
                        }
                    }
                    Err(e) => {
                        show_balloon(tray_hwnd, "창 덤프 저장 실패", &e.to_string(), true);
                    }
                }
            }
            CommandEffect::Quit => {
                // Separate explicit quit path (does NOT reuse WM_CLOSE).
                dashboard::destroy_and_release_dashboard();
                unsafe {
                    DestroyWindow(tray_hwnd);
                }
                return;
            }
        }
    }

    if need_sync {
        sync_all_ui(tray_hwnd, false);
    }
}

fn sync_all_ui(tray_hwnd: HWND, force_dashboard: bool) {
    let data = with_controller(|c| {
        let snap = c.ui_snapshot();
        let logs = if force_dashboard || dashboard::is_dashboard_visible() {
            Some(c.recent_log_lines())
        } else {
            None
        };
        (snap, logs)
    });

    let Some((snapshot, logs)) = data else {
        return;
    };

    update_tray_tooltip_if_changed(tray_hwnd, &snapshot);
    dashboard::sync_dashboard(&snapshot, logs.as_deref(), force_dashboard);
}

fn create_hidden_tray_window(hicon: HICON) -> Result<HWND, String> {
    unsafe {
        let hinstance = GetModuleHandleW(null());
        let class_name = to_wide_null(TRAY_WINDOW_CLASS);
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(tray_wnd_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinstance,
            hIcon: hicon,
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: class_name.as_ptr(),
        };
        RegisterClassW(&wc);

        let tb_msg_name = to_wide_null("TaskbarCreated");
        let tb_msg = RegisterWindowMessageW(tb_msg_name.as_ptr());
        TASKBAR_CREATED_MSG.with(|c| c.set(tb_msg));

        // Normal hidden top-level window (hWndParent = null), NOT HWND_MESSAGE,
        // so it receives broadcast messages like `TaskbarCreated` and `WM_ENDSESSION`.
        let title = to_wide_null("PopupBlocker");
        let hwnd = CreateWindowExW(
            0,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinstance,
            null(),
        );
        if hwnd.is_null() {
            return Err("트레이 숨김 창 생성 실패".to_string());
        }
        Ok(hwnd)
    }
}

unsafe extern "system" fn tray_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let tb_msg = TASKBAR_CREATED_MSG.with(|c| c.get());
        if tb_msg != 0 && msg == tb_msg {
            let hicon = TRAY_ICON_HANDLE.with(|c| c.get());
            add_tray_icon(hwnd, hicon);
            LAST_TOOLTIP_KEY.with(|k| k.set((false, false, u64::MAX, usize::MAX)));
            sync_all_ui(hwnd, false);
            return 0;
        }

        match msg {
            WM_APP_SHOW_GUI => {
                dashboard::show_and_focus();
                sync_all_ui(hwnd, true);
                0
            }
            WM_TIMER if wparam == SWEEP_TIMER_ID => {
                run_periodic_sweep();
                sync_all_ui(hwnd, false);
                0
            }
            WM_TRAY_ICON => {
                let mouse_msg = (lparam & 0xFFFF) as u32;
                if mouse_msg == WM_LBUTTONUP {
                    dispatch_command_from_ui(AppCommand::ShowDashboard);
                } else if mouse_msg == WM_RBUTTONUP {
                    show_context_menu(hwnd);
                }
                0
            }
            WM_ENDSESSION => {
                if wparam != 0 {
                    cleanup_and_shutdown(hwnd);
                }
                0
            }
            WM_DESTROY => {
                KillTimer(hwnd, SWEEP_TIMER_ID);
                remove_tray_icon(hwnd);
                PostQuitMessage(0);
                0
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }));

    result.unwrap_or_else(|_| DefWindowProcW(hwnd, msg, wparam, lparam))
}

fn show_context_menu(hwnd: HWND) {
    let snapshot = with_controller(|c| c.ui_snapshot());
    let Some(snap) = snapshot else {
        return;
    };

    let selected_cmd = unsafe {
        let root = CreatePopupMenu();
        if root.is_null() {
            return;
        }

        append_item(root, CMD_SHOW_DASHBOARD, "대시보드 열기", false);
        AppendMenuW(root, MF_SEPARATOR, 0, null());

        let pause_menu = CreatePopupMenu();
        if snap.is_paused {
            append_item(pause_menu, CMD_RESUME, "다시 시작 (차단 활성화)", false);
        } else {
            append_item(pause_menu, CMD_PAUSE_10M, "10분 일시중지", false);
            append_item(pause_menu, CMD_PAUSE_FOREVER, "계속 일시중지", false);
        }
        let pause_label = if snap.is_paused {
            "일시중지 중 (재개)"
        } else {
            "일시중지"
        };
        append_submenu(root, pause_menu, pause_label);

        append_item(root, CMD_RESTORE_LATEST, "방금 숨긴 창 되돌리기", false);
        let restore_all_label = format!("숨긴 창 모두 복구 ({}건)", snap.restorable_count);
        append_item(root, CMD_RESTORE_ALL, &restore_all_label, false);

        AppendMenuW(root, MF_SEPARATOR, 0, null());

        let kt_menu = CreatePopupMenu();
        append_item(
            kt_menu,
            CMD_KAKAO_AD,
            "독립 광고 팝업 차단",
            snap.kakao.block_ad_popup,
        );
        append_item(
            kt_menu,
            CMD_KAKAO_BANNER,
            "하단 배너 광고 제거",
            snap.kakao.collapse_bottom_banner,
        );
        append_item(
            kt_menu,
            CMD_KAKAO_TOAST,
            "메시지 알림 팝업 차단",
            snap.kakao.block_message_toast,
        );
        append_submenu(root, kt_menu, "카카오톡 차단");

        let tools_menu = CreatePopupMenu();
        append_item(tools_menu, CMD_OPEN_CONFIG, "설정 파일 열기 (config.json)", false);
        append_item(tools_menu, CMD_RELOAD_CONFIG, "설정 다시 불러오기", false);
        append_item(tools_menu, CMD_OPEN_LOG, "최근 차단 로그 보기", false);
        append_item(tools_menu, CMD_DUMP_WINDOWS, "창 구조 진단 덤프", false);
        AppendMenuW(tools_menu, MF_SEPARATOR, 0, null());
        append_item(
            tools_menu,
            CMD_TOGGLE_STARTUP,
            "윈도우 시작 시 자동 실행",
            snap.run_at_startup,
        );
        append_item(
            tools_menu,
            CMD_TOGGLE_DRY_RUN,
            "테스트 모드 (Dry-Run)",
            snap.dry_run,
        );
        append_submenu(root, tools_menu, "설정 및 도구");

        AppendMenuW(root, MF_SEPARATOR, 0, null());
        append_item(root, CMD_EXIT, "종료", false);

        let mut pt = POINT { x: 0, y: 0 };
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenuEx(
            root,
            TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD,
            pt.x,
            pt.y,
            hwnd,
            null(),
        ) as u32;
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(root);
        cmd
    };

    let app_cmd = match selected_cmd {
        CMD_SHOW_DASHBOARD => Some(AppCommand::ShowDashboard),
        CMD_RESUME => Some(AppCommand::Resume),
        CMD_PAUSE_10M => Some(AppCommand::PauseFor10Minutes),
        CMD_PAUSE_FOREVER => Some(AppCommand::PauseIndefinitely),
        CMD_RESTORE_LATEST => Some(AppCommand::RestoreLatest),
        CMD_RESTORE_ALL => Some(AppCommand::RestoreAll),
        CMD_KAKAO_AD => Some(AppCommand::ToggleKakaoAdPopup),
        CMD_KAKAO_BANNER => Some(AppCommand::ToggleKakaoBottomBanner),
        CMD_KAKAO_TOAST => Some(AppCommand::ToggleKakaoMessageToast),
        CMD_OPEN_CONFIG => Some(AppCommand::OpenConfig),
        CMD_RELOAD_CONFIG => Some(AppCommand::ReloadConfig),
        CMD_OPEN_LOG => Some(AppCommand::OpenLog),
        CMD_DUMP_WINDOWS => Some(AppCommand::DumpWindows),
        CMD_TOGGLE_STARTUP => Some(AppCommand::ToggleStartup),
        CMD_TOGGLE_DRY_RUN => Some(AppCommand::ToggleDryRun),
        CMD_EXIT => Some(AppCommand::Exit),
        _ => None,
    };

    if let Some(cmd) = app_cmd {
        dispatch_command_from_ui(cmd);
    }
}

fn cleanup_and_shutdown(tray_hwnd: HWND) {
    let to_restore = with_controller(|c| c.prepare_exit_restorations(&LiveWindowVerifier))
        .unwrap_or_default();
    if !to_restore.is_empty() {
        let _ = execute_restore_effects(
            &[CommandEffect::RestoreWindows(to_restore)],
            &Win32ActionExecutor,
        );
    }
    dashboard::destroy_and_release_dashboard();
    let _ = clear_thread_controller();
    remove_tray_icon(tray_hwnd);
}

unsafe fn append_item(menu: *mut core::ffi::c_void, id: u32, text: &str, checked: bool) {
    let wide = to_wide_null(text);
    let flags = MF_STRING | if checked { MF_CHECKED } else { MF_UNCHECKED };
    AppendMenuW(menu, flags, id as usize, wide.as_ptr());
}

unsafe fn append_submenu(
    parent: *mut core::ffi::c_void,
    submenu: *mut core::ffi::c_void,
    text: &str,
) {
    let wide = to_wide_null(text);
    AppendMenuW(parent, MF_POPUP, submenu as usize, wide.as_ptr());
}

fn add_tray_icon(hwnd: HWND, hicon: HICON) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ICON_ID;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY_ICON;
        nid.hIcon = hicon;
        write_wide_fixed(&mut nid.szTip, "PopupBlocker - 실행 중");
        Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

fn remove_tray_icon(hwnd: HWND) {
    if hwnd.is_null() {
        return;
    }
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ICON_ID;
        Shell_NotifyIconW(NIM_DELETE, &nid);
    }
}

fn update_tray_tooltip_if_changed(hwnd: HWND, snap: &UiSnapshot) {
    let key = (
        snap.is_paused,
        snap.dry_run,
        snap.total_blocked,
        snap.restorable_count,
    );
    let unchanged = LAST_TOOLTIP_KEY.with(|k| k.get() == key);
    if unchanged {
        return;
    }
    LAST_TOOLTIP_KEY.with(|k| k.set(key));

    let status = if snap.is_paused {
        "일시중지"
    } else if snap.dry_run {
        "테스트(Dry-Run)"
    } else {
        "실행 중"
    };
    let tip = format!(
        "PopupBlocker - {} (차단: {}건 / 복구: {}건)",
        status, snap.total_blocked, snap.restorable_count
    );

    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ICON_ID;
        nid.uFlags = NIF_TIP;
        write_wide_fixed(&mut nid.szTip, &tip);
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

fn show_balloon(hwnd: HWND, title: &str, body: &str, is_warning: bool) {
    unsafe {
        let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
        nid.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ICON_ID;
        nid.uFlags = NIF_INFO;
        nid.dwInfoFlags = if is_warning { NIIF_WARNING } else { NIIF_INFO };
        write_wide_fixed(&mut nid.szInfoTitle, title);
        write_wide_fixed(&mut nid.szInfo, body);
        Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

/// Safely copies UTF-16 string into a fixed-size Win32 buffer, always NUL-terminated.
fn write_wide_fixed(dst: &mut [u16], text: &str) {
    if dst.is_empty() {
        return;
    }
    dst.fill(0);
    let max_chars = dst.len() - 1;
    for (i, unit) in text.encode_utf16().take(max_chars).enumerate() {
        dst[i] = unit;
    }
}
