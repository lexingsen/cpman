#!/usr/bin/env bash
# Builds a macOS .app bundle or a Linux tarball.
#
#   ./scripts/package.sh                 # native target
#   VERSION=0.1.0 ./scripts/package.sh   # explicit version
#   SKIP_BUILD=1 ./scripts/package.sh    # reuse target/<...>/release/cpman
#
# Artifacts and SHA-256 files are written to dist/.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if [[ -z "${VERSION:-}" ]]; then
    VERSION="$(awk '
        /^\[workspace\.package\]/ { section = 1; next }
        section && /^\[/ { exit }
        section && $1 == "version" { gsub(/"/, "", $3); print $3; exit }
    ' Cargo.toml)"
fi
[[ -n "$VERSION" ]] || { echo "could not read the workspace version" >&2; exit 1; }

BUILD_ARGS=(build --release --locked -p cpman)
TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
BIN="$TARGET_DIR/release/cpman"
if [[ -n "${TARGET:-}" ]]; then
    BUILD_ARGS+=(--target "$TARGET")
    BIN="$TARGET_DIR/$TARGET/release/cpman"
fi

if [[ "${SKIP_BUILD:-0}" != "1" ]]; then
    cargo "${BUILD_ARGS[@]}"
fi
[[ -x "$BIN" ]] || { echo "missing binary: $BIN" >&2; exit 1; }

OS="$(uname -s)"
MACHINE="$(uname -m)"
case "$OS" in
    Darwin)
        case "$MACHINE" in
            arm64) PLATFORM="macos-arm64" ;;
            *)     PLATFORM="macos-x86_64" ;;
        esac
        ;;
    Linux)
        case "$MACHINE" in
            aarch64 | arm64) PLATFORM="linux-aarch64" ;;
            *)               PLATFORM="linux-x86_64" ;;
        esac
        ;;
    *)
        echo "unsupported platform: $OS" >&2
        exit 1
        ;;
esac

NAME="cpman-$VERSION-$PLATFORM"
DIST="$ROOT/dist"
STAGE="$DIST/$NAME"
rm -rf "$STAGE"
mkdir -p "$STAGE" "$DIST"

cp README.md LICENSE "$STAGE/"
cp skills/cpman/SKILL.md "$STAGE/SKILL.md"
chmod 644 "$STAGE/README.md" "$STAGE/LICENSE" "$STAGE/SKILL.md"

case "$OS" in
    Darwin)
        APP="$STAGE/CPMan.app"
        mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
        cp "$BIN" "$APP/Contents/MacOS/cpman"
        chmod 755 "$APP/Contents/MacOS/cpman"
        sed "s/__VERSION__/$VERSION/g" packaging/macos/Info.plist >"$APP/Contents/Info.plist"
        cp assets/icons/cpman.icns "$APP/Contents/Resources/AppIcon.icns"
        chmod 644 "$APP/Contents/Info.plist" "$APP/Contents/Resources/AppIcon.icns"
        ARCHIVE="$DIST/$NAME.zip"
        rm -f "$ARCHIVE"
        ditto -c -k --sequesterRsrc --keepParent "$STAGE" "$ARCHIVE"
        ;;
    Linux)
        mkdir -p "$STAGE/icons"
        cp "$BIN" "$STAGE/cpman"
        chmod 755 "$STAGE/cpman"
        cp packaging/linux/cpman.desktop "$STAGE/cpman.desktop"
        cp packaging/linux/install.sh "$STAGE/install.sh"
        chmod 755 "$STAGE/install.sh"
        chmod 644 "$STAGE/cpman.desktop"
        cp -R assets/icons/hicolor "$STAGE/icons/hicolor"
        find "$STAGE/icons" -type d -exec chmod 755 {} +
        find "$STAGE/icons" -type f -exec chmod 644 {} +
        ARCHIVE="$DIST/$NAME.tar.gz"
        rm -f "$ARCHIVE"
        tar -czf "$ARCHIVE" -C "$DIST" "$NAME"
        ;;
esac

BASE="$(basename "$ARCHIVE")"
if command -v sha256sum >/dev/null 2>&1; then
    (cd "$DIST" && sha256sum "$BASE" >"$BASE.sha256")
else
    (cd "$DIST" && shasum -a 256 "$BASE" >"$BASE.sha256")
fi

echo "built $ARCHIVE"
echo "wrote $ARCHIVE.sha256"
