#!/bin/bash
# Builds the SpeakUp that goes on GitHub and leaves it in dist/SpeakUp.zip.
# To put it up: gh release create v0.1.0 dist/SpeakUp.zip
set -euo pipefail
cd "$(dirname "$0")/.."

# Its own build folder, so the paths of this Mac can be kept out of the app
# without making the everyday build start over.
export CARGO_TARGET_DIR=target/public
export RUSTFLAGS="--remap-path-prefix=$HOME=~ --remap-path-prefix=$PWD=speakup"
scripts/bundle.sh

app=dist/SpeakUp.app
# The certificate carries the owner's name, and it is no use on another Mac anyway.
codesign --force --entitlements scripts/entitlements.plist --sign - "$app"
codesign --verify --strict "$app"
if strings -a "$app/Contents/MacOS/SpeakUp" | grep -q "$HOME"; then
    echo "The app still holds paths of this Mac." >&2
    exit 1
fi

rm -f dist/SpeakUp.zip
ditto -c -k --keepParent "$app" dist/SpeakUp.zip
# Gone, so install.sh cannot put this one on your own Mac and lose the permissions.
rm -rf "$app"
echo "dist/SpeakUp.zip"
