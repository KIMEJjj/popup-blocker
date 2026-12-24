pub mod diagnostic;
pub mod hook;
pub mod inspector;

use std::cell::RefCell;

use crate::app::controller::AppController;
use crate::engine::rule::RuleAction;
use crate::engine::rule_engine::Decision;
use crate::engine::window_info::WindowInfo;
use crate::tracker::{
    now_unix_secs, BlockLogEntry, LiveWindowVerifier, TrackedHiddenWindow, WindowIdentityVerifier,
};
use crate::win32::actions::{
    capture_restorable_rect, ActionExecutor, ActionResult, Win32ActionExecutor,
};
use crate::win32::{
    enum_child_windows, enum_top_level_windows, get_class_name, get_client_rect,
    get_local_time_hms, get_window_pid, get_window_rect, is_window_valid, is_window_visible,
};

use self::inspector::{build_child_info, build_top_level_info, collect_child_snapshots};

thread_local! {
    static CONTROLLER: RefCell<Option<AppController>> = const { RefCell::new(None) };
}

pub fn init_thread_controller(controller: AppController) {
    CONTROLLER.with(|cell| {
        *cell.borrow_mut() = Some(controller);
    });
}

pub fn with_controller<R>(f: impl FnOnce(&mut AppController) -> R) -> Option<R> {
    CONTROLLER.with(|cell| {
        let mut borrow = cell.try_borrow_mut().ok()?;
        let ctrl = borrow.as_mut()?;
        Some(f(ctrl))
    })
}

pub fn clear_thread_controller() -> Option<AppController> {
    CONTROLLER.with(|cell| cell.borrow_mut().take())
}

pub fn handle_movesize_end(hwnd: isize) {
    let pid = get_window_pid(hwnd);
    if pid == 0 {
        return;
    }

    // Fast class check before any cross-process text/child queries.
    let class_name = get_class_name(hwnd);

    let candidate_proc = with_controller(|c| {
        if c.is_paused() {
            return None;
        }
        let proc_name = c.process_cache.get_process_name_ref(pid)?;
        if c.engine.has_layout_preset_for(proc_name, &class_name) {
            Some(proc_name.to_owned())
        } else {
            None
        }
    })
    .flatten();

    let Some(proc_name) = candidate_proc else {
        return;
    };

    let info = build_top_level_info(hwnd, pid, proc_name, true);
    execute_layout_presets_for_window(&info, &Win32ActionExecutor);
}

/// Evaluates a single top-level window with a zero-allocation fast path for non-target processes.
/// Never holds a `RefCell` borrow across Win32 action calls.
pub fn evaluate_and_act_on_top_level(hwnd: isize) {
    if !is_window_valid(hwnd) || !is_window_visible(hwnd) {
        return;
    }

    // Skip 0x0 incomplete windows during CREATE; they will be re-evaluated on SHOW.
    let Some(rect) = get_window_rect(hwnd) else {
        return;
    };
    if rect.width() == 0 && rect.height() == 0 {
        return;
    }

    let pid = get_window_pid(hwnd);
    if pid == 0 {
        return;
    }

    // Zero-allocation fast path: check target process using `&str` reference inside borrow.
    let matched_target = with_controller(|c| {
        if c.is_paused() {
            return None;
        }
        let proc_name = c.process_cache.get_process_name_ref(pid)?;
        if !c.engine.is_target_process(proc_name) {
            return None;
        }
        let needs_children = c.engine.needs_child_classes(proc_name);
        Some((proc_name.to_owned(), needs_children))
    })
    .flatten();

    let Some((proc_name, needs_children)) = matched_target else {
        return;
    };

    // Build WindowInfo outside of CONTROLLER borrow.
    let info = build_top_level_info(hwnd, pid, proc_name, needs_children);

    // Evaluate decision inside a short borrow, then drop borrow before executing Win32 actions.
    let eval = with_controller(|c| (c.engine.evaluate(&info), c.config.dry_run));
    let Some((decision, dry_run)) = eval else {
        return;
    };

    if let Decision::Block {
        rule_name,
        action,
        is_preset,
    } = decision
    {
        apply_block_decision(
            &info,
            &rule_name,
            action,
            is_preset,
            dry_run,
            &Win32ActionExecutor,
        );
    }
}

fn apply_block_decision<E: ActionExecutor>(
    info: &WindowInfo,
    rule_name: &str,
    action: RuleAction,
    is_preset: bool,
    dry_run: bool,
    executor: &E,
) {
    let original_rect = capture_restorable_rect(info.hwnd);

    let (result, note) = if dry_run {
        (
            ActionResult::Executed,
            "(Dry-Run: 실제 숨김 안 함)".to_string(),
        )
    } else {
        if action == RuleAction::Allow {
            return;
        }
        let res = executor.execute_rule_action(info.hwnd, action);
        let note = match res {
            ActionResult::Executed => String::new(),
            ActionResult::AccessDenied => "권한 부족(관리자 권한 앱)".to_string(),
            ActionResult::Failed(code) => format!("Win32 오류 (code {})", code),
        };
        (res, note)
    };

    let local_time = get_local_time_hms();
    let ts = now_unix_secs();

    with_controller(|c| {
        if !dry_run
            && result == ActionResult::Executed
            && matches!(action, RuleAction::Hide | RuleAction::MoveOffscreen)
        {
            c.tracker.record_hidden(TrackedHiddenWindow {
                hwnd: info.hwnd,
                pid: info.pid,
                process_name: info.process_name.clone(),
                class_name: info.class_name.clone(),
                title: info.title.clone(),
                original_rect,
                hidden_at_secs: ts,
                is_preset,
                rule_name: rule_name.to_string(),
            });
        }
        c.tracker.record_log(BlockLogEntry {
            timestamp_secs: ts,
            local_time,
            process_name: info.process_name.clone(),
            class_name: info.class_name.clone(),
            title: info.title.clone(),
            hwnd: info.hwnd,
            rule_name: rule_name.to_string(),
            action,
            dry_run,
            note,
        });
    });
}

