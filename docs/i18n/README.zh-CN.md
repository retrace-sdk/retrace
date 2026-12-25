<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../assets/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="../../assets/logo-light.svg">
    <img alt="Retrace — Mobile Flight Recorder" src="../../assets/logo-light.svg" width="360">
  </picture>

  <p><strong>把模糊的用户 Bug 反馈变成 26 KB 实况视频报告 — 零后端、零对象存储。</strong><br/>
  支持 Android (API 21+) 与 iOS (13+) 的 Rust 移动端黑匣子 SDK，将崩溃或反馈前 30 秒视频直接投递到 <strong>邮件、Slack、Discord、Jira 或 S3</strong>。</p>

  <p>
    <a href="../../README.md">English</a> ·
    <a href="README.ko.md">한국어</a> ·
    <a href="README.ja.md">日本語</a> ·
    <a href="README.zh-CN.md"><strong>简体中文</strong></a>
  </p>
</div>

---

## 真实场景：周五 15:14，线上支付页崩溃

| 没有 Retrace | **接入 Retrace 后** |
| :--- | :--- |
| 客服工单：“支付点不了，闪退了。” | 用户点击“反馈问题”（或下次启动点击“发送崩溃视频”）。 |
| Crashlytics 只有一行堆栈，完全不知道用户点了什么。 | **自动导出崩溃前 30 秒的 26 KB MP4**（银行卡号在原生内存中已脱敏，点击波纹清晰可见）。 |
| 运营、产品、研发花 4 小时反复沟通复现。 | **在邮件、Slack、Discord 或 Jira 中一键播放**，30 秒定位连续双击竞态 Bug。 |

## 实机录屏演示（由 Retrace 自身导出）

<div align="center">
  <img src="../../assets/demo.webp" alt="Retrace Android 实机演示 — 原生内存卡号脱敏、BOOST 10 FPS 与触控波纹" width="280" />
  <br/>
  <sub><em>Android <code>:sample</code> 端侧直接导出的未剪辑回放 — 银行卡号经 <code>Modifier.retraceMask()</code> 在原生内存中即时遮罩 · <a href="../../assets/demo.mp4">查看 188 KB H.264 MP4</a></em></sub>
</div>

## 视频报告传到哪里？（无需自建存储服务器）

| 团队阶段 / 场景 | 接收方式 | 需要存储服务器？ | 接入成本 |
| :--- | :--- | :---: | :--- |
| **独立 / 中小开发者** | **内置邮件报告** (`Retrace.shareByEmail` / `RetraceDelivery.makeMailComposer`) — 自动附带 26 KB MP4 与设备信息直达邮箱 | **不需要 (0 运维)** | **1 行代码** |
| **客服 / QA / 内测用户** | **内置系统分享面板** (`Retrace.share` / `presentShareSheet`) — 一键分享至 Slack、Discord、微信/飞书、AirDrop | **不需要 (0 运维)** | **1 行代码** |
| **创业 / 研发团队** | **Slack / Discord Webhook** — 崩溃重启后自动推送到 `#crash-alerts` 频道内直接播放 | **不需要 (频道托管)** | 宿主 5 行 POST |
| **企业现有体系** | 附加到 **Jira / Linear / Zendesk / Sentry / S3** | 复用现有工具 | 传入 `File` / `URL` |

## 安装

- **iOS (Swift Package Manager)**：
  ```swift
  .package(url: "https://github.com/retrace-sdk/retrace-ios.git", from: "0.1.0")
  ```
- **Android (Maven Central · API 21+)**：
  ```kotlin
  implementation("io.github.retrace-sdk:retrace-android:0.1.0")
  ```
  *（离线环境也可从 [GitHub Releases (v0.1.0)](https://github.com/retrace-sdk/retrace/releases/tag/v0.1.0) 下载 `retrace-android-v0.1.0.aar`）*

## 快速上手

### Android (API 21+ · Kotlin / Jetpack Compose)
```kotlin
Retrace.install(this, RetraceConfig(idleFps = 2, activeFps = 10))
OutlinedTextField(value = card, onValueChange = { card = it }, modifier = Modifier.retraceMask())

// 零后端：1 行代码通过邮件附带 26 KB MP4 与设备信息发送给开发者
val replay = Retrace.exportMp4(context)
Retrace.shareByEmail(context, recipients = listOf("bugs@yourapp.com"), replay = replay)
```

### iOS (iOS 13+ · Swift / SwiftUI)
```swift
try Retrace.install(config: RetraceConfig(idleFps: 2, activeFps: 10))
TextField("Card Number", text: $card).retraceMask()

let replay = try await Retrace.exportMp4()
if let mail = RetraceDelivery.makeMailComposer(to: ["bugs@yourapp.com"], replay: replay) {
    vc.present(mail, animated: true)
} else {
    RetraceDelivery.presentShareSheet(from: vc, replay: replay)
}
```

## 安全与开源协议

零网络代码、Android 零权限、iOS `PrivacyInfo.xcprivacy` 与 SLSA 构建溯源说明见 [SECURITY.md](../../SECURITY.md)。
采用 [MIT](../../LICENSE) / Apache-2.0 双重许可（OpenH264 软件编码器采用 BSD-2-Clause）。
