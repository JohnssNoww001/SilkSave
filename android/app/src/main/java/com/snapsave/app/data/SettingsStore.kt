package com.snapsave.app.data

import android.content.Context
import android.content.SharedPreferences
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow

data class SilkSettings(
    val theme: String = "dark",            // "dark" | "midnight" | "aurora" | "light"
    val accentHex: Long = 0xFF6366F1L,
    val maxConcurrent: Int = 2,            // 1..4
    val speedLimitKbps: Int = 0,           // 0 = unlimited
    val retries: Int = 3,                  // 1..10
    val proxyUrl: String = "",
    val cookiesHeader: String = "",
    val autoClipboard: Boolean = false,
    val defaultSaveToVault: Boolean = false,
    val shredOriginalOnVault: Boolean = true,
    val vaultAutoLockMins: Int = 5,        // 0 = never
    val biometricEnabled: Boolean = false,
    val firstRunDone: Boolean = false
)

object SettingsStore {
    private const val PREF_NAME = "silk_settings_v1"
    private var prefs: SharedPreferences? = null

    private val _state = MutableStateFlow(SilkSettings())
    val state: StateFlow<SilkSettings> = _state.asStateFlow()

    fun init(context: Context) {
        if (prefs != null) return
        val p = context.applicationContext.getSharedPreferences(PREF_NAME, Context.MODE_PRIVATE)
        prefs = p
        _state.value = readFrom(p)
    }

    private fun readFrom(p: SharedPreferences): SilkSettings = SilkSettings(
        theme = p.getString("theme", "dark") ?: "dark",
        accentHex = p.getLong("accentHex", 0xFF6366F1L),
        maxConcurrent = p.getInt("maxConcurrent", 2).coerceIn(1, 4),
        speedLimitKbps = p.getInt("speedLimitKbps", 0).coerceAtLeast(0),
        retries = p.getInt("retries", 3).coerceIn(1, 10),
        proxyUrl = p.getString("proxyUrl", "") ?: "",
        cookiesHeader = p.getString("cookiesHeader", "") ?: "",
        autoClipboard = p.getBoolean("autoClipboard", false),
        defaultSaveToVault = p.getBoolean("defaultSaveToVault", false),
        shredOriginalOnVault = p.getBoolean("shredOriginalOnVault", true),
        vaultAutoLockMins = p.getInt("vaultAutoLockMins", 5),
        biometricEnabled = p.getBoolean("biometricEnabled", false),
        firstRunDone = p.getBoolean("firstRunDone", false)
    )

    fun update(context: Context, transform: (SilkSettings) -> SilkSettings) {
        init(context)
        val p = prefs ?: return
        val next = transform(_state.value)
        _state.value = next
        p.edit()
            .putString("theme", next.theme)
            .putLong("accentHex", next.accentHex)
            .putInt("maxConcurrent", next.maxConcurrent.coerceIn(1, 4))
            .putInt("speedLimitKbps", next.speedLimitKbps.coerceAtLeast(0))
            .putInt("retries", next.retries.coerceIn(1, 10))
            .putString("proxyUrl", next.proxyUrl)
            .putString("cookiesHeader", next.cookiesHeader)
            .putBoolean("autoClipboard", next.autoClipboard)
            .putBoolean("defaultSaveToVault", next.defaultSaveToVault)
            .putBoolean("shredOriginalOnVault", next.shredOriginalOnVault)
            .putInt("vaultAutoLockMins", next.vaultAutoLockMins)
            .putBoolean("biometricEnabled", next.biometricEnabled)
            .putBoolean("firstRunDone", next.firstRunDone)
            .apply()
    }
}
