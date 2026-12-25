<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../assets/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="../../assets/logo-light.svg">
    <img alt="Retrace — Mobile Flight Recorder" src="../../assets/logo-light.svg" width="360">
  </picture>

  <p><strong>バックエンド不要・Rust 製の Android &amp; iOS フライトレコーダー SDK。</strong><br/>
  クラッシュ・ANR・バグ報告の直前 30〜60 秒の UI を、単一の <strong>26 KB H.264 MP4</strong> または <strong>39 KB Animated WebP</strong> として書き出します。</p>

  <p>
    <a href="../../README.md">English</a> ·
    <a href="README.ko.md">한국어</a> ·
    <a href="README.ja.md"><strong>日本語</strong></a> ·
    <a href="README.zh-CN.md">简体中文</a>
  </p>
</div>

---

> **書き出した `.mp4` / `.webp` はそのまま Slack・Jira・Linear・Datadog・Firebase・S3 に添付可能。**
> 専用リプレイサーバー不要 · セッション課金なし · `MediaCodec` 競合ゼロ。

## 実機デモ（Retrace 自身で録画）

<div align="center">
  <img src="../../assets/demo.webp" alt="Retrace Android ライブデモ — ネイティブ RAM でのカード番号マスキングとタッチリップル" width="280" />
  <br/>
  <sub><em>Android <code>:sample</code> でオンデバイス書き出しした無編集リプレイ — カード番号は <code>Modifier.retraceMask()</code> によりネイティブ RAM 上で自動墨消し · <a href="../../assets/demo.mp4">188 KB H.264 MP4 を開く</a></em></sub>
</div>

## 主な特長

- **共通 Rust コア (`retrace-core`)**: Android (JNI `AndroidBitmap_lockPixels`) と iOS (C-ABI XCFramework + Swift Package) で 100% 同一の録画・圧縮・復元エンジンを共有。
- **`MediaCodec` 競合ゼロ**: ホットパスは ARM64 NEON + 16×16 ダーティタイル差分 + ゼロアロケーション LZ4 のみ。ExoPlayer・カメラ・WebRTC と一切競合しません。
- **クラッシュ・OOM・LMK 耐性**: 2 セグメント循環 `mmap` + CRC32 検証により、強制終了直前のフレームまで安全に復元。
- **ネイティブ RAM 上での PII マスキング**: `Modifier.retraceMask()` / SwiftUI `.retraceMask()` / パスワード入力欄をディスク書き込み前にネイティブメモリ上で墨消し。
- **超軽量な MP4 / Animated WebP 出力**: 30 秒のリプレイが **26.3 KB (Faststart H.264 MP4)** または **39.7 KB (ロスレス Animated WebP)**。

## 実測ベンチマーク

| 指標 | 実測値 |
| :--- | :--- |
| **Android エミュレータ ホットパス (BOOST 10 FPS)** | **0.88 ms** (最適化前 17.64 ms から **20 倍高速化**) |
| **GPU 事前縮小ファーストパス (`360×800`, 0 alloc)** | **p50 0.74 ms / avg 0.78 ms** |
| **リングバッファ使用量 (60 フレーム)** | **87.0 KB** (生 RGBA 593.3 MB 比 **6,982 倍圧縮**) |
| **30 秒 Faststart H.264 MP4 (`avc1`, VFR)** | **26.3 KB · 146 ms** |
| **30 秒 Animated WebP** | **39.7 KB · 21 ms** |

## クイックスタート

### Android (Kotlin / Compose)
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

## ライセンス

[MIT](../../LICENSE) / Apache-2.0 デュアルライセンス（OpenH264 は BSD-2-Clause）。
