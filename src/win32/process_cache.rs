use std::collections::HashMap;
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};

use super::{from_wide_slice, OwnedHandle};

const PROCESS_CACHE_TTL: Duration = Duration::from_secs(4);
const MAX_CACHE_ENTRIES: usize = 512;

/// Short-TTL PID -> process stem (without `.exe`) cache with negative caching.
pub struct ProcessNameCache {
    entries: HashMap<u32, (Option<String>, Instant)>,
}

impl Default for ProcessNameCache {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessNameCache {
    pub fn new() -> Self {
        Self {
            entries: HashMap::with_capacity(64),
        }
    }

    /// Zero-allocation lookup on cache hit — avoids cloning `String` for non-target processes.
    pub fn get_process_name_ref(&mut self, pid: u32) -> Option<&str> {
        if pid == 0 {
            return None;
        }
        let now = Instant::now();
        let needs_refresh = match self.entries.get(&pid) {
            Some((_, expires)) => *expires <= now,
            None => true,
        };

        if needs_refresh {
            if self.entries.len() >= MAX_CACHE_ENTRIES {
                self.entries.retain(|_, (_, exp)| *exp > now);
            }
            let resolved = query_process_name(pid);
            self.entries.insert(pid, (resolved, now + PROCESS_CACHE_TTL));
        }

        self.entries
            .get(&pid)
            .and_then(|(opt, _)| opt.as_deref())
    }

    pub fn get_process_name(&mut self, pid: u32) -> Option<String> {
        self.get_process_name_ref(pid).map(str::to_owned)
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

fn query_process_name(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let handle = OwnedHandle(h);
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle.0, 0, buf.as_mut_ptr(), &mut size);
        if ok == 0 || size == 0 {
            return None;
        }
        let full_path = from_wide_slice(&buf[..(size as usize).min(buf.len())]);
        extract_process_stem(&full_path)
    }
}

pub fn extract_process_stem(full_path: &str) -> Option<String> {
    let file_name = full_path.rsplit(['\\', '/']).next()?;
    if file_name.is_empty() {
        return None;
    }
    let stem = if file_name.len() > 4 && file_name[file_name.len() - 4..].eq_ignore_ascii_case(".exe")
    {
        &file_name[..file_name.len() - 4]
    } else {
        file_name
    };
    Some(stem.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_stem_case_insensitively() {
        assert_eq!(
            extract_process_stem(r"C:\Program Files (x86)\Kakao\KakaoTalk\KakaoTalk.exe"),
            Some("KakaoTalk".to_string())
        );
        assert_eq!(
            extract_process_stem(r"C:\Tools\MyApp.ExE"),
            Some("MyApp".to_string())
        );
        assert_eq!(extract_process_stem("notepad"), Some("notepad".to_string()));
    }
}
