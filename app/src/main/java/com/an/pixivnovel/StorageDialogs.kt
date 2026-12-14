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


internal fun MainActivity.showStorageDialog() {
    val infoView = TextView(this).apply {
        text = "正在统计占用…"
        textSize = 13f
        setTextColor(Color.parseColor("#374151"))
        setPadding(0, 0, 0, dp(10))
    }
    val container = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        setPadding(dp(20), dp(8), dp(20), dp(4))
    }
    container.addView(infoView)
    lateinit var dialog: AlertDialog
    fun addAction(label: String, color: String = "#4F6DF5", action: () -> Unit) {
        container.addView(Button(this).apply {
            text = label
            textSize = 14f
            isAllCaps = false
            setTextColor(Color.parseColor(color))
            setOnClickListener {
                dialog.dismiss()
                action()
            }
        }, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, dp(44)
        ).apply { bottomMargin = dp(6) })
    }
    addAction("按作品导出 EPUB") { showWorkExportDialog() }
    addAction("清理中间文件") { confirmCleanIntermediate() }
    addAction("按作品删除") { showWorkDeleteDialog() }
    addAction("清空全部作品", "#DC2626") { confirmDeleteAllWorks() }
    dialog = AlertDialog.Builder(this)
        .setTitle("存储管理")
        .setView(container)
        .setNegativeButton("关闭", null)
        .create()
    dialog.show()
    Thread {
        val total = dirSize(workDir)
        val intermediate = collectIntermediateDirs().sumOf { dirSize(it) }
        handler.post {
            infoView.text =
                "已下载内容占用 ${formatBytes(total)}，其中中间文件 " +
                "${formatBytes(intermediate)}（标准化/校正/选章暂存副本和旧日志）。\n\n" +
                "清理中间文件不影响已下载章节、插图和 EPUB/TXT 成品；" +
                "删除作品会删掉其全部本地文件，清空全部作品不影响 Cookie 和账号。"
        }
    }.start()
}

internal fun MainActivity.collectWorkDirs(): List<File> {
    val items = mutableListOf<File>()
    listOf("series", "novels", "collection").forEach { kind ->
        File(workDir, kind).listFiles()
            ?.filter { it.isDirectory }
            ?.let { items.addAll(it) }
    }
    return items
}

internal fun MainActivity.showWorkExportDialog() {
    Thread {
        val epubs = collectWorkDirs().flatMap { dir ->
            dir.listFiles { f -> f.extension.equals("epub", true) }
                ?.toList().orEmpty()
        }.sortedByDescending { it.lastModified() }
        handler.post {
            if (epubs.isEmpty()) {
                Toast.makeText(this, "还没有可导出的 EPUB", Toast.LENGTH_SHORT).show()
                return@post
            }
            val labels = epubs.map {
                "${it.name}\n${formatBytes(it.length())}"
            }.toTypedArray()
            AlertDialog.Builder(this)
                .setTitle("按作品导出（点一项）")
                .setItems(labels) { _, which ->
                    val file = epubs[which]
                    AlertDialog.Builder(this)
                        .setTitle(file.name)
                        .setItems(arrayOf("保存到手机", "打开 / 分享")) { _, action ->
                            if (action == 0) exportFile(file) else shareFile(file)
                        }
                        .setNegativeButton("取消", null)
                        .show()
                }
                .setNegativeButton("关闭", null)
                .show()
        }
    }.start()
}

internal fun MainActivity.confirmDeleteAllWorks() {
    if (taskRunning || fetchingChapters) {
        Toast.makeText(this, "任务进行中，稍后再删除", Toast.LENGTH_SHORT).show()
        return
    }
    Thread {
        val dirs = collectWorkDirs()
        val size = dirs.sumOf { dirSize(it) }
        handler.post {
            if (dirs.isEmpty()) {
                Toast.makeText(this, "还没有已下载的作品", Toast.LENGTH_SHORT).show()
                return@post
            }
            AlertDialog.Builder(this)
                .setTitle("清空全部作品？")
                .setMessage(
                    "将删除全部 ${dirs.size} 个作品的已下载章节、插图和成品" +
                    "（共 ${formatBytes(size)}），无法恢复。\n\n" +
                    "Cookie 和账号不受影响；已经保存到手机其他位置的 EPUB 不受影响。"
                )
                .setPositiveButton("全部删除") { _, _ ->
                    Thread {
                        dirs.forEach { it.deleteRecursively() }
                        handler.post {
                            epubPath = null
                            actionRow.visibility = View.GONE
                            chapters.forEach { it.downloaded = false }
                            chapterAdapter.notifyDataSetChanged()
                            Toast.makeText(
                                this,
                                "已清空，释放约 ${formatBytes(size)}",
                                Toast.LENGTH_SHORT
                            ).show()
                        }
                    }.start()
                }
                .setNegativeButton("取消", null)
                .show()
        }
    }.start()
}

