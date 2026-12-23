#!/bin/sh
# Installs Gamme from a release, into ~/.local/bin, without root and without Rust
# (docs/releases.md, "Installing"):
#   curl -fsSL https://raw.githubusercontent.com/KristenJestin/gamme/main/install.sh | sh
#   … | sh -s -- --channel beta
#   … | sh -s -- --channel alpha --branch feat/12-search
#   … | sh -s -- --version 0.2.0-beta.12
#   ./install.sh [options]            the same from a clone
# The archive's SHA-256 sum is checked before anything is installed.
# The launcher's entry and icon go to $XDG_DATA_HOME; what `gamme
# update` remembers in $XDG_STATE_HOME follows the channel installed here. `GAMME_RELEASES` names another place of
# the releases' API (for tests). Everything is in `main`, called on the last line: a download cut
# short runs nothing.
set -eu

usage() {
  cat <<'EOF'
Installs Gamme from a release into ~/.local/bin, and adds it to the
application launcher. Run it again to update.

  install.sh                                  the latest stable release
  install.sh --channel beta                   the last beta, or the latest stable
                                              release when it is above it
  install.sh --channel alpha --branch <name>  the highest alpha of a branch
  install.sh --version X.Y.Z[-pre]            that release exactly, of any channel
  install.sh --uninstall                      remove what it installed (config and state are kept)
  install.sh --help                           this help
EOF
}

# printf rather than echo: a path or an answer may hold a backslash, which dash's echo reads.
say() {
  printf '%s\n' "$*"
}

fail() {
  say "install.sh: $*" >&2
  exit 1
}

# A wrong use of the options: exit 2.
misuse() {
  say "install.sh: $*" >&2
  exit 2
}

# The API's answer at $1 in the file $2: 0 when it is there, 1 when it is not (404), and a
# failure said as one otherwise, the network's or GitHub's.
read_api() {
  code=$(curl -sSL -o "$2" -w '%{http_code}' -- "$1") || fail "cannot read $1 (is the network up?)"
  case "$code" in
    200) return 0 ;;
    404) return 1 ;;
    *) fail "cannot read $1: GitHub answered $code" ;;
  esac
}

# Every release of the API, into the file $1: read page after page up to an empty one, as the alphas
# and betas published since can put the one looked for behind any number of others. A page that
# fails fails the install, rather than let an older build pass for the latest. GitHub lists 10,000
# releases at most, 100 pages.
read_releases() {
  : >"$1"
  page=1
  while [ "$page" -le 100 ]; do
    list="$api/releases?per_page=100&page=$page"
    if ! read_api "$list" "$1.page"; then
      [ "$page" -ne 1 ] || break
      fail "cannot read $list: it is not a list of releases"
    fi
    [ "$(head -c 100 "$1.page" | tr -d ' \r\n')" != '[]' ] || break
    grep -q '"tag_name"' "$1.page" || fail "cannot read $list: it is not a list of releases"
    cat "$1.page" >>"$1"
    page=$((page + 1))
  done
}

# The archives' addresses in an answer of the API, one per line.
archives() {
  tr ',' '\n' <"$1" | sed -n 's/.*"browser_download_url": *"\([^"]*-x86_64-linux\.tar\.gz\)".*/\1/p'
}

# The published releases' archives in what `read_releases` wrote, one line each: when its
# release was published, the version and the address. A `tag_name` and `published_at` come
# before a release's `assets` in GitHub's answer, so each address is read with the date of its
# own release: reset at each tag, and empty for a draft (`published_at` null), which is never
# offered. The dates are UTC, all of one shape, so they sort as text.
published() {
  tr ',' '\n' <"$1" | sed -n \
    -e 's/.*"tag_name": *"[^"]*".*/T/p' \
    -e 's/.*"published_at": *"\([^"]*\)".*/P \1/p' \
    -e 's/.*"published_at": *null.*/P/p' \
    -e 's|.*"browser_download_url": *"\([^"]*/gamme-\([^/]*\)-x86_64-linux\.tar\.gz\)".*|U \2 \1|p' |
    awk '$1 == "T" { at = "" } $1 == "P" { at = $2 } $1 == "U" && at != "" { print at, $2, $3 }'
}

# The archive of the beta published last in a list of releases, not the highest version; ties
# go to the higher version.
latest_beta() {
  published "$1" | awk '$2 ~ /^[0-9]+\.[0-9]+\.[0-9]+-beta\.[0-9]+$/ { print }' |
    LC_ALL=C sort -k 1,1 -k 2,2V | tail -n 1 | cut -d ' ' -f 3
}

