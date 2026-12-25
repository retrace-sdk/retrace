package io.retrace.sample

import android.graphics.ImageDecoder
import android.graphics.drawable.AnimatedImageDrawable
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.widget.ImageView
import android.widget.VideoView
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Switch
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import io.retrace.android.ExportFormat
import io.retrace.android.ExportResult
import io.retrace.android.Retrace
import io.retrace.android.retraceMask
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.launch
import java.io.File

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val controller = (application as SampleApp).crashReplayController
        setContent {
            MaterialTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    RetraceDemoScreen(crashReplayController = controller)
                }
            }
        }
    }
}

@Composable
private fun RetraceDemoScreen(
    crashReplayController: CrashReplayDemoController,
) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val metrics by remember {
        Retrace.lastMetrics.filter { it == null || !it.skippedGpuCopy }
    }.collectAsState(initial = null)
    val crashState by crashReplayController.state.collectAsState()

    var hasPendingOnDisk by remember { mutableStateOf(Retrace.hasPendingCrashReplay(context)) }
    var showCrashConfirmDialog by remember { mutableStateOf(false) }
    var counter by remember { mutableIntStateOf(0) }
    var cardNumber by remember { mutableStateOf("4532-8910-4421-9901") }
    var exportResult by remember { mutableStateOf<ExportResult?>(null) }
    var statusMessage by remember { mutableStateOf("녹화 중 (Rust mmap 링버퍼)") }

    // Keep the live SDK staged-file indicator synchronized with onCrashReplay completion
    // (Retrace deletes the staged file right after onCrashReplay returns normally).
    LaunchedEffect(crashState.status, crashState.isProcessingStartupCrash, crashState.lastRecord?.receivedAtEpochMs) {
        hasPendingOnDisk = Retrace.hasPendingCrashReplay(context)
        delay(150L)
        hasPendingOnDisk = Retrace.hasPendingCrashReplay(context)
        if (crashState.isProcessingStartupCrash && hasPendingOnDisk) {
            delay(1_000L)
            hasPendingOnDisk = Retrace.hasPendingCrashReplay(context)
        }
        if (crashState.isProcessingStartupCrash && !hasPendingOnDisk) {
            crashReplayController.onStartupCrashClearedWithoutFrames()
        }
    }

    if (showCrashConfirmDialog) {
        val behaviorHint = if (crashState.simulateUploadFailure) {
            "Simulate Upload Failure is ON: on next launch, onCrashReplay will throw a simulated error so Retrace keeps the staged pre-crash replay pending for retry."
        } else {
            "Simulate Upload Failure is OFF: on next launch, Retrace will silently deliver the pre-crash replay to onCrashReplay and auto-delete the staged file on return."
        }
        AlertDialog(
            onDismissRequest = { showCrashConfirmDialog = false },
            title = { Text("Trigger Test Crash?") },
            text = {
                Text(
                    "This throws an uncaught RuntimeException to terminate the app. $behaviorHint"
                )
            },
            confirmButton = {
                Button(
                    colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFDC2626)),
                    onClick = {
                        showCrashConfirmDialog = false
                        throw RuntimeException("Simulated test crash for onCrashReplay demo (taps=$counter)")
                    },
                ) {
                    Text("Crash Now")
                }
            },
            dismissButton = {
                TextButton(onClick = { showCrashConfirmDialog = false }) {
                    Text("Cancel")
                }
            },
        )
    }

    Column(
        modifier = Modifier
            .fillMaxSize()
            .verticalScroll(rememberScrollState())
            .padding(20.dp),
        verticalArrangement = Arrangement.spacedBy(14.dp),
    ) {
        Text(
            text = "Retrace Flight Recorder",
            style = MaterialTheme.typography.headlineSmall,
            fontWeight = FontWeight.Bold,
        )

        // Silent automatic crash reporting (onCrashReplay) demo card
        CrashReplayDemoCard(
            state = crashState,
            hasPendingOnDisk = hasPendingOnDisk,
            preservedReplay = remember(crashState.lastRecord) {
                crashReplayController.resolvePreservedReplay()
            },
            onToggleSimulateFailure = { enabled ->
                crashReplayController.setSimulateUploadFailure(enabled)
            },
            onTriggerCrashClick = {
                showCrashConfirmDialog = true
            },
            onPreviewReplay = { replay ->
                exportResult = replay
                statusMessage =
                    "Loaded captured crash replay (${CrashReplayDemoController.formatSizeKb(replay.outputBytes)})"
            },
            onShareReplay = { replay ->
                val launched = Retrace.share(
                    context = context,
                    replay = replay,
                    subject = "[Crash Replay] ${context.packageName}",
                )
                statusMessage = if (launched) {
                    "Opened OS Share Sheet for crash replay"
                } else {
                    "No compatible share target installed on this device"
                }
            },
            onEmailReplay = { replay ->
                val launched = Retrace.shareByEmail(
                    context = context,
                    recipients = listOf("bugs@example.com"),
                    replay = replay,
                    subject = "[Crash Replay] ${context.packageName}",
                )
                statusMessage = if (launched) {
                    "Opened email / share composer for crash replay"
                } else {
                    "No email or share app installed on this device"
                }
            },
            onClearHistory = {
                crashReplayController.clearHistory()
            },
        )

        // Live Rust engine metrics
        Card(
            colors = CardDefaults.cardColors(containerColor = Color(0xFF0F172A)),
            modifier = Modifier.fillMaxWidth(),
        ) {
            Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(4.dp)) {
                Row(
                    modifier = Modifier.fillMaxWidth(),
                    horizontalArrangement = Arrangement.SpaceBetween,
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Text("LIVE RUST ENGINE TELEMETRY", color = Color(0xFF38BDF8), style = MaterialTheme.typography.labelMedium)
                    val modeText = if (metrics?.isBoosted == true) {
                        "BOOST ${metrics?.currentTargetFps} FPS"
                    } else {
                        "IDLE ${metrics?.currentTargetFps ?: 2} FPS"
                    }
                    val modeColor = if (metrics?.isBoosted == true) Color(0xFFFBBF24) else Color(0xFF94A3B8)
                    Text(modeText, color = modeColor, style = MaterialTheme.typography.labelMedium, fontWeight = FontWeight.Bold)
                }
                val m = metrics
                if (m == null) {
                    Text("첫 프레임 대기 중...", color = Color(0xFFCBD5E1))
                } else {
                    Text(
                        text = "#${m.seq} | ${m.kind} | dirty=${m.dirtyTiles} tiles | ${m.compressedBytes} B | ${"%.2f".format(m.elapsedUs / 1000.0)} ms",
                        color = Color(0xFF86EFAC),
                        style = MaterialTheme.typography.bodyMedium,
                        fontWeight = FontWeight.SemiBold,
                    )
                }
                Text(statusMessage, color = Color(0xFF94A3B8), style = MaterialTheme.typography.bodySmall)
            }
        }

        // Interactive playground
        Card(modifier = Modifier.fillMaxWidth()) {
            Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
                Text("인터랙션 테스트 (터치 리플 자동 기록)", fontWeight = FontWeight.SemiBold)
                Row(
                    verticalAlignment = Alignment.CenterVertically,
                    horizontalArrangement = Arrangement.spacedBy(12.dp),
                ) {
                    Button(onClick = { counter++ }) { Text("탭 카운트: $counter") }
                    OutlinedButton(onClick = { counter = 0 }) { Text("리셋") }
                }

                // Redacted inside native Rust memory before hitting mmap!
                OutlinedTextField(
                    value = cardNumber,
                    onValueChange = { cardNumber = it },
                    label = { Text("카드 번호 (Modifier.retraceMask() 자동 가림)") },
                    modifier = Modifier
                        .fillMaxWidth()
                        .retraceMask(),
                )
            }
        }

        // Manual export controls
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Button(
                modifier = Modifier.weight(1f),
                onClick = {
                    scope.launch {
                        statusMessage = "Animated WebP 내보내는 중..."
                        runCatching { Retrace.exportReplay(context, format = ExportFormat.WEBP) }
                            .onSuccess { res ->
                                exportResult = res
                                statusMessage =
                                    "WebP 완료: ${res.frameCount}프레임 · ${res.outputBytes / 1024}KB · ${res.encodeElapsedMs}ms"
                            }
                            .onFailure { e ->
                                statusMessage = "실패: ${e.message}"
                            }
                    }
                },
            ) {
                Text("WebP 저장")
            }

            Button(
                modifier = Modifier.weight(1f),
                onClick = {
                    scope.launch {
                        statusMessage = "H.264 MP4 내보내는 중..."
                        runCatching { Retrace.exportMp4(context) }
                            .onSuccess { res ->
                                exportResult = res
                                statusMessage =
                                    "MP4 완료: ${res.frameCount}프레임 · ${res.outputBytes / 1024}KB · ${res.encodeElapsedMs}ms"
                            }
                            .onFailure { e ->
                                statusMessage = "실패: ${e.message}"
                            }
                    }
                },
            ) {
                Text("MP4 저장")
            }
        }

        // Exported replay inline preview (Animated WebP or H.264 MP4)
        exportResult?.let { res ->
            Card(modifier = Modifier.fillMaxWidth()) {
                Column(modifier = Modifier.padding(14.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                    Text(
                        text = "생성된 리플레이 미리보기 (${res.file.extension.uppercase()}, ${res.width}x${res.height}, ${res.outputBytes / 1024} KB)",
                        fontWeight = FontWeight.Bold,
                    )
                    Text(
                        text = "경로: ${res.file.absolutePath}",
                        style = MaterialTheme.typography.bodySmall,
                        color = Color(0xFF64748B),
                    )
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.spacedBy(8.dp),
                    ) {
                        Button(
                            modifier = Modifier.weight(1f),
                            onClick = {
                                Retrace.shareByEmail(
                                    context = context,
                                    recipients = listOf("bugs@example.com"),
                                    replay = res,
                                )
                            },
                        ) {
                            Text("이메일로 리포트")
                        }
                        OutlinedButton(
                            modifier = Modifier.weight(1f),
                            onClick = {
                                Retrace.share(context = context, replay = res)
                            },
                        ) {
                            Text("Slack/앱 공유")
                        }
                    }
                    if (res.file.extension.equals("mp4", ignoreCase = true)) {
                        Mp4VideoPreview(file = res.file)
                    } else if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                        AnimatedWebpPreview(file = res.file)
                    } else {
                        Text("API 28+에서 인앱 WebP 미리보기를 지원합니다.")
                    }
                }
            }
        }

        Spacer(modifier = Modifier.height(16.dp))
    }
}

