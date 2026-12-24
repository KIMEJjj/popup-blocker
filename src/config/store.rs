use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::engine::rule::{BlockRule, RuleAction, RuleScope};
use crate::error::AppError;
use crate::presets::kakaotalk::KakaoTalkPresetConfig;

pub const CURRENT_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct PresetsConfig {
    #[serde(default)]
    pub kakaotalk: KakaoTalkPresetConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub run_at_startup: bool,
    #[serde(default = "default_true")]
    pub restore_user_hidden_on_exit: bool,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub presets: PresetsConfig,
    #[serde(default)]
    pub custom_rules: Vec<BlockRule>,
}

fn default_schema_version() -> u32 {
    CURRENT_SCHEMA_VERSION
}

fn default_true() -> bool {
    true
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            run_at_startup: false,
            restore_user_hidden_on_exit: true,
            dry_run: false,
            presets: PresetsConfig::default(),
            custom_rules: vec![BlockRule {
                id: "example-disabled-rule".to_string(),
                name: "예시 규칙 (비활성화됨 - 필요 시 enabled를 true로 변경)".to_string(),
                enabled: false,
                priority: 100,
                process_name: Some("ExampleApp".to_string()),
                scope: RuleScope::TopLevel,
                class_name_pattern: Some("^PopupWnd.*".to_string()),
                title_pattern: Some("업데이트|광고".to_string()),
                parent_class_name_pattern: None,
                parent_title_pattern: None,
                match_empty_title_only: false,
                min_width: None,
                max_width: Some(600),
                min_height: None,
                max_height: Some(500),
                required_ex_styles: vec![],
                action: RuleAction::Hide,
            }],
        }
    }
}

#[derive(Debug)]
pub enum LoadOutcome {
    Loaded(AppConfig),
    CreatedDefault(AppConfig),
    /// Corrupted JSON — file is intentionally NOT overwritten to prevent user data loss.
    Corrupted {
        fallback: AppConfig,
        error: String,
    },
}

/// DIP abstraction for loading/saving application configuration.
pub trait ConfigStore {
    fn config_path(&self) -> PathBuf;
    fn log_path(&self) -> PathBuf;
    fn dump_path(&self) -> PathBuf;
    fn load_or_create(&self) -> LoadOutcome;
    fn save(&self, config: &AppConfig) -> Result<(), AppError>;
}

#[derive(Debug, Clone)]
pub struct FileConfigStore {
    base_dir: PathBuf,
}

impl Default for FileConfigStore {
    fn default() -> Self {
        Self::new(app_data_dir())
    }
}

impl FileConfigStore {
    pub fn new(base_dir: PathBuf) -> Self {
        Self { base_dir }
    }
}

impl ConfigStore for FileConfigStore {
    fn config_path(&self) -> PathBuf {
        self.base_dir.join("config.json")
    }

    fn log_path(&self) -> PathBuf {
        self.base_dir.join("recent_blocks.log")
    }

    fn dump_path(&self) -> PathBuf {
        self.base_dir.join("window_dump.txt")
    }

    fn load_or_create(&self) -> LoadOutcome {
        load_or_create_config(&self.config_path())
    }

    fn save(&self, config: &AppConfig) -> Result<(), AppError> {
        save_config(&self.config_path(), config)
    }
}

pub fn app_data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata).join("PopupBlocker")
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join("PopupBlocker")
    }
}

pub fn config_file_path() -> PathBuf {
    app_data_dir().join("config.json")
}

pub fn log_file_path() -> PathBuf {
    app_data_dir().join("recent_blocks.log")
}

pub fn dump_file_path() -> PathBuf {
    app_data_dir().join("window_dump.txt")
}

