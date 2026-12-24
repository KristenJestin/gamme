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
    ("a rest never counts", [price("REST", "9.")], "a_rest_lets_the_hand_start_afresh_at_any_tempo"),
    ("a short note is a rest", [price("REST", "0.1")], "a_rest_lets_the_hand_start_afresh_at_any_tempo"),
    ("moving costs as much after a rest", [price("MOVE_AFTER_REST", "1.")], "the_hand_moves_at_ease_over_a_rest"),
    ("an overlap is told in ms alone", [price("OVERLAP", "0.")], "notes_that_overlap_a_little_are_a_line_at_any_tempo"),
    ("a grace note is over the note before", [price("QUICK_MS", "0.")], "a_grace_note_is_not_struck_over_the_note_it_follows"),
    ("a triplet's rest is none", [price("REST", "0.35")], "a_rest_lets_the_hand_start_afresh_at_any_tempo"),
    ("a rest is told by the step alone", [price("REST_AT_LEAST", "0.3")], "a_rest_is_told_beside_a_long_note_too"),
    ("a rest is told by the next note alone", [price("REST_AT_LEAST", "0.")], "a_rest_is_told_beside_a_long_note_too"),
    ("a rest need not stand out", [price("STANDS_OUT", "0.")], "detached_notes_have_the_fingers_of_a_line"),
    ("a grace note takes no time", [(r"if is_quick \{ off_ms \} else \{ on_ms \}", "on_ms")], "a_grace_note_changes_nothing_with_the_tempo"),
    ("held by the length of the chord", [(r"\n        \.chain\(next_ms\)", "")], "a_key_held_past_the_next_strikes_is_held_under_a_long_chord"),
    ("narrow chords keep their fingers", [(r"(const WIDE_SHAPE: i32 = )7", r"\g<1>0")], "thirds_in_a_row_take_turns"),
    ("a minor triad is another shape", [(r"\.abs\(\) <= 1\)", ".abs() <= 0)")], "a_chord_moved_whole_keeps_its_fingers"),
    ("a chord of the same shape may change", [price("SAME_SHAPE", "0.")], "a_chord_moved_whole_keeps_its_fingers"),
    ("fingers may be cramped", [price("CRAMPED", "0.")], "plain_chords_have_the_fingers_the_methods_teach"),
    ("the thumb on black", [price("THUMB_ON_BLACK", "0.")], "the_thumb_keeps_off_the_black_keys"),
    ("the thumb on black in a chord", [price("BLACK_IN_CHORD", "0.")], "the_thumb_keeps_off_the_black_keys"),
    ("another finger on a key again", [price("OTHER_FINGER", "0.")], "a_key_struck_again_keeps_its_finger"),
    ("the little finger as strong", [price("FIFTH", "0.")], "the_little_finger_is_at_ease_in_a_chord_only"),
    ("the little finger as weak in a chord", [price("FIFTH_IN_CHORD", "0.9")], "the_little_finger_is_at_ease_in_a_chord_only"),
    ("a chord is forgotten at once", [price("FROM_CHORD", "0.")], "a_note_after_a_chord_has_a_finger_of_its_own"),
    ("a key held may change", [price("HELD_CHANGED", "0.")], "a_key_held_gives_its_finger_to_no_other"),
    ("a piece out of the lists", [(r'        "scarlatti-k-32\.mxl",\n', ""), (r"KEPT_APART: \[&str; 9\]", "KEPT_APART: [&str; 8]")],
     "every_published_piece_with_fingers_is_measured"),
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
