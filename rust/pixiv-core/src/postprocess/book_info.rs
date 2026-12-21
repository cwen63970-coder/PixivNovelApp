//! 书籍信息文本和 Pixiv 元数据的解析、格式化工具。
//! 对拍 `pixiv_novel_toolkit/postprocess/book_info.py`。

use regex::Regex;
use std::path::Path;
use std::sync::LazyLock;

pub const TEXT_BOOK_INFO_TEMPLATE: &str = "书籍信息\n\n{title}\n\n作者：{author}\n\n连载平台：{platform}\n\n连载状态：{status}\n\n字数：{word_count}\n\n简介：\n\n{description}";

pub const BLANK_BOOK_INFO_TEMPLATE: &str = "书籍信息\n\n未填\n\n作者：未填\n\n连载于：未填\n\n连载状态：未填\n\n字数：未填\n\n简介：\n\n未填";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PixivInfo {
    pub title: String,
    pub author: String,
    pub platform: String,
    pub update_time: String,
    pub word_count: i64,
    pub chapter_count: i64,
    pub extra_count: i64,
    pub tags: Vec<String>,
    pub description: String,
}

impl Default for PixivInfo {
    fn default() -> Self {
        Self {
            title: "未填".to_string(),
            author: "未填".to_string(),
            platform: "Pixiv".to_string(),
            update_time: String::new(),
            word_count: 0,
            chapter_count: 0,
            extra_count: 0,
            tags: Vec::new(),
            description: String::new(),
        }
    }
}

