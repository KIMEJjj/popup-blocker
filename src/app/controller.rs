use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::config::{AppConfig, ConfigStore, LoadOutcome, StartupRegistrar};
use crate::engine::rule_engine::RuleEngine;
use crate::error::AppError;
use crate::presets::kakaotalk::KakaoTalkPresetConfig;
use crate::tracker::{HiddenWindowTracker, TrackedHiddenWindow, WindowIdentityVerifier};
use crate::win32::actions::ActionExecutor;
use crate::win32::process_cache::ProcessNameCache;
use crate::win32::WinEventHook;

/// Commands shared identically by both Tray menu and Dashboard GUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppCommand {
    ShowDashboard,
    TogglePause,
    Resume,
    PauseFor10Minutes,
    PauseIndefinitely,
    RestoreLatest,
    RestoreAll,
    ToggleKakaoAdPopup,
    ToggleKakaoBottomBanner,
    ToggleKakaoMessageToast,
    ToggleStartup,
    ToggleDryRun,
    OpenConfig,
    ReloadConfig,
    OpenLog,
    DumpWindows,
    Exit,
}

/// Side-effects produced by `AppController::dispatch` and executed OUTSIDE `RefCell` borrows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommandEffect {
    ShowDashboard,
    SyncUi,
    NotifyBalloon {
        title: String,
        body: String,
        is_warning: bool,
    },
    RestoreWindows(Vec<TrackedHiddenWindow>),
    OpenFile(PathBuf),
    WriteAndOpenWindowDump(PathBuf),
    Quit,
}

/// Read-only snapshot rendered by both Tray tooltip and Dashboard GUI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiSnapshot {
    pub is_paused: bool,
    pub dry_run: bool,
    pub run_at_startup: bool,
    pub kakao: KakaoTalkPresetConfig,
    pub total_blocked: u64,
    pub restorable_count: usize,
    pub log_revision: u64,
}

pub struct AppController {
    pub config: AppConfig,
    pub engine: RuleEngine,
    pub process_cache: ProcessNameCache,
    pub tracker: HiddenWindowTracker,
    pub active_hooks: Vec<WinEventHook>,
    paused_until: Option<Instant>,
    paused_indefinitely: bool,
    config_store: Box<dyn ConfigStore>,
    startup_registrar: Box<dyn StartupRegistrar>,
}

impl AppController {
    pub fn new(
        config: AppConfig,
        config_store: Box<dyn ConfigStore>,
        startup_registrar: Box<dyn StartupRegistrar>,
    ) -> Result<Self, AppError> {
        let engine = RuleEngine::build(
            std::process::id(),
            config.custom_rules.clone(),
            config.presets.kakaotalk.clone(),
        )?;
        Ok(Self {
            config,
            engine,
            process_cache: ProcessNameCache::new(),
            tracker: HiddenWindowTracker::new(),
            active_hooks: Vec::new(),
            paused_until: None,
            paused_indefinitely: false,
            config_store,
            startup_registrar,
        })
    }

    pub fn is_paused(&mut self) -> bool {
        if self.paused_indefinitely {
            return true;
        }
        if let Some(until) = self.paused_until {
            if Instant::now() < until {
                return true;
            }
            self.paused_until = None;
        }
        false
    }

    pub fn ui_snapshot(&mut self) -> UiSnapshot {
        let is_paused = self.is_paused();
        UiSnapshot {
            is_paused,
            dry_run: self.config.dry_run,
            run_at_startup: self.config.run_at_startup,
            kakao: self.config.presets.kakaotalk.clone(),
            total_blocked: self.tracker.total_blocked_count(),
            restorable_count: self.tracker.restorable_count(),
            log_revision: self.tracker.log_revision(),
        }
    }

    pub fn recent_log_lines(&self) -> Vec<String> {
        self.tracker
            .logs()
            .iter()
            .rev()
            .map(|e| e.format_short_line())
            .collect()
    }

