#!/usr/bin/env bash
# Tests tools/capture.sh with a stand-in for the desktop's X11 displays and a small window in place
# of gamme (no build): the display in use is left alone, nothing starts without isolation or without
# a display of its own, and a normal capture still types its keys and writes its image.
# usage: tools/test-capture.sh
# It all runs in a sandbox of its own (/tmp, /var/tmp, processes, network): neither the scripts
# tested, broken ones included, nor this one can reach a real display.
# needs: what capture.sh needs, bubblewrap included.
set -u

if [ "${1:-}" != --inside ]; then
  here=$(cd "$(dirname "$0")" && pwd)
  mounts=(--ro-bind / / --dev-bind /dev /dev --proc /proc --perms 1777 --tmpfs /tmp --tmpfs /var/tmp)
  [ -d /run/user ] && mounts+=(--tmpfs /run/user)
  exec env -u DISPLAY -u WAYLAND_DISPLAY -u XAUTHORITY -u TMPDIR -u DBUS_SESSION_BUS_ADDRESS \
    REAL="$(stat -c %d:%i /tmp)" HOME=/var/tmp/home XDG_RUNTIME_DIR=/var/tmp/run \
    bwrap "${mounts[@]}" --ro-bind "$here" /var/tmp/tools --unshare-pid --unshare-net \
    --die-with-parent --chdir /var/tmp -- bash /var/tmp/tools/test-capture.sh --inside
fi
[ "$(stat -c %d:%i /tmp)" != "$REAL" ] || { echo "this is the real /tmp: nothing was run" >&2; exit 1; }

T=/var/tmp
mkdir -m 700 "$T/home" "$T/run"
mkdir -m 1777 /tmp/.X11-unix
mkdir -p "$T"/{bin,files,state,data} "/tmp/some files"
touch "$T/state/read" "$T/data/library"
# What started, told by the stand-ins on a descriptor they inherit: a file would need a path that
# the sandbox of capture.sh shows.
STARTED=$T/started
exec 9>>"$STARTED"

# --- The stand-ins -----------------------------------------------------------------------------

# Weston: the real one, or what $WESTON says.
cat >"$T/bin/weston" <<'EOF'
#!/usr/bin/env bash
echo weston >&9
case ${WESTON:-} in
  "") exec /usr/bin/weston "$@" ;;
  silent) exec sleep 60 ;;
  orphan) setsid -f /usr/bin/weston "$@"; exec sleep 60 ;;
  *) echo "xserver listening on display $WESTON"; exec sleep 60 ;;
esac
EOF
# gamme: a window filled with the first colour of its file, then with the second once `j` is typed.
cat >"$T/bin/app" <<'EOF'
#!/usr/bin/env python3
import ctypes, os, sys
os.write(9, f"app {os.environ.get('DISPLAY')}\n".encode())
if all(map(os.path.exists, (os.environ["XDG_STATE_HOME"] + "/gamme/read", os.environ["XDG_DATA_HOME"] + "/gamme/library"))):
    os.write(9, b"found STATE and DATA\n")
open(os.environ["XDG_CACHE_HOME"] + "/kept", "w").close()
x = ctypes.cdll.LoadLibrary("libX11.so.6")
P, L = ctypes.c_void_p, ctypes.c_ulong
x.XOpenDisplay.restype = P
x.XDefaultRootWindow.argtypes, x.XDefaultRootWindow.restype = [P], L
x.XCreateSimpleWindow.argtypes = [P, L] + [ctypes.c_int] * 2 + [ctypes.c_uint] * 3 + [L, L]
x.XCreateSimpleWindow.restype = L
x.XSelectInput.argtypes = [P, L, ctypes.c_long]
x.XMapWindow.argtypes = x.XClearWindow.argtypes = [P, L]
x.XSetWindowBackground.argtypes = [P, L, L]
x.XNextEvent.argtypes = [P, P]
x.XLookupKeysym.argtypes, x.XLookupKeysym.restype = [P, ctypes.c_int], L
first, second = (int(c, 16) for c in open(sys.argv[1]).read().split())
d = x.XOpenDisplay(None) or sys.exit("app: no display")
w = x.XCreateSimpleWindow(d, x.XDefaultRootWindow(d), 0, 0, 640, 480, 0, 0, first)
x.XSelectInput(d, w, 1)  # KeyPressMask
x.XMapWindow(d, w)
event = ctypes.create_string_buffer(192)
while True:
    x.XNextEvent(d, event)
    if ctypes.c_int.from_buffer(event).value == 2 and x.XLookupKeysym(event, 0) == ord("j"):
        x.XSetWindowBackground(d, w, second)
        x.XClearWindow(d, w)
