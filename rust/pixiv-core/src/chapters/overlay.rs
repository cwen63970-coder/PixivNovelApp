//! 章节文件的数字前缀索引与多目录覆盖规则。
//! 对拍 `pixiv_novel_toolkit/chapters/overlay.py`。

use regex::Regex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static PREFIX_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)").unwrap());

/// 返回文件名开头的数字前缀，无前缀返回 `None`。
pub fn file_prefix(filename: &str) -> Option<&str> {
    PREFIX_RE
        .captures(filename)
        .map(|caps| caps.get(1).unwrap().as_str())
}

/// 列出可参与章节处理的 TXT，跳过下划线开头的系统文件。
pub fn list_text_files(directory: &Path) -> Vec<String> {
    if !directory.is_dir() {
        return Vec::new();
    }
    let mut names: Vec<String> = std::fs::read_dir(directory)
        .map(|entries| {
            entries
                .filter_map(|entry| entry.ok())
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    names.retain(|name| name.to_lowercase().ends_with(".txt") && !name.starts_with('_'));
    names.sort();
    names
}

/// 按数字前缀建立章节索引，并保留无数字前缀文件名。
pub fn build_prefix_index(
    directory: &Path,
    warn: Option<&dyn Fn(&str)>,
) -> (HashMap<String, String>, Vec<String>) {
    let mut prefix_map: HashMap<String, String> = HashMap::new();
    let mut no_prefix: Vec<String> = Vec::new();
    for filename in list_text_files(directory) {
        match file_prefix(&filename) {
            None => no_prefix.push(filename),
            Some(prefix) => {
                if let (Some(previous), Some(warn)) = (prefix_map.get(prefix), warn) {
                    warn(&format!(
                        "前缀冲突: 目录 {} 下 {:?} 与 {:?} 共用前缀 {:?}，配对时将取后者",
                        directory.display(),
                        previous,
                        filename,
                        prefix
                    ));
                }
                prefix_map.insert(prefix.to_string(), filename);
            }
        }
    }
    (prefix_map, no_prefix)
}

/// 按“后列目录优先”收集 TXT 文件。返回插入顺序的 (key, (filename, path))。
///
/// 数字前缀作为 key，无数字前缀时使用完整文件名；下划线开头的系统文件始终跳过。
pub fn collect_text_overlay(
    directories: &[PathBuf],
    exclude_book_info: bool,
    warn_missing: Option<&dyn Fn(&str)>,
) -> Vec<(String, (String, PathBuf))> {
    let mut collected: Vec<(String, (String, PathBuf))> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for directory in directories {
        if !directory.is_dir() {
            if let Some(warn) = warn_missing {
                warn(&format!("输入目录不存在，已跳过: {}", directory.display()));
            }
            continue;
        }
        let entries: Vec<String> = std::fs::read_dir(directory)
            .map(|items| {
                items
                    .filter_map(|entry| entry.ok())
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .collect()
            })
            .unwrap_or_default();
        for filename in entries {
            if !filename.to_lowercase().ends_with(".txt") || filename.starts_with('_') {
                continue;
            }
            if exclude_book_info && filename.starts_with("000 ") {
                continue;
            }
            let key = file_prefix(&filename)
                .map(str::to_string)
                .unwrap_or_else(|| filename.clone());
            let value = (filename.clone(), directory.join(&filename));
            if let Some(&i) = index.get(&key) {
                collected[i].1 = value;
            } else {
                index.insert(key.clone(), collected.len());
                collected.push((key, value));
            }
        }
    }
    collected
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_dir(tag: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("pixiv-core-overlay-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn prefix_index() {
        let d = make_dir("prefix");
        std::fs::write(d.join("001 开始.txt"), "a").unwrap();
        std::fs::write(d.join("002 继续.txt"), "b").unwrap();
        std::fs::write(d.join("notes.txt"), "c").unwrap();
        std::fs::write(d.join("_hidden.txt"), "d").unwrap();
        std::fs::write(d.join("series_1_info.txt"), "e").unwrap();

        let (map, mut no_prefix) = build_prefix_index(&d, None);
        assert_eq!(map.get("001").map(String::as_str), Some("001 开始.txt"));
        assert_eq!(map.get("002").map(String::as_str), Some("002 继续.txt"));
        assert!(!map.contains_key("series_1_info.txt"));
        no_prefix.sort();
        assert_eq!(no_prefix, vec!["notes.txt", "series_1_info.txt"]);
    }

    #[test]
    fn overlay_prefers_later_directory() {
        let a = make_dir("overlay-a");
        let b = make_dir("overlay-b");
        std::fs::write(a.join("001 旧.txt"), "old").unwrap();
        std::fs::write(a.join("002 二.txt"), "two").unwrap();
        std::fs::write(b.join("001 新.txt"), "new").unwrap();

        let got = collect_text_overlay(&[a.clone(), b.clone()], false, None);
        assert_eq!(got.len(), 2);
        let map: HashMap<&str, &Path> = got
            .iter()
            .map(|(k, (_, p))| (k.as_str(), p.as_path()))
            .collect();
        assert_eq!(map["001"], b.join("001 新.txt").as_path());
        assert_eq!(map["002"], a.join("002 二.txt").as_path());
    }
}
