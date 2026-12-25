<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../assets/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="../../assets/logo-light.svg">
    <img alt="Retrace — Mobile Flight Recorder" src="../../assets/logo-light.svg" width="360">
  </picture>

  <p><strong>曖昧なバグ報告を 26 KB の動画レポートに — バックエンド・ストレージ不要。</strong><br/>
  Android (API 21+) &amp; iOS (13+) 向け Rust フライトレコーダー SDK。クラッシュ直前 30 秒の UI 動画を <strong>メール・Slack・Discord・Jira・S3</strong> へ直接届けます。</p>

  <p>
    <a href="../../README.md">English</a> ·
    <a href="README.ko.md">한국어</a> ·
    <a href="README.ja.md"><strong>日本語</strong></a> ·
    <a href="README.zh-CN.md">简体中文</a>
  </p>
</div>

---

## 現場シナリオ：金曜 15:14、決済画面でクラッシュ発生

| Retrace 導入前 | **Retrace 導入後** |
| :--- | :--- |
| CS 問い合わせ：「決済ができません」 | ユーザーが「バグを報告」をタップ（または再起動時にクラッシュ報告） |
| Crashlytics：スタックトレースのみで直前操作が不明 | **直前 30 秒を 26 KB MP4 で書き出し**（カード番号は RAM 上で自動墨消し・タップ位置を表示） |
| 運用・PM・開発が再現手順の特定に数時間 | **メール・Slack・Discord・Jira で 1 クリック再生**、30 秒で原因特定 |

## 実機デモ（Retrace 自身で録画）

<div align="center">
  <img src="../../assets/demo.webp" alt="Retrace Android ライブデモ — ネイティブ RAM でのカード番号マスキングとタッチリップル" width="280" />
  <br/>
  <sub><em>Android <code>:sample</code> でオンデバイス書き出しした無編集リプレイ — カード番号は <code>Modifier.retraceMask()</code> によりネイティブ RAM 上で自動墨消し · <a href="../../assets/demo.mp4">188 KB H.264 MP4 を開く</a></em></sub>
</div>

## 動画レポートの受け取り方（ストレージサーバー不要）

| モード / 規模 | ユーザー操作 | 受け取りルート | ストレージ必要？ | 導入 |
| :--- | :---: | :--- | :---: | :--- |
| **クラッシュ自動報告** *(運用・開発チーム)* | **不要 (完全自動)** | `Retrace.install` の `onCrashReplay` で再起動時に **Slack / Discord `#crash-alerts`** や自社サーバーへ自動送信 | **不要 (チャンネル保存)** | **3 行** |
| **内蔵メール報告** *(個人・小規模)* | 1 タップ | `Retrace.shareByEmail` / `makeMailComposer` — 26 KB MP4 と端末情報を自動添付 | **不要 (0 インフラ)** | **1 行** |
| **内蔵 OS 共有シート** *(CS / QA)* | 1 タップ | `Retrace.share` / `presentShareSheet` — Slack・Discord・AirDrop へ即共有 | **不要 (0 インフラ)** | **1 行** |
| **エンタープライズ** | **不要** / 1 タップ | **Jira / Linear / Zendesk / Sentry / S3** へ添付 | 既存ツール | `File` / `URL` |

## インストール

- **iOS (Swift Package Manager)**:
  ```swift
  .package(url: "https://github.com/retrace-sdk/retrace-ios.git", from: "0.1.1")
  ```
- **Android (Maven Central · API 21+)**:
  ```kotlin
  implementation("io.github.retrace-sdk:retrace-android:0.1.1")
  ```
  *（オフライン導入は [GitHub Releases (v0.1.1)](https://github.com/retrace-sdk/retrace/releases/tag/v0.1.1) の `retrace-android-v0.1.1.aar` も利用可能）*

## クイックスタート

### Android (API 21+ · Kotlin / Compose)
```kotlin
// クラッシュ後はユーザー操作ゼロで直前 30 秒 MP4 を自動送信
Retrace.install(this, RetraceConfig(idleFps = 2, activeFps = 10)) { crashReplay ->
    uploadToOpsChannel(crashReplay.file)
}
OutlinedTextField(value = card, onValueChange = { card = it }, modifier = Modifier.retraceMask())

// 一般バグ報告（サーバー不要）：26 KB MP4 + 端末情報をメール送信
val replay = Retrace.exportMp4(context)
Retrace.shareByEmail(context, recipients = listOf("bugs@yourapp.com"), replay = replay)
```

### iOS (iOS 13+ · Swift / SwiftUI)
```swift
try Retrace.install(config: RetraceConfig(idleFps: 2, activeFps: 10)) { crashReplay in
    try await uploadToOpsChannel(crashReplay.fileURL)
}
TextField("Card Number", text: $card).retraceMask()

let replay = try await Retrace.exportMp4()
if let mail = RetraceDelivery.makeMailComposer(to: ["bugs@yourapp.com"], replay: replay) {
    vc.present(mail, animated: true)
} else {
    RetraceDelivery.presentShareSheet(from: vc, replay: replay)
}
```

## セキュリティ & ライセンス

ゼロネットワーク設計・Android 権限 0・iOS `PrivacyInfo.xcprivacy`・SLSA Build Provenance の詳細は [SECURITY.md](../../SECURITY.md) をご覧ください。
[MIT](../../LICENSE) / Apache-2.0 デュアルライセンス（OpenH264 は BSD-2-Clause）。
