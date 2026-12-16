package com.snapsave.app

import android.app.Application
import android.app.NotificationChannel
import android.app.NotificationManager
import android.graphics.Bitmap
import android.os.Build
import coil.ImageLoader
import coil.ImageLoaderFactory
import coil.decode.VideoFrameDecoder
import coil.disk.DiskCache
import coil.memory.MemoryCache
import com.snapsave.app.data.SettingsStore
import com.snapsave.app.services.RustBridge
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.launch

class SnapSaveApp : Application(), ImageLoaderFactory {

    private val appScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)

    companion object {
        const val DOWNLOAD_CHANNEL_ID = "silk_downloads"
        const val DOWNLOAD_CHANNEL_NAME = "SILK Downloads"

        lateinit var instance: SnapSaveApp
            private set
    }

    override fun onCreate() {
        super.onCreate()
        instance = this
        SettingsStore.init(this)
        createNotificationChannels()
        // Initialize SQLite + Tokio runtime off the main thread so cold start is instantaneous.
        appScope.launch {
            RustBridge.initialize(this@SnapSaveApp)
        }
    }

    override fun newImageLoader(): ImageLoader {
        return ImageLoader.Builder(this)
            .components {
                add(VideoFrameDecoder.Factory())
            }
            .memoryCache {
                MemoryCache.Builder(this)
                    .maxSizePercent(0.10) // Cap thumbnails to 10% of heap for low RAM phones
                    .build()
            }
            .diskCache {
                DiskCache.Builder()
                    .directory(cacheDir.resolve("coil_thumbs"))
                    .maxSizeBytes(32L * 1024L * 1024L) // 32 MB tight cache
                    .build()
            }
            .bitmapConfig(Bitmap.Config.RGB_565) // Halves decoded thumbnail memory footprint
            .allowHardware(true)
            .crossfade(140)
            .build()
    }

    private fun createNotificationChannels() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val downloadChannel = NotificationChannel(
                DOWNLOAD_CHANNEL_ID,
                DOWNLOAD_CHANNEL_NAME,
                NotificationManager.IMPORTANCE_LOW
            ).apply {
                description = "Active downloads and media processing"
                setShowBadge(false)
            }
            getSystemService(NotificationManager::class.java)
                ?.createNotificationChannel(downloadChannel)
        }
    }
}
