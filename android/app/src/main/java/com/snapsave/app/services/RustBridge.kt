package com.snapsave.app.services

import android.content.Context
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import android.util.Log
import com.snapsave.app.data.SettingsStore
import com.snapsave.core.FfiDownloadProgress
import com.snapsave.core.FfiDownloadProgressListener
import com.snapsave.core.FfiMediaType
import com.snapsave.core.SnapSaveEngine
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext
import java.io.File
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

object RustBridge {
    private const val TAG = "RustBridge"
    private const val BIO_WRAP_ALIAS = "SilkVaultBioWrapper"
    private const val BIO_KEY_FILE = "vault_bio_master.bin"

    private val ioScope = CoroutineScope(SupervisorJob() + Dispatchers.IO)
    private val initMutex = Mutex()
    @Volatile
    private var engine: SnapSaveEngine? = null

    private val _isInitialized = MutableStateFlow(false)
    val isInitialized: StateFlow<Boolean> = _isInitialized.asStateFlow()

    private val _progressFlow = MutableStateFlow<Map<String, DownloadProgressData>>(emptyMap())
    val progressFlow: StateFlow<Map<String, DownloadProgressData>> = _progressFlow.asStateFlow()

    private val _downloadsFlow = MutableStateFlow<List<DownloadRow>>(emptyList())
    val downloadsFlow: StateFlow<List<DownloadRow>> = _downloadsFlow.asStateFlow()

    private val _vaultStatusFlow = MutableStateFlow(VaultStatusInfo(false, false, 0, 0L))
    val vaultStatusFlow: StateFlow<VaultStatusInfo> = _vaultStatusFlow.asStateFlow()

    data class DownloadProgressData(
        val downloadId: String,
        val downloadedBytes: Long,
        val totalBytes: Long?,
        val speedBps: Long,
        val status: String
    )

    data class MediaFormatInfo(
        val formatId: String,
        val streamUrl: String,
        val quality: String,
        val isAudio: Boolean,
        val fileExt: String,
        val sizeBytes: Long?,
        val height: Int?,
        val bitrateKbps: Int?,
        val needsMux: Boolean,
        val audioUrl: String?
    )

    data class MediaInfoData(
        val originalUrl: String,
        val title: String,
        val thumbnail: String?,
        val author: String?,
        val durationSec: Long?,
        val platform: String,
        val formats: List<MediaFormatInfo>
    )

    data class PlaylistEntryData(
        val index: Int,
        val id: String,
        val title: String,
        val url: String,
        val durationSec: Long?,
        val thumbnail: String?,
        val uploader: String?
    )

    data class PlaylistInfoData(
        val title: String,
        val uploader: String?,
        val url: String,
        val entryCount: Int,
        val entries: List<PlaylistEntryData>
    )

    data class DownloadRow(
        val id: String,
        val url: String,
        val title: String,
        val platform: String,
        val mediaType: String,
        val quality: String,
        val filePath: String?,
        val fileSize: Long?,
        val downloadedBytes: Long,
        val status: String,
        val thumbnail: String?,
        val createdAt: String,
        val completedAt: String?,
        val isVault: Boolean
    )

    data class VaultStatusInfo(
        val initialized: Boolean,
        val unlocked: Boolean,
        val failedAttempts: Int,
        val lockoutRemainingSecs: Long
    )

    data class VaultEntryData(
        val id: String,
        val originalName: String,
        val encryptedPath: String,
        val mediaType: String,
        val fileSize: Long,
        val addedAt: String
    )

    data class VaultUnlockData(
        val entries: List<VaultEntryData>,
        val recoveryKey: String?,
        val unlockedKey: ByteArray
    )

    data class VaultAddResultData(
        val entry: VaultEntryData,
        val shredded: Boolean,
        val shredNote: String?
    )

    val isReady: Boolean
        get() = engine != null

    suspend fun initialize(context: Context) {
        if (engine != null) return
        initMutex.withLock {
            if (engine != null) return
            withContext(Dispatchers.IO) {
                try {
                    System.loadLibrary("snapsave_ffi")
                } catch (e: UnsatisfiedLinkError) {
                    Log.w(TAG, "Native library notice: ${e.message}")
                }
                val dbFile = File(context.filesDir, "snapsave.db")
                val vaultDir = File(context.filesDir, "vault").apply { mkdirs() }
                try {
                    val eng = SnapSaveEngine(
                        dbPath = dbFile.absolutePath,
                        vaultDir = vaultDir.absolutePath,
                        vaultKey = ByteArray(32)
                    )
                    eng.setMaxConcurrent(SettingsStore.state.value.maxConcurrent.toUInt())
                    eng.setProgressListener(object : FfiDownloadProgressListener {
                        override fun onProgress(progress: FfiDownloadProgress) {
                            val id = progress.downloadId
                            val statusName = progress.status.name
                            val current = _progressFlow.value.toMutableMap()
                            current[id] = DownloadProgressData(
                                downloadId = id,
                                downloadedBytes = progress.downloadedBytes.toLong(),
                                totalBytes = progress.totalBytes?.toLong(),
                                speedBps = progress.speedBps.toLong(),
                                status = statusName
                            )
                            _progressFlow.value = current
                            if (statusName == "COMPLETED" || statusName == "FAILED" ||
                                statusName == "CANCELLED" || statusName == "PAUSED"
                            ) {
                                ioScope.launch { refreshDownloadsInternal() }
                            }
                        }
                    })
                    engine = eng
                    _isInitialized.value = true
                    refreshDownloadsInternal()
                    refreshVaultStatusInternal()
                } catch (t: Throwable) {
                    Log.e(TAG, "SnapSaveEngine init failed: ${t.message}", t)
                }
            }
        }
    }

