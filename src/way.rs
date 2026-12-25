//! The ways into a piece (design §8.2): play it whole, repeat a few bars of it, or be guided. The page of
//! the piece (`piece_page.rs`) and the home screen name one; the play screen starts as it says. Pure.
//!
//! - **Whole**, the piece plays at once, as the player set it: his hands, his speed and his wait, which
//!   are kept with it (`practice.rs`). Without a piano, those hands are played for him.
//! - **A few bars** of it, still to be chosen: it stands at its start, set the same way.
//! - **Guided**, the piece opens on the ladder, where the player stands. A step whose music waits
//!   starts at once: nothing sounds before the first key. Another stands ready, for hands to be placed.
//!   Once all of it is learnt, the whole piece stands ready.
//! - **Heard**, what the guide would have the player play next plays by itself, looped, when no piano is
//!   there to play it, and nothing is judged.
//! - **An exercise** (`exercises.rs`) opens on its bars, with its hand, its speed and its wait, wherever
//!   the guide would lead: the ladder is left, and stands where it stood. As a step of it, one whose
//!   music waits starts at once.

use crate::ladder::{Ladder, STEPS};
use crate::practice::{Choice, Playing};
use crate::repeat::{Goal, Passages, Repeat};
use crate::timeline::Hand;

/// What an exercise has the player play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Set {
    /// Its first and last measures, in the order of play.
    pub measures: (usize, usize),
    pub playing: Playing,
    /// In percent.
    pub speed: u32,
    pub wait: bool,
}

impl Set {
    /// What goes round: its bars, until they are played 3 times in a row without a mistake.
    pub fn repeat(self) -> Repeat {
        Repeat {
            passages: Passages::of([self.measures]),
            goal: Goal::Clean,
        }
    }

    pub fn choice(self) -> Choice {
        Choice {
            playing: self.playing,
            wait: self.wait,
            speed: self.speed,
        }
    }
}

/// How a piece is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// Led up the ladder; the whole piece once it is learnt.
    Guide,
    /// What the guide would have played next is listened to.
    HearNext,
    /// The whole piece, as the player set it.
    Whole,
    /// The bars of it he is to choose, again and again.
    Bars,
    /// An exercise prepared for the player.
    Exercise(Set),
    /// The same, listened to: no piano is there to play it.
    HearExercise(Set),
}

/// The hand of `playing` when it is one alone.
fn alone(playing: Playing) -> Option<Hand> {
    match playing {
        Playing::Right => Some(Hand::Right),
        Playing::Left => Some(Hand::Left),
        Playing::Both | Playing::Listen => None,
    }
}

/// What the play screen does as it opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// The ladder leads; whether its step starts at once.
    Led { at_once: bool },
    /// The ladder is left.
    Free(Free),
}

/// A piece played, or listened to, out of the ladder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Free {
    pub choice: Choice,
    /// The hand listened to on its own.
    pub heard: Option<Hand>,
    /// The first and last measures looped; the whole piece without.
    pub looped: Option<(usize, usize)>,
    /// Whether it plays at once.
    pub plays: bool,
}

