//! The hands over the keys of the play screen (#311): where each is now, how it goes to its next place,
//! what is said of it. The drawing itself is `hand.rs`'s, the painting `falling.rs`'s.
//!
//! - **The plan** ([`Plan`]) is made once for a piece and its hands, off the main thread: the fingers
//!   (`fingering.rs`), then for each hand its moments, one for each chord or note it strikes, with the
//!   place it sits at and the keys it still holds.
//! - **Where a hand is** ([`Target`]): on its place while nothing plays, else at its last moment, or at the
//!   one the music waits for. Before the first one of what is played, it is on the place of that one.
//! - **It slides** to the next moment just before it is due while the music goes on, so that it is there in
//!   time; where the music waits, or jumps, in [`SLIDE`] once it is sent there. With reduced motion asked
//!   for by the system, it is there at once.
//! - **The poses are worked out ahead**, off the main thread, a few at a time ([`Hands::missing`],
//!   [`work`]): the one needed now first, then those to come, round the bars repeated. Until one is there,
//!   nothing is drawn of that hand: a frame never works one out, nor waits for it.
//! - **A move is announced** three beats ahead ([`Plan::to_come`]), a thumb passing under with it.
//!
//! A chord no hand can play has no hand, and nothing is said of it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::fingering::Fingering;
use crate::hand::{Board, Frame, Moment, Pose, Poses, Press, Shown, Steady, between, still};
use crate::keyboard::is_black;
use crate::practice::Playing;
use crate::timeline::{Hand, Timeline};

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

/// Notes this near are struck together, and a key let go no later than this after the next is struck is
/// not held over it: as `fingering.rs` has them.
const TOGETHER_MS: f64 = 15.;
const OVERLAP_MS: f64 = 40.;

/// The clock and the notes round apart.
const SLACK_MS: f64 = 1.;

/// How many moments to come have their pose worked out, for each hand, and how many poses at a time: a
/// batch is over soon enough for a jump to have its own at once.
const AHEAD: usize = 24;
const BATCH: usize = 8;

type Keys = [Option<u8>; 5];

/// What a hand plays together, and where it sits then.
#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    pub on_ms: f64,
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

/// Where the piece is at `ms`: at the very end of a stretch, the window holds it until the sound goes
/// round, and what is played is the start of the next.
pub fn gone_round(ms: f64, stretches: &Stretches) -> f64 {
    let ended = stretches
        .iter()
        .position(|(_, to)| (to - ms).abs() < SLACK_MS);
    ended.map_or(ms, |at| stretches[(at + 1) % stretches.len()].0)
}

