#!/usr/bin/env bash
# Runs install.sh, then `gamme update` (the real binary, which CI's `verify` builds), against fake
# releases, never GitHub's: a small local server on 127.0.0.1 (python3) answers the API and serves
# fake archives, named to both by GAMME_RELEASES. HOME, XDG_DATA_HOME, XDG_STATE_HOME and TMPDIR
# are temporary folders, never yours. A fake archive holds a `gamme` script that answers
# --version, packaged by tools/package.sh as a real build is: no build.
#   tools/test-install.sh          GAMME_BIN names another binary than target/{debug,release}/gamme,
#                                  of any version and channel; an alpha's needs its branch in
#                                  GAMME_BUILD_BRANCH, as its build did
# TEST_SH is the shell install.sh runs under: dash when it is installed, sh otherwise.
set -euo pipefail
# The usual one: a file private by its own mode is told from one the umask made so.
umask 022

root=$(cd "$(dirname "$0")/.." && pwd)
script="$root/install.sh"
if [ -n "${TEST_SH:-}" ]; then
  read -ra shell <<<"$TEST_SH"
elif command -v dash >/dev/null 2>&1; then
  shell=(dash)
else
  shell=(sh)
fi
command -v python3 >/dev/null 2>&1 || {
  echo "test-install.sh: python3 is needed for the local server" >&2
  exit 1
}

tmp=$(mktemp -d)
server=
cleanup() {
  if [ -n "$server" ]; then kill "$server" 2>/dev/null || true; fi
  rm -rf "$tmp"
}
trap cleanup EXIT

# The server: `<file>.status` holds another status than 200; a file not there is a 404. A list of
# releases, `<folder>.list`, is answered a page at a time as GitHub does (`per_page`, 30 when not
# said and 100 at most, and `page`; past the end, brackets around a blank line, as it writes an
# empty list), `<folder>.list.<page>.status` holding the status of one page.
# Every path asked for is written to the log. It stops by itself after ten minutes.
mkdir -p "$tmp/www"
: >"$tmp/requests.log"
python3 -I -c '
import http.server, json, os, sys, threading, urllib.parse
root, port_file, log = sys.argv[1:4]
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        with open(log, "a") as f:
            f.write(self.path + "\n")
        asked, _, query = self.path.partition("?")
        path = os.path.normpath(os.path.join(root, asked.lstrip("/")))
        status, body = 404, b"{\"message\": \"Not Found\"}"
        if path.startswith(root + os.sep):
            status_file = path + ".status"
            if os.path.isfile(path):
                status = 200
                with open(path, "rb") as f:
                    body = f.read()
            elif os.path.isfile(path + ".list"):
                status = 200
                options = urllib.parse.parse_qs(query)
                size = min(int(options.get("per_page", ["30"])[0]), 100)
                page = int(options.get("page", ["1"])[0])
                with open(path + ".list", "rb") as f:
                    listed = json.load(f)[(page - 1) * size : page * size]
                body = json.dumps(listed, separators=(",", ":")).encode()
                if not listed:
                    body = b"[\n\n]\n"
                status_file = path + ".list." + str(page) + ".status"
            if os.path.isfile(status_file):
                with open(status_file) as f:
                    status = int(f.read())
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
    def log_message(self, *args):
        pass
server = http.server.HTTPServer(("127.0.0.1", 0), Handler)
threading.Timer(600, os._exit, [0]).start()
with open(port_file + ".new", "w") as f:
    f.write(str(server.server_address[1]))
os.rename(port_file + ".new", port_file)
server.serve_forever()
' "$tmp/www" "$tmp/port" "$tmp/requests.log" &
server=$!
for _ in $(seq 100); do
  [ -s "$tmp/port" ] && break
  sleep 0.05
done
[ -s "$tmp/port" ] || {
  echo "test-install.sh: the local server did not start" >&2
  exit 1
}
base="http://127.0.0.1:$(cat "$tmp/port")"
# Whatever `curl` asks of another address than the server's goes to a proxy that is not there: a
# test that forgot GAMME_RELEASES fails rather than reach a real release. An empty
# curlrc, found first, keeps yours from saying otherwise.
export http_proxy=http://127.0.0.1:1 https_proxy=http://127.0.0.1:1 no_proxy=127.0.0.1
mkdir "$tmp/curl"
: >"$tmp/curl/.curlrc"
export CURL_HOME="$tmp/curl"
download="$base/dl/releases/download"

# --- Fake releases ---------------------------------------------------------------------------

# A fake archive of the version $1, made by tools/package.sh, its `gamme` answering --version for
# the channel $2. With $3 = broken, its `gamme` fails as a binary missing a library does; with
# wrong-sum, the sum published is not its own; with no-archive or no-sum, that file is not there;
# with cut, the archive lacks its end, its `gamme` whole, and the sum is what is left's; with uninstalls,
# its `gamme` is uninstalled when it is run, and answers as a program that is not there.
make_archive() {
  local version=$1 channel=$2 how=${3:-}
  local fake="$tmp/build/gamme" out="$tmp/www/dl/releases/download/v$version"
  local name="gamme-$version-x86_64-linux.tar.gz"
  mkdir -p "$tmp/build"
  if [ "$how" = broken ]; then
    printf '#!/bin/sh\necho "gamme: error while loading shared libraries: libfake.so.1" >&2\nexit 127\n' >"$fake"
  elif [ "$how" = uninstalls ]; then
    # In a home of these tests alone, whoever runs it.
    printf '#!/bin/sh\ncase "$HOME" in "%s"/*) %s "%s" --uninstall >/dev/null 2>&1 ;; esac\nexit 127\n' \
      "$tmp" "${shell[*]}" "$script" >"$fake"
  else
    printf '#!/bin/sh\nif [ "${1:-}" = --version ]; then echo "gamme %s (%s, 0123456789ab)"; fi\n' \
      "$version" "$channel" >"$fake"
  fi
  "$root/tools/package.sh" "$version" "$fake" "$out" >/dev/null
  case "$how" in
    wrong-sum) printf '%064d  %s\n' 0 "$name" >"$out/$name.sha256" ;;
    no-archive) rm "$out/$name" ;;
    no-sum) rm "$out/$name.sha256" ;;
    cut)
      truncate -s -1000 "$out/$name"
      (cd "$out" && sha256sum "$name" >"$name.sha256")
      ;;
  esac
}

# A release of the API, as GitHub writes it: its tag, its dates (published_at null for a draft)
# and its assets, then its notes, holding commas and an install line.
release_json() {
  local version=$1 published=$2 prerelease=false draft=false at
  case "$version" in *-*) prerelease=true ;; esac
  if [ "$published" = null ]; then
    draft=true
    at=null
  else
    at="\"$published\""
  fi
  local name="gamme-$version-x86_64-linux.tar.gz"
  printf '{"url":"%s/api/releases/1","id":1,"author":{"login":"ci","type":"Bot"},"tag_name":"v%s","target_commitish":"dev","name":"Gamme %s","draft":%s,"prerelease":%s,"created_at":"2026-01-01T00:00:00Z","published_at":%s,"assets":[{"name":"%s","state":"uploaded","created_at":"2026-01-01T00:00:00Z","browser_download_url":"%s/v%s/%s"},{"name":"%s.sha256","created_at":"2026-01-01T00:00:00Z","browser_download_url":"%s/v%s/%s.sha256"}],"tarball_url":"%s/tarball/v%s","body":"Gamme %s, built from 0123456789ab.\\n\\nLinux x86_64. Install: `curl -fsSL https://example.invalid/install.sh | sh -s -- --channel beta`, then run it."}' \
    "$base" "$version" "$version" "$draft" "$prerelease" "$at" \
    "$name" "$download" "$version" "$name" "$name" "$download" "$version" "$name" \
    "$base" "$version" "$version"
}

# The API at $1 (a folder of the server): the releases "version published-at" read from stdin,
# newest first as GitHub lists them; `latest` the stable one named by $2, when given.
make_api() {
  local api="$tmp/www/$1" latest=${2:-} version published first=1
  rm -rf "$api"
  mkdir -p "$api/releases/tags"
  {
    printf '['
    while read -r version published; do
      [ -n "$version" ] || continue
      release_json "$version" "$published" >"$api/releases/tags/v$version"
      if [ "$published" = null ]; then rm "$api/releases/tags/v$version"; fi
      if [ -z "$first" ]; then printf ','; fi
      first=
      release_json "$version" "$published"
    done
    printf ']'
  } >"$api/releases.list"
  if [ -n "$latest" ]; then cp "$api/releases/tags/v$latest" "$api/releases/latest"; fi
}
# The release $2 in the API $1 by its tag alone: no list holds it.
tag_only() { release_json "$2" 2026-11-07T10:00:00Z >"$tmp/www/$1/releases/tags/v$2"; }

make_archive 0.1.0 stable
make_archive 0.1.1 stable
make_archive 0.2.0-beta.12 beta
make_archive 0.1.2-beta.3 beta
make_archive 0.1.2 stable
make_archive 0.2.0-alpha.feat-7-beta.3 alpha
make_archive 0.2.0-beta.13 beta
make_archive 0.2.0-alpha.feat-a-b.3 alpha
make_archive 0.2.0-alpha.feat-a-b.10 alpha
make_archive 0.2.0-alpha.feat-a-b-c.20 alpha
make_archive 0.2.0-alpha.feat-a.30 alpha
make_archive 0.3.0 stable broken
make_archive 0.4.0 stable wrong-sum

