#!/bin/zsh
# Builds ~/Applications/SpeakUp.app from main.swift
set -e
cd "$(dirname "$0")"
APP=~/Applications/SpeakUp.app
mkdir -p $APP/Contents/MacOS
swiftc -O -o $APP/Contents/MacOS/SpeakUp main.swift
cat > $APP/Contents/Info.plist <<PL
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>local.speakup</string>
<key>CFBundleName</key><string>SpeakUp</string>
<key>CFBundleExecutable</key><string>SpeakUp</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>1.0</string>
<key>LSUIElement</key><true/>
<key>NSMicrophoneUsageDescription</key><string>SpeakUp records your voice while you hold your dictation key, and transcribes it on this Mac.</string>
</dict></plist>
PL
# a real certificate keeps the permissions across rebuilds, "-" is the fallback
ID=$(security find-identity -v -p codesigning | awk '/Apple Development/{print $2; exit}')
codesign --force --sign "${ID:--}" $APP
echo "Built $APP"
