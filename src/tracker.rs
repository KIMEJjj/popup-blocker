use std::collections::VecDeque;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::engine::rule::RuleAction;
use crate::error::AppError;
use crate::win32::{get_class_name, get_window_pid, is_window_valid, WinRect};

pub const MAX_LOG_ENTRIES: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackedHiddenWindow {
    pub hwnd: isize,
    pub pid: u32,
    pub process_name: String,
    pub class_name: String,
    pub title: String,
    pub original_rect: Option<WinRect>,
    pub hidden_at_secs: u64,
    pub is_preset: bool,
    pub rule_name: String,
}

#[derive(Debug, Clone)]
pub struct BlockLogEntry {
    pub timestamp_secs: u64,
    pub local_time: String,
    pub process_name: String,
    pub class_name: String,
    pub title: String,
    pub hwnd: isize,
    pub rule_name: String,
    pub action: RuleAction,
    pub dry_run: bool,
    pub note: String,
}

impl BlockLogEntry {
    pub fn format_short_line(&self) -> String {
        let mode = if self.dry_run { "[DRY] " } else { "" };
        if self.note.is_empty() {
            format!(
                "{}{} | {} | {} | {:?} ({})",
                mode, self.local_time, self.process_name, self.class_name, self.action, self.rule_name
            )
        } else {
            format!(
                "{}{} | {} | {} | {:?} ({}) - {}",
                mode,
                self.local_time,
                self.process_name,
                self.class_name,
                self.action,
                self.rule_name,
                self.note
            )
        }
    }
}

/// ISP-clean window identity verifier (only the method actually required).
pub trait WindowIdentityVerifier {
    fn matches_identity(&self, hwnd: isize, expected_pid: u32, expected_class: &str) -> bool;
}

#[derive(Debug, Default, Clone, Copy)]
pub struct LiveWindowVerifier;

impl WindowIdentityVerifier for LiveWindowVerifier {
    fn matches_identity(&self, hwnd: isize, expected_pid: u32, expected_class: &str) -> bool {
        if !is_window_valid(hwnd) {
            return false;
        }
        if get_window_pid(hwnd) != expected_pid {
            return false;
        }
        get_class_name(hwnd) == expected_class
    }
}

#[derive(Default)]
pub struct HiddenWindowTracker {
    hidden: Vec<TrackedHiddenWindow>,
    logs: VecDeque<BlockLogEntry>,
    total_blocked_count: u64,
    log_revision: u64,
}

