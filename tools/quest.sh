#!/usr/bin/env bash
# Build (and optionally install) a Quest standalone APK.
#   ./forge quest <game> [--install]
#
# One-time setup:
#   1. Android SDK + NDK (Android Studio > SDK Manager: Platform 32, NDK, Build-Tools, Platform-Tools)
#        export ANDROID_HOME=$HOME/Library/Android/sdk
#        export ANDROID_NDK_ROOT=$ANDROID_HOME/ndk/<version>
#   2. rustup target add aarch64-linux-android
#   3. cargo install cargo-apk
#   4. The Khronos OpenXR loader for Android (Meta supports >= 1.0.34):
#        download openxr_loader_for_android-<ver>.aar from
#        https://github.com/KhronosGroup/OpenXR-SDK-Source/releases
#        unzip it and copy prefab/modules/openxr_loader/libs/android.arm64-v8a/libopenxr_loader.so
#        to tools/android-libs/arm64-v8a/
#   5. Enable developer mode on the headset and connect over USB (adb devices).
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
game="$1"; shift || true
install=false; for a in "$@"; do [[ "$a" == "--install" ]] && install=true; done

[[ -n "${ANDROID_HOME:-}" ]] || { echo "Set ANDROID_HOME (see tools/quest.sh header)"; exit 1; }
[[ -n "${ANDROID_NDK_ROOT:-}" ]] || { echo "Set ANDROID_NDK_ROOT (see tools/quest.sh header)"; exit 1; }
command -v cargo-apk >/dev/null || { echo "cargo install cargo-apk"; exit 1; }
[[ -f "$ROOT/tools/android-libs/arm64-v8a/libopenxr_loader.so" ]] || {
  echo "Missing tools/android-libs/arm64-v8a/libopenxr_loader.so (see tools/quest.sh header)"; exit 1; }

cd "$ROOT/games/$game"
if $install; then
  cargo apk run --example quest --release
else
  cargo apk build --example quest --release
  echo "APK: $(find "$ROOT/target" -name '*.apk' -newer "$ROOT/Cargo.toml" | head -1)"
fi