/// Low-frequency conditional sweep: verifies dead HWNDs outside borrows and sweeps active targets.
pub fn run_periodic_sweep() {
    // 1. Prune dead HWNDs using snapshot outside of CONTROLLER borrow (FFI boundary consistency).
    let tracked_snapshot =
        with_controller(|c| c.tracker.hidden_identities_snapshot()).unwrap_or_default();
    if !tracked_snapshot.is_empty() {
        let dead: Vec<isize> = tracked_snapshot
            .into_iter()
            .filter(|(hwnd, pid, cls)| !LiveWindowVerifier.matches_identity(*hwnd, *pid, cls))
            .map(|(hwnd, _, _)| hwnd)
            .collect();
        if !dead.is_empty() {
            with_controller(|c| c.tracker.remove_dead_hwids(&dead));
        }
    }

    let sweep_meta = with_controller(|c| {
        if c.is_paused() || !c.engine.has_any_active_target() {
            return None;
        }
        Some((c.engine.has_active_child_rules(), c.config.dry_run))
    })
    .flatten();

    let Some((has_child_rules, dry_run)) = sweep_meta else {
        return;
    };

    let top_windows = enum_top_level_windows();
    for hwnd in top_windows {
        if !is_window_visible(hwnd) {
            continue;
        }
        let pid = get_window_pid(hwnd);
        if pid == 0 {
            continue;
        }

        // Zero-allocation check on non-target processes.
        let matched = with_controller(|c| {
            let proc_name = c.process_cache.get_process_name_ref(pid)?;
            if !c.engine.is_target_process(proc_name) {
                return None;
            }
            let needs_children = c.engine.needs_child_classes(proc_name);
            Some((proc_name.to_owned(), needs_children))
        })
        .flatten();

        let Some((proc_name, needs_children)) = matched else {
            continue;
        };

        let info = build_top_level_info(hwnd, pid, proc_name.clone(), needs_children);

        // 1. Top-level rules & presets
        let decision = with_controller(|c| c.engine.evaluate(&info));
        if let Some(Decision::Block {
            rule_name,
            action,
            is_preset,
        }) = decision
        {
            apply_block_decision(
                &info,
                &rule_name,
                action,
                is_preset,
                dry_run,
                &Win32ActionExecutor,
            );
            continue;
        }

        // 2. Registered OCP LayoutPresets (e.g., KakaoTalk bottom banner collapse)
        execute_layout_presets_for_window(&info, &Win32ActionExecutor);

        // 3. Scope::Child user rules if any are active
        if has_child_rules {
            let children = enum_child_windows(hwnd);
            for child_hwnd in children {
                if !is_window_visible(child_hwnd) {
                    continue;
                }
                let child_info = build_child_info(
                    child_hwnd,
                    pid,
                    &proc_name,
                    hwnd,
                    &info.class_name,
                    &info.title,
                );
                let child_decision = with_controller(|c| c.engine.evaluate(&child_info));
                if let Some(Decision::Block {
                    rule_name,
                    action,
                    is_preset,
                }) = child_decision
                {
                    apply_block_decision(
                        &child_info,
                        &rule_name,
                        action,
                        is_preset,
                        dry_run,
                        &Win32ActionExecutor,
                    );
                }
            }
        }
    }
}

fn execute_layout_presets_for_window<E: ActionExecutor>(info: &WindowInfo, executor: &E) {
    let should_collect = with_controller(|c| {
        if c.config.dry_run {
            return false;
        }
        c.engine
            .layout_presets()
            .iter()
            .any(|lp| lp.is_enabled() && lp.is_target_window(info))
    })
    .unwrap_or(false);

    if !should_collect {
        return;
    }

    let Some(parent_client) = get_client_rect(info.hwnd) else {
        return;
    };
    let snapshots = collect_child_snapshots(info.hwnd);

    let plans = with_controller(|c| {
        c.engine
            .layout_presets()
            .iter()
            .filter(|lp| lp.is_enabled() && lp.is_target_window(info))
            .filter_map(|lp| lp.plan_layout(parent_client, &snapshots))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();

    for plan in plans {
        for banner_hwnd in plan.hide_and_zero_children {
            let _ = executor.hide_and_zero_child(banner_hwnd);
        }
        if let Some((view_hwnd, w, h)) = plan.resize_child_view {
            let _ = executor.resize_child_view(view_hwnd, w, h);
        }
    }
}
