//! EPUB 构建器编排（对拍 `pixiv_novel_toolkit/epub/builder.py`）。
//!
//! 这一版覆盖 App 主流程用到的路径；Pillow 图片压缩（`image_quality`）未移植。

use crate::chapters::markers::parse_chapter_marker;
use crate::chapters::overlay::collect_text_overlay;
use crate::chapters::volumes::{load_volumes_file, Volume};
use crate::epub::{fill_template, html_escape};
use crate::epub::illustrations::{
    parse_illustrations_file, IllustrationMap, ILLUSTRATION_MARKER_RE,
};
use crate::epub::navigation::{render_content_opf, render_nav_xhtml, render_toc_ncx};
use crate::epub::planning::{plan_spine, ChapterRef, SpineItem};
use crate::epub::rendering::{
    build_book_info_body, build_chapter_title_css, build_chapter_title_html, build_volume_css,
    build_volume_title_html, TitleStyle, VolumeStyle,
};
use crate::epub::templates;
use crate::postprocess::book_info::{parse_book_info_file, BookInfo};
use crate::postprocess::book_info_generator::BookInfoGenerator;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

static LEADING_DIGITS_SPACE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d+\s*").unwrap());

/// 只接受纯文件名（单个 Normal 路径分量），拒绝目录分隔符、绝对路径与 `..`。
fn safe_image_name(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || name.contains('/') || name.contains('\\') || name.contains('\0') {
        return None;
    }
    let mut components = Path::new(name).components();
    match (components.next(), components.next()) {
        (Some(std::path::Component::Normal(_)), None) => Some(name.to_string()),
        _ => None,
    }
}

fn mtime(path: &Path) -> std::time::SystemTime {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .unwrap_or(std::time::UNIX_EPOCH)
}

fn parent_abs(path: &Path) -> Option<PathBuf> {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };
    abs.parent().map(Path::to_path_buf)
}

#[derive(Debug, Clone)]
pub struct EpubBuilder {
    pub input_folders: Vec<PathBuf>,
    pub output_file: PathBuf,
    pub title: Option<String>,
    pub author: Option<String>,
    pub maker: Option<String>,
    pub volumes_file: Option<PathBuf>,
    pub title_style: TitleStyle,
    pub vol_style: VolumeStyle,
    pub cover: Option<PathBuf>,
    pub illustrations_file: Option<PathBuf>,
    pub used_images: HashMap<String, PathBuf>,
}

impl EpubBuilder {
    pub fn new(input_folders: Vec<PathBuf>, output_file: &Path) -> Self {
        Self {
            input_folders,
            output_file: output_file.to_path_buf(),
            title: None,
            author: None,
            maker: None,
            volumes_file: None,
            title_style: TitleStyle::default(),
            vol_style: VolumeStyle::default(),
            cover: None,
            illustrations_file: None,
            used_images: HashMap::new(),
        }
    }

    fn chapter_title(fname: &str) -> String {
        let mut title = LEADING_DIGITS_SPACE_RE.replace(fname, "").to_string();
        if title.to_lowercase().ends_with(".txt") {
            title.truncate(title.len() - 4);
        }
        title.trim().to_string()
    }

    fn collect_chapters(&self) -> Vec<ChapterRef> {
        let collected = collect_text_overlay(&self.input_folders, true, None);
        let mut map: HashMap<String, (String, PathBuf)> = collected.into_iter().collect();
        let mut keys: Vec<String> = map.keys().cloned().collect();
        keys.sort_by_key(|key| {
            if !key.is_empty() && key.chars().all(|c| c.is_ascii_digit()) {
                (0u8, key.parse::<u64>().unwrap_or(0), String::new())
            } else {
                (1u8, 0, key.clone())
            }
        });
        keys.into_iter()
            .map(|key| {
                let (fname, path) = map.remove(&key).unwrap();
                ChapterRef {
                    key,
                    display_title: Self::chapter_title(&fname),
                    path,
                }
            })
            .collect()
    }

