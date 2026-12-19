//! EPUB 章标题与卷标题样式预设的读取和校验。
//! 对拍 `pixiv_novel_toolkit/epub/styles.py`。

use serde_json::{Map, Value};
use std::path::Path;

fn value_str(value: Option<&Value>, default: &str) -> String {
    match value {
        None | Some(Value::Null) => default.to_string(),
        Some(Value::String(s)) => s.clone(),
        Some(other) => other.to_string(),
    }
}

pub fn parse_style_section(
    styles: &Map<String, Value>,
    volume: bool,
    warning: Option<&dyn Fn(&str)>,
) -> Map<String, Value> {
    let mut presets = Map::new();
    for (name, style) in styles {
        let Some(obj) = style.as_object() else {
            if let Some(warning) = warning {
                warning(&format!("样式预设 {name:?} 无效（应为对象），已跳过"));
            }
            continue;
        };
        let mut out = Map::new();
        if volume {
            out.insert(
                "vol_split".into(),
                Value::Bool(
                    obj.get("vol_split")
                        .and_then(Value::as_bool)
                        .unwrap_or(true),
                ),
            );
            for (key, default) in [
                ("vol_num_color", "#555555"),
                ("vol_num_size", "1.2em"),
                ("vol_color", "#8B0000"),
                ("vol_size", "2.5em"),
                ("vol_gap", "0.6em"),
                ("desc", ""),
            ] {
                out.insert(key.into(), Value::String(value_str(obj.get(key), default)));
            }
            presets.insert(name.clone(), Value::Object(out));
            continue;
        }
        let align = value_str(obj.get("align"), "center");
        if align != "center" && align != "left" {
            if let Some(warning) = warning {
                warning(&format!(
                    "样式预设 {name:?} 的 align {align:?} 无效（仅支持 center/left），已跳过"
                ));
            }
            continue;
        }
        out.insert("align".into(), Value::String(align));
        out.insert(
            "color".into(),
            Value::String(value_str(obj.get("color"), "")),
        );
        out.insert(
            "size".into(),
            Value::String(value_str(obj.get("size"), "1.5em")),
        );
        out.insert(
            "underline".into(),
            Value::Bool(
                obj.get("underline")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            ),
        );
        out.insert(
            "split".into(),
            Value::Bool(obj.get("split").and_then(Value::as_bool).unwrap_or(false)),
        );
        out.insert(
            "num_color".into(),
            Value::String(value_str(obj.get("num_color"), "")),
        );
        out.insert(
            "num_size".into(),
            Value::String(value_str(obj.get("num_size"), "1em")),
        );
        out.insert("desc".into(), Value::String(value_str(obj.get("desc"), "")));
        presets.insert(name.clone(), Value::Object(out));
    }
    presets
}

pub fn load_style_presets(
    styles_file: &Path,
    sample: &Value,
    warning: Option<&dyn Fn(&str)>,
    info: Option<&dyn Fn(&str)>,
) -> Value {
    let empty = || {
        let mut m = Map::new();
        m.insert("chapter".into(), Value::Object(Map::new()));
        m.insert("volume".into(), Value::Object(Map::new()));
        Value::Object(m)
    };
    if !styles_file.is_file() {
        if let Ok(text) = serde_json::to_string_pretty(sample) {
            let _ = std::fs::write(styles_file, format!("{text}\n"));
            if let Some(info) = info {
                info(&format!(
                    "未找到样式预设文件，已生成示例模板: {}",
                    styles_file.display()
                ));
            }
        } else {
            if let Some(warning) = warning {
                warning(&format!("无法创建样式预设文件 {}", styles_file.display()));
            }
            return empty();
        }
    }
    let Ok(text) = std::fs::read_to_string(styles_file) else {
        return empty();
    };
    let Ok(data) = serde_json::from_str::<Value>(&text) else {
        return empty();
    };
    let Some(root) = data.as_object() else {
        return empty();
    };
    let (chapter_raw, volume_raw) = if root.contains_key("chapter") || root.contains_key("volume") {
        (
            root.get("chapter")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
            root.get("volume")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
        )
    } else {
        if let Some(warning) = warning {
            warning("样式预设文件为旧版扁平格式，已按 chapter 段读取");
        }
        (root.clone(), Map::new())
    };
    let mut out = Map::new();
    out.insert(
        "chapter".into(),
        Value::Object(parse_style_section(&chapter_raw, false, warning)),
    );
    out.insert(
        "volume".into(),
        Value::Object(parse_style_section(&volume_raw, true, warning)),
    );
    Value::Object(out)
}
