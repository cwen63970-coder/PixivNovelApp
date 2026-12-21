//! 下载产物的目录、文件名和兼容路径规则。
//! 对拍 `pixiv_novel_toolkit/downloads/paths.py`。

use std::path::{Path, PathBuf};

pub fn ensure_directory(path: &Path) {
    let _ = std::fs::create_dir_all(path);
}

pub fn normalize_chapter_number(chapter_num: &str) -> String {
    match chapter_num.trim().parse::<i64>() {
        Ok(n) => format!("{n:03}"),
        Err(_) => chapter_num.trim().to_string(),
    }
}

pub fn chapter_file_exists(chapters_dir: &Path, chapter_num: &str) -> bool {
    let normalized = normalize_chapter_number(chapter_num);
    let Ok(entries) = std::fs::read_dir(chapters_dir) else {
        return false;
    };
    entries
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .any(|name| {
            name.starts_with(&format!("{normalized} ")) && name.to_lowercase().ends_with(".txt")
        })
}

pub fn build_novel_output_dir(novels_dir: &Path, novel_id: &str) -> PathBuf {
    novels_dir.join(format!("novel_{novel_id}"))
}

pub fn build_series_output_dir(series_dir: &Path, series_id: &str) -> PathBuf {
    series_dir.join(format!("series_{series_id}"))
}

pub fn build_chapters_dir(work_dir: &Path) -> PathBuf {
    work_dir.join("chapters")
}

pub fn build_images_dir(work_dir: &Path) -> PathBuf {
    let legacy = work_dir.join("插图库");
    if legacy.is_dir() {
        return legacy;
    }
    work_dir.join("illustrations")
}

pub fn build_scope_output_dir(
    novels_dir: &Path,
    series_dir: &Path,
    scope: &str,
    target_id: &str,
) -> PathBuf {
    if scope == "novel" {
        build_novel_output_dir(novels_dir, target_id)
    } else {
        build_series_output_dir(series_dir, target_id)
    }
}

pub fn build_record_file(
    novels_dir: &Path,
    series_dir: &Path,
    scope: &str,
    target_id: &str,
) -> PathBuf {
    build_scope_output_dir(novels_dir, series_dir, scope, target_id)
        .join(format!("{scope}_{target_id}_records.csv"))
}

pub fn build_metadata_file(
    novels_dir: &Path,
    series_dir: &Path,
    scope: &str,
    target_id: &str,
) -> PathBuf {
    build_scope_output_dir(novels_dir, series_dir, scope, target_id)
        .join(format!("{scope}_{target_id}_metadata.json"))
}

pub fn build_summary_file(
    novels_dir: &Path,
    series_dir: &Path,
    scope: &str,
    target_id: &str,
) -> PathBuf {
    build_scope_output_dir(novels_dir, series_dir, scope, target_id)
        .join(format!("{scope}_{target_id}_summary.txt"))
}

pub fn build_series_catalog_file(series_dir: &Path) -> PathBuf {
    series_dir.join("_catalog.csv")
}

pub fn build_series_info_file(series_dir: &Path, series_id: &str) -> PathBuf {
    build_series_output_dir(series_dir, series_id).join(format!("series_{series_id}_info.txt"))
}

pub fn build_cover_file(work_dir: &Path, extension: &str) -> PathBuf {
    work_dir.join(format!("cover{extension}"))
}

pub fn find_existing_cover(work_dir: &Path) -> Option<PathBuf> {
    let mut names: Vec<String> = std::fs::read_dir(work_dir)
        .map(|it| {
            it.filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
        .into_iter()
        .find(|name| name.starts_with("cover."))
        .map(|name| work_dir.join(name))
}
