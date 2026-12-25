# Contributing to Retrace

Thank you for your interest in contributing to **Retrace**! Questions and PRs are welcome in English, Korean, Japanese, or Chinese.

## Repository Overview

- `crates/retrace-core`: Pure Rust engine (SIMD downscale, NEON RGBA/BGRA→RGB24, PII redaction, 16×16 tile diff, LZ4, 2-segment mmap ring buffer, Animated WebP & Faststart H.264 MP4 muxers).
- `crates/retrace-jni`: Android JNI bridge (`AndroidBitmap_lockPixels`).
- `crates/retrace-ffi`: C-ABI bridge (`include/retrace_ffi.h` + `module.modulemap`) for iOS XCFramework and native consumers.
- `crates/retrace-cli`: Desktop/CI inspect, export, and benchmark CLI.
- `android/`: `:retrace` library (`.aar`) and `:sample` Jetpack Compose demo app.
- `ios/`: Swift Package (`Package.swift`), SwiftUI/UIKit SDK, and XCTest suite.
- `scripts/`: Native build scripts and SwiftPM release sync (`sync-retrace-ios.sh`; see [docs/RELEASING.md](docs/RELEASING.md)).

## Local Verification Checklist

Before opening a pull request, please verify the layers touched by your change:

```bash
# Rust workspace & WebP-only feature gate
cargo test --workspace
cargo check --locked -p retrace-core --no-default-features

# Android (requires Android NDK & cargo-ndk)
./scripts/build-android-libs.sh
cd android && ./gradlew :retrace:assembleRelease :sample:assembleDebug

# iOS (macOS with Xcode)
./scripts/build-ios-xcframework.sh
cd ios && swift test
```

## Code Quality Guidelines

1. **Zero hot-path allocations**: Preserve scratch-buffer reuse in `retrace-core`, `retrace-jni`, `retrace-ffi`, and platform capturers.
2. **Privacy first**: Never let unredacted pixels hit `mmap` storage; fail closed on invalid mask inputs.
3. **16 KB ELF alignment & self-contained Android `.so`**: Keep `CXXSTDLIB=c++_static` so `:retrace` never requires `libc++_shared.so`.
4. **Swift 6 strict concurrency**: Ensure `ios/Sources/Retrace/*.swift` compiles cleanly with `-strict-concurrency=complete`.
