//! TXT 段落、标点与章节文件格式化。
//! 对拍 `pixiv_novel_toolkit/postprocess/formatting.py`。

use crate::chapters::markers::chapter_number_to_chinese;
use crate::chapters::overlay::collect_text_overlay;
use crate::chapters::splitting::build_chapter_filename;
use crate::downloads::parsing::clean_filename;
use crate::postprocess::book_info_generator::BookInfoGenerator;
use regex::Regex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

static LEADING_DIGITS_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d+)").unwrap());
static CHAPTER_FILE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+)\s+(.*?)(?:\.txt)$").unwrap());
static CHAPTER_TITLE_PREFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^第[一二三四五六七八九十百千万零\d]+章\s*").unwrap());

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PunctuationStats {
    pub original_quote: usize,
    pub front_quote: usize,
    pub back_quote: usize,
    pub original_exclamation: usize,
    pub original_question: usize,
    pub unpaired: usize,
}

pub fn interleave_blank_lines(lines: &[String]) -> Vec<String> {
    let mut result = Vec::new();
    for line in lines {
        let stripped = line.trim();
        if !stripped.is_empty() {
            result.push(stripped.to_string());
            result.push(String::new());
        }
    }
    result
}

/// 把 `! ? "` 转为中文标点，并返回转换统计。
pub fn convert_punctuation(text: &str) -> (String, PunctuationStats) {
    let mut characters: Vec<char> = Vec::new();
    let mut front_quotes = 0;
    let mut back_quotes = 0;
    let mut quote_open = true;
    for character in text.chars() {
        match character {
            '"' => {
                if quote_open {
                    characters.push('“');
                    front_quotes += 1;
                } else {
                    characters.push('”');
                    back_quotes += 1;
                }
                quote_open = !quote_open;
            }
            '!' => characters.push('！'),
            '?' => characters.push('？'),
            _ => characters.push(character),
        }
    }
    let original_quote = text.matches('"').count();
    let stats = PunctuationStats {
        original_quote,
        front_quote: front_quotes,
        back_quote: back_quotes,
        original_exclamation: text.matches('!').count(),
        original_question: text.matches('?').count(),
        unpaired: original_quote % 2,
    };
    (characters.into_iter().collect(), stats)
}

#[derive(Debug, Clone)]
pub struct BatchTxtFileFormatter {
    pub input_folder: PathBuf,
    pub output_folder: PathBuf,
    pub punct: bool,
    pub overlay_folders: Vec<PathBuf>,
}

fn read_dir_names(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .map(|items| {
            items
                .filter_map(|entry| entry.ok())
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect()
        })
        .unwrap_or_default()
}

impl BatchTxtFileFormatter {
    pub fn new(input_folder: &Path, output_folder: &Path) -> Self {
        Self {
            input_folder: input_folder.to_path_buf(),
            output_folder: output_folder.to_path_buf(),
            punct: false,
            overlay_folders: Vec::new(),
        }
    }

    pub fn with_punct(mut self, punct: bool) -> Self {
        self.punct = punct;
        self
    }

    pub fn with_overlay_folders(mut self, overlay_folders: Vec<PathBuf>) -> Self {
        self.overlay_folders = overlay_folders;
        self
    }

