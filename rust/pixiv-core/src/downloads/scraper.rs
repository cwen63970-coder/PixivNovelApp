//! Pixiv 下载器（`PixivNovelScraper`）的 Rust 移植。
//! 对拍 `pixiv_novel_toolkit/downloads/scraper.py`。

use crate::downloads::endpoints::novel_detail_url;
use crate::downloads::http::{decode_json_response, request_with_retry, HttpGet, UreqGet};
use crate::downloads::indexes::{
    regenerate_summary, save_chapter_record, save_metadata_record, sum_word_count_from_metadata,
    update_series_catalog as write_series_catalog,
};
use crate::downloads::novel::{
    localize_embedded_images, localize_referenced_images, parse_novel_payload, save_series_cover,
};
use crate::downloads::parsing::{
    clean_filename, is_truthy, parse_chapter_selection, parse_pixiv_novel_id, parse_pixiv_series_id,
};
use crate::downloads::paths::{
    build_chapters_dir, build_cover_file, build_images_dir, build_metadata_file,
    build_novel_output_dir, build_record_file, build_series_catalog_file, build_series_info_file,
    build_series_output_dir, build_summary_file, chapter_file_exists, ensure_directory,
};
use crate::downloads::series::{
    build_series_tasks, initial_series_metadata, normalize_series_update_time,
    parse_series_overview, render_series_info, SeriesMetadata,
};
use crate::downloads::series_flow::{
    execute_series_tasks, fetch_series_catalog, fetch_series_overview,
};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub struct PixivNovelScraper {
    pub cookie: String,
    pub base_dir: PathBuf,
    pub novels_dir: PathBuf,
    pub series_dir: PathBuf,
    pub request_timeout: u64,
    pub max_retries: u32,
    pub retry_delay: f64,
    pub chapter_delay: f64,
    pub headers: Vec<(String, String)>,
    pub http: Box<dyn HttpGet>,
    /// 并发下载时保存首个失败原因（含 HTTP 状态码），供桥接层做错误分类。
    pub last_error: std::sync::Mutex<Option<String>>,
}

impl PixivNovelScraper {
    pub fn new(cookie: &str, base_dir: &Path) -> Self {
        let novels_dir = base_dir.join("novels");
        let series_dir = base_dir.join("series");
        ensure_directory(&novels_dir);
        ensure_directory(&series_dir);
        Self {
            cookie: cookie.to_string(),
            base_dir: base_dir.to_path_buf(),
            novels_dir,
            series_dir,
            request_timeout: 20,
            max_retries: 3,
            retry_delay: 2.0,
            chapter_delay: 1.5,
            headers: crate::downloads::config::build_request_headers(cookie),
            http: Box::new(UreqGet),
            last_error: std::sync::Mutex::new(None),
        }
    }

    pub fn record_error(&self, message: impl Into<String>) {
        let message = message.into();
        crate::logging::info(&format!("下载错误：{message}"));
        if let Ok(mut guard) = self.last_error.lock() {
            if guard.is_none() {
                *guard = Some(message);
            }
        }
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
    }

    pub fn take_last_error(&self) -> Option<String> {
        self.last_error
            .lock()
            .ok()
            .and_then(|mut guard| guard.take())
    }

    pub fn with_http(mut self, http: Box<dyn HttpGet>) -> Self {
        self.http = http;
        self
    }

