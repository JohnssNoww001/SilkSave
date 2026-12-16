package com.snapsave.app.ui.components

import androidx.compose.animation.animateColorAsState
import androidx.compose.animation.core.FastOutSlowInEasing
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.tween
import androidx.compose.foundation.BorderStroke
import androidx.compose.foundation.Canvas
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ColumnScope
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.rounded.Check
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.geometry.CornerRadius
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.drawscope.withTransform
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.snapsave.app.ui.theme.LocalSilkPalette

/**
 * Hardware-composited flat card with subtle 1dp hairline border.
 * Avoids software shadowElevation layers so LazyColumn scrolling stays locked at 60/120 FPS.
 */
@Composable
fun SilkCard(
    modifier: Modifier = Modifier,
    accentBorder: Color? = null,
    backgroundColor: Color? = null,
    contentPadding: PaddingValues = PaddingValues(16.dp),
    onClick: (() -> Unit)? = null,
    content: @Composable ColumnScope.() -> Unit
) {
    val p = LocalSilkPalette.current
    val shape = RoundedCornerShape(16.dp)
    Surface(
        modifier = modifier
            .fillMaxWidth()
            .then(if (onClick != null) Modifier.clip(shape).clickable(onClick = onClick) else Modifier),
        shape = shape,
        color = backgroundColor ?: p.bgSurface,
        border = BorderStroke(1.dp, accentBorder ?: p.borderSubtle),
        tonalElevation = 0.dp,
        shadowElevation = 0.dp
    ) {
        Column(modifier = Modifier.padding(contentPadding), content = content)
    }
}

/**
 * Pure Canvas 3D Animated Folder icon ported cleanly from the desktop Uiverse design:
 * amber back + notched tab, 3 layered zinc sheets, and front amber flap that fans open.
 * Uses zero bitmaps (<1 KB RAM) and renders on the GPU cleanly at 60/120 Hz.
 */
@Composable
fun AnimatedFolderIcon(
    isOpen: Boolean,
    modifier: Modifier = Modifier,
    size: Dp = 24.dp
) {
    val openProgress by animateFloatAsState(
        targetValue = if (isOpen) 1f else 0f,
        animationSpec = tween(durationMillis = 280, easing = FastOutSlowInEasing),
        label = "folderOpen"
    )
    Canvas(modifier = modifier.size(width = size, height = size * 0.72f)) {
        val w = this.size.width
        val h = this.size.height
        val cr = CornerRadius(w * 0.12f, w * 0.12f)

        // Back plate + left folder tab
        val backColor = Color(0xFFD97706) // amber-600
        val tabPath = Path().apply {
            moveTo(0f, h * 0.18f)
            lineTo(0f, h * 0.04f)
            lineTo(w * 0.34f, h * 0.04f)
            lineTo(w * 0.44f, h * 0.18f)
            close()
        }
        drawPath(tabPath, color = backColor)
        drawRoundRect(
            color = backColor,
            topLeft = Offset(0f, h * 0.16f),
            size = Size(w, h * 0.84f),
            cornerRadius = cr
        )

        // Three document sheets that fan upward slightly on open
        val sheetColors = listOf(Color(0xFFA1A1AA), Color(0xFFD4D4D8), Color(0xFFE4E4E7))
        sheetColors.forEachIndexed { idx, col ->
            val lift = openProgress * ((idx + 1) * h * 0.055f)
            drawRoundRect(
                color = col,
                topLeft = Offset(w * 0.08f, h * (0.24f - idx * 0.015f) - lift),
                size = Size(w * 0.84f, h * 0.66f),
                cornerRadius = CornerRadius(w * 0.08f, w * 0.08f)
            )
        }

        // Front amber flap tilting down smoothly on GPU canvas transform
        withTransform({
            scale(scaleX = 1f, scaleY = 1f - openProgress * 0.24f, pivot = Offset(w * 0.5f, h))
        }) {
            val frontLip = Path().apply {
                moveTo(w * 0.38f, h * 0.28f)
                lineTo(w * 0.46f, h * 0.19f)
                lineTo(w, h * 0.19f)
                lineTo(w, h * 0.30f)
                close()
            }
            drawPath(frontLip, color = Color(0xFFFBBF24))
            drawRoundRect(
                brush = Brush.verticalGradient(listOf(Color(0xFFFBBF24), Color(0xFFF59E0B))),
                topLeft = Offset(0f, h * 0.28f),
                size = Size(w, h * 0.72f),
                cornerRadius = cr
            )
        }
    }
}

/**
 * Interactive Download/Vault option pill with animated custom checkmark.
 */