internal fun MainActivity.dirSize(file: File): Long {
    if (!file.exists()) return 0L
    if (file.isFile) return file.length()
    return file.listFiles()?.sumOf { dirSize(it) } ?: 0L
}

internal fun MainActivity.formatBytes(bytes: Long): String {
    if (bytes < 1024) return "$bytes B"
    val units = listOf("KB", "MB", "GB")
    var value = bytes.toDouble()
    var unit = "B"
    for (u in units) {
        value /= 1024
        unit = u
        if (value < 1024) break
    }
    return String.format("%.1f %s", value, unit)
}

private val intermediateDirNames = setOf(
    "standardized", "corrected", "selected_chapters_src", "selected_standardized"
)

internal fun MainActivity.collectIntermediateDirs(): List<File> {
    val result = mutableListOf<File>()
    fun walk(dir: File) {
        dir.listFiles()?.forEach { child ->
            if (child.isDirectory) {
                if (child.name in intermediateDirNames) result.add(child) else walk(child)
            }
        }
    }
    walk(workDir)
    return result
}

internal fun MainActivity.confirmCleanIntermediate() {
    if (taskRunning || fetchingChapters) {
        Toast.makeText(this, "任务进行中，稍后再清理", Toast.LENGTH_SHORT).show()
        return
    }
    Thread {
        val targets = collectIntermediateDirs()
        val size = targets.sumOf { dirSize(it) }
        val logs = workDir.listFiles { f ->
            f.name.startsWith("run-") && f.name.endsWith(".log")
        }?.toList().orEmpty()
        val logSize = logs.sumOf { it.length() }
        handler.post {
            if (targets.isEmpty() && logs.isEmpty()) {
                Toast.makeText(this, "没有可清理的中间文件", Toast.LENGTH_SHORT).show()
                return@post
            }
            AlertDialog.Builder(this)
                .setTitle("清理中间文件")
                .setMessage(
                    "将删除标准化、校正、选章暂存副本和旧日志，共约 " +
                    "${formatBytes(size + logSize)}。\n\n" +
                    "已下载的原始章节、插图、封面和 EPUB/TXT 成品都会保留，" +
                    "下次成书会自动重新生成中间文件。"
                )
                .setPositiveButton("清理") { _, _ ->
                    Thread {
                        targets.forEach { it.deleteRecursively() }
                        logs.forEach { it.delete() }
                        handler.post {
                            Toast.makeText(
                                this,
                                "已清理约 ${formatBytes(size + logSize)}",
                                Toast.LENGTH_SHORT
                            ).show()
                                                }
                    }.start()
                }
                .setNegativeButton("取消", null)
                .show()
        }
    }.start()
}

internal fun MainActivity.workTitle(dir: File): String {
    val info = File(dir, "series_info.json")
    if (info.exists()) {
        try {
            val title = JSONObject(info.readText()).optString("title")
            if (title.isNotBlank()) return title
        } catch (e: Exception) {
        }
    }
    val epub = dir.listFiles { f -> f.extension.equals("epub", true) }
        ?.maxByOrNull { it.lastModified() }
    if (epub != null) return epub.nameWithoutExtension
    return dir.name
}

internal fun MainActivity.showWorkDeleteDialog() {
    if (taskRunning || fetchingChapters) {
        Toast.makeText(this, "任务进行中，稍后再删除", Toast.LENGTH_SHORT).show()
        return
    }
    Thread {
        val sized = collectWorkDirs().map { it to dirSize(it) }
            .sortedByDescending { it.second }
        handler.post {
            if (sized.isEmpty()) {
                Toast.makeText(this, "还没有已下载的作品", Toast.LENGTH_SHORT).show()
                return@post
            }
            val labels = sized.map { (dir, size) ->
                "${workTitle(dir)}\n${dir.name} · ${formatBytes(size)}"
            }.toTypedArray()
            AlertDialog.Builder(this)
                .setTitle("按作品删除（点一项删除）")
                .setItems(labels) { _, which ->
                    val (dir, size) = sized[which]
                    AlertDialog.Builder(this)
                        .setTitle("删除这个作品？")
                        .setMessage(
                            "「${workTitle(dir)}」的已下载章节、插图和成品" +
                            "（共 ${formatBytes(size)}）将被删除，无法恢复。\n\n" +
                            "已经保存到手机其他位置的 EPUB 不受影响。"
                        )
                        .setPositiveButton("删除") { _, _ ->
                            Thread {
                                dir.deleteRecursively()
                                handler.post {
                                    Toast.makeText(
                                        this,
                                        "已删除，释放约 ${formatBytes(size)}",
                                        Toast.LENGTH_SHORT
                                    ).show()
                                                                }
                            }.start()
                        }
                        .setNegativeButton("取消", null)
                        .show()
                }
                .setNegativeButton("关闭", null)
                .show()
        }
    }.start()
}
