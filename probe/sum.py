"""The rounds of each build side by side: the median over the rounds of what each round said."""

import statistics
import sys
from collections import defaultdict
from pathlib import Path

said = defaultdict(lambda: defaultdict(list))
builds = []
for log in sorted(Path(sys.argv[1]).glob("*.log")):
    build = log.name.split("+")[0]
    if build not in builds:
        builds.append(build)
    for line in log.read_text(errors="replace").splitlines():
        if "PROBE|" not in line:
            continue
        _, scene, name, median, mean, slow, calls = line[line.index("PROBE|") :].split("|")
        said[scene, name][build].append((float(median), float(mean), float(slow), float(calls)))

print("ms: median / mean / 95 % (calls for a key)")
print("builds:", ", ".join(builds))
scene = None
for (of, name), rounds in sorted(said.items()):
    if of != scene:
        scene = of
        print(f"\n## {scene}")
    print(f"{name}")
    for build in builds:
        if build in rounds:
            median, mean, slow, calls = (
                statistics.median(it[i] for it in rounds[build]) for i in range(4)
            )
            spread = [it[0] for it in rounds[build]]
            print(
                f"    {build:<34} {median:9.4f} / {mean:9.4f} / {slow:9.4f} ({calls:.2f})"
                f"   medians {min(spread):.4f}..{max(spread):.4f}"
            )
