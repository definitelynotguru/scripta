#!/usr/bin/env bash
# Sign a release manifest with the scripta release ed25519 key.
#
# The private key lives outside the repository at
# ~/.scripta-release-keys/ed25519.pem (mode 600). It signs the manifest
# bytes directly (pure ed25519, no prehash); the updater verifies the
# signature against the raw public key embedded in the binary, so a
# tampered release asset or manifest fails closed.
#
# usage: sign-release.sh <path-to-SHA256SUMS.txt>
set -euo pipefail

MANIFEST="$1"
KEY_DIR="${SCRIPTA_RELEASE_KEY_DIR:-$HOME/.scripta-release-keys}"
KEY="$KEY_DIR/ed25519.pem"

if [ ! -f "$KEY" ]; then
  echo "release signing key missing: $KEY" >&2
  echo "generate one with: openssl genpkey -algorithm ed25519 -out $KEY" >&2
  echo "then update the embedded public key in crates/scripta/src/main.rs" >&2
  exit 1
fi

# openssl signs ed25519 in pure mode with -rawin; output is the raw 64-byte
# signature, published base64-encoded beside the manifest.
openssl pkeyutl -sign -inkey "$KEY" -rawin -in "$MANIFEST" -out "$MANIFEST.sig.bin"
base64 -w0 "$MANIFEST.sig.bin" > "$MANIFEST.sig"
rm -f "$MANIFEST.sig.bin"
echo "signed $MANIFEST"