    /// Pure state transition returning `CommandEffect`s to run outside any `RefCell` borrow.
    pub fn dispatch<V: WindowIdentityVerifier>(
        &mut self,
        cmd: AppCommand,
        verifier: &V,
    ) -> Vec<CommandEffect> {
        match cmd {
            AppCommand::ShowDashboard => vec![CommandEffect::ShowDashboard, CommandEffect::SyncUi],
            AppCommand::TogglePause => {
                if self.is_paused() {
                    self.paused_indefinitely = false;
                    self.paused_until = None;
                } else {
                    self.paused_indefinitely = true;
                    self.paused_until = None;
                }
                vec![CommandEffect::SyncUi]
            }
            AppCommand::Resume => {
                self.paused_indefinitely = false;
                self.paused_until = None;
                vec![CommandEffect::SyncUi]
            }
            AppCommand::PauseFor10Minutes => {
                self.paused_indefinitely = false;
                self.paused_until = Some(Instant::now() + Duration::from_secs(600));
                vec![CommandEffect::SyncUi]
            }
            AppCommand::PauseIndefinitely => {
                self.paused_indefinitely = true;
                self.paused_until = None;
                vec![CommandEffect::SyncUi]
            }
            AppCommand::RestoreLatest => {
                if let Some(item) = self.tracker.pop_latest_verified(verifier) {
                    let desc = format!("복구됨: {} ({})", item.process_name, item.class_name);
                    vec![
                        CommandEffect::RestoreWindows(vec![item]),
                        CommandEffect::NotifyBalloon {
                            title: "창 복구 완료".into(),
                            body: desc,
                            is_warning: false,
                        },
                        CommandEffect::SyncUi,
                    ]
                } else {
                    vec![
                        CommandEffect::NotifyBalloon {
                            title: "복구할 창 없음".into(),
                            body: "복구 가능한 숨김 창이 없습니다.".into(),
                            is_warning: false,
                        },
                        CommandEffect::SyncUi,
                    ]
                }
            }
            AppCommand::RestoreAll => {
                let items = self.tracker.drain_all_verified(verifier, false);
                let count = items.len();
                vec![
                    CommandEffect::RestoreWindows(items),
                    CommandEffect::NotifyBalloon {
                        title: "창 복구 완료".into(),
                        body: format!("숨긴 창 {}건을 복구했습니다.", count),
                        is_warning: false,
                    },
                    CommandEffect::SyncUi,
                ]
            }
            AppCommand::ToggleKakaoAdPopup
            | AppCommand::ToggleKakaoBottomBanner
            | AppCommand::ToggleKakaoMessageToast => self.handle_kakao_toggle(cmd),
            AppCommand::ToggleStartup => self.handle_startup_toggle(),
            AppCommand::ToggleDryRun => {
                self.config.dry_run = !self.config.dry_run;
                let mut effects = Vec::new();
                if let Err(e) = self.config_store.save(&self.config) {
                    effects.push(CommandEffect::NotifyBalloon {
                        title: "설정 저장 실패".into(),
                        body: e.to_string(),
                        is_warning: true,
                    });
                } else {
                    let msg = if self.config.dry_run {
                        "테스트 모드(Dry-Run) ON: 실제 숨김 없이 로그만 기록합니다."
                    } else {
                        "테스트 모드(Dry-Run) OFF: 정상 차단 모드로 전환했습니다."
                    };
                    effects.push(CommandEffect::NotifyBalloon {
                        title: "모드 변경".into(),
                        body: msg.into(),
                        is_warning: false,
                    });
                }
                effects.push(CommandEffect::SyncUi);
                effects
            }
            AppCommand::OpenConfig => {
                let path = self.config_store.config_path();
                if !path.exists() {
                    let _ = self.config_store.load_or_create();
                }
                vec![CommandEffect::OpenFile(path)]
            }
            AppCommand::ReloadConfig => match self.config_store.load_or_create() {
                LoadOutcome::Loaded(cfg) | LoadOutcome::CreatedDefault(cfg) => {
                    match self.rebuild_engine(cfg) {
                        Ok(()) => vec![
                            CommandEffect::NotifyBalloon {
                                title: "설정 리로드 완료".into(),
                                body: "config.json 변경 사항을 적용했습니다.".into(),
                                is_warning: false,
                            },
                            CommandEffect::SyncUi,
                        ],
                        Err(e) => vec![CommandEffect::NotifyBalloon {
                            title: "규칙 컴파일 오류".into(),
                            body: e.to_string(),
                            is_warning: true,
                        }],
                    }
                }
                LoadOutcome::Corrupted { error, .. } => vec![CommandEffect::NotifyBalloon {
                    title: "설정 파일 문법 오류".into(),
                    body: error,
                    is_warning: true,
                }],
            },
            AppCommand::OpenLog => {
                let path = self.config_store.log_path();
                match self.tracker.write_log_file(&path) {
                    Ok(()) => vec![CommandEffect::OpenFile(path)],
                    Err(e) => vec![CommandEffect::NotifyBalloon {
                        title: "로그 파일 저장 실패".into(),
                        body: e.to_string(),
                        is_warning: true,
                    }],
                }
            }
            AppCommand::DumpWindows => {
                vec![CommandEffect::WriteAndOpenWindowDump(
                    self.config_store.dump_path(),
                )]
            }
            AppCommand::Exit => vec![CommandEffect::Quit],
        }
    }

