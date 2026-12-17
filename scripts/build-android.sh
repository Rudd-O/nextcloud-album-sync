#!/usr/bin/env bash
# Build the Android APK — the artifact the Release pipeline attaches as
# nextcloud-album-sync-<version>-android.apk.
#
#   ./scripts/build-android.sh
#
# The app is pure Kotlin + Jetpack Compose (the Gradle/AGP project under
# android/); the only native code is AndroidX's small graphics-path lib,
# shipped for every ABI — the APK is universal and runs on any device
# architecture (arm64, x86_64 — also emulators and Waydroid).
#
# Requirements:
#   - a JDK 17+ (JAVA_HOME or java on PATH),
#   - Android SDK — run scripts/setup-android.sh once to install it into
#     the project-local, gitignored .android-sdk/ (no root needed); this
#     script also honours $ANDROID_HOME and finds the GitHub runner SDK at
#     /usr/local/lib/android/sdk,
#   - the Gradle wrapper (android/gradlew; downloads Gradle on first run).
#
# Signing: unless ANDROID_KEYSTORE points at a keystore, a self-signed key
# is generated once under ~/.local/share/nextcloud-album-sync/
# android-release.keystore and reused. Its password is the well-known debug
# password — it is NOT a secret; the APK is sideloaded, not store-
# distributed. Set ANDROID_KEYSTORE (+ ANDROID_KEYSTORE_PASS) for a stable
# distribution key: APKs signed with different keys are not upgrade-
# compatible for users.
#
# Env overrides: APP_VERSION (defaults to the Cargo.toml version),
# OUT_DIR (defaults to dist/), ANDROID_UNSIGNED=1 (align only, no signing —
# for pipelines that sign elsewhere with the key).
set -euo pipefail
cd "$(dirname "$0")/.."

# --- version (single source of truth: Cargo.toml) --------------------------
VERSION="${APP_VERSION:-$(sed -n 's/^version[[:space:]]*=[[:space:]]*"\([^"]*\)"/\1/p' Cargo.toml | head -1)}"
if [ -z "$VERSION" ]; then
    echo "error: could not read the version from Cargo.toml" >&2
    exit 1
fi
IFS=. read -r MAJ MIN MIC <<<"$VERSION"
VERSION_CODE=$((10#$MAJ * 10000 + 10#$MIN * 100 + 10#$MIC))

# --- JDK ----------------------------------------------------------------------
if [ -n "${JAVA_HOME:-}" ] && [ -x "${JAVA_HOME}/bin/java" ]; then
    JAVA="${JAVA_HOME}/bin/java"
elif command -v java >/dev/null 2>&1; then
    JAVA="$(command -v java)"
else
    echo "error: a JDK (java) is required — set JAVA_HOME" >&2
    exit 1
fi
# Gradle finds its JDK through JAVA_HOME; derive it when only java is on PATH.
if [ -z "${JAVA_HOME:-}" ]; then
    export JAVA_HOME="$(dirname "$(dirname "$(readlink -f "$JAVA")")")"
fi

# --- Android SDK (build-tools for zipalign/apksigner) -------------------------
if [ -z "${ANDROID_HOME:-}" ]; then
    for d in "$PWD/.android-sdk" /usr/local/lib/android/sdk "$HOME/Android/Sdk"; do
        if [ -d "$d/build-tools" ]; then ANDROID_HOME="$d"; break; fi
    done
fi
export ANDROID_HOME="${ANDROID_HOME:-$PWD/.android-sdk}"
if [ ! -d "$ANDROID_HOME/build-tools" ]; then
    echo "error: Android SDK not found — run scripts/setup-android.sh or set ANDROID_HOME" >&2
    exit 1
fi
BT="$(ls -1d "$ANDROID_HOME"/build-tools/* 2>/dev/null | sort -V | tail -1)"
if [ -z "$BT" ]; then
    echo "error: no build-tools under $ANDROID_HOME" >&2
    exit 1
fi

# --- build (Gradle) ------------------------------------------------------------
(
    cd android
    ./gradlew assembleRelease --console=plain \
        -PappVersion="$VERSION" -PappVersionCode="$VERSION_CODE"
)
UNSIGNED="android/app/build/outputs/apk/release/app-release-unsigned.apk"
if [ ! -f "$UNSIGNED" ]; then
    echo "error: expected unsigned APK not found at $UNSIGNED" >&2
    exit 1
fi

# --- align + sign ---------------------------------------------------------------
ALIGNED="$(mktemp)"
trap 'rm -f "$ALIGNED"' EXIT
"$BT/zipalign" -f 4 "$UNSIGNED" "$ALIGNED"

# ANDROID_UNSIGNED=1 stops after alignment and writes the aligned-but-unsigned
# APK to OUT_DIR: the Jenkins release pipeline builds there and signs on the
# node holding the keystore credentials (master), so the agent never sees the
# key.  Default (unset or 0) signs with ANDROID_KEYSTORE as before.
if [ "${ANDROID_UNSIGNED:-0}" = 1 ]; then
    OUT_DIR="${OUT_DIR:-dist}"
    mkdir -p "$OUT_DIR"
    UNSIGNED_OUT="$OUT_DIR/nextcloud-album-sync-${VERSION}-android-unsigned.apk"
    rm -f "$UNSIGNED_OUT"
    cp "$ALIGNED" "$UNSIGNED_OUT"
    echo "built unsigned: $UNSIGNED_OUT (signing deferred, ANDROID_UNSIGNED=1)"
    exit 0
fi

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
OUT_APK="$OUT_DIR/nextcloud-album-sync-${VERSION}-android.apk"
rm -f "$OUT_APK"
"$BT/apksigner" sign --ks "$KS" --ks-pass "pass:$KS_PASS" \
    --key-pass "pass:$KS_PASS" --out "$OUT_APK" "$ALIGNED"

"$BT/apksigner" verify "$OUT_APK"
echo "built: $OUT_APK ($(du -h "$OUT_APK" | cut -f1))"