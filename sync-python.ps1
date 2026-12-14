# 把上游仓库的 Python 代码同步进 Android 工程，不覆盖 app_bridge.py。
#
# 本工程对 pixiv_novel_toolkit 有少量必要修改（超长标题按字节截断、
# 选章文件名工具等）。上游尚未合并这些修改时，直接“先删后拷”会让
# app_bridge.py 在启动时 ImportError，且 Gradle 构建不会报错。
# 因此脚本先把上游复制到临时目录、校验必需函数，再决定是否替换；
# 检测到文件差异时必须显式加 -Force 才会覆盖。
param([switch]$Force)

$ErrorActionPreference = "Stop"

$Source = Join-Path $PSScriptRoot "..\pixiv-novel-epub"
$Dest = Join-Path $PSScriptRoot "app\src\main\python"
$SourcePkg = Join-Path $Source "pixiv_novel_toolkit"
$DestPkg = Join-Path $Dest "pixiv_novel_toolkit"
$Staging = Join-Path $Dest "pixiv_novel_toolkit.new"

if (-not (Test-Path $SourcePkg)) {
    throw "找不到上游仓库: $Source"
}

if (Test-Path $Staging) {
    Remove-Item -Recurse -Force $Staging
}
Copy-Item -Recurse $SourcePkg $Staging

# app_bridge.py 顶层依赖这些函数；缺任何一个，App 的所有桥接功能都会
# 在运行时 ImportError，因此必须在替换前拦住。
$Splitting = Join-Path $Staging "chapters\splitting.py"
$Missing = @()
foreach ($Symbol in @(
    "def build_chapter_filename",
    "def truncate_text_to_bytes",
    "def sanitize_filename_part"
)) {
    if (-not (Test-Path $Splitting) -or
        -not (Select-String -Path $Splitting -SimpleMatch $Symbol -Quiet)) {
        $Missing += $Symbol
    }
}
if ($Missing.Count -gt 0) {
    Remove-Item -Recurse -Force $Staging
    throw (("上游 toolkit 缺少 App 必需的文件工具：{0}。`n" +
        "请先把本 PR 的 chapters/splitting.py 等修改合并到上游，再运行同步。" +
        "当前工程文件未改动。") -f ($Missing -join "、"))
}

# 对比差异：本工程对 toolkit 的超长标题/选章修复会被覆盖，必须确认。
$Changed = @()
if (Test-Path $DestPkg) {
    $Changed = @(Get-ChildItem -Recurse -File $DestPkg |
        Where-Object { $_.FullName -notmatch '\\__pycache__\\' } | ForEach-Object {
        $Relative = $_.FullName.Substring($DestPkg.Length).TrimStart('\')
        $Incoming = Join-Path $Staging $Relative
        if (-not (Test-Path $Incoming)) {
            $Relative
        } elseif ((Get-FileHash $_.FullName).Hash -ne (Get-FileHash $Incoming).Hash) {
            $Relative
        }
    })
    $Added = @(Get-ChildItem -Recurse -File $Staging |
        Where-Object { $_.FullName -notmatch '\\__pycache__\\' } | ForEach-Object {
        $Relative = $_.FullName.Substring($Staging.Length).TrimStart('\')
        if (-not (Test-Path (Join-Path $DestPkg $Relative))) {
            $Relative
        }
    })
    $Changed = @($Changed) + @($Added)
}

if ($Changed.Count -gt 0 -and -not $Force) {
    Remove-Item -Recurse -Force $Staging
    throw (("上游与本工程的 toolkit 有 {0} 个文件不同，同步会覆盖本 PR 的修复：`n  {1}`n" +
        "确认要覆盖请运行：.\sync-python.ps1 -Force`n当前工程文件未改动。") -f
        $Changed.Count, ($Changed -join "`n  "))
}

if (Test-Path $DestPkg) {
    Remove-Item -Recurse -Force $DestPkg
}
Move-Item $Staging $DestPkg

foreach ($name in @("epub_styles.json", "text_processing.json", "split_config.json")) {
    Copy-Item (Join-Path $Source $name) $Dest
}

Write-Host "Python 代码已同步到 $Dest"
if ($Changed.Count -gt 0) {
    Write-Host "警告：已按 -Force 覆盖 $($Changed.Count) 个本工程修改过的文件。"
}
