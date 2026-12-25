# Retrace

**Zero-infrastructure, Rust-powered Android Flight Recorder (Session Replay).**

Retrace continuously records the last 30–60 seconds of your Android app's UI into a crash-resilient, rotating `mmap` ring buffer — with **zero `MediaCodec` conflicts**, **zero JVM heap churn**, and **in-memory PII redaction** — and exports a standalone playable **Animated WebP** whenever a crash, ANR, or user bug report happens.

> Drop the exported `.webp` straight into Slack, Jira, Datadog, Firebase, or S3. No dedicated replay backend required.

## Highlights

- **True Zero-Copy JNI**: Reads pixel memory straight from a reused `PixelCopy` `Bitmap` via NDK `AndroidBitmap_lockPixels` (no per-frame `Bitmap` allocation or `ByteBuffer` copy).
- **Zero `MediaCodec` Conflicts**: Hot path uses Rust SIMD (`fast_image_resize` ARM NEON / SSE4.1) + 16×16 dirty-tile diffing + `lz4` — never competes with ExoPlayer, camera, or WebRTC hardware encoders.
- **Crash-Resilient `mmap` Ring Buffer**: Two rotating `mmap` segments with CRC32-verified records survive Java crashes, OOM, `SIGSEGV`, and Android LMK kills.
- **Native PII Redaction**: Masks `Modifier.retraceMask()`, `View.setRetraceMasked(true)`, and password/email `EditText` fields inside native memory *before* pixels ever hit disk.
- **Touch Ripple Overlay**: Records normalized touch coordinates and renders translucent touch indicators during export.
- **Pure-Rust Animated WebP Export**: Encodes dirty sub-rectangles into crisp lossless `VP8L` `ANMF` frames that play natively in browsers, Slack, Jira, and Android.

## Measured Benchmarks (`retrace-cli bench`)

60 frames with PII redaction, 16×16 dirty-tile diff, zero-allocation LZ4, touch events, and `mmap` ring buffer:

| Metric | Measured Result |
| :--- | :--- |
| **Android GPU `PixelCopy` Fast-Path (360×800, 0 allocs)** | **p50 0.74 ms / avg 0.78 ms / p95 1.21 ms** |
| **Idle UI (`OnDrawListener` 0-GPU skip)** | **0 GPU readbacks · ~0.005 ms** (32 B heartbeat) |
| **Full-Res CPU Downscale Fallback (`1080×2400 → 360×800`)** | **p50 5.11 ms / avg 5.30 ms** |
| **Ring buffer footprint (60 frames)** | **87.0 KB** (vs 593.3 MB raw RGBA — **6,982× smaller**) |
| **Cold-path 30s Animated WebP export time** | **21 ms** (45 frames) |
| **Exported 30s Animated WebP file size** | **39.7 KB** |
| **Native `.so` size (`arm64-v8a` / `armeabi-v7a`)** | **581 KB / 327 KB** (16 KB ELF page aligned) |

## Repository Layout

```text
retrace/
├── crates/
│   ├── retrace-core/      # Pure Rust SIMD downscale, PII mask, tile-diff, mmap ring buffer, WebP muxer
│   ├── retrace-jni/       # Thin Android JNI + libjnigraphics (AndroidBitmap_lockPixels)
│   └── retrace-cli/       # Desktop/CI inspector, exporter, and benchmark CLI
├── scripts/
│   └── build-android-libs.sh
└── android/
    ├── retrace/           # Android Library (:retrace)
    └── sample/            # Jetpack Compose demo app (:sample)
```

## Quick Start (Android)

```kotlin
// 1. Application.onCreate()
Retrace.install(
    application = this,
    config = RetraceConfig(fps = 2, maxWidth = 360, maxHeight = 800)
)

// 2. Redact sensitive Compose UI
OutlinedTextField(
    value = cardNumber,
    onValueChange = { cardNumber = it },
    modifier = Modifier.retraceMask()
)

// 3. Export last 30s on bug report or after a crash restart
if (Retrace.hasPendingCrashReplay(context)) {
    val replay = Retrace.exportReplay(context, maxDurationMs = 30_000L)
    // Upload replay.file (.webp) to Slack / Jira / S3 / Datadog
    Retrace.acknowledgeCrashReplay(context)
}
```

## Building from Source

```bash
# 1. Run Rust unit tests & benchmark
cargo test --workspace
cargo run --release -p retrace-cli -- bench --frames 60 --out demo_bench.webp

# 2. Cross-compile libretrace_jni.so for Android (arm64-v8a, armeabi-v7a, x86_64)
./scripts/build-android-libs.sh

# 3. Build Android library (.aar) and Compose sample app (.apk)
cd android && ./gradlew :retrace:assembleRelease :sample:assembleDebug
```

## License

MIT / Apache-2.0
