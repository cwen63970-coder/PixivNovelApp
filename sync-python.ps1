# 把上游仓库的 Python 代码同步进 Android 工程，不覆盖 app_bridge.py。
$ErrorActionPreference = "Stop"

$Source = Join-Path $PSScriptRoot "..\pixiv-novel-epub"
$Dest = Join-Path $PSScriptRoot "app\src\main\python"

if (-not (Test-Path (Join-Path $Source "pixiv_novel_toolkit"))) {
    throw "找不到上游仓库: $Source"
}

Remove-Item -Recurse -Force (Join-Path $Dest "pixiv_novel_toolkit")
Copy-Item -Recurse (Join-Path $Source "pixiv_novel_toolkit") $Dest

foreach ($name in @("epub_styles.json", "text_processing.json", "split_config.json")) {
    Copy-Item (Join-Path $Source $name) $Dest
}

Write-Host "Python 代码已同步到 $Dest"
