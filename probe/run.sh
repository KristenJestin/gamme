#!/usr/bin/env bash
# Builds each commit of `probe/commits` with the probe, in debug and in release, then runs them in turn.
set -euo pipefail
export CARGO_MANIFEST_DIR=$PWD
out=$RUNNER_TEMP/probe
mkdir -p "$out/bin" "$out/debug" "$out/release"
mapfile -t commits < <(grep -v '^#' probe/commits)

for profile in debug release; do
  flag=()
  libs=$DEBUG_LIBS
  if [ "$profile" = release ]; then
    flag=(--release)
    libs=$RELEASE_LIBS
  fi
  for line in "${commits[@]}"; do
    read -r name commit <<<"$line"
    rm -rf src
    git checkout --quiet "$commit" -- src
    python3 probe/instrument.py src
    VEROVIO_LIBS=$libs cargo test "${flag[@]}" --locked --bin gamme --no-run 2>&1 | tee "$out/build.txt" | grep -v '^warning' | tail -40
    built=$(sed -n 's/.*Executable .*(\(.*\)).*/\1/p' "$out/build.txt" | tail -1)
    cp "$built" "$out/bin/$name-$profile"
  done
done

rounds=5
for profile in debug release; do
  for round in $(seq "$rounds"); do
    for line in "${commits[@]}"; do
      read -r name commit <<<"$line"
      timeout 600 "$out/bin/$name-$profile" probe_ --nocapture --test-threads=1 >"$out/$profile/$name+$round.log" 2>&1 \
        || { echo "$name $profile failed"; tail -30 "$out/$profile/$name+$round.log"; }
      if [[ $name != *before* ]]; then
        PROBE_NO_HANDS=1 timeout 600 "$out/bin/$name-$profile" probe_ --nocapture --test-threads=1 >"$out/$profile/$name-hands-off+$round.log" 2>&1 \
          || echo "$name $profile failed without the hands"
      fi
    done
  done
  echo "=== $profile"
  python3 probe/sum.py "$out/$profile"
done
