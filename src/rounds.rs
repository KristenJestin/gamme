//! The rounds of bars repeated, pure: how many in a row were played without a mistake, counted as the
//! guide counts its runs (`ladder.rs`). It reads the passes of the loop and what was judged in each
//! (`judge.rs`).
//!
//! - **A round** is all the bars repeated, once: every span of the loop, in order, from the start of
//!   the first to the end of the last. One begun in the middle, or left by a seek, counts for nothing
//!   and takes nothing away.
//! - **Without a mistake**: every note it owes judged, none missed nor late, no wrong key. A mistake
//!   starts the count again at once, wherever the round was begun.
//! - The count is read in the order the rounds were played, not in the order they were judged: a miss
//!   is said late, when the next round may have begun.
//! - Another loop, speed or wait starts the count again (`judge.rs`), and so do other hands: they
//!   have another judge.

use crate::judge::{Grade, Judgement, Lap};
use crate::ladder::CLEAN_RUNS;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rounds {
    /// Those without a mistake in a row, up to [`CLEAN_RUNS`].
    pub clean: u32,
    /// Whether there were [`CLEAN_RUNS`] in a row, be there a mistake since.
    pub learned: bool,
    /// The last mistake and its measure, until a round without one.
    pub fault: Option<(Grade, u32)>,
}

/// What was judged in a pass.
#[derive(Clone, Copy, Default)]
struct Told {
    notes: usize,
    fault: Option<(Grade, u32)>,
}

