//! 下载索引的 CSV/JSON 持久化与派生摘要生成。
//! 对拍 `pixiv_novel_toolkit/downloads/indexes.py`。

use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

/// 多 worker 并发下载时保护 records.csv / metadata.json / summary.txt 的
/// 读-改-写，避免互相覆盖（对应 Python scraper.py 的 _index_lock）。
static INDEX_LOCK: LazyLock<Mutex<()>> = LazyLock::new(|| Mutex::new(()));
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn lock_indexes() -> std::sync::MutexGuard<'static, ()> {
    INDEX_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 先写同目录临时文件再 rename，读方不会看到被截断的半截文件。
fn write_atomic(path: &Path, bytes: &[u8]) {
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => {
            let _ = std::fs::write(path, bytes);
            return;
        }
    };
    let _ = std::fs::create_dir_all(parent);
    let stem = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("index");
    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(".{stem}.tmp-{}-{seq}", std::process::id()));
    if let Err(error) = std::fs::write(&tmp, bytes) {
        crate::logging::info(&format!("写入临时索引失败（{}）：{error}", tmp.display()));
        return;
    }
    if let Err(error) = std::fs::rename(&tmp, path) {
        crate::logging::info(&format!(
            "替换索引文件失败（{}）：{error}",
            path.display()
        ));
        let _ = std::fs::remove_file(&tmp);
    }
}

fn read_csv_rows(path: &Path) -> Vec<Vec<String>> {
    let Ok(mut reader) = csv::ReaderBuilder::new().has_headers(false).from_path(path) else {
        return Vec::new();
    };
    reader
        .records()
        .filter_map(|record| record.ok())
        .map(|record| record.iter().map(str::to_string).collect())
        .collect()
}

/// 读取两列章节记录，跳过格式不完整的行。
pub fn load_record_rows(csv_file: &Path) -> Vec<Vec<String>> {
    if !csv_file.exists() {
        return Vec::new();
    }
    read_csv_rows(csv_file)
        .into_iter()
        .filter(|row| row.len() == 2)
        .collect()
}

/// 写入章节号到小说 ID 的映射，并按数字章节号排序。
pub fn save_chapter_record(chapter_num: i64, novel_id: &str, csv_file: &Path) {
    let _guard = lock_indexes();
    let mut records: HashMap<i64, String> = HashMap::new();
    for row in read_csv_rows(csv_file) {
        if row.len() == 2 {
            if let Ok(num) = row[0].parse::<i64>() {
                records.insert(num, row[1].trim().to_string());
            }
        }
    }
    records.insert(chapter_num, novel_id.trim().to_string());
    let mut numbers: Vec<i64> = records.keys().copied().collect();
    numbers.sort();
    let mut buf: Vec<u8> = Vec::new();
    {
        let mut writer = csv::WriterBuilder::new().from_writer(&mut buf);
        for num in numbers {
            let _ = writer.write_record([format!("{num:03}"), records[&num].clone()]);
        }
        let _ = writer.flush();
    }
    write_atomic(csv_file, &buf);
}

/// 更新单章 metadata 记录，同时保留同文件中的已有章节。
pub fn save_metadata_record(
    chapter_num: i64,
    title: &str,
    formatted_time: &str,
    word_count: &Value,
    description: &str,
    metadata_file: &Path,
) {
    let _guard = lock_indexes();
    let mut records: serde_json::Map<String, Value> = if metadata_file.exists() {
        std::fs::read_to_string(metadata_file)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default()
    } else {
        serde_json::Map::new()
    };
    records.insert(
        format!("{:03}", chapter_num),
        json!({
            "title": title,
            "time": formatted_time,
            "word_count": word_count,
            "desc": if description.is_empty() { "（本章无简介或留言）" } else { description },
        }),
    );
    if let Ok(text) = serde_json::to_string_pretty(&Value::Object(records)) {
        write_atomic(metadata_file, text.as_bytes());
    }
}

