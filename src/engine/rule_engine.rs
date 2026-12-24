use crate::error::AppError;
use crate::presets::kakaotalk::{KakaoTalkPreset, KakaoTalkPresetConfig};
use crate::presets::{CustomWindowHandler, LayoutPreset};

use super::rule::{BlockRule, CompiledRule, RuleAction, RuleScope};
use super::window_info::WindowInfo;

/// OS critical processes that can never be hidden/closed by any rule.
const PROTECTED_PROCESSES: &[&str] = &[
    "explorer",
    "dwm",
    "csrss",
    "winlogon",
    "wininit",
    "services",
    "lsass",
    "smss",
    "searchhost",
    "shellexperiencehost",
    "startmenuexperiencehost",
    "textinputhost",
    "taskmgr",
    "lockapp",
    "logonui",
    "applicationframehost",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Protected,
    Allowed(String),
    Block {
        rule_name: String,
        action: RuleAction,
        is_preset: bool,
    },
    NoMatch,
}

pub struct RuleEngine {
    own_pid: u32,
    allow_rules: Vec<CompiledRule>,
    block_rules: Vec<CompiledRule>,
    custom_handlers: Vec<Box<dyn CustomWindowHandler>>,
    layout_presets: Vec<Box<dyn LayoutPreset>>,
    // Pre-computed hot-path caches for zero-allocation event filtering.
    target_processes: Vec<String>,
    has_wildcard: bool,
    has_child_rules: bool,
}

impl RuleEngine {
    /// Convenience constructor with the built-in KakaoTalk preset.
    pub fn build(
        own_pid: u32,
        custom_rules: Vec<BlockRule>,
        kakao_config: KakaoTalkPresetConfig,
    ) -> Result<Self, AppError> {
        let kakao = KakaoTalkPreset::new(kakao_config);
        let handlers: Vec<Box<dyn CustomWindowHandler>> = vec![Box::new(kakao.clone())];
        let layouts: Vec<Box<dyn LayoutPreset>> = vec![Box::new(kakao)];
        Self::build_with_presets(own_pid, custom_rules, handlers, layouts)
    }

    /// OCP-compliant constructor accepting arbitrary `CustomWindowHandler` and `LayoutPreset` plugins.
    pub fn build_with_presets(
        own_pid: u32,
        custom_rules: Vec<BlockRule>,
        custom_handlers: Vec<Box<dyn CustomWindowHandler>>,
        layout_presets: Vec<Box<dyn LayoutPreset>>,
    ) -> Result<Self, AppError> {
        let mut allow_rules = Vec::new();
        let mut block_rules = Vec::new();

        for rule in custom_rules {
            let compiled = CompiledRule::compile(rule).map_err(AppError::RuleCompile)?;
            if compiled.raw.action == RuleAction::Allow {
                allow_rules.push(compiled);
            } else {
                block_rules.push(compiled);
            }
        }

        allow_rules.sort_by_key(|a| std::cmp::Reverse(a.raw.priority));
        block_rules.sort_by_key(|a| std::cmp::Reverse(a.raw.priority));

        let mut target_processes: Vec<String> = Vec::new();
        let mut push_unique = |name: &str| {
            if !name.is_empty()
                && !target_processes
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(name))
            {
                target_processes.push(name.to_ascii_lowercase());
            }
        };

        let mut has_wildcard = false;
        let mut has_child_rules = false;

        for r in &block_rules {
            if !r.raw.enabled {
                continue;
            }
            if r.raw.scope == RuleScope::Child {
                has_child_rules = true;
            }
            match r.raw.process_name.as_deref() {
                Some(name) if !name.is_empty() => push_unique(name),
                _ => has_wildcard = true,
            }
        }

        for h in &custom_handlers {
            if h.is_enabled() {
                for &p in h.target_processes() {
                    push_unique(p);
                }
            }
        }

        for lp in &layout_presets {
            if lp.is_enabled() {
                push_unique(lp.target_process());
            }
        }

