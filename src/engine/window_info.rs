use crate::win32::WinRect;

/// Normalized snapshot of a Windows window (all sizes normalized to 96 DPI logical pixels).
#[derive(Debug, Clone, Default)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub pid: u32,
    pub process_name: String,
    pub class_name: String,
    pub title: String,
    pub rect: WinRect,
    pub logical_width: i32,
    pub logical_height: i32,
    pub style: u32,
    pub ex_style: u32,
    pub owner_hwnd: isize,
    pub parent_hwnd: isize,
    pub parent_class_name: Option<String>,
    pub parent_title: Option<String>,
    pub is_visible: bool,
    pub child_classes: Vec<String>,
}

impl WindowInfo {
    pub fn is_top_level(&self) -> bool {
        self.parent_hwnd == 0
    }

    pub fn has_ex_style(&self, flag: u32) -> bool {
        (self.ex_style & flag) == flag
    }
}
