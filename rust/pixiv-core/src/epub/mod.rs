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