impl Way {
    /// What it does of a piece whose ladder is `ladder` (none when it has nothing to climb), and which the
    /// player set to `own`.
    pub fn start(self, ladder: Option<&Ladder>, own: Choice) -> Start {
        let next = ladder.filter(|ladder| !ladder.learnt());
        let whole = |plays| {
            Start::Free(Free {
                choice: own,
                heard: None,
                looped: None,
                plays,
            })
        };
        let hear = |heard, speed, looped| {
            Start::Free(Free {
                choice: Choice {
                    playing: Playing::Listen,
                    speed,
                    ..own
                },
                heard,
                looped,
                plays: true,
            })
        };
        match (self, next) {
            (Way::Guide, Some(ladder)) => Start::Led {
                at_once: STEPS[ladder.standing().1].wait,
            },
            (Way::Guide, None) | (Way::Bars, _) => whole(false),
            (Way::HearNext, None) | (Way::Whole, _) => whole(true),
            (Way::HearNext, Some(ladder)) => {
                let (passage, step) = ladder.standing();
                let measures = &ladder.climbs()[passage].measures;
                let step = STEPS[step];
                let heard = alone(step.playing);
                let last = measures.end.saturating_sub(1).max(measures.start);
                hear(heard, step.speed, Some((measures.start, last)))
            }
            (Way::Exercise(set), _) => Start::Free(Free {
                choice: set.choice(),
                heard: None,
                looped: Some(set.measures),
                plays: set.wait,
            }),
            (Way::HearExercise(set), _) => hear(alone(set.playing), set.speed, Some(set.measures)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::passages;
    use crate::timeline::{Note, Timeline};

    /// Eight measures of 2 s, a note of each hand in each; the first `passed` steps of each passage
    /// are passed.
    fn ladder(passed: &[(&str, u32)]) -> Ladder {
        let notes = (0..8).flat_map(|measure| {
            [(Hand::Right, 72), (Hand::Left, 48)].map(|(hand, key)| Note {
                key,
                velocity: 90,
                on_ms: f64::from(measure) * 2_000.,
                off_ms: f64::from(measure) * 2_000. + 400.,
                hand,
                part: 0,
                measure: 0,
                element: None,
            })
        });
        let starts = (0..8).map(|m| f64::from(m) * 2_000.).collect();
        let timeline = Timeline::new(notes.collect(), starts, 16_000.);
        let passed: BTreeMap<String, BTreeSet<u32>> = passed
            .iter()
            .map(|&(id, passed)| (id.to_owned(), (0..passed).collect()))
            .collect();
        Ladder::new(&passages::of_midi(&timeline), &timeline, &passed).unwrap()
    }

    const OWN: Choice = Choice {
        playing: Playing::Left,
        wait: true,
        speed: 25,
    };

    #[test]
    fn the_guide_leads_and_a_step_that_does_not_wait_stands_ready() {
        let start = |passed: &[(&str, u32)]| Way::Guide.start(Some(&ladder(passed)), OWN);
        assert_eq!(start(&[]), Start::Led { at_once: true });
        assert_eq!(start(&[("1-4", 3)]), Start::Led { at_once: false });
        // Nothing is left to lead: the whole piece stands ready, as he set it.
        let learnt = start(&[("1-4", 8), ("5-8", 8), ("1-8", 8)]);
        assert_eq!(learnt, Way::Bars.start(None, OWN));
    }

    #[test]
    fn what_comes_next_is_heard_as_the_step_plays_it() {
        let hear = |passed: &[(&str, u32)]| {
            let Start::Free(free) = Way::HearNext.start(Some(&ladder(passed)), OWN) else {
                panic!("nothing is led without a piano");
            };
            assert!(free.plays && free.choice.playing == Playing::Listen);
            assert!(free.choice.wait, "the wait kept is not changed");
            (free.heard, free.choice.speed, free.looped)
        };
        assert_eq!(hear(&[]), (Some(Hand::Right), 50, Some((0, 3))));
        let left = hear(&[("1-4", 8), ("5-8", 1)]);
        assert_eq!(left, (Some(Hand::Left), 50, Some((4, 7))));
        assert_eq!(hear(&[("1-4", 5)]), (None, 75, Some((0, 3))));
        let learnt = ladder(&[("1-4", 8), ("5-8", 8), ("1-8", 8)]);
        let learnt = Way::HearNext.start(Some(&learnt), OWN);
        assert_eq!(learnt, Way::Whole.start(None, OWN));
    }

    #[test]
    fn an_exercise_is_its_own_bars_hand_speed_and_wait_wherever_the_guide_stands() {
        let set = Set {
            measures: (2, 5),
            playing: Playing::Left,
            speed: 75,
            wait: true,
        };
        for ladder in [None, Some(&ladder(&[])), Some(&ladder(&[("1-4", 8)]))] {
            for wait in [true, false] {
                let wanted = Free {
                    choice: Choice {
                        playing: Playing::Left,
                        wait,
                        speed: 75,
                    },
                    heard: None,
                    looped: Some((2, 5)),
                    plays: wait,
                };
                let way = Way::Exercise(Set { wait, ..set });
                assert_eq!(way.start(ladder, Choice::default()), Start::Free(wanted));
            }
            let Start::Free(heard) = Way::HearExercise(set).start(ladder, OWN) else {
                panic!("it is listened to out of the guide");
            };
            assert_eq!(heard.choice.playing, Playing::Listen);
            assert_eq!((heard.heard, heard.choice.speed), (Some(Hand::Left), 75));
            assert_eq!((heard.looped, heard.plays), (Some((2, 5)), true));
        }
    }

    #[test]
    fn the_whole_piece_plays_at_once_as_he_set_it_and_bars_to_choose_wait_for_him() {
        for ladder in [None, Some(&ladder(&[("1-4", 8)]))] {
            for (way, plays) in [(Way::Whole, true), (Way::Bars, false)] {
                let wanted = Free {
                    choice: OWN,
                    heard: None,
                    looped: None,
                    plays,
                };
                assert_eq!(way.start(ladder, OWN), Start::Free(wanted));
            }
        }
    }
}
