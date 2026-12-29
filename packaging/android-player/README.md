# JianPlayer (Android)

A thin Android host for the jian engine, consuming `crates/jian-jni`'s
`dev.jian.player.JianNative` C-ABI surface. The engine renders through EGL/GLES
onto a `SurfaceView`; the shell owns lifecycle, insets, touch, IME, and
capabilities.

## Build + install

Requires the Android SDK + NDK and `cargo-ndk`. Set `ANDROID_HOME` (or
`ANDROID_SDK_ROOT`) and either set `ANDROID_NDK_HOME` explicitly or let the
build scripts pick the latest installed NDK under `$ANDROID_HOME/ndk`. Uses the
Gradle wrapper (Gradle 8.14.3); point `JAVA_HOME` at a JDK 17+ installation
(for example Android Studio's bundled JBR). The default `jian-jni` features
already include `wgpu-backend` and `textlayout`.

```bash
# ACCEPTANCE / debug (keeps the debug-hooks fault seams alive) — build the
# cdylib into jniLibs, then install immediately. debug-hooks is for test
# builds only and must never be enabled for a release artifact:
cargo ndk -t arm64-v8a -t x86_64 -o packaging/android-player/app/src/main/jniLibs \
  build --locked -p jian-jni --features wgpu-backend,textlayout,debug-hooks
(cd packaging/android-player && ./gradlew installDebug)

# SHIPPING (mutually exclusive — rebuilds and overwrites jniLibs; run this
# after acceptance so the shipping jniLibs contain no debug-hooks build):
cargo ndk -t arm64-v8a -t x86_64 -o packaging/android-player/app/src/main/jniLibs \
  build --locked -p jian-jni --features wgpu-backend,textlayout --release
(cd packaging/android-player && ./gradlew assembleRelease)
```

The debug acceptance build and the release shipping build write the same
`jniLibs` directory. Never run `assembleRelease` after only the debug
`cargo ndk` invocation; the release command above omits `debug-hooks` and
must be the last `cargo ndk` run before packaging a shipping APK.

## Run

```bash
adb shell am start -n dev.jian.player/.MainActivity              # default doc (m1_acceptance)
adb shell am start -n dev.jian.player/.MainActivity --es doc m4_media
adb shell am start -n dev.jian.player/.MainActivity --ez noAssetBase true   # absent asset base
adb logcat -s JianPlayer:V JianJni:V AndroidRuntime:E libEGL:W
```

## Status

- **Phase A (rendering pipeline): implemented** — `JianNative` contract,
  `JianSurfaceView` (create/attach/resume/suspend/resize, Choreographer frame
  pump, touch), `JianCallbacksImpl` (frame pump), `MainActivity` (edge-to-edge,
  real inset path, asset extraction, `nativeDestroy` on destroy), font
  registration.
- **Phase B: implemented** — `JianInputConnection` (UTF-16 IME/composition
  bridge), `JianCapabilities` (HTTP/image fetch, confirm, open URL; clipboard
  requests return an explicit unsupported error), `JianDebugReceiver`
  (debug-build fault/edge broadcasts plus deterministic IME test harnesses),
  the `m4_media` / `corrupt.op` / remote fixtures, and the launcher icon.
- **Remaining limits:** clipboard is not provided by the Android shell; Web
  Socket, notifications/share/vibration and other optional platform services are
  not part of this phase. `debug-hooks` stays compile-gated for debug
  acceptance builds and must not be present in shipping artifacts.

Device/emulator acceptance (`scripts/m4-acceptance.sh`) requires `adb`, an NDK,
`cargo-ndk`, and a booted device; it was not executed in the macOS
documentation pass.
