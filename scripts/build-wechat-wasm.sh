#!/usr/bin/env bash
# Build the DOM-free WeChat Mini Program WXWebAssembly binary (`jian_host_wechat.wasm` + `.wasm.br`),
# optimize with `wasm-opt -Oz`, compress with `brotli -q 11`, verify zero forbidden imports,
# and enforce the <= 600 KiB (614400 bytes) brotli bundle budget.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT_DIR"

OUT_DIR="${1:-$ROOT_DIR/packaging/wechat-miniprogram/wasm}"
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT_DIR/target}"
MAX_BR_BYTES=614400 # 600 KiB

mkdir -p "$OUT_DIR"

echo "[build-wechat-wasm] Building jian-host-wechat (wasm32-unknown-unknown, opt-level=z, lto=fat, panic=abort)..."
CARGO_TARGET_DIR="$TARGET_DIR" \
CARGO_PROFILE_RELEASE_OPT_LEVEL="z" \
CARGO_PROFILE_RELEASE_LTO="fat" \
CARGO_PROFILE_RELEASE_CODEGEN_UNITS="1" \
CARGO_PROFILE_RELEASE_PANIC="abort" \
CARGO_PROFILE_RELEASE_STRIP="symbols" \
cargo build --locked --release --target wasm32-unknown-unknown -p jian-host-wechat

RAW_WASM="$TARGET_DIR/wasm32-unknown-unknown/release/jian_host_wechat.wasm"
OUT_WASM="$OUT_DIR/jian_host_wechat.wasm"
OUT_BR="$OUT_DIR/jian_host_wechat.wasm.br"

if [ ! -f "$RAW_WASM" ]; then
  echo "FAIL: missing built wasm at $RAW_WASM" >&2
  exit 1
fi

cp "$RAW_WASM" "$OUT_WASM"
RAW_BYTES=$(wc -c < "$OUT_WASM" | tr -d ' ')
echo "[build-wechat-wasm] Raw .wasm: $RAW_BYTES bytes"

if command -v wasm-opt >/dev/null 2>&1; then
  wasm-opt -Oz \
    --strip-debug \
    --strip-producers \
    --enable-bulk-memory \
    --enable-nontrapping-float-to-int \
    "$OUT_WASM" -o "$OUT_WASM.opt"
  mv "$OUT_WASM.opt" "$OUT_WASM"
  OPT_BYTES=$(wc -c < "$OUT_WASM" | tr -d ' ')
  echo "[build-wechat-wasm] wasm-opt -Oz .wasm: $OPT_BYTES bytes"
else
  echo "[build-wechat-wasm] wasm-opt not found; skipping post-link size pass"
fi

# Inspect the binary WASM import section with Python (no external wasm tools needed) to verify
# zero wasm-bindgen (`__wbindgen_*`), WebGL/WebGPU, or browser DOM imports.
python3 - "$OUT_WASM" <<'PY'
import sys

data = open(sys.argv[1], "rb").read()
assert data[:4] == b"\x00asm", "not a wasm binary"

def read_uleb(buf, pos):
    val, shift = 0, 0
    while True:
        b = buf[pos]
        pos += 1
        val |= (b & 0x7f) << shift
        if not (b & 0x80):
            return val, pos
        shift += 7

pos = 8
imports = []
while pos < len(data):
    sec_id = data[pos]
    pos += 1
    sec_len, pos = read_uleb(data, pos)
    sec_end = pos + sec_len
    if sec_id == 2:  # Import section
        count, p = read_uleb(data, pos)
        for _ in range(count):
            mlen, p = read_uleb(data, p)
            mod = data[p:p + mlen].decode("utf-8", "replace")
            p += mlen
            nlen, p = read_uleb(data, p)
            name = data[p:p + nlen].decode("utf-8", "replace")
            p += nlen
            kind = data[p]
            p += 1
            if kind == 0:
                _, p = read_uleb(data, p)
            elif kind == 1:
                p += 1
                flags, p = read_uleb(data, p)
                _, p = read_uleb(data, p)
                if flags & 1:
                    _, p = read_uleb(data, p)
            elif kind == 2:
                flags, p = read_uleb(data, p)
                _, p = read_uleb(data, p)
                if flags & 1:
                    _, p = read_uleb(data, p)
            elif kind == 3:
                p += 2
            imports.append((mod, name))
        break
    pos = sec_end

print(f"[build-wechat-wasm] WASM imports ({len(imports)}): {imports}")
bad = [imp for imp in imports if imp != ("env", "jian_wx_measure_text")]
if bad:
    raise SystemExit(f"FAIL: unexpected WASM imports in WeChat bundle: {bad}")
PY

if command -v brotli >/dev/null 2>&1; then
  brotli -f -q 11 "$OUT_WASM" -o "$OUT_BR"
  BR_BYTES=$(wc -c < "$OUT_BR" | tr -d ' ')
  echo "[build-wechat-wasm] Brotli .wasm.br: $BR_BYTES bytes (budget: $MAX_BR_BYTES bytes)"
  if [ "$BR_BYTES" -gt "$MAX_BR_BYTES" ]; then
    echo "FAIL: jian_host_wechat.wasm.br ($BR_BYTES B) exceeds $MAX_BR_BYTES B (600 KiB) budget" >&2
    exit 1
  fi
else
  echo "[build-wechat-wasm] brotli not found; skipping .wasm.br compression check"
fi

echo "[build-wechat-wasm] PASS -> $OUT_DIR"
