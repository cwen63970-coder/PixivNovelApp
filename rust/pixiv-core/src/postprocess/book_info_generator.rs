//! 流水线书籍信息文件的发现、生成与刷新。
//! 对拍 `pixiv_novel_toolkit/postprocess/book_info_generator.py`。

use crate::chapters::overlay::collect_text_overlay;
use crate::postprocess::book_info::{
    format_update_date, format_word_count, parse_pixiv_info_file, parse_pixiv_metadata_file,
    upsert_maker_line, PixivInfo, BLANK_BOOK_INFO_TEMPLATE, TEXT_BOOK_INFO_TEMPLATE,
};
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static WORD_COUNT_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^字数[：:].*$").unwrap());
static STATUS_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^连载状态[：:].*$").unwrap());
static DATE_IN_STATUS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"（([^）]*)）").unwrap());
static VOLUME_LINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)^卷/篇数[：:].*$\n?").unwrap());
static STATUS_LINE_WITH_NEWLINE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?m)(^连载状态[：:].*$\n?)").unwrap());

#[derive(Debug, Clone)]
pub struct BookInfoGenerator {
    pub source_dirs: Vec<PathBuf>,
    pub source_dir: PathBuf,
}

fn mtime(path: &Path) -> std::time::SystemTime {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .unwrap_or(std::time::UNIX_EPOCH)
}

impl BookInfoGenerator {
    pub fn new(source_dir: &Path) -> Self {
        Self {
            source_dirs: vec![source_dir.to_path_buf()],
            source_dir: source_dir.to_path_buf(),
        }
    }

    pub fn from_dirs(source_dirs: &[PathBuf]) -> Self {
        Self {
            source_dirs: source_dirs.to_vec(),
            source_dir: source_dirs.first().cloned().unwrap_or_default(),
        }
    }

    pub fn find_pixiv_info(&self) -> Option<PixivInfo> {
        let mut candidates: Vec<PathBuf> = vec![self.source_dir.clone()];
        if let Some(parent) = self.source_dir.parent() {
            if !parent.as_os_str().is_empty() {
                candidates.push(parent.to_path_buf());
                if let Some(grandparent) = parent.parent() {
                    if !grandparent.as_os_str().is_empty() {
                        candidates.push(grandparent.to_path_buf());
                    }
                }
            }
        }
        for directory in candidates {
            if !directory.is_dir() {
                continue;
            }
            let names: Vec<String> = std::fs::read_dir(&directory)
                .map(|items| {
                    items
                        .filter_map(|entry| entry.ok())
                        .filter_map(|entry| entry.file_name().into_string().ok())
                        .collect()
                })
                .unwrap_or_default();
            for filename in &names {
                if (filename.ends_with("_info.txt") && filename.starts_with("series_"))
                    || filename == "_info.txt"
                {
                    return parse_pixiv_info_file(&directory.join(filename));
                }
            }
            for filename in &names {
                if filename.ends_with("_metadata.json") && filename.starts_with("series_") {
                    return parse_pixiv_metadata_file(&directory.join(filename));
                }
            }
        }
        None
    }

