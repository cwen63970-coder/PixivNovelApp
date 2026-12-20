package com.an.pixivnovel

/**
 * Rust 核心的 JNI 入口（替代原 Chaquopy 的 Python app_bridge）。
 * 函数签名与 app_bridge.py 的 6 个入口一一对应，参数/返回值仍是 JSON 字符串。
 */
object RustBridge {
    init {
        System.loadLibrary("pixiv_bridge")
    }

    external fun runQuick(
        url: String,
        baseDir: String,
        cookie: String,
        workers: Int,
        logPath: String,
        selectionJson: String
    ): String

    external fun runSingle(
        novelTarget: String,
        baseDir: String,
        cookie: String,
        logPath: String
    ): String

    external fun runCollection(
        selectionJson: String,
        baseDir: String,
        cookie: String,
        workers: Int,
        logPath: String
    ): String

    external fun fetchSeriesChapters(
        url: String,
        baseDir: String,
        cookie: String,
        logPath: String
    ): String

    external fun fetchCollectionChapters(
        url: String,
        baseDir: String,
        cookie: String,
        logPath: String
    ): String

    external fun fetchAuthorNovels(
        url: String,
        baseDir: String,
        cookie: String,
        logPath: String
    ): String

    external fun checkCookie(
        cookie: String,
        baseDir: String,
        logPath: String
    ): String
}
