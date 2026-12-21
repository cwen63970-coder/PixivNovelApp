//! Pixiv 系列分页响应解析、元数据聚合与章节任务规划。
//! 对拍 `pixiv_novel_toolkit/downloads/series.py`。

use crate::downloads::parsing::{clean_html, extract_tag_names, is_truthy};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub struct SeriesMetadata {
    pub title: String,
    pub author: String,
    pub description: String,
    pub update_time: String,
    pub word_count: i64,
    pub chapter_count: i64,
    pub tags: Vec<String>,
}

pub fn initial_series_metadata(series_id: &str) -> SeriesMetadata {
    SeriesMetadata {
        title: format!("series_{series_id}"),
        author: String::new(),
        description: String::new(),
        update_time: String::new(),
        word_count: 0,
        chapter_count: 0,
        tags: Vec::new(),
    }
}

fn text_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

fn first_text<'a>(values: &[Option<&'a Value>]) -> String {
    for value in values.iter().flatten() {
        if is_truthy(value) {
            return text_of(Some(value));
        }
    }
    String::new()
}

pub fn parse_series_overview(overview: &Value, series_id: &str) -> SeriesMetadata {
    let mut metadata = initial_series_metadata(series_id);
    let obj = overview.as_object();
    let get = |key: &str| obj.and_then(|o| o.get(key));

    let title = first_text(&[get("title"), get("seriesTitle"), get("name")]);
    if !title.is_empty() {
        metadata.title = title;
    }
    let user_name = obj.and_then(|o| o.get("user")).and_then(|v| v.get("name"));
    metadata.author = first_text(&[get("userName"), get("authorName"), user_name]);
    let description = first_text(&[get("caption"), get("description"), get("content")]);
    metadata.description = clean_html(&description);
    metadata.update_time =
        first_text(&[get("updateDate"), get("createDate"), get("publishedDate")]);
    metadata.tags = extract_tag_names(get("tags").unwrap_or(&Value::Null));
    metadata
}

pub fn merge_series_page_metadata(
    metadata: &SeriesMetadata,
    data: &Value,
    contents: &[Value],
    series_id: &str,
) -> SeriesMetadata {
    let mut merged = metadata.clone();
    let fallback_title = format!("series_{series_id}");
    if contents.is_empty() || merged.title != fallback_title {
        return merged;
    }
    let body = data
        .get("body")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let first = &contents[0];
    let title = first_text(&[
        body.get("title"),
        body.get("seriesTitle"),
        body.get("name"),
        first.get("seriesTitle"),
        first.get("title"),
    ]);
    if !title.is_empty() {
        merged.title = title;
    } else {
        merged.title = fallback_title;
    }
    if merged.author.is_empty() {
        merged.author = first_text(&[first.get("userName"), first.get("authorName")]);
    }
    if merged.update_time.is_empty() {
        merged.update_time = first_text(&[first.get("updateDate"), first.get("createDate")]);
    }
    if merged.tags.is_empty() {
        merged.tags = extract_tag_names(first.get("tags").unwrap_or(&Value::Null));
    }
    if merged.description.is_empty() {
        let description = first_text(&[body.get("caption"), body.get("description")]);
        merged.description = clean_html(&description);
    }
    merged
}

pub fn collect_series_page(contents: &[Value]) -> (Vec<String>, i64) {
    let mut chapter_ids = Vec::new();
    let mut word_count = 0i64;
    for item in contents {
        let id = match item.get("id") {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        };
        chapter_ids.push(id);
        let wc = item
            .get("textCount")
            .filter(|v| is_truthy(v))
            .or_else(|| item.get("wordCount").filter(|v| is_truthy(v)));
        if let Some(Value::Number(n)) = wc {
            word_count += n
                .as_i64()
                .unwrap_or_else(|| n.as_f64().unwrap_or(0.0) as i64);
        }
    }
    (chapter_ids, word_count)
}

