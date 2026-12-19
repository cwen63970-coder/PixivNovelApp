//! 对拍 `pixiv_novel_toolkit/downloads/parsing.py` 的纯字符串部分
//! （ID / URL 解析部分暂未移植）。

use regex::Regex;
use std::sync::LazyLock;

static HTML_TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
static CLEAN_FILENAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"[\\/:*?"<>|]"#).unwrap());
static SELECTION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+)(?:\s*-\s*(\d+))?$").unwrap());

pub fn clean_filename(filename: &str) -> String {
    CLEAN_FILENAME_RE.replace_all(filename, "_").into_owned()
}

pub fn clean_html(raw_html: &str) -> String {
    if raw_html.is_empty() {
        return String::new();
    }
    let text = raw_html.replace("<br />", "\n").replace("<br>", "\n");
    let clean = HTML_TAG_RE.replace_all(&text, "");
    clean
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .trim()
        .to_string()
}

/// 解析单章或闭区间章节选择；留空时返回全部章节位置。
pub fn parse_chapter_selection(
    selection_text: &str,
    total_chapters: i64,
) -> Result<Vec<i64>, String> {
    let text = selection_text.trim();
    if text.is_empty() {
        return Ok((1..=total_chapters).collect());
    }
    let caps = SELECTION_RE
        .captures(text)
        .ok_or_else(|| "Invalid chapter selection format. Use '11' or '11-21'.".to_string())?;
    let start: i64 = caps.get(1).unwrap().as_str().parse().unwrap();
    let end: i64 = match caps.get(2) {
        Some(m) => m.as_str().parse().unwrap(),
        None => start,
    };
    if start > end {
        return Err("The chapter range start cannot be greater than the end.".to_string());
    }
    if start < 1 || end > total_chapters {
        return Err(format!(
            "Chapter selection is out of range. Available chapters: 1-{total_chapters}."
        ));
    }
    Ok((start..=end).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean() {
        assert_eq!(clean_filename("a/b:c*?\"<>|"), "a_b_c______");
        assert_eq!(
            clean_html("hello<br />world &amp; <b>you</b>"),
            "hello\nworld & you"
        );
    }

    #[test]
    fn selection() {
        assert_eq!(parse_chapter_selection("", 3).unwrap(), vec![1, 2, 3]);
        assert_eq!(parse_chapter_selection("2-2", 3).unwrap(), vec![2]);
        assert!(parse_chapter_selection("0-2", 3).is_err());
        assert!(parse_chapter_selection("abc", 3).is_err());
    }
}
