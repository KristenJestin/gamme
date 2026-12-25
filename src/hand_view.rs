//! The hands over the keys of the play screen (#311): where each is now, how it goes to its next place,
//! what is said of it. The drawing itself is `hand.rs`'s, the painting `falling.rs`'s.
//!
//! - **The plan** ([`Plan`]) is made once for a piece and its hands, off the main thread: the fingers
//!   (`fingering.rs`), then for each hand its moments, one for each chord or note it strikes, with the
//!   place it sits at and the keys it still holds. Its chords are those the music waits for
//!   (`practice.rs`), which are not the same for a hand alone and for both ([`Part`]).
//! - **Where a hand is** ([`Target`]): on its place while nothing plays, else at its last moment, or at the
//!   one the music waits for. Before the first one of what is played, it is on the place of that one.
//! - **It slides** to the next moment just before it is due while the music goes on, so that it is there in
//!   time; where the music waits, or jumps, in [`SLIDE`] once it is sent there. With reduced motion asked
//!   for by the system, it is there at once.
//! - **A finger that plays is lit by where the piece is** ([`Reached`]), never by where its hand goes: struck
//!   early, a note sends the hand on, but the next finger is lit only as its own note is due.
//! - **The poses are worked out ahead**, off the main thread, a few at a time ([`Hands::missing`],
//!   [`work`]): the one needed now first, then those to come, round the bars repeated. Until one is there,
//!   nothing is drawn of that hand: a frame never works one out, nor waits for it.
//! - **A move is announced** three beats ahead ([`Plan::to_come`]), a thumb passing under with it.
//!
//! A chord no hand can play has no hand, and nothing is said of it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::fingering::{Fingering, TOGETHER_MS};
use crate::hand::{Board, Frame, Moment, Pose, Poses, Press, Shown, Steady, between, still};
use crate::keyboard::is_black;
use crate::practice::Playing;
use crate::timeline::{Hand, Note, Timeline};

/// How long a hand takes to its next place where the music does not say when to be there.
pub const SLIDE: Duration = Duration::from_millis(420);

/// The part of a bar a hand takes to its next moment while the music goes on: a little more than half a
/// beat of four. At least and at most, in ms of the piece.
const SLIDE_BAR: f64 = 0.15;
const SLIDE_MS: (f64, f64) = (120., 600.);

/// How far ahead a move is said, as a part of a bar: three beats of four. In ms, at least and at most.
const SAID_BAR: f64 = 0.75;
const SAID_MS: (f64, f64) = (600., 6_000.);

/// A bar's length where the piece has none.
const BAR_MS: f64 = 2_000.;

/// A key let go no later than this after the next is struck is not held over it, as `fingering.rs` has it.
const OVERLAP_MS: f64 = 40.;

/// How long a finger is lit at least, and how near what is to be played its first note is for a hand laid
/// there to show it.
const LEAST_MS: f64 = 15.;

/// The most semitones between a finger and the thumb that passes under it, a fourth as in a broken chord:
/// farther, the whole hand goes.
const PASS_MOST: u8 = 5;

/// How long a finger goes out before it plays again, or another finger its key, in ms of the piece: at least
/// that long to the eye, a piece never being played faster than written. Half the time between two notes
/// nearer than twice that.
const GONE_MS: f64 = 120.;

/// The clock and the notes round apart.
const SLACK_MS: f64 = 1.;

/// How many moments to come have their pose worked out, for each hand, and how many poses at a time: a
/// batch is over soon enough for a jump to have its own at once.
const AHEAD: usize = 24;
const BATCH: usize = 8;

type Keys = [Option<u8>; 5];

/// The chords as the hand alone had them: 15 ms.
fn chords_of(timeline: &Timeline, kept: impl Fn(Hand) -> bool) -> Vec<Vec<usize>> {
    let notes = timeline.notes();
    let mut chords: Vec<Vec<usize>> = Vec::new();
    for (index, note) in notes.iter().enumerate().filter(|(_, it)| kept(it.hand)) {
        match chords.last_mut() {
            Some(chord) if note.on_ms - notes[chord[0]].on_ms <= 15. => chord.push(index),
            _ => chords.push(vec![index]),
        }
    }
    chords
}

/// What a hand plays together, and where it sits then.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub on_ms: f64,
    /// Where its chord starts, when its fingers are lit: the other hand may strike a little before.
    due_ms: f64,
    /// Its place, among [`Side::places`].
    pub place: usize,
    /// None when no hand can play it.
    pub moment: Option<Moment>,
    /// Until when each finger that strikes sounds.
    off_ms: [f64; 5],
}

impl Step {
    /// The finger and the key struck, when there is only one.
    fn only(&self) -> Option<(u8, u8)> {
        let mut struck = self.struck();
        struck.next().filter(|_| struck.next().is_none())
    }

    fn struck(&self) -> impl Iterator<Item = (u8, u8)> {
        let presses = self.moment.iter().flat_map(|moment| &moment.presses);
        presses
            .filter(|press| press.struck)
            .map(|press| (press.finger, press.key))
    }
}

/// The notes a hand struck last where the piece is, worked out once for each: a frame only compares.
#[derive(Clone, Copy, Debug)]
struct Reached {
    /// Where the piece is while these are the last, and the stretch that is in.
    from_ms: f64,
    to_ms: f64,
    within: Option<(f64, f64)>,
    /// Until when each finger is lit; those that strike nothing never are.
    until_ms: [f64; 5],
}

impl Reached {
    fn holds(&self, ms: f64, within: Option<(f64, f64)>) -> bool {
        self.within == within && self.from_ms <= ms && ms < self.to_ms
    }
}

/// How long a hand stays at a place: from its first moment there to the first of the next.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stay {
    pub from_ms: f64,
    pub to_ms: f64,
    /// The lowest and the highest key under it.
    pub low: u8,
    pub high: u8,
    /// How it is come to; none for the first.
    pub by: Option<Move>,
}

/// A hand, alone or with the other: the music waits for the chords of what is played, and a note of the
/// other hand may start one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    hand: Hand,
    both: bool,
}

impl Part {
    /// The left hand first, in the order of [`Part::index`].
    const ALL: [Self; 4] = [
        Self::new(Hand::Left, false),
        Self::new(Hand::Left, true),
        Self::new(Hand::Right, false),
        Self::new(Hand::Right, true),
    ];

    const fn new(hand: Hand, both: bool) -> Self {
        Self { hand, both }
    }

    /// What `hand` is when `playing` is played.
    fn of(hand: Hand, playing: Playing) -> Self {
        Self::new(hand, playing == Playing::Both)
    }

    fn index(self) -> usize {
        let hand = match self.hand {
            Hand::Left => 0,
            Hand::Right => 2,
        };
        hand + usize::from(self.both)
    }
}

/// One hand through the piece.
#[derive(Clone, Debug, Default, PartialEq)]
struct Side {
    steps: Vec<Step>,
    places: Vec<Keys>,
    stays: Vec<Stay>,
}

/// A finger that passes another, instead of a hand that slides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// The thumb, under this finger.
    Under(u8),
    /// This finger, over the thumb.
    Over(u8),
}

/// A hand that goes to another place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Move {
    pub hand: Hand,
    pub higher: bool,
    pub pass: Option<Pass>,
    /// The finger that plays first there, and its key: the thumb of a chord it plays in.
    pub finger: u8,
    pub key: u8,
}

/// Where a hand is laid before it plays: its lowest key and its highest, with their fingers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub hand: Hand,
    pub low: (u8, u8),
    pub high: (u8, u8),
    /// Whether they are five white keys side by side.
    pub neighbours: bool,
}

/// A pose of a hand: on one of its places, playing nothing, or at one of its moments.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Rest(usize),
    Step(usize),
}

/// The stretches of the piece that are played, in ms, in order; none: all of it.
pub type Stretches = [(f64, f64)];

/// The stretch that holds `ms`.
fn stretch_of(stretches: &Stretches, ms: f64) -> Option<usize> {
    let holds = |&(from, to): &(f64, f64)| ms >= from - SLACK_MS && ms < to - SLACK_MS;
    stretches.iter().position(holds)
}

/// Whether what stands at `ms` is where it plays.
pub fn inside(ms: f64, stretches: &Stretches) -> bool {
    stretches.is_empty() || stretch_of(stretches, ms).is_some()
}

/// Where the piece is at `ms`: at the very end of a stretch, the window holds it until the sound goes
/// round, and what is played is the start of the next.
pub fn gone_round(ms: f64, stretches: &Stretches) -> f64 {
    let ended = stretches
        .iter()
        .position(|(_, to)| (to - ms).abs() < SLACK_MS);
    ended.map_or(ms, |at| stretches[(at + 1) % stretches.len()].0)
}

/// The notes `own` a hand has in a chord, by time, in as few moments as it can strike them: those
/// `fingering.rs` has it strike together, joined while no finger goes to another key, nor a key to another
/// finger. What it has no finger for is apart, and takes no light away.
fn in_turn(
    notes: &[Note],
    finger: impl Fn(usize) -> Option<u8>,
    own: impl Iterator<Item = usize>,
) -> Vec<Vec<usize>> {
    let mut moments: Vec<Vec<usize>> = Vec::new();
    for index in own {
        match moments.last_mut() {
            Some(moment) if notes[index].on_ms - notes[moment[0]].on_ms <= TOGETHER_MS => {
                moment.push(index);
            }
            _ => moments.push(vec![index]),
        }
    }
    let joins = |turn: &[usize], then: &[usize]| {
        let agree = |a: usize, b: usize| {
            let same_key = notes[a].key == notes[b].key;
            finger(a).is_some() && finger(b).is_some() && (finger(a) == finger(b)) == same_key
        };
        then.iter().all(|&b| turn.iter().all(|&a| agree(a, b)))
    };
    let mut turns: Vec<Vec<usize>> = Vec::new();
    for moment in moments {
        match turns.last_mut() {
            Some(turn) if joins(&turn[..], &moment) => turn.extend(moment),
            _ => turns.push(moment),
        }
    }
    turns
}

