# pixiv-core — PixivNovelApp 的 Rust 核心

目标：Kotlin UI 不动，用 Rust 重写 `app/src/main/python` 的纯逻辑，最终替换
Chaquopy。APK 仍由 GitHub Actions 构建（见 `.github/workflows/`）。

## 目录

```
rust/
├── Cargo.toml                 workspace
└── pixiv-core/
    └── src/
        ├── chapters/{markers,splitting,overlay,volumes}.rs
        ├── downloads/parsing.rs
        ├── epub/{builder,templates,planning,rendering,navigation,styles,illustrations}.rs
        └── postprocess/{book_info,book_info_generator,formatting,merging}.rs
```

## 运行

```bash
cd rust
cargo test
```

## 移植进度

第一批（本仓库首次提交）：**纯逻辑、无 IO 的模块**，并带与 Python 原实现对齐的单测。
第二批：**文本标准化 → 合并流水线**（含文件系统 IO）。
第三批：**EPUB 纯渲染 + EpubBuilder 编排**（zip 打包；`image_quality` 未移植）。

| Python（原实现） | Rust（pixiv-core） | 状态 |
|---|---|---:|
| `chapters/markers.py` | `chapters/markers.rs` | ✅ 已移植 + 测试 |
| `chapters/splitting.py`（纯函数部分） | `chapters/splitting.rs` | ✅ 已移植 + 测试 |
| `downloads/parsing.py` | `downloads/parsing.rs` | ✅ 已移植 + 测试 |
| `postprocess/book_info.py` | `postprocess/book_info.rs` | ✅ 已移植 + 测试 |
| `chapters/overlay.py` | `chapters/overlay.rs` | ✅ 已移植 + 测试 |
| `chapters/volumes.py` | `chapters/volumes.rs` | ✅ 已移植 + 测试 |
| `postprocess/book_info_generator.py` | `postprocess/book_info_generator.rs` | ✅ 已移植 + 测试 |
| `postprocess/formatting.py` | `postprocess/formatting.rs` | ✅ 已移植 + 测试 |
| `postprocess/merging.py` | `postprocess/merging.rs` | ✅ 已移植 + 测试 |
| `epub/{templates,planning,rendering,navigation,styles,illustrations}.py` | `epub/{templates,planning,rendering,navigation,styles,illustrations}.rs` | ✅ 已移植 + 测试 |
| `epub/builder.py`（除 Pillow 压缩） | `epub/builder.rs` | ✅ 已移植 + 测试 |
| `downloads/{config,paths,series,indexes,batch}.py` | `downloads/{config,paths,series,indexes,batch}.rs` | ✅ 已移植 + 测试 |

待移植（按优先级）：

- `downloads/{http,novel,novel_flow,series_flow,scraper}.py`
- `quick.py` → 一键成书编排
- `app_bridge.py` → 6 个 JNI/UniFFI 入口（run_quick / run_single / run_collection /
  fetch_series_chapters / fetch_collection_chapters / check_cookie）

不移植（App 不用的上游 CLI 后处理）：`postprocess/cleaning.py`、`postprocess/auditing.py`、
`postprocess/diffing.py`、`postprocess/revisions.py`、`postprocess/assembly.py`、
`postprocess/processing_config.py`、`chapters/toc.py`、`chapters/splitter.py`、
`chapters/numbering.py`、`chapters/scanning.py`、`postprocess_cli.py`、`download_cli.py` 等。

## 约定

- 模块名、函数名、行为尽量与 Python 原实现一一对应；doc comment 里写原文件路径。
- 每条逻辑都配 `#[cfg(test)]` 单测，期望值从 Python 原实现的输出抄来（对拍）。
- 需要调用系统时间、文件系统、网络的逻辑，放到后面的 `pixiv-bridge` 阶段，不混进纯逻辑。
