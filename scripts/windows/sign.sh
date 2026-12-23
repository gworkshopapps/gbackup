#!/bin/sh
# Signs one Windows program, in place. The only place where that happens:
# package-windows.sh sends every .exe through here (app, command line,
# uninstaller, setup). There is no certificate yet, so until GBACKUP_WIN_SIGN
# names a command that takes the file as its last word, nothing is signed.
set -eu
if [ -z "${GBACKUP_WIN_SIGN:-}" ]; then
  echo "NOT SIGNED (no certificate yet): $(basename "$1")"
  exit 0
fi
$GBACKUP_WIN_SIGN "$1"
