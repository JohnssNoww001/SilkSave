package com.snapsave.app.ui.screens

import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.widget.Toast
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.aspectRatio
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.AudioFile
import androidx.compose.material.icons.filled.Clear
import androidx.compose.material.icons.filled.ContentPaste
import androidx.compose.material.icons.filled.Download
import androidx.compose.material.icons.filled.Language
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material.icons.filled.LockOpen
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.SwapHoriz
import androidx.compose.material.icons.filled.VideoFile
import androidx.compose.material.icons.filled.Videocam
import androidx.compose.material3.AssistChip
import androidx.compose.material3.AssistChipDefaults
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.OutlinedTextFieldDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import coil.compose.AsyncImage
import com.snapsave.app.services.DownloadService
import com.snapsave.app.services.RustBridge
import com.snapsave.app.ui.theme.DarkBackground
import com.snapsave.app.ui.theme.DarkSurfaceElevated
import com.snapsave.app.ui.theme.DarkSurfaceVariant
import com.snapsave.app.ui.theme.SuccessGreen
import com.snapsave.app.ui.theme.WarningOrange
import kotlinx.coroutines.launch
import java.io.File

/** One selectable stream option shown as a chip (quality + size). */
data class FormatOption(val label: String, val sizeLabel: String, val isAudio: Boolean)

