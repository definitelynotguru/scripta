#!/usr/bin/env bash
# Build Linux installer artifacts for Scripta: an AppImage mirroring
# massCode's upstream Linux target, plus a .deb since Debian packaging is
# ubiquitous. Expects `cargo build --release -p scripta` to have completed.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
VERSION="$(grep -m1 '^version' "$ROOT/crates/scripta/Cargo.toml" | sed 's/[^0-9.]//g')"
VERSION="${VERSION:-0.1.0}"
BINARY="$ROOT/target/release/scripta"
OUT="$ROOT/dist"
APPDIR="$OUT/Scripta.AppDir"

if [ ! -x "$BINARY" ]; then
  echo "release binary missing: run cargo build --release -p scripta first" >&2
  exit 1
fi

rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/icons/hicolor/256x256/apps" "$OUT"

cp "$BINARY" "$APPDIR/usr/bin/scripta"
strip "$APPDIR/usr/bin/scripta" 2>/dev/null || true
cp "$ROOT/packaging/scripta.desktop" "$APPDIR/usr/share/applications/scripta.desktop"
cp "$ROOT/packaging/icon.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/scripta.png"

# AppDir root needs the desktop file, icon, and AppRun entrypoint.
cp "$ROOT/packaging/scripta.desktop" "$APPDIR/scripta.desktop"
cp "$ROOT/packaging/icon.png" "$APPDIR/scripta.png"
cat > "$APPDIR/AppRun" <<'EOF'
#!/bin/sh
exec "$(dirname "$(readlink -f "$0")")/usr/bin/scripta" "$@"
EOF
chmod +x "$APPDIR/AppRun"

# --- AppImage -------------------------------------------------------------
# appimagetool is pinned to a tagged release and verified against a pinned
# sha256 before use: the packaging toolchain must not be a rolling target.
APPIMAGETOOL_VERSION="1.9.1"
APPIMAGETOOL_SHA256="ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0"
APPIMAGETOOL="$OUT/appimagetool"
# verify even a cached copy: a tool downloaded before the pin existed (or
# tampered with since) must not slip through the x-bit check
if [ -x "$APPIMAGETOOL" ] && [ "$(sha256sum "$APPIMAGETOOL" | cut -d' ' -f1)" != "$APPIMAGETOOL_SHA256" ]; then
  echo "cached appimagetool fails the pinned checksum; re-downloading"
  rm -f "$APPIMAGETOOL"
fi
if [ ! -x "$APPIMAGETOOL" ]; then
  echo "downloading appimagetool ${APPIMAGETOOL_VERSION}..."
  curl -fsSL -o "$APPIMAGETOOL" \
    "https://github.com/AppImage/appimagetool/releases/download/${APPIMAGETOOL_VERSION}/appimagetool-x86_64.AppImage"
  actual="$(sha256sum "$APPIMAGETOOL" | cut -d' ' -f1)"
  if [ "$actual" != "$APPIMAGETOOL_SHA256" ]; then
    echo "appimagetool checksum mismatch: got $actual" >&2
    rm -f "$APPIMAGETOOL"
    exit 1
  fi
  chmod +x "$APPIMAGETOOL"
fi
# appimagetool is itself an AppImage; extract-and-run where FUSE is absent.
if "$APPIMAGETOOL" --appimage-extract-and-run --version >/dev/null 2>&1; then
  RUNNER=("$APPIMAGETOOL" --appimage-extract-and-run)
else
  RUNNER=("$APPIMAGETOOL")
fi
# appimagetool normally downloads the type2 runtime from a rolling
# continuous release at build time; pin those bytes as well
RUNTIME_SHA256="617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46"
RUNTIME="$OUT/runtime-x86_64"
if [ -f "$RUNTIME" ] && [ "$(sha256sum "$RUNTIME" | cut -d' ' -f1)" != "$RUNTIME_SHA256" ]; then
  rm -f "$RUNTIME"
fi
if [ ! -f "$RUNTIME" ]; then
  echo "downloading pinned type2 runtime..."
  curl -fsSL -o "$RUNTIME" \
    "https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64"
  actual="$(sha256sum "$RUNTIME" | cut -d' ' -f1)"
  if [ "$actual" != "$RUNTIME_SHA256" ]; then
    echo "type2 runtime checksum mismatch: got $actual" >&2
    rm -f "$RUNTIME"
    exit 1
  fi
fi
ARCH=x86_64 "${RUNNER[@]}" --runtime-file "$RUNTIME" "$APPDIR" "$OUT/Scripta-${VERSION}-x86_64.AppImage"
echo "built $OUT/Scripta-${VERSION}-x86_64.AppImage"

# --- .deb -----------------------------------------------------------------
DEBDIR="$OUT/deb/scripta"
rm -rf "$DEBDIR"
mkdir -p "$DEBDIR/DEBIAN" "$DEBDIR/usr/bin" "$DEBDIR/usr/share/applications" "$DEBDIR/usr/share/icons/hicolor/256x256/apps"
cp "$APPDIR/usr/bin/scripta" "$DEBDIR/usr/bin/scripta"
cp "$ROOT/packaging/scripta.desktop" "$DEBDIR/usr/share/applications/scripta.desktop"
cp "$ROOT/packaging/icon.png" "$DEBDIR/usr/share/icons/hicolor/256x256/apps/scripta.png"
cat > "$DEBDIR/DEBIAN/control" <<EOF
Package: scripta
Version: ${VERSION}
Section: utils
Priority: optional
Architecture: amd64
Maintainer: definitelynotguru
Depends: libc6 (>= 2.31), libgcc-s1
Description: Local-first snippets, notes, and developer workspaces
 A native Rust + Rune rewrite of massCode: offline markdown-vault snippet
 management, notes, HTTP client workspaces, math sheets, and devtools.
EOF
dpkg-deb --build "$DEBDIR" "$OUT/scripta_${VERSION}_amd64.deb"
echo "built $OUT/scripta_${VERSION}_amd64.deb"

(cd "$OUT" && sha256sum "Scripta-${VERSION}-x86_64.AppImage" "scripta_${VERSION}_amd64.deb" > SHA256SUMS.txt)
echo "built $OUT/SHA256SUMS.txt"

# the updater requires a signed manifest: the checksum file is signed with
# the release ed25519 key, and the app verifies the signature against the
# public key embedded in the binary before trusting any checksum. Without
# the private key this step fails the build rather than shipping an
# unsigned manifest the updater would reject.
"$ROOT/scripts/sign-release.sh" "$OUT/SHA256SUMS.txt"
echo "built $OUT/SHA256SUMS.txt.sig"
