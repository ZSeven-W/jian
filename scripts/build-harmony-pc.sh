#!/usr/bin/env bash
# Build the HarmonyOS PC host from the locked Rust workspace and the DevEco NDK.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
PROJECT="$ROOT/packaging/harmony-pc"
cd "$ROOT"
export DEVECO_HOME="${DEVECO_HOME:-/Applications/DevEco-Studio.app/Contents}"
export DEVECO_SDK_HOME="${DEVECO_SDK_HOME:-$DEVECO_HOME/sdk}"
export OHOS_NDK_HOME="${OHOS_NDK_HOME:-$DEVECO_SDK_HOME/default/openharmony/native}"
if [[ -d "$DEVECO_HOME/jbr/Contents/Home" ]]; then
  export JAVA_HOME="$DEVECO_HOME/jbr/Contents/Home"
elif [[ -d "$DEVECO_HOME/jbr" ]]; then
  export JAVA_HOME="$DEVECO_HOME/jbr"
fi
export PATH="$DEVECO_HOME/tools/node/bin:$DEVECO_HOME/tools/ohpm/bin:$DEVECO_HOME/tools/hvigor/bin:$OHOS_NDK_HOME/llvm/bin:${JAVA_HOME:-/usr}/bin:$PATH"
target=aarch64-unknown-linux-ohos
build_dir="${CARGO_TARGET_DIR:-$ROOT/target}"
clang="$OHOS_NDK_HOME/llvm/bin/$target-clang"
if [[ ! -x "$clang" ]]; then echo 'Set OHOS_NDK_HOME to the native SDK directory.' >&2; exit 2; fi
if ! rustup target list --installed | grep -Fxq "$target"; then
  echo "Install the target with rustup target add $target" >&2
  exit 2
fi
export CC_aarch64_unknown_linux_ohos="$clang"
export CXX_aarch64_unknown_linux_ohos="$clang++"
export AR_aarch64_unknown_linux_ohos="$OHOS_NDK_HOME/llvm/bin/llvm-ar"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_OHOS_LINKER="$clang"
export CARGO_TARGET_AARCH64_UNKNOWN_LINUX_OHOS_RUSTFLAGS="-Dwarnings -Clink-arg=-Wl,-z,max-page-size=16384 -Clink-arg=-Wl,-soname,libjian_host_ohos.so"
cargo rustc --locked --release --lib --target "$target" -p jian-host-ohos --features pc-shell --crate-type cdylib
dest="$PROJECT/entry/libs/arm64-v8a"
mkdir -p "$dest" "$PROJECT/AppScope/resources/base/media"
cp "$build_dir/$target/release/libjian_host_ohos.so" "$dest/"
cp assets/logo.png "$PROJECT/AppScope/resources/base/media/jian.png"
"$clang" -std=c11 -O2 -fPIC -shared -Wall -Wextra -Werror -D__OHOS_API__=18 \
    "$PROJECT/entry/src/main/cpp/jian_pc.c" -L"$dest" -ljian_host_ohos -lace_napi.z -lace_ndk.z -lnative_drawing \
    -Wl,-z,max-page-size=16384,-z,relro,-z,now,--no-undefined,-soname,libjian_pc.so \
    -o "$dest/libjian_pc.so"
if [[ "${1:-}" == --native-only ]]; then exit 0; fi
cd "$PROJECT"
ohpm install
hvigorw --mode module -p product=default -p module=entry@default -p buildMode=release assembleHap --no-daemon
python3 "$ROOT/scripts/verify-harmony-pc.py" entry/build/default/outputs/default/entry-default-unsigned.hap
