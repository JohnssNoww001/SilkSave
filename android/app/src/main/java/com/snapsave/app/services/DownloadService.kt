package com.snapsave.app.services

import android.app.Notification
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.os.IBinder
import android.util.Log
import androidx.core.app.NotificationCompat
import com.snapsave.app.MainActivity
import com.snapsave.app.SnapSaveApp
import com.snapsave.app.data.SettingsStore
import com.snapsave.app.util.MediaStudioEngine
import com.snapsave.core.FfiMediaType
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import java.io.File
import java.util.concurrent.atomic.AtomicInteger

/**
 * Concurrent Foreground Download Service:
 * - Processes multiple jobs concurrently based on SettingsStore.maxConcurrent (1..4).
 * - Uses the extracted streamUrl directly (plus audioUrl + MediaMuxer for HD/4K YouTube).
 * - Supports Save-to-Vault (encrypt + shred temp file) or MediaStore Movies/SILK & Music/SILK.
 * - Updates SQLite metadata with the real MediaStore URI or Vault path so Open/Play always work.
 */
class DownloadService : Service() {

    companion object {
        private const val TAG = "DownloadService"
        private const val NOTIFICATION_ID = 1001

        const val ACTION_ENQUEUE = "com.snapsave.app.action.ENQUEUE"
        const val EXTRA_ORIGINAL_URL = "extra_original_url"
        const val EXTRA_STREAM_URL = "extra_stream_url"
        const val EXTRA_AUDIO_URL = "extra_audio_url"
        const val EXTRA_NEEDS_MUX = "extra_needs_mux"
        const val EXTRA_TITLE = "extra_title"
        const val EXTRA_QUALITY = "extra_quality"
        const val EXTRA_EXT = "extra_ext"
        const val EXTRA_IS_AUDIO = "extra_is_audio"
        const val EXTRA_THUMBNAIL = "extra_thumbnail"
        const val EXTRA_SAVE_TO_VAULT = "extra_save_to_vault"

        fun enqueueDownload(
            context: Context,
            originalUrl: String,
            streamUrl: String,
            title: String,
            quality: String,
            fileExt: String,
            isAudio: Boolean,
            thumbnail: String? = null,
            needsMux: Boolean = false,
            audioUrl: String? = null,
            saveToVault: Boolean = false
        ) {
            val intent = Intent(context, DownloadService::class.java).apply {
                action = ACTION_ENQUEUE
                putExtra(EXTRA_ORIGINAL_URL, originalUrl)
                putExtra(EXTRA_STREAM_URL, streamUrl)
                putExtra(EXTRA_AUDIO_URL, audioUrl)
                putExtra(EXTRA_NEEDS_MUX, needsMux)
                putExtra(EXTRA_TITLE, title)
                putExtra(EXTRA_QUALITY, quality)
                putExtra(EXTRA_EXT, fileExt)
                putExtra(EXTRA_IS_AUDIO, isAudio)
                putExtra(EXTRA_THUMBNAIL, thumbnail)
                putExtra(EXTRA_SAVE_TO_VAULT, saveToVault)
            }
            if (android.os.Build.VERSION.SDK_INT >= android.os.Build.VERSION_CODES.O) {
                context.startForegroundService(intent)
            } else {
                context.startService(intent)
            }
        }
    }

    private data class Job(
        val originalUrl: String,
        val streamUrl: String,
        val audioUrl: String?,
        val needsMux: Boolean,
        val title: String,
        val quality: String,
        val fileExt: String,
        val isAudio: Boolean,
        val thumbnail: String?,
        val saveToVault: Boolean
    )

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val queue = Channel<Job>(Channel.UNLIMITED)
    private val activeCount = AtomicInteger(0)
    private val pendingCount = AtomicInteger(0)
    @Volatile
    private var currentTitle: String = "Preparing download…"

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        startForeground(NOTIFICATION_ID, buildNotification("Silk Save", "Starting transfer queue…", 0))
        val workers = SettingsStore.state.value.maxConcurrent.coerceIn(1, 4)
        repeat(workers) {
            scope.launch {
                for (job in queue) {
                    activeCount.incrementAndGet()
                    currentTitle = job.title
                    try {
                        processJob(job)
                    } catch (t: Throwable) {
                        Log.e(TAG, "Job crashed: ${t.message}", t)
                    } finally {
                        pendingCount.decrementAndGet()
                        val remaining = activeCount.decrementAndGet()
                        if (remaining == 0 && pendingCount.get() <= 0) {
                            stopForeground(STOP_FOREGROUND_DETACH)
                            stopSelf()
                        } else {
                            updateNotification("Silk Save", "$remaining active • ${job.title}", 0, indeterminate = true)
                        }
                    }
                }
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent?.action == ACTION_ENQUEUE) {
            val origUrl = intent.getStringExtra(EXTRA_ORIGINAL_URL) ?: return START_NOT_STICKY
            val streamUrl = intent.getStringExtra(EXTRA_STREAM_URL) ?: origUrl
            val job = Job(
                originalUrl = origUrl,
                streamUrl = streamUrl,
                audioUrl = intent.getStringExtra(EXTRA_AUDIO_URL),
                needsMux = intent.getBooleanExtra(EXTRA_NEEDS_MUX, false),
                title = intent.getStringExtra(EXTRA_TITLE) ?: "SILK Media",
                quality = intent.getStringExtra(EXTRA_QUALITY) ?: "HD",
                fileExt = intent.getStringExtra(EXTRA_EXT) ?: "mp4",
                isAudio = intent.getBooleanExtra(EXTRA_IS_AUDIO, false),
                thumbnail = intent.getStringExtra(EXTRA_THUMBNAIL),
                saveToVault = intent.getBooleanExtra(EXTRA_SAVE_TO_VAULT, false)
            )
            pendingCount.incrementAndGet()
            queue.trySend(job)
            updateNotification("Queued: ${job.title}", "${pendingCount.get()} item(s) in queue", 0, indeterminate = true)
        }
        return START_NOT_STICKY
    }

