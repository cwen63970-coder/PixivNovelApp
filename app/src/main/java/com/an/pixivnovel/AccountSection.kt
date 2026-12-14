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


internal fun MainActivity.buildAccountBar() {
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

    recheckCookieButton = actionText("重新检测") { recheckActiveCookie() }
    switchAccountButton = actionText("切换") { showAccountPicker() }
    addAccountButton = actionText("＋") { expandCookieEditor() }

    accountBar.addView(avatarView)
    accountBar.addView(infoGroup)
    accountBar.addView(recheckCookieButton)
    accountBar.addView(switchAccountButton)
    accountBar.addView(addAccountButton)
}

internal fun MainActivity.buildCookieEditor() {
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

internal fun MainActivity.checkCookie(recheck: Boolean = false) {
    if (taskRunning || checkingCookie || fetchingChapters || deleting) return
    val active = accounts.firstOrNull { it.userId == activeUserId } ?: accounts.firstOrNull()
    val cookie = if (recheck) {
        active?.cookie.orEmpty()
    } else {
        cookieInput.text.toString()
            .replace("\r", "")
            .replace("\n", "")
            .trim()
    }
    if (cookie.isEmpty()) {
        toast(if (recheck) "没有可检测的已保存 Cookie" else "请先粘贴 Cookie")
        return
    }

    checkingCookie = true
    checkCookieButton.isEnabled = false
    checkCookieButton.text = "检测中…"
    recheckCookieButton.isEnabled = false
    if (recheck) {
        toast("正在检测当前账号…")
    } else {
        cookieStatusView.visibility = View.VISIBLE
        cookieStatusView.setTextColor(Color.parseColor("#6B7280"))
        cookieStatusView.text = "正在检测 Cookie…"
    }
    startButton.isEnabled = false
    startButton.alpha = 0.6f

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
        postUi {
            checkingCookie = false
            checkCookieButton.isEnabled = true
            checkCookieButton.text = "检测并保存 Cookie"
            recheckCookieButton.isEnabled = true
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
                upsertAccount(
                    Account(
                        userId,
                        name,
                        avatar,
                        cookie,
                        System.currentTimeMillis(),
                        true
                    )
                )
                collapseCookieEditor()
                if (recheck) {
                    toast(if (name.isNotEmpty()) "Cookie 仍然有效：$name" else "Cookie 仍然有效")
                } else {
                    toast(if (name.isNotEmpty()) "Cookie 已保存：$name" else "Cookie 已保存")
                }
            } else {
                val error = obj?.optString("error").orEmpty().ifEmpty { "未知错误" }
                if (recheck) {
                    // 卡片上直接标出失效，用户不必打开编辑器才看得到。
                    markActiveCookieInvalid()
                    startButton.isEnabled = !taskRunning && !deleting
                    startButton.alpha = if (startButton.isEnabled) 1f else 0.6f
                    toast("当前账号 Cookie 已失效：$error")
                } else {
                    cookieStatusView.visibility = View.VISIBLE
                    cookieStatusView.setTextColor(Color.parseColor("#DC2626"))
                    cookieStatusView.text = "Cookie 无效：$error"
                    startButton.isEnabled = accounts.isEmpty() && !taskRunning && !deleting
                    startButton.alpha = if (startButton.isEnabled) 1f else 0.6f
                    toast("Cookie 无效")
                }
            }
        }
    }.start()
}

internal fun MainActivity.collapseCookieEditor() {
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
    startButton.isEnabled = !taskRunning && !deleting
    startButton.alpha = 1f
}

internal fun MainActivity.expandCookieEditor() {
    cookieInput.setText("")
    cookieStatusView.text = ""
    cookieStatusView.visibility = View.GONE
    cookieEditorGroup.visibility = View.VISIBLE
    accountBar.visibility = if (accounts.isNotEmpty()) View.VISIBLE else View.GONE
    cancelCookieButton.visibility = if (accounts.isNotEmpty()) View.VISIBLE else View.GONE
    // 正在编辑新 Cookie 时不需要“重新检测”旧账号。
    recheckCookieButton.visibility = View.GONE
    startButton.isEnabled = false
    startButton.alpha = 0.6f
    cookieInput.requestFocus()
}

internal fun MainActivity.recheckActiveCookie() {
    if (checkingCookie || taskRunning || fetchingChapters || deleting) return
    val active = accounts.firstOrNull { it.userId == activeUserId } ?: accounts.firstOrNull()
    if (active == null) {
        toast("没有已保存的 Cookie")
        return
    }
    // 用已保存的 Cookie 直接复检，不用重新打开编辑器粘贴。
    if (cookieInput.text.toString() != active.cookie) {
        cookieInput.setText(active.cookie)
    }
    checkCookie(recheck = true)
}

internal fun MainActivity.restoreActiveCookie() {
    val active = accounts.firstOrNull { it.userId == activeUserId } ?: accounts.firstOrNull()
    if (active != null) {
        cookieInput.setText(active.cookie)
    }
}

