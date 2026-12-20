# pixiv-core — PixivNovelApp 的 Rust 核心

目标：Kotlin UI 不动，用 Rust 重写 `app/src/main/python` 的 Python 逻辑，替换 Chaquopy。
APK 仍由 GitHub Actions 构建（见 `.github/workflows/build-apk.yml`）。

## 目录

```
rust/
├── Cargo.toml                 workspace（pixiv-core + pixiv-bridge）
├── pixiv-core/                纯 Rust 核心（原 pixiv_novel_toolkit + app_bridge）
│   └── src/
│       ├── app_bridge.rs      6 个入口（run_quick / run_single / run_collection /
│       │                      fetch_series_chapters / fetch_collection_chapters / check_cookie）
│       ├── chapters/          markers, splitting, overlay, volumes
│       ├── downloads/         parsing, config, paths, endpoints, series, indexes,
│       │                      batch, http, novel, novel_flow, series_flow, scraper
│       ├── epub/              builder, templates, planning, rendering, navigation, styles, illustrations
│       ├── postprocess/       book_info, book_info_generator, formatting, merging
│       └── quick.rs           一键成书编排
└── pixiv-bridge/              JNI cdylib（com.an.pixivnovel.RustBridge → 6 个入口）
```

## 运行

```bash
cd rust
cargo test --locked --all-targets
```

## 移植进度（Rust 侧已全部完成）

| Python（原实现） | Rust | 状态 |
|---|---|---:|
| `chapters/{markers,splitting,overlay,volumes}.py` | `chapters/*.rs` | ✅ |
| `downloads/{parsing,config,paths,endpoints,series,indexes,batch,http,novel,novel_flow,series_flow,scraper}.py` | `downloads/*.rs` | ✅ |
| `epub/{templates,planning,rendering,navigation,styles,illustrations,builder}.py` | `epub/*.rs` | ✅（Pillow `image_quality` 未移植） |
| `postprocess/{book_info,book_info_generator,formatting,merging}.py` | `postprocess/*.rs` | ✅ |
| `quick.py` | `quick.rs` | ✅ |
| `app_bridge.py` 6 个入口 | `app_bridge.rs` | ✅ |
| Kotlin 的 Chaquopy 6 个 callAttr | `RustBridge.kt` + `pixiv-bridge` JNI | ✅ |
| `.github/workflows/build-apk.yml` | 新增 Rust + NDK + cargo-ndk 构建 | ✅ |

不移植（App 不用的上游 CLI 后处理）：`postprocess/cleaning.py`、`postprocess/auditing.py`、
`postprocess/diffing.py`、`postprocess/revisions.py`、`postprocess/assembly.py`、
`postprocess/processing_config.py`、`chapters/toc.py`、`chapters/splitter.py`、
`chapters/numbering.py`、`chapters/scanning.py`、`postprocess_cli.py`、`download_cli.py` 等。

## 约定

- 模块名、函数名、行为尽量与 Python 原实现一一对应；doc comment 里写原文件路径。
- 每条逻辑都配 `#[cfg(test)]` 单测，期望值从 Python 原实现的输出抄来（对拍）。
- JNI 接口：`com.an.pixivnovel.RustBridge.{runQuick,runSingle,runCollection,fetchSeriesChapters,fetchCollectionChapters,checkCookie}`，
  参数顺序与 Python `bridge.callAttr(...)` 调用一致，返回 JSON 字符串。

另外 app_bridge 新增 `fetch_author_novels`：按作者 `profile/all` 拉全量小说，按 `uploadDate` 升序组装成合集（「按作者全部小说」按钮）。
