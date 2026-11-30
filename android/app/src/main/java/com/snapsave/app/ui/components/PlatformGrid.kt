package com.snapsave.app.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.grid.GridCells
import androidx.compose.foundation.lazy.grid.LazyVerticalGrid
import androidx.compose.foundation.lazy.grid.items
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.CameraAlt
import androidx.compose.material.icons.filled.Chat
import androidx.compose.material.icons.filled.Language
import androidx.compose.material.icons.filled.MusicVideo
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.PushPin
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.filled.Videocam
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import com.snapsave.app.ui.theme.DarkSurfaceElevated

data class PlatformItem(
    val name: String,
    val icon: ImageVector,
    val gradientColors: List<Color>,
    val url: String
)

val SupportedPlatforms = listOf(
    PlatformItem(
        name = "TikTok",
        icon = Icons.Default.MusicVideo,
        gradientColors = listOf(Color(0xFF25F4EE), Color(0xFFFE2C55)),
        url = "https://www.tiktok.com"
    ),
    PlatformItem(
        name = "Instagram",
        icon = Icons.Default.CameraAlt,
        gradientColors = listOf(Color(0xFFF58529), Color(0xFFDD2A7B), Color(0xFF8134AF)),
        url = "https://www.instagram.com"
    ),
    PlatformItem(
        name = "Facebook",
        icon = Icons.Default.Share,
        gradientColors = listOf(Color(0xFF1877F2), Color(0xFF0D65D9)),
        url = "https://www.facebook.com"
    ),
    PlatformItem(
        name = "Twitter / X",
        icon = Icons.Default.Chat,
        gradientColors = listOf(Color(0xFF1DA1F2), Color(0xFF000000)),
        url = "https://x.com"
    ),
    PlatformItem(
        name = "Pinterest",
        icon = Icons.Default.PushPin,
        gradientColors = listOf(Color(0xFFE60023), Color(0xFFBD081C)),
        url = "https://www.pinterest.com"
    ),
    PlatformItem(
        name = "Reddit",
        icon = Icons.Default.Language,
        gradientColors = listOf(Color(0xFFFF4500), Color(0xFFCC3700)),
        url = "https://www.reddit.com"
    ),
    PlatformItem(
        name = "YouTube",
        icon = Icons.Default.PlayArrow,
        gradientColors = listOf(Color(0xFFFF0000), Color(0xFFCC0000)),
        url = "https://www.youtube.com"
    ),
    PlatformItem(
        name = "Snapchat",
        icon = Icons.Default.CameraAlt,
        gradientColors = listOf(Color(0xFFFFFC00), Color(0xFFE6E300)),
        url = "https://www.snapchat.com"
    )
)

@Composable
fun PlatformGrid(
    onPlatformClick: (PlatformItem) -> Unit = {}
) {
    Card(
        modifier = Modifier.fillMaxWidth(),
        shape = RoundedCornerShape(16.dp),
        colors = CardDefaults.cardColors(containerColor = DarkSurfaceElevated)
    ) {
        Column(
            modifier = Modifier.padding(16.dp)
        ) {
            Text(
                text = "Platforms Supported",
                style = MaterialTheme.typography.titleMedium.copy(
                    fontWeight = FontWeight.Bold,
                    color = MaterialTheme.colorScheme.onSurface
                )
            )
            Spacer(modifier = Modifier.height(14.dp))

            LazyVerticalGrid(
                columns = GridCells.Fixed(4),
                modifier = Modifier
                    .fillMaxWidth()
                    .height(180.dp),
                contentPadding = PaddingValues(4.dp),
                verticalArrangement = Arrangement.spacedBy(12.dp),
                horizontalArrangement = Arrangement.spacedBy(12.dp)
            ) {
                items(SupportedPlatforms) { platform ->
                    Column(
                        horizontalAlignment = Alignment.CenterHorizontally,
                        modifier = Modifier
                            .clip(RoundedCornerShape(12.dp))
                            .clickable { onPlatformClick(platform) }
                            .padding(4.dp)
                    ) {
                        Box(
                            modifier = Modifier
                                .size(48.dp)
                                .clip(CircleShape)
                                .background(Brush.linearGradient(platform.gradientColors)),
                            contentAlignment = Alignment.Center
                        ) {
                            Icon(
                                imageVector = platform.icon,
                                contentDescription = platform.name,
                                tint = if (platform.name == "Snapchat") Color.Black else Color.White,
                                modifier = Modifier.size(24.dp)
                            )
                        }
                        Spacer(modifier = Modifier.height(6.dp))
                        Text(
                            text = platform.name,
                            fontSize = 11.sp,
                            fontWeight = FontWeight.Medium,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            textAlign = TextAlign.Center,
                            maxLines = 1
                        )
                    }
                }
            }
        }
    }
}
