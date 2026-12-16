#!/usr/bin/env bash
# Build the Android APK (arm64-v8a) — the artifact the Release pipeline
# attaches as nextcloud-album-sync-<version>-android-arm64.apk.
#
#   ./scripts/build-android.sh
#
# What it does:
#   1. cargo build --release --target aarch64-linux-android --lib — the
#      lib's cdylib (libnextcloud_album_sync.so) exporting `android_main`,
#   2. link android/AndroidManifest.xml with aapt2 (SDK levels and the
#      version come from this script / Cargo.toml),
#   3. add the native lib, zipalign, sign with apksigner.
#
# Requirements:
#   - Rust with the aarch64-linux-android target (added automatically),
#   - Android SDK + NDK — run scripts/setup-android.sh once to install both
#     into the project-local, gitignored .android-sdk/ (no root needed);
#     the script also honours $ANDROID_HOME / $ANDROID_NDK_HOME and finds
#     the GitHub runner SDK at /usr/local/lib/android/sdk,
#   - a JDK (keytool/apksigner) and `zip`.
#
# Signing: unless ANDROID_KEYSTORE points at a keystore, a self-signed key
# is generated once under ~/.local/share/nextcloud-album-sync/
# android-release.keystore and reused. Its password is the well-known debug
# password — it is NOT a secret; the APK is sideloaded, not store-
# distributed. Set ANDROID_KEYSTORE (+ ANDROID_KEYSTORE_PASS) for a stable
# distribution key: APKs signed with different keys are not upgrade-
# compatible for users.
#
# Env overrides: CARGO_TARGET_DIR (build artifacts), APP_VERSION (defaults
# to the Cargo.toml version), OUT_DIR (defaults to dist/).
set -euo pipefail
cd "$(dirname "$0")/.."

TARGET=aarch64-linux-android
MIN_SDK=24
TARGET_SDK=35