    private suspend fun ensureEngine(context: Context): SnapSaveEngine {
        if (engine == null) initialize(context)
        return engine ?: throw IllegalStateException("Engine failed to initialize")
    }

    fun detectPlatform(url: String): String {
        val eng = engine ?: return quickDetectPlatform(url)
        return runCatching { eng.detectPlatform(url).name }.getOrElse { quickDetectPlatform(url) }
    }

    private fun quickDetectPlatform(url: String): String {
        val u = url.lowercase()
        return when {
            u.contains("youtube.com") || u.contains("youtu.be") -> "YOUTUBE"
            u.contains("tiktok.com") -> "TIKTOK"
            u.contains("instagram.com") -> "INSTAGRAM"
            u.contains("facebook.com") || u.contains("fb.watch") -> "FACEBOOK"
            u.contains("twitter.com") || u.contains("x.com") -> "TWITTER"
            u.contains("reddit.com") || u.contains("redd.it") -> "REDDIT"
            u.contains("pinterest.") || u.contains("pin.it") -> "PINTEREST"
            else -> "UNKNOWN"
        }
    }

    suspend fun updateConcurrency(context: Context, maxConcurrent: Int) = withContext(Dispatchers.IO) {
        runCatching { ensureEngine(context).setMaxConcurrent(maxConcurrent.toUInt()) }
    }

    suspend fun fetchMediaInfo(context: Context, url: String): Result<MediaInfoData> = withContext(Dispatchers.IO) {
        runCatching {
            val eng = ensureEngine(context)
            val info = eng.fetchInfo(url)
            if (info.formats.isEmpty()) {
                throw IllegalStateException("No downloadable streams found for this link.")
            }
            MediaInfoData(
                originalUrl = info.originalUrl,
                title = info.title,
                thumbnail = info.thumbnail,
                author = info.author,
                durationSec = info.duration?.toLong(),
                platform = info.platform.name,
                formats = info.formats.map { f ->
                    MediaFormatInfo(
                        formatId = f.formatId,
                        streamUrl = f.url,
                        quality = f.quality,
                        isAudio = f.mediaType == FfiMediaType.AUDIO,
                        fileExt = f.fileExt,
                        sizeBytes = f.fileSize?.toLong(),
                        height = f.height?.toInt(),
                        bitrateKbps = f.bitrate?.toInt(),
                        needsMux = f.needsMux,
                        audioUrl = f.audioUrl
                    )
                }
            )
        }
    }

    suspend fun fetchPlaylist(context: Context, url: String): Result<PlaylistInfoData> = withContext(Dispatchers.IO) {
        runCatching {
            val eng = ensureEngine(context)
            val pl = eng.fetchPlaylist(url)
            PlaylistInfoData(
                title = pl.title,
                uploader = pl.uploader,
                url = pl.url,
                entryCount = pl.entryCount.toInt(),
                entries = pl.entries.map { e ->
                    PlaylistEntryData(
                        index = e.index.toInt(),
                        id = e.id,
                        title = e.title,
                        url = e.url,
                        durationSec = e.duration?.toLong(),
                        thumbnail = e.thumbnail,
                        uploader = e.uploader
                    )
                }
            )
        }
    }

    suspend fun checkDuplicateUrl(context: Context, url: String): DownloadRow? = withContext(Dispatchers.IO) {
        runCatching {
            ensureEngine(context).checkDuplicateUrl(url)?.toRow()
        }.getOrNull()
    }