impl Side {
    fn of(timeline: &Timeline, fingering: &Fingering, hand: Hand) -> Self {
        let notes = timeline.notes();
        let places: Vec<Keys> = fingering.places(hand).iter().map(|it| it.keys).collect();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for (index, note) in notes.iter().enumerate() {
            if note.hand != hand {
                continue;
            }
            match groups.last_mut() {
                Some(group) if note.on_ms - notes[group[0]].on_ms <= TOGETHER_MS => {
                    group.push(index);
                }
                _ => groups.push(vec![index]),
            }
        }
        // The notes that may still be held, with their finger.
        let mut held: Vec<(f64, u8, u8)> = Vec::new();
        let mut steps = Vec::with_capacity(groups.len());
        for group in groups {
            let on_ms = notes[group[0]].on_ms;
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

    /// The last moment at `ms`; none before the first of the stretch it is in.
    fn at(&self, ms: f64, stretches: &Stretches) -> Option<usize> {
        let last = self
            .steps
            .partition_point(|step| step.on_ms <= ms + SLACK_MS)
            .checked_sub(1)?;
        let from = stretch_of(stretches, ms).map_or(f64::NEG_INFINITY, |at| stretches[at].0);
        (self.steps[last].on_ms >= from - SLACK_MS).then_some(last)
    }

    /// The first moment from `ms` on, and how long until then: round the stretches where they are.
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
            (step.on_ms < to).then_some((at, step.on_ms - from))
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
        // Past those struck with it, which are one moment.
        let here = stretch_of(stretches, on_ms);
        self.first_in(here, on_ms + TOGETHER_MS, stretches)
            .map(|(at, wait)| (at, wait + TOGETHER_MS))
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
    right: Side,
    left: Side,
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
        let side = |hand| Side::of(timeline, &fingering, hand);
        let (right, left) = (side(Hand::Right), side(Hand::Left));
        Self {
            fingering,
            right,
            left,
        }
    }

    pub fn fingering(&self) -> &Fingering {
        &self.fingering
    }

    fn side(&self, hand: Hand) -> &Side {
        match hand {
            Hand::Right => &self.right,
            Hand::Left => &self.left,
        }
    }

    pub fn stays(&self, hand: Hand) -> &[Stay] {
        &self.side(hand).stays
    }

    /// Whether a hand can be laid anywhere for what `playing` plays.
    pub fn lays(&self, playing: Playing) -> bool {
        hands(playing).any(|hand| !self.side(hand).places.is_empty())
    }

    /// The key under each finger there.
    fn keys(&self, hand: Hand, target: Target) -> Option<Keys> {
        let side = self.side(hand);
        let place = match target {
            Target::Rest(place) => place,
            Target::Step(step) => side.steps.get(step)?.place,
        };
        side.places.get(place).copied()
    }

    /// What `hand.rs` is asked for.
    fn moment(&self, hand: Hand, target: Target) -> Option<Moment> {
        match target {
            Target::Step(step) => self.side(hand).steps.get(step)?.moment.clone(),
            Target::Rest(_) => Some(Moment {
                hand,
                place: self.keys(hand, target)?,
                next: None,
                presses: Vec::new(),
            }),
        }
    }

    /// Where `hand` is at `ms`: `placed` on the place where it starts, before anything is played.
    pub fn target(
        &self,
        hand: Hand,
        ms: f64,
        placed: bool,
        stretches: &Stretches,
    ) -> Option<Target> {
        let side = self.side(hand);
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
        let keys = self.keys(hand, self.target(hand, ms, true, stretches)?)?;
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
        let side = self.side(hand);
        let mut step = side.at(ms, stretches)?;
        let mut gone = 0.;
        loop {
            let (next, wait) = side.after(step, stretches)?;
            gone += wait;
            if gone > within + SLACK_MS {
                return None;
            }
            if let Some(by) = side.moved(hand, step, next) {
                let (_, last) = side.steps[step].struck().min()?;
                return Some((by, last));
            }
            step = next;
        }
    }

    /// How `hand` comes to the moment it is at when the piece is at `ms`, when it had to move for it.
    pub fn came(&self, hand: Hand, ms: f64, stretches: &Stretches) -> Option<Move> {
        let side = self.side(hand);
        let step = side.at(ms, stretches)?;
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
    /// Where the piece is, or the moment the music waits for.
    pub at_ms: f64,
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
    pub key: u8,
    /// Where that finger is now, and where it will be.
    pub from: [f32; 2],
    pub at: [f32; 2],
}

/// A hand at a frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Drawn {
    pub hand: Hand,
    pub frame: Arc<Frame>,
    /// The key under each finger, and which fingers play now.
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
}

/// A pose asked for.
pub type Asked = (Hand, Target);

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
    ready: HashMap<Asked, Option<Arc<Pose>>>,
    motions: [Motion; 2],
}

fn index(hand: Hand) -> usize {
    match hand {
        Hand::Left => 0,
        Hand::Right => 1,
    }
}