internal fun MainActivity.formatCookieCheckTime(value: Long): String {
    if (value <= 0L) return "尚未检测"
    return java.text.SimpleDateFormat(
        "MM-dd HH:mm",
        java.util.Locale.getDefault()
    ).format(java.util.Date(value))
}

internal fun MainActivity.markActiveCookieInvalid() {
    val index = accounts.indexOfFirst { it.userId == activeUserId }
    if (index >= 0) {
        accounts[index] = accounts[index].copy(
            lastCheckedAt = System.currentTimeMillis(),
            lastCheckOk = false
        )
        saveAccounts()
    }
    updateAccountBar()
}

internal fun MainActivity.markActiveCookieValid() {
    val index = accounts.indexOfFirst { it.userId == activeUserId }
    if (index >= 0) {
        accounts[index] = accounts[index].copy(
            lastCheckedAt = System.currentTimeMillis(),
            lastCheckOk = true
        )
        saveAccounts()
    }
    updateAccountBar()
}

internal fun MainActivity.updateAccountBar() {
    val active = accounts.firstOrNull { it.userId == activeUserId } ?: accounts.firstOrNull()
    if (active == null) {
        accountBar.visibility = View.GONE
        return
    }
    activeUserId = active.userId
    accountBar.visibility = View.VISIBLE
    accountNameView.text = active.name.ifEmpty { "用户 " + active.userId }
    val checkedAt = formatCookieCheckTime(active.lastCheckedAt)
    val accountCount = if (accounts.size > 1) " · 共 ${accounts.size} 个账号" else ""
    when {
        active.lastCheckedAt <= 0L -> {
            accountSubView.setTextColor(Color.parseColor("#6B7280"))
            accountSubView.text = "已保存 Cookie$accountCount\n尚未检测"
        }
        !active.lastCheckOk -> {
            accountSubView.setTextColor(Color.parseColor("#DC2626"))
            accountSubView.text =
                "Cookie 已失效，请点「重新检测」或重新粘贴\n上次检测：$checkedAt"
        }
        else -> {
            accountSubView.setTextColor(Color.parseColor("#059669"))
            accountSubView.text = "Cookie 有效$accountCount\n上次检测：$checkedAt"
        }
    }
    loadAvatar(active.avatar)
    recheckCookieButton.visibility = View.VISIBLE
    recheckCookieButton.isEnabled = !checkingCookie && !taskRunning && !deleting
    switchAccountButton.visibility = if (accounts.size > 1) View.VISIBLE else View.GONE
}

internal fun MainActivity.showAccountPicker() {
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

internal fun MainActivity.switchAccount(account: Account) {
    activeUserId = account.userId
    saveAccounts()
    cookieInput.setText(account.cookie)
    collapseCookieEditor()
    toast("已切换到 ${account.name.ifEmpty { account.userId }}")
}

internal fun MainActivity.loadAvatar(path: String) {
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

internal fun MainActivity.circlePlaceholder(): GradientDrawable = GradientDrawable().apply {
    shape = GradientDrawable.OVAL
    setColor(Color.parseColor("#E5E7EB"))
}

internal fun MainActivity.loadAccounts() {
    accounts.clear()
    val raw = prefs.getString("accounts_json", "") ?: ""
    if (raw.isNotEmpty()) {
        try {
            val array = JSONArray(raw)
            for (i in 0 until array.length()) {
                val obj = array.getJSONObject(i)
                val checkedAt = obj.optLong("lastCheckedAt", 0L)
                // 旧数据没有 lastCheckOk：有过检测时间就按上次成功处理。
                val checkOk = if (obj.has("lastCheckOk")) {
                    obj.optBoolean("lastCheckOk")
                } else {
                    checkedAt > 0L
                }
                accounts.add(
                    Account(
                        obj.optString("userId"),
                        obj.optString("name"),
                        obj.optString("avatar"),
                        obj.optString("cookie"),
                        checkedAt,
                        checkOk
                    )
                )
            }
        } catch (_: Exception) {
        }
    }
    activeUserId = prefs.getString("active_user_id", "") ?: ""
}

internal fun MainActivity.saveAccounts() {
    val array = JSONArray()
    for (account in accounts) {
        array.put(JSONObject().apply {
            put("userId", account.userId)
            put("name", account.name)
            put("avatar", account.avatar)
            put("cookie", account.cookie)
            put("lastCheckedAt", account.lastCheckedAt)
            put("lastCheckOk", account.lastCheckOk)
        })
    }
    prefs.edit()
        .putString("accounts_json", array.toString())
        .putString("active_user_id", activeUserId)
        .apply()
}

internal fun MainActivity.upsertAccount(account: Account) {
    accounts.removeAll {
        it.userId == account.userId ||
            it.cookie == account.cookie ||
            (account.name.isNotEmpty() && it.name == account.name && it.userId == it.name)
    }
    accounts.add(0, account)
    activeUserId = account.userId
    saveAccounts()
}
