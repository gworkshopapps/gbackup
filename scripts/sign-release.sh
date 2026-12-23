#!/bin/sh
# Lists the checksums of dist/GBackup-<version>-* and signs the list. GBackup
# installs no update without this signature. The key is not in the repository.
#   sh scripts/sign-release.sh        writes dist/SHA256SUMS.txt and .sig
set -eu
cd "$(dirname "$0")/.."
KEY=${GBACKUP_SIGN_KEY:-$HOME/.config/gbackup-release/update-key.pem}
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
cd dist
# No release with an unsigned Windows program (see scripts/windows/sign.sh).
# This only sees that a signature is there; Windows says whether it is valid.
python3 - GBackup-"$VERSION"-Windows-setup.exe GBackup-"$VERSION"-Windows-x64.zip <<'EOF'
import struct, sys, zipfile
def signed(b):
    o = struct.unpack_from("<I", b, 60)[0] + 24
    d = o + (112 if struct.unpack_from("<H", b, o)[0] == 0x20B else 96) + 32
    at, size = struct.unpack_from("<II", b, d)
    return at > 0 and size > 0 and at + size <= len(b)
z = zipfile.ZipFile(sys.argv[2])
files = {sys.argv[1]: open(sys.argv[1], "rb").read()}
files.update({n: z.read(n) for n in z.namelist() if n.endswith(".exe")})
bad = [n for n, b in files.items() if not signed(b)]
if bad or len(files) != 3:
    sys.exit("NOT SIGNED for Windows: " + (", ".join(bad) or "a program is missing in the zip"))
EOF
shasum -a 256 GBackup-"$VERSION"-* > SHA256SUMS.txt
openssl pkeyutl -sign -rawin -inkey "$KEY" -in SHA256SUMS.txt -out SHA256SUMS.txt.sig
# The program must hold the matching public key, or nobody could update.
PUB=$(openssl pkey -in "$KEY" -pubout -outform DER | tail -c 32 | od -An -v -tx1 | tr -d ' \n')
sed -n '/const UPDATE_KEYS/,/^];/p' ../crates/gbackup-core/src/install.rs | tr -cd '0-9a-fx,\n' | sed 's/0x//g; s/,//g' | grep -qx "$PUB" || { echo "the key does not match one in install.rs"; exit 1; }
cat SHA256SUMS.txt; wc -c < SHA256SUMS.txt.sig