impl Side {
    /// `chords` are those of what is played: its own notes are taken in each.
    fn of(timeline: &Timeline, fingering: &Fingering, hand: Hand, chords: &[Vec<usize>]) -> Self {
        let notes = timeline.notes();
        let places: Vec<Keys> = fingering.places(hand).iter().map(|it| it.keys).collect();
        // The notes that may still be held, with their finger.
        let mut held: Vec<(f64, u8, u8)> = Vec::new();
        let mut steps = Vec::with_capacity(chords.len());
        let finger = |index: usize| fingering.finger(index).map(|finger| finger.number());
        let turns = chords.iter().flat_map(|chord| {
            let own = chord.iter().copied();
            let own = own.filter(|&index| notes[index].hand == hand);
            let turns = in_turn(notes, finger, own).into_iter().enumerate();
            // The first is lit as the chord starts, the others on their own.
            turns.map(move |(turn, group)| (if turn == 0 { chord[0] } else { group[0] }, group))
        });
        for (due, group) in turns {
            let (on_ms, due_ms) = (notes[group[0]].on_ms, notes[due].on_ms);
            held.retain(|&(off_ms, ..)| off_ms > on_ms + OVERLAP_MS);
            let last = group.last().copied().unwrap_or_default();
            let after = fingering.places(hand).partition_point(|it| it.from <= last);
            let place = after.saturating_sub(1);
            let fingers = group
                .iter()
                .map(|&index| Some((index, fingering.finger(index)?.number())));
            let fingers: Option<Vec<(usize, u8)>> = fingers.collect();
            let mut off_ms = [on_ms; 5];
            let moment = fingers.filter(|_| after > 0).map(|fingers| {
                let press = |finger, key, struck| Press {
                    finger,
                    key,
                    struck,
                };
                let mut presses: Vec<Press> = Vec::new();
                for (index, finger) in fingers {
                    let note = &notes[index];
                    presses.push(press(finger, note.key, true));
                    if let Some(off) = off_ms.get_mut(usize::from(finger).wrapping_sub(1)) {
                        *off = off.max(note.off_ms);
                    }
                }
                let struck = |finger, key| {
                    let same = |it: &Press| it.finger == finger || it.key == key;
                    presses.iter().any(same)
                };
                held.retain(|&(_, finger, key)| !struck(finger, key));
                let struck: Vec<Press> = presses.clone();
                presses.extend(
                    held.iter()
                        .map(|&(_, finger, key)| press(finger, key, false)),
                );
                for (press, &index) in struck.iter().zip(&group) {
                    held.push((notes[index].off_ms, press.finger, press.key));
                }
                Moment {
                    hand,
                    place: places[place],
                    next: places.get(place + 1).copied(),
                    presses,
                }
            });
            steps.push(Step {
                on_ms,
                due_ms,
                place,
                moment,
                off_ms,
            });
        }
        let mut side = Self {
            steps,
            places,
            stays: Vec::new(),
        };
        side.stays = side.stays(hand, timeline.duration_ms());
        side
    }

    fn stays(&self, hand: Hand, end_ms: f64) -> Vec<Stay> {
        let mut stays: Vec<Stay> = Vec::new();
        let mut last: Option<usize> = None;
        for (index, step) in self.steps.iter().enumerate() {
            if step.moment.is_none() {
                continue;
            }
            let by = last.and_then(|last| self.moved(hand, last, index));
            let first = last.is_none();
            last = Some(index);
            if !first && by.is_none() {
                continue;
            }
            let keys = || self.places[step.place].iter().copied().flatten();
            let (Some(low), Some(high)) = (keys().min(), keys().max()) else {
                continue;
            };
            if let Some(before) = stays.last_mut() {
                before.to_ms = step.on_ms;
            }
            stays.push(Stay {
                from_ms: step.on_ms,
                to_ms: end_ms,
                low,
                high,
                by,
            });
        }
        stays
    }

    /// The last notes due at `ms`, in the stretch `within`, and until when their fingers are lit: their
    /// end, but gone a moment before the same finger, or the same key, is played again.
    fn reached(&self, ms: f64, within: Option<(f64, f64)>, stretches: &Stretches) -> Reached {
        let next = self
            .steps
            .partition_point(|step| step.due_ms <= ms + SLACK_MS);
        let due = |at: usize| self.steps.get(at).map(|step| step.due_ms - SLACK_MS);
        let last = next.checked_sub(1);
        let mut until_ms = [f64::NEG_INFINITY; 5];
        let from = within.map_or(f64::NEG_INFINITY, |(from, _)| from - SLACK_MS);
        if let Some(last) = last.filter(|&last| self.steps[last].on_ms >= from) {
            let step = &self.steps[last];
            let after = self.after(last, stretches);
            for (finger, key) in step.struck() {
                let at = usize::from(finger).wrapping_sub(1);
                let Some(until) = until_ms.get_mut(at) else {
                    continue;
                };
                // However short, it is seen where the music waits.
                *until = step.off_ms[at].max(step.due_ms + LEAST_MS);
                if let Some((after, wait)) = after
                    && self.steps[after]
                        .struck()
                        .any(|(f, k)| f == finger || k == key)
                {
                    *until = until.min(step.on_ms + wait - GONE_MS.min(wait / 2.));
                }
            }
        }
        Reached {
            from_ms: last.and_then(due).unwrap_or(f64::NEG_INFINITY),
            to_ms: due(next).unwrap_or(f64::INFINITY),
            within,
            until_ms,
        }
    }

    /// The last moment at `ms`; none before the first of the stretch it is in.
    fn at(&self, ms: f64, stretches: &Stretches) -> Option<usize> {
        let last = self
            .steps
            .partition_point(|step| step.due_ms <= ms + SLACK_MS)
            .checked_sub(1)?;
        let from = stretch_of(stretches, ms).map_or(f64::NEG_INFINITY, |at| stretches[at].0);
        (self.steps[last].on_ms >= from - SLACK_MS).then_some(last)
    }

    /// The first moment from `ms` on, and how long until it is due: round the stretches where they are.
    fn first_from(&self, ms: f64, stretches: &Stretches) -> Option<(usize, f64)> {
        self.first_in(stretch_of(stretches, ms), ms, stretches)
    }

    /// The same, `ms` being of the stretch `here`, or just past its end.
    fn first_in(
        &self,
        here: Option<usize>,
        ms: f64,
        stretches: &Stretches,
    ) -> Option<(usize, f64)> {
        let first = |from: f64, to: f64| {
            let at = self.steps.partition_point(|step| step.on_ms < from);
            let step = self.steps.get(at)?;
            (step.on_ms < to).then_some((at, step.due_ms - from))
        };
        let Some(here) = here else {
            return first(ms, f64::INFINITY);
        };
        let mut gone = 0.;
        let mut from = ms;
        for turn in 0..=stretches.len() {
            let (start, to) = stretches[(here + turn) % stretches.len()];
            if turn > 0 {
                from = start - SLACK_MS;
            }
            if let Some((at, wait)) = first(from, to - SLACK_MS) {
                return Some((at, gone + wait));
            }
            gone += to - from;
        }
        None
    }

    /// The moment after `step`, and how long after it.
    fn after(&self, step: usize, stretches: &Stretches) -> Option<(usize, f64)> {
        let on_ms = self.steps.get(step)?.on_ms;
        let here = stretch_of(stretches, on_ms);
        self.first_in(here, on_ms.next_up(), stretches)
    }

    /// The first move of `hand` after the moment it is at when the piece is at `ms`, as [`Plan::to_come`].
    fn to_come(
        &self,
        hand: Hand,
        ms: f64,
        within: f64,
        stretches: &Stretches,
    ) -> Option<(Move, u8)> {
        let mut step = self.at(ms, stretches)?;
        let mut gone = 0.;
        loop {
            let (next, wait) = self.after(step, stretches)?;
            gone += wait;
            if gone > within + SLACK_MS {
                return None;
            }
            if let Some(by) = self.moved(hand, step, next) {
                let (_, last) = self.steps[step].struck().min()?;
                return Some((by, last));
            }
            step = next;
        }
    }

    /// How the hand goes from the moment `from` to the moment `to`; none when it stays.
    fn moved(&self, hand: Hand, from: usize, to: usize) -> Option<Move> {
        let (before, after) = (self.steps.get(from)?, self.steps.get(to)?);
        if before.place == after.place {
            return None;
        }
        let was = self.places.get(before.place)?;
        let goes = self.places.get(after.place)?;
        let by: i32 = was
            .iter()
            .zip(goes)
            .filter_map(|(was, goes)| Some(i32::from((*goes)?) - i32::from((*was)?)))
            .sum();
        if by == 0 {
            return None;
        }
        let (finger, key) = after.struck().min()?;
        let pass = before
            .only()
            .zip(after.only())
            .filter(|((_, was), (_, goes))| was.abs_diff(*goes) <= PASS_MOST)
            .and_then(|((a, was), (b, goes))| {
                // From the thumb outwards.
                let outwards = match hand {
                    Hand::Right => goes > was,
                    Hand::Left => goes < was,
                };
                match (a, b, outwards) {
                    (2..=4, 1, true) => Some(Pass::Under(a)),
                    (1, 2..=4, false) => Some(Pass::Over(b)),
                    _ => None,
                }
            });
        Some(Move {
            hand,
            higher: by > 0,
            pass,
            finger,
            key,
        })
    }
}

/// The fingers of a piece, and its hands moment by moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    fingering: Fingering,
    /// By [`Part::index`].
    sides: [Side; 4],
}

/// `part` of the length of the bar at `ms`, held to `most` and least.
fn part_of_a_bar(timeline: &Timeline, ms: f64, part: f64, (least, most): (f64, f64)) -> f64 {
    let bar = timeline.measure_at(ms + SLACK_MS);
    let start = timeline.measure_start_ms(bar);
    let end = timeline.measure_start_ms(bar + 1);
    let long = start.zip(end).map_or(BAR_MS, |(start, end)| end - start);
    (long * part).clamp(least, most)
}

/// How far ahead of `ms` a move is said.
pub fn said_ahead(timeline: &Timeline, ms: f64) -> f64 {
    part_of_a_bar(timeline, ms, SAID_BAR, SAID_MS)
}

impl Plan {
    /// Off the main thread: a long piece takes a moment.
    pub fn of(timeline: &Timeline) -> Self {
        let fingering = Fingering::of(timeline);
        let sides = Part::ALL.map(|Part { hand, both }| {
            let chords = chords_of(timeline, |of| both || of == hand);
            Side::of(timeline, &fingering, hand, &chords)
        });
        Self { fingering, sides }
    }

    pub fn fingering(&self) -> &Fingering {
        &self.fingering
    }

    fn side(&self, part: Part) -> &Side {
        &self.sides[part.index()]
    }

