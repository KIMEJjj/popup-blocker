use regex::Regex;
use serde::{Deserialize, Serialize};

use super::window_info::WindowInfo;

pub const WS_EX_TOPMOST_FLAG: u32 = 0x0000_0008;
pub const WS_EX_TOOLWINDOW_FLAG: u32 = 0x0000_0080;
pub const WS_EX_NOACTIVATE_FLAG: u32 = 0x0800_0000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleScope {
    TopLevel,
    Child,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RuleAction {
    Allow,
    Hide,
    Close,
    MoveOffscreen,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BlockRule {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_priority")]
    pub priority: i32,
    #[serde(default)]
    pub process_name: Option<String>,
    #[serde(default = "default_scope")]
    pub scope: RuleScope,
    #[serde(default)]
    pub class_name_pattern: Option<String>,
    #[serde(default)]
    pub title_pattern: Option<String>,
    #[serde(default)]
    pub parent_class_name_pattern: Option<String>,
    #[serde(default)]
    pub parent_title_pattern: Option<String>,
    #[serde(default)]
    pub match_empty_title_only: bool,
    #[serde(default)]
    pub min_width: Option<i32>,
    #[serde(default)]
    pub max_width: Option<i32>,
    #[serde(default)]
    pub min_height: Option<i32>,
    #[serde(default)]
    pub max_height: Option<i32>,
    #[serde(default)]
    pub required_ex_styles: Vec<String>,
    pub action: RuleAction,
}

fn default_true() -> bool {
    true
}

fn default_priority() -> i32 {
    100
}

fn default_scope() -> RuleScope {
    RuleScope::TopLevel
}

#[derive(Debug, Clone)]
pub struct CompiledRule {
    pub raw: BlockRule,
    class_re: Option<Regex>,
    title_re: Option<Regex>,
    parent_class_re: Option<Regex>,
    parent_title_re: Option<Regex>,
    required_ex_mask: u32,
}

impl CompiledRule {
    pub fn compile(rule: BlockRule) -> Result<Self, String> {
        let class_re = compile_opt(&rule.class_name_pattern, "class_name_pattern", &rule.id)?;
        let title_re = compile_opt(&rule.title_pattern, "title_pattern", &rule.id)?;
        let parent_class_re = compile_opt(
            &rule.parent_class_name_pattern,
            "parent_class_name_pattern",
            &rule.id,
        )?;
        let parent_title_re = compile_opt(
            &rule.parent_title_pattern,
            "parent_title_pattern",
            &rule.id,
        )?;

        let mut required_ex_mask = 0u32;
        for style in &rule.required_ex_styles {
            match style.to_ascii_uppercase().as_str() {
                "WS_EX_TOPMOST" => required_ex_mask |= WS_EX_TOPMOST_FLAG,
                "WS_EX_TOOLWINDOW" => required_ex_mask |= WS_EX_TOOLWINDOW_FLAG,
                "WS_EX_NOACTIVATE" => required_ex_mask |= WS_EX_NOACTIVATE_FLAG,
                other => {
                    if let Some(hex) = other.strip_prefix("0X") {
                        let parsed = u32::from_str_radix(hex, 16).map_err(|e| {
                            format!("규칙 '{}': 잘못된 스타일 '{}' ({})", rule.id, style, e)
                        })?;
                        required_ex_mask |= parsed;
                    } else {
                        return Err(format!(
                            "규칙 '{}': 지원하지 않는 required_ex_styles 값 '{}'",
                            rule.id, style
                        ));
                    }
                }
            }
        }

        Ok(Self {
            raw: rule,
            class_re,
            title_re,
            parent_class_re,
            parent_title_re,
            required_ex_mask,
        })
    }

    pub fn matches(&self, info: &WindowInfo) -> bool {
        if !self.raw.enabled {
            return false;
        }

        match self.raw.scope {
            RuleScope::TopLevel if !info.is_top_level() => return false,
            RuleScope::Child if info.is_top_level() => return false,
            _ => {}
        }

        if let Some(ref proc_filter) = self.raw.process_name {
            if !proc_filter.is_empty() && !info.process_name.eq_ignore_ascii_case(proc_filter) {
                return false;
            }
        }

        if self.raw.match_empty_title_only && !info.title.trim().is_empty() {
            return false;
        }

        if let Some(ref re) = self.class_re {
            if !re.is_match(&info.class_name) {
                return false;
            }
        }

        if let Some(ref re) = self.title_re {
            if !re.is_match(&info.title) {
                return false;
            }
        }

        if let Some(ref re) = self.parent_class_re {
            let parent_cls = info.parent_class_name.as_deref().unwrap_or("");
            if !re.is_match(parent_cls) {
                return false;
            }
        }

        if let Some(ref re) = self.parent_title_re {
            let parent_title = info.parent_title.as_deref().unwrap_or("");
            if !re.is_match(parent_title) {
                return false;
            }
        }

        if let Some(min_w) = self.raw.min_width {
            if info.logical_width < min_w {
                return false;
            }
        }
        if let Some(max_w) = self.raw.max_width {
            if info.logical_width > max_w {
                return false;
            }
        }
        if let Some(min_h) = self.raw.min_height {
            if info.logical_height < min_h {
                return false;
            }
        }
        if let Some(max_h) = self.raw.max_height {
            if info.logical_height > max_h {
                return false;
            }
        }

        self.required_ex_mask == 0 || info.has_ex_style(self.required_ex_mask)
    }
}

fn compile_opt(pattern: &Option<String>, field: &str, rule_id: &str) -> Result<Option<Regex>, String> {
    match pattern {
        Some(p) if !p.is_empty() => Regex::new(p)
            .map(Some)
            .map_err(|e| format!("규칙 '{}'의 {} 정규식 오류: {}", rule_id, field, e)),
        _ => Ok(None),
    }
}
