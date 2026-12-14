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


class MainActivity : Activity() {

    internal lateinit var prefs: SharedPreferences
    internal val accounts = mutableListOf<Account>()
    internal var activeUserId = ""

    internal lateinit var urlInput: EditText
    internal lateinit var cookieInput: EditText
    internal lateinit var startButton: Button
    internal lateinit var checkCookieButton: Button
    internal lateinit var shareButton: Button
    internal lateinit var exportButton: Button
    internal lateinit var actionRow: LinearLayout
    internal lateinit var logView: TextView
    internal lateinit var logScroll: ScrollView
    internal lateinit var statusView: TextView
    internal lateinit var seriesModeRadio: RadioButton
    internal lateinit var singleModeRadio: RadioButton
    internal lateinit var collectionModeRadio: RadioButton
    internal var singleMode = false
    internal var collectionMode = false
    internal var collectionKey = ""
    internal var normalizingUrl = false

    internal lateinit var fetchChaptersButton: Button
    internal lateinit var chapterPanel: LinearLayout
    internal lateinit var chapterHeaderView: TextView
    internal lateinit var chapterToggleView: TextView
    internal lateinit var chapterActionRow: LinearLayout
    internal lateinit var chapterCountView: TextView
    internal var chapterCollapsed = false
    internal lateinit var chapterListView: ListView
    internal val chapterAdapter = ChapterAdapter(this)
    internal val chapters = mutableListOf<ChapterItem>()
    internal var chapterListUrl = ""
    internal var chapterSeriesTitle = ""
    internal var chapterSeriesAuthor = ""
    internal var fetchingChapters = false
    internal var chapterSectionBuilt = false

    internal val pixivLinkRegex = Regex(
        """(?:https?://)?(?:www\.)?pixiv\.net/novel/\S+""",
        RegexOption.IGNORE_CASE
    )

    internal lateinit var accountBar: LinearLayout
    internal lateinit var avatarView: ImageView
    internal lateinit var accountNameView: TextView
    internal lateinit var accountSubView: TextView
    internal lateinit var switchAccountButton: TextView
    internal lateinit var recheckCookieButton: TextView
    internal lateinit var addAccountButton: TextView
    internal var activeCookieInvalid = false
    internal lateinit var cookieEditorGroup: LinearLayout
    internal lateinit var cookieStatusView: TextView
    internal lateinit var cancelCookieButton: TextView

    internal lateinit var workDir: File
    internal var currentLogFile: File? = null
    internal val handler = Handler(Looper.getMainLooper())
    internal val pollRunnable = Runnable { refreshLog() }
    internal var taskRunning = false
    internal var checkingCookie = false
    internal var deleting = false
    internal var epubPath: String? = null
    internal var pendingExportPath: String? = null
    internal var lastLogText = ""


    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        prefs = getSharedPreferences("settings", MODE_PRIVATE)
        loadAccounts()

        workDir = File(filesDir, "work")
        workDir.mkdirs()

        window.statusBarColor = Color.parseColor("#F5F6FA")
        @Suppress("DEPRECATION")
        window.decorView.systemUiVisibility = View.SYSTEM_UI_FLAG_LIGHT_STATUS_BAR

        buildUi()

        // 0.1.1 之前保存的是布尔值 single_mode；升级后做一次迁移，
        // 避免老用户的“单篇”偏好被重置为系列模式。
        if (!prefs.contains("mode") && prefs.getBoolean("single_mode", false)) {
            prefs.edit().putString("mode", "single").apply()
        }
        when (prefs.getString("mode", "series")) {
            "single" -> singleModeRadio.isChecked = true
            "collection" -> collectionModeRadio.isChecked = true
            else -> seriesModeRadio.isChecked = true
        }
        updateModeUi()
        cookieInput.setText(prefs.getString("cookie", ""))
        urlInput.setText(prefs.getString("last_url", ""))

