#!/usr/bin/env bash
# Captures gamme's window on a file, in a nested headless Weston (with Xwayland: GPUI needs a
# seat) and a private bus, never the user's session. Prints the start-up timing.
# usage: tools/capture.sh <file-or-folder> <out.png>; an empty first argument ("") starts it with
# nothing open, on its start page.
# Weston, the app and the keys run in a bubblewrap sandbox: a /tmp and a /run/user of their own, so
# that no display nor session of the desktop is within reach, and the rest of the disk read-only.
# Of the real ones they see only the file, the binary and CACHE. Without that isolation, or if the
# display is not this Weston's own, the script stops: it never goes on unprotected.
# The app never sees the real home: HOME and the four XDG folders (data, state, config, cache) are
# temporary ones, whatever the caller's environment says, and removed afterwards.
# GAMME_BIN: the binary to capture, target/release/gamme by default: CI's, downloaded, needs no
# local build (AGENTS.md, "Commands").
# STATE: a folder copied in as $XDG_STATE_HOME/gamme (what was read before, say).
# DATA: a folder copied in as $XDG_DATA_HOME/gamme (a library of pieces, say).
# CACHE: a folder used as $XDG_CACHE_HOME, kept after the run: to share Verovio's unpacked
# resources between captures on purpose. Without it the cache is a temporary one too.
# KEYS: keys typed into the window once it is up, as tools/xkeys.py takes them ("j j shift+g").
# THEN: a shell command run afterwards (a change to the file, say), outside the sandbox and with no
# display. The app sees a file replaced (not only rewritten) if it is not directly in /tmp.
# RENDERER: Weston's renderer, pixman by default (with gl, weston-screenshooter writes the image
# upside down).
# needs: bubblewrap, weston (with Xwayland), weston-screenshooter, dbus-daemon, ImageMagick.
set -u
here=$(cd "$(dirname "$0")" && pwd)
stop() { echo "capture: $1" >&2; exit 1; }
command -v bwrap >/dev/null || stop "bubblewrap (bwrap) is not installed: without it the capture could reach the desktop's displays. Nothing was started."
BIN=${GAMME_BIN:-$here/../target/release/gamme}
BIN=$(realpath -e "$(command -v "$BIN")" 2>/dev/null) || stop "no binary to capture at ${GAMME_BIN:-target/release/gamme} (GAMME_BIN)"
FILE=; [ -n "$1" ] && FILE=$(realpath "$1"); OUT=$(realpath -m "$2")
export W=${W:-1280} H=${H:-1700}
[ -n "${CACHE:-}" ] && CACHE=$(realpath -m "$CACHE")

