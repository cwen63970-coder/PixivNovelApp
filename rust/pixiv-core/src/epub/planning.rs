//! EPUB 阅读顺序与卷章节层级规划。
//! 对拍 `pixiv_novel_toolkit/epub/planning.py`。

use crate::chapters::volumes::Volume;
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChapterRef {
    pub key: String,
    pub display_title: String,
    pub path: PathBuf,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpineItem {
    /// "chap" | "vol" | "info" | "cover"
    pub kind: String,
    pub fname: String,
    pub id: String,
    pub title: String,
    pub key: Option<String>,
    pub path: Option<PathBuf>,
    pub vol: Option<usize>,
    pub img: Option<String>,
}

pub type VolumeChapters = BTreeMap<usize, Vec<String>>;

pub fn plan_spine(
    chapters: &[ChapterRef],
    volumes: &[Volume],
    warning: Option<&dyn Fn(&str)>,
    info: Option<&dyn Fn(&str)>,
) -> (Vec<SpineItem>, VolumeChapters) {
    let mut valid_volumes: Vec<(String, i64, i64, Vec<String>)> = Vec::new();
    for volume in volumes {
        let keys: Vec<String> = chapters
            .iter()
            .filter(|chapter| {
                chapter.key.chars().all(|c| c.is_ascii_digit())
                    && !chapter.key.is_empty()
                    && chapter
                        .key
                        .parse::<i64>()
                        .map(|n| volume.start <= n && n <= volume.end)
                        .unwrap_or(false)
            })
            .map(|chapter| chapter.key.clone())
            .collect();
        if keys.is_empty() {
            if let Some(warning) = warning {
                warning(&format!(
                    "卷「{}」范围内没有匹配章节（{}-{}），不生成该卷页",
                    volume.name, volume.start, volume.end
                ));
            }
            continue;
        }
        if let Some(info) = info {
            info(&format!(
                "卷「{}」: 覆盖 {} 章（{}~{}）",
                volume.name,
                keys.len(),
                keys.first().unwrap(),
                keys.last().unwrap()
            ));
        }
        valid_volumes.push((volume.name.clone(), volume.start, volume.end, keys));
    }

    let mut spine_items: Vec<SpineItem> = Vec::new();
    let mut chapter_sequence = 0usize;
    for chapter in chapters {
        let mut volume_index: Option<usize> = None;
        if !chapter.key.is_empty() && chapter.key.chars().all(|c| c.is_ascii_digit()) {
            if let Ok(number) = chapter.key.parse::<i64>() {
                for (index, volume) in valid_volumes.iter().enumerate() {
                    if volume.1 <= number && number <= volume.2 {
                        volume_index = Some(index + 1);
                        break;
                    }
                }
            }
        }
        if let Some(index) = volume_index {
            if valid_volumes[index - 1].3.first() == Some(&chapter.key) {
                spine_items.push(SpineItem {
                    kind: "vol".to_string(),
                    fname: format!("vol_{index}.xhtml"),
                    id: format!("vol_{index}"),
                    title: valid_volumes[index - 1].0.clone(),
                    // 目录渲染用 vol 字段把章节归到卷下；缺了它多卷 TOC 会摊平。
                    vol: Some(index),
                    ..Default::default()
                });
            }
        }
        chapter_sequence += 1;
        let filename = if !chapter.key.is_empty() && chapter.key.chars().all(|c| c.is_ascii_digit())
        {
            format!("chap_{}.xhtml", chapter.key)
        } else {
            format!("chap_{chapter_sequence:04}.xhtml")
        };
        let id = filename[..filename.len() - 6].to_string();
        spine_items.push(SpineItem {
            kind: "chap".to_string(),
            fname: filename,
            id,
            title: chapter.display_title.clone(),
            key: Some(chapter.key.clone()),
            path: Some(chapter.path.clone()),
            vol: volume_index,
            img: None,
        });
    }

    let volume_chapters: VolumeChapters = valid_volumes
        .iter()
        .enumerate()
        .map(|(index, volume)| (index + 1, volume.3.clone()))
        .collect();
    (spine_items, volume_chapters)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(key: &str, title: &str) -> ChapterRef {
        ChapterRef {
            key: key.to_string(),
            display_title: title.to_string(),
            path: PathBuf::from(format!("/tmp/{key}.txt")),
        }
    }

    #[test]
    fn spine_with_volume() {
        let chapters = vec![
            chapter("001", "第一章 开始"),
            chapter("002", "第二章 继续"),
            chapter("003", "第三章 结束"),
        ];
        let volumes = vec![Volume {
            name: "第一卷".into(),
            start: 1,
            end: 2,
        }];
        let (items, map) = plan_spine(&chapters, &volumes, None, None);
        assert_eq!(items[0].kind, "vol");
        assert_eq!(items[0].fname, "vol_1.xhtml");
        assert_eq!(items[0].vol, Some(1));
        assert_eq!(items[1].kind, "chap");
        assert_eq!(items[1].fname, "chap_001.xhtml");
        assert_eq!(items[1].vol, Some(1));
        assert_eq!(map[&1], vec!["001", "002"]);
    }
}
