//! CSV 批量下载与缺失章节重试使用的共享任务逻辑。
//! 对拍 `pixiv_novel_toolkit/downloads/batch.py`。

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BatchResult {
    pub total: usize,
    pub successful: usize,
}

pub fn record_rows_to_tasks(rows: &[Vec<String>]) -> Vec<(String, String)> {
    rows.iter()
        .map(|row| (row[0].trim().to_string(), row[1].trim().to_string()))
        .collect()
}

pub fn find_missing_records(
    tasks: &[(String, String)],
    chapter_exists: impl Fn(&str) -> bool,
) -> Vec<(String, String)> {
    tasks
        .iter()
        .filter(|(num, _)| !chapter_exists(num))
        .cloned()
        .collect()
}

pub fn execute_batch_tasks(
    tasks: &[(String, String)],
    mut process_task: impl FnMut(&(String, String)) -> bool,
) -> BatchResult {
    let successful = tasks.iter().filter(|task| process_task(task)).count();
    BatchResult {
        total: tasks.len(),
        successful,
    }
}

pub fn unresolved_chapter_numbers(
    tasks: &[(String, String)],
    chapter_exists: impl Fn(&str) -> bool,
) -> Vec<String> {
    tasks
        .iter()
        .filter(|(num, _)| !chapter_exists(num))
        .map(|(num, _)| num.clone())
        .collect()
}