pub fn normalize_series_update_time(raw_time: &str) -> String {
    if raw_time.is_empty() {
        raw_time.to_string()
    } else {
        raw_time.replace('T', " ").chars().take(19).collect()
    }
}

pub fn render_series_info(series_id: &str, series_info: &SeriesMetadata) -> String {
    let tags_text = if series_info.tags.is_empty() {
        "无".to_string()
    } else {
        series_info.tags.join("、")
    };
    let lines = [
        format!("系列ID: {series_id}"),
        format!(
            "系列名称: {}",
            if series_info.title.is_empty() {
                "未知系列"
            } else {
                &series_info.title
            }
        ),
        format!(
            "作者: {}",
            if series_info.author.is_empty() {
                "未知作者"
            } else {
                &series_info.author
            }
        ),
        format!(
            "更新时间: {}",
            if series_info.update_time.is_empty() {
                "未知时间"
            } else {
                &series_info.update_time
            }
        ),
        format!("总字数: {}", series_info.word_count),
        format!("章节数: {}", series_info.chapter_count),
        format!("标签: {tags_text}"),
        String::new(),
        "简介:".to_string(),
        if series_info.description.is_empty() {
            "（暂无简介）".to_string()
        } else {
            series_info.description.clone()
        },
    ];
    lines.join("\n")
}

pub fn extract_series_contents(data: &Value) -> Vec<Value> {
    let body = data.get("body").and_then(Value::as_object);
    if let Some(body) = body {
        if let Some(contents) = body.get("seriesContents").and_then(Value::as_array) {
            if !contents.is_empty() {
                return contents.clone();
            }
        }
        if let Some(page) = body.get("page").and_then(Value::as_object) {
            if let Some(contents) = page.get("seriesContents").and_then(Value::as_array) {
                return contents.clone();
            }
        }
    }
    Vec::new()
}

pub fn next_series_cursor(contents: &[Value], current_cursor: i64, page_limit: i64) -> i64 {
    if let Some(last) = contents.last() {
        if let Some(order) = last.get("order") {
            if !order.is_null() {
                if let Some(n) = order.as_i64() {
                    return n;
                }
                if let Some(f) = order.as_f64() {
                    return f as i64;
                }
            }
        }
    }
    current_cursor + page_limit
}

pub fn build_series_tasks(
    chapter_ids: &[String],
    selected_positions: &[i64],
    start_chapter: i64,
    preserve_positions: bool,
) -> Vec<(String, String)> {
    let mut current_num = start_chapter;
    let mut tasks = Vec::new();
    for (offset, novel_id) in chapter_ids.iter().enumerate() {
        let actual_position = selected_positions[offset];
        let save_num = if preserve_positions {
            actual_position
        } else {
            current_num
        };
        tasks.push((format!("{save_num:03}"), novel_id.clone()));
        if !preserve_positions {
            current_num += 1;
        }
    }
    tasks
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overview_parse() {
        let v: Value = serde_json::from_str(
            r#"{"title":"书","userName":"作者","caption":"简介<br/>第二行","updateDate":"2024-01-02T03:04:05","tags":[{"tag":"x"}]}"#,
        )
        .unwrap();
        let m = parse_series_overview(&v, "9");
        assert_eq!(m.title, "书");
        assert_eq!(m.author, "作者");
        assert!(m.description.contains("第二行"));
        assert_eq!(m.tags, vec!["x"]);
    }

    #[test]
    fn update_time_and_tasks() {
        assert_eq!(
            normalize_series_update_time("2024-01-02T03:04:05.6"),
            "2024-01-02 03:04:05"
        );
        let tasks = build_series_tasks(&["11".to_string(), "22".to_string()], &[5, 7], 5, true);
        assert_eq!(
            tasks,
            vec![
                ("005".to_string(), "11".to_string()),
                ("007".to_string(), "22".to_string())
            ]
        );
    }
}