    private suspend fun processJob(job: Job) {
        val safeTitle = job.title
            .replace(Regex("[\\\\/:*?\"<>|\\x00-\\x1F]"), "_")
            .trim()
            .ifBlank { "SILK_Media" }
            .take(56)

        val scratchDir = File(cacheDir, "dl_scratch").apply { mkdirs() }
        val rawVideoFile = File(scratchDir, "v_${System.currentTimeMillis()}_${safeTitle}.${job.fileExt}")
        val rawAudioFile = if (job.needsMux && !job.audioUrl.isNullOrBlank()) {
            File(scratchDir, "a_${System.currentTimeMillis()}_${safeTitle}.m4a")
        } else null
        val finalTempFile = if (job.needsMux) {
            File(scratchDir, "mux_${System.currentTimeMillis()}_${safeTitle}.mp4")
        } else rawVideoFile

        val started = RustBridge.startDownloadEx(
            context = this,
            streamUrl = job.streamUrl,
            originalUrl = job.originalUrl,
            outputPath = rawVideoFile.absolutePath,
            title = job.title,
            quality = job.quality,
            isAudio = job.isAudio,
            thumbnail = job.thumbnail
        )
        val downloadId = started.getOrNull() ?: return

        var audioDownloadId: String? = null
        if (rawAudioFile != null && !job.audioUrl.isNullOrBlank()) {
            audioDownloadId = RustBridge.startDownloadEx(
                context = this,
                streamUrl = job.audioUrl,
                originalUrl = job.originalUrl,
                outputPath = rawAudioFile.absolutePath,
                title = "${job.title} (Audio)",
                quality = "AAC Audio",
                isAudio = true,
                thumbnail = null
            ).getOrNull()
        }

        // Track primary transfer progress cleanly without blocking workers
        var videoDone = false
        while (scope.isActive) {
            val snap = RustBridge.progressFlow.value[downloadId]
            if (snap != null) {
                val total = snap.totalBytes
                val pct = if (total != null && total > 0L) {
                    ((snap.downloadedBytes * 100L) / total).toInt().coerceIn(0, 99)
                } else 0
                val label = if (total != null && total > 0L) "$pct% • ${formatSpeed(snap.speedBps)}" else "${formatBytes(snap.downloadedBytes)}"
                updateNotification(job.title, label, pct, indeterminate = (total == null || total <= 0L))

                if (snap.status == "COMPLETED") {
                    videoDone = true
                    break
                } else if (snap.status == "FAILED" || snap.status == "CANCELLED") {
                    if (audioDownloadId != null) RustBridge.cancelDownload(audioDownloadId)
                    rawVideoFile.delete()
                    rawAudioFile?.delete()
                    return
                }
            }
            delay(300)
        }
        if (!videoDone) return

        // Wait for adaptive audio if muxing is required
        if (audioDownloadId != null && rawAudioFile != null) {
            updateNotification(job.title, "Downloading audio track…", 92, indeterminate = true)
            while (scope.isActive) {
                val aSnap = RustBridge.progressFlow.value[audioDownloadId]
                if (aSnap?.status == "COMPLETED") break
                if (aSnap?.status == "FAILED" || aSnap?.status == "CANCELLED") {
                    rawVideoFile.delete()
                    rawAudioFile.delete()
                    return
                }
                delay(250)
            }
            updateNotification(job.title, "Merging HD video + audio…", 97, indeterminate = true)
            val muxRes = MediaStudioEngine.muxStreamsToMp4(rawVideoFile, rawAudioFile, finalTempFile)
            rawVideoFile.delete()
            rawAudioFile.delete()
            // Clean helper audio history row so library shows 1 clean merged entry
            RustBridge.deleteDownload(audioDownloadId)
            if (muxRes.isFailure) {
                Log.e(TAG, "MediaMuxer merge failed: ${muxRes.exceptionOrNull()?.message}")
                finalTempFile.delete()
                return
            }
        }

        val finalSize = finalTempFile.length()
        val displayExt = if (job.needsMux) "mp4" else job.fileExt
        val displayName = "${safeTitle}_${job.quality.replace(" ", "_")}.$displayExt"

        if (job.saveToVault) {
            val vst = RustBridge.vaultStatusFlow.value
            if (vst.unlocked) {
                val mtype = if (job.isAudio) FfiMediaType.AUDIO else FfiMediaType.VIDEO
                val vaultRes = RustBridge.vaultAddEx(
                    context = this,
                    sourcePath = finalTempFile.absolutePath,
                    mediaType = mtype,
                    displayName = displayName,
                    deleteOriginal = true
                )
                if (vaultRes.isSuccess) {
                    val vEntry = vaultRes.getOrThrow().entry
                    RustBridge.updateDownloadMetadata(
                        context = this,
                        id = downloadId,
                        filePath = vEntry.encryptedPath,
                        fileSize = finalSize,
                        thumbnail = job.thumbnail,
                        isVault = true
                    )
                    updateNotification("Locked in Vault", displayName, 100, ongoing = false)
                    RustBridge.refreshDownloads()
                    return
                }
            }
        }

        // Publish to public MediaStore (Movies/SILK or Music/SILK) & store real URI in SQLite
        val mime = when (displayExt.lowercase()) {
            "m4a" -> "audio/mp4"
            "mp3" -> "audio/mpeg"
            "webm" -> if (job.isAudio) "audio/webm" else "video/webm"
            else -> "video/mp4"
        }
        val publishedUri = MediaStudioEngine.publishToMediaStore(
            context = this,
            sourceFile = finalTempFile,
            displayName = displayName,
            mimeType = mime,
            isAudio = job.isAudio
        )
        finalTempFile.delete()

        RustBridge.updateDownloadMetadata(
            context = this,
            id = downloadId,
            filePath = publishedUri?.toString(),
            fileSize = finalSize,
            thumbnail = job.thumbnail,
            isVault = false
        )
        RustBridge.refreshDownloads()
        updateNotification("Saved: ${job.title}", formatBytes(finalSize), 100, ongoing = false)
    }