/// 解析下载器生成的 `series_<ID>_info.txt`。
pub fn parse_pixiv_info_file(path: &Path) -> Option<PixivInfo> {
    let content = std::fs::read_to_string(path).ok()?;
    let mut info = PixivInfo::default();
    let mut in_description = false;
    let mut description_lines: Vec<String> = Vec::new();

    for line in content.lines() {
        if in_description {
            if !line.trim().is_empty() {
                description_lines.push(line.trim().to_string());
            }
            continue;
        }
        if !line.contains(':') && !line.contains('：') {
            continue;
        }
        let sep = if line.contains(':') { ':' } else { '：' };
        let (key, value) = line.split_once(sep).unwrap();
        let key = key.trim();
        let value = value.trim();
        match key {
            "系列名称" => info.title = value.to_string(),
            "作者" => info.author = value.to_string(),
            "更新时间" => info.update_time = value.to_string(),
            "总字数" => {
                let digits: String = value.chars().filter(|c| c.is_ascii_digit()).collect();
                info.word_count = digits.parse().unwrap_or(0);
            }
            "章节数" => {
                let digits: String = value.chars().filter(|c| c.is_ascii_digit()).collect();
                info.chapter_count = digits.parse().unwrap_or(0);
            }
            "标签" => {
                info.tags = value
                    .replace('、', ",")
                    .split(',')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "简介" => {
                in_description = true;
                if !value.is_empty() {
                    description_lines.push(value.to_string());
                }
            }
            _ => {}
        }
    }

    info.description = if description_lines.is_empty() {
        "未填".to_string()
    } else {
        description_lines.join("\n\n")
    };
    Some(info)
}

/// 从下载器 metadata JSON 汇总章节数、番外数与字数。
pub fn parse_pixiv_metadata_file(path: &Path) -> Option<PixivInfo> {
    let content = std::fs::read_to_string(path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&content).ok()?;
    let records = value.as_object()?;

    let mut total_word_count: i64 = 0;
    let mut extra_count: i64 = 0;
    for record in records.values() {
        if let Some(obj) = record.as_object() {
            total_word_count += obj.get("word_count").and_then(|v| v.as_i64()).unwrap_or(0);
            if obj
                .get("title")
                .and_then(|v| v.as_str())
                .map(|s| s.contains("番外"))
                .unwrap_or(false)
            {
                extra_count += 1;
            }
        }
    }
    Some(PixivInfo {
        title: "未填".to_string(),
        author: "未填".to_string(),
        platform: "Pixiv".to_string(),
        update_time: String::new(),
        word_count: total_word_count,
        chapter_count: records.len() as i64,
        extra_count,
        tags: Vec::new(),
        description: "未填".to_string(),
    })
}

/// 把字数转为一位小数的“万字”格式。
pub fn format_word_count(word_count: f64) -> String {
    format!("{:.1}万字", word_count / 10000.0)
}

/// 把 ISO 风格日期转换为中文年月日。
pub fn format_update_date(update_time: &str) -> String {
    if update_time.is_empty() {
        return "未知日期".to_string();
    }
    static DATE_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^([0-9]{4})-([0-9]{1,2})-([0-9]{1,2})").unwrap());
    match DATE_RE.captures(update_time) {
        Some(caps) => {
            let year = caps.get(1).and_then(|m| m.as_str().parse::<u32>().ok());
            let month = caps.get(2).and_then(|m| m.as_str().parse::<u32>().ok());
            let day = caps.get(3).and_then(|m| m.as_str().parse::<u32>().ok());
            match (year, month, day) {
                (Some(year), Some(month), Some(day)) => {
                    format!("{year}年{month}月{day}日")
                }
                _ => update_time.chars().take(10).collect(),
            }
        }
        None => update_time.chars().take(10).collect(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookInfo {
    pub title: String,
    pub author: String,
    pub platform: String,
    pub status: String,
    pub word_count: String,
    pub vol_count: String,
    pub maker: String,
    pub description: String,
}

impl Default for BookInfo {
    fn default() -> Self {
        Self {
            title: "未填".to_string(),
            author: "未填".to_string(),
            platform: String::new(),
            status: String::new(),
            word_count: String::new(),
            vol_count: String::new(),
            maker: String::new(),
            description: String::new(),
        }
    }
}

/// 解析流水线中的 `000 书籍信息.txt`。
pub fn parse_book_info_file(path: &Path) -> std::io::Result<BookInfo> {
    let content = std::fs::read_to_string(path)?;
    let lines: Vec<&str> = content.lines().collect();
    let mut info = BookInfo::default();

    let non_empty: Vec<&str> = lines
        .iter()
        .map(|line| line.trim())
        .filter(|line| !line.is_empty())
        .collect();
    if non_empty.len() >= 2 {
        info.title = non_empty[1].to_string();
    }

    let mut in_description = false;
    let mut description_lines: Vec<String> = Vec::new();
    for line in &lines {
        let stripped = line.trim();
        if in_description {
            if !stripped.is_empty() {
                description_lines.push(stripped.to_string());
            }
            continue;
        }
        for separator in ["：", ":"] {
            if !stripped.contains(separator) {
                continue;
            }
            let (key, value) = stripped.split_once(separator).unwrap();
            let key = key.trim();
            let value = value.trim();
            match key {
                "作者" => info.author = value.to_string(),
                "连载平台" | "连载于" => info.platform = value.to_string(),
                "连载状态" => info.status = value.to_string(),
                "卷/篇数" | "卷数" | "分卷" => info.vol_count = value.to_string(),
                "字数" => info.word_count = value.to_string(),
                "TXT制作" | "EPUB制作" | "制作人" => {
                    if info.maker.is_empty() {
                        info.maker = value.to_string();
                    }
                }
                "简介" => {
                    in_description = true;
                    if !value.is_empty() {
                        description_lines.push(value.to_string());
                    }
                }
                _ => {}
            }
            break;
        }
    }
    if !description_lines.is_empty() {
        info.description = description_lines.join("\n");
    }
    Ok(info)
}

/// 在字数行后写入或更新 `TXT制作` 行；空 maker 保持内容不变。
pub fn upsert_maker_line(
    content: &str,
    maker: Option<&str>,
    info: Option<&dyn Fn(&str)>,
) -> (String, bool) {
    let Some(maker) = maker else {
        return (content.to_string(), true);
    };
    if maker.is_empty() {
        return (content.to_string(), true);
    }
    static OLD_MAKER_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^TXT制作[：:].*$\n?").unwrap());
    static WORD_COUNT_RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)^字数[：:].*$\n?").unwrap());

    let without_old = OLD_MAKER_RE.replace_all(content, "").into_owned();
    let Some(m) = WORD_COUNT_RE.find(&without_old) else {
        return (without_old, false);
    };
    let replacement = format!("{}\nTXT制作：{}\n", m.as_str(), maker);
    let updated = format!(
        "{}{}{}",
        &without_old[..m.start()],
        replacement,
        &without_old[m.end()..]
    );
    if let Some(info) = info {
        info(&format!("已补充书籍信息 TXT制作: {maker}"));
    }
    (updated, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn temp_file(name: &str, content: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pixiv-core-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let mut f = std::fs::File::create(&path).unwrap();
        f.write_all(content.as_bytes()).unwrap();
        path
    }

    #[test]
    fn parse_pixiv_info() {
        let p = temp_file(
            "series_123_info.txt",
            "系列名称：我的系列\n作者：作者甲\n更新时间：2024-01-02\n总字数：12345\n章节数：10\n标签：a、b, c\n简介：一句话\n第二句\n",
        );
        let info = parse_pixiv_info_file(&p).unwrap();
        assert_eq!(info.title, "我的系列");
        assert_eq!(info.author, "作者甲");
        assert_eq!(info.word_count, 12345);
        assert_eq!(info.chapter_count, 10);
        assert_eq!(info.tags, vec!["a", "b", "c"]);
        assert_eq!(info.description, "一句话\n\n第二句");
    }

    #[test]
    fn parse_book_info() {
        let p = temp_file(
            "000 书籍信息.txt",
            "书籍信息\n\n测试书名\n\n作者：作者\n连载平台：Pixiv\n连载状态：3章\n字数：1.2万字\n简介：第一行\n第二段\n",
        );
        let info = parse_book_info_file(&p).unwrap();
        assert_eq!(info.title, "测试书名");
        assert_eq!(info.author, "作者");
        assert_eq!(info.word_count, "1.2万字");
        assert_eq!(info.description, "第一行\n第二段");
    }

    #[test]
    fn dates_and_words() {
        assert_eq!(format_update_date("2024-01-02T03:04"), "2024年1月2日");
        assert_eq!(format_update_date(""), "未知日期");
        // 全角数字日期不能 panic，回退为截断字符串
        assert_eq!(format_update_date("２０２４-０１-０２"), "２０２４-０１-０２");
        assert_eq!(format_word_count(12345.0), "1.2万字");
    }

    #[test]
    fn maker_line() {
        let content = "书籍信息\n\n书名\n\n字数：1.2万字\n";
        let (out, ok) = upsert_maker_line(content, Some("测试人"), None);
        assert!(ok);
        assert!(out.contains("字数：1.2万字\n\nTXT制作：测试人\n"));
        let (out2, ok2) = upsert_maker_line(&out, Some("新制作人"), None);
        assert!(ok2);
        assert!(out2.contains("TXT制作：新制作人"));
        assert!(!out2.contains("测试人"));
    }
}
