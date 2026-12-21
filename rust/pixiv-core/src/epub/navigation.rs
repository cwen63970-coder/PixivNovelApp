//! EPUB manifest、OPF 与两套目录导航的纯生成逻辑。
//! 对拍 `pixiv_novel_toolkit/epub/navigation.py`。

use crate::epub::{fill_template, html_escape};
use crate::epub::planning::SpineItem;
use crate::epub::templates::{NAV_TEMPLATE, NCX_TEMPLATE};
use crate::postprocess::book_info::BookInfo;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn image_mimetype(path: &str) -> &'static str {
    let lower = path.to_lowercase();
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        "image/jpeg"
    } else if lower.ends_with(".png") {
        "image/png"
    } else if lower.ends_with(".gif") {
        "image/gif"
    } else if lower.ends_with(".webp") {
        "image/webp"
    } else {
        "image/jpeg"
    }
}

pub fn render_content_opf(
    title: &str,
    author: &str,
    info: &BookInfo,
    uid: &str,
    spine_items: &[SpineItem],
    cover_img_name: Option<&str>,
    used_images: &[String],
    modified: Option<&str>,
) -> String {
    let mut manifest_items: Vec<String> = vec![
        "<item id=\"nav\" href=\"nav.xhtml\" media-type=\"application/xhtml+xml\" properties=\"nav\"/>".to_string(),
        "<item id=\"ncx\" href=\"toc.ncx\" media-type=\"application/x-dtbncx+xml\"/>".to_string(),
        "<item id=\"css\" href=\"style.css\" media-type=\"text/css\"/>".to_string(),
    ];
    if let Some(cover) = cover_img_name {
        manifest_items.push(format!(
            "<item id=\"cover-img\" href=\"{cover}\" media-type=\"{}\" properties=\"cover-image\"/>",
            image_mimetype(cover)
        ));
    }
    let mut images: Vec<&String> = used_images.iter().collect();
    images.sort();
    for image_name in images {
        manifest_items.push(format!(
            "<item id=\"img-{}\" href=\"img/{}\" media-type=\"{}\"/>",
            manifest_items.len(),
            image_name,
            image_mimetype(image_name)
        ));
    }
    let mut itemrefs: Vec<String> = Vec::new();
    for item in spine_items {
        manifest_items.push(format!(
            "<item id=\"{}\" href=\"{}\" media-type=\"application/xhtml+xml\"/>",
            item.id, item.fname
        ));
        itemrefs.push(format!("<itemref idref=\"{}\"/>", item.id));
    }
    let modified = modified
        .map(str::to_string)
        .unwrap_or_else(current_utc_timestamp);
    let mut metadata = vec![
        format!("<dc:title>{}</dc:title>", html_escape(title)),
        format!("<dc:creator>{}</dc:creator>", html_escape(author)),
        "<dc:language>zh-CN</dc:language>".to_string(),
        format!("<meta property=\"dcterms:modified\">{modified}</meta>"),
    ];
    if cover_img_name.is_some() {
        metadata.push("<meta name=\"cover\" content=\"cover-img\"/>".to_string());
    }
    if !info.description.is_empty() && info.description != "未填" {
        metadata.push(format!(
            "<dc:description>{}</dc:description>",
            html_escape(&info.description)
        ));
    }
    if !info.status.is_empty() {
        metadata.push(format!(
            "<meta name=\"pixiv:status\" content=\"{}\"/>",
            html_escape(&info.status)
        ));
    }
    if !info.word_count.is_empty() {
        metadata.push(format!(
            "<meta name=\"pixiv:word_count\" content=\"{}\"/>",
            html_escape(&info.word_count)
        ));
    }
    let guide = if cover_img_name.is_some() {
        "\n  <guide>\n    <reference type=\"cover\" title=\"封面\" href=\"cover.xhtml\"/>\n  </guide>"
    } else {
        ""
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<package xmlns=\"http://www.idpf.org/2007/opf\" version=\"3.0\" unique-identifier=\"bookid\" xml:lang=\"zh-CN\">\n  <metadata xmlns:dc=\"http://purl.org/dc/elements/1.1/\">\n    <dc:identifier id=\"bookid\">{uid}</dc:identifier>\n{}\n  </metadata>\n  <manifest>\n{}\n  </manifest>\n  <spine toc=\"ncx\">\n{}\n  </spine>{guide}\n</package>",
        metadata.join("\n"),
        manifest_items.join("\n"),
        itemrefs.join("\n")
    )
}

pub fn render_toc_ncx(title: &str, uid: &str, spine_items: &[SpineItem]) -> String {
    let mut points: Vec<String> = Vec::new();
    let mut order = 0usize;
    let mut open_point = |filename: &str, text: &str| {
        order += 1;
        format!(
            "<navPoint id=\"np_{order}\" playOrder=\"{order}\"><navLabel><text>{}</text></navLabel><content src=\"{}\"/>",
            html_escape(text),
            filename
        )
    };
    let mut index = 0usize;
    while index < spine_items.len() {
        let item = &spine_items[index];
        if item.kind == "vol" {
            let volume_index = item.vol.unwrap_or(0);
            index += 1;
            let mut children: Vec<&SpineItem> = Vec::new();
            while index < spine_items.len()
                && spine_items[index].kind == "chap"
                && spine_items[index].vol == Some(volume_index)
            {
                children.push(&spine_items[index]);
                index += 1;
            }
            let parent = open_point(&item.fname, &item.title);
            let inner: String = children
                .iter()
                .map(|child| format!("{}</navPoint>", open_point(&child.fname, &child.title)))
                .collect();
            points.push(format!("{parent}{inner}</navPoint>"));
        } else {
            points.push(format!(
                "{}</navPoint>",
                open_point(&item.fname, &item.title)
            ));
            index += 1;
        }
    }
    fill_template(
        NCX_TEMPLATE,
        &[
            ("{uid}", uid),
            ("{title}", &html_escape(title)),
            ("{points}", &points.join("\n")),
        ],
    )
}

pub fn render_nav_xhtml(spine_items: &[SpineItem]) -> String {
    let mut navigation_items: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < spine_items.len() {
        let item = &spine_items[index];
        if item.kind == "vol" {
            let volume_index = item.vol.unwrap_or(0);
            index += 1;
            let mut children: Vec<&SpineItem> = Vec::new();
            while index < spine_items.len()
                && spine_items[index].kind == "chap"
                && spine_items[index].vol == Some(volume_index)
            {
                children.push(&spine_items[index]);
                index += 1;
            }
            let inner = children
                .iter()
                .map(|child| {
                    format!(
                        "<li><a href=\"{}\">{}</a></li>",
                        child.fname,
                        html_escape(&child.title)
                    )
                })
                .collect::<Vec<_>>()
                .join("\n");
            navigation_items.push(format!(
                "<li><a href=\"{}\">{}</a>\n<ol>\n{inner}\n</ol>\n</li>",
                item.fname,
                html_escape(&item.title)
            ));
        } else {
            navigation_items.push(format!(
                "<li><a href=\"{}\">{}</a></li>",
                item.fname,
                html_escape(&item.title)
            ));
            index += 1;
        }
    }
    fill_template(
        NAV_TEMPLATE,
        &[("{items}", &navigation_items.join("\n"))],
    )
}

fn current_utc_timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };
    format!(
        "{year:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}
