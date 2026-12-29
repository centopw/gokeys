#!/usr/bin/env bash
# Build and install the VieKeys window as a real app in /Applications, with the
# daemon inside the same bundle. One app on the disk: open it, the window
# appears and the daemon starts with it.
#
# Why a bundle: the window has to be launchable without this terminal (and
# without any permission), and macOS binds an Accessibility grant to a code
# signature — a binary under target/ changes signature on every build.
set -euo pipefail

REPO="$(cd "$(dirname "$0")/.." && pwd)"
APP_NAME="VieKeys"
BUNDLE_ID="com.centopw.viekeys"
TARGET_APP="/Applications/${APP_NAME}.app"
UI_BIN="${APP_NAME} Settings"

cd "$REPO"

echo "==> building (release): window + daemon"
cargo build --release -p viekeys-settings --features tauri-app
cargo build --release -p viekeys-daemon

UI="$REPO/target/release/viekeys-settings"
DMN="$REPO/target/release/viekeysd"
for f in "$UI" "$DMN"; do
  [ -x "$f" ] || { echo "!! missing $f" >&2; exit 1; }
done

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT
APP="$WORK/${APP_NAME}.app"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"

cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>${APP_NAME}</string>
  <key>CFBundleDisplayName</key><string>${APP_NAME}</string>
  <key>CFBundleIdentifier</key><string>${BUNDLE_ID}</string>
  <key>CFBundleExecutable</key><string>viekeys-settings</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>0.1.0</string>
  <key>CFBundleVersion</key><string>1</string>
  <key>LSMinimumSystemVersion</key><string>12.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.utilities</string>
  <key>NSHumanReadableCopyright</key><string>VieKeys</string>
</dict>
</plist>
PLIST

cp "$UI"  "$APP/Contents/MacOS/viekeys-settings"
cp "$DMN" "$APP/Contents/MacOS/viekeysd"
chmod +x "$APP/Contents/MacOS/viekeys-settings" "$APP/Contents/MacOS/viekeysd"
[ -d "$REPO/apps/settings/icons" ] && cp -R "$REPO/apps/settings/icons/"* "$APP/Contents/Resources/" 2>/dev/null || true

# A stable identity keeps the Accessibility grant across rebuilds: an ad-hoc
# signature is the binary hash, so every rebuild is a new app to TCC and the
# switch stays ON while the tap dies. scripts/dev-signing.sh creates the
# identity; without it we fall back to ad-hoc and say so.
IDENTITY_NAME="${VIEKEYS_SIGN_ID:-VieKeys Dev}"
if security find-certificate -c "$IDENTITY_NAME" >/dev/null 2>&1; then
  echo "==> signing as ${IDENTITY_NAME}"
  codesign --force --deep --sign "$IDENTITY_NAME" --timestamp=none "$APP"
else
  echo "==> signing (ad-hoc; run scripts/dev-signing.sh so permissions survive a rebuild)"
  codesign --force --deep --sign - --timestamp=none "$APP"
fi
codesign --verify "$APP" >/dev/null 2>&1 && echo "    signature valid"

echo "==> installing to ${TARGET_APP}"
for pid in $(pgrep -f "^${TARGET_APP}/Contents/MacOS/" 2>/dev/null); do kill "$pid" 2>/dev/null || true; done
sleep 1
rm -rf "$TARGET_APP"
cp -R "$APP" "$TARGET_APP"

echo "==> installed"
echo "    bundle id : ${BUNDLE_ID}"
echo "    window    : ${TARGET_APP}/Contents/MacOS/viekeys-settings"
echo "    daemon    : ${TARGET_APP}/Contents/MacOS/viekeysd"
echo "    cdhash    : $(codesign -d --verbose=4 "$TARGET_APP" 2>&1 | awk -F= '/^CDHash/{print $2}')"
echo
echo "open it:   open -a '${APP_NAME}'"
echo "no permission is needed for the window or the in-window typing test."
