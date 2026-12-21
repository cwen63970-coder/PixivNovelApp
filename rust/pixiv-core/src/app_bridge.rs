//! Kotlin ↔ Rust 桥接层的 Rust 版（对拍 `app/src/main/python/app_bridge.py` 的
//! 主要入口）。公开 6 个入口，返回 JSON 字符串，与 Python 版协议一致。

use crate::chapters::markers::chapter_number_to_chinese;
use crate::chapters::splitting::{
    build_chapter_filename, sanitize_filename_part, truncate_text_to_bytes,
};
use crate::downloads::indexes::load_record_rows;
use crate::downloads::parsing::{
    clean_filename, clean_html, parse_pixiv_novel_id, parse_pixiv_series_id,
};
use crate::downloads::paths::build_series_info_file;
use crate::downloads::scraper::PixivNovelScraper;
use crate::downloads::series::{
    extract_series_contents, initial_series_metadata, next_series_cursor, parse_series_overview,
    SeriesMetadata,
};
use crate::downloads::series_flow::execute_series_tasks;
use crate::epub::builder::EpubBuilder;
use crate::postprocess::book_info::{format_update_date, format_word_count, parse_book_info_file};
use crate::postprocess::formatting::BatchTxtFileFormatter;
use crate::postprocess::merging::TxtFileMerger;
use crate::quick::{build_series_book, QuickOptions};
use regex::Regex;
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

fn err_json(message: &str) -> String {
    // 对应 Python app_bridge._failure_payload 的分类
    if let Some(start) = message.find("HTTP status ") {
        let digits: String = message[start + "HTTP status ".len()..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .collect();
        if let Ok(code) = digits.parse::<u16>() {
            if code == 401 || code == 403 {
                return json!({
                    "ok": false,
                    "authError": true,
                    "error": format!("Cookie 未登录、已过期或没有权限（HTTP {code}）。请点账号栏「重新检测」，或重新粘贴 Cookie 后再试。")
                })
                .to_string();
            }
            if code == 429 {
                return json!({
                    "ok": false,
                    "authError": false,
                    "error": "Pixiv 返回 429 限流，请等待几分钟后再试。"
                })
                .to_string();
            }
        }
    }
    let lower = message.to_lowercase();
    if lower.contains("timed out") || lower.contains("timeout") {
        return json!({
            "ok": false,
            "authError": false,
            "error": "请求超时，请检查网络或 VPN 后重试。"
        })
        .to_string();
    }
    json!({"ok": false, "authError": false, "error": message}).to_string()
}

fn to_json_string(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "{\"ok\":false,\"error\":\"json\"}".to_string())
}

fn pick_value<'a>(sources: &[&'a Value], keys: &[&str]) -> Option<&'a Value> {
    for source in sources {
        for key in keys {
            if let Some(value) = source.get(*key) {
                if !value.is_null() && value != &Value::String(String::new()) {
                    return Some(value);
                }
            }
        }
    }
    None
}

// ---------------------------------------------------------------------------
// 通用小工具
// ---------------------------------------------------------------------------

fn sanitize_output_stem(title: &str, fallback: &str) -> String {
    static WHITESPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());
    let stem = sanitize_filename_part(title);
    let stem = WHITESPACE
        .replace_all(stem.trim(), " ")
        .trim_end_matches([' ', '.'])
        .to_string();
    let stem = truncate_text_to_bytes(&stem, 200)
        .trim_end_matches([' ', '.'])
        .to_string();
    if stem.is_empty() {
        fallback.to_string()
    } else {
        stem
    }
}

fn write_single_book_info(
    path: &Path,
    title: &str,
    author: &str,
    date_value: &str,
    word_count: f64,
    description: &str,
) {
    let lines = [
        "书籍信息".to_string(),
        String::new(),
        if title.is_empty() {
            "未填".to_string()
        } else {
            title.to_string()
        },
        String::new(),
        format!("作者：{}", if author.is_empty() { "未填" } else { author }),
        String::new(),
        "连载平台：Pixiv".to_string(),
        String::new(),
        format!("连载状态：单篇（{}）", format_update_date(date_value)),
        String::new(),
        format!("字数：{}", format_word_count(word_count)),
        String::new(),
        "简介：".to_string(),
        String::new(),
        if description.trim().is_empty() {
            "（暂无简介）".to_string()
        } else {
            description.trim().to_string()
        },
        String::new(),
    ];
    let _ = std::fs::write(path, lines.join("\n"));
}

fn normalize_single_chapter(standardized_dir: &Path) {
    static MARKER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^第[一二三四五六七八九十百千零〇0-9]+章[\s　]+(.+)$").unwrap()
    });
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{1,4})[\s　]").unwrap());
    let Ok(entries) = std::fs::read_dir(standardized_dir) else {
        return;
    };
    for entry in entries.filter_map(|e| e.ok()) {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.to_lowercase().ends_with(".txt") || name.starts_with("000 ") {
            continue;
        }
        let Some(num_caps) = NUMBER.captures(&name) else {
            continue;
        };
        let path = standardized_dir.join(&name);
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut lines: Vec<String> = content.split('\n').map(str::to_string).collect();
        if lines.is_empty() {
            continue;
        }
        let Some(title_caps) = MARKER.captures(lines[0].trim()) else {
            continue;
        };
        let chapter_title = title_caps[1].trim().to_string();
        lines[0] = chapter_title.clone();
        let _ = std::fs::write(&path, lines.join("\n"));
        let new_name = build_chapter_filename(
            num_caps[1].as_ref(),
            &clean_filename(&chapter_title),
            ".txt",
        );
        if new_name != name {
            let new_path = standardized_dir.join(&new_name);
            if new_path.exists() {
                let _ = std::fs::remove_file(&new_path);
            }
            let _ = std::fs::rename(&path, &new_path);
        }
    }
}

fn series_content_metadata(data: &Value) -> HashMap<String, Value> {
    let mut metadata: HashMap<String, Value> = HashMap::new();
    let mut sources: Vec<Value> = Vec::new();
    let body = data.get("body").cloned().unwrap_or(Value::Null);
    let mut containers: Vec<&Value> = vec![&body];
    if let Some(page) = body.get("page") {
        containers.push(page);
    }
    for container in containers {
        if let Some(tn) = container.get("thumbnails").and_then(Value::as_object) {
            if let Some(v) = tn.get("novel") {
                sources.push(v.clone());
            }
        }
        if let Some(v) = container.get("novels") {
            sources.push(v.clone());
        }
    }
    for source in sources {
        let entries: Vec<&Value> = match &source {
            Value::Object(map) => map.values().collect(),
            Value::Array(arr) => arr.iter().collect(),
            _ => continue,
        };
        for entry in entries {
            if let Some(id) = entry.get("id") {
                if !id.is_null() {
                    metadata
                        .entry(id.to_string().trim_matches('"').to_string())
                        .or_insert_with(|| entry.clone());
                }
            }
        }
    }
    metadata
}

// ---------------------------------------------------------------------------
// fetch_series_chapters
// ---------------------------------------------------------------------------

