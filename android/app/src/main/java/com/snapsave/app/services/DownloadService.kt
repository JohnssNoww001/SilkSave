package com.snapsave.app.services

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.IBinder
import android.provider.MediaStore
import android.util.Log
import androidx.core.app.NotificationCompat
import com.snapsave.app.MainActivity
import com.snapsave.app.R
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import java.io.File

/**
 * Foreground service that performs real downloads through the Rust engine and publishes
 * finished files to MediaStore (Movies/SnapSave or Music/SnapSave).
 *
 * Jobs are processed sequentially from a queue, so one progress notification always
 * reflects the transfer that is actually running.
 */
class DownloadService : Service() {

    companion object {
        const val CHANNEL_PROGRESS = "snapsave_download_channel"
        const val CHANNEL_RESULT = "snapsave_result_channel"
        const val PROGRESS_NOTIFICATION_ID = 1001

        const val ACTION_START_DOWNLOAD = "com.snapsave.app.action.START_DOWNLOAD"
        const val ACTION_PAUSE_DOWNLOAD = "com.snapsave.app.action.PAUSE_DOWNLOAD"
        const val ACTION_RESUME_DOWNLOAD = "com.snapsave.app.action.RESUME_DOWNLOAD"
        const val ACTION_CANCEL_DOWNLOAD = "com.snapsave.app.action.CANCEL_DOWNLOAD"

        const val EXTRA_URL = "extra_url"
        const val EXTRA_TITLE = "extra_title"
        const val EXTRA_IS_AUDIO = "extra_is_audio"
        const val EXTRA_QUALITY = "extra_quality"

        fun startDownload(
            context: Context,
            url: String,
            title: String,
            isAudio: Boolean,
            quality: String = "Best"
        ) {
            val intent = Intent(context, DownloadService::class.java).apply {
                action = ACTION_START_DOWNLOAD
                putExtra(EXTRA_URL, url)
                putExtra(EXTRA_TITLE, title)
                putExtra(EXTRA_IS_AUDIO, isAudio)
                putExtra(EXTRA_QUALITY, quality)
            }
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                context.startForegroundService(intent)
            } else {
                context.startService(intent)
            }
        }

        private fun action(context: Context, action: String): PendingIntent =
            PendingIntent.getService(
                context,
                action.hashCode(),
                Intent(context, DownloadService::class.java).apply { this.action = action },
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )

