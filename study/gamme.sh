#!/usr/bin/env bash
# In an Arch container, as a plain user: Gamme's beta takes each score made, engraves it, and shows some.
set -u
cd /home/player
export HOME=/home/player GAMME_BIN=/w/gamme/gamme CACHE=/home/player/cache
mkdir -p out cache
"$GAMME_BIN" --version
shot() { WAIT=${3:-14} W=1500 H=1100 timeout 90 /gamme/tools/capture.sh "$1" "/home/player/out/$2.png" 2>&1 | tail -4; }
cp -r /w/work/scores scores; cp -r /w/work/invented right; for p in petzold-minuet-g chopin-prelude-4; do cp /gamme/pieces/scores/$p.mxl right/; done
shot right/petzold-minuet-g.mxl right-petzold 20
for f in petzold-minuet-g.grand.audio.rubato petzold-minuet-g.audio.rubato petzold-minuet-g.grand.transkun.rules petzold-minuet-g.grand.transkun.musescore \
  invented-1.grand.audio.rubato invented-4.grand.audio.rubato bach-bwv-846-prelude.audio.rubato chopin-prelude-4.audio.rubato chopin-prelude-4.transkun.rules; do
  [ -f scores/$f.musicxml ] && shot scores/$f.musicxml "$f"
done
shot right/invented-1.musicxml right-invented-1; shot right/invented-4.musicxml right-invented-4
export XDG_CACHE_HOME=$CACHE XDG_DATA_HOME=$HOME/data XDG_STATE_HOME=$HOME/state XDG_CONFIG_HOME=$HOME/config
for f in scores/*.musicxml; do
  added=$("$GAMME_BIN" pieces add "$f" --json 2>&1)
  piece=$(printf %s "$added" | python3 -c 'import json,sys; print(json.load(sys.stdin)["added"][0]["piece"])' 2>/dev/null) || { echo "REFUSED $f: $added" | tr '\n' ' '; echo; continue; }
  "$GAMME_BIN" progress show "$piece" --json 2>err | python3 -c '
import json,sys
p=json.load(sys.stdin)["progress"]["parts"]; print("engraved" if p else "NOT ENGRAVED", sys.argv[1], p and p["count"], open("err").read().strip()[:200])' "$(basename "$f" .musicxml)"
done
