//! 极简文件日志：对拍 Python logging.FileHandler 的 `HH:MM:SS  消息` 行格式。
//! Kotlin 侧每 ~700ms 读文件尾部显示进度。

use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

static SINK: OnceLock<Mutex<Option<std::fs::File>>> = OnceLock::new();

fn now_hm_s() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Android/Linux 使用本地时区，与 Python logging 的 asctime 一致。
    #[cfg(unix)]
    {
        let timestamp = secs as libc::time_t;
        let mut tm = std::mem::MaybeUninit::<libc::tm>::uninit();
        let ptr = unsafe { libc::localtime_r(&timestamp, tm.as_mut_ptr()) };
        if !ptr.is_null() {
            let tm = unsafe { tm.assume_init() };
            return format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec);
        }
    }
    let h = (secs / 3600) % 24;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

/// 开启本次运行的日志文件（清空重写，与 Python logging.FileHandler(mode="w") 一致）。
pub fn start(path: &str) {
    let sink = SINK.get_or_init(|| Mutex::new(None));
    let mut guard = sink.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if path.is_empty() {
        *guard = None;
        return;
    }
    if let Some(parent) = std::path::Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    *guard = std::fs::File::create(path).ok();
}

/// 写一行日志；未 start 时静默忽略。
pub fn info(message: &str) {
    if let Some(sink) = SINK.get() {
        if let Ok(mut guard) = sink.lock() {
            if let Some(file) = guard.as_mut() {
                let _ = writeln!(file, "{}  {}", now_hm_s(), message);
            }
        }
    }
}