        fun pauseAction(context: Context): PendingIntent = action(context, ACTION_PAUSE_DOWNLOAD)
        fun resumeAction(context: Context): PendingIntent = action(context, ACTION_RESUME_DOWNLOAD)
        fun cancelAction(context: Context): PendingIntent = action(context, ACTION_CANCEL_DOWNLOAD)
    }

    private data class Job(
        val url: String,
        val title: String,
        val isAudio: Boolean,
        val quality: String
    )

    private val serviceScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val queue = Channel<Job>(Channel.UNLIMITED)
    private lateinit var notificationManager: NotificationManager

    @Volatile
    private var currentId: String? = null

    override fun onCreate() {
        super.onCreate()
        notificationManager = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        createNotificationChannels()
        serviceScope.launch {
            for (job in queue) {
                try {
                    performDownload(job)
                } catch (e: Exception) {
                    Log.e("DownloadService", "Download failed: ${e.message}", e)
                    showFailedNotification(job.title, e.message ?: "Unknown error")
                }
            }
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            ACTION_START_DOWNLOAD -> {
                val url = intent.getStringExtra(EXTRA_URL) ?: return START_NOT_STICKY
                val title = intent.getStringExtra(EXTRA_TITLE) ?: "Downloading media..."
                val isAudio = intent.getBooleanExtra(EXTRA_IS_AUDIO, false)
                val quality = intent.getStringExtra(EXTRA_QUALITY) ?: "Best"

                // Foreground must be entered promptly after startForegroundService.
                startForeground(PROGRESS_NOTIFICATION_ID, buildProgressNotification(title, 0, null, true))

                queue.trySend(Job(url, title, isAudio, quality))
            }
            ACTION_PAUSE_DOWNLOAD -> currentId?.let {
                RustBridge.pauseDownload(it)
                showStatusNotification("Paused", currentTitle())
            }
            ACTION_RESUME_DOWNLOAD -> currentId?.let {
                RustBridge.resumeDownload(it)
            }
            ACTION_CANCEL_DOWNLOAD -> currentId?.let {
                RustBridge.cancelDownload(it)
            }
        }
        return START_NOT_STICKY
    }

    private fun currentTitle(): String = "Silk Save download"

    private suspend fun performDownload(job: Job) {
        // App-specific external storage: no storage permission needed on any API level.
        val dir = getExternalFilesDir(
            if (job.isAudio) Environment.DIRECTORY_MUSIC else Environment.DIRECTORY_MOVIES
        ) ?: filesDir

        val ext = if (job.isAudio) "m4a" else "mp4"
        val outFile = File(dir, "SILK_${System.currentTimeMillis()}_${sanitize(job.title)}.$ext")

        notificationManager.notify(
            PROGRESS_NOTIFICATION_ID,
            buildProgressNotification(job.title, 0, null, true)
        )

        val id = RustBridge.startDownloadTracked(
            url = job.url,
            outputPath = outFile.absolutePath,
            title = job.title,
            quality = job.quality,
            isAudio = job.isAudio
        ).getOrElse { e ->
            showFailedNotification(job.title, e.message ?: "Could not start download")
            return
        }

        currentId = id

        // Follow the engine's progress until a terminal state arrives.
        var terminal: String? = null
        var lastUpdate = 0L
        while (true) {
            val p = RustBridge.progressFlow.value[id]
            if (p != null) {
                val now = System.currentTimeMillis()
                val pct = if (p.totalBytes != null && p.totalBytes > 0) {
                    ((p.downloadedBytes * 100) / p.totalBytes).toInt().coerceIn(0, 100)
                } else 0

                // Notification refresh is rate-limited; the state check is not.
                if (now - lastUpdate > 400 || p.status != "Downloading") {
                    lastUpdate = now
                    notificationManager.notify(
                        PROGRESS_NOTIFICATION_ID,
                        buildProgressNotification(
                            job.title,
                            pct,
                            RustBridge.formatSpeed(p.speedBps),
                            p.totalBytes == null
                        )
                    )
                }

                when (p.status) {
                    "Completed" -> { terminal = "Completed"; break }
                    "Failed" -> { terminal = "Failed"; break }
                    "Cancelled" -> { terminal = "Cancelled"; break }
                }
            }
            delay(250)
        }

        currentId = null

        when (terminal) {
            "Completed" -> {
                val uri = publishToMediaStore(outFile, job.isAudio)
                if (uri != null) {
                    outFile.delete()
                    showCompletedNotification(job.title, uri, job.isAudio)
                } else {
                    showCompletedNotification(job.title, null, job.isAudio)
                }
            }
            "Failed" -> showFailedNotification(job.title, "Transfer failed — check the link and connection")
            else -> notificationManager.cancel(PROGRESS_NOTIFICATION_ID)
        }

        stopForeground(STOP_FOREGROUND_DETACH)
        stopSelf()
    }

    private fun sanitize(raw: String): String {
        val cleaned = raw.replace(Regex("[^a-zA-Z0-9._-]"), "_").trim('_')
        return if (cleaned.isBlank()) "media" else cleaned.take(60)
    }

    /**
     * Copy the finished file into MediaStore so it is visible in the gallery and other
     * apps. The engine writes to app-specific storage, which scoped storage cannot
     * expose by path, so a real copy is required.
     */
    private fun publishToMediaStore(src: File, isAudio: Boolean): Uri? {
        return try {
            val values = ContentValues().apply {
                put(MediaStore.MediaColumns.DISPLAY_NAME, src.name)
                put(MediaStore.MediaColumns.MIME_TYPE, if (isAudio) "audio/mp4" else "video/mp4")
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    put(
                        MediaStore.MediaColumns.RELATIVE_PATH,
                        (if (isAudio) Environment.DIRECTORY_MUSIC else Environment.DIRECTORY_MOVIES) + "/SnapSave"
                    )
                    put(MediaStore.MediaColumns.IS_PENDING, 1)
                }
            }

            val collection = if (isAudio) {
                MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
            } else {
                MediaStore.Video.Media.EXTERNAL_CONTENT_URI
            }

            val uri = contentResolver.insert(collection, values) ?: return null

            contentResolver.openOutputStream(uri)?.use { os ->
                src.inputStream().use { input -> input.copyTo(os) }
            } ?: return null

            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val done = ContentValues().apply { put(MediaStore.MediaColumns.IS_PENDING, 0) }
                contentResolver.update(uri, done, null, null)
            }

            uri
        } catch (e: Exception) {
            Log.e("DownloadService", "MediaStore publish failed: ${e.message}")
            null
        }
    }

    private fun createNotificationChannels() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            notificationManager.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_PROGRESS,
                    "SnapSave Background Downloads",
                    NotificationManager.IMPORTANCE_LOW
                ).apply {
                    description = "Shows progress of ongoing video and audio downloads"
                    setShowBadge(false)
                }
            )
            notificationManager.createNotificationChannel(
                NotificationChannel(
                    CHANNEL_RESULT,
                    "Download Results",
                    NotificationManager.IMPORTANCE_DEFAULT
                ).apply {
                    description = "Completed and failed downloads"
                }
            )
        }
    }

    private fun contentIntent(): PendingIntent = PendingIntent.getActivity(
        this,
        0,
        Intent(this, MainActivity::class.java),
        PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    )

    private fun buildProgressNotification(
        title: String,
        progress: Int,
        speed: String?,
        indeterminate: Boolean
    ): android.app.Notification {
        val builder = NotificationCompat.Builder(this, CHANNEL_PROGRESS)
            .setContentTitle(title)
            .setContentText(
                if (indeterminate) "Downloading…"
                else "$progress%" + (speed?.let { " • $it" } ?: "")
            )
            .setSmallIcon(android.R.drawable.stat_sys_download)
            .setProgress(100, progress, indeterminate)
            .setContentIntent(contentIntent())
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .addAction(0, "Pause", pauseAction(this))
            .addAction(0, "Cancel", cancelAction(this))
        return builder.build()
    }

    private fun showStatusNotification(text: String, title: String) {
        notificationManager.notify(
            PROGRESS_NOTIFICATION_ID,
            NotificationCompat.Builder(this, CHANNEL_PROGRESS)
                .setContentTitle(title)
                .setContentText(text)
                .setSmallIcon(android.R.drawable.stat_sys_download_done)
                .setContentIntent(contentIntent())
                .setOngoing(true)
                .addAction(0, "Resume", resumeAction(this))
                .addAction(0, "Cancel", cancelAction(this))
                .build()
        )
    }

    private fun showCompletedNotification(title: String, mediaUri: Uri?, isAudio: Boolean) {
        val builder = NotificationCompat.Builder(this, CHANNEL_RESULT)
            .setContentTitle("Download Complete")
            .setContentText(title)
            .setSmallIcon(android.R.drawable.stat_sys_download_done)
            .setContentIntent(contentIntent())
            .setAutoCancel(true)

        if (mediaUri != null) {
            val mime = if (isAudio) "audio/mp4" else "video/mp4"
            val open = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(mediaUri, mime)
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            }
            val openPi = PendingIntent.getActivity(
                this,
                title.hashCode(),
                open,
                PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
            )
            builder.addAction(0, "Open", openPi)
        }

        notificationManager.notify(System.currentTimeMillis().toInt(), builder.build())
    }

    private fun showFailedNotification(title: String, reason: String) {
        notificationManager.notify(
            System.currentTimeMillis().toInt(),
            NotificationCompat.Builder(this, CHANNEL_RESULT)
                .setContentTitle("Download failed")
                .setContentText("$title — $reason")
                .setStyle(NotificationCompat.BigTextStyle().bigText("$title — $reason"))
                .setSmallIcon(android.R.drawable.stat_notify_error)
                .setContentIntent(contentIntent())
                .setAutoCancel(true)
                .build()
        )
    }

    override fun onDestroy() {
        super.onDestroy()
        serviceScope.cancel()
    }

    override fun onBind(intent: Intent?): IBinder? = null
}
