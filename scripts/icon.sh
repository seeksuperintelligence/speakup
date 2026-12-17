#!/bin/bash
# Draws app/assets/icon/app.icns from the two drawings next to it. Needed only after changing them.
# Uses rsvg-convert (brew install librsvg) and iconutil, which is part of macOS.
set -euo pipefail
cd "$(dirname "$0")/../app/assets/icon"
command -v rsvg-convert >/dev/null || { echo "rsvg-convert is missing. Run: brew install librsvg" >&2; exit 1; }

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/app.iconset"

draw() { # points, scale
    local pixels=$(($1 * $2)) name="icon_$1x$1" drawing=app.svg
    [ "$2" = 2 ] && name="$name@2x"
    # The small drawing has wider bars and no fine light, so it stays sharp.
    [ "$pixels" -le 32 ] && drawing=app-small.svg
    rsvg-convert -w "$pixels" -h "$pixels" "$drawing" -o "$work/app.iconset/$name.png"
}
for points in 16 32 128 256 512; do draw "$points" 1; draw "$points" 2; done
iconutil -c icns "$work/app.iconset" -o app.icns
echo "app/assets/icon/app.icns"
