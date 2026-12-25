//! The score, the combo and the accuracy of a run (design §5.2), from its judgements, as it is
//! played. Pure: the transport (`transport.rs`) feeds it what the judge (`judge.rs`) said.
//!
//! - **Points**: perfect 100, good 70, late 30, missed and wrong 0, each multiplied by the combo
//!   it is part of, capped at [`COMBO_CAP`].
//! - **Combo**: the notes struck in a row, each counting itself (the first is ×1), back to 0 at a
//!   note missed or a wrong key. A late note keeps it going.
//! - **Accuracy**: the share of the notes judged (perfect, good, late, missed) that were perfect or
//!   good. A wrong key is no note: it breaks the combo and scores nothing, and leaves the accuracy.
//!   A note judged again (a passage looped, or gone back to) counts there as it was the first time:
//!   the accuracy is that of the run without the loop.
//! - **The wait** has no timing (`judge.rs`): a note struck under it earns [`WAITED`] points, times
//!   the combo as the others. It is left out of the accuracy, which would be 100 % for any note
//!   struck, and counted apart, to be said.
//!
//! - **The bonus** of the keys held (`hold.rs`) is counted apart from the score: a note held for its
//!   written length adds half of what its press earned, the combo in it, and one let go early its share
//!   of that. Nothing else changes with it, so the score is what it was before there was a bonus, and
//!   the best scores compare.
//!
//! The judge says a miss some 350 ms after its note, after the keys struck for the notes that
//! follow. The combo is that of the piece's order, by pass then moment: a judgement that comes
//! behind others is put in its place, and what follows it is counted again: only a few, as a
//! miss is never far behind.
//!
//! **The score never goes down**: counted again with the combo broken, the notes struck since a miss
//! are worth less than was shown. The score then holds where it was until the count catches up. When
//! it has no time to, the last notes missed, the run ends on what was shown, a little above the
//! strict count. The bonus holds in the same way, and where a key was let go a little before it was said
//! to be: what was shown too soon is made up by the next keys held, never added to them.

use std::collections::HashMap;

use crate::hold::FULL;
use crate::judge::{Grade, Judgement};

/// The most the combo multiplies a note's points by.
pub const COMBO_CAP: u32 = 10;

/// What a note struck under the wait is worth before the combo.
pub const WAITED: u64 = 50;

/// What a note judged `grade` is worth before the combo, `timed` or under the wait.
pub fn points(grade: Grade, timed: bool) -> u64 {
    match grade {
        Grade::Missed | Grade::Wrong => 0,
        _ if !timed => WAITED,
        Grade::Perfect => 100,
        Grade::Good => 70,
        Grade::Late => 30,
    }
}

/// Where a run stands, after the judgements counted so far.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Standing {
    pub score: u64,
    /// What the keys held earned, which is not in the score.
    pub bonus: u64,
    /// The notes struck in a row since the last miss or wrong key.
    pub combo: u32,
    pub best_combo: u32,
    /// The notes judged with timing (perfect, good, late, missed), each the first time alone.
    pub notes: u32,
    /// Of them, those perfect or good.
    pub accurate: u32,
    /// The notes judged under the wait, struck or missed.
    pub waited: u32,
    /// The wrong keys, timed or not.
    pub wrong: u32,
}

impl Standing {
    /// The share of the timed notes perfect or good, in percent, rounded down (100 is all of
    /// them); none before the first timed note.
    pub fn accuracy(&self) -> Option<u32> {
        (self.notes > 0).then(|| {
            u32::try_from(u64::from(self.accurate) * 100 / u64::from(self.notes)).unwrap_or(100)
        })
    }

    /// The combo's multiplier now.
    #[cfg(test)]
    pub fn multiplier(&self) -> u32 {
        self.combo.clamp(1, COMBO_CAP)
    }

    /// `self` after a judgement, in the piece's order; `first` when its note was not judged before,
    /// `held` how much of its length it was held.
    fn after(mut self, grade: Grade, timed: bool, first: bool, held: u32) -> Self {
        let breaks = matches!(grade, Grade::Missed | Grade::Wrong);
        self.combo = if breaks { 0 } else { self.combo + 1 };
        self.best_combo = self.best_combo.max(self.combo);
        let earned = points(grade, timed) * u64::from(self.combo.min(COMBO_CAP));
        self.score += earned;
        self.bonus +=
            earned.max(100) * u64::from(if held > 0 { FULL } else { 0 }) / u64::from(2 * FULL);
        match (grade, timed) {
            (Grade::Wrong, _) => self.wrong += 1,
            (_, false) => self.waited += 1,
            (_, true) if !first => {}
            (_, true) => {
                self.notes += 1;
                if matches!(grade, Grade::Perfect | Grade::Good) {
                    self.accurate += 1;
                }
            }
        }
        self
    }
}