    suspend fun startDownloadEx(
        context: Context,
        streamUrl: String,
        originalUrl: String,
        outputPath: String,
        title: String,
        quality: String,
        isAudio: Boolean,
        thumbnail: String?
    ): Result<String> = withContext(Dispatchers.IO) {
        runCatching {
            val eng = ensureEngine(context)
            val s = SettingsStore.state.value
            val id = eng.startDownloadEx(
                streamUrl = streamUrl,
                originalUrl = originalUrl,
                outputPath = outputPath,
                title = title,
                quality = quality,
                isAudio = isAudio,
                thumbnail = thumbnail,
                proxyUrl = s.proxyUrl.takeIf { it.isNotBlank() },
                cookiesHeader = s.cookiesHeader.takeIf { it.isNotBlank() },
                speedLimitKbps = s.speedLimitKbps.takeIf { it > 0 }?.toULong(),
                maxRetries = s.retries.toUInt()
            )
            refreshDownloadsInternal()
            id
        }
    }

    suspend fun updateDownloadMetadata(
        context: Context,
        id: String,
        filePath: String?,
        fileSize: Long?,
        thumbnail: String?,
        isVault: Boolean
    ) = withContext(Dispatchers.IO) {
        runCatching {
            ensureEngine(context).updateDownloadMetadata(
                id = id,
                filePath = filePath,
                fileSize = fileSize?.takeIf { it > 0 }?.toULong(),
                thumbnail = thumbnail,
                isVault = isVault
            )
            refreshDownloadsInternal()
        }
    }

