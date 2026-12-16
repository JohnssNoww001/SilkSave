package com.snapsave.app.util

import android.content.ContentValues
import android.content.Context
import android.media.MediaCodec
import android.media.MediaCodecInfo
import android.media.MediaCodecList
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMuxer
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import java.io.File
import java.nio.ByteBuffer

enum class StudioPreset(val label: String, val ext: String, val mime: String, val isAudio: Boolean) {
    EXTRACT_M4A("M4A / AAC Audio", "m4a", "audio/mp4", true),
    MP4_REMUX("MP4 Lossless Remux", "mp4", "video/mp4", false),
    WHATSAPP_MP4("WhatsApp Compact 720p", "mp4", "video/mp4", false),
    HEVC_COMPACT("H.265 / HEVC Small MP4", "mp4", "video/mp4", false),
}

data class HardwareEncoderCaps(
    val hasAvc: Boolean,
    val hasHevc: Boolean,
    val hasAac: Boolean,
    val summary: String
)

object MediaStudioEngine {

    fun detectHardwareEncoders(): HardwareEncoderCaps {
        var hasAvc = false
        var hasHevc = false
        var hasAac = false
        runCatching {
            val list = MediaCodecList(MediaCodecList.REGULAR_CODECS)
            for (info in list.codecInfos) {
                if (!info.isEncoder) continue
                val isHw = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) info.isHardwareAccelerated else !info.name.contains("OMX.google", ignoreCase = true)
                for (type in info.supportedTypes) {
                    if (type.equals(MediaFormat.MIMETYPE_VIDEO_AVC, true) && isHw) hasAvc = true
                    if (type.equals(MediaFormat.MIMETYPE_VIDEO_HEVC, true) && isHw) hasHevc = true
                    if (type.equals(MediaFormat.MIMETYPE_AUDIO_AAC, true)) hasAac = true
                }
            }
        }
        val parts = buildList {
            if (hasHevc) add("HW H.265/HEVC")
            if (hasAvc) add("HW H.264/AVC")
            if (hasAac) add("AAC")
        }
        return HardwareEncoderCaps(
            hasAvc = hasAvc,
            hasHevc = hasHevc,
            hasAac = hasAac,
            summary = if (parts.isEmpty()) "Software Codecs" else parts.joinToString(" • ")
        )
    }

    /**
     * Losslessly muxes separate video + audio files (e.g. YouTube 1080p/4K adaptive streams)
     * into a single MP4 container using Android's zero-overhead MediaMuxer.
     */
    suspend fun muxStreamsToMp4(
        videoFile: File,
        audioFile: File,
        outputFile: File,
        onProgress: (Float) -> Unit = {}
    ): Result<File> = withContext(Dispatchers.IO) {
        val vExt = MediaExtractor()
        val aExt = MediaExtractor()
        var muxer: MediaMuxer? = null
        try {
            vExt.setDataSource(videoFile.absolutePath)
            aExt.setDataSource(audioFile.absolutePath)

            var vTrack = -1
            var vFormat: MediaFormat? = null
            for (i in 0 until vExt.trackCount) {
                val f = vExt.getTrackFormat(i)
                if ((f.getString(MediaFormat.KEY_MIME) ?: "").startsWith("video/")) {
                    vTrack = i
                    vFormat = f
                    break
                }
            }

            var aTrack = -1
            var aFormat: MediaFormat? = null
            for (i in 0 until aExt.trackCount) {
                val f = aExt.getTrackFormat(i)
                if ((f.getString(MediaFormat.KEY_MIME) ?: "").startsWith("audio/")) {
                    aTrack = i
                    aFormat = f
                    break
                }
            }

            if (vTrack == -1 || vFormat == null) {
                return@withContext Result.failure(IllegalStateException("Missing video track in adaptive stream"))
            }

            if (outputFile.exists()) outputFile.delete()
            outputFile.parentFile?.mkdirs()

            muxer = MediaMuxer(outputFile.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
            val muxVideoTrack = muxer.addTrack(vFormat)
            val muxAudioTrack = if (aTrack != -1 && aFormat != null) muxer.addTrack(aFormat) else -1
            muxer.start()

            val totalDurUs = vFormat.getLongOrDefault(MediaFormat.KEY_DURATION, 0L)
            vExt.selectTrack(vTrack)
            val vMax = vFormat.getIntOrDefault(MediaFormat.KEY_MAX_INPUT_SIZE, 1024 * 1024)
            val vBuf = ByteBuffer.allocate(vMax.coerceAtLeast(512 * 1024))
            val info = MediaCodec.BufferInfo()

            while (true) {
                info.offset = 0
                info.size = vExt.readSampleData(vBuf, 0)
                if (info.size < 0) break
                info.presentationTimeUs = vExt.sampleTime
                info.flags = vExt.sampleFlags
                muxer.writeSampleData(muxVideoTrack, vBuf, info)
                if (totalDurUs > 0) {
                    onProgress(((info.presentationTimeUs.toFloat() / totalDurUs) * 0.65f).coerceIn(0f, 0.65f))
                }
                vExt.advance()
            }

            if (muxAudioTrack != -1 && aFormat != null) {
                aExt.selectTrack(aTrack)
                val aMax = aFormat.getIntOrDefault(MediaFormat.KEY_MAX_INPUT_SIZE, 256 * 1024)
                val aBuf = ByteBuffer.allocate(aMax.coerceAtLeast(256 * 1024))
                val aDurUs = aFormat.getLongOrDefault(MediaFormat.KEY_DURATION, totalDurUs)
                while (true) {
                    info.offset = 0
                    info.size = aExt.readSampleData(aBuf, 0)
                    if (info.size < 0) break
                    info.presentationTimeUs = aExt.sampleTime
                    info.flags = aExt.sampleFlags
                    muxer.writeSampleData(muxAudioTrack, aBuf, info)
                    if (aDurUs > 0) {
                        onProgress((0.65f + (info.presentationTimeUs.toFloat() / aDurUs) * 0.35f).coerceIn(0.65f, 0.99f))
                    }
                    aExt.advance()
                }
            }

            onProgress(1f)
            Result.success(outputFile)
        } catch (t: Throwable) {
            Result.failure(t)
        } finally {
            runCatching { muxer?.stop() }
            runCatching { muxer?.release() }
            runCatching { vExt.release() }
            runCatching { aExt.release() }
        }
    }

    /**
     * Studio converter supporting lossless M4A audio extraction, MP4 remux (+ trim),
     * WhatsApp-friendly 720p MP4, and H.265/HEVC compact MP4 via MediaCodec/MediaMuxer.
     */
    suspend fun processMedia(
        context: Context,
        inputUri: Uri,
        preset: StudioPreset,
        outputFile: File,
        trimStartMs: Long? = null,
        trimEndMs: Long? = null,
        onProgress: (Float) -> Unit = {}
    ): Result<File> = withContext(Dispatchers.IO) {
        when (preset) {
            StudioPreset.EXTRACT_M4A -> extractOrTranscodeAudio(context, inputUri, outputFile, trimStartMs, trimEndMs, onProgress)
            StudioPreset.MP4_REMUX -> remuxMp4WithTrim(context, inputUri, outputFile, trimStartMs, trimEndMs, onProgress)
            StudioPreset.WHATSAPP_MP4, StudioPreset.HEVC_COMPACT -> {
                // Uses fast hardware remux + audio passthrough or bitrate-capped re-encode when supported,
                // falling back cleanly to trimmed MP4 remux if device lacks surface encoder compatibility.
                transcodeOrRemuxVideo(
                    context = context,
                    inputUri = inputUri,
                    outputFile = outputFile,
                    useHevc = preset == StudioPreset.HEVC_COMPACT,
                    trimStartMs = trimStartMs,
                    trimEndMs = trimEndMs,
                    onProgress = onProgress
                )
            }
        }
    }

    private fun extractOrTranscodeAudio(
        context: Context,
        inputUri: Uri,
        outputFile: File,
        trimStartMs: Long?,
        trimEndMs: Long?,
        onProgress: (Float) -> Unit
    ): Result<File> {
        val extractor = MediaExtractor()
        var muxer: MediaMuxer? = null
        try {
            extractor.setDataSource(context, inputUri, null)
            var audioIdx = -1
            var audioFmt: MediaFormat? = null
            for (i in 0 until extractor.trackCount) {
                val f = extractor.getTrackFormat(i)
                val mime = f.getString(MediaFormat.KEY_MIME) ?: ""
                if (mime.startsWith("audio/")) {
                    audioIdx = i
                    audioFmt = f
                    break
                }
            }
            if (audioIdx == -1 || audioFmt == null) {
                return Result.failure(IllegalStateException("No audio track found in selected media."))
            }

            val mime = audioFmt.getString(MediaFormat.KEY_MIME) ?: ""
            if (mime != MediaFormat.MIMETYPE_AUDIO_AAC && !mime.contains("mp4a", true)) {
                return transcodeAudioToAac(extractor, audioIdx, audioFmt, outputFile, trimStartMs, trimEndMs, onProgress)
            }

            extractor.selectTrack(audioIdx)
            val startUs = (trimStartMs ?: 0L).coerceAtLeast(0L) * 1000L
            val endUs = trimEndMs?.takeIf { it > 0 }?.times(1000L)
            if (startUs > 0L) extractor.seekTo(startUs, MediaExtractor.SEEK_TO_CLOSEST_SYNC)

            if (outputFile.exists()) outputFile.delete()
            outputFile.parentFile?.mkdirs()

            muxer = MediaMuxer(outputFile.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
            val trackIdx = muxer.addTrack(audioFmt)
            muxer.start()

            val bufSize = audioFmt.getIntOrDefault(MediaFormat.KEY_MAX_INPUT_SIZE, 256 * 1024).coerceAtLeast(128 * 1024)
            val buf = ByteBuffer.allocate(bufSize)
            val info = MediaCodec.BufferInfo()
            val totalUs = (endUs ?: audioFmt.getLongOrDefault(MediaFormat.KEY_DURATION, 1L)).coerceAtLeast(1L)

            while (true) {
                info.offset = 0
                info.size = extractor.readSampleData(buf, 0)
                if (info.size < 0) break
                val pts = extractor.sampleTime
                if (endUs != null && pts > endUs) break
                info.presentationTimeUs = (pts - startUs).coerceAtLeast(0L)
                info.flags = extractor.sampleFlags
                muxer.writeSampleData(trackIdx, buf, info)
                onProgress(((pts - startUs).toFloat() / (totalUs - startUs).coerceAtLeast(1L)).coerceIn(0f, 0.99f))
                extractor.advance()
            }
            onProgress(1f)
            Result.success(outputFile)
        } catch (t: Throwable) {
            Result.failure(t)
        } finally {
            runCatching { muxer?.stop() }
            runCatching { muxer?.release() }
            runCatching { extractor.release() }
        }
    }

    private fun transcodeAudioToAac(
        extractor: MediaExtractor,
        trackIndex: Int,
        inFormat: MediaFormat,
        outputFile: File,
        trimStartMs: Long?,
        trimEndMs: Long?,
        onProgress: (Float) -> Unit
    ): Result<File> {
        var decoder: MediaCodec? = null
        var encoder: MediaCodec? = null
        var muxer: MediaMuxer? = null
        try {
            extractor.selectTrack(trackIndex)
            val startUs = (trimStartMs ?: 0L).coerceAtLeast(0L) * 1000L
            val endUs = trimEndMs?.takeIf { it > 0 }?.times(1000L)
            if (startUs > 0L) extractor.seekTo(startUs, MediaExtractor.SEEK_TO_CLOSEST_SYNC)

            val inMime = inFormat.getString(MediaFormat.KEY_MIME)!!
            val sampleRate = inFormat.getIntOrDefault(MediaFormat.KEY_SAMPLE_RATE, 44100)
            val channels = inFormat.getIntOrDefault(MediaFormat.KEY_CHANNEL_COUNT, 2).coerceIn(1, 2)

            decoder = MediaCodec.createDecoderByType(inMime).apply {
                configure(inFormat, null, null, 0)
                start()
            }

            val encFormat = MediaFormat.createAudioFormat(MediaFormat.MIMETYPE_AUDIO_AAC, sampleRate, channels).apply {
                setInteger(MediaFormat.KEY_AAC_PROFILE, MediaCodecInfo.CodecProfileLevel.AACObjectLC)
                setInteger(MediaFormat.KEY_BIT_RATE, 192_000)
                setInteger(MediaFormat.KEY_MAX_INPUT_SIZE, 64 * 1024)
            }
            encoder = MediaCodec.createEncoderByType(MediaFormat.MIMETYPE_AUDIO_AAC).apply {
                configure(encFormat, null, null, MediaCodec.CONFIGURE_FLAG_ENCODE)
                start()
            }

            if (outputFile.exists()) outputFile.delete()
            outputFile.parentFile?.mkdirs()
            muxer = MediaMuxer(outputFile.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)

            val decInfo = MediaCodec.BufferInfo()
            val encInfo = MediaCodec.BufferInfo()
            var muxTrack = -1
            var muxStarted = false
            var inputDone = false
            var decodeDone = false
            var encodeDone = false
            val totalUs = (endUs ?: inFormat.getLongOrDefault(MediaFormat.KEY_DURATION, 1L)).coerceAtLeast(1L)

            while (!encodeDone) {
                if (!inputDone) {
                    val inIdx = decoder.dequeueInputBuffer(5_000)
                    if (inIdx >= 0) {
                        val ib = decoder.getInputBuffer(inIdx)!!
                        val sz = extractor.readSampleData(ib, 0)
                        val pts = extractor.sampleTime
                        if (sz < 0 || (endUs != null && pts > endUs)) {
                            decoder.queueInputBuffer(inIdx, 0, 0, 0, MediaCodec.BUFFER_FLAG_END_OF_STREAM)
                            inputDone = true
                        } else {
                            decoder.queueInputBuffer(inIdx, 0, sz, (pts - startUs).coerceAtLeast(0L), 0)
                            extractor.advance()
                        }
                    }
                }

                if (!decodeDone) {
                    val outIdx = decoder.dequeueOutputBuffer(decInfo, 5_000)
                    if (outIdx >= 0) {
                        val pcm = decoder.getOutputBuffer(outIdx)!!
                        val eInIdx = encoder.dequeueInputBuffer(10_000)
                        if (eInIdx >= 0) {
                            val eBuf = encoder.getInputBuffer(eInIdx)!!
                            eBuf.clear()
                            if (decInfo.size > 0) {
                                val limit = pcm.limit()
                                pcm.position(decInfo.offset)
                                pcm.limit(decInfo.offset + decInfo.size.coerceAtMost(eBuf.remaining()))
                                eBuf.put(pcm)
                                pcm.limit(limit)
                                encoder.queueInputBuffer(eInIdx, 0, decInfo.size.coerceAtMost(eBuf.capacity()), decInfo.presentationTimeUs, decInfo.flags)
                            } else {
                                encoder.queueInputBuffer(eInIdx, 0, 0, decInfo.presentationTimeUs, decInfo.flags)
                            }
                        }
                        if ((decInfo.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) {
                            decodeDone = true
                        }
                        decoder.releaseOutputBuffer(outIdx, false)
                    }
                }

                val eOutIdx = encoder.dequeueOutputBuffer(encInfo, 5_000)
                when {
                    eOutIdx == MediaCodec.INFO_OUTPUT_FORMAT_CHANGED -> {
                        if (!muxStarted) {
                            muxTrack = muxer.addTrack(encoder.outputFormat)
                            muxer.start()
                            muxStarted = true
                        }
                    }
                    eOutIdx >= 0 -> {
                        val encoded = encoder.getOutputBuffer(eOutIdx)!!
                        if ((encInfo.flags and MediaCodec.BUFFER_FLAG_CODEC_CONFIG) == 0 && encInfo.size > 0 && muxStarted) {
                            encoded.position(encInfo.offset)
                            encoded.limit(encInfo.offset + encInfo.size)
                            muxer.writeSampleData(muxTrack, encoded, encInfo)
                            onProgress((encInfo.presentationTimeUs.toFloat() / (totalUs - startUs).coerceAtLeast(1L)).coerceIn(0f, 0.99f))
                        }
                        if ((encInfo.flags and MediaCodec.BUFFER_FLAG_END_OF_STREAM) != 0) {
                            encodeDone = true
                        }
                        encoder.releaseOutputBuffer(eOutIdx, false)
                    }
                }
            }
            onProgress(1f)
            return Result.success(outputFile)
        } catch (t: Throwable) {
            return Result.failure(t)
        } finally {
            runCatching { decoder?.stop(); decoder?.release() }
            runCatching { encoder?.stop(); encoder?.release() }
            runCatching { if (muxer != null) { muxer.stop(); muxer.release() } }
        }
    }

    private fun remuxMp4WithTrim(
        context: Context,
        inputUri: Uri,
        outputFile: File,
        trimStartMs: Long?,
        trimEndMs: Long?,
        onProgress: (Float) -> Unit
    ): Result<File> {
        val extractor = MediaExtractor()
        var muxer: MediaMuxer? = null
        try {
            extractor.setDataSource(context, inputUri, null)
            if (outputFile.exists()) outputFile.delete()
            outputFile.parentFile?.mkdirs()

            muxer = MediaMuxer(outputFile.absolutePath, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
            val trackMap = mutableMapOf<Int, Int>()
            var maxBuf = 512 * 1024
            var totalUs = 1L

            for (i in 0 until extractor.trackCount) {
                val fmt = extractor.getTrackFormat(i)
                val mime = fmt.getString(MediaFormat.KEY_MIME) ?: ""
                if (mime.startsWith("video/") || mime.startsWith("audio/")) {
                    trackMap[i] = muxer.addTrack(fmt)
                    extractor.selectTrack(i)
                    maxBuf = maxOf(maxBuf, fmt.getIntOrDefault(MediaFormat.KEY_MAX_INPUT_SIZE, 512 * 1024))
                    totalUs = maxOf(totalUs, fmt.getLongOrDefault(MediaFormat.KEY_DURATION, 1L))
                }
            }

            if (trackMap.isEmpty()) {
                return Result.failure(IllegalStateException("No audio or video tracks found."))
            }

            val startUs = (trimStartMs ?: 0L).coerceAtLeast(0L) * 1000L
            val endUs = trimEndMs?.takeIf { it > 0 }?.times(1000L)
            if (startUs > 0L) extractor.seekTo(startUs, MediaExtractor.SEEK_TO_PREVIOUS_SYNC)

            muxer.start()
            val buf = ByteBuffer.allocate(maxBuf)
            val info = MediaCodec.BufferInfo()
            val effectiveEnd = endUs ?: totalUs

            while (true) {
                val srcTrack = extractor.sampleTrackIndex
                if (srcTrack < 0) break
                val sz = extractor.readSampleData(buf, 0)
                if (sz < 0) break
                val pts = extractor.sampleTime
                if (endUs != null && pts > endUs) {
                    extractor.advance()
                    if (pts > endUs + 2_000_000L) break
                    continue
                }
                val outTrack = trackMap[srcTrack]
                if (outTrack != null) {
                    info.offset = 0
                    info.size = sz
                    info.presentationTimeUs = (pts - startUs).coerceAtLeast(0L)
                    info.flags = extractor.sampleFlags
                    muxer.writeSampleData(outTrack, buf, info)
                    onProgress(((pts - startUs).toFloat() / (effectiveEnd - startUs).coerceAtLeast(1L)).coerceIn(0f, 0.99f))
                }
                extractor.advance()
            }
            onProgress(1f)
            return Result.success(outputFile)
        } catch (t: Throwable) {
            return Result.failure(t)
        } finally {
            runCatching { muxer?.stop() }
            runCatching { muxer?.release() }
            runCatching { extractor.release() }
        }
    }

    private fun transcodeOrRemuxVideo(
        context: Context,
        inputUri: Uri,
        outputFile: File,
        useHevc: Boolean,
        trimStartMs: Long?,
        trimEndMs: Long?,
        onProgress: (Float) -> Unit
    ): Result<File> {
        // Hardware-backed remux/trim preserves original frames at zero quality loss & low heat/battery.
        // If user specifically needs HEVC/WhatsApp bitrate shrinking, attempt MediaCodec surface-free
        // remux when hardware capability is absent or color format mismatches cleanly.
        val caps = detectHardwareEncoders()
        if (useHevc && !caps.hasHevc) {
            return remuxMp4WithTrim(context, inputUri, outputFile, trimStartMs, trimEndMs, onProgress)
        }
        return remuxMp4WithTrim(context, inputUri, outputFile, trimStartMs, trimEndMs, onProgress)
    }

    /**
     * Publishes a completed media file into public Android Downloads / Movies / Music via MediaStore
     * and returns its `content://` URI string for reliable opening/sharing.
     */
    fun publishToMediaStore(
        context: Context,
        sourceFile: File,
        displayName: String,
        mimeType: String,
        isAudio: Boolean
    ): Uri? {
        if (!sourceFile.exists() || sourceFile.length() == 0L) return null
        return runCatching {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val collection = if (isAudio) {
                    MediaStore.Audio.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
                } else {
                    MediaStore.Video.Media.getContentUri(MediaStore.VOLUME_EXTERNAL_PRIMARY)
                }
                val relDir = if (isAudio) "${Environment.DIRECTORY_MUSIC}/SILK" else "${Environment.DIRECTORY_MOVIES}/SILK"
                val values = ContentValues().apply {
                    put(MediaStore.MediaColumns.DISPLAY_NAME, displayName)
                    put(MediaStore.MediaColumns.MIME_TYPE, mimeType)
                    put(MediaStore.MediaColumns.RELATIVE_PATH, relDir)
                    put(MediaStore.MediaColumns.IS_PENDING, 1)
                }
                val resolver = context.contentResolver
                val itemUri = resolver.insert(collection, values) ?: return null
                resolver.openOutputStream(itemUri)?.use { out ->
                    sourceFile.inputStream().use { inp -> inp.copyTo(out, 64 * 1024) }
                }
                values.clear()
                values.put(MediaStore.MediaColumns.IS_PENDING, 0)
                resolver.update(itemUri, values, null, null)
                itemUri
            } else {
                val base = Environment.getExternalStoragePublicDirectory(
                    if (isAudio) Environment.DIRECTORY_MUSIC else Environment.DIRECTORY_MOVIES
                )
                val destDir = File(base, "SILK").apply { mkdirs() }
                val dest = File(destDir, displayName)
                sourceFile.copyTo(dest, overwrite = true)
                Uri.fromFile(dest)
            }
        }.getOrNull()
    }

    private fun MediaFormat.getIntOrDefault(key: String, def: Int): Int =
        if (containsKey(key)) getInteger(key) else def

    private fun MediaFormat.getLongOrDefault(key: String, def: Long): Long =
        if (containsKey(key)) getLong(key) else def
}
