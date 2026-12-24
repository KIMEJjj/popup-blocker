use serde::{Deserialize, Serialize};

use crate::engine::rule::{
    RuleAction, WS_EX_NOACTIVATE_FLAG, WS_EX_TOOLWINDOW_FLAG, WS_EX_TOPMOST_FLAG,
};
use crate::engine::window_info::WindowInfo;
use crate::presets::{ChildSnapshot, CustomWindowHandler, LayoutPlan, LayoutPreset};
use crate::win32::WinRect;

const KAKAOTALK_PROCESSES: &[&str] = &["kakaotalk"];
const KAKAOTALK_MAIN_CLASS: &str = "EVA_Window_Dblclk";

const AD_MIN_WIDTH_PX: i32 = 150;
const AD_MAX_WIDTH_PX: i32 = 520;
const AD_MIN_HEIGHT_PX: i32 = 80;
const AD_MAX_HEIGHT_PX: i32 = 480;

const TOAST_MIN_WIDTH_PX: i32 = 200;
const TOAST_MAX_WIDTH_PX: i32 = 420;
const TOAST_MIN_HEIGHT_PX: i32 = 60;
const TOAST_MAX_HEIGHT_PX: i32 = 180;

const BANNER_MAX_HEIGHT_PX: i32 = 160;
const MAIN_VIEW_MIN_HEIGHT_PX: i32 = 150;
const BANNER_RESIZE_EPSILON_PX: i32 = 2;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct KakaoTalkPresetConfig {
    #[serde(default = "default_true")]
    pub block_ad_popup: bool,
    #[serde(default = "default_true")]
    pub collapse_bottom_banner: bool,
    #[serde(default)]
    pub block_message_toast: bool,
}

fn default_true() -> bool {
    true
}

