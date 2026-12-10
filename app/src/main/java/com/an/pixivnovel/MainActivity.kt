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
import android.view.WindowManager
import android.widget.Button
import android.widget.EditText
import android.widget.ImageView
import android.widget.LinearLayout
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

    private data class Account(
        val userId: String,
        val name: String,
        val avatar: String,
        val cookie: String
    )

    private lateinit var prefs: SharedPreferences
    private val accounts = mutableListOf<Account>()
    private var activeUserId = ""

    private lateinit var urlInput: EditText
    private lateinit var cookieInput: EditText
    private lateinit var startButton: Button
    private lateinit var checkCookieButton: Button
    private lateinit var shareButton: Button
    private lateinit var exportButton: Button
    private lateinit var actionRow: LinearLayout
    private lateinit var logView: TextView
    private lateinit var logScroll: ScrollView
    private lateinit var statusView: TextView
    private lateinit var seriesModeRadio: RadioButton
    private lateinit var singleModeRadio: RadioButton
    private var singleMode = false
    private var normalizingUrl = false

    private val pixivLinkRegex = Regex(
        """(?:https?://)?(?:www\.)?pixiv\.net/novel/\S+""",
        RegexOption.IGNORE_CASE
    )

    private lateinit var accountBar: LinearLayout
    private lateinit var avatarView: ImageView
    private lateinit var accountNameView: TextView
    private lateinit var accountSubView: TextView
    private lateinit var switchAccountButton: TextView
    private lateinit var addAccountButton: TextView
    private lateinit var cookieEditorGroup: LinearLayout
    private lateinit var cookieStatusView: TextView
    private lateinit var cancelCookieButton: TextView

    private lateinit var workDir: File
    private var currentLogFile: File? = null
    private val handler = Handler(Looper.getMainLooper())
    private val pollRunnable = Runnable { refreshLog() }
    private var taskRunning = false
    private var checkingCookie = false
    private var epubPath: String? = null
    private var lastLogText = ""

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

        val savedSingle = prefs.getBoolean("single_mode", false)
        if (savedSingle) singleModeRadio.isChecked = true else seriesModeRadio.isChecked = true
        singleMode = savedSingle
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
                handler.postDelayed({ checkCookie() }, 800)
            }
        }

        handleIntent(intent)

        if (intent?.getBooleanExtra("force_check", false) == true) {
            handler.postDelayed({ checkCookie() }, 800)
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
        applyTarget(target)
        statusView.text = if (singleMode) "已从链接填入单篇地址" else "已从链接填入系列地址"
    }

    private fun applyTarget(target: String) {
        normalizingUrl = true
        urlInput.setText(target)
        urlInput.setSelection(target.length)
        normalizingUrl = false
        applyModeFromTarget(target)
    }

    private fun applyModeFromTarget(target: String) {
        if (target.contains("/novel/series/")) {
            seriesModeRadio.isChecked = true
        } else if (target.contains("/novel/show.php") ||
            Regex("/novel/\\d+").containsMatchIn(target)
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
        urlInput.hint = if (singleMode) {
            "粘贴分享文案，或输入单篇链接 / ID"
        } else {
            "粘贴分享文案，或输入系列链接 / ID"
        }
    }

    private fun buildUi() {
        val root = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setBackgroundColor(Color.parseColor("#F5F6FA"))
            setPadding(dp(20), dp(14), dp(20), dp(14))
        }

        root.addView(TextView(this).apply {
            text = "Pixiv 小说 → EPUB"
            textSize = 22f
            setTextColor(Color.parseColor("#111827"))
            setTypeface(typeface, Typeface.BOLD)
        })

        root.addView(TextView(this).apply {
            text = "输入系列或单篇地址，自动下载正文与插图并生成 EPUB。\n下载期间请保持应用在前台。"
            textSize = 12f
            setTextColor(Color.parseColor("#6B7280"))
            setPadding(0, dp(4), 0, dp(8))
        })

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
        modeRow.addView(seriesModeRadio)
        modeRow.addView(singleModeRadio)
        modeRow.setOnCheckedChangeListener { _, checkedId ->
            singleMode = checkedId == singleModeRadio.id
            updateModeUi()
            prefs.edit()
                .putBoolean("single_mode", singleMode)
                .apply()
        }
        root.addView(modeRow)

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
            prefs.edit().remove("last_url").apply()
        })
        root.addView(urlRow, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply { bottomMargin = dp(12) })

        buildAccountBar()
        root.addView(accountBar)
        buildCookieEditor()
        root.addView(cookieEditorGroup)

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

    private fun buildAccountBar() {
        accountBar = LinearLayout(this).apply {
            orientation = LinearLayout.HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            visibility = View.GONE
            setPadding(0, dp(2), 0, dp(10))
        }
        avatarView = ImageView(this).apply {
            layoutParams = LinearLayout.LayoutParams(dp(46), dp(46)).apply {
                rightMargin = dp(12)
            }
            scaleType = ImageView.ScaleType.CENTER_CROP
            setImageDrawable(circlePlaceholder())
        }
        val infoGroup = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            layoutParams = LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f)
        }
        accountNameView = TextView(this).apply {
            textSize = 14f
            setTextColor(Color.parseColor("#111827"))
            setTypeface(typeface, Typeface.BOLD)
        }
        accountSubView = TextView(this).apply {
            textSize = 11f
            setTextColor(Color.parseColor("#059669"))
            text = "已保存 Cookie"
        }
        infoGroup.addView(accountNameView)
        infoGroup.addView(accountSubView)

        switchAccountButton = actionText("切换") { showAccountPicker() }
        addAccountButton = actionText("＋") { expandCookieEditor() }

        accountBar.addView(avatarView)
        accountBar.addView(infoGroup)
        accountBar.addView(switchAccountButton)
        accountBar.addView(addAccountButton)
    }

    private fun buildCookieEditor() {
        cookieEditorGroup = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
        }

        cookieEditorGroup.addView(TextView(this).apply {
            text = "登录 Cookie（受限作品必填）"
            textSize = 13f
            setTextColor(Color.parseColor("#374151"))
            setPadding(0, 0, 0, dp(6))
        })

        cookieInput = EditText(this).apply {
            hint = "粘贴 Cookie：可用 Cookie-Editor 导出 Header String，或 F12 选 www.pixiv.net 请求复制 Cookie"
            textSize = 12f
            minLines = 2
            maxLines = 4
            gravity = Gravity.TOP
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE
            setPadding(dp(12), dp(10), dp(12), dp(10))
            background = fieldBackground()
            backgroundTintList = null
        }
        cookieInput.minHeight = dp(76)
        cookieEditorGroup.addView(cookieInput, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT
        ).apply {
            bottomMargin = dp(4)
        })
        cookieInput.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) {}
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) {
                prefs.edit()
                    .putString("cookie", s?.toString() ?: "")
                    .apply()
            }

            override fun afterTextChanged(s: Editable?) {}
        })

        cookieEditorGroup.addView(TextView(this).apply {
            text = "Cookie 会过期；出现 401 时重新复制即可。"
            textSize = 11f
            setTextColor(Color.parseColor("#9CA3AF"))
            setPadding(0, 0, 0, dp(10))
        })

        checkCookieButton = Button(this).apply {
            text = "检测并保存 Cookie"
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
            setOnClickListener { checkCookie() }
        }
        cookieEditorGroup.addView(checkCookieButton, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, dp(44)
        ).apply { bottomMargin = dp(10) })

        cookieStatusView = TextView(this).apply {
            textSize = 12f
            setTextColor(Color.parseColor("#6B7280"))
            visibility = View.GONE
            setPadding(0, 0, 0, dp(4))
        }
        cookieEditorGroup.addView(cookieStatusView)

        cancelCookieButton = TextView(this).apply {
            text = "取消编辑"
            textSize = 12f
            gravity = Gravity.CENTER
            setTextColor(Color.parseColor("#6B7280"))
            setPadding(0, dp(8), 0, 0)
            visibility = View.GONE
            setOnClickListener {
                restoreActiveCookie()
                collapseCookieEditor()
            }
        }
        cookieEditorGroup.addView(cancelCookieButton)
    }

    private fun checkCookie() {
        if (taskRunning || checkingCookie) return
        val cookie = cookieInput.text.toString()
            .replace("\r", "")
            .replace("\n", "")
            .trim()
        if (cookie.isEmpty()) {
            toast("请先粘贴 Cookie")
            return
        }

        checkingCookie = true
        checkCookieButton.isEnabled = false
        checkCookieButton.text = "检测中…"
        startButton.isEnabled = false
        startButton.alpha = 0.6f
        cookieStatusView.visibility = View.VISIBLE
        cookieStatusView.setTextColor(Color.parseColor("#6B7280"))
        cookieStatusView.text = "正在检测 Cookie…"

        Thread {
            val outcome = try {
                val bridge = Python.getInstance().getModule("app_bridge")
                bridge.callAttr(
                    "check_cookie",
                    cookie,
                    workDir.absolutePath,
                    File(workDir, "cookie-check.log").absolutePath
                ).toString()
            } catch (t: Throwable) {
                JSONObject()
                    .put("ok", false)
                    .put("error", t.message ?: t.toString())
                    .toString()
            }
            handler.post {
                checkingCookie = false
                checkCookieButton.isEnabled = true
                checkCookieButton.text = "检测并保存 Cookie"
                val obj = try {
                    JSONObject(outcome)
                } catch (e: Exception) {
                    null
                }
                if (obj != null && obj.optBoolean("ok")) {
                    val name = obj.optString("name")
                    var userId = obj.optString("userId")
                    if (userId.isEmpty()) userId = name
                    if (userId.isEmpty()) userId = "account-" + System.currentTimeMillis()
                    val avatar = obj.optString("avatar")
                    upsertAccount(Account(userId, name, avatar, cookie))
                    collapseCookieEditor()
                    toast(if (name.isNotEmpty()) "Cookie 已保存：$name" else "Cookie 已保存")
                } else {
                    val error = obj?.optString("error").orEmpty().ifEmpty { "未知错误" }
                    cookieStatusView.visibility = View.VISIBLE
                    cookieStatusView.setTextColor(Color.parseColor("#DC2626"))
                    cookieStatusView.text = "Cookie 无效：$error"
                    startButton.isEnabled = accounts.isEmpty() && !taskRunning
                    startButton.alpha = if (startButton.isEnabled) 1f else 0.6f
                    toast("Cookie 无效")
                }
            }
        }.start()
    }

    private fun collapseCookieEditor() {
        cookieEditorGroup.visibility = View.GONE
        cookieStatusView.text = ""
        cookieStatusView.visibility = View.GONE
        cancelCookieButton.visibility = View.GONE
        if (accounts.isNotEmpty()) {
            accountBar.visibility = View.VISIBLE
            updateAccountBar()
        } else {
            accountBar.visibility = View.GONE
        }
        startButton.isEnabled = !taskRunning
        startButton.alpha = 1f
    }

    private fun expandCookieEditor() {
        cookieInput.setText("")
        cookieStatusView.text = ""
        cookieStatusView.visibility = View.GONE
        cookieEditorGroup.visibility = View.VISIBLE
        accountBar.visibility = if (accounts.isNotEmpty()) View.VISIBLE else View.GONE
        cancelCookieButton.visibility = if (accounts.isNotEmpty()) View.VISIBLE else View.GONE
        startButton.isEnabled = false
        startButton.alpha = 0.6f
        cookieInput.requestFocus()
    }

    private fun restoreActiveCookie() {
        val active = accounts.firstOrNull { it.userId == activeUserId } ?: accounts.firstOrNull()
        if (active != null) {
            cookieInput.setText(active.cookie)
        }
    }

    private fun updateAccountBar() {
        val active = accounts.firstOrNull { it.userId == activeUserId } ?: accounts.firstOrNull()
        if (active == null) {
            accountBar.visibility = View.GONE
            return
        }
        activeUserId = active.userId
        accountBar.visibility = View.VISIBLE
        accountNameView.text = active.name.ifEmpty { "用户 " + active.userId }
        accountSubView.text = if (accounts.size > 1) {
            "已保存 Cookie · 共 ${accounts.size} 个账号"
        } else {
            "已保存 Cookie"
        }
        loadAvatar(active.avatar)
        switchAccountButton.visibility = if (accounts.size > 1) View.VISIBLE else View.GONE
    }

    private fun showAccountPicker() {
        if (accounts.isEmpty()) return
        val labels = accounts.map { account ->
            val prefix = if (account.userId == activeUserId) "✓ " else ""
            prefix + account.name.ifEmpty { account.userId }
        }.toTypedArray()
        AlertDialog.Builder(this)
            .setTitle("切换已保存的 Cookie")
            .setItems(labels) { _, which -> switchAccount(accounts[which]) }
            .setNegativeButton("取消", null)
            .show()
    }

    private fun switchAccount(account: Account) {
        activeUserId = account.userId
        saveAccounts()
        cookieInput.setText(account.cookie)
        collapseCookieEditor()
        toast("已切换到 ${account.name.ifEmpty { account.userId }}")
    }

    private fun loadAvatar(path: String) {
        val bitmap = try {
            if (path.isNotEmpty()) BitmapFactory.decodeFile(path) else null
        } catch (e: Exception) {
            null
        }
        if (bitmap != null) {
            val drawable = RoundedBitmapDrawableFactory.create(resources, bitmap)
            drawable.isCircular = true
            avatarView.setImageDrawable(drawable)
        } else {
            avatarView.setImageDrawable(circlePlaceholder())
        }
    }

    private fun circlePlaceholder(): GradientDrawable = GradientDrawable().apply {
        shape = GradientDrawable.OVAL
        setColor(Color.parseColor("#E5E7EB"))
    }

    private fun loadAccounts() {
        accounts.clear()
        val raw = prefs.getString("accounts_json", "") ?: ""
        if (raw.isNotEmpty()) {
            try {
                val array = JSONArray(raw)
                for (i in 0 until array.length()) {
                    val obj = array.getJSONObject(i)
                    accounts.add(
                        Account(
                            obj.optString("userId"),
                            obj.optString("name"),
                            obj.optString("avatar"),
                            obj.optString("cookie")
                        )
                    )
                }
            } catch (_: Exception) {
            }
        }
        activeUserId = prefs.getString("active_user_id", "") ?: ""
    }

    private fun saveAccounts() {
        val array = JSONArray()
        for (account in accounts) {
            array.put(JSONObject().apply {
                put("userId", account.userId)
                put("name", account.name)
                put("avatar", account.avatar)
                put("cookie", account.cookie)
            })
        }
        prefs.edit()
            .putString("accounts_json", array.toString())
            .putString("active_user_id", activeUserId)
            .apply()
    }

    private fun upsertAccount(account: Account) {
        accounts.removeAll {
            it.userId == account.userId ||
                it.cookie == account.cookie ||
                (account.name.isNotEmpty() && it.name == account.name && it.userId == it.name)
        }
        accounts.add(0, account)
        activeUserId = account.userId
        saveAccounts()
    }

    private fun startDownload() {
        if (taskRunning || checkingCookie) return

        val url = urlInput.text.toString().trim()
        if (url.isEmpty()) {
            toast(if (singleMode) "请输入 Pixiv 单篇网址或 ID" else "请输入 Pixiv 系列网址或 ID")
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
        startButton.isEnabled = false
        startButton.alpha = 0.6f
        checkCookieButton.isEnabled = false
        statusView.setTextColor(Color.parseColor("#6B7280"))
        statusView.text = "正在启动 Python 运行时…"
        window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)

        handler.postDelayed(pollRunnable, 600)

        Thread {
            val outcome = try {
                val bridge = Python.getInstance().getModule("app_bridge")
                if (singleMode) {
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
                        logFile.absolutePath
                    ).toString()
                }
            } catch (t: Throwable) {
                JSONObject()
                    .put("ok", false)
                    .put("error", t.message ?: t.toString())
                    .toString()
            }
            handler.post { finishTask(outcome) }
        }.start()
    }

    private fun finishTask(outcome: String) {
        taskRunning = false
        handler.removeCallbacks(pollRunnable)
        refreshLog()
        window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        startButton.isEnabled = true
        startButton.alpha = 1f
        checkCookieButton.isEnabled = true

        val obj = try {
            JSONObject(outcome)
        } catch (e: Exception) {
            null
        }

        if (obj != null && obj.optBoolean("ok")) {
            epubPath = obj.optString("epub")
            val title = obj.optString("title")
            statusView.setTextColor(Color.parseColor("#059669"))
            statusView.text = "完成：$title"
            actionRow.visibility = View.VISIBLE
            toast("EPUB 已生成")
        } else {
            val error = obj?.optString("error").orEmpty().ifEmpty { "未知错误" }
            statusView.setTextColor(Color.parseColor("#DC2626"))
            statusView.text = "失败：$error"
            toast("任务失败，请查看运行日志")
        }
    }

    private fun refreshLog() {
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

    private fun readTail(file: File, maxBytes: Int): String {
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

    private fun exportEpub() {
        val path = epubPath ?: return
        val file = File(path)
        if (!file.exists()) {
            toast("EPUB 文件不存在")
            return
        }
        val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "application/epub+zip"
            putExtra(Intent.EXTRA_TITLE, file.name)
        }
        @Suppress("DEPRECATION")
        startActivityForResult(intent, REQUEST_SAVE_EPUB)
    }

    @Suppress("DEPRECATION")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode != REQUEST_SAVE_EPUB || resultCode != RESULT_OK) return
        val uri = data?.data ?: return
        val path = epubPath ?: return
        try {
            contentResolver.openOutputStream(uri)?.use { output ->
                File(path).inputStream().use { input -> input.copyTo(output) }
            }
            toast("已保存到所选位置")
        } catch (e: Exception) {
            toast("保存失败：${e.message}")
        }
    }

    private fun shareEpub() {
        val path = epubPath ?: return
        val file = File(path)
        if (!file.exists()) {
            toast("EPUB 文件不存在")
            return
        }
        val uri = FileProvider.getUriForFile(this, "$packageName.fileprovider", file)
        val intent = Intent(Intent.ACTION_SEND).apply {
            type = "application/epub+zip"
            putExtra(Intent.EXTRA_STREAM, uri)
            putExtra(Intent.EXTRA_TITLE, file.name)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        startActivity(Intent.createChooser(intent, "用其他应用打开或分享"))
    }

    private fun pruneOldLogs() {
        try {
            workDir.listFiles { f -> f.name.startsWith("run-") && f.name.endsWith(".log") }
                ?.sortedByDescending { it.lastModified() }
                ?.drop(4)
                ?.forEach { it.delete() }
        } catch (_: Exception) {
        }
    }

    private fun actionText(label: String, onClick: () -> Unit): TextView {
        return TextView(this).apply {
            text = label
            textSize = 13f
            setTextColor(Color.parseColor("#4F6DF5"))
            setPadding(dp(10), dp(8), dp(6), dp(8))
            setOnClickListener { onClick() }
        }
    }

    private fun fieldBackground(): GradientDrawable = GradientDrawable().apply {
        setColor(Color.WHITE)
        cornerRadius = dp(12).toFloat()
        setStroke(dp(1), Color.parseColor("#D1D5DB"))
    }

    private fun buttonBackground(color: Int): GradientDrawable = GradientDrawable().apply {
        setColor(color)
        cornerRadius = dp(14).toFloat()
    }

    private fun dp(value: Int): Int =
        (value * resources.displayMetrics.density).toInt()

    private fun toast(message: String) {
        Toast.makeText(this, message, Toast.LENGTH_SHORT).show()
    }

    override fun onDestroy() {
        handler.removeCallbacks(pollRunnable)
        super.onDestroy()
    }

    companion object {
        private const val REQUEST_SAVE_EPUB = 1001
    }
}
