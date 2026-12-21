//! 对拍 `pixiv_novel_toolkit/downloads/parsing.py`。

use regex::Regex;
use serde_json::Value;
use std::collections::HashSet;
use std::sync::LazyLock;
use url::Url;

static HTML_TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
static CLEAN_FILENAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"[\\/:*?"<>|]"#).unwrap());
static SELECTION_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+)(?:\s*-\s*(\d+))?$").unwrap());
static SCHEME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^[a-z][a-z0-9+.-]*://").unwrap());
static SERIES_PATH_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^/novel/series/(\d+)/?$").unwrap());
static NOVEL_PATH_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^/novel/(\d+)/?$").unwrap());

fn all_digits(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_digit())
}

pub fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::String(s) => !s.is_empty(),
        Value::Number(n) => n.as_f64().unwrap_or(0.0) != 0.0,
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
    }
}

fn pixiv_url(value: &str) -> Option<Url> {
    let text = value
        .trim()
        .trim_matches(|c| c == '\'' || c == '"')
        .to_string();
    if text.is_empty() || all_digits(&text) {
        return None;
    }
    let text = if SCHEME_RE.is_match(&text) {
        text
    } else {
        format!("https://{text}")
    };
    let parsed = Url::parse(&text).ok()?;
    let host = parsed.host_str().unwrap_or("").to_lowercase();
    if host != "pixiv.net" && host != "www.pixiv.net" {
        return None;
    }
    Some(parsed)
}

pub fn parse_pixiv_series_id(value: &str) -> Result<String, String> {
    let text = value
        .trim()
        .trim_matches(|c| c == '\'' || c == '"')
        .to_string();
    if all_digits(&text) {
        return Ok(text);
    }
    if let Some(parsed) = pixiv_url(&text) {
        if let Some(caps) = SERIES_PATH_RE.captures(parsed.path()) {
            return Ok(caps.get(1).unwrap().as_str().to_string());
        }
    }
    Err("请输入纯数字系列 ID，或 pixiv.net/novel/series/<ID> 系列网址。".to_string())
}

pub fn parse_pixiv_novel_id(value: &str) -> Result<String, String> {
    let text = value
        .trim()
        .trim_matches(|c| c == '\'' || c == '"')
        .to_string();
    if all_digits(&text) {
        return Ok(text);
    }
    if let Some(parsed) = pixiv_url(&text) {
        if parsed.path().trim_end_matches('/') == "/novel/show.php" {
            if let Some((_, v)) = parsed.query_pairs().find(|(k, _)| k == "id") {
                if all_digits(&v) {
                    return Ok(v.to_string());
                }
            }
        }
        if let Some(caps) = NOVEL_PATH_RE.captures(parsed.path()) {
            return Ok(caps.get(1).unwrap().as_str().to_string());
        }
    }
    Err("请输入纯数字小说 ID，或 pixiv.net/novel/show.php?id=<ID> 小说网址。".to_string())
}

fn value_to_string(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Null => None,
        Value::Bool(b) => Some(b.to_string()),
        Value::Number(n) => Some(n.to_string()),
        other => Some(other.to_string()),
    }
}

fn first_truthy<'a>(items: &[Option<&'a Value>]) -> Option<&'a Value> {
    items.iter().flatten().find(|v| is_truthy(v)).copied()
}

/// 将 Pixiv 的标签变体结构统一转换为保序去重的名称列表。
pub fn extract_tag_names(tags_data: &Value) -> Vec<String> {
    let candidates: &[Value] = match tags_data {
        Value::Object(obj) => {
            let picked = obj
                .get("tags")
                .filter(|v| is_truthy(v))
                .or_else(|| obj.get("items").filter(|v| is_truthy(v)));
            picked
                .and_then(|v| v.as_array())
                .map(Vec::as_slice)
                .unwrap_or(&[])
        }
        Value::Array(a) => a.as_slice(),
        _ => &[],
    };
    let mut out: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for item in candidates {
        let tag_name: Option<String> = if let Some(obj) = item.as_object() {
            let mut value = first_truthy(&[
                obj.get("tag"),
                obj.get("name"),
                obj.get("translation"),
                obj.get("userTag"),
            ])
            .cloned();
            if let Some(Value::Object(inner)) = &value {
                value = first_truthy(&[inner.get("en"), inner.get("romaji"), inner.get("name")])
                    .cloned();
            }
            value
                .and_then(|v| value_to_string(&v))
                .map(|s| s.trim().to_string())
        } else {
            value_to_string(item).map(|s| s.trim().to_string())
        };
        if let Some(tag_name) = tag_name {
            if !tag_name.is_empty() && seen.insert(tag_name.clone()) {
                out.push(tag_name);
            }
        }
    }
    out
}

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
    let range_error = || "Chapter selection is out of range.".to_string();
    let start: i64 = caps
        .get(1)
        .and_then(|m| m.as_str().parse::<i64>().ok())
        .ok_or_else(range_error)?;
    let end: i64 = match caps.get(2) {
        Some(m) => m
            .as_str()
            .parse::<i64>()
            .map_err(|_| range_error())?,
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
        // 超长数字必须返回错误而不是 panic
        assert!(parse_chapter_selection("999999999999999999999999", 3).is_err());
        assert!(parse_chapter_selection("1-999999999999999999999999", 3).is_err());
    }

    #[test]
    fn ids() {
        assert_eq!(parse_pixiv_series_id("123").unwrap(), "123");
        assert_eq!(
            parse_pixiv_series_id("https://www.pixiv.net/novel/series/16739897").unwrap(),
            "16739897"
        );
        assert_eq!(
            parse_pixiv_novel_id("https://www.pixiv.net/novel/show.php?id=29815229").unwrap(),
            "29815229"
        );
        assert!(parse_pixiv_series_id("https://example.com/x").is_err());
    }

    #[test]
    fn tags() {
        let v: Value = serde_json::from_str(
            r#"{"tags":[{"tag":"标签A"},{"tag":{"en":"B"}},{"name":"标签A"}]}"#,
        )
        .unwrap();
        assert_eq!(extract_tag_names(&v), vec!["标签A", "B"]);
    }
}
