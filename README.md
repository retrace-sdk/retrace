<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/logo-light.svg">
    <img alt="Retrace — Mobile Flight Recorder" src="assets/logo-light.svg" width="360">
  </picture>

  <p><strong>Zero-infrastructure Flight Recorder for Android &amp; iOS.</strong><br/>
  Record the last 30–60 seconds before any crash, ANR, or bug report into a single <strong>26 KB H.264 MP4</strong> or <strong>39 KB Animated WebP</strong> — powered by one shared Rust core.</p>

  <p>
    <a href="README.md"><strong>English</strong></a> ·
    <a href="docs/i18n/README.ko.md">한국어</a> ·
    <a href="docs/i18n/README.ja.md">日本語</a> ·
    <a href="docs/i18n/README.zh-CN.md">简体中文</a>
  </p>

  <p>
    <img alt="Rust Core" src="https://img.shields.io/badge/Rust-retrace--core-orange?style=flat-square&logo=rust">
    <img alt="Android" src="https://img.shields.io/badge/Android-API%2021%2B%20(16KB%20ELF)-3DDC84?style=flat-square&logo=android&logoColor=white">
    <img alt="iOS" src="https://img.shields.io/badge/iOS-13%2B%20SwiftPM%20XCFramework-000000?style=flat-square&logo=apple">
    <img alt="License" src="https://img.shields.io/badge/License-MIT%20%2F%20Apache--2.0-blue?style=flat-square">
  </p>
</div>

---

> **Drop the exported `.mp4` or `.webp` straight into Slack, Jira, Linear, Datadog, Firebase, or S3.**
> No replay backend. No per-session SaaS bill. No `MediaCodec` crashes.

## Live Demo (Recorded by Retrace Itself)

<div align="center">
  <img src="assets/demo.webp" alt="Retrace live Android session replay showing in-RAM PII card masking, 10 FPS touch boost, and tap ripples" width="280" />
  <br/>
  <sub><em>Unedited on-device export from Android (:sample) — credit card field redacted in native RAM via <code>Modifier.retraceMask()</code> · <a href="assets/demo.mp4">Download 188 KB H.264 MP4</a></em></sub>
</div>

## Why Retrace?

Stack traces tell you *where* an app crashed — never *what the user tapped* 10 seconds earlier. Traditional mobile session replay SDKs either lock you into expensive proprietary backends or run hardware `MediaCodec` encoders that break ExoPlayer, Camera, and WebRTC and leave corrupted videos when OOM/SIGKILL hits.

| Capability | **Retrace** | Commercial Replay SaaS | Hardware `MediaCodec` Recorders |
| :--- | :---: | :---: | :---: |
| **Replay Backend Required** | **Zero (Standalone SDK)** | Required ($$$ per session) | Custom pipeline |
| **Output Format** | **Faststart H.264 MP4 & Animated WebP** | Proprietary player / DOM JSON | Raw MP4 |
| **Hardware Encoder Conflicts** | **0** (Pure Rust SIMD + LZ4 hot path) | Medium | High (ExoPlayer / Camera / WebRTC) |
| **Crash / OOM / LMK Survival** | **2-segment rotating `mmap` + CRC32** | Often drops final seconds | Corrupts unfinalized `moov` atom |
| **PII Privacy Masking** | **In-RAM redaction before disk** | Client/Server post-process | Rarely built-in |
| **Hot-Path Latency (360×800)** | **0.88 ms** (0 per-frame allocs) | 5–20 ms | Thermal throttling |
| **30s File Size** | **26.3 KB (MP4) / 39.7 KB (WebP)** | 200 KB–2 MB | 1–5 MB |

## Architecture

```mermaid
flowchart LR
    subgraph Mobile["Android (Kotlin/Compose) & iOS (Swift/SwiftUI)"]
        A["Pre-scaled Capture<br/>PixelCopy / CGContext"]
        T["Touch & PII Masks<br/>retraceMask() + Auto Password"]
    end

    subgraph Core["Shared Rust Engine (retrace-core)"]
        B["ARM64 NEON<br/>RGBA/BGRA → RGB24"]
        C["In-RAM PII Redaction<br/>Solid / Pixelate"]
        D["16×16 Dirty-Tile Diff<br/>+ Zero-Alloc LZ4"]
        E["2-Segment Rotating mmap<br/>+ CRC32 Tail Healing"]
    end

    subgraph Export["Cold-Path Export (Zero MediaCodec)"]
        F["Faststart H.264 MP4<br/>(OpenH264 + VFR ISO BMFF)"]
        G["Lossless Animated WebP<br/>(VP8X + ANIM + ANMF + VP8L)"]
    end

    A --> B
    T --> C
    B --> C --> D --> E
    E -->|On Crash / Bug Report| F
    E -->|On Crash / Bug Report| G
```

## Measured Benchmarks

