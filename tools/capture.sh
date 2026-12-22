#!/usr/bin/env bash
# Captures gamme's window on a file, in a nested headless Weston (with Xwayland: GPUI needs a
# seat) and a private bus, never the user's session. Prints the start-up timing.
# usage: tools/capture.sh <file-or-folder> <out.png>; an empty first argument ("") starts it with
# nothing open, on its start page.
# The app never sees the real home: HOME and the four XDG folders (data, state, config, cache) are
# temporary ones, whatever the caller's environment says, and removed afterwards.
# GAMME_BIN: the binary to capture, target/release/gamme by default: CI's, downloaded, needs no
# local build (AGENTS.md, "Commands").
# STATE: a folder copied in as $XDG_STATE_HOME/gamme (what was read before, say).
# DATA: a folder copied in as $XDG_DATA_HOME/gamme (a library of pieces, say).
# CACHE: a folder used as $XDG_CACHE_HOME, kept after the run: to share Verovio's unpacked
# resources between captures on purpose. Without it the cache is a temporary one too.
# KEYS: keys typed into the window once it is up, as tools/xkeys.py takes them ("j j shift+g").
# THEN: a shell command run afterwards (a change to the file, say).
# RENDERER: Weston's renderer, pixman by default (with gl, weston-screenshooter writes the image
# upside down).
# needs: weston (with Xwayland), weston-screenshooter, dbus-daemon, ImageMagick.
set -u
here=$(cd "$(dirname "$0")" && pwd)
BIN=${GAMME_BIN:-$here/../target/release/gamme}
FILE=; [ -n "$1" ] && FILE=$(realpath "$1"); OUT=$(realpath -m "$2")
W=${W:-1280}; H=${H:-1700}
D=$(mktemp -d /tmp/gamme-capture.XXXX)
mkdir -p "$D"/{home,runtime,wrun,state,config,data,cache}; chmod 700 "$D"/*
[ -n "${CACHE:-}" ] && { mkdir -p "$CACHE"; CACHE=$(realpath "$CACHE"); }
# OMARCHY=1: a copy of the current Omarchy theme, read-only, so the capture shows it.
if [ -n "${OMARCHY:-}" ]; then
  mkdir -p "$D/state/omarchy/current/theme"
  cp "${XDG_STATE_HOME:-$HOME/.local/state}/omarchy/current/theme/colors.toml" "$D/state/omarchy/current/theme/"
fi
cleanup() {
  kill "${APID:-}" "${WPID:-}" 2>/dev/null
  [ -f "$D/dbus.pid" ] && kill "$(cat "$D/dbus.pid")" 2>/dev/null
  sleep 1
  [ -n "${KEEP:-}" ] || rm -rf "$D"
}
trap cleanup EXIT
export HOME=$D/home XDG_RUNTIME_DIR=$D/runtime XDG_STATE_HOME=$D/state XDG_CONFIG_HOME=$D/config \
  XDG_DATA_HOME=$D/data XDG_CACHE_HOME=${CACHE:-$D/cache}
unset WAYLAND_DISPLAY DBUS_SESSION_BUS_ADDRESS

[ -n "${STATE:-}" ] && cp -r "$STATE" "$D/state/gamme"
[ -n "${DATA:-}" ] && cp -r "$DATA" "$D/data/gamme"
XDG_RUNTIME_DIR=$D/wrun weston --backend=headless --renderer=${RENDERER:-pixman} --xwayland --shell=kiosk --fake-seat --debug \
  --socket=wl-gamme --width=$W --height=$H >"$D/weston.log" 2>&1 &
WPID=$!
for _ in $(seq 50); do grep -q 'xserver listening on display' "$D/weston.log" && break; sleep 0.2; done
DISP=$(grep -o 'listening on display :[0-9]*' "$D/weston.log" | head -1 | grep -o ':[0-9]*')
cat >"$D/dbus.conf" <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$D/bus</listen><policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>
CONF
dbus-daemon --config-file="$D/dbus.conf" --fork --print-pid >"$D/dbus.pid"
export DBUS_SESSION_BUS_ADDRESS=unix:path=$D/bus

DISPLAY=$DISP GAMME_TIMING=1 "$BIN" ${FILE:+"$FILE"} >"$D/app.log" 2>&1 &
APID=$!
sleep ${WAIT:-3}
[ -n "${KEYS:-}" ] && DISPLAY=$DISP python3 "$here/xkeys.py" $KEYS && sleep 1
[ -n "${THEN:-}" ] && sh -c "$THEN" && sleep 2
(cd "$D" && XDG_RUNTIME_DIR=$D/wrun WAYLAND_DISPLAY=wl-gamme weston-screenshooter >/dev/null 2>&1)
cat "$D/app.log"; echo "dir: $D"

magick "$D"/wayland-screenshot*.png -strip "$OUT" && echo "wrote $OUT"
