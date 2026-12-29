#!/usr/bin/env bash
# Mobile build documentation, feature and shell-syntax gate.
set -euo pipefail
cd "$(dirname "$0")/.."

python3 - <<'PY'
import json, pathlib, re, subprocess, sys

root = pathlib.Path.cwd()
meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"],
    text=True,
))
packages = {p["name"]: p for p in meta["packages"]}
expected = {
    "jian-engine-ffi": {"wgpu-backend", "textlayout", "debug-hooks"},
    "jian-jni": {"wgpu-backend", "textlayout", "debug-hooks"},
}
for name, required in expected.items():
    if name not in packages:
        sys.exit(f"missing package {name} in workspace metadata")
    features = set(packages[name].get("features", {}))
    missing = required - features
    if missing:
        sys.exit(f"{name} missing documented features: {sorted(missing)}")
    for forbidden in ("metal", "gl"):
        if forbidden in features:
            sys.exit(f"{name} must not define a placeholder '{forbidden}' feature")

files = [
    root / "packaging/ios-player/README.md",
    root / "packaging/android-player/README.md",
    root / "packaging/ios-spike/README.md",
    root / "packaging/ios-player/project.yml",
    root / "scripts/check-android.sh",
    root / "scripts/m4-acceptance.sh",
]
errors = []
for path in files:
    text = path.read_text(encoding="utf-8")
    rel = path.relative_to(root)
    if re.search(r"/Users/[^/\s]+", text):
        errors.append(f"{rel}: personal absolute path")
    if "kayshen" in text:
        errors.append(f"{rel}: personal path fragment")
    if re.search(r"--features\s+[^\n]*\b(?:metal|gl)\b(?:[,\s]|$)", text):
        errors.append(f"{rel}: non-existent mobile feature")
    if re.search(r"-sdk\s+iphone(?:simulator|os)[0-9]", text):
        errors.append(f"{rel}: pinned iOS SDK version")
    if re.search(r"ndk/[0-9]+\.[0-9]", text):
        errors.append(f"{rel}: pinned Android NDK path")
    if "26.4" in text:
        errors.append(f"{rel}: stale Xcode/SDK version binding")

android = (root / "packaging/android-player/README.md").read_text(encoding="utf-8")
if "debug-hooks" not in android:
    errors.append("android README must document debug-hooks dev/release difference")
if not re.search(r"build[^\n]*-p jian-jni[^\n]*--release", android):
    errors.append("android README must include a release build without debug-hooks")
for line in android.splitlines():
    if "-p jian-jni" in line and "--release" in line and "debug-hooks" in line:
        errors.append("android release build must not enable debug-hooks")

if errors:
    print("\n".join(errors), file=sys.stderr)
    sys.exit(1)
print(f"mobile metadata/docs check OK ({len(packages)} packages)")
PY

for script in scripts/check-android.sh scripts/m4-acceptance.sh \
  scripts/check-mobile-metadata.sh packaging/ios-player/Tests/validate_sources.sh; do
  bash -n "$script"
done
echo "mobile shell syntax check OK"

# Regression: missing Android SDK variables must produce the
# actionable diagnostic instead of aborting with an unbound variable, and NDK
# discovery must choose the newest installed version.
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/bin" "$tmp/home"
printf '#!/bin/sh\nexit 0\n' > "$tmp/bin/cargo-ndk"
chmod +x "$tmp/bin/cargo-ndk"
if env -u ANDROID_HOME -u ANDROID_SDK_ROOT -u ANDROID_NDK_HOME \
  HOME="$tmp/home" PATH="$tmp/bin:$PATH" \
  bash scripts/check-android.sh >"$tmp/missing-sdk.log" 2>&1; then
  echo "check-android unexpectedly succeeded without an NDK" >&2
  exit 1
fi
if grep -q "unbound variable" "$tmp/missing-sdk.log" ||
  ! grep -q "install an NDK under" "$tmp/missing-sdk.log"; then
  echo "check-android missing-SDK diagnostic regressed:" >&2
  cat "$tmp/missing-sdk.log" >&2
  exit 1
fi
mkdir -p "$tmp/sdk/ndk/9.1.0" "$tmp/sdk/ndk/10.0.0"
printf '#!/bin/sh\necho "selected NDK=$ANDROID_NDK_HOME"\nexit 1\n' > "$tmp/bin/cargo"
chmod +x "$tmp/bin/cargo"
selected="$(
  env -u ANDROID_NDK_HOME -u ANDROID_SDK_ROOT HOME="$tmp/home" \
    ANDROID_HOME="$tmp/sdk" PATH="$tmp/bin:$PATH" \
    bash scripts/check-android.sh 2>&1 || true
)"
if ! printf '%s\n' "$selected" | grep -qF "selected NDK=$tmp/sdk/ndk/10.0.0"; then
  echo "check-android did not select the newest NDK by version:" >&2
  printf '%s\n' "$selected" >&2
  exit 1
fi
echo "android NDK resolution regression check OK"
