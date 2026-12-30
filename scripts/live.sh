#!/bin/sh
# Drive vimreader in a kitty window of its own, minimised, through kitty's remote control, to
# check a change in the real program: what it draws and how keys reach it. After vimtracker's.
#
#   scripts/live.sh start [args]   start it, with these arguments
#   scripts/live.sh keys j shift+g escape ...   press keys, by kitty's names
#   scripts/live.sh text ':add dynomight.net\r'  type text as it is, with \r for Enter
#   scripts/live.sh screen          print what's on screen
#   scripts/live.sh shot out.png    save a picture of its window, kitty's images and all
#   scripts/live.sh stop            close it
#
# The socket is VR_LIVE_SOCKET, /tmp/vimreader-live.sock by default; a Unix socket's path must
# stay short. The database is in VIMREADER_DATA, or a fresh folder in the system's temporary
# folder, with its own feeds.toml beside it, so the real subscriptions are left alone. It uses the release build, so run
# `cargo build --release` first.
#
# VR_LIVE_SHOW=1 opens the window where it can be seen rather than minimised, as `shot` needs: the
# system only pictures a window on screen. `shot` takes that window alone.
set -eu

kitty=${KITTY:-/Applications/kitty.app/Contents/MacOS/kitty}
kitten=$(dirname "$kitty")/kitten
socket=${VR_LIVE_SOCKET:-/tmp/vimreader-live.sock}
root=$(cd "$(dirname "$0")/.." && pwd)
remote() { "$kitten" @ --to "unix:$socket" "$@"; }

case ${1:-} in
start)
    shift
    [ -S "$socket" ] && remote close-window --match title:vimreader-live 2>/dev/null || true
    rm -f "$socket"
    data=${VIMREADER_DATA:-$(mktemp -d)}
    if [ "${VR_LIVE_SHOW:-}" = 1 ]; then start_as=normal; else start_as=minimized; fi
    "$kitty" --config NONE -o allow_remote_control=socket-only --listen-on "unix:$socket" \
        -o macos_quit_when_last_window_closed=yes -o initial_window_width=100c \
        -o initial_window_height=30c -o remember_window_size=no --start-as="$start_as" \
        --title vimreader-live \
        "$root/target/release/vimreader" --data "$data" --feeds "$data/feeds.toml" "$@" >/dev/null 2>&1 &
    tries=0
    until [ -S "$socket" ] && remote ls >/dev/null 2>&1; do
        tries=$((tries + 1))
        [ $tries -gt 50 ] && echo "kitty didn't start" >&2 && exit 1
        sleep 0.1
    done
    sleep 1
    echo "started with its database in $data"
    ;;
keys)
    shift
    for key in "$@"; do
        remote send-key "$key"
        sleep 0.15
    done
    ;;
text)
    shift
    remote send-text "$*"
    sleep 0.3
    ;;
screen)
    remote get-text
    ;;
shot)
    [ -n "${2:-}" ] || { echo "say where to save it: scripts/live.sh shot out.png" >&2; exit 1; }
    id=$(remote ls | /usr/bin/python3 -c 'import json, sys; print(json.load(sys.stdin)[0]["platform_window_id"])')
    screencapture -x -o -l "$id" "$2"
    echo "saved $2"
    ;;
stop)
    remote close-window 2>/dev/null || true
    rm -f "$socket"
    ;;
*)
    sed -n '2,19p' "$0" | sed 's/^# \{0,1\}//'
    exit 1
    ;;
esac
