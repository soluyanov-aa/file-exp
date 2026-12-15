#!/bin/sh
set -eu
cd "$(dirname "$0")/.."
if ! command -v cargo >/dev/null && [ -x "$HOME/rust/bin/cargo" ]; then
  export PATH="$HOME/rust/bin:$PATH"
fi
cargo build --release --locked
app="Проводник.app/Contents"
mkdir -p "$app/MacOS" "$app/Resources" target/Explorer.iconset
cp packaging/Info.plist "$app/"
cp target/release/file-exp "$app/MacOS/file-exp.new"
strip -S "$app/MacOS/file-exp.new"
mv "$app/MacOS/file-exp.new" "$app/MacOS/file-exp"
sips -s format png packaging/icon.svg --out target/icon.png >/dev/null
for size in 16 32 128 256 512; do
  sips -Z "$size" target/icon.png --out "target/Explorer.iconset/icon_${size}x$size.png" >/dev/null
  sips -Z "$((size*2))" target/icon.png --out "target/Explorer.iconset/icon_${size}x$size@2x.png" >/dev/null
done
iconutil -c icns target/Explorer.iconset -o "$app/Resources/Explorer.icns"
codesign --force --sign - "Проводник.app"
