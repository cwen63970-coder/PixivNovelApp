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
    let h = (secs / 3600) % 24;
    let m = (secs / 60) % 60;
    let s = secs % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

/// 开启本次运行的日志文件（清空重写，与 Python logging.FileHandler(mode="w") 一致）。
pub fn start(path: &str) {
    let sink = SINK.get_or_init(|| Mutex::new(None));
    let mut guard = sink.lock().unwrap();
    if path.is_empty() {
        *guard = None;
    } else {
        *guard = std::fs::File::create(path).ok();
    }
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
