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


internal fun MainActivity.exportEpub() {
    val path = epubPath ?: return
    exportFile(File(path))
}

internal fun MainActivity.exportFile(file: File) {
    if (!file.exists()) {
        toast("EPUB 文件不存在")
        return
    }
    pendingExportPath = file.absolutePath
    prefs.edit().putString("pending_export", file.absolutePath).apply()
    val intent = Intent(Intent.ACTION_CREATE_DOCUMENT).apply {
        addCategory(Intent.CATEGORY_OPENABLE)
        type = "application/epub+zip"
        putExtra(Intent.EXTRA_TITLE, file.name)
    }
    @Suppress("DEPRECATION")
    startActivityForResult(intent, MainActivity.REQUEST_SAVE_EPUB)
}

@Suppress("DEPRECATION")

internal fun MainActivity.shareEpub() {
    val path = epubPath ?: return
    shareFile(File(path))
}

internal fun MainActivity.shareFile(file: File) {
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
