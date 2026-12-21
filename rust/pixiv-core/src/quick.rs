//! 面向新用户的一键下载、整理与成书流水线。
//! 对拍 `pixiv_novel_toolkit/quick.py`。

use crate::chapters::splitting::{
    list_chapter_text_files, sanitize_filename_part, truncate_text_to_bytes,
};
use crate::downloads::parsing::parse_pixiv_series_id;
use crate::downloads::scraper::PixivNovelScraper;
use crate::epub::builder::EpubBuilder;
use crate::postprocess::book_info::parse_book_info_file;
use crate::postprocess::formatting::BatchTxtFileFormatter;
use crate::postprocess::merging::TxtFileMerger;
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static WHITESPACE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

fn is_windows_reserved(stem: &str) -> bool {
    let up = stem.to_uppercase();
    matches!(up.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (up.starts_with("COM") || up.starts_with("LPT"))
            && up.len() == 4
            && up.as_bytes()[3].is_ascii_digit()
}

/// 从书籍信息取得安全的成书文件名；无有效书名时回退为“全书”。
pub fn book_output_stem(standardized_dir: &Path) -> String {
    let info_path = standardized_dir.join("000 书籍信息.txt");
    if !info_path.is_file() {
        return "全书".to_string();
    }
    let Ok(info) = parse_book_info_file(&info_path) else {
        return "全书".to_string();
    };
    let title = info.title.trim();
    if title.is_empty() || title == "未填" {
        return "全书".to_string();
    }
    let stem = sanitize_filename_part(title);
    let stem = WHITESPACE_RE
        .replace_all(&stem, " ")
        .trim_end_matches([' ', '.'])
        .to_string();
    let mut stem = truncate_text_to_bytes(&stem, 200)
        .trim_end_matches([' ', '.'])
        .to_string();
    if stem.is_empty() {
        return "全书".to_string();
    }
    if is_windows_reserved(&stem) {
        stem = format!("_{stem}");
    }
    stem
}

#[derive(Debug, Clone, Default)]
pub struct QuickOptions {
    pub force: bool,
    pub workers: usize,
    pub punct: bool,
    pub volumes_file: Option<PathBuf>,
    pub indent: bool,
    pub maker: Option<String>,
    pub title: Option<String>,
    pub author: Option<String>,
    pub cover: Option<PathBuf>,
    pub illustrations_file: Option<PathBuf>,
}

#[derive(Debug, Clone)]
pub struct QuickBuildResult {
    pub series_id: String,
    pub work_dir: PathBuf,
    pub standardized_dir: PathBuf,
    pub corrected_dir: PathBuf,
    pub txt_file: PathBuf,
    pub epub_file: PathBuf,
}

pub fn build_series_book(
    scraper: &PixivNovelScraper,
    series_target: &str,
    options: &QuickOptions,
) -> Option<QuickBuildResult> {
    let series_id = parse_pixiv_series_id(series_target).ok()?;
    let work_dir = scraper.build_series_output_dir(&series_id);
    let chapters_dir = scraper.build_chapters_dir(&work_dir);
    let standardized_dir = work_dir.join("standardized");
    let corrected_dir = work_dir.join("corrected");

    let workers = if options.workers == 0 {
        1
    } else {
        options.workers
    };
    crate::logging::info("===== 一键成书开始 =====");
    crate::logging::info(&format!("系列 ID: {series_id}"));
    crate::logging::info("[1/4] 下载系列正文、封面与插图");
    let downloaded = scraper.download_series(&series_id, 1, false, "", options.force, workers);
    if !downloaded {
        return None;
    }
    if !chapters_dir.is_dir()
        || list_chapter_text_files(&chapters_dir)
            .unwrap_or_default()
            .is_empty()
    {
        return None;
    }

    crate::logging::info("[2/4] 按默认配置标准化章节");
    if let Err(error) = BatchTxtFileFormatter::new(&chapters_dir, &standardized_dir)
        .with_punct(options.punct)
        .format_all_files()
    {
        let message = format!("标准化失败：{error}");
        crate::logging::info(&message);
        scraper.record_error(message);
        return None;
    }
    if list_chapter_text_files(&standardized_dir)
        .unwrap_or_default()
        .is_empty()
    {
        return None;
    }
    let _ = std::fs::create_dir_all(&corrected_dir);

    let output_stem = book_output_stem(&standardized_dir);
    let txt_file = work_dir.join(format!("{output_stem}.txt"));
    let epub_file = work_dir.join(format!("{output_stem}.epub"));
    let source_dirs = vec![standardized_dir.clone(), corrected_dir.clone()];

    crate::logging::info("[3/4] 合并全书 TXT");
    let mut merger = TxtFileMerger::new(source_dirs.clone(), &txt_file);
    merger.update_info = true;
    merger.volumes_file = options.volumes_file.clone();
    merger.indent = options.indent;
    merger.maker = options.maker.clone();
    merger.merge_txt_files()?;

    crate::logging::info("[4/4] 使用默认样式打包 EPUB");
    let mut builder = EpubBuilder::new(source_dirs, &epub_file);
    builder.title = options.title.clone();
    builder.author = options.author.clone();
    builder.maker = options.maker.clone();
    builder.volumes_file = options.volumes_file.clone();
    builder.cover = options.cover.clone();
    builder.illustrations_file = options.illustrations_file.clone();
    builder.build()?;

    crate::logging::info("===== 一键成书完成 =====");
    Some(QuickBuildResult {
        series_id,
        work_dir,
        standardized_dir,
        corrected_dir,
        txt_file,
        epub_file,
    })
}
