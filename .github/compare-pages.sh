#!/usr/bin/env bash
# The pages of the published pieces, drawn by three runs on one machine, compared: old-1 and old-2 are the
# same build, new is the corrected one. Fails when what is drawn is not the same.
set -u
pages=$1
export LC_ALL=C

echo "== Digests"
for run in old-1 old-2 new; do
  for kind in drawn blank seeded; do
    sum=$(cd "$pages/$run/$kind" && sha256sum -- * | sha256sum | cut -c 1-16)
    echo "$run $kind: $(ls "$pages/$run/$kind" | wc -l) pieces, $sum"
  done
done

differing() { diff -rq "$pages/$1/$3" "$pages/$2/$3" | awk '{print $2}'; }

echo
echo "== Pieces that differ"
wrong=0
for pair in "old-1 old-2" "old-1 new" "old-2 new"; do
  read -r one other <<< "$pair"
  for kind in drawn blank seeded; do
    count=$(differing "$one" "$other" "$kind" | wc -l)
    echo "$one, $other, $kind: $count"
    [ "$kind" = drawn ] || [ "$count" -eq 0 ] || wrong=1
  done
done

for pair in "old-1 old-2" "old-1 new"; do
  read -r one other <<< "$pair"
  echo
  echo "== $one, $other, drawn: the lines that differ in all pieces"
  lines=$(diff -r "$pages/$one/drawn" "$pages/$other/drawn" | grep '^[<>]')
  echo "in all: $(grep -c . <<< "$lines")"
  echo "that are no class of something going on over a line break: $(grep . <<< "$lines" | grep -vcE 'id-[A-Za-z0-9]+ spanning')"
  for piece in $(differing "$one" "$other" drawn | head -3); do
    echo "-- $(basename "$piece")"
    diff "$piece" "$pages/$other/drawn/$(basename "$piece")" | head -12 | cut -c 1-160
  done
done

for kind in blank seeded; do
  for piece in $(differing old-1 new "$kind" | head -3); do
    echo
    echo "== old-1, new, $kind: $(basename "$piece")"
    diff "$piece" "$pages/new/$kind/$(basename "$piece")" | head -40 | cut -c 1-240
  done
done

echo
[ "$wrong" -eq 0 ] && echo "The pages are drawn the same." || echo "The pages are NOT drawn the same."
exit "$wrong"
