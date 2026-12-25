//! The ways into a piece (design §8.1): be guided, choose what to play, or listen. The page of the
//! piece (`piece_page.rs`) and the home screen name one; the play screen starts as it says. Pure.
//!
//! - **Guided**, the piece opens on the ladder, where the player stands. A step whose music waits
//!   starts at once: nothing sounds before the first key. Another stands ready, for hands to be placed.
//! - **Chosen**, the whole piece stands ready at half speed, the music not waiting, which is what a
//!   best score asks (§5.4).
//! - **Heard**, it plays by itself, and nothing is judged: a hand on its own, or both; or what the guide
//!   would have the player play next, looped, when no piano is there to play it.
//! - **An exercise** (`exercises.rs`) opens on its bars, with its hand, its speed and its wait, wherever
//!   the guide would lead: the ladder is left, and stands where it stood. As a step of it, one whose
//!   music waits starts at once.

use crate::ladder::{Ladder, STEPS};
use crate::practice::{Choice, Playing};
use crate::repeat::{Goal, Passages, Repeat};
use crate::timeline::Hand;

/// The speed of a piece chosen or listened to, in percent: the player changes it as it plays.
const SPEED: u32 = 50;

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
    /// Led up the ladder; the whole piece, at full speed, once it is learnt.
    Guide,
    /// What the guide would have played next is listened to.
    HearNext,
    /// The whole piece, with these hands.
    Play(Playing),
    /// The whole piece is listened to: one hand on its own, or both.
    Hear(Option<Hand>),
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
    /// What it does of a piece whose ladder is `ladder` (none when it has nothing to climb), and which
    /// keeps the practice `kept`: listening changes nothing of its wait.
    pub fn start(self, ladder: Option<&Ladder>, kept: Choice) -> Start {
        let next = ladder.filter(|ladder| !ladder.learnt());
        let play = |playing, speed| {
            Start::Free(Free {
                choice: Choice {
                    playing,
                    wait: false,
                    speed,
                },
                heard: None,
                looped: None,
                plays: false,
            })
        };
        let hear = |heard, speed, looped| {
            Start::Free(Free {
                choice: Choice {
                    playing: Playing::Listen,
                    speed,
                    ..kept
                },
                heard,
                looped,
                plays: true,
            })
        };
        // A piece learnt is played as it is written.
        let whole = if ladder.is_some() { 100 } else { SPEED };
        match (self, next) {
            (Way::Guide, Some(ladder)) => Start::Led {
                at_once: STEPS[ladder.standing().1].wait,
            },
            (Way::Guide, None) => play(Playing::Both, whole),
            (Way::HearNext, Some(ladder)) => {
                let (passage, step) = ladder.standing();
                let measures = &ladder.climbs()[passage].measures;
                let step = STEPS[step];
                let heard = alone(step.playing);
                let last = measures.end.saturating_sub(1).max(measures.start);
                hear(heard, step.speed, Some((measures.start, last)))
            }
            (Way::HearNext, None) => hear(None, whole, None),
            (Way::Play(playing), _) => play(playing, SPEED),
            (Way::Hear(heard), _) => hear(heard, SPEED, None),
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

    const KEPT: Choice = Choice {
        playing: Playing::Left,
        wait: true,
        speed: 25,
    };

    #[test]
    fn the_guide_leads_and_a_step_that_does_not_wait_stands_ready() {
        let start = |passed: &[(&str, u32)]| Way::Guide.start(Some(&ladder(passed)), KEPT);
        assert_eq!(start(&[]), Start::Led { at_once: true });
        assert_eq!(start(&[("1-4", 3)]), Start::Led { at_once: false });
        let learnt = start(&[("1-4", 8), ("5-8", 8), ("1-8", 8)]);
        let Start::Free(whole) = learnt else {
            panic!("nothing is left to lead");
        };
        let choice = whole.choice;
        assert_eq!((choice.playing, choice.speed), (Playing::Both, 100));
        assert!(!whole.plays && !whole.choice.wait && whole.looped.is_none());
    }

    #[test]
    fn what_comes_next_is_heard_as_the_step_plays_it() {
        let hear = |passed: &[(&str, u32)]| {
            let Start::Free(free) = Way::HearNext.start(Some(&ladder(passed)), KEPT) else {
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
        let learnt = hear(&[("1-4", 8), ("5-8", 8), ("1-8", 8)]);
        assert_eq!(learnt, (None, 100, None));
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
            let Start::Free(heard) = Way::HearExercise(set).start(ladder, KEPT) else {
                panic!("it is listened to out of the guide");
            };
            assert_eq!(heard.choice.playing, Playing::Listen);
            assert_eq!((heard.heard, heard.choice.speed), (Some(Hand::Left), 75));
            assert_eq!((heard.looped, heard.plays), (Some((2, 5)), true));
        }
    }

    #[test]
    fn what_is_chosen_is_the_whole_piece_at_half_speed() {
        for ladder in [None, Some(&ladder(&[("1-4", 8)]))] {
            for playing in [Playing::Right, Playing::Left, Playing::Both] {
                let wanted = Free {
                    choice: Choice {
                        playing,
                        wait: false,
                        speed: 50,
                    },
                    heard: None,
                    looped: None,
                    plays: false,
                };
                assert_eq!(Way::Play(playing).start(ladder, KEPT), Start::Free(wanted));
            }
            for heard in [Some(Hand::Right), Some(Hand::Left), None] {
                let Start::Free(free) = Way::Hear(heard).start(ladder, KEPT) else {
                    panic!("it is listened to freely");
                };
                let speed = free.choice.speed;
                assert_eq!((free.heard, speed, free.plays), (heard, 50, true));
                assert_eq!(free.choice.playing, Playing::Listen);
            }
        }
    }
}