pub fn load_or_create_config(path: &Path) -> LoadOutcome {
    if !path.exists() {
        let default_cfg = AppConfig::default();
        let _ = save_config(path, &default_cfg);
        let _ = write_readme_guide(path);
        return LoadOutcome::CreatedDefault(default_cfg);
    }

    match fs::read_to_string(path) {
        Ok(content) => {
            let trimmed = content.trim_start_matches('\u{feff}');
            match serde_json::from_str::<AppConfig>(trimmed) {
                Ok(cfg) => LoadOutcome::Loaded(cfg),
                Err(e) => LoadOutcome::Corrupted {
                    fallback: AppConfig::default(),
                    error: format!(
                        "config.json 파싱 오류 (줄 {}, 열 {}): {}",
                        e.line(),
                        e.column(),
                        e
                    ),
                },
            }
        }
        Err(e) => LoadOutcome::Corrupted {
            fallback: AppConfig::default(),
            error: format!("config.json 읽기 실패: {}", e),
        },
    }
}

pub fn save_config(path: &Path, config: &AppConfig) -> Result<(), AppError> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| AppError::Io(format!("설정 폴더 생성 실패: {}", e)))?;
    }
    let json = serde_json::to_string_pretty(config)
        .map_err(|e| AppError::ConfigParse(format!("설정 직렬화 실패: {}", e)))?;
    fs::write(path, json).map_err(|e| AppError::Io(format!("설정 저장 실패: {}", e)))
}

fn write_readme_guide(config_path: &Path) -> Result<(), AppError> {
    let Some(parent) = config_path.parent() else {
        return Ok(());
    };
    let readme_path = parent.join("README_CONFIG.txt");
    if readme_path.exists() {
        return Ok(());
    }
    let guide = "\u{feff}[PopupBlocker 설정 안내]\r\n\
\r\n\
1. config.json을 편집한 뒤 트레이 메뉴 -> '설정 및 도구' -> '설정 다시 불러오기'를 누르면 즉시 반영됩니다.\r\n\
2. action 값:\r\n\
   - \"Allow\"         : 차단 예외 (항상 최우선 적용)\r\n\
   - \"Hide\"          : 창 숨김 (복구 가능, 기본 권장)\r\n\
   - \"Close\"         : 창 닫기 요청 (WM_CLOSE)\r\n\
   - \"MoveOffscreen\" : 화면 밖으로 이동 (SW_HIDE를 무시하는 팝업용)\r\n\
3. scope 값: \"TopLevel\" (독립 창) 또는 \"Child\" (자식 창)\r\n\
4. min_width / max_width / min_height / max_height: null이면 제한 없음 (96 DPI 논리 픽셀 기준)\r\n\
5. 창 클래스명 확인: 대시보드 '창 덤프' 버튼 또는 터미널에서 `popup-blocker.exe --dump-windows KakaoTalk`\r\n";
    fs::write(readme_path, guide).map_err(|e| AppError::Io(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corrupted_config_is_not_overwritten() {
        let tmp = std::env::temp_dir().join(format!(
            "popup_blocker_corrupt_test_{}.json",
            std::process::id()
        ));
        let broken = "{ \"schema_version\": 1, broken_json ";
        fs::write(&tmp, broken).unwrap();

        let outcome = load_or_create_config(&tmp);
        assert!(matches!(outcome, LoadOutcome::Corrupted { .. }));

        let still_there = fs::read_to_string(&tmp).unwrap();
        assert_eq!(still_there, broken);

        let _ = fs::remove_file(&tmp);
    }

    #[test]
    fn creates_default_and_reloads_cleanly() {
        let dir = std::env::temp_dir().join(format!("popup_blocker_cfg_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let store = FileConfigStore::new(dir.clone());

        let created = store.load_or_create();
        assert!(matches!(created, LoadOutcome::CreatedDefault(_)));
        assert!(dir.join("README_CONFIG.txt").exists());

        let reloaded = store.load_or_create();
        match reloaded {
            LoadOutcome::Loaded(cfg) => {
                assert_eq!(cfg.schema_version, CURRENT_SCHEMA_VERSION);
                assert!(cfg.presets.kakaotalk.block_ad_popup);
                assert!(!cfg.presets.kakaotalk.block_message_toast);
            }
            other => panic!("expected Loaded, got {:?}", other),
        }

        let _ = fs::remove_dir_all(&dir);
    }
}
