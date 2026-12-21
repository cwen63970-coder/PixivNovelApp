//! Pixiv 下载器共享的 HTTP 重试、JSON 解码与流式写入。
//! 对拍 `pixiv_novel_toolkit/downloads/http.py`。

use serde_json::Value;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    /// 非 2xx 的 HTTP 状态码（不重试，与 requests raise_for_status 一致）
    Http(u16),
    /// 连接 / 超时 / 传输层错误（可重试）
    Connection(String),
    Other(String),
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            HttpError::Http(code) => write!(f, "HTTP status {code}"),
            HttpError::Connection(message) => write!(f, "connection error: {message}"),
            HttpError::Other(message) => write!(f, "{message}"),
        }
    }
}

/// 可替换的 GET 传输层：测试可注入 fake，生产用 `UreqGet`。
pub trait HttpGet: Send + Sync {
    fn get(
        &self,
        url: &str,
        headers: &[(String, String)],
        timeout_secs: u64,
    ) -> Result<Vec<u8>, HttpError>;
}

/// ureq 2 的默认同步实现（rustls）。
pub struct UreqGet;

impl HttpGet for UreqGet {
    fn get(
        &self,
        url: &str,
        headers: &[(String, String)],
        timeout_secs: u64,
    ) -> Result<Vec<u8>, HttpError> {
        // 与 requests 的 timeout=N 对齐：连接超时 + 单次读超时，
        // 而不是给整个响应体设置总截止时间（慢速大文件会被误杀）。
        let timeout = Duration::from_secs(timeout_secs.max(1));
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(timeout)
            .timeout_read(timeout)
            .timeout_write(timeout)
            .build();
        let mut request = agent.get(url);
        for (key, value) in headers {
            request = request.set(key, value);
        }
        match request.call() {
            Ok(response) => {
                let mut buf = Vec::new();
                response
                    .into_reader()
                    .read_to_end(&mut buf)
                    .map_err(|e| HttpError::Connection(e.to_string()))?;
                Ok(buf)
            }
            Err(ureq::Error::Status(code, _)) => Err(HttpError::Http(code)),
            Err(error) => Err(HttpError::Connection(error.to_string())),
        }
    }
}

/// 发起 GET 请求，并对超时、连接错误和一般请求错误有限重试。
pub fn request_with_retry(
    backend: &dyn HttpGet,
    url: &str,
    headers: &[(String, String)],
    timeout_secs: u64,
    max_retries: u32,
    retry_delay: f64,
    purpose: &str,
) -> Result<Vec<u8>, HttpError> {
    let mut last_error: Option<HttpError> = None;
    let attempts = max_retries.max(1);
    for attempt in 1..=attempts {
        match backend.get(url, headers, timeout_secs) {
            Ok(bytes) => return Ok(bytes),
            Err(error @ HttpError::Http(_)) => return Err(error),
            Err(error) => {
                if attempt < attempts {
                    eprintln!(
                        "{purpose} failed on attempt {attempt}/{attempts}: {error}. Retrying..."
                    );
                }
                last_error = Some(error);
                if attempt < attempts {
                    std::thread::sleep(Duration::from_secs_f64(retry_delay * attempt as f64));
                }
            }
        }
    }
    Err(last_error.unwrap_or_else(|| HttpError::Other("request failed".to_string())))
}

pub fn decode_json_response(bytes: &[u8], purpose: &str) -> Result<Value, String> {
    serde_json::from_slice(bytes)
        .map_err(|e| format!("Invalid JSON received during {purpose}: {e}"))
}

pub fn write_stream_response(bytes: &[u8], save_path: &Path) -> std::io::Result<()> {
    std::fs::write(save_path, bytes)
}