    suspend fun pauseDownload(id: String): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            engine?.pauseDownload(id)
            refreshDownloadsInternal()
        }
    }

    suspend fun resumeDownload(id: String): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            engine?.resumeDownload(id)
            refreshDownloadsInternal()
        }
    }

    suspend fun cancelDownload(id: String): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            engine?.cancelDownload(id)
            refreshDownloadsInternal()
        }
    }

    suspend fun deleteDownload(id: String): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            engine?.deleteDownload(id)
            val m = _progressFlow.value.toMutableMap()
            m.remove(id)
            _progressFlow.value = m
            refreshDownloadsInternal()
        }
    }

    suspend fun clearDownloads(): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            engine?.clearDownloads()
            _progressFlow.value = emptyMap()
            refreshDownloadsInternal()
        }
    }

    suspend fun refreshDownloads() = withContext(Dispatchers.IO) {
        refreshDownloadsInternal()
    }

    private fun refreshDownloadsInternal() {
        val eng = engine ?: return
        runCatching {
            val rows = eng.listDownloads(null).map { it.toRow() }
            _downloadsFlow.value = rows
        }
    }

    suspend fun exportHistoryCsv(context: Context): Result<String> = withContext(Dispatchers.IO) {
        runCatching { ensureEngine(context).exportHistoryCsv() }
    }

    suspend fun exportHistoryJson(context: Context): Result<String> = withContext(Dispatchers.IO) {
        runCatching { ensureEngine(context).exportHistoryJson() }
    }

    // -----------------------------------------------------------------------
    // Vault PIN / Biometric / Shred / Backup
    // -----------------------------------------------------------------------

    suspend fun refreshVaultStatus(context: Context): VaultStatusInfo = withContext(Dispatchers.IO) {
        runCatching { ensureEngine(context) }
        refreshVaultStatusInternal()
    }

    private fun refreshVaultStatusInternal(): VaultStatusInfo {
        val eng = engine ?: return _vaultStatusFlow.value
        val st = eng.vaultStatus()
        val info = VaultStatusInfo(
            initialized = st.initialized,
            unlocked = st.unlocked,
            failedAttempts = st.failedAttempts.toInt(),
            lockoutRemainingSecs = st.lockoutRemainingSecs
        )
        _vaultStatusFlow.value = info
        return info
    }

    suspend fun vaultUnlockPin(context: Context, pin: String): Result<VaultUnlockData> = withContext(Dispatchers.IO) {
        runCatching {
            val eng = ensureEngine(context)
            val res = eng.vaultUnlockPin(pin)
            if (SettingsStore.state.value.biometricEnabled) {
                storeBiometricWrappedKey(context, res.unlockedKey)
            }
            refreshVaultStatusInternal()
            VaultUnlockData(
                entries = res.entries.map { it.toData() },
                recoveryKey = res.recoveryKey,
                unlockedKey = res.unlockedKey
            )
        }.also {
            refreshVaultStatusInternal()
        }
    }

    suspend fun vaultUnlockBiometric(context: Context): Result<List<VaultEntryData>> = withContext(Dispatchers.IO) {
        runCatching {
            val eng = ensureEngine(context)
            val key = unwrapBiometricKey(context)
                ?: throw IllegalStateException("Biometric key not enrolled. Unlock with your 6-digit PIN first.")
            val entries = eng.vaultUnlockKey(key).map { it.toData() }
            refreshVaultStatusInternal()
            entries
        }
    }

    fun hasBiometricKey(context: Context): Boolean = File(context.filesDir, BIO_KEY_FILE).exists()

    fun clearBiometricKey(context: Context) {
        File(context.filesDir, BIO_KEY_FILE).delete()
    }

    fun storeBiometricWrappedKey(context: Context, masterKey: ByteArray) {
        runCatching {
            val wrapKey = getOrCreateBioWrapperKey()
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.ENCRYPT_MODE, wrapKey)
            val blob = cipher.iv + cipher.doFinal(masterKey)
            File(context.filesDir, BIO_KEY_FILE).writeBytes(blob)
        }
    }

    private fun unwrapBiometricKey(context: Context): ByteArray? {
        val file = File(context.filesDir, BIO_KEY_FILE)
        if (!file.exists()) return null
        return runCatching {
            val blob = file.readBytes()
            if (blob.size <= 12) return null
            val wrapKey = getOrCreateBioWrapperKey()
            val cipher = Cipher.getInstance("AES/GCM/NoPadding")
            cipher.init(Cipher.DECRYPT_MODE, wrapKey, GCMParameterSpec(128, blob, 0, 12))
            val key = cipher.doFinal(blob, 12, blob.size - 12)
            key.takeIf { it.size == 32 }
        }.getOrNull()
    }

    private fun getOrCreateBioWrapperKey(): SecretKey {
        val ks = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        if (!ks.containsAlias(BIO_WRAP_ALIAS)) {
            val kg = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
            kg.init(
                KeyGenParameterSpec.Builder(
                    BIO_WRAP_ALIAS,
                    KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT
                )
                    .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                    .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                    .setKeySize(256)
                    .build()
            )
            kg.generateKey()
        }
        return ks.getKey(BIO_WRAP_ALIAS, null) as SecretKey
    }

    fun vaultLock() {
        engine?.vaultLock()
        refreshVaultStatusInternal()
    }

    suspend fun vaultChangePin(context: Context, oldPin: String, newPin: String): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            ensureEngine(context).vaultChangePin(oldPin, newPin)
        }
    }

    suspend fun vaultRecover(context: Context, recoveryKey: String, newPin: String): Result<VaultUnlockData> = withContext(Dispatchers.IO) {
        runCatching {
            val eng = ensureEngine(context)
            val res = eng.vaultRecover(recoveryKey, newPin)
            if (SettingsStore.state.value.biometricEnabled) {
                storeBiometricWrappedKey(context, res.unlockedKey)
            }
            refreshVaultStatusInternal()
            VaultUnlockData(
                entries = res.entries.map { it.toData() },
                recoveryKey = null,
                unlockedKey = res.unlockedKey
            )
        }
    }

    suspend fun vaultList(context: Context): Result<List<VaultEntryData>> = withContext(Dispatchers.IO) {
        runCatching {
            ensureEngine(context).vaultList().map { it.toData() }
        }
    }

    suspend fun vaultAddEx(
        context: Context,
        sourcePath: String,
        mediaType: FfiMediaType,
        displayName: String? = null,
        deleteOriginal: Boolean = false
    ): Result<VaultAddResultData> = withContext(Dispatchers.IO) {
        runCatching {
            val out = ensureEngine(context).vaultAddEx(sourcePath, mediaType, displayName, deleteOriginal)
            VaultAddResultData(
                entry = out.entry.toData(),
                shredded = out.shredded,
                shredNote = out.shredNote
            )
        }
    }

    suspend fun vaultDecrypt(context: Context, entryId: String, outputPath: String): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            ensureEngine(context).vaultDecrypt(entryId, outputPath)
        }
    }

    suspend fun vaultDelete(context: Context, entryId: String): Result<Unit> = withContext(Dispatchers.IO) {
        runCatching {
            ensureEngine(context).vaultDelete(entryId)
        }
    }

    suspend fun vaultExportBackup(context: Context, destPath: String): Result<Int> = withContext(Dispatchers.IO) {
        runCatching {
            ensureEngine(context).vaultExportBackup(destPath).toInt()
        }
    }

    suspend fun vaultImportBackup(context: Context, srcPath: String): Result<Int> = withContext(Dispatchers.IO) {
        runCatching {
            ensureEngine(context).vaultImportBackup(srcPath).toInt()
        }
    }

    private fun com.snapsave.core.FfiDownloadRecord.toRow() = DownloadRow(
        id = id,
        url = url,
        title = title,
        platform = platform.name,
        mediaType = mediaType.name,
        quality = quality,
        filePath = filePath,
        fileSize = fileSize?.toLong(),
        downloadedBytes = downloadedBytes.toLong(),
        status = status.name,
        thumbnail = thumbnail,
        createdAt = createdAt,
        completedAt = completedAt,
        isVault = isVault
    )

    private fun com.snapsave.core.FfiVaultEntry.toData() = VaultEntryData(
        id = id,
        originalName = originalName,
        encryptedPath = encryptedPath,
        mediaType = mediaType.name,
        fileSize = fileSize.toLong(),
        addedAt = addedAt
    )
}
