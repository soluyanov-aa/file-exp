#!/bin/sh
# Exercise the installed package in a private X session and a disposable home.
set -eu
sandbox=$(mktemp -d)
trap 'rm -rf "$sandbox"' EXIT
export HOME="$sandbox" XDG_CONFIG_HOME="$sandbox/.config" XDG_DATA_HOME="$sandbox/.local/share"
export XDG_RUNTIME_DIR="$sandbox/runtime" XDG_CACHE_HOME="$sandbox/.cache"
export GDK_BACKEND=x11 WEBKIT_DISABLE_DMABUF_RENDERER=1
mkdir -p "$XDG_CONFIG_HOME/FileExp" "$HOME/My Files"
mkdir -m 700 "$XDG_RUNTIME_DIR"
echo '{"language":"en","pins":[]}' > "$XDG_CONFIG_HOME/FileExp/settings.json"

xvfb-run -a dbus-run-session -- sh -eu <<'TEST'
cd "$HOME/My Files"
file-exp "$PWD" &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
win=$(timeout 20 xdotool search --sync --onlyvisible --name '^File Explorer$' | head -1)
test -n "$win"
xdotool windowfocus "$win"

# The native window can appear before the WebView has loaded the folder.
address=''
for attempt in $(seq 1 20); do
    kill -0 "$pid"
    sleep 0.4
    xdotool key ctrl+l
    sleep 0.1
    xdotool key ctrl+c
    sleep 0.1
    address=$(timeout 2 xclip -o -selection clipboard 2>/dev/null || true)
    [ "$address" != "$PWD" ] || break
done
test "$address" = "$PWD"
xdotool key Escape
sleep 0.2
xdotool key ctrl+shift+n
sleep 0.5
xdotool key ctrl+a
xdotool type LinuxTest
xdotool key Return
for attempt in $(seq 1 30); do
    if [ -d LinuxTest ]; then
        echo 'PASS: opened the requested folder, copied its path and created a subfolder'
        exit 0
    fi
    sleep 0.2
done
echo 'The new folder was not created' >&2
exit 1
TEST
