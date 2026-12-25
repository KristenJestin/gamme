"""Breaks one rule of the exercises, and says which test must fail. Throwaway: never merged."""

import pathlib
import sys

EXERCISES, OFFERS, HOME = "src/exercises.rs", "src/offers.rs", "src/home.rs"
CARD, MANAGE, WAY = "src/exercise_card.rs", "src/manage.rs", "src/way.rs"

# The rule: the file, what is there, what takes its place, the test.
RULES = {
    "turn": (
        EXERCISES,
        "let _turn = config::turn(folder, config::OTHERS)?;",
        "std::fs::create_dir_all(folder)?;",
        "one_prepared_while_another_gamme_writes_waits_for_its_turn",
    ),
    "newer": (
        EXERCISES,
        "if before.is_newer {",
        "if false {",
        "a_newer_file_is_read_and_not_changed",
    ),
    "damaged": (
        EXERCISES,
        "let before = read(folder).map_err(io::Error::other)?;",
        "let before = read(folder).unwrap_or_default();",
        "a_damaged_file_stays_as_it_is_and_is_not_changed",
    ),
    "damaged-command": (
        EXERCISES,
        "let before = read(folder).map_err(io::Error::other)?;",
        "let before = read(folder).unwrap_or_default();",
        "exercises_that_cannot_be_read_or_are_a_newer_gamme_s_stay_as_they_are",
    ),
    "written-back": (
        EXERCISES,
        "let entries = self.entries.iter().map(|entry| match entry {",
        "let read = self.entries.iter().filter(|it| it.exercise().is_some());\n"
        "        let entries = read.map(|entry| match entry {",
        "what_cannot_be_read_of_a_file_is_written_back_as_it_was",
    ),
    "trim": (
        EXERCISES,
        "over.sort_unstable_by(|a, b| b.cmp(a));",
        "over.sort_unstable();",
        "those_over_go_when_they_are_too_many_and_those_offered_have_a_limit",
    ),
    "reason": (
        EXERCISES,
        "count if count > MOST_WHY =>",
        "count if count > MOST_WHY + 1 =>",
        "a_reason_is_one_line_of_plain_text_of_200_characters_at_most",
    ),
    "reason-command": (
        EXERCISES,
        "count if count > MOST_WHY =>",
        "count if count > MOST_WHY + 1 =>",
        "an_exercise_that_cannot_be_played_is_refused",
    ),
    "bars-command": (
        EXERCISES,
        "let measures = place(&names, first, last).ok_or_else(|| {",
        "let measures = place(&names, first, last).or(Some((1, 1))).ok_or_else(|| {",
        "an_exercise_that_cannot_be_played_is_refused",
    ),
    "speed-command": (
        MANAGE,
        "Ok(speed) if SPEEDS.contains(&speed) =>",
        "Ok(speed) if speed < 10_000 =>",
        "an_exercise_that_cannot_be_played_is_refused",
    ),
    "unknown-command": (
        MANAGE,
        "fn prepare(shelf: &Shelf, name: &str, wanted: Wanted) -> Result<Outcome, Fail> {\n"
        "    let listed = listed(shelf);\n"
        "    let found = find(&listed, name).ok_or_else(|| no_piece(name))?;",
        "fn prepare(shelf: &Shelf, name: &str, wanted: Wanted) -> Result<Outcome, Fail> {\n"
        "    let listed = listed(shelf);\n"
        "    let found = find(&listed, name).or(listed.first()).ok_or_else(|| no_piece(name))?;",
        "an_exercise_that_cannot_be_played_is_refused",
    ),
    "not-kept-command": (
        MANAGE,
        "let exercise = exercises::add(&folder, exercise)\n",
        "let exercise = exercises::add(&folder, exercise.clone())\n            .or(Ok::<_, std::io::Error>(exercise))\n",
        "an_exercise_that_cannot_be_kept_is_a_failure_that_is_said",
    ),
    "older-look": (
        OFFERS,
        "found.filter(|_| self.done == done)",
        "found.filter(|_| self.done >= done)",
        "what_the_player_does_wins_over_a_look_made_before",
    ),
    "quit": (
        OFFERS,
        ".spawn(async move { folder.map(|folder| left.write(&folder)) });",
        ".spawn(async move { folder.filter(|_| false).map(|folder| left.write(&folder)) });",
        "what_was_done_just_before_quitting_is_kept_in_order",
    ),
    "one-look": (
        OFFERS,
        "cx.background_executor().timer(EVERY).await;",
        "cx.background_executor().timer(EVERY * 100_000).await;",
        "one_that_arrives_is_said_and_moves_nothing_until_it_is_asked_for",
    ),
    "arrives": (
        HOME,
        "if self.taken.is_none() {\n            self.take_exercises(cx);",
        "if self.offers.is_some() {\n            self.take_exercises(cx);",
        "one_that_arrives_is_said_and_moves_nothing_until_it_is_asked_for",
    ),
    "first": (
        CARD,
        "Some(piece) => offered.ready.push((exercise.clone(), piece.clone())),",
        "Some(piece) => offered.ready.insert(0, (exercise.clone(), piece.clone())),",
        "the_first_prepared_is_first_and_three_are_shown",
    ),
    "three": (
        CARD,
        "pub const SHOWN: usize = 3;",
        "pub const SHOWN: usize = 4;",
        "the_first_prepared_is_first_and_three_are_shown",
    ),
    "aside": (
        HOME,
        "self.mark(id, Change::PutAside(exercises::now()), cx);",
        "self.mark(id, Change::Started(exercises::now()), cx);",
        "no_thanks_puts_it_aside_for_good_unless_undone",
    ),
    "each-undone": (
        HOME,
        "self.refused.push(id.to_owned());",
        "self.refused = vec![id.to_owned()];",
        "each_one_put_aside_can_be_undone_even_once_another_arrived",
    ),
    "double-click": (
        HOME,
        "if click.click_count() < 2 {",
        "if click.click_count() < 9 {",
        "the_second_click_of_a_double_one_puts_no_other_aside",
    ),
    "not-refused": (
        HOME,
        "its.any(|it| it.state() == exercises::State::PutAside)",
        "its.any(|it| it.state() != exercises::State::Finished)",
        "a_refusal_that_cannot_be_kept_does_not_hide_the_exercise",
    ),
    "changed": (
        EXERCISES,
        "sum.map_or(piece.id == self.piece, |sum| piece.has_file(sum))",
        "sum.map_or(piece.id == self.piece, |sum| piece.has_file(sum) || !sum.is_empty())",
        "an_exercise_on_a_piece_that_changed_opens_the_bars_it_names",
    ),
    "gone": (
        CARD,
        "None => offered\n                    .gone\n",
        "None if exercise.wait => {}\n                None => offered\n                    .gone\n",
        "a_piece_removed_since_is_said_with_the_way_to_get_it_back",
    ),
    "in-a-row": (
        HOME,
        '"{}: {}, three times in a row without a mistake."',
        '"{}: {}, three times without a mistake."',
        "one_done_today_is_a_line_that_offers_it_again_until_it_is_hidden",
    ),
    "carry-on": (
        HOME,
        ".children(instead)",
        ".children(instead.filter(|_| false))",
        "an_exercise_takes_the_main_card_and_the_piece_is_a_line_under_it",
    ),
    "never-played": (
        HOME,
        'button("Choose a piece").on_click(go)',
        'button("Choose a piece").disabled(true).on_click(go)',
        "who_never_played_has_the_exercise_and_a_way_to_a_first_piece",
    ),
    "none": (
        HOME,
        ".children(main)\n",
        ".children(self.offers.is_some().then(|| div().h(px(20.))))\n                            .children(main)\n",
        "without_an_exercise_the_page_is_the_one_it_was",
    ),
    "scrolls": (
        HOME,
        "            .overflow_y_scroll()\n            // A file dragged",
        "            .overflow_hidden()\n            // A file dragged",
        "the_page_scrolls_to_its_last_control_with_five_long_exercises",
    ),
    "wait": (
        WAY,
        "wait: set.wait,\n",
        "wait: false,\n",
        "an_exercise_is_its_own_bars_hand_speed_and_wait_wherever_the_guide_stands",
    ),
    "bars-opened": (
        WAY,
        "looped: Some(set.measures),\n",
        "looped: None,\n",
        "an_exercise_opens_its_piece_with_its_bars_and_one_that_arrives_waits_at_home",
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
