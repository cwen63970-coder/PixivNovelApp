//! 单章小说响应与封面、正文插图的解析和本地化。
//! 对拍 `pixiv_novel_toolkit/downloads/novel.py`。

use crate::downloads::parsing::clean_html;
use crate::downloads::paths::build_cover_file;
use regex::Regex;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub static PIXIV_IMAGE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[pixivimage:(\d+)\]").unwrap());

const SUPPORTED_COVER_EXTENSIONS: [&str; 5] = [".jpg", ".jpeg", ".png", ".gif", ".webp"];

pub fn select_cover_url(overview: &Value) -> Option<String> {
    let urls = overview.get("cover")?.get("urls")?;
    for key in ["original", "480mw", "1200x1200", "240x480"] {
        if let Some(v) = urls.get(key) {
            if let Some(s) = v.as_str() {
                if !s.is_empty() {
                    return Some(s.to_string());
                }
            }
        }
    }
    None
}

pub fn cover_extension(cover_url: &str) -> String {
    let path_part = cover_url.split('?').next().unwrap_or("");
    let ext = Path::new(path_part)
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| format!(".{}", s.to_lowercase()))
        .unwrap_or_default();
    if SUPPORTED_COVER_EXTENSIONS.contains(&ext.as_str()) {
        ext
    } else {
        ".jpg".to_string()
    }
}

pub fn save_series_cover(
    overview: &Value,
    work_dir: &Path,
    download_image: &mut dyn FnMut(&str, &Path) -> bool,
    log: Option<&dyn Fn(&str)>,
) -> Option<PathBuf> {
    let cover_url = select_cover_url(overview)?;
    let existing = crate::downloads::paths::find_existing_cover(work_dir);
    if let Some(existing) = existing {
        if let Some(log) = log {
            log(&format!(
                "Cover image already exists. Skipping download: {}",
                existing.display()
            ));
        }
        return Some(existing);
    }
    let cover_file = build_cover_file(work_dir, &cover_extension(&cover_url));
    if let Some(log) = log {
        log(&format!("Downloading series cover image: {cover_url}"));
    }
    if download_image(&cover_url, &cover_file) {
        Some(cover_file)
    } else {
        None
    }
}

#[derive(Debug, Clone)]
pub struct NovelPayload {
    pub title: String,
    pub content: String,
    pub description: String,
    pub formatted_time: String,
    pub word_count: i64,
    pub embedded_images: Value,
}

pub fn parse_novel_payload(data: &Value) -> NovelPayload {
    let body = &data["body"];
    let content = body
        .get("content")
        .and_then(Value::as_str)
        .unwrap_or("")
        .replace("[newpage]", "\n\n");
    let raw_time = body
        .get("createDate")
        .and_then(Value::as_str)
        .unwrap_or("未知时间")
        .to_string();
    let formatted_time = if raw_time == "未知时间" {
        raw_time.clone()
    } else {
        raw_time.replace('T', " ").chars().take(19).collect()
    };
    let word_count = body
        .get("textCount")
        .and_then(Value::as_i64)
        .unwrap_or_else(|| content.chars().count() as i64);
    NovelPayload {
        title: body
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
        content,
        description: clean_html(
            body.get("description")
                .and_then(Value::as_str)
                .unwrap_or(""),
        ),
        formatted_time,
        word_count,
        embedded_images: body
            .get("textEmbeddedImages")
            .cloned()
            .unwrap_or(Value::Null),
    }
}

fn image_suffix(image_url: &str) -> String {
    image_url.rsplit('.').next().unwrap_or("").to_string()
}

pub fn localize_embedded_images(
    content: &str,
    embedded_images: &Value,
    chapter_num: &str,
    image_folder: &Path,
    download_image: &mut dyn FnMut(&str, &Path) -> bool,
) -> String {
    let mut result = content.to_string();
    if let Some(map) = embedded_images.as_object() {
        for (image_id, image_info) in map {
            let image_url = image_info
                .get("urls")
                .and_then(|u| u.get("original"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if image_url.is_empty() {
                continue;
            }
            let image_name = format!("ch{chapter_num}_up_{image_id}.{}", image_suffix(image_url));
            if download_image(image_url, &image_folder.join(&image_name)) {
                result = result.replace(
                    &format!("[uploadedimage:{image_id}]"),
                    &format!("\n\n【插图: {image_name}】\n\n"),
                );
            }
        }
    }
    result
}

pub fn localize_referenced_images(
    content: &str,
    chapter_num: &str,
    image_folder: &Path,
    request_json: &mut dyn FnMut(&str, u64, &str) -> Result<Value, String>,
    download_image: &mut dyn FnMut(&str, &Path) -> bool,
) -> String {
    let mut result = content.to_string();
    let ids: Vec<String> = PIXIV_IMAGE_RE
        .captures_iter(content)
        .map(|c| c.get(1).unwrap().as_str().to_string())
        .collect();
    for image_id in ids {
        let api_url = crate::downloads::endpoints::illustration_detail_url(&image_id);
        let response = match request_json(&api_url, 20, "illustration metadata request") {
            Ok(value) => value,
            Err(_) => {
                result = result.replace(
                    &format!("[pixivimage:{image_id}]"),
                    &format!("\n\n【插图获取失败: 原图 {image_id} 请求超时或网络异常】\n\n"),
                );
                continue;
            }
        };
        let is_error = response
            .get("error")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if !is_error {
            if let Some(image_url) = response
                .get("body")
                .and_then(|b| b.get("urls"))
                .and_then(|u| u.get("original"))
                .and_then(Value::as_str)
            {
                let image_name =
                    format!("ch{chapter_num}_pid_{image_id}.{}", image_suffix(image_url));
                if download_image(image_url, &image_folder.join(&image_name)) {
                    result = result.replace(
                        &format!("[pixivimage:{image_id}]"),
                        &format!("\n\n【插图: {image_name}】\n\n"),
                    );
                }
            }
        } else {
            result = result.replace(
                &format!("[pixivimage:{image_id}]"),
                &format!("\n\n【插图失效: 原图 {image_id} 已删除】\n\n"),
            );
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_parse_and_cover() {
        let v: Value = serde_json::from_str(
            r#"{"body":{"title":"标题","content":"a[newpage]b","description":"x<br/>y","createDate":"2024-01-02T03:04:05.6","textCount":12,"textEmbeddedImages":{}}}"#,
        )
        .unwrap();
        let p = parse_novel_payload(&v);
        assert_eq!(p.content, "a\n\nb");
        assert_eq!(p.word_count, 12);
        assert_eq!(p.formatted_time, "2024-01-02 03:04:05");
        assert_eq!(cover_extension("https://x/a.JPG?x=1"), ".jpg");
    }
}
