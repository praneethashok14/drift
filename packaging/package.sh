#!/usr/bin/env bash
# Packs a release build of Drift for this system into dist/:
#
#   Linux:  drift-<version>-linux-<arch>.tar.gz   (drift, icons, install.sh)
#   macOS:  drift-<version>-macos-<arch>.tar.gz   (Drift.app, install.sh)
#           Drift-<version>-macos-<arch>.dmg      (Drift.app to drag into Applications)
#
# Run `cargo build --release` first. Windows uses packaging/windows/drift.iss instead.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
cd "$root"
version=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
arch=$(uname -m)
[ "$arch" = arm64 ] && arch=aarch64
bin=target/release/drift
[ -x "$bin" ] || { echo "Build first: cargo build --release" >&2; exit 1; }
mkdir -p dist
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

case "$(uname -s)" in
Linux)
    name="drift-$version-linux-$arch"
    d="$work/$name"
    mkdir -p "$d/icons"
    install -m 755 "$bin" "$d/drift"
    strip "$d/drift" 2>/dev/null || true
    for s in 16 32 48 64 128 256 512; do cp "assets/logo/drift-$s.png" "$d/icons/"; done
    install -m 755 packaging/install.sh "$d/install.sh"
    cp LICENSE README.md "$d/"
    tar -C "$work" -czf "dist/$name.tar.gz" "$name"
    echo "dist/$name.tar.gz"
    ;;
Darwin)
    # Drift.app
    app="$work/Drift.app"
    mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
    cp "$bin" "$app/Contents/MacOS/drift"
    strip "$app/Contents/MacOS/drift" 2>/dev/null || true
    icons="$work/drift.iconset"
    mkdir -p "$icons"
    for s in 16 32 128 256 512; do
        cp "assets/logo/drift-$s.png" "$icons/icon_${s}x${s}.png"
        cp "assets/logo/drift-$((s * 2)).png" "$icons/icon_${s}x${s}@2x.png"
    done
    iconutil -c icns "$icons" -o "$app/Contents/Resources/drift.icns"
    cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Drift</string>
    <key>CFBundleDisplayName</key><string>Drift</string>
    <key>CFBundleIdentifier</key><string>io.github.praneethashok14.drift</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleExecutable</key><string>drift</string>
    <key>CFBundleIconFile</key><string>drift</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>NSHighResolutionCapable</key><true/>
    <key>LSApplicationCategoryType</key><string>public.app-category.productivity</string>
    <key>CFBundleURLTypes</key>
    <array><dict>
        <key>CFBundleURLName</key><string>Web site URL</string>
        <key>CFBundleURLSchemes</key><array><string>http</string><string>https</string></array>
    </dict></array>
    <key>CFBundleDocumentTypes</key>
    <array><dict>
        <key>CFBundleTypeName</key><string>HTML document</string>
        <key>CFBundleTypeRole</key><string>Viewer</string>
        <key>LSItemContentTypes</key><array><string>public.html</string></array>
    </dict></array>
    <key>NSMicrophoneUsageDescription</key><string>Websites you allow can use your microphone.</string>
    <key>NSCameraUsageDescription</key><string>Websites you allow can use your camera.</string>
    <key>NSLocationUsageDescription</key><string>Websites you allow can see your location.</string>
</dict>
</plist>
PLIST
    # ad-hoc signature, so Apple silicon Macs will run it
    codesign --force --deep --sign - "$app" 2>/dev/null || true

    # 1. tar.gz with the shared install.sh
    name="drift-$version-macos-$arch"
    d="$work/$name"
    mkdir -p "$d"
    cp -R "$app" "$d/"
    install -m 755 packaging/install.sh "$d/install.sh"
    cp LICENSE README.md "$d/"
    tar -C "$work" -czf "dist/$name.tar.gz" "$name"
    echo "dist/$name.tar.gz"

    # 2. .dmg: Drift.app and a shortcut to Applications to drag it onto
    v="$work/dmg"
    mkdir -p "$v"
    cp -R "$app" "$v/"
    ln -s /Applications "$v/Applications"
    dmg="dist/Drift-$version-macos-$arch.dmg"
    rm -f "$dmg"
    hdiutil create -volname "Drift" -srcfolder "$v" -fs HFS+ -format UDZO -ov "$dmg" >/dev/null
    echo "$dmg"
    ;;
*)
    echo "On Windows, build the installer with packaging/windows/drift.iss" >&2
    exit 1
    ;;
esac
