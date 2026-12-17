#!/bin/bash
# Builds SpeakUp and puts it into dist/SpeakUp.app, signed and ready to open.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"

cargo build --release --package speakup --bin speakup
target="${CARGO_TARGET_DIR:-target}"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
# Goes up with every commit, so macOS can tell two builds of one version apart.
build="$(git rev-list --count HEAD 2>/dev/null || echo 1)"

app=dist/SpeakUp.app
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$target/release/speakup" "$app/Contents/MacOS/SpeakUp"
cp app/assets/icon/app.icns "$app/Contents/Resources/SpeakUp.icns"
sed -e "s/@VERSION@/$version/" -e "s/@BUILD@/$build/" scripts/Info.plist > "$app/Contents/Info.plist"
plutil -lint -s "$app/Contents/Info.plist"

# A library from outside macOS would be missing on another Mac, so find out now.
if otool -L "$app/Contents/MacOS/SpeakUp" | tail -n +2 | grep -vE '^[[:space:]]+(/usr/lib|/System/Library)/'; then
    echo "The app needs the libraries above, and they are not part of macOS." >&2
    exit 1
fi

# macOS ties the permissions to the signature. With the same certificate they survive a new build.
identity="$(security find-identity -v -p codesigning | awk '/"Apple Development/ { print $2; exit }')"
if [ -n "$identity" ]; then
    codesign --force --options runtime --entitlements scripts/entitlements.plist --sign "$identity" "$app" 2>/dev/null ||
        { echo "Signing failed. Unlock the keychain and run this again." >&2; exit 1; }
else
    codesign --force --entitlements scripts/entitlements.plist --sign - "$app"
    echo "No Apple Development certificate found, so this build is signed for this Mac only." >&2
    echo "macOS will ask for the microphone and typing permissions again after every build." >&2
fi
codesign --verify --strict "$app"
echo "$app $version ($build)"
