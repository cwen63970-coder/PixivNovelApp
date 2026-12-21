# PixivNovelApp

把 Pixiv 小说下载、整理并打包成 EPUB 的 Android App。核心下载与成书流程来自
[pixiv-novel-epub](https://github.com/Luos3933/pixiv-novel-epub)。

## 功能

- 三种下载模式：
  - **系列**：`https://www.pixiv.net/novel/series/<系列ID>`
  - **单篇**：`https://www.pixiv.net/novel/show.php?id=<小说ID>`，也支持纯数字 ID
  - **合集**：粘贴任意一章单篇链接，按作者与标题自动发现未建 Pixiv 系列的同系列散篇；
    识别结果需要人工核对后再下载。
  - 合集模式下还可点「按作者全部小说」，把该作者的全部小说按发布时间排成一本合集。
- 支持粘贴 Pixiv 分享文案（如 `书名 | 作者 #pixiv https://www.pixiv.net/novel/series/16739897`），
  自动提取链接并切换模式；也支持浏览器深链打开。
- 系列章节列表：全选、反选、只选未下载、非连续勾选；选章成书使用独立暂存目录，
  不会混入之前下载的其他章节，输出文件名带章号范围（如「书名（第11-21章）.epub」）。
- Cookie 多账号：检测、保存、切换、重新检测；账号卡片显示「有效 / 已失效 / 尚未检测」
  和上次检测时间。
- 已下载章节自动跳过，中断后重跑可续传；部分章节失败时只标记真正落盘的章节。
- 完成后可「保存到手机」到任意目录，或「打开 / 分享」给阅读器。
- 存储管理：查看占用、按作品重新导出 EPUB、清理中间文件、按作品删除、清空全部作品
  （保留 Cookie 和账号）。

## 技术结构

- UI：Kotlin + 原生 View，单页。
- 核心：Rust 版 `rust/pixiv-core`（`pixiv-core` + `pixiv-bridge` JNI），替代原 Chaquopy/Python。
  7 个入口：`run_quick`、`run_single`、`run_collection`、`check_cookie`、
  `fetch_series_chapters`、`fetch_collection_chapters`、`fetch_author_novels`。
- 桥接：`app/src/main/java/com/an/pixivnovel/RustBridge.kt` → `pixiv-bridge` cdylib
  （`libpixiv_bridge.so`，arm64-v8a）。
- 原 Python 实现 `app/src/main/python/` 已删除（重写后不再保留）。
- 文件分享使用 FileProvider；导出使用系统 Storage Access Framework。

## 构建环境

| 项目 | 版本 |
|---|---|
| App 版本 | 0.3.5（versionCode 13） |
| JDK | 17 |
| Gradle | 8.13（wrapper 已带） |
| AGP | 8.13.2 |
| Kotlin | 2.2.20 |
| Rust | stable（aarch64-linux-android target） |
| Android NDK | 27.2.12479018 |
| compileSdk / targetSdk / minSdk | 36 / 34 / 24 |

## 构建

需要 Rust stable、`aarch64-linux-android` target、`cargo-ndk` 和 Android NDK（CI 使用
27.2.12479018）。Gradle 的 `buildRustBridge` 任务会在打包前自动运行 `cargo ndk`，
生成 `app/src/main/jniLibs/arm64-v8a/libpixiv_bridge.so`：

```powershell
rustup target add aarch64-linux-android
cargo install cargo-ndk --version 4.1.2 --locked
$env:JAVA_HOME = "C:\path\to\jdk-17"
.\gradlew.bat :app:assembleDebug
```

Linux / macOS 使用 `./gradlew :app:assembleDebug`。`cargo-ndk` 会自动查找已安装的 NDK；
找不到时可设置 `ANDROID_NDK_HOME` 指向 NDK 目录。

产物：`app\build\outputs\apk\debug\app-debug.apk`

Release 需要先在 `app/build.gradle.kts` 配置自己的 `signingConfig`，否则产物是
`app-release-unsigned.apk`：

```powershell
.\gradlew.bat :app:assembleRelease
```

> debug APK 使用仓库内固定的 `app/pixivnovel-debug.jks`（sharedDebug）签名；GitHub Actions
> 每次构建签名一致，同包名可互相覆盖安装。历史版本曾用各构建机随机 debug key，需卸载一次。

## CI

`.github/workflows/build-apk.yml` 在 push 到 `main`、提交 PR 或手动触发时构建 debug APK；
推送 `v*` 标签时会额外把 `PixivNovel-<版本>-debug.apk` 附加到 GitHub Release。

## 使用

1. 安装 APK。
2. 选择「下载系列」「下载单篇」或「合集」，粘贴链接或分享文案。
   - 输入框右侧「粘贴」读取剪贴板并识别链接；「清除」清空输入并忘记上次保存的地址。
3. 受限作品需要 Cookie：用 Cookie-Editor 导出 **Header String**，或 F12 选一个
   `www.pixiv.net` 请求复制 Cookie。关键是包含 `PHPSESSID=...`。
4. 点「检测并保存 Cookie」：有效后显示头像和 Pixiv 用户名，编辑区折叠为账号卡片；
   无效或过期会提示原因。
5. 账号卡片：
   - 「重新检测」直接用已保存的 Cookie 复检，不需要重新粘贴；
   - 「＋」添加另一个账号；有多个账号时出现「切换」；
   - 副标题显示 Cookie 状态和上次检测时间。
6. （可选，系列模式）点「获取章节列表」，勾选要下载的章节；不拉列表或全选时下载全部。
7. （合集模式）粘贴任意一章单篇链接，点「查找同系列篇目」，核对勾选后再下载；
   或点「按作者全部小说」把该作者全部作品按发布时间列成合集。
8. 点「开始下载并成书」，等待日志走完。下载期间请保持 App 在前台。
9. 完成后点「保存到手机」，或「打开 / 分享」。
10. 右上角「存储管理」可重新导出、清理中间文件或删除作品。

遇到 401/403 时，App 会提示 Cookie 未登录、已过期或没有权限；点账号卡片「重新检测」，
或重新导出 Cookie 后通过「＋」粘贴保存。遇到 429 时是 Pixiv 限流，等待几分钟再试。

## 输出位置

应用私有目录（包名 `com.an.pixivnovel.rust`）：

```text
/data/user/0/com.an.pixivnovel.rust/files/work/
├── series/series_<ID>/           # 系列
│   ├── chapters/                 # 原始章节
│   ├── standardized/             # 标准化章节
│   ├── corrected/                # 校正目录
│   ├── selected_chapters_src/    # 选章成书时的暂存（仅选章时）
│   ├── selected_standardized/
│   ├── <书名>.txt
│   └── <书名>.epub
├── novels/novel_<ID>/            # 单篇
│   ├── chapters/
│   ├── standardized/
│   ├── <书名>.txt
│   └── <书名>.epub
├── collection/collection_<key>/  # 合集
│   ├── chapters/
│   ├── standardized/
│   ├── <书名>.txt
│   └── <书名>.epub
├── avatars/                      # 账号头像
└── run-*.log                     # 运行日志
```

Cookie、账号和上次输入链接保存在 `shared_prefs/settings.xml`。Android 未 root 时无法
直接用文件管理器访问该目录，请通过「保存到手机」或「分享」导出。

## 已验证

### 历史：0.1.x 基线（2026-12-07，vivo V2425A，Android 17，arm64-v8a，Python 版）

- 系列模式：公开系列 `16888806` 走完「元数据/封面/正文 → 标准化 → 合并 TXT → EPUB」全流程。
- 单篇模式：公开小说 `29815229` 生成约 105 KB 的 EPUB，标题、封面、作者、简介正确。
- EPUB 校验通过：`mimetype` 为首项、书名/作者正确、正文非空。
- 「打开 / 分享」拉起系统分享面板，FileProvider 授权正常。
- Cookie 检测、头像显示、多账号切换与折叠账号卡片正常。
- 粘贴分享文案自动提取链接并切换模式；「保存到手机」导出文件与源文件一致；
  「清除」会删除记住的 `last_url`。

### Rust 核心（当前）

- `cargo test --locked --all-targets`：53 passed（纯逻辑、模板、索引并发、路径校验等）。
- GitHub Actions `Rust core` 与 `Build APK` 均通过；`:app:assembleDebug` 本地构建通过。
- Rust 版尚未在真机上逐项复测；网络下载、JNI、EPUB 打包的端到端行为需要真机确认。

## 修复记录

- **超长章节标题**：中文标题约 80 字以上时文件名可能超过 255 字节，成书阶段报
  `File name too long`。现在下载与标准化阶段按字节截断文件名，完整标题保留在 metadata
  与正文首行；EPUB 打包从正文首行恢复完整标题，目录中仍显示完整标题。
- **0.3.5 审查修复**：
  - 选章下载前核对 `records.csv` 的“章号 → 小说 ID”，作者重排/插入章节后不再复用旧文件；
    强制重下后清理同前缀的旧标题文件。
  - 部分章节下载失败时，只把真正落盘的章节标记“已下载”，缺失章可用「只选未下载」补下。
  - 章节列表请求携带 URL/模式快照，返回不一致就丢弃；下载期间锁定勾选与模式，
    完成后按启动时的勾选快照标记。
  - 存储删除与下载互斥；删除期间禁用开始按钮；后台回调检查 Activity 是否已销毁，
    避免 `BadTokenException`。
  - 「保存到手机」的待导出路径持久化，Activity 被回收后仍能完成；写入失败/0 字节会提示。
  - 修复逐位中文数字（“第一四四章”）、序章/楔子/第 0 章排序、含 `:` `/` 等字符的
    长标题恢复完整标题。
  - 刷新章节列表保留勾选；「清除」同时清空章节面板；旧 `single_mode` 偏好迁移到 `mode`；
    深链按链接切换模式。
  - 按作品删除后，若删的是当前成品则清空导出按钮，并刷新章节“已下载”状态；
    作品标题读取 Python 实际写出的信息文件。
  - 合集发现对作者接口/搜索接口错误、缺标题补拉超过 200 篇的情况给出警告，不再静默丢章。
  - 非连续选章的输出文件名带实际章号（章号过多时用短哈希），避免两组不同选择互相覆盖。
  - 账号卡片新增「重新检测」与持久化的「有效 / 已失效 / 尚未检测」状态及上次检测时间。
  - 401/403、429 与超时改为中文提示；获取列表或下载遇到 401/403 时同步标记账号失效。
- **Rust 重写审查修复**：
  - 恢复多 worker 并发写入 `records.csv` / `metadata.json` / `summary.txt` 的互斥锁，并改为临时文件 + rename 原子替换。
  - EPUB 插图名只接受纯文件名，拒绝 `../`、绝对路径与目录分隔符，并在规范化后确认仍在插图目录内。
  - 下载失败保留首个 HTTP/超时原因（写入日志并走 `authError` 分类）；选章复制、格式化、书籍信息写入失败不再静默成功。
  - 「按作者全部小说」改为 4 线程并发拉详情，失败汇总为 warning，401/403 标记账号失效，书名清理尾部“第X章”。
  - 标题匹配正则改为静态预编译、LCS 改滚动数组、扩散改为 BFS（O(N²)）。
  - 修复合集搜索空格编码（`%20`）、补回缺标题超 200 篇/搜索失败警告、`missing` 按 ID 排序保证结果稳定。
  - JNI 入口统一 `catch_unwind`；修复全角数字日期与超长章节选择数字导致的 panic。
  - 多卷 EPUB 的卷页补上 `vol` 字段，恢复嵌套目录；模板改为单次替换，避免标题里的 `{body}` 被二次展开。
  - HTTP 超时改为连接/读/写分别计时，不再把慢速大文件按整次请求截止误杀。
  - 标题相似度改为 Python `SequenceMatcher` 等价实现（含 `autojunk`），与旧版判定一致；作者模式按日期字段数值排序。
  - 日志改用本地时区并自动创建父目录，空 `log_path` 回落到默认日志文件；EPUB 读取章节或插图信息失败、接口缺正文 `content` 时不再静默成功。
  - CI 增加 Rust 测试门禁（tag 发布也先跑 `cargo test`）、权限收敛为默认只读、固定 `cargo-ndk` 版本并启用 Rust/Gradle 缓存。
  - Gradle `preBuild` 自动执行 `cargo ndk` 生成 JNI 库，本地直接 `assembleDebug` 不会再漏掉 `.so`。

## 已知限制

- 下载期间必须保持 App 在前台；长时间任务可能被系统回收。不支持暂停/取消，
  退出重进可继续，已下载章节会自动跳过。
- 遇到 Pixiv 429 限流时没有退避重试，剩余章节会快速失败；建议等待几分钟后重跑。
- 合集发现是标题启发式匹配，极端命名下可能误认或漏认，下载前必须核对勾选列表。
- Cookie 以明文保存在应用私有 SharedPreferences；没有加密存储，也没有删除单个账号的入口。
- 当前产物是固定 sharedDebug 签名的 debug APK（`app/pixivnovel-debug.jks`），同包名可覆盖安装。
- APK 只包含 arm64-v8a 运行时（不支持 x86_64 模拟器）。
- 一次只处理一个链接，没有批量队列；并发数固定为 2，章间有延迟，暂无设置项。
- Rust 版尚未真机逐项复测；Pillow 图片压缩（`image_quality`）与 EPUB 样式预设参数未移植。
- 仓库没有 LICENSE 文件；分发 APK 或内容前请确认上游仓库许可证与 Pixiv 的使用条款。
  仅建议个人使用。
