<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../assets/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="../../assets/logo-light.svg">
    <img alt="Retrace — Mobile Flight Recorder" src="../../assets/logo-light.svg" width="360">
  </picture>

  <p><strong>막연한 유저 버그 제보를 26 KB 실황 영상 리포트로 — 백엔드·스토리지 서버 없이.</strong><br/>
  Android (API 21+) &amp; iOS (13+)용 Rust 블랙박스 SDK. 크래시·버그 직전 30초 영상을 <strong>이메일·Slack·Discord·Jira·S3</strong>로 바로 전달해 운영·기획·개발팀이 1초 만에 재현합니다.</p>

  <p>
    <a href="../../README.md">English</a> ·
    <a href="README.ko.md"><strong>한국어</strong></a> ·
    <a href="README.ja.md">日本語</a> ·
    <a href="README.zh-CN.md">简体中文</a>
  </p>
</div>

---

## 실제 현장 시나리오: 금요일 오후 3시 14분, 결제 화면 크래시

> 유저가 **"49,000원 결제하기"**를 누른 순간 앱이 멈추고 꺼졌습니다.

| Retrace 없을 때 | **Retrace 도입 후** |
| :--- | :--- |
| **CS 인입**: *"결제가 안 돼요. 고쳐주세요."* | **유저가 신고하지 않아도 크래시 직후 자동 리포트** — 유저가 앱을 다시 켜는 순간 백그라운드에서 직전 30초를 **26 KB MP4**로 자동 추출해 운영단 Slack·Discord·서버로 전송 *(일반 버그는 1탭 이메일/공유 제보도 지원)*. |
| **Crashlytics**: 142번 줄 `IllegalStateException` — 유저가 뭘 눌렀는지 알 수 없음. | **카드번호·비밀번호는 네이티브 RAM에서 자동 마스킹**, 유저 터치 리플까지 선명하게 기록. |
| **운영·PM·개발팀이 4시간 동안** 기기 정보 묻고 재현 시도. | **Slack·Discord·이메일·Jira에서 1클릭 재생** — 중복 탭 레이스 컨디션 원인을 30초 만에 특정. |

## 실제 동작 데모 (Retrace로 직접 녹화)

<div align="center">
  <img src="../../assets/demo.webp" alt="Retrace Android 실제 녹화 리플레이 — 카드번호 네이티브 RAM 마스킹, BOOST 10 FPS, 터치 리플" width="280" />
  <br/>
  <sub><em>Android <code>:sample</code>에서 온디바이스로 직접 추출한 무편집 리플레이 — 카드 번호가 <code>Modifier.retraceMask()</code>로 네이티브 메모리에서 즉시 가려집니다 · <a href="../../assets/demo.mp4">188 KB H.264 MP4 보기</a></em></sub>
</div>

---

## 영상 리포트는 어디로 받나요? (스토리지 서버가 없어도 OK)

S3 버킷이나 전용 리플레이 백엔드가 없는 1인·영세 개발자부터 엔터프라이즈 팀까지 바로 쓸 수 있는 4가지 전달 경로를 제공합니다.

| 모드 / 팀 규모 | 유저 조작 | 운영·개발팀이 영상을 받는 방법 | 별도 스토리지 | 연동 난이도 |
| :--- | :---: | :--- | :---: | :--- |
| **크래시 무인 자동 리포트** *(운영·프로덕트 팀)* | **없음 (완전 자동)** | `Retrace.install`에 `onCrashReplay` 람다만 연결 — 재실행 시 백그라운드에서 **Slack/Discord `#crash-alerts` 웹훅**, 이메일 API, 사내 서버로 26 KB MP4 자동 전송 | **불필요** *(채널 무료 호스팅)* | **3줄 (`onCrashReplay`)** |
| **내장 이메일 리포트** *(1인 / 영세 개발자)* | 1탭 *(보내기)* | `Retrace.shareByEmail` / `makeMailComposer` — 유저의 Gmail·Apple Mail에 26 KB `.mp4`와 기기 정보 자동 첨부 | **불필요 (0 인프라)** | **1줄 (내장)** |
| **내장 OS 공유 시트** *(CS / QA / 베타)* | 1탭 *(공유)* | `Retrace.share` / `presentShareSheet` — 카카오톡·Slack·Discord·Teams·AirDrop으로 즉시 전송 | **불필요 (0 인프라)** | **1줄 (내장)** |
| **중대형 / 기존 툴 연동** | **없음** 또는 1탭 | **Jira · Linear · Zendesk · Sentry · Datadog · S3** 이슈에 `replay.file` 자동/수동 첨부 | 기존 툴 활용 | `File` / `URL` 전달 |

---

## 왜 Retrace인가요?