/// A judgement counted: its place in the piece's order, and where the run stood after it.
#[derive(Clone, Copy, Debug)]
struct Counted {
    pass: u32,
    at_ms: f64,
    /// The order it came in: two at the same moment (a chord) keep it.
    came: usize,
    note: Option<usize>,
    grade: Grade,
    timed: bool,
    /// Whether its note was judged in no pass before.
    first: bool,
    /// How much of its length its key was held, in thousandths ([`FULL`]).
    held: u32,
    after: Standing,
}

impl Counted {
    fn before(&self, other: &Counted) -> bool {
        self.pass
            .cmp(&other.pass)
            .then(self.at_ms.total_cmp(&other.at_ms))
            .then(self.came.cmp(&other.came))
            .is_lt()
    }
}

/// The judgements of one run counted in the piece's order (see the module).
#[derive(Clone, Debug, Default)]
pub struct Tally {
    /// The judge's run they are of: another one starts the tally afresh.
    run: u64,
    /// In the piece's order.
    counted: Vec<Counted>,
    /// The notes judged so far, and the first pass each was judged in.
    notes: HashMap<usize, u32>,
    /// The highest score the run had: it never goes down (see the module).
    held: u64,
    /// The highest bonus, for the same reason.
    held_bonus: u64,
}

impl Tally {
    /// The tally of `judgements`, all of one run, in the order they were made.
    pub fn of(judgements: &[Judgement]) -> Self {
        let mut tally = Self::default();
        tally.follow(0, judgements);
        tally
    }

    /// Catches up with the judge: `run` is which run it is on, `judgements` that run's, in the
    /// order they were made. Returns those it had not counted yet.
    pub fn follow<'a>(&mut self, run: u64, judgements: &'a [Judgement]) -> &'a [Judgement] {
        if run != self.run || judgements.len() < self.counted.len() {
            self.run = run;
            self.counted.clear();
            self.notes.clear();
            self.held = 0;
            self.held_bonus = 0;
        }
        let new = &judgements[self.counted.len()..];
        for judgement in new {
            self.push(judgement);
        }
        new
    }

    pub fn standing(&self) -> Standing {
        let strict = self.counted.last().map(|c| c.after).unwrap_or_default();
        Standing {
            score: self.held,
            bonus: self.held_bonus,
            ..strict
        }
    }

    fn push(&mut self, judgement: &Judgement) {
        let (note, pass) = (judgement.note, judgement.pass);
        let known = note.and_then(|note| self.notes.get(&note).copied());
        let first = note.is_some() && known.is_none_or(|known| pass < known);
        if let Some(note) = note.filter(|_| first) {
            self.notes.insert(note, pass);
        }
        let new = Counted {
            pass,
            at_ms: judgement.at_ms,
            came: self.counted.len(),
            note,
            grade: judgement.grade,
            timed: judgement.timed,
            first,
            held: 0,
            after: Standing::default(),
        };
        // From the end: what comes late is never far behind.
        let at = self
            .counted
            .iter()
            .rposition(|counted| counted.before(&new))
            .map_or(0, |before| before + 1);
        self.counted.insert(at, new);
        // In a loop shorter than a note's window, the next pass may be judged before this one.
        if first && known.is_some() {
            for later in self.counted[at + 1..].iter_mut() {
                later.first &= later.note != note;
            }
        }
        self.count_from(at);
    }

    /// How much of their length the keys of these judgements were held, in thousandths ([`FULL`]), each
    /// by its place in the run. Those the tally has not counted are left aside.
    pub fn hold(&mut self, held: impl IntoIterator<Item = (usize, u32)>) {
        let mut from: Option<usize> = None;
        for (judged, held) in held {
            // From the end: a key held was struck lately.
            let place = self.counted.iter().rposition(|it| it.came == judged);
            if let Some(at) = place.filter(|&at| self.counted[at].held != held) {
                self.counted[at].held = held;
                from = Some(from.map_or(at, |from| from.min(at)));
            }
        }
        if let Some(from) = from {
            self.count_from(from);
        }
    }

    /// Counts again from the place `at` on.
    fn count_from(&mut self, at: usize) {
        let mut standing = match at {
            0 => Standing::default(),
            _ => self.counted[at - 1].after,
        };
        for counted in &mut self.counted[at..] {
            standing = standing.after(counted.grade, counted.timed, counted.first, counted.held);
            counted.after = standing;
        }
        self.held = self.held.max(standing.score);
        self.held_bonus = standing.bonus;
        self.held += standing.bonus;
    }
}