    pub fn build_novel_output_dir(&self, novel_id: &str) -> PathBuf {
        build_novel_output_dir(&self.novels_dir, novel_id)
    }
    pub fn build_series_output_dir(&self, series_id: &str) -> PathBuf {
        build_series_output_dir(&self.series_dir, series_id)
    }
    pub fn build_chapters_dir(&self, work_dir: &Path) -> PathBuf {
        build_chapters_dir(work_dir)
    }
    pub fn build_images_dir(&self, work_dir: &Path) -> PathBuf {
        build_images_dir(work_dir)
    }
    pub fn build_record_file(&self, scope: &str, target_id: &str) -> PathBuf {
        build_record_file(&self.novels_dir, &self.series_dir, scope, target_id)
    }
    pub fn build_metadata_file(&self, scope: &str, target_id: &str) -> PathBuf {
        build_metadata_file(&self.novels_dir, &self.series_dir, scope, target_id)
    }
    pub fn build_summary_file(&self, scope: &str, target_id: &str) -> PathBuf {
        build_summary_file(&self.novels_dir, &self.series_dir, scope, target_id)
    }
    pub fn build_series_catalog_file(&self) -> PathBuf {
        build_series_catalog_file(&self.series_dir)
    }
    pub fn build_series_info_file(&self, series_id: &str) -> PathBuf {
        build_series_info_file(&self.series_dir, series_id)
    }
    pub fn build_cover_file(&self, work_dir: &Path, ext: &str) -> PathBuf {
        build_cover_file(work_dir, ext)
    }
    pub fn chapter_file_exists(&self, chapters_dir: &Path, chapter_num: &str) -> bool {
        chapter_file_exists(chapters_dir, chapter_num)
    }

    pub fn request_bytes(&self, url: &str, timeout: u64, purpose: &str) -> Result<Vec<u8>, String> {
        request_with_retry(
            self.http.as_ref(),
            url,
            &self.headers,
            timeout,
            self.max_retries,
            self.retry_delay,
            purpose,
        )
        .map_err(|e| e.to_string())
    }

    pub fn request_json(
        &self,
        url: &str,
        timeout: Option<u64>,
        purpose: &str,
    ) -> Result<Value, String> {
        let bytes = self.request_bytes(url, timeout.unwrap_or(self.request_timeout), purpose)?;
        decode_json_response(&bytes, purpose)
    }

    pub fn download_image(&self, img_url: &str, save_path: &Path) -> bool {
        match self.request_bytes(img_url, 25, "image download") {
            Ok(bytes) => std::fs::write(save_path, bytes).is_ok(),
            Err(_) => false,
        }
    }

    pub fn fetch_series_overview(&self, series_id: &str) -> Result<Value, String> {
        fetch_series_overview(series_id, &mut |url, timeout, purpose| {
            self.request_json(url, Some(timeout), purpose)
        })
    }

    pub fn download_series_cover(&self, series_id: &str, overview: &Value) -> Option<PathBuf> {
        let work_dir = self.build_series_output_dir(series_id);
        save_series_cover(
            overview,
            &work_dir,
            &mut |url, path| self.download_image(url, path),
            None,
        )
    }

    pub fn update_series_catalog(&self, series_id: &str, series_title: &str) {
        write_series_catalog(&self.build_series_catalog_file(), series_id, series_title);
    }

    pub fn save_series_info_txt(
        &self,
        series_id: &str,
        series_info: &SeriesMetadata,
    ) -> std::io::Result<()> {
        let file = self.build_series_info_file(series_id);
        std::fs::write(file, render_series_info(series_id, series_info))
    }

    pub fn sum_word_count_from_metadata(&self, metadata_file: &Path) -> i64 {
        sum_word_count_from_metadata(metadata_file)
    }