# What the sandbox shows of the real /tmp and /run/user, at the same place: nothing but these.
SHARED=()
share() { # <--bind or --ro-bind> <path>
  if [[ $2 =~ ^(/|/tmp|/run|/run/user|/run/user/[^/]+|/tmp/\.X11-unix(/.*)?)$ ]]; then
    stop "$2 cannot be shown to the capture: it holds the desktop's sockets. Use another folder."
  fi
  [ ! -e "$2" ] || SHARED+=("$1" "$2" "$2")
}
share_with_its_folder() { # <path>: what is beside it too, unless that is everybody's
  case $1 in
    /tmp/*/* | /run/user/*/*/*) share --ro-bind "$(dirname "$1")" ;;
    *) share --ro-bind "$1" ;;
  esac
}
share_with_its_folder "$BIN"
[ -z "$FILE" ] || share_with_its_folder "$FILE"
# Twice: refused before it is made, shown once it is there.
[ -z "${CACHE:-}" ] || { share --bind "$CACHE"; mkdir -p "$CACHE"; share --bind "$CACHE"; }

D=$(mktemp -d /tmp/gamme-capture.XXXX)
cleanup() {
  # With it goes every process of the sandbox.
  [ -n "${SANDBOX:-}" ] && { kill "$SANDBOX"; wait "$SANDBOX"; } 2>/dev/null
  [ -z "${KEEP:-}" ] || return
  # The last of them may still be writing.
  for _ in $(seq 20); do rm -rf "$D" 2>/dev/null && [ ! -e "$D" ] && break; sleep 0.1; done
}
trap cleanup EXIT
mkdir -p "$D"/{home,runtime,wrun,state,config,data,cache}; chmod 700 "$D"/*
# OMARCHY=1: a copy of the current Omarchy theme, read-only, so the capture shows it.
if [ -n "${OMARCHY:-}" ]; then
  mkdir -p "$D/state/omarchy/current/theme"
  cp "${XDG_STATE_HOME:-$HOME/.local/state}/omarchy/current/theme/colors.toml" "$D/state/omarchy/current/theme/"
fi
export HOME=$D/home XDG_RUNTIME_DIR=$D/runtime XDG_STATE_HOME=$D/state XDG_CONFIG_HOME=$D/config \
  XDG_DATA_HOME=$D/data XDG_CACHE_HOME=${CACHE:-$D/cache} DBUS_SESSION_BUS_ADDRESS=unix:path=$D/bus
unset DISPLAY XAUTHORITY WAYLAND_DISPLAY WAYLAND_SOCKET

[ -n "${STATE:-}" ] && cp -r "$STATE" "$D/state/gamme"
[ -n "${DATA:-}" ] && cp -r "$DATA" "$D/data/gamme"
cp "$here/xkeys.py" "$D/"
mkfifo "$D/then" "$D/then-done"

# What runs in the sandbox.
nested() { # <$D> <binary> <file> <the real /tmp's device and inode> <the display numbers in use>
  set -u
  local D=$1 BIN=$2 FILE=$3 real=$4 used=$5 n status
  # Before anything is written in /tmp, or started.
  [ "$(stat -c %d:%i /tmp)" != "$real" ] && [ ! -e /tmp/.X11-unix ] \
    || stop "could not isolate the capture: the sandbox shows the real /tmp. Nothing was started."
  touch "$D/isolated"
  mkdir -m 1777 /tmp/.X11-unix
  # Weston takes the first number without a lock. The network is the desktop's, for the pieces the
  # app downloads, and so are the abstract sockets of X11, which are no files: a number in use out
  # there is never taken, nor a low one, which a desktop may take meanwhile.
  for n in $(seq 0 89) $used; do printf '%10d\n' $$ >"/tmp/.X$n-lock"; done

  local APID='' WPID DISP
  XDG_RUNTIME_DIR=$D/wrun weston --backend=headless --renderer=${RENDERER:-pixman} --xwayland --shell=kiosk --fake-seat --debug \
    --socket=wl-gamme --width=$W --height=$H >"$D/weston.log" 2>&1 &
  WPID=$!
  for _ in $(seq 50); do grep -q 'xserver listening on display' "$D/weston.log" && break; sleep 0.2; done
  DISP=$(grep -o 'listening on display :[0-9]*' "$D/weston.log" | head -1 | grep -o ':[0-9]*')
  [ -n "$DISP" ] || { tail -n 20 "$D/weston.log" >&2; stop "Weston gave no display: neither the app nor a key was sent."; }
  # xkeys.py types only into a server that is this Weston's; with no key, it only checks.
  export XKEYS_SERVER=$WPID
  DISPLAY=$DISP timeout 20 python3 "$D/xkeys.py"; status=$?
  [ "$status" -ne 3 ] || stop "the display $DISP is not the nested Weston's: neither the app nor a key was sent."
  [ "$status" -eq 0 ] || { tail -n 20 "$D/weston.log" >&2; stop "the display $DISP does not answer: neither the app nor a key was sent."; }

  cat >"$D/dbus.conf" <<CONF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN" "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig><type>session</type><listen>unix:path=$D/bus</listen><policy context="default"><allow send_destination="*" eavesdrop="true"/><allow eavesdrop="true"/><allow own="*"/></policy></busconfig>
CONF
  dbus-daemon --config-file="$D/dbus.conf" --fork

  DISPLAY=$DISP GAMME_TIMING=1 "$BIN" ${FILE:+"$FILE"} >"$D/app.log" 2>&1 &
  APID=$!
  sleep ${WAIT:-3}
  if [ -n "${KEYS:-}" ]; then
    DISPLAY=$DISP python3 "$D/xkeys.py" $KEYS || stop "the keys were not typed"
    sleep 1
  fi
  if [ -n "${THEN:-}" ]; then
    echo >"$D/then"; read -r status <"$D/then-done"
    [ "$status" = 0 ] && sleep 2
  fi
  (cd "$D" && XDG_RUNTIME_DIR=$D/wrun WAYLAND_DISPLAY=wl-gamme timeout 30 weston-screenshooter >/dev/null 2>&1)
  kill $APID $WPID 2>/dev/null
  sleep 1
  cat "$D/app.log"; echo "dir: $D"
}

# The numbers in use: the sockets' files, the locks, and the sockets without a file.
used=$({ ls -A /tmp/.X11-unix /tmp; cat /proc/net/unix; } 2>/dev/null \
  | sed -nE 's/^(\.?X|.*\/\.X11-unix\/X)([0-9]+)(-lock)?$/\2/p' | sort -un)
ALONE=(--tmpfs /tmp); [ -d /run/user ] && ALONE+=(--tmpfs /run/user)
bwrap --ro-bind / / --dev-bind /dev /dev --proc /proc --perms 1777 "${ALONE[@]}" \
  ${SHARED[@]+"${SHARED[@]}"} --bind "$D" "$D" --unshare-pid --die-with-parent --unsetenv TMPDIR --chdir "$D" \
  -- bash -c "$(declare -f stop nested)"'; nested "$@"' capture \
  "$D" "$BIN" "$FILE" "$(stat -c %d:%i /tmp)" "$used" &
SANDBOX=$!
if [ -n "${THEN:-}" ]; then
  # Run out here, where every path it names is what the caller sees.
  exec 3<>"$D/then" 4<>"$D/then-done"
  while kill -0 $SANDBOX 2>/dev/null; do
    read -r -t 0.2 _ <&3 && { sh -c "$THEN" 3>&- 4>&-; echo $? >&4; }
  done
fi
wait $SANDBOX || {
  [ -e "$D/isolated" ] || stop "bubblewrap could not isolate the capture (its message is above). Nothing was started."
  exit 1
}

magick "$D"/wayland-screenshot*.png -strip "$OUT" && echo "wrote $OUT"