    /// Where a hand is said to be and to go, in words and over the keys: the same whatever is played.
    fn said(&self, hand: Hand) -> &Side {
        self.side(Part::new(hand, true))
    }

    pub fn stays(&self, hand: Hand) -> &[Stay] {
        &self.said(hand).stays
    }

    /// Whether a hand can be laid anywhere for what `playing` plays.
    pub fn lays(&self, playing: Playing) -> bool {
        hands(playing).any(|hand| !self.said(hand).places.is_empty())
    }

    /// The key under each finger there.
    fn keys(&self, part: Part, target: Target) -> Option<Keys> {
        let side = self.side(part);
        let place = match target {
            Target::Rest(place) => place,
            Target::Step(step) => side.steps.get(step)?.place,
        };
        side.places.get(place).copied()
    }

    /// What `hand.rs` is asked for.
    fn moment(&self, part: Part, target: Target) -> Option<Moment> {
        match target {
            Target::Step(step) => self.side(part).steps.get(step)?.moment.clone(),
            Target::Rest(_) => Some(Moment {
                hand: part.hand,
                place: self.keys(part, target)?,
                next: None,
                presses: Vec::new(),
            }),
        }
    }

    /// Where the hand of `part` is at `ms`: `placed` on the place where it starts, before anything is
    /// played.
    fn target(&self, part: Part, ms: f64, placed: bool, stretches: &Stretches) -> Option<Target> {
        let side = self.side(part);
        if side.places.is_empty() {
            return None;
        }
        match side.at(ms, stretches).filter(|_| !placed) {
            Some(step) => Some(Target::Step(step)),
            None => {
                let (step, _) = side.first_from(ms - SLACK_MS, stretches)?;
                let step = &side.steps[step];
                step.moment.as_ref().map(|_| Target::Rest(step.place))
            }
        }
    }

    /// Where `hand` starts what is played from `ms` on, in words.
    pub fn placed(&self, hand: Hand, ms: f64, stretches: &Stretches) -> Option<Placed> {
        let part = Part::new(hand, true);
        let keys = self.keys(part, self.target(part, ms, true, stretches)?)?;
        let mut under: Vec<(u8, u8)> = (1..).zip(keys).filter_map(|(f, k)| Some((f, k?))).collect();
        under.sort_by_key(|&(_, key)| key);
        let (&low, &high) = (under.first()?, under.last()?);
        let whites = under.len() == 5 && under.iter().all(|&(_, key)| !is_black(key));
        let touch =
            |two: &[(u8, u8)]| (two[0].1 + 1..two[1].1).all(is_black) && two[1].1 - two[0].1 <= 2;
        Some(Placed {
            hand,
            low,
            high,
            neighbours: whites && under.windows(2).all(touch),
        })
    }

    /// The first move of `hand` after the moment it is at when the piece is at `ms`, no later than
    /// `within` ms after that moment, and the key it plays last before it.
    pub fn to_come(
        &self,
        hand: Hand,
        ms: f64,
        within: f64,
        stretches: &Stretches,
    ) -> Option<(Move, u8)> {
        self.said(hand).to_come(hand, ms, within, stretches)
    }

    /// How `hand` comes to the keys it strikes at `ms`, when it had to move for them; none when it strikes
    /// nothing then.
    pub fn came(&self, hand: Hand, ms: f64, stretches: &Stretches) -> Option<Move> {
        let side = self.said(hand);
        let step = side.at(ms, stretches)?;
        // From where its chord starts to where it strikes: a hand alone is asked at the latter.
        if ms > side.steps[step].on_ms + SLACK_MS {
            return None;
        }
        let before = step.checked_sub(1)?;
        // Not what comes first: the hand was laid there.
        if stretch_of(stretches, side.steps[before].on_ms) != stretch_of(stretches, ms) {
            return None;
        }
        side.moved(hand, before, step)
    }
}

/// The hands of what is played, the left first; none when he only listens.
pub fn hands(playing: Playing) -> impl Iterator<Item = Hand> {
    let of = match playing {
        Playing::Right => [None, Some(Hand::Right)],
        Playing::Left => [Some(Hand::Left), None],
        Playing::Both => [Some(Hand::Left), Some(Hand::Right)],
        Playing::Listen => [None, None],
    };
    of.into_iter().flatten()
}

/// What the hands are to show at a frame.
#[derive(Clone, Copy, Debug)]
pub struct Asks<'a> {
    pub playing: Playing,
    /// Where the piece is, or the moment the music waits for: where the hands go.
    pub at_ms: f64,
    /// Where the piece is, whatever is waited for: which fingers play.
    pub position_ms: f64,
    /// Nothing is played yet: the hands are laid where they start.
    pub placed: bool,
    /// The music goes on by itself: a hand is on its way before it is due.
    pub goes_on: bool,
    pub stretches: &'a Stretches,
    /// With the system's reduced motion, no slide.
    pub still: bool,
    pub now: Instant,
}

/// The place a hand goes to next, shown a little ahead: the finger that plays first there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ahead {
    pub finger: u8,
    /// Where that finger is now, and where it will be.
    pub from: [f32; 2],
    pub at: [f32; 2],
}

/// A hand at a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub hand: Hand,
    pub frame: Arc<Frame>,
    /// The key under each finger, and which fingers play now: those lit, though their hand may be gone on.
    pub keys: Keys,
    pub plays: [bool; 5],
    pub placed: bool,
    pub ahead: Option<Ahead>,
}

/// How one hand moves from a frame to the next.
#[derive(Clone, Debug, Default)]
struct Motion {
    steady: Steady,
    /// Where it was at the last frame, and where the music was taking it.
    at: Option<Target>,
    expected: Option<Target>,
    /// Where it comes from and since when, when it was sent away.
    from: Option<(Arc<Pose>, bool, Instant)>,
    /// The pose of the last frame, and whether its hand was drawn.
    last: Option<(Arc<Pose>, bool)>,
    reached: Option<Reached>,
}

/// A pose asked for.
pub type Asked = (Part, Target);

/// How high the keys are at least for a hand to be drawn on them, on white keys of that width: on shorter
/// ones the thumb is too near the other fingers for the hand at rest (`hand.rs`), and the one bent instead
/// is askew. Its numbers are shown alone then.
const HAND_KEYS: f32 = 102.;
const WHITE: f32 = 36.;

/// How many white keys an octave takes: past it, a hand without its outline is too wide, else its keys are
/// only too low.
const OCTAVE: f32 = 8.;

/// Whether the keys of `board` are too low for a hand.
fn too_low(board: &Board) -> bool {
    board.tall * WHITE < HAND_KEYS * board.white
}

/// The poses asked for, worked out; none where there is no hand to lay.
type Laid = Vec<(Asked, Option<Arc<Pose>>)>;

/// The hands as the play screen holds them.
#[derive(Default)]
pub struct Hands {
    plan: Option<Arc<Plan>>,
    /// The keyboard as it was painted last.
    board: Option<Board>,
    /// The store of the poses, away while some are worked out.
    store: Option<Poses>,
    away: bool,
    /// The poses ready, by the hand ([`Part::index`]) and what it does.
    ready: HashMap<(usize, Target), Option<Arc<Pose>>>,
    motions: [Motion; 4],
}

/// Works out the poses `asked`, off the main thread, and gives the store back.
pub fn work(mut poses: Poses, plan: &Plan, board: &Board, asked: &[Asked]) -> (Poses, Laid) {
    #[cfg(test)]
    testing::WORKED.set(testing::WORKED.get() + asked.len());
    let laid = asked.iter().map(|&(part, target)| {
        let moment = plan.moment(part, target);
        let pose = moment.and_then(|moment| poses.at(&moment, board));
        ((part, target), pose)
    });
    let laid = laid.collect();
    (poses, laid)
}

fn slow_then_fast(part: f64) -> f32 {
    let part = part.clamp(0., 1.);
    (part * part * (3. - 2. * part)) as f32
}

impl Hands {
    pub fn plan(&self) -> Option<&Arc<Plan>> {
        self.plan.as_ref()
    }

    /// Another piece, or other hands: nothing of the plan before is left.
    pub fn set_plan(&mut self, plan: Option<Arc<Plan>>) {
        self.plan = plan;
        self.forget();
    }

    /// Whether the keyboard is another one than was painted before: its poses are to be worked out.
    pub fn set_board(&mut self, board: Board) -> bool {
        if self.board == Some(board) {
            return false;
        }
        self.board = Some(board);
        self.forget();
        true
    }

    fn forget(&mut self) {
        self.ready.clear();
        self.motions = Default::default();
    }

    /// The hands are not shown: they come back where they are, without a slide.
    pub fn hide(&mut self) {
        self.motions = Default::default();
    }

    /// Whether one is on its way at `now`, by itself.
    pub fn moving(&self, now: Instant) -> bool {
        let on_its_way = |motion: &Motion| {
            let from = motion.from.as_ref();
            from.is_some_and(|(_, _, since)| now.saturating_duration_since(*since) < SLIDE)
        };
        self.motions.iter().any(on_its_way)
    }

    /// The next poses to work out for `asks`, the nearest first, with what it takes: none when all are
    /// there, or while some are being worked out. Those no longer near are forgotten.
    pub fn missing(&mut self, asks: &Asks) -> Option<(Poses, Arc<Plan>, Board, Vec<Asked>)> {
        let (plan, board) = (self.plan.clone()?, self.board?);
        if self.away {
            return None;
        }
        let mut near: Vec<Asked> = Vec::new();
        let mut later: Vec<Vec<Asked>> = Vec::new();
        for hand in hands(asks.playing) {
            let part = Part::of(hand, asks.playing);
            let side = plan.side(part);
            let Some(target) = plan.target(part, asks.at_ms, asks.placed, asks.stretches) else {
                continue;
            };
            near.push((part, target));
            let mut step = match target {
                Target::Step(step) => Some(step),
                Target::Rest(_) => {
                    let first = side.first_from(asks.at_ms - SLACK_MS, asks.stretches);
                    let first = first.map(|(step, _)| step);
                    near.extend(first.map(|step| (part, Target::Step(step))));
                    first
                }
            };
            let mut ahead = Vec::new();
            for _ in 0..AHEAD {
                let next = step.and_then(|step| side.after(step, asks.stretches));
                step = next.map(|(step, _)| step);
                ahead.extend(step.map(|step| (part, Target::Step(step))));
            }
            later.push(ahead);
        }
        // Both hands in turn: the nearest of each.
        for turn in 0..AHEAD {
            near.extend(later.iter().filter_map(|hand| hand.get(turn)));
        }
        let is_near = |kept| {
            near.iter()
                .any(|&(part, target)| (part.index(), target) == kept)
        };
        self.ready.retain(|&kept, _| is_near(kept));
        let mut missing: Vec<Asked> = Vec::new();
        for asked in near {
            let ready = self.ready.contains_key(&(asked.0.index(), asked.1));
            if !ready && !missing.contains(&asked) {
                missing.push(asked);
            }
        }
        missing.truncate(BATCH);
        if missing.is_empty() {
            return None;
        }
        self.away = true;
        let store = self.store.take().unwrap_or_default();
        Some((store, plan, board, missing))
    }

