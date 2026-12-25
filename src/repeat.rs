//! What a repeat the player edits is made of, pure: its passages, and how many rounds it goes.
//!
//! - **The passages** are always in the order of the piece, and bars side by side are one passage: a
//!   change that makes two of them touch joins them ([`Passages`]). Bars are counted in the order of
//!   play, from 0: one that the score repeats is another each time.
//! - **There are [`MOST_PASSAGES`] at most**, those the clock can hold. A change that would make one more
//!   is not made ([`Passages::toggled`]), and [`FULL`] says why: nothing is ever dropped.
//! - **The rounds** ([`Goal`]): 3 in a row without a mistake (`rounds.rs`), a number of them from 1 to
//!   [`MOST_ROUNDS`], mistakes or not, or no end. Without a piano nothing is judged, so the first is not
//!   to be had ([`Goal::with`]).
//! - **A round is over** as the last passage goes on to the first ([`Count`]), whatever was played in it. One
//!   the count starts in the middle of is none ([`Count::midway`]).

use crate::clock::{MAX_SPANS, Spans, one_wrap};
use crate::instruction;
use crate::ladder::CLEAN_RUNS;
use crate::run_end;

/// The most rounds that can be asked for.
pub const MOST_ROUNDS: u32 = 20;

/// The most passages a repeat has.
pub const MOST_PASSAGES: usize = MAX_SPANS;

/// Why another passage cannot be added.
pub const FULL: &str =
    "64 passages is the most Gamme can repeat. Make one longer, or take one out first.";

/// How many passages are named one by one: more are counted.
const NAMED: usize = 4;

/// An end of a passage.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    From,
    To,
}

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

    /// Without the passage at `at`.
    pub fn without(&self, at: usize) -> Self {
        let mut left = self.0.clone();
        if at < left.len() {
            left.remove(at);
        }
        Self(left)
    }

    /// `bar` added, or taken out when it is in: a passage it was in the middle of is two. None when that
    /// makes a passage too many.
    pub fn toggled(&self, bar: usize) -> Option<Self> {
        let toggled = match self.at(bar) {
            None => Self::of(self.0.iter().copied().chain([(bar, bar)])),
            Some(at) => {
                let (first, last) = self.0[at];
                let mut left = self.without(at).0;
                if first < bar {
                    left.push((first, bar - 1));
                }
                if bar < last {
                    left.push((bar + 1, last));
                }
                Self::of(left)
            }
        };
        Some(toggled).filter(|it| it.0.len() <= 2 * MOST_PASSAGES)
    }

    /// Whether the `edge` of the passage at `at` can go a bar later, or earlier, in a piece of `bars`.
    pub fn can_move(&self, at: usize, edge: Edge, later: bool, bars: usize) -> bool {
        let Some(&(first, last)) = self.0.get(at) else {
            return false;
        };
        match (edge, later) {
            (Edge::From, false) => first > 0,
            (Edge::From, true) | (Edge::To, false) => first < last,
            (Edge::To, true) => last + 1 < bars,
        }
    }

    /// The `edge` of the passage at `at` a bar later, or earlier, and where that passage is now: it may
    /// have joined the one beside it. None where it cannot go.
    pub fn moved(&self, at: usize, edge: Edge, later: bool, bars: usize) -> Option<(Self, usize)> {
        if !self.can_move(at, edge, later, bars) {
            return None;
        }
        let mut all = self.0.clone();
        let end = match edge {
            Edge::From => &mut all[at].0,
            Edge::To => &mut all[at].1,
        };
        *end = if later { *end + 1 } else { *end - 1 };
        let bar = all[at].0;
        let moved = Self::of(all);
        let at = moved.at(bar)?;
        Some((moved, at))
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
    /// Once [`CLEAN_RUNS`] rounds in a row were without a mistake.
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

    /// So many rounds, held between 1 and [`MOST_ROUNDS`].
    pub fn rounds(count: u32) -> Self {
        Goal::Rounds(count.clamp(1, MOST_ROUNDS))
    }

    /// What it means, under the choice of the rounds.
    pub fn means(self) -> String {
        match self {
            Goal::Clean => format!(
                "Stops when you played all the bars {CLEAN_RUNS} times in a row without a mistake."
            ),
            Goal::Rounds(1) => "Stops after 1 round, mistakes or not.".to_owned(),
            Goal::Rounds(count) => format!("Stops after {count} rounds, mistakes or not."),
            Goal::NoEnd => "Goes on until you stop it.".to_owned(),
        }
    }

    /// Where the repeat is: `over` rounds were played, `clean` of the last ones without a mistake.
    pub fn stands(self, over: u32, clean: u32) -> String {
        match self {
            Goal::Clean if clean == 0 => format!("Goal: {CLEAN_RUNS} without a mistake"),
            Goal::Clean => format!("{clean} of {CLEAN_RUNS} without a mistake"),
            Goal::Rounds(count) => format!("Round {} of {count}", (over + 1).min(count)),
            Goal::NoEnd => format!("Round {}, no end", over + 1),
        }
    }
}

