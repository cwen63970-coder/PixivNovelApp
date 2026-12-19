//! 章节标记解析（对拍 `pixiv_novel_toolkit/chapters/markers.py`）。

use regex::Regex;
use std::sync::LazyLock;

pub const GLUED_BLOCK_CHARS: &str =
    "年月日时分秒个十百千万亿倍元斤米人次度里的是在和与就才都很也又把被让给";
pub const GLUED_QUANTITY_STARTERS: &str = "年月日时分秒个十百千万亿倍元斤米人次度里多约近余";

static MARKER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^第([一二三四五六七八九十百千万零两0-9.]+)([章话节回])").unwrap()
});
static FANWAI_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^番外([：:\s].*)?$").unwrap());
static BARE_CHINESE_SUFFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^([一二三四五六七八九十百千万零两]+)([章话节回])").unwrap());
static BARE_SUFFIX_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d{1,4})([章话节回])").unwrap());
static BARE_HEAD_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^(\d{1,4})").unwrap());

/// Python 里的 `VOLUME_RE` 末尾用了 lookahead `(?=$|[\s：:])`，Rust regex 不支持。
/// 这里只匹配前段，后续分隔符用 `volume_tail_ok` 手工判。
static VOLUME_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:第[一二三四五六七八九十百千万零两〇0-9]+[卷篇部集]|番外[卷篇])").unwrap()
});

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChapterMarker {
    pub raw: String,
    pub num: Option<i64>,
    /// "arabic" | "chinese" | "fanwai" | "bare_chinese_sfx" | "bare_sfx" | "bare"
    pub style: Option<&'static str>,
    pub suffix: Option<String>,
    pub sep: String,
    pub title: String,
}

pub fn chapter_number_to_chinese(num: i64) -> String {
    let zh_num = ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'];
    let zh_unit = ["", "十", "百", "千", "万"];
    if num == 0 {
        return zh_num[0].to_string();
    }
    let num_str = num.to_string();
    let chars: Vec<char> = num_str.chars().collect();
    let length = chars.len();
    let mut result = String::new();
    for (index, ch) in chars.iter().enumerate() {
        let digit = ch.to_digit(10).unwrap() as usize;
        if digit != 0 {
            result.push(zh_num[digit]);
            if let Some(unit) = zh_unit.get(length - index - 1) {
                result.push_str(unit);
            }
        } else if !result.ends_with('零') {
            result.push('零');
        }
    }
    let mut result: String = result.trim_end_matches('零').to_string();
    if result.starts_with("一十") {
        result = result.chars().skip(1).collect();
    }
    result
}

fn chinese_digit(c: char) -> Option<i64> {
    match c {
        '零' => Some(0),
        '一' => Some(1),
        '二' | '两' => Some(2),
        '三' => Some(3),
        '四' => Some(4),
        '五' => Some(5),
        '六' => Some(6),
        '七' => Some(7),
        '八' => Some(8),
        '九' => Some(9),
        _ => None,
    }
}

fn chinese_unit(c: char) -> Option<i64> {
    match c {
        '十' => Some(10),
        '百' => Some(100),
        '千' => Some(1000),
        '万' => Some(10000),
        _ => None,
    }
}

pub fn chinese_chapter_number_to_int(text: &str) -> Option<i64> {
    if text.is_empty() {
        return None;
    }
    if text.chars().all(|c| chinese_digit(c).is_some()) {
        if text.chars().count() > 4 {
            return None;
        }
        let digits: String = text
            .chars()
            .map(|c| chinese_digit(c).unwrap().to_string())
            .collect();
        let value: i64 = digits.parse().ok()?;
        return if value > 0 { Some(value) } else { None };
    }

    let mut total: i64 = 0;
    let mut section: i64 = 0;
    let mut number: i64 = 0;
    for ch in text.chars() {
        if let Some(d) = chinese_digit(ch) {
            number = d;
        } else if let Some(unit) = chinese_unit(ch) {
            if number == 0 {
                number = 1;
            }
            section += number * unit;
            number = 0;
            if unit == 10000 {
                total = (total + section) * unit;
                section = 0;
            }
        } else {
            return None;
        }
    }
    total += section + number;
    if total > 0 {
        Some(total)
    } else {
        None
    }
}