# The version of the archive at the address $1, without its pre-release: `0.2.0` for
# `…/gamme-0.2.0-beta.12-x86_64-linux.tar.gz`.
core_of() {
  core=${1##*/gamme-}
  printf '%s' "${core%%-*}"
}

# The beta channel's archive: the latest beta ($1), or the latest stable release ($2) when its
# version is not below it (`0.2.0` is above `0.2.0-beta.12`, so a release is above its own
# betas). Either may be empty.
highest_of() {
  if [ -z "$1" ] || [ -z "$2" ]; then
    printf '%s' "$1$2"
    return
  fi
  top=$(printf '%s\n%s\n' "$(core_of "$1")" "$(core_of "$2")" | sort -V | tail -n 1)
  if [ "$(core_of "$2")" = "$top" ]; then printf '%s' "$2"; else printf '%s' "$1"; fi
}

# Keeps the beta channel for `gamme update`, in the state folder $1, as it keeps it itself: a
# stable release's binary would follow stable. Beside the file, then renamed over it.
remember_beta() (
  umask 077
  mkdir -p "$1" &&
    printf '%s' '{"channel":"beta","branch":null}' >"$1/.update-channel.json.new" &&
    mv -f "$1/.update-channel.json.new" "$1/update-channel.json"
)

# The archive of the highest version among the alphas of the branch whose slug is $2, in a list
# of releases: `*-alpha.<slug>.<n>`, the slug whole (`feat-a` is not `feat-a-b`).
highest_alpha() {
  published "$1" | awk -v slug="$2" '{
      v = $2; sub(/^[0-9]+\.[0-9]+\.[0-9]+-alpha\./, "", v)
      if (v != $2 && v ~ /\.[0-9]+$/) { sub(/\.[0-9]+$/, "", v); if (v == slug) print }
    }' | sort -k 2,2V | tail -n 1 | cut -d ' ' -f 3
}

# The versions of the archives in the answer $1, up to five of those nearest the version $2.
close_versions() {
  archives "$1" | sed -n 's|.*/gamme-\([^/]*\)-x86_64-linux\.tar\.gz$|\1|p' |
    { cat; echo "$2"; } | sort -uV |
    awk -v want="$2" '{ v[NR] = $0; if ($0 == want) at = NR }
      END { from = at - 2; if (from + 5 > NR) from = NR - 5; if (from < 1) from = 1
            for (i = from; i <= from + 5 && i <= NR; i++) if (i != at) print v[i] }' | head -n 5
}

# An argument of Exec=, per the Desktop Entry spec: in double quotes, with `"`, `$`, backtick
# and backslash escaped by a backslash, that backslash doubled again as any in a string value,
# and `%` doubled.
exec_arg() {
  rest=$1
  out=
  while [ -n "$rest" ]; do
    tail=${rest#?}
    c=${rest%"$tail"}
    rest=$tail
    case "$c" in
      \\) out=$out'\\\\' ;;
      \") out=$out'\\"' ;;
      \$) out=$out'\\$' ;;
      \`) out=$out'\\`' ;;
      %) out=$out'%%' ;;
      *) out=$out$c ;;
    esac
  done
  printf '"%s"' "$out"
}

# The desktop entry and the icons of the package unpacked at $1/share, written into the data
# folder $3, the entry running the binary $2 by its real path. Every step is checked: called as
# a condition, `set -e` does not stop it.
desktop_files() {
  share=$1/share
  [ -f "$share/applications/gamme.desktop" ] || return 0
  real=$(cd "$(dirname "$2")" && pwd -P) || return 1
  real=$real/$(basename "$2")
  newline='
'
  case "$real" in
    *"$newline"*)
      say "install.sh: $real holds a newline: no launcher entry." >&2
      return 1
      ;;
    *[!A-Za-z0-9/._+-]*) command=$(exec_arg "$real") ;;
    *) command=$real ;;
  esac
  mkdir -p "$3/applications" || return 1
  # Line by line rather than with sed: the path is never read as a pattern or a replacement.
  while IFS= read -r line || [ -n "$line" ]; do
    case "$line" in
      Exec=*) printf '%s\n' "Exec=$command" ;;
      *) printf '%s\n' "$line" ;;
    esac
  done <"$share/applications/gamme.desktop" >"$3/applications/.gamme.desktop.new" || return 1
  mv -f "$3/applications/.gamme.desktop.new" "$3/applications/gamme.desktop" || return 1
  icons=$(cd "$share" && find icons -type f) || return 1
  for icon in $icons; do
    mkdir -p "$3/$(dirname "$icon")" || return 1
    install -m 0644 "$share/$icon" "$3/$icon" || return 1
  done
  # A desktop's cache of the icon theme is stale when the folder is newer than it.
  touch "$3/icons/hicolor" || return 1
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "$3/applications" 2>/dev/null || true
  fi
  say "Added Gamme to the application launcher ($3)."
}

