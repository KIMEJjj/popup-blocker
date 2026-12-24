#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use popup_blocker::monitor::diagnostic::dump_windows_report;
use popup_blocker::ui::tray::{run_tray_app, TRAY_WINDOW_CLASS, WM_APP_SHOW_GUI};
use popup_blocker::win32::{
    attach_parent_console_if_needed, enable_per_monitor_dpi_awareness, signal_existing_instance,
    SingleInstanceMutex,
};

const MUTEX_NAME: &str = "Local\\PopupBlocker_SingleInstance_Mutex_v1";

fn main() {
    enable_per_monitor_dpi_awareness();

    let args: Vec<String> = std::env::args().collect();

    // Handle diagnostic CLI mode BEFORE acquiring SingleInstanceMutex
    // so users can inspect windows even while the tray app is already running.
    if let Some(pos) = args.iter().position(|a| a == "--dump-windows") {
        attach_parent_console_if_needed();
        let filter = args.get(pos + 1).map(String::as_str);
        let report = dump_windows_report(filter);
        print!("{}", report);
        return;
    }

    let start_minimized = args.iter().any(|a| a == "--minimized");

    let Some(_instance_guard) = SingleInstanceMutex::acquire(MUTEX_NAME) else {
        // Already running: bring the existing instance's dashboard window to foreground.
        if !start_minimized {
            let _ = signal_existing_instance(TRAY_WINDOW_CLASS, WM_APP_SHOW_GUI);
        }
        return;
    };

    if let Err(err) = run_tray_app(start_minimized) {
        eprintln!("PopupBlocker 실행 오류: {}", err);
    }
}
