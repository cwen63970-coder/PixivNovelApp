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
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.io.RandomAccessFile


internal fun MainActivity.updateChapterSectionVisibility() {
    if (!chapterSectionBuilt) return
    fetchChaptersButton.visibility = if (singleMode) View.GONE else View.VISIBLE
    authorModeButton.visibility =
        if (!singleMode && collectionMode) View.VISIBLE else View.GONE
    chapterPanel.visibility =
        if (!singleMode && chapters.isNotEmpty()) View.VISIBLE else View.GONE
}

internal fun MainActivity.clearChapterSelection() {
    if (chapters.isEmpty() && chapterListUrl.isEmpty()) return
    chapters.clear()
    chapterListUrl = ""
    chapterSeriesTitle = ""
    chapterSeriesAuthor = ""
    collectionKey = ""
    if (chapterSectionBuilt) {
        chapterAdapter.notifyDataSetChanged()
        updateChapterCount()
        updateChapterSectionVisibility()
    }
}

internal fun MainActivity.updateChapterCount() {
    if (!chapterSectionBuilt) return
    val selected = chapters.count { it.checked }
    chapterCountView.text = when {
        chapters.isEmpty() -> ""
        selected == chapters.size -> "已选 $selected / ${chapters.size} 章（全部）"
        else -> "已选 $selected / ${chapters.size} 章"
    }
}

internal fun MainActivity.updateChapterCollapsed() {
    if (!chapterSectionBuilt) return
    val visibility = if (chapterCollapsed) View.GONE else View.VISIBLE
    chapterActionRow.visibility = visibility
    chapterListView.visibility = visibility
    chapterCountView.visibility = visibility
    chapterToggleView.text = if (chapterCollapsed) "展开" else "收起"
}

internal fun MainActivity.formatWordCount(count: Long): String {
    return when {
        count <= 0 -> ""
        count >= 10000 -> String.format("%.1f万字", count / 10000.0)
        else -> "${count}字"
    }
}

internal fun MainActivity.buildChapterSection(): LinearLayout {
    chapterSectionBuilt = true
    val section = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
    }

    fetchChaptersButton = Button(this).apply {
        text = "获取章节列表（可选，可勾选下载）"
        textSize = 14f
        isAllCaps = false
        setTextColor(Color.parseColor("#4F6DF5"))
        background = GradientDrawable().apply {
            setColor(Color.WHITE)
            cornerRadius = dp(12).toFloat()
            setStroke(dp(1), Color.parseColor("#4F6DF5"))
        }
        backgroundTintList = null
        stateListAnimator = null
        elevation = 0f
        setOnClickListener { fetchChapters() }
    }
    section.addView(fetchChaptersButton, LinearLayout.LayoutParams(
        LinearLayout.LayoutParams.MATCH_PARENT, dp(44)
    ).apply { bottomMargin = dp(10) })

    // 按作者汇集：作者全部小说按发布时间排成一本合集（仅合集模式用）
    authorModeButton = actionText("按作者全部小说（合集模式，按发布时间）") {
        fetchChapters(authorMode = true)
    }
    section.addView(authorModeButton)

    chapterPanel = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        visibility = View.GONE
        setPadding(dp(12), dp(10), dp(12), dp(10))
        background = GradientDrawable().apply {
            setColor(Color.WHITE)
            cornerRadius = dp(12).toFloat()
            setStroke(dp(1), Color.parseColor("#E5E7EB"))
        }
    }
    val headerRow = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
        gravity = Gravity.CENTER_VERTICAL
    }
    chapterHeaderView = TextView(this).apply {
        textSize = 14f
        setTextColor(Color.parseColor("#111827"))
        setTypeface(typeface, Typeface.BOLD)
    }
    headerRow.addView(chapterHeaderView, LinearLayout.LayoutParams(
        0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f
    ))
    chapterToggleView = TextView(this).apply {
        text = "收起"
        textSize = 13f
        setTextColor(Color.parseColor("#4F6DF5"))
        setPadding(dp(12), dp(4), dp(2), dp(4))
        setOnClickListener {
            chapterCollapsed = !chapterCollapsed
            updateChapterCollapsed()
        }
    }
    headerRow.addView(chapterToggleView)
    chapterPanel.addView(headerRow)

    val actionRow = LinearLayout(this).apply {
        orientation = LinearLayout.HORIZONTAL
    }
    actionRow.addView(actionText("全选") {
        chapters.forEach { it.checked = true }
        chapterAdapter.notifyDataSetChanged()
        updateChapterCount()
    })
    actionRow.addView(actionText("反选") {
        chapters.forEach { it.checked = !it.checked }
        chapterAdapter.notifyDataSetChanged()
        updateChapterCount()
    })
    actionRow.addView(actionText("只选未下载") {
        chapters.forEach { it.checked = !it.downloaded }
        chapterAdapter.notifyDataSetChanged()
        updateChapterCount()
    })
    actionRow.addView(actionText("清空") {
        chapters.forEach { it.checked = false }
        chapterAdapter.notifyDataSetChanged()
        updateChapterCount()
    })
    chapterActionRow = actionRow
    chapterPanel.addView(actionRow)

    chapterListView = ListView(this).apply {
        adapter = chapterAdapter
        dividerHeight = dp(1)
        setDivider(
            android.graphics.drawable.ColorDrawable(Color.parseColor("#F3F4F6"))
        )
    }
    chapterPanel.addView(chapterListView, LinearLayout.LayoutParams(
        LinearLayout.LayoutParams.MATCH_PARENT, dp(240)
    ))

    chapterCountView = TextView(this).apply {
        textSize = 12f
        setTextColor(Color.parseColor("#6B7280"))
        setPadding(0, dp(8), 0, 0)
    }
    chapterPanel.addView(chapterCountView)

    section.addView(chapterPanel, LinearLayout.LayoutParams(
        LinearLayout.LayoutParams.MATCH_PARENT,
        LinearLayout.LayoutParams.WRAP_CONTENT
    ).apply { bottomMargin = dp(10) })

    return section
}

