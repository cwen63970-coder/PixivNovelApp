//! EPUB 标题 HTML 与 CSS 的纯渲染逻辑。
//! 对拍 `pixiv_novel_toolkit/epub/rendering.py`。

use crate::epub::html_escape;
use crate::postprocess::book_info::BookInfo;
use regex::Regex;
use std::sync::LazyLock;

pub const COLOR_PATTERN: &str = r"[#0-9a-zA-Z(),.%\s-]+";
pub const SIZE_PATTERN: &str = r"[0-9]+(\.[0-9]+)?\s*(em|px|pt|%|rem)";

static FANWAI_COLON_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^番外[：:]\s*(.+)$").unwrap());
static FANWAI_SPACE_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^番外\s+(.+)$").unwrap());
static CHAPTER_TITLE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^((?:第)?[0-9一二三四五六七八九十百千万零两点.]+[章话回节])\s+(.+)$").unwrap()
});
static VOLUME_TITLE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(第[一二三四五六七八九十百千万零两0-9.]+[卷部篇集]|番外(?:篇)?)\s*(.*)$").unwrap()
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleStyle {
    pub align: String,
    pub color: String,
    pub size: String,
    pub underline: bool,
    pub split: bool,
    pub num_color: String,
    pub num_size: String,
}

impl Default for TitleStyle {
    fn default() -> Self {
        Self {
            align: "center".to_string(),
            color: String::new(),
            size: "1.5em".to_string(),
            underline: false,
            split: false,
            num_color: String::new(),
            num_size: "1em".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VolumeStyle {
    pub vol_split: bool,
    pub vol_num_color: String,
    pub vol_num_size: String,
    pub vol_color: String,
    pub vol_size: String,
    pub vol_gap: String,
}

impl Default for VolumeStyle {
    fn default() -> Self {
        Self {
            vol_split: true,
            vol_num_color: "#555555".to_string(),
            vol_num_size: "1.2em".to_string(),
            vol_color: "#8B0000".to_string(),
            vol_size: "2.5em".to_string(),
            vol_gap: "0.6em".to_string(),
        }
    }
}

fn is_valid_css(pattern: &str, value: &str) -> bool {
    let Ok(re) = Regex::new(&format!("^(?:{pattern})$")) else {
        return false;
    };
    re.is_match(value)
}

/// 限制 CSS 值的字符集合，非法时返回 `None`。
pub fn validate_css_value(
    value: &str,
    pattern: &str,
    what: &str,
    warning: Option<&dyn Fn(&str)>,
) -> Option<String> {
    if !value.is_empty() && !is_valid_css(pattern, value.trim()) {
        if let Some(warning) = warning {
            warning(&format!(
                "章标题{what} {value:?} 不是合法的 CSS 值，已忽略该项设置"
            ));
        }
        return None;
    }
    if value.is_empty() {
        Some(String::new())
    } else {
        Some(value.trim().to_string())
    }
}

/// 把章节标题拆成章节号和章节名；无法识别时保留完整标题。
pub fn split_chapter_title(display_title: &str) -> (Option<String>, String) {
    if let Some(caps) = FANWAI_COLON_RE.captures(display_title) {
        return (Some("番外".to_string()), caps[1].trim().to_string());
    }
    if let Some(caps) = FANWAI_SPACE_RE.captures(display_title) {
        return (Some("番外".to_string()), caps[1].trim().to_string());
    }
    if let Some(caps) = CHAPTER_TITLE_RE.captures(display_title) {
        return (Some(caps[1].to_string()), caps[2].trim().to_string());
    }
    (None, display_title.to_string())
}

/// 根据 chapter 样式生成标题元素内部 HTML。
pub fn build_chapter_title_html(display_title: &str, style: &TitleStyle) -> String {
    if style.split {
        let (number, name) = split_chapter_title(display_title);
        if let Some(number) = number {
            return format!(
                "<div class=\"chapter-num\">{}</div><div class=\"chapter-name\">{}</div>",
                html_escape(&number),
                html_escape(&name)
            );
        }
    }
    html_escape(display_title)
}

/// 把卷标题拆成卷号和卷名；无法识别时保留完整标题。
pub fn split_volume_title(name: &str) -> (Option<String>, String) {
    if let Some(caps) = VOLUME_TITLE_RE.captures(name) {
        if !caps[2].trim().is_empty() {
            return (Some(caps[1].trim().to_string()), caps[2].trim().to_string());
        }
    }
    (None, name.to_string())
}

/// 根据 volume 样式生成卷标题 HTML。
pub fn build_volume_title_html(name: &str, style: &VolumeStyle) -> String {
    if style.vol_split {
        let (number, volume_name) = split_volume_title(name);
        if let Some(number) = number {
            return format!(
                "<div class=\"volume-num\">{}</div><div class=\"volume-name\">{}</div>",
                html_escape(&number),
                html_escape(&volume_name)
            );
        }
    }
    format!("<div class=\"volume-name\">{}</div>", html_escape(name))
}

/// 把书籍信息字段渲染成信息页正文 HTML。
pub fn build_book_info_body(
    info: &BookInfo,
    title: &str,
    author: &str,
    maker: Option<&str>,
) -> String {
    let mut paragraphs: Vec<String> = vec![
        format!("<p class=\"book-info-name\">{}</p>", html_escape(title)),
        format!(
            "<p>{}</p>",
            html_escape(&format!(
                "作者：{}",
                if author.is_empty() { "未填" } else { author }
            ))
        ),
    ];
    if !info.platform.is_empty() {
        paragraphs.push(format!(
            "<p>{}</p>",
            html_escape(&format!("连载平台：{}", info.platform))
        ));
    }
    if !info.status.is_empty() {
        paragraphs.push(format!(
            "<p>{}</p>",
            html_escape(&format!("连载状态：{}", info.status))
        ));
    }
    if !info.vol_count.is_empty() {
        paragraphs.push(format!(
            "<p>{}</p>",
            html_escape(&format!("卷/篇数：{}", info.vol_count))
        ));
    }
    if !info.word_count.is_empty() {
        paragraphs.push(format!(
            "<p>{}</p>",
            html_escape(&format!("字数：{}", info.word_count))
        ));
    }
    let effective_maker = match maker {
        Some(m) if !m.is_empty() => Some(m),
        _ => {
            if info.maker.is_empty() {
                None
            } else {
                Some(info.maker.as_str())
            }
        }
    };
    if let Some(effective_maker) = effective_maker {
        paragraphs.push(format!(
            "<p>{}</p>",
            html_escape(&format!("EPUB制作：{effective_maker}"))
        ));
    }
    let description = info.description.trim();
    if !description.is_empty() && description != "未填" {
        paragraphs.push("<p>简介：</p>".to_string());
        for line in description.lines() {
            if !line.trim().is_empty() {
                paragraphs.push(format!("<p>{}</p>", html_escape(line.trim())));
            }
        }
    }
    paragraphs.join("\n")
}

/// 生成卷页标题 CSS。
pub fn build_volume_css(style: &VolumeStyle, warning: Option<&dyn Fn(&str)>) -> String {
    let volume_color = validate_css_value(&style.vol_color, COLOR_PATTERN, "卷名颜色", warning)
        .unwrap_or_else(|| "#8B0000".to_string());
    let volume_size = validate_css_value(&style.vol_size, SIZE_PATTERN, "卷名字号", warning)
        .unwrap_or_else(|| "2.5em".to_string());

    let mut rules: Vec<String> = vec![
        ".volume-title {".to_string(),
        "    display: block;".to_string(),
        "    font-weight: bold;".to_string(),
        "    text-align: center;".to_string(),
        "    text-indent: 0;".to_string(),
        "    border-bottom: none;".to_string(),
        "    margin-top: 0;".to_string(),
        "    padding-top: 35%;".to_string(),
    ];
    if style.vol_split {
        rules.push("}".to_string());
        let number_color =
            validate_css_value(&style.vol_num_color, COLOR_PATTERN, "卷号颜色", warning)
                .unwrap_or_else(|| "#555555".to_string());
        let number_size =
            validate_css_value(&style.vol_num_size, SIZE_PATTERN, "卷号字号", warning)
                .unwrap_or_else(|| "1.2em".to_string());
        let gap = validate_css_value(&style.vol_gap, SIZE_PATTERN, "卷号间距", warning)
            .unwrap_or_else(|| "0.6em".to_string());
        rules.extend([
            ".volume-title .volume-num {".to_string(),
            "    display: block;".to_string(),
            format!("    font-size: {number_size};"),
            format!("    color: {number_color};"),
            format!("    margin-bottom: {gap};"),
            "}".to_string(),
            ".volume-title .volume-name {".to_string(),
            "    display: block;".to_string(),
            format!("    font-size: {volume_size};"),
            format!("    color: {volume_color};"),
            "}".to_string(),
        ]);
    } else {
        rules.extend([
            format!("    font-size: {volume_size};"),
            format!("    color: {volume_color};"),
            "}".to_string(),
        ]);
    }
    format!("{}\n", rules.join("\n"))
}

/// 生成章标题 CSS，包括可选的章节号/章名双行规则。
pub fn build_chapter_title_css(style: &TitleStyle, warning: Option<&dyn Fn(&str)>) -> String {
    let mut align = style.align.clone();
    if align != "center" && align != "left" {
        if let Some(warning) = warning {
            warning(&format!(
                "章标题对齐方式 {align:?} 无效，仅支持 center/left，已回退 center"
            ));
        }
        align = "center".to_string();
    }
    let color = validate_css_value(&style.color, COLOR_PATTERN, "颜色", warning);
    let size = validate_css_value(&style.size, SIZE_PATTERN, "字号", warning)
        .unwrap_or_else(|| "1.5em".to_string());
    let mut rules = vec![
        format!("    text-align: {align};"),
        format!("    font-size: {size};"),
        "    font-weight: bold;".to_string(),
        "    line-height: 1.5;".to_string(),
        "    text-indent: 0;".to_string(),
    ];
    let color = color.unwrap_or_default();
    if !color.is_empty() {
        rules.push(format!("    color: {color};"));
    }
    if style.underline {
        let line_color = if color.is_empty() { "#8B0000" } else { &color };
        rules.extend([
            format!("    border-bottom: {line_color} solid 2px;"),
            "    padding-bottom: 0.5em;".to_string(),
            "    margin: 0 0 0.8em;".to_string(),
        ]);
    } else {
        rules.push("    margin: 0 0 2em 0;".to_string());
    }
    let mut css = format!("{}\n}}", rules.join("\n"));

    if style.split {
        let number_color =
            validate_css_value(&style.num_color, COLOR_PATTERN, "章节号颜色", warning)
                .unwrap_or_else(|| color.clone());
        let number_size = validate_css_value(&style.num_size, SIZE_PATTERN, "章节号字号", warning)
            .unwrap_or_else(|| "1em".to_string());
        let mut span_rules = vec![
            "h1.chapter-title .chapter-num {".to_string(),
            "    display: block;".to_string(),
            format!("    font-size: {number_size};"),
            "    line-height: 1.4;".to_string(),
            "    margin-bottom: 0.35em;".to_string(),
        ];
        if !number_color.is_empty() {
            span_rules.push(format!("    color: {number_color};"));
        }
        span_rules.extend([
            "}".to_string(),
            "h1.chapter-title .chapter-name {".to_string(),
            "    display: block;".to_string(),
            "}".to_string(),
        ]);
        css.push_str(&format!("\n{}\n", span_rules.join("\n")));
    }
    css
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_titles() {
        assert_eq!(
            split_chapter_title("第一章 开始"),
            (Some("第一章".to_string()), "开始".to_string())
        );
        assert_eq!(
            split_chapter_title("番外：小故事"),
            (Some("番外".to_string()), "小故事".to_string())
        );
        assert_eq!(
            split_chapter_title("无法识别"),
            (None, "无法识别".to_string())
        );
        assert_eq!(
            split_volume_title("第一卷 示例卷名"),
            (Some("第一卷".to_string()), "示例卷名".to_string())
        );
    }

    #[test]
    fn default_css_has_no_panic() {
        let css = build_chapter_title_css(&TitleStyle::default(), None);
        assert!(css.contains("text-align: center;"));
        let vcss = build_volume_css(&VolumeStyle::default(), None);
        assert!(vcss.contains(".volume-title .volume-num {"));
    }

    #[test]
    fn escape_matches_python_html_escape() {
        assert_eq!(html_escape("<&>\"'"), "&lt;&amp;&gt;&quot;&#x27;");
    }
}