    private fun updateNotification(title: String, text: String, progress: Int, indeterminate: Boolean = false, ongoing: Boolean = true) {
        val nm = getSystemService(NotificationManager::class.java) ?: return
        nm.notify(NOTIFICATION_ID, buildNotification(title, text, progress, indeterminate, ongoing))
    }

    private fun buildNotification(
        title: String,
        content: String,
        progress: Int,
        indeterminate: Boolean = false,
        ongoing: Boolean = true
    ): Notification {
        val tapIntent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP
        }
        val pi = PendingIntent.getActivity(
            this,
            0,
            tapIntent,
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        )
        return NotificationCompat.Builder(this, SnapSaveApp.DOWNLOAD_CHANNEL_ID)
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setContentTitle(title)
            .setContentText(content)
            .setContentIntent(pi)
            .setOngoing(ongoing)
            .setOnlyAlertOnce(true)
            .apply {
                if (ongoing && progress in 0..99) {
                    setProgress(100, progress, indeterminate)
                } else {
                    setProgress(0, 0, false)
                }
            }
            .build()
    }

    override fun onDestroy() {
        queue.close()
        scope.cancel()
        super.onDestroy()
    }

    private fun formatSpeed(bps: Long): String = when {
        bps <= 0 -> "…"
        bps < 1024 -> "$bps B/s"
        bps < 1024 * 1024 -> "${bps / 1024} KB/s"
        else -> String.format("%.1f MB/s", bps / (1024.0 * 1024.0))
    }

    private fun formatBytes(bytes: Long): String = when {
        bytes < 1024 -> "$bytes B"
        bytes < 1024 * 1024 -> "${bytes / 1024} KB"
        bytes < 1024 * 1024 * 1024 -> String.format("%.2f MB", bytes / (1024.0 * 1024.0))
        else -> String.format("%.2f GB", bytes / (1024.0 * 1024.0 * 1024.0))
    }
}
