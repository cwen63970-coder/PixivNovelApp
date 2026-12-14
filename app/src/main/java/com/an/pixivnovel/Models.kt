package com.an.pixivnovel

internal data class Account(
    val userId: String,
    val name: String,
    val avatar: String,
    val cookie: String,
    val lastCheckedAt: Long = 0L,
    val lastCheckOk: Boolean = false
)

internal data class ChapterItem(
    val position: Int,
    val id: String,
    val title: String,
    val wordCount: Long,
    var downloaded: Boolean,
    var checked: Boolean = true
)