        if (accounts.isNotEmpty()) {
            val active = accounts.firstOrNull { it.userId == activeUserId } ?: accounts.first()
            activeUserId = active.userId
            cookieInput.setText(active.cookie)
            collapseCookieEditor()
        } else {
            cookieEditorGroup.visibility = View.VISIBLE
            accountBar.visibility = View.GONE
            cancelCookieButton.visibility = View.GONE
            val legacyCookie = cookieInput.text.toString().trim()
            if (legacyCookie.isNotEmpty()) {
                cookieStatusView.visibility = View.VISIBLE
                cookieStatusView.setTextColor(Color.parseColor("#6B7280"))
                cookieStatusView.text = "正在验证已保存的 Cookie…"
                handler.postDelayed({
                    if (!isFinishing && !isDestroyed) checkCookie()
                }, 800)
            }
        }

        handleIntent(intent)

        if (intent?.getBooleanExtra("force_check", false) == true) {
            handler.postDelayed({
                if (!isFinishing && !isDestroyed) checkCookie()
            }, 800)
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        handleIntent(intent)
    }

    private fun handleIntent(intent: Intent?) {
        if (intent?.action != Intent.ACTION_VIEW) return
        val data = intent.dataString?.trim().orEmpty()
        if (data.isEmpty()) return
        val target = extractPixivUrl(data) ?: data
        // 深链是明确的导航意图：即使上次停在合集模式，也按链接切回对应模式。
        applyTarget(target, forceModeFromLink = true)
        statusView.text = when {
            singleMode -> "已从链接填入单篇地址"
            collectionMode -> "已从链接填入合集种子地址"
            else -> "已从链接填入系列地址"
        }
    }

    private fun applyTarget(target: String, forceModeFromLink: Boolean = false) {
        if (target != chapterListUrl) clearChapterSelection()
        normalizingUrl = true
        urlInput.setText(target)
        urlInput.setSelection(target.length)
        normalizingUrl = false
        applyModeFromTarget(target, forceModeFromLink)
    }

    private fun applyModeFromTarget(target: String, forceSingle: Boolean = false) {
        if (target.contains("/novel/series/")) {
            seriesModeRadio.isChecked = true
        } else if ((forceSingle || !collectionMode) &&
            (target.contains("/novel/show.php") ||
                Regex("/novel/\\d+").containsMatchIn(target))
        ) {
            singleModeRadio.isChecked = true
        }
    }

    private fun extractPixivUrl(text: String): String? {
        val match = pixivLinkRegex.find(text)?.value ?: return null
        return match.trimEnd(
            '.', ',', ';', ':', '!', '?', ')', ']', '}', '"', '\'',
            '。', '，', '；', '：', '！', '？', '）', '】', '》', '”', '’'
        )
    }

    private fun pastePixivTarget() {
        val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
        val text = clipboard.primaryClip
            ?.getItemAt(0)
            ?.coerceToText(this)
            ?.toString()
            ?.trim()
            .orEmpty()
        if (text.isEmpty()) {
            toast("剪贴板为空")
            return
        }
        val target = extractPixivUrl(text)
        if (target == null) {
            if (text.matches(Regex("\\d+"))) {
                applyTarget(text)
                toast("已粘贴 ID")
            } else {
                toast("没有找到 Pixiv 链接")
            }
            return
        }
        applyTarget(target)
        toast(
            if (target.contains("/novel/series/")) "已识别系列链接"
            else "已识别单篇链接"
        )
    }

    private fun updateModeUi() {
        if (!::urlInput.isInitialized) return
        urlInput.hint = when {
            singleMode -> "粘贴分享文案，或输入单篇链接 / ID"
            collectionMode -> "粘贴任意一章的单篇链接，自动查找同系列"
            else -> "粘贴分享文案，或输入系列链接 / ID"
        }
        if (chapterSectionBuilt) {
            fetchChaptersButton.text = if (collectionMode) {
                "查找同系列篇目（可勾选下载）"
            } else {
                "获取章节列表（可选，可勾选下载）"
            }
        }
        updateChapterSectionVisibility()
    }

