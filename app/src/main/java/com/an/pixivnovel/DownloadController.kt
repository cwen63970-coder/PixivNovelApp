package com.an.pixivnovel

import android.app.Activity
import android.app.AlertDialog
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.graphics.BitmapFactory
import android.graphics.Color
import android.graphics.Typeface
import android.graphics.drawable.GradientDrawable
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.view.Gravity
import android.view.View
import android.view.ViewGroup
import android.view.WindowManager
import android.widget.BaseAdapter
import android.widget.Button
import android.widget.CheckBox
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ListView
import android.widget.RadioButton
import android.widget.RadioGroup
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.core.content.FileProvider
import androidx.core.graphics.drawable.RoundedBitmapDrawableFactory
import com.chaquo.python.Python
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.RandomAccessFile


internal fun MainActivity.startDownload() {
    if (taskRunning || checkingCookie || fetchingChapters || deleting) return

    val url = urlInput.text.toString().trim()
    if (url.isEmpty()) {
        toast(
            when {
                singleMode -> "请输入 Pixiv 单篇网址或 ID"
                collectionMode -> "请输入任意一章的单篇网址或 ID"
                else -> "请输入 Pixiv 系列网址或 ID"
            }
        )
        return
    }
    // 列表与当前地址不一致时不能退化成“整本下载”：用户看到的勾选会失效。
    if (!singleMode && chapters.isNotEmpty() && chapterListUrl != url) {
        toast("章节列表与当前地址不一致，请重新获取章节列表")
        return
    }
    if (!singleMode && chapters.isNotEmpty() && chapters.none { it.checked }) {
        toast("请至少勾选一章，或重新获取章节列表")
        return
    }
    val selectionJson = selectionJsonForDownload(url)
    // 记录开始下载时的勾选快照：完成时只标记这批章节，
    // 下载期间再改勾选不会污染“已下载”状态。
    val selectionSnapshot = chapters
        .filter { it.checked }
        .associate { it.position to it.id }
    if (collectionMode && selectionJson.isEmpty()) {
        toast("请先点「查找同系列篇目」并勾选要下载的篇目")
        return
    }
    val cookie = cookieInput.text.toString()
        .replace("\r", "")
        .replace("\n", "")
        .trim()
    if (cookie.isNotEmpty() && !cookie.contains("PHPSESSID=")) {
        toast("提示：Cookie 中未发现 PHPSESSID，可能未登录")
    }

    prefs.edit()
        .putString("last_url", url)
        .putString("cookie", cookie)
        .apply()

    pruneOldLogs()
    val logFile = File(workDir, "run-${System.currentTimeMillis()}.log")
    currentLogFile = logFile

    taskRunning = true
    epubPath = null
    lastLogText = ""
    logView.text = ""
    actionRow.visibility = View.GONE
    setDownloadBusy(true)
    statusView.setTextColor(Color.parseColor("#6B7280"))
    statusView.text = "下载中，请保持应用在前台…"
    window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)

    handler.postDelayed(pollRunnable, 600)

    Thread {
        val outcome = try {
            val bridge = Python.getInstance().getModule("app_bridge")
            if (collectionMode) {
                bridge.callAttr(
                    "run_collection",
                    selectionJson,
                    workDir.absolutePath,
                    cookie,
                    2,
                    logFile.absolutePath
                ).toString()
            } else if (singleMode) {
                bridge.callAttr(
                    "run_single",
                    url,
                    workDir.absolutePath,
                    cookie,
                    logFile.absolutePath
                ).toString()
            } else {
                bridge.callAttr(
                    "run_quick",
                    url,
                    workDir.absolutePath,
                    cookie,
                    2,
                    logFile.absolutePath,
                    selectionJson
                ).toString()
            }
        } catch (t: Throwable) {
            JSONObject()
                .put("ok", false)
                .put("error", t.message ?: t.toString())
                .toString()
        }
        postUi { finishTask(outcome, selectionSnapshot) }
    }.start()
}