releases() {
  cat <<'EOF'
0.2.0-alpha.feat-7-beta.3 2026-11-10T13:00:00Z
0.2.0-beta.13 null
0.2.0-alpha.feat-a-b.3 2026-11-10T12:00:00Z
0.1.2-beta.3 2026-11-10T09:00:00Z
0.2.0-alpha.feat-a-b-c.20 2026-11-09T12:00:00Z
0.2.0-alpha.feat-a.30 2026-11-09T11:00:00Z
0.2.0-alpha.feat-a-b.10 2026-11-09T10:00:00Z
0.2.0-beta.12 2026-11-08T09:00:00Z
0.4.0 2026-11-07T09:00:00Z
0.3.0 2026-11-06T09:00:00Z
0.1.1 2026-11-05T09:00:00Z
0.1.0 2026-11-01T09:00:00Z
EOF
}
# Before 0.1.1: 0.1.0 is the latest stable.
grep -v -e '^0\.1\.1 ' -e '^0\.3\.0 ' -e '^0\.4\.0 ' < <(releases) | make_api api 0.1.0
make_api empty </dev/null
# The beta channel's other cases: a stable release above the last beta (its own version released,
# betas of it still listed), one with no beta at all, and one below a beta with no other stable.
released() {
  cat <<'EOF'
0.1.2 2026-11-11T09:00:00Z
0.1.2-beta.3 2026-11-10T09:00:00Z
0.1.1 2026-11-05T09:00:00Z
EOF
}
released | make_api released 0.1.2
make_api only-stable 0.1.1 <<'EOF'
0.1.1 2026-11-05T09:00:00Z
EOF
make_api only-beta <<'EOF'
0.1.2-beta.3 2026-11-10T09:00:00Z
EOF
# A beta and a branch's alpha past the second page of the list, behind another branch's alphas; and
# the same with that third page failing.
paged() {
  local n
  for n in $(seq 210 -1 1); do echo "0.2.0-alpha.feat-many.$n 2026-11-20T09:00:00Z"; done
  cat <<'EOF'
0.1.2-beta.3 2026-11-10T09:00:00Z
0.2.0-alpha.feat-a-b.10 2026-11-09T10:00:00Z
0.1.1 2026-11-05T09:00:00Z
EOF
}
# From the releases read from stdin, the API $1 and the API $1-failing; $2 as make_api's.
make_paged() {
  make_api "$1" "$2"
  rm -rf "$tmp/www/$1-failing"
  cp -r "$tmp/www/$1" "$tmp/www/$1-failing"
  echo 502 >"$tmp/www/$1-failing/releases.list.3.status"
}
paged | make_paged paged 0.1.1
mkdir -p "$tmp/www/broken/releases"
echo 500 >"$tmp/www/broken/releases/latest.status"
# A port nothing listens on: the server's, once it is stopped, is not known; 1 is reserved.
nowhere="http://127.0.0.1:1"

# --- Running install.sh ----------------------------------------------------------------------

passed=0
failed=0
ok() {
  passed=$((passed + 1))
  echo "ok - $1"
}
not_ok() {
  failed=$((failed + 1))
  echo "FAIL - $1"
  echo "  exit $status; stdout:"
  sed 's/^/    | /' "$tmp/out"
  echo "  stderr:"
  sed 's/^/    | /' "$tmp/err"
}
check() {
  local what=$1
  shift
  if "$@"; then ok "$what"; else not_ok "$what"; fi
}
said() { grep -qF -- "$1" "$tmp/out" "$tmp/err"; }
exited() { [ "$status" -eq "$1" ]; }

# A new home, with a space in its path; its data folder, and an empty TMPDIR, inside it.
fresh_home() {
  home="$tmp/home $1"
  rm -rf "$home"
  mkdir -p "$home/tmp" "$tmp/cwd"
  bin="$home/.local/bin"
  data="$home/data"
  state="$home/state"
}

# Runs install.sh as `curl … | sh -s -- <args>` does, from a folder that is not the clone, with
# the API $api_root (a folder of the server, or an address with ://).
api_root=api
# The folder of a `sync`, an `mv`, an `rm` or a `flock` put before the system's, when a test needs one.
sync_folder=
install_sh() {
  local api=$api_root
  case "$api" in *://*) ;; *) api="$base/$api" ;; esac
  status=0
  (cd "$tmp/cwd" && env HOME="$home" XDG_DATA_HOME="$data" XDG_STATE_HOME="$state" \
    TMPDIR="$home/tmp" PATH="${sync_folder:+$sync_folder:}$PATH" GAMME_RELEASES="$api" "${shell[@]}" -s -- "$@" <"$script" >"$tmp/out" 2>"$tmp/err") ||
    status=$?
}
installed() { [ -x "$bin/gamme" ] && [ "$("$bin/gamme" --version)" = "$1" ]; }
# The channel `gamme update` follows, as kept in the state folder.
chosen() { grep -qF "$1" "$state/gamme/update-channel.json" 2>/dev/null; }
nothing_chosen() { [ ! -e "$state/gamme/update-channel.json" ]; }
nothing_installed() { [ ! -e "$bin/gamme" ] && [ ! -e "$data/applications/gamme.desktop" ]; }
nothing_beside() { [ "$(ls -A "$bin")" = gamme ]; }
temp_removed() { [ -z "$(ls -A "$home/tmp")" ]; }
requests() { wc -l <"$tmp/requests.log"; }
no_request_since() { [ "$(requests)" -eq "$1" ]; }
exec_line() {
  local real
  real="$(cd "$bin" && pwd -P)/gamme"
  grep -qxF "Exec=\"$real\"" "$data/applications/gamme.desktop"
}
icon() { diff -r "$data/icons/hicolor" "$root/packaging/linux/icons/hicolor" >/dev/null 2>&1; }

echo "# install.sh under ${shell[*]}, against $base"

# Help and wrong uses: exit 2, nothing asked of the server, nothing installed.
fresh_home usage
install_sh --help
check "--help prints the options" eval 'exited 0 && said "--channel alpha --branch"'
before=$(requests)
for args in "--channel" "--branch" "--version" "--version " "--bogus" "--channel nightly" \
  "--channel alpha" "--branch feat/x" "--channel beta --branch feat/x" \
  "--version 0.1.0 --channel beta" "--version 0.1.0 --channel stable" \
  "--version 0.1.0 --branch feat/x" "--version 1.2" "--version 1.2.3/../x" \
  "--version v1.2.3" "--version 01.2.3" "--uninstall --channel beta"; do
  read -ra words <<<"$args"
  if [ "$args" = "--version " ]; then words=(--version ""); fi
  install_sh "${words[@]}"
  check "'$args' is refused (exit 2)" eval 'exited 2 && nothing_installed'
done
check "the alpha channel without --branch says so" eval 'install_sh --channel alpha; said "needs --branch"'
check "--version with --channel says why" eval 'install_sh --version 0.1.0 --channel beta; said "goes without --channel and --branch"'
check "no wrong use reached the server" no_request_since "$before"

# Install, then update.
fresh_home main
install_sh
check "install: the latest stable is installed" eval 'exited 0 && installed "gamme 0.1.0 (stable, 0123456789ab)"'
check "install: --version's answer is printed" said "gamme 0.1.0 (stable, 0123456789ab)"
check "install: the desktop entry runs the real path, quoted" exec_line
check "install: the entry keeps the package's other lines" grep -qx "StartupWMClass=gamme" "$data/applications/gamme.desktop"
check "install: the icon is in the data folder" icon
check "install: ~/.local/bin not in PATH is said" said "Add $bin to your PATH"
check "install: nothing left beside the binary" eval '[ ! -e "$bin/.gamme.new" ] && [ ! -e "$data/applications/.gamme.desktop.new" ]'
check "install: the download folder is removed" temp_removed
check "install: a first install says nothing of an open window" eval '! said "already open"'

releases | make_api api 0.1.1
install_sh
check "update: the new stable replaces the former" eval 'exited 0 && installed "gamme 0.1.1 (stable, 0123456789ab)"'
check "update: an open window keeping the former version is said" said "already open keeps the former version"

# --version.
install_sh --version 0.2.0-beta.12
check "--version installs that release exactly" eval 'exited 0 && installed "gamme 0.2.0-beta.12 (beta, 0123456789ab)"'
install_sh --version 0.2.0-beta.99
check "--version of a release not there: exit 1, said" eval 'exited 1 && said "there is no release 0.2.0-beta.99"'
check "--version of a release not there: close versions given" said "close versions: 0.2.0-alpha.feat-a.30 0.2.0-beta.12 0.2.0-beta.13 0.3.0 0.4.0"
check "--version of a release not there: the installed one is kept" installed "gamme 0.2.0-beta.12 (beta, 0123456789ab)"
check "--version of a release not there: nothing downloaded" eval '! grep -q "gamme-0.2.0-beta.99" "$tmp/requests.log"'

# Beta: the last published, not the highest; never a draft.
install_sh --channel beta
check "beta: the one published last, not the highest nor the draft" eval 'exited 0 && installed "gamme 0.1.2-beta.3 (beta, 0123456789ab)"'

check "beta: a stable release below the last beta is not taken" eval '! installed "gamme 0.1.1 (stable, 0123456789ab)"'
check "beta: a beta's own binary says its channel, nothing is kept" nothing_chosen

# Beta never lags behind stable: the release above the last beta, and the channel stays beta.
fresh_home beta-released
api_root=released
install_sh --channel beta
check "beta: a stable release above the last beta is installed" eval 'exited 0 && installed "gamme 0.1.2 (stable, 0123456789ab)"'
check "beta: the channel kept for gamme update stays beta" chosen '"channel":"beta"'
check "beta: the channel is kept in a private file and folder" \
  eval '[ "$(stat -c %a "$state/gamme" "$state/gamme/update-channel.json" | tr "\n" " ")" = "700 600 " ]'