pub fn fetch_series_chapters(url: &str, base_dir: &str, cookie: &str, log_path: &str) -> String {
    let base = Path::new(base_dir);
    let _ = std::fs::create_dir_all(base);
    crate::logging::start(log_path);
    crate::logging::info(&format!("开始获取系列章节列表: {url}"));
    let series_id = match parse_pixiv_series_id(url) {
        Ok(id) => id,
        Err(e) => return err_json(&e),
    };
    let scraper = PixivNovelScraper::new(cookie, base);
    let work_dir = scraper.build_series_output_dir(&series_id);
    let chapters_dir = scraper.build_chapters_dir(&work_dir);
    let mut series_info = initial_series_metadata(&series_id);
    if let Ok(overview) = scraper.fetch_series_overview(&series_id) {
        series_info = parse_series_overview(&overview, &series_id);
    }

    let mut chapters: Vec<Value> = Vec::new();
    let mut last_order = 0i64;
    let page_limit = 30i64;
    for _ in 0..1000 {
        let api_url =
            crate::downloads::endpoints::series_content_url(&series_id, page_limit, last_order);
        let data = match scraper.request_json(&api_url, Some(25), "series chapter list request") {
            Ok(d) => d,
            Err(e) => return err_json(&e),
        };
        if data.get("error").and_then(Value::as_bool).unwrap_or(false) {
            return err_json(
                data.get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("获取章节列表失败"),
            );
        }
        let contents = extract_series_contents(&data);
        if contents.is_empty() {
            break;
        }
        let metadata = series_content_metadata(&data);
        for item in &contents {
            let position = chapters.len() as i64 + 1;
            let novel_id = item
                .get("id")
                .map(|v| match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string().trim_matches('"').to_string(),
                })
                .unwrap_or_default();
            let meta = metadata.get(&novel_id).cloned().unwrap_or(Value::Null);
            let nested = item.get("novel").cloned().unwrap_or(Value::Null);
            let sources = [item, &meta, &nested];
            let title = pick_value(&sources, &["title"])
                .map(|v| v.as_str().unwrap_or("").trim().to_string())
                .unwrap_or_default();
            let word_count = pick_value(&sources, &["characterCount", "textCount", "wordCount"])
                .cloned()
                .unwrap_or(json!(0));
            let upload_date = pick_value(&sources, &["uploadDate", "createDate", "updateDate"])
                .cloned()
                .unwrap_or(json!(""));
            let downloaded = scraper.chapter_file_exists(&chapters_dir, &position.to_string());
            chapters.push(json!({
                "position": position, "id": novel_id, "title": title,
                "wordCount": word_count, "uploadDate": upload_date, "downloaded": downloaded
            }));
            if series_info.title == format!("series_{series_id}") {
                if let Some(t) = pick_value(&sources, &["seriesTitle"]).and_then(Value::as_str) {
                    series_info.title = t.to_string();
                }
            }
            if series_info.author.is_empty() {
                if let Some(a) =
                    pick_value(&sources, &["userName", "authorName"]).and_then(Value::as_str)
                {
                    series_info.author = a.to_string();
                }
            }
        }
        if (contents.len() as i64) < page_limit {
            break;
        }
        let next = next_series_cursor(&contents, last_order, page_limit);
        if next == last_order {
            break;
        }
        last_order = next;
    }

    if chapters
        .iter()
        .any(|c| c["title"].as_str().unwrap_or("").is_empty())
    {
        if let Ok(data) = scraper.request_json(
            &format!("https://www.pixiv.net/ajax/novel/series/{series_id}/content_titles?lang=zh"),
            Some(25),
            "series content titles request",
        ) {
            let body = data.get("body").cloned().unwrap_or(json!([]));
            let entries: Vec<Value> = if body.is_array() {
                body.as_array().cloned().unwrap_or_default()
            } else {
                let keys = ["contentTitles", "seriesContents", "novels"];
                keys.iter()
                    .find_map(|k| body.get(*k).and_then(Value::as_array).cloned())
                    .unwrap_or_default()
            };
            let mut titles: HashMap<String, String> = HashMap::new();
            for entry in entries {
                if let Some(obj) = entry.as_object() {
                    if let Some(id) = obj.get("id") {
                        let id_text = match id {
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        };
                        let title = obj
                            .get("title")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .trim()
                            .to_string();
                        titles.insert(id_text, title);
                    }
                }
            }
            let mut filled = 0;
            for chapter in chapters.iter_mut() {
                let title_empty = chapter["title"].as_str().unwrap_or("").is_empty();
                if title_empty {
                    if let Some(id) = chapter["id"].as_str() {
                        if let Some(title) = titles.get(id) {
                            if !title.is_empty() {
                                chapter["title"] = json!(title);
                                filled += 1;
                            }
                        }
                    }
                }
            }
            if filled > 0 {
                crate::logging::info(&format!("已用标题列表接口补齐 {filled} 章标题"));
            }
        }
    }

    if chapters.is_empty() {
        return err_json("没有找到章节，请确认系列链接与 Cookie 是否有效");
    }
    to_json_string(&json!({
        "ok": true, "seriesId": series_id, "title": series_info.title,
        "author": series_info.author, "total": chapters.len(), "chapters": chapters
    }))
}

// ---------------------------------------------------------------------------
// 选章 / 选章成书
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct SelectionChapter {
    pub position: i64,
    pub id: String,
    pub title: String,
}

#[derive(Debug, Clone)]
pub struct Selection {
    pub collection_key: String,
    pub total: i64,
    pub title: String,
    pub author: String,
    pub chapters: Vec<SelectionChapter>,
}

pub fn parse_selection(selection_json: &str) -> Option<Selection> {
    if selection_json.trim().is_empty() {
        return None;
    }
    let payload: Value = serde_json::from_str(selection_json).ok()?;
    let mut payload = payload;
    if payload.is_array() {
        payload = json!({"chapters": payload});
    }
    let raw = payload
        .get("chapters")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut seen: HashSet<i64> = HashSet::new();
    let mut chapters: Vec<SelectionChapter> = Vec::new();
    for entry in raw {
        let position = if entry.is_object() {
            entry.get("position").and_then(Value::as_i64).unwrap_or(0)
        } else {
            entry.as_i64().unwrap_or(0)
        };
        let (id, title) = if entry.is_object() {
            (
                entry
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string(),
                entry
                    .get("title")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .trim()
                    .to_string(),
            )
        } else {
            (String::new(), String::new())
        };
        if position < 1 || seen.contains(&position) {
            continue;
        }
        seen.insert(position);
        chapters.push(SelectionChapter {
            position,
            id,
            title,
        });
    }
    chapters.sort_by_key(|c| c.position);
    if chapters.is_empty() {
        return None;
    }
    Some(Selection {
        collection_key: payload
            .get("collectionKey")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
        total: payload.get("total").and_then(Value::as_i64).unwrap_or(0),
        title: payload
            .get("title")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
        author: payload
            .get("author")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string(),
        chapters,
    })
}

pub fn selection_label(positions: &[i64]) -> String {
    if positions.is_empty() {
        return String::new();
    }
    let contiguous = positions.len()
        == (positions[positions.len() - 1] - positions[0] + 1) as usize
        && positions.windows(2).all(|w| w[1] == w[0] + 1);
    if contiguous {
        if positions.len() == 1 {
            return format!("（第{}章）", positions[0]);
        }
        return format!(
            "（第{}-{}章）",
            positions[0],
            positions[positions.len() - 1]
        );
    }
    let joined = positions
        .iter()
        .map(|p| p.to_string())
        .collect::<Vec<_>>()
        .join("、");
    if joined.chars().count() <= 30 {
        return format!("（已选{joined}章）");
    }
    let mut hasher = Sha1::new();
    hasher.update(joined.as_bytes());
    let digest = hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    format!("（已选{}章-{}）", positions.len(), &digest[..6])
}

fn chapter_text_files(chapters_dir: &Path, position: i64) -> Vec<PathBuf> {
    let prefix = format!("{:03} ", position);
    let Ok(entries) = std::fs::read_dir(chapters_dir) else {
        return Vec::new();
    };
    let mut out: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with(&prefix) && n.to_lowercase().ends_with(".txt"))
                .unwrap_or(false)
        })
        .collect();
    out.sort();
    out
}

fn chapter_positions_on_disk(chapters_dir: &Path) -> Vec<i64> {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{1,4})\s+.+\.txt$").unwrap());
    let mut positions: Vec<i64> = std::fs::read_dir(chapters_dir)
        .map(|it| {
            it.filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter_map(|n| RE.captures(&n).and_then(|c| c[1].parse::<i64>().ok()))
                .filter(|n| *n > 0)
                .collect()
        })
        .unwrap_or_default();
    positions.sort();
    positions.dedup();
    positions
}

fn expected_chapter_count(scraper: &PixivNovelScraper, series_id: &str) -> i64 {
    let path = build_series_info_file(&scraper.series_dir, series_id);
    let Ok(text) = std::fs::read_to_string(path) else {
        return 0;
    };
    for line in text.lines() {
        if line.trim_start().starts_with("章节数") {
            let digits: String = line.chars().filter(|c| c.is_ascii_digit()).collect();
            return digits.parse().unwrap_or(0);
        }
    }
    0
}

