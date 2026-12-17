#!/bin/bash
set -euo pipefail
app=dist/QuickTagger.app
mkdir -p "$app/Contents/MacOS"
cp target/release/quicktagger "$app/Contents/MacOS/QuickTagger"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>QuickTagger</string>
<key>CFBundleExecutable</key><string>QuickTagger</string>
<key>CFBundleIdentifier</key><string>io.github.mvinaround.quicktagger</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.1.0</string>
<key>CFBundleVersion</key><string>1</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
codesign --force --sign - "$app"
ditto -c -k --keepParent "$app" dist/QuickTagger-macOS.zip
