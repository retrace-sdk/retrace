<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/logo-light.svg">
    <img alt="Retrace — Mobile Flight Recorder" src="assets/logo-light.svg" width="360">
  </picture>

  <p><strong>Turn vague mobile bug tickets into 26 KB video reports — with zero backend infrastructure.</strong><br/>
  A crash-resilient Rust Flight Recorder for Android (API 21+) &amp; iOS (13+) that delivers the exact 30 seconds before any crash, ANR, or user bug report straight to <strong>Email, Slack, Discord, Jira, or S3</strong>.</p>

  <p>
    <a href="README.md"><strong>English</strong></a> ·
    <a href="docs/i18n/README.ko.md">한국어</a> ·
    <a href="docs/i18n/README.ja.md">日本語</a> ·
    <a href="docs/i18n/README.zh-CN.md">简体中文</a>
  </p>

  <p>
    <img alt="Rust Core" src="https://img.shields.io/badge/Rust-retrace--core-orange?style=flat-square&logo=rust">
    <a href="https://central.sonatype.com/artifact/io.github.retrace-sdk/retrace-android"><img alt="Maven Central" src="https://img.shields.io/maven-central/v/io.github.retrace-sdk/retrace-android?style=flat-square&label=Maven%20Central&color=3DDC84&logo=android&logoColor=white"></a>
    <img alt="Android" src="https://img.shields.io/badge/Android-API%2021%2B%20(16KB%20ELF)-3DDC84?style=flat-square&logo=android&logoColor=white">
    <img alt="iOS" src="https://img.shields.io/badge/iOS-13%2B%20SwiftPM%20XCFramework-000000?style=flat-square&logo=apple">
    <img alt="Zero Network" src="https://img.shields.io/badge/Network-0%20Lines%20%2F%200%20Permissions-10B981?style=flat-square">
    <img alt="License" src="https://img.shields.io/badge/License-MIT%20%2F%20Apache--2.0-blue?style=flat-square">
  </p>
</div>

---

## The Story: Friday 3:14 PM, Checkout Breaks in Production

> A customer taps **"Pay $49"**, the screen freezes for half a second, and the app crashes.

| Without Retrace | **With Retrace** |
| :--- | :--- |
| **CS receives**: *"Payment doesn't work, please fix."* | **Zero user interaction needed on crash** — next time the app opens, Retrace silently exports a **26 KB MP4** of the exact 30s before the crash and auto-delivers it to `#crash-alerts` (Slack/Discord/Server/Sentry). *(For non-crash bugs, users can also tap "Report Bug" to send via Email/Share in 1 tap.)* |
| **Crashlytics shows**: `IllegalStateException` on line 142 — zero visual context. | **Credit card is auto-redacted in native RAM** before pixels touch disk, with every tap ripple visible. |
| **Ops / PM / Devs spend 4 hours** asking the user what screen they were on and trying to reproduce it. | **Ops, PM, and Engineers watch the replay in 1 click** right inside **Slack, Discord, Email, or Jira** — and pinpoint the exact double-tap race condition in 30 seconds. |

## Live Demo (Recorded by Retrace Itself)

<div align="center">
  <img src="assets/demo.webp" alt="Retrace live Android session replay showing in-RAM PII card masking, 10 FPS touch boost, and tap ripples" width="280" />
  <br/>
  <sub><em>Unedited on-device export from Android (:sample) — credit card field redacted in native RAM via <code>Modifier.retraceMask()</code> · <a href="assets/demo.mp4">Download 188 KB H.264 MP4</a></em></sub>
</div>

---

## Where Do Video Reports Go? (Zero Storage Server Required)

You do **not** need S3, Firebase Storage, or a paid session-replay backend to receive video bug reports. Pick the workflow that matches your team size:

| Mode / Team | User Action Needed? | How Reports Reach Ops & Devs | Storage Server? | Integration |
| :--- | :---: | :--- | :---: | :--- |
| **Silent Auto Crash Report** *(Ops / Product Teams)* | **None (0 taps)** | Pass `onCrashReplay` to `Retrace.install` — auto-posts 26 KB MP4 on next launch to **Discord/Slack `#crash-alerts`**, Resend/SendGrid email API, or your server | **None** *(channel-hosted)* | **3 lines** (`onCrashReplay`) |
| **Built-in Email Report** *(Solo / Indie Devs)* | 1 tap *(Send)* | `Retrace.shareByEmail` / `makeMailComposer` — opens Gmail/Apple Mail with 26 KB `.mp4` + device info pre-attached | **None (0 infra)** | **1 line** (built-in) |
| **Built-in OS Share Sheet** *(CS / QA / Beta)* | 1 tap *(Share)* | `Retrace.share` / `presentShareSheet` — drop video straight into Slack, Discord, KakaoTalk, Teams, or AirDrop | **None (0 infra)** | **1 line** (built-in) |
| **Enterprise / Existing Stack** | **None** or 1 tap | Attach `replay.file` (`.mp4` / `.webp`) to **Jira, Linear, Zendesk, Sentry, Datadog, or S3** | Existing tools | Pass `File` / `URL` |

