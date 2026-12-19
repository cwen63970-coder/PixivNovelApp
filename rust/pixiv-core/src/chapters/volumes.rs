//! 卷/篇配置读取与校验。
//! 对拍 `pixiv_novel_toolkit/chapters/volumes.py`。

use serde_json::Value;
use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Volume {
    pub name: String,
    pub start: i64,
    pub end: i64,
}

fn to_int(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        Value::Bool(b) => Some(if *b { 1 } else { 0 }),
        _ => None,
    }
}

/// 读取卷配置并返回按 `start` 排序的列表。
///
/// 未指定文件返回空列表；文件不存在或 JSON 根类型错误返回 `None`；
/// 单条无效配置会被跳过并报告。
pub fn load_volumes_file(
    volumes_file: Option<&Path>,
    error: Option<&dyn Fn(&str)>,
    warning: Option<&dyn Fn(&str)>,
    info: Option<&dyn Fn(&str)>,
) -> Option<Vec<Volume>> {
    let Some(path) = volumes_file else {
        return Some(Vec::new());
    };
    if !path.is_file() {
        if let Some(error) = error {
            error(&format!("卷/篇配置文件不存在: {}", path.display()));
        }
        return None;
    }
    let text = std::fs::read_to_string(path).ok()?;
    let data: Value = match serde_json::from_str(&text) {
        Ok(value) => value,
        Err(exc) => {
            if let Some(error) = error {
                error(&format!("卷/篇配置文件解析失败: {exc}"));
            }
            return None;
        }
    };
    let Some(items) = data.as_array() else {
        if let Some(error) = error {
            error(
                "卷/篇配置文件应为 JSON 列表，如 [{\"name\": \"第一卷\", \"start\": 1, \"end\": 17}]",
            );
        }
        return None;
    };

    let mut volumes: Vec<Volume> = Vec::new();
    for (offset, item) in items.iter().enumerate() {
        let index = offset + 1;
        let Some(obj) = item.as_object() else {
            if let Some(warning) = warning {
                warning(&format!(
                    "第 {index} 条卷配置无效（缺少 name），已跳过: {item}"
                ));
            }
            continue;
        };
        let name = obj.get("name").and_then(|v| v.as_str()).unwrap_or("");
        if name.is_empty() {
            if let Some(warning) = warning {
                warning(&format!(
                    "第 {index} 条卷配置无效（缺少 name），已跳过: {item}"
                ));
            }
            continue;
        }
        let start = obj.get("start").and_then(to_int);
        let end = match obj.get("end") {
            Some(v) => to_int(v),
            None => start,
        };
        let (Some(start), Some(end)) = (start, end) else {
            if let Some(warning) = warning {
                warning(&format!(
                    "第 {index} 条卷配置 {name:?} 的 start/end 不是数字，已跳过"
                ));
            }
            continue;
        };
        if start < 0 || end < start {
            if let Some(warning) = warning {
                warning(&format!(
                    "第 {index} 条卷配置 {name:?} 范围无效（start={start}, end={end}），已跳过"
                ));
            }
            continue;
        }
        volumes.push(Volume {
            name: name.to_string(),
            start,
            end,
        });
    }
    volumes.sort_by_key(|volume| volume.start);
    if !volumes.is_empty() {
        if let Some(info) = info {
            info(&format!("已读取卷/篇配置: {} 卷", volumes.len()));
        }
    }
    Some(volumes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn load_valid_and_sort() {
        let dir = std::env::temp_dir().join(format!("pixiv-core-volumes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("volumes.json");
        std::fs::write(
            &p,
            r#"[{"name": "第二卷", "start": 20, "end": 30}, {"name": "第一卷", "start": 1, "end": 19}, {"name": "坏了", "start": "x"}]"#,
        )
        .unwrap();
        let got = load_volumes_file(Some(&p), None, None, None).unwrap();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].name, "第一卷");
        assert_eq!(got[1].start, 20);
    }

    #[test]
    fn missing_file_is_none() {
        assert!(load_volumes_file(
            Some(Path::new("/nonexistent/volumes.json")),
            None,
            None,
            None
        )
        .is_none());
        assert_eq!(load_volumes_file(None, None, None, None), Some(Vec::new()));
    }
}