impl HiddenWindowTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn total_blocked_count(&self) -> u64 {
        self.total_blocked_count
    }

    pub fn restorable_count(&self) -> usize {
        self.hidden.len()
    }

    pub fn log_revision(&self) -> u64 {
        self.log_revision
    }

    pub fn logs(&self) -> &VecDeque<BlockLogEntry> {
        &self.logs
    }

    /// Snapshot of `(hwnd, pid, class_name)` so Win32 verification can run outside a RefCell borrow.
    pub fn hidden_identities_snapshot(&self) -> Vec<(isize, u32, String)> {
        self.hidden
            .iter()
            .map(|h| (h.hwnd, h.pid, h.class_name.clone()))
            .collect()
    }

    pub fn remove_dead_hwids(&mut self, dead_hwids: &[isize]) {
        if dead_hwids.is_empty() {
            return;
        }
        self.hidden.retain(|h| !dead_hwids.contains(&h.hwnd));
    }

    pub fn record_hidden(&mut self, entry: TrackedHiddenWindow) {
        if self
            .hidden
            .iter()
            .any(|h| h.hwnd == entry.hwnd && h.pid == entry.pid)
        {
            return;
        }
        self.hidden.push(entry);
    }

    pub fn record_log(&mut self, entry: BlockLogEntry) {
        if !entry.dry_run {
            self.total_blocked_count += 1;
        }
        if self.logs.len() >= MAX_LOG_ENTRIES {
            self.logs.pop_front();
        }
        self.logs.push_back(entry);
        self.log_revision = self.log_revision.wrapping_add(1);
    }

    /// Removes entries whose HWNDs have been destroyed or recycled.
    pub fn prune_dead<V: WindowIdentityVerifier>(&mut self, verifier: &V) {
        self.hidden
            .retain(|h| verifier.matches_identity(h.hwnd, h.pid, &h.class_name));
    }

    /// Pops the most recently hidden window that still passes `(HWND, PID, ClassName)` verification.
    pub fn pop_latest_verified<V: WindowIdentityVerifier>(
        &mut self,
        verifier: &V,
    ) -> Option<TrackedHiddenWindow> {
        while let Some(item) = self.hidden.pop() {
            if verifier.matches_identity(item.hwnd, item.pid, &item.class_name) {
                return Some(item);
            }
        }
        None
    }

    /// Drains all currently tracked windows that pass `(HWND, PID, ClassName)` verification.
    pub fn drain_all_verified<V: WindowIdentityVerifier>(
        &mut self,
        verifier: &V,
        user_rules_only: bool,
    ) -> Vec<TrackedHiddenWindow> {
        let mut to_restore = Vec::new();
        let mut kept = Vec::new();
        for item in self.hidden.drain(..) {
            if user_rules_only && item.is_preset {
                if verifier.matches_identity(item.hwnd, item.pid, &item.class_name) {
                    kept.push(item);
                }
                continue;
            }
            if verifier.matches_identity(item.hwnd, item.pid, &item.class_name) {
                to_restore.push(item);
            }
        }
        self.hidden = kept;
        to_restore
    }

    /// Writes recent block logs with UTF-8 BOM so Notepad displays Korean text cleanly.
    pub fn write_log_file(&self, path: &Path) -> Result<(), AppError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| AppError::Io(e.to_string()))?;
        }
        let mut out = String::with_capacity(128 + self.logs.len() * 120);
        out.push_str("\u{feff}[PopupBlocker 최근 차단 로그]\r\n");
        if self.logs.is_empty() {
            out.push_str("(기록된 차단 로그가 없습니다)\r\n");
        } else {
            for entry in self.logs.iter().rev() {
                let mode = if entry.dry_run { "[DRY-RUN] " } else { "" };
                out.push_str(&format!(
                    "{}[{}] proc={} class={} title=\"{}\" hwnd=0x{:X} rule=\"{}\" action={:?} {}\r\n",
                    mode,
                    entry.local_time,
                    entry.process_name,
                    entry.class_name,
                    entry.title,
                    entry.hwnd,
                    entry.rule_name,
                    entry.action,
                    entry.note
                ));
            }
        }
        fs::write(path, out).map_err(|e| AppError::Io(e.to_string()))
    }
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct FakeVerifier {
        live: HashMap<isize, (u32, String)>,
    }

    impl WindowIdentityVerifier for FakeVerifier {
        fn matches_identity(&self, hwnd: isize, expected_pid: u32, expected_class: &str) -> bool {
            self.live
                .get(&hwnd)
                .map(|(p, c)| *p == expected_pid && c == expected_class)
                .unwrap_or(false)
        }
    }

    #[test]
    fn rejects_recycled_hwnd_with_mismatched_pid_or_class() {
        let mut tracker = HiddenWindowTracker::new();
        tracker.record_hidden(TrackedHiddenWindow {
            hwnd: 0x100,
            pid: 111,
            process_name: "KakaoTalk".into(),
            class_name: "RichPopWnd".into(),
            title: "".into(),
            original_rect: None,
            hidden_at_secs: 1,
            is_preset: true,
            rule_name: "ad".into(),
        });
        tracker.record_hidden(TrackedHiddenWindow {
            hwnd: 0x200,
            pid: 222,
            process_name: "DemoApp".into(),
            class_name: "PopupWnd".into(),
            title: "Update".into(),
            original_rect: None,
            hidden_at_secs: 2,
            is_preset: false,
            rule_name: "user-rule".into(),
        });

        let mut live = HashMap::new();
        live.insert(0x100, (111, "RichPopWnd".to_string()));
        live.insert(0x200, (999, "Notepad".to_string()));
        let verifier = FakeVerifier { live };

        let latest = tracker.pop_latest_verified(&verifier).unwrap();
        assert_eq!(latest.hwnd, 0x100);
        assert_eq!(tracker.restorable_count(), 0);
    }

    #[test]
    fn drain_user_rules_only_keeps_preset_entries() {
        let mut tracker = HiddenWindowTracker::new();
        tracker.record_hidden(TrackedHiddenWindow {
            hwnd: 0x10,
            pid: 1,
            process_name: "KakaoTalk".into(),
            class_name: "RichPopWnd".into(),
            title: "".into(),
            original_rect: None,
            hidden_at_secs: 1,
            is_preset: true,
            rule_name: "preset".into(),
        });
        tracker.record_hidden(TrackedHiddenWindow {
            hwnd: 0x20,
            pid: 2,
            process_name: "Demo".into(),
            class_name: "Popup".into(),
            title: "".into(),
            original_rect: None,
            hidden_at_secs: 2,
            is_preset: false,
            rule_name: "custom".into(),
        });

        let mut live = HashMap::new();
        live.insert(0x10, (1, "RichPopWnd".to_string()));
        live.insert(0x20, (2, "Popup".to_string()));
        let verifier = FakeVerifier { live };

        let drained = tracker.drain_all_verified(&verifier, true);
        assert_eq!(drained.len(), 1);
        assert_eq!(drained[0].hwnd, 0x20);
        assert_eq!(tracker.restorable_count(), 1);
    }

    #[test]
    fn increments_log_revision_on_record_log() {
        let mut tracker = HiddenWindowTracker::new();
        assert_eq!(tracker.log_revision(), 0);
        tracker.record_log(BlockLogEntry {
            timestamp_secs: 1,
            local_time: "20:00:00".into(),
            process_name: "KakaoTalk".into(),
            class_name: "RichPopWnd".into(),
            title: "".into(),
            hwnd: 0x10,
            rule_name: "ad".into(),
            action: RuleAction::Hide,
            dry_run: false,
            note: String::new(),
        });
        assert_eq!(tracker.log_revision(), 1);
        assert_eq!(tracker.total_blocked_count(), 1);
    }
}
