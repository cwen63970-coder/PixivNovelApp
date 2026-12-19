//! 拆卷输入与章节文件名的纯逻辑（对拍 `pixiv_novel_toolkit/chapters/splitting.py`）。

use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

pub const MAX_FILENAME_BYTES: usize = 240;

static LEADING_DIGITS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)").unwrap());
static LEADING_DIGITS_SPACE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+\s*").unwrap());
static BAD_FILENAME_CHARS_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"[\\/:*?"<>|]"#).unwrap());

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitInputs {
    pub source_dir: PathBuf,
    pub filenames: Vec<String>,
    pub single_file: bool,
}

/// 章节文件按开头数字优先排序，无数字文件随后按名称排序。
pub fn numeric_filename_sort_key(filename: &str) -> (u8, u64, String) {
    match LEADING_DIGITS_RE.captures(filename) {
        Some(caps) => (
            0,
            caps.get(1).unwrap().as_str().parse().unwrap_or(0),
            String::new(),
        ),
        None => (1, 0, filename.to_string()),
    }
}

/// 列出可作为章节输入的 txt，排除工具索引、统计及书籍信息文件。
pub fn list_chapter_text_files(directory: &Path) -> std::io::Result<Vec<String>> {
    let mut files: Vec<String> = std::fs::read_dir(directory)?
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.to_lowercase().ends_with(".txt"))
        .filter(|name| {
            !name.starts_with("series_") && !name.starts_with('_') && !name.starts_with("000 ")
        })
        .collect();
    files.sort_by_key(|name| numeric_filename_sort_key(name));
    Ok(files)
}

pub fn discover_split_inputs(input_path: &Path) -> Option<SplitInputs> {
    if input_path.is_file()
        && input_path
            .to_string_lossy()
            .to_lowercase()
            .ends_with(".txt")
    {
        let source_dir = input_path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        let name = input_path.file_name()?.to_string_lossy().into_owned();
        return Some(SplitInputs {
            source_dir,
            filenames: vec![name],
            single_file: true,
        });
    }
    if input_path.is_dir() {
        let filenames = list_chapter_text_files(input_path).unwrap_or_default();
        return Some(SplitInputs {
            source_dir: input_path.to_path_buf(),
            filenames,
            single_file: false,
        });
    }
    None
}

pub fn volume_name_from_filename(filename: &str) -> String {
    let stem = LEADING_DIGITS_SPACE_RE.replace(filename, "");
    let mut stem = stem.into_owned();
    if stem.to_lowercase().ends_with(".txt") {
        stem.truncate(stem.len() - 4);
    }
    stem.trim().to_string()
}

pub fn sanitize_filename_part(text: &str) -> String {
    BAD_FILENAME_CHARS_RE
        .replace_all(text, " ")
        .trim()
        .to_string()
}

/// 把文本截断到不超过 max_bytes 字节（UTF-8），截断处加省略号。
pub fn truncate_text_to_bytes(text: &str, max_bytes: usize) -> String {
    if max_bytes == 0 {
        return String::new();
    }
    let encoded = text.as_bytes();
    if encoded.len() <= max_bytes {
        return text.to_string();
    }
    let ellipsis = "…";
    let ellipsis_len = ellipsis.len();
    if max_bytes <= ellipsis_len {
        return ellipsis.to_string();
    }
    let budget = max_bytes - ellipsis_len;
    let mut end = budget;
    while end > 0 && std::str::from_utf8(&encoded[..end]).is_err() {
        end -= 1;
    }
    let truncated = std::str::from_utf8(&encoded[..end]).unwrap();
    format!("{}…", truncated.trim_end_matches(|c| c == ' ' || c == '.'))
}

/// 生成 ``<编号> <标题>.txt`` 文件名，超长标题按字节截断。
pub fn build_chapter_filename(prefix: &str, title: &str, extension: &str) -> String {
    let stem = format!("{} {}", prefix, title.trim());
    let stem = stem.trim();
    let max_stem_bytes = MAX_FILENAME_BYTES.saturating_sub(extension.len());
    format!(
        "{}{}",
        truncate_text_to_bytes(stem, max_stem_bytes),
        extension
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_bytes() {
        assert_eq!(truncate_text_to_bytes("abcdef", 4), "a…");
        assert_eq!(truncate_text_to_bytes("ab", 4), "ab");
        assert_eq!(truncate_text_to_bytes("中文标题测试", 8), "中…");
        assert_eq!(truncate_text_to_bytes("中文标题测试", 7), "中…");
    }

    #[test]
    fn filename_helpers() {
        assert_eq!(sanitize_filename_part(" a/b:c \"d\" "), "a b c  d");
        assert_eq!(volume_name_from_filename("01 第一卷.txt"), "第一卷");
        let name = build_chapter_filename("001", &"很长的标题".repeat(20), ".txt");
        assert!(name.ends_with(".txt"));
        assert!(name.len() <= MAX_FILENAME_BYTES);
        assert!(name.contains('…'));
    }

    #[test]
    fn sort_key_orders_numbered_first() {
        let mut v = vec!["b.txt", "10 x.txt", "2 a.txt"];
        v.sort_by_key(|s| numeric_filename_sort_key(s));
        assert_eq!(v, vec!["2 a.txt", "10 x.txt", "b.txt"]);
    }
}
