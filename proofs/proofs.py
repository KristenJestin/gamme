"""Throwaway: breaks each rule in turn and says how its test fails. Fails when a test does not."""
import re, subprocess, sys

PATH = "src/fingering.rs"
GOOD = open(PATH).read()


def price(name, value):
    return (rf"(const {name}: f64 = )[^;]*;", rf"\g<1>{value};")


def test(names):
    run = subprocess.run(
        ["cargo", "test", "--locked", "--bin", "gamme", "--", "--nocapture", "--test-threads", "1", *names],
        capture_output=True, text=True,
    )
    return run.stdout + run.stderr


T = "fingering::tests::"
CASES = [
    ("a short note is a rest", [price("REST", "0.1"), price("REST_AT_LEAST", "0.05")], "a_rest_lets_the_hand_start_afresh_at_any_tempo"),
]
wrong = []
for what, edits, name in CASES:
    text = GOOD
    for old, new in edits:
        text, count = re.subn(old, new, text)
        assert count == 1, (what, old, count)
    open(PATH, "w").write(text)
    out = test([T + name])
    failed = f"test {T}{name} ... FAILED" in out or "test result: FAILED. 0 passed; 1 failed" in out
    said = re.search(r"(?s)panicked at (.*?)\nnote: ", out)
    print(f"PROOF {'red' if failed else 'NOT RED'}: {what}: {name}\n    " + (said.group(1) if said else out[-800:]).replace("\n", "\n    "), flush=True)
    if not failed:
        wrong.append(what)
open(PATH, "w").write(GOOD)
print("not red:", wrong)
sys.exit(bool(wrong))
