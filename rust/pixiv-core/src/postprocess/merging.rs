//! 多目录章节覆盖与整本 TXT 合并。
//! 对拍 `pixiv_novel_toolkit/postprocess/merging.py`。

use crate::chapters::overlay::collect_text_overlay;
use crate::chapters::volumes::{load_volumes_file, Volume};
use crate::postprocess::book_info_generator::BookInfoGenerator;
use crate::postprocess::formatting::interleave_blank_lines;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct TxtFileMerger {
    pub input_folders: Vec<PathBuf>,
    pub output_file: PathBuf,
    pub update_info: bool,
    pub volumes_file: Option<PathBuf>,
    pub indent: bool,
    pub maker: Option<String>,
}

fn sort_key(key: &str) -> (u8, u64, String) {
    if !key.is_empty() && key.chars().all(|c| c.is_ascii_digit()) {
        (0, key.parse::<u64>().unwrap_or(0), String::new())
    } else {
        (1, 0, key.to_string())
    }
}

impl TxtFileMerger {
    pub fn new(input_folders: Vec<PathBuf>, output_file: &Path) -> Self {
        Self {
            input_folders,
            output_file: output_file.to_path_buf(),
            update_info: false,
            volumes_file: None,
            indent: false,
            maker: None,
        }
    }

    fn collect_files(&self) -> Vec<(String, (String, PathBuf))> {
        collect_text_overlay(&self.input_folders, false, None)
    }

    pub fn merge_txt_files(&self) -> Option<PathBuf> {
        let mut collected = self.collect_files();
        if collected.is_empty() {
            return None;
        }
        let volumes: Vec<Volume> = if let Some(volumes_file) = &self.volumes_file {
            load_volumes_file(Some(volumes_file), None, None, None)?
        } else {
            Vec::new()
        };

        if self.update_info {
            let path = BookInfoGenerator::from_dirs(&self.input_folders)
                .update_word_count_for_merge(None, true, Some(&volumes), self.maker.as_deref());
            if path.is_some() {
                collected = self.collect_files();
            }
        } else if let Some(maker) = &self.maker {
            if !maker.is_empty() {
                let path = BookInfoGenerator::from_dirs(&self.input_folders)
                    .update_maker_for_merge(maker, None, true);
                if path.is_some() {
                    collected = self.collect_files();
                }
            }
        }

        crate::logging::info(&format!("正在合并 {} 个文件", collected.len()));
        let mut sorted_keys: Vec<String> = collected.iter().map(|(k, _)| k.clone()).collect();
        sorted_keys.sort_by_key(|key| sort_key(key));

        let mut volume_first_chapters: HashMap<String, String> = HashMap::new();
        for volume in &volumes {
            for key in &sorted_keys {
                if !key.is_empty() && key.chars().all(|c| c.is_ascii_digit()) {
                    if let Ok(number) = key.parse::<i64>() {
                        if volume.start <= number && number <= volume.end {
                            volume_first_chapters.insert(key.clone(), volume.name.clone());
                            break;
                        }
                    }
                }
            }
        }

        let mut output = String::new();
        for key in &sorted_keys {
            let (filename, file_path) = collected
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, v)| v.clone())
                .unwrap();
            let _ = filename;
            if let Some(volume_name) = volume_first_chapters.get(key) {
                output.push_str(&format!("\n{volume_name}\n\n"));
            }
            let content = std::fs::read_to_string(&file_path).ok()?;
            let mut stripped_lines: Vec<String> = content
                .lines()
                .map(|line| line.trim().to_string())
                .filter(|line| !line.is_empty())
                .collect();
            if self.indent && key != "000" && !stripped_lines.is_empty() {
                let first = stripped_lines[0].clone();
                let mut indented = vec![first];
                indented.extend(
                    stripped_lines[1..]
                        .iter()
                        .map(|line| format!("\u{3000}\u{3000}{line}")),
                );
                stripped_lines = indented;
            }
            if !stripped_lines.is_empty() {
                output.push_str(&stripped_lines.join("\n\n"));
                output.push_str("\n\n");
            }
        }
        std::fs::write(&self.output_file, output).ok()?;
        crate::logging::info(&format!(
            "合并完成，输出文件为: {}",
            self.output_file.display()
        ));
        Some(self.output_file.clone())
    }

    pub fn add_blank_lines(&self, input_file: &Path, output_file: &Path) -> std::io::Result<()> {
        let content = std::fs::read_to_string(input_file)?;
        let lines: Vec<String> = content.lines().map(str::to_string).collect();
        std::fs::write(output_file, interleave_blank_lines(&lines).join("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_basic() {
        let dir = std::env::temp_dir().join(format!("pixiv-core-merge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("001 第一章.txt"), "第一行\n第二行\n").unwrap();
        std::fs::write(dir.join("000 书籍信息.txt"), "书籍信息\n\n书名\n").unwrap();
        let out = dir.join("out.txt");
        let merger = TxtFileMerger::new(vec![dir.clone()], &out);
        let got = merger.merge_txt_files().unwrap();
        assert_eq!(got, out);
        let text = std::fs::read_to_string(&out).unwrap();
        assert!(text.contains("第一行\n\n第二行"));
    }
}