/// `12 345`: the score, its thousands apart.
pub fn grouped(score: u64) -> String {
    let digits = score.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push('\u{202f}');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The note judged is the one at `at_ms`.
    fn judged(grade: Grade, pass: u32, at_ms: f64) -> Judgement {
        Judgement {
            grade,
            key: 60,
            note: (grade != Grade::Wrong).then_some(at_ms as usize),
            measure: 0,
            pass,
            offset_ms: None,
            timed: true,
            speed: 1.,
            at_ms,
        }
    }

    fn untimed(grade: Grade, at_ms: f64) -> Judgement {
        Judgement {
            timed: false,
            ..judged(grade, 0, at_ms)
        }
    }

    use Grade::{Good, Late, Missed, Perfect, Wrong};

    #[test]
    fn each_note_is_worth_its_points_times_its_combo() {
        let run = [
            judged(Perfect, 0, 0.),
            judged(Good, 0, 500.),
            judged(Late, 0, 1000.),
        ];
        let standing = Tally::of(&run).standing();
        assert_eq!(standing.score, 100 + 70 * 2 + 30 * 3);
        assert_eq!((standing.combo, standing.best_combo), (3, 3));
        assert_eq!(standing.multiplier(), 3);
        assert_eq!((standing.notes, standing.accurate), (3, 2));
        assert_eq!(standing.accuracy(), Some(66), "rounded down");
    }

    #[test]
    fn a_miss_or_a_wrong_key_breaks_the_combo() {
        let run = [
            judged(Perfect, 0, 0.),
            judged(Perfect, 0, 500.),
            judged(Missed, 0, 1000.),
            judged(Perfect, 0, 1500.),
            judged(Wrong, 0, 1700.),
            judged(Perfect, 0, 2000.),
        ];
        let standing = Tally::of(&run).standing();
        // 100, 200, the miss, 100, the wrong key, 100.
        assert_eq!(standing.score, 100 + 200 + 100 + 100);
        assert_eq!((standing.combo, standing.best_combo), (1, 2));
        // The wrong key is no note: four of five notes were accurate.
        assert_eq!((standing.notes, standing.wrong), (5, 1));
        assert_eq!(standing.accuracy(), Some(80));
    }

    #[test]
    fn the_multiplier_stops_at_the_cap() {
        let run: Vec<Judgement> = (0..15)
            .map(|n| judged(Perfect, 0, f64::from(n) * 100.))
            .collect();
        let standing = Tally::of(&run).standing();
        let below: u64 = (1..=u64::from(COMBO_CAP)).map(|combo| 100 * combo).sum();
        let above = 100 * u64::from(COMBO_CAP) * (15 - u64::from(COMBO_CAP));
        assert_eq!(standing.score, below + above);
        assert_eq!(standing.combo, 15);
        assert_eq!(standing.multiplier(), COMBO_CAP);
        assert_eq!(standing.accuracy(), Some(100));
    }

    #[test]
    fn a_miss_said_after_later_hits_is_counted_in_its_place() {
        // As the judge says them: the notes at 1000 and 1200 struck, then the one at 800 missed.
        let made = [
            judged(Perfect, 0, 500.),
            judged(Perfect, 0, 1000.),
            judged(Perfect, 0, 1200.),
            judged(Missed, 0, 800.),
        ];
        let mut tally = Tally::default();
        tally.follow(0, &made[..3]);
        assert_eq!(tally.standing().combo, 3);
        assert_eq!(tally.standing().score, 100 + 200 + 300);
        tally.follow(0, &made);
        let standing = tally.standing();
        // In the piece's order: perfect, missed, perfect, perfect.
        assert_eq!(standing.combo, 2);
        assert_eq!(standing.best_combo, 2);
        // The same as counting them in the piece's order at once, but for the score, held.
        let ordered = [made[0], made[3], made[1], made[2]];
        let strict = Tally::of(&ordered).standing();
        assert_eq!(strict.score, 100 + 100 + 200);
        let score = standing.score;
        assert_eq!(Standing { score, ..strict }, standing);
    }

    /// The score after each of `made`, as the player sees it.
    fn scores(made: &[Judgement]) -> Vec<u64> {
        let mut tally = Tally::default();
        (1..=made.len())
            .map(|told| {
                tally.follow(0, &made[..told]);
                tally.standing().score
            })
            .collect()
    }

    #[test]
    fn the_score_holds_until_the_count_catches_up_with_a_miss_said_late() {
        let made = [
            judged(Perfect, 0, 500.),
            judged(Perfect, 0, 1000.),
            judged(Perfect, 0, 1200.),
            judged(Missed, 0, 800.),
            judged(Late, 0, 1600.),
            judged(Perfect, 0, 2000.),
        ];
        // Strictly 400 once the miss is said, then 490, then 890: the row broke at its note.
        assert_eq!(scores(&made), [100, 300, 600, 600, 600, 890]);
        assert_eq!(Tally::of(&made).standing().combo, 4);
    }

    #[test]
    fn a_run_whose_last_notes_are_missed_keeps_the_score_it_showed() {
        let made = [
            judged(Perfect, 0, 500.),
            judged(Perfect, 0, 1000.),
            judged(Perfect, 0, 1200.),
            judged(Missed, 0, 800.),
            judged(Missed, 0, 1300.),
            judged(Missed, 0, 1400.),
        ];
        assert_eq!(scores(&made), [100, 300, 600, 600, 600, 600]);
        // What the end of the run says and keeps, counted again from its judgements.
        let standing = Tally::of(&made).standing();
        assert_eq!((standing.score, standing.combo), (600, 0));
        // Another run starts from nothing.
        let mut tally = Tally::of(&made);
        tally.follow(1, &made[3..4]);
        assert_eq!(tally.standing().score, 0);
    }

    #[test]
    fn a_miss_or_a_wrong_key_takes_no_point_away() {
        let made = [
            judged(Perfect, 0, 0.),
            judged(Perfect, 0, 500.),
            judged(Wrong, 0, 700.),
            judged(Missed, 0, 1000.),
            untimed(Wrong, 1500.),
            untimed(Missed, 2000.),
        ];
        assert_eq!(scores(&made), [100, 300, 300, 300, 300, 300]);
    }

    #[test]
    fn passes_come_before_moments() {
        // The loop wrapped: the second pass's first note is earlier in the piece, later in the run.
        let made = [
            judged(Perfect, 0, 3000.),
            judged(Perfect, 1, 1000.),
            judged(Missed, 0, 3500.),
        ];
        let standing = Tally::of(&made).standing();
        assert_eq!(standing.combo, 1, "the miss of pass 0 comes before pass 1");
        // Held where it was before the miss was said: the strict count is 200.
        assert_eq!(standing.score, 100 + 200);
    }

    #[test]
    fn a_note_played_again_is_as_accurate_as_the_first_time() {
        let made = [
            judged(Missed, 0, 0.),
            judged(Perfect, 0, 500.),
            judged(Perfect, 1, 0.),
            judged(Missed, 1, 500.),
            judged(Perfect, 2, 0.),
            judged(Perfect, 2, 500.),
        ];
        let standing = Tally::of(&made).standing();
        assert_eq!((standing.notes, standing.accurate), (2, 1));
        assert_eq!(standing.accuracy(), Some(50));
        // Each time earns its points: 100 and 200, the miss, then 100 and 200.
        assert_eq!((standing.score, standing.combo), (600, 2));
    }

    /// A loop shorter than a note's window: struck for the next pass before it is said missed.
    #[test]
    fn a_miss_said_after_the_next_pass_is_still_the_first_time() {
        let made = [judged(Good, 1, 0.), judged(Missed, 0, 0.)];
        let mut tally = Tally::of(&made[..1]);
        assert_eq!(tally.standing().accuracy(), Some(100));
        tally.follow(0, &made);
        assert_eq!(tally.standing().accuracy(), Some(0));
        assert_eq!(tally.standing().notes, 1);
    }

    #[test]
    fn a_note_waited_for_the_first_time_stays_out_of_the_accuracy() {
        let made = [
            untimed(Perfect, 0.),
            judged(Missed, 0, 500.),
            judged(Perfect, 1, 0.),
        ];
        let standing = Tally::of(&made).standing();
        assert_eq!((standing.notes, standing.waited), (1, 1));
        assert_eq!(standing.accuracy(), Some(0));
    }

    #[test]
    fn a_chord_keeps_the_order_its_notes_came_in() {
        let made = [
            judged(Perfect, 0, 1000.),
            judged(Good, 0, 1000.),
            judged(Missed, 0, 1000.),
        ];
        let standing = Tally::of(&made).standing();
        assert_eq!(standing.score, 100 + 70 * 2);
        assert_eq!(standing.combo, 0);
    }

    #[test]
    fn the_wait_earns_fifty_times_the_combo() {
        let made = [
            untimed(Perfect, 0.),
            untimed(Perfect, 500.),
            untimed(Wrong, 700.),
            untimed(Perfect, 1000.),
        ];
        let standing = Tally::of(&made).standing();
        // 50, 100, the wrong key, 50.
        assert_eq!(standing.score, 50 + 50 * 2 + 50);
        assert_eq!(standing.accuracy(), None);
        assert_eq!((standing.waited, standing.wrong), (3, 1));
        assert_eq!((standing.combo, standing.best_combo), (1, 2));
        // The wait turned off: the combo it built multiplies the timed notes.
        let mut more = made.to_vec();
        more.push(judged(Perfect, 0, 1500.));
        assert_eq!(Tally::of(&more).standing().score, 200 + 100 * 2);
    }

    #[test]
    fn the_wait_s_multiplier_stops_at_the_cap() {
        let made: Vec<Judgement> = (0..12)
            .map(|n| untimed(Perfect, f64::from(n) * 100.))
            .collect();
        let below: u64 = (1..=10).map(|combo| 50 * combo).sum();
        assert_eq!(Tally::of(&made).standing().score, below + 2 * 500);
    }

    #[test]
    fn each_part_of_a_run_earns_by_its_own_rule() {
        // The wait off, on, then off again.
        let made = [
            judged(Perfect, 0, 0.),
            judged(Good, 0, 500.),
            untimed(Perfect, 1000.),
            untimed(Perfect, 1500.),
            judged(Late, 0, 2000.),
            judged(Perfect, 0, 2500.),
        ];
        let standing = Tally::of(&made).standing();
        assert_eq!(
            standing.score,
            100 + 70 * 2 + 50 * 3 + 50 * 4 + 30 * 5 + 100 * 6
        );
        assert_eq!((standing.notes, standing.waited), (4, 2));
        assert_eq!(standing.accuracy(), Some(75), "the timed notes alone");
    }

    #[test]
    fn points_never_decide_the_stars() {
        let stars = |made: &[Judgement]| {
            let made: Vec<Judgement> = (0..)
                .zip(made)
                .map(|(note, judgement)| Judgement {
                    note: Some(note),
                    ..*judgement
                })
                .collect();
            let feat = crate::stars::Feat::of(&made, made.len(), false, true);
            crate::stars::earned(&feat)
        };
        let grades = |missed: u32| -> Vec<Judgement> {
            (0..20)
                .map(|n| {
                    let grade = if n == missed { Missed } else { Perfect };
                    judged(grade, 0, f64::from(n) * 500.)
                })
                .collect()
        };
        let score = |made: &[Judgement]| Tally::of(made).standing().score;
        // As accurate, for fewer points: the same stars.
        let (early, halfway) = (grades(0), grades(10));
        assert!(score(&early) > score(&halfway));
        assert_eq!((stars(&early), stars(&halfway)), (3, 3));
        // More points than a run of three stars, all under the wait: none.
        let waited: Vec<Judgement> = (0..60)
            .map(|n| untimed(Perfect, f64::from(n) * 500.))
            .collect();
        assert!(score(&waited) > score(&early));
        assert_eq!(stars(&waited), 0);
    }

    #[test]
    fn another_run_starts_afresh_and_only_new_judgements_are_returned() {
        let first = [judged(Perfect, 0, 0.), judged(Perfect, 0, 500.)];
        let mut tally = Tally::default();
        assert_eq!(tally.follow(0, &first[..1]).len(), 1);
        assert_eq!(tally.follow(0, &first).len(), 1);
        assert!(tally.follow(0, &first).is_empty());
        assert_eq!(tally.standing().combo, 2);
        let second = [judged(Missed, 0, 0.)];
        assert_eq!(tally.follow(1, &second).len(), 1);
        assert_eq!(tally.standing().combo, 0);
        assert_eq!(tally.standing().notes, 1);
        assert_eq!(Tally::default().standing(), Standing::default());
    }

    /// What a key held earns, `held` thousandths of its note, after `before` notes in a row.
    fn bonus_of(judgement: Judgement, before: u32, held: u32) -> u64 {
        let mut made: Vec<Judgement> = (0..before)
            .map(|n| judged(Perfect, 0, f64::from(n)))
            .collect();
        made.push(judgement);
        let mut tally = Tally::of(&made);
        tally.hold([(made.len() - 1, held)]);
        tally.standing().bonus
    }

    #[test]
    fn a_key_held_in_full_adds_half_of_what_its_press_earned() {
        for (grade, press) in [(Perfect, 100), (Good, 70), (Late, 30)] {
            let alone = bonus_of(judged(grade, 0, 500.), 0, FULL);
            assert_eq!(alone, press / 2, "{grade:?} alone");
            let fourth = bonus_of(judged(grade, 0, 500.), 3, FULL);
            assert_eq!(fourth, press * 4 / 2, "{grade:?}, fourth in a row");
        }
        assert_eq!(bonus_of(untimed(Perfect, 500.), 0, FULL), WAITED / 2);
        let capped = bonus_of(judged(Perfect, 0, 500.), 30, FULL);
        assert_eq!(capped, 100 * u64::from(COMBO_CAP) / 2);
    }

    #[test]
    fn a_key_let_go_early_adds_less() {
        let bonus = |held| bonus_of(judged(Perfect, 0, 500.), 0, held);
        assert_eq!([0, 250, 500, 1000].map(bonus), [0, 12, 25, 50]);
        assert_eq!(bonus(5 * FULL), 50, "never more than half");
    }

    #[test]
    fn a_note_missed_and_a_wrong_key_have_no_bonus() {
        for grade in [Missed, Wrong] {
            assert_eq!(bonus_of(judged(grade, 0, 500.), 3, FULL), 0, "{grade:?}");
        }
    }

    #[test]
    fn the_keys_held_change_nothing_but_the_bonus() {
        let made = [
            judged(Perfect, 0, 0.),
            judged(Good, 0, 500.),
            judged(Missed, 0, 1000.),
            judged(Late, 0, 1500.),
            judged(Wrong, 0, 1700.),
            untimed(Perfect, 2000.),
        ];
        let without = Tally::of(&made).standing();
        let mut tally = Tally::of(&made);
        tally.hold([(0, FULL), (1, 500), (3, FULL), (5, FULL)]);
        let with = tally.standing();
        assert_eq!(with.bonus, 50 + 35 + 15 + 25);
        assert_eq!(Standing { bonus: 0, ..with }, without);
        // Nor what is played after it.
        let mut more = made.to_vec();
        more.push(judged(Perfect, 0, 2500.));
        tally.follow(0, &more);
        let expected = Tally::of(&more).standing();
        let bonus = with.bonus;
        assert_eq!(tally.standing(), Standing { bonus, ..expected });
    }

    #[test]
    fn the_bonus_grows_while_a_key_is_held_and_is_never_taken_back() {
        let made = [
            judged(Perfect, 0, 500.),
            judged(Perfect, 0, 1000.),
            judged(Missed, 0, 800.),
        ];
        let mut tally = Tally::of(&made[..2]);
        let mut bonus = |held| {
            tally.hold([(1, held)]);
            tally.standing().bonus
        };
        assert_eq!([250, 500, FULL].map(&mut bonus), [25, 50, 100]);
        // A miss said late breaks the row before it: the press is worth less, and its bonus.
        tally.follow(0, &made);
        assert_eq!(tally.standing().bonus, 100, "it holds where it was");
        tally.hold([(0, FULL)]);
        assert_eq!(tally.standing().bonus, 100, "50 and 50");
    }

    #[test]
    fn a_bonus_shown_before_a_release_is_read_is_made_up_by_the_next_key_held() {
        let made = [judged(Perfect, 0, 0.), judged(Perfect, 0, 500.)];
        let mut tally = Tally::of(&made);
        let mut bonus = |came, held| {
            tally.hold([(came, held)]);
            tally.standing().bonus
        };
        assert_eq!(bonus(0, 750), 37);
        assert_eq!(bonus(0, 500), 37, "let go at half: it holds where it was");
        assert_eq!(bonus(1, FULL), 125, "25 and 100");
    }

    #[test]
    fn another_run_has_no_bonus_yet() {
        let made = [judged(Perfect, 0, 0.)];
        let mut tally = Tally::of(&made);
        tally.hold([(0, FULL)]);
        assert_eq!(tally.standing().bonus, 50);
        tally.follow(1, &made);
        assert_eq!(tally.standing().bonus, 0);
    }

    #[test]
    fn the_score_reads_by_thousands() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1000), "1\u{202f}000");
        assert_eq!(grouped(1_234_567), "1\u{202f}234\u{202f}567");
    }
}
