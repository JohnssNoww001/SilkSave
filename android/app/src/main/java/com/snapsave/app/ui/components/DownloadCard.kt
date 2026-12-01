package com.snapsave.app.ui.components

import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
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
import androidx.compose.material.icons.filled.AudioFile
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.Pause
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Share
import androidx.compose.material.icons.filled.Stop
import androidx.compose.material.icons.filled.VideoFile
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import com.snapsave.app.ui.theme.DarkSurfaceElevated
import com.snapsave.app.ui.theme.DarkSurfaceVariant
import com.snapsave.app.ui.theme.ErrorRed
import com.snapsave.app.ui.theme.SuccessGreen
import com.snapsave.app.ui.theme.WarningOrange

data class DownloadItemUi(
    val id: String,
    val title: String,
    val mediaType: String, // "Video", "Audio", "Photo"
    val quality: String,
    val filePath: String?,
    val fileSizeFormatted: String,
    val downloadedBytes: Long,
    val totalBytes: Long?,
    val progress: Float, // 0f to 1f
    val speedFormatted: String,
    val status: String, // "Downloading", "Completed", "Paused", "Failed"
    val thumbnail: String?,
    val date: String
)

/**
 * One download row: state at a glance, actions that only make sense for that state.
 */
@Composable
fun DownloadCard(
    item: DownloadItemUi,
    onPlayClick: () -> Unit = {},
    onPauseResumeClick: () -> Unit = {},
    onShareClick: () -> Unit = {},
    onDeleteClick: () -> Unit = {},
    onMoveToVaultClick: () -> Unit = {}
) {
    val active = item.status == "Downloading" || item.status == "Queued"
    val paused = item.status == "Paused"
    val done = item.status == "Completed"
    val failed = item.status == "Failed" || item.status == "Cancelled"

    Card(
        modifier = Modifier
            .fillMaxWidth()
            .clickable(enabled = done) { onPlayClick() },
        shape = RoundedCornerShape(16.dp),
        colors = CardDefaults.cardColors(containerColor = DarkSurfaceElevated)
    ) {
        Column(modifier = Modifier.padding(14.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Box(
                    modifier = Modifier
                        .size(46.dp)
                        .clip(RoundedCornerShape(12.dp))
                        .background(DarkSurfaceVariant),
                    contentAlignment = Alignment.Center
                ) {
                    Icon(
                        imageVector = if (item.mediaType == "Audio") Icons.Filled.AudioFile
                        else Icons.Filled.VideoFile,
                        contentDescription = null,
                        tint = if (item.mediaType == "Audio") SuccessGreen
                        else MaterialTheme.colorScheme.primary,
                        modifier = Modifier.size(24.dp)
                    )
                }

                Spacer(modifier = Modifier.width(12.dp))

                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = item.title,
                        style = MaterialTheme.typography.bodyMedium,
                        fontWeight = FontWeight.SemiBold,
                        maxLines = 2,
                        overflow = TextOverflow.Ellipsis,
                        color = MaterialTheme.colorScheme.onSurface
                    )
                    Spacer(modifier = Modifier.height(3.dp))
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Text(
                            text = item.status,
                            style = MaterialTheme.typography.labelSmall,
                            fontWeight = FontWeight.SemiBold,
                            color = when {
                                done -> SuccessGreen
                                failed -> ErrorRed
                                paused -> WarningOrange
                                else -> MaterialTheme.colorScheme.primary
                            }
                        )
                        Text(
                            text = "  ·  ${item.quality}  ·  ${item.fileSizeFormatted}",
                            style = MaterialTheme.typography.labelSmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                            maxLines = 1,
                            overflow = TextOverflow.Ellipsis
                        )
                    }
                }
            }

            if (active || paused) {
                Spacer(modifier = Modifier.height(10.dp))
                LinearProgressIndicator(
                    progress = item.progress.coerceIn(0f, 1f),
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(6.dp)
                        .clip(RoundedCornerShape(3.dp)),
                    color = if (paused) WarningOrange else MaterialTheme.colorScheme.primary,
                    trackColor = DarkSurfaceVariant
                )
                Spacer(modifier = Modifier.height(6.dp))
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween
                ) {
                    Text(
                        "${(item.progress * 100).toInt()}%",
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                    Text(
                        if (paused) "Paused" else (item.speedFormatted.ifBlank { "…" }),
                        style = MaterialTheme.typography.labelSmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant
                    )
                }
            }

            Spacer(modifier = Modifier.height(8.dp))

            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.End,
                verticalAlignment = Alignment.CenterVertically
            ) {
                when {
                    done -> {
                        ActionIcon(Icons.Filled.PlayArrow, "Play", onPlayClick)
                        ActionIcon(Icons.Filled.Share, "Share", onShareClick)
                        ActionIcon(Icons.Filled.Lock, "Move to Vault", onMoveToVaultClick)
                        ActionIcon(Icons.Filled.Delete, "Delete", onDeleteClick, tint = ErrorRed)
                    }
                    active -> {
                        ActionIcon(Icons.Filled.Pause, "Pause", onPauseResumeClick, tint = WarningOrange)
                        ActionIcon(Icons.Filled.Stop, "Cancel", onDeleteClick, tint = ErrorRed)
                    }
                    paused -> {
                        ActionIcon(Icons.Filled.PlayArrow, "Resume", onPauseResumeClick, tint = SuccessGreen)
                        ActionIcon(Icons.Filled.Stop, "Cancel", onDeleteClick, tint = ErrorRed)
                    }
                    else -> {
                        ActionIcon(Icons.Filled.Refresh, "Retry", onPauseResumeClick)
                        ActionIcon(Icons.Filled.Delete, "Delete", onDeleteClick, tint = ErrorRed)
                    }
                }
            }
        }
    }
}

@Composable
private fun ActionIcon(
    icon: androidx.compose.ui.graphics.vector.ImageVector,
    label: String,
    onClick: () -> Unit,
    tint: androidx.compose.ui.graphics.Color = MaterialTheme.colorScheme.onSurfaceVariant
) {
    IconButton(onClick = onClick, modifier = Modifier.size(38.dp)) {
        Icon(icon, contentDescription = label, tint = tint, modifier = Modifier.size(20.dp))
    }
}
