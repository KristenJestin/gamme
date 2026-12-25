"""Takes rules away, one lot at a time, and runs the tests that hold them: each must fail."""

import re
import subprocess
import sys
from pathlib import Path

FALLING, SCREEN = Path("src/falling.rs"), Path("src/play_screen.rs")
FINGERS, OUTLINE, PART = "the_fingers_kept_are", "the_outline_kept_is", "a_part_of_a_hand_has"
KEYS = "works_out_neither_the_hands"
OF = "let of = |note: &Note| (note.key, note.on_ms, note.off_ms);"
NOTIFY = "        cx.notify();\n    }\n\n    /// The transport hears the key that started a step"

LOTS = [
    ("what changes the room at the first key", [
        (SCREEN, "            if at == 0 {\n                chord.iter()", "            if at == 99 {\n                chord.iter()"),
        (SCREEN, "            falling::work_done();\n",
         "            let said = |table: &mut Table<'_>| {\n"
         "                let room = table.bounds(\"play-notes\");\n"
         "                let line = table.label(\"play-line\");\n"
         "                let sound = table.has(\"transport-sound\").then(|| table.label(\"transport-sound\"));\n"
         "                format!(\"{room:?} {line:?} {sound:?}\")\n"
         "            };\n"
         "            let before = said(&mut table);\n"
         "            falling::work_done();\n"),
        (SCREEN, "                let once = falling::Work {\n",
         "                eprintln!(\"SAID {at} {} before {before} after {}\", note.key, said(&mut table));\n"
         "                let once = falling::Work {\n"),
    ], [KEYS]),
    ("the layout, the area of the outline, the bounds of a part", [
        (FALLING, "self.layout == Some(*layout)\n", "true\n"),
        (FALLING, "kept.area == area && ", ""),
        (FALLING, "        part.bounds = self.path.bounds;\n", ""),
    ], [FINGERS, OUTLINE, PART]),
    ("the start of a note, the origin of the outline, too few triangles", [
        (FALLING, OF, OF.replace("note.on_ms", "0.")),
        (FALLING, "kept.origin == origin && ", ""),
        (FALLING, "all(&|_, y| y > foot)", "all(&|_, y| y > top)"),
    ], [FINGERS, OUTLINE, PART]),
    ("the end of a note, the line of the outline, every triangle", [
        (FALLING, OF, OF.replace("note.off_ms", "0.")),
        (FALLING, " && kept.frame.line == frame.line", ""),
        (FALLING, "            if !out {\n", "            if !out || true {\n"),
    ], [FINGERS, OUTLINE, PART]),
    ("the key of a note", [(FALLING, OF, OF.replace("note.key", "0"))], [FINGERS]),
    ("how many notes", [(FALLING, "            && self.notes.len() == notes.len()\n", "")], [FINGERS]),
    ("the fingers kept", [(FALLING, "        if same {\n            return;", "        if same && false {\n            return;")], [KEYS]),
    ("the outlines kept", [(FALLING, "        if !same {\n", "        if !same || true {\n")], [KEYS]),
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
for name, texts, tests in [("nothing taken away", whole, [FINGERS, OUTLINE, PART, KEYS]), *lots]:
    for path, text in texts.items():
        if path.read_text() != text:
            path.write_text(text)
    print(f"\n=== {name}", flush=True)
    run = subprocess.run(
        ["cargo", "test", "--locked", "--bin", "gamme", "--", "--nocapture", *tests],
        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
    )
    shown = re.compile(r"^(test .*(ok|FAILED)$|test result|error|  +--> |assertion|  left|  ?right|thread .*panicked|SAID|.* panicked at)")
    for line in run.stdout.splitlines():
        if shown.search(line) or "SAID" in line:
            print(line[:900], flush=True)
