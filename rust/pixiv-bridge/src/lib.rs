//! Android JNI bridge：把 pixiv-core 的 app_bridge 入口暴露给 Kotlin 的
//! `com.an.pixivnovel.RustBridge`（签名与 Python 版 callAttr 调用一致）。

use jni::objects::{JClass, JString};
use jni::sys::{jint, jstring};
use jni::JNIEnv;

fn read_string(env: &mut JNIEnv, value: &JString) -> String {
    env.get_string(value).map(|s| s.into()).unwrap_or_default()
}

fn to_jstring(env: &mut JNIEnv, value: String) -> jstring {
    env.new_string(value)
        .map(|s| s.into_raw())
        .unwrap_or(std::ptr::null_mut())
}

/// Rust panic 跨 `extern "system"` 会直接 abort 进程；统一捕获并返回错误 JSON，
/// 与 Python 版顶层 try/except 的行为对齐。
fn guarded(f: impl FnOnce() -> String) -> String {
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)) {
        Ok(out) => out,
        Err(_) => {
            r#"{"ok":false,"authError":false,"error":"内部错误：Rust 核心发生异常，请查看运行日志"}"#
                .to_string()
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_an_pixivnovel_RustBridge_runQuick<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    url: JString<'local>,
    base_dir: JString<'local>,
    cookie: JString<'local>,
    workers: jint,
    log_path: JString<'local>,
    selection_json: JString<'local>,
) -> jstring {
    let out = guarded(|| {
        pixiv_core::app_bridge::run_quick(
            &read_string(&mut env, &url),
            &read_string(&mut env, &base_dir),
            &read_string(&mut env, &cookie),
            workers.max(0) as usize,
            &read_string(&mut env, &log_path),
            &read_string(&mut env, &selection_json),
        )
    });
    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_an_pixivnovel_RustBridge_runSingle<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    novel_target: JString<'local>,
    base_dir: JString<'local>,
    cookie: JString<'local>,
    log_path: JString<'local>,
) -> jstring {
    let out = guarded(|| {
        pixiv_core::app_bridge::run_single(
            &read_string(&mut env, &novel_target),
            &read_string(&mut env, &base_dir),
            &read_string(&mut env, &cookie),
            &read_string(&mut env, &log_path),
        )
    });
    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_an_pixivnovel_RustBridge_runCollection<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    selection_json: JString<'local>,
    base_dir: JString<'local>,
    cookie: JString<'local>,
    workers: jint,
    log_path: JString<'local>,
) -> jstring {
    let out = guarded(|| {
        pixiv_core::app_bridge::run_collection(
            &read_string(&mut env, &selection_json),
            &read_string(&mut env, &base_dir),
            &read_string(&mut env, &cookie),
            workers.max(0) as usize,
            &read_string(&mut env, &log_path),
        )
    });
    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_an_pixivnovel_RustBridge_fetchSeriesChapters<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    url: JString<'local>,
    base_dir: JString<'local>,
    cookie: JString<'local>,
    log_path: JString<'local>,
) -> jstring {
    let out = guarded(|| {
        pixiv_core::app_bridge::fetch_series_chapters(
            &read_string(&mut env, &url),
            &read_string(&mut env, &base_dir),
            &read_string(&mut env, &cookie),
            &read_string(&mut env, &log_path),
        )
    });
    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_an_pixivnovel_RustBridge_fetchCollectionChapters<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    url: JString<'local>,
    base_dir: JString<'local>,
    cookie: JString<'local>,
    log_path: JString<'local>,
) -> jstring {
    let out = guarded(|| {
        pixiv_core::app_bridge::fetch_collection_chapters(
            &read_string(&mut env, &url),
            &read_string(&mut env, &base_dir),
            &read_string(&mut env, &cookie),
            &read_string(&mut env, &log_path),
        )
    });
    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_an_pixivnovel_RustBridge_checkCookie<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    cookie: JString<'local>,
    base_dir: JString<'local>,
    log_path: JString<'local>,
) -> jstring {
    let out = guarded(|| {
        pixiv_core::app_bridge::check_cookie(
            &read_string(&mut env, &cookie),
            &read_string(&mut env, &base_dir),
            &read_string(&mut env, &log_path),
        )
    });
    to_jstring(&mut env, out)
}

#[no_mangle]
pub extern "system" fn Java_com_an_pixivnovel_RustBridge_fetchAuthorNovels<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    url: JString<'local>,
    base_dir: JString<'local>,
    cookie: JString<'local>,
    log_path: JString<'local>,
) -> jstring {
    let out = guarded(|| {
        pixiv_core::app_bridge::fetch_author_novels(
            &read_string(&mut env, &url),
            &read_string(&mut env, &base_dir),
            &read_string(&mut env, &cookie),
            &read_string(&mut env, &log_path),
        )
    });
    to_jstring(&mut env, out)
}
