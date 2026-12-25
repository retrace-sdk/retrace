<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../assets/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="../../assets/logo-light.svg">
    <img alt="Retrace — Mobile Flight Recorder" src="../../assets/logo-light.svg" width="360">
  </picture>

  <p><strong>零后端基础设施的 Rust 移动端黑匣子（Flight Recorder）SDK，全面支持 Android &amp; iOS。</strong><br/>
  将崩溃、ANR 或用户反馈前最后 30–60 秒的界面操作导出为单个 <strong>26 KB H.264 MP4</strong> 或 <strong>39 KB Animated WebP</strong> 文件。</p>

  <p>
    <a href="../../README.md">English</a> ·
    <a href="README.ko.md">한국어</a> ·
    <a href="README.ja.md">日本語</a> ·
    <a href="README.zh-CN.md"><strong>简体中文</strong></a>
  </p>
</div>

---

> **导出的 `.mp4` 或 `.webp` 可直接拖入 Slack、Jira、Linear、Datadog、Firebase 或 S3 播放。**
> 无需回放服务器 · 无按量 SaaS 费用 · 零 `MediaCodec` 硬件编码冲突。

## 实机录屏演示（由 Retrace 自身导出）

<div align="center">
  <img src="../../assets/demo.webp" alt="Retrace Android 实机演示 — 原生内存卡号脱敏、BOOST 10 FPS 与触控波纹" width="280" />
  <br/>
  <sub><em>Android <code>:sample</code> 端侧直接导出的未剪辑回放 — 银行卡号经 <code>Modifier.retraceMask()</code> 在原生内存中即时遮罩 · <a href="../../assets/demo.mp4">查看 188 KB H.264 MP4</a></em></sub>
</div>

## 核心优势

- **Android & iOS 100% 共享 Rust 核心 (`retrace-core`)**：Android 采用 NDK `AndroidBitmap_lockPixels` 零拷贝 JNI，iOS 采用 C-ABI XCFramework + Swift Package。
- **零 `MediaCodec` 冲突**：热路径仅使用 ARM64 NEON + 16×16 脏块差分 + 零分配 LZ4，绝不与 ExoPlayer、相机或 WebRTC 争夺硬件编码器。
- **崩溃 / OOM / LMK 强恢复**：双段循环 `mmap` 环形缓冲区 + CRC32 校验，进程突然被杀也能无损恢复崩溃前最后一刻画面。
- **原生内存级隐私脱敏 (PII Masking)**：支持 Compose `Modifier.retraceMask()`、SwiftUI `.retraceMask()` 及密码/邮箱输入框自动识别，像素落盘前即在原生 RAM 中完成遮罩。
- **极致体积的 MP4 与 Animated WebP**：30 秒界面回放仅 **26.3 KB (Faststart H.264 MP4)** 或 **39.7 KB (无损 Animated WebP)**。

## 实测性能指标

| 指标 | 实测结果 |
| :--- | :--- |
| **Android 模拟器热路径 (Pixel 5 API 32, BOOST 10 FPS)** | **0.88 ms**（优化前 17.64 ms，**提速 20 倍**） |
| **GPU 预缩放快速路径 (`360×800`, 零堆分配)** | **p50 0.74 ms / avg 0.78 ms** |
| **环形缓冲区占用 (60 帧)** | **87.0 KB**（较原始 RGBA 593.3 MB 缩小 **6,982 倍**） |
| **30 秒 Faststart H.264 MP4 (`avc1`, VFR)** | **26.3 KB · 146 ms** |
| **30 秒无损 Animated WebP** | **39.7 KB · 21 ms** |

## 快速上手

### Android (Kotlin / Jetpack Compose)
```kotlin
Retrace.install(this, RetraceConfig(idleFps = 2, activeFps = 10))
OutlinedTextField(value = card, onValueChange = { card = it }, modifier = Modifier.retraceMask())
if (Retrace.hasPendingCrashReplay(context)) {
    val replay = Retrace.exportReplay(context, format = ExportFormat.MP4)
    Retrace.acknowledgeCrashReplay(context)
}
```

### iOS (Swift / SwiftUI)
```swift
try Retrace.install(config: RetraceConfig(idleFps = 2, activeFps = 10))
TextField("Card Number", text: $card).retraceMask()
if Retrace.hasPendingCrashReplay() {
    let replay = try await Retrace.exportReplay(format: .mp4)
    Retrace.acknowledgeCrashReplay()
}
```

## 开源协议

采用 [MIT](../../LICENSE) / Apache-2.0 双重许可（OpenH264 软件编码器采用 BSD-2-Clause）。
