#!/usr/bin/env bash
# For one pull request only: the home screen with 1,000 pieces in one open level, in dev's build
# before it (before/) and in its own (after/), each opened three times.
set -eu
export KEYS="wheel:down:550,400 wheel:down:550,400 click:20,20 wheel:down:550,400 wheel:down:550,400 wheel:down:550,400 wheel:down:550,400 wheel:up:550,400 wheel:up:550,400"
export WAIT=8
command -v magick >/dev/null || { mkdir -p shims; ln -sf "$(command -v convert)" shims/magick; export PATH=$PWD/shims:$PATH; }
for build in before after; do
  tar -xzf $build/gamme-*-x86_64-linux.tar.gz -C $build
  for time in 1 2 3; do
    echo "== $build, $time"
    GAMME_BIN=$(echo "$PWD"/$build/gamme-*/gamme) tools/measure-rows.sh 1000 "$PWD/$build.png"
  done
done
