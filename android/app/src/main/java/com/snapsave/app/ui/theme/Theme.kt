package com.snapsave.app.ui.theme

import android.app.Activity
import androidx.compose.foundation.isSystemInDarkTheme
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.darkColorScheme
import androidx.compose.runtime.Composable
import androidx.compose.runtime.SideEffect
import androidx.compose.ui.graphics.toArgb
import androidx.compose.ui.platform.LocalView
import androidx.core.view.WindowCompat

private val DarkColorScheme = darkColorScheme(
    primary = Purple40,
    onPrimary = OnDarkSurface,
    primaryContainer = Purple20,
    onPrimaryContainer = PurpleLight,
    secondary = Purple80,
    onSecondary = DarkBackground,
    secondaryContainer = PurpleDark,
    onSecondaryContainer = PurpleLight,
    tertiary = Teal80,
    onTertiary = DarkBackground,
    tertiaryContainer = Teal40,
    onTertiaryContainer = Teal80,
    error = ErrorRed,
    onError = DarkBackground,
    errorContainer = ErrorRed.copy(alpha = 0.3f),
    onErrorContainer = ErrorRed,
    background = DarkBackground,
    onBackground = OnDarkSurface,
    surface = DarkSurface,
    onSurface = OnDarkSurface,
    surfaceVariant = DarkSurfaceVariant,
    onSurfaceVariant = OnDarkSurfaceVariant,
    outline = OnDarkSurfaceVariant.copy(alpha = 0.5f),
    outlineVariant = DarkSurfaceVariant,
    inverseSurface = OnDarkSurface,
    inverseOnSurface = DarkBackground,
    inversePrimary = Purple20,
    surfaceTint = Purple40
)

@Composable
fun SnapSaveTheme(
    content: @Composable () -> Unit
) {
    val colorScheme = DarkColorScheme

    val view = LocalView.current
    if (!view.isInEditMode) {
        SideEffect {
            val window = (view.context as Activity).window
            window.statusBarColor = DarkBackground.toArgb()
            window.navigationBarColor = DarkSurface.toArgb()
            WindowCompat.getInsetsController(window, view).apply {
                isAppearanceLightStatusBars = false
                isAppearanceLightNavigationBars = false
            }
        }
    }

    MaterialTheme(
        colorScheme = colorScheme,
        typography = Typography,
        content = content
    )
}
