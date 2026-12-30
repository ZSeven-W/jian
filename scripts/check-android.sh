#!/usr/bin/env bash
# Android cross-compilation gate for the pure-Rust wgpu + jian-text engine.
set -euo pipefail
cd "$(dirname "$0")/.."

if ! command -v cargo-ndk >/dev/null 2>&1; then
  echo "check-android: cargo-ndk is required (cargo install cargo-ndk)" >&2
  exit 1
fi

sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-$HOME/Library/Android/sdk}}"
if [ -z "${ANDROID_NDK_HOME:-}" ] && [ -d "$sdk/ndk" ]; then
  latest_ndk="$(ls -1 "$sdk/ndk" 2>/dev/null | sort -t. -k1,1n -k2,2n -k3,3n -k4,4n | tail -n 1)"
  if [ -n "$latest_ndk" ] && [ -d "$sdk/ndk/$latest_ndk" ]; then
    ANDROID_NDK_HOME="$sdk/ndk/$latest_ndk"
  fi
fi
if [ -z "${ANDROID_NDK_HOME:-}" ] || [ ! -d "$ANDROID_NDK_HOME" ]; then
  echo "check-android: set ANDROID_NDK_HOME or install an NDK under $sdk/ndk" >&2
  exit 1
fi
export ANDROID_NDK_HOME

cargo ndk -t arm64-v8a -t x86_64 check --locked -p jian-gpu -p jian-render -p jian-text -p jian-engine-ffi -p jian-jni
cargo ndk -t arm64-v8a -t x86_64 build --locked -p jian-engine-ffi --features wgpu-backend,textlayout
for abi in aarch64-linux-android x86_64-linux-android; do
  SO="target/$abi/debug/libjian_engine_ffi.so"
  if [ ! -f "$SO" ]; then
    echo "check-android: FAIL — missing $SO" >&2
    exit 1
  fi
done
echo "check-android: OK"
