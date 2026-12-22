#!/bin/sh
# Build a native Debian/Ubuntu package without root privileges.
set -eu
cd "$(dirname "$0")/.."
if [ "$(uname -s)" != Linux ]; then
  echo "Run this script on Debian or Ubuntu." >&2
  exit 1
fi
export CARGO_TARGET_DIR="$PWD/target"
arch=$(dpkg --print-architecture)
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' Cargo.toml | head -1)
out="$CARGO_TARGET_DIR/debian"
mkdir -p "$out"
stage=$(mktemp -d "$out/build.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT

cargo build --release --locked
root="$stage/package"
install -Dm755 "$CARGO_TARGET_DIR/release/file-exp" "$root/usr/bin/file-exp"
strip --strip-unneeded "$root/usr/bin/file-exp"
install -Dm644 packaging/file-exp.desktop "$root/usr/share/applications/file-exp.desktop"
desktop-file-validate "$root/usr/share/applications/file-exp.desktop"
install -Dm644 packaging/icon.svg "$root/usr/share/icons/hicolor/scalable/apps/file-exp.svg"

# Resolve ABI dependencies from the actual executable and the build distribution.
mkdir -p "$stage/debian" "$root/DEBIAN"
cat > "$stage/debian/control" <<'CONTROL'
Source: file-exp
Section: utils
Priority: optional
Maintainer: file-exp contributors <soluyanov-aa@users.noreply.github.com>

Package: file-exp
Architecture: any
Description: Desktop file manager
CONTROL
libs=$(cd "$stage" && dpkg-shlibdeps -O -epackage/usr/bin/file-exp)
case "$libs" in
  shlibs:Depends=?*) libs=${libs#shlibs:Depends=} ;;
  *) echo "Could not resolve runtime dependencies" >&2; exit 1 ;;
esac
cat > "$root/DEBIAN/control" <<CONTROL
Package: file-exp
Version: $version
Architecture: $arch
Section: utils
Priority: optional
Maintainer: file-exp contributors <soluyanov-aa@users.noreply.github.com>
Homepage: https://github.com/soluyanov-aa/file-exp
Depends: $libs, xdg-utils
Recommends: x-terminal-emulator, fonts-wqy-zenhei | fonts-noto-cjk
Description: Desktop file manager with tabs and previews
 Browse local folders, search files and manage favorites.
 The interface is available in Russian, English and Simplified Chinese.
CONTROL
dpkg-deb --root-owner-group --build "$root" "$out/file-exp_${version}_${arch}.deb"
