//! 单章小说请求、媒体本地化与正文落盘流程。
//! 对拍 `pixiv_novel_toolkit/downloads/novel_flow.py`。

use crate::chapters::splitting::build_chapter_filename;
use crate::downloads::endpoints::novel_detail_url;
use crate::downloads::novel::{
    localize_embedded_images, localize_referenced_images, parse_novel_payload,
};
use crate::downloads::parsing::{clean_filename, is_truthy};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct DownloadedNovel {
    pub filepath: PathBuf,
    pub title: String,
    pub formatted_time: String,
    pub word_count: i64,
    pub description: String,
}

pub fn fetch_and_save_novel(
    novel_id: &str,
    chapter_num: &str,
    chapters_dir: &Path,
    image_folder: &Path,
    request_json: &mut dyn FnMut(&str, u64, &str) -> Result<Value, String>,
    download_image: &mut dyn FnMut(&str, &Path) -> bool,
) -> Result<DownloadedNovel, String> {
    let data = request_json(&novel_detail_url(novel_id), 25, "novel metadata request")?;
    if data.get("error").map(is_truthy).unwrap_or(false) {
        return Err(data
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("novel api error")
            .to_string());
    }
    if data
        .get("body")
        .and_then(|body| body.get("content"))
        .and_then(Value::as_str)
        .is_none()
    {
        return Err("novel api response missing body.content".to_string());
    }
    let novel = parse_novel_payload(&data);
    let mut content = localize_embedded_images(
        &novel.content,
        &novel.embedded_images,
        chapter_num,
        image_folder,
        download_image,
    );
    content = localize_referenced_images(
        &content,
        chapter_num,
        image_folder,
        request_json,
        download_image,
    );

    let safe_title = clean_filename(&novel.title);
    let filepath = chapters_dir.join(build_chapter_filename(chapter_num, &safe_title, ".txt"));
    std::fs::write(&filepath, content).map_err(|e| e.to_string())?;

    Ok(DownloadedNovel {
        filepath,
        title: novel.title,
        formatted_time: novel.formatted_time,
        word_count: novel.word_count,
        description: novel.description,
    })
}
