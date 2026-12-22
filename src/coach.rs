//! What leads the player up the ladder (`ladder.rs`) while a piece is played: it hands the ladder
//! what the judge says (`judge.rs`), and says what to play next, what to keep and when to pause.
//! Pure: the rail (`rail.rs`) shows it and passes on what it asks.
//!
//! - **Where he is**: a piece opens on where the player stands ([`Mode::Opening`]), nothing played;
//!   then he climbs ([`Mode::Climbing`]), or plays freely, out of the ladder ([`Mode::Free`]).
//! - **What is played**: a [`Drive`], the measures looped and the step's hands, speed and wait. It
//!   is played from its first measure, by a new judge: each start of a step begins with one.
//! - **What the judge says** comes at each tick ([`Coach::follow`]), whole: only what is new since
//!   the last time is heard. When the judge starts another run, or is another judge
//!   ([`Coach::judge_replaced`]), its passes count from 0 again and the ladder is told so; when it
//!   says a pass over (`Judge::played`), so is the ladder. A pass left by a seek is never said
//!   over: it does not count.

#![cfg_attr(
    not(test),
    expect(dead_code, reason = "the play screen is led by it next (#22)")
)]

use std::ops::Range;

use crate::judge::{Grade, Judgement};
use crate::ladder::{CLEAN_RUNS, Ladder, News, STEPS, Step};
use crate::run_end::measure_name;

/// Where the player is with the ladder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The piece was opened, or the ladder came back: nothing is played yet.
    Opening,
    Climbing,
    /// Out of the ladder.
    Free,
}

/// What a step plays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    /// In the order of play, looped.
    pub measures: Range<usize>,
    pub step: Step,
}

/// What came last, as the rail says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    Fault {
        grade: Grade,
        measure: u32,
    },
    /// The `n`th clean run in a row.
    Clean(u32),
    /// The step is passed (see [`News::Passed`]).
    Passed {
        again: bool,
        learnt: bool,
    },
}

impl Said {
    /// In words, the measures named as the score prints them (`names`, in the order of play).
    pub fn words(&self, names: &[impl AsRef<str>]) -> String {
        match *self {
            Said::Fault { grade, measure } => {
                let what = match grade {
                    Grade::Wrong => "Wrong key",
                    Grade::Late => "Late note",
                    _ => "Missed note",
                };
                let measure = measure_name(measure as usize, names);
                format!("{what} in measure {measure}. The count starts again.")
            }
            Said::Clean(n) => match CLEAN_RUNS.saturating_sub(n) {
                1 => "Clean run! One more passes the step.".to_owned(),
                left => format!("Clean run! {left} more pass the step."),
            },
            Said::Passed { learnt: true, .. } => "Passage learnt!".to_owned(),
            Said::Passed { again: true, .. } => "Step passed again!".to_owned(),
            Said::Passed { .. } => "Step passed!".to_owned(),
        }
    }
}

/// What came of what the judge said.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    /// Whether the rail has something else to show.
    pub changed: bool,
    /// The step just passed for the first time, to be kept: the passage's id, and the step.
    pub passed: Option<(String, u32)>,
    /// Whether the piece pauses now, until the player goes on.
    pub pause: bool,
}

pub struct Coach {
    ladder: Ladder,
    mode: Mode,
    said: Option<Said>,
    /// How many boxes show the fault that emptied them, until its run is over.
    lost: u32,
    /// The judge's run last heard, how many of its judgements were, and the pass it last said
    /// over.
    run: u64,
    heard: usize,
    over: Option<u32>,
}

impl Coach {
    pub fn new(ladder: Ladder) -> Self {
        Self {
            ladder,
            mode: Mode::Opening,
            said: None,
            lost: 0,
            run: 0,
            heard: 0,
            over: None,
        }
    }