    private fun buildUi() {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.parseColor("#F5F6FA"))
            setPadding(dp(20), dp(14), dp(20), dp(14))
        }

        val modeRow = RadioGroup(this).apply {
            orientation = RadioGroup.HORIZONTAL
            setPadding(0, 0, 0, dp(6))
        }
        seriesModeRadio = RadioButton(this).apply {
            id = View.generateViewId()
            text = "下载系列"
            textSize = 14f
            isChecked = true
            setTextColor(Color.parseColor("#374151"))
        }
        singleModeRadio = RadioButton(this).apply {
            id = View.generateViewId()
            text = "下载单篇"
            textSize = 14f
            setTextColor(Color.parseColor("#374151"))
        }
        collectionModeRadio = RadioButton(this).apply {
            id = View.generateViewId()
            text = "合集"
            textSize = 14f
            setTextColor(Color.parseColor("#374151"))
        }
        modeRow.addView(seriesModeRadio)
        modeRow.addView(singleModeRadio)
        modeRow.addView(collectionModeRadio)
        modeRow.setOnCheckedChangeListener { _, checkedId ->
            singleMode = checkedId == singleModeRadio.id
            collectionMode = checkedId == collectionModeRadio.id
            clearChapterSelection()
            updateModeUi()
            prefs.edit()
                .putString(
                    "mode",
                    when {
                        singleMode -> "single"
                        collectionMode -> "collection"
                        else -> "series"
                    }
                )
                .apply()
        }
        val topRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        topRow.addView(modeRow, LinearLayout.LayoutParams(
            0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f
        ))
        topRow.addView(TextView(this).apply {
            text = "存储管理"
            textSize = 13f
            setTextColor(Color.parseColor("#4F6DF5"))
            setPadding(dp(10), dp(6), dp(2), dp(10))
            setOnClickListener { showStorageDialog() }
        })
        root.addView(topRow)

        urlInput = EditText(this).apply {
            hint = "https://www.pixiv.net/novel/series/123456"
            textSize = 15f
            isSingleLine = true
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            setPadding(dp(12), dp(10), dp(12), dp(10))
            background = fieldBackground()
            backgroundTintList = null
        }
        urlInput.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {}
            override fun afterTextChanged(s: Editable?) {
                if (normalizingUrl) return
                val raw = s?.toString() ?: return
                if (chapterListUrl.isNotEmpty() && raw.trim() != chapterListUrl &&
                    extractPixivUrl(raw) != chapterListUrl
                ) {
                    clearChapterSelection()
                }
                val extracted = extractPixivUrl(raw) ?: return
                if (extracted != raw) {
                    normalizingUrl = true
                    urlInput.setText(extracted)
                    urlInput.setSelection(extracted.length)
                    normalizingUrl = false
                }
                applyModeFromTarget(extracted)
            }
        })

        val urlRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
        }
        urlRow.addView(urlInput, LinearLayout.LayoutParams(0, dp(48), 1f))
        urlRow.addView(actionText("粘贴") { pastePixivTarget() })
        urlRow.addView(actionText("清除") {
            normalizingUrl = true
            urlInput.setText("")
            normalizingUrl = false
            clearChapterSelection()
            prefs.edit().remove("last_url").apply()
        })
        root.addView(urlRow, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(12) })

        buildAccountBar()
        root.addView(accountBar)
        buildCookieEditor()
        root.addView(cookieEditorGroup)
        root.addView(buildChapterSection())

        startButton = Button(this).apply {
            text = "开始下载并成书"
            textSize = 16f
            isAllCaps = false
            setTextColor(Color.WHITE)
            background = buttonBackground(Color.parseColor("#4F6DF5"))
            backgroundTintList = null
            stateListAnimator = null
            elevation = 0f
            setOnClickListener { startDownload() }
        }
        root.addView(startButton, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, dp(50)
        ))

        statusView = TextView(this).apply {
            text = "就绪"
            textSize = 12f
            setTextColor(Color.parseColor("#6B7280"))
            setPadding(0, dp(10), 0, dp(6))
        }
        root.addView(statusView)

        logScroll = ScrollView(this).apply {
            isFillViewport = true
            setPadding(dp(10), dp(8), dp(10), dp(8))
            background = GradientDrawable().apply {
                setColor(Color.WHITE)
                cornerRadius = dp(10).toFloat()
                setStroke(dp(1), Color.parseColor("#E5E7EB"))
            }
        }
        logView = TextView(this).apply {
            typeface = Typeface.MONOSPACE
            textSize = 10.5f
            setTextColor(Color.parseColor("#374151"))
            setTextIsSelectable(true)
        }
        logScroll.addView(logView, android.view.ViewGroup.LayoutParams(
            android.view.ViewGroup.LayoutParams.MATCH_PARENT,
            android.view.ViewGroup.LayoutParams.WRAP_CONTENT
        ))
        root.addView(logScroll, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, 0, 1f
        ))

        exportButton = Button(this).apply {
            text = "保存到手机"
            textSize = 15f
            isAllCaps = false
            setTextColor(Color.WHITE)
            background = buttonBackground(Color.parseColor("#4F6DF5"))
            backgroundTintList = null
            stateListAnimator = null
            elevation = 0f
            setOnClickListener { exportEpub() }
        }
        shareButton = Button(this).apply {
            text = "打开 / 分享"
            textSize = 15f
            isAllCaps = false
            setTextColor(Color.parseColor("#4F6DF5"))
            background = GradientDrawable().apply {
                setColor(Color.WHITE)
                cornerRadius = dp(14).toFloat()
                setStroke(dp(1), Color.parseColor("#4F6DF5"))
            }
            backgroundTintList = null
            stateListAnimator = null
            elevation = 0f
            setOnClickListener { shareEpub() }
        }
        actionRow = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            visibility = View.GONE
        }
        actionRow.addView(exportButton, LinearLayout.LayoutParams(0, dp(48), 1f).apply {
            rightMargin = dp(8)
        })
        actionRow.addView(shareButton, LinearLayout.LayoutParams(0, dp(48), 1f))
        root.addView(actionRow, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { topMargin = dp(10) })

        setContentView(root)
    }

    // ---------- 存储管理 ----------

    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQUEST_SAVE_EPUB) return
        val uri = data?.data
        // Activity 可能在文件选择器打开期间被系统回收；路径同时写入 prefs，
        // 重建后仍能完成导出，而不是静默留下 0 字节文件。
        val path = pendingExportPath ?: prefs.getString("pending_export", null)
        pendingExportPath = null
        prefs.edit().remove("pending_export").apply()
        if (resultCode != RESULT_OK || uri == null) return
        if (path.isNullOrEmpty()) {
            toast("保存失败：找不到要导出的文件")
            return
        }
        val file = File(path)
        if (!file.exists()) {
            toast("保存失败：EPUB 文件不存在")
            return
        }
        try {
            var copied = 0L
            val output = contentResolver.openOutputStream(uri)
            if (output == null) {
                toast("保存失败：无法写入所选位置")
                return
            }
            output.use { out ->
                file.inputStream().use { input -> copied = input.copyTo(out) }
            }
            if (copied <= 0L) {
                toast("保存失败：写入内容为空")
                return
            }
            toast("已保存到所选位置")
        } catch (e: Exception) {
            toast("保存失败：${e.message}")
        }
    }

    override fun onDestroy() {
        handler.removeCallbacks(pollRunnable)
        super.onDestroy()
    }

    companion object {
        internal const val REQUEST_SAVE_EPUB = 1001
    }

}
