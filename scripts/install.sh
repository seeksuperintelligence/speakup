#!/bin/bash
# Puts dist/SpeakUp.app into ~/Applications, in place of the one that is there, and opens it.
# Run scripts/bundle.sh first. Settings, models and history are kept, they live somewhere else.
set -euo pipefail
cd "$(dirname "$0")/.."

new=dist/SpeakUp.app
folder="$HOME/Applications"
installed="$folder/SpeakUp.app"
[ -d "$new" ] || { echo "There is no $new yet. Run scripts/bundle.sh first." >&2; exit 1; }
codesign --verify --strict "$new"

# Copied first, so a full disk cannot leave you without the app.
mkdir -p "$folder"
fresh="$folder/.SpeakUp-new.app"
rm -rf "$fresh"
ditto "$new" "$fresh"

running() { pgrep -f "^$installed/Contents/MacOS/" >/dev/null; }
if running; then
    echo "Closing the SpeakUp that is running."
    pkill -TERM -f "^$installed/Contents/MacOS/" || true
    for _ in $(seq 1 50); do running || break; sleep 0.1; done
    if running; then
        rm -rf "$fresh"
        echo "SpeakUp is still running. Quit it from the menu bar, then run this again." >&2
        exit 1
    fi
fi

# The old app goes only after the new one is in its place.
old="$folder/.SpeakUp-old.app"
rm -rf "$old"
[ -e "$installed" ] && mv "$installed" "$old"
if ! mv "$fresh" "$installed"; then
    [ -e "$old" ] && mv "$old" "$installed"
    echo "The new app could not be put in place. The old one is still there." >&2
    exit 1
fi
rm -rf "$old"
open "$installed"
echo "SpeakUp is in $installed"