@Composable
fun SilkOptionPill(
    label: String,
    checked: Boolean,
    onCheckedChange: (Boolean) -> Unit,
    modifier: Modifier = Modifier,
    leadingContent: (@Composable () -> Unit)? = null
) {
    val p = LocalSilkPalette.current
    val borderColor by animateColorAsState(
        targetValue = if (checked) p.primary else p.borderSubtle,
        animationSpec = tween(180),
        label = "pillBorder"
    )
    val bgColor by animateColorAsState(
        targetValue = if (checked) p.primary.copy(alpha = 0.14f) else p.bgInput,
        animationSpec = tween(180),
        label = "pillBg"
    )
    val checkScale by animateFloatAsState(
        targetValue = if (checked) 1f else 0f,
        animationSpec = tween(160),
        label = "checkScale"
    )

    Row(
        modifier = modifier
            .clip(RoundedCornerShape(10.dp))
            .background(bgColor)
            .border(1.dp, borderColor, RoundedCornerShape(10.dp))
            .clickable { onCheckedChange(!checked) }
            .padding(horizontal = 11.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp)
    ) {
        Box(
            modifier = Modifier
                .size(17.dp)
                .clip(RoundedCornerShape(5.dp))
                .background(
                    if (checked) Brush.linearGradient(listOf(p.primary, p.cyan))
                    else Brush.linearGradient(listOf(p.bgCard, p.bgCard))
                )
                .border(
                    width = 1.5.dp,
                    color = if (checked) Color.Transparent else p.textDim.copy(alpha = 0.6f),
                    shape = RoundedCornerShape(5.dp)
                ),
            contentAlignment = Alignment.Center
        ) {
            Icon(
                imageVector = Icons.Rounded.Check,
                contentDescription = null,
                tint = Color.White,
                modifier = Modifier
                    .size(12.dp)
                    .graphicsLayer {
                        scaleX = checkScale
                        scaleY = checkScale
                    }
            )
        }
        if (leadingContent != null) {
            leadingContent()
        }
        Text(
            text = label,
            fontSize = 12.sp,
            fontWeight = FontWeight.SemiBold,
            color = if (checked) p.textMain else p.textMuted,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
fun SilkPrimaryButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    accentColor: Color? = null
) {
    val p = LocalSilkPalette.current
    val bg = accentColor ?: p.primary
    Button(
        onClick = onClick,
        enabled = enabled,
        modifier = modifier.height(44.dp),
        shape = RoundedCornerShape(12.dp),
        colors = ButtonDefaults.buttonColors(
            containerColor = bg,
            contentColor = Color.White,
            disabledContainerColor = bg.copy(alpha = 0.35f),
            disabledContentColor = Color.White.copy(alpha = 0.6f)
        ),
        elevation = ButtonDefaults.buttonElevation(0.dp, 0.dp, 0.dp),
        contentPadding = PaddingValues(horizontal = 16.dp)
    ) {
        Text(
            text = text,
            fontWeight = FontWeight.Bold,
            fontSize = 13.sp,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
fun SilkSubtleButton(
    text: String,
    onClick: () -> Unit,
    modifier: Modifier = Modifier,
    enabled: Boolean = true,
    leading: (@Composable () -> Unit)? = null
) {
    val p = LocalSilkPalette.current
    Row(
        modifier = modifier
            .height(38.dp)
            .clip(RoundedCornerShape(10.dp))
            .background(p.bgCard)
            .border(1.dp, p.borderSubtle, RoundedCornerShape(10.dp))
            .clickable(enabled = enabled, onClick = onClick)
            .padding(horizontal = 12.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.Center
    ) {
        if (leading != null) {
            leading()
            Spacer(Modifier.width(7.dp))
        }
        Text(
            text = text,
            fontSize = 12.sp,
            fontWeight = FontWeight.Bold,
            color = if (enabled) p.textMain else p.textDim,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis
        )
    }
}

@Composable
fun SilkBadge(
    text: String,
    color: Color,
    modifier: Modifier = Modifier
) {
    Box(
        modifier = modifier
            .clip(RoundedCornerShape(6.dp))
            .background(color.copy(alpha = 0.16f))
            .border(1.dp, color.copy(alpha = 0.28f), RoundedCornerShape(6.dp))
            .padding(horizontal = 8.dp, vertical = 3.dp)
    ) {
        Text(
            text = text,
            fontSize = 10.5.sp,
            fontWeight = FontWeight.Bold,
            color = color,
            maxLines = 1
        )
    }
}

@Composable
fun SilkPlatformPill(
    name: String,
    dotColor: Color,
    onClick: () -> Unit
) {
    val p = LocalSilkPalette.current
    Row(
        modifier = Modifier
            .clip(CircleShape)
            .background(p.bgCard)
            .border(1.dp, p.borderSubtle, CircleShape)
            .clickable(onClick = onClick)
            .padding(horizontal = 11.dp, vertical = 6.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(6.dp)
    ) {
        Box(
            modifier = Modifier
                .size(6.dp)
                .clip(CircleShape)
                .background(dotColor)
        )
        Text(
            text = name,
            fontSize = 11.5.sp,
            fontWeight = FontWeight.SemiBold,
            color = p.textMuted
        )
    }
}

@Composable
fun SilkSegmentedTabBar(
    tabs: List<String>,
    selectedIndex: Int,
    onSelect: (Int) -> Unit,
    modifier: Modifier = Modifier
) {
    val p = LocalSilkPalette.current
    Row(
        modifier = modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(12.dp))
            .background(p.bgCard)
            .border(1.dp, p.borderSubtle, RoundedCornerShape(12.dp))
            .padding(4.dp),
        horizontalArrangement = Arrangement.spacedBy(4.dp)
    ) {
        tabs.forEachIndexed { idx, label ->
            val selected = idx == selectedIndex
            Box(
                modifier = Modifier
                    .weight(1f)
                    .height(36.dp)
                    .clip(RoundedCornerShape(9.dp))
                    .background(if (selected) p.primary.copy(alpha = 0.22f) else Color.Transparent)
                    .border(
                        width = if (selected) 1.dp else 0.dp,
                        color = if (selected) p.primary.copy(alpha = 0.45f) else Color.Transparent,
                        shape = RoundedCornerShape(9.dp)
                    )
                    .clickable { onSelect(idx) },
                contentAlignment = Alignment.Center
            ) {
                Text(
                    text = label,
                    fontSize = 12.5.sp,
                    fontWeight = if (selected) FontWeight.Bold else FontWeight.SemiBold,
                    color = if (selected) p.textMain else p.textMuted,
                    maxLines = 1
                )
            }
        }
    }
}
