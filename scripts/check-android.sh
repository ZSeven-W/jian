#!/usr/bin/env bash
# Android cross-compilation gate for the pure-Rust wgpu + jian-text engine.
set -euo pipefail
cd "$(dirname "$0")/.."
export ANDROID_NDK_HOME="${ANDROID_NDK_HOME:-$HOME/Library/Android/sdk/ndk/28.2.13676358}"
cargo ndk -t arm64-v8a check --locked -p jian-gpu -p jian-render -p jian-text -p jian-engine-ffi -p jian-jni
cargo ndk -t x86_64    check --locked -p jian-gpu -p jian-render -p jian-text -p jian-engine-ffi -p jian-jni
cargo ndk -t arm64-v8a build --locked -p jian-engine-ffi
SO="target/aarch64-linux-android/debug/libjian_engine_ffi.so"
if [ ! -f "$SO" ]; then
  echo "check-android: FAIL — missing $SO" >&2
  exit 1
fi
echo "check-android: OK"
