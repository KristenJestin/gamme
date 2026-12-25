//! What a repeat the player edits is made of, pure: its passages, and how many rounds it goes.
//!
//! - **The passages** are always in the order of the piece, and bars side by side are one passage: a
//!   change that makes two of them touch joins them ([`Passages`]). Bars are counted in the order of
//!   play, from 0: one that the score repeats is another each time.
//! - **There are [`MOST_PASSAGES`] at most**, those the clock can hold: no other is added once they are
//!   there ([`Passages::full`]).
//! - **The rounds** ([`Goal`]): 3 in a row without a mistake (`rounds.rs`), a number of them, mistakes or
//!   not, or no end. Without a piano nothing is judged, so the first is not to be had ([`Goal::with`]).
//! - **A round is over** as the last passage goes on to the first ([`Count`]), whatever was played in it. One
//!   the count starts in the middle of is none ([`Count::midway`]).

use crate::clock::{MAX_SPANS, Spans, one_wrap};
use crate::instruction;
use crate::run_end;

/// The most passages a repeat has.
pub const MOST_PASSAGES: usize = MAX_SPANS;

/// How many passages are named one by one: more are counted.
const NAMED: usize = 4;

/// The passages repeated, each its first and last bars, both in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Passages(Vec<(usize, usize)>);

impl Passages {
    /// These bars, in any order: sorted, joined where they touch.
    pub fn of(bars: impl IntoIterator<Item = (usize, usize)>) -> Self {
        let mut all: Vec<(usize, usize)> = bars
            .into_iter()
            .map(|(a, b)| (a.min(b), a.max(b)))
            .collect();
        all.sort_unstable();
        let mut passages: Vec<(usize, usize)> = Vec::new();
        for (first, last) in all {
            match passages.last_mut() {
                Some(before) if first <= before.1 + 1 => before.1 = before.1.max(last),
                _ => passages.push((first, last)),
            }
        }
        Self(passages)
    }

    pub fn as_slice(&self) -> &[(usize, usize)] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether there are as many as there can be.
    pub fn full(&self) -> bool {
        self.0.len() >= MOST_PASSAGES
    }

    /// What the clock goes round.
    pub fn spans(&self) -> Spans {
        Spans::of(self.0.iter().copied())
    }

    /// The only one, when it is alone.
    pub fn alone(&self) -> Option<(usize, usize)> {
        match self.0[..] {
            [one] => Some(one),
            _ => None,
        }
    }

    /// The passage `bar` is in, by its place.
    pub fn at(&self, bar: usize) -> Option<usize> {
        let mut all = self.0.iter();
        all.position(|&(first, last)| (first..=last).contains(&bar))
    }

    /// "bars 2, 6 and 13", "bars 2 and 6 to 8", "bar 3", "6 passages", as the music prints them.
    pub fn words(&self, names: &[impl AsRef<str>]) -> String {
        let name = |bar| run_end::measure_name(bar, names);
        let one = |&(first, last): &(usize, usize)| match first == last {
            true => name(first),
            false => format!("{} to {}", name(first), name(last)),
        };
        match self.0.as_slice() {
            [] => "no bars".to_owned(),
            &[(first, last)] => instruction::bars(&name(first), &name(last), last + 1 - first),
            all if all.len() > NAMED => format!("{} passages", all.len()),
            [before @ .., last] => {
                let before: Vec<String> = before.iter().map(one).collect();
                format!("bars {} and {}", before.join(", "), one(last))
            }
        }
    }
}

/// When the repeat ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Goal {
    /// Once [`CLEAN_RUNS`](crate::ladder::CLEAN_RUNS) rounds in a row were without a mistake.
    Clean,
    /// After so many, mistakes or not.
    Rounds(u32),
    /// When the player stops it.
    #[default]
    NoEnd,
}

impl Goal {
    /// What it is with a piano, or without one: no mistake is ever heard then.
    pub fn with(self, piano: bool) -> Self {
        match self {
            Goal::Clean if !piano => Goal::NoEnd,
            goal => goal,
        }
    }
}

/// A repeat: what is repeated, and until when.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Repeat {
    pub passages: Passages,
    pub goal: Goal,
}

/// How many rounds were played, read from where the clock is at each look.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Count {
    over: u32,
    /// Whether the round under way was begun before the count.
    midway: bool,
    /// The clock's counter of seeks, and the passage played, at the last look.
    seen: Option<(u32, usize)>,
}

impl Count {
    /// From nothing, in the middle of a round, or not: that one does not count.
    pub fn midway(midway: bool) -> Self {
        Self {
            midway,
            ..Self::default()
        }
    }