fn split_separator_and_title(rest: &str) -> (String, String) {
    let Some(first) = rest.chars().next() else {
        return (String::new(), String::new());
    };
    if matches!(first, '：' | ':' | '、' | '，' | ',') {
        return (
            first.to_string(),
            rest[first.len_utf8()..].trim().to_string(),
        );
    }
    if first.is_whitespace() {
        return (" ".to_string(), rest.trim().to_string());
    }
    (String::new(), rest.trim().to_string())
}

fn is_sep_char(c: char) -> bool {
    matches!(c, '：' | ':' | '、' | '，' | ',')
}

fn volume_tail_ok(rest: &str) -> bool {
    match rest.chars().next() {
        None => true,
        Some(c) => c.is_whitespace() || matches!(c, '：' | ':'),
    }
}

pub fn parse_volume_marker(line: &str) -> Option<String> {
    parse_volume_marker_opts(line, 40)
}

pub fn parse_volume_marker_opts(line: &str, marker_max_len: usize) -> Option<String> {
    let text = line.trim();
    if text.is_empty() || text.chars().count() > marker_max_len {
        return None;
    }
    if text.chars().any(|c| "。！？!?；;".contains(c)) {
        return None;
    }
    if let Some(caps) = VOLUME_RE.captures(text) {
        let m = caps.get(0).unwrap();
        if volume_tail_ok(&text[m.end()..]) {
            return Some(text.to_string());
        }
    }
    None
}

pub fn parse_chapter_marker(line: &str) -> Option<ChapterMarker> {
    parse_chapter_marker_opts(line, 40, false)
}