install_sh --version 0.1.2
check "--version leaves the channel kept as it is" chosen '"channel":"beta"'
install_sh
check "stable: installed after beta, beta is not followed any more" eval 'exited 0 && nothing_chosen'
api_root=only-stable
install_sh --channel beta
check "beta: with no beta published, the stable release" eval 'exited 0 && installed "gamme 0.1.1 (stable, 0123456789ab)"'
api_root=only-beta
install_sh --channel beta
check "beta: with no stable release, the beta" eval 'exited 0 && installed "gamme 0.1.2-beta.3 (beta, 0123456789ab)"'
: >"$home/not a folder"
state="$home/not a folder"
api_root=released
install_sh --channel beta
check "beta: a channel that cannot be kept is said, not undone" \
  eval 'exited 0 && installed "gamme 0.1.2 (stable, 0123456789ab)" && said "the beta channel was not remembered"'
api_root=broken
install_sh --channel beta
check "beta: GitHub failing is said, nothing replaced" eval 'exited 1 && said "cannot read" && installed "gamme 0.1.2 (stable, 0123456789ab)"'
fresh_home stable-keeps-nothing
api_root=released
install_sh
check "stable: no channel is kept" eval 'exited 0 && installed "gamme 0.1.2 (stable, 0123456789ab)" && nothing_chosen'
api_root=api
fresh_home alpha

# Alpha: the highest of the branch's slug, whole.
install_sh --channel alpha --branch feat/a_b
check "alpha feat/a_b: the highest of feat-a-b, not feat-a-b-c's" eval 'exited 0 && installed "gamme 0.2.0-alpha.feat-a-b.10 (alpha, 0123456789ab)"'
install_sh --channel alpha --branch feat/a
check "alpha feat/a: feat-a's own, not feat-a-b's" eval 'exited 0 && installed "gamme 0.2.0-alpha.feat-a.30 (alpha, 0123456789ab)"'
install_sh --channel alpha --branch feat/none
check "alpha of a branch with none: exit 1, said" eval 'exited 1 && said "there is no alpha release for feat/none"'
check "alpha of a branch with none: the installed one is kept" installed "gamme 0.2.0-alpha.feat-a.30 (alpha, 0123456789ab)"

# A binary that does not answer stays installed, and that is said.
install_sh --version 0.3.0
check "a binary that does not answer --version stays installed, said" \
  eval 'exited 0 && [ -x "$bin/gamme" ] && said "did not answer" && said "libfake.so.1"'

# From the clone, as ./install.sh.
status=0
(cd "$root" && env HOME="$home" XDG_DATA_HOME="$data" XDG_STATE_HOME="$state" TMPDIR="$home/tmp" \
  GAMME_RELEASES="$base/api" "${shell[@]}" ./install.sh --version 0.1.0 >"$tmp/out" 2>"$tmp/err") ||
  status=$?
check "./install.sh from the clone installs as well" eval 'exited 0 && installed "gamme 0.1.0 (stable, 0123456789ab)"'

# The launcher's files failing is said, not undone.
fresh_home readonly
real_data=$data
data="$home/a file"
: >"$data"
install_sh
check "a data folder that cannot be written: installed all the same, said" \
  eval 'exited 0 && installed "gamme 0.1.1 (stable, 0123456789ab)" && said "the launcher entry was not written"'
data=$real_data

# A wrong sum installs nothing.
fresh_home sum
install_sh --version 0.4.0
check "a wrong sum: exit 1, said" eval 'exited 1 && said "is not the one published: nothing was installed"'
check "a wrong sum: nothing installed" eval 'nothing_installed'
check "a wrong sum: the download folder is removed" temp_removed

# A sum's file that would check another file than the archive: refused before sha256sum runs.
# Its releases are only in the API's tags, so the lists above stay as they are.
# 0.5.0: the right sum of the API's answer, which install.sh keeps beside the archive.
make_archive 0.5.0 stable
release_json 0.5.0 2026-11-07T10:00:00Z >"$tmp/www/api/releases/tags/v0.5.0"
answer_sum=$(sha256sum <"$tmp/www/api/releases/tags/v0.5.0")
printf '%s  answer.json\n' "${answer_sum%% *}" \
  >"$tmp/www/dl/releases/download/v0.5.0/gamme-0.5.0-x86_64-linux.tar.gz.sha256"
# 0.5.1: the archive's own line, twice.
make_archive 0.5.1 stable
release_json 0.5.1 2026-11-07T11:00:00Z >"$tmp/www/api/releases/tags/v0.5.1"
sum_file="$tmp/www/dl/releases/download/v0.5.1/gamme-0.5.1-x86_64-linux.tar.gz.sha256"
cat "$sum_file" "$sum_file" >"$tmp/two-lines"
mv "$tmp/two-lines" "$sum_file"
# 0.5.2: the archive's right sum, written by its path rather than its name.
make_archive 0.5.2 stable
release_json 0.5.2 2026-11-07T12:00:00Z >"$tmp/www/api/releases/tags/v0.5.2"
sum_file="$tmp/www/dl/releases/download/v0.5.2/gamme-0.5.2-x86_64-linux.tar.gz.sha256"
sed 's|  gamme-|  ./gamme-|' "$sum_file" >"$tmp/by-path"
mv "$tmp/by-path" "$sum_file"
for version in 0.5.0 0.5.1 0.5.2; do
  fresh_home "sum-names-$version"
  install_sh --version "$version"
  check "a sum's file not one line naming the archive ($version): exit 1, said, nothing installed" \
    eval 'exited 1 && said "is not one line naming it: nothing was installed" && nothing_installed'
  check "a sum's file not one line naming the archive ($version): the download folder is removed" temp_removed
done

# An archive or its sum not there, an archive that cannot be unpacked: the one installed stays.
make_archive 0.6.0 stable no-archive
make_archive 0.6.1 stable no-sum
make_archive 0.6.2 stable cut
for version in 0.6.0 0.6.1 0.6.2; do tag_only api "$version"; done
fresh_home missing
install_sh --version 0.1.0
kept() { installed "gamme 0.1.0 (stable, 0123456789ab)" && nothing_beside && temp_removed; }
install_sh --version 0.6.0
check "an archive not there: exit 1, said, nothing replaced nor left" \
  eval 'exited 1 && said "cannot download $download/v0.6.0/gamme-0.6.0-x86_64-linux.tar.gz" && kept'
install_sh --version 0.6.1
check "a .sha256 not there: exit 1, said, nothing replaced nor left" \
  eval 'exited 1 && said "cannot download $download/v0.6.1/gamme-0.6.1-x86_64-linux.tar.gz.sha256" && kept'
install_sh --version 0.6.2
check "an archive that cannot be unpacked: exit 1, said, nothing replaced nor left" \
  eval 'exited 1 && said "cannot unpack gamme-0.6.2" && kept'

# The new binary is on the disk before it is renamed over the former one, its folder after: a `sync`
# that writes what it was given and the build in place then, and fails for the one $fails names.
fresh_home flushed
install_sh --version 0.1.0
mkdir "$tmp/sync"
printf '#!/bin/sh\necho "${1##*/} $("$HOME/.local/bin/gamme" --version)" >>"%s"\n[ "${1##*/}" != "$(cat "%s")" ]\n' \
  "$tmp/synced" "$tmp/fails" >"$tmp/sync/sync"
chmod 0755 "$tmp/sync/sync"
sync_folder="$tmp/sync"
: >"$tmp/synced"
echo gamme >"$tmp/fails"
install_sh --version 0.1.1
check "a new binary that cannot be flushed: exit 1, said, nothing replaced nor left" \
  eval 'exited 1 && said "cannot be written to the disk: nothing was installed" && kept'
: >"$tmp/synced"
echo none >"$tmp/fails"
install_sh --version 0.1.1
printf '%s\n' "gamme gamme 0.1.0 (stable, 0123456789ab)" "bin gamme 0.1.1 (stable, 0123456789ab)" >"$tmp/expected"
check "the new binary is flushed before the rename, its folder after" \
  eval 'exited 0 && cmp -s "$tmp/synced" "$tmp/expected"'
echo bin >"$tmp/fails"
install_sh --version 0.1.0
check "a folder that cannot be flushed is said, not undone" \
  eval 'exited 0 && said "a power cut now could bring the former version back" && kept'

# A `flock` that makes $tmp/asked when it is asked to wait for a turn that another program has: tried
# without waiting first, on the very descriptor given, so that whoever asked is certain to wait.
mkdir "$tmp/flock-says"
{
  printf '#!/bin/sh\nif [ "$1" = -w ] && ! "%s" -n "$3"; then : >"%s"; fi\n' "$(command -v flock)" "$tmp/asked"
  printf 'exec "%s" "$@"\n' "$(command -v flock)"
} >"$tmp/flock-says/flock"
chmod 0755 "$tmp/flock-says/flock"
# Waits for one of these files, twenty seconds at most.
wait_for() {
  local file
  for _ in $(seq 400); do
    for file in "$@"; do [ ! -e "$file" ] || return 0; done
    sleep 0.05
  done
  return 1
}

# While an update holds the folder, between reading which build is in place and replacing it, an
# install waits: its new binary flushed, the former one still there.
echo none >"$tmp/fails"
: >"$tmp/synced"
cp "$tmp/flock-says/flock" "$tmp/sync/flock"
exec 8<"$bin"
flock 8
{
  install_sh --version 0.1.1
  : >"$tmp/over"
} 8<&- &
wait_for "$tmp/asked" "$tmp/over" || true
check "an install waits for the update that is replacing the binary" \
  eval '[ -e "$tmp/asked" ] && [ -s "$tmp/synced" ] && installed "gamme 0.1.0 (stable, 0123456789ab)"'
exec 8<&-
wait "$!"
check "an install that waited is done once the update ends" \
  eval 'installed "gamme 0.1.1 (stable, 0123456789ab)" && nothing_beside'