fn load_record_map(csv_file: &Path) -> HashMap<i64, String> {
    let mut records = HashMap::new();
    for row in load_record_rows(csv_file) {
        if let Ok(num) = row[0].parse::<i64>() {
            records.insert(num, row[1].trim().to_string());
        }
    }
    records
}

fn restore_original_chapter_numbers(standardized_dir: &Path, positions: &[i64]) {
    static MARKER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^第[一二三四五六七八九十百千万零〇0-9]+章[\s　]+(.+)$").unwrap()
    });
    static NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{1,4})[\s　]").unwrap());
    let selected: HashSet<i64> = positions.iter().copied().collect();
    let mut names: Vec<String> = std::fs::read_dir(standardized_dir)
        .map(|it| {
            it.filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    for name in names {
        if !name.to_lowercase().ends_with(".txt") || name.contains("番外") {
            continue;
        }
        let Some(caps) = NUM.captures(&name) else {
            continue;
        };
        let Ok(position) = caps[1].parse::<i64>() else {
            continue;
        };
        if !selected.contains(&position) {
            continue;
        }
        let path = standardized_dir.join(&name);
        let Ok(content) = std::fs::read_to_string(&path) else {
            continue;
        };
        let mut lines: Vec<String> = content.split('\n').map(str::to_string).collect();
        if lines.is_empty() {
            continue;
        }
        let Some(t) = MARKER.captures(lines[0].trim()) else {
            continue;
        };
        let display = format!(
            "第{}章 {}",
            chapter_number_to_chinese(position),
            t[1].trim()
        );
        if lines[0].trim() != display {
            lines[0] = display.clone();
            let _ = std::fs::write(&path, lines.join("\n"));
        }
        let new_name = build_chapter_filename(caps[1].as_ref(), &clean_filename(&display), ".txt");
        if new_name != name {
            let new_path = standardized_dir.join(&new_name);
            if new_path.exists() {
                let _ = std::fs::remove_file(&new_path);
            }
            let _ = std::fs::rename(&path, &new_path);
        }
    }
}

fn download_selected_and_build(
    scraper: &PixivNovelScraper,
    url: &str,
    selection: &Selection,
    workers: usize,
) -> Result<Value, String> {
    let collection_key = selection.collection_key.as_str();
    let series_id = if collection_key.is_empty() {
        parse_pixiv_series_id(url)?
    } else {
        String::new()
    };
    let chapters = &selection.chapters;
    let positions: Vec<i64> = chapters.iter().map(|c| c.position).collect();
    if chapters.iter().any(|c| c.id.is_empty()) {
        return Err("选章数据缺少小说 ID，请重新获取章节列表后再试".to_string());
    }
    let work_dir = if !collection_key.is_empty() {
        scraper
            .base_dir
            .join("collection")
            .join(format!("collection_{collection_key}"))
    } else {
        scraper.build_series_output_dir(&series_id)
    };
    let chapters_dir = scraper.build_chapters_dir(&work_dir);
    std::fs::create_dir_all(&work_dir).map_err(|e| e.to_string())?;
    let mut series_info: SeriesMetadata = initial_series_metadata(if collection_key.is_empty() {
        &series_id
    } else {
        collection_key
    });
    if !selection.title.is_empty() {
        series_info.title = selection.title.clone();
    }
    if !selection.author.is_empty() {
        series_info.author = selection.author.clone();
    }
    if collection_key.is_empty() {
        if let Ok(overview) = scraper.fetch_series_overview(&series_id) {
            series_info = parse_series_overview(&overview, &series_id);
            let _ = scraper.download_series_cover(&series_id, &overview);
        }
    }
    series_info.chapter_count = if selection.total > 0 {
        selection.total
    } else {
        chapters.len() as i64
    };
    if !collection_key.is_empty() {
        let info_json = json!({
            "title": series_info.title, "author": series_info.author,
            "description": series_info.description, "update_time": series_info.update_time,
            "word_count": series_info.word_count, "chapter_count": series_info.chapter_count,
            "tags": series_info.tags
        });
        let _ = std::fs::write(
            work_dir.join("collection_info.json"),
            serde_json::to_string_pretty(&info_json).unwrap_or_default(),
        );
    } else {
        scraper.update_series_catalog(&series_id, &series_info.title);
        scraper.save_series_info_txt(&series_id, &series_info);
    }
    let (csv_file, metadata_file, summary_file) = if !collection_key.is_empty() {
        (
            work_dir.join("collection_records.csv"),
            work_dir.join("collection_metadata.json"),
            work_dir.join("collection_summary.txt"),
        )
    } else {
        (
            scraper.build_record_file("series", &series_id),
            scraper.build_metadata_file("series", &series_id),
            scraper.build_summary_file("series", &series_id),
        )
    };
    let expected_ids: HashMap<i64, String> = chapters
        .iter()
        .map(|c| (c.position, c.id.clone()))
        .collect();
    let records = load_record_map(&csv_file);
    let failed_mutex: std::sync::Mutex<Vec<i64>> = std::sync::Mutex::new(Vec::new());
    let tasks: Vec<(String, String)> = chapters
        .iter()
        .map(|c| (c.position.to_string(), c.id.clone()))
        .collect();
    execute_series_tasks(
        &tasks,
        |(pos_text, id)| {
            let position: i64 = pos_text.parse().unwrap_or(0);
            let files = chapter_text_files(&chapters_dir, position);
            let force = !files.is_empty() && records.get(&position) != expected_ids.get(&position);
            let ok = scraper.download_novel(
                id,
                &format!("{:03}", position),
                Some(&work_dir),
                Some(&csv_file),
                Some(&metadata_file),
                Some(&summary_file),
                force,
            );
            if !ok {
                failed_mutex.lock().unwrap().push(position);
            }
            if ok && force {
                let files = chapter_text_files(&chapters_dir, position);
                if let Some(newest) = files
                    .iter()
                    .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
                {
                    for p in &files {
                        if p != newest {
                            let _ = std::fs::remove_file(p);
                        }
                    }
                }
            }
            ok
        },
        workers.max(1),
        false,
    );
    let mut failed = failed_mutex.into_inner().unwrap();
    if !failed.is_empty() {
        failed.sort();
        return Err(format!(
            "以下章节下载失败：第{}章。请检查网络或 Cookie 后重试，已下载的章节会自动跳过。",
            failed
                .iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join("、")
        ));
    }
    let records = load_record_map(&csv_file);
    let mismatched: Vec<i64> = expected_ids
        .iter()
        .filter(|(p, id)| records.get(p) != Some(*id))
        .map(|(p, _)| *p)
        .collect();
    if !mismatched.is_empty() {
        let mut m = mismatched.clone();
        m.sort();
        return Err(format!(
            "章节记录校验失败（第{}章）。请重新获取章节列表后再试。",
            m.iter()
                .map(|p| p.to_string())
                .collect::<Vec<_>>()
                .join("、")
        ));
    }
    let selected_src = work_dir.join("selected_chapters_src");
    let selected_std = work_dir.join("selected_standardized");
    for d in [&selected_src, &selected_std] {
        if d.is_dir() {
            let _ = std::fs::remove_dir_all(d);
        }
        let _ = std::fs::create_dir_all(d);
    }
    for position in &positions {
        let matches = chapter_text_files(&chapters_dir, *position);
        if matches.is_empty() {
            return Err(format!("第{position}章正文文件缺失，无法成书"));
        }
        let source = matches
            .iter()
            .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
            .unwrap();
        let _ = std::fs::copy(source, selected_src.join(source.file_name().unwrap()));
    }
    BatchTxtFileFormatter::new(&selected_src, &selected_std)
        .format_all_files()
        .map_err(|e| e.to_string())?;
    restore_original_chapter_numbers(&selected_std, &positions);
    let info_path = selected_std.join("000 书籍信息.txt");
    let mut book_title = if info_path.is_file() {
        parse_book_info_file(&info_path)
            .map(|i| i.title)
            .unwrap_or_default()
    } else {
        String::new()
    };
    if book_title == "未填" {
        book_title = String::new();
    }
    if book_title.is_empty() {
        book_title = series_info.title.clone();
    }
    let label = selection_label(&positions);
    let stem = sanitize_output_stem(
        &book_title,
        &format!(
            "series_{}",
            if collection_key.is_empty() {
                &series_id
            } else {
                collection_key
            }
        ),
    );
    let label_bytes = label.as_bytes().len();
    let stem = truncate_text_to_bytes(&stem, 220usize.saturating_sub(label_bytes))
        .trim_end_matches([' ', '.'])
        .to_string();
    let output_stem = format!("{stem}{label}");
    let txt_file = work_dir.join(format!("{output_stem}.txt"));
    let epub_file = work_dir.join(format!("{output_stem}.epub"));
    let mut merger = TxtFileMerger::new(vec![selected_std.clone()], &txt_file);
    merger.update_info = true;
    merger
        .merge_txt_files()
        .ok_or_else(|| "TXT 合并失败".to_string())?;
    let mut builder = EpubBuilder::new(vec![selected_std.clone()], &epub_file);
    builder.title = if book_title.is_empty() {
        None
    } else {
        Some(book_title.clone())
    };
    builder.author = if series_info.author.is_empty() {
        None
    } else {
        Some(series_info.author.clone())
    };
    builder.build().ok_or_else(|| "EPUB 打包失败".to_string())?;
    Ok(json!({
        "epub": epub_file.to_string_lossy(), "txt": txt_file.to_string_lossy(),
        "title": output_stem, "work_dir": work_dir.to_string_lossy(), "downloaded": positions
    }))
}

// ---------------------------------------------------------------------------
// run_quick / run_single / check_cookie
// ---------------------------------------------------------------------------

pub fn run_quick(
    url: &str,
    base_dir: &str,
    cookie: &str,
    workers: usize,
    log_path: &str,
    selection_json: &str,
) -> String {
    let base = Path::new(base_dir);
    let _ = std::fs::create_dir_all(base);
    crate::logging::start(log_path);
    crate::logging::info(&format!("开始处理: {url}"));
    if !selection_json.trim().is_empty() {
        let Some(selection) = parse_selection(selection_json) else {
            return err_json("选章数据无效");
        };
        let scraper = PixivNovelScraper::new(cookie, base);
        return match download_selected_and_build(&scraper, url, &selection, workers) {
            Ok(mut value) => {
                value["ok"] = json!(true);
                to_json_string(&value)
            }
            Err(e) => err_json(&e),
        };
    }
    let scraper = PixivNovelScraper::new(cookie, base);
    let options = QuickOptions {
        workers,
        ..Default::default()
    };
    let Some(result) = build_series_book(&scraper, url, &options) else {
        return err_json("下载或成书失败，请查看运行日志");
    };
    let chapters_dir =
        scraper.build_chapters_dir(&scraper.build_series_output_dir(&result.series_id));
    let downloaded = chapter_positions_on_disk(&chapters_dir);
    let expected = expected_chapter_count(&scraper, &result.series_id);
    let title = result
        .epub_file
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    to_json_string(&json!({
        "ok": true,
        "epub": result.epub_file.to_string_lossy(),
        "txt": result.txt_file.to_string_lossy(),
        "title": title,
        "work_dir": result.work_dir.to_string_lossy(),
        "downloaded": downloaded,
        "expected": expected
    }))
}

fn value_string_field(value: &Value, key: &str) -> String {
    match value.get(key) {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

pub fn run_single(novel_target: &str, base_dir: &str, cookie: &str, log_path: &str) -> String {
    let base = Path::new(base_dir);
    let _ = std::fs::create_dir_all(base);
    crate::logging::start(log_path);
    crate::logging::info("开始处理单篇");
    let novel_id = match parse_pixiv_novel_id(novel_target) {
        Ok(id) => id,
        Err(e) => return err_json(&e),
    };
    let scraper = PixivNovelScraper::new(cookie, base);
    if !scraper.download_novel(&novel_id, "1", None, None, None, None, false) {
        return err_json("单篇下载失败，请查看运行日志");
    }
    let work_dir = scraper.build_novel_output_dir(&novel_id);
    let chapters_dir = scraper.build_chapters_dir(&work_dir);
    let standardized_dir = work_dir.join("standardized");
    let _ = std::fs::create_dir_all(&standardized_dir);
    let has_txt = std::fs::read_dir(&chapters_dir)
        .map(|it| {
            it.filter_map(|e| e.ok()).any(|e| {
                e.file_name()
                    .to_string_lossy()
                    .to_lowercase()
                    .ends_with(".txt")
            })
        })
        .unwrap_or(false);
    if !chapters_dir.is_dir() || !has_txt {
        return err_json("下载完成但未找到正文 TXT");
    }

    let detail = match scraper.request_json(
        &crate::downloads::endpoints::novel_detail_url(&novel_id),
        Some(25),
        "novel metadata request",
    ) {
        Ok(d) => d,
        Err(e) => return err_json(&e),
    };
    let body = detail.get("body").cloned().unwrap_or(Value::Null);
    let title0 = value_string_field(&body, "title").trim().to_string();
    let title = if title0.is_empty() {
        format!("novel_{novel_id}")
    } else {
        title0
    };
    let author = value_string_field(&body, "userName").trim().to_string();
    let description = clean_html(
        body.get("description")
            .and_then(Value::as_str)
            .unwrap_or(""),
    );
    let wc_value = body
        .get("characterCount")
        .filter(|v| !v.is_null())
        .or_else(|| body.get("wordCount").filter(|v| !v.is_null()))
        .cloned()
        .unwrap_or_else(|| {
            json!(body
                .get("content")
                .and_then(Value::as_str)
                .map(|s| s.chars().count())
                .unwrap_or(0))
        });
    let word_count = wc_value
        .as_f64()
        .or_else(|| wc_value.as_str().and_then(|s| s.parse().ok()))
        .unwrap_or(0.0);
    let date_value = value_string_field(&body, "uploadDate");
    let date_value = if date_value.is_empty() {
        value_string_field(&body, "createDate")
    } else {
        date_value
    };

    let mut cover_path: Option<PathBuf> = None;
    if let Some(cover_url) = body.get("coverUrl").and_then(Value::as_str) {
        if !cover_url.is_empty() {
            let path = url::Url::parse(cover_url)
                .map(|u| u.path().to_string())
                .unwrap_or_default();
            let ext = Path::new(&path)
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| format!(".{}", e.to_lowercase()))
                .unwrap_or_default();
            let ext = if [".jpg", ".jpeg", ".png", ".gif", ".webp"].contains(&ext.as_str()) {
                ext
            } else {
                ".jpg".to_string()
            };
            let candidate = work_dir.join(format!("cover{ext}"));
            if scraper.download_image(cover_url, &candidate) {
                cover_path = Some(candidate);
            }
        }
    }

    let _ = BatchTxtFileFormatter::new(&chapters_dir, &standardized_dir).format_all_files();
    normalize_single_chapter(&standardized_dir);
    let info_path = standardized_dir.join("000 书籍信息.txt");
    write_single_book_info(
        &info_path,
        &title,
        &author,
        &date_value,
        word_count,
        &description,
    );

    let stem = sanitize_output_stem(&title, &format!("novel_{novel_id}"));
    let txt_file = work_dir.join(format!("{stem}.txt"));
    let epub_file = work_dir.join(format!("{stem}.epub"));
    let mut merger = TxtFileMerger::new(vec![standardized_dir.clone()], &txt_file);
    merger.update_info = false;
    if merger.merge_txt_files().is_none() {
        return err_json("TXT 合并失败");
    }
    let mut builder = EpubBuilder::new(vec![standardized_dir.clone()], &epub_file);
    builder.title = Some(title.clone());
    builder.author = Some(author.clone());
    builder.cover = cover_path;
    if builder.build().is_none() {
        return err_json("EPUB 打包失败");
    }
    to_json_string(&json!({
        "ok": true,
        "epub": epub_file.to_string_lossy(),
        "txt": txt_file.to_string_lossy(),
        "title": stem,
        "work_dir": work_dir.to_string_lossy()
    }))
}

fn download_avatar(
    scraper: &PixivNovelScraper,
    user_id: &str,
    base_dir: &Path,
    image_url: &str,
) -> String {
    if image_url.is_empty() {
        return String::new();
    }
    let path = url::Url::parse(image_url)
        .map(|u| u.path().to_string())
        .unwrap_or_default();
    let ext = Path::new(&path)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_lowercase()))
        .unwrap_or_default();
    let ext = if [".jpg", ".jpeg", ".png", ".gif", ".webp"].contains(&ext.as_str()) {
        ext
    } else {
        ".png".to_string()
    };
    let avatar_dir = base_dir.join("avatars");
    let _ = std::fs::create_dir_all(&avatar_dir);
    let path = avatar_dir.join(format!(
        "{}{ext}",
        if user_id.is_empty() { "user" } else { user_id }
    ));
    if scraper.download_image(image_url, &path) {
        path.to_string_lossy().to_string()
    } else {
        String::new()
    }
}

