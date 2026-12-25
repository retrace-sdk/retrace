package io.retrace.android

import android.app.Activity
import android.content.ClipData
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import androidx.core.content.FileProvider
import java.io.File

/**
 * Zero-backend bug-report delivery helpers (Email & OS Share Sheet).
 *
 * Uses Android's OS-level intents and scoped [RetraceFileProvider] — requires zero `INTERNET`
 * permission, zero backend server, and zero storage bucket.
 */
internal object RetraceShare {
    private const val EXPORT_SUBDIR = "retrace_exports"

    fun exportsDir(context: Context): File = File(context.cacheDir, EXPORT_SUBDIR).apply { mkdirs() }

    fun mimeTypeFor(file: File): String = when (file.extension.lowercase()) {
        "mp4" -> "video/mp4"
        "webp" -> "image/webp"
        else -> "application/octet-stream"
    }

    /**
     * Builds a pre-filled diagnostic report body containing device, OS, app version, and replay metadata
     * (never includes PII).
     */
    fun buildDefaultDiagnosticBody(context: Context, replay: ExportResult, note: String? = null): String {
        val pkgInfo = runCatching {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                context.packageManager.getPackageInfo(
                    context.packageName,
                    PackageManager.PackageInfoFlags.of(0),
                )
            } else {
                @Suppress("DEPRECATION")
                context.packageManager.getPackageInfo(context.packageName, 0)
            }
        }.getOrNull()
        val appVersion = pkgInfo?.versionName ?: "unknown"
        val sizeKb = "%.1f KB".format(replay.outputBytes / 1024.0)
        val durationSec = "%.1fs".format(replay.durationMs / 1000.0)

        return buildString {
            if (!note.isNullOrBlank()) {
                appendLine(note.trim())
                appendLine()
            } else {
                appendLine("Describe what happened before the issue:")
                appendLine()
                appendLine()
            }
            appendLine("--- Retrace Flight Report ---")
            appendLine("App       : ${context.packageName} ($appVersion)")
            appendLine("Device    : ${Build.MANUFACTURER} ${Build.MODEL}")
            appendLine("Android   : ${Build.VERSION.RELEASE} (API ${Build.VERSION.SDK_INT})")
            appendLine("Replay    : ${replay.file.name} ($sizeKb · ${replay.frameCount} frames · $durationSec · ${replay.width}x${replay.height})")
        }
    }

    /**
     * Creates an email bug-report [Intent] pre-addressed to [recipients] with [replay] attached via
     * scoped [RetraceFileProvider]. Uses a `mailto:` selector so email apps (Gmail, Outlook, etc.)
     * are prioritized cleanly while preserving `EXTRA_STREAM` attachment permissions.
     */
    fun createEmailIntent(
        context: Context,
        recipients: List<String>,
        replay: ExportResult,
        subject: String = "[Bug Report] ${context.packageName}",
        body: String = buildDefaultDiagnosticBody(context, replay),
    ): Intent {
        val uri = shareableUriFor(context, replay.file)
        val mime = mimeTypeFor(replay.file)

        val emailSelector = Intent(Intent.ACTION_SENDTO).apply {
            data = Uri.parse("mailto:")
        }
        return Intent(Intent.ACTION_SEND).apply {
            type = mime
            selector = emailSelector
            if (recipients.isNotEmpty()) {
                putExtra(Intent.EXTRA_EMAIL, recipients.toTypedArray())
            }
            putExtra(Intent.EXTRA_SUBJECT, subject)
            putExtra(Intent.EXTRA_TEXT, body)
            putExtra(Intent.EXTRA_STREAM, uri)
            clipData = ClipData.newRawUri(replay.file.name, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            if (context !is Activity) {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        }
    }

    /**
     * Creates a generic Android OS Share Sheet [Intent] so users/QA can send [replay] directly to
     * Slack, Discord, KakaoTalk, Teams, Email, or any installed app.
     */
    fun createShareIntent(
        context: Context,
        replay: ExportResult,
        subject: String = "[Bug Report] ${context.packageName}",
        body: String = buildDefaultDiagnosticBody(context, replay),
        chooserTitle: String = "Share Retrace Replay",
    ): Intent {
        val uri = shareableUriFor(context, replay.file)
        val mime = mimeTypeFor(replay.file)

        val sendIntent = Intent(Intent.ACTION_SEND).apply {
            type = mime
            putExtra(Intent.EXTRA_SUBJECT, subject)
            putExtra(Intent.EXTRA_TEXT, body)
            putExtra(Intent.EXTRA_STREAM, uri)
            clipData = ClipData.newRawUri(replay.file.name, uri)
            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
        }
        return Intent.createChooser(sendIntent, chooserTitle).apply {
            if (context !is Activity) {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
        }
    }

    private fun shareableUriFor(context: Context, file: File): Uri {
        val scopedDir = exportsDir(context).canonicalFile
        val canonicalFile = file.canonicalFile
        val fileToShare = if (canonicalFile.parentFile == scopedDir) {
            canonicalFile
        } else {
            val dest = File(scopedDir, file.name)
            file.copyTo(dest, overwrite = true)
            dest
        }
        val authority = "${context.packageName}.retrace.fileprovider"
        return FileProvider.getUriForFile(context, authority, fileToShare)
    }
}
