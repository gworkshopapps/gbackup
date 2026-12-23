#!/bin/sh
# Packages the Windows build two ways: a setup program and a portable .zip.
#   sh scripts/package-windows.sh <folder with GBackup-App.exe and gbackup.exe>
# Writes dist/GBackup-<version>-Windows-setup.exe and -Windows-x64.zip
# Needs NSIS (brew install makensis). Runs on a Mac or on Linux.
set -eu
BIN=$(cd "$1" && pwd)
cd "$(dirname "$0")/.."
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
NAME="$PWD/dist/GBackup-$VERSION-Windows"
WIN="$PWD/scripts/windows"
WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
mkdir -p dist
cp "$BIN/GBackup-App.exe" "$BIN/gbackup.exe" LICENSE THIRD_PARTY.md "$WORK/"
sh "$WIN/sign.sh" "$WORK/GBackup-App.exe"
sh "$WIN/sign.sh" "$WORK/gbackup.exe"
rm -f "$NAME-x64.zip" "$NAME-setup.exe"
(cd "$WORK" && zip -q -X "$NAME-x64.zip" GBackup-App.exe gbackup.exe LICENSE THIRD_PARTY.md)
makensis -V2 -WX -INPUTCHARSET UTF8 -DVERSION="$VERSION" -DSRC="$WORK" -DICON="$WIN/gbackup.ico" -DSIDE="$WIN/side.bmp" -DSIGN="$WIN/sign.sh" -DOUTFILE="$NAME-setup.exe" "$WIN/installer.nsi"
sh "$WIN/sign.sh" "$NAME-setup.exe"
ls -l "$NAME-x64.zip" "$NAME-setup.exe"