pub fn check_cookie(cookie: &str, base_dir: &str, log_path: &str) -> String {
    let base = Path::new(base_dir);
    let _ = std::fs::create_dir_all(base);
    crate::logging::start(log_path);
    crate::logging::info("开始检测 Cookie");
    let scraper = PixivNovelScraper::new(cookie, base);
    let data = match scraper.request_json(
        "https://www.pixiv.net/ajax/user/self?lang=zh",
        Some(20),
        "login check",
    ) {
        Ok(d) => d,
        Err(e) => return err_json(&e),
    };
    let Some(user) = data.get("userData").filter(|u| u.is_object()) else {
        return err_json("未登录：Cookie 无效或已过期");
    };
    let user_id = {
        let id = value_string_field(user, "id");
        if id.is_empty() {
            value_string_field(user, "userId").trim().to_string()
        } else {
            id
        }
    };
    let mut name = value_string_field(user, "name").trim().to_string();
    if name.is_empty() {
        name = value_string_field(user, "pixivId").trim().to_string();
    }
    if name.is_empty() {
        name = user_id.clone();
    }
    let mut avatar_url = String::new();
    for key in [
        "profileImg",
        "profileImgBig",
        "profileImageUrl",
        "image",
        "imageBig",
    ] {
        if let Some(v) = user.get(key).and_then(Value::as_str) {
            if v.starts_with("http") {
                avatar_url = v.to_string();
                break;
            }
        }
    }
    if avatar_url.is_empty() && !user_id.is_empty() {
        if let Ok(profile) = scraper.request_json(
            &format!("https://www.pixiv.net/ajax/user/{user_id}?full=1"),
            Some(20),
            "profile request",
        ) {
            let pb = profile.get("body").cloned().unwrap_or(Value::Null);
            let a = value_string_field(&pb, "image");
            avatar_url = if a.is_empty() {
                value_string_field(&pb, "imageBig")
            } else {
                a
            };
        }
    }
    let avatar_path = download_avatar(&scraper, &user_id, base, &avatar_url);
    to_json_string(&json!({"ok": true, "name": name, "userId": user_id,
        "avatar": avatar_path, "message": "Cookie 有效"}))
}

