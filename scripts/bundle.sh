#!/bin/sh
# Builds GameMouse.app, signs it and installs it in /Applications.
# Pass --no-install to only build it in the project folder.
#
# The app is both the settings window and, started with --agent by launchd,
# the background task. A real app bundle has its own identity, so macOS asks
# for Accessibility permission under the name GameMouse.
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
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
# Sign with the local certificate when it exists, so macOS keeps the
# Accessibility permission across rebuilds; otherwise fall back to ad-hoc.
IDENTITY="GameMouse Local Signing"
security find-identity -p codesigning | grep -q "$IDENTITY" || IDENTITY=-
codesign --force --sign "$IDENTITY" --identifier local.gamemouse "$APP"
echo "Built $APP"

[ "$1" = "--no-install" ] && exit 0

# Install, then restart the background task if it is running so it picks up
# the new build. ditto overwrites the installed copy in place.
ditto "$APP" "/Applications/$APP"
echo "Installed /Applications/$APP"
JOB="gui/$(id -u)/local.gamemouse.agent"
if launchctl print "$JOB" >/dev/null 2>&1; then
    launchctl kickstart -k "$JOB"
    echo "Restarted the background task"
fi
