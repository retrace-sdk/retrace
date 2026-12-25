#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
export IPHONEOS_DEPLOYMENT_TARGET="${IPHONEOS_DEPLOYMENT_TARGET:-13.0}"
export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-13.0}"

HOST_ARCH="$(uname -m)"
INSTALLED_TARGETS="$(rustup target list --installed)"

echo "Building libretrace_ffi.a for iOS device, iOS simulators, and macOS..."
cd "$ROOT_DIR"

cargo build --release -p retrace-ffi --target aarch64-apple-ios
cargo build --release -p retrace-ffi --target aarch64-apple-ios-sim
cargo build --release -p retrace-ffi --target x86_64-apple-ios

STAGE_DIR="$ROOT_DIR/target/ios-xcframework-stage"
rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR/ios-sim" "$STAGE_DIR/macos"

echo "Creating universal iOS Simulator static library (arm64 + x86_64)..."
lipo -create \
  "$ROOT_DIR/target/aarch64-apple-ios-sim/release/libretrace_ffi.a" \
  "$ROOT_DIR/target/x86_64-apple-ios/release/libretrace_ffi.a" \
  -output "$STAGE_DIR/ios-sim/libretrace_ffi.a"

if echo "$INSTALLED_TARGETS" | grep -q "^aarch64-apple-darwin$" && echo "$INSTALLED_TARGETS" | grep -q "^x86_64-apple-darwin$"; then
  echo "Building universal macOS static library (arm64 + x86_64)..."
  cargo build --release -p retrace-ffi --target aarch64-apple-darwin
  cargo build --release -p retrace-ffi --target x86_64-apple-darwin
  lipo -create \
    "$ROOT_DIR/target/aarch64-apple-darwin/release/libretrace_ffi.a" \
    "$ROOT_DIR/target/x86_64-apple-darwin/release/libretrace_ffi.a" \
    -output "$STAGE_DIR/macos/libretrace_ffi.a"
  MACOS_LIB="$STAGE_DIR/macos/libretrace_ffi.a"
else
  if [ "$HOST_ARCH" = "arm64" ]; then
    MACOS_TARGET="aarch64-apple-darwin"
  else
    MACOS_TARGET="x86_64-apple-darwin"
  fi
  echo "Building host macOS static library ($MACOS_TARGET)..."
  cargo build --release -p retrace-ffi --target "$MACOS_TARGET"
  MACOS_LIB="$ROOT_DIR/target/$MACOS_TARGET/release/libretrace_ffi.a"
fi

OUT_XCFRAMEWORK="$ROOT_DIR/ios/Frameworks/RetraceFFI.xcframework"
rm -rf "$OUT_XCFRAMEWORK"
mkdir -p "$(dirname "$OUT_XCFRAMEWORK")"

HEADERS_DIR="$ROOT_DIR/crates/retrace-ffi/include"

echo "Packaging RetraceFFI.xcframework..."
xcodebuild -create-xcframework \
  -library "$ROOT_DIR/target/aarch64-apple-ios/release/libretrace_ffi.a" \
  -headers "$HEADERS_DIR" \
  -library "$STAGE_DIR/ios-sim/libretrace_ffi.a" \
  -headers "$HEADERS_DIR" \
  -library "$MACOS_LIB" \
  -headers "$HEADERS_DIR" \
  -output "$OUT_XCFRAMEWORK"

echo "Built XCFramework:"
du -sh "$OUT_XCFRAMEWORK" "$OUT_XCFRAMEWORK"/*/libretrace_ffi.a