// ---------------------------------------------------------------------------
// 合集自动发现（对拍 app_bridge.py 的 _*helpers 与 fetch_collection_chapters）
// ---------------------------------------------------------------------------

fn parse_chinese_number(text: &str) -> Option<i64> {
    if text.is_empty() {
        return None;
    }
    if text.chars().all(|c| c.is_ascii_digit()) {
        return text.parse().ok();
    }
    let digit = |c: char| -> Option<i64> {
        match c {
            '零' | '〇' => Some(0),
            '一' => Some(1),
            '二' | '两' => Some(2),
            '三' => Some(3),
            '四' => Some(4),
            '五' => Some(5),
            '六' => Some(6),
            '七' => Some(7),
            '八' => Some(8),
            '九' => Some(9),
            _ => None,
        }
    };
    if text.chars().count() > 1 && text.chars().all(|c| digit(c).is_some()) {
        let s: String = text
            .chars()
            .map(|c| digit(c).unwrap().to_string())
            .collect();
        return s.parse().ok();
    }
    let unit = |c: char| -> Option<i64> {
        match c {
            '十' => Some(10),
            '百' => Some(100),
            '千' => Some(1000),
            _ => None,
        }
    };
    let mut total = 0i64;
    let mut current = 0i64;
    let mut seen = false;
    for c in text.chars() {
        if let Some(d) = digit(c) {
            current = d;
            seen = true;
        } else if let Some(u) = unit(c) {
            total += (if current == 0 { 1 } else { current }) * u;
            current = 0;
            seen = true;
        } else if c == '万' {
            total = (total + current) * 10000;
            current = 0;
            seen = true;
        } else {
            return None;
        }
    }
    if seen {
        Some(total + current)
    } else {
        None
    }
}

fn strip_noise_suffix(title: &str) -> String {
    static NOISE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\s*[（(]\s*(?:重新上传|新)\s*[）)]\s*$").unwrap());
    let mut text = title.to_string();
    loop {
        let stripped = NOISE.replace(&text, "").to_string();
        if stripped == text {
            return stripped;
        }
        text = stripped;
    }
}

fn extract_chapter_number(title: &str) -> Option<i64> {
    static PROLOGUE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*(?:序章|序言|楔子|引子|前言)(?:[\s:：·・、.．]|$)").unwrap()
    });
    static LEADING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*([0-9]+|[零〇一二两三四五六七八九十百千万]+|终)\s*[、.．]\s*").unwrap()
    });
    let title = strip_noise_suffix(title);
    if PROLOGUE.is_match(&title) {
        return Some(0);
    }
    if let Some(caps) = LEADING.captures(&title) {
        let g = &caps[1];
        if g == "终" {
            return Some(10000);
        }
        if let Some(n) = parse_chinese_number(g) {
            return Some(n);
        }
    }
    let patterns = [
        r"第\s*([0-9]+|[零〇一二两三四五六七八九十百千万]+)\s*[章回话節节]",
        r"(?i)(?:chapter|chap\.?|episode|ep\.?)\s*([0-9]+)",
        r"[（(]\s*([0-9]+|[零〇一二两三四五六七八九十百千万]+|终)\s*[）)]\s*$",
        r"篇\s*([0-9]+|[零〇一二两三四五六七八九十百千万]+)\s*$",
        r"[\s\-_~～]([0-9]+)\s*$",
    ];
    for pat in patterns {
        if let Ok(re) = Regex::new(pat) {
            if let Some(caps) = re.captures(&title) {
                let g = &caps[1];
                if g == "终" {
                    return Some(10000);
                }
                if let Some(n) = parse_chinese_number(g) {
                    return Some(n);
                }
            }
        }
    }
    None
}