impl Default for KakaoTalkPresetConfig {
    fn default() -> Self {
        Self {
            block_ad_popup: true,
            collapse_bottom_banner: true,
            block_message_toast: false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct KakaoTalkPreset {
    pub config: KakaoTalkPresetConfig,
}

impl KakaoTalkPreset {
    pub fn new(config: KakaoTalkPresetConfig) -> Self {
        Self { config }
    }

    pub fn is_any_enabled(&self) -> bool {
        self.config.block_ad_popup
            || self.config.collapse_bottom_banner
            || self.config.block_message_toast
    }

    /// Identifies KakaoTalk's primary friend/chat list window (not individual chat rooms).
    pub fn is_main_window(info: &WindowInfo) -> bool {
        if !info.process_name.eq_ignore_ascii_case("kakaotalk") || !info.is_top_level() {
            return false;
        }
        if info.class_name != KAKAOTALK_MAIN_CLASS {
            return false;
        }
        let title_matches = info.title == "카카오톡" || info.title.eq_ignore_ascii_case("KakaoTalk");
        let has_online_main = info
            .child_classes
            .iter()
            .any(|c| c.starts_with("EVA_ChildWindow") || c.contains("OnlineMainView"));
        title_matches && has_online_main
    }

    /// Protects legitimate KakaoTalk UI windows from accidental blocking.
    fn is_protected_kakao_window(info: &WindowInfo) -> bool {
        if info.class_name == "EVA_Menu" || info.class_name == "#32770" {
            return true;
        }
        if Self::is_main_window(info) {
            return true;
        }
        let has_protected_child = info.child_classes.iter().any(|c| {
            c.eq_ignore_ascii_case("RICHEDIT50W")
                || c.contains("LockModeView")
                || c.contains("OnlineMainView")
                || c.contains("ChatRoom")
        });
        if has_protected_child {
            return true;
        }
        // Skip lowercase allocation when title is empty (hot path for ad popups).
        if !info.title.trim().is_empty() {
            let lower_title = info.title.to_ascii_lowercase();
            let protected_keywords = [
                "카카오톡",
                "kakaotalk",
                "설정",
                "settings",
                "로그인",
                "login",
                "보이스톡",
                "페이스톡",
                "인증",
                "잠금",
                "이모티콘",
                "프로필",
                "파일",
                "사진",
                "동영상",
            ];
            if protected_keywords
                .iter()
                .any(|kw| info.title.contains(kw) || lower_title.contains(kw))
            {
                return true;
            }
        }
        false
    }

    /// Detects standalone KakaoTalk ad popup windows using multi-signal matching.
    fn is_ad_popup(info: &WindowInfo) -> bool {
        if !info.is_top_level() {
            return false;
        }
        let explicit_ad_class = info.class_name == "RichPopWnd"
            || info.class_name == "BannerAdWnd"
            || info.class_name.contains("AdPopup")
            || info.class_name.contains("AdFit");
        if explicit_ad_class {
            return true;
        }

        let is_eva_container =
            info.class_name == KAKAOTALK_MAIN_CLASS || info.class_name == "EVA_Window";
        if !is_eva_container || !info.title.trim().is_empty() {
            return false;
        }

        let has_ad_child = info.child_classes.iter().any(|c| {
            c.starts_with("Chrome_WidgetWin_")
                || c.contains("AdFit")
                || c.contains("BannerAd")
                || c == "Internet Explorer_Server"
                || c == "EVA_Window"
        });
        let compact_ad_size = info.logical_width >= AD_MIN_WIDTH_PX
            && info.logical_width <= AD_MAX_WIDTH_PX
            && info.logical_height >= AD_MIN_HEIGHT_PX
            && info.logical_height <= AD_MAX_HEIGHT_PX;
        let popup_style = info.owner_hwnd == 0
            || info.has_ex_style(WS_EX_TOOLWINDOW_FLAG)
            || info.has_ex_style(WS_EX_NOACTIVATE_FLAG);

        has_ad_child && compact_ad_size && popup_style
    }

    /// Detects KakaoTalk's bottom-right message notification toast popup (opt-in).
    fn is_message_toast(info: &WindowInfo) -> bool {
        if !info.is_top_level() {
            return false;
        }
        let is_eva = info.class_name == "EVA_Window" || info.class_name == KAKAOTALK_MAIN_CLASS;
        if !is_eva || !info.title.trim().is_empty() {
            return false;
        }
        let is_topmost_noactivate =
            info.has_ex_style(WS_EX_TOPMOST_FLAG) && info.has_ex_style(WS_EX_NOACTIVATE_FLAG);
        let toast_size = info.logical_width >= TOAST_MIN_WIDTH_PX
            && info.logical_width <= TOAST_MAX_WIDTH_PX
            && info.logical_height >= TOAST_MIN_HEIGHT_PX
            && info.logical_height <= TOAST_MAX_HEIGHT_PX;
        is_topmost_noactivate && toast_size
    }
}

impl CustomWindowHandler for KakaoTalkPreset {
    fn target_processes(&self) -> &[&str] {
        KAKAOTALK_PROCESSES
    }

    fn is_enabled(&self) -> bool {
        self.config.block_ad_popup || self.config.block_message_toast
    }

    fn needs_child_classes(&self, process_name: &str) -> bool {
        self.is_any_enabled() && process_name.eq_ignore_ascii_case("kakaotalk")
    }

    fn evaluate_window(&self, info: &WindowInfo) -> Option<(String, RuleAction)> {
        if !info.process_name.eq_ignore_ascii_case("kakaotalk") {
            return None;
        }
        if Self::is_protected_kakao_window(info) {
            return None;
        }

        if self.config.block_ad_popup && Self::is_ad_popup(info) {
            return Some(("카카오톡 광고 팝업 차단".to_string(), RuleAction::Hide));
        }

        if self.config.block_message_toast && Self::is_message_toast(info) {
            return Some(("카카오톡 메시지 알림 팝업 차단".to_string(), RuleAction::Hide));
        }

        None
    }
}

impl LayoutPreset for KakaoTalkPreset {
    fn target_process(&self) -> &str {
        "kakaotalk"
    }

    fn is_enabled(&self) -> bool {
        self.config.collapse_bottom_banner
    }

    fn candidate_top_level_class(&self) -> &str {
        KAKAOTALK_MAIN_CLASS
    }

    fn is_target_window(&self, info: &WindowInfo) -> bool {
        Self::is_main_window(info)
    }

    fn plan_layout(&self, parent_client: WinRect, children: &[ChildSnapshot]) -> Option<LayoutPlan> {
        if !self.config.collapse_bottom_banner {
            return None;
        }

        // Guard: Never resize main view while KakaoTalk lock mode is visible.
        let lock_mode_visible = children.iter().any(|c| {
            c.is_visible
                && (c.title.contains("LockModeView") || c.class_name.contains("LockModeView"))
        });
        if lock_mode_visible {
            return None;
        }

        let mut banner_hwnds = Vec::new();
        for c in children {
            let is_banner = c.class_name == "BannerAdWnd"
                || c.class_name.contains("AdFit")
                || (c.class_name == "EVA_Window"
                    && c.client_height > 0
                    && c.client_height <= BANNER_MAX_HEIGHT_PX
                    && c.client_top >= (parent_client.height() / 2));
            if is_banner && (c.is_visible || c.client_height > 0) {
                banner_hwnds.push(c.hwnd);
            }
        }

        let main_view = children.iter().find(|c| {
            c.is_visible
                && (c.title.contains("OnlineMainView")
                    || (c.class_name == "EVA_ChildWindow"
                        && c.client_height > MAIN_VIEW_MIN_HEIGHT_PX))
        });

        let resize_child_view = main_view.and_then(|view| {
            let target_height = (parent_client.height() - view.client_top).max(0);
            if (target_height - view.client_height).abs() <= BANNER_RESIZE_EPSILON_PX
                || target_height == 0
            {
                None
            } else {
                Some((view.hwnd, parent_client.width(), target_height))
            }
        });

        if banner_hwnds.is_empty() && resize_child_view.is_none() {
            None
        } else {
            Some(LayoutPlan {
                hide_and_zero_children: banner_hwnds,
                resize_child_view,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kakao_win(
        class_name: &str,
        title: &str,
        w: i32,
        h: i32,
        ex_style: u32,
        children: &[&str],
    ) -> WindowInfo {
        WindowInfo {
            hwnd: 0x2000,
            pid: 1234,
            process_name: "KakaoTalk".to_string(),
            class_name: class_name.to_string(),
            title: title.to_string(),
            logical_width: w,
            logical_height: h,
            ex_style,
            is_visible: true,
            child_classes: children.iter().map(|s| s.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn zero_false_positives_on_legitimate_kakao_windows() {
        let preset = KakaoTalkPreset::new(KakaoTalkPresetConfig {
            block_ad_popup: true,
            collapse_bottom_banner: true,
            block_message_toast: true,
        });

        let main = kakao_win("EVA_Window_Dblclk", "카카오톡", 380, 650, 0, &["EVA_ChildWindow"]);
        assert_eq!(preset.evaluate_window(&main), None);

        let chat = kakao_win("EVA_Window_Dblclk", "홍길동", 420, 600, 0, &["RICHEDIT50W"]);
        assert_eq!(preset.evaluate_window(&chat), None);

        let menu = kakao_win(
            "EVA_Menu",
            "",
            180,
            220,
            WS_EX_TOPMOST_FLAG | WS_EX_NOACTIVATE_FLAG,
            &[],
        );
        assert_eq!(preset.evaluate_window(&menu), None);

        let lock = kakao_win("EVA_Window_Dblclk", "카카오톡", 380, 650, 0, &["LockModeView"]);
        assert_eq!(preset.evaluate_window(&lock), None);

        let profile = kakao_win("EVA_Window_Dblclk", "프로필", 300, 500, 0, &["EVA_Window"]);
        assert_eq!(preset.evaluate_window(&profile), None);

        let call = kakao_win("EVA_Window_Dblclk", "보이스톡", 320, 420, 0, &["EVA_Window"]);
        assert_eq!(preset.evaluate_window(&call), None);

        let viewer = kakao_win("EVA_Window_Dblclk", "사진 보기", 900, 700, 0, &["EVA_Window"]);
        assert_eq!(preset.evaluate_window(&viewer), None);
    }

    #[test]
    fn blocks_standalone_ad_popup_with_hide() {
        let preset = KakaoTalkPreset::new(KakaoTalkPresetConfig::default());
        let ad = kakao_win(
            "EVA_Window_Dblclk",
            "",
            320,
            260,
            WS_EX_TOOLWINDOW_FLAG | WS_EX_NOACTIVATE_FLAG,
            &["Chrome_WidgetWin_1"],
        );
        assert!(matches!(
            preset.evaluate_window(&ad),
            Some((_, RuleAction::Hide))
        ));

        let rich_pop = kakao_win("RichPopWnd", "", 300, 250, 0, &[]);
        assert!(matches!(
            preset.evaluate_window(&rich_pop),
            Some((_, RuleAction::Hide))
        ));
    }

    #[test]
    fn message_toast_respects_opt_in_flag() {
        let toast = kakao_win(
            "EVA_Window",
            "",
            320,
            100,
            WS_EX_TOPMOST_FLAG | WS_EX_NOACTIVATE_FLAG,
            &[],
        );

        let default_preset = KakaoTalkPreset::new(KakaoTalkPresetConfig::default());
        assert_eq!(default_preset.evaluate_window(&toast), None);

        let enabled_preset = KakaoTalkPreset::new(KakaoTalkPresetConfig {
            block_message_toast: true,
            ..Default::default()
        });
        assert!(matches!(
            enabled_preset.evaluate_window(&toast),
            Some((_, RuleAction::Hide))
        ));
    }

    #[test]
    fn banner_collapse_skips_lock_mode_and_respects_idempotency_guard() {
        let preset = KakaoTalkPreset::new(KakaoTalkPresetConfig::default());
        let parent = WinRect {
            left: 0,
            top: 0,
            right: 380,
            bottom: 650,
        };

        let locked_children = vec![
            ChildSnapshot {
                hwnd: 1,
                class_name: "EVA_ChildWindow".into(),
                title: "LockModeView_0x123".into(),
                is_visible: true,
                client_top: 0,
                client_width: 380,
                client_height: 650,
            },
            ChildSnapshot {
                hwnd: 2,
                class_name: "BannerAdWnd".into(),
                title: "".into(),
                is_visible: true,
                client_top: 550,
                client_width: 380,
                client_height: 100,
            },
        ];
        assert_eq!(preset.plan_layout(parent, &locked_children), None);

        let normal_children = vec![
            ChildSnapshot {
                hwnd: 10,
                class_name: "EVA_ChildWindow".into(),
                title: "OnlineMainView_0x1".into(),
                is_visible: true,
                client_top: 32,
                client_width: 380,
                client_height: 518,
            },
            ChildSnapshot {
                hwnd: 20,
                class_name: "BannerAdWnd".into(),
                title: "".into(),
                is_visible: true,
                client_top: 550,
                client_width: 380,
                client_height: 100,
            },
        ];
        let plan = preset
            .plan_layout(parent, &normal_children)
            .expect("should produce collapse plan");
        assert_eq!(plan.hide_and_zero_children, vec![20]);
        assert_eq!(plan.resize_child_view, Some((10, 380, 618)));

        let collapsed_children = vec![ChildSnapshot {
            hwnd: 10,
            class_name: "EVA_ChildWindow".into(),
            title: "OnlineMainView_0x1".into(),
            is_visible: true,
            client_top: 32,
            client_width: 380,
            client_height: 617,
        }];
        assert_eq!(preset.plan_layout(parent, &collapsed_children), None);
    }
}
