#!/usr/bin/env bash
# Build the Windows x64 test binary from Linux.
#
#   ./scripts/build-windows.sh [release|debug]
#
# Output: target/x86_64-pc-windows-gnu/<profile>/nextcloud-album-sync.exe
set -euo pipefail
cd "$(dirname "$0")/.."

PROFILE="${1:-release}"

rustup target add x86_64-pc-windows-gnu >/dev/null

if ! command -v x86_64-w64-mingw32-gcc >/dev/null 2>&1; then
    echo "error: mingw-w64 cross toolchain not found." >&2
    echo "  Fedora:  sudo dnf install mingw64-gcc" >&2
    echo "  Debian:  sudo apt install mingw-w64" >&2
    exit 1
fi

cargo build --target x86_64-pc-windows-gnu --"$PROFILE"

EXE="target/x86_64-pc-windows-gnu/$PROFILE/nextcloud-album-sync.exe"
echo
echo "built: $EXE"
file "$EXE" 2>/dev/null || true
ls -la "$EXE"