    /// The poses worked out for `plan` on `board` are there: not used when either is another since.
    pub fn laid(&mut self, (store, laid): (Poses, Laid), plan: &Arc<Plan>, board: Board) {
        self.store = Some(store);
        self.away = false;
        let same = self.plan.as_ref().is_some_and(|now| Arc::ptr_eq(now, plan));
        if same && self.board == Some(board) {
            let laid = laid.into_iter();
            self.ready
                .extend(laid.map(|((part, target), pose)| ((part.index(), target), pose)));
        }
    }

    fn pose(&self, (part, target): Asked) -> Option<&Arc<Pose>> {
        self.ready.get(&(part.index(), target))?.as_ref()
    }

    /// Whether the hand of `target` is drawn, or its numbers alone, `next` the moment after it.
    fn draws(&self, steady: &mut Steady, part: Part, target: Target, next: Option<usize>) -> bool {
        let can = |target| self.ready.get(&(part.index(), target));
        let holds = |pose: &Option<Arc<Pose>>| pose.as_ref().is_some_and(|pose| pose.holds());
        let own = can(target).is_some_and(holds);
        let Target::Step(step) = target else {
            return own;
        };
        let after = next.map(|next| can(Target::Step(next)));
        if after == Some(None) {
            // Not known yet: nothing is decided of what comes.
            return own;
        }
        let after = after.flatten().map(holds);
        steady.draws(step, |at| if at == step { Some(own) } else { after })
    }

    /// The hands at a frame. One whose pose is not there yet is not given.
    pub fn frame(&mut self, asks: &Asks, timeline: &Timeline) -> Vec<Drawn> {
        let Some(plan) = self.plan.clone() else {
            return Vec::new();
        };
        let mut drawn = Vec::new();
        for part in Part::ALL {
            let mut motion = std::mem::take(&mut self.motions[part.index()]);
            let shown = hands(asks.playing).any(|of| Part::of(of, asks.playing) == part);
            let given = shown.then(|| self.one(part, &plan, &mut motion, asks, timeline));
            match given.flatten() {
                Some(one) => drawn.push(one),
                None => motion = Motion::default(),
            }
            self.motions[part.index()] = motion;
        }
        drawn
    }

    fn one(
        &self,
        part: Part,
        plan: &Plan,
        motion: &mut Motion,
        asks: &Asks,
        timeline: &Timeline,
    ) -> Option<Drawn> {
        let side = plan.side(part);
        let target = plan.target(part, asks.at_ms, asks.placed, asks.stretches)?;
        let pose = self.pose((part, target))?.clone();
        let next = match target {
            Target::Step(step) => side.after(step, asks.stretches),
            Target::Rest(_) => side.first_from(asks.at_ms - SLACK_MS, asks.stretches),
        };
        let after = next.map(|(step, _)| step);
        let has_hand = self.draws(&mut motion.steady, part, target, after);
        if motion.at != Some(target) {
            let sent = motion.at.is_some() && motion.expected != Some(target) && !asks.still;
            motion.from = match sent {
                true => motion.last.take().map(|(pose, had)| (pose, had, asks.now)),
                false => None,
            };
            motion.at = Some(target);
        }
        motion.expected = None;
        motion.last = Some((pose.clone(), has_hand));
        let own = Shown {
            pose: &pose,
            hand: has_hand,
        };
        let mut frame = None;
        if let Some((from, had, since)) = &motion.from {
            let gone = asks.now.saturating_duration_since(*since).as_secs_f32();
            let left = 1. - gone / SLIDE.as_secs_f32();
            if left > 0. {
                let from = Shown {
                    pose: from,
                    hand: *had,
                };
                frame = Some(between(from, own, 1. - left.powi(3)));
            } else {
                motion.from = None;
            }
        }
        // Even while it is still on its way here: in fast notes it would be sent to each of them again,
        // always one behind.
        if asks.goes_on {
            motion.expected = next.map(|(step, _)| Target::Step(step));
        }
        if frame.is_none()
            && asks.goes_on
            && let Some((step, wait)) = next
        {
            // Already gone since the moment it is at; at its place, all of it is still to come.
            let gone = match target {
                Target::Step(at) => asks.at_ms - side.steps[at].on_ms,
                Target::Rest(_) => 0.,
            };
            let long = part_of_a_bar(timeline, asks.at_ms, SLIDE_BAR, SLIDE_MS).min(wait);
            let gone_part = 1. - (wait - gone) / long.max(1.);
            if gone_part > 0.
                && !asks.still
                && let Some(to) = self.pose((part, Target::Step(step)))
            {
                let after = side.after(step, asks.stretches).map(|(step, _)| step);
                let mut ahead = motion.steady.clone();
                let to = Shown {
                    pose: to,
                    hand: self.draws(&mut ahead, part, Target::Step(step), after),
                };
                frame = Some(between(own, to, slow_then_fast(gone_part)));
            }
        }
        let mut frame = frame.unwrap_or_else(|| still(own));
        if let Some(board) = self.board.filter(too_low) {
            frame.hand = 0.;
            frame.line.clear();
            let [left, right] = frame.bracket;
            if right - left <= OCTAVE * board.white {
                frame.alone = 0.;
            }
        }
        let plays = match target {
            // Before it plays, those of the keys lit there: none where the hand comes in later.
            Target::Rest(_) if asks.placed => {
                let mut plays = [false; 5];
                let first = next.map(|(step, _)| &side.steps[step]);
                let first = first.filter(|step| (step.due_ms - asks.at_ms).abs() <= LEAST_MS);
                let laid = plan.keys(part, target)?;
                for (finger, key) in first.into_iter().flat_map(|step| step.struck()) {
                    let finger = usize::from(finger).wrapping_sub(1);
                    if laid.get(finger) == Some(&Some(key)) {
                        plays[finger] = true;
                    }
                }
                plays
            }
            _ => {
                let ms = asks.position_ms;
                let within = stretch_of(asks.stretches, ms).map(|at| asks.stretches[at]);
                let reached = motion.reached.filter(|it| it.holds(ms, within));
                let reached = reached.unwrap_or_else(|| side.reached(ms, within, asks.stretches));
                motion.reached = Some(reached);
                reached.until_ms.map(|until_ms| ms < until_ms)
            }
        };
        // The keys struck and held are where they are, whatever the place says.
        let mut keys = plan.keys(part, target)?;
        if let Target::Step(step) = target {
            let presses = side.steps[step].moment.iter().flat_map(|it| &it.presses);
            for press in presses {
                if let Some(key) = keys.get_mut(usize::from(press.finger).wrapping_sub(1)) {
                    *key = Some(press.key);
                }
            }
        }
        let ahead = (!asks.goes_on && !asks.placed)
            .then(|| self.ahead(part, plan, &frame, asks, timeline))
            .flatten();
        Some(Drawn {
            hand: part.hand,
            frame: Arc::new(frame),
            keys,
            plays,
            placed: asks.placed,
            ahead,
        })
    }

    /// Where the hand goes next, while the music waits; none while its pose there is to be worked out.
    fn ahead(
        &self,
        part: Part,
        plan: &Plan,
        frame: &Frame,
        asks: &Asks,
        timeline: &Timeline,
    ) -> Option<Ahead> {
        let within = said_ahead(timeline, asks.at_ms);
        let side = plan.side(part);
        let (by, _) = side.to_come(part.hand, asks.at_ms, within, asks.stretches)?;
        let mut step = side.at(asks.at_ms, asks.stretches)?;
        loop {
            let (next, _) = side.after(step, asks.stretches)?;
            if side.moved(part.hand, step, next) == Some(by) {
                step = next;
                break;
            }
            step = next;
        }
        let pose = self.pose((part, Target::Step(step)))?;
        let there = still(Shown { pose, hand: true });
        let of = |frame: &Frame| {
            let numbers = frame.numbers.iter();
            let mut own = numbers.filter(|number| number.finger == by.finger);
            own.next().map(|number| number.at)
        };
        Some(Ahead {
            finger: by.finger,
            from: of(frame)?,
            at: of(&there)?,
        })
    }
}

/// The hands as they are drawn once their poses are there, for the tests of what paints them.
#[cfg(test)]
pub mod testing {
    use std::cell::Cell;

    use super::*;

    thread_local! {
        pub(super) static WORKED: Cell<usize> = const { Cell::new(0) };
    }

    /// How many poses were worked out since it was last asked.
    pub fn poses_worked() -> usize {
        WORKED.take()
    }

    /// Works out all that `asks` wants.
    pub fn prepare(hands: &mut Hands, asks: &Asks) {
        while let Some((store, plan, board, missing)) = hands.missing(asks) {
            assert!(missing.len() <= BATCH, "a batch is short");
            hands.laid(work(store, &plan, &board, &missing), &plan, board);
        }
    }

