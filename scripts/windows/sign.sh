#!/bin/sh
# Signs one Windows program, in place. The only place where that happens:
# package-windows.sh sends every .exe through here (app, command line,
# uninstaller, setup). GBACKUP_WIN_SIGN names a command that takes the file as
# its last word; without it nothing is signed, which is right for test builds.
# sign-release.sh refuses a release with an unsigned Windows program.
set -eu
if [ -z "${GBACKUP_WIN_SIGN:-}" ]; then
  echo "NOT SIGNED (GBACKUP_WIN_SIGN is not set): $(basename "$1")"
  exit 0
fi
$GBACKUP_WIN_SIGN "$1"