EOF
# Where the pointer of $DISPLAY is: what a click typed there moved.
cat >"$T/bin/pointer" <<'EOF'
#!/usr/bin/env python3
import ctypes, sys
x = ctypes.cdll.LoadLibrary("libX11.so.6")
P, L = ctypes.c_void_p, ctypes.c_ulong
x.XOpenDisplay.restype = P
x.XDefaultRootWindow.argtypes, x.XDefaultRootWindow.restype = [P], L
x.XQueryPointer.argtypes = [P, L] + [P] * 7
d = x.XOpenDisplay(None) or sys.exit("pointer: no display")
out = [L(), L()] + [ctypes.c_int() for _ in range(4)] + [ctypes.c_uint()]
x.XQueryPointer(d, x.XDefaultRootWindow(d), *(ctypes.byref(o) for o in out))
print(f"{out[2].value},{out[3].value}")
EOF
# ImageMagick 6 has no `magick`: its `convert` takes the same arguments.
command -v magick >/dev/null || ln -s "$(command -v convert)" "$T/bin/magick"
chmod +x "$T"/bin/*
export PATH=$T/bin:$PATH GAMME_BIN=$T/bin/app W=800 H=600
echo "2050a0 e0a020" | tee "$T/files/piece" /tmp/piece >"/tmp/some files/piece"

# --- What the tests say ------------------------------------------------------------------------

failures=0
check() { # <what> <function>: the function says why it fails
  local why
  : >"$STARTED"
  if why=$("$2"); then
    echo "ok - $1"
  else
    failures=$((failures + 1))
    echo "FAIL - $1"
    printf '%s\n' "$why" | sed 's/^/    /'
    sed 's/^/    | /' "$T/out"
  fi
}
no() { echo "$1"; exit 1; } # each test runs in a subshell
capture() { timeout -k 5 90 bash "$T/tools/capture.sh" "$@" >"$T/out" 2>&1; }
# Neither may hang the tests on a server that does not answer.
pointer_of() { DISPLAY=$1 timeout 10 pointer; }
xkeys() { timeout 20 python3 "$T/tools/xkeys.py" "$@" >"$T/out" 2>&1; }
started() { grep -q "^$1" "$STARTED"; }
# Every file of the folder of displays, its inode and its times; and what /tmp holds.
displays() { stat -c '%n %F %i %a %Y %Z' /tmp/.X11-unix /tmp/.X11-unix/* 2>/dev/null; ls -A /tmp; }
colour() { magick "$1" -format '%[hex:p{400,300}]' info: | cut -c1-6 | tr A-F a-f; }
# A display that is not the capture's: a Weston of the test's own. Sets OTHER and OTHER_PID.
other_display() {
  rm -f "$T/other.log" # the one of the test before would be read
  /usr/bin/weston --backend=headless --renderer=pixman --xwayland --shell=kiosk --fake-seat \
    --socket=other >"$T/other.log" 2>&1 9>&- &
  OTHER_PID=$!
  trap 'kill -KILL $OTHER_PID' EXIT
  for _ in $(seq 50); do grep -q 'listening on display' "$T/other.log" && break; sleep 0.2; done
  OTHER=$(grep -o 'listening on display :[0-9]*' "$T/other.log" | grep -o ':[0-9]*')
  [ -n "$OTHER" ] || no "the test's own display did not start: $(cat "$T/other.log")"
  pointer_of "$OTHER" >/dev/null || no "the test's own display does not answer: $(cat "$T/other.log")"
}

# --- The tests ---------------------------------------------------------------------------------

normal() { # <piece> <out.png> <cache>
  rm -f "$2"
  KEYS=j THEN="cp '$1' /tmp/then" STATE=$T/state DATA=$T/data CACHE=$3 capture "$1" "$2" \
    || no "the capture failed"
  started weston && started app || no "Weston or the app was not started through the stand-ins"
  [ -s "$2" ] || no "no image"
  [ "$(colour "$2")" = e0a020 ] || no "the image shows $(colour "$2"), not e0a020: the key was not typed"
  cmp -s "$1" /tmp/then || no "THEN was not run"
  rm /tmp/then
  started 'found STATE and DATA' || no "STATE or DATA was not given to the app"
  [ -e "$3/kept" ] || no "CACHE was not kept"
  ! ls -d /tmp/gamme-capture.* 2>/dev/null || no "its folder was left behind"
}
normal_in_tmp() {
  (normal "/tmp/some files/piece" "/tmp/some files/out.png" /tmp/cache) || exit 1
  # Directly in /tmp, and by a relative path.
  cd /tmp && normal piece out.png cache-2
}
normal_elsewhere() { normal "$T/files/piece" "$T/files/out.png" "$T/files/cache"; }

interrupted() {
  WAIT=60 bash "$T/tools/capture.sh" "$T/files/piece" "$T/files/out.png" >"$T/out" 2>&1 &
  local pid=$!
  for _ in $(seq 100); do started app && break; sleep 0.2; done
  started app || no "the app was not started"
  kill "$pid"; wait "$pid"
  sleep 1
  ! ls -d /tmp/gamme-capture.* 2>/dev/null || no "its folder was left behind"
  ! pgrep -a 'weston|Xwayland|app|dbus-daemon' || no "these still run"
}

used_display() {
  local before after
  # As a desktop may leave it: a socket's file, with neither a lock nor an abstract socket.
  python3 -c 'import socket, time
s = socket.socket(socket.AF_UNIX); s.bind("/tmp/.X11-unix/X0"); s.listen(); time.sleep(600)' >/dev/null 9>&- &
  HOLDER=$! # not local: the trap runs once the function is left
  trap 'kill $HOLDER; rm -f /tmp/.X11-unix/X0' EXIT
  for _ in $(seq 50); do [ -S /tmp/.X11-unix/X0 ] && break; sleep 0.1; done
  before=$(displays)
  capture "$T/files/piece" "$T/files/out.png"
  after=$(displays)
  [ "$before" = "$after" ] || no "the folder of displays changed:
$(diff <(echo "$before") <(echo "$after"))"
  started app || no "no capture was made"
  ! started 'app :0$' || no "the capture took the number of the display in use"
}

refused_before_weston() { # <what the message says>
  local status=0
  capture "$T/files/piece" "$T/files/out.png" || status=$?
  ! started weston || no "Weston was started"
  ! started app || no "the app was started"
  [ "$status" -ne 0 ] || no "the capture did not fail"
  grep -q "^capture: .*$1" "$T/out" || no "no clear message"
}
no_bwrap() {
  mkdir "$T/without"
  ln -s /usr/bin/* "$T/without/"
  rm -f "$T/without/bwrap"
  PATH=$T/bin:$T/without refused_before_weston "bubblewrap"
}
bwrap_as() { # <script>: a bwrap that is not the real one
  mkdir -p "$T/bwrap"
  printf '#!/usr/bin/env bash\n%s\n' "$1" >"$T/bwrap/bwrap"
  chmod +x "$T/bwrap/bwrap"
}
bwrap_refused() {
  bwrap_as 'echo "bwrap: No permissions to create new namespace" >&2; exit 1'
  PATH=$T/bwrap:$PATH refused_before_weston "isolate"
}
bwrap_isolates_nothing() {
  bwrap_as 'while [ "$1" != -- ]; do shift; done; shift; exec "$@"'
  PATH=$T/bwrap:$PATH refused_before_weston "isolate"
}

refused_before_app() { # <what the message says>
  local status=0
  capture "$T/files/piece" "$T/files/out.png" || status=$?
  started weston || no "Weston was not started"
  ! started app || no "the app was started: $(grep ^app "$STARTED")"
  [ "$status" -ne 0 ] || no "the capture did not fail"
  grep -q "^capture: .*$1" "$T/out" || no "no clear message"
}
no_display() { WESTON=silent refused_before_app "no display"; }
not_its_child() { KEYS=j WESTON=orphan refused_before_app "not the nested"; }
someone_elses() {
  other_display
  # Reached from any /tmp: the abstract socket belongs to the network, not to a folder.
  grep -q "@/tmp/.X11-unix/X${OTHER#:}\$" /proc/net/unix || no "the other display has no abstract socket"
  KEYS=click:321,123 WESTON=$OTHER capture "$T/files/piece" "$T/files/out.png"
  local at
  at=$(pointer_of "$OTHER")
  [ "$at" != 321,123 ] || no "a click was typed into the other display"
  WESTON=$OTHER refused_before_app "not the nested"
}

keys_elsewhere() {
  other_display
  sleep 60 >/dev/null 9>&- & # a process that serves no display
  DISPLAY=$OTHER XKEYS_SERVER=$! xkeys click:321,123 \
    && no "xkeys.py did not refuse a display that is not the nested one"
  DISPLAY=$OTHER xkeys click:321,123 && no "xkeys.py did not refuse to type without knowing the nested server"
  [ "$(pointer_of "$OTHER")" != 321,123 ] || no "xkeys.py clicked in it"
  # The same click where it is allowed: it would have been seen above.
  DISPLAY=$OTHER XKEYS_SERVER=$OTHER_PID xkeys click:321,123
  [ "$(pointer_of "$OTHER")" = 321,123 ] || no "a click allowed does not move the pointer"
}

check "a capture with KEYS and THEN, its file and its image in /tmp" normal_in_tmp
check "a capture with KEYS and THEN, its file and its image outside /tmp" normal_elsewhere
check "a capture interrupted leaves nothing behind" interrupted
check "a display in use: its folder is left exactly as it was" used_display
check "no bubblewrap: stopped before Weston" no_bwrap
check "bubblewrap refused by the system: stopped before Weston" bwrap_refused
check "a sandbox that isolates nothing: stopped before Weston" bwrap_isolates_nothing
check "no display: neither the app nor a key" no_display
check "a display of a server that is not Weston's: no app" not_its_child
check "the display of someone else: neither the app nor a key" someone_elses
check "xkeys.py types only into the nested server" keys_elsewhere

[ "$failures" -eq 0 ] || { echo "$failures failed"; exit 1; }
echo "all passed"