    fn resolve_chapter_title(&self, path: &Path, fname_title: &str) -> Option<(String, bool)> {
        let content = match std::fs::read_to_string(path) {
            Ok(content) => content,
            Err(error) => {
                crate::logging::info(&format!(
                    "读取章节失败（{}）：{error}",
                    path.display()
                ));
                return None;
            }
        };
        let first = content
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .map(str::to_string);
        if let Some(first) = &first {
            if parse_chapter_marker(first).is_some() {
                return Some((first.clone(), true));
            }
            if fname_title.ends_with('…') {
                let base = fname_title
                    .strip_suffix('…')
                    .unwrap_or(fname_title)
                    .trim_end();
                if first.starts_with(base) {
                    return Some((first.clone(), true));
                }
            }
        }
        Some((fname_title.to_string(), false))
    }

    fn find_illustration_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        for d in self.input_folders.iter().rev() {
            let mut bases = vec![d.clone()];
            if let Some(parent) = parent_abs(d) {
                bases.push(parent);
            }
            for base in bases {
                for sub in ["插图库", "illustrations"] {
                    let candidate = base.join(sub);
                    if candidate.is_dir() && seen.insert(candidate.clone()) {
                        dirs.push(candidate);
                    }
                }
            }
        }
        dirs
    }

    fn find_image(&self, img_name: &str) -> Option<PathBuf> {
        let name = safe_image_name(img_name)?;
        for dir in self.find_illustration_dirs() {
            let candidate = dir.join(&name);
            if !candidate.is_file() {
                continue;
            }
            // 双保险：规范化后必须仍位于插图目录内，拒绝 ../ 与绝对路径。
            if let (Ok(root), Ok(real)) = (dir.canonicalize(), candidate.canonicalize()) {
                if real.starts_with(&root) {
                    return Some(real);
                }
            }
        }
        None
    }

    fn image_html(&mut self, img_name: &str, desc: Option<&[String]>) -> Option<String> {
        let img_name = safe_image_name(img_name)?;
        let path = self.find_image(&img_name)?;
        let src = html_escape(&format!("img/{img_name}"));
        // 只保存路径，打包时再读文件，避免把整本插图同时留在内存里。
        self.used_images.insert(img_name.clone(), path);
        let mut html = format!("<div class=\"illustration\"><img src=\"{src}\" alt=\"插图\"/>");
        if let Some(desc) = desc {
            if !desc.is_empty() {
                let desc_text = desc
                    .iter()
                    .map(|line| html_escape(line))
                    .collect::<Vec<_>>()
                    .join("<br/>");
                html.push_str(&format!(
                    "<div class=\"illustration-desc\">{desc_text}</div>"
                ));
            }
        }
        html.push_str("</div>");
        Some(html)
    }

    fn render_inline_illustrations(&mut self, text: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut text_buf = String::new();
        let mut pos = 0usize;
        let matches: Vec<(usize, usize, String, String)> = ILLUSTRATION_MARKER_RE
            .captures_iter(text)
            .map(|caps| {
                let m = caps.get(0).unwrap();
                (
                    m.start(),
                    m.end(),
                    caps.get(1).unwrap().as_str().trim().to_string(),
                    m.as_str().to_string(),
                )
            })
            .collect();
        for (start, end, img, whole) in matches {
            let before = &text[pos..start];
            if !before.trim().is_empty() {
                text_buf.push_str(before);
            }
            match self.image_html(&img, None) {
                None => text_buf.push_str(&whole),
                Some(html) => {
                    if !text_buf.is_empty() {
                        out.push(format!("<p>{}</p>", html_escape(text_buf.trim())));
                        text_buf.clear();
                    }
                    out.push(html);
                }
            }
            pos = end;
        }
        let rest = &text[pos..];
        if !rest.trim().is_empty() {
            text_buf.push_str(rest);
        }
        if !text_buf.is_empty() {
            out.push(format!("<p>{}</p>", html_escape(text_buf.trim())));
        }
        out
    }

    fn find_illustrations_info(&self) -> Option<PathBuf> {
        for d in self.input_folders.iter().rev() {
            for name in ["插图信息.txt", "插图信息.json", "illustrations.json"] {
                let p = d.join(name);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        None
    }

    fn find_cover(&self) -> Option<PathBuf> {
        if let Some(cover) = &self.cover {
            if cover.is_file() {
                return Some(cover.clone());
            }
            return None;
        }
        let exts = ["jpg", "jpeg", "png", "gif", "webp"];
        let mut candidates: Vec<PathBuf> = Vec::new();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        for d in self.input_folders.iter().rev() {
            let mut bases = vec![d.clone()];
            if let Some(parent) = parent_abs(d) {
                bases.push(parent);
            }
            for base in bases {
                if base.is_dir() && seen.insert(base.clone()) {
                    candidates.push(base);
                }
            }
        }
        for d in candidates {
            let mut names: Vec<String> = std::fs::read_dir(&d)
                .map(|it| {
                    it.filter_map(|e| e.ok())
                        .filter_map(|e| e.file_name().into_string().ok())
                        .collect()
                })
                .unwrap_or_default();
            names.sort();
            for fname in names {
                let lower = fname.to_lowercase();
                if let Some((stem, ext)) = lower.rsplit_once('.') {
                    if exts.contains(&ext) && (stem == "cover" || stem == "封面") {
                        return Some(d.join(&fname));
                    }
                }
            }
        }
        None
    }

    fn find_book_info(&self) -> (BookInfo, bool) {
        let mut candidates: Vec<PathBuf> = Vec::new();
        for d in self.input_folders.iter().rev() {
            let path = d.join("000 书籍信息.txt");
            if path.is_file() && !candidates.contains(&path) {
                candidates.push(path);
            }
        }
        if !candidates.is_empty() {
            let path = candidates.into_iter().max_by_key(|p| mtime(p)).unwrap();
            if let Ok(info) = parse_book_info_file(&path) {
                return (info, true);
            }
        }
        let generator = BookInfoGenerator::new(&self.input_folders[0]);
        if let Some(info) = generator.find_pixiv_info() {
            return (
                BookInfo {
                    title: if info.title.is_empty() {
                        "未填".into()
                    } else {
                        info.title
                    },
                    author: if info.author.is_empty() {
                        "未填".into()
                    } else {
                        info.author
                    },
                    platform: if info.platform.is_empty() {
                        "Pixiv".into()
                    } else {
                        info.platform
                    },
                    status: String::new(),
                    word_count: crate::postprocess::book_info::format_word_count(
                        info.word_count as f64,
                    ),
                    vol_count: String::new(),
                    maker: String::new(),
                    description: if info.description.is_empty() {
                        "未填".into()
                    } else {
                        info.description
                    },
                },
                true,
            );
        }
        (
            BookInfo {
                title: "未填".into(),
                author: "未填".into(),
                platform: String::new(),
                status: String::new(),
                word_count: String::new(),
                vol_count: String::new(),
                maker: String::new(),
                description: "未填".into(),
            },
            false,
        )
    }

    fn chapter_body(
        &mut self,
        path: &Path,
        display_title: &str,
        mut skip_first: bool,
        chapter_key: Option<&str>,
        illu_map: &IllustrationMap,
    ) -> Option<String> {
        let content = match std::fs::read_to_string(path) {
            Ok(content) => content,
            Err(error) => {
                crate::logging::info(&format!(
                    "读取章节失败（{}）：{error}",
                    path.display()
                ));
                return None;
            }
        };
        let mut paras: Vec<String> = Vec::new();
        for line in content.lines() {
            let stripped = line.trim();
            if stripped.is_empty() {
                continue;
            }
            if skip_first {
                skip_first = false;
                continue;
            }
            if paras.is_empty() && stripped == display_title {
                continue;
            }
            if ILLUSTRATION_MARKER_RE.is_match(stripped) {
                paras.extend(self.render_inline_illustrations(stripped));
            } else {
                paras.push(format!("<p>{}</p>", html_escape(stripped)));
            }
        }
        if let Some(key) = chapter_key {
            if let Some(entries) = illu_map.get(key) {
                for entry in entries {
                    let desc = if entry.desc.is_empty() {
                        None
                    } else {
                        Some(entry.desc.as_slice())
                    };
                    if let Some(html) = self.image_html(&entry.img, desc) {
                        paras.push(html);
                    }
                }
            }
        }
        Some(paras.join("\n"))
    }

    fn load_volumes(&self) -> Option<Vec<Volume>> {
        match &self.volumes_file {
            None => Some(Vec::new()),
            Some(path) => load_volumes_file(Some(path), None, None, None),
        }
    }

    pub fn build(&mut self) -> Option<PathBuf> {
        let chapters = self.collect_chapters();
        if chapters.is_empty() {
            return None;
        }
        let volumes = self.load_volumes()?;
        let (mut spine_items, _vol_chapter_map) = plan_spine(&chapters, &volumes, None, None);
        if spine_items.is_empty() {
            return None;
        }
        crate::logging::info(&format!(
            "EPUB 打包开始: {} 章 -> {}",
            chapters.len(),
            self.output_file.display()
        ));

        let _ = BookInfoGenerator::from_dirs(&self.input_folders).update_word_count_for_merge(
            None,
            false,
            Some(&volumes),
            None,
        );

        let (info, info_found) = self.find_book_info();
        let title = self
            .title
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| info.title.clone());
        let author = self
            .author
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| info.author.clone());
        let uid = format!("urn:uuid:{}", uuid::Uuid::new_v4());

        if info_found {
            spine_items.insert(
                0,
                SpineItem {
                    kind: "info".into(),
                    fname: "book_info.xhtml".into(),
                    id: "book_info".into(),
                    title: "书籍信息".into(),
                    ..Default::default()
                },
            );
        }
        let cover_file = self.find_cover();
        if self.cover.is_some() && cover_file.is_none() {
            return None;
        }
        let mut cover_img_name: Option<String> = None;
        if let Some(cover) = &cover_file {
            let ext = cover
                .extension()
                .and_then(|s| s.to_str())
                .map(|s| format!(".{}", s.to_lowercase()))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| ".jpg".into());
            let name = format!("cover{ext}");
            cover_img_name = Some(name.clone());
            spine_items.insert(
                0,
                SpineItem {
                    kind: "cover".into(),
                    fname: "cover.xhtml".into(),
                    id: "cover".into(),
                    title: "封面".into(),
                    img: Some(name),
                    ..Default::default()
                },
            );
        }

        let illu_file = self
            .illustrations_file
            .clone()
            .or_else(|| self.find_illustrations_info());
        let illu_map: IllustrationMap = if let Some(file) = &illu_file {
            if !file.is_file() {
                return None;
            }
            match parse_illustrations_file(file, None, None) {
                Ok(map) => map,
                Err(error) => {
                    crate::logging::info(&format!(
                        "解析插图信息失败（{}）：{error}",
                        file.display()
                    ));
                    return None;
                }
            }
        } else {
            IllustrationMap::new()
        };
        self.used_images.clear();

        if let Some(out_dir) = self.output_file.parent() {
            let _ = std::fs::create_dir_all(out_dir);
        }
        let out_file = std::fs::File::create(&self.output_file).ok()?;
        let mut zip = ZipWriter::new(out_file);
        let stored = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        zip.start_file("mimetype", stored).ok()?;
        zip.write_all(b"application/epub+zip").ok()?;
        let deflated = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        zip.start_file("META-INF/container.xml", deflated).ok()?;
        zip.write_all(templates::CONTAINER_XML.as_bytes()).ok()?;
        let css = templates::CSS
            .replace(
                "{chapter_title_css}",
                &build_chapter_title_css(&self.title_style, None),
            )
            .replace(
                "{volume_title_css}",
                &build_volume_css(&self.vol_style, None),
            );
        zip.start_file("OEBPS/style.css", deflated).ok()?;
        zip.write_all(css.as_bytes()).ok()?;

        for index in 0..spine_items.len() {
            let kind = spine_items[index].kind.clone();
            match kind.as_str() {
                "cover" => {
                    let cover = cover_file.as_ref()?;
                    let data = std::fs::read(cover).ok()?;
                    zip.start_file(format!("OEBPS/{}", cover_img_name.as_ref()?), deflated)
                        .ok()?;
                    zip.write_all(&data).ok()?;
                    let page = fill_template(
                        templates::COVER_TEMPLATE,
                        &[(
                            "{img}",
                            &html_escape(spine_items[index].img.as_deref().unwrap_or("")),
                        )],
                    );
                    zip.start_file(format!("OEBPS/{}", spine_items[index].fname), deflated)
                        .ok()?;
                    zip.write_all(page.as_bytes()).ok()?;
                }
                "info" => {
                    let body = build_book_info_body(&info, &title, &author, self.maker.as_deref());
                    let page = fill_template(
                        templates::BOOK_INFO_TEMPLATE,
                        &[
                            ("{title}", &html_escape(&spine_items[index].title)),
                            ("{body}", &body),
                        ],
                    );
                    zip.start_file(format!("OEBPS/{}", spine_items[index].fname), deflated)
                        .ok()?;
                    zip.write_all(page.as_bytes()).ok()?;
                }
                "vol" => {
                    let content =
                        build_volume_title_html(&spine_items[index].title, &self.vol_style);
                    let page = fill_template(
                        templates::VOLUME_TEMPLATE,
                        &[
                            ("{name}", &html_escape(&spine_items[index].title)),
                            ("{content}", &content),
                        ],
                    );
                    zip.start_file(format!("OEBPS/{}", spine_items[index].fname), deflated)
                        .ok()?;
                    zip.write_all(page.as_bytes()).ok()?;
                }
                _ => {
                    let path = spine_items[index].path.clone()?;
                    let title0 = spine_items[index].title.clone();
                    let (resolved_title, skip_first) =
                        self.resolve_chapter_title(&path, &title0)?;
                    let key = spine_items[index].key.clone();
                    let body = self.chapter_body(
                        &path,
                        &resolved_title,
                        skip_first,
                        key.as_deref(),
                        &illu_map,
                    )?;
                    let title_html = build_chapter_title_html(&resolved_title, &self.title_style);
                    let page = fill_template(
                        templates::CHAPTER_TEMPLATE,
                        &[
                            ("{title}", &html_escape(&resolved_title)),
                            ("{title_html}", &title_html),
                            ("{body}", &body),
                        ],
                    );
                    zip.start_file(format!("OEBPS/{}", spine_items[index].fname), deflated)
                        .ok()?;
                    zip.write_all(page.as_bytes()).ok()?;
                    spine_items[index].title = resolved_title;
                }
            }
        }

        let mut used_names: Vec<String> = self.used_images.keys().cloned().collect();
        used_names.sort();
        for name in &used_names {
            let path = self.used_images.get(name)?;
            let bytes = std::fs::read(path).ok()?;
            zip.start_file(format!("OEBPS/img/{name}"), deflated).ok()?;
            zip.write_all(&bytes).ok()?;
        }
        let opf = render_content_opf(
            &title,
            &author,
            &info,
            &uid,
            &spine_items,
            cover_img_name.as_deref(),
            &used_names,
            None,
        );
        zip.start_file("OEBPS/content.opf", deflated).ok()?;
        zip.write_all(opf.as_bytes()).ok()?;
        let ncx = render_toc_ncx(&title, &uid, &spine_items);
        zip.start_file("OEBPS/toc.ncx", deflated).ok()?;
        zip.write_all(ncx.as_bytes()).ok()?;
        let nav = render_nav_xhtml(&spine_items);
        zip.start_file("OEBPS/nav.xhtml", deflated).ok()?;
        zip.write_all(nav.as_bytes()).ok()?;
        zip.finish().ok()?;
        crate::logging::info(&format!("EPUB 生成完成: {}", self.output_file.display()));
        Some(self.output_file.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_names_cannot_escape_illustration_dir() {
        assert!(safe_image_name("ch001_a.jpg").is_some());
        assert!(safe_image_name("插图 1.png").is_some());
        assert!(safe_image_name("../../shared_prefs/settings.xml").is_none());
        assert!(safe_image_name("/data/user/0/x/shared_prefs/settings.xml").is_none());
        assert!(safe_image_name("a/b.jpg").is_none());
        assert!(safe_image_name("..").is_none());
        assert!(safe_image_name("").is_none());
    }

    #[test]
    fn template_values_are_not_expanded_twice() {
        let rendered = crate::epub::fill_template(
            "<title>{title}</title><body>{body}</body>",
            &[("{title}", "第一章 {body}"), ("{body}", "<p>正文</p>")],
        );
        assert_eq!(
            rendered,
            "<title>第一章 {body}</title><body><p>正文</p></body>"
        );
    }

    #[test]
    fn illustration_traversal_is_not_embedded() {
        let dir = std::env::temp_dir().join(format!(
            "pixiv-core-builder-traversal-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let std_dir = dir.join("standardized");
        let illu_dir = dir.join("illustrations");
        std::fs::create_dir_all(&std_dir).unwrap();
        std::fs::create_dir_all(&illu_dir).unwrap();
        std::fs::write(dir.join("secret.txt"), b"SECRET-COOKIE-CONTENT").unwrap();
        std::fs::write(illu_dir.join("ok.png"), b"PNGDATA").unwrap();
        std::fs::write(
            std_dir.join("001 第一章.txt"),
            "第一章\n【插图: ../secret.txt】\n【插图: ok.png】\n",
        )
        .unwrap();
        let out = dir.join("out.epub");
        let mut builder = EpubBuilder::new(vec![std_dir], &out);
        builder.title = Some("测试".into());
        builder.author = Some("作者".into());
        assert!(builder.build().is_some());
        let file = std::fs::File::open(&out).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let mut names = Vec::new();
        let mut contents = Vec::new();
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i).unwrap();
            names.push(entry.name().to_string());
            let mut buf = Vec::new();
            std::io::Read::read_to_end(&mut entry, &mut buf).unwrap();
            contents.extend_from_slice(&buf);
        }
        let text = String::from_utf8_lossy(&contents);
        assert!(!text.contains("SECRET-COOKIE-CONTENT"));
        assert!(names.iter().any(|n| n == "OEBPS/img/ok.png"), "{names:?}");
        assert!(text.contains("PNGDATA"));
    }

    #[test]
    fn build_minimal_epub() {
        let dir = std::env::temp_dir().join(format!("pixiv-core-builder-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("001 第一章 开始.txt"), "第一章 开始\n\n第一段\n").unwrap();
        std::fs::write(dir.join("002 第二章 继续.txt"), "第二章 继续\n\n第二段\n").unwrap();
        let out = dir.join("out.epub");
        let mut builder = EpubBuilder::new(vec![dir.clone()], &out);
        builder.title = Some("测试书".into());
        builder.author = Some("作者".into());
        let got = builder.build();
        assert!(got.is_some());
        assert!(out.is_file());
        let bytes = std::fs::read(&out).unwrap();
        assert!(bytes.starts_with(b"PK"));
        // 第一个 entry 必须是不压缩的 mimetype
        assert_eq!(&bytes[30..38], b"mimetype");
    }
}
