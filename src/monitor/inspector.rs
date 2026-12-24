use crate::engine::window_info::WindowInfo;
use crate::presets::ChildSnapshot;
use crate::win32::{
    enum_child_windows, get_class_name, get_dpi_for_window, get_owner_hwnd, get_window_ex_style,
    get_window_rect, get_window_style, get_window_text_safe, is_window_visible,
    normalize_to_96_dpi, screen_point_to_client,
};

pub fn build_top_level_info(
    hwnd: isize,
    pid: u32,
    process_name: String,
    collect_child_classes: bool,
) -> WindowInfo {
    let rect = get_window_rect(hwnd).unwrap_or_default();
    let dpi = get_dpi_for_window(hwnd);

    // Collect child classes only when an active preset requires them; deduplicate with small Vec.
    let mut child_classes = Vec::new();
    if collect_child_classes {
        for ch in enum_child_windows(hwnd) {
            let cls = get_class_name(ch);
            if !cls.is_empty() && !child_classes.iter().any(|existing| existing == &cls) {
                child_classes.push(cls);
            }
        }
    }

    WindowInfo {
        hwnd,
        pid,
        process_name,
        class_name: get_class_name(hwnd),
        title: get_window_text_safe(hwnd),
        rect,
        logical_width: normalize_to_96_dpi(rect.width(), dpi),
        logical_height: normalize_to_96_dpi(rect.height(), dpi),
        style: get_window_style(hwnd),
        ex_style: get_window_ex_style(hwnd),
        owner_hwnd: get_owner_hwnd(hwnd),
        parent_hwnd: 0,
        parent_class_name: None,
        parent_title: None,
        is_visible: is_window_visible(hwnd),
        child_classes,
    }
}

pub fn build_child_info(
    hwnd: isize,
    pid: u32,
    process_name: &str,
    parent_hwnd: isize,
    parent_class: &str,
    parent_title: &str,
) -> WindowInfo {
    let rect = get_window_rect(hwnd).unwrap_or_default();
    let dpi = get_dpi_for_window(hwnd);

    WindowInfo {
        hwnd,
        pid,
        process_name: process_name.to_string(),
        class_name: get_class_name(hwnd),
        title: get_window_text_safe(hwnd),
        rect,
        logical_width: normalize_to_96_dpi(rect.width(), dpi),
        logical_height: normalize_to_96_dpi(rect.height(), dpi),
        style: get_window_style(hwnd),
        ex_style: get_window_ex_style(hwnd),
        owner_hwnd: 0,
        parent_hwnd,
        parent_class_name: Some(parent_class.to_string()),
        parent_title: Some(parent_title.to_string()),
        is_visible: is_window_visible(hwnd),
        child_classes: Vec::new(),
    }
}

/// Collects child snapshots for layout planning, calling `get_window_text_safe` only on relevant classes.
pub fn collect_child_snapshots(parent_hwnd: isize) -> Vec<ChildSnapshot> {
    let child_hwnds = enum_child_windows(parent_hwnd);
    let mut snapshots = Vec::with_capacity(child_hwnds.len());
    for ch in child_hwnds {
        let Some(rect) = get_window_rect(ch) else {
            continue;
        };
        let class_name = get_class_name(ch);
        let client_top = screen_point_to_client(parent_hwnd, rect.left, rect.top)
            .map(|(_, y)| y)
            .unwrap_or(0);
        // Only query cross-process text on view classes that identify LockModeView / OnlineMainView.
        let title = if class_name == "EVA_ChildWindow" || class_name.contains("LockMode") {
            get_window_text_safe(ch)
        } else {
            String::new()
        };
        snapshots.push(ChildSnapshot {
            hwnd: ch,
            class_name,
            title,
            is_visible: is_window_visible(ch),
            client_top,
            client_width: rect.width(),
            client_height: rect.height(),
        });
    }
    snapshots
}