    pub fn download_novel(
        &self,
        novel_id: &str,
        chapter_num: &str,
        output_folder: Option<&Path>,
        csv_file: Option<&Path>,
        metadata_file: Option<&Path>,
        summary_file: Option<&Path>,
        force: bool,
    ) -> bool {
        let Ok(novel_id) = parse_pixiv_novel_id(novel_id) else {
            self.record_error(format!("无效的小说 ID：{novel_id}"));
            return false;
        };
        let output_folder = output_folder
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.build_novel_output_dir(&novel_id));
        let csv_file = csv_file
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.build_record_file("novel", &novel_id));
        let metadata_file = metadata_file
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.build_metadata_file("novel", &novel_id));
        let summary_file = summary_file
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.build_summary_file("novel", &novel_id));

        ensure_directory(&output_folder);
        let chapters_dir = self.build_chapters_dir(&output_folder);
        let img_folder = self.build_images_dir(&output_folder);
        ensure_directory(&chapters_dir);
        ensure_directory(&img_folder);

        if !force && self.chapter_file_exists(&chapters_dir, chapter_num) {
            return true;
        }

        crate::logging::info(&format!(
            "开始下载第{}章（novel {}）",
            chapter_num, novel_id
        ));
        let data = match self.request_json(
            &novel_detail_url(&novel_id),
            Some(25),
            "novel metadata request",
        ) {
            Ok(data) => data,
            Err(error) => {
                self.record_error(format!("第{chapter_num}章（novel {novel_id}）：{error}"));
                return false;
            }
        };
        if data.get("error").map(is_truthy).unwrap_or(false) {
            let message = data
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("novel api error");
            self.record_error(format!(
                "第{chapter_num}章（novel {novel_id}）：{message}"
            ));
            return false;
        }
        if data
            .get("body")
            .and_then(|body| body.get("content"))
            .and_then(Value::as_str)
            .is_none()
        {
            self.record_error(format!(
                "第{chapter_num}章（novel {novel_id}）：接口缺少正文 content"
            ));
            return false;
        }
        let novel = parse_novel_payload(&data);
        let mut content = localize_embedded_images(
            &novel.content,
            &novel.embedded_images,
            chapter_num,
            &img_folder,
            &mut |url, path| self.download_image(url, path),
        );
        content = localize_referenced_images(
            &content,
            chapter_num,
            &img_folder,
            &mut |url, timeout, purpose| self.request_json(url, Some(timeout), purpose),
            &mut |url, path| self.download_image(url, path),
        );
        let safe_title = clean_filename(&novel.title);
        let filepath = chapters_dir.join(crate::chapters::splitting::build_chapter_filename(
            chapter_num,
            &safe_title,
            ".txt",
        ));
        if let Err(error) = std::fs::write(&filepath, content) {
            self.record_error(format!(
                "第{chapter_num}章写入失败（{}）：{error}",
                filepath.display()
            ));
            return false;
        }
        crate::logging::info(&format!("章节保存成功: {}", filepath.display()));

        if let Ok(n) = chapter_num.parse::<i64>() {
            save_chapter_record(n, &novel_id, &csv_file);
            let wc = Value::from(novel.word_count);
            save_metadata_record(
                n,
                &novel.title,
                &novel.formatted_time,
                &wc,
                &novel.description,
                &metadata_file,
            );
            regenerate_summary(&metadata_file, &summary_file);
        }
        if self.chapter_delay > 0.0 {
            std::thread::sleep(std::time::Duration::from_secs_f64(self.chapter_delay));
        }
        true
    }

    pub fn download_series(
        &self,
        series_id: &str,
        start_chapter: i64,
        only_update_csv: bool,
        chapter_selection: &str,
        force: bool,
        workers: usize,
    ) -> bool {
        let Ok(series_id) = parse_pixiv_series_id(series_id) else {
            self.record_error(format!("无效的系列 ID：{series_id}"));
            return false;
        };
        let output_folder = self.build_series_output_dir(&series_id);
        let csv_file = self.build_record_file("series", &series_id);
        let metadata_file = self.build_metadata_file("series", &series_id);
        let summary_file = self.build_summary_file("series", &series_id);
        ensure_directory(&output_folder);

        let mut series_info = initial_series_metadata(&series_id);
        if let Ok(overview) = self.fetch_series_overview(&series_id) {
            series_info = parse_series_overview(&overview, &series_id);
            let _ = self.download_series_cover(&series_id, &overview);
        }

        let catalog = match fetch_series_catalog(
            &series_id,
            &mut |url, timeout, purpose| self.request_json(url, Some(timeout), purpose),
            &series_info,
            30,
        ) {
            Ok(c) => c,
            Err(error) => {
                self.record_error(format!("获取系列目录失败：{error}"));
                return false;
            }
        };
        let chapter_ids = catalog.chapter_ids;
        let chapter_word_count = catalog.word_count;
        series_info = catalog.metadata;

        let total_chapters = chapter_ids.len() as i64;
        crate::logging::info(&format!(
            "Series resolved successfully. Total chapters found: {total_chapters}."
        ));
        if total_chapters == 0 {
            self.record_error("系列没有章节");
            return false;
        }
        let selected_positions = match parse_chapter_selection(chapter_selection, total_chapters) {
            Ok(p) => p,
            Err(error) => {
                self.record_error(error);
                return false;
            }
        };
        let selected_chapter_ids: Vec<String> = selected_positions
            .iter()
            .map(|p| chapter_ids[(*p - 1) as usize].clone())
            .collect();

        series_info.update_time = normalize_series_update_time(&series_info.update_time);
        series_info.word_count = chapter_word_count;
        series_info.chapter_count = total_chapters;
        self.update_series_catalog(&series_id, &series_info.title);
        if let Err(error) = self.save_series_info_txt(&series_id, &series_info) {
            crate::logging::info(&format!("写入系列信息失败：{error}"));
        }

        let use_original = !chapter_selection.trim().is_empty();
        let tasks = build_series_tasks(
            &selected_chapter_ids,
            &selected_positions,
            start_chapter,
            use_original,
        );
        let success_count = execute_series_tasks(
            &tasks,
            |(fmt_num, n_id)| {
                if only_update_csv {
                    if let Ok(n) = fmt_num.parse::<i64>() {
                        save_chapter_record(n, n_id, &csv_file);
                    }
                    true
                } else {
                    crate::logging::info(&format!("下载第 {} 章（novel {}）", fmt_num, n_id));
                    self.download_novel(
                        n_id,
                        fmt_num,
                        Some(&output_folder),
                        Some(&csv_file),
                        Some(&metadata_file),
                        Some(&summary_file),
                        force,
                    )
                }
            },
            workers,
            only_update_csv,
        );
        let _ = success_count;

        let real_word_count = self.sum_word_count_from_metadata(&metadata_file);
        if real_word_count > 0 && real_word_count != chapter_word_count {
            series_info.word_count = real_word_count;
            if let Err(error) = self.save_series_info_txt(&series_id, &series_info) {
                crate::logging::info(&format!("写入系列信息失败：{error}"));
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::downloads::http::HttpError;

    struct FakeHttp(u16);

    impl HttpGet for FakeHttp {
        fn get(
            &self,
            _url: &str,
            _headers: &[(String, String)],
            _timeout_secs: u64,
        ) -> Result<Vec<u8>, HttpError> {
            Err(HttpError::Http(self.0))
        }
    }

    #[test]
    fn scraper_dirs_and_http_clean() {
        let dir = std::env::temp_dir().join(format!("pixiv-core-scraper-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let scraper = PixivNovelScraper::new("PHPSESSID=x", &dir);
        assert!(scraper.novels_dir.is_dir());
        assert!(scraper.series_dir.is_dir());
        assert_eq!(scraper.headers.len(), 4);
        assert_eq!(
            crate::downloads::paths::normalize_chapter_number("7"),
            "007"
        );
    }

    #[test]
    fn download_failure_keeps_http_status() {
        let dir = std::env::temp_dir().join(format!(
            "pixiv-core-scraper-http-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let scraper =
            PixivNovelScraper::new("PHPSESSID=x", &dir).with_http(Box::new(FakeHttp(403)));
        assert!(!scraper.download_novel("12345", "001", Some(&dir), None, None, None, false));
        let error = scraper.take_last_error().expect("error should be recorded");
        assert!(error.contains("HTTP status 403"), "{error}");
    }
}
