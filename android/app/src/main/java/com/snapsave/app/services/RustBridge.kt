package com.snapsave.app.services

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Log
import com.snapsave.core.FfiDownloadProgress
import com.snapsave.core.FfiDownloadProgressListener
import com.snapsave.core.FfiMediaType
import com.snapsave.core.SnapSaveEngine
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.withContext
import java.io.File
import java.security.KeyStore
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Kotlin singleton that initializes and wraps the Rust core engine via UniFFI.
 */
object RustBridge {
    private const val TAG = "RustBridge"

    // Keystore alias for the key that WRAPS the vault master key. Keystore keys are not
    // extractable (`secretKey.encoded` is null), so the master key itself lives wrapped
    // on disk and is unwrapped in memory on every start.
    private const val WRAP_ALIAS = "SnapSaveVaultKeyWrapper"
    private const val WRAPPED_KEY_FILE = "vault_master.bin"
    private const val FALLBACK_KEY_FILE = "vault_master.fallback"

    private var engine: SnapSaveEngine? = null

    // Progress updates flow
    private val _progressFlow = MutableStateFlow<Map<String, DownloadProgressData>>(emptyMap())
    val progressFlow: StateFlow<Map<String, DownloadProgressData>> = _progressFlow.asStateFlow()

    data class DownloadProgressData(
        val downloadId: String,
        val downloadedBytes: Long,
        val totalBytes: Long?,
        val speedBps: Long,
        val status: String
    )

    data class MediaFormatInfo(
        val formatId: String,
        val quality: String,
        val isAudio: Boolean,
        val fileExt: String,
        val sizeBytes: Long?,
        val height: Int?
    )

    data class MediaInfoData(
        val title: String,
        val thumbnail: String?,
        val author: String?,
        val durationSec: Long?,
        val platform: String,
        val formats: List<MediaFormatInfo>
    ) {
        val videoFormats: List<String>
            get() = formats.filter { !it.isAudio }.map { it.quality }.distinct()
        val audioQuality: String
            get() = formats.filter { it.isAudio }.firstOrNull()?.quality ?: "128kbps"
    }

    data class DownloadRow(
        val id: String,
        val title: String,
        val mediaType: String,
        val quality: String,
        val filePath: String?,
        val fileSize: Long?,
        val downloadedBytes: Long,
        val totalBytes: Long?,
        val speedBps: Long,
        val status: String,
        val createdAt: String
    )

    /** True once the native engine is loaded and initialized. */
    val isReady: Boolean
        get() = engine != null

    /** Platform name for a link, from the Rust detector ("TikTok", "YouTube", …). */
    fun detectPlatform(url: String): String {
        val eng = engine ?: return "Unknown"
        return try {
            eng.detectPlatform(url).name
        } catch (e: Throwable) {
            "Unknown"
        }
    }

    fun initialize(context: Context) {
        if (engine != null) return

        try {
            System.loadLibrary("snapsave_ffi")
            Log.i(TAG, "Native library libsnapsave_ffi.so loaded successfully.")
        } catch (e: UnsatisfiedLinkError) {
            Log.w(TAG, "Native library load notice: ${e.message}")
        }

        val dbFile = File(context.filesDir, "snapsave.db")
        val vaultDir = File(context.filesDir, "vault").apply { mkdirs() }
        val vaultKey = getOrCreateVaultKey(context)

        try {
            val eng = SnapSaveEngine(
                dbPath = dbFile.absolutePath,
                vaultDir = vaultDir.absolutePath,
                vaultKey = vaultKey
            )
            eng.setProgressListener(object : FfiDownloadProgressListener {
                override fun onProgress(progress: FfiDownloadProgress) {
                    val current = _progressFlow.value.toMutableMap()
                    current[progress.downloadId] = DownloadProgressData(
                        downloadId = progress.downloadId,
                        downloadedBytes = progress.downloadedBytes.toLong(),
                        totalBytes = progress.totalBytes?.toLong(),
                        speedBps = progress.speedBps.toLong(),
                        status = progress.status.name
                    )
                    _progressFlow.value = current
                }
            })
            engine = eng
            Log.i(TAG, "SnapSave Rust Engine initialized at ${dbFile.absolutePath}")
        } catch (e: Throwable) {
            Log.e(TAG, "SnapSaveEngine initialization failed: ${e.message}")
        }
    }