    /// `timeline`'s hands on `board`, at `at_ms`, the music waiting there, or nothing played yet.
    pub fn at(
        timeline: &Timeline,
        board: Board,
        playing: Playing,
        at_ms: f64,
        placed: bool,
    ) -> (Arc<Plan>, Vec<Drawn>) {
        let plan = Arc::new(Plan::of(timeline));
        let mut hands = Hands::default();
        hands.set_plan(Some(plan.clone()));
        hands.set_board(board);
        let asks = Asks {
            playing,
            at_ms,
            position_ms: at_ms,
            placed,
            goes_on: false,
            stretches: &[],
            still: false,
            now: Instant::now(),
        };
        prepare(&mut hands, &asks);
        (plan, hands.frame(&asks, timeline))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::path::Path;

    use super::testing::prepare;
    use super::*;
    use crate::engraver::Engraver;
    use crate::keyboard::Keyboard;
    use crate::piece_file::{Kind, read_untrusted};
    use crate::practice::{Choice, Chords};

    const BEAT: f64 = 500.;

    /// Most of the way between the [`two_places`], seven white keys apart, whose hands differ in shape.
    const FAR: f32 = 4. * 36.;

    fn board() -> Board {
        Board {
            keyboard: Keyboard::fit(36, 96),
            left: 0.,
            white: 36.,
            tall: 124.,
            black_tall: 77.,
        }
    }

    /// One chord a beat, each held to the next, in bars of four.
    fn line(hand: Hand, chords: &[&[u8]]) -> Timeline {
        let notes = chords.iter().enumerate().flat_map(|(beat, chord)| {
            chord.iter().map(move |&key| Note {
                key,
                velocity: 80,
                on_ms: beat as f64 * BEAT,
                off_ms: (beat + 1) as f64 * BEAT,
                hand,
                part: 0,
                measure: beat as u32 / 4,
                element: None,
            })
        });
        let bars = (0..chords.len().div_ceil(4)).map(|bar| bar as f64 * 4. * BEAT);
        Timeline::new(notes.collect(), bars.collect(), chords.len() as f64 * BEAT)
    }

    fn tune(keys: &[u8]) -> Timeline {
        let chords: Vec<&[u8]> = keys.chunks(1).collect();
        line(Hand::Right, &chords)
    }

    /// Five neighbours, then five an octave higher, which their first chord says.
    fn two_places() -> Timeline {
        let first = [60, 62, 64, 65, 67, 65, 64, 62].map(|key| vec![key]);
        let then = [74, 76, 77, 79, 77, 76, 74].map(|key| vec![key]);
        let chord = [vec![72, 76, 79]];
        let chords = first.into_iter().chain(chord).chain(then);
        let chords: Vec<Vec<u8>> = chords.collect();
        let chords: Vec<&[u8]> = chords.iter().map(Vec::as_slice).collect();
        line(Hand::Right, &chords)
    }

    fn asks(at_ms: f64, stretches: &Stretches) -> Asks<'_> {
        Asks {
            playing: Playing::Right,
            at_ms,
            position_ms: at_ms,
            placed: false,
            goes_on: true,
            stretches,
            still: false,
            now: Instant::now(),
        }
    }

    fn hands_of(timeline: &Timeline) -> Hands {
        let mut hands = Hands::default();
        hands.set_plan(Some(Arc::new(Plan::of(timeline))));
        hands.set_board(board());
        hands
    }

    fn shown(hands: &mut Hands, timeline: &Timeline, asks: &Asks) -> Drawn {
        prepare(hands, asks);
        hands.frame(asks, timeline).pop().expect("a hand")
    }

    /// Where the hand is: the middle of its outline.
    fn middle(drawn: &Drawn) -> f32 {
        let line = &drawn.frame.line;
        assert!(!line.is_empty(), "a hand is drawn");
        line.iter().map(|point| point[0]).sum::<f32>() / line.len() as f32
    }

    #[test]
    fn before_playing_the_hand_lies_where_it_starts() {
        let piece = two_places();
        let mut hands = hands_of(&piece);
        let placed = Asks {
            placed: true,
            goes_on: false,
            ..asks(0., &[])
        };
        let drawn = shown(&mut hands, &piece, &placed);
        assert_eq!(drawn.keys, [60, 62, 64, 65, 67].map(Some));
        assert_eq!(drawn.plays, [true, false, false, false, false]);
        assert_eq!(drawn.frame.numbers.len(), 5);
        assert_eq!(drawn.frame.hand, 1.);
        let laid = hands.plan().unwrap().placed(Hand::Right, 0., &[]).unwrap();
        assert_eq!((laid.low, laid.high), ((1, 60), (5, 67)));
        assert!(laid.neighbours);
    }

    #[test]
    fn the_finger_of_the_note_plays_until_the_note_ends_or_while_it_is_waited_for() {
        let piece = short_notes();
        let mut hands = hands_of(&piece);
        let plays = |hands: &mut Hands, asks: &Asks| shown(hands, &piece, asks).plays;
        let index = [false, true, false, false, false];
        assert_eq!(plays(&mut hands, &asks(550., &[])), index);
        assert_eq!(plays(&mut hands, &asks(750., &[])), [false; 5]);
        let waits = Asks {
            goes_on: false,
            ..asks(500., &[])
        };
        assert_eq!(plays(&mut hands, &waits), index);
    }

