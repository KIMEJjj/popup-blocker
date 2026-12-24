use crate::win32::process_cache::ProcessNameCache;
use crate::win32::{
    enum_child_windows, enum_top_level_windows, get_class_name, get_dpi_for_window,
    get_owner_hwnd, get_window_ex_style, get_window_pid, get_window_rect, get_window_text_safe,
    is_window_visible, normalize_to_96_dpi,
};

/// Dumps live top-level windows (and their children) for diagnostic rule authoring.
pub fn dump_windows_report(process_filter: Option<&str>) -> String {
    let mut cache = ProcessNameCache::new();
    let mut out = String::with_capacity(8192);
    out.push_str("\u{feff}[PopupBlocker 창 구조 진단 덤프]\r\n");
    if let Some(f) = process_filter {
        out.push_str(&format!("필터: {}\r\n", f));
    }
    out.push_str("========================================\r\n");

    let mut matched_count = 0usize;
    for hwnd in enum_top_level_windows() {
        if !is_window_visible(hwnd) {
            continue;
        }
        let pid = get_window_pid(hwnd);
        let proc_name = cache
            .get_process_name_ref(pid)
            .unwrap_or("<unknown>")
            .to_owned();
        if let Some(filter) = process_filter {
            if !proc_name.eq_ignore_ascii_case(filter) {
                continue;
            }
        }
        matched_count += 1;
        let rect = get_window_rect(hwnd).unwrap_or_default();
        let dpi = get_dpi_for_window(hwnd);
        let lw = normalize_to_96_dpi(rect.width(), dpi);
        let lh = normalize_to_96_dpi(rect.height(), dpi);
        out.push_str(&format!(
            "HWND=0x{:X} PID={} PROC={} CLASS=\"{}\" TITLE=\"{}\" SIZE={}x{} (96dpi: {}x{}) EX=0x{:08X} OWNER=0x{:X}\r\n",
            hwnd,
            pid,
            proc_name,
            get_class_name(hwnd),
            get_window_text_safe(hwnd),
            rect.width(),
            rect.height(),
            lw,
            lh,
            get_window_ex_style(hwnd),
            get_owner_hwnd(hwnd)
        ));

        for ch in enum_child_windows(hwnd) {
            let crect = get_window_rect(ch).unwrap_or_default();
            out.push_str(&format!(
                "  └─ CHILD HWND=0x{:X} VIS={} CLASS=\"{}\" TITLE=\"{}\" SIZE={}x{}\r\n",
                ch,
                is_window_visible(ch),
                get_class_name(ch),
                get_window_text_safe(ch),
                crect.width(),
                crect.height()
            ));
        }
    }

    if matched_count == 0 {
        out.push_str("(조건에 일치하는 표시 중인 창이 없습니다)\r\n");
    }
    out
}