        Ok(Self {
            own_pid,
            allow_rules,
            block_rules,
            custom_handlers,
            layout_presets,
            target_processes,
            has_wildcard,
            has_child_rules,
        })
    }

    /// Zero-allocation hot-path check for whether `proc_name` is targeted by any active rule/preset.
    pub fn is_target_process(&self, proc_name: &str) -> bool {
        self.has_wildcard
            || self
                .target_processes
                .iter()
                .any(|p| p.eq_ignore_ascii_case(proc_name))
    }

    pub fn has_any_active_target(&self) -> bool {
        self.has_wildcard || !self.target_processes.is_empty()
    }

    pub fn has_active_child_rules(&self) -> bool {
        self.has_child_rules
    }

    /// Returns whether `EnumChildWindows` is needed to evaluate windows of `proc_name`.
    pub fn needs_child_classes(&self, proc_name: &str) -> bool {
        self.custom_handlers
            .iter()
            .any(|h| h.needs_child_classes(proc_name))
            || self
                .layout_presets
                .iter()
                .any(|lp| lp.is_enabled() && lp.target_process().eq_ignore_ascii_case(proc_name))
    }

    pub fn layout_presets(&self) -> &[Box<dyn LayoutPreset>] {
        &self.layout_presets
    }

    pub fn has_layout_preset_for(&self, proc_name: &str, class_name: &str) -> bool {
        self.layout_presets.iter().any(|lp| {
            lp.is_enabled()
                && lp.target_process().eq_ignore_ascii_case(proc_name)
                && lp.candidate_top_level_class() == class_name
        })
    }

    pub fn is_protected(&self, info: &WindowInfo) -> bool {
        if info.pid == 0 || info.pid == self.own_pid {
            return true;
        }
        PROTECTED_PROCESSES
            .iter()
            .any(|p| info.process_name.eq_ignore_ascii_case(p))
    }

    /// Deterministic evaluation order:
    /// 1. OS protection & own PID
    /// 2. Allow rules (priority desc)
    /// 3. User custom block rules (priority desc)
    /// 4. Registered `CustomWindowHandler` presets
    pub fn evaluate(&self, info: &WindowInfo) -> Decision {
        if self.is_protected(info) {
            return Decision::Protected;
        }

        for rule in &self.allow_rules {
            if rule.matches(info) {
                return Decision::Allowed(rule.raw.name.clone());
            }
        }

        for rule in &self.block_rules {
            if rule.matches(info) {
                return Decision::Block {
                    rule_name: rule.raw.name.clone(),
                    action: rule.raw.action,
                    is_preset: false,
                };
            }
        }

        for handler in &self.custom_handlers {
            if handler.is_enabled() {
                if let Some((rule_name, action)) = handler.evaluate_window(info) {
                    return Decision::Block {
                        rule_name,
                        action,
                        is_preset: true,
                    };
                }
            }
        }

        Decision::NoMatch
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::win32::WinRect;

    fn sample_window(proc_name: &str, class_name: &str, title: &str) -> WindowInfo {
        WindowInfo {
            hwnd: 0x1000,
            pid: 9999,
            process_name: proc_name.to_string(),
            class_name: class_name.to_string(),
            title: title.to_string(),
            rect: WinRect {
                left: 100,
                top: 100,
                right: 400,
                bottom: 300,
            },
            logical_width: 300,
            logical_height: 200,
            is_visible: true,
            ..Default::default()
        }
    }

    fn rule(id: &str, priority: i32, action: RuleAction) -> BlockRule {
        BlockRule {
            id: id.to_string(),
            name: id.to_string(),
            enabled: true,
            priority,
            process_name: Some("DemoApp".to_string()),
            scope: RuleScope::TopLevel,
            class_name_pattern: Some("^Popup.*".to_string()),
            title_pattern: None,
            parent_class_name_pattern: None,
            parent_title_pattern: None,
            match_empty_title_only: false,
            min_width: None,
            max_width: None,
            min_height: None,
            max_height: None,
            required_ex_styles: vec![],
            action,
        }
    }

    #[test]
    fn protects_os_processes_and_own_pid() {
        let engine = RuleEngine::build(
            42,
            vec![BlockRule {
                process_name: None,
                class_name_pattern: None,
                ..rule("block-all", 999, RuleAction::Hide)
            }],
            KakaoTalkPresetConfig::default(),
        )
        .unwrap();

        let explorer = sample_window("explorer", "Shell_TrayWnd", "");
        assert_eq!(engine.evaluate(&explorer), Decision::Protected);

        let mut own = sample_window("DemoApp", "PopupWnd", "");
        own.pid = 42;
        assert_eq!(engine.evaluate(&own), Decision::Protected);
    }

    #[test]
    fn allow_rule_overrides_higher_priority_block_rule() {
        let engine = RuleEngine::build(
            1,
            vec![
                rule("block-high", 500, RuleAction::Close),
                rule("allow-low", 10, RuleAction::Allow),
            ],
            KakaoTalkPresetConfig::default(),
        )
        .unwrap();

        let win = sample_window("DemoApp", "PopupAd", "");
        assert_eq!(
            engine.evaluate(&win),
            Decision::Allowed("allow-low".to_string())
        );
    }

    #[test]
    fn higher_priority_block_rule_wins_deterministically() {
        let engine = RuleEngine::build(
            1,
            vec![
                rule("low-hide", 10, RuleAction::Hide),
                rule("high-close", 200, RuleAction::Close),
            ],
            KakaoTalkPresetConfig::default(),
        )
        .unwrap();

        let win = sample_window("DemoApp", "PopupAd", "");
        assert_eq!(
            engine.evaluate(&win),
            Decision::Block {
                rule_name: "high-close".to_string(),
                action: RuleAction::Close,
                is_preset: false,
            }
        );
    }

    #[test]
    fn rejects_invalid_regex_at_compile_time() {
        let bad = BlockRule {
            class_name_pattern: Some("[unclosed".to_string()),
            ..rule("bad", 100, RuleAction::Hide)
        };
        assert!(RuleEngine::build(1, vec![bad], KakaoTalkPresetConfig::default()).is_err());
    }

    struct DummyExtraPreset;
    impl CustomWindowHandler for DummyExtraPreset {
        fn target_processes(&self) -> &[&str] {
            &["steam"]
        }
        fn is_enabled(&self) -> bool {
            true
        }
        fn needs_child_classes(&self, _proc: &str) -> bool {
            false
        }
        fn evaluate_window(&self, info: &WindowInfo) -> Option<(String, RuleAction)> {
            if info.process_name.eq_ignore_ascii_case("steam") && info.title == "Special Offers" {
                Some(("Steam Promo".to_string(), RuleAction::Close))
            } else {
                None
            }
        }
    }

    #[test]
    fn supports_multiple_ocp_presets_and_zero_alloc_target_checks() {
        let kakao = KakaoTalkPreset::new(KakaoTalkPresetConfig::default());
        let engine = RuleEngine::build_with_presets(
            1,
            vec![],
            vec![Box::new(kakao.clone()), Box::new(DummyExtraPreset)],
            vec![Box::new(kakao)],
        )
        .unwrap();

        assert!(engine.is_target_process("KakaoTalk"));
        assert!(engine.is_target_process("STEAM"));
        assert!(!engine.is_target_process("chrome"));
        assert!(engine.needs_child_classes("KakaoTalk"));
        assert!(!engine.needs_child_classes("steam"));

        let promo = sample_window("steam", "SDL_app", "Special Offers");
        assert_eq!(
            engine.evaluate(&promo),
            Decision::Block {
                rule_name: "Steam Promo".to_string(),
                action: RuleAction::Close,
                is_preset: true,
            }
        );
    }
}
