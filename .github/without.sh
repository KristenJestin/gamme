#!/usr/bin/env bash
# Runs one test with one rule of a file of src/ taken out, then puts the file back.
#   without.sh <file> <sed expression, which must change one line> <test, with its modules>
set -eu
file=src/$1
cp "$file" "$RUNNER_TEMP/$1"
trap 'cp "$RUNNER_TEMP/${file#src/}" "$file"' EXIT
sed -i "$2" "$file"
changed=$(diff "$RUNNER_TEMP/$1" "$file" || true)
echo "$changed"
if [ "$(grep -c '^>' <<< "$changed")" -ne 1 ]; then
  echo "::error::The rule was not taken out: this run proves nothing."
  exit 2
fi
cargo test --locked --bin gamme "$3" -- --exact
