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
import androidx.compose.material3.Button
import androidx.compose.material3.ButtonDefaults
import androidx.compose.material3.Card
import androidx.compose.material3.CardDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Surface
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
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
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import io.retrace.android.ExportFormat
import io.retrace.android.ExportResult
import io.retrace.android.Retrace
import io.retrace.android.retraceMask
import kotlinx.coroutines.flow.filter
import kotlinx.coroutines.launch
import java.io.File

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        setContent {
            MaterialTheme {
                Surface(modifier = Modifier.fillMaxSize()) {
                    RetraceDemoScreen()
                }
            }
        }
    }
}

@Composable
private fun RetraceDemoScreen() {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val metrics by remember {
        Retrace.lastMetrics.filter { it == null || !it.skippedGpuCopy }
    }.collectAsState(initial = null)

    var hasCrashReplay by remember { mutableStateOf(Retrace.hasPendingCrashReplay(context)) }
    var counter by remember { mutableIntStateOf(0) }
    var cardNumber by remember { mutableStateOf("4532-8910-4421-9901") }
    var exportResult by remember { mutableStateOf<ExportResult?>(null) }
    var statusMessage by remember { mutableStateOf("녹화 중 (Rust mmap 링버퍼)") }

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

        if (hasCrashReplay) {
            Card(
                colors = CardDefaults.cardColors(containerColor = Color(0xFFFEE2E2)),
                modifier = Modifier.fillMaxWidth(),
            ) {
                Column(
                    modifier = Modifier.padding(14.dp),
                    verticalArrangement = Arrangement.spacedBy(8.dp),
                ) {
                    Text(
                        text = "직전 세션 크래시 감지됨!",
                        color = Color(0xFF991B1B),
                        fontWeight = FontWeight.Bold,
                    )
                    Text(
                        text = "mmap 링버퍼에 살아남은 크래시 직전 30초 영상을 복원할 수 있습니다.",
                        color = Color(0xFF7F1D1D),
                        style = MaterialTheme.typography.bodySmall,
                    )
                    Button(
                        onClick = {
                            scope.launch {
                                statusMessage = "크래시 영상 복원 중..."
                                val res = Retrace.exportReplay(context)
                                exportResult = res
                                Retrace.acknowledgeCrashReplay(context)
                                hasCrashReplay = false
                                statusMessage = "크래시 직전 영상 복원 완료 (${res.outputBytes / 1024} KB)"
                            }
                        },
                        colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFDC2626)),
                    ) {
                        Text("크래시 직전 영상 복원하기")
                    }
                }
            }
        }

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

        // Export & Crash controls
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

            Button(
                modifier = Modifier.weight(1f),
                colors = ButtonDefaults.buttonColors(containerColor = Color(0xFFDC2626)),
                onClick = {
                    throw IllegalStateException("Simulated checkout crash at tap #$counter")
                },
            ) {
                Text("크래시")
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
