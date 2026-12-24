pub mod kakaotalk;

use crate::engine::rule::RuleAction;
use crate::engine::window_info::WindowInfo;
use crate::win32::WinRect;

/// Pure representation of a child window for layout adjustment planning.
#[derive(Debug, Clone)]
pub struct ChildSnapshot {
    pub hwnd: isize,
    pub class_name: String,
    pub title: String,
    pub is_visible: bool,
    /// Child top offset in parent-client coordinates.
    pub client_top: i32,
    pub client_width: i32,
    pub client_height: i32,
}

/// Side-effect-free layout mutation plan returned by `LayoutPreset::plan_layout`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayoutPlan {
    pub hide_and_zero_children: Vec<isize>,
    pub resize_child_view: Option<(isize, i32, i32)>,
}

/// OCP extension point for app-specific popup detection beyond flat JSON rules.
pub trait CustomWindowHandler {
    fn target_processes(&self) -> &[&str];
    fn is_enabled(&self) -> bool;
    fn needs_child_classes(&self, process_name: &str) -> bool;
    fn evaluate_window(&self, info: &WindowInfo) -> Option<(String, RuleAction)>;
}

/// OCP extension point for app-specific child layout adjustments (e.g., collapsing embedded banners).
pub trait LayoutPreset {
    fn target_process(&self) -> &str;
    fn is_enabled(&self) -> bool;
    /// Fast class-level pre-filter before doing expensive cross-process text/child queries.
    fn candidate_top_level_class(&self) -> &str;
    fn is_target_window(&self, info: &WindowInfo) -> bool;
    fn plan_layout(&self, parent_client: WinRect, children: &[ChildSnapshot]) -> Option<LayoutPlan>;
}