fn value_to_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// 从 metadata 真值源重新生成按章节号排序的可读摘要。
pub fn regenerate_summary(metadata_file: &Path, summary_file: &Path) {
    let _guard = lock_indexes();
    if !metadata_file.exists() {
        return;
    }
    let Ok(text) = std::fs::read_to_string(metadata_file) else {
        return;
    };
    let Ok(Value::Object(records)) = serde_json::from_str::<Value>(&text) else {
        return;
    };
    let mut keys: Vec<&String> = records.keys().collect();
    keys.sort();
    let mut out = String::new();
    for key in keys {
        let data = &records[key];
        out.push_str(&format!(
            "{key} {} {} 字数: {}\n{}\n\n",
            data.get("title").map(value_to_text).unwrap_or_default(),
            data.get("time").map(value_to_text).unwrap_or_default(),
            data.get("word_count")
                .map(value_to_text)
                .unwrap_or_default(),
            data.get("desc").map(value_to_text).unwrap_or_default(),
        ));
    }
    write_atomic(summary_file, out.as_bytes());
}

/// 累加 metadata 中有效的单章 word_count，读取失败时返回 0。
pub fn sum_word_count_from_metadata(metadata_file: &Path) -> i64 {
    if !metadata_file.exists() {
        return 0;
    }
    let Ok(text) = std::fs::read_to_string(metadata_file) else {
        return 0;
    };
    let Ok(Value::Object(records)) = serde_json::from_str::<Value>(&text) else {
        return 0;
    };
    let mut total = 0i64;
    for value in records.values() {
        if let Some(word_count) = value.get("word_count") {
            if word_count.is_number() {
                total += word_count.as_f64().unwrap_or(0.0) as i64;
            }
        }
    }
    total
}

/// 更新系列 ID 与名称对照表，并保持可预测的 ID 排序。
pub fn update_series_catalog(csv_file: &Path, series_id: &str, series_title: &str) {
    let _guard = lock_indexes();
    let mut records: HashMap<String, String> = HashMap::new();
    for row in read_csv_rows(csv_file) {
        if row.len() >= 2 {
            records.insert(row[0].trim().to_string(), row[1].trim().to_string());
        }
    }
    records.insert(
        series_id.trim().to_string(),
        series_title.trim().to_string(),
    );
    let mut keys: Vec<String> = records.keys().cloned().collect();
    keys.sort_by(|a, b| match (a.parse::<i64>(), b.parse::<i64>()) {
        (Ok(x), Ok(y)) => x.cmp(&y),
        _ => a.cmp(b),
    });
    let mut buf: Vec<u8> = Vec::new();
    {
        let mut writer = csv::WriterBuilder::new().from_writer(&mut buf);
        for key in keys {
            let _ = writer.write_record([key.as_str(), records[&key].as_str()]);
        }
        let _ = writer.flush();
    }
    write_atomic(csv_file, &buf);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapter_record_roundtrip() {
        let dir = std::env::temp_dir().join(format!("pixiv-core-indexes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let csv = dir.join("series_1_records.csv");
        save_chapter_record(2, "200", &csv);
        save_chapter_record(1, "100", &csv);
        let rows = load_record_rows(&csv);
        assert_eq!(
            rows,
            vec![
                vec!["001".to_string(), "100".to_string()],
                vec!["002".to_string(), "200".to_string()]
            ]
        );
    }

    #[test]
    fn concurrent_chapter_records_are_not_lost() {
        let dir = std::env::temp_dir().join(format!(
            "pixiv-core-indexes-conc-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let csv = dir.join("series_conc_records.csv");
        let handles: Vec<_> = (1..=16)
            .map(|i| {
                let csv = csv.clone();
                std::thread::spawn(move || {
                    save_chapter_record(i, &(1000 + i).to_string(), &csv);
                })
            })
            .collect();
        for handle in handles {
            handle.join().unwrap();
        }
        let rows = load_record_rows(&csv);
        assert_eq!(rows.len(), 16, "concurrent writes lost rows: {rows:?}");
    }

    #[test]
    fn metadata_and_summary() {
        let dir = std::env::temp_dir().join(format!("pixiv-core-meta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let meta = dir.join("series_1_metadata.json");
        let summary = dir.join("series_1_summary.txt");
        let wc = serde_json::json!(123);
        save_metadata_record(1, "标题", "2024-01-02", &wc, "简介", &meta);
        assert_eq!(sum_word_count_from_metadata(&meta), 123);
        regenerate_summary(&meta, &summary);
        assert!(std::fs::read_to_string(&summary)
            .unwrap()
            .contains("字数: 123"));
    }
}