impl Rounds {
    /// The rounds of the passes `laps` of a loop of `spans` spans, of what was judged in them, `over`
    /// the last pass no key is still to be read of (`Judge::played`).
    pub fn of(laps: &[Lap], spans: usize, judgements: &[Judgement], over: Option<u32>) -> Self {
        let mut told = vec![Told::default(); laps.len()];
        for judgement in judgements {
            // Of a pass before the count started, or of one still to come.
            let Ok(at) = laps.binary_search_by_key(&judgement.pass, |lap| lap.pass) else {
                continue;
            };
            told[at].notes += usize::from(judgement.note.is_some());
            if matches!(judgement.grade, Grade::Missed | Grade::Wrong | Grade::Late) {
                told[at].fault = Some((judgement.grade, judgement.measure));
            }
        }
        let mut rounds = Self::default();
        // How many spans of the round under way were played without a mistake, and the notes they owe.
        let mut round: Option<(usize, usize)> = None;
        for (at, (lap, told)) in laps.iter().zip(told).enumerate() {
            round = match lap.span {
                0 => (lap.whole || lap.owed > 0).then_some((0, 0)),
                span => round
                    .filter(|&(played, _)| lap.wrapped && played == span)
                    .or(Some((span, 0))),
            };
            if told.fault.is_some() {
                rounds.fault = told.fault;
                round = None;
                continue;
            }
            let to_its_end = laps.get(at + 1).is_some_and(|next| next.wrapped);
            let is_over = over.is_some_and(|over| over >= lap.pass);
            round = round
                .filter(|_| to_its_end && is_over && told.notes >= lap.owed)
                .map(|(played, owed)| (played + 1, owed + lap.owed));
            // Bars with nothing for him to play are no round.
            if let Some((_, 1..)) = round.filter(|&(played, _)| played == spans) {
                rounds.clean = (rounds.clean + 1).min(CLEAN_RUNS);
                rounds.learned |= rounds.clean == CLEAN_RUNS;
                rounds.fault = None;
            }
        }
        rounds
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::{Expected, GRACE_MS, Judge, Moment, Windows};

    /// The spans of measures 2, 6 and 13 of a piece of 20 measures of 2 s.
    const APART: [(f64, f64); 3] = [(2_000., 4_000.), (10_000., 12_000.), (24_000., 26_000.)];

    /// One who plays that piece, two notes a measure on its first and second beats, the bars of `spans`
    /// repeated.
    struct Player {
        judge: Judge,
        spans: Vec<(f64, f64)>,
        seeks: u32,
        speed: f64,
        wait: bool,
    }

    impl Player {
        fn of(spans: &[(f64, f64)]) -> Self {
            let expected = (0..40)
                .map(|note| Expected {
                    note,
                    key: 60 + (note % 2) as u8,
                    on_ms: note as f64 * 1_000.,
                    measure: note as u32 / 2,
                })
                .collect();
            let starts = (0..20).map(|measure| f64::from(measure) * 2_000.).collect();
            let mut judge = Judge::new(expected, starts, 40_000., Windows::DEFAULT, 0.);
            judge.set_loop(spans.iter().copied());
            let mut player = Self {
                judge,
                spans: spans.to_vec(),
                seeks: 0,
                speed: 1.,
                wait: false,
            };
            player.tick(spans[0].0);
            player
        }

        fn moment(&self, ms: f64) -> Moment {
            Moment {
                seeks: self.seeks,
                ms,
                published_ms: ms,
                speed: self.speed,
                wait: self.wait,
                playing: true,
            }
        }

        fn tick(&mut self, ms: f64) {
            self.judge.at(self.moment(ms));
        }

        fn strike(&mut self, key: u8, ms: f64) {
            self.judge.strike(key, self.moment(ms));
        }

        /// The span `at` to its end, its second note `late` by so much or not struck, and the clock on
        /// the next one.
        fn span(&mut self, at: usize, late: Option<f64>) {
            let (start, end) = self.spans[at];
            self.strike(60, start);
            if let Some(late) = late {
                self.strike(61, start + 1_000. + late);
            }
            self.tick(end - 1.);
            self.seeks += 1;
            let next = self.spans[(at + 1) % self.spans.len()].0;
            self.tick(next + GRACE_MS + 1.);
        }

        /// A round, without a mistake but in the spans of `missed`.
        fn round(&mut self, missed: &[usize]) {
            for at in 0..self.spans.len() {
                self.span(at, (!missed.contains(&at)).then_some(0.));
            }
        }

        fn clean(&self) -> u32 {
            self.judge.rounds().clean
        }
    }

    #[test]
    fn a_round_is_all_the_bars_once_and_three_in_a_row_are_enough() {
        let mut player = Player::of(&APART);
        for round in 1..=3 {
            player.span(0, Some(0.));
            player.span(1, Some(0.));
            assert_eq!(player.clean(), round - 1, "a bar is left");
            player.span(2, Some(0.));
            assert_eq!(player.clean(), round);
            assert_eq!(player.judge.rounds().learned, round == 3);
        }
        // Chosen by hand, they go on: the count stays, until a mistake.
        player.round(&[]);
        assert_eq!(player.clean(), 3);
        player.round(&[1]);
        let rounds = player.judge.rounds();
        assert_eq!((rounds.clean, rounds.learned), (0, true));
    }

    #[test]
    fn a_mistake_in_the_third_starts_the_count_again_and_is_said_until_a_round_without_one() {
        let mut player = Player::of(&APART);
        player.round(&[]);
        player.round(&[]);
        assert_eq!(player.clean(), 2);
        player.round(&[2]);
        assert_eq!(player.clean(), 0);
        assert_eq!(player.judge.rounds().fault, Some((Grade::Missed, 12)));
        player.strike(90, 2_300.);
        assert_eq!(player.judge.rounds().fault, Some((Grade::Wrong, 1)));
        let mut player = Player::of(&APART);
        player.round(&[0]);
        player.round(&[]);
        let rounds = player.judge.rounds();
        assert_eq!((rounds.clean, rounds.fault), (1, None));
    }

    #[test]
    fn a_wrong_key_starts_the_count_again_at_once() {
        let mut player = Player::of(&APART);
        player.round(&[]);
        player.strike(90, 2_300.);
        let rounds = player.judge.rounds();
        assert_eq!(rounds.clean, 0);
        assert_eq!(rounds.fault, Some((Grade::Wrong, 1)));
    }

    #[test]
    fn a_late_note_is_a_mistake() {
        let mut player = Player::of(&APART);
        player.round(&[]);
        player.span(0, Some(200.));
        let rounds = player.judge.rounds();
        assert_eq!(rounds.clean, 0);
        assert_eq!(rounds.fault, Some((Grade::Late, 1)));
    }

    #[test]
    fn one_passage_alone_counts_each_time_it_comes_round() {
        let mut player = Player::of(&[(4_000., 8_000.)]);
        // Two bars: their four notes.
        for round in 1..=3 {
            for (key, at) in [(60, 4_000.), (61, 5_000.), (60, 6_000.), (61, 7_000.)] {
                player.strike(key, at);
            }
            player.tick(7_999.);
            assert_eq!(player.clean(), round - 1);
            player.seeks += 1;
            player.tick(4_000. + GRACE_MS + 1.);
            assert_eq!(player.clean(), round);
        }
    }

    #[test]
    fn a_round_begun_in_the_middle_does_not_count() {
        // Sent to the second of the three bars.
        let mut player = Player::of(&APART);
        player.seeks += 2;
        player.tick(10_000.);
        player.span(1, Some(0.));
        player.span(2, Some(0.));
        assert_eq!(player.clean(), 0);
        player.round(&[]);
        assert_eq!(player.clean(), 1);
        // Left midway, it takes nothing away.
        player.span(0, Some(0.));
        player.seeks += 2;
        player.tick(2_000.);
        assert_eq!(player.clean(), 1);
        player.round(&[]);
        assert_eq!(player.clean(), 2);
        // In the middle of a bar.
        let mut player = Player::of(&[(2_000., 4_000.)]);
        player.seeks += 2;
        player.tick(2_600.);
        player.strike(61, 3_000.);
        player.tick(3_999.);
        player.seeks += 1;
        player.tick(2_000. + GRACE_MS + 1.);
        assert_eq!(player.clean(), 0);
    }

    #[test]
    fn another_speed_wait_or_loop_starts_the_count_again() {
        let changes: [fn(&mut Player); 3] = [
            |player| player.speed = 0.5,
            |player| player.wait = true,
            |player| {
                player.judge.set_loop([APART[0], APART[1]]);
                player.spans.pop();
            },
        ];
        for (at, change) in changes.into_iter().enumerate() {
            let mut player = Player::of(&APART);
            player.round(&[]);
            player.round(&[]);
            assert_eq!(player.clean(), 2);
            // In the middle of a round, which is none any more.
            player.strike(60, 2_000.);
            change(&mut player);
            player.tick(2_500.);
            assert_eq!(player.clean(), 0, "change {at}");
            player.strike(61, 3_000.);
            player.tick(3_999.);
            player.seeks += 1;
            for span in 1..player.spans.len() {
                player.span(span, Some(0.));
            }
            assert_eq!(player.clean(), 0, "change {at}, begun before it");
            player.round(&[]);
            assert_eq!(player.clean(), 1, "change {at}");
        }
    }

    #[test]
    fn bars_with_nothing_for_him_to_play_are_no_round() {
        // Between two notes.
        let mut player = Player::of(&[(2_200., 2_800.)]);
        for _ in 0..4 {
            player.tick(2_799.);
            player.seeks += 1;
            player.tick(2_200. + GRACE_MS + 1.);
        }
        assert_eq!(player.judge.rounds(), Rounds::default());
    }
}
