#!/usr/bin/env bash
# The archive of a build (docs/releases.md): `gamme-<version>-x86_64-linux.tar.gz`, holding the
# binary, Gamme's licence, those of the fonts and of Verovio, and the launcher's files (`share/`:
# the desktop entry and the icons, from packaging/linux) in one folder, and its SHA-256 sum beside
# it, as `sha256sum --check` reads it. Linux x86_64 only. Verovio's sources must be there, for
# their licences: `git submodule update --init --depth 1`.
#   tools/package.sh <version> <binary> <out folder>
set -euo pipefail

version=${1:?package.sh: the version}
binary=${2:?package.sh: the binary}
out=${3:?package.sh: the folder to write to}
root=$(cd "$(dirname "$0")/.." && pwd)
name="gamme-$version"
archive="$name-x86_64-linux.tar.gz"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/$name"
install -m 0755 "$binary" "$work/$name/gamme"
install -m 0644 "$root/LICENSE" "$work/$name/LICENSE"
# The fonts' licences in one file: the design system's Geist, then the game's Jersey 10.
cat "$root/assets/fonts/OFL.txt" <(printf '\n\n') "$root/assets/fonts/Jersey10-OFL.txt" <(printf '\n\n') "$root/assets/fonts/Bravura-OFL.txt" \
  >"$work/$name/LICENSE-fonts.txt"
chmod 0644 "$work/$name/LICENSE-fonts.txt"
# Verovio's, then those of what it holds.
verovio="$root/crates/verovio-sys/verovio"
{
  cat "$root/crates/verovio-sys/NOTICES.txt"
  for licence in COPYING.LESSER COPYING external/{harfbuzz/COPYING,woff2/LICENSE,brotli/LICENSE} \
    external/{pugixml/LICENSE.md,json/LICENSE.MIT,midifile/LICENSE.txt,tuning-library/LICENSE.md} \
    data/fonts/Tinos-OFL.txt; do
    printf '\n---- %s\n\n' "$licence"
    cat "$verovio/$licence"
  done
} >"$work/$name/LICENSE-verovio.txt"
chmod 0644 "$work/$name/LICENSE-verovio.txt"
(cd "$root/packaging/linux" && find gamme.desktop icons -type f | sort) | while read -r file; do
  case "$file" in
    gamme.desktop) target="share/applications/$file" ;;
    *) target="share/$file" ;;
  esac
  install -D -m 0644 "$root/packaging/linux/$file" "$work/$name/$target"
done
mkdir -p "$out"
# The same archive from the same files: no owner, no time of the build.
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime=@0 -C "$work" -cf - "$name" |
  gzip -9 -n >"$out/$archive"
(cd "$out" && sha256sum "$archive" >"$archive.sha256")
echo "$out/$archive"
