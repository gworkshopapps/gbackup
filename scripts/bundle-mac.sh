#!/bin/zsh
# Builds dist/GBackup.app from the release binaries.
set -euo pipefail
cd "${0:A:h}/.."
# The programs should not carry the name of the account that built them.
export RUSTFLAGS="${RUSTFLAGS:---remap-path-prefix=$HOME=~}"
cargo build --release -p gbackup -p gbackup-app
APP=dist/GBackup.app
rm -rf "$APP"; mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources/bin"
cp target/release/gbackup-app "$APP/Contents/MacOS/GBackup"
# The CLI lives outside MacOS/: the disk ignores letter case, so "gbackup"
# there would overwrite the "GBackup" app binary.
cp target/release/gbackup "$APP/Contents/Resources/bin/gbackup"
ICONSET=$(mktemp -d)/GBackup.iconset; mkdir -p "$ICONSET"
for s in 16 32 128 256 512; do
  cp "assets/icon-$s.png" "$ICONSET/icon_${s}x${s}.png"
done
cp assets/icon-32.png   "$ICONSET/icon_16x16@2x.png"
cp assets/icon-64.png   "$ICONSET/icon_32x32@2x.png"
cp assets/icon-256.png  "$ICONSET/icon_128x128@2x.png"
cp assets/icon-512.png  "$ICONSET/icon_256x256@2x.png"
cp assets/icon-1024.png "$ICONSET/icon_512x512@2x.png"
iconutil -c icns "$ICONSET" -o "$APP/Contents/Resources/GBackup.icns"
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
cat > "$APP/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>GBackup</string>
  <key>CFBundleDisplayName</key><string>GBackup</string>
  <key>CFBundleIdentifier</key><string>io.gworkshop.gbackup</string>
  <key>CFBundleExecutable</key><string>GBackup</string>
  <key>CFBundleIconFile</key><string>GBackup</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSLocalNetworkUsageDescription</key><string>GBackup reaches the storage box on your network to keep your backup connected.</string>
</dict></plist>
PLIST
# The daily check: macOS starts the app itself with this when the person asked for it.
mkdir -p "$APP/Contents/Library/LaunchAgents"
cat > "$APP/Contents/Library/LaunchAgents/io.gworkshop.gbackup.daily.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>Label</key><string>io.gworkshop.gbackup.daily</string>
  <key>BundleProgram</key><string>Contents/MacOS/GBackup</string>
  <key>ProgramArguments</key><array><string>GBackup</string><string>--check-overdue</string></array>
  <key>RunAtLoad</key><true/>
  <key>StartCalendarInterval</key><dict><key>Hour</key><integer>10</integer><key>Minute</key><integer>0</integer></dict>
</dict></plist>
PLIST
# Sign with a stable identity when one is available, so macOS remembers
# "Always Allow" for the keychain across rebuilds. Falls back to ad-hoc.
# By fingerprint: the same name in two keychains is refused as ambiguous.
SIGN_ID=${SIGN_ID:-$(security find-identity -v -p codesigning | awk '/Developer ID Application/ {print $2; exit}')}
if [[ -n "$SIGN_ID" ]]; then
  codesign --force --options runtime --timestamp -s "$SIGN_ID" "$APP/Contents/Resources/bin/gbackup"
  codesign --force --options runtime --timestamp -s "$SIGN_ID" "$APP"
else
  codesign --force --deep -s - "$APP"
fi
echo "$APP"

# --dmg: also build dist/GBackup-<version>-macOS.dmg, signed; --notarize submits it to Apple and staples.
if [[ " $* " == *" --dmg "* ]]; then
  DMG="dist/GBackup-$VERSION-macOS.dmg"
  KIT=${DMG_KIT:-../gworkshop/apps-standard/dmg}   # the designed install window, shared by our apps
  if [[ -f "$KIT/make-dmg.sh" ]]; then
    sh "$KIT/make-dmg.sh" "$APP" "$KIT/backgrounds/gbackup.tiff" "$DMG"
  else
    STAGE=$(mktemp -d)
    cp -R "$APP" "$STAGE/"
    ln -s /Applications "$STAGE/Applications"
    rm -f "$DMG"
    hdiutil create -quiet -volname "GBackup" -srcfolder "$STAGE" -ov -format UDZO "$DMG"
  fi
  [[ -n "$SIGN_ID" ]] && codesign --force --timestamp -s "$SIGN_ID" "$DMG"
  if [[ " $* " == *" --notarize "* ]]; then
    xcrun notarytool submit "$DMG" --keychain-profile "${NOTARY_PROFILE:-phosphor-notary}" --wait
    xcrun stapler staple "$DMG"
  fi
  echo "$DMG"
fi