pub fn parse_chapter_marker_opts(
    line: &str,
    marker_max_len: usize,
    title_len_limit: bool,
) -> Option<ChapterMarker> {
    let text = line.trim();
    let char_count = text.chars().count();
    if text.is_empty() || char_count > marker_max_len {
        return None;
    }

    if let Some(caps) = MARKER_RE.captures(text) {
        let m = caps.get(0).unwrap();
        let rest = &text[m.end()..];
        if let Some(first) = rest.chars().next() {
            if !first.is_whitespace() && !is_sep_char(first) {
                if text.contains('。') || (title_len_limit && char_count > 20) {
                    return None;
                }
            }
        }
        let number_text = caps.get(1).unwrap().as_str();
        let suffix = caps.get(2).unwrap().as_str().to_string();
        let (separator, title) = split_separator_and_title(rest);
        if number_text.chars().all(|c| c.is_ascii_digit()) {
            let num: i64 = number_text.parse().ok()?;
            return Some(ChapterMarker {
                raw: text.to_string(),
                num: Some(num),
                style: Some("arabic"),
                suffix: Some(suffix),
                sep: separator,
                title,
            });
        }
        let number = chinese_chapter_number_to_int(number_text);
        return Some(ChapterMarker {
            raw: text.to_string(),
            num: number,
            style: if number.is_some() {
                Some("chinese")
            } else {
                None
            },
            suffix: Some(suffix),
            sep: separator,
            title,
        });
    }

    if FANWAI_RE.is_match(text) {
        if text.contains('。') {
            return None;
        }
        return Some(ChapterMarker {
            raw: text.to_string(),
            num: None,
            style: Some("fanwai"),
            suffix: None,
            sep: String::new(),
            title: text.to_string(),
        });
    }

    if let Some(caps) = BARE_CHINESE_SUFFIX_RE.captures(text) {
        let m = caps.get(0).unwrap();
        let rest = &text[m.end()..];
        let glued = rest
            .chars()
            .next()
            .map(|c| !c.is_whitespace() && !is_sep_char(c))
            .unwrap_or(false);
        if text.contains('。') || (glued && title_len_limit && char_count > 20) {
            return None;
        }
        if let Some(number) = chinese_chapter_number_to_int(caps.get(1).unwrap().as_str()) {
            let (separator, title) = split_separator_and_title(rest);
            return Some(ChapterMarker {
                raw: text.to_string(),
                num: Some(number),
                style: Some("bare_chinese_sfx"),
                suffix: Some(caps.get(2).unwrap().as_str().to_string()),
                sep: separator,
                title,
            });
        }
    }

    if let Some(caps) = BARE_SUFFIX_RE.captures(text) {
        let m = caps.get(0).unwrap();
        let rest = &text[m.end()..];
        let glued = rest
            .chars()
            .next()
            .map(|c| !c.is_whitespace() && !is_sep_char(c))
            .unwrap_or(false);
        if text.contains('。') || (glued && title_len_limit && char_count > 20) {
            return None;
        }
        let (separator, title) = split_separator_and_title(rest);
        return Some(ChapterMarker {
            raw: text.to_string(),
            num: Some(caps.get(1).unwrap().as_str().parse().ok()?),
            style: Some("bare_sfx"),
            suffix: Some(caps.get(2).unwrap().as_str().to_string()),
            sep: separator,
            title,
        });
    }

    if let Some(caps) = BARE_HEAD_RE.captures(text) {
        let m = caps.get(0).unwrap();
        let rest = &text[m.end()..];
        if !rest.is_empty() {
            let first = rest.chars().next().unwrap();
            if is_sep_char(first) {
                let title = rest[first.len_utf8()..].trim().to_string();
                if !text.contains('。') {
                    return Some(ChapterMarker {
                        raw: text.to_string(),
                        num: Some(caps.get(1).unwrap().as_str().parse().ok()?),
                        style: Some("bare"),
                        suffix: None,
                        sep: first.to_string(),
                        title,
                    });
                }
            } else if first.is_whitespace() {
                let title = rest.trim().to_string();
                if !text.contains('。') {
                    return Some(ChapterMarker {
                        raw: text.to_string(),
                        num: Some(caps.get(1).unwrap().as_str().parse().ok()?),
                        style: Some("bare"),
                        suffix: None,
                        sep: " ".to_string(),
                        title,
                    });
                }
            } else if !text.contains('。')
                && !GLUED_BLOCK_CHARS.contains(first)
                && !(title_len_limit && char_count > 20)
            {
                return Some(ChapterMarker {
                    raw: text.to_string(),
                    num: Some(caps.get(1).unwrap().as_str().parse().ok()?),
                    style: Some("bare"),
                    suffix: None,
                    sep: String::new(),
                    title: rest.trim().to_string(),
                });
            }
        }
    }
    None
}

