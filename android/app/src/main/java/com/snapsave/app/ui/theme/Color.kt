package com.snapsave.app.ui.theme

import androidx.compose.runtime.Immutable
import androidx.compose.ui.graphics.Color

// SILK Brand & Accent Tokens (mirrors Desktop Workstation palette)
val SilkIndigo = Color(0xFF6366F1)
val SilkCyan = Color(0xFF06B6D4)
val SilkEmerald = Color(0xFF10B981)
val SilkGold = Color(0xFFF59E0B)
val SilkRose = Color(0xFFF43F5E)
val SilkViolet = Color(0xFF8B5CF6)
val SilkPink = Color(0xFFEC4899)
val SilkBlue = Color(0xFF3B82F6)

val SilkAccentOptions = listOf(
    0xFF6366F1L,
    0xFF06B6D4L,
    0xFF10B981L,
    0xFFF59E0BL,
    0xFFF43F5EL,
    0xFF8B5CF6L,
    0xFFEC4899L,
    0xFF3B82F6L
)

// Backwards-compatible aliases used in existing helpers
val SuccessGreen = SilkEmerald
val ErrorRed = SilkRose
val WarningOrange = SilkGold
val InfoBlue = SilkCyan

// Platform brand colors
val TikTokColor = Color(0xFF00F2FE)
val InstagramColor = Color(0xFFE1306C)
val FacebookColor = Color(0xFF1877F2)
val TwitterColor = Color(0xFFE2E8F0)
val PinterestColor = Color(0xFFE60023)
val RedditColor = Color(0xFFFF4500)
val YouTubeColor = Color(0xFFFF0000)

@Immutable
data class SilkPalette(
    val isLight: Boolean,
    val bgBase: Color,
    val bgSurface: Color,
    val bgCard: Color,
    val bgInput: Color,
    val borderSubtle: Color,
    val textMain: Color,
    val textMuted: Color,
    val textDim: Color,
    val primary: Color,
    val cyan: Color,
    val green: Color,
    val gold: Color,
    val rose: Color,
    val isAurora: Boolean = false
)

fun silkPaletteFor(theme: String, accentHex: Long): SilkPalette {
    val accent = Color(accentHex)
    return when (theme) {
        "light" -> SilkPalette(
            isLight = true,
            bgBase = Color(0xFFF1F5F9),
            bgSurface = Color(0xFFFFFFFF),
            bgCard = Color(0xFFF8FAFC),
            bgInput = Color(0xFFFFFFFF),
            borderSubtle = Color(0x1A0F172A),
            textMain = Color(0xFF0F172A),
            textMuted = Color(0xFF475569),
            textDim = Color(0xFF94A3B8),
            primary = accent,
            cyan = Color(0xFF0891B2),
            green = Color(0xFF059669),
            gold = Color(0xFFD97706),
            rose = Color(0xFFE11D48)
        )
        "midnight" -> SilkPalette(
            isLight = false,
            bgBase = Color(0xFF05050A),
            bgSurface = Color(0xFF0A0A12),
            bgCard = Color(0xFF10101C),
            bgInput = Color(0xFF080814),
            borderSubtle = Color(0x12FFFFFF),
            textMain = Color(0xFFE2E8F0),
            textMuted = Color(0xFF94A3B8),
            textDim = Color(0xFF64748B),
            primary = accent,
            cyan = SilkCyan,
            green = SilkEmerald,
            gold = SilkGold,
            rose = SilkRose
        )
        "aurora" -> SilkPalette(
            isLight = false,
            bgBase = Color(0xFF0B0B10),
            bgSurface = Color(0xFF12121A),
            bgCard = Color(0xFF181824),
            bgInput = Color(0xFF151520),
            borderSubtle = Color(0x16FFFFFF),
            textMain = Color(0xFFF8FAFC),
            textMuted = Color(0xFF94A3B8),
            textDim = Color(0xFF64748B),
            primary = accent,
            cyan = SilkCyan,
            green = SilkEmerald,
            gold = SilkGold,
            rose = SilkRose,
            isAurora = true
        )
        else -> SilkPalette(
            isLight = false,
            bgBase = Color(0xFF0B0B10),
            bgSurface = Color(0xFF12121A),
            bgCard = Color(0xFF181824),
            bgInput = Color(0xFF151520),
            borderSubtle = Color(0x14FFFFFF),
            textMain = Color(0xFFF8FAFC),
            textMuted = Color(0xFF94A3B8),
            textDim = Color(0xFF64748B),
            primary = accent,
            cyan = SilkCyan,
            green = SilkEmerald,
            gold = SilkGold,
            rose = SilkRose
        )
    }
}
