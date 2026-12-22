#!/bin/sh
# Packages the Linux build two ways: a .deb for Debian, Ubuntu and their
# relatives, and a .tar.gz with an install script for every other system.
#   sh scripts/package-linux.sh <folder with gbackup and gbackup-app> <x86_64|aarch64>
# Writes dist/GBackup-<version>-Linux-<arch>.deb and .tar.gz
set -eu
cd "$(dirname "$0")/.."
BIN=$1
ARCH=$2
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
case "$ARCH" in x86_64) DEB_ARCH=amd64 ;; aarch64) DEB_ARCH=arm64 ;; *) echo "unknown arch $ARCH"; exit 1 ;; esac
NAME="GBackup-$VERSION-Linux-$ARCH"
mkdir -p dist
WORK=$(mktemp -d)

desktop_file() {
  cat <<DESKTOP
[Desktop Entry]
Type=Application
Name=GBackup
GenericName=Backup
Comment=Encrypted backups to a drive or a NAS, with a history you can restore
Exec=$1
Icon=gbackup
Terminal=false
Categories=Utility;Archiving;System;
Keywords=backup;restore;restic;
StartupWMClass=gbackup-app
DESKTOP
}

# --- .tar.gz -----------------------------------------------------------------
T="$WORK/$NAME"
mkdir -p "$T"
cp "$BIN/gbackup" "$BIN/gbackup-app" "$T/"
cp assets/icon-256.png "$T/gbackup.png"
cp LICENSE THIRD_PARTY.md "$T/"
desktop_file gbackup-app > "$T/gbackup.desktop"
cat > "$T/install.sh" <<'INSTALL'
#!/bin/sh
# Installs GBackup for you only (no administrator rights needed):
#   programs in ~/.local/bin, the menu entry and icon in ~/.local/share.
# Remove it again with:  sh install.sh --remove
set -eu
HERE=$(cd "$(dirname "$0")" && pwd)
BIN="$HOME/.local/bin"
APPS="$HOME/.local/share/applications"
ICONS="$HOME/.local/share/icons/hicolor/256x256/apps"
if [ "${1:-}" = "--remove" ]; then
  "$BIN/gbackup" daily-check off >/dev/null 2>&1 || true
  rm -f "$BIN/gbackup" "$BIN/gbackup-app" "$APPS/gbackup.desktop" "$ICONS/gbackup.png"
  echo "GBackup was removed. Your backups and settings were not touched."
  exit 0
fi
mkdir -p "$BIN" "$APPS" "$ICONS"
install -m 755 "$HERE/gbackup" "$HERE/gbackup-app" "$BIN/"
install -m 644 "$HERE/gbackup.png" "$ICONS/gbackup.png"
sed "s|^Exec=.*|Exec=$BIN/gbackup-app|" "$HERE/gbackup.desktop" > "$APPS/gbackup.desktop"
command -v update-desktop-database >/dev/null 2>&1 && update-desktop-database "$APPS" >/dev/null 2>&1 || true
echo "GBackup is installed. Find it in your applications menu, or run: gbackup-app"
case ":$PATH:" in *":$BIN:"*) ;; *) echo "Note: $BIN is not on your PATH yet. Log out and in again, or add it, to use the 'gbackup' command." ;; esac
INSTALL
chmod 755 "$T/install.sh" "$T/gbackup" "$T/gbackup-app"
cat > "$T/README.txt" <<README
GBackup $VERSION for Linux ($ARCH)

Install:   sh install.sh          (for your user only, no administrator rights)
Remove:    sh install.sh --remove

Then open GBackup from your applications menu, or run gbackup-app.
The command line is: gbackup --help

GBackup needs GTK 3, which desktop systems already have. For the icon in the
system tray it uses libayatana-appindicator3 (Debian/Ubuntu: libayatana-appindicator3-1,
Fedora: libayatana-appindicator-gtk3). Without it GBackup still works; closing
the window then quits the app.

Guides: https://gbackupapp.com/docs/
README
tar -C "$WORK" -czf "dist/$NAME.tar.gz" "$NAME"

# --- .deb --------------------------------------------------------------------
D="$WORK/deb"
mkdir -p "$D/DEBIAN" "$D/usr/bin" "$D/usr/share/applications" "$D/usr/share/icons/hicolor/256x256/apps" "$D/usr/share/doc/gbackup"
install -m 755 "$BIN/gbackup" "$BIN/gbackup-app" "$D/usr/bin/"
install -m 644 assets/icon-256.png "$D/usr/share/icons/hicolor/256x256/apps/gbackup.png"
desktop_file gbackup-app > "$D/usr/share/applications/gbackup.desktop"
install -m 644 LICENSE "$D/usr/share/doc/gbackup/copyright"
SIZE=$(du -sk "$D/usr" | cut -f1)
cat > "$D/DEBIAN/control" <<CONTROL
Package: gbackup
Version: $VERSION
Section: utils
Priority: optional
Architecture: $DEB_ARCH
Installed-Size: $SIZE
Depends: libc6, libgcc-s1, libdbus-1-3, libgtk-3-0t64 | libgtk-3-0, libxkbcommon0, libxkbcommon-x11-0, libfontconfig1, libegl1, libgl1
Recommends: libayatana-appindicator3-1
Maintainer: GWorkshop <noreply@gworkshop.app>
Homepage: https://gbackupapp.com/
Description: Encrypted backups to a drive or a NAS
 GBackup backs up the folders you choose to an external drive or a network
 share, encrypted, with a history you can go back to. It resumes after a lost
 connection, verifies the backup, and restores single files or everything.
 Includes the gbackup command line and an MCP server for AI assistants.
CONTROL
if command -v dpkg-deb >/dev/null 2>&1; then
  dpkg-deb --root-owner-group --build "$D" "dist/$NAME.deb" >/dev/null
  echo "dist/$NAME.deb"
else
  echo "dpkg-deb not found: skipped the .deb"
fi
echo "dist/$NAME.tar.gz"
rm -rf "$WORK"
