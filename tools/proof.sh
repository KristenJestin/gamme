#!/usr/bin/env bash
# Throwaway: the test of #367 seen failing when a key waits for the disk, then passing again and again.
set -uo pipefail
name=play_screen::tests::no_key_of_a_dense_piece_waits_for_a_disk_that_hangs
said='a key waited for the disk'
out=$(mktemp -d)
bad=0

once() { timeout 900 cargo test --locked --bin gamme "$name" -- --exact --nocapture > "$1" 2>&1; }

for break in turn bounded; do
  if GAMME_BREAK=$break once "$out/red"; then
    echo "NOT RED: $break"; bad=1
  elif grep -q "$said" "$out/red"; then
    echo "RED as wanted: $break"
  else
    echo "RED ELSEWHERE: $break"; bad=1
  fi
  grep -aE 'panicked|waited|test result|gamme: ' "$out/red" | head -8
done

green() {
  if once "$out/$1" && grep -q '1 passed' "$out/$1"; then
    echo "pass $1: $(grep -a 'sessions: a key' "$out/$1")"
  else
    echo "FAIL $1"; tail -15 "$out/$1"; touch "$out/failed"
  fi
}

for at in 1 2 3 4 5; do green "alone-$at"; done
for _ in $(seq "$(nproc)"); do (while :; do :; done) & done
loops=$(jobs -p)
echo "$(nproc) processors, as many busy loops, three tests at once"
for round in 1 2 3 4 5; do
  tests=()
  for at in 1 2 3; do green "busy-$round-$at" & tests+=($!); done
  wait "${tests[@]}"
done
kill $loops
passed=$(find "$out" -name 'alone-*' -o -name 'busy-*' | xargs grep -l '1 passed' | wc -l)
echo "$passed of 20 passed"
[ ! -e "$out/failed" ] && [ "$passed" -eq 20 ] && [ "$bad" -eq 0 ]
