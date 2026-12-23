#!/usr/bin/env bash
# What drawing the home screen costs with a level of many pieces, and its captures, offscreen.
# usage: GAMME_BIN=<binary> tools/measure-rows.sh <pieces in level 1> <out.png> [light|dark]
set -eu
here=$(cd "$(dirname "$0")" && pwd)
count=$1 out=$2 shade=${3:-dark}
D=$(mktemp -d); trap 'rm -rf "$D"' EXIT
mkdir -p "$D/data" "$D/state"
printf '{"colours":"gamme","shade":"%s"}' "$shade" > "$D/state/appearance.json"
python3 - "$D/data" "$count" <<'PY'
import hashlib, json, pathlib, sys, time
root, count = pathlib.Path(sys.argv[1]), int(sys.argv[2])
own = root / "repositories" / hashlib.sha256(b"gamme").hexdigest()[:24]
own.mkdir(parents=True)
address = "https://raw.githubusercontent.com/KristenJestin/gamme/dev/pieces/"
now = int(time.time())
(own / "about.json").write_text(json.dumps({"address": address, "added_at": now, "read_at": now}))
def piece(index, level):
    composer = {} if index % 3 == 2 else {"composer": "A. Writer"}
    return {"id": f"study-{index}", "title": f"Study No. {index}", "level": level, **composer,
            "source": "Written for this list", "licence": "CC0 1.0",
            "file": f"scores/{index}.musicxml", "bytes": 1000,
            "sha256": hashlib.sha256(str(index).encode()).hexdigest()}
others = [(level, 2) for level in range(2, 6)] if count <= 900 else []
pieces = [piece(index, 1) for index in range(1, count + 1)]
for level, more in others:
    pieces += [piece(len(pieces) + 1 + index, level) for index in range(more)]
(own / "list.json").write_text(json.dumps({"format": 1, "name": "Gamme's pieces", "pieces": pieces}))
PY
# Nothing is asked of the network: the page is the same whatever was published since.
export https_proxy=http://127.0.0.1:9 HTTPS_PROXY=http://127.0.0.1:9
DATA="$D/data" STATE="$D/state" W=${W:-1100} H=${H:-700} "$here/capture.sh" "" "$out"
