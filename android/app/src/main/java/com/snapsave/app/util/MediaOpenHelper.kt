package com.snapsave.app.util

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.OpenableColumns
import android.widget.Toast
import androidx.core.content.FileProvider
import java.io.File

object MediaOpenHelper {

    fun toShareableUri(context: Context, pathOrUri: String): Uri? {
        if (pathOrUri.startsWith("content://")) {
            return Uri.parse(pathOrUri)
        }
        val file = File(pathOrUri.removePrefix("file://"))
        if (!file.exists()) return null
        return runCatching {
            FileProvider.getUriForFile(context, "${context.packageName}.fileprovider", file)
        }.getOrNull()
    }

    fun inferMimeType(pathOrName: String, isAudio: Boolean = false): String {
        val lower = pathOrName.lowercase()
        return when {
            lower.endsWith(".mp3") -> "audio/mpeg"
            lower.endsWith(".m4a") || lower.endsWith(".aac") -> "audio/mp4"
            lower.endsWith(".flac") -> "audio/flac"
            lower.endsWith(".wav") -> "audio/wav"
            lower.endsWith(".ogg") || lower.endsWith(".opus") -> "audio/ogg"
            lower.endsWith(".jpg") || lower.endsWith(".jpeg") -> "image/jpeg"
            lower.endsWith(".png") -> "image/png"
            lower.endsWith(".webp") -> "image/webp"
            lower.endsWith(".mkv") -> "video/x-matroska"
            lower.endsWith(".webm") -> if (isAudio) "audio/webm" else "video/webm"
            isAudio -> "audio/*"
            else -> "video/*"
        }
    }

    fun openMedia(context: Context, pathOrUri: String?, isAudio: Boolean = false) {
        if (pathOrUri.isNullOrBlank()) {
            Toast.makeText(context, "File is not available on storage", Toast.LENGTH_SHORT).show()
            return
        }
        val uri = toShareableUri(context, pathOrUri)
        if (uri == null) {
            Toast.makeText(context, "Saved file could not be located", Toast.LENGTH_SHORT).show()
            return
        }
        val mime = context.contentResolver.getType(uri) ?: inferMimeType(pathOrUri, isAudio)
        val intent = Intent(Intent.ACTION_VIEW).apply {
            setDataAndType(uri, mime)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        runCatching {
            context.startActivity(Intent.createChooser(intent, "Open with"))
        }.onFailure {
            Toast.makeText(context, "No compatible player found on device", Toast.LENGTH_SHORT).show()
        }
    }

    fun shareMedia(context: Context, pathOrUri: String?, isAudio: Boolean = false) {
        if (pathOrUri.isNullOrBlank()) {
            Toast.makeText(context, "File is not available to share", Toast.LENGTH_SHORT).show()
            return
        }
        val uri = toShareableUri(context, pathOrUri)
        if (uri == null) {
            Toast.makeText(context, "Saved file could not be located", Toast.LENGTH_SHORT).show()
            return
        }
        val mime = context.contentResolver.getType(uri) ?: inferMimeType(pathOrUri, isAudio)
        val intent = Intent(Intent.ACTION_SEND).apply {
            type = mime
            putExtra(Intent.EXTRA_STREAM, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
        }
        runCatching {
            context.startActivity(Intent.createChooser(intent, "Share media"))
        }.onFailure {
            Toast.makeText(context, "Could not share file", Toast.LENGTH_SHORT).show()
        }
    }

    fun queryDisplayName(context: Context, uri: Uri): String? {
        if (uri.scheme == "file") return uri.lastPathSegment
        return runCatching {
            context.contentResolver.query(uri, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { c ->
                if (c.moveToFirst()) c.getString(0) else null
            }
        }.getOrNull() ?: uri.lastPathSegment
    }
}
