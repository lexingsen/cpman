#!/bin/sh
# Installs CPMan for the current user. Run from the unpacked archive:
#   ./install.sh            # ~/.local
#   PREFIX=/usr/local ./install.sh
set -eu

here=$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)
prefix=${PREFIX:-$HOME/.local}
data=${XDG_DATA_HOME:-$HOME/.local/share}

install -d "$prefix/bin" "$data/applications"

install -m 755 "$here/cpman" "$prefix/bin/cpman"
install -m 644 "$here/cpman.desktop" "$data/applications/cpman.desktop"

for icon in "$here"/icons/hicolor/*/apps/cpman.png; do
    size=$(basename "$(dirname "$(dirname "$icon")")")
    install -d "$data/icons/hicolor/$size/apps"
    install -m 644 "$icon" "$data/icons/hicolor/$size/apps/cpman.png"
done

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$data/applications" >/dev/null 2>&1 || true
fi

echo "Installed cpman to $prefix/bin/cpman"
case ":$PATH:" in
    *":$prefix/bin:"*) ;;
    *) echo "Add $prefix/bin to PATH if it is not there yet." ;;
esac