internal fun MainActivity.fetchChapters(authorMode: Boolean = false) {
    if (taskRunning || checkingCookie || fetchingChapters || deleting) return
    if (authorMode && !collectionMode) {
        toast("按作者汇集请先切换到合集模式")
        return
    }
    if (singleMode) return
    val requestUrl = urlInput.text.toString().trim()
    if (requestUrl.isEmpty()) {
        toast(if (collectionMode) "请输入任意一章的单篇网址或 ID" else "请输入 Pixiv 系列网址或 ID")
        return
    }
    // 请求期间用户可能改地址或切模式；记下发起时的快照，返回时不一致就丢弃，
    // 避免旧结果覆盖新列表或让勾选被静默忽略。
    val requestCollection = collectionMode
    val cookie = cookieInput.text.toString()
        .replace("\r", "")
        .replace("\n", "")
        .trim()

    fetchingChapters = true
    fetchChaptersButton.isEnabled = false
    fetchChaptersButton.text = if (requestCollection) "正在查找同系列…" else "正在获取章节列表…"
    startButton.isEnabled = false
    startButton.alpha = 0.6f
    statusView.setTextColor(Color.parseColor("#6B7280"))
    statusView.text = if (requestCollection) "正在查找同系列篇目…" else "正在获取章节列表…"

    Thread {
        val outcome = try {
            if (authorMode) {
                RustBridge.fetchAuthorNovels(
                    requestUrl,
                    workDir.absolutePath,
                    cookie,
                    File(workDir, "chapter-list.log").absolutePath
                )
            } else if (requestCollection) {
                RustBridge.fetchCollectionChapters(
                    requestUrl,
                    workDir.absolutePath,
                    cookie,
                    File(workDir, "chapter-list.log").absolutePath
                )
            } else {
                RustBridge.fetchSeriesChapters(
                    requestUrl,
                    workDir.absolutePath,
                    cookie,
                    File(workDir, "chapter-list.log").absolutePath
                )
            }
        } catch (t: Throwable) {
            JSONObject()
                .put("ok", false)
                .put("error", t.message ?: t.toString())
                .toString()
        }
        postUi {
            fetchingChapters = false
            fetchChaptersButton.isEnabled = !taskRunning && !deleting
            fetchChaptersButton.text = if (requestCollection) {
                "查找同系列篇目（可勾选下载）"
            } else {
                "获取章节列表（可选，可勾选下载）"
            }
            startButton.isEnabled = !taskRunning && !deleting
            startButton.alpha = if (startButton.isEnabled) 1f else 0.6f

            val currentUrl = urlInput.text.toString().trim()
            if (currentUrl != requestUrl || collectionMode != requestCollection) {
                statusView.setTextColor(Color.parseColor("#6B7280"))
                statusView.text = "地址或模式已变化，已忽略旧的章节列表"
                toast("地址或模式已变化，请重新获取章节列表")
                return@postUi
            }

            val obj = try {
                JSONObject(outcome)
            } catch (e: Exception) {
                null
            }
            if (obj != null && obj.optBoolean("ok")) {
                // 刷新列表时按小说 ID 保留用户之前的勾选；新增章节默认勾选。
                val previousChecked = chapters.associate { it.id to it.checked }
                chapters.clear()
                val array = obj.optJSONArray("chapters") ?: JSONArray()
                for (i in 0 until array.length()) {
                    val item = array.getJSONObject(i)
                    val id = item.optString("id")
                    chapters.add(
                        ChapterItem(
                            position = item.optInt("position"),
                            id = id,
                            title = item.optString("title"),
                            wordCount = item.optLong("wordCount"),
                            downloaded = item.optBoolean("downloaded"),
                            checked = previousChecked[id] ?: true
                        )
                    )
                }
                if (accounts.isNotEmpty()) markActiveCookieValid()
                chapterListUrl = requestUrl
                chapterSeriesTitle = obj.optString("title")
                collectionKey = obj.optString("collectionKey")
                chapterSeriesAuthor = obj.optString("author")
                chapterHeaderView.text =
                    "${chapterSeriesTitle.ifEmpty { "章节列表" }} · 共 ${chapters.size} 章"
                chapterAdapter.notifyDataSetChanged()
                chapterCollapsed = false
                updateChapterCollapsed()
                updateChapterCount()
                updateChapterSectionVisibility()
                statusView.setTextColor(Color.parseColor("#059669"))
                statusView.text = "已获取 ${chapters.size} 章，勾选后点开始下载"

                val warnings = obj.optJSONArray("warnings")
                if (warnings != null && warnings.length() > 0) {
                    val message = warnings.optString(0)
                    if (message.isNotEmpty()) toast(message)
                }
            } else {
                val error = obj?.optString("error").orEmpty().ifEmpty { "未知错误" }
                if (obj?.optBoolean("authError") == true && accounts.isNotEmpty()) {
                    markActiveCookieInvalid()
                }
                statusView.setTextColor(Color.parseColor("#DC2626"))
                statusView.text = "获取章节列表失败：$error"
                toast("获取章节列表失败")
            }
        }
    }.start()
}

