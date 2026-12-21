#!/bin/sh
# Installs (or uninstalls) Drift from this folder, on Linux or macOS.
#
#   ./install.sh               install for you (or for everyone, when run with sudo)
#   ./install.sh --uninstall   remove it again
#
# Linux: puts `drift` in ~/.local/bin (or /usr/local/bin as root), with its icon and a
#        menu entry.
# macOS: puts Drift.app in ~/Applications (or /Applications as root) and a `drift`
#        command next to it.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
mode=install
case "${1:-}" in
    --uninstall | -u) mode=uninstall ;;
    --help | -h)
        sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'
        exit 0
        ;;
    "") ;;
    *)
        echo "Unknown option: $1 (try --help)" >&2
        exit 1
        ;;
esac

if [ "$(id -u)" = 0 ]; then everyone=1; else everyone=0; fi

say() { printf '  %s\n' "$*"; }

on_path() {
    case ":$PATH:" in *":$1:"*) return 0 ;; esac
    say "Note: $1 isn't on your PATH. Add it to run \`drift\` from a terminal:"
    say "  export PATH=\"$1:\$PATH\""
}

# ---------------------------------------------------------------- macOS
mac() {
    if [ $everyone = 1 ]; then apps=/Applications; bin=/usr/local/bin; else apps="$HOME/Applications"; bin="$HOME/.local/bin"; fi
    if [ $mode = uninstall ]; then
        rm -rf "$apps/Drift.app"
        [ -L "$bin/drift" ] && rm -f "$bin/drift"
        say "Drift removed. Your profile stays in ~/Library/Application Support/Drift."
        return
    fi
    [ -d "$here/Drift.app" ] || { echo "Drift.app isn't next to install.sh." >&2; exit 1; }
    mkdir -p "$apps" "$bin"
    rm -rf "$apps/Drift.app"
    cp -R "$here/Drift.app" "$apps/"
    # Drift isn't signed by Apple yet: without this, macOS says the app "is damaged".
    xattr -dr com.apple.quarantine "$apps/Drift.app" 2>/dev/null || true
    ln -sf "$apps/Drift.app/Contents/MacOS/drift" "$bin/drift"
    say "Drift is in $apps. Open it from Launchpad or Spotlight."
    on_path "$bin"
}

# ---------------------------------------------------------------- Linux
linux() {
    if [ $everyone = 1 ]; then prefix=/usr/local; else prefix="$HOME/.local"; fi
    bin="$prefix/bin"
    share="$prefix/share"
    if [ $mode = uninstall ]; then
        rm -f "$bin/drift" "$share/applications/drift.desktop"
        for s in 16 32 48 64 128 256 512; do rm -f "$share/icons/hicolor/${s}x${s}/apps/drift.png"; done
        refresh "$share"
        say "Drift removed. Your profile stays in ~/.local/share/drift."
        return
    fi
    [ -f "$here/drift" ] || { echo "The drift program isn't next to install.sh." >&2; exit 1; }
    mkdir -p "$bin" "$share/applications"
    install -m 755 "$here/drift" "$bin/drift"
    for s in 16 32 48 64 128 256 512; do
        install -D -m 644 "$here/icons/drift-$s.png" "$share/icons/hicolor/${s}x${s}/apps/drift.png"
    done
    cat > "$share/applications/drift.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Drift
GenericName=Web Browser
Comment=An Arc-inspired browser
Exec=$bin/drift %u
Icon=drift
Terminal=false
Categories=Network;WebBrowser;
MimeType=text/html;x-scheme-handler/http;x-scheme-handler/https;
StartupWMClass=drift
DESKTOP
    refresh "$share"
    # Drift uses the system's font, sound and graphics libraries: say if any are missing
    if command -v ldd >/dev/null 2>&1; then
        missing=$(ldd "$bin/drift" 2>/dev/null | awk '/not found/ {print $1}' | tr '\n' ' ')
        if [ -n "$missing" ]; then
            say "Drift needs these libraries, which aren't installed: $missing"
            say "(on Debian/Ubuntu: sudo apt install libfontconfig1 libfreetype6 libasound2 libxkbcommon0 libegl1)"
        fi
    fi
    say "Drift is installed. Find it in your app menu, or run \`drift\`."
    on_path "$bin"
}

refresh() {
    command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database -q "$1/applications" 2>/dev/null || true
    command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -q -t "$1/icons/hicolor" 2>/dev/null || true
}

case "$(uname -s)" in
    Darwin) mac ;;
    Linux) linux ;;
    *)
        echo "This installer is for Linux and macOS. On Windows, use DriftSetup.exe." >&2
        exit 1
        ;;
esac