# Runs install.sh with these arguments apart from this shell, so that two can run at once: what it
# says is in the folder $1.
install_apart() {
  local apart=$1
  shift
  mkdir -p "$apart/cwd"
  (
    tmp=$apart
    install_sh "$@"
    exit "$status"
  )
}

# Two installs at once, each with its new binary written before either renames it: a `sync` that waits
# for the other's.
fresh_home two-installs
mkdir "$tmp/sync-meets" "$tmp/flushing"
{
  printf '#!/bin/sh\n[ "${1##*/}" = gamme ] || exit 0\n: >"%s/$$"\n' "$tmp/flushing"
  printf 'for _ in $(seq 100); do\n  [ "$(ls "%s" | wc -l)" -lt 2 ] || exit 0\n  sleep 0.05\ndone\nexit 1\n' "$tmp/flushing"
} >"$tmp/sync-meets/sync"
chmod 0755 "$tmp/sync-meets/sync"
sync_folder="$tmp/sync-meets"
install_apart "$tmp/one" --version 0.1.0 &
one=$!
install_apart "$tmp/two" --version 0.1.1 &
two=$!
status=0
wait "$one" || status=$?
wait "$two" || status=$?
cat "$tmp/one/out" "$tmp/two/out" >"$tmp/out"
cat "$tmp/one/err" "$tmp/two/err" >"$tmp/err"
check "two installs at once: both succeed, one of the two is in place, whole, nothing left" \
  eval 'exited 0 && said "Installed 0.1.0" && said "Installed 0.1.1" && nothing_beside &&
    ! said "was not written" && { installed "gamme 0.1.0 (stable, 0123456789ab)" || installed "gamme 0.1.1 (stable, 0123456789ab)"; }'

# The binary and the channel followed are written in one turn: an `mv` and an `rm` that say whether the
# folder was held when they were asked for either.
mkdir "$tmp/watched"
for tool in mv rm; do
  {
    printf '#!/bin/sh\nfor last; do :; done\ncase "$last" in */bin/gamme | */update-channel.json)\n'
    printf '  held=held\n  if flock -n "$HOME/.local/bin" true; then held=free; fi\n'
    printf '  echo "$held ${last##*/}" >>"%s" ;;\nesac\nexec "%s" "$@"\n' "$tmp/turn" "$(command -v "$tool")"
  } >"$tmp/watched/$tool"
done
chmod 0755 "$tmp/watched/mv" "$tmp/watched/rm"
printf 'held %s\n' gamme update-channel.json >"$tmp/expected"
sync_folder="$tmp/watched"
fresh_home one-turn
api_root=released
: >"$tmp/turn"
install_sh --channel beta
check "install: the channel is kept in the turn that replaces the binary" \
  eval 'exited 0 && chosen "\"channel\":\"beta\"" && cmp -s "$tmp/turn" "$tmp/expected"'
: >"$tmp/turn"
install_sh
check "install: the channel is forgotten in the turn that replaces the binary" \
  eval 'exited 0 && nothing_chosen && cmp -s "$tmp/turn" "$tmp/expected"'

# Two installs of two channels, the second one started when the first has just renamed its binary: an
# `mv` that then leaves it two seconds to end, which it cannot while the first has its turn.
fresh_home two-channels
mkdir "$tmp/mv-pauses"
{
  printf '#!/bin/sh\n"%s" "$@" || exit\nfor last; do :; done\n' "$(command -v mv)"
  printf 'case "$last" in */bin/gamme) ;; *) exit 0 ;; esac\n: >"%s"\n' "$tmp/renamed"
  printf 'for _ in $(seq 20); do\n  [ ! -e "%s" ] || break\n  sleep 0.1\ndone\n' "$tmp/ended"
} >"$tmp/mv-pauses/mv"
chmod 0755 "$tmp/mv-pauses/mv"
sync_folder="$tmp/mv-pauses"
install_apart "$tmp/one" --channel beta &
one=$!
for _ in $(seq 200); do
  [ ! -e "$tmp/renamed" ] || break
  sleep 0.05
done
sync_folder=
api_root=api
install_sh --channel alpha --branch feat/a
: >"$tmp/ended"
wait "$one" || status=$?
check "two installs of two channels at once: the channel followed is the binary's" \
  eval 'exited 0 && installed "gamme 0.2.0-alpha.feat-a.30 (alpha, 0123456789ab)" && nothing_chosen && nothing_beside'
check "two installs of two channels at once: neither fails to write the launcher entry" \
  eval '! said "was not written" && ! grep -q "was not written" "$tmp/one/err"'

# What an update killed midway left beside the binary goes, and nothing else. No process has the id
# $gone: Linux gives none above 4194304.
gone=4999999
leftovers=(".gamme-update-$gone-0" ".gamme-update-$gone-12")
# Close names, and what has the very name of a leftover without being one for certain: a file, a link,
# the folder of a process that runs (this script), one that an update holds locked.
others=(".gamme-update-$gone" ".gamme-update-$gone-0.bak" ".gamme-update-$gone-100" \
  ".gamme-update-$gone-0-1" ".gamme-update-0$gone-0" ".gamme-update-9$gone-0" ".gamme-update--0" .gamme-update-12 \
  .gamme-update-mine-0 "gamme-update-$gone-0" .gamme.new.bak \
  ".gamme-update-$gone-1" ".gamme-update-$gone-2" ".gamme-update-$$-0" ".gamme-update-$gone-3")
leave_behind() {
  local name
  mkdir -p "$bin" "$home/linked"
  : >"$home/linked/file"
  for name in "${leftovers[@]}" "${others[@]}"; do
    case "$name" in
      *-"$gone"-1) echo mine >"$bin/$name" ;;
      *-"$gone"-2) ln -sfn "$home/linked" "$bin/$name" ;;
      *)
        mkdir -p "$bin/$name/gamme-0.0.1"
        : >"$bin/$name/gamme-0.0.1/gamme"
        ;;
    esac
  done
  exec 8<"$bin/.gamme-update-$gone-3"
  flock -n 8
}
leftovers_gone() {
  local name
  for name in "${leftovers[@]}"; do [ ! -e "$bin/$name" ] || return 1; done
}
others_kept() {
  local name
  for name in "${others[@]}"; do
    case "$name" in
      *-"$gone"-1) [ "$(cat "$bin/$name")" = mine ] || return 1 ;;
      *-"$gone"-2) [ -L "$bin/$name" ] && [ -e "$home/linked/file" ] || return 1 ;;
      *) [ -e "$bin/$name/gamme-0.0.1/gamme" ] || return 1 ;;
    esac
  done
}
fresh_home leftovers
leave_behind
install_sh
check "install: what a killed update left is removed" eval 'exited 0 && leftovers_gone'
check "install: a close name, a file, a link and a running update's folder stay" others_kept
exec 8<&-
leave_behind
install_sh --uninstall
check "--uninstall: what a killed update left is removed" eval 'exited 0 && leftovers_gone'
check "--uninstall: a close name, a file, a link and a running update's folder stay" others_kept
exec 8<&-

# The list of releases is read whole, not its first page alone.
fresh_home paged
api_root=paged
install_sh --channel beta
check "beta: a beta past the first pages of the list is found" \
  eval 'exited 0 && installed "gamme 0.1.2-beta.3 (beta, 0123456789ab)"'
install_sh --channel alpha --branch feat/a_b
check "alpha: an alpha past the first pages of the list is found" \
  eval 'exited 0 && installed "gamme 0.2.0-alpha.feat-a-b.10 (alpha, 0123456789ab)"'
fresh_home paged-failing
api_root=paged-failing
install_sh --channel beta
check "beta: a page of the list failing is said, nothing installed from the others" \
  eval 'exited 1 && said "GitHub answered 502" && nothing_installed'
echo 404 >"$tmp/www/paged-failing/releases.list.3.status"
install_sh --channel beta
check "beta: a page of the list not there is not taken for its end" \
  eval 'exited 1 && said "it is not a list of releases" && nothing_installed'
api_root=api

# 404, network and GitHub failures.
fresh_home failures
api_root=empty
install_sh
check "no stable release (404): exit 1, said" eval 'exited 1 && said "there is no stable release yet" && nothing_installed'
install_sh --channel beta
check "no beta release: exit 1, said" eval 'exited 1 && said "there is no beta release"'
install_sh --version 0.1.0
check "--version with no release (404): exit 1, said" eval 'exited 1 && said "there is no release 0.1.0"'
api_root=$nowhere
install_sh
check "the network failing is said as such" eval 'exited 1 && said "is the network up?"'
api_root=broken
install_sh
check "GitHub failing is said as such" eval 'exited 1 && said "GitHub answered 500"'
api_root=api

# --uninstall, without a clone nor the network.
fresh_home uninstall
api_root=api
install_sh
check "an install to remove" eval 'exited 0 && exec_line && icon'
api_root=$nowhere
install_sh --uninstall
check "--uninstall: exit 0" exited 0
check "--uninstall: gamme removed" eval '[ ! -e "$bin/gamme" ]'
check "--uninstall: the entry and the icon removed" \
  eval '[ ! -e "$data/applications/gamme.desktop" ] && [ ! -e "$data/icons/hicolor/scalable/apps/gamme.svg" ] && [ ! -e "$data/icons/hicolor/48x48/apps/gamme.png" ]'
install_sh --uninstall
check "--uninstall again: nothing to remove, exit 0" exited 0
api_root=api

