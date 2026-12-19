//! EPUB 插图信息文件解析。
//! 对拍 `pixiv_novel_toolkit/epub/illustrations.py`。

use regex::Regex;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

pub static ILLUSTRATION_MARKER_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"【插图[:：]\s*([^】]+)】").unwrap());
static CHAPTER_HEAD_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d{3})(?:\s|$)").unwrap());
static CH_NUMBER_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)ch(\d+)").unwrap());

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IllustrationEntry {
    pub img: String,
    pub desc: Vec<String>,
}

pub type IllustrationMap = BTreeMap<String, Vec<IllustrationEntry>>;

pub fn parse_illustrations_text(content: &str, warning: Option<&dyn Fn(&str)>) -> IllustrationMap {
    let mut entries: IllustrationMap = BTreeMap::new();
    let mut current_chapter: Option<String> = None;
    let mut current_entry: Option<(String, Option<String>, Vec<String>)> = None;

    fn store(
        entries: &mut IllustrationMap,
        entry: (String, Option<String>, Vec<String>),
        warning: Option<&dyn Fn(&str)>,
    ) {
        let (img, chapter, desc) = entry;
        let Some(chapter) = chapter.filter(|c| !c.is_empty()) else {
            if let Some(warning) = warning {
                warning(&format!("插图条目无法确定归属章节，已跳过: {img}"));
            }
            return;
        };
        entries
            .entry(chapter)
            .or_default()
            .push(IllustrationEntry { img, desc });
    }

    for line in content.lines() {
        let stripped = line.trim();
        if stripped.is_empty() {
            continue;
        }
        if let Some(caps) = CHAPTER_HEAD_RE.captures(stripped) {
            current_chapter = Some(caps[1].to_string());
            current_entry = None;
            continue;
        }
        if let Some(caps) = ILLUSTRATION_MARKER_RE.captures(stripped) {
            if ILLUSTRATION_MARKER_RE
                .find(stripped)
                .map(|m| m.as_str() == stripped)
                .unwrap_or(false)
            {
                if let Some(entry) = current_entry.take() {
                    store(&mut entries, entry, warning);
                }
                let image_name = caps[1].trim().to_string();
                let chapter = CH_NUMBER_RE
                    .captures(&image_name)
                    .map(|c| c[1].to_string())
                    .or_else(|| current_chapter.clone());
                current_entry = Some((image_name, chapter, Vec::new()));
                continue;
            }
        }
        if let Some(entry) = current_entry.as_mut() {
            entry.2.push(stripped.to_string());
        }
    }
    if let Some(entry) = current_entry {
        store(&mut entries, entry, warning);
    }
    entries
}

pub fn parse_illustrations_json(data: &Value, warning: Option<&dyn Fn(&str)>) -> IllustrationMap {
    let mut entries: IllustrationMap = BTreeMap::new();
    let Some(items) = data.as_array() else {
        if let Some(warning) = warning {
            warning("插图信息 JSON 应为数组 [{\"chapter\": 1, \"img\": \"...\"}, ...]");
        }
        return entries;
    };
    for (offset, item) in items.iter().enumerate() {
        let index = offset + 1;
        let Some(obj) = item.as_object() else {
            if let Some(warning) = warning {
                warning(&format!(
                    "插图信息 JSON 第 {index} 条无效（缺少 img），已跳过: {item}"
                ));
            }
            continue;
        };
        let img = obj.get("img").and_then(Value::as_str).unwrap_or("").trim();
        if img.is_empty() {
            if let Some(warning) = warning {
                warning(&format!(
                    "插图信息 JSON 第 {index} 条无效（缺少 img），已跳过: {item}"
                ));
            }
            continue;
        }
        let image_name = img.to_string();
        let mut chapter = CH_NUMBER_RE.captures(&image_name).map(|c| c[1].to_string());
        if let Some(value) = obj.get("chapter") {
            let parsed = match value {
                Value::Number(n) => n.as_i64(),
                Value::String(s) => s.trim().parse::<i64>().ok(),
                _ => None,
            };
            chapter = parsed.map(|n| format!("{n:03}"));
        }
        let Some(chapter) = chapter.filter(|c| !c.is_empty()) else {
            if let Some(warning) = warning {
                warning(&format!(
                    "插图信息 JSON 第 {index} 条无法确定归属章节，已跳过: {image_name}"
                ));
            }
            continue;
        };
        let desc: Vec<String> = obj
            .get("desc")
            .and_then(Value::as_str)
            .unwrap_or("")
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect();
        entries.entry(chapter).or_default().push(IllustrationEntry {
            img: image_name,
            desc,
        });
    }
    entries
}

pub fn parse_illustrations_file(
    path: &Path,
    warning: Option<&dyn Fn(&str)>,
    info: Option<&dyn Fn(&str)>,
) -> std::io::Result<IllustrationMap> {
    let raw = std::fs::read(path)?;
    let text = String::from_utf8_lossy(&raw);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let stripped = text.trim_start();
    if stripped.starts_with('[') || stripped.starts_with('{') {
        match serde_json::from_str::<Value>(text) {
            Ok(data) => {
                if let Some(info) = info {
                    info("插图信息文件格式: JSON");
                }
                return Ok(parse_illustrations_json(&data, warning));
            }
            Err(_) => {
                if let Some(warning) = warning {
                    warning(&format!(
                        "插图信息文件 {} 解析 JSON 失败，已按 txt 格式处理",
                        path.display()
                    ));
                }
                return Ok(parse_illustrations_text(text, warning));
            }
        }
    }
    Ok(parse_illustrations_text(text, warning))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_format() {
        let content = "001 第一章\n【插图: ch001_a.jpg】\n描述一\n描述二\n002 第二章\n【插图: ch002_b.jpg】\n";
        // 与 Python 原实现一致：下一章的章节头会直接覆盖上一条未 store 的 entry
        let map = parse_illustrations_text(content, None);
        assert_eq!(map.len(), 1);
        assert_eq!(map["002"][0].img, "ch002_b.jpg");
    }

    #[test]
    fn json_format() {
        let v: Value = serde_json::from_str(
            r#"[{"chapter": 41, "img": "ch041_up.jpg", "desc": "a\nb"}, {"chapter": "002", "img": "x.png"}]"#,
        )
        .unwrap();
        let map = parse_illustrations_json(&v, None);
        assert_eq!(map["041"][0].img, "ch041_up.jpg");
        assert_eq!(map["041"][0].desc, vec!["a", "b"]);
        assert_eq!(map["002"][0].img, "x.png");
    }
}