/// Works out the poses `asked`, off the main thread, and gives the store back.
pub fn work(mut poses: Poses, plan: &Plan, board: &Board, asked: &[Asked]) -> (Poses, Laid) {
    let laid = asked.iter().map(|&(hand, target)| {
        let moment = plan.moment(hand, target);
        let pose = moment.and_then(|moment| poses.at(&moment, board));
        ((hand, target), pose)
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
            let side = plan.side(hand);
            let Some(target) = plan.target(hand, asks.at_ms, asks.placed, asks.stretches) else {
                continue;
            };
            near.push((hand, target));
            let mut step = match target {
                Target::Step(step) => Some(step),
                Target::Rest(_) => {
                    let first = side.first_from(asks.at_ms - SLACK_MS, asks.stretches);
                    let first = first.map(|(step, _)| step);
                    near.extend(first.map(|step| (hand, Target::Step(step))));
                    first
                }
            };
            let mut ahead = Vec::new();
            for _ in 0..AHEAD {
                let next = step.and_then(|step| side.after(step, asks.stretches));
                step = next.map(|(step, _)| step);
                ahead.extend(step.map(|step| (hand, Target::Step(step))));
            }
            later.push(ahead);
        }
        // Both hands in turn: the nearest of each.
        for turn in 0..AHEAD {
            near.extend(later.iter().filter_map(|hand| hand.get(turn)));
        }
        self.ready.retain(|asked, _| near.contains(asked));
        let mut missing: Vec<Asked> = Vec::new();
        for asked in near {
            if !self.ready.contains_key(&asked) && !missing.contains(&asked) {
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
            self.ready.extend(laid);
        }
    }

    fn pose(&self, asked: Asked) -> Option<&Arc<Pose>> {
        self.ready.get(&asked)?.as_ref()
    }

    /// Whether the hand of `target` is drawn, or its numbers alone, `next` the moment after it.
    fn draws(&self, steady: &mut Steady, hand: Hand, target: Target, next: Option<usize>) -> bool {
        let can = |target| self.ready.get(&(hand, target));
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
        for hand in [Hand::Left, Hand::Right] {
            let mut motion = std::mem::take(&mut self.motions[index(hand)]);
            let shown = hands(asks.playing).any(|of| of == hand);
            let given = shown.then(|| self.one(hand, &plan, &mut motion, asks, timeline));
            match given.flatten() {
                Some(one) => drawn.push(one),
                None => motion = Motion::default(),
            }
            self.motions[index(hand)] = motion;
        }
        drawn
    }

    fn one(
        &self,
        hand: Hand,
        plan: &Plan,
        motion: &mut Motion,
        asks: &Asks,
        timeline: &Timeline,
    ) -> Option<Drawn> {
        let side = plan.side(hand);
        let target = plan.target(hand, asks.at_ms, asks.placed, asks.stretches)?;
        let pose = self.pose((hand, target))?.clone();
        let next = match target {
            Target::Step(step) => side.after(step, asks.stretches),
            Target::Rest(_) => side.first_from(asks.at_ms - SLACK_MS, asks.stretches),
        };
        let after = next.map(|(step, _)| step);
        let has_hand = self.draws(&mut motion.steady, hand, target, after);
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
            let part = 1. - (wait - gone) / long.max(1.);
            motion.expected = Some(Target::Step(step));
            if part > 0.
                && !asks.still
                && let Some(to) = self.pose((hand, Target::Step(step)))
            {
                let after = side.after(step, asks.stretches).map(|(step, _)| step);
                let mut ahead = motion.steady.clone();
                let to = Shown {
                    pose: to,
                    hand: self.draws(&mut ahead, hand, Target::Step(step), after),
                };
                frame = Some(between(own, to, slow_then_fast(part)));
            }
        }
        let frame = frame.unwrap_or_else(|| still(own));
        let plays = match target {
            Target::Rest(_) => [false; 5],
            Target::Step(step) => {
                let step = &side.steps[step];
                let mut plays = [false; 5];
                for (finger, _) in step.struck() {
                    let finger = usize::from(finger).wrapping_sub(1);
                    if let Some(plays) = plays.get_mut(finger) {
                        *plays = !asks.goes_on || step.off_ms[finger] > asks.at_ms;
                    }
                }
                plays
            }
        };
        // The keys struck and held are where they are, whatever the place says.
        let mut keys = plan.keys(hand, target)?;
        if let Target::Step(step) = target {
            let presses = side.steps[step].moment.iter().flat_map(|it| &it.presses);
            for press in presses {
                if let Some(key) = keys.get_mut(usize::from(press.finger).wrapping_sub(1)) {
                    *key = Some(press.key);
                }
            }
        }
        let ahead = (!asks.goes_on && !asks.placed)
            .then(|| self.ahead(hand, plan, &frame, asks, timeline))
            .flatten();
        Some(Drawn {
            hand,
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
        hand: Hand,
        plan: &Plan,
        frame: &Frame,
        asks: &Asks,
        timeline: &Timeline,
    ) -> Option<Ahead> {
        let within = said_ahead(timeline, asks.at_ms);
        let (by, _) = plan.to_come(hand, asks.at_ms, within, asks.stretches)?;
        let side = plan.side(hand);
        let mut step = side.at(asks.at_ms, asks.stretches)?;
        loop {
            let (next, _) = side.after(step, asks.stretches)?;
            if side.moved(hand, step, next) == Some(by) {
                step = next;
                break;
            }
            step = next;
        }
        let pose = self.pose((hand, Target::Step(step)))?;
        let there = still(Shown { pose, hand: true });
        let of = |frame: &Frame| {
            let numbers = frame.numbers.iter();
            let mut own = numbers.filter(|number| number.finger == by.finger);
            own.next().map(|number| number.at)
        };
        Some(Ahead {
            finger: by.finger,
            key: by.key,
            from: of(frame)?,
            at: of(&there)?,
        })
    }
}