    pub fn ladder(&self) -> &Ladder {
        &self.ladder
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn said(&self) -> Option<Said> {
        self.said
    }

    pub fn lost(&self) -> u32 {
        self.lost
    }

    /// Whether the player practises the step he stands at, not one he passed.
    pub fn at_standing(&self) -> bool {
        self.ladder.practised() == self.ladder.standing()
    }

    /// Goes on, or back, to where the player stands, and plays it.
    pub fn go_on(&mut self) -> Drive {
        self.ladder.go_on();
        self.climb()
    }

    /// Practises a step again; none, and nothing done, for one that is not open.
    pub fn practise(&mut self, passage: usize, step: usize) -> Option<Drive> {
        self.ladder.practise(passage, step).then(|| self.climb())
    }

    fn climb(&mut self) -> Drive {
        self.mode = Mode::Climbing;
        self.forget();
        self.judge_replaced();
        let (passage, step) = self.ladder.practised();
        Drive {
            measures: self.ladder.climbs()[passage].measures.clone(),
            step: STEPS[step],
        }
    }

    /// Out of the ladder: the run being played counts for nothing.
    pub fn leave(&mut self) {
        self.stand();
        self.mode = Mode::Free;
    }

    /// Back in the ladder, where the player stands.
    pub fn come_back(&mut self) {
        self.stand();
        self.mode = Mode::Opening;
    }

    fn stand(&mut self) {
        self.ladder.go_on();
        self.forget();
    }

    fn forget(&mut self) {
        self.said = None;
        self.lost = 0;
    }

    /// The judge that will be heard from now on is another one.
    pub fn judge_replaced(&mut self) {
        self.ladder.judged_anew();
        self.run = 0;
        self.heard = 0;
        self.over = None;
    }

    /// Hears the judge: its run (`Live::runs`), all of that run's `judgements`, and the pass it
    /// last said over (`Judge::played`).
    pub fn follow(&mut self, run: u64, judgements: &[Judgement], over: Option<u32>) -> Heard {
        if run != self.run || judgements.len() < self.heard {
            self.judge_replaced();
            self.run = run;
        }
        let new = &judgements[self.heard..];
        self.heard = judgements.len();
        let mut heard = Heard::default();
        if self.mode != Mode::Climbing {
            self.over = over;
            return heard;
        }
        for judgement in new {
            let clean = self.ladder.clean();
            let news = self.ladder.judged(judgement);
            if let Some(News::Fault { .. }) = news {
                self.lost = clean.max(1);
            }
            self.hear(news, &mut heard);
        }
        if let Some(pass) = over.filter(|_| over != self.over) {
            let news = self.ladder.over(pass);
            if news.is_none() && self.lost > 0 {
                self.lost = 0;
                heard.changed = true;
            }
            self.hear(news, &mut heard);
        }
        self.over = over;
        heard
    }

    fn hear(&mut self, news: Option<News>, heard: &mut Heard) {
        let Some(news) = news else {
            return;
        };
        heard.changed = true;
        self.said = Some(match news {
            News::Fault { grade, measure } => Said::Fault { grade, measure },
            News::Clean(n) => Said::Clean(n),
            News::Passed { again, learnt } => {
                let (passage, step) = self.ladder.practised();
                heard.pause = true;
                if !again {
                    let id = self.ladder.climbs()[passage].id.clone();
                    heard.passed = Some((id, step as u32));
                }
                Said::Passed { again, learnt }
            }
        });
        if !matches!(news, News::Fault { .. }) {
            self.lost = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::judge::{GRACE_MS, Judge, Moment, Windows, expected};
    use crate::passages;
    use crate::practice::Playing;
    use crate::timeline::{Hand, Note, Timeline};

    const NONE: [&str; 0] = [];

    /// `measures` measures of 2 s, each hand a note on each of their four beats.
    fn piece(measures: usize) -> Timeline {
        let mut notes = Vec::new();
        for beat in 0..measures * 4 {
            for (hand, key) in [(Hand::Right, 72), (Hand::Left, 48)] {
                let on_ms = beat as f64 * 500.;
                notes.push(Note {
                    key: key + (beat % 4) as u8,
                    velocity: 90,
                    on_ms,
                    off_ms: on_ms + 400.,
                    hand,
                    part: 0,
                    measure: 0,
                    element: None,
                });
            }
        }
        let starts = (0..measures).map(|m| m as f64 * 2000.).collect();
        Timeline::new(notes, starts, measures as f64 * 2000.)
    }

    /// The first `passed` steps of each passage are passed.
    fn coach(timeline: &Timeline, passed: &[(&str, u32)]) -> Coach {
        let passed: BTreeMap<String, BTreeSet<u32>> = passed
            .iter()
            .map(|&(id, passed)| (id.to_owned(), (0..passed).collect()))
            .collect();
        Coach::new(Ladder::new(&passages::of_midi(timeline), timeline, &passed).unwrap())
    }

    /// The real judge of what a [`Drive`] plays, and its clock.
    struct Played {
        judge: Judge,
        drive: Drive,
        keys: Vec<(u8, f64)>,
        seeks: u32,
    }

    impl Played {
        fn of(drive: Drive, timeline: &Timeline) -> Self {
            let owed = expected(timeline, drive.step.playing);
            let starts = (0..timeline.measure_count())
                .map(|m| m as f64 * 2000.)
                .collect();
            let (start, end) = Self::span(&drive);
            let keys = owed
                .iter()
                .filter(|note| (start..end).contains(&note.on_ms))
                .map(|note| (note.key, note.on_ms))
                .collect();
            let end_ms = timeline.duration_ms();
            let mut judge = Judge::new(owed, starts, end_ms, Windows::DEFAULT, 0.);
            judge.set_loop([(start, end)]);
            let mut played = Self {
                judge,
                drive,
                keys,
                seeks: 0,
            };
            played.tick(start);
            played
        }

        fn span(drive: &Drive) -> (f64, f64) {
            let ms = |measure: usize| measure as f64 * 2000.;
            (ms(drive.measures.start), ms(drive.measures.end))
        }

        fn moment(&self, ms: f64) -> Moment {
            Moment {
                seeks: self.seeks,
                ms,
                published_ms: ms,
                speed: f64::from(self.drive.step.speed) / 100.,
                wait: self.drive.step.wait,
                playing: true,
            }
        }

        fn tick(&mut self, ms: f64) {
            self.judge.at(self.moment(ms));
        }

        fn told(&self, coach: &mut Coach) -> Heard {
            coach.follow(
                self.judge.runs(),
                self.judge.run().judgements(),
                self.judge.played(),
            )
        }

        /// The keys of the passage, but the last `left`; a wrong one first when `wrong`.
        fn strike(&mut self, left: usize, wrong: bool) {
            if wrong {
                self.judge.strike(100, self.moment(self.keys[0].1));
            }
            for (key, at) in self.keys[..self.keys.len() - left].iter().copied() {
                self.judge.strike(key, self.moment(at));
            }
        }

        /// The loop comes round, and the judge says the pass over.
        fn wrap(&mut self) {
            let (start, end) = Self::span(&self.drive);
            self.tick(end - 1.);
            self.seeks += 1;
            self.tick(start + GRACE_MS + 1.);
        }

        /// A run, heard at its end.
        fn run(&mut self, coach: &mut Coach, wrong: bool) -> Heard {
            self.strike(0, wrong);
            self.wrap();
            self.told(coach)
        }
    }

    #[test]
    fn a_piece_opens_where_the_player_stands_and_plays_it_from_there() {
        let timeline = piece(8);
        let mut coach = coach(&timeline, &[("1-4", 8), ("5-8", 5)]);
        assert_eq!(coach.mode(), Mode::Opening);
        assert_eq!(
            coach.ladder().sentence(&NONE),
            "measures 5\u{2013}8, both hands, 75 %"
        );
        let drive = coach.go_on();
        assert_eq!(coach.mode(), Mode::Climbing);
        assert_eq!(drive.measures, 4..8);
        assert_eq!(
            drive.step,
            Step {
                playing: Playing::Both,
                speed: 75,
                wait: false
            }
        );
    }

    #[test]
    fn the_judge_s_passes_over_make_the_runs_and_the_third_pauses_and_is_kept() {
        let timeline = piece(8);
        for passed in [0, 5] {
            let mut coach = coach(&timeline, &[("1-4", passed)]);
            let mut played = Played::of(coach.go_on(), &timeline);
            for n in 1..CLEAN_RUNS {
                // Not before the judge says the pass over.
                played.strike(0, false);
                assert_eq!(played.told(&mut coach), Heard::default());
                played.wrap();
                let heard = played.told(&mut coach);
                assert!(heard.changed && !heard.pause && heard.passed.is_none());
                assert_eq!(coach.said(), Some(Said::Clean(n)));
                // The next tick says nothing new.
                assert_eq!(played.told(&mut coach), Heard::default());
            }
            let heard = played.run(&mut coach, false);
            assert_eq!(
                heard,
                Heard {
                    changed: true,
                    passed: Some(("1-4".to_owned(), passed)),
                    pause: true
                }
            );
            assert!(coach.ladder().waiting());
            // Whatever is still played until the pause does not count.
            assert_eq!(played.run(&mut coach, true), Heard::default());
            let next = coach.go_on();
            assert_eq!(next.step, STEPS[passed as usize + 1]);
            assert_eq!(coach.ladder().clean(), 0);
        }
    }

    #[test]
    fn a_fault_empties_the_boxes_until_its_run_is_over() {
        let timeline = piece(8);
        let mut coach = coach(&timeline, &[]);
        let mut played = Played::of(coach.go_on(), &timeline);
        played.run(&mut coach, false);
        played.run(&mut coach, false);
        played.strike(0, true);
        assert!(played.told(&mut coach).changed);
        assert_eq!((coach.ladder().clean(), coach.lost()), (0, 2));
        assert_eq!(
            coach.said().unwrap().words(&NONE),
            "Wrong key in measure 1. The count starts again."
        );
        played.wrap();
        assert!(played.told(&mut coach).changed);
        assert_eq!(coach.lost(), 0);
        played.run(&mut coach, false);
        assert_eq!(coach.said(), Some(Said::Clean(1)));
    }

    #[test]
    fn a_pass_left_by_a_seek_is_not_counted_and_the_count_stays() {
        let timeline = piece(8);
        let mut coach = coach(&timeline, &[]);
        let mut played = Played::of(coach.go_on(), &timeline);
        played.run(&mut coach, false);
        played.strike(6, false);
        played.seeks += 2;
        played.tick(0.);
        assert_eq!(played.told(&mut coach), Heard::default());
        assert_eq!(coach.ladder().clean(), 1);
        played.run(&mut coach, false);
        assert_eq!(coach.said(), Some(Said::Clean(2)));
    }

    #[test]
    fn a_judge_that_starts_again_is_not_taken_for_the_one_before() {
        let timeline = piece(8);
        let mut coach = coach(&timeline, &[]);
        let drive = coach.go_on();
        let mut played = Played::of(drive.clone(), &timeline);
        played.run(&mut coach, false);
        // Half a run, then another judge of the same step: its first pass is 0 again, and has as
        // many judgements as the one before when it is heard.
        played.strike(8, false);
        played.told(&mut coach);
        let mut other = Played::of(drive, &timeline);
        coach.judge_replaced();
        assert_eq!(coach.ladder().clean(), 1, "the count stays");
        assert_eq!(other.run(&mut coach, false).passed, None);
        assert_eq!(coach.said(), Some(Said::Clean(2)));
        // The same judge, in another of its runs.
        let judgements = other.judge.run().judgements()[..4].to_vec();
        coach.follow(1, &judgements, None);
        assert_eq!(coach.ladder().clean(), 2);
        let heard = coach.follow(1, other.judge.run().judgements(), Some(0));
        assert!(heard.pause, "its pass 0 is a run of its own");
    }

    #[test]
    fn an_earlier_step_is_played_again_and_not_kept_again() {
        let timeline = piece(8);
        let mut coach = coach(&timeline, &[("1-4", 8), ("5-8", 5)]);
        assert_eq!(coach.practise(1, 6), None, "locked");
        assert_eq!(coach.mode(), Mode::Opening, "nothing done");
        let drive = coach.practise(0, 7).unwrap();
        assert_eq!((drive.measures.clone(), drive.step), (0..4, STEPS[7]));
        assert!(!coach.at_standing());
        let mut played = Played::of(drive, &timeline);
        played.run(&mut coach, false);
        played.run(&mut coach, false);
        let heard = played.run(&mut coach, false);
        assert_eq!((heard.pause, heard.passed), (true, None));
        assert_eq!(coach.said().unwrap().words(&NONE), "Step passed again!");
        assert_eq!(coach.go_on().measures, 4..8);
        assert!(coach.at_standing());
    }

    #[test]
    fn out_of_the_ladder_nothing_is_counted_until_he_comes_back() {
        let timeline = piece(8);
        let mut coach = coach(&timeline, &[]);
        let mut played = Played::of(coach.go_on(), &timeline);
        played.run(&mut coach, false);
        coach.leave();
        assert_eq!((coach.mode(), coach.said()), (Mode::Free, None));
        assert_eq!(played.run(&mut coach, false), Heard::default());
        coach.come_back();
        assert_eq!(coach.mode(), Mode::Opening);
        assert_eq!(coach.ladder().clean(), 0);
        assert_eq!(played.run(&mut coach, false), Heard::default());
        assert_eq!(coach.go_on().step, STEPS[0]);
    }

    #[test]
    fn what_came_is_said_in_words() {
        let names = ["1", "2", "1", "2"];
        let fault = |grade| Said::Fault { grade, measure: 3 }.words(&names);
        assert_eq!(
            fault(Grade::Missed),
            "Missed note in measure 2 (2nd time). The count starts again."
        );
        assert!(fault(Grade::Late).starts_with("Late note in"));
        assert_eq!(
            Said::Clean(1).words(&names),
            "Clean run! 2 more pass the step."
        );
        assert_eq!(
            Said::Clean(2).words(&names),
            "Clean run! One more passes the step."
        );
    }
}