    fn load_metadata_titles(&self) -> HashMap<i64, String> {
        let mut titles: HashMap<i64, String> = HashMap::new();
        let mut candidates: Vec<PathBuf> = vec![self.input_folder.clone()];
        if let Ok(abs) = std::fs::canonicalize(&self.input_folder) {
            if let Some(parent) = abs.parent() {
                candidates.push(parent.to_path_buf());
            }
        }
        for directory in candidates {
            if !directory.is_dir() {
                continue;
            }
            let mut names = read_dir_names(&directory);
            names.sort();
            for filename in names {
                if !filename.ends_with("_metadata.json") {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(directory.join(&filename)) else {
                    continue;
                };
                let Ok(serde_json::Value::Object(records)) = serde_json::from_str(&text) else {
                    continue;
                };
                for (number, record) in records {
                    let title = record.get("title").and_then(|v| v.as_str()).unwrap_or("");
                    if title.is_empty() {
                        continue;
                    }
                    let Ok(num) = number.parse::<i64>() else {
                        continue;
                    };
                    titles.insert(num, title.trim().to_string());
                }
            }
        }
        titles
    }

    fn archive_previous_titles(&self, filenames: &[String], new_filename: &str) {
        let backup_folder = self.output_folder.join("_format_backups");
        for filename in filenames {
            if filename == new_filename {
                continue;
            }
            let source = self.output_folder.join(filename);
            if !source.is_file() {
                continue;
            }
            let _ = std::fs::create_dir_all(&backup_folder);
            let (stem, extension) = match filename.rsplit_once('.') {
                Some((s, e)) => (s.to_string(), format!(".{e}")),
                None => (filename.clone(), String::new()),
            };
            let mut backup_path = backup_folder.join(filename);
            let mut suffix = 1;
            while backup_path.exists() {
                backup_path = backup_folder.join(format!("{stem}.backup_{suffix}{extension}"));
                suffix += 1;
            }
            let _ = std::fs::rename(&source, &backup_path);
        }
    }

    pub fn format_all_files(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.output_folder)?;
        let mut existing_by_number: HashMap<i64, Vec<String>> = HashMap::new();
        for filename in read_dir_names(&self.output_folder) {
            if let Some(caps) = LEADING_DIGITS_RE.captures(&filename) {
                if filename.to_lowercase().ends_with(".txt") {
                    if let Ok(number) = caps.get(1).unwrap().as_str().parse::<i64>() {
                        existing_by_number.entry(number).or_default().push(filename);
                    }
                }
            }
        }
        let mut input_folders = vec![self.input_folder.clone()];
        input_folders.extend(self.overlay_folders.iter().cloned());
        let collected = collect_text_overlay(&input_folders, false, None);
        let mut text_files: Vec<(String, PathBuf)> = collected
            .into_iter()
            .map(|(_, (filename, path))| (filename, path))
            .collect();
        text_files.sort_by_key(|(filename, _)| {
            LEADING_DIGITS_RE
                .captures(filename)
                .and_then(|caps| caps.get(1).unwrap().as_str().parse::<i64>().ok())
                .unwrap_or(0)
        });

        crate::logging::info(&format!(
            "共发现 {} 个 txt 文件；punct={}",
            text_files.len(),
            self.punct
        ));
        let metadata_titles = self.load_metadata_titles();
        let mut main_chapter_count: i64 = 1;
        for (index, (text_file, input_path)) in text_files.iter().enumerate() {
            let index = index + 1;
            let Some(caps) = CHAPTER_FILE_RE.captures(text_file) else {
                continue;
            };
            let prefix = caps.get(1).unwrap().as_str().to_string();
            let mut raw_title = caps.get(2).unwrap().as_str().to_string();
            let prefix_num: i64 = prefix.parse().unwrap_or(0);
            if prefix_num == 0 {
                continue;
            }

            if let Some(full_title) = metadata_titles.get(&prefix_num) {
                if !full_title.is_empty() && raw_title.ends_with('…') {
                    let normalized_full = clean_filename(full_title);
                    let base = raw_title.strip_suffix('…').unwrap_or(&raw_title).trim_end();
                    if normalized_full.starts_with(base) {
                        raw_title = full_title.clone();
                    }
                }
            }

            let clean_title = CHAPTER_TITLE_PREFIX_RE
                .replace(&raw_title, "")
                .trim()
                .to_string();
            let (display_title, kind) = if clean_title.contains("番外") {
                let cleaned = clean_title
                    .replace("番外：", "")
                    .replace("番外", "")
                    .trim()
                    .to_string();
                let display = if cleaned.is_empty() {
                    "番外".to_string()
                } else {
                    format!("番外：{cleaned}")
                };
                (display, "番外")
            } else {
                let display = format!(
                    "第{}章 {}",
                    chapter_number_to_chinese(main_chapter_count),
                    clean_title
                );
                main_chapter_count += 1;
                (display, "正文")
            };
            let _ = kind;

            let new_filename =
                build_chapter_filename(&prefix, &clean_filename(&display_title), ".txt");
            let output_path = self.output_folder.join(&new_filename);
            let content = std::fs::read_to_string(input_path)?;
            let lines: Vec<String> = content.lines().map(str::to_string).collect();
            let mut new_lines = interleave_blank_lines(&lines);

            if self.punct {
                let (converted, _stats) = convert_punctuation(&new_lines.join("\n"));
                new_lines = converted.split('\n').map(str::to_string).collect();
            }

            std::fs::write(
                &output_path,
                format!("{display_title}\n\n{}", new_lines.join("\n")),
            )?;
            self.archive_previous_titles(
                existing_by_number
                    .get(&prefix_num)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]),
                &new_filename,
            );
            let _ = index;
        }

        BookInfoGenerator::new(&self.input_folder).generate(&self.output_folder)?;
        crate::logging::info("批量格式化完成");
        Ok(())
    }
}

pub struct TxtFileFormatter {
    pub input_file: PathBuf,
    pub output_file: PathBuf,
}

impl TxtFileFormatter {
    pub fn new(input_file: &Path, output_file: &Path) -> Self {
        Self {
            input_file: input_file.to_path_buf(),
            output_file: output_file.to_path_buf(),
        }
    }

    pub fn add_blank_lines(&self) -> std::io::Result<()> {
        let content = std::fs::read_to_string(&self.input_file)?;
        let lines: Vec<String> = content.lines().map(str::to_string).collect();
        std::fs::write(&self.output_file, interleave_blank_lines(&lines).join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn punctuation_conversion() {
        let (out, stats) = convert_punctuation("他说\"你好!\" 真的吗?");
        assert_eq!(out, "他说“你好！” 真的吗？");
        assert_eq!(stats.front_quote, 1);
        assert_eq!(stats.back_quote, 1);
        assert_eq!(stats.original_exclamation, 1);
        assert_eq!(stats.original_question, 1);
        assert_eq!(stats.unpaired, 0);
    }

    #[test]
    fn interleave() {
        let lines: Vec<String> = vec!["a".into(), " ".into(), "b".into()];
        assert_eq!(interleave_blank_lines(&lines), vec!["a", "", "b", ""]);
    }

    #[test]
    fn format_pipeline() {
        let dir = std::env::temp_dir().join(format!("pixiv-core-format-{}", std::process::id()));
        let src = dir.join("chapters");
        let dst = dir.join("standardized");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&src).unwrap();
        std::fs::write(src.join("001 第1章 开始.txt"), "第一段\n第二段\n").unwrap();
        std::fs::write(src.join("002 番外 小故事.txt"), "番外正文\n").unwrap();

        BatchTxtFileFormatter::new(&src, &dst)
            .format_all_files()
            .unwrap();
        let a = std::fs::read_to_string(dst.join("001 第一章 开始.txt")).unwrap();
        assert!(a.starts_with("第一章 开始\n\n第一段\n\n第二段\n"));
        assert!(dst.join("002 番外：小故事.txt").exists());
    }
}