    /**
     * A random 32-byte master key, wrapped by a hardware Keystore AES-GCM key.
     *
     * The previous implementation called `secretKey.encoded`, which is always null for
     * Keystore keys, and so silently fell back to SHA-256 of a constant string — a vault
     * key that was effectively public. This version generates a random key and persists
     * only its wrapped form.
     */
    private fun getOrCreateVaultKey(context: Context): ByteArray {
        return try {
            val keyStore = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }

            if (!keyStore.containsAlias(WRAP_ALIAS)) {
                val keyGenerator = KeyGenerator.getInstance(
                    KeyProperties.KEY_ALGORITHM_AES,
                    "AndroidKeyStore"
                )
                val keyGenParameterSpec = KeyGenParameterSpec.Builder(
                    WRAP_ALIAS,
                    KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
                )
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build()
                keyGenerator.init(keyGenParameterSpec)
                keyGenerator.generateKey()
            }

            val wrapKey = keyStore.getKey(WRAP_ALIAS, null) as SecretKey
            val file = File(context.filesDir, WRAPPED_KEY_FILE)

            if (file.exists()) {
                val blob = file.readBytes()
                if (blob.size > 12) {
                    val cipher = Cipher.getInstance("AES/GCM/NoPadding")
                    cipher.init(Cipher.DECRYPT_MODE, wrapKey, GCMParameterSpec(128, blob, 0, 12))
                    val plain = cipher.doFinal(blob, 12, blob.size - 12)
                    if (plain.size == 32) return plain
                }
                // Corrupt wrapper: start over rather than crash.
                file.delete()
            }

            val newKey = ByteArray(32).also { SecureRandom().nextBytes(it) }
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, wrapKey)
            val iv = cipher.iv
            val ciphertext = cipher.doFinal(newKey)
            file.writeBytes(iv + ciphertext)
            newKey
        } catch (e: Exception) {
            Log.w(TAG, "Keystore vault key unavailable (${e.message}); using per-install random key")
            // Last resort, still never a constant: an app-private random key. filesDir is
            // not readable by other apps on modern Android.
            val fallback = File(context.filesDir, FALLBACK_KEY_FILE)
            if (fallback.exists() && fallback.length() == 32L) {
                fallback.readBytes()
            } else {
                val key = ByteArray(32).also { SecureRandom().nextBytes(it) }
                fallback.writeBytes(key)
                key
            }
        }
    }

    /**
     * Fetch real metadata for a link. Returns a failure instead of fabricated data when
     * the engine cannot handle the URL, so the caller can show an honest error.
     */
    suspend fun fetchMediaInfo(url: String): Result<MediaInfoData> = withContext(Dispatchers.IO) {
        val eng = engine
            ?: return@withContext Result.failure(IllegalStateException("Engine not initialized"))

        try {
            val info = eng.fetchInfo(url)
            if (info.formats.isEmpty()) {
                return@withContext Result.failure(
                    IllegalStateException("No downloadable streams found for this link")
                )
            }

            val formats = info.formats.map { f ->
                MediaFormatInfo(
                    formatId = f.formatId,
                    quality = f.quality,
                    isAudio = f.mediaType == FfiMediaType.AUDIO,
                    fileExt = f.fileExt,
                    sizeBytes = f.fileSize?.toLong(),
                    height = f.height?.toInt()
                )
            }

            Result.success(
                MediaInfoData(
                    title = info.title,
                    thumbnail = info.thumbnail,
                    author = info.author,
                    durationSec = info.duration?.toLong(),
                    platform = info.platform.name,
                    formats = formats
                )
            )
        } catch (e: Throwable) {
            Log.w(TAG, "fetchInfo failed: ${e.message}")
            Result.failure(e)
        }
    }

    /** Start a download that is also recorded in history. */
    fun startDownloadTracked(
        url: String,
        outputPath: String,
        title: String,
        quality: String,
        isAudio: Boolean
    ): Result<String> {
        val eng = engine ?: return Result.failure(IllegalStateException("Engine not initialized"))
        return try {
            Result.success(
                eng.startDownloadTracked(url, outputPath, title, quality, isAudio)
            )
        } catch (e: Throwable) {
            Result.failure(e)
        }
    }

    fun startDownload(url: String, outputPath: String): Result<String> {
        val eng = engine ?: return Result.failure(IllegalStateException("Engine not initialized"))
        return try {
            Result.success(eng.startDownload(url, outputPath))
        } catch (e: Throwable) {
            Result.failure(e)
        }
    }

    fun pauseDownload(id: String) {
        try {
            engine?.pauseDownload(id)
        } catch (e: Throwable) {
            Log.w(TAG, "pauseDownload: ${e.message}")
        }
    }

    fun resumeDownload(id: String) {
        try {
            engine?.resumeDownload(id)
        } catch (e: Throwable) {
            Log.w(TAG, "resumeDownload: ${e.message}")
        }
    }

    fun cancelDownload(id: String) {
        try {
            engine?.cancelDownload(id)
        } catch (e: Throwable) {
            Log.w(TAG, "cancelDownload: ${e.message}")
        }
    }

    /**
     * History rows merged with live progress. Returns an empty list when the engine is
     * unavailable rather than fabricating entries.
     */
    fun downloadsSnapshot(): List<DownloadRow> {
        val eng = engine ?: return emptyList()
        return try {
            eng.listDownloads(null).map { r ->
                val live = _progressFlow.value[r.id]
                DownloadRow(
                    id = r.id,
                    title = r.title,
                    mediaType = r.mediaType.name,
                    quality = r.quality,
                    filePath = r.filePath,
                    fileSize = r.fileSize?.toLong(),
                    downloadedBytes = live?.downloadedBytes ?: r.downloadedBytes.toLong(),
                    totalBytes = live?.totalBytes ?: r.fileSize?.toLong(),
                    speedBps = live?.speedBps ?: 0L,
                    status = live?.status ?: r.status.name,
                    createdAt = r.createdAt
                )
            }
        } catch (e: Throwable) {
            Log.w(TAG, "listDownloads: ${e.message}")
            emptyList()
        }
    }

    fun deleteDownload(id: String) {
        try {
            engine?.deleteDownload(id)
        } catch (e: Throwable) {
            Log.w(TAG, "deleteDownload: ${e.message}")
        }
    }

    /** Move a finished download into the encrypted vault. */
    fun addToVault(sourcePath: String, isAudio: Boolean): Result<String> {
        val eng = engine ?: return Result.failure(IllegalStateException("Engine not initialized"))
        return try {
            val mediaType = if (isAudio) FfiMediaType.AUDIO else FfiMediaType.VIDEO
            val entry = eng.vaultAdd(sourcePath, mediaType)
            Result.success(entry.originalName)
        } catch (e: Throwable) {
            Result.failure(e)
        }
    }

    fun formatDate(iso: String): String = try {
        val date = java.time.OffsetDateTime.parse(iso).toLocalDate()
        val today = java.time.LocalDate.now()
        when (date) {
            today -> "Today"
            today.minusDays(1) -> "Yesterday"
            else -> date.toString()
        }
    } catch (e: Exception) {
        ""
    }

    // ── Formatting helpers shared by the UI ─────────────────────────────────

    fun formatBytes(bytes: Long?): String {
        if (bytes == null || bytes <= 0) return "--"
        val kb = bytes / 1024.0
        val mb = kb / 1024.0
        val gb = mb / 1024.0
        return when {
            gb >= 1.0 -> String.format("%.2f GB", gb)
            mb >= 1.0 -> String.format("%.1f MB", mb)
            kb >= 1.0 -> String.format("%.1f KB", kb)
            else -> "$bytes B"
        }
    }

    fun formatSpeed(bps: Long): String =
        if (bps <= 0) "--" else "${formatBytes(bps)}/s"

    fun formatDuration(seconds: Long?): String {
        if (seconds == null || seconds <= 0) return ""
        val h = seconds / 3600
        val m = (seconds % 3600) / 60
        val s = seconds % 60
        return if (h > 0) String.format("%d:%02d:%02d", h, m, s)
        else String.format("%d:%02d", m, s)
    }
}