    fn scan_chapter_stats(&self, output_dir: &Path) -> (i64, i64) {
        if !output_dir.is_dir() {
            return (0, 0);
        }
        let mut main_count = 0;
        let mut extra_count = 0;
        for filename in std::fs::read_dir(output_dir)
            .map(|items| {
                items
                    .filter_map(|entry| entry.ok())
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
        {
            if !filename.to_lowercase().ends_with(".txt") {
                continue;
            }
            if filename.starts_with("000 ") || filename.starts_with('_') {
                continue;
            }
            if filename.contains("番外") {
                extra_count += 1;
            } else {
                main_count += 1;
            }
        }
        (main_count, extra_count)
    }

    pub fn generate(&self, output_dir: &Path) -> std::io::Result<PathBuf> {
        let content = match self.find_pixiv_info() {
            None => BLANK_BOOK_INFO_TEMPLATE.to_string(),
            Some(info) => {
                let (mut main_count, mut extra_count) = self.scan_chapter_stats(&self.source_dir);
                if main_count + extra_count == 0 {
                    main_count = info.chapter_count;
                    extra_count = info.extra_count;
                }
                let mut parts = Vec::new();
                if main_count > 0 {
                    parts.push(format!("{main_count}章"));
                }
                if extra_count > 0 {
                    parts.push(format!("{extra_count}番外"));
                }
                let status_base = if parts.is_empty() {
                    "未知".to_string()
                } else {
                    parts.join("+")
                };
                let update_date = format_update_date(&info.update_time);
                let status = if update_date != "未知日期" {
                    format!("{status_base}（{update_date}）")
                } else {
                    status_base
                };
                let title = if info.title.is_empty() {
                    "未填"
                } else {
                    &info.title
                };
                let author = if info.author.is_empty() {
                    "未填"
                } else {
                    &info.author
                };
                let description = if info.description.is_empty() {
                    "未填"
                } else {
                    &info.description
                };
                crate::epub::fill_template(
                    TEXT_BOOK_INFO_TEMPLATE,
                    &[
                        ("{title}", title),
                        ("{author}", author),
                        ("{platform}", &info.platform),
                        ("{status}", &status),
                        ("{word_count}", &format_word_count(info.word_count as f64)),
                        ("{description}", description),
                    ],
                )
            }
        };
        let output_path = output_dir.join("000 书籍信息.txt");
        std::fs::write(&output_path, format!("{content}\n"))?;
        Ok(output_path)
    }

    pub fn count_chars_in_dir(&self, directory: &Path) -> i64 {
        if !directory.is_dir() {
            return 0;
        }
        let mut total = 0i64;
        for filename in std::fs::read_dir(directory)
            .map(|items| {
                items
                    .filter_map(|entry| entry.ok())
                    .filter_map(|entry| entry.file_name().into_string().ok())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
        {
            if !filename.to_lowercase().ends_with(".txt") {
                continue;
            }
            if filename.starts_with("000 ") || filename.starts_with('_') {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(directory.join(&filename)) {
                total += text
                    .lines()
                    .map(|line| line.trim())
                    .filter(|line| !line.is_empty())
                    .map(|line| line.chars().count() as i64)
                    .sum::<i64>();
            }
        }
        total
    }

    fn collect_chapters_for_merge(&self) -> Vec<(String, PathBuf)> {
        let overlay = collect_text_overlay(&self.source_dirs, true, None);
        let mut chapters: Vec<(String, PathBuf)> = overlay
            .into_iter()
            .map(|(key, (_, path))| (key, path))
            .collect();
        chapters.sort_by(|a, b| {
            let a_num = !a.0.is_empty() && a.0.chars().all(|c| c.is_ascii_digit());
            let b_num = !b.0.is_empty() && b.0.chars().all(|c| c.is_ascii_digit());
            match (a_num, b_num) {
                (true, true) => {
                    a.0.parse::<u64>()
                        .unwrap_or(0)
                        .cmp(&b.0.parse::<u64>().unwrap_or(0))
                }
                (true, false) => std::cmp::Ordering::Less,
                (false, true) => std::cmp::Ordering::Greater,
                (false, false) => a.0.cmp(&b.0),
            }
        });
        chapters
    }

    fn count_chars_for_merge(&self) -> i64 {
        let mut total = 0i64;
        for (_, path) in self.collect_chapters_for_merge() {
            if let Ok(text) = std::fs::read_to_string(&path) {
                total += text
                    .lines()
                    .map(|line| line.trim())
                    .filter(|line| !line.is_empty())
                    .map(|line| line.chars().count() as i64)
                    .sum::<i64>();
            }
        }
        total
    }

    fn count_chapters_for_merge(&self) -> (i64, i64) {
        let mut main_count = 0;
        let mut extra_count = 0;
        for (_, path) in self.collect_chapters_for_merge() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name.contains("番外") {
                extra_count += 1;
            } else {
                main_count += 1;
            }
        }
        (main_count, extra_count)
    }

    fn find_existing_book_info(directory: &Path) -> Option<PathBuf> {
        let mut candidates = vec![directory.to_path_buf()];
        if let Some(parent) = directory.parent() {
            if !parent.as_os_str().is_empty() {
                candidates.push(parent.join("standardized"));
                candidates.push(parent.to_path_buf());
            }
        }
        for candidate in candidates {
            if candidate.as_os_str().is_empty() || !candidate.is_dir() {
                continue;
            }
            let path = candidate.join("000 书籍信息.txt");
            if path.is_file() {
                return Some(path);
            }
        }
        None
    }

    fn find_newest_book_info(&self) -> Option<PathBuf> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        for directory in &self.source_dirs {
            if let Some(path) = Self::find_existing_book_info(directory) {
                if !candidates.contains(&path) {
                    candidates.push(path);
                }
            }
        }
        candidates.into_iter().max_by_key(|p| mtime(p))
    }

    fn find_book_info_direct(&self) -> Option<PathBuf> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        for directory in &self.source_dirs {
            let path = directory.join("000 书籍信息.txt");
            if path.is_file() && !candidates.contains(&path) {
                candidates.push(path);
            }
        }
        candidates.into_iter().max_by_key(|p| mtime(p))
    }

    pub fn update_word_count_for_merge(
        &self,
        output_dir: Option<&Path>,
        search_parent: bool,
        volumes: Option<&[crate::chapters::volumes::Volume]>,
        maker: Option<&str>,
    ) -> Option<PathBuf> {
        let existing = if search_parent {
            self.find_newest_book_info()
        } else {
            self.find_book_info_direct()
        }?;
        let content = std::fs::read_to_string(&existing).ok()?;
        let actual_word_count = self.count_chars_for_merge();
        let word_count_text = format_word_count(actual_word_count as f64);
        let m = WORD_COUNT_LINE_RE.find(&content)?;
        let new_content = format!(
            "{}{}{}",
            &content[..m.start()],
            format!("字数：{word_count_text}"),
            &content[m.end()..]
        );

        let (main_count, extra_count) = self.count_chapters_for_merge();
        let mut parts = Vec::new();
        if main_count > 0 {
            parts.push(format!("{main_count}章"));
        }
        if extra_count > 0 {
            parts.push(format!("{extra_count}番外"));
        }
        let status_base = if parts.is_empty() {
            "未知".to_string()
        } else {
            parts.join("+")
        };
        let date_suffix = STATUS_LINE_RE
            .find(&new_content)
            .and_then(|m| DATE_IN_STATUS_RE.captures(m.as_str()))
            .map(|c| format!("（{}）", c.get(1).unwrap().as_str()))
            .unwrap_or_default();
        let new_content = match STATUS_LINE_RE.find(&new_content) {
            Some(m) => format!(
                "{}{}{}",
                &new_content[..m.start()],
                format!("连载状态：{status_base}{date_suffix}"),
                &new_content[m.end()..]
            ),
            None => new_content,
        };
        let mut new_content = VOLUME_LINE_RE.replace_all(&new_content, "").into_owned();
        if let Some(volumes) = volumes {
            if !volumes.is_empty() {
                if let Some(m) = STATUS_LINE_WITH_NEWLINE_RE.find(&new_content) {
                    let replacement = format!("{}卷/篇数：{}\n", m.as_str(), volumes.len());
                    new_content = format!(
                        "{}{}{}",
                        &new_content[..m.start()],
                        replacement,
                        &new_content[m.end()..]
                    );
                }
            }
        }
        let (new_content, _) = upsert_maker_line(&new_content, maker, None);

        let target = output_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.source_dirs.last().cloned().unwrap_or_default());
        std::fs::create_dir_all(&target).ok()?;
        let output_path = target.join("000 书籍信息.txt");
        std::fs::write(&output_path, new_content).ok()?;
        Some(output_path)
    }

    pub fn update_maker_for_merge(
        &self,
        maker: &str,
        output_dir: Option<&Path>,
        search_parent: bool,
    ) -> Option<PathBuf> {
        if maker.is_empty() {
            return None;
        }
        let existing = if search_parent {
            self.find_newest_book_info()
        } else {
            self.find_book_info_direct()
        }?;
        let content = std::fs::read_to_string(&existing).ok()?;
        let (new_content, replaced) = upsert_maker_line(&content, Some(maker), None);
        if !replaced {
            return None;
        }
        let target = output_dir
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.source_dirs.last().cloned().unwrap_or_default());
        std::fs::create_dir_all(&target).ok()?;
        let output_path = target.join("000 书籍信息.txt");
        std::fs::write(&output_path, new_content).ok()?;
        Some(output_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(tag: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("pixiv-core-big-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn generate_from_series_info() {
        let dir = setup("gen");
        std::fs::write(
            dir.join("series_7_info.txt"),
            "系列名称：测试系列\n作者：某作者\n更新时间：2024-01-02\n总字数：12345\n章节数：2\n简介：简介内容\n",
        )
        .unwrap();
        let std_dir = dir.join("standardized");
        std::fs::create_dir_all(&std_dir).unwrap();
        std::fs::write(std_dir.join("001 第一章.txt"), "正文").unwrap();
        std::fs::write(std_dir.join("002 番外 小故事.txt"), "正文").unwrap();

        let path = BookInfoGenerator::new(&std_dir).generate(&std_dir).unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        assert!(text.contains("测试系列"));
        assert!(text.contains("1章+1番外"));
        assert!(text.contains("1.2万字"));
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn update_word_count_for_merge_matches_python() {
        use crate::chapters::volumes::Volume;
        let dir = setup("mergeupdate");
        let std_dir = dir.join("standardized");
        std::fs::create_dir_all(&std_dir).unwrap();
        std::fs::write(
            std_dir.join("000 书籍信息.txt"),
            "书籍信息\n\n测试书名\n\n作者：作者\n\n连载平台：Pixiv\n\n连载状态：2章（2024年1月2日）\n\n字数：1.2万字\n\n简介：\n\n一些简介\n",
        )
        .unwrap();
        std::fs::write(
            std_dir.join("001 第一章 开始.txt"),
            "第一章 开始\n\n第一段内容\n",
        )
        .unwrap();
        std::fs::write(
            std_dir.join("002 番外：小故事.txt"),
            "番外：小故事\n\n番外内容\n",
        )
        .unwrap();
        let volumes = [Volume {
            name: "第一卷".to_string(),
            start: 1,
            end: 2,
        }];
        let path = BookInfoGenerator::new(&std_dir)
            .update_word_count_for_merge(None, true, Some(&volumes), Some("测试人"))
            .unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        assert!(text.contains("连载状态：1章+1番外（2024年1月2日）\n卷/篇数：1\n"));
        assert!(text.contains("字数：0.0万字"));
        assert!(text.contains("TXT制作：测试人"));
    }

    #[test]
    fn blank_template_when_no_info() {
        let dir = setup("blank");
        let out = dir.join("out");
        std::fs::create_dir_all(&out).unwrap();
        let p = BookInfoGenerator::new(&dir).generate(&out).unwrap();
        let text = std::fs::read_to_string(p).unwrap();
        assert!(text.starts_with("书籍信息\n\n未填"));
    }
}
