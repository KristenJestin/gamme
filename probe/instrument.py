"""Puts the probe in the sources of a commit, in place. What a commit does not have is said and left out."""

import re
import sys
from pathlib import Path

SRC = Path(sys.argv[1] if len(sys.argv) > 1 else "src")


def body(text: str, start: str, name: str, after: int = 0) -> str:
    """A span at the start of the body of the first function whose line starts with `start`."""
    lines = text.split("\n")
    for at, line in enumerate(lines):
        if at < after or not line.startswith(start):
            continue
        end = next(i for i in range(at, len(lines)) if lines[i].endswith("{"))
        lines.insert(end + 1, f'let _probe = crate::probe::span("{name}");')
        return "\n".join(lines)
    print(f"no {start!r}", file=sys.stderr)
    return text


def swap(text: str, old: str, new: str) -> str:
    if text.count(old) != 1:
        sys.exit(f"{text.count(old)} times: {old!r}")
    return text.replace(old, new)


main = SRC / "main.rs"
text = main.read_text()
first = re.search(r"^mod \w+;$", text, re.M)
main.write_text(text[: first.start()] + "mod probe;\n" + text[first.start() :])
(SRC / "probe.rs").write_text((Path(__file__).parent / "probe.rs").read_text())

falling = SRC / "falling.rs"
text = falling.read_text()
for start, name in [
    ("fn paint(", "4 paint of the notes and keys"),
    ("fn bands(", "5 bands found"),
    ("    fn paint(&self, layout: &Layout, strength", "5 bands painted"),
    ("fn hand_shape(", "5 hand shape"),
    ("fn brackets(", "5 brackets"),
    ("fn hand_numbers(", "5 hand numbers"),
    ("fn turn_words(", "5 turn words"),
    ("fn finger_names(", "5 finger names"),
    ("fn bubbles(", "5 bubbles"),
    ("fn outline(", "6 outlines built"),
    ("fn unrolled(", "5 unrolled"),
    ("fn notes_on(", "5 notes on"),
    ("    fn finger(", "6 finger placed"),
    ("    fn paint(self, origin", "6 shapes"),
]:
    text = body(text, start, name)
loop = "    for (own, &(index, ref note)) in played.iter().enumerate() {\n"
text = swap(text, loop, '    let probed = crate::probe::span("5 fingers on the notes");\n' + loop)
names = "    // The names of the bars, over the lines they start at"
text = swap(text, names, "    drop(probed);\n" + names)
falling.write_text(text)

screen = SRC / "play_screen.rs"
text = screen.read_text()
rendered = next(i for i, l in enumerate(text.split("\n")) if l == "impl Render for PlayScreen {")
text = body(text, "    fn render(", "3 render of the screen", rendered)
for start, name in [
    ("    fn move_hands(", "4 move_hands"),
    ("    fn play_body(", "4 play_body"),
    ("    fn guide_on_the_notes(", "5 guide on the notes"),
    ("    fn keys_now(", "5 keys now"),
    ("    fn look_at_the_bar(", "4 look at the bar"),
]:
    text = body(text, start, name)
strike = """            self.screen
                .update(self.cx, |screen, cx| screen.on_played(played, cx));
"""
before, struck = text.split("        fn strike(")
text = before + "        fn strike(" + struck.replace(
    strike,
    """            crate::probe::begin();
            let whole = crate::probe::span("1 key and its redraw");
            self.screen.update(self.cx, |screen, cx| {
                let _handled = crate::probe::span("2 key handled");
                screen.on_played(played, cx);
            });
            drop(whole);
            crate::probe::end();
""",
    1,
)
assert "probe::end" in text.split("        fn strike(")[1][:900]
hands = "show_the_hands" in text
probes = (Path(__file__).parent / "scenes.rs").read_text()
probes = probes.replace("SHOW_THE_HANDS", "table.show_the_hands(shown);" if hands else "let _ = shown;")
dense = "    /// Half a minute of sixty-four notes a second, on both hands.\n"
text = swap(text, dense, probes + "\n" + dense)
screen.write_text(text)

if (SRC / "hand_view.rs").exists():
    view = SRC / "hand_view.rs"
    text = view.read_text()
    for start, name in [
        ("    pub fn missing(", "5 poses missing"),
        ("    pub fn frame(", "5 hands at the frame"),
        ("    fn ahead(", "6 hand ahead"),
    ]:
        text = body(text, start, name)
    view.write_text(text)