pub fn unify_chapter_marker(marker: &ChapterMarker, num_style: &str) -> ChapterMarker {
    let suffix = marker
        .suffix
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "章".to_string());
    let num = marker.num.unwrap_or(0);
    let (number_text, style) = if num_style == "arabic" {
        (num.to_string(), "arabic")
    } else {
        (chapter_number_to_chinese(num), "chinese")
    };
    let title = marker.title.trim().to_string();
    let raw = if title.is_empty() {
        format!("第{}{}", number_text, suffix)
    } else {
        format!("第{}{} {}", number_text, suffix, title)
    };
    ChapterMarker {
        raw,
        num: marker.num,
        style: Some(style),
        suffix: Some(suffix),
        sep: if title.is_empty() {
            String::new()
        } else {
            " ".to_string()
        },
        title,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chinese_number_to_text() {
        let cases = [
            (0, "零"),
            (1, "一"),
            (9, "九"),
            (10, "十"),
            (11, "十一"),
            (20, "二十"),
            (21, "二十一"),
            (43, "四十三"),
            (100, "一百"),
            (101, "一百零一"),
            (111, "一百一十一"),
            (999, "九百九十九"),
            (1000, "一千"),
            (1001, "一千零一"),
            (10000, "一万"),
            (10010, "一万零一十"),
        ];
        for (n, want) in cases {
            assert_eq!(chapter_number_to_chinese(n), want, "n={n}");
        }
    }

    #[test]
    fn chinese_number_to_int() {
        assert_eq!(chinese_chapter_number_to_int("一四四"), Some(144));
        assert_eq!(chinese_chapter_number_to_int("一百四十四"), Some(144));
        assert_eq!(chinese_chapter_number_to_int("十"), Some(10));
        assert_eq!(chinese_chapter_number_to_int("二十"), Some(20));
        assert_eq!(chinese_chapter_number_to_int("一百零五"), Some(105));
        assert_eq!(chinese_chapter_number_to_int("三"), Some(3));
        assert_eq!(chinese_chapter_number_to_int("零"), None);
        assert_eq!(chinese_chapter_number_to_int("一四四四四"), None);
        assert_eq!(chinese_chapter_number_to_int("abc"), None);
        assert_eq!(chinese_chapter_number_to_int(""), None);
    }

    fn m(line: &str) -> ChapterMarker {
        parse_chapter_marker(line).unwrap()
    }

    #[test]
    fn chapter_marker_forms() {
        let c = m("第一章 开始");
        assert_eq!(
            (
                c.num,
                c.style,
                c.suffix.as_deref(),
                c.sep.as_str(),
                c.title.as_str()
            ),
            (Some(1), Some("chinese"), Some("章"), " ", "开始")
        );

        let c = m("第1章 开始");
        assert_eq!((c.num, c.style), (Some(1), Some("arabic")));

        let c = m("第十二章：标题");
        assert_eq!(
            (c.num, c.sep.as_str(), c.title.as_str()),
            (Some(12), "：", "标题")
        );

        let c = m("第12章");
        assert_eq!(
            (c.num, c.sep.as_str(), c.title.as_str()),
            (Some(12), "", "")
        );

        let c = m("第12章无空格标题");
        assert_eq!((c.title.as_str(), c.sep.as_str()), ("无空格标题", ""));

        let c = m("番外：某人");
        assert_eq!(
            (c.num, c.style, c.title.as_str()),
            (None, Some("fanwai"), "番外：某人")
        );

        let c = m("1 标题");
        assert_eq!(
            (c.num, c.style, c.sep.as_str(), c.title.as_str()),
            (Some(1), Some("bare"), " ", "标题")
        );

        let c = m("1、标题");
        assert_eq!((c.style, c.sep.as_str()), (Some("bare"), "、"));

        let c = m("12章");
        assert_eq!(
            (c.num, c.style, c.suffix.as_deref()),
            (Some(12), Some("bare_sfx"), Some("章"))
        );

        let c = m("一百四十四章 标题");
        assert_eq!((c.num, c.style), (Some(144), Some("bare_chinese_sfx")));

        assert!(parse_chapter_marker("第 1 章 x").is_none());
    }

    #[test]
    fn volume_marker() {
        assert_eq!(parse_volume_marker("第一卷").as_deref(), Some("第一卷"));
        assert_eq!(parse_volume_marker("第1卷 序").as_deref(), Some("第1卷 序"));
        assert_eq!(parse_volume_marker("番外卷").as_deref(), Some("番外卷"));
        assert_eq!(
            parse_volume_marker("第一卷 名字").as_deref(),
            Some("第一卷 名字")
        );
        assert!(parse_volume_marker("第一卷。").is_none());
    }

    #[test]
    fn unify() {
        let c = unify_chapter_marker(&m("第12章 标题"), "chinese");
        assert_eq!(c.raw, "第十二章 标题");
        assert_eq!(c.style, Some("chinese"));
        let c = unify_chapter_marker(&m("第十二章 标题"), "arabic");
        assert_eq!(c.raw, "第12章 标题");
        assert_eq!(c.style, Some("arabic"));
    }
}
