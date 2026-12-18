#!/bin/bash
set -euo pipefail
app=dist/QuickTagger.app
icons=dist/QuickTagger.iconset
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$icons"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" graphics/logo.png --out "$icons/icon_${size}x${size}.png" >/dev/null
  sips -z "$((size*2))" "$((size*2))" graphics/logo.png --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/QuickTagger.icns"
cp target/release/quicktagger "$app/Contents/MacOS/QuickTagger"
cat > "$app/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleIconFile</key><string>QuickTagger.icns</string>
<key>CFBundleName</key><string>QuickTagger</string>
<key>CFBundleExecutable</key><string>QuickTagger</string>
<key>CFBundleIdentifier</key><string>io.github.mvinaround.quicktagger</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>0.1.2</string>
<key>CFBundleVersion</key><string>3</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
codesign --force --sign - "$app"
ditto -c -k --keepParent "$app" dist/QuickTagger-macOS.zip
