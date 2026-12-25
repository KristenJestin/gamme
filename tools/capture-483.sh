#!/usr/bin/env bash
# The captures of #483, by tools/capture.sh, in dark and in light: C sounding with D near and asked
# next, then D due. GAMME_BIN is this branch's binary: only it reads GAMME_HANDS_AT.
# usage: GAMME_BIN=<gamme> tools/capture-483.sh <folder>
set -eu
here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$1"
out=$(realpath "$1")
for shade in dark light; do
  mkdir -p "$out/state-$shade"
  echo "{\"colours\":\"gamme\",\"shade\":\"$shade\"}" >"$out/state-$shade/appearance.json"
  for moment in next-near:1900,2000 next-due:2000,2000; do
    GAMME_HANDS_AT=${moment#*:} STATE=$out/state-$shade W=1100 H=900 WAIT=${WAIT:-8} \
      "$here/capture.sh" "$here/capture-483.musicxml" "$out/$shade-${moment%%:*}.png"
  done
done