| 비교 항목 | **Retrace** | 상용 Replay SaaS (Sentry/Datadog 등) | 하드웨어 `MediaCodec` 녹화기 |
| :--- | :---: | :---: | :---: |
| **전용 백엔드 / 스토리지** | **없음 (이메일·공유 내장, 0원)** | 필수 (세션당 SaaS 과금) | 직접 구축 필요 |
| **SDK 내부 네트워크 코드** | **0줄 / Android 권한 0개** | 상시 텔레메트리 전송 | 상이 |
| **하드웨어 인코더 충돌** | **0** (Rust SIMD + LZ4 핫패스) | 중간 | 높음 (ExoPlayer/카메라/WebRTC) |
| **크래시·OOM·LMK 생존성** | **2-세그먼트 순환 `mmap` + CRC32** | 마지막 수 초 유실 빈번 | 미완료 `moov` 손상 |
| **개인정보(PII) 마스킹** | **RAM 선(先) 마스킹 + `maskAllText` 옵션** | 클라이언트/서버 후처리 | 대부분 미지원 |
| **핫패스 처리 시간 (360×800)** | **0.88 ms** (프레임당 0 alloc) | 5~20 ms | 발열·스로틀링 |
| **30초 파일 크기** | **26.3 KB (MP4) / 39.7 KB (WebP)** | 200 KB~2 MB | 1~5 MB |

## 설치하기

### iOS — Swift Package Manager (1줄 설치)

Xcode(**File → Add Package Dependencies…**) 또는 `Package.swift`에 `https://github.com/retrace-sdk/retrace-ios`를 추가하세요:

```swift
dependencies: [
    .package(url: "https://github.com/retrace-sdk/retrace-ios.git", from: "0.1.1"),
]
```

### Android — Maven Central (1줄 설치 · API 21+, 16 KB ELF 정렬)

앱 모듈의 `build.gradle.kts`에 한 줄만 추가하세요(`mavenCentral()` 기준):

```kotlin
dependencies {
    implementation("io.github.retrace-sdk:retrace-android:0.1.1")
}
```

*(오프라인·망분리 환경은 **[GitHub Releases (v0.1.1)](https://github.com/retrace-sdk/retrace/releases/tag/v0.1.1)**에서 `retrace-android-v0.1.1.aar`를 직접 내려받아 `gh attestation verify retrace-android-v0.1.1.aar --owner retrace-sdk`로 SLSA 서명 검증 후 사용할 수 있습니다.)*

## 빠른 시작

### Android (API 21+ · Kotlin / Jetpack Compose)

```kotlin
// 1. Application.onCreate() — 권한 0개·0.88ms 녹화 + 크래시 무인 자동 리포트(유저 조작 0!)
Retrace.install(
    application = this,
    config = RetraceConfig(idleFps = 2, activeFps = 10)
    // 옵션: maskAllText = true (금융/의료/GDPR), respectFlagSecure = true
) { crashReplay ->
    // 크래시 후 앱 재실행 시 백그라운드에서 자동 실행 (새 프레임 오염 전 직전 30초 MP4 추출)
    // Discord/Slack 웹훅(서버 0원), 사내 API, S3, Sentry 등으로 자동 전송
    // 성공 시 자동 정리, 예외 발생(오프라인 등) 시 다음 실행 때 재시도
    uploadToOpsChannel(crashReplay.file)
}

// 2. 민감 UI 마스킹 (비밀번호·이메일 EditText는 자동 마스킹)
OutlinedTextField(
    value = cardNumber,
    onValueChange = { cardNumber = it },
    modifier = Modifier.retraceMask()
)

// 3. 크래시 외 일반 버그 제보(스토리지 0원): 1줄로 이메일에 26 KB MP4 + 기기 정보 첨부
val replay = Retrace.exportMp4(context, maxDurationMs = 30_000L)
Retrace.shareByEmail(
    context = context,
    recipients = listOf("support@yourapp.com"),
    replay = replay,
)
```

### iOS (iOS 13+ · Swift / SwiftUI / UIKit)

```swift
import Retrace
import SwiftUI

// 1. App.init() 또는 AppDelegate — 크래시 무인 자동 리포트(유저 조작 0!)
try Retrace.install(config: RetraceConfig(idleFps: 2, activeFps: 10)) { crashReplay in
    // 크래시 재실행 시 백그라운드 자동 호출 (성공 시 자동 정리, 실패 시 재시도)
    try await uploadToOpsChannel(crashReplay.fileURL)
}

// 2. 민감 SwiftUI / UIKit 뷰 마스킹 (isSecureTextEntry·비밀번호/카드 자동 마스킹)
TextField("카드 번호", text: $cardNumber)
    .retraceMask()

// 3. 일반 버그 제보: 26 KB MP4 추출 후 이메일(Apple Mail) 또는 OS 공유 시트로 즉시 전달
let replay = try await Retrace.exportMp4(maxDurationMs: 30_000)
if let mailVC = RetraceDelivery.makeMailComposer(to: ["support@yourapp.com"], replay: replay) {
    viewController.present(mailVC, animated: true)
} else {
    RetraceDelivery.presentShareSheet(from: viewController, replay: replay)
}
```

## 보안 & 공급망 신뢰

자세한 위협 모델과 검증 방법은 [SECURITY.md](../../SECURITY.md)를 참고하세요.
- **Zero-Network SDK**: 네트워크 코드 0줄, Android 권한 0개(CI 자동 검증), iOS `PrivacyInfo.xcprivacy` 내장.
- **SLSA Build Provenance**: GitHub Release의 `.aar` / `.xcframework.zip`에 암호화 빌드 증명서 자동 서명.

## 라이선스

[MIT](../../LICENSE) 또는 Apache-2.0 듀얼 라이선스. (소프트웨어 H.264 인코더 OpenH264는 BSD-2-Clause)
