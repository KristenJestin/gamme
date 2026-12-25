#!/usr/bin/env bash
# Breaks the rules of one shard, one at a time, and holds each to fail its test on an assertion.
# Throwaway: never merged.
set -uo pipefail
missed=0
for rule in $(python3 tools/red.py shard "$1"); do
  git checkout -q -- src
  test=$(python3 tools/red.py "$rule") || exit 1
  log=$RUNNER_TEMP/$rule.log
  cargo test --locked --no-fail-fast "$test" > "$log" 2>&1
  if grep -q "^test .*$test \.\.\. FAILED" "$log"; then
    verdict=RED
  else
    verdict=NOT-RED
    missed=1
  fi
  echo "=== $verdict $rule: $test"
  grep -E -A4 'panicked at|^error' "$log" | cut -c 1-300 | head -n 24
done
git checkout -q -- src
exit "$missed"
