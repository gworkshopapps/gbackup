#!/bin/sh
# Lists the checksums of dist/GBackup-<version>-* and signs the list. GBackup
# installs no update without this signature. The key is not in the repository.
#   sh scripts/sign-release.sh        writes dist/SHA256SUMS.txt and .sig
set -eu
cd "$(dirname "$0")/.."
KEY=${GBACKUP_SIGN_KEY:-$HOME/.config/gbackup-release/update-key.pem}
VERSION=$(grep -m1 '^version' Cargo.toml | cut -d'"' -f2)
cd dist
shasum -a 256 GBackup-"$VERSION"-* > SHA256SUMS.txt
openssl pkeyutl -sign -rawin -inkey "$KEY" -in SHA256SUMS.txt -out SHA256SUMS.txt.sig
# The program must hold the matching public key, or nobody could update.
PUB=$(openssl pkey -in "$KEY" -pubout -outform DER | tail -c 32 | od -An -v -tx1 | tr -d ' \n')
grep 'const UPDATE_KEY' ../crates/gbackup-core/src/install.rs | sed 's/.*= \[//' | tr -cd '0-9a-fx,' | sed 's/0x//g; s/,//g' | grep -qx "$PUB" || { echo "the key does not match the one in install.rs"; exit 1; }
cat SHA256SUMS.txt; wc -c < SHA256SUMS.txt.sig
