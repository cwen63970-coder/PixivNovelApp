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


internal fun MainActivity.actionText(label: String, onClick: () -> Unit): TextView {
    return TextView(this).apply {
        text = label
        textSize = 13f
        setTextColor(Color.parseColor("#4F6DF5"))
        setPadding(dp(10), dp(8), dp(6), dp(8))
        setOnClickListener { onClick() }
    }
}

internal fun MainActivity.fieldBackground(): GradientDrawable = GradientDrawable().apply {
    setColor(Color.WHITE)
    cornerRadius = dp(12).toFloat()
    setStroke(dp(1), Color.parseColor("#D1D5DB"))
}

internal fun MainActivity.buttonBackground(color: Int): GradientDrawable = GradientDrawable().apply {
    setColor(color)
    cornerRadius = dp(14).toFloat()
}

internal fun MainActivity.dp(value: Int): Int =
    (value * resources.displayMetrics.density).toInt()

internal fun MainActivity.toast(message: String) {
    Toast.makeText(this, message, Toast.LENGTH_SHORT).show()
}

/** 回主线程更新界面；Activity 已销毁时丢弃，避免 BadTokenException。 */
internal fun MainActivity.postUi(block: () -> Unit) {
    handler.post {
        if (isFinishing || isDestroyed) return@post
        block()
    }
}