@Composable
private fun CrashReplayDemoCard(
    state: CrashReplayDemoState,
    hasPendingOnDisk: Boolean,
    preservedReplay: ExportResult?,
    onToggleSimulateFailure: (Boolean) -> Unit,
    onTriggerCrashClick: () -> Unit,
    onPreviewReplay: (ExportResult) -> Unit,
    onShareReplay: (ExportResult) -> Unit,
    onEmailReplay: (ExportResult) -> Unit,
    onClearHistory: () -> Unit,
) {
    val (badgeLabel, badgeBg, badgeFg, containerBg) = when {
        state.isProcessingStartupCrash -> Quad(
            "PROCESSING",
            Color(0xFFDBEAFE),
            Color(0xFF1D4ED8),
            Color(0xFFF8FAFC),
        )
        state.status == CrashReplayStatus.PENDING_RETRY -> Quad(
            "PENDING RETRY",
            Color(0xFFFEF3C7),
            Color(0xFFB45309),
            Color(0xFFFFFBEB),
        )
        state.status == CrashReplayStatus.DELIVERED -> Quad(
            "DELIVERED",
            Color(0xFFDCFCE7),
            Color(0xFF15803D),
            Color(0xFFF0FDF4),
        )
        else -> Quad(
            "IDLE",
            Color(0xFFE2E8F0),
            Color(0xFF475569),
            Color(0xFFF8FAFC),
        )
    }

    Card(
        colors = CardDefaults.cardColors(containerColor = containerBg),
        modifier = Modifier.fillMaxWidth(),
    ) {
        Column(
            modifier = Modifier.padding(14.dp),
            verticalArrangement = Arrangement.spacedBy(10.dp),
        ) {
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f)) {
                    Text(
                        text = "Silent Auto Crash Reporting",
                        style = MaterialTheme.typography.titleMedium,
                        fontWeight = FontWeight.Bold,
                    )
                    Text(
                        text = "Retrace.install(..., onCrashReplay = { ... })",
                        style = MaterialTheme.typography.labelSmall,
                        fontFamily = FontFamily.Monospace,
                        color = Color(0xFF64748B),
                    )
                }
                Box(
                    modifier = Modifier
                        .background(badgeBg, RoundedCornerShape(999.dp))
                        .padding(horizontal = 10.dp, vertical = 4.dp),
                ) {
                    Text(
                        text = badgeLabel,
                        color = badgeFg,
                        style = MaterialTheme.typography.labelSmall,
                        fontWeight = FontWeight.Bold,
                    )
                }
            }

            // Live SDK staged-file status
            Text(
                text = if (hasPendingOnDisk) {
                    "SDK staged file on disk: Pending retry (preserved across restart)"
                } else {
                    "SDK staged file on disk: Clean (no pending crash marker)"
                },
                style = MaterialTheme.typography.bodySmall,
                color = if (hasPendingOnDisk) Color(0xFFB45309) else Color(0xFF475569),
                fontWeight = FontWeight.Medium,
            )

            // Last received crash replay summary
            val record = state.lastRecord
            if (record == null) {
                Text(
                    text = if (state.isProcessingStartupCrash) {
                        "Exporting pre-crash ring buffer and invoking onCrashReplay..."
                    } else {
                        "No crash replay delivered yet. Tap the playground below to record frames, then trigger a test crash and relaunch."
                    },
                    style = MaterialTheme.typography.bodySmall,
                    color = Color(0xFF475569),
                )
            } else {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(Color.White, RoundedCornerShape(8.dp))
                        .padding(10.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Text(
                        text = "Last Received Crash Replay",
                        style = MaterialTheme.typography.labelMedium,
                        fontWeight = FontWeight.Bold,
                        color = Color(0xFF0F172A),
                    )
                    Text(
                        text = "Received: ${CrashReplayDemoController.formatTimestamp(record.receivedAtEpochMs)}",
                        style = MaterialTheme.typography.bodySmall,
                        color = Color(0xFF334155),
                    )
                    Text(
                        text = "Format: ${record.format} · Size: ${CrashReplayDemoController.formatSizeKb(record.fileSizeBytes)} · ${record.frameCount} frames · ${CrashReplayDemoController.formatDurationSec(record.durationMs)} (${record.width}×${record.height})",
                        style = MaterialTheme.typography.bodySmall,
                        color = Color(0xFF334155),
                    )
                    val outcomeText = if (state.status == CrashReplayStatus.PENDING_RETRY) {
                        record.lastErrorMessage ?: "Attempt #${record.attemptCount} failed — pending retry"
                    } else {
                        "Delivered on attempt #${record.attemptCount} — SDK auto-cleaned staged file"
                    }
                    Text(
                        text = outcomeText,
                        style = MaterialTheme.typography.bodySmall,
                        fontWeight = FontWeight.Medium,
                        color = if (state.status == CrashReplayStatus.PENDING_RETRY) {
                            Color(0xFFB45309)
                        } else {
                            Color(0xFF15803D)
                        },
                    )

                    if (preservedReplay != null) {
                        Row(
                            modifier = Modifier
                                .fillMaxWidth()
                                .padding(top = 6.dp),
                            horizontalArrangement = Arrangement.spacedBy(8.dp),
                        ) {
                            Button(
                                modifier = Modifier.weight(1f),
                                onClick = { onPreviewReplay(preservedReplay) },
                            ) {
                                Text("Preview")
                            }
                            OutlinedButton(
                                modifier = Modifier.weight(1f),
                                onClick = { onShareReplay(preservedReplay) },
                            ) {
                                Text("Share")
                            }
                            OutlinedButton(
                                modifier = Modifier.weight(1f),
                                onClick = { onEmailReplay(preservedReplay) },
                            ) {
                                Text("Email")
                            }
                        }
                    }
                }
            }

            HorizontalDivider(color = Color(0xFFE2E8F0))

            // Toggle: Simulate Upload Failure (persisted across restarts)
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Column(modifier = Modifier.weight(1f).padding(end = 12.dp)) {
                    Text(
                        text = "Simulate Upload Failure (test retry on next launch)",
                        style = MaterialTheme.typography.bodyMedium,
                        fontWeight = FontWeight.SemiBold,
                    )
                    Text(
                        text = "Persisted across restarts. ON throws in onCrashReplay (keeps staged replay); OFF succeeds (auto-cleans).",
                        style = MaterialTheme.typography.bodySmall,
                        color = Color(0xFF64748B),
                    )
                }
                Switch(
                    checked = state.simulateUploadFailure,
                    onCheckedChange = onToggleSimulateFailure,
                )
            }

            // Trigger Test Crash button
            Button(
                modifier = Modifier.fillMaxWidth(),
                colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFDC2626)),
                onClick = onTriggerCrashClick,
            ) {
                Text("Trigger Test Crash (RuntimeException)")
            }

            // Compact local delivery log
            if (state.eventLog.isNotEmpty()) {
                Column(
                    modifier = Modifier
                        .fillMaxWidth()
                        .background(Color(0xFF0F172A), RoundedCornerShape(8.dp))
                        .padding(10.dp),
                    verticalArrangement = Arrangement.spacedBy(4.dp),
                ) {
                    Row(
                        modifier = Modifier.fillMaxWidth(),
                        horizontalArrangement = Arrangement.SpaceBetween,
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        Text(
                            text = "ONCRASHREPLAY LOG (LOCAL)",
                            style = MaterialTheme.typography.labelSmall,
                            color = Color(0xFF38BDF8),
                            fontWeight = FontWeight.Bold,
                        )
                        if (state.status != CrashReplayStatus.PENDING_RETRY) {
                            TextButton(onClick = onClearHistory) {
                                Text("Clear", color = Color(0xFF94A3B8), style = MaterialTheme.typography.labelSmall)
                            }
                        }
                    }
                    state.eventLog.forEach { entry ->
                        Text(
                            text = entry,
                            style = MaterialTheme.typography.bodySmall,
                            fontFamily = FontFamily.Monospace,
                            color = Color(0xFFE2E8F0),
                        )
                    }
                }
            }
        }
    }
}

