# pixiv-core — PixivNovelApp 的 Rust 核心

用 Rust 重写原 `app/src/main/python` 的 Python 逻辑并替换 Chaquopy，通过 JNI 供 Kotlin 调用。
APK 由 GitHub Actions 构建（见 `.github/workflows/build-apk.yml`）。

## 目录

```
rust/
├── Cargo.toml                 workspace（pixiv-core + pixiv-bridge）
├── pixiv-core/                纯 Rust 核心（原 pixiv_novel_toolkit + app_bridge）
│   └── src/
│       ├── app_bridge.rs      7 个入口（run_quick / run_single / run_collection /
│       │                      fetch_series_chapters / fetch_collection_chapters /
│       │                      fetch_author_novels / check_cookie）
│       ├── chapters/          markers, splitting, overlay, volumes
│       ├── downloads/         parsing, config, paths, endpoints, series, indexes,
│       │                      batch, http, novel, novel_flow, series_flow, scraper
│       ├── epub/              builder, templates, planning, rendering, navigation, styles, illustrations
│       ├── postprocess/       book_info, book_info_generator, formatting, merging
│       └── quick.rs           一键成书编排
└── pixiv-bridge/              JNI cdylib（com.an.pixivnovel.RustBridge → 7 个入口）
```

## 运行

```bash
cd rust
cargo test --locked --all-targets
```

当前 53 个单测，覆盖纯逻辑、模板、索引并发、路径校验与错误分类；网络下载、JNI 与
Android 打包没有自动化端到端测试，需要真机验证。

## 移植进度

| Python（原实现） | Rust | 状态 |
|---|---|---:|
| `chapters/{markers,splitting,overlay,volumes}.py` | `chapters/*.rs` | ✅ |
| `downloads/{parsing,config,paths,endpoints,series,indexes,batch,http,novel,novel_flow,series_flow,scraper}.py` | `downloads/*.rs` | ✅ |
| `epub/{templates,planning,rendering,navigation,styles,illustrations,builder}.py` | `epub/*.rs` | ✅（Pillow `image_quality` 与样式预设参数未移植） |
| `postprocess/{book_info,book_info_generator,formatting,merging}.py` | `postprocess/*.rs` | ✅ |
| `quick.py` | `quick.rs` | ✅ |
| `app_bridge.py` 6 个入口 + 新增按作者入口 | `app_bridge.rs` | ✅ |
| Kotlin 的 Chaquopy callAttr | `RustBridge.kt` + `pixiv-bridge` JNI | ✅（另加「按作者全部小说」按钮） |
| `.github/workflows/build-apk.yml` | Rust + NDK + cargo-ndk 构建 | ✅ |

不移植（App 不用的上游 CLI 后处理）：`postprocess/cleaning.py`、`postprocess/auditing.py`、
`postprocess/diffing.py`、`postprocess/revisions.py`、`postprocess/assembly.py`、
`postprocess/processing_config.py`、`chapters/toc.py`、`chapters/splitter.py`、
`chapters/numbering.py`、`chapters/scanning.py`、`postprocess_cli.py`、`download_cli.py` 等。

## 约定

- 模块名、函数名、行为尽量与 Python 原实现一一对应；doc comment 里写原文件路径。
- 核心纯逻辑配 `#[cfg(test)]` 单测；与 Python 有差异的地方（如标题相似度改用
  `SequenceMatcher` 等价实现）以对拍测试固定期望值。
- JNI 接口：`com.an.pixivnovel.RustBridge.{runQuick,runSingle,runCollection,fetchSeriesChapters,fetchCollectionChapters,fetchAuthorNovels,checkCookie}`，
  参数顺序与 Python `bridge.callAttr(...)` 调用一致，返回 JSON 字符串。
- 所有 JNI 入口用 `catch_unwind` 包裹，Rust panic 转为错误 JSON 而不是 abort 进程。

`fetch_author_novels`：按作者 `profile/all` 拉全量小说，4 线程补详情，按 `uploadDate`
升序组装成合集（「按作者全部小说」按钮）。
