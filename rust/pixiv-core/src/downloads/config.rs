//! 下载器默认参数、请求头与 Cookie 文件读取。
//! 对拍 `pixiv_novel_toolkit/downloads/config.py`。

use std::path::Path;

pub const DEFAULT_REQUEST_TIMEOUT: u64 = 20;
pub const DEFAULT_MAX_RETRIES: u32 = 3;
pub const DEFAULT_RETRY_DELAY: f64 = 2.0;
pub const DEFAULT_CHAPTER_DELAY: f64 = 1.5;

pub fn default_headers() -> Vec<(String, String)> {
    vec![
        (
            "User-Agent".to_string(),
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36".to_string(),
        ),
        ("Referer".to_string(), "https://www.pixiv.net/".to_string()),
        ("Accept-Language".to_string(), "zh-CN,zh;q=0.9".to_string()),
    ]
}

/// 为单个下载器实例创建独立请求头，并按需附加登录 Cookie。
pub fn build_request_headers(cookie: &str) -> Vec<(String, String)> {
    let mut headers = default_headers();
    if !cookie.is_empty() {
        headers.push(("Cookie".to_string(), cookie.to_string()));
    }
    headers
}

/// 读取并清理 Cookie；文件缺失时警告并返回空字符串。
pub fn load_cookie_file(cookie_file: &Path, warn: Option<&dyn Fn(&str)>) -> String {
    if !cookie_file.exists() {
        if let Some(warn) = warn {
            warn(&format!("Cookie file not found: {}", cookie_file.display()));
        }
        return String::new();
    }
    std::fs::read_to_string(cookie_file)
        .map(|s| s.trim().to_string())
        .unwrap_or_default()
}