```mermaid
flowchart LR
    U["User Hits Crash or Bug<br/>(App Always Recording Last 30s)"] --> R["retrace-core (Rust mmap Ring)<br/>0.88 ms · RAM PII Redaction · 0 MediaCodec"]
    R --> E["Export Single File<br/>26 KB H.264 MP4 or 39 KB WebP"]
    E -->|"Silent Auto on Crash Restart (0 User Taps)"| W["Slack / Discord Webhook / Ops API<br/>(#crash-alerts inline playback · 0 S3)"]
    E -->|"1-Tap User Report (0 Server)"| M["Built-in Email / OS Share Sheet<br/>(Gmail, Apple Mail, KakaoTalk, AirDrop)"]
    E -->|"Existing Stack"| T["Jira / Linear / Zendesk / Sentry / S3"]
```

---

## Why Retrace vs. Alternatives?

| Capability | **Retrace** | Commercial Replay SaaS | Hardware `MediaCodec` Recorders |
| :--- | :---: | :---: | :---: |
| **Dedicated Replay Backend** | **None (0 infra, 0 monthly bill)** | Required ($$$ per session) | Custom upload pipeline |
| **Built-in Email / Share Delivery** | **Yes (scoped FileProvider & MailComposer)** | No | No |
| **Network Code Inside SDK** | **0 lines / 0 Android permissions** | Always-on telemetry SDK | Varies |
| **Hardware Encoder Conflicts** | **0** (Rust SIMD + LZ4 hot path) | Medium | High (ExoPlayer / Camera / WebRTC) |
| **Crash / OOM / LMK Survival** | **2-segment rotating `mmap` + CRC32** | Often drops final seconds | Corrupts unfinalized `moov` atom |
| **PII Privacy Masking** | **In-RAM redaction + opt-in `maskAllText`** | Client/Server post-process | Rarely built-in |
| **Hot-Path Latency (360×800)** | **0.88 ms** (0 per-frame allocs) | 5–20 ms | Thermal throttling |
| **30s Output Size** | **26.3 KB (MP4) / 39.7 KB (WebP)** | 200 KB–2 MB | 1–5 MB |

---

## Installation

### iOS — Swift Package Manager (1 Line)

Add `https://github.com/retrace-sdk/retrace-ios` in Xcode (**File → Add Package Dependencies…**) or `Package.swift`:

```swift
dependencies: [
    .package(url: "https://github.com/retrace-sdk/retrace-ios.git", from: "0.1.1"),
]
```

### Android — Maven Central (1 Line · API 21+, 16 KB ELF, Zero `libc++_shared.so`)

Add the dependency to your module's `build.gradle.kts` (`mavenCentral()` enabled):

```kotlin
dependencies {
    implementation("io.github.retrace-sdk:retrace-android:0.1.1")
}
```

<details>
<summary>Offline / air-gapped install via GitHub Releases AAR (with SLSA Build Provenance)</summary>