# --- version (single source of truth: Cargo.toml) --------------------------
VERSION="${APP_VERSION:-$(sed -n 's/^version[[:space:]]*=[[:space:]]*"\([^"]*\)"/\1/p' Cargo.toml | head -1)}"
if [ -z "$VERSION" ]; then
    echo "error: could not read the version from Cargo.toml" >&2
    exit 1
fi
IFS=. read -r MAJ MIN MIC <<<"$VERSION"
VERSION_CODE=$((10#$MAJ * 10000 + 10#$MIN * 100 + 10#$MIC))

# --- locate the Android SDK (build-tools + platform jar) -------------------
# Precedence: $ANDROID_HOME, the project-local .android-sdk (created by
# scripts/setup-android.sh; gitignored), the GitHub runner SDK, ~/Android/Sdk.
if [ -z "${ANDROID_HOME:-}" ]; then
    for d in "$PWD/.android-sdk" /usr/local/lib/android/sdk "$HOME/Android/Sdk"; do
        if [ -d "$d/build-tools" ]; then ANDROID_HOME="$d"; break; fi
    done
fi
if [ -z "${ANDROID_HOME:-}" ] || [ ! -d "$ANDROID_HOME/build-tools" ]; then
    echo "error: Android SDK not found — set ANDROID_HOME" >&2
    exit 1
fi
BT="$(ls -1d "$ANDROID_HOME"/build-tools/* 2>/dev/null | sort -V | tail -1)"
if [ -z "$BT" ]; then
    echo "error: no build-tools under $ANDROID_HOME" >&2
    exit 1
fi
PLATFORM_JAR="$(ls -1 "$ANDROID_HOME"/platforms/*/android.jar 2>/dev/null | sort -V | tail -1)"
if [ -z "$PLATFORM_JAR" ]; then
    echo "error: no platforms/*/android.jar under $ANDROID_HOME" >&2
    exit 1
fi

# --- locate the NDK and wire up the cross toolchain -------------------------
if [ -z "${ANDROID_NDK_HOME:-}" ] && [ -d "${ANDROID_HOME}/ndk" ]; then
    ANDROID_NDK_HOME="$(ls -1d "$ANDROID_HOME"/ndk/* 2>/dev/null | sort -V | tail -1)"
fi
if [ -z "${ANDROID_NDK_HOME:-}" ] || [ ! -d "${ANDROID_NDK_HOME:-/nonexistent}" ]; then
    echo "error: Android NDK not found — set ANDROID_NDK_HOME" >&2
    exit 1
fi
NDK_BIN="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
if [ ! -d "$NDK_BIN" ]; then
    NDK_BIN="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/darwin-x86_64/bin"
fi
export PATH="$NDK_BIN:$PATH"
export ANDROID_NDK_HOME
# rustc and the C build scripts (ring/aws-lc etc.) find the target clang
# through these:
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$NDK_BIN/aarch64-linux-android${MIN_SDK}-clang"
export CC_aarch64_linux_android="$NDK_BIN/aarch64-linux-android${MIN_SDK}-clang"
export CXX_aarch64_linux_android="$NDK_BIN/aarch64-linux-android${MIN_SDK}-clang++"
export AR_aarch64_linux_android="$NDK_BIN/llvm-ar"

rustup target add "$TARGET" >/dev/null

# --- build the lib's cdylib (the .so the NativeActivity loads) ----------------
# --lib skips the (useless) Android executable of the bin target.
cargo build --release --target "$TARGET" --lib
TD="${CARGO_TARGET_DIR:-target}"
SO="$TD/$TARGET/release/libnextcloud_album_sync.so"
if [ ! -f "$SO" ]; then
    echo "error: expected cdylib not found at $SO" >&2
    exit 1
fi

# --- stage, link, package ----------------------------------------------------
STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT
mkdir -p "$STAGE/lib/arm64-v8a"
cp "$SO" "$STAGE/lib/arm64-v8a/"
cp android/AndroidManifest.xml "$STAGE/AndroidManifest.xml"

"$BT/aapt2" link -o "$STAGE/app-unsigned.apk" \
    -I "$PLATFORM_JAR" \
    --manifest "$STAGE/AndroidManifest.xml" \
    --min-sdk-version "$MIN_SDK" \
    --target-sdk-version "$TARGET_SDK" \
    --version-code "$VERSION_CODE" \
    --version-name "$VERSION"

# Native libs go in deflated; the manifest leaves extractNativeLibs at its
# default (true), so the installer extracts them.
( cd "$STAGE" && zip -q -9 -r app-unsigned.apk lib )

# --- align + sign -------------------------------------------------------------
"$BT/zipalign" -f 4 "$STAGE/app-unsigned.apk" "$STAGE/app-aligned.apk"

KS="${ANDROID_KEYSTORE:-$HOME/.local/share/nextcloud-album-sync/android-release.keystore}"
KS_PASS="${ANDROID_KEYSTORE_PASS:-android}"
if [ ! -f "$KS" ]; then
    echo "generating a self-signed signing key at $KS (not a secret; see script header)"
    mkdir -p "$(dirname "$KS")"
    keytool -genkeypair -keystore "$KS" -storepass "$KS_PASS" -keypass "$KS_PASS" \
        -alias album-sync -keyalg RSA -keysize 2048 -validity 10000 \
        -dname "CN=Nextcloud Album Sync (self-signed)" >/dev/null 2>&1
fi

OUT_DIR="${OUT_DIR:-dist}"
mkdir -p "$OUT_DIR"
OUT_APK="$OUT_DIR/nextcloud-album-sync-${VERSION}-android-arm64.apk"
rm -f "$OUT_APK"
"$BT/apksigner" sign --ks "$KS" --ks-pass "pass:$KS_PASS" \
    --key-pass "pass:$KS_PASS" --out "$OUT_APK" "$STAGE/app-aligned.apk"

"$BT/apksigner" verify "$OUT_APK"
echo "built: $OUT_APK ($(du -h "$OUT_APK" | cut -f1))"