#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if ! command -v cargo >/dev/null && [ -x "$HOME/rust/bin/cargo" ]; then
  export PATH="$HOME/rust/bin:$PATH"
fi
case "${1:-}" in
  "") bundle="Проводник.app" ;;
  --universal) bundle="target/universal/Проводник.app" ;;
  *) echo "Usage: $0 [--universal]" >&2; exit 2 ;;
esac
export CARGO_TARGET_DIR="$PWD/target"
cargo build --release --locked
binary="target/release/file-exp"
if [ "${1:-}" = --universal ]; then
  case "$(rustc -vV | sed -n 's/^host: //p')" in
    x86_64-apple-darwin) other=aarch64-apple-darwin ;;
    aarch64-apple-darwin) other=x86_64-apple-darwin ;;
    *) echo "Universal builds require a macOS host" >&2; exit 1 ;;
  esac

  # Standalone Rust installations can keep the extra rust-std in the build cache.
  version=$(rustc -V | cut -d' ' -f2)
  sysroot="$PWD/target/toolchains/rust-std-$version-$other/rust-std-$other"
  if [ -d "$sysroot/lib/rustlib/$other/lib" ]; then
    CARGO_ENCODED_RUSTFLAGS="--sysroot=$sysroot" cargo build --release --locked --target "$other"
  else
    cargo build --release --locked --target "$other"
  fi
  mkdir -p target/universal
  lipo -create "$binary" "target/$other/release/file-exp" -output target/universal/file-exp
  binary="target/universal/file-exp"
fi

app="$bundle/Contents"
mkdir -p "$app/MacOS" "$app/Resources" target/Explorer.iconset
cp packaging/Info.plist "$app/"
for localization in packaging/*.lproj; do
  dir="$app/Resources/$(basename "$localization")"
  mkdir -p "$dir"
  cp "$localization/InfoPlist.strings" "$dir/"
done
cp "$binary" "$app/MacOS/file-exp.new"
strip -S "$app/MacOS/file-exp.new"
mv "$app/MacOS/file-exp.new" "$app/MacOS/file-exp"
sips -s format png packaging/icon.svg --out target/icon.png >/dev/null
for size in 16 32 128 256 512; do
  sips -Z "$size" target/icon.png --out "target/Explorer.iconset/icon_${size}x$size.png" >/dev/null
  sips -Z "$((size*2))" target/icon.png --out "target/Explorer.iconset/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns target/Explorer.iconset -o "$app/Resources/Explorer.icns"
codesign --force --sign - "$bundle"
codesign --verify --strict --all-architectures "$bundle"
if [ "${1:-}" = --universal ]; then
  lipo "$app/MacOS/file-exp" -verify_arch arm64 x86_64
  ditto -c -k --keepParent "$bundle" "target/universal/Проводник-Universal.zip"
  echo "target/universal/Проводник-Universal.zip"
fi