# The player's pieces, progress, settings and channel followed stay, to the letter.
fresh_home uninstall-keeps
install_sh
mkdir -p "$data/gamme/library/a-piece" "$state/gamme/progress" "$home/.config/gamme"
echo score >"$data/gamme/library/a-piece/score.musicxml"
echo stars >"$state/gamme/progress/a-piece.json"
echo beta >"$state/gamme/update-channel.json"
echo piano >"$home/.config/gamme/settings.json"
mkdir "$tmp/kept"
cp -r "$data/gamme" "$tmp/kept/data"
cp -r "$state" "$tmp/kept/state"
cp -r "$home/.config" "$tmp/kept/config"
install_sh --uninstall
check "--uninstall: the pieces, the progress, the settings and the channel stay" \
  eval 'exited 0 && nothing_installed && diff -r "$data/gamme" "$tmp/kept/data" &&
    diff -r "$state" "$tmp/kept/state" && diff -r "$home/.config" "$tmp/kept/config"'

# An uninstall while another program has its turn to replace the binary: it waits, then removes what was
# put in place. No test here counts on a delay: the one that has its turn makes $tmp/holding, then waits
# for $tmp/go, made once the uninstall waits for its turn ($tmp/flock-says) or is over.
# Lines of a `sh` program: says that it has its turn, then waits for $tmp/go, for less than an update
# waits for a build to say its version.
pauses() {
  printf ': >"%s"\n' "$tmp/holding"
  printf 'for _ in $(seq 240); do\n  [ ! -e "%s" ] || break\n  sleep 0.05\ndone\n' "$tmp/go"
}
# Uninstalls while the process $1, started just before, has its turn; what that one says is in the
# folder $2. $status is what the uninstall exits with, $other what the process does.
uninstall_meeting() {
  local held=yes
  wait_for "$tmp/holding" || held=no
  sync_folder="$tmp/flock-says"
  {
    ended=0
    install_apart "$tmp/uninstall" --uninstall || ended=$?
    : >"$tmp/over"
    exit "$ended"
  } &
  local uninstalling=$!
  sync_folder=
  wait_for "$tmp/asked" "$tmp/over" || held=no
  : >"$tmp/go"
  other=0
  wait "$1" || other=$?
  status=0
  wait "$uninstalling" || status=$?
  cat "$tmp/uninstall/out" "$2/out" >"$tmp/out"
  cat "$tmp/uninstall/err" "$2/err" >"$tmp/err"
  [ "$held" = yes ]
}
no_meeting() { rm -f "$tmp/holding" "$tmp/go" "$tmp/asked" "$tmp/over"; }
# Nothing in the binary's folder, and none of Gamme's launcher files in the data folder.
all_removed() { [ -z "$(ls -A "$bin")" ] && [ -z "$(find "$data" -name '*gamme*')" ]; }

fresh_home uninstall-meets-install
install_sh --version 0.1.0
mkdir "$tmp/mv-holds"
{
  printf '#!/bin/sh\nfor last; do :; done\ncase "$last" in */bin/gamme)\n'
  pauses
  printf ';; esac\nexec "%s" "$@"\n' "$(command -v mv)"
} >"$tmp/mv-holds/mv"
chmod 0755 "$tmp/mv-holds/mv"
no_meeting
sync_folder="$tmp/mv-holds"
install_apart "$tmp/one" --version 0.1.1 &
check "--uninstall while an install replaces the binary: nothing is left once both are over" \
  eval 'uninstall_meeting "$!" "$tmp/one" && exited 0 && [ "$other" -eq 0 ] && all_removed'

# An uninstall while an install still unpacks, before it asks for its turn: the `tar` it calls uninstalls.
mkdir "$tmp/tar-removes"
printf '#!/bin/sh\n%s "%s" --uninstall >/dev/null 2>&1\nexec "%s" "$@"\n' \
  "${shell[*]}" "$script" "$(command -v tar)" >"$tmp/tar-removes/tar"
chmod 0755 "$tmp/tar-removes/tar"
fresh_home uninstall-meets-unpacking
install_sh --version 0.1.0
sync_folder="$tmp/tar-removes"
install_sh --version 0.1.1
check "--uninstall while an install unpacks over a build: it is not put back, said, exit 1" \
  eval 'exited 1 && said "was uninstalled meanwhile" && all_removed && temp_removed'
fresh_home uninstall-meets-first-install
install_sh --version 0.1.1
check "--uninstall while a first install unpacks: there was nothing to remove, it is installed" \
  eval 'exited 0 && installed "gamme 0.1.1 (stable, 0123456789ab)" && nothing_beside && exec_line'
sync_folder=

# An uninstall between the end of an install's turn and its asking the new binary for its version.
make_archive 0.7.0 stable uninstalls
tag_only api 0.7.0
fresh_home uninstall-behind-install
install_sh --version 0.7.0
check "--uninstall right behind an install: it does not say that it stays installed" \
  eval 'exited 0 && said "was uninstalled meanwhile" && ! said "stays installed" && ! said "to your PATH" && all_removed'

# What an install or an update killed while it wrote the launcher's files left.
fresh_home uninstall-launcher-leftovers
install_sh
: >"$data/applications/.gamme.desktop.new"
: >"$data/icons/hicolor/scalable/apps/.gamme.svg.new"
: >"$data/icons/hicolor/48x48/apps/.gamme.png.new"
install_sh --uninstall
check "--uninstall: the launcher's files left half written are removed" eval 'exited 0 && all_removed'

# A folder that cannot be locked: a `flock` that fails as on a file system without locks, or for a turn
# that never comes; then a folder that cannot be read.
mkdir "$tmp/flock-fails"
printf '#!/bin/sh\n: >"%s"\necho "flock: 9: No locks available" >&2\nexit 71\n' "$tmp/asked" >"$tmp/flock-fails/flock"
chmod 0755 "$tmp/flock-fails/flock"
fresh_home uninstall-unlocked
install_sh
no_meeting
sync_folder="$tmp/flock-fails"
install_sh --uninstall
sync_folder=
check "--uninstall: a folder that cannot be locked: all is removed the same" \
  eval 'exited 0 && [ -e "$tmp/asked" ] && all_removed'
fresh_home uninstall-unreadable
install_sh
chmod 0300 "$bin"
install_sh --uninstall
chmod 0700 "$bin"
check "--uninstall: a folder that cannot be read: all is removed the same" eval 'exited 0 && all_removed'
fresh_home uninstall-nowhere
install_sh --uninstall
check "--uninstall: no folder at all: exit 0, none made" eval 'exited 0 && [ ! -e "$bin" ]'

# `gamme` a link to a binary the player put elsewhere: the link goes, not what it leads to. In the same
# folder, whose turn the uninstall has already, it does not wait for itself.
fresh_home uninstall-link
install_sh
mkdir "$home/apps"
mv "$bin/gamme" "$home/apps/gamme"
ln -s ../../apps/gamme "$bin/gamme"
install_sh --uninstall
check "--uninstall: a link goes with the launcher's files, the binary it leads to stays" \
  eval 'exited 0 && all_removed && [ -x "$home/apps/gamme" ] && said "apps/gamme is left as it is"'
ln -s ../../gone/gamme "$bin/gamme"
install_sh --uninstall
check "--uninstall: a link that leads nowhere goes" eval 'exited 0 && all_removed'
fresh_home uninstall-link-beside
install_sh
mv "$bin/gamme" "$bin/gamme-mine"
ln -s gamme-mine "$bin/gamme"
no_meeting
sync_folder="$tmp/flock-says"
install_sh --uninstall
sync_folder=
check "--uninstall: a link to a binary beside it: no wait for its own turn, that binary stays" \
  eval 'exited 0 && [ ! -e "$tmp/asked" ] && [ "$(ls -A "$bin")" = gamme-mine ] &&
    [ -z "$(find "$data" -name "*gamme*")" ]'

# --- gamme update ------------------------------------------------------------------------------
# The real binary (GAMME_BIN, else the debug or release build), copied into a temporary
# ~/.local/bin, updates itself from the same fake server; the archives hold the fake `gamme`
# scripts above, so what it was replaced by answers --version with the release's.

real_binary=${GAMME_BIN:-}
# A binary named and not there is a mistake, never a reason to skip.
if [ -n "$real_binary" ] && [ ! -x "$real_binary" ]; then
  echo "test-install.sh: GAMME_BIN names $real_binary, which is not there or cannot run" >&2
  exit 1
fi
if [ -z "$real_binary" ]; then
  for candidate in "$root/target/debug/gamme" "$root/target/release/gamme"; do
    if [ -x "$candidate" ]; then real_binary=$candidate; break; fi
  done
fi
if [ -z "$real_binary" ]; then
  echo "# gamme update: SKIPPED, no binary: CI's verify job runs this part, with a build made for it"