internal fun MainActivity.setDownloadBusy(busy: Boolean) {
    urlInput.isEnabled = !busy
    cookieInput.isEnabled = !busy
    seriesModeRadio.isEnabled = !busy
    singleModeRadio.isEnabled = !busy
    collectionModeRadio.isEnabled = !busy
    startButton.isEnabled = !busy
    startButton.alpha = if (busy) 0.6f else 1f
    checkCookieButton.isEnabled = !busy && !checkingCookie
    if (chapterSectionBuilt) {
        fetchChaptersButton.isEnabled = !busy && !fetchingChapters
        chapterListView.isEnabled = !busy
        for (index in 0 until chapterActionRow.childCount) {
            chapterActionRow.getChildAt(index).isEnabled = !busy
        }
    }
}

internal fun MainActivity.finishTask(
    outcome: String,
    selectionSnapshot: Map<Int, String>
) {
    taskRunning = false
    handler.removeCallbacks(pollRunnable)
    refreshLog()
    window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    setDownloadBusy(false)

    val obj = try {
        JSONObject(outcome)
    } catch (e: Exception) {
        null
    }

    if (obj != null && obj.optBoolean("ok")) {
        epubPath = obj.optString("epub")
        val title = obj.optString("title")
        activeCookieInvalid = false
        if (accounts.isNotEmpty()) updateAccountBar()
        val downloadedArray = obj.optJSONArray("downloaded")
        val downloadedPositions = downloadedArray?.let { array ->
            (0 until array.length()).map { array.optInt(it) }.toSet()
        }
        if (downloadedPositions != null) {
            // 只标记 Python 确认已落盘的章节；部分章节 429/超时时不再全部
            // 显示“已下载”，用户可以用“只选未下载”补下。
            chapters.forEach { item ->
                item.downloaded = downloadedPositions.contains(item.position) &&
                    selectionSnapshot[item.position] == item.id
            }
        } else {
            chapters.forEach { item ->
                if (selectionSnapshot[item.position] == item.id) {
                    item.downloaded = true
                }
            }
        }
        chapterAdapter.notifyDataSetChanged()

        val missing = if (downloadedPositions == null) {
            0
        } else {
            selectionSnapshot.keys.count { !downloadedPositions.contains(it) }
        }
        statusView.setTextColor(Color.parseColor("#059669"))
        statusView.text = if (missing > 0) {
            "完成：$title（$missing 章未成功，可只选未下载补下）"
        } else {
            "完成：$title"
        }
        actionRow.visibility = View.VISIBLE
        toast(if (missing > 0) "EPUB 已生成，但有 $missing 章未成功" else "EPUB 已生成")
    } else {
        val error = obj?.optString("error").orEmpty().ifEmpty { "未知错误" }
        if (obj?.optBoolean("authError") == true && accounts.isNotEmpty()) {
            activeCookieInvalid = true
            updateAccountBar()
        }
        statusView.setTextColor(Color.parseColor("#DC2626"))
        statusView.text = "失败：$error"
        toast("任务失败，请查看运行日志")
    }
}

internal fun MainActivity.refreshLog() {
    val file = currentLogFile
    if (file != null) {
        val text = try {
            if (file.exists() && file.length() > 0) readTail(file, 20000) else ""
        } catch (e: Exception) {
            lastLogText
        }
        if (text != lastLogText) {
            lastLogText = text
            logView.text = text
            logScroll.post { logScroll.fullScroll(View.FOCUS_DOWN) }
        }
    }
    if (taskRunning) {
        handler.postDelayed(pollRunnable, 700)
    }
}

internal fun MainActivity.readTail(file: File, maxBytes: Int): String {
    RandomAccessFile(file, "r").use { raf ->
        val length = raf.length()
        val start = if (length > maxBytes) length - maxBytes else 0L
        raf.seek(start)
        val bytes = ByteArray((length - start).toInt())
        raf.readFully(bytes)
        val text = String(bytes, Charsets.UTF_8)
        return if (start > 0) text.substringAfter('\n', text) else text
    }
}

internal fun MainActivity.pruneOldLogs() {
    try {
        workDir.listFiles { f -> f.name.startsWith("run-") && f.name.endsWith(".log") }
            ?.sortedByDescending { it.lastModified() }
            ?.drop(4)
            ?.forEach { it.delete() }
    } catch (_: Exception) {
    }
}