# Removes what a `gamme update` killed midway left in the folder $1, by the rule `src/update.rs`
# follows: a folder named exactly `.gamme-update-<pid>-<n>`, the user's own and no link, whose
# process is gone and which no running update holds locked. In doubt it stays: without /proc or
# `flock` nothing says that it is not in use.
clear_leftovers() {
  [ -d "/proc/$$" ] || return 0
  command -v flock >/dev/null 2>&1 || return 0
  for left in "$1"/.gamme-update-*; do
    rest=${left##*/.gamme-update-}
    case "$rest" in *-[0-9] | *-[1-9][0-9]) ;; *) continue ;; esac
    pid=${rest%-*}
    # Linux gives no id of more than seven digits.
    case "$pid" in '' | 0* | *[!0-9]* | ????????*) continue ;; esac
    if [ -L "$left" ] || [ ! -d "$left" ] || [ ! -O "$left" ] || [ -e "/proc/$pid" ]; then
      continue
    fi
    flock -n "$left" rm -rf "$left" 2>/dev/null || true
  done
}

# Holds the folder $1 locked until `release`, on the descriptor 9: no `gamme update`, nor another
# install, is then between reading which build is in place and which channel is followed, and writing
# them. Without `flock`, or a lock that never comes, the install or the uninstall asked for goes on.
hold() {
  if command -v flock >/dev/null 2>&1 && [ -r "$1" ]; then
    exec 9<"$1"
    flock -w 60 9 2>/dev/null || true
  fi
}

release() {
  exec 9<&-
}