    pub fn prepare_exit_restorations<V: WindowIdentityVerifier>(
        &mut self,
        verifier: &V,
    ) -> Vec<TrackedHiddenWindow> {
        if self.config.restore_user_hidden_on_exit {
            self.tracker.drain_all_verified(verifier, true)
        } else {
            Vec::new()
        }
    }

    fn handle_kakao_toggle(&mut self, cmd: AppCommand) -> Vec<CommandEffect> {
        let mut next = self.config.clone();
        match cmd {
            AppCommand::ToggleKakaoAdPopup => {
                next.presets.kakaotalk.block_ad_popup = !next.presets.kakaotalk.block_ad_popup;
            }
            AppCommand::ToggleKakaoBottomBanner => {
                next.presets.kakaotalk.collapse_bottom_banner =
                    !next.presets.kakaotalk.collapse_bottom_banner;
            }
            AppCommand::ToggleKakaoMessageToast => {
                next.presets.kakaotalk.block_message_toast =
                    !next.presets.kakaotalk.block_message_toast;
            }
            _ => {}
        }

        let mut effects = Vec::new();
        match self.rebuild_engine(next) {
            Ok(()) => {
                if let Err(e) = self.config_store.save(&self.config) {
                    effects.push(CommandEffect::NotifyBalloon {
                        title: "설정 저장 실패".into(),
                        body: e.to_string(),
                        is_warning: true,
                    });
                }
            }
            Err(e) => effects.push(CommandEffect::NotifyBalloon {
                title: "규칙 적용 오류".into(),
                body: e.to_string(),
                is_warning: true,
            }),
        }
        effects.push(CommandEffect::SyncUi);
        effects
    }

    fn handle_startup_toggle(&mut self) -> Vec<CommandEffect> {
        let next = !self.config.run_at_startup;
        match self.startup_registrar.set_enabled(next) {
            Ok(()) => {
                self.config.run_at_startup = next;
                let mut effects = Vec::new();
                if let Err(e) = self.config_store.save(&self.config) {
                    effects.push(CommandEffect::NotifyBalloon {
                        title: "설정 저장 실패".into(),
                        body: e.to_string(),
                        is_warning: true,
                    });
                } else {
                    let msg = if next {
                        "윈도우 시작 시 자동 실행을 켰습니다."
                    } else {
                        "윈도우 시작 시 자동 실행을 껐습니다."
                    };
                    effects.push(CommandEffect::NotifyBalloon {
                        title: "자동 실행 설정".into(),
                        body: msg.into(),
                        is_warning: false,
                    });
                }
                effects.push(CommandEffect::SyncUi);
                effects
            }
            Err(e) => vec![
                CommandEffect::NotifyBalloon {
                    title: "자동 실행 설정 실패".into(),
                    body: e.to_string(),
                    is_warning: true,
                },
                CommandEffect::SyncUi,
            ],
        }
    }

    fn rebuild_engine(&mut self, new_config: AppConfig) -> Result<(), AppError> {
        let engine = RuleEngine::build(
            std::process::id(),
            new_config.custom_rules.clone(),
            new_config.presets.kakaotalk.clone(),
        )?;
        self.config = new_config;
        self.engine = engine;
        Ok(())
    }
}

