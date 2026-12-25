"""Takes rules away, one lot at a time, and runs the tests that hold them: each must fail."""

import re
import subprocess
import sys
from pathlib import Path

FALLING, SCREEN = Path("src/falling.rs"), Path("src/play_screen.rs")
FINGERS, PART = "the_fingers_kept_are", "a_part_of_a_hand_has"
PAINTED = "what_is_painted_does_not_depend_on"
KEYS = "works_out_no_pose_nor"
OF = "let of = |note: &Note| (note.key, note.on_ms, note.off_ms);"
NOTIFY = "        cx.notify();\n    }\n\n    /// The transport hears the key that started a step"

LOTS = [
    ("the layout, the bounds of a part", [
        (FALLING, "self.layout == Some(*layout)\n", "true\n"),
        (FALLING, "    part.bounds = path.bounds;\n", ""),
    ], [FINGERS, PAINTED, PART]),
    ("the start of a note, too few triangles", [
        (FALLING, OF, OF.replace("note.on_ms", "0.")),
        (FALLING, "all(&|_, y| y > foot)", "all(&|_, y| y > top)"),
    ], [FINGERS, PART]),
    ("the end of a note, every triangle", [
        (FALLING, OF, OF.replace("note.off_ms", "0.")),
        (FALLING, "        if !out {\n", "        if !out || true {\n"),
    ], [FINGERS, PART]),
    ("the key of a note, what is just out of a part", [
        (FALLING, OF, OF.replace("note.key", "0")),
        (FALLING, "const MORE: f32 = 2.;", "const MORE: f32 = 0.;"),
    ], [FINGERS, PART]),
    ("how many notes", [(FALLING, "            && self.notes.len() == notes.len()\n", "")], [FINGERS]),
    ("everything the places are found from", [
        (FALLING, "        if same {\n            return;", "        if same || self.found.len() >= notes.len() {\n            return;"),
    ], [PAINTED]),
    ("the places kept", [(FALLING, "        if same {\n            return;", "        if same && false {\n            return;")], [KEYS]),
    ("one lot of work for all the frames", [
        (SCREEN, "worked: self.worked.clone(),", "worked: falling::Worked::default(),"),
    ], [KEYS]),
    ("the poses kept", [
        (SCREEN, NOTIFY, "        self.hands.set_plan(self.hands.plan().cloned());\n" + NOTIFY),
    ], [KEYS]),
    ("one redraw", [
        (SCREEN, NOTIFY,
         "        cx.spawn(async move |this, cx| {\n"
         "            this.update(cx, |_, cx| cx.notify()).ok();\n"
         "        })\n        .detach();\n" + NOTIFY),
    ], [KEYS]),
]

whole = {path: path.read_text() for path in (FALLING, SCREEN)}


def changed(lot):
    texts = dict(whole)
    for path, old, new in lot:
        if texts[path].count(old) != 1:
            sys.exit(f"{texts[path].count(old)} times: {old!r}")
        texts[path] = texts[path].replace(old, new)
    return texts


# All of them first: a slip is said before anything is built.
lots = [(name, changed(lot), tests) for name, lot, tests in LOTS]
if "--check" in sys.argv:
    sys.exit(f"{len(lots)} lots apply")
subprocess.run(["cargo", "fetch", "--locked"], check=False)
for name, texts, tests in [("nothing taken away", whole, [FINGERS, PAINTED, PART, KEYS]), *lots]:
    for path, text in texts.items():
        if path.read_text() != text:
            path.write_text(text)
    print(f"\n=== {name}", flush=True)
    run = subprocess.run(
        ["cargo", "test", "--locked", "--bin", "gamme", "--", "--nocapture", *tests],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
    )
    shown = re.compile(r"^(test .*(ok|FAILED)$|test result|error|assertion|  left|  ?right|thread .*panicked|\d+ triangles|every triangle)")
    for line in run.stdout.splitlines():
        if shown.search(line):
            print(line[:300], flush=True)