/// A repeat: what is repeated, none while the bars are still to be chosen, and until when.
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
    fn a_passage_taken_out_leaves_the_others() {
        assert_eq!(apart().without(1).as_slice(), [(1, 1), (12, 12)]);
        assert!(Passages::of([(3, 4)]).without(0).is_empty());
    }

    #[test]
    fn a_bar_is_added_then_taken_out_and_one_in_the_middle_leaves_two_passages() {
        let more = apart().toggled(6).unwrap();
        assert_eq!(more.as_slice(), [(1, 1), (5, 6), (12, 12)]);
        assert_eq!(more.toggled(6), Some(apart()));
        let long = Passages::of([(3, 6)]);
        assert_eq!(long.toggled(4).unwrap().as_slice(), [(3, 3), (5, 6)]);
        assert_eq!(long.toggled(3).unwrap().as_slice(), [(4, 6)]);
    }

    #[test]
    fn the_last_passage_that_can_be_is_added_and_the_clock_holds_them_all() {
        let short = Passages::of((1..MOST_PASSAGES).map(|m| (3 * m, 3 * m + 1)));
        assert!(!short.full());
        let full = short.toggled(0).expect("one more can be");
        assert_eq!(full.as_slice().len(), MOST_PASSAGES);
        assert!(full.full());
        assert_eq!(full.spans().as_slice(), full.as_slice());
        assert!(FULL.starts_with(&format!("{MOST_PASSAGES} ")));
    }

    #[test]
    fn a_passage_too_many_is_not_added_nor_made_by_a_bar_taken_out() {
        // Three bars each, a bar between them.
        let full = Passages::of((0..MOST_PASSAGES).map(|m| (4 * m, 4 * m + 2)));
        let after = 4 * MOST_PASSAGES + 1;
        assert_eq!(full.toggled(after), None, "one apart");
        assert_eq!(full.toggled(1), None, "one cut in two");
        // What makes no more of them still can be.
        assert!(full.toggled(3).is_some_and(|it| !it.full()));
        assert!(full.toggled(0).is_some_and(|it| it.full()));
    }

    #[test]
    fn a_passage_is_made_longer_or_shorter_and_joins_the_one_it_reaches() {
        let bars = 16;
        let (longer, at) = apart().moved(1, Edge::To, true, bars).unwrap();
        assert_eq!((longer.as_slice()[at], at), ((5, 6), 1));
        let (back, _) = longer.moved(at, Edge::To, false, bars).unwrap();
        assert_eq!(back, apart());
        let near = Passages::of([(1, 1), (3, 3)]);
        let (joined, at) = near.moved(1, Edge::From, false, bars).unwrap();
        assert_eq!((joined.as_slice(), at), (&[(1, 3)][..], 0));
    }

    #[test]
    fn a_passage_keeps_a_bar_and_stays_in_the_piece() {
        let one = Passages::of([(0, 0)]);
        assert!(one.moved(0, Edge::From, false, 1).is_none());
        assert!(one.moved(0, Edge::From, true, 4).is_none());
        assert!(one.moved(0, Edge::To, false, 4).is_none());
        assert!(one.moved(0, Edge::To, true, 1).is_none());
        assert!(one.can_move(0, Edge::To, true, 2));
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
    fn the_rounds_go_from_one_to_twenty() {
        assert_eq!(Goal::rounds(0), Goal::Rounds(1));
        assert_eq!(Goal::rounds(21), Goal::Rounds(20));
        assert_eq!(Goal::Rounds(5).stands(1, 0), "Round 2 of 5");
        assert_eq!(Goal::NoEnd.stands(6, 0), "Round 7, no end");
        assert_eq!(Goal::Clean.stands(4, 0), "Goal: 3 without a mistake");
        assert_eq!(Goal::Clean.stands(4, 2), "2 of 3 without a mistake");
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
