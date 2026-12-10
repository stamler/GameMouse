#!/bin/sh
# Builds GameMouse.app in the project folder. A real app bundle has its own
# identity, so macOS asks for Accessibility permission under the name GameMouse.
set -e
cd "$(dirname "$0")/.."
cargo build --release
APP=GameMouse.app
mkdir -p "$APP/Contents/MacOS"
cp target/release/gamemouse "$APP/Contents/MacOS/gamemouse"
cat > "$APP/Contents/Info.plist" <<'PLIST'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>GameMouse</string>
    <key>CFBundleDisplayName</key><string>GameMouse</string>
    <key>CFBundleIdentifier</key><string>local.gamemouse</string>
    <key>CFBundleExecutable</key><string>gamemouse</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>0.1.0</string>
    <key>CFBundleVersion</key><string>1</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <!-- Background app: no Dock icon. -->
    <key>LSUIElement</key><true/>
</dict>
</plist>
PLIST
# Sign with the local certificate when it exists, so macOS keeps the
# Accessibility permission across rebuilds; otherwise fall back to ad-hoc.
IDENTITY="GameMouse Local Signing"
security find-identity -p codesigning | grep -q "$IDENTITY" || IDENTITY=-
codesign --force --sign "$IDENTITY" --identifier local.gamemouse "$APP"
echo "Built $APP"