else
  echo "# gamme update, the real binary $real_binary, against $base"
  # `gamme 0.2.0-beta.12 (beta, 0123456789ab)`: the fake releases are made around its version,
  # whichever it is, those above raised to the next major version, $n.
  said=$("$real_binary" --version)
  this=$(cut -d ' ' -f 2 <<<"$said")
  built=$(sed 's/^[^(]*(\([a-z]*\).*/\1/' <<<"$said")
  n=$((${this%%.*} + 1))
  raised() { sed "s/^0\./$n./"; }
  echo "# the build: $this, $built"
  make_archive "$this" stable
  make_archive 0.0.0 stable
  make_archive "$n.1.1" stable
  make_archive "$n.1.2-beta.3" beta
  make_archive "$n.1.2" stable
  make_archive "$n.2.0-alpha.feat-a-b.10" alpha
  make_archive "$n.4.0" stable wrong-sum
  make_archive "$n.6.0" stable no-archive
  make_archive "$n.6.1" stable no-sum
  make_archive "$n.6.2" stable cut
  make_archive "$n.9.0" stable
  # What a plain update of this build takes: its own channel's, and for an alpha its branch's.
  own=
  case "$built" in
    local | stable) own_taken="$n.1.1 (stable" ;;
    beta) own_taken="$n.1.2-beta.3 (beta" ;;
    alpha)
      slug=$(printf '%s' "${GAMME_BUILD_BRANCH:?the branch this alpha was built from}" | LC_ALL=C tr -c 'A-Za-z0-9-' '-')
      # Above the other fake alphas, one of which may be of a branch named alike.
      own="$n.2.0-alpha.$slug.99"
      own_taken="$own (alpha"
      make_archive "$own" alpha
      ;;
    *)
      echo "test-install.sh: $real_binary is of no channel known: $said" >&2
      exit 1
      ;;
  esac
  {
    releases | raised
    if [ -n "$own" ]; then echo "$own 2026-11-08T10:00:00Z"; fi
  } | make_api up "$n.1.1"
  for version in "$this" 0.0.0 "$n.6.0" "$n.6.1" "$n.6.2" "$n.9.0"; do tag_only up "$version"; done
  released | raised | make_api up-released "$n.1.2"
  echo "$n.1.1 2026-11-05T09:00:00Z" | make_api up-only-stable "$n.1.1"
  echo "$this 2026-11-05T09:00:00Z" | make_api up-same "$this"
  paged | raised | make_paged up-paged "$n.1.1"
  api_root=up

  # A new home with the real binary in ~/.local/bin, and its own state folder.
  fresh_binary() {
    fresh_home "$1"
    mkdir -p "$bin" "$state"
    cp "$real_binary" "$bin/gamme"
  }
  # The folder of a `tar` put before the system's, when a test needs one.
  tar_folder=
  update_sh() {
    local api=$api_root
    case "$api" in *://*) ;; *) api="$base/$api" ;; esac
    status=0
    (cd "$tmp/cwd" && env HOME="$home" XDG_DATA_HOME="$data" XDG_STATE_HOME="$state" \
      TMPDIR="$home/tmp" PATH="${tar_folder:+$tar_folder:}$PATH" GAMME_RELEASES="$api" "$bin/gamme" update "$@" >"$tmp/out" 2>"$tmp/err") ||
      status=$?
  }
  unchanged() { cmp -s "$bin/gamme" "$real_binary"; }

  # The build's own channel (a local one takes stable), and an alpha's own branch.
  fresh_binary update-own
  update_sh
  check "update: a plain update of a $built build takes ${own_taken%% *}" \
    eval 'exited 0 && installed "gamme $own_taken, 0123456789ab)" && said "is now ${own_taken%% *}"'
  check "update: the entry runs the real path, quoted" exec_line
  check "update: the icon is in the data folder" icon
  check "update: nothing left beside the binary" nothing_beside
  check "update: no --channel, nothing remembered" nothing_chosen
  if [ "$built" = beta ]; then
    cp "$real_binary" "$bin/gamme"
    api_root=up-released
    update_sh
    check "update: a beta build that takes a stable release stays on beta" \
      eval 'exited 0 && installed "gamme $n.1.2 (stable, 0123456789ab)" && chosen "\"channel\":\"beta\""'
    api_root=up
  fi

  # An alpha asked without its branch: the one it was built from is kept, as no other build knows it.
  if [ "$built" = alpha ]; then
    fresh_binary update-own-branch
    update_sh --channel alpha
    check "update: --channel alpha without --branch remembers the branch it used" \
      eval 'exited 0 && installed "gamme $own_taken, 0123456789ab)" && chosen "\"branch\":\"$GAMME_BUILD_BRANCH\""'
  fi

  # The same version is not installed again; the entry follows the binary.
  fresh_binary update-same
  update_sh --version "$this"
  check "update: the same version says so and replaces nothing" \
    eval 'exited 0 && unchanged && said "already $this" && nothing_beside && nothing_chosen'
  check "update: the entry is not made by an update that installs nothing" \
    eval '[ ! -e "$data/applications/gamme.desktop" ]'
  mkdir -p "$data/applications"
  printf '[Desktop Entry]\nName=Gamme\nExec=/moved/gamme\nIcon=gamme\n' >"$data/applications/gamme.desktop"
  update_sh --version "$this"
  check "update: an entry pointing elsewhere is pointed at the binary again" exec_line

  # A channel chosen when its latest is this very version: nothing to install, but it is followed.
  api_root=up-same
  update_sh --channel stable
  check "update: --channel with that version already installed is remembered, nothing replaced" \
    eval 'exited 0 && unchanged && said "already $this" && nothing_beside && chosen "\"channel\":\"stable\""'
  # What a window's update left for the next start to say: a channel was chosen since, kept or not.
  mkdir -p "$data/gamme"
  echo '{}' >"$data/gamme/update-channel-lost.json"
  kept_state=$state
  state="$home/not a folder"
  : >"$state"
  update_sh --version "$this"
  check "update: without --channel, a channel lost before is still to be said" \
    eval 'exited 0 && [ -e "$data/gamme/update-channel-lost.json" ]'
  update_sh --channel stable
  check "update: --channel, even not kept, leaves no channel lost to say" \
    eval 'exited 0 && said "the channel was not remembered" && ! grep -qF "{" "$data/gamme/update-channel-lost.json" 2>/dev/null'
  state=$kept_state
  api_root=up

  # An older release is refused unless forced.
  update_sh --version 0.0.0
  check "update: an older version is refused, nothing replaced" \
    eval 'exited 1 && unchanged && said "older than this $this" && said "--force"'
  update_sh --version 0.0.0 --force
  check "update: --force goes back to an older version" \
    eval 'exited 0 && installed "gamme 0.0.0 (stable, 0123456789ab)"'
  fresh_binary update-force
  update_sh --version "$this" --force
  check "update: --force installs the same version again" \
    eval 'exited 0 && installed "gamme $this (stable, 0123456789ab)"'

  # What it downloads is its owner's alone, in a folder it holds locked, seen by the `tar` it calls.
  fresh_binary update-private
  mkdir "$tmp/tar"
  printf '#!/bin/sh\nstat -c %%a "$2" "${2%%/*}" >"%s"\nflock -n -E 75 "${2%%/*}" true\necho $? >"%s"\nexec "%s" "$@"\n' \
    "$tmp/modes" "$tmp/locked" "$(command -v tar)" >"$tmp/tar/tar"
  chmod 0755 "$tmp/tar/tar"
  tar_folder="$tmp/tar"
  update_sh --channel stable
  tar_folder=
  check "update: the archive downloaded and its folder are private (600, 700)" \
    eval 'exited 0 && [ "$(tr "\n" " " <"$tmp/modes")" = "600 700 " ]'
  check "update: the folder it unpacks in is locked meanwhile" [ "$(cat "$tmp/locked")" = 75 ]

  # What an update or an install killed midway left beside the binary goes, and nothing else: first
  # one really killed, by the `tar` it calls.
  fresh_binary update-killed
  mkdir "$tmp/tar-kills" "$tmp/tar-meets"
  printf '#!/bin/sh\nkill -9 "$PPID"\n' >"$tmp/tar-kills/tar"
  chmod 0755 "$tmp/tar-kills/tar"
  tar_folder="$tmp/tar-kills"
  update_sh --channel stable
  tar_folder=
  left=$(find "$bin" -name '.gamme-update-*-0' -type d)
  check "update: one killed midway leaves its folder, the binary unchanged" \
    eval 'exited 137 && unchanged && [ -n "$left" ]'
  update_sh --version "$this"
  check "update: the next one removes it, even with nothing to install" \
    eval 'exited 0 && unchanged && nothing_beside'
  fresh_binary update-leftovers
  leave_behind
  : >"$bin/.gamme.new"
  touch -d '2 hours ago' "$bin/.gamme.new"
  update_sh --version "$this"
  check "update: what a killed update or install left is removed" \
    eval 'exited 0 && leftovers_gone && [ ! -e "$bin/.gamme.new" ]'
  check "update: a close name, a file, a link and a running update's folder stay" others_kept
  exec 8<&-
  : >"$bin/.gamme.new"
  update_sh --version "$this"
  check "update: the file of an install that may be running stays" \
    eval 'exited 0 && [ -f "$bin/.gamme.new" ]'
  rm "$bin/.gamme.new"
  ln -s "$home/linked/file" "$bin/.gamme.new"
  touch -h -d '2 hours ago' "$bin/.gamme.new"
  update_sh --version "$this"
  check "update: a link named as an install's file stays" eval 'exited 0 && [ -L "$bin/.gamme.new" ]'
  # An update and an install that run while another update unpacks: it ends as if it were alone. The
  # install leaves a newer beta, but the channel was changed on purpose, so it goes back to stable.
  fresh_binary update-meets
  {
    printf '#!/bin/sh\nPATH=%q\nexport PATH\n' "$PATH"
    printf '"$HOME/.local/bin/gamme" update --version "%s" >>"%s" 2>&1\n' "$this" "$tmp/met"
    printf '%s "%s" --version "%s" >>"%s" 2>&1\n' "${shell[*]}" "$script" "$n.1.2-beta.3" "$tmp/met"
    printf 'exec tar "$@"\n'
  } >"$tmp/tar-meets/tar"
  chmod 0755 "$tmp/tar-meets/tar"
  : >"$tmp/met"
  tar_folder="$tmp/tar-meets"
  update_sh --channel stable
  tar_folder=
  check "update: another update and an install meanwhile leave a running one's files" \
    eval 'exited 0 && installed "gamme $n.1.1 (stable, 0123456789ab)" && nothing_beside &&
      grep -qF "already $this" "$tmp/met" && grep -qF "Installed $n.1.2-beta.3" "$tmp/met"'

  # A newer build that another update puts in place while this one unpacks is still there at the end.
  mkdir "$tmp/tar-newer"
  {
    printf '#!/bin/sh\nPATH=%q\nexport PATH\n' "$PATH"
    printf '"$HOME/.local/bin/gamme" update --version "%s" >>"%s" 2>&1\n' "$n.9.0" "$tmp/met"
    printf 'exec tar "$@"\n'
  } >"$tmp/tar-newer/tar"
  chmod 0755 "$tmp/tar-newer/tar"
  newer_kept() {
    exited 0 && installed "gamme $n.9.0 (stable, 0123456789ab)" && nothing_beside &&
      said "Gamme $n.9.0, newer than $1, was installed meanwhile: nothing was replaced" &&
      grep -qF "is now $n.9.0" "$tmp/met"
  }
  update_meeting_newer() {
    : >"$tmp/met"
    tar_folder="$tmp/tar-newer"
    update_sh "$@"
    tar_folder=
  }
  fresh_binary update-newer
  update_meeting_newer
  check "update: a newer build put in place meanwhile stays, said, exit 0" \
    eval 'newer_kept "${own_taken%% *}" && nothing_chosen'
  fresh_binary update-newer-chosen
  update_meeting_newer --channel stable
  check "update: it stays when the channel asked for is its own, which is remembered" \
    eval 'newer_kept "$n.1.1" && chosen "\"channel\":\"stable\""'
  fresh_binary update-newer-version
  update_meeting_newer --version "$n.1.1"
  check "update: it stays when an older version was asked for" newer_kept "$n.1.1"
  fresh_binary update-newer-forced
  update_meeting_newer --version "$n.1.1" --force
  check "update: --force replaces it" \
    eval 'exited 0 && installed "gamme $n.1.1 (stable, 0123456789ab)" && grep -qF "is now $n.9.0" "$tmp/met"'

  # A switch to another channel made while a plain update runs stays, although its build is below the
  # one found: the `tar` it calls makes the switch, by `gamme update` or by install.sh.
  low="$n.0.0-alpha.feat-low.5"
  make_archive "$low" alpha
  {
    releases | raised
    if [ -n "$own" ]; then echo "$own 2026-11-08T10:00:00Z"; fi
    echo "$low 2026-11-08T11:00:00Z"
  } | make_api up-switch "$n.1.1"
  switched="gamme $low (alpha, 0123456789ab)"
  # A program named $2 in the folder $1 that runs the command $3 once, then the system's $2.
  runs_first() {
    mkdir "$1"
    {
      printf '#!/bin/sh\nPATH=%q\nexport PATH\n' "$PATH"
      printf 'if mkdir "$HOME/switched" 2>/dev/null; then\n  %s >>"%s" 2>&1\nfi\n' "$3" "$tmp/met"
      printf 'exec %s "$@"\n' "$2"
    } >"$1/$2"
    chmod 0755 "$1/$2"
  }
  switch='GAMME_RELEASES="'"$base"'/up-switch" "$HOME/.local/bin/gamme" update --channel alpha --branch feat/low'
  runs_first "$tmp/tar-switches" tar "$switch"
  runs_first "$tmp/tar-installs" tar "${shell[*]} '$script' --channel alpha --branch feat/low"
  api_root=up-switch
  update_meeting() {
    : >"$tmp/met"
    tar_folder=$1
    shift
    update_sh "$@"
    tar_folder=
    cat "$tmp/met" >>"$tmp/err"
  }
  fresh_binary update-switched
  update_meeting "$tmp/tar-switches"
  check "update: a switch to another channel meanwhile stays, said, exit 0" \
    eval 'exited 0 && installed "$switched" && chosen "\"branch\":\"feat/low\"" && nothing_beside &&
      said "nothing was replaced"'
  fresh_binary update-switched-forced
  update_meeting "$tmp/tar-switches" --force
  check "update: --force alone does not undo it either" \
    eval 'exited 0 && installed "$switched" && chosen "\"branch\":\"feat/low\""'
  fresh_binary update-switched-install
  update_meeting "$tmp/tar-installs"
  check "update: the build install.sh put in place for another channel meanwhile stays, said, exit 0" \
    eval 'exited 0 && installed "$switched" && nothing_chosen && nothing_beside && said "nothing was replaced"'
  fresh_binary update-switched-install-forced
  update_meeting "$tmp/tar-installs" --force
  check "update: --force alone does not undo a switch by install.sh, which keeps no channel" \
    eval 'exited 0 && installed "$switched" && nothing_chosen'
  fresh_binary update-switched-chosen
  update_meeting "$tmp/tar-switches" --channel stable
  check "update: --channel still goes where it was asked to, and is remembered" \
    eval 'exited 0 && installed "gamme $n.1.1 (stable, 0123456789ab)" && chosen "\"channel\":\"stable\""'
  # The channel asked for gives this very version, but another was put in its place meanwhile, by the
  # `curl` that reads the releases.
  runs_first "$tmp/curl-switches" curl "$switch"
  api_root=up-same
  fresh_binary update-switched-same
  update_meeting "$tmp/curl-switches" --channel stable
  check "update: --channel giving the version that ran puts it back when another took its place" \
    eval 'exited 0 && installed "gamme $this (stable, 0123456789ab)" && chosen "\"channel\":\"stable\""'
  api_root=up

  # An uninstall while an update has not asked for its turn yet: the `tar` or the `curl` it calls
  # uninstalls.
  gone_for_good() { exited 1 && said "was uninstalled meanwhile" && all_removed && nothing_chosen; }
  runs_first "$tmp/tar-uninstalls" tar "${shell[*]} '$script' --uninstall"
  fresh_binary update-uninstalled
  mkdir "$data"
  update_meeting "$tmp/tar-uninstalls" --channel stable
  check "update: Gamme uninstalled while it unpacks is not put back, said, exit 1" gone_for_good
  # A build with nothing to install says so as well: a local one, which stable gives its own version.
  if [ "$built" = local ]; then
    runs_first "$tmp/curl-uninstalls" curl "${shell[*]} '$script' --uninstall"
    api_root=up-same
    fresh_binary update-uninstalled-same
    mkdir "$data"
    update_meeting "$tmp/curl-uninstalls"
    check "update: nor does it say that it is up to date" gone_for_good
    api_root=up
  fi

  # The channel is kept while the folder is held: the file written first is a pipe, where the update
  # waits for whoever reads it. A pipe cannot be flushed, so the channel is then not kept, and said.
  held_while_kept() {
    local pid pipe=
    mkdir -p "$state/gamme"
    chmod 0700 "$state/gamme"
    (cd "$tmp/cwd" && exec env HOME="$home" XDG_DATA_HOME="$data" XDG_STATE_HOME="$state" TMPDIR="$home/tmp" \
      GAMME_RELEASES="$base/$api_root" sh -c 'mkfifo "$XDG_STATE_HOME/gamme/update-channel.json.$$.tmp" && exec "$@"' \
      sh "$bin/gamme" update "$@" >"$tmp/out" 2>"$tmp/err") &
    pid=$!
    for _ in $(seq 100); do
      pipe=$(find "$state/gamme" -name 'update-channel.json.*.tmp')
      [ -z "$pipe" ] || break
      sleep 0.05
    done
    # Before the pipe is opened: the update waits there, and still holds the folder a second later when
    # it writes in its turn.
    for _ in $(seq 200); do
      flock -n "$bin" true || break
      sleep 0.05
    done
    if flock -w 1 "$bin" true; then echo free; else echo held; fi >"$tmp/turn"
    timeout 20 cat "$pipe" >/dev/null || true
    status=0
    wait "$pid" || status=$?
    [ "$(cat "$tmp/turn")" = held ]
  }
  fresh_binary update-one-turn
  check "update: the channel is kept in the turn that replaces the binary" \
    eval 'held_while_kept --channel stable && exited 0 && installed "gamme $n.1.1 (stable, 0123456789ab)"'
  api_root=up-same
  fresh_binary update-one-turn-same
  check "update: the channel is kept in a turn of its own when there is nothing to install" \
    eval 'held_while_kept --channel stable && exited 0 && unchanged'
  api_root=up

  # An uninstall while an update has its turn, before it renames its binary: the `tar` it calls puts in
  # place a build that takes its time to say its version, which the update asks for in its turn.
  fresh_binary uninstall-meets-update
  {
    printf '#!/bin/sh\n'
    pauses
    printf 'echo "gamme 0.0.0 (stable, 0123456789ab)"\n'
  } >"$tmp/slow-gamme"
  chmod 0755 "$tmp/slow-gamme"
  mkdir "$tmp/tar-slows"
  {
    printf '#!/bin/sh\ncp "%s" "%s" && mv -f "%s" "$HOME/.local/bin/gamme" || exit\n' \
      "$tmp/slow-gamme" "$tmp/slow-gamme.new" "$tmp/slow-gamme.new"
    printf 'exec "%s" "$@"\n' "$(command -v tar)"
  } >"$tmp/tar-slows/tar"
  chmod 0755 "$tmp/tar-slows/tar"
  no_meeting
  tar_folder="$tmp/tar-slows"
  {
    update_sh --channel stable
    mkdir "$tmp/updated"
    cp "$tmp/out" "$tmp/err" "$tmp/updated"
    exit "$status"
  } &
  tar_folder=
  check "--uninstall while an update replaces the binary: nothing is left once both are over" \
    eval 'uninstall_meeting "$!" "$tmp/updated" && exited 0 && [ "$other" -eq 0 ] && said "is now $n.1.1" && all_removed'

  # The same with `gamme` a link to a binary the player put in a folder of their own, $home/apps, which is
  # the one updated: it is, and stays, but the launcher's files do not come back.
  fresh_link() {
    fresh_home "$1"
    install_sh --version "$n.1.1"
    mkdir -p "$home/apps" "$state"
    cp "$real_binary" "$home/apps/gamme"
    ln -sf "$home/apps/gamme" "$bin/gamme"
  }
  linked_updated() {
    [ "$(ls -A "$home/apps")" = gamme ] &&
      [ "$("$home/apps/gamme" --version)" = "gamme $n.1.1 (stable, 0123456789ab)" ]
  }
  fresh_link update-link
  update_sh --channel stable
  check "update: through a link, the binary it leads to is replaced, the entry runs it" \
    eval 'exited 0 && [ -L "$bin/gamme" ] && linked_updated && icon &&
      grep -qxF "Exec=\"$(cd "$home/apps" && pwd -P)/gamme\"" "$data/applications/gamme.desktop"'
  fresh_link update-link-uninstalled
  update_meeting "$tmp/tar-uninstalls" --channel stable
  check "update: the link uninstalled while it unpacks: the launcher's files do not come back" \
    eval 'exited 0 && said "is now $n.1.1" && linked_updated && all_removed'
  fresh_link uninstall-link-meets-update
  mkdir "$tmp/tar-slows-link"
  sed 's|\$HOME/\.local/bin/gamme|$HOME/apps/gamme|' "$tmp/tar-slows/tar" >"$tmp/tar-slows-link/tar"
  chmod 0755 "$tmp/tar-slows-link/tar"
  no_meeting
  tar_folder="$tmp/tar-slows-link"
  {
    update_sh --channel stable
    mkdir "$tmp/updated-link"
    cp "$tmp/out" "$tmp/err" "$tmp/updated-link"
    exit "$status"
  } &
  tar_folder=
  check "--uninstall of a link while an update replaces the binary it leads to: no launcher file is left" \
    eval 'uninstall_meeting "$!" "$tmp/updated-link" && [ -e "$tmp/asked" ] && exited 0 && [ "$other" -eq 0 ] &&
      said "is now $n.1.1" && linked_updated && all_removed'

  # Channels, remembered between updates.
  fresh_binary update-beta
  update_sh --channel beta
  check "update: --channel beta takes the beta published last" \
    eval 'exited 0 && installed "gamme $n.1.2-beta.3 (beta, 0123456789ab)"'
  check "update: --channel is remembered" chosen '"channel":"beta"'
  check "update: the channel is remembered in a private file and folder" \
    eval '[ "$(stat -c %a "$state/gamme" "$state/gamme/update-channel.json" | tr "\n" " ")" = "700 600 " ]'
  cp "$real_binary" "$bin/gamme"
  update_sh
  check "update: a plain update follows the channel last chosen" \
    eval 'exited 0 && said "Following the channel last chosen: beta" && installed "gamme $n.1.2-beta.3 (beta, 0123456789ab)"'
  # Beta never lags behind stable, and stays beta.
  cp "$real_binary" "$bin/gamme"
  api_root=up-released
  update_sh
  check "update: on beta, a stable release above the last beta is taken" \
    eval 'exited 0 && said "Following the channel last chosen: beta" && installed "gamme $n.1.2 (stable, 0123456789ab)"'
  check "update: on beta, the channel remembered stays beta after a stable release" chosen '"channel":"beta"'
  cp "$real_binary" "$bin/gamme"
  api_root=up-only-stable
  update_sh
  check "update: on beta, with no beta published, the stable release" \
    eval 'exited 0 && installed "gamme $n.1.1 (stable, 0123456789ab)"'
  cp "$real_binary" "$bin/gamme"
  api_root=up
  update_sh
  check "update: on beta, a stable release below the last beta is not taken" \
    eval 'exited 0 && installed "gamme $n.1.2-beta.3 (beta, 0123456789ab)"'
  # install.sh --channel beta that gave a stable release: the update after it is on beta still.
  fresh_binary update-after-install
  api_root=up-released
  install_sh --channel beta
  cp "$real_binary" "$bin/gamme"
  api_root=up
  update_sh
  check "update: after install.sh --channel beta gave a stable release, still on beta" \
    eval 'exited 0 && said "Following the channel last chosen: beta" && installed "gamme $n.1.2-beta.3 (beta, 0123456789ab)"'
  cp "$real_binary" "$bin/gamme"
  update_sh --channel alpha --branch feat/a_b
  check "update: an alpha is the highest of its branch's slug" \
    eval 'exited 0 && installed "gamme $n.2.0-alpha.feat-a-b.10 (alpha, 0123456789ab)"'
  check "update: the alpha's branch is remembered" chosen '"branch":"feat/a_b"'
  cp "$real_binary" "$bin/gamme"
  update_sh
  check "update: a plain update follows the alpha and its branch" \
    eval 'exited 0 && said "alpha (feat/a_b)" && installed "gamme $n.2.0-alpha.feat-a-b.10 (alpha, 0123456789ab)"'
  cp "$real_binary" "$bin/gamme"
  update_sh --version "$n.1.1"
  check "update: --version does not touch the channel remembered" \
    eval 'exited 0 && installed "gamme $n.1.1 (stable, 0123456789ab)" && chosen "\"channel\":\"alpha\""'
  cp "$real_binary" "$bin/gamme"
  update_sh --channel alpha --branch feat/none
  check "update: an alpha of a branch with none: exit 1, said, nothing replaced" \
    eval 'exited 1 && unchanged && said "there is no alpha release for feat/none"'
  check "update: a --channel that failed is not remembered" chosen '"branch":"feat/a_b"'

  # The list of releases is read whole, not its first page alone.
  fresh_binary update-paged
  api_root=up-paged
  update_sh --channel beta
  check "update: a beta past the first pages of the list is found" \
    eval 'exited 0 && installed "gamme $n.1.2-beta.3 (beta, 0123456789ab)"'
  cp "$real_binary" "$bin/gamme"
  update_sh --channel alpha --branch feat/a_b
  check "update: an alpha past the first pages of the list is found" \
    eval 'exited 0 && installed "gamme $n.2.0-alpha.feat-a-b.10 (alpha, 0123456789ab)"'
  fresh_binary update-paged-failing
  api_root=up-paged-failing
  update_sh --channel beta
  check "update: a page of the list failing is said, nothing taken from the others" \
    eval 'exited 1 && unchanged && said "GitHub answered 502" && nothing_beside && nothing_chosen'
  echo 404 >"$tmp/www/up-paged-failing/releases.list.3.status"
  update_sh --channel beta
  check "update: a page of the list not there is not taken for its end" \
    eval 'exited 1 && unchanged && said "it is not a list of releases" && nothing_beside && nothing_chosen'
  api_root=up

  # Failures replace nothing and leave nothing.
  fresh_binary update-failures
  update_sh --version "$n.6.0"
  check "update: an archive not there: exit 1, said, nothing replaced nor left" \
    eval 'exited 1 && unchanged && said "cannot read $download/v$n.6.0/gamme-$n.6.0-x86_64-linux.tar.gz:" && nothing_beside'
  update_sh --version "$n.6.1"
  check "update: a .sha256 not there: exit 1, said, nothing replaced nor left" \
    eval 'exited 1 && unchanged && said "cannot read $download/v$n.6.1/gamme-$n.6.1-x86_64-linux.tar.gz.sha256:" && nothing_beside'
  update_sh --version "$n.6.2"
  check "update: an archive that cannot be unpacked: exit 1, said, nothing replaced nor left" \
    eval 'exited 1 && unchanged && said "cannot unpack gamme-$n.6.2" && nothing_beside'
  update_sh --version "$n.4.0"
  check "update: a wrong sum replaces nothing" \
    eval 'exited 1 && unchanged && said "is not the one published: nothing was replaced" && nothing_beside'
  update_sh --version "$n.0.1"
  check "update: a version not there is refused with the nearest ones" \
    eval 'exited 1 && unchanged && said "there is no release $n.0.1" && said "close versions: $n.1.0, $n.1.1, $n.1.2-beta.3"'
  check "update: a version not there downloads nothing" eval '! grep -q "gamme-$n.0.1" "$tmp/requests.log"'
  api_root=empty
  update_sh --channel stable
  check "update: no stable release (404): exit 1, said" \
    eval 'exited 1 && unchanged && said "there is no stable release yet"'
  api_root=$nowhere
  update_sh
  check "update: the network failing is said" eval 'exited 1 && unchanged && said "cannot read"'
  api_root=broken
  update_sh --channel stable
  check "update: GitHub failing is said" eval 'exited 1 && unchanged && said "GitHub answered 500"'
  api_root=up
  before=$(requests)
  for args in "--channel" "--channel nightly" "--branch feat/x" "--channel beta --branch feat/x" \
    "--version 0.1.0 --channel beta" "--version 1.2" "--version v1.2.3" "--version 01.2.3" \
    "--version 1.2.3/../x" "--bogus"; do
    read -ra words <<<"$args"
    update_sh "${words[@]}"
    check "update '$args' is refused (exit 2) and nothing replaced" eval 'exited 2 && unchanged'
  done
  # An alpha's build knows a branch, its own.
  if [ "$built" != alpha ]; then
    update_sh --channel alpha
    check "update '--channel alpha' with no known branch is refused (exit 2), said, nothing replaced" \
      eval 'exited 2 && unchanged && said "needs --branch"'
  fi
  check "update: no wrong use reached the server" no_request_since "$before"
  update_sh --help
  check "update --help prints its usage" eval 'exited 0 && said "usage: gamme update"'

  # The launcher's files failing is said, not undone.
  fresh_binary update-readonly
  real_data=$data
  data="$home/a file"
  : >"$data"
  update_sh --channel stable
  check "update: a data folder that cannot be written: replaced all the same, said" \
    eval 'exited 0 && installed "gamme $n.1.1 (stable, 0123456789ab)" && said "the launcher entry was not updated"'
  data=$real_data
fi

echo "# $passed passed, $failed failed (install.sh under ${shell[*]})"
[ "$failed" -eq 0 ]