    /// The piece at `position_ms`, the music waiting for each note: the next to strike is at `at_ms`.
    fn waiting(position_ms: f64, at_ms: f64) -> Asks<'static> {
        Asks {
            position_ms,
            goes_on: false,
            ..asks(at_ms, &[])
        }
    }

    /// The keys under the fingers that are lit, from the thumb.
    fn lit(drawn: &Drawn) -> Vec<u8> {
        let fingers = drawn.keys.into_iter().zip(drawn.plays);
        let lit = fingers.filter_map(|(key, plays)| key.filter(|_| plays));
        lit.collect()
    }

    #[test]
    fn a_note_struck_early_does_not_light_the_finger_of_the_next() {
        let piece = two_places();
        let mut hands = hands_of(&piece);
        let mut lit = |at, next| lit(&shown(&mut hands, &piece, &waiting(at, next)));
        // The fourth finger's note, due at 1 500, was struck at 1 450: the little finger's is the next.
        assert_eq!(lit(1_450., 2_000.), [64], "neither of them is due");
        assert_eq!(lit(1_500., 2_000.), [65], "the one struck early is due");
        assert_eq!(lit(1_990., 2_000.), [65], "the next is near, not due");
        assert_eq!(lit(2_000., 2_000.), [67], "the next is due");
    }

    /// [`two_places`], each note let go 200 ms after it is struck.
    fn short_notes() -> Timeline {
        let piece = two_places();
        let short = piece.notes().iter().map(|note| Note {
            off_ms: note.on_ms + 200.,
            ..*note
        });
        Timeline::new(short.collect(), vec![0.], piece.duration_ms())
    }

    #[test]
    fn a_finger_is_lit_from_its_note_due_as_long_as_the_music_waits() {
        let piece = short_notes();
        let mut hands = hands_of(&piece);
        let start = Instant::now();
        let mut lit = |at, seconds| {
            let asks = Asks {
                now: start + Duration::from_secs(seconds),
                ..waiting(at, 2_000.)
            };
            lit(&shown(&mut hands, &piece, &asks))
        };
        assert!(lit(1_990., 0).is_empty(), "waited for, but not due yet");
        assert_eq!(lit(2_000., 1), [67], "due");
        assert_eq!(lit(2_000., 60), [67], "still waited for");
    }

    #[test]
    fn the_finger_before_goes_out_as_its_note_ends_or_as_the_next_is_due() {
        let (short, held) = (short_notes(), two_places());
        let lit = |piece: &Timeline, at| {
            let asks = waiting(at, 2_000.);
            lit(&shown(&mut hands_of(piece), piece, &asks))
        };
        assert_eq!(lit(&short, 1_690.), [65], "it sounds, though struck");
        assert!(lit(&short, 1_710.).is_empty(), "it is over");
        assert_eq!(lit(&held, 1_990.), [65], "held up to the next");
        assert_eq!(lit(&held, 2_000.), [67], "the next is due");
    }

    #[test]
    fn a_key_played_again_has_its_finger_go_out_in_between() {
        let piece = tune(&[60, 60, 62, 60]);
        let mut hands = hands_of(&piece);
        let bar = [(0., 2_000.)];
        let mut lit = |ms| lit(&shown(&mut hands, &piece, &asks(ms, &bar)));
        assert_eq!(lit(370.), [60]);
        for ms in [390., 490.] {
            assert!(lit(ms).is_empty(), "at {ms}, before it is played again");
        }
        assert_eq!(lit(500.), [60]);
        assert_eq!(lit(990.), [60], "another key is next, for another finger");
        assert!(lit(1_900.).is_empty(), "the bar goes round to the same key");
        assert_eq!(lit(0.), [60]);
        // A finger of a chord that stays is not concerned.
        let piece = line(Hand::Right, &[&[60, 64], &[60, 67]]);
        let chord = shown(&mut hands_of(&piece), &piece, &asks(450., &[]));
        assert_eq!(self::lit(&chord), [64]);
    }

    #[test]
    fn the_hand_goes_ahead_and_the_fingers_of_its_chord_are_lit_together_when_due() {
        let piece = two_places();
        let mut hands = hands_of(&piece);
        let start = Instant::now();
        let mut at = |position, next, ms| {
            let asks = Asks {
                now: start + Duration::from_millis(ms),
                ..waiting(position, next)
            };
            shown(&mut hands, &piece, &asks)
        };
        let before = at(3_500., 3_500., 0);
        let thumb = [true, false, false, false, false];
        assert_eq!((lit(&before), before.plays), (vec![62], thumb));
        at(3_510., 4_000., 100);
        // The thumb plays in the chord too: it is lit until 120 ms before it, then goes out.
        let ahead = at(3_870., 4_000., 900);
        assert!(middle(&ahead) > middle(&before) + FAR, "it has gone ahead");
        assert_eq!(ahead.plays, thumb, "the note before sounds, not the chord");
        let out = at(3_890., 4_000., 920);
        assert_eq!(out.plays, [false; 5], "about to play again");
        assert_eq!(lit(&at(4_000., 4_000., 1_100)), [72, 76, 79]);
    }

    #[test]
    fn each_hand_lights_its_own_fingers() {
        let piece = both(2. * BEAT);
        let mut hands = hands_of(&piece);
        let mut lit = |position| {
            let asks = Asks {
                playing: Playing::Both,
                ..waiting(position, 3. * BEAT)
            };
            prepare(&mut hands, &asks);
            let drawn = hands.frame(&asks, &piece);
            drawn.iter().flat_map(lit).collect::<Vec<_>>()
        };
        // Their notes due at 1 000 were struck early.
        assert_eq!(lit(950.), [62], "neither is due");
        assert_eq!(lit(1_000.), [48, 64], "both are");
        assert_eq!(lit(1_500.), [65], "the right one alone");
    }

    #[test]
    fn a_move_is_said_three_beats_ahead_and_no_sooner() {
        let piece = two_places();
        let plan = Plan::of(&piece);
        let to_come = |beat: f64| {
            let at = beat * BEAT;
            plan.to_come(Hand::Right, at, said_ahead(&piece, at), &[])
        };
        assert_eq!(to_come(4.), None);
        let (by, last) = to_come(5.).expect("three beats ahead");
        assert!(by.higher && by.pass.is_none());
        assert_eq!((by.key, last), (72, 62));
        assert!(to_come(7.).is_some());
        assert_eq!(plan.came(Hand::Right, 7. * BEAT, &[]), None);
        assert_eq!(plan.came(Hand::Right, 8. * BEAT, &[]), Some(by));
        let held = plan.came(Hand::Right, 8.5 * BEAT, &[]);
        assert_eq!(held, None, "the other hand is asked: this one has come");
    }

    /// The left hand strikes one note, `late` ms after the right one's third, or on the first beat; the
    /// right one plays on, a note a beat.
    fn both(left_ms: f64) -> Timeline {
        let right = tune(&[60, 62, 64, 65]);
        let left = Note {
            key: 48,
            on_ms: left_ms,
            off_ms: left_ms + BEAT,
            hand: Hand::Left,
            ..right.notes()[0]
        };
        let notes = right.notes().iter().copied().chain([left]);
        Timeline::new(notes.collect(), vec![0.], right.duration_ms())
    }

    fn left_waiting(piece: &Timeline, at_ms: f64) -> Drawn {
        let mut hands = hands_of(piece);
        let waits = Asks {
            playing: Playing::Both,
            goes_on: false,
            ..asks(at_ms, &[])
        };
        prepare(&mut hands, &waits);
        let mut drawn = hands.frame(&waits, piece).into_iter();
        drawn
            .find(|drawn| drawn.hand == Hand::Left)
            .expect("the left hand")
    }

    #[test]
    fn while_the_other_hand_is_waited_for_a_finger_that_is_done_does_not_play() {
        let piece = both(0.);
        let plays = |at_ms| left_waiting(&piece, at_ms).plays.contains(&true);
        assert!(plays(0.), "it is asked");
        assert!(!plays(2. * BEAT), "its note is over");
    }

    #[test]
    fn a_hand_that_strikes_a_little_after_the_other_is_waited_for_with_it() {
        let piece = both(2. * BEAT + 10.);
        assert!(left_waiting(&piece, 2. * BEAT).plays.contains(&true));
    }

    /// How late the other notes of a chord start after its first, and whether it is one still.
    const LATE: [(f64, bool); 5] = [
        (0., true),
        (14., true),
        (16., true),
        (29., true),
        (31., false),
    ];

    /// These notes, each held for `long` ms.
    fn notes(long: f64, starts: &[(Hand, u8, f64)]) -> Timeline {
        let any = tune(&[60]).notes()[0];
        let notes = starts.iter().map(|&(hand, key, on_ms)| Note {
            key,
            on_ms,
            off_ms: on_ms + long,
            hand,
            ..any
        });
        Timeline::new(notes.collect(), vec![0.], 4. * BEAT)
    }

    /// A note of each hand of `playing`, then their chord a beat later: its lowest note first, the others
    /// `late` ms after it.
    fn spread(playing: Playing, late: f64) -> Timeline {
        let mut starts = Vec::new();
        for hand in hands(playing) {
            let (before, chord) = match hand {
                Hand::Left => (50, [48, 52, 55]),
                Hand::Right => (62, [60, 64, 67]),
            };
            starts.push((hand, before, 0.));
            for key in chord {
                let first = starts.iter().all(|&(_, _, on_ms)| on_ms < BEAT);
                let on_ms = if first { BEAT } else { BEAT + late };
                starts.push((hand, key, on_ms));
            }
        }
        notes(BEAT, &starts)
    }

    /// The keys under the fingers lit of every hand, from the lowest.
    fn all_lit(hands: &mut Hands, piece: &Timeline, asks: &Asks) -> Vec<u8> {
        prepare(hands, asks);
        let drawn = hands.frame(asks, piece);
        let mut keys: Vec<u8> = drawn.iter().flat_map(lit).collect();
        keys.sort_unstable();
        keys
    }

    /// Held against the chords of the wait itself, where each starts.
    fn the_chord_of_the_wait_is_lit(goes_on: bool) {
        for playing in [Playing::Right, Playing::Left, Playing::Both] {
            for (late, together) in LATE {
                let piece = spread(playing, late);
                let chords = Chords::of(&piece);
                let wait = Choice {
                    playing,
                    wait: true,
                };
                let chords = (0..).map_while(|index| chords.get(wait.wait_for(), index));
                let chords: Vec<_> = chords.collect();
                let count = if together { 2 } else { 3 };
                assert_eq!(chords.len(), count, "{playing:?}, {late} ms: the wait's");
                let mut hands = hands_of(&piece);
                for chord in chords {
                    let asks = Asks {
                        playing,
                        goes_on,
                        ..asks(chord.on_ms, &[])
                    };
                    let lit = all_lit(&mut hands, &piece, &asks);
                    let at = chord.on_ms;
                    assert_eq!(lit, chord.keys, "{playing:?}, {late} ms: lit at {at}");
                }
            }
        }
    }

    #[test]
    fn while_the_music_waits_every_finger_of_its_chord_is_lit() {
        the_chord_of_the_wait_is_lit(false);
    }

    #[test]
    fn without_the_wait_the_fingers_of_the_same_chord_are_lit_together() {
        the_chord_of_the_wait_is_lit(true);
    }

    #[test]
    fn before_playing_every_finger_of_the_first_chord_is_lit() {
        for (late, together) in LATE {
            let on = |at: usize| if at == 0 { 0. } else { late };
            let chord = [60, 64, 67].into_iter().enumerate();
            let starts: Vec<_> = chord.map(|(at, key)| (Hand::Right, key, on(at))).collect();
            let piece = notes(BEAT, &starts);
            let placed = Asks {
                placed: true,
                goes_on: false,
                ..asks(0., &[])
            };
            let wanted: &[u8] = if together { &[60, 64, 67] } else { &[60] };
            let lit = all_lit(&mut hands_of(&piece), &piece, &placed);
            assert_eq!(lit, wanted, "{late} ms");
        }
    }

    #[test]
    fn the_fingers_lit_of_a_chord_are_those_suggested() {
        let piece = spread(Playing::Both, 29.);
        let fingering = Fingering::of(&piece);
        let mut hands = hands_of(&piece);
        assert_eq!(hands.plan().unwrap().fingering(), &fingering);
        let waits = Asks {
            playing: Playing::Both,
            ..waiting(BEAT, BEAT)
        };
        prepare(&mut hands, &waits);
        let drawn = hands.frame(&waits, &piece);
        for (index, note) in piece.notes().iter().enumerate() {
            if note.on_ms < BEAT {
                continue;
            }
            let finger = fingering.finger(index).expect("a finger").number();
            let at = usize::from(finger) - 1;
            let hand = drawn.iter().find(|drawn| drawn.hand == note.hand);
            let lit = hand.map(|hand| (hand.plays[at], hand.keys[at]));
            let (key, wanted) = (note.key, Some((true, Some(note.key))));
            assert_eq!(lit, wanted, "finger {finger} on {key}");
        }
    }

    #[test]
    fn the_chord_of_a_hand_is_that_of_what_is_played() {
        let (left, right) = (Hand::Left, Hand::Right);
        let starts = [
            (left, 48, BEAT),
            (right, 60, BEAT + 16.),
            (right, 64, BEAT + 29.),
            (right, 67, BEAT + 35.),
        ];
        let piece = notes(BEAT, &starts);
        let mut hands = hands_of(&piece);
        let mut lit = |playing: Playing, late: f64| {
            let asks = Asks {
                playing,
                ..waiting(BEAT + late, BEAT + late)
            };
            all_lit(&mut hands, &piece, &asks)
        };
        assert_eq!(lit(Playing::Right, 16.), [60, 64, 67], "the hand alone");
        assert_eq!(lit(Playing::Both, 0.), [48, 60, 64], "both, from the left");
        assert_eq!(
            lit(Playing::Both, 35.),
            [48, 67],
            "the last, the left sounds"
        );
        assert_eq!(lit(Playing::Right, 16.), [60, 64, 67], "alone again");
        // However near, the last is not passed over.
        let plan = Plan::of(&piece);
        let next = plan.side(Part::new(right, true)).after(0, &[]);
        assert_eq!(next.map(|(step, _)| step), Some(1));
    }

    #[test]
    fn notes_in_a_row_that_are_no_chord_are_lit_one_after_the_other() {
        let run: &[u8] = &[60, 62, 64, 65, 67];
        let trill: &[u8] = &[64, 65, 64, 65, 64];
        // Longer than those of an engraved score, which the wait takes with their note.
        let grace: &[u8] = &[62, 60];
        for (what, keys) in [("run", run), ("trill", trill), ("grace note", grace)] {
            for apart in [31., 45., 60.] {
                let starts = (0..).zip(keys).map(|(at, &key)| {
                    let on_ms = BEAT + f64::from(at) * apart;
                    (Hand::Right, key, on_ms)
                });
                let starts: Vec<_> = starts.collect();
                let piece = notes(apart, &starts);
                let mut hands = hands_of(&piece);
                for &(_, key, on_ms) in &starts {
                    for goes_on in [false, true] {
                        let asks = Asks {
                            goes_on,
                            ..asks(on_ms, &[])
                        };
                        let lit = all_lit(&mut hands, &piece, &asks);
                        assert_eq!(lit, [key], "a {what}, {apart} ms apart, at {on_ms}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_move_is_said_for_a_hand_that_strikes_late_in_the_chord() {
        let beat = 8. * BEAT;
        let right = two_places();
        let late = right.notes().iter().map(|note| Note {
            on_ms: note.on_ms + if note.on_ms == beat { 29. } else { 0. },
            ..*note
        });
        let left = Note {
            key: 48,
            on_ms: beat,
            hand: Hand::Left,
            ..right.notes()[8]
        };
        let piece = Timeline::new(late.chain([left]).collect(), vec![0.], right.duration_ms());
        let came = Plan::of(&piece).came(Hand::Right, beat, &[]);
        assert_eq!(came.map(|by| (by.higher, by.key)), Some((true, 72)));
    }

    #[test]
    fn a_finger_with_two_keys_in_a_chord_plays_them_in_turn() {
        let right = |starts: &[(u8, f64)]| {
            let starts = starts.iter().map(|&(key, on_ms)| (Hand::Right, key, on_ms));
            notes(BEAT, &starts.collect::<Vec<_>>())
        };
        let turns = |starts: &[(u8, f64)], fingers: &[Option<u8>]| {
            let piece = right(starts);
            in_turn(piece.notes(), |index| fingers[index], 0..starts.len())
        };
        // The last two are near enough to be struck at once.
        let chord = [(60, 0.), (62, 16.), (64, 29.)];
        let one = [Some(1), Some(2), Some(3)];
        assert_eq!(turns(&chord, &one), [[0, 1, 2]], "a finger each");
        let second = [Some(2), Some(2), Some(3)];
        assert_eq!(turns(&chord, &second), [vec![0], vec![1, 2]]);
        let third = [Some(1), Some(2), Some(1)];
        assert_eq!(turns(&chord, &third), [vec![0], vec![1, 2]]);
        let none = [Some(1), None, Some(3)];
        let apart = "what has no finger takes no light away";
        assert_eq!(turns(&chord, &none), [vec![0], vec![1, 2]], "{apart}");
        // The thumb on two keys, struck together.
        let thumb = [(60, 0.), (62, 10.)];
        assert_eq!(turns(&thumb, &[Some(1); 2]), [[0, 1]]);
        let again = [(60, 0.), (60, 29.)];
        assert_eq!(turns(&again, &[Some(1); 2]), [[0, 1]], "the same key");
        assert_eq!(turns(&again, &[Some(1), Some(2)]), [[0], [1]]);
    }

    #[test]
    fn a_note_before_a_chord_no_hand_can_play_keeps_its_light() {
        let mut starts = vec![(Hand::Right, 72, BEAT)];
        for key in [60, 62, 64, 65, 67, 69] {
            starts.push((Hand::Right, key, BEAT + 29.));
        }
        let piece = notes(BEAT, &starts);
        let mut hands = hands_of(&piece);
        let lit = all_lit(&mut hands, &piece, &waiting(BEAT, BEAT));
        assert_eq!(lit, [72]);
    }

    /// From when and until when each note's finger is lit, and the finger; none where no hand is.
    type Lights = Vec<Option<(f64, f64, u8)>>;

    fn lights(side: &Side, notes: &[Note], fingering: &Fingering, hand: Hand) -> Lights {
        let light = |(index, note): (usize, &Note)| {
            let steps = &side.steps;
            let after = steps.partition_point(|step| step.on_ms <= note.on_ms);
            let step = &steps[after.checked_sub(1).filter(|_| note.hand == hand)?];
            let finger = fingering.finger(index)?.number();
            step.struck().find(|&it| it == (finger, note.key))?;
            let until_ms = side.reached(step.due_ms, None, &[]).until_ms;
            Some((step.due_ms, until_ms[usize::from(finger) - 1], finger))
        };
        notes.iter().enumerate().map(light).collect()
    }

    /// The moments of a hand where a finger has two keys.
    fn two_keys(side: &Side) -> usize {
        let two = |step: &&Step| {
            let struck: Vec<(u8, u8)> = step.struck().collect();
            let mut pairs = struck
                .iter()
                .flat_map(|a| struck.iter().map(move |b| (a, b)));
            pairs.any(|(a, b)| a.0 == b.0 && a.1 != b.1)
        };
        side.steps.iter().filter(two).count()
    }

    /// How `hand` was lit before its chords were those of the wait, whatever is played: its own notes
    /// 15 ms apart together, from the other hand's when it strikes no more than that before.
    fn as_before(timeline: &Timeline, fingering: &Fingering, hand: Hand) -> (Lights, usize) {
        let notes = timeline.notes();
        let chords = |hand: Hand| {
            let mut chords: Vec<Vec<usize>> = Vec::new();
            for (index, note) in notes.iter().enumerate().filter(|(_, it)| it.hand == hand) {
                match chords.last_mut() {
                    Some(chord) if note.on_ms - notes[chord[0]].on_ms <= 15. => chord.push(index),
                    _ => chords.push(vec![index]),
                }
            }
            chords
        };
        let other = match hand {
            Hand::Right => chords(Hand::Left),
            Hand::Left => chords(Hand::Right),
        };
        let other: Vec<f64> = other.iter().map(|chord| notes[chord[0]].on_ms).collect();
        let side = Side::of(timeline, fingering, hand, &chords(hand));
        let mut lights = lights(&side, notes, fingering, hand);
        for (from_ms, ..) in lights.iter_mut().flatten() {
            let near = other.partition_point(|on_ms| *on_ms < *from_ms - 15.);
            let near = other.get(near).copied().unwrap_or(f64::INFINITY);
            *from_ms = from_ms.min(near);
        }
        (lights, two_keys(&side))
    }

    #[test]
    fn a_light_of_the_published_pieces_changes_only_with_a_chord_spread_in_time() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let scores = Path::new(env!("CARGO_MANIFEST_DIR")).join("pieces/scores");
        let mut names: Vec<String> = std::fs::read_dir(&scores)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort_unstable();
        assert!(names.len() >= 60, "{}", names.len());
        // Said even when all is well: what the test captures is not shown.
        let mut out = std::io::stderr();
        let (mut pieces, mut wrong) = (0, Vec::new());
        for name in names {
            let bytes = std::fs::read(scores.join(&name)).unwrap();
            let (_, score) = read_untrusted(&name, &bytes).unwrap();
            let score = String::from_utf8(score).unwrap();
            let engraved = engraver.engrave_score(Kind::MusicXml, score).unwrap();
            let timeline =
                Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)
                    .unwrap()
                    .with_fingers(&engraved.fingers);
            let notes = timeline.notes();
            let plan = Plan::of(&timeline);
            // Notes lit otherwise, those before them out sooner, those of a hand alone lit on their own.
            let (mut otherwise, mut sooner, mut alone) = (0, 0, 0);
            // The bars of the notes held together that the wait takes in several chords.
            let mut cut = Vec::new();
            for part in Part::ALL {
                let hand = part.hand;
                let chords = chords_of(&timeline, |of| part.both || of == hand);
                let side = plan.side(part);
                let (was, two_before) = as_before(&timeline, &plan.fingering, hand);
                let now = lights(side, notes, &plan.fingering, hand);
                let two = two_keys(side);
                if two > two_before {
                    wrong.push(format!("{name}, {part:?}: two keys a finger {two} times"));
                }
                let starts = |chord: &[usize]| {
                    let last = chord[chord.len() - 1];
                    (notes[chord[0]].on_ms, notes[last].on_ms)
                };
                let spread = |chord: &[usize]| {
                    let (first, last) = starts(chord);
                    last - first > SLACK_MS
                };
                let has_own = |chord: &&Vec<usize>| chord.iter().any(|&at| notes[at].hand == hand);
                let own: Vec<&Vec<usize>> = chords.iter().filter(has_own).collect();
                for (at, chord) in own.iter().enumerate() {
                    let next = own.get(at + 1);
                    let before_spread = next.is_some_and(|next| spread(next));
                    for &index in chord.iter().filter(|&&index| notes[index].hand == hand) {
                        let near = |a: f64, b: f64| (a - b).abs() <= SLACK_MS;
                        let (key, on_ms) = (notes[index].key, notes[index].on_ms);
                        let fine = match (was[index], now[index]) {
                            (None, None) => true,
                            (Some(was), Some(now)) if was.2 == now.2 && near(was.1, now.1) => {
                                // A hand alone was lit with a note of the other just before its own,
                                // which nothing asks.
                                let by = now.0 - was.0;
                                let own = !part.both && near(now.0, on_ms) && by > SLACK_MS;
                                let own = own && by <= 15. + SLACK_MS;
                                alone += usize::from(own);
                                let same = near(was.0, now.0) || own;
                                otherwise += usize::from(!same);
                                same || spread(chord)
                            }
                            // It goes out sooner only where its finger, or its key, plays in the next
                            // chord.
                            (Some(was), Some(now)) if was.2 == now.2 && near(was.0, now.0) => {
                                sooner += 1;
                                spread(chord) || before_spread
                            }
                            (_, now) => {
                                otherwise += 1;
                                now.is_some() && spread(chord)
                            }
                        };
                        if !fine {
                            wrong.push(format!("{name}, {part:?}: {key} at {on_ms}"));
                        }
                    }
                    if let Some(next) = next.filter(|_| !part.both) {
                        let ((_, last), (first, _)) = (starts(chord), starts(next));
                        let rolled = notes[chord[0]].off_ms > first + OVERLAP_MS;
                        if spread(chord) && first - last <= 30. && rolled {
                            cut.push(notes[chord[0]].measure + 1);
                        }
                    }
                }
            }
            if otherwise + sooner > 0 {
                pieces += 1;
                writeln!(
                    out,
                    "{name}: lit otherwise {otherwise}, before them {sooner}"
                )
                .unwrap();
            }
            if alone > 0 {
                writeln!(out, "{name}: a hand alone, lit on its own {alone}").unwrap();
            }
            if !cut.is_empty() {
                cut.sort_unstable();
                cut.dedup();
                writeln!(out, "{name}: rolled chords cut, bars as played {cut:?}").unwrap();
            }
        }
        writeln!(out, "pieces whose lit fingers change: {pieces}").unwrap();
        assert!(wrong.is_empty(), "{}: {wrong:#?}", wrong.len());
    }

    #[test]
    fn a_thumb_passes_under_no_farther_than_a_fourth() {
        let step = |place, finger, key| Step {
            on_ms: place as f64 * BEAT,
            due_ms: place as f64 * BEAT,
            place,
            moment: Some(Moment {
                hand: Hand::Right,
                place: [None; 5],
                next: None,
                presses: vec![Press {
                    finger,
                    key,
                    struck: true,
                }],
            }),
            off_ms: [0.; 5],
        };
        let pass = |to: u8| {
            let side = Side {
                steps: vec![step(0, 3, 64), step(1, 1, to)],
                places: vec![
                    [60, 62, 64, 65, 67].map(Some),
                    [0, 2, 4, 5, 7].map(|by| Some(to + by)),
                ],
                stays: Vec::new(),
            };
            side.moved(Hand::Right, 0, 1).expect("a move").pass
        };
        assert_eq!([pass(65), pass(69)], [Some(Pass::Under(3)); 2]);
        assert_eq!(pass(72), None, "the whole hand goes");
    }

    #[test]
    fn the_hand_slides_and_is_there_as_its_note_is_due() {
        let piece = two_places();
        let mut hands = hands_of(&piece);
        let due = 8. * BEAT;
        let mut at = |ms: f64| middle(&shown(&mut hands, &piece, &asks(ms, &[])));
        let (before, moving) = (at(due - 400.), at(due - 150.));
        let (nearly, there) = (at(due - 1.5), at(due));
        assert!(moving > before + 20., "{before} then {moving}");
        assert!((there - nearly).abs() < 1., "{nearly} then {there}");
        assert!(there > before + FAR, "{before} then {there}");
    }

    #[test]
    fn with_reduced_motion_the_hand_is_at_its_place_or_the_next_never_between() {
        let piece = two_places();
        let mut hands = hands_of(&piece);
        let due = 8. * BEAT;
        let mut at = |ms: f64| {
            let still = Asks {
                still: true,
                ..asks(ms, &[])
            };
            middle(&shown(&mut hands, &piece, &still))
        };
        let (before, just_before, there) = (at(due - 400.), at(due - 2.), at(due));
        assert_eq!(before, just_before);
        assert!(there > before + FAR, "{before} then {there}");
        // Nor where the music waits, which gives the hand a time of its own to go.
        let mut hands = hands_of(&piece);
        let now = Instant::now();
        let mut at = |beat: f64| {
            let still = Asks {
                still: true,
                goes_on: false,
                now,
                ..asks(beat * BEAT, &[])
            };
            middle(&shown(&mut hands, &piece, &still))
        };
        let (before, sent) = (at(7.), at(8.));
        assert!(sent > before + FAR, "{before} then {sent}");
        assert!(!hands.moving(now));
    }

    #[test]
    fn where_the_music_waits_the_hand_goes_to_the_next_key_in_its_own_time() {
        let piece = two_places();
        let mut hands = hands_of(&piece);
        let start = Instant::now();
        let mut at = |beat: f64, ms: u64| {
            let waits = Asks {
                goes_on: false,
                now: start + Duration::from_millis(ms),
                ..asks(beat * BEAT, &[])
            };
            middle(&shown(&mut hands, &piece, &waits))
        };
        let before = at(7., 0);
        let sent = at(8., 1_000);
        let half = at(8., 1_200);
        let there = at(8., 1_500);
        assert!((sent - before).abs() < 1.);
        assert!(half > before + 20. && half < there);
        assert!(there > before + FAR, "{before} then {there}");
    }

    #[test]
    fn while_the_music_waits_the_next_place_is_shown_ahead() {
        let piece = two_places();
        let mut hands = hands_of(&piece);
        let mut ahead = |beat: f64| {
            let waits = Asks {
                goes_on: false,
                ..asks(beat * BEAT, &[])
            };
            shown(&mut hands, &piece, &waits).ahead
        };
        assert_eq!(ahead(4.), None);
        let next = ahead(6.).expect("the place it goes to");
        assert!(next.at[0] > next.from[0] + 200.);
    }

    #[test]
    fn a_scale_has_the_thumb_pass_under_and_a_finger_over_it() {
        let up = tune(&[60, 62, 64, 65, 67, 69, 71, 72]);
        let plan = Plan::of(&up);
        let (by, last) = plan.to_come(Hand::Right, 0., 1_500., &[]).unwrap();
        assert_eq!((by.pass, by.key, last), (Some(Pass::Under(3)), 65, 64));
        let down = tune(&[72, 71, 69, 67, 65, 64, 62, 60]);
        let plan = Plan::of(&down);
        let (by, _) = plan.to_come(Hand::Right, 0., 4_000., &[]).unwrap();
        assert_eq!((by.pass, by.key), (Some(Pass::Over(3)), 64));
    }

    #[test]
    fn bars_repeated_from_the_middle_show_the_place_they_start_at_again() {
        let piece = two_places();
        // The third and the fourth bar: the second place alone.
        let bars = [(4_000., 8_000.)];
        let plan = Plan::of(&piece);
        let right = Part::new(Hand::Right, false);
        let place = plan.target(right, 4_000., true, &bars).unwrap();
        assert_eq!(
            plan.keys(right, place),
            Some([72, 74, 76, 77, 79].map(Some))
        );
        // From a bar that ends elsewhere, the hand comes back in time for the first note.
        let bars = [(2_000., 6_000.)];
        let mut hands = hands_of(&piece);
        let mut at = |ms: f64| middle(&shown(&mut hands, &piece, &asks(ms, &bars)));
        let start = at(2_000.);
        // Sent there, then at the next key before it has arrived: it is on it, not sent once more.
        at(5_100.);
        let (last, nearly) = (at(5_500.), at(5_998.5));
        assert!(last > start + FAR, "{start} then {last}");
        assert!((nearly - start).abs() < 3., "{nearly}, {start}");
        assert_eq!(gone_round(6_000., &bars), 2_000.);
    }

    #[test]
    fn a_hand_whose_pose_is_not_ready_is_not_drawn_and_nothing_waits_for_it() {
        let piece = two_places();
        let mut hands = hands_of(&piece);
        let asks = asks(0., &[]);
        assert!(hands.frame(&asks, &piece).is_empty());
        let (store, plan, board, missing) = hands.missing(&asks).unwrap();
        assert_eq!(
            missing[0],
            (Part::new(Hand::Right, false), Target::Step(0)),
            "the nearest first"
        );
        assert!(hands.missing(&asks).is_none(), "one batch at a time");
        assert!(hands.frame(&asks, &piece).is_empty());
        hands.laid(work(store, &plan, &board, &missing), &plan, board);
        assert_eq!(hands.frame(&asks, &piece).len(), 1);
    }

    #[test]
    fn poses_of_another_keyboard_or_of_other_hands_are_not_used() {
        let piece = two_places();
        let asks = asks(0., &[]);
        let mut hands = hands_of(&piece);
        let (store, plan, before, missing) = hands.missing(&asks).unwrap();
        let narrower = Board {
            white: 24.,
            ..board()
        };
        assert!(hands.set_board(narrower) && !hands.set_board(narrower));
        hands.laid(work(store, &plan, &before, &missing), &plan, before);
        assert!(hands.frame(&asks, &piece).is_empty());
        prepare(&mut hands, &asks);
        assert_eq!(hands.frame(&asks, &piece).len(), 1);
        hands.set_plan(Some(Arc::new(Plan::of(&piece))));
        assert!(hands.frame(&asks, &piece).is_empty());
    }

    #[test]
    fn the_poses_kept_ready_are_those_near_however_long_the_piece() {
        let keys: Vec<u8> = (0..2_000).map(|at| 60 + (at * 7 % 25) as u8).collect();
        let piece = tune(&keys);
        let mut hands = hands_of(&piece);
        for beat in [0., 500., 1_900., 20.] {
            prepare(&mut hands, &asks(beat * BEAT, &[]));
            assert!(hands.ready.len() <= AHEAD + 2, "{}", hands.ready.len());
        }
    }

    #[test]
    fn only_the_hands_played_are_given() {
        let right = two_places();
        let left = right.notes().iter().map(|note| Note {
            key: note.key - 24,
            hand: Hand::Left,
            ..*note
        });
        let notes = left.chain(right.notes().iter().copied()).collect();
        let piece = Timeline::new(notes, vec![0.], right.duration_ms());
        for (playing, wanted) in [
            (Playing::Right, vec![Hand::Right]),
            (Playing::Left, vec![Hand::Left]),
            (Playing::Both, vec![Hand::Left, Hand::Right]),
            (Playing::Listen, vec![]),
        ] {
            let mut hands = hands_of(&piece);
            let asks = Asks {
                playing,
                ..asks(0., &[])
            };
            prepare(&mut hands, &asks);
            let given = hands.frame(&asks, &piece);
            let given: Vec<Hand> = given.iter().map(|drawn| drawn.hand).collect();
            assert_eq!(given, wanted, "{playing:?}");
        }
    }

    #[test]
    fn an_octave_keeps_its_hand_and_wider_has_its_numbers_alone() {
        let octave = line(Hand::Left, &[&[48, 60], &[48, 60]]);
        let wide = line(Hand::Left, &[&[43, 59], &[43, 59]]);
        let left = Asks {
            playing: Playing::Left,
            ..asks(0., &[])
        };
        let drawn = shown(&mut hands_of(&octave), &octave, &left);
        assert_eq!((drawn.frame.hand, drawn.frame.alone), (1., 0.));
        let drawn = shown(&mut hands_of(&wide), &wide, &left);
        assert_eq!((drawn.frame.hand, drawn.frame.alone), (0., 1.));
        let numbers: Vec<u8> = drawn.frame.numbers.iter().map(|it| it.finger).collect();
        assert_eq!(numbers, [1, 5]);
    }

    #[test]
    fn on_keys_too_low_a_hand_has_its_numbers_and_only_a_wide_one_its_bracket() {
        let low = Board {
            tall: 101.,
            black_tall: 63.,
            ..board()
        };
        let placed = Asks {
            placed: true,
            goes_on: false,
            ..asks(0., &[])
        };
        let piece = two_places();
        for (asks, fingers) in [(placed, 2), (asks(0., &[]), 1)] {
            let mut hands = hands_of(&piece);
            hands.set_board(low);
            let drawn = shown(&mut hands, &piece, &asks);
            assert_eq!((drawn.frame.hand, drawn.frame.alone), (0., 0.));
            assert!(drawn.frame.line.is_empty() && drawn.frame.numbers.len() >= fingers);
        }
        let wide = line(Hand::Right, &[&[60, 76], &[60, 76]]);
        let mut hands = hands_of(&wide);
        hands.set_board(low);
        let drawn = shown(&mut hands, &wide, &asks(0., &[]));
        assert_eq!((drawn.frame.hand, drawn.frame.alone), (0., 1.));
    }

    #[test]
    fn what_no_hand_can_play_has_no_hand_and_no_words_and_stops_nothing() {
        let six: &[u8] = &[60, 62, 64, 65, 67, 69];
        let piece = line(Hand::Right, &[six, six, &[60], &[62], &[64], &[65]]);
        let mut hands = hands_of(&piece);
        for beat in 0..6 {
            let asks = asks(f64::from(beat) * BEAT, &[]);
            prepare(&mut hands, &asks);
            let drawn = hands.frame(&asks, &piece);
            assert_eq!(drawn.len(), usize::from(beat >= 2), "beat {beat}");
        }
        let nothing = line(Hand::Right, &[six, six]);
        let plan = Plan::of(&nothing);
        assert!(!plan.lays(Playing::Right));
        assert_eq!(plan.placed(Hand::Right, 0., &[]), None);
        assert_eq!(plan.to_come(Hand::Right, 0., 9_000., &[]), None);
    }
}
