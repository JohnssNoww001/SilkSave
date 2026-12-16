package com.snapsave.app.ui.theme

import android.app.Activity
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.material3.lightColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.runtime.SideEffect
import androidx.compose.runtime.staticCompositionLocalOf
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat

val LocalSilkPalette = staticCompositionLocalOf {
    silkPaletteFor("dark", 0xFF6366F1L)
}

@Composable
fun SilkTheme(
    theme: String = "dark",
    accentHex: Long = 0xFF6366F1L,
    content: @Composable () -> Unit
) {
    val palette = silkPaletteFor(theme, accentHex)
    val colorScheme = if (palette.isLight) {
        lightColorScheme(
            primary = palette.primary,
            onPrimary = Color.White,
            primaryContainer = palette.primary.copy(alpha = 0.14f),
            onPrimaryContainer = palette.primary,
            secondary = palette.cyan,
            onSecondary = Color.White,
            tertiary = palette.green,
            error = palette.rose,
            background = palette.bgBase,
            onBackground = palette.textMain,
            surface = palette.bgSurface,
            onSurface = palette.textMain,
            surfaceVariant = palette.bgCard,
            onSurfaceVariant = palette.textMuted,
            outline = palette.borderSubtle,
            outlineVariant = palette.borderSubtle
        )
    } else {
        darkColorScheme(
            primary = palette.primary,
            onPrimary = Color.White,
            primaryContainer = palette.primary.copy(alpha = 0.2f),
            onPrimaryContainer = Color(0xFFC7D2FE),
            secondary = palette.cyan,
            onSecondary = Color(0xFF062028),
            tertiary = palette.green,
            error = palette.rose,
            background = palette.bgBase,
            onBackground = palette.textMain,
            surface = palette.bgSurface,
            onSurface = palette.textMain,
            surfaceVariant = palette.bgCard,
            onSurfaceVariant = palette.textMuted,
            outline = palette.borderSubtle,
            outlineVariant = palette.borderSubtle
        )
    }

    val view = LocalView.current
    if (!view.isInEditMode) {
        SideEffect {
            val window = (view.context as? Activity)?.window ?: return@SideEffect
            WindowCompat.getInsetsController(window, view).apply {
                isAppearanceLightStatusBars = palette.isLight
                isAppearanceLightNavigationBars = palette.isLight
            }
        }
    }

    CompositionLocalProvider(LocalSilkPalette provides palette) {
        MaterialTheme(
            colorScheme = colorScheme,
            typography = Typography,
            content = content
        )
    }
}

@Composable
fun SnapSaveTheme(content: @Composable () -> Unit) {
    SilkTheme(content = content)
}