data class MediaResult(
    val title: String = "",
    val thumbnail: String = "",
    val duration: String = "",
    val author: String = "",
    val platform: String = "",
    val videoFormats: List<FormatOption> = emptyList(),
    val audioFormats: List<FormatOption> = emptyList()
)

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun HomeScreen(
    sharedUrl: String? = null,
    onNavigateToVault: () -> Unit = {},
    onNavigateToVideoToAudio: () -> Unit = {}
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    var url by remember { mutableStateOf(sharedUrl ?: "") }
    var isLoading by remember { mutableStateOf(false) }
    var mediaResult by remember { mutableStateOf<MediaResult?>(null) }
    var wantAudio by remember { mutableStateOf(false) }
    var selectedQuality by remember { mutableStateOf<String?>(null) }
    var showProDialog by remember { mutableStateOf(false) }
    var recent by remember { mutableStateOf<List<RustBridge.DownloadRow>>(emptyList()) }

    // A link shared from another app (or cold start) is analysed right away.
    LaunchedEffect(sharedUrl) {
        if (!sharedUrl.isNullOrBlank()) {
            url = sharedUrl
            isLoading = true
            RustBridge.fetchMediaInfo(sharedUrl.trim())
                .onSuccess { mediaResult = it.toMediaResult() }
                .onFailure { e ->
                    Toast.makeText(context, "Could not analyze: ${e.message}", Toast.LENGTH_LONG).show()
                }
            isLoading = false
        }
    }

    // Refresh the recent strip while this screen is visible.
    LaunchedEffect(Unit) {
        while (true) {
            recent = RustBridge.downloadsSnapshot().filter { it.status == "Completed" }.take(8)
            kotlinx.coroutines.delay(3000)
        }
    }

    fun openSaved(path: String?) {
        if (path == null) return
        try {
            val file = File(path)
            if (!file.exists()) return
            val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)
            context.startActivity(
                Intent(Intent.ACTION_VIEW)
                    .setDataAndType(uri, "video/*")
                    .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            )
        } catch (e: Exception) {
            Toast.makeText(context, "No player found", Toast.LENGTH_SHORT).show()
        }
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(DarkBackground)
            .verticalScroll(rememberScrollState())
            // Edge-to-edge window: without this the keyboard covers the link field.
            .imePadding()
            .padding(horizontal = 16.dp, vertical = 12.dp)
    ) {
        // ── Header ───────────────────────────────────────────────────────────
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically
        ) {
            Column {
                Text(
                    text = "Silk Save",
                    style = MaterialTheme.typography.headlineSmall,
                    fontWeight = FontWeight.Bold,
                    color = MaterialTheme.colorScheme.onBackground
                )
                Text(
                    text = "Save videos and audio from any link",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
            IconButton(onClick = { showProDialog = true }) {
                Icon(
                    imageVector = Icons.Filled.Lock,
                    contentDescription = "Silk Save Pro",
                    tint = Color(0xFFFFD700)
                )
            }
        }

        if (!RustBridge.isReady) {
            Spacer(modifier = Modifier.height(8.dp))
            Card(
                shape = RoundedCornerShape(12.dp),
                colors = CardDefaults.cardColors(containerColor = DarkSurfaceVariant)
            ) {
                Text(
                    text = "Download engine unavailable on this device — analysis will fail until it loads.",
                    style = MaterialTheme.typography.bodySmall,
                    color = WarningOrange,
                    modifier = Modifier.padding(12.dp)
                )
            }
        }

        Spacer(modifier = Modifier.height(16.dp))

        // ── Link input ───────────────────────────────────────────────────────
        OutlinedTextField(
            value = url,
            onValueChange = { url = it },
            placeholder = {
                Text(
                    "Paste a link (TikTok, Instagram, YouTube…)",
                    color = MaterialTheme.colorScheme.onSurfaceVariant.copy(alpha = 0.6f),
                    style = MaterialTheme.typography.bodyMedium
                )
            },
            modifier = Modifier.fillMaxWidth(),
            shape = RoundedCornerShape(16.dp),
            singleLine = true,
            colors = OutlinedTextFieldDefaults.colors(
                focusedBorderColor = MaterialTheme.colorScheme.primary,
                unfocusedBorderColor = MaterialTheme.colorScheme.outline,
                focusedContainerColor = DarkSurfaceVariant,
                unfocusedContainerColor = DarkSurfaceVariant
            ),
            trailingIcon = {
                Row {
                    if (url.isNotBlank()) {
                        IconButton(onClick = { url = ""; mediaResult = null }) {
                            Icon(Icons.Filled.Clear, contentDescription = "Clear", tint = MaterialTheme.colorScheme.onSurfaceVariant)
                        }
                    }
                    IconButton(onClick = {
                        val cm = context.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                        val text = cm.primaryClip?.getItemAt(0)?.text?.toString()
                        if (text.isNullOrBlank()) {
                            Toast.makeText(context, "Clipboard is empty", Toast.LENGTH_SHORT).show()
                        } else {
                            url = text.trim()
                        }
                    }) {
                        Icon(Icons.Filled.ContentPaste, contentDescription = "Paste", tint = MaterialTheme.colorScheme.primary)
                    }
                }
            }
        )

        // Platform auto-detect, straight from the Rust detector.
        val platform = if (url.isBlank()) "" else RustBridge.detectPlatform(url.trim())
        if (platform.isNotBlank() && platform != "Unknown") {
            Spacer(modifier = Modifier.height(8.dp))
            Row(verticalAlignment = Alignment.CenterVertically) {
                AssistChip(
                    onClick = { },
                    label = { Text(platform) },
                    leadingIcon = {
                        Icon(Icons.Filled.Language, contentDescription = null, modifier = Modifier.size(16.dp))
                    },
                    colors = AssistChipDefaults.assistChipColors(
                        containerColor = DarkSurfaceElevated,
                        labelColor = MaterialTheme.colorScheme.primary
                    )
                )
            }
        }

        Spacer(modifier = Modifier.height(12.dp))

        // ── Fetch CTA ────────────────────────────────────────────────────────
        Button(
            onClick = {
                val target = url.trim()
                when {
                    target.isBlank() ->
                        Toast.makeText(context, "Paste a link first", Toast.LENGTH_SHORT).show()
                    !(target.startsWith("http://") || target.startsWith("https://")) ->
                        Toast.makeText(context, "Enter a full link starting with https://", Toast.LENGTH_SHORT).show()
                    else -> {
                        isLoading = true
                        mediaResult = null
                        scope.launch {
                            RustBridge.fetchMediaInfo(target)
                                .onSuccess {
                                    mediaResult = it.toMediaResult()
                                    wantAudio = false
                                    selectedQuality = null
                                }
                                .onFailure { e ->
                                    Toast.makeText(
                                        context,
                                        "Could not analyze this link: ${e.message}",
                                        Toast.LENGTH_LONG
                                    ).show()
                                }
                            isLoading = false
                        }
                    }
                }
            },
            modifier = Modifier
                .fillMaxWidth()
                .height(52.dp),
            shape = RoundedCornerShape(16.dp),
            enabled = !isLoading,
            colors = ButtonDefaults.buttonColors(
                containerColor = MaterialTheme.colorScheme.primary,
                contentColor = MaterialTheme.colorScheme.onPrimary
            )
        ) {
            if (isLoading) {
                CircularProgressIndicator(
                    modifier = Modifier.size(22.dp),
                    color = MaterialTheme.colorScheme.onPrimary,
                    strokeWidth = 2.dp
                )
            } else {
                Icon(Icons.Filled.Download, contentDescription = null, modifier = Modifier.size(18.dp))
                Spacer(modifier = Modifier.width(8.dp))
                Text("Fetch", fontWeight = FontWeight.SemiBold)
            }
        }

        // ── Result ───────────────────────────────────────────────────────────
        AnimatedVisibility(visible = mediaResult != null && !isLoading, enter = fadeIn(), exit = fadeOut()) {
            mediaResult?.let { result ->
                Column {
                    Spacer(modifier = Modifier.height(16.dp))
                    Card(
                        shape = RoundedCornerShape(18.dp),
                        colors = CardDefaults.cardColors(containerColor = DarkSurfaceElevated)
                    ) {
                        Column(modifier = Modifier.padding(14.dp)) {
                            Box(
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .aspectRatio(16f / 9f)
                                    .clip(RoundedCornerShape(14.dp))
                                    .background(DarkSurfaceVariant),
                                contentAlignment = Alignment.Center
                            ) {
                                if (result.thumbnail.isNotBlank()) {
                                    AsyncImage(
                                        model = result.thumbnail,
                                        contentDescription = null,
                                        contentScale = ContentScale.Crop,
                                        modifier = Modifier.fillMaxSize()
                                    )
                                } else {
                                    Icon(
                                        Icons.Filled.Videocam,
                                        contentDescription = null,
                                        tint = MaterialTheme.colorScheme.onSurfaceVariant,
                                        modifier = Modifier.size(44.dp)
                                    )
                                }
                                if (result.duration.isNotBlank()) {
                                    Text(
                                        text = result.duration,
                                        style = MaterialTheme.typography.labelSmall,
                                        color = Color.White,
                                        modifier = Modifier
                                            .align(Alignment.BottomEnd)
                                            .padding(8.dp)
                                            .background(Color.Black.copy(alpha = 0.65f), RoundedCornerShape(6.dp))
                                            .padding(horizontal = 8.dp, vertical = 3.dp)
                                    )
                                }
                            }

                            Spacer(modifier = Modifier.height(12.dp))
                            Text(
                                text = result.title,
                                style = MaterialTheme.typography.titleMedium,
                                fontWeight = FontWeight.SemiBold,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                                color = MaterialTheme.colorScheme.onSurface
                            )
                            if (result.author.isNotBlank() || result.platform.isNotBlank()) {
                                Spacer(modifier = Modifier.height(4.dp))
                                Text(
                                    text = listOf(result.platform, result.author)
                                        .filter { it.isNotBlank() }
                                        .joinToString(" • "),
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant
                                )
                            }

                            Spacer(modifier = Modifier.height(12.dp))

                            // Video / Audio toggle
                            Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                FilterChip(
                                    selected = !wantAudio,
                                    onClick = { wantAudio = false; selectedQuality = null },
                                    label = { Text("🎬 Video") },
                                    colors = FilterChipDefaults.filterChipColors(
                                        containerColor = DarkSurfaceVariant,
                                        selectedContainerColor = MaterialTheme.colorScheme.primary
                                    )
                                )
                                FilterChip(
                                    selected = wantAudio,
                                    onClick = { wantAudio = true; selectedQuality = null },
                                    label = { Text("🎵 Audio") },
                                    colors = FilterChipDefaults.filterChipColors(
                                        containerColor = DarkSurfaceVariant,
                                        selectedContainerColor = MaterialTheme.colorScheme.primary
                                    )
                                )
                            }

                            Spacer(modifier = Modifier.height(10.dp))

                            val options = if (wantAudio) result.audioFormats else result.videoFormats
                            if (options.isEmpty()) {
                                Text(
                                    text = if (wantAudio) "No audio stream found for this link"
                                    else "No video stream found for this link",
                                    style = MaterialTheme.typography.bodySmall,
                                    color = MaterialTheme.colorScheme.onSurfaceVariant
                                )
                            } else {
                                LazyRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
                                    items(options) { option ->
                                        val isSelected = selectedQuality == option.label
                                        FilterChip(
                                            selected = isSelected,
                                            onClick = { selectedQuality = option.label },
                                            label = {
                                                Text(
                                                    if (option.sizeLabel.isNotBlank())
                                                        "${option.label}  ·  ${option.sizeLabel}"
                                                    else option.label,
                                                    style = MaterialTheme.typography.labelMedium
                                                )
                                            },
                                            colors = FilterChipDefaults.filterChipColors(
                                                containerColor = DarkSurfaceVariant,
                                                selectedContainerColor = MaterialTheme.colorScheme.primary
                                            )
                                        )
                                    }
                                }
                            }

                            Spacer(modifier = Modifier.height(14.dp))

                            Button(
                                onClick = {
                                    val quality = selectedQuality
                                        ?: options.firstOrNull()?.label
                                        ?: if (wantAudio) "Audio" else "Best"
                                    DownloadService.startDownload(
                                        context,
                                        url.trim(),
                                        result.title.ifBlank { "SILK media" },
                                        wantAudio,
                                        quality
                                    )
                                    Toast.makeText(context, "Added to queue — see notifications", Toast.LENGTH_SHORT).show()
                                },
                                modifier = Modifier
                                    .fillMaxWidth()
                                    .height(50.dp),
                                shape = RoundedCornerShape(14.dp),
                                colors = ButtonDefaults.buttonColors(
                                    containerColor = if (wantAudio) SuccessGreen else MaterialTheme.colorScheme.primary,
                                    contentColor = Color.White
                                )
                            ) {
                                Icon(
                                    if (wantAudio) Icons.Filled.AudioFile else Icons.Filled.Download,
                                    contentDescription = null,
                                    modifier = Modifier.size(18.dp)
                                )
                                Spacer(modifier = Modifier.width(8.dp))
                                Text(
                                    if (wantAudio) "Download Audio" else "Download Video",
                                    fontWeight = FontWeight.SemiBold
                                )
                            }
                        }
                    }
                }
            }
        }

        // ── Quick actions ────────────────────────────────────────────────────
        Spacer(modifier = Modifier.height(20.dp))
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp), modifier = Modifier.fillMaxWidth()) {
            QuickActionCard(
                modifier = Modifier.weight(1f),
                icon = Icons.Filled.SwapHoriz,
                title = "Video to Audio",
                subtitle = "Extract the sound",
                onClick = onNavigateToVideoToAudio
            )
            QuickActionCard(
                modifier = Modifier.weight(1f),
                icon = Icons.Filled.LockOpen,
                title = "Vault",
                subtitle = "Private storage",
                onClick = onNavigateToVault
            )
        }

        // ── Recent downloads ─────────────────────────────────────────────────
        if (recent.isNotEmpty()) {
            Spacer(modifier = Modifier.height(20.dp))
            Text(
                "Recent",
                style = MaterialTheme.typography.titleMedium,
                fontWeight = FontWeight.SemiBold,
                color = MaterialTheme.colorScheme.onBackground
            )
            Spacer(modifier = Modifier.height(10.dp))
            LazyRow(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                items(recent, key = { it.id }) { row ->
                    Card(
                        shape = RoundedCornerShape(14.dp),
                        colors = CardDefaults.cardColors(containerColor = DarkSurfaceElevated),
                        modifier = Modifier
                            .width(150.dp)
                            .clickable { openSaved(row.filePath) }
                    ) {
                        Column(modifier = Modifier.padding(10.dp)) {
                            Icon(
                                imageVector = if (row.mediaType == "Audio") Icons.Filled.AudioFile else Icons.Filled.VideoFile,
                                contentDescription = null,
                                tint = MaterialTheme.colorScheme.primary,
                                modifier = Modifier.size(20.dp)
                            )
                            Spacer(modifier = Modifier.height(6.dp))
                            Text(
                                row.title,
                                style = MaterialTheme.typography.labelMedium,
                                maxLines = 2,
                                overflow = TextOverflow.Ellipsis,
                                color = MaterialTheme.colorScheme.onSurface
                            )
                            Spacer(modifier = Modifier.height(4.dp))
                            Text(
                                RustBridge.formatBytes(row.fileSize ?: row.totalBytes),
                                style = MaterialTheme.typography.labelSmall,
                                color = MaterialTheme.colorScheme.onSurfaceVariant
                            )
                        }
                    }
                }
            }
        }

        Spacer(modifier = Modifier.height(16.dp))
    }

    if (showProDialog) {
        androidx.compose.material3.AlertDialog(
            onDismissRequest = { showProDialog = false },
            title = { Text("👑 Silk Save Pro", fontWeight = FontWeight.Bold) },
            text = {
                Text("Unlock unlimited batch downloads, 4K/8K quality and an ad-free experience.")
            },
            confirmButton = {
                Button(onClick = { showProDialog = false }) { Text("Later") }
            }
        )
    }
}