Download `retrace-android-v0.1.1.aar` from **[GitHub Releases](https://github.com/retrace-sdk/retrace/releases/tag/v0.1.1)** (optionally verify via `gh attestation verify retrace-android-v0.1.1.aar --owner retrace-sdk`) and reference it directly:

```kotlin
dependencies {
    implementation(files("libs/retrace-android-v0.1.1.aar"))
}
```

</details>

---

## Quick Start

### Android (API 21+ · Kotlin / Jetpack Compose)

```kotlin
// 1. Application.onCreate() — starts 0.88 ms mmap recorder (0 INTERNET permissions!)
//    Optional trailing lambda enables SILENT AUTO CRASH REPORTING (0 user taps!):
Retrace.install(
    application = this,
    config = RetraceConfig(
        idleFps = 2,
        activeFps = 10,
        // Optional: maskAllText = true (GDPR/Fintech), respectFlagSecure = true
    )
) { crashReplay ->
    // Runs automatically in background on next launch after a crash (before new frames overwrite the ring).
    // Post the 26 KB MP4 to Discord/Slack webhook (0 S3!), Sentry, or your API.
    // Throw to retry on next launch; return normally to auto-acknowledge.
    uploadToOpsChannel(crashReplay.file)
}

// 2. Redact sensitive UI inside native RAM before pixels touch disk
OutlinedTextField(
    value = cardNumber,
    onValueChange = { cardNumber = it },
    modifier = Modifier.retraceMask() // passwords/emails in EditText are auto-masked
)

// 3. For non-crash user bug reports (zero backend): send 26 KB MP4 via Email or OS Share Sheet
val replay = Retrace.exportMp4(context, maxDurationMs = 30_000L)
Retrace.shareByEmail(
    context = context,
    recipients = listOf("bugs@yourapp.com"),
    replay = replay,
)
```

### iOS (iOS 13+ · Swift / SwiftUI / UIKit)

```swift
import Retrace
import SwiftUI

// 1. App.init() or AppDelegate — SILENT AUTO CRASH REPORTING (0 user taps!)
try Retrace.install(config: RetraceConfig(idleFps: 2, activeFps: 10)) { crashReplay in
    // Auto-runs in background after a crash; auto-acknowledges on success, retries if thrown.
    try await uploadToOpsChannel(crashReplay.fileURL)
}

// 2. Redact sensitive SwiftUI or UIKit views (secure text inputs are auto-masked)
TextField("Card Number", text: $cardNumber)
    .retraceMask()
// Optional Strict Privacy Mode: RetraceConfig(maskAllText: true) + .retraceUnmask()

// 3. For non-crash user bug reports (0 backend): deliver via Apple Mail or iOS Share Sheet
let replay = try await Retrace.exportMp4(maxDurationMs: 30_000)
if let mailVC = RetraceDelivery.makeMailComposer(to: ["bugs@yourapp.com"], replay: replay) {
    viewController.present(mailVC, animated: true)
} else {
    RetraceDelivery.presentShareSheet(from: viewController, replay: replay)
}
```

<details>
<summary><strong>Bonus: 5-Line Auto-Upload to Discord Webhook (Free Inline Video Hosting for Ops Teams)</strong></summary>

Because Retrace itself contains **zero networking code**, your host app controls where crash replays go. Need a free team `#crash-alerts` feed with zero S3 bucket? Post `replay.file` directly to a Discord Webhook (or Slack `files.getUploadURLExternal`):

```kotlin
// Host app example with OkHttp — zero storage server needed!
val body = MultipartBody.Builder().setType(MultipartBody.FORM)
    .addFormDataPart("content", "🚨 Crash replay (${replay.durationMs / 1000}s · ${replay.outputBytes / 1024} KB)")
    .addFormDataPart("file", replay.file.name, replay.file.asRequestBody("video/mp4".toMediaType()))
    .build()
okHttpClient.newCall(Request.Builder().url(DISCORD_WEBHOOK_URL).post(body).build()).execute()
```

</details>

---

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

## Security & Supply-Chain Trust

See [SECURITY.md](SECURITY.md) for the full threat model and verification instructions:
- **Zero-Network SDK**: 0 lines of networking code, 0 Android `<uses-permission>` entries (enforced in CI), iOS `PrivacyInfo.xcprivacy` included (`NSPrivacyTracking = false`).
- **Hardened Rust Parser**: Defends against LZ4 OOM decompression bombs, oversized dimensions, symlink attacks, and `NaN`/null PII masks (fail-closed).
- **SLSA Build Provenance**: Official GitHub Releases are signed via `actions/attest-build-provenance` (`gh attestation verify`).

## Repository Layout

```text
retrace/
├── crates/
│   ├── retrace-core/      # Pure Rust SIMD, NEON RGBA/BGRA, PII mask, tile-diff, mmap ring, WebP & MP4 muxers
│   ├── retrace-jni/       # Android JNI + NDK libjnigraphics (AndroidBitmap_lockPixels)
│   ├── retrace-ffi/       # C-ABI FFI + headers/modulemap for iOS XCFramework & native consumers
│   └── retrace-cli/       # Desktop/CI inspector, WebP/MP4 exporter, and benchmark CLI
├── android/
│   ├── retrace/           # Android Library (:retrace AAR, API 21+, scoped RetraceFileProvider)
│   └── sample/            # Jetpack Compose demo app (:sample APK)
├── ios/
│   ├── Package.swift      # Swift Package Manager manifest (iOS 13+ / macOS 13+, PrivacyInfo.xcprivacy)
│   ├── Sources/Retrace/   # SwiftUI + UIKit SDK, adaptive capturer, masks, Mail & Share delivery
│   └── Tests/RetraceTests/# End-to-end Swift → C-FFI → Rust tests
├── scripts/
│   ├── build-android-libs.sh
│   └── build-ios-xcframework.sh
└── docs/i18n/             # Korean, Japanese, and Simplified Chinese documentation
```

## Building from Source

```bash
# 1. Run Rust tests, Clippy, & CLI benchmark (exports both WebP and MP4)
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run --release -p retrace-cli -- bench --frames 60 --out demo_bench.webp --out-mp4 demo_bench.mp4

# 2. Build Android native libraries (API 21+, arm64-v8a / armeabi-v7a / x86_64) & AAR/APK
./scripts/build-android-libs.sh
cd android && ./gradlew :retrace:assembleRelease :sample:assembleDebug

# 3. Build iOS/macOS XCFramework (iOS 13+) & run Swift Package tests
./scripts/build-ios-xcframework.sh
cd ios && swift test
```

## License

Dual-licensed under [MIT](LICENSE) or Apache-2.0. OpenH264 software H.264 encoder is licensed under BSD-2-Clause.
