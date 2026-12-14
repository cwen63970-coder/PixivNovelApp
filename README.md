# PixivNovelApp

把 [pixiv-novel-epub](https://github.com/Luos3933/pixiv-novel-epub) 的 Python 下载与 EPUB 成书流程封装成 Android App。

- UI：Kotlin + 原生 View（单页）
- Python 运行时：Chaquopy 17.2.0（Python 3.12）
- 核心逻辑：`app/src/main/python/pixiv_novel_toolkit/`，来自上游仓库；本仓库对其做了超长标题文件名的字节截断修复
- 桥接：`app/src/main/python/app_bridge.py`，暴露 `run_quick(url, base_dir, cookie, workers, log_path, selection_json)`、`run_single(...)`、`check_cookie(...)` 、`fetch_series_chapters(...)`（系列章节列表勾选）、`fetch_collection_chapters(...)` 与 `run_collection(...)`（合集自动发现）

## 构建环境

| 项目 | 版本 |
|---|---|
| Android Studio | 2026.2.2（本机） |
| JDK | 17（`C:\Program Files\Java\jdk-17.0.20.1`） |
| Gradle | 8.13（wrapper 已带） |
| AGP | 8.13.2 |
| Kotlin | 2.2.20 |
| Chaquopy | 17.2.0 |
| compileSdk / targetSdk / minSdk | 36 / 34 / 24 |
| Python（构建机） | 3.12（需与 App 内 Python 的 minor 版本一致） |

## 构建

```powershell
$env:JAVA_HOME = "C:\Program Files\Java\jdk-17.0.20.1"
.\gradlew.bat :app:assembleDebug
```

产物：`app\build\outputs\apk\debug\app-debug.apk`

Release（需要自己的签名）：

```powershell
.\gradlew.bat :app:assembleRelease
```

## 使用

1. 安装 APK。
2. 选择「下载系列」「下载单篇」或「合集」。
   - 系列：`https://www.pixiv.net/novel/series/<系列ID>`
   - 单篇：`https://www.pixiv.net/novel/show.php?id=<小说ID>`，也支持纯数字 ID
   - 可以直接粘贴 Pixiv 的分享文案（如 `书名 | 作者 #pixiv https://www.pixiv.net/novel/series/16739897`），App 会自动提取链接并切换模式
   - 输入框右侧「粘贴」读取剪贴板并识别链接，「清除」清空输入并忘记上次保存的地址
   - 也可以在浏览器里打开系列/单篇链接并选择本 App（深链会自动切模式并填入地址）
3. 在 Cookie 框粘贴登录态：用 Cookie-Editor 导出 **Header String**，或 F12 选一个 `www.pixiv.net` 请求复制 Cookie。关键是包含 `PHPSESSID=...`。
4. 点「检测并保存 Cookie」：有效后会显示头像和 Pixiv 用户名，Cookie 编辑区折叠成账号卡片；无效/过期会提示原因。
5. 账号卡片右侧「＋」可添加另一个 Cookie；有多个账号时出现「切换」，可在已保存的有效 Cookie 之间切换。
6. （合集模式）粘贴任意一章单篇链接，点「查找同系列篇目」：App 会按作者与标题自动发现未建系列的同系列单篇，勾选后合成为一本 EPUB；识别结果请在下载前核对。
7. （可选，系列模式）点「获取章节列表」拉取目录，勾选要下载的章节：支持全选、反选、只选未下载与非连续选择；不拉列表或全选时下载全部。选章成书会保留原始章号，输出文件名带范围后缀（如「书名（第11-21章）.epub」），不会覆盖全本 EPUB，也不会把之前下载的其他章节混进去。
8. 点「开始下载并成书」，等待日志走完。
9. 完成后点「保存到手机」选择保存位置（系统文件选择器，可自由指定目录），或点「打开 / 分享」用阅读器打开、分享到其他 App。

## 已验证

2026-12-07 在 vivo V2425A（Android 17，arm64-v8a）上完成端到端测试：

- 系列模式：公开系列 `16888806`（无需 Cookie）走完「下载元数据/封面/正文 → 标准化 → 合并 TXT → 打包 EPUB」全流程
- 单篇模式：公开小说 `29815229` 生成约 105 KB 的 EPUB，章节标题为作品名、封面/作者/简介正确
- 两种模式的 EPUB 均校验通过：`mimetype` 为首项、书名/作者正确、正文非空
- 「打开 / 分享 EPUB」拉起系统分享面板，FileProvider 授权正常
- Cookie 检测按钮：无效 Cookie 返回 401 并在界面显示「Cookie 无效」；有效 Cookie 会显示头像、用户名并折叠为账号卡片
- 账号卡片验证：头像下载到应用私有目录、Cookie 编辑区展开/取消编辑正常
- 测试中发现并修复了 Chaquopy 未初始化导致的 `GenericPlatform on Android` 运行时错误（Manifest 增加 `PyApplication`）
- 粘贴 Pixiv 分享文案能提取链接并自动切换系列/单篇模式（用 `series/16739897`、`series/16325854` 两种分享文案验证）
- 「保存到手机」通过系统文件选择器导出 EPUB 到 `/sdcard/Download/`，导出文件与源文件一致、可正常打开
- 「清除」清空输入框并删除记住的 `last_url`，重启后不再回填

输出文件位于应用私有目录：

```text
# 系列
/data/user/0/com.an.pixivnovel/files/work/series/series_<ID>/
├── chapters/
├── standardized/
├── corrected/
├── <书名>.txt
└── <书名>.epub

# 单篇
/data/user/0/com.an.pixivnovel/files/work/novels/novel_<ID>/
├── chapters/
├── standardized/
├── <书名>.txt
└── <书名>.epub
```

Android 未 root 时无法直接用文件管理器访问该目录，请通过「分享 EPUB」导出。

## 更新上游 Python 代码

上游仓库更新后，运行：

```powershell
.\sync-python.ps1
```

脚本先把上游 `..\pixiv-novel-epub\pixiv_novel_toolkit` 复制到临时目录，校验
`app_bridge.py` 依赖的 `build_chapter_filename` 等函数存在后才替换；检测到与本工程
修改过的文件有差异时会中止并列出文件，确认要覆盖需加 `-Force`。不会覆盖
`app_bridge.py`。这样可避免“同步后 APK 能编译、运行时却 `ImportError`”的情况。

## 修复记录

- 超长章节标题（中文约 80 字以上）曾因文件名超过 255 字节上限在成书阶段报 `File name too long`。现在下载与标准化阶段按字节截断文件名，完整标题保留在 metadata 与正文首行；EPUB 打包读取截断后的文件名，并从正文首行恢复完整标题，目录中仍显示完整标题。

### 0.3.5 审查修复

- 选章下载前核对 `records.csv` 中的“章号 → 小说 ID”：作者重排/插入章节后不再复用旧文件，避免把旧内容当成新章成书；强制重下后清理同前缀的旧标题文件。
- 部分章节下载失败时，界面只把真正落盘的章节标记为“已下载”，缺失章可用「只选未下载」补下。
- 章节列表请求携带 URL/模式快照，返回时不一致就丢弃；下载期间锁定勾选与模式，完成后按启动时的勾选快照标记。
- 存储删除与下载互斥，确认后再次检查任务状态；删除期间禁用开始按钮；后台回调统一检查 Activity 是否已销毁，避免 `BadTokenException`。
- 「保存到手机」的待导出路径写入 SharedPreferences，Activity 被回收后仍能完成；写入失败/0 字节会明确提示。
- 修复逐位中文数字（“第一四四章”）、序章/楔子/第 0 章排序、含 `:` `/` 等字符的长标题恢复完整标题。
- 刷新章节列表保留原有勾选；「清除」同时清空章节面板；`single_mode` 偏好迁移到新键 `mode`；深链按链接切换模式。
- 存储管理按作品删除后，若删的是当前成品则清空导出按钮，并刷新章节“已下载”状态；作品标题改为读取 Python 实际写出的信息文件。
- 合集发现对作者接口/搜索接口错误、缺标题补拉超过 200 篇的情况给出警告，不再静默丢章。
- 非连续选章的输出文件名带实际章号（章号过多时用短哈希），避免两组不同选择互相覆盖。
- `sync-python.ps1` 改为先校验后替换，避免覆盖本 PR 的 toolkit 修复后运行时 `ImportError`。
- 账号卡片新增「重新检测」：直接用已保存 Cookie 复检，不用重新打开编辑器粘贴；成功则刷新头像/用户名。卡片持久显示「Cookie 有效 / 已失效 / 尚未检测」和「上次检测：MM-dd HH:mm」，重启后仍保留上次结果。
- 401/403 统一提示「Cookie 未登录、已过期或没有权限」，429 与超时也有中文说明；获取列表或下载遇到 401/403 时同时把当前账号标为失效。

验证状态：`python -m py_compile` 与纯函数单测（中文数字、序章排序、选章后缀）通过；`:app:assembleDebug` 构建成功。上述修复尚未在真机上逐项复测。

## 已知限制（MVP）

- 下载期间请保持 App 在前台；长时间任务可能被系统回收（已下章节会自动跳过，重跑可续传）。
- 不支持暂停/取消；退出重进可继续。
- Cookie 以明文保存在应用私有 SharedPreferences，仅供个人使用。
- 未内置 Cookie 获取向导，需要从浏览器手动复制。
- 当前产物是 debug 签名 APK；长期使用或分发请生成自己的 release keystore 后执行 `assembleRelease`。
- APK 只包含 arm64-v8a 运行时（不支持 x86_64 模拟器），约 24 MB。
- 界面右上角有存储管理入口：显示已下载内容占用，可按作品重新导出 EPUB、清理中间文件（标准化/校正/选章暂存副本和旧日志）、按作品删除或清空全部作品。
- 仅个人使用；分发 APK 或内容前请确认上游仓库许可证与 Pixiv 的使用条款。