private data class Quad<A, B, C, D>(
    val first: A,
    val second: B,
    val third: C,
    val fourth: D,
)

@Composable
private fun AnimatedWebpPreview(file: File) {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .height(360.dp)
            .background(Color(0xFF0F172A), RoundedCornerShape(10.dp)),
        contentAlignment = Alignment.Center,
    ) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                ImageView(ctx).apply {
                    scaleType = ImageView.ScaleType.FIT_CENTER
                }
            },
            update = { view ->
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                    val src = ImageDecoder.createSource(file)
                    val drawable = ImageDecoder.decodeDrawable(src)
                    view.setImageDrawable(drawable)
                    if (drawable is AnimatedImageDrawable) {
                        drawable.start()
                    }
                }
            },
        )
    }
}

@Composable
private fun Mp4VideoPreview(file: File) {
    Box(
        modifier = Modifier
            .fillMaxWidth()
            .height(360.dp)
            .background(Color(0xFF0F172A), RoundedCornerShape(10.dp)),
        contentAlignment = Alignment.Center,
    ) {
        AndroidView(
            modifier = Modifier.fillMaxSize(),
            factory = { ctx ->
                VideoView(ctx).apply {
                    setOnPreparedListener { mp ->
                        mp.isLooping = true
                        start()
                    }
                }
            },
            update = { view ->
                if (view.tag != file) {
                    view.tag = file
                    view.setVideoURI(Uri.fromFile(file))
                    view.start()
                }
            },
        )
    }
}