/// Executes window-restoration effects using an injected `ActionExecutor` (outside `RefCell` borrows).
pub fn execute_restore_effects<E: ActionExecutor>(
    effects: &[CommandEffect],
    executor: &E,
) -> usize {
    let mut restored = 0usize;
    for effect in effects {
        if let CommandEffect::RestoreWindows(windows) = effect {
            for w in windows {
                let _ = executor.restore(w.hwnd, w.original_rect);
                restored += 1;
            }
        }
    }
    restored
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    use crate::engine::rule::RuleAction;
    use crate::win32::actions::ActionResult;
    use crate::win32::WinRect;

    struct MockConfigStore {
        saved: Rc<RefCell<Vec<AppConfig>>>,
    }

    impl ConfigStore for MockConfigStore {
        fn config_path(&self) -> PathBuf {
            PathBuf::from("mock_config.json")
        }
        fn log_path(&self) -> PathBuf {
            PathBuf::from("mock_log.txt")
        }
        fn dump_path(&self) -> PathBuf {
            PathBuf::from("mock_dump.txt")
        }
        fn load_or_create(&self) -> LoadOutcome {
            LoadOutcome::Loaded(AppConfig::default())
        }
        fn save(&self, config: &AppConfig) -> Result<(), AppError> {
            self.saved.borrow_mut().push(config.clone());
            Ok(())
        }
    }

    struct MockStartupRegistrar {
        should_fail: bool,
    }

    impl StartupRegistrar for MockStartupRegistrar {
        fn set_enabled(&self, _enabled: bool) -> Result<(), AppError> {
            if self.should_fail {
                Err(AppError::StartupRegistry("권한 거부".into()))
            } else {
                Ok(())
            }
        }
        fn sync_if_enabled(&self, _enabled: bool) {}
    }

    struct AlwaysValidVerifier;
    impl WindowIdentityVerifier for AlwaysValidVerifier {
        fn matches_identity(&self, _hwnd: isize, _pid: u32, _class: &str) -> bool {
            true
        }
    }

    #[derive(Default)]
    struct MockActionExecutor {
        restored_hwnds: RefCell<Vec<isize>>,
    }

    impl ActionExecutor for MockActionExecutor {
        fn execute_rule_action(&self, _hwnd: isize, _action: RuleAction) -> ActionResult {
            ActionResult::Executed
        }
        fn restore(&self, hwnd: isize, _original_rect: Option<WinRect>) -> ActionResult {
            self.restored_hwnds.borrow_mut().push(hwnd);
            ActionResult::Executed
        }
        fn hide_and_zero_child(&self, _hwnd: isize) -> ActionResult {
            ActionResult::Executed
        }
        fn resize_child_view(&self, _hwnd: isize, _width: i32, _height: i32) -> ActionResult {
            ActionResult::Executed
        }
    }

    #[test]
    fn failed_startup_toggle_keeps_state_consistent_and_notifies_user() {
        let saved = Rc::new(RefCell::new(Vec::new()));
        let mut ctrl = AppController::new(
            AppConfig::default(),
            Box::new(MockConfigStore {
                saved: saved.clone(),
            }),
            Box::new(MockStartupRegistrar { should_fail: true }),
        )
        .unwrap();

        let effects = ctrl.dispatch(AppCommand::ToggleStartup, &AlwaysValidVerifier);
        assert!(!ctrl.config.run_at_startup);
        assert!(saved.borrow().is_empty());
        assert!(effects
            .iter()
            .any(|e| matches!(e, CommandEffect::NotifyBalloon { is_warning: true, .. })));
        assert!(effects.contains(&CommandEffect::SyncUi));
    }

    #[test]
    fn restore_latest_emits_effect_and_executes_via_mock_executor() {
        let saved = Rc::new(RefCell::new(Vec::new()));
        let mut ctrl = AppController::new(
            AppConfig::default(),
            Box::new(MockConfigStore { saved }),
            Box::new(MockStartupRegistrar { should_fail: false }),
        )
        .unwrap();

        ctrl.tracker.record_hidden(TrackedHiddenWindow {
            hwnd: 0x555,
            pid: 10,
            process_name: "KakaoTalk".into(),
            class_name: "RichPopWnd".into(),
            title: String::new(),
            original_rect: None,
            hidden_at_secs: 1,
            is_preset: true,
            rule_name: "ad".into(),
        });

        let effects = ctrl.dispatch(AppCommand::RestoreLatest, &AlwaysValidVerifier);
        let mock_exec = MockActionExecutor::default();
        let count = execute_restore_effects(&effects, &mock_exec);
        assert_eq!(count, 1);
        assert_eq!(*mock_exec.restored_hwnds.borrow(), vec![0x555]);
        assert_eq!(ctrl.tracker.restorable_count(), 0);
    }

    #[test]
    fn kakao_toggle_updates_engine_and_saves_config() {
        let saved = Rc::new(RefCell::new(Vec::new()));
        let mut ctrl = AppController::new(
            AppConfig::default(),
            Box::new(MockConfigStore {
                saved: saved.clone(),
            }),
            Box::new(MockStartupRegistrar { should_fail: false }),
        )
        .unwrap();

        assert!(!ctrl.config.presets.kakaotalk.block_message_toast);
        let effects = ctrl.dispatch(AppCommand::ToggleKakaoMessageToast, &AlwaysValidVerifier);
        assert!(ctrl.config.presets.kakaotalk.block_message_toast);
        assert_eq!(saved.borrow().len(), 1);
        assert!(effects.contains(&CommandEffect::SyncUi));
    }
}
