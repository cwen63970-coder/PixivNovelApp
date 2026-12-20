//! Pixiv 下载接口 URL 的集中定义。
//! 对拍 `pixiv_novel_toolkit/downloads/endpoints.py`。

pub const PIXIV_AJAX_BASE: &str = "https://www.pixiv.net/ajax";

pub fn novel_detail_url(novel_id: &str) -> String {
    format!("{PIXIV_AJAX_BASE}/novel/{novel_id}")
}

pub fn illustration_detail_url(illustration_id: &str) -> String {
    format!("{PIXIV_AJAX_BASE}/illust/{illustration_id}")
}

pub fn series_overview_url(series_id: &str) -> String {
    format!("{PIXIV_AJAX_BASE}/novel/series/{series_id}?lang=zh")
}

pub fn series_content_url(series_id: &str, page_limit: i64, last_order: i64) -> String {
    format!(
        "{PIXIV_AJAX_BASE}/novel/series_content/{series_id}?limit={page_limit}&last_order={last_order}&order_by=asc&lang=zh"
    )
}