fn extract_book_title(title: &str) -> String {
    let title = strip_noise_suffix(title.trim());
    static BRACKET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"《(.+?)》").unwrap());
    if let Some(caps) = BRACKET.captures(&title) {
        return caps[1].trim().to_string();
    }
    static LEADING: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^\s*([0-9]+|[零〇一二两三四五六七八九十百千万]+|终)\s*[、.．]\s*").unwrap()
    });
    static MARKER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"第\s*(?:[0-9]+|[零〇一二两三四五六七八九十百千万]+)\s*[章回话節节]").unwrap()
    });
    let mut core = LEADING.replace(&title, "").to_string();
    if let Some(m) = MARKER.find(&core) {
        if core[..m.start()].chars().count() >= 2 {
            core = core[..m.start()].to_string();
        } else {
            for pat in [
                r"第\s*(?:[0-9]+|[零〇一二两三四五六七八九十百千万]+)\s*[章回话節节]",
                r"(?i)(?:chapter|chap\.?|episode|ep\.?)\s*(?:[0-9]+)",
                r"[（(]\s*(?:[0-9]+|[零〇一二两三四五六七八九十百千万]+|终)\s*[）)]\s*$",
                r"篇\s*(?:[0-9]+|[零〇一二两三四五六七八九十百千万]+)\s*$",
                r"[\s\-_~～](?:[0-9]+)\s*$",
            ] {
                if let Ok(re) = Regex::new(pat) {
                    core = re.replace_all(&core, "").to_string();
                }
            }
            core = core.split([':', '：']).next().unwrap_or("").to_string();
        }
    } else {
        for pat in [
            r"第\s*(?:[0-9]+|[零〇一二两三四五六七八九十百千万]+)\s*[章回话節节]",
            r"(?i)(?:chapter|chap\.?|episode|ep\.?)\s*(?:[0-9]+)",
            r"[（(]\s*(?:[0-9]+|[零〇一二两三四五六七八九十百千万]+|终)\s*[）)]\s*$",
            r"篇\s*(?:[0-9]+|[零〇一二两三四五六七八九十百千万]+)\s*$",
            r"[\s\-_~～](?:[0-9]+)\s*$",
        ] {
            if let Ok(re) = Regex::new(pat) {
                core = re.replace_all(&core, "").to_string();
            }
        }
        core = core.split([':', '：']).next().unwrap_or("").to_string();
    }
    if let Ok(re) = Regex::new(r"[\s\-_~～:：·・]+$") {
        core = re.replace_all(&core, "").to_string();
    }
    let core = core
        .trim_matches(|c| " 《》【】[]()（）".contains(c))
        .to_string();
    let core = strip_noise_suffix(&core).trim().to_string();
    if core.is_empty() {
        title
    } else {
        core
    }
}

fn normalize_title(text: &str) -> String {
    let filtered: String = text
        .chars()
        .filter(|c| !" \u{3000}《》【】[]()（）·・:：-_~～!！?？,，.。'\"“”‘’".contains(*c))
        .collect();
    filtered.to_lowercase()
}

fn strip_chapter_markers(title: &str) -> String {
    let mut text = strip_noise_suffix(title);
    if let Ok(re) = Regex::new(r"^\s*([0-9]+|[零〇一二两三四五六七八九十百千万]+|终)\s*[、.．]\s*")
    {
        text = re.replace(&text, "").to_string();
    }
    if let Ok(re) =
        Regex::new(r"第\s*(?:[0-9]+|[零〇一二两三四五六七八九十百千万]+)\s*[章回话節节]")
    {
        text = re.replace_all(&text, "").to_string();
    }
    if let Ok(re) =
        Regex::new(r"[（(]\s*(?:[0-9]+|[零〇一二两三四五六七八九十百千万]+|终)\s*[）)]\s*$")
    {
        text = re.replace(&text, "").to_string();
    }
    if let Ok(re) = Regex::new(r"篇\s*(?:[0-9]+|[零〇一二两三四五六七八九十百千万]+)\s*$")
    {
        text = re.replace(&text, "篇").to_string();
    }
    strip_noise_suffix(&text)
}

fn lcs_ratio(a: &str, b: &str) -> f64 {
    let x: Vec<char> = a.chars().collect();
    let y: Vec<char> = b.chars().collect();
    if x.is_empty() && y.is_empty() {
        return 1.0;
    }
    let mut dp = vec![vec![0usize; y.len() + 1]; x.len() + 1];
    for i in 0..x.len() {
        for j in 0..y.len() {
            dp[i + 1][j + 1] = if x[i] == y[j] {
                dp[i][j] + 1
            } else {
                dp[i][j + 1].max(dp[i + 1][j])
            };
        }
    }
    (2.0 * dp[x.len()][y.len()] as f64) / (x.len() + y.len()) as f64
}

fn titles_match(book_title: &str, candidate_title: &str, seed_title: &str) -> bool {
    let core = normalize_title(book_title);
    let candidate_core = normalize_title(&extract_book_title(candidate_title));
    if !core.is_empty() && !candidate_core.is_empty() {
        if core == candidate_core {
            return true;
        }
        let (shorter, longer) = if core.chars().count() <= candidate_core.chars().count() {
            (&core, &candidate_core)
        } else {
            (&candidate_core, &core)
        };
        if shorter.chars().count() >= 4 && longer.contains(shorter.as_str()) {
            return true;
        }
    }
    let seed_source = if seed_title.is_empty() {
        book_title
    } else {
        seed_title
    };
    let seed = normalize_title(&strip_chapter_markers(seed_source));
    let candidate = normalize_title(&strip_chapter_markers(candidate_title));
    if seed.is_empty() || candidate.is_empty() {
        return false;
    }
    lcs_ratio(&seed, &candidate) >= 0.35
}

fn collection_key(author_id: &str, book_title: &str) -> String {
    let raw = format!("{author_id}|{}", normalize_title(book_title));
    let mut h = Sha1::new();
    h.update(raw.as_bytes());
    let out = h
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    out[..12].to_string()
}

fn collection_work_dir(base_dir: &str, key: &str) -> PathBuf {
    Path::new(base_dir)
        .join("collection")
        .join(format!("collection_{key}"))
}

fn iter_novel_items(payload: &Value, items: &mut Vec<Value>) {
    match payload {
        Value::Object(map) => {
            if map.get("id").map(|v| !v.is_null()).unwrap_or(false)
                && map.get("title").map(|v| !v.is_null()).unwrap_or(false)
            {
                items.push(payload.clone());
            }
            for value in map.values() {
                iter_novel_items(value, items);
            }
        }
        Value::Array(arr) => {
            for value in arr {
                iter_novel_items(value, items);
            }
        }
        _ => {}
    }
}