# Removes what an install wrote, the files named here: no clone nor archive needed. It takes
# the lock first: an update that is replacing the binary would otherwise put it back afterwards.
# When `gamme` is a link, only the link goes: the binary it leads to is the player's. But an update of
# that one locks its own folder and writes the launcher's files, so that lock is taken as well, on the
# descriptor 8, unless it is the same folder: it would wait for itself.
uninstall() {
  hold "$1"
  target=
  if [ -L "$1/gamme" ] && target=$(readlink -f "$1/gamme" 2>/dev/null); then
    theirs=${target%/*}/
    if command -v flock >/dev/null 2>&1 && [ -r "$theirs" ] && ! [ "$theirs" -ef "$1" ]; then
      exec 8<"$theirs"
      flock -w 60 8 2>/dev/null || true
    fi
  fi
  clear_leftovers "$1"
  rm -f "$1/gamme" "$1/.gamme.new"
  removed="$1/gamme"
  # The icon is an SVG and a PNG at each size: every folder of the theme, whichever sizes a
  # version wrote. A pattern that matches nothing stays as it is, which `rm -f` ignores.
  rm -f "$2/applications/gamme.desktop" "$2"/icons/hicolor/*/apps/gamme.svg \
    "$2"/icons/hicolor/*/apps/gamme.png
  # What an install or an update killed while it wrote them left. One that runs writes them in its turn.
  rm -f "$2/applications/.gamme.desktop.new" "$2"/icons/hicolor/*/apps/.gamme.svg.new \
    "$2"/icons/hicolor/*/apps/.gamme.png.new
  if [ -d "$2/icons/hicolor" ]; then touch "$2/icons/hicolor"; fi
  if command -v update-desktop-database >/dev/null 2>&1 && [ -d "$2/applications" ]; then
    update-desktop-database "$2/applications" 2>/dev/null || true
  fi
  exec 8<&-
  release
  say "Removed $removed, and Gamme's launcher entry and icon. Kept its config and state."
  if [ -n "$target" ] && [ -e "$target" ]; then say "It was a link: $target is left as it is."; fi
}

main() {
  api=${GAMME_RELEASES:-https://api.github.com/repos/KristenJestin/gamme}
  channel=
  branch=
  version=
  remove=no
  while [ $# -gt 0 ]; do
    case "$1" in
      --channel | --branch | --version)
        if [ $# -lt 2 ] || [ -z "$2" ]; then misuse "$1 needs a value"; fi
        case "$1" in
          --channel) channel=$2 ;;
          --branch) branch=$2 ;;
          *) version=$2 ;;
        esac
        shift 2
        ;;
      --uninstall) remove=yes && shift ;;
      -h | --help)
        usage
        exit 0
        ;;
      *) misuse "unknown option $1 (see --help)" ;;
    esac
  done

  bin=$HOME/.local/bin
  data=${XDG_DATA_HOME:-}
  case "$data" in /*) ;; *) data=$HOME/.local/share ;; esac
  state=${XDG_STATE_HOME:-}
  case "$state" in /*) ;; *) state=$HOME/.local/state ;; esac

  if [ "$remove" = yes ]; then
    if [ -n "$channel$branch$version" ]; then
      misuse "--uninstall goes without --channel, --branch and --version"
    fi
    uninstall "$bin" "$data"
    exit 0
  fi

  if [ -n "$version" ] && [ -n "$channel$branch" ]; then
    misuse "--version names a release of any channel: it goes without --channel and --branch"
  fi
  case "${channel:-stable}" in stable | beta | alpha) ;; *)
    misuse "the channel is stable, beta or alpha"
    ;;
  esac
  if [ "$channel" = alpha ] && [ -z "$branch" ]; then
    misuse "the alpha channel needs --branch <name>"
  fi
  if [ -n "$branch" ] && [ "$channel" != alpha ]; then
    misuse "--branch goes with --channel alpha"
  fi
  channel=${channel:-stable}
  # Written into an address below: a semantic version, nothing else.
  if [ -n "$version" ]; then
    case "$version" in
      *[!0-9A-Za-z.-]*) misuse "$version is not a version (X.Y.Z, or X.Y.Z-pre)" ;;
    esac
    printf '%s\n' "$version" | grep -Eqx '(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(-[0-9A-Za-z-]+(\.[0-9A-Za-z-]+)*)?' ||
      misuse "$version is not a version (X.Y.Z, or X.Y.Z-pre)"
  fi

  for program in curl tar sha256sum sort sync uname; do
    command -v "$program" >/dev/null 2>&1 || fail "$program is needed"
  done
  [ "$(printf '1.10\n1.9\n' | sort -V 2>/dev/null | head -n 1)" = 1.9 ] ||
    fail "a sort that compares versions (GNU sort, sort -V) is needed"
  [ "$(uname -s)-$(uname -m)" = Linux-x86_64 ] || fail "there are packages for Linux x86_64 only"

  updating=no
  if [ -e "$bin/gamme" ]; then updating=yes; fi
  work=$(mktemp -d)
  beside=
  trap 'rm -rf "$work" ${beside:+"$beside"}' EXIT
  answer="$work/answer.json"
  if [ -n "$version" ]; then
    name="gamme-$version-x86_64-linux.tar.gz"
    url=
    if read_api "$api/releases/tags/v$version" "$answer"; then
      for found in $(archives "$answer"); do
        case "$found" in */"$name") url=$found ;; esac
      done
    fi
    if [ -z "$url" ]; then
      say "install.sh: there is no release $version for Linux x86_64." >&2
      read_releases "$work/list.json"
      close=$(close_versions "$work/list.json" "$version" | tr '\n' ' ' | sed 's/ $//')
      [ -z "$close" ] || say "install.sh: close versions: $close" >&2
      exit 1
    fi
  else
    case "$channel" in
      stable)
        read_api "$api/releases/latest" "$answer" || fail "there is no stable release yet"
        url=$(archives "$answer" | head -n 1)
        ;;
      beta)
        read_releases "$answer"
        url=$(latest_beta "$answer")
        # GitHub's own choice of the latest, the one the stable channel takes.
        stable=
        if read_api "$api/releases/latest" "$work/stable.json"; then
          stable=$(archives "$work/stable.json" | head -n 1)
        fi
        url=$(highest_of "$url" "$stable")
        [ -n "$url" ] || fail "there is no beta release"
        ;;
      alpha)
        # Each byte but ASCII letters, digits and dashes is a dash, as CI names the alpha.
        slug=$(printf '%s' "$branch" | LC_ALL=C tr -c 'A-Za-z0-9-' '-')
        # A branch whose alphas are all deleted has none, as one that never had any.
        read_releases "$answer"
        url=$(highest_alpha "$answer" "$slug")
        [ -n "$url" ] || fail "there is no alpha release for $branch (alpha.$slug)"
        ;;
    esac
  fi
  [ -n "$url" ] || fail "there is no $channel release for Linux x86_64"
  name=${url##*/}
  case "$name" in
    gamme-*-x86_64-linux.tar.gz) ;;
    *) fail "unexpected archive $url" ;;
  esac
  folder=${name%-x86_64-linux.tar.gz}

  curl -fsSL -o "$work/$name" -- "$url" || fail "cannot download $url"
  curl -fsSL -o "$work/$name.sha256" -- "$url.sha256" || fail "cannot download $url.sha256"
  # `sha256sum --check` checks the files its lines name, whatever they are: one line, as
  # tools/package.sh writes it, naming this very archive, or another file would be checked.
  awk -v name="$name" '{ line = $0 } END {
      if (NR != 1 || length(line) != 66 + length(name)) exit 1
      if (substr(line, 1, 64) !~ /^[0-9a-f]+$/) exit 1
      mode = substr(line, 65, 2)
      exit !((mode == "  " || mode == " *") && substr(line, 67) == name)
    }' "$work/$name.sha256" ||
    fail "the SHA-256 sum published for $name is not one line naming it: nothing was installed"
  (cd "$work" && sha256sum --check --status "$name.sha256") ||
    fail "the SHA-256 sum of $name is not the one published: nothing was installed"
  mkdir "$work/unpacked"
  tar -xzf "$work/$name" -C "$work/unpacked" || fail "cannot unpack $name"
  [ -f "$work/unpacked/$folder/gamme" ] || fail "$name holds no $folder/gamme: nothing was installed"

  mkdir -p "$bin"
  clear_leftovers "$bin"
  # Beside it, then renamed over it: a running Gamme keeps its own file. In a folder of its own,
  # named as an update's (`clear_leftovers`): another install never writes the file renamed here.
  mkdir -m 0700 "$bin/.gamme-update-$$-0" || fail "cannot make a folder in $bin: nothing was installed"
  beside=$bin/.gamme-update-$$-0
  install -m 0755 "$work/unpacked/$folder/gamme" "$beside/gamme"
  # On the disk before the rename, which could reach it first: a power cut would leave the name on a
  # damaged binary. A `sync` that takes no file flushes everything, which does as well.
  sync "$beside/gamme" || fail "the new binary cannot be written to the disk: nothing was installed"
  hold "$bin"
  # Uninstalled since this began: it is not put back. A first install had nothing to replace.
  if [ -e "$bin/gamme" ]; then
    updating=yes
  elif [ "$updating" = yes ]; then
    fail "Gamme was uninstalled meanwhile, so it was not put back: run this again to install it"
  fi
  mv -f "$beside/gamme" "$bin/gamme"
  # In the same turn, so that the channel followed is that of the build in place. A channel installed
  # is chosen: what `gamme update` remembered of another is forgotten, as the binary says its own. But
  # a stable release the beta channel gave says stable: beta is kept.
  if [ -z "$version" ]; then
    case "$channel ${folder#gamme-}" in
      "beta "*-* | stable\ * | alpha\ *) rm -f "$state/gamme/update-channel.json" 2>/dev/null ;;
      *) remember_beta "$state/gamme" 2>/dev/null ;;
    esac ||
      say "install.sh: the $channel channel was not remembered: say \`gamme update --channel $channel\` once." >&2
  fi
  # Whichever build a power cut leaves now is whole: this is said, not undone.
  sync "$bin" || say "install.sh: a power cut now could bring the former version back." >&2
  # The binary is installed: the launcher's files failing (a folder that cannot be written) is
  # said, not undone. In the same turn too: two installs would write one temporary file.
  desktop_files "$work/unpacked/$folder" "$bin/gamme" "$data" ||
    echo "install.sh: the launcher entry was not written: see above." >&2
  release
  say "Installed ${folder#gamme-} in $bin (gamme)."
  # Installed is installed: a binary that cannot run here (a system library missing) is said,
  # not undone.
  if said=$("$bin/gamme" --version 2>&1); then
    say "$said"
  elif [ ! -e "$bin/gamme" ]; then
    say "install.sh: Gamme was uninstalled meanwhile." >&2
    exit 0
  else
    say "install.sh: $bin/gamme --version did not answer: $said" >&2
    echo "install.sh: it stays installed; see the release's notes for the system libraries it needs." >&2
  fi
  case ":${PATH:-}:" in *":$bin:"*) ;; *) say "Add $bin to your PATH to run it." ;; esac
  if [ "$updating" = yes ]; then
    echo "A Gamme window already open keeps the former version until it is closed."
  fi
}

main "$@"
