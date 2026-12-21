//! EPUB 生成的纯逻辑（对拍 `pixiv_novel_toolkit/epub/`）。

pub mod builder;
pub mod illustrations;
pub mod navigation;
pub mod planning;
pub mod rendering;
pub mod styles;
pub mod templates;

/// Python `html.escape` 的等价实现（quote=True）。
pub fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            _ => out.push(ch),
        }
    }
    out
}

/// 单次扫描替换模板占位符：插入值里若含 `{body}` 等文本不会被二次展开。
pub fn fill_template(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    'outer: while let Some(pos) = rest.find('{') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos..];
        for (key, value) in values {
            if after.starts_with(key) {
                out.push_str(value);
                rest = &after[key.len()..];
                continue 'outer;
            }
        }
        out.push('{');
        rest = &after[1..];
    }
    out.push_str(rest);
    out
}