    /// Whether the round under way does not count.
    pub fn is_midway(&self) -> bool {
        self.midway
    }

    pub fn over(&self) -> u32 {
        self.over
    }

    /// Whether the round played now is the last one of `goal`.
    pub fn is_last(&self, goal: Goal) -> bool {
        !self.midway && matches!(goal, Goal::Rounds(count) if self.over + 1 >= count)
    }

    /// The round under way ends here, a little before the clock comes round.
    pub fn end(&mut self) {
        self.over += 1;
        self.seen = None;
    }

    /// The clock is in the passage at `at`, of so many, its counter of seeks at `seeks`. Whether a round
    /// ended since the last look: a move of the player ends none.
    pub fn look(&mut self, seeks: u32, at: usize, passages: usize) -> bool {
        let before = self.seen.replace((seeks, at));
        let ended = before
            .is_some_and(|(before, was)| one_wrap(before, seeks) && was + 1 == passages && at == 0);
        self.over += u32::from(ended && !self.midway);
        self.midway &= !ended;
        ended
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bars 2, 6 and 13.
    fn apart() -> Passages {
        Passages::of([(12, 12), (1, 1), (5, 5)])
    }

    #[test]
    fn the_passages_are_in_the_order_of_the_piece_and_joined_where_they_touch() {
        assert_eq!(apart().as_slice(), [(1, 1), (5, 5), (12, 12)]);
        let joined = Passages::of([(6, 7), (1, 1), (4, 5)]);
        assert_eq!(joined.as_slice(), [(1, 1), (4, 7)]);
    }

    #[test]
    fn the_clock_holds_as_many_passages_as_there_can_be() {
        let of = |count: usize| Passages::of((0..count).map(|m| (3 * m, 3 * m + 1)));
        assert!(!of(MOST_PASSAGES - 1).full());
        let full = of(MOST_PASSAGES);
        assert!(full.full());
        assert_eq!(full.spans().as_slice(), full.as_slice());
    }

    #[test]
    fn the_passages_are_said_as_the_music_prints_them_and_counted_when_many() {
        let none: [&str; 0] = [];
        assert_eq!(apart().words(&none), "bars 2, 6 and 13");
        let of = |bars: &[(usize, usize)]| Passages::of(bars.iter().copied()).words(&none);
        assert_eq!(of(&[(2, 2)]), "bar 3");
        assert_eq!(of(&[(5, 6)]), "bars 6 and 7");
        assert_eq!(of(&[(1, 1), (5, 7)]), "bars 2 and 6 to 8");
        assert_eq!(of(&[(0, 0), (2, 2), (4, 4), (6, 6), (8, 8)]), "5 passages");
        assert_eq!(Passages::of([(0, 0)]).words(&["12"]), "bar 12");
    }

    #[test]
    fn three_without_a_mistake_is_not_to_be_had_without_a_piano() {
        assert_eq!(Goal::Clean.with(false), Goal::NoEnd);
        assert_eq!(Goal::Clean.with(true), Goal::Clean);
        assert_eq!(Goal::Rounds(5).with(false), Goal::Rounds(5));
    }

    #[test]
    fn a_round_is_over_as_the_last_passage_goes_on_to_the_first() {
        let mut count = Count::default();
        let looks = [(4, 0), (5, 1), (6, 2)];
        assert!(looks.iter().all(|&(seeks, at)| !count.look(seeks, at, 3)));
        assert!(count.look(7, 0, 3));
        assert!(!count.look(7, 0, 3), "said once");
        // Sent back to the first by the player: a seek adds two.
        count.look(9, 2, 3);
        assert!(!count.look(11, 0, 3));
        assert_eq!(count.over(), 1);
        assert!(count.is_last(Goal::Rounds(2)) && !count.is_last(Goal::Rounds(3)));
        assert!(!count.is_last(Goal::NoEnd) && !count.is_last(Goal::Clean));
        // Begun in the middle, a round is none, nor the last one.
        let mut midway = Count::midway(true);
        midway.look(4, 1, 3);
        midway.look(5, 2, 3);
        assert!(!midway.is_last(Goal::Rounds(1)));
        assert!(midway.look(6, 0, 3), "another starts");
        assert_eq!(midway.over(), 0);
        assert!(midway.is_last(Goal::Rounds(1)));
        // One passage alone.
        let mut alone = Count::default();
        alone.look(2, 0, 1);
        assert!(alone.look(3, 0, 1));
    }
}