internal fun MainActivity.selectionJsonForDownload(url: String): String {
    if (singleMode || chapters.isEmpty() || chapterListUrl != url) return ""
    val selected = chapters.filter { it.checked }
    if (selected.isEmpty()) return ""
    if (!collectionMode && selected.size == chapters.size) return ""
    val array = JSONArray()
    for (item in selected) {
        array.put(JSONObject().apply {
            put("position", item.position)
            put("id", item.id)
            put("title", item.title)
        })
    }
    return JSONObject().apply {
        put("collectionKey", collectionKey)
        put("total", chapters.size)
        put("title", chapterSeriesTitle)
        put("author", chapterSeriesAuthor)
        put("chapters", array)
    }.toString()
}

internal class ChapterAdapter(private val activity: MainActivity) : BaseAdapter() {
    override fun getCount(): Int = activity.chapters.size
    override fun getItem(position: Int): ChapterItem = activity.chapters[position]
    override fun getItemId(position: Int): Long = activity.chapters[position].position.toLong()

    override fun getView(position: Int, convertView: View?, parent: ViewGroup?): View {
        val checkBox = (convertView as? CheckBox) ?: CheckBox(activity).apply {
            textSize = 13f
            setTextColor(Color.parseColor("#111827"))
            setPadding(activity.dp(6), activity.dp(8), activity.dp(6), activity.dp(8))
            layoutParams = android.widget.AbsListView.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT
            )
        }
        val item = activity.chapters[position]
        val meta = listOf(
            activity.formatWordCount(item.wordCount),
            if (item.downloaded) "已下载" else ""
        ).filter { it.isNotEmpty() }.joinToString(" · ")
        checkBox.text = buildString {
            append(item.position)
            append(". ")
            append(item.title.ifEmpty { "（无标题）" })
            if (meta.isNotEmpty()) {
                append("\n")
                append(meta)
            }
        }
        checkBox.setOnCheckedChangeListener(null)
        checkBox.isChecked = item.checked
        checkBox.setOnCheckedChangeListener { _, isChecked ->
            item.checked = isChecked
            activity.updateChapterCount()
        }
        return checkBox
    }
}
