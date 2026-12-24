use std::ptr::null_mut;

use popup_blocker::app::controller::UiSnapshot;
use popup_blocker::presets::kakaotalk::KakaoTalkPresetConfig;
use popup_blocker::ui::dashboard;
use popup_blocker::ui::icon::create_small_and_large_icons;
use popup_blocker::win32::{get_system_dpi, is_window_valid, is_window_visible};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, PeekMessageW, PostMessageW, TranslateMessage, MSG, PM_REMOVE, WM_CLOSE,
};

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
fn dashboard_creates_syncs_hides_on_close_and_destroys_cleanly() {
    let dpi = get_system_dpi();
    let (small, large) = create_small_and_large_icons(dpi);
    assert!(small.is_some(), "small shield icon should be created");
    assert!(large.is_some(), "large shield icon should be created");

    let small_h = small.as_ref().unwrap().0;
    let large_h = large.as_ref().unwrap().0;

    let hwnd = dashboard::create_dashboard_window(small_h, large_h, None)
        .expect("dashboard window should be created");
    let hwnd_val = hwnd as isize;
    assert!(is_window_valid(hwnd_val));

    dashboard::show_and_focus();
    pump_messages();
    assert!(is_window_visible(hwnd_val));

    let snap = UiSnapshot {
        is_paused: false,
        dry_run: false,
        run_at_startup: false,
        kakao: KakaoTalkPresetConfig::default(),
        total_blocked: 3,
        restorable_count: 1,
        log_revision: 1,
    };
    let logs = vec!["20:00:00 | KakaoTalk | RichPopWnd | Hide (광고 팝업)".to_string()];
    dashboard::sync_dashboard(&snap, Some(&logs), true);
    pump_messages();

    // WM_CLOSE must hide to tray, NOT destroy the window.
    unsafe {
        PostMessageW(hwnd, WM_CLOSE, 0, 0);
    }
    pump_messages();
    assert!(is_window_valid(hwnd_val));
    assert!(!is_window_visible(hwnd_val));

    // Explicit teardown destroys window before icons drop.
    dashboard::destroy_and_release_dashboard();
    pump_messages();
    assert!(!is_window_valid(hwnd_val));

    drop(small);
    drop(large);
}
