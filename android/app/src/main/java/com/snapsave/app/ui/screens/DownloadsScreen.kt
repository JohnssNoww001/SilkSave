package com.snapsave.app.ui.screens

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.widget.Toast
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyRow
import androidx.compose.foundation.lazy.items
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.DownloadDone
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.Lock
import androidx.compose.material3.FilterChip
import androidx.compose.material3.FilterChipDefaults
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Tab
import androidx.compose.material3.TabRow
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import androidx.core.content.FileProvider
import com.snapsave.app.ui.components.DownloadCard
import com.snapsave.app.ui.components.DownloadItemUi
import com.snapsave.app.ui.theme.DarkBackground
import com.snapsave.app.ui.theme.DarkSurface
import com.snapsave.app.ui.theme.Purple40
import kotlinx.coroutines.launch
import java.io.File

@OptIn(androidx.compose.material3.ExperimentalMaterial3Api::class)
@Composable
fun DownloadsScreen(
    onNavigateToVault: () -> Unit = {}
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()

    var selectedTopTab by remember { mutableIntStateOf(0) } // 0: Downloads, 1: Phone, 2: Vault
    var selectedFilter by remember { mutableStateOf("All") } // "All", "Video", "Audio", "Photo"

    // Mock/live downloads list
    val downloads = remember {
        mutableStateListOf(
            DownloadItemUi(
                id = "1",
                title = "Amazing Travel Drone Reel 4K",
                mediaType = "Video",
                quality = "720p HD",
                filePath = "/storage/emulated/0/Movies/SnapSave/drone_reel.mp4",
                fileSizeFormatted = "24.5 MB",
                downloadedBytes = 25690112L,
                totalBytes = 25690112L,
                progress = 1f,
                speedFormatted = "",
                status = "Completed",
                thumbnail = "https://picsum.photos/200/200?random=1",
                date = "Today"
            ),
            DownloadItemUi(
                id = "2",
                title = "Trending Dance Track Original Audio",
                mediaType = "Audio",
                quality = "128kbps",
                filePath = "/storage/emulated/0/Music/SnapSave/dance_audio.m4a",
                fileSizeFormatted = "3.8 MB",
                downloadedBytes = 3984588L,
                totalBytes = 3984588L,
                progress = 1f,
                speedFormatted = "",
                status = "Completed",
                thumbnail = "https://picsum.photos/200/200?random=2",
                date = "Yesterday"
            )
        )
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .background(DarkBackground)
    ) {
        // Top Bar
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 14.dp),
            verticalAlignment = Alignment.CenterVertically
        ) {
            Text(
                text = "Downloads",
                style = MaterialTheme.typography.titleLarge.copy(
                    fontWeight = FontWeight.Bold,
                    color = Color.White
                )
            )
        }

        // Top Tabs: Downloads | Phone | Vault
        TabRow(
            selectedTabIndex = selectedTopTab,
            containerColor = DarkSurface,
            contentColor = Purple40
        ) {
            Tab(
                selected = selectedTopTab == 0,
                onClick = { selectedTopTab = 0 },
                text = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Default.DownloadDone, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(modifier = Modifier.size(6.dp))
                        Text("Downloads")
                    }
                }
            )
            Tab(
                selected = selectedTopTab == 1,
                onClick = { selectedTopTab = 1 },
                text = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Default.Folder, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(modifier = Modifier.size(6.dp))
                        Text("Phone")
                    }
                }
            )
            Tab(
                selected = selectedTopTab == 2,
                onClick = {
                    selectedTopTab = 2
                    onNavigateToVault()
                },
                text = {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        Icon(Icons.Default.Lock, contentDescription = null, modifier = Modifier.size(18.dp))
                        Spacer(modifier = Modifier.size(6.dp))
                        Text("Vault")
                    }
                }
            )
        }

        // Filter chips: All | Video | Audio | Photo
        LazyRow(
            modifier = Modifier
                .fillMaxWidth()
                .padding(horizontal = 16.dp, vertical = 10.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp)
        ) {
            val filters = listOf("All", "Video", "Audio", "Photo")
            items(filters) { filter ->
                val selected = selectedFilter == filter
                FilterChip(
                    selected = selected,
                    onClick = { selectedFilter = filter },
                    label = { Text(filter) },
                    colors = FilterChipDefaults.filterChipColors(
                        selectedContainerColor = Purple40,
                        selectedLabelColor = Color.White
                    )
                )
            }
        }

        // Filtered list
        val displayList = downloads.filter { item ->
            if (selectedFilter == "All") true else item.mediaType.equals(selectedFilter, ignoreCase = true)
        }

        if (displayList.isEmpty()) {
            Box(
                modifier = Modifier
                    .fillMaxSize()
                    .padding(32.dp),
                contentAlignment = Alignment.Center
            ) {
                Text(
                    text = "No downloads found.\nPaste a link on the Home tab to start downloading!",
                    style = MaterialTheme.typography.bodyMedium.copy(
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                        textAlign = TextAlign.Center
                    )
                )
            }
        } else {
            LazyColumn(
                modifier = Modifier.fillMaxSize(),
                contentPadding = PaddingValues(16.dp),
                verticalArrangement = Arrangement.spacedBy(10.dp)
            ) {
                items(displayList, key = { it.id }) { item ->
                    DownloadCard(
                        item = item,
                        onPlayClick = {
                            if (item.filePath != null) {
                                openMediaFile(context, item.filePath, item.mediaType)
                            }
                        },
                        onPauseResumeClick = {
                            // Toggle status
                        },
                        onShareClick = {
                            shareFile(context, item.filePath)
                        },
                        onDeleteClick = {
                            downloads.remove(item)
                            Toast.makeText(context, "Deleted", Toast.LENGTH_SHORT).show()
                        },
                        onMoveToVaultClick = {
                            downloads.remove(item)
                            Toast.makeText(context, "Moved to Private Vault", Toast.LENGTH_SHORT).show()
                        }
                    )
                }
            }
        }
    }
}

private fun openMediaFile(context: Context, path: String, mediaType: String) {
    try {
        val file = File(path)
        if (!file.exists()) {
            Toast.makeText(context, "File does not exist", Toast.LENGTH_SHORT).show()
            return
        }
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)
        val mime = if (mediaType == "Audio") "audio/*" else "video/*"
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, mime)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        context.startActivity(intent)
    } catch (e: Exception) {
        Toast.makeText(context, "No app found to open file", Toast.LENGTH_SHORT).show()
    }
}

private fun shareFile(context: Context, path: String?) {
    if (path == null) return
    try {
        val file = File(path)
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)
        val intent = Intent(Intent.ACTION_SEND).apply {
            type = "*/*"
            putExtra(Intent.EXTRA_STREAM, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        context.startActivity(Intent.createChooser(intent, "Share Media"))
    } catch (e: Exception) {
        Toast.makeText(context, "Failed to share file", Toast.LENGTH_SHORT).show()
    }
}