pub fn fetch_collection_chapters(
    url: &str,
    base_dir: &str,
    cookie: &str,
    log_path: &str,
) -> String {
    let base = Path::new(base_dir);
    let _ = std::fs::create_dir_all(base);
    crate::logging::start(log_path);
    crate::logging::info(&format!("开始自动发现合集: {url}"));
    let novel_id = match parse_pixiv_novel_id(url) {
        Ok(id) => id,
        Err(e) => return err_json(&e),
    };
    let scraper = PixivNovelScraper::new(cookie, base);
    let detail = match scraper.request_json(
        &crate::downloads::endpoints::novel_detail_url(&novel_id),
        Some(25),
        "collection seed novel request",
    ) {
        Ok(d) => d,
        Err(e) => return err_json(&e),
    };
    if detail
        .get("error")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return err_json(
            detail
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("获取单篇信息失败"),
        );
    }
    let body = detail.get("body").cloned().unwrap_or(Value::Null);
    let author_id = value_string_field(&body, "userId").trim().to_string();
    let author = value_string_field(&body, "userName").trim().to_string();
    let seed_title = value_string_field(&body, "title").trim().to_string();
    if author_id.is_empty() || seed_title.is_empty() {
        return err_json("单篇信息不完整，无法自动发现同系列篇目");
    }
    let mut book_title = extract_book_title(&seed_title);
    if book_title.chars().count() > 24 {
        book_title = book_title
            .chars()
            .take(24)
            .collect::<String>()
            .trim_end_matches([' ', '，', '、'])
            .to_string();
    }
    let mut candidates: HashMap<String, Value> = HashMap::new();
    let mut warnings: Vec<String> = Vec::new();
    let add_items = |payload: &Value, candidates: &mut HashMap<String, Value>| {
        let mut items = Vec::new();
        iter_novel_items(payload, &mut items);
        for item in items {
            let id = value_string_field(&item, "id").trim().to_string();
            if !id.is_empty() && !candidates.contains_key(&id) {
                candidates.insert(id, item);
            }
        }
    };

    if let Ok(profile) = scraper.request_json(
        &format!("https://www.pixiv.net/ajax/user/{author_id}/profile/all?lang=zh"),
        Some(25),
        "author works request",
    ) {
        if !profile
            .get("error")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            let novels = profile
                .get("body")
                .and_then(|b| b.get("novels"))
                .cloned()
                .unwrap_or(Value::Null);
            add_items(&novels, &mut candidates);
            if let Some(obj) = novels.as_object() {
                for (key, value) in obj {
                    if key.chars().all(|c| c.is_ascii_digit()) && !candidates.contains_key(key) {
                        candidates.insert(key.clone(), json!({"id": key}));
                    }
                    let s = match value {
                        Value::String(s) => s.clone(),
                        Value::Number(n) => n.to_string(),
                        _ => String::new(),
                    };
                    if s.chars().all(|c| c.is_ascii_digit())
                        && !s.is_empty()
                        && !candidates.contains_key(&s)
                    {
                        candidates.insert(s.clone(), json!({"id": s}));
                    }
                }
            }
        } else {
            warnings.push(format!(
                "作者作品列表返回错误：{}",
                profile
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("未知原因")
            ));
        }
    } else {
        warnings.push("作者作品列表获取失败，可能漏掉部分篇目".to_string());
    }

    let missing: Vec<String> = candidates
        .iter()
        .filter(|(_, v)| value_string_field(v, "title").trim().is_empty())
        .map(|(k, _)| k.clone())
        .collect();
    if !missing.is_empty() {
        // 原 Python 这里是 ThreadPoolExecutor(max_workers=4) 并发补详情。
        let fill_tasks: Vec<(String, String)> = missing
            .iter()
            .take(200)
            .map(|id| (id.clone(), String::new()))
            .collect();
        let found: std::sync::Mutex<Vec<(String, Value)>> = std::sync::Mutex::new(Vec::new());
        execute_series_tasks(
            &fill_tasks,
            |(item_id, _)| {
                if let Ok(data) = scraper.request_json(
                    &crate::downloads::endpoints::novel_detail_url(item_id),
                    Some(25),
                    "author novel detail request",
                ) {
                    let b = data.get("body").cloned().unwrap_or(Value::Null);
                    if !value_string_field(&b, "title").is_empty() {
                        found.lock().unwrap().push((
                            item_id.clone(),
                            json!({
                                "id": item_id, "title": b.get("title").cloned().unwrap_or(Value::Null),
                                "userId": b.get("userId").cloned().unwrap_or(json!(author_id)),
                                "userName": b.get("userName").cloned().unwrap_or(json!(author)),
                                "textCount": b.get("characterCount").or_else(|| b.get("wordCount")).cloned().unwrap_or(json!(0)),
                                "uploadDate": b.get("uploadDate").or_else(|| b.get("createDate")).cloned().unwrap_or(json!(""))
                            }),
                        ));
                        return true;
                    }
                }
                false
            },
            4,
            false,
        );
        for (item_id, value) in found.into_inner().unwrap() {
            candidates.insert(item_id, value);
        }
    }

    let keyword: String = book_title.chars().take(16).collect();
    let encoded: String = url::form_urlencoded::byte_serialize(keyword.as_bytes()).collect();
    for page in 1..=5 {
        let u = format!("https://www.pixiv.net/ajax/search/novels/{encoded}?word={encoded}&order=date_d&mode=all&p={page}&s_mode=s_tag&type=all&lang=zh");
        let Ok(search) = scraper.request_json(&u, Some(25), "novel title search request") else {
            break;
        };
        if search
            .get("error")
            .and_then(Value::as_bool)
            .unwrap_or(false)
        {
            break;
        }
        let data = search
            .get("body")
            .and_then(|b| b.get("novel"))
            .and_then(|n| n.get("data"))
            .cloned()
            .unwrap_or(json!([]));
        let arr = data.as_array().cloned().unwrap_or_default();
        if arr.is_empty() {
            break;
        }
        add_items(&data, &mut candidates);
        if arr.len() < 60 {
            break;
        }
    }

    if !candidates.contains_key(&novel_id) {
        candidates.insert(novel_id.clone(), json!({
            "id": novel_id, "title": seed_title, "userId": author_id, "userName": author,
            "textCount": body.get("characterCount").or_else(|| body.get("wordCount")).cloned().unwrap_or(json!(0)),
            "uploadDate": body.get("uploadDate").or_else(|| body.get("createDate")).cloned().unwrap_or(json!(""))
        }));
    }

    #[derive(Clone)]
    struct PoolItem {
        id: String,
        title: String,
        chapter_number: Option<i64>,
        word_count: Value,
        upload_date: String,
    }
    let mut pool: Vec<PoolItem> = Vec::new();
    for (item_id, item) in &candidates {
        let item_author = value_string_field(item, "userId").trim().to_string();
        if !item_author.is_empty() && item_author != author_id {
            continue;
        }
        let title = value_string_field(item, "title").trim().to_string();
        if title.is_empty() {
            continue;
        }
        pool.push(PoolItem {
            id: item_id.clone(),
            title: title.clone(),
            chapter_number: extract_chapter_number(&title),
            word_count: item
                .get("characterCount")
                .or_else(|| item.get("textCount"))
                .or_else(|| item.get("wordCount"))
                .cloned()
                .unwrap_or(json!(0)),
            upload_date: value_string_field(item, "uploadDate")
                .trim()
                .to_string()
                .to_string()
                .to_string(),
        });
    }
    // fill upload_date fallback
    for item in &mut pool {
        if item.upload_date.is_empty() {
            let v = &candidates[&item.id];
            let d = value_string_field(v, "createDate");
            item.upload_date = if d.is_empty() {
                value_string_field(v, "updateDate")
            } else {
                d
            };
        }
    }

    let mut matched: Vec<PoolItem> = Vec::new();
    let mut matched_ids: HashSet<String> = HashSet::new();
    for item in &pool {
        if item.id == novel_id || titles_match(&book_title, &item.title, &seed_title) {
            matched.push(item.clone());
            matched_ids.insert(item.id.clone());
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        let references: Vec<String> = matched.iter().map(|i| i.title.clone()).collect();
        for item in &pool {
            if matched_ids.contains(&item.id) {
                continue;
            }
            if references
                .iter()
                .any(|r| titles_match(&book_title, &item.title, r))
            {
                matched.push(item.clone());
                matched_ids.insert(item.id.clone());
                changed = true;
            }
        }
    }
    if matched.is_empty() {
        return err_json("没有找到同系列篇目，请确认链接与 Cookie 是否有效");
    }
    matched.sort_by(|a, b| {
        let ka = (
            a.chapter_number.is_none(),
            a.chapter_number.unwrap_or(0),
            a.upload_date.clone(),
            a.id.clone(),
        );
        let kb = (
            b.chapter_number.is_none(),
            b.chapter_number.unwrap_or(0),
            b.upload_date.clone(),
            b.id.clone(),
        );
        ka.cmp(&kb)
    });
    let numbers: Vec<Option<i64>> = matched.iter().map(|i| i.chapter_number).collect();
    let all_some = numbers.iter().all(|n| n.is_some());
    let distinct: HashSet<i64> = numbers.iter().flatten().copied().collect();
    let use_numbers = all_some
        && distinct.len() == numbers.len()
        && distinct.iter().min().copied().unwrap_or(0) >= 1
        && distinct.iter().max().copied().unwrap_or(0) < 10000;
    let collection_key = collection_key(&author_id, &book_title);
    let work_dir = collection_work_dir(base_dir, &collection_key);
    let chapters_dir = scraper.build_chapters_dir(&work_dir);
    let mut chapters: Vec<Value> = Vec::new();
    for (index, item) in matched.iter().enumerate() {
        let position = if use_numbers {
            item.chapter_number.unwrap()
        } else {
            (index + 1) as i64
        };
        let downloaded = scraper.chapter_file_exists(&chapters_dir, &position.to_string());
        chapters.push(json!({
            "position": position, "id": item.id, "title": item.title,
            "wordCount": item.word_count, "uploadDate": item.upload_date, "downloaded": downloaded
        }));
    }
    chapters.sort_by_key(|c| c["position"].as_i64().unwrap_or(0));
    to_json_string(&json!({
        "ok": true, "collectionKey": collection_key, "title": book_title,
        "author": author, "total": chapters.len(), "chapters": chapters, "warnings": warnings
    }))
}