| Metric | Measured Result |
| :--- | :--- |
| **Android Emulator Hot-Path (Pixel 5 API 32, BOOST 10 FPS)** | **0.88 ms** (down from 17.64 ms — **20× faster**) |
| **GPU Pre-Scaled Fast-Path (`360×800`, 0 allocs)** | **p50 0.74 ms / avg 0.78 ms** |
| **Idle Screen (`OnDrawListener` 0-GPU Skip)** | **0 GPU readbacks · ~0.005 ms** (32 B heartbeat) |
| **Ring Buffer Footprint (60 frames)** | **87.0 KB** (vs 593.3 MB raw RGBA — **6,982× smaller**) |
| **Cold-Path 30s Faststart H.264 MP4 (`avc1`, VFR, `ffprobe` verified)** | **26.3 KB · 146 ms** |
| **Cold-Path 30s Lossless Animated WebP** | **39.7 KB · 21 ms** |
| **Self-Contained Android `arm64-v8a` `.so`** | **1.3 MB** (16 KB ELF aligned · zero `libc++_shared.so`) |

---

## Quick Start

### Android (Kotlin / Jetpack Compose)

```kotlin
// 1. Application.onCreate()
Retrace.install(
    application = this,
    config = RetraceConfig(idleFps = 2, activeFps = 10, maxWidth = 360, maxHeight = 800)
)

// 2. Redact sensitive Compose UI (passwords & emails in EditText are auto-masked)
OutlinedTextField(
    value = cardNumber,
    onValueChange = { cardNumber = it },
    modifier = Modifier.retraceMask()
)

// 3. Export last 30s as MP4 or Animated WebP on crash restart or bug report
if (Retrace.hasPendingCrashReplay(context)) {
    val replay = Retrace.exportReplay(context, format = ExportFormat.MP4, maxDurationMs = 30_000L)
    // Attach replay.file (.mp4 or .webp) to Slack / Jira / Datadog / S3
    Retrace.acknowledgeCrashReplay(context)
}
```

### iOS (Swift / SwiftUI / UIKit)

```swift
import Retrace
import SwiftUI

// 1. App.init() or AppDelegate.didFinishLaunchingWithOptions
try Retrace.install(config: RetraceConfig(idleFps: 2, activeFps: 10))

// 2. Redact sensitive SwiftUI or UIKit views (secure text inputs are auto-masked)
TextField("Card Number", text: $cardNumber)
    .retraceMask()
// UIKit: cardField.retraceMasked = true

// 3. Export last 30s as faststart H.264 MP4 or Animated WebP
if Retrace.hasPendingCrashReplay() {
    let replay = try await Retrace.exportReplay(format: .mp4, maxDurationMs: 30_000)
    // Attach replay.fileURL to Slack / Jira / Sentry / S3
    Retrace.acknowledgeCrashReplay()
}
```

---

## Repository Layout

```text
retrace/
├── crates/
│   ├── retrace-core/      # Pure Rust SIMD, NEON RGBA/BGRA, PII mask, tile-diff, mmap ring, WebP & MP4 muxers
│   ├── retrace-jni/       # Android JNI + NDK libjnigraphics (AndroidBitmap_lockPixels)
│   ├── retrace-ffi/       # C-ABI FFI + headers/modulemap for iOS XCFramework & native consumers
│   └── retrace-cli/       # Desktop/CI inspector, WebP/MP4 exporter, and benchmark CLI
├── android/
│   ├── retrace/           # Android Library (:retrace AAR)
│   └── sample/            # Jetpack Compose demo app (:sample APK)
├── ios/
│   ├── Package.swift      # Swift Package Manager manifest (iOS 13+ / macOS 13+)
│   ├── Sources/Retrace/   # SwiftUI + UIKit SDK, adaptive capturer, touch & mask collector
│   └── Tests/RetraceTests/# End-to-end Swift → C-FFI → Rust tests
├── scripts/
│   ├── build-android-libs.sh
│   └── build-ios-xcframework.sh
└── docs/i18n/             # Korean, Japanese, and Simplified Chinese documentation
```

## Building from Source

```bash
# 1. Run Rust tests & CLI benchmark (exports both WebP and MP4)
cargo test --workspace
cargo run --release -p retrace-cli -- bench --frames 60 --out demo_bench.webp --out-mp4 demo_bench.mp4

# 2. Build Android native libraries (arm64-v8a, armeabi-v7a, x86_64) & AAR/APK
./scripts/build-android-libs.sh
cd android && ./gradlew :retrace:assembleRelease :sample:assembleDebug

# 3. Build iOS/macOS XCFramework & run Swift Package tests
./scripts/build-ios-xcframework.sh
cd ios && swift test
```

## License

Dual-licensed under [MIT](LICENSE) or Apache-2.0. OpenH264 software H.264 encoder is licensed under BSD-2-Clause.
