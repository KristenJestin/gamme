#!/usr/bin/env bash
# In an Arch container, as a plain user: Rubato's scores without its hidden bar nor its tempos, in Gamme's beta.
set -u
cd /home/player
export HOME=/home/player GAMME_BIN=/w/gamme/gamme CACHE=/home/player/cache
mkdir -p out cache scores
python3 - <<'end'
import re
from pathlib import Path
for path in Path("/w/work/scores").glob("*.rubato.musicxml"):
    text = path.read_text()
    text = re.sub(r'<measure [^>]*id="rubato-playback-preroll.*?</measure>', "", text, flags=re.S)
    text = re.sub(r"<sound tempo=[^>]*/>", "", text)
    Path("scores", path.name).write_text(text)
end
shot() { WAIT=14 W=1500 H=1100 timeout 90 /gamme/tools/capture.sh "$1" "/home/player/out/$2.png" 2>&1 | tail -1; }
for f in invented-1.grand invented-3.grand petzold-minuet-g.grand bach-bwv-846-prelude; do
  shot scores/$f.audio.rubato.musicxml "$f"
done
export XDG_CACHE_HOME=$CACHE XDG_DATA_HOME=$HOME/data XDG_STATE_HOME=$HOME/state XDG_CONFIG_HOME=$HOME/config
for f in scores/*.musicxml; do
  added=$("$GAMME_BIN" pieces add "$f" --json 2>&1)
  piece=$(printf %s "$added" | python3 -c 'import json,sys; print(json.load(sys.stdin)["added"][0]["piece"])' 2>/dev/null) || { echo "REFUSED $f: $added" | tr '\n' ' '; echo; continue; }
  "$GAMME_BIN" progress show "$piece" --json 2>err | python3 -c '
import json,sys
p=json.load(sys.stdin)["progress"]["parts"]; print("engraved" if p else "NOT ENGRAVED", sys.argv[1], p and p["count"], open("err").read().strip()[:200])' "$(basename "$f" .musicxml)"
done
