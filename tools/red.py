"""Breaks one rule of the exercises on the play screen, and says which test must fail. Throwaway."""

import pathlib
import sys

EXERCISES, OFFERS, HOME = "src/exercises.rs", "src/offers.rs", "src/home.rs"
PLAY, EVENTS = "src/play_screen.rs", "src/events.rs"

# The rule: the file, what is there, what takes its place, the test.
RULES = {
    "in-a-row": (
        PLAY,
        "let learned = self.learned(cx);\n        let is_over",
        "let learned = self.learned(cx) || matches!(&self.state, State::Ready(ready) \
if ready.transport.read(cx).rounds_over() >= 4);\n        let is_over",
        "an_exercise_is_done_after_three_times_in_a_row_and_not_before",
    ),
    "hand": (
        PLAY,
        "&& practice.choice() == given.set.choice()",
        "&& practice.choice().wait == given.set.choice().wait",
        "with_another_hand_the_exercise_does_not_finish",
    ),
    "speed": (
        PLAY,
        "&& ready.clock.speed().percent() == given.set.speed",
        "&& ready.clock.speed().percent() > 0",
        "at_another_speed_the_exercise_does_not_finish",
    ),
    "wait": (
        PLAY,
        "&& practice.choice() == given.set.choice()",
        "&& practice.choice().playing == given.set.choice().playing",
        "with_the_music_waiting_the_exercise_does_not_finish",
    ),
    "bars": (
        PLAY,
        "&& practice.repeat() == Some(&given.set.repeat())",
        "&& practice.repeat().is_some()",
        "on_other_bars_the_exercise_does_not_finish",
    ),
    "memory-by-hand": (
        PLAY,
        "let given = self.opening.exercise.as_deref().filter(|it| it.is_on)?;",
        "let given = self.opening.exercise.as_deref()?;",
        "the_same_settings_put_back_by_hand_are_not_the_exercise",
    ),
    "memory-his-goal": (
        PLAY,
        "let given = self.opening.exercise.as_deref().filter(|it| it.is_on)?;",
        "let given = self.opening.exercise.as_deref()?;",
        "three_times_he_asked_for_himself_are_not_the_exercise",
    ),
    "memory-guide": (
        PLAY,
        "let given = self.opening.exercise.as_deref().filter(|it| it.is_on)?;",
        "let given = self.opening.exercise.as_deref()?;",
        "out_of_the_guide_he_chooses_and_is_not_in_the_exercise",
    ),
    "not-his-choice": (
        PLAY,
        "if !this.is_on_its_bars(cx) {",
        "if this.prepared(cx).is_none() {",
        "a_wait_changed_on_the_bars_of_an_exercise_is_not_kept_with_the_piece",
    ),
    "his-hands-back": (
        PLAY,
        "let his = his.filter(|_| self.is_on_its_bars(cx));",
        "let his = his.filter(|_| false);",
        "the_hands_he_had_chosen_are_back_once_the_exercise_is_given_up",
    ),
    "page-stays": (
        PLAY,
        "if let Some(given) = self.given(cx) {\n                return Some(self.exercise_done_shown(",
        "if let Some(given) = self.prepared(cx) {\n                return Some(self.exercise_done_shown(",
        "the_page_of_an_exercise_done_stays_when_the_piano_goes",
    ),
    "arrows": (
        PLAY,
        "let held = self.prepared(cx).map(|given| given.set.measures);",
        "let held = self.prepared(cx).map(|given| given.set.measures).filter(|_| false);",
        "the_arrows_stay_in_the_bars_of_a_prepared_exercise",
    ),
    "started-by-tab": (
        PLAY,
        "it.id == id && it.started.is_none()",
        "it.id == id && it.started.is_some()",
        "one_listened_to_starts_by_its_tab",
    ),
    "parts": (
        PLAY,
        "        // Other notes are his: its tab takes the exercise up with them.\n"
        "        self.leave_the_exercise();\n",
        "",
        "parts_given_to_other_hands_leave_the_exercise_until_its_tab",
    ),
    "nothing-to-play": (
        PLAY,
        "        if !has_notes {\n            let words = format!(\"{hand}: nothing",
        "        if !has_notes && set.speed == 1 {\n            let words = format!(\"{hand}: nothing",
        "parts_given_to_other_hands_leave_the_exercise_until_its_tab",
    ),
    "next": (
        PLAY,
        "of.id == it.id && of.is_offered()",
        "of.id == it.id",
        "an_exercise_done_leads_to_the_next_that_still_waits",
    ),
    "carry-on": (
        PLAY,
        "(None, Some(instead)) => Then::CarryOn(Box::new(instead.piece.clone())),",
        "(None, Some(_)) => Then::Choose,",
        "the_last_exercise_done_leads_back_to_the_piece_he_had_stopped_in",
    ),
    "session": (
        PLAY,
        "offers.read(cx).played_in(&id, session);",
        "drop(session);",
        "the_session_an_exercise_is_played_in_is_kept_with_it",
    ),
    "opened-is-started": (
        HOME,
        "self.mark(&exercise.id, Change::Started(exercises::now()), cx);",
        "self.mark(&exercise.id, Change::Hidden, cx);",
        "the_end_of_an_exercise_opens_the_next_or_the_guide_or_the_pieces",
    ),
    "closing": (
        EVENTS,
        "over.recv_timeout(within) == Err(",
        "over.recv_timeout(within + Duration::from_secs(600)) == Err(",
        "closing_ends_though_a_sender_hangs",
    ),
    "quit": (
        OFFERS,
        "let written = last_writes::spawn(write, cx);",
        "let (say, written) = async_channel::bounded(1);\n"
        "        let write = async move { say.try_send(write.await).ok() };\n"
        "        cx.background_executor().spawn(write).detach();",
        "what_was_done_just_before_quitting_is_kept_in_order_though_another_gamme_writes",
    ),
    "announced-once": (
        EXERCISES,
        "if *exercise != before {",
        "if before.id == id {",
        "each_thing_done_is_announced_once",
    ),
    "announced-kept": (
        OFFERS,
        "exercises::mark(folder, &done)?.into_iter().for_each(tell);",
        "let asked = done.iter().map(|(id, change)| Made {\n"
        "                exercise: id.clone(),\n"
        "                piece: Default::default(),\n"
        "                change: change.clone(),\n"
        "            });\n"
        "            asked.for_each(tell);\n"
        "            exercises::mark(folder, &done)?;",
        "what_cannot_be_kept_is_not_announced",
    ),
}


def main(rule):
    path, there, instead, test = RULES[rule]
    path = pathlib.Path(path)
    text = path.read_text()
    assert text.count(there) == 1, f"{rule}: {text.count(there)} times in {path}"
    path.write_text(text.replace(there, instead))
    print(test)


if __name__ == "__main__":
    if sys.argv[1:] == ["check"]:
        for rule, (path, there, _, test) in RULES.items():
            count = pathlib.Path(path).read_text().count(there)
            sources = [*pathlib.Path("src").glob("*.rs"), *pathlib.Path("tests").glob("*.rs")]
            tests = sum(f"fn {test}(" in source.read_text() for source in sources)
            print("ok " if (count, tests) == (1, 1) else "BAD", rule, count, tests)
        print(list(RULES))
    elif sys.argv[1] == "shard":
        print(*list(RULES)[int(sys.argv[2]) :: 4])
    else:
        main(sys.argv[1])