private fun RustBridge.MediaInfoData.toMediaResult(): MediaResult {
    val videoOpts = formats.filter { !it.isAudio }
        .sortedByDescending { it.height ?: 0 }
        .map { FormatOption(it.quality, RustBridge.formatBytes(it.sizeBytes), false) }
    val audioOpts = formats.filter { it.isAudio }
        .map { FormatOption(it.quality, RustBridge.formatBytes(it.sizeBytes), true) }
    return MediaResult(
        title = title,
        thumbnail = thumbnail ?: "",
        duration = RustBridge.formatDuration(durationSec),
        author = author ?: "",
        platform = platform,
        videoFormats = videoOpts,
        audioFormats = audioOpts
    )
}

@Composable
private fun QuickActionCard(
    modifier: Modifier = Modifier,
    icon: ImageVector,
    title: String,
    subtitle: String,
    onClick: () -> Unit
) {
    Card(
        modifier = modifier.clickable { onClick() },
        shape = RoundedCornerShape(16.dp),
        colors = CardDefaults.cardColors(containerColor = DarkSurfaceElevated)
    ) {
        Row(
            modifier = Modifier.padding(14.dp),
            verticalAlignment = Alignment.CenterVertically,
            horizontalArrangement = Arrangement.spacedBy(10.dp)
        ) {
            Box(
                modifier = Modifier
                    .size(40.dp)
                    .clip(CircleShape)
                    .background(
                        Brush.linearGradient(
                            listOf(Color(0xFF7C4DFF), Color(0xFF512DA8))
                        )
                    ),
                contentAlignment = Alignment.Center
            ) {
                Icon(icon, contentDescription = null, tint = Color.White, modifier = Modifier.size(20.dp))
            }
            Column {
                Text(
                    title,
                    style = MaterialTheme.typography.titleSmall,
                    fontWeight = FontWeight.SemiBold,
                    color = MaterialTheme.colorScheme.onSurface
                )
                Text(
                    subtitle,
                    style = MaterialTheme.typography.labelSmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant
                )
            }
        }
    }
}