pub fn run_collection(
    selection_json: &str,
    base_dir: &str,
    cookie: &str,
    workers: usize,
    log_path: &str,
) -> String {
    let base = Path::new(base_dir);
    let _ = std::fs::create_dir_all(base);
    crate::logging::start(log_path);
    crate::logging::info("开始合集成书");
    let Some(selection) = parse_selection(selection_json) else {
        return err_json("请先查找同系列并勾选要下载的篇目");
    };
    let scraper = PixivNovelScraper::new(cookie, base);
    match download_selected_and_build(&scraper, "", &selection, workers) {
        Ok(mut value) => {
            value["ok"] = json!(true);
            to_json_string(&value)
        }
        Err(e) => err_json(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_parse_and_label() {
        let s = parse_selection(r#"[10, 11, 12]"#).unwrap();
        assert_eq!(s.chapters.len(), 3);
        assert_eq!(s.chapters[0].position, 10);
        assert_eq!(selection_label(&[10, 11, 12]), "（第10-12章）");
        assert_eq!(selection_label(&[10]), "（第10章）");
    }

    #[test]
    fn title_helpers() {
        assert_eq!(extract_chapter_number("第12章 标题"), Some(12));
        assert_eq!(extract_chapter_number("序章"), Some(0));
        assert_eq!(extract_book_title("《测试书》 第3章"), "测试书");
        assert!(titles_match("测试书", "测试书 第3章 标题", ""));
    }
}

#[cfg(test)]
mod logging_and_error_tests {
    use super::*;

    #[test]
    fn error_classification() {
        let v: Value = serde_json::from_str(&err_json("HTTP status 403")).unwrap();
        assert_eq!(v["authError"], true);
        assert!(v["error"].as_str().unwrap().contains("HTTP 403"));
        let v: Value = serde_json::from_str(&err_json("HTTP status 429")).unwrap();
        assert!(v["error"].as_str().unwrap().contains("429"));
        let v: Value = serde_json::from_str(&err_json("connection error: timed out")).unwrap();
        assert!(v["error"].as_str().unwrap().contains("超时"));
        let v: Value = serde_json::from_str(&err_json("something else")).unwrap();
        assert_eq!(v["authError"], false);
    }

    #[test]
    fn logging_writes_file() {
        let path = std::env::temp_dir().join(format!("pixiv-core-log-{}.log", std::process::id()));
        crate::logging::start(path.to_str().unwrap());
        crate::logging::info("hello-log");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("hello-log"));
    }
}

// ---------------------------------------------------------------------------
// 按作者汇集：把一个作者的全部小说按发布时间排成一本“合集”
// ---------------------------------------------------------------------------

pub fn fetch_author_novels(url: &str, base_dir: &str, cookie: &str, log_path: &str) -> String {
    let base = Path::new(base_dir);
    let _ = std::fs::create_dir_all(base);
    crate::logging::start(log_path);
    crate::logging::info(&format!("开始按作者汇集: {url}"));
    let novel_id = match parse_pixiv_novel_id(url) {
        Ok(id) => id,
        Err(e) => return err_json(&e),
    };
    let scraper = PixivNovelScraper::new(cookie, base);
    let detail = match scraper.request_json(
        &crate::downloads::endpoints::novel_detail_url(&novel_id),
        Some(25),
        "author collection seed request",
    ) {
        Ok(d) => d,
        Err(e) => return err_json(&e),
    };
    if detail
        .get("error")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return err_json(
            detail
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("获取单篇信息失败"),
        );
    }
    let body = detail.get("body").cloned().unwrap_or(Value::Null);
    let author_id = value_string_field(&body, "userId").trim().to_string();
    let author = value_string_field(&body, "userName").trim().to_string();
    if author_id.is_empty() {
        return err_json("单篇信息缺少作者 ID，无法按作者汇集");
    }

    let profile = match scraper.request_json(
        &format!("https://www.pixiv.net/ajax/user/{author_id}/profile/all?lang=zh"),
        Some(25),
        "author works request",
    ) {
        Ok(v) => v,
        Err(e) => return err_json(&e),
    };
    if profile
        .get("error")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        return err_json(
            profile
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("获取作者作品列表失败"),
        );
    }
    let novels = profile
        .get("body")
        .and_then(|b| b.get("novels"))
        .cloned()
        .unwrap_or(Value::Null);
    let mut ids: Vec<String> = Vec::new();
    match &novels {
        Value::Object(obj) => {
            for (k, v) in obj {
                if !k.is_empty() && k.chars().all(|c| c.is_ascii_digit()) {
                    ids.push(k.clone());
                }
                if let Value::String(s) = v {
                    if s.chars().all(|c| c.is_ascii_digit()) {
                        ids.push(s.clone());
                    }
                }
            }
        }
        Value::Array(arr) => {
            for item in arr {
                if let Some(id) = item.get("id") {
                    ids.push(match id {
                        Value::String(s) => s.clone(),
                        other => other.to_string(),
                    });
                }
            }
        }
        _ => {}
    }
    ids.sort();
    ids.dedup();
    if ids.is_empty() {
        return err_json("作者作品列表为空");
    }

    let mut items: Vec<Value> = Vec::new();
    for id in &ids {
        let Ok(d) = scraper.request_json(
            &crate::downloads::endpoints::novel_detail_url(id),
            Some(25),
            "author novel detail request",
        ) else {
            continue;
        };
        let b = d.get("body").cloned().unwrap_or(Value::Null);
        let title = value_string_field(&b, "title").trim().to_string();
        if title.is_empty() {
            continue;
        }
        let uid = value_string_field(&b, "userId").trim().to_string();
        if !uid.is_empty() && uid != author_id {
            continue;
        }
        let word_count = b
            .get("characterCount")
            .or_else(|| b.get("textCount"))
            .or_else(|| b.get("wordCount"))
            .cloned()
            .unwrap_or(json!(0));
        let upload_date = {
            let u = value_string_field(&b, "uploadDate");
            if u.is_empty() {
                value_string_field(&b, "createDate")
            } else {
                u
            }
        };
        items.push(
            json!({"id": id, "title": title, "wordCount": word_count, "uploadDate": upload_date}),
        );
    }
    if items.is_empty() {
        return err_json("没有找到该作者的小说");
    }
    // 按 uploadDate 升序（发布时间顺序），相同时按 id 数字升序
    items.sort_by(|a, b| {
        let ak = (
            a["uploadDate"].as_str().unwrap_or("").to_string(),
            a["id"].as_str().unwrap_or("").to_string(),
        );
        let bk = (
            b["uploadDate"].as_str().unwrap_or("").to_string(),
            b["id"].as_str().unwrap_or("").to_string(),
        );
        ak.cmp(&bk)
    });

    // 用作者全部题目的最长公共前缀当默认书名（“小绿茶…” -> “小绿茶”）
    let titles: Vec<Vec<char>> = items
        .iter()
        .map(|i| i["title"].as_str().unwrap_or("").chars().collect())
        .collect();
    let mut prefix: Vec<char> = titles.get(0).cloned().unwrap_or_default();
    for t in titles.iter().skip(1) {
        let mut i = 0;
        while i < prefix.len() && i < t.len() && prefix[i] == t[i] {
            i += 1;
        }
        prefix.truncate(i);
    }
    let mut book_title: String = prefix
        .into_iter()
        .collect::<String>()
        .trim()
        .trim_end_matches([' ', '，', '、', '。', '.'])
        .to_string();
    if book_title.chars().count() < 2 {
        book_title = format!("作者合集_{author_id}");
    }
    if book_title.chars().count() > 30 {
        book_title = book_title.chars().take(30).collect();
    }

    let collection_key = crate::app_bridge::collection_key(&author_id, &book_title);
    let work_dir = collection_work_dir(base_dir, &collection_key);
    let chapters_dir = scraper.build_chapters_dir(&work_dir);
    let mut chapters: Vec<Value> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        let position = (i + 1) as i64;
        let downloaded = scraper.chapter_file_exists(&chapters_dir, &position.to_string());
        chapters.push(json!({
            "position": position,
            "id": item["id"], "title": item["title"],
            "wordCount": item["wordCount"], "uploadDate": item["uploadDate"],
            "downloaded": downloaded
        }));
    }
    crate::logging::info(&format!("按作者汇集完成：{} 篇", chapters.len()));
    to_json_string(&json!({
        "ok": true, "collectionKey": collection_key, "title": book_title,
        "author": author, "total": chapters.len(), "chapters": chapters, "warnings": []
    }))
}
