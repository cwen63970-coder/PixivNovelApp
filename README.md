# PixivNovelApp

把 [pixiv-novel-epub](https://github.com/Luos3933/pixiv-novel-epub) 的 Python 下载与 EPUB 成书流程封装成 Android App。

- UI：Kotlin + 原生 View（单页）
- Python 运行时：Chaquopy 17.2.0（Python 3.12）
- 核心逻辑：`app/src/main/python/pixiv_novel_toolkit/`，来自上游仓库，未做修改
- 桥接：`app/src/main/python/app_bridge.py`，暴露 `run_quick(url, base_dir, cookie, workers, log_path)`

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
2. 选择「下载系列」或「下载单篇」。
   - 系列：`https://www.pixiv.net/novel/series/<系列ID>`
   - 单篇：`https://www.pixiv.net/novel/show.php?id=<小说ID>`，也支持纯数字 ID
   - 可以直接粘贴 Pixiv 的分享文案（如 `书名 | 作者 #pixiv https://www.pixiv.net/novel/series/16739897`），App 会自动提取链接并切换模式
   - 输入框右侧「粘贴」读取剪贴板并识别链接，「清除」清空输入并忘记上次保存的地址
   - 也可以在浏览器里打开系列/单篇链接并选择本 App（深链会自动切模式并填入地址）
3. 在 Cookie 框粘贴登录态：用 Cookie-Editor 导出 **Header String**，或 F12 选一个 `www.pixiv.net` 请求复制 Cookie。关键是包含 `PHPSESSID=...`。
4. 点「检测并保存 Cookie」：有效后会显示头像和 Pixiv 用户名，Cookie 编辑区折叠成账号卡片；无效/过期会提示原因。
5. 账号卡片右侧「＋」可添加另一个 Cookie；有多个账号时出现「切换」，可在已保存的有效 Cookie 之间切换。
6. 点「开始下载并成书」，等待日志走完。
7. 完成后点「保存到手机」选择保存位置（系统文件选择器，可自由指定目录），或点「打开 / 分享」用阅读器打开、分享到其他 App。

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

脚本会把 `..\pixiv-novel-epub\pixiv_novel_toolkit` 和三个配置文件重新复制到
`app\src\main\python\`，不会覆盖 `app_bridge.py`。

## 已知限制（MVP）

- 下载期间请保持 App 在前台；长时间任务可能被系统回收（已下章节会自动跳过，重跑可续传）。
- 不支持暂停/取消；退出重进可继续。
- Cookie 以明文保存在应用私有 SharedPreferences，仅供个人使用。
- 未内置 Cookie 获取向导，需要从浏览器手动复制。
- 当前产物是 debug 签名 APK；长期使用或分发请生成自己的 release keystore 后执行 `assembleRelease`。
- APK 同时包含 arm64-v8a 与 x86_64 运行时，约 40 MB；只保留 arm64-v8a 可显著减小体积。
- 仅个人使用；分发 APK 或内容前请确认上游仓库许可证与 Pixiv 的使用条款。
