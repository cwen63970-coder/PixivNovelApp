//! 系列目录分页获取与下载任务执行。
//! 对拍 `pixiv_novel_toolkit/downloads/series_flow.py`。

use crate::downloads::endpoints::{series_content_url, series_overview_url};
use crate::downloads::series::{
    collect_series_page, extract_series_contents, merge_series_page_metadata, next_series_cursor,
    SeriesMetadata,
};
use crate::downloads::parsing::is_truthy;
use serde_json::Value;

#[derive(Debug, Clone)]
pub struct SeriesCatalog {
    pub chapter_ids: Vec<String>,
    pub word_count: i64,
    pub metadata: SeriesMetadata,
}

pub fn fetch_series_overview(
    series_id: &str,
    request_json: &mut dyn FnMut(&str, u64, &str) -> Result<Value, String>,
) -> Result<Value, String> {
    let data = request_json(
        &series_overview_url(series_id),
        25,
        "series overview request",
    )?;
    if data.get("error").map(is_truthy).unwrap_or(false) {
        return Err(data
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("Failed to fetch series overview")
            .to_string());
    }
    Ok(data.get("body").cloned().unwrap_or(Value::Null))
}

pub fn fetch_series_catalog(
    series_id: &str,
    request_json: &mut dyn FnMut(&str, u64, &str) -> Result<Value, String>,
    metadata: &SeriesMetadata,
    page_limit: i64,
) -> Result<SeriesCatalog, String> {
    let mut chapter_ids: Vec<String> = Vec::new();
    let mut word_count = 0i64;
    let mut current = metadata.clone();
    let mut last_order = 0i64;

    loop {
        let api_url = series_content_url(series_id, page_limit, last_order);
        let data = request_json(&api_url, 25, "series metadata request")?;
        if data.get("error").map(is_truthy).unwrap_or(false) {
            return Err(data
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("series api error")
                .to_string());
        }
        let contents = extract_series_contents(&data);
        if contents.is_empty() {
            break;
        }
        let (page_ids, page_words) = collect_series_page(&contents);
        chapter_ids.extend(page_ids);
        word_count += page_words;
        current = merge_series_page_metadata(&current, &data, &contents, series_id);
        if (contents.len() as i64) < page_limit {
            break;
        }
        last_order = next_series_cursor(&contents, last_order, page_limit);
    }
    Ok(SeriesCatalog {
        chapter_ids,
        word_count,
        metadata: current,
    })
}

/// 串行或并发执行系列任务（std::thread::scope，无需外部依赖）。
pub fn execute_series_tasks(
    tasks: &[(String, String)],
    process_task: impl Fn(&(String, String)) -> bool + Sync,
    workers: usize,
    index_only: bool,
) -> usize {
    if index_only || workers <= 1 {
        return tasks.iter().filter(|task| process_task(task)).count();
    }
    use std::sync::atomic::{AtomicUsize, Ordering};
    let next = AtomicUsize::new(0);
    let success = AtomicUsize::new(0);
    let nthreads = workers.min(tasks.len().max(1));
    std::thread::scope(|scope| {
        for _ in 0..nthreads {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= tasks.len() {
                    break;
                }
                if process_task(&tasks[i]) {
                    success.fetch_add(1, Ordering::SeqCst);
                }
            });
        }
    });
    success.load(Ordering::SeqCst)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn execute_series_tasks_runs_concurrently() {
        let tasks: Vec<(String, String)> = (0..8)
            .map(|i| (format!("{i:03}"), "x".to_string()))
            .collect();
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let ok = execute_series_tasks(
            &tasks,
            |_| {
                let now = active.fetch_add(1, Ordering::SeqCst) + 1;
                peak.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(5));
                active.fetch_sub(1, Ordering::SeqCst);
                true
            },
            4,
            false,
        );
        assert_eq!(ok, 8);
        assert!(peak.load(Ordering::SeqCst) > 1);
    }

    #[test]
    fn execute_series_tasks_index_only_is_sequential() {
        let tasks = vec![("001".to_string(), "x".to_string())];
        assert_eq!(execute_series_tasks(&tasks, |_| true, 4, true), 1);
    }
}
