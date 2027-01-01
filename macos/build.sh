#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MACOS_DIR="$ROOT_DIR/macos"
VERSION="0.1.1"
APP_NAME="Weather Scene"
EXEC_NAME="WeatherScene"
APP_BUNDLE="$MACOS_DIR/build/${APP_NAME}.app"
DMG_PATH="$MACOS_DIR/build/Weather-Scene-${VERSION}-macOS.dmg"

UNIVERSAL=false
MAKE_DMG=false

for arg in "$@"; do
    case "$arg" in
        --universal) UNIVERSAL=true ;;
        --dmg) MAKE_DMG=true ;;
        *) echo "Unknown option: $arg" >&2; exit 1 ;;
    esac
done

mkdir -p "$MACOS_DIR/Libs" "$MACOS_DIR/build"
cp "$ROOT_DIR/crates/frostveil-ffi/include/frostveil.h" "$MACOS_DIR/Sources/CFrostveil/include/frostveil.h"

if [ "$UNIVERSAL" = true ]; then
    echo "==> Building Universal Rust staticlib (arm64 + x86_64)..."
    (cd "$ROOT_DIR" && cargo build --release -p frostveil-ffi --target aarch64-apple-darwin)
    (cd "$ROOT_DIR" && cargo build --release -p frostveil-ffi --target x86_64-apple-darwin)
    lipo -create \
        "$ROOT_DIR/target/aarch64-apple-darwin/release/libfrostveil_ffi.a" \
        "$ROOT_DIR/target/x86_64-apple-darwin/release/libfrostveil_ffi.a" \
        -output "$MACOS_DIR/Libs/libfrostveil_ffi.a"

    echo "==> Building Universal Swift + Metal ${APP_NAME} executable..."
    (cd "$MACOS_DIR" && swift build -c release --arch arm64 --arch x86_64)
    BIN_PATH="$(cd "$MACOS_DIR" && swift build -c release --arch arm64 --arch x86_64 --show-bin-path)/${EXEC_NAME}"
else
    echo "==> Building native Rust staticlib..."
    (cd "$ROOT_DIR" && cargo build --release -p frostveil-ffi)
    cp "$ROOT_DIR/target/release/libfrostveil_ffi.a" "$MACOS_DIR/Libs/libfrostveil_ffi.a"

    echo "==> Building native Swift + Metal ${APP_NAME} executable..."
    (cd "$MACOS_DIR" && swift build -c release)
    BIN_PATH="$(cd "$MACOS_DIR" && swift build -c release --show-bin-path)/${EXEC_NAME}"
fi

echo "==> Assembling $APP_BUNDLE..."
rm -rf "$APP_BUNDLE"
mkdir -p "$APP_BUNDLE/Contents/MacOS" "$APP_BUNDLE/Contents/Resources"
cp "$BIN_PATH" "$APP_BUNDLE/Contents/MacOS/${EXEC_NAME}"
cp "$MACOS_DIR/Resources/Info.plist" "$APP_BUNDLE/Contents/Info.plist"
cp "$MACOS_DIR/Sources/FrostveilApp/Shaders.metal" "$APP_BUNDLE/Contents/Resources/Shaders.metal"

# Precompile Metal shaders into default.metallib when Xcode Metal toolchain is available
if xcrun --sdk macosx --find metal >/dev/null 2>&1; then
    echo "==> Precompiling Shaders.metal -> default.metallib..."
    AIR_TMP="$MACOS_DIR/build/Shaders.air"
    xcrun -sdk macosx metal -c "$MACOS_DIR/Sources/FrostveilApp/Shaders.metal" -o "$AIR_TMP"
    xcrun -sdk macosx metallib "$AIR_TMP" -o "$APP_BUNDLE/Contents/Resources/default.metallib"
    rm -f "$AIR_TMP"
fi

# Generate AppIcon.icns from bundled 1024x1024 AppIcon.png
if [ -f "$MACOS_DIR/Resources/AppIcon.png" ] && command -v iconutil >/dev/null 2>&1; then
    echo "==> Generating AppIcon.icns..."
    ICONSET="$MACOS_DIR/build/AppIcon.iconset"
    rm -rf "$ICONSET"
    mkdir -p "$ICONSET"
    for sz in 16 32 128 256 512; do
        sips -z "$sz" "$sz" "$MACOS_DIR/Resources/AppIcon.png" --out "$ICONSET/icon_${sz}x${sz}.png" >/dev/null
        dbl=$((sz * 2))
        sips -z "$dbl" "$dbl" "$MACOS_DIR/Resources/AppIcon.png" --out "$ICONSET/icon_${sz}x${sz}@2x.png" >/dev/null
    done
    iconutil -c icns "$ICONSET" -o "$APP_BUNDLE/Contents/Resources/AppIcon.icns"
    rm -rf "$ICONSET"
fi

# Strip debug symbols for minimal app footprint & ad-hoc sign for local execution
strip -x "$APP_BUNDLE/Contents/MacOS/${EXEC_NAME}" || true
codesign --force --deep --sign - "$APP_BUNDLE"
echo "==> Built app bundle: $APP_BUNDLE"

if [ "$MAKE_DMG" = true ]; then
    echo "==> Packaging $DMG_PATH..."
    STAGING="$MACOS_DIR/build/dmg-staging"
    rm -rf "$STAGING" "$DMG_PATH"
    mkdir -p "$STAGING"
    cp -R "$APP_BUNDLE" "$STAGING/"
    ln -s /Applications "$STAGING/Applications"
    hdiutil create \
        -volname "${APP_NAME}" \
        -srcfolder "$STAGING" \
        -ov \
        -format UDZO \
        "$DMG_PATH"
    rm -rf "$STAGING"
    echo "==> Built DMG: $DMG_PATH"
fi
