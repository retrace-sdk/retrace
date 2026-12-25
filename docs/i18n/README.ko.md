<div align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="../../assets/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="../../assets/logo-light.svg">
    <img alt="Retrace — Mobile Flight Recorder" src="../../assets/logo-light.svg" width="360">
  </picture>

  <p><strong>백엔드 인프라 없이 동작하는 Android &amp; iOS용 Rust 블랙박스(Flight Recorder) SDK.</strong><br/>
  크래시·ANR·버그 신고 직전 30~60초 UI를 단 하나의 <strong>26 KB H.264 MP4</strong> 또는 <strong>39 KB Animated WebP</strong> 파일로 추출합니다.</p>

  <p>
    <a href="../../README.md">English</a> ·
    <a href="README.ko.md"><strong>한국어</strong></a> ·
    <a href="README.ja.md">日本語</a> ·
    <a href="README.zh-CN.md">简体中文</a>
  </p>
</div>

---

> **추출된 `.mp4` 또는 `.webp` 파일을 Slack, Jira, Linear, Datadog, Firebase, S3 어디든 바로 첨부하세요.**
> 별도 리플레이 서버 없음 · 세션당 SaaS 과금 없음 · `MediaCodec` 충돌 0.

## 실제 동작 데모 (Retrace로 직접 녹화)

<div align="center">
  <img src="../../assets/demo.webp" alt="Retrace Android 실제 녹화 리플레이 — 카드번호 네이티브 RAM 마스킹, BOOST 10 FPS, 터치 리플" width="280" />
  <br/>
  <sub><em>Android <code>:sample</code>에서 온디바이스로 직접 추출한 무편집 리플레이 — 카드 번호가 <code>Modifier.retraceMask()</code>로 네이티브 메모리에서 즉시 가려집니다 · <a href="../../assets/demo.mp4">188 KB H.264 MP4 보기</a></em></sub>
</div>

## 왜 Retrace인가요?

스택 트레이스는 앱이 *어디서* 죽었는지만 알려줄 뿐, 유저가 10초 전에 *무엇을 탭했는지*는 보여주지 않습니다. 기존 세션 리플레이 SDK는 고가의 전용 백엔드를 강제하거나, 백그라운드에서 하드웨어 `MediaCodec`을 점유해 ExoPlayer·카메라·WebRTC와 충돌하고 OOM/SIGKILL 시 깨진 영상 파일을 남깁니다.

| 비교 항목 | **Retrace** | 상용 Replay SaaS (Sentry/Datadog 등) | 하드웨어 `MediaCodec` 녹화기 |
| :--- | :---: | :---: | :---: |
| **전용 백엔드 필요 여부** | **없음 (독립형 SDK)** | 필수 (세션당 과금) | 직접 구축 필요 |
| **출력 포맷** | **Faststart H.264 MP4 & Animated WebP** | 전용 플레이어 / DOM JSON | 일반 MP4 |
| **하드웨어 인코더 충돌** | **0** (Rust SIMD + LZ4 핫패스) | 중간 | 높음 (ExoPlayer/카메라/WebRTC) |
| **크래시·OOM·LMK 생존성** | **2-세그먼트 순환 `mmap` + CRC32 복구** | 마지막 수 초 유실 빈번 | 미완료 `moov` 손상 |
| **개인정보(PII) 마스킹** | **디스크 기록 전 네이티브 RAM 선(先) 마스킹** | 클라이언트/서버 후처리 | 대부분 미지원 |
| **핫패스 처리 시간 (360×800)** | **0.88 ms** (프레임당 0 alloc) | 5~20 ms | 발열·스로틀링 |
| **30초 파일 크기** | **26.3 KB (MP4) / 39.7 KB (WebP)** | 200 KB~2 MB | 1~5 MB |

## 실측 벤치마크

| 지표 | 실측 결과 |
| :--- | :--- |
| **Android 에뮬레이터 핫패스 (Pixel 5 API 32, BOOST 10 FPS)** | **0.88 ms** (최적화 전 17.64 ms 대비 **20배 단축**) |
| **GPU 사전 축소 패스트패스 (`360×800`, 0 alloc)** | **p50 0.74 ms / avg 0.78 ms** |
| **정지 화면 (`OnDrawListener` 0-GPU 스킵)** | **GPU 리드백 0회 · ~0.005 ms** (32 B 하트비트) |
| **링버퍼 메모리/디스크 사용량 (60프레임)** | **87.0 KB** (원본 RGBA 593.3 MB 대비 **6,982배 절감**) |
| **30초 Faststart H.264 MP4 출력 (`avc1`, VFR, `ffprobe` 검증)** | **26.3 KB · 146 ms** |
| **30초 무손실 Animated WebP 출력** | **39.7 KB · 21 ms** |
| **Android `arm64-v8a` 네이티브 `.so`** | **1.3 MB** (16 KB ELF 정렬 · `libc++_shared.so` 의존성 0) |

## 빠른 시작

### Android (Kotlin / Jetpack Compose)

```kotlin
// 1. Application.onCreate()
Retrace.install(
    application = this,
    config = RetraceConfig(idleFps = 2, activeFps = 10, maxWidth = 360, maxHeight = 800)
)

// 2. 민감 UI 마스킹 (비밀번호·이메일 EditText는 자동 마스킹)
OutlinedTextField(
    value = cardNumber,
    onValueChange = { cardNumber = it },
    modifier = Modifier.retraceMask()
)

// 3. 크래시 재실행 또는 버그 신고 시 직전 30초 MP4 / WebP 추출
if (Retrace.hasPendingCrashReplay(context)) {
    val replay = Retrace.exportReplay(context, format = ExportFormat.MP4, maxDurationMs = 30_000L)
    Retrace.acknowledgeCrashReplay(context)
}
```

### iOS (Swift / SwiftUI / UIKit)

```swift
import Retrace
import SwiftUI

// 1. App.init() 또는 AppDelegate
try Retrace.install(config: RetraceConfig(idleFps: 2, activeFps: 10))

// 2. 민감 SwiftUI / UIKit 뷰 마스킹 (isSecureTextEntry·비밀번호/카드 필드는 자동 마스킹)
TextField("카드 번호", text: $cardNumber)
    .retraceMask()
// UIKit: cardField.retraceMasked = true

// 3. 직전 30초 Faststart H.264 MP4 또는 Animated WebP 추출
if Retrace.hasPendingCrashReplay() {
    let replay = try await Retrace.exportReplay(format: .mp4, maxDurationMs: 30_000)
    Retrace.acknowledgeCrashReplay()
}
```

## 소스에서 빌드하기

```bash
cargo test --workspace
./scripts/build-android-libs.sh
cd android && ./gradlew :retrace:assembleRelease :sample:assembleDebug

./scripts/build-ios-xcframework.sh
cd ios && swift test
```

## 라이선스

[MIT](../../LICENSE) 또는 Apache-2.0 듀얼 라이선스. (소프트웨어 H.264 인코더 OpenH264는 BSD-2-Clause)
