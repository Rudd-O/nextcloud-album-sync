#!/usr/bin/env bash
# Install the Android SDK + NDK into the project-local, gitignored
# .android-sdk/ directory — no root required. This is the toolchain
# scripts/build-android.sh uses.
#
#   ./scripts/setup-android.sh
#
# Downloads from Google's official servers (~3 GB total, ~4 GB on disk):
#   - cmdline-tools (sdkmanager)
#   - build-tools 35.0.0 + platform android-35 (aapt2, zipalign, apksigner,
#     android.jar)
#   - NDK r27c (the clang/lld cross toolchain for aarch64-linux-android)
#
# Requirements: curl, unzip, a JDK (java/keytool), ~4 GB free disk.
# Re-running is safe: already-installed components are skipped.
set -euo pipefail
cd "$(dirname "$0")/.."

SDK="$PWD/.android-sdk"
NDK_REV=27.2.12479018          # directory name sdkmanager/build scripts expect
BUILD_TOOLS="35.0.0"
PLATFORM="android-35"
CMDLINE_TOOLS_URL="https://dl.google.com/android/repository/commandlinetools-linux-11076708_latest.zip"
NDK_URL="https://dl.google.com/android/repository/android-ndk-r27c-linux.zip"

for tool in curl unzip java; do
    command -v "$tool" >/dev/null 2>&1 || { echo "error: $tool is required" >&2; exit 1; }
done

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
mkdir -p "$SDK"

# --- cmdline-tools (sdkmanager) ----------------------------------------------
if [ ! -x "$SDK/cmdline-tools/latest/bin/sdkmanager" ]; then
    echo "==> downloading cmdline-tools"
    curl -fsSL "$CMDLINE_TOOLS_URL" -o "$TMP/cmdline-tools.zip"
    # The zip unpacks to a top-level cmdline-tools/ dir; sdkmanager must
    # live under cmdline-tools/latest/.
    unzip -q "$TMP/cmdline-tools.zip" -d "$TMP"
    rm -rf "$SDK/cmdline-tools" "$SDK/cmdline-tools-tmp"
    mkdir -p "$SDK"
    mv "$TMP/cmdline-tools" "$SDK/cmdline-tools"
    mkdir -p "$SDK/cmdline-tools/latest"
    # Move the unpacked contents (bin/, lib/, ...) under latest/.
    ( cd "$SDK/cmdline-tools" && for f in *; do
        [ "$f" = "latest" ] || mv "$f" latest/
    done )
fi
SDKM="$SDK/cmdline-tools/latest/bin/sdkmanager"

# --- licenses ------------------------------------------------------------------
# Written directly: piping `yes` into `sdkmanager --licenses` is finicky in
# scripts; these are the hashes sdkmanager checks for.
mkdir -p "$SDK/licenses"
printf '\n24333f8a63b6825ea9c5514f83c2829b004d1fee\nd56f5187479451eabf01fb78af6dfcb131a6481e\n' \
    > "$SDK/licenses/android-sdk-license"
printf '\n84831b9409646a918e30573bab4c9c91346d8abd\n' \
    > "$SDK/licenses/android-sdk-preview-license"

# --- build-tools + platform ----------------------------------------------------
if [ ! -d "$SDK/build-tools/$BUILD_TOOLS" ] || [ ! -f "$SDK/platforms/$PLATFORM/android.jar" ]; then
    echo "==> installing build-tools $BUILD_TOOLS + platform $PLATFORM (~700 MB)"
    "$SDKM" --sdk_root="$SDK" "build-tools;$BUILD_TOOLS" "platforms;$PLATFORM" >/dev/null
fi

# --- NDK ------------------------------------------------------------------------
if [ ! -d "$SDK/ndk/$NDK_REV" ]; then
    echo "==> downloading the NDK r27c (~650 MB)"
    curl -fsSL "$NDK_URL" -o "$TMP/ndk.zip"
    unzip -q "$TMP/ndk.zip" -d "$TMP"
    mkdir -p "$SDK/ndk"
    mv "$TMP/android-ndk-r27c" "$SDK/ndk/$NDK_REV"
fi

echo "done — Android SDK + NDK installed under $SDK (gitignored)."
echo "build the APK with: ./scripts/build-android.sh"