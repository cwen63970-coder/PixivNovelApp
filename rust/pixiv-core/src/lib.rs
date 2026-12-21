//! Rust core for PixivNovelApp.
//!
//! 这是一次逐模块移植：每个模块的 doc comment 里都记着对应的 Python 原文件。
//! 第一批只移植了无 IO / 无网络依赖的纯逻辑模块，其余模块见 `rust/README.md`
//! 的进度表。

pub mod app_bridge;
pub mod chapters;
pub mod downloads;
pub mod epub;
pub mod logging;
pub mod postprocess;
pub mod quick;
