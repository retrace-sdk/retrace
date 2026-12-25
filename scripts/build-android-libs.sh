#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
export PATH="$HOME/.cargo/bin:$PATH"
export ANDROID_HOME="${ANDROID_HOME:-$HOME/Library/Android/sdk}"
if [ -z "${ANDROID_NDK_HOME:-}" ]; then
  ANDROID_NDK_HOME="$(ls -d "$ANDROID_HOME/ndk/"* | sort -V | tail -n 1)"
  export ANDROID_NDK_HOME
fi

OUT_DIR="$ROOT_DIR/android/retrace/src/main/jniLibs"
mkdir -p "$OUT_DIR"

echo "Building libretrace_jni.so with NDK: $ANDROID_NDK_HOME"
cd "$ROOT_DIR"
export CXXSTDLIB=c++_static
cargo ndk \
  -P 21 \
  -t arm64-v8a \
  -t armeabi-v7a \
  -t x86_64 \
  -o "$OUT_DIR" \
  build --release -p retrace-jni

echo "Built Android shared libraries:"
ls -lh "$OUT_DIR"/*/*.so
