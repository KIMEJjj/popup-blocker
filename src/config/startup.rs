use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_SZ,
};

use crate::error::AppError;
use crate::win32::{from_wide_slice, to_wide_null};

const RUN_KEY_PATH: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE_NAME: &str = "PopupBlocker";

/// DIP abstraction for Windows startup registration (`HKCU\...\Run`).
pub trait StartupRegistrar {
    fn set_enabled(&self, enabled: bool) -> Result<(), AppError>;
    fn sync_if_enabled(&self, enabled: bool);
}

#[derive(Debug, Default, Clone, Copy)]
pub struct RegistryStartupRegistrar;

impl StartupRegistrar for RegistryStartupRegistrar {
    fn set_enabled(&self, enabled: bool) -> Result<(), AppError> {
        set_run_at_startup(enabled)
    }

    fn sync_if_enabled(&self, enabled: bool) {
        sync_startup_registration_if_enabled(enabled);
    }
}

/// Builds the quoted startup command line for `HKCU\...\Run`.
pub fn format_startup_command(exe_path: &Path) -> String {
    format!("\"{}\" --minimized", exe_path.to_string_lossy())
}

pub fn set_run_at_startup(enabled: bool) -> Result<(), AppError> {
    let exe = std::env::current_exe()
        .map_err(|e| AppError::StartupRegistry(format!("실행 파일 경로 조회 실패: {}", e)))?;
    let cmd = format_startup_command(&exe);

    unsafe {
        let subkey = to_wide_null(RUN_KEY_PATH);
        let value_name = to_wide_null(RUN_VALUE_NAME);
        let mut hkey = null_mut();
        let status = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE | KEY_QUERY_VALUE,
            &mut hkey,
        );
        if status != 0 {
            return Err(AppError::StartupRegistry(format!(
                "레지스트리 키 열기 실패 (code {})",
                status
            )));
        }

        let res = if enabled {
            let wide_cmd = to_wide_null(&cmd);
            // cbData MUST be byte count including trailing UTF-16 NUL terminator.
            let byte_len = (wide_cmd.len() * std::mem::size_of::<u16>()) as u32;
            let s = RegSetValueExW(
                hkey,
                value_name.as_ptr(),
                0,
                REG_SZ,
                wide_cmd.as_ptr() as *const u8,
                byte_len,
            );
            if s == 0 {
                Ok(())
            } else {
                Err(AppError::StartupRegistry(format!(
                    "자동 실행 등록 실패 (code {})",
                    s
                )))
            }
        } else {
            let s = RegDeleteValueW(hkey, value_name.as_ptr());
            if s == 0 || s == 2 {
                Ok(())
            } else {
                Err(AppError::StartupRegistry(format!(
                    "자동 실행 해제 실패 (code {})",
                    s
                )))
            }
        };

        RegCloseKey(hkey);
        res
    }
}

/// Self-healing check: if `run_at_startup` is true, verify the registry path matches current exe.
pub fn sync_startup_registration_if_enabled(enabled: bool) {
    if !enabled {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let expected = format_startup_command(&exe);
    let current = query_startup_command();
    if current.as_deref() != Some(expected.as_str()) {
        let _ = set_run_at_startup(true);
    }
}

fn query_startup_command() -> Option<String> {
    unsafe {
        let subkey = to_wide_null(RUN_KEY_PATH);
        let value_name = to_wide_null(RUN_VALUE_NAME);
        let mut hkey = null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_QUERY_VALUE,
            &mut hkey,
        ) != 0
        {
            return None;
        }
        let mut buf = [0u16; 1024];
        let mut byte_len = (buf.len() * std::mem::size_of::<u16>()) as u32;
        let mut reg_type = 0u32;
        let status = RegQueryValueExW(
            hkey,
            value_name.as_ptr(),
            null(),
            &mut reg_type,
            buf.as_mut_ptr() as *mut u8,
            &mut byte_len,
        );
        RegCloseKey(hkey);
        if status != 0 || reg_type != REG_SZ {
            return None;
        }
        let u16_len = (byte_len as usize / 2).min(buf.len());
        Some(from_wide_slice(&buf[..u16_len]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn formats_quoted_startup_command_for_korean_paths() {
        let path = PathBuf::from(r"d:\프로그래밍\프로젝트\팝업창\popup-blocker.exe");
        assert_eq!(
            format_startup_command(&path),
            "\"d:\\프로그래밍\\프로젝트\\팝업창\\popup-blocker.exe\" --minimized"
        );
    }
}
