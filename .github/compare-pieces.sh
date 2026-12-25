#!/usr/bin/env bash
# What the published pieces come to, written by three runs on one machine, compared: old-1 and old-2 are the
# same build, new is the corrected one. Fails when anything differs, or is missing.
set -u
runs=$1
export LC_ALL=C
kinds="pages events midi staves fingers marks notes"
wrong=0

echo "== Digests"
for run in old-1 old-2 new; do
  for kind in $kinds; do
    count=$(find "$runs/$run/$kind" -type f | wc -l)
    size=$(cat "$runs/$run/$kind"/* | wc -c)
    sum=$(cd "$runs/$run/$kind" && sha256sum -- * | sha256sum | cut -c 1-16)
    echo "$run $kind: $count pieces, $size bytes, $sum"
    [ "$count" -eq 63 ] || wrong=1
  done
done

echo
echo "== Pieces that differ"
for pair in "old-1 old-2" "old-1 new" "old-2 new"; do
  read -r one other <<< "$pair"
  for kind in $kinds; do
    differing=$(diff -rq "$runs/$one/$kind" "$runs/$other/$kind")
    count=$(grep -c . <<< "$differing")
    echo "$one, $other, $kind: $count"
    [ "$count" -eq 0 ] && continue
    wrong=1
    for piece in $(awk '/^Files/ {print $2}' <<< "$differing" | head -3); do
      echo "-- $(basename "$piece")"
      diff --text "$piece" "$runs/$other/$kind/$(basename "$piece")" | head -20 | cut -c 1-200 | cat -v
    done
  done
done

echo
[ "$wrong" -eq 0 ] && echo "The published pieces are the same." || echo "The published pieces are NOT the same."
exit "$wrong"
