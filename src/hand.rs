//! The hand drawn on the keys (design §4.3), pure: from the keys of a place and those that play to the
//! outline of a hand and the numbers of its fingers, or to the numbers alone. It paints nothing.
//!
//! - **Two hands, traced from photographs**: one at rest on five keys, one open over an octave (design
//!   §4.3 says which photographs). A pose moves and turns the whole hand; what is left is a turn
//!   of each finger about its knuckle, and its length.
//! - **The hand at rest first**, bent as little as on five neighbouring keys ([`at_rest`]). Else a hand
//!   between the two ([`reaching`]), up to an octave and a little more. Past what a hand can show
//!   ([`limit`]), the numbers alone, and the ends of a bracket under their keys.
//! - **Never a crossed hand**: when the thumb passes under, or a finger over it, the hand is that of the
//!   next place ([`Moment::settled`]).
//! - **No blinking** ([`Steady`]): gone, the hand comes back once two moments in a row can be drawn.
//! - **The left hand is the right one in a mirror.**
//! - **Worked out once** for a place and a size ([`Poses`]). A slide blends two outlines point by point
//!   ([`between`]): nothing is posed again from one frame to the next.
//!
//! All of it is worked out on white keys [`WHITE`] wide, then drawn at the size of the keys, so that
//! narrower keys have the same hand, smaller.
//!
//! **To paint an outline**, fill it by the non-zero rule: two fingers on touching keys overlap, and the
//! even-odd rule would leave a hole there.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

use crate::keyboard::{Keyboard, is_black};
use crate::timeline::Hand;

/// The width of a white key everything here is worked out on.
const WHITE: f64 = 36.;

/// The photographs' unit: the palm is 725 across, and 112 on keys of [`WHITE`].
const SCALE: f64 = 112. / 725.;

/// The poses kept: more than those of a passage played round and round, for both hands (up to 200 in the
/// published pieces). Each is about 5 KB.
const MOST_KEPT: usize = 512;

type Point = [f64; 2];

/// By finger, the thumb first.
type Five<T> = [T; 5];

/// The keyboard as it is drawn, in pixels: its left edge, the size of a white key, the height of a
/// black one. Heights are counted from the top of the keys, down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Board {
    pub keyboard: Keyboard,
    pub left: f32,
    pub white: f32,
    pub tall: f32,
    pub black_tall: f32,
}

impl Board {
    /// The middle of `key`, from the left; none when the keyboard does not show it.
    fn middle(&self, key: u8) -> Option<f32> {
        let (left, width) = self.keyboard.place(key);
        self.keyboard
            .shows(key)
            .then(|| self.left + (left + width / 2.) * self.white)
    }

    /// Whether anything can be drawn on it.
    fn is_sound(&self) -> bool {
        let sizes = [self.white, self.tall, self.black_tall];
        self.left.is_finite() && sizes.iter().all(|size| size.is_finite() && *size >= 1.)
    }

    /// How many pixels one unit of a pose is.
    fn unit(&self) -> f64 {
        f64::from(self.white) / WHITE
    }

    fn size(&self) -> Size {
        let tall = f64::from(self.tall) / self.unit();
        Size {
            tall,
            black: (f64::from(self.black_tall) / self.unit()).min(tall),
        }
    }
}

/// A key a finger, 1 (the thumb) to 5, plays now, or still holds from before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Press {
    pub finger: u8,
    pub key: u8,
    /// Struck now, or held from before.
    pub struck: bool,
}

/// A hand at one moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub hand: Hand,
    /// The key under each finger where the hand sits, the thumb first (`fingering.rs`'s places).
    pub place: Five<Option<u8>>,
    /// Those of the place it goes to next, if any.
    pub next: Option<Five<Option<u8>>>,
    /// What it plays now: nothing while the hand is only placed. A finger has one key, the first
    /// given, and a key one finger.
    pub presses: Vec<Press>,
}

/// What a pose is worked out from, and known by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Asked {
    left: bool,
    /// The keys that must be under their fingers, and which of them play now.
    want: Five<Option<u8>>,
    struck: Five<bool>,
    /// The keys the other fingers would rest on.
    near: Five<Option<u8>>,
    /// The keys struck together cross: no hand is drawn so.
    crossed: bool,
    /// Nothing plays: the hand is only placed.
    placed: bool,
}

impl Moment {
    /// The keys under the fingers, never crossed: when a finger passes another one, the hand has let go
    /// of what it held, and sits at the place where it plays now, this one or the next. None when
    /// `board` shows none of its keys.
    fn settled(&self, board: &Board) -> Option<Asked> {
        let left = self.hand == Hand::Left;
        let mut struck: Five<Option<u8>> = [None; 5];
        let mut held: Five<Option<u8>> = [None; 5];
        for now in [true, false] {
            for press in self.presses.iter().filter(|press| press.struck == now) {
                let finger = usize::from(press.finger).wrapping_sub(1);
                let taken = struck
                    .iter()
                    .chain(&held)
                    .any(|key| *key == Some(press.key));
                if finger > 4 || taken || !board.keyboard.shows(press.key) {
                    continue;
                }
                if struck[finger].is_none() && held[finger].is_none() {
                    let keys = if now { &mut struck } else { &mut held };
                    keys[finger] = Some(press.key);
                }
            }
        }
        let shown = |place: &Five<Option<u8>>| {
            place.map(|key| key.filter(|&key| board.keyboard.shows(key)))
        };
        let crossed = !in_order(&struck, left);
        let all = or(&struck, &held);
        let mut want = all;
        if !crossed && !in_order(&all, left) {
            want = struck;
        }
        let mut near = shown(&self.place);
        if want != all || !in_order(&or(&want, &near), left) {
            let plays_at = |place: &Five<Option<u8>>| {
                (0..5)
                    .filter(|&finger| struck[finger].is_some() && struck[finger] == place[finger])
                    .count()
            };
            if let Some(next) = self.next.as_ref().map(shown)
                && plays_at(&next) > plays_at(&near)
            {
                near = next;
            }
        }
        let mut near = std::array::from_fn(|finger| {
            let mut with = want;
            with[finger] = near[finger];
            near[finger].filter(|_| want[finger].is_none() && in_order(&with, left))
        });
        let placed = want.iter().all(Option::is_none);
        if placed {
            // Nothing plays: the keys of the place count alike.
            (want, near) = (near, [None; 5]);
        }
        want.iter().any(Option::is_some).then(|| Asked {
            left,
            want,
            struck: want.map(|key| key.is_some()),
            near,
            crossed,
            placed,
        })
    }

    /// What is asked instead when no hand can be drawn on all the keys of `asked`: only placed, a hand has
    /// its outer fingers on theirs, and the others where they fall; and a key held too far away is let
    /// go. None when nothing can be left out.
    fn eased(&self, asked: &Asked, board: &Board) -> Option<Asked> {
        if asked.placed {
            let outer = [
                asked.want.iter().position(Option::is_some)?,
                asked.want.iter().rposition(Option::is_some)?,
            ];
            let only = |wanted: bool| {
                std::array::from_fn(|f| asked.want[f].filter(|_| outer.contains(&f) == wanted))
            };
            return Some(Asked {
                want: only(true),
                near: only(false),
                ..*asked
            });
        }
        let held = |press: &Press| !press.struck;
        if asked.crossed || self.presses.iter().all(held) || !self.presses.iter().any(held) {
            return None;
        }
        let mut struck = self.clone();
        struck.presses.retain(|press| press.struck);
        struck.settled(board)
    }
}

/// The keys of `first`, and those of `then` for the fingers it leaves without one.
fn or(first: &Five<Option<u8>>, then: &Five<Option<u8>>) -> Five<Option<u8>> {
    std::array::from_fn(|finger| first[finger].or(then[finger]))
}

/// Whether the keys go up from the thumb to the little finger, or down for the left hand.
fn in_order(keys: &Five<Option<u8>>, left: bool) -> bool {
    let keys: Vec<u8> = keys.iter().copied().flatten().collect();
    keys.is_sorted_by(|a, b| if left { a > b } else { a < b })
}

/// The number of a finger, 1 (the thumb) to 5, and where its middle is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Number {
    pub finger: u8,
    pub at: [f32; 2],
    /// Its key is struck now: the others are held, or only lie on theirs.
    pub plays: bool,
}

/// A hand laid on its keys, worked out once.
#[derive(Clone, Debug, PartialEq)]
pub struct Pose {
    /// Always as many points in the same order, whichever hand and place: any two can be blended.
    line: Vec<[f32; 2]>,
    /// How low the wrist is: the outline goes further down, for the hand to fade out around it.
    wrist: f32,
    /// Where the numbers are, on the tips of the fingers.
    tips: Five<[f32; 2]>,
    played: Five<bool>,
    /// The fingers that must be on their keys, and those that are.
    wanted: Five<bool>,
    on_key: Five<bool>,
    /// Whether a hand can be drawn so.
    holds: bool,
    /// The ends of the bracket under the keys that play.
    bracket: [f32; 2],
    /// It is the hand at rest, unchanged.
    at_rest: bool,
}

impl Pose {
    /// Whether the hand can be drawn: the numbers are alone otherwise.
    pub fn holds(&self) -> bool {
        self.holds
    }

    fn number(&self, finger: usize, at: [f32; 2]) -> Number {
        Number {
            finger: finger as u8 + 1,
            at,
            plays: self.played[finger],
        }
    }

    /// The fingers that have a number: those on their keys, those alone that must be without a hand.
    fn numbered(&self, hand: bool) -> Five<bool> {
        if hand { self.on_key } else { self.wanted }
    }
}

/// A pose as it is shown: its hand, when it can be drawn and [`Steady`] lets it, or its numbers alone.
#[derive(Clone, Copy, Debug)]
pub struct Shown<'a> {
    pub pose: &'a Pose,
    pub hand: bool,
}

impl Shown<'_> {
    fn has_hand(&self) -> bool {
        self.hand && self.pose.holds()
    }
}

/// What to paint of a hand at one frame.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    /// The outline, closed; empty when no hand is seen.
    pub line: Vec<[f32; 2]>,
    /// Where the hand fades out.
    pub wrist: f32,
    /// How much of the hand is seen, then of the bracket, 0 to 1: never both at once.
    pub hand: f32,
    pub alone: f32,
    /// The left and the right end of the bracket.
    pub bracket: [f32; 2],
    pub numbers: Vec<Number>,
}

/// The frame at `part` of the way (0 to 1, eased by the caller) from a pose to the next: the two
/// outlines blended point by point. Toward numbers alone, the hand fades out in the first half, and the
/// bracket comes in the second; the other way round on the way back. The numbers never leave.
pub fn between(from: Shown, to: Shown, part: f32) -> Frame {
    let part = if part.is_nan() {
        1.
    } else {
        part.clamp(0., 1.)
    };
    if part == 0. {
        return still(from);
    }
    if part == 1. {
        return still(to);
    }
    let blend = |a: [f32; 2], b: [f32; 2]| [0, 1].map(|i| a[i] + (b[i] - a[i]) * part);
    let (first, second) = (1. - part, part);
    let (hand, alone) = match (from.has_hand(), to.has_hand()) {
        (true, true) => (1., 0.),
        (false, false) => (0., 1.),
        (true, false) => (first, second),
        (false, true) => (second, first),
    };
    let (a, b) = (from.pose, to.pose);
    let seen = if hand > 0. { a.line.len() } else { 0 };
    let line = a.line.iter().zip(&b.line).take(seen);
    let (before, after) = (a.numbered(from.has_hand()), b.numbered(to.has_hand()));
    Frame {
        line: line.map(|(a, b)| blend(*a, *b)).collect(),
        wrist: a.wrist + (b.wrist - a.wrist) * part,
        hand,
        alone,
        bracket: if to.has_hand() { a.bracket } else { b.bracket },
        numbers: (0..5)
            .filter(|&f| b.wanted[f] || (before[f] && after[f]))
            .map(|f| b.number(f, blend(a.tips[f], b.tips[f])))
            .collect(),
    }
}

/// The frame of a hand that does not move.
pub fn still(shown: Shown) -> Frame {
    let (pose, hand) = (shown.pose, shown.has_hand());
    let numbered = pose.numbered(hand);
    Frame {
        line: if hand { pose.line.clone() } else { Vec::new() },
        wrist: pose.wrist,
        hand: if hand { 1. } else { 0. },
        alone: if hand { 0. } else { 1. },
        bracket: pose.bracket,
        numbers: (0..5)
            .filter(|&f| numbered[f])
            .map(|f| pose.number(f, pose.tips[f]))
            .collect(),
    }
}

/// Keeps the hand from blinking, one for each hand: once it has given way to its numbers, it comes back
/// only at a moment that can be drawn and whose next one can too.
#[derive(Clone, Debug, Default)]
pub struct Steady {
    /// The last moment asked, whether it could be drawn, and whether it was.
    last: Option<(usize, bool, bool)>,
}

impl Steady {
    /// Whether the hand is drawn at `moment`, the moments of a hand counted in the order of play; `can`
    /// says whether the hand of one can be ([`Pose::holds`]), none past the last. Asked of the same
    /// moment again (each frame), the answer stays; anywhere but at the next one, it starts afresh.
    pub fn draws(&mut self, moment: usize, mut can: impl FnMut(usize) -> Option<bool>) -> bool {
        let now = can(moment).unwrap_or(false);
        let was = match self.last {
            Some((at, could, drawn)) if at == moment && could == now => return drawn,
            Some((at, _, drawn)) if at == moment || at.checked_add(1) == Some(moment) => drawn,
            _ => true,
        };
        let drawn = now && (was || can(moment.saturating_add(1)).unwrap_or(true));
        self.last = Some((moment, now, drawn));
        drawn
    }
}

/// The keyboard of a pose, as a key of the store.
type On = (u8, u8, [u32; 4]);

/// The poses worked out, each once for its keys and its size, the least used forgotten.
#[derive(Default)]
pub struct Poses {
    kept: HashMap<(Asked, On), (Arc<Pose>, u64)>,
    asked: u64,
}

impl Poses {
    /// The hand of `moment` on `board`; none when there is no key to lay it on, or no size to draw it
    /// at.
    pub fn at(&mut self, moment: &Moment, board: &Board) -> Option<Arc<Pose>> {
        if !board.is_sound() {
            return None;
        }
        let asked = moment.settled(board)?;
        let pose = self.kept(&asked, board)?;
        if !pose.holds
            && let Some(eased) = moment.eased(&asked, board)
            && let Some(eased) = self.kept(&eased, board)
            && eased.holds
            && self.kept.is_empty()
        {
            return Some(eased);
        }
        Some(pose)
    }

    /// The pose of what is asked, worked out unless it was before.
    fn kept(&mut self, asked: &Asked, board: &Board) -> Option<Arc<Pose>> {
        let (low, high) = board.keyboard.keys().into_inner();
        let sizes = [board.left, board.white, board.tall, board.black_tall];
        let key = (*asked, (low, high, sizes.map(f32::to_bits)));
        self.asked += 1;
        if let Some((pose, last)) = self.kept.get_mut(&key) {
            *last = self.asked;
            return Some(pose.clone());
        }
        if self.kept.len() >= MOST_KEPT {
            let oldest = self.kept.iter().min_by_key(|(_, (_, last))| *last);
            if let Some(oldest) = oldest.map(|(key, _)| *key) {
                self.kept.remove(&oldest);
            }
        }
        let pose = Arc::new(lay(asked, board)?);
        self.kept.insert(key, (pose.clone(), self.asked));
        Some(pose)
    }
}

/// A hand laid on the keys `asked`, on `board`. Every hand is worked out as a right one.
fn lay(asked: &Asked, board: &Board) -> Option<Pose> {
    let (unit, size) = (board.unit(), board.size());
    let side = if asked.left { -1. } else { 1. };
    let key = |key: Option<u8>| {
        let key = key?;
        let x = f64::from(board.middle(key)? - board.left) / unit;
        Some(Key {
            x: x * side,
            black: is_black(key),
        })
    };
    let (want, near) = (asked.want.map(key), asked.near.map(key));
    let (bent, at_rest) = bend(&want, &near, size);
    let hand = match at_rest {
        true => RESTING,
        false => opened(bent.thumb_open, bent.fingers_open),
    };
    let points = smooth(&outline(&bent, &hand, at_rest));

    let across = |x: f64| (x * side * unit) as f32 + board.left;
    let put = |p: Point| [across(p[0]), (p[1] * unit) as f32];
    let beside = |f: usize, key: Key| (bent.tips[f][0] - key.x).abs() >= ON_KEY;
    let pressed = want.map(|key| key.filter(|_| !asked.placed));
    let on = |f: usize| want[f].is_some() || want[f].or(near[f]).is_some_and(|key| !beside(f, key));
    // The number of a finger that plays is on its key, though the finger makes room for its neighbour.
    let tip = |f: usize| match pressed[f] {
        Some(key) if beside(f, key) && size.tall < 0. => put([key.x, bent.tips[f][1]]),
        _ => put(bent.tips[f]),
    };
    let ends = want.iter().flatten().map(|key| across(key.x));
    let (low, high) = ends.fold((f32::MAX, f32::MIN), |(low, high), x| {
        (low.min(x), high.max(x))
    });
    let half = ((WHITE / 2. - 1.) * unit) as f32;
    // An open hand is broad: more of its wrist is shown.
    let wrist = bent.put(hand.wrist[1])[1] + 24. * bent.thumb_open.min(1.);
    let pose = Pose {
        line: points.into_iter().map(put).collect(),
        wrist: (wrist * unit) as f32,
        tips: std::array::from_fn(tip),
        played: asked.struck,
        wanted: asked.want.map(|key| key.is_some()),
        on_key: std::array::from_fn(on),
        holds: !asked.crossed && (at_rest || bent.strain() <= 1.),
        bracket: [low - half, high + half],
        at_rest,
    };
    let finite = |p: &[f32; 2]| p.iter().all(|v| v.is_finite());
    (pose.wrist.is_finite() && pose.line.iter().chain(&pose.tips).all(finite)).then_some(pose)
}

/// How near the middle of its key a finger at rest must be to be on it: beside a black key, one that makes
/// room for its neighbour can be at the edge of the next key.
const ON_KEY: f64 = 3.;

/// How hard a hand that reaches for its keys may be bent, against [`limit`], for all five fingers to
/// lie on theirs: the hand then has one shape for a place, whichever finger plays.
const ALL_FIVE: f64 = 0.72;

/// The hand on its keys, and whether it is the one at rest.
fn bend(want: &Five<Option<Key>>, near: &Five<Option<Key>>, size: Size) -> (Bent, bool) {
    let all: Five<Option<Key>> = std::array::from_fn(|f| want[f].or(near[f]));
    let five: Vec<Key> = all.iter().copied().flatten().collect();
    if let Ok(five) = <Five<Key>>::try_from(five)
        && five.is_sorted_by(|a, b| a.x < b.x)
    {
        if let Some(bent) = at_rest(&five, want.map(|key| key.is_some()), size) {
            return (bent, true);
        }
        let bent = reaching(&all, &[None; 5], size);
        if bent.strain() <= ALL_FIVE {
            return (bent, false);
        }
    }
    (reaching(want, near, size), false)
}

/// The heights of the keys, on white ones [`WHITE`] wide.
#[derive(Clone, Copy, Debug)]
struct Size {
    tall: f64,
    black: f64,
}

impl Size {
    /// How low the thumb's number is, and the middle finger's.
    fn thumb(self) -> f64 {
        self.tall - 25.
    }

    fn top(self) -> f64 {
        (self.black - 25.).min(self.thumb() - 64.).max(14.)
    }

    /// The lowest a number is on a black key.
    fn on_black(self) -> f64 {
        self.black - 13.
    }
}

/// A key under a finger: its middle, going up from the thumb to the little finger.
#[derive(Clone, Copy, Debug)]
struct Key {
    x: f64,
    black: bool,
}

/// How much lower than the middle finger's number those of the others are, the thumb left out.
const LOWER: Five<f64> = [0., 7., 0., 5., 20.];

fn subtract(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn add(a: Point, b: Point, times: f64) -> Point {
    [a[0] + b[0] * times, a[1] + b[1] * times]
}

fn mix(a: Point, b: Point, part: f64) -> Point {
    [a[0] + (b[0] - a[0]) * part, a[1] + (b[1] - a[1]) * part]
}

/// Never 0: it divides.
fn length(v: Point) -> f64 {
    v[0].hypot(v[1]).max(1e-6)
}

fn turned(v: Point, degrees: f64) -> Point {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [v[0] * cos - v[1] * sin, v[0] * sin + v[1] * cos]
}

/// Which way `v` goes, in degrees from straight up the keys.
fn heading(v: Point) -> f64 {
    v[0].atan2(-v[1]).to_degrees()
}

/// Between `least` and `most`, and `least` when they are the wrong way round, as on tiny keys.
fn within(v: f64, least: f64, most: f64) -> f64 {
    v.min(most).max(least)
}

fn ease(from: f64, to: f64, v: f64) -> f64 {
    let part = within((v - from) / (to - from), 0., 1.);
    part * part * (3. - 2. * part)
}

/// A hand traced from a photograph: a right one, x to the little finger and y to the wrist.
#[derive(Clone, Copy, Debug)]
struct Traced {
    /// What each finger turns about: the thumb's root by the wrist, then the knuckles.
    knuckles: Five<Point>,
    /// What lies on the key, where the number is.
    pulps: Five<Point>,
    /// The wrist on the thumb's side, then the root of the thumb.
    wrist: [Point; 4],
    thumb: [Point; 9],
    /// The skin between the thumb and the index.
    web: [Point; 3],
    /// The palm's edge, from the little finger to the wrist.
    edge: [Point; 6],
}

/// The hand at rest, with its thumb and its fingers as in the photograph.
const RESTING: Traced = Traced {
    knuckles: [
        [600., 1470.],
        [474., 905.],
        [662., 862.],
        [846., 878.],
        [1020., 968.],
    ],
    pulps: [
        [218., 893.],
        [280., 310.],
        [525., 155.],
        [705., 190.],
        [1048., 370.],
    ],
    wrist: [[632., 1770.], [602., 1646.], [545., 1539.], [462., 1432.]],
    thumb: [
        [349., 1291.],
        [275., 1186.],
        [217., 1078.],
        [168., 942.],
        [156., 893.],
        [176., 842.],
        [226., 828.],
        [270., 858.],
        [302., 926.],
    ],
    web: [[346., 1080.], [392., 1160.], [422., 1080.]],
    edge: [
        [1141., 1080.],
        [1148., 1200.],
        [1132., 1330.],
        [1105., 1460.],
        [1078., 1590.],
        [1060., 1750.],
    ],
};

/// The hand open over an octave, made flat with the keyboard of the photograph as the ruler: 108 a white
/// key.
const OPEN: Traced = Traced {
    knuckles: [
        [735., 700.],
        [788., 440.],
        [915., 420.],
        [1000., 445.],
        [1045., 545.],
    ],
    pulps: [
        [440., 430.],
        [790., 150.],
        [1003., 128.],
        [1104., 246.],
        [1224., 434.],
    ],
    wrist: [[790., 965.], [788., 862.], [750., 790.], [690., 742.]],
    thumb: [
        [637., 682.],
        [574., 600.],
        [509., 532.],
        [430., 472.],
        [391., 438.],
        [397., 400.],
        [442., 377.],
        [503., 390.],
        [562., 428.],
    ],
    web: [[628., 478.], [690., 505.], [720., 452.]],
    edge: [
        [1094., 608.],
        [1081., 660.],
        [1086., 715.],
        [1090., 770.],
        [1083., 855.],
        [1070., 960.],
    ],
};

/// The open hand is nearer to the lens than the keys it lies on, and its thumb's side comes lower.
const OPEN_SCALE: f64 = 0.95;
const OPEN_TURN: f64 = -10.;

/// How far the thumb is turned out from the photograph's, and how much thicker it is.
const THUMB_OUT: f64 = 17.;
const THUMB_FATTER: f64 = 0.08;

/// How far the long fingers are turned from the photograph's when they are at ease, and how long they
/// are then, seen from above.
const FAN: Five<f64> = [0., 14., 12., 6., 8.];
const CURLED: f64 = 0.8;

/// Half the breadth of a long finger at its knuckle and at its tip, at rest then open, and how far it
/// bows outwards at the middle.
const BREADTH: Five<[[f64; 2]; 2]> = [
    [[0.; 2]; 2],
    [[11.6, 10.9], [14.8, 13.2]],
    [[11.8, 11.1], [14.4, 12.9]],
    [[11.5, 10.8], [13.8, 12.3]],
    [[10.6, 10.3], [13.6, 11.3]],
];
const BOW: Five<f64> = [0., -1.2, 0., 0.4, 1.2];

/// How far before the knuckles the skin between a long finger and the next one is, at rest then open.
const SKIN: Five<[f64; 2]> = [[0.; 2], [9., 24.], [9., 18.], [13., 18.], [0.; 2]];

impl Traced {
    fn map(&self, with: impl Fn(Point) -> Point) -> Self {
        Self {
            knuckles: self.knuckles.map(&with),
            pulps: self.pulps.map(&with),
            wrist: self.wrist.map(&with),
            thumb: self.thumb.map(&with),
            web: self.web.map(&with),
            edge: self.edge.map(&with),
        }
    }

    /// A point of the thumb's side once the thumb is turned, made longer and thicker: the turn comes in
    /// gently, from a little before its root on.
    fn thumb_bent(&self, p: Point, turn: f64, longer: f64, fatter: f64) -> Point {
        let root = self.knuckles[0];
        let whole = subtract(self.pulps[0], root);
        let long = length(whole);
        let e = [whole[0] / long, whole[1] / long];
        let v = subtract(p, root);
        let along = v[0] * e[0] + v[1] * e[1];
        let aside = v[1] * e[0] - v[0] * e[1];
        let aside = aside * (1. + fatter * ease(0.1, 0.6, along / long));
        let gently = ease(-0.25, 0.5, along / long);
        let along = match along > 0. {
            true => along.min(long) * longer + (along - long).max(0.),
            false => along,
        };
        let bent = [along * e[0] - aside * e[1], along * e[1] + aside * e[0]];
        add(root, turned(bent, turn * gently), 1.)
    }

    /// The wrist, the thumb and the skin up to the index, the thumb bent.
    fn thumb_side(
        &self,
        turn: f64,
        longer: f64,
        fatter: f64,
    ) -> ([Point; 4], [Point; 9], [Point; 3]) {
        let bent = |p: Point| self.thumb_bent(p, turn, longer, fatter);
        let [a, b, c] = self.web;
        let [w0, w1, w2, w3] = self.wrist;
        (
            [w0, w1, bent(w2), bent(w3)],
            self.thumb.map(bent),
            [mix(bent(a), a, 0.3), mix(bent(b), b, 0.6), c],
        )
    }
}

/// The two hands the others are between, in the same units: the one at rest, its thumb out and its fingers
/// curled, and the open one.
static HANDS: LazyLock<[Traced; 2]> = LazyLock::new(|| {
    let (wrist, thumb, web) = RESTING.thumb_side(-THUMB_OUT, 1., THUMB_FATTER);
    let rest = Traced {
        pulps: std::array::from_fn(|f| {
            let root = RESTING.knuckles[f];
            let whole = subtract(RESTING.pulps[f], root);
            match f {
                0 => add(root, turned(whole, -THUMB_OUT), 1.),
                _ => add(root, turned(whole, FAN[f]), CURLED),
            }
        }),
        wrist,
        thumb,
        web,
        ..RESTING
    };
    let middle = OPEN.knuckles[2];
    let flat = |p: Point| {
        let p = turned(subtract(p, middle), OPEN_TURN);
        add(RESTING.knuckles[2], p, OPEN_SCALE / 3. / SCALE)
    };
    [rest, OPEN.map(flat)]
});

/// An opening, to a hundredth.
fn rounded(part: f64) -> f64 {
    (part * 100.).round() / 100.
}

/// The hand open by these parts, from the one at rest to the open one: a thumb opens without the others.
fn opened(thumb: f64, fingers: f64) -> Traced {
    let [rest, open] = &*HANDS;
    let (knuckles, pulps) = joints(thumb, fingers);
    let (thumb, fingers) = (rounded(thumb), rounded(fingers));
    Traced {
        knuckles,
        pulps,
        wrist: std::array::from_fn(|i| mix(rest.wrist[i], open.wrist[i], thumb)),
        thumb: std::array::from_fn(|i| mix(rest.thumb[i], open.thumb[i], thumb)),
        web: std::array::from_fn(|i| {
            let by = if i < 2 { thumb } else { fingers };
            mix(rest.web[i], open.web[i], by)
        }),
        edge: std::array::from_fn(|i| mix(rest.edge[i], open.edge[i], fingers)),
    }
}

/// Its knuckles and its pulps alone.
fn joints(thumb: f64, fingers: f64) -> (Five<Point>, Five<Point>) {
    let [rest, open] = &*HANDS;
    let (thumb, fingers) = (rounded(thumb), rounded(fingers));
    let by = |f: usize| if f == 0 { thumb } else { fingers };
    (
        std::array::from_fn(|f| mix(rest.knuckles[f], open.knuckles[f], by(f))),
        std::array::from_fn(|f| mix(rest.pulps[f], open.pulps[f], by(f))),
    )
}

/// A hand on its keys.
#[derive(Clone, Copy, Debug)]
struct Bent {
    /// The knuckles and the pulps of the hand bent, before it is: all that a search needs of it.
    knuckles: Five<Point>,
    pulps: Five<Point>,
    /// Where it is, and how far it is turned.
    at: Point,
    turn: f64,
    /// How open the thumb is, and the other fingers.
    thumb_open: f64,
    fingers_open: f64,
    /// How far each finger is turned from the hand's, and its length against it.
    turns: Five<f64>,
    lengths: Five<f64>,
    tips: Five<Point>,
    /// The fingers that must be on their keys.
    on: Five<bool>,
}

/// The most a hand is bent and still drawn, set by eye on about thirty places.
mod limit {
    pub const TURN: f64 = 26.;
    pub const OPEN: f64 = 1.12;
    pub const FINGER_TURN: f64 = 26.;
    pub const FINGER: [f64; 2] = [0.55, 1.22];
    pub const FIFTH: [f64; 2] = [0.55, 1.36];
    pub const THUMB_TURN: f64 = 24.;
    pub const THUMB: [f64; 2] = [0.84, 1.16];
    /// Two neighbours turned apart, when one of them plays.
    pub const APART: f64 = 30.;
}

impl Bent {
    fn put(&self, p: Point) -> Point {
        add(self.at, turned(p, self.turn), SCALE)
    }

    /// How hard the hand is bent: 1 is the most it is drawn with.
    fn strain(&self) -> f64 {
        let mut most = self.turn.abs() / limit::TURN;
        most = most.max(self.thumb_open.max(self.fingers_open) / limit::OPEN);
        for f in (0..5).filter(|&f| self.on[f]) {
            let (turn, [short, long]) = match f {
                0 => (limit::THUMB_TURN, limit::THUMB),
                4 => (limit::FINGER_TURN, limit::FIFTH),
                _ => (limit::FINGER_TURN, limit::FINGER),
            };
            let by = self.lengths[f];
            let stretched = match by < 1. {
                true => (1. - by) / (1. - short),
                false => (by - 1.) / (long - 1.),
            };
            most = most.max(self.turns[f].abs() / turn).max(stretched);
        }
        for f in (2..5).filter(|&f| self.on[f] || self.on[f - 1]) {
            most = most.max((self.turns[f] - self.turns[f - 1]).abs() / limit::APART);
        }
        most
    }
}

/// The lowest place of a cost, from `start`: steps in each direction, kept while they help, then smaller
/// ones. `cost` is infinite where the hand cannot be.
fn descend<const N: usize>(
    start: [f64; N],
    steps: [f64; N],
    shrink: f64,
    least: f64,
    cost: impl Fn(&[f64; N]) -> f64,
) -> ([f64; N], f64) {
    let (mut best, mut lowest) = (start, cost(&start));
    let mut by = 1.;
    while by > least {
        for _ in 0..40 {
            let mut lower = false;
            for (i, step) in steps.iter().enumerate() {
                for way in [1., -1.] {
                    let mut tried = best;
                    tried[i] += way * step * by;
                    let cost = cost(&tried);
                    if cost < lowest - 1e-6 {
                        (best, lowest, lower) = (tried, cost, true);
                    }
                }
            }
            if !lower {
                break;
            }
        }
        by *= shrink;
    }
    (best, lowest)
}

fn squared(v: f64) -> f64 {
    v * v
}

/// The hand at rest on five keys, unless they bend it more than the piece it was drawn on did.
fn at_rest(keys: &Five<Key>, on: Five<bool>, size: Size) -> Option<Bent> {
    let tips = rest(keys, size);
    // Each finger's turn from the photograph's, and its length against it.
    let bent = |[x, y, turn]: &[f64; 3], f: usize| {
        let tip = [(tips[f][0] - x) / SCALE, (tips[f][1] - y) / SCALE];
        let now = subtract(turned(tip, -turn), RESTING.knuckles[f]);
        let whole = subtract(RESTING.pulps[f], RESTING.knuckles[f]);
        (heading(now) - heading(whole), length(now) / length(whole))
    };
    let cost = |at: &[f64; 3]| {
        let (turn, long) = bent(at, 0);
        let thumb = 2.2 * squared((turn + THUMB_OUT) / 5.) + 2. * squared((long - 1.) / 0.05);
        let fingers = (1..5).map(|f| {
            let (turn, long) = bent(at, f);
            squared((turn - FAN[f]) / 8.) + squared((long - CURLED) / 0.11)
        });
        squared(at[2] / 7.) + thumb + fingers.sum::<f64>()
    };
    let middle = add(tips[2], RESTING.pulps[2], -SCALE);
    let start = [middle[0], middle[1], 0.];
    let (at, _) = descend(start, [16., 16., 6.], 0.5, 0.01, cost);
    let (turns, lengths): (Vec<f64>, Vec<f64>) = (0..5).map(|f| bent(&at, f)).unzip();
    let at_ease = (turns[0] + THUMB_OUT).abs() <= 13.
        && (lengths[0] > 0.901 && lengths[0] < 1.079)
        && (1..5).all(|f| (turns[f] - FAN[f]).abs() <= 15. && (0.56..=1.02).contains(&lengths[f]));
    at_ease.then(|| Bent {
        knuckles: RESTING.knuckles,
        pulps: RESTING.pulps,
        at: [at[0], at[1]],
        turn: at[2],
        thumb_open: 0.,
        fingers_open: 0.,
        turns: std::array::from_fn(|f| turns[f]),
        lengths: std::array::from_fn(|f| lengths[f]),
        tips,
        on,
    })
}

/// Where the five numbers are on their keys: beside a finger on the black key touching its own, a finger
/// makes room.
fn rest(keys: &Five<Key>, size: Size) -> Five<Point> {
    std::array::from_fn(|f| {
        let Key { mut x, black } = keys[f];
        if f == 0 {
            let y = match black {
                true => size.thumb().min(size.on_black()),
                false => size.thumb(),
            };
            return [x, y];
        }
        let mut y = size.top() + LOWER[f];
        for next in [f - 1, f + 1] {
            let Some(other) = keys.get(next).filter(|_| next > 0) else {
                continue;
            };
            let apart = keys[f].x - other.x;
            if other.black != black && apart.abs() < WHITE * 0.6 {
                x += apart.signum() * if black { WHITE / 14. } else { WHITE / 5. };
                if !black {
                    y += 8.;
                }
            }
        }
        if black {
            y = y.min(size.on_black());
        }
        [x, y]
    })
}

/// A hand between the one at rest and the open one, bent as little as can be for the fingers of `want`
/// to be on their keys; the others lie on those of `near` when these are close. `want` has one at least.
fn reaching(want: &Five<Option<Key>>, near: &Five<Option<Key>>, size: Size) -> Bent {
    let on: Vec<(usize, Key)> = (0..5).filter_map(|f| Some((f, want[f]?))).collect();
    let usual: Five<f64> = std::array::from_fn(|f| match f {
        0 => size.thumb(),
        _ => size.top() + LOWER[f],
    });
    // How wide the keys are, in white ones, as if the thumb and the little finger played them.
    let wide = match (on.first(), on.last()) {
        (Some((low, _)), Some((high, _))) if low < high => {
            let ends = on.iter().map(|(_, key)| key.x);
            let (least, most) = ends.fold((f64::MAX, f64::MIN), |(least, most), x| {
                (least.min(x), most.max(x))
            });
            (most - least) / WHITE * 4. / (high - low) as f64
        }
        _ => 4.,
    };
    let reach = Reach {
        want,
        near,
        size,
        usual,
        wish: ease(4., 7.2, wide),
    };
    let mut best: Option<([f64; 5], f64)> = None;
    for open in [0., 0.5, 1.] {
        for turn in [-8., 8.] {
            let (_, pulps) = joints(open, open);
            let mut start = [0., 0., turn, open, open];
            for (f, key) in &on {
                let from = add([key.x, usual[*f]], pulps[*f], -SCALE);
                start[0] += from[0] / on.len() as f64;
                start[1] += from[1] / on.len() as f64;
            }
            let steps = [14., 14., 5., 0.3, 0.3];
            let found = descend(start, steps, 0.55, 0.02, |at| reach.cost(at));
            if best.is_none_or(|(_, cost)| found.1 < cost) {
                best = Some(found);
            }
        }
    }
    reach.bent(&best.map_or([0.; 5], |(at, _)| at)).1
}

/// What a hand that reaches is asked.
struct Reach<'a> {
    want: &'a Five<Option<Key>>,
    near: &'a Five<Option<Key>>,
    size: Size,
    /// How low each number is when nothing pulls it.
    usual: Five<f64>,
    /// How open the hand should be.
    wish: f64,
}

impl Reach<'_> {
    /// Between which heights a finger is on its key.
    fn range(&self, f: usize, black: bool) -> [f64; 2] {
        match (f, black) {
            (_, true) => [self.high(), self.size.on_black()],
            (0, _) => {
                let low = self.size.thumb();
                [low.min(self.size.black + 10.), low]
            }
            _ => [
                self.high(),
                (self.size.black + 18.).min(self.size.tall - 26.),
            ],
        }
    }

    /// The highest a long finger lies.
    fn high(&self) -> f64 {
        (self.size.black - 30.).min(24.)
    }

    /// What a hand costs. None opens more than the photograph's, but the thumb a little.
    fn cost(&self, at: &[f64; 5]) -> f64 {
        let can = (0. ..=1.1).contains(&at[3]) && (0. ..=1.).contains(&at[4]);
        if can { self.bent(at).0 } else { f64::INFINITY }
    }

    /// The hand at a place (x, y), a turn, and an opening of its thumb and of its other fingers; and what
    /// it costs, a sum of squares.
    fn bent(&self, at: &[f64; 5]) -> (f64, Bent) {
        let &[x, y, turn, thumb_open, fingers_open] = at;
        let (knuckles, pulps) = joints(thumb_open, fingers_open);
        let mut bent = Bent {
            knuckles,
            pulps,
            at: [x, y],
            turn,
            thumb_open,
            fingers_open,
            turns: [0.; 5],
            lengths: [1.; 5],
            tips: [[0.; 2]; 5],
            on: self.want.map(|key| key.is_some()),
        };
        let mut cost = squared(turn / 8.)
            + squared((thumb_open - self.wish) / 0.45)
            + 0.5 * squared((fingers_open - self.wish) / 0.45)
            + squared((thumb_open - fingers_open) / 0.8);
        for f in 0..5 {
            let Some(key) = self.want[f] else { continue };
            let [least, most] = self.range(f, key.black);
            let natural = bent.natural(f, 0.)[1];
            let y = within(natural * 0.75 + self.usual[f] * 0.25, least, most);
            bent.set(f, [key.x, y]);
            let (turned, longer) = (bent.turns[f], bent.lengths[f] - 1.);
            cost += squared((y - self.usual[f]) / 45.);
            cost += match f {
                0 => 1.5 * squared(turned / 8.) + 1.5 * squared(longer / 0.08),
                _ => squared(turned / 9.) + squared(longer / 0.13),
            };
        }
        let want = self.want;
        let long = || (1..5).filter(move |&f| want[f].is_some());
        for (a, b) in long().zip(long().skip(1)) {
            cost += squared((bent.turns[b] - bent.turns[a]) / 11. / (b - a) as f64);
        }
        cost += self.lay_others(&mut bent);
        (cost, bent)
    }

    /// The fingers that do not play follow their neighbours, and lie on the key wished for when it is that
    /// near; in a wide hand they stay where the photograph has them, but between two that play. What
    /// it costs.
    fn lay_others(&self, bent: &mut Bent) -> f64 {
        let mut cost = 0.;
        let free = |f: &usize| self.want[*f].is_none();
        let turns = bent.turns;
        for f in (0..5).filter(free) {
            let under = (1..f).rev().find(|g| !free(g));
            let over = (f.max(1)..5).find(|g| !free(g));
            let follow = match (under, over) {
                _ if f == 0 => 0.,
                (Some(a), Some(b)) => {
                    turns[a] + (turns[b] - turns[a]) * (f - a) as f64 / (b - a) as f64
                }
                (Some(only), None) | (None, Some(only)) => 0.5 * turns[only],
                (None, None) => 0.,
            };
            let mut p = bent.natural(f, follow);
            if f == 0 {
                cost += squared((p[1] - self.size.thumb() - 4.).max(0.) / 12.);
            }
            if let Some(key) = self.near[f]
                && (self.wish < 0.6 || (under.is_some() && over.is_some()))
            {
                let [least, most] = self.range(f, key.black);
                let y = within(p[1] * 0.75 + self.usual[f] * 0.25, least, most);
                let on_key = [key.x, y];
                let far = length(subtract(p, on_key));
                cost += 0.8 * squared(far / 14.).min(4.);
                p = mix(on_key, p, ease(20., 30., far));
            }
            if f > 0 && p[1] < self.high() {
                p[1] = self.high() + [0., 3., 0., 3., 6.][f];
            }
            bent.tips[f] = p;
        }
        // No two fingers on one spot.
        let gap = 21. + 7. * bent.fingers_open.min(1.);
        for _ in 0..6 {
            for f in 1..5 {
                let tips = &mut bent.tips;
                if f == 1 && tips[0][1] - tips[1][1] > 40. {
                    continue;
                }
                let miss = gap - (tips[f][0] - tips[f - 1][0]);
                if miss <= 0. {
                    continue;
                }
                let (before, after) = (free(&(f - 1)), free(&f));
                let half = if before && after { 0.5 } else { 1. };
                if before {
                    tips[f - 1][0] -= miss * half;
                }
                if after {
                    tips[f][0] += miss * half;
                }
            }
        }
        for f in (0..5).filter(free) {
            bent.set(f, bent.tips[f]);
            let (turned, longer) = (bent.turns[f], bent.lengths[f] - 1.);
            cost += 0.3 * (squared(turned / 12.) + squared(longer / 0.15));
        }
        cost
    }
}

impl Bent {
    /// Where the finger's tip is by itself, or turned by `by` about its knuckle.
    fn natural(&self, f: usize, by: f64) -> Point {
        let root = self.knuckles[f];
        let whole = subtract(self.pulps[f], root);
        self.put(add(root, turned(whole, by), 1.))
    }

    /// Puts the finger's tip there.
    fn set(&mut self, f: usize, tip: Point) {
        self.tips[f] = tip;
        let root = self.knuckles[f];
        let from = subtract(tip, self.at);
        let now = turned([from[0] / SCALE, from[1] / SCALE], -self.turn);
        let (now, whole) = (subtract(now, root), subtract(self.pulps[f], root));
        let turn = heading(now) - heading(whole);
        self.turns[f] = match turn {
            turn if turn > 180. => turn - 360.,
            turn if turn < -180. => turn + 360.,
            turn => turn,
        };
        self.lengths[f] = length(now) / length(whole);
    }
}

/// A long finger, from its knuckle to its tip: where it starts, its length, its direction and the one to
/// the little finger's side.
#[derive(Clone, Copy, Default)]
struct Ray {
    root: Point,
    tip: Point,
    long: f64,
    along: Point,
    aside: Point,
}

/// The points of a hand, always as many in the same order: the wrist, the thumb, the skin beside the
/// index, each finger up one side and down the other, the palm's edge.
fn outline(bent: &Bent, hand: &Traced, at_rest: bool) -> Vec<Point> {
    let fatter = if at_rest { THUMB_FATTER } else { 0. };
    let (wrist, thumb, web) = hand.thumb_side(bent.turns[0], bent.lengths[0], fatter);
    let open = bent.fingers_open.min(1.);
    let opening = |[rest, wide]: [f64; 2]| rest + (wide - rest) * open;
    let rays: Five<Ray> = std::array::from_fn(|f| {
        let (root, tip) = (bent.put(hand.knuckles[f]), bent.tips[f]);
        let v = subtract(tip, root);
        let long = length(v);
        let along = [v[0] / long, v[1] / long];
        Ray {
            root,
            tip,
            long,
            along,
            aside: [-along[1], along[0]],
        }
    });
    let breadth = |f: usize, i: usize| opening([BREADTH[f][0][i], BREADTH[f][1][i]]);
    // A point on a side of a finger (-1 the thumb's, 1 the other), at a part of its length.
    let side = |f: usize, side: f64, part: f64| {
        let ray = &rays[f];
        let half = breadth(f, 0) + (breadth(f, 1) - breadth(f, 0)) * part;
        let bow = BOW[f] * 4. * part * (1. - part);
        let at = add(ray.root, ray.along, ray.long * part);
        add(at, ray.aside, side * half + bow)
    };
    // Its end: half a circle around its number.
    let end = |f: usize| {
        [-1., -0.6, -0.2, 0.2, 0.6, 1.].map(|k: f64| {
            let (sin, cos) = (k * 90.).to_radians().sin_cos();
            let ray = &rays[f];
            let half = breadth(f, 1);
            add(add(ray.tip, ray.aside, sin * half), ray.along, cos * half)
        })
    };
    // A finger's side starts a little past the skin.
    let from = |f: usize, skin: Point| {
        let (ray, v) = (&rays[f], subtract(skin, rays[f].root));
        let along = v[0] * ray.along[0] + v[1] * ray.along[1];
        within((along + 6.) / ray.long, 0.05, 0.7)
    };

    let mut points = Vec::with_capacity(67);
    points.push([0.; 2]);
    points.extend(wrist.iter().chain(&thumb).chain(&web).map(|p| bent.put(*p)));
    points.extend([side(1, -1., 0.3), side(1, -1., 0.65)]);
    points.extend(end(1));
    for f in [1, 2, 3] {
        let next = f + 1;
        let skin = add(
            mix(rays[f].root, rays[next].root, 0.5),
            mix(rays[f].along, rays[next].along, 0.5),
            opening(SKIN[f]),
        );
        let (a, b) = (from(f, skin), from(next, skin));
        points.extend([side(f, 1., (a + 1.) / 2.), side(f, 1., a), skin]);
        points.extend([side(next, -1., b), side(next, -1., (b + 1.) / 2.)]);
        points.extend(end(next));
    }
    points.extend([side(4, 1., 0.72), side(4, 1., 0.4)]);
    points.extend(hand.edge.map(|p| bent.put(p)));
    // The arm goes on under the wrist.
    let (first, last) = (points[1], points[points.len() - 1]);
    points[0] = [first[0] - 6., first[1] + 160.];
    points.push([last[0] + 6., last[1] + 160.]);
    points
}

/// The points between two of an outline, and how many times it is averaged along its line.
const STEPS: usize = 10;
const SOFTER: usize = 7;

/// A curve through the points (a centripetal Catmull-Rom), then averaged a little along the line.
fn smooth(points: &[Point]) -> Vec<Point> {
    let Some(&last) = points.last() else {
        return Vec::new();
    };
    let count = points.len();
    let mut line = Vec::with_capacity((count - 1) * STEPS + 1);
    for i in 0..count - 1 {
        let (from, to) = (points[i], points[i + 1]);
        let before = match i {
            0 => add(from, subtract(from, to), 1.),
            _ => points[i - 1],
        };
        let after = match points.get(i + 2) {
            Some(&after) => after,
            None => add(to, subtract(to, from), 1.),
        };
        let gap = |a: Point, b: Point| length(subtract(b, a)).sqrt().max(0.01);
        let t1 = gap(before, from);
        let t2 = t1 + gap(from, to);
        let t3 = t2 + gap(to, after);
        for step in 0..STEPS {
            let t = t1 + (t2 - t1) * step as f64 / STEPS as f64;
            let on = |a, b, ta: f64, tb: f64| mix(a, b, (t - ta) / (tb - ta));
            let (a, b) = (on(before, from, 0., t1), on(from, to, t1, t2));
            let c = on(to, after, t2, t3);
            line.push(on(on(a, b, 0., t2), on(b, c, t1, t3), t1, t2));
        }
    }
    line.push(last);
    for _ in 0..SOFTER {
        let was = line.clone();
        for (point, near) in line.iter_mut().skip(1).zip(was.windows(3)) {
            *point = mix(mix(near[0], near[2], 0.5), near[1], 0.5);
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::falling::Layout;

    /// The heights of the keys in the three windows the drawing was approved in, white then black.
    const TALL: [[f32; 2]; 3] = [[156., 87.], [124., 69.], [100., 56.]];

    fn board([tall, black_tall]: [f32; 2]) -> Board {
        Board {
            keyboard: Keyboard::fit(36, 95),
            left: 0.,
            white: 36.,
            tall,
            black_tall,
        }
    }

    /// The approved sizes, and some the falling notes give their keys: a wide window, a whole piano in a
    /// small one, a low one.
    fn boards() -> Vec<Board> {
        let own = [[36., 126., 78.], [15., 53., 33.], [36., 50., 31.]];
        let own = own.map(|[white, tall, black_tall]| Board {
            left: 11.,
            white,
            ..board([tall, black_tall])
        });
        TALL.map(board).into_iter().chain(own).collect()
    }

    fn five(keys: &[(u8, u8)]) -> Five<Option<u8>> {
        let mut five = [None; 5];
        for &(finger, key) in keys {
            five[usize::from(finger) - 1] = Some(key);
        }
        five
    }

    fn press(struck: bool) -> impl Fn(&(u8, u8)) -> Press {
        move |&(finger, key)| Press {
            finger,
            key,
            struck,
        }
    }

    /// A hand that plays some keys, its other fingers resting on others.
    fn moment(hand: Hand, plays: &[(u8, u8)], rests: &[(u8, u8)]) -> Moment {
        Moment {
            hand,
            place: five(&[plays, rests].concat()),
            next: None,
            presses: plays.iter().map(press(true)).collect(),
        }
    }

    fn pose(moment: &Moment, board: &Board) -> Arc<Pose> {
        Poses::default().at(moment, board).expect("a pose")
    }

    fn shown(pose: &Pose) -> Shown<'_> {
        Shown { pose, hand: true }
    }

    /// The fingers of a frame's numbers.
    fn fingers(frame: &Frame) -> Vec<u8> {
        frame.numbers.iter().map(|number| number.finger).collect()
    }

    fn near(a: [f32; 2], b: [f32; 2], by: f32) -> bool {
        (a[0] - b[0]).abs() < by && (a[1] - b[1]).abs() < by
    }

    fn five_neighbours() -> Moment {
        moment(
            Hand::Right,
            &[(3, 71)],
            &[(1, 67), (2, 69), (4, 72), (5, 74)],
        )
    }

    fn octave() -> Moment {
        moment(
            Hand::Left,
            &[(1, 53), (5, 41)],
            &[(2, 50), (3, 48), (4, 47)],
        )
    }

    fn octave_on_black() -> Moment {
        moment(
            Hand::Left,
            &[(1, 58), (5, 46)],
            &[(2, 53), (3, 51), (4, 50)],
        )
    }

    fn tenth() -> Moment {
        moment(
            Hand::Right,
            &[(1, 69), (5, 85)],
            &[(2, 76), (3, 77), (4, 81)],
        )
    }

    /// The places the drawing was approved on, the hard ones after the first three.
    fn places() -> Vec<(&'static str, Moment)> {
        use Hand::{Left, Right};
        vec![
            ("five neighbouring keys", five_neighbours()),
            (
                "the middle finger on a black key",
                moment(Right, &[(1, 62)], &[(2, 64), (3, 66), (4, 67), (5, 69)]),
            ),
            (
                "the left hand on D over F sharp",
                moment(Left, &[(5, 54), (3, 57), (1, 62)], &[(4, 55), (2, 59)]),
            ),
            ("an octave", octave()),
            ("an octave on black keys", octave_on_black()),
            (
                "a ninth",
                moment(Right, &[(1, 65), (2, 72), (5, 79)], &[(3, 74), (4, 76)]),
            ),
            (
                "a wide chord with gaps",
                moment(Left, &[(1, 64), (3, 57), (5, 53)], &[(2, 60), (4, 55)]),
            ),
            (
                "gathered fingers",
                moment(Right, &[(1, 65)], &[(2, 66), (3, 67), (4, 69), (5, 70)]),
            ),
            ("a tenth", tenth()),
        ]
    }

    /// The points of an outline that are compared.
    const COMPARED: [usize; 7] = [60, 150, 250, 330, 420, 500, 600];

    /// Whether it is the hand at rest, the fingers on their keys, the wrist, the fingertips, then the
    /// points of [`COMPARED`].
    type Approved = (bool, [bool; 5], f32, [[f32; 2]; 5], [[f32; 2]; 7]);

    /// What the approved drawing gives for each of [`places`], in the three windows of [`TALL`].
    #[rustfmt::skip]
    const APPROVED: [Approved; 27] = [
        (true, [true, true, true, true, true], 249.77, [[666., 131.], [702., 69.], [738., 62.], [774., 67.], [810., 82.]], [[673.41, 177.82], [695.82, 171.73], [716.85, 92.7], [740.44, 51.26], [765.51, 60.45], [792.62, 125.58], [814.16, 170.21]]),
        (true, [true, true, true, true, true], 220.55, [[666., 99.], [702., 42.], [738., 35.], [774., 40.], [810., 55.]], [[671.59, 146.28], [693.8, 141.57], [716.3, 64.71], [740.63, 24.3], [765.66, 33.27], [791.47, 98.15], [811.87, 143.27]]),
        (false, [false, true, true, true, true], 221.81, [[614.59, 97.44], [702., 24.], [738., 24.], [774., 24.], [810., 55.28]], [[631.08, 145.45], [661.49, 130.45], [708.24, 52.49], [743.64, 14.33], [767.47, 15.31], [773.96, 100.86], [785.25, 146.8]]),
        (false, [true, true, true, true, true], 242.68, [[558., 131.], [594., 53.87], [648., 39.58], [666., 48.67], [702., 77.77]], [[568.64, 176.22], [590.75, 167.69], [608.59, 80.68], [652.99, 29.44], [657.29, 42.], [684.68, 115.46], [707.09, 160.08]]),
        (false, [true, true, true, true, true], 220.49, [[558., 99.], [594., 30.01], [648., 24.], [666., 27.26], [702., 58.14]], [[563.42, 146.2], [585.23, 142.6], [607.26, 58.], [653.51, 14.18], [657.65, 20.22], [681.61, 97.62], [701.15, 143.31]]),
        (false, [true, true, true, true, true], 208.24, [[558., 75.], [594., 24.], [646.3, 24.], [667.7, 24.], [702., 49.14]], [[556.81, 124.36], [578.06, 126.84], [605.82, 50.07], [652.29, 14.63], [660.06, 16.36], [677.57, 92.58], [693.36, 139.6]]),
        (true, [true, true, true, false, true], 247.72, [[558., 131.], [486., 69.], [450., 62.], [421.2, 75.], [393.43, 74.]], [[548.81, 177.73], [521.76, 168.9], [479.62, 93.33], [444.33, 52.55], [427.9, 66.63], [418.13, 131.41], [400.93, 178.69]]),
        (true, [true, true, true, false, true], 219.24, [[558., 99.], [486., 42.], [450., 35.], [421.2, 48.], [393.43, 55.]], [[551.67, 146.26], [524.73, 139.35], [480.31, 66.19], [444.11, 25.69], [427.69, 39.46], [419.73, 106.8], [404.8, 154.64]]),
        (true, [true, true, true, false, true], 196.35, [[558., 75.], [486., 21.], [450., 14.], [421.2, 27.], [393.43, 34.]], [[552.67, 122.4], [525.74, 116.13], [480.48, 44.51], [444., 4.76], [427.58, 18.38], [420.39, 85.33], [406.17, 133.44]]),
        (false, [true, false, false, false, true], 275.8, [[378., 131.], [276.48, 27.05], [211.51, 24.], [174.26, 41.], [126., 90.89]], [[324.41, 178.59], [292.23, 140.92], [259.43, 54.39], [205.82, 12.57], [181.47, 31.18], [165.59, 111.42], [158.12, 154.6]]),
        (false, [true, false, false, false, true], 258.46, [[378., 99.], [266.49, 27.], [204.77, 24.], [172.44, 25.9], [126., 72.84]], [[328.36, 152.88], [292.75, 119.36], [252.36, 46.79], [198.03, 13.47], [179.52, 16.27], [165.73, 96.64], [158.97, 141.52]]),
        (false, [true, false, false, false, true], 246.85, [[378., 75.], [261.73, 27.], [200.78, 24.], [170.91, 27.], [126., 63.62]], [[332.53, 134.26], [294.38, 104.89], [249.14, 42.03], [193.03, 14.3], [177.28, 16.96], [167.13, 89.2], [162.2, 135.57]]),
        (false, [true, false, false, false, true], 246.9, [[468., 74.], [348.86, 27.], [286.86, 24.], [257.71, 27.], [216., 74.]], [[423.46, 133.66], [385.24, 104.69], [337.21, 42.14], [278.42, 14.82], [263.56, 16.6], [256.89, 92.61], [253.81, 137.07]]),
        (false, [true, false, false, false, true], 235.38, [[468., 56.], [339.69, 27.], [283.54, 24.], [258.31, 27.], [216., 56.]], [[425.04, 118.44], [384.79, 91.71], [329.69, 38.71], [274.53, 15.94], [263.74, 16.73], [256.76, 81.4], [252.44, 127.34]]),
        (false, [true, false, false, false, true], 228.02, [[468., 43.], [330.08, 27.], [281.08, 24.], [257.4, 27.], [216., 43.]], [[426.81, 107.81], [384.61, 83.2], [322., 38.09], [271.86, 16.79], [262.41, 16.88], [256.88, 75.65], [251.34, 122.3]]),
        (false, [true, true, false, false, true], 280.57, [[630., 125.12], [774., 39.08], [828.35, 24.], [856.35, 58.97], [918., 104.24]], [[689.98, 177.01], [729.32, 140.47], [784.23, 63.33], [835.23, 13.21], [849.82, 48.66], [862.99, 125.91], [865.71, 168.24]]),
        (false, [true, true, false, false, true], 262.29, [[630., 99.], [774., 24.], [828.31, 24.], [855.93, 40.21], [918., 86.65]], [[687.11, 154.3], [728.3, 120.17], [784.16, 47.45], [835.7, 13.66], [849.21, 30.12], [861.85, 110.37], [863.63, 153.77]]),
        (false, [true, true, false, false, true], 250.89, [[630., 75.], [774., 24.], [828.55, 24.], [855.19, 27.64], [918., 73.43]], [[683.46, 136.15], [726.95, 106.47], [784.06, 43.38], [836.32, 14.27], [848.39, 17.85], [859.85, 101.55], [861.33, 145.81]]),
        (false, [true, false, true, true, true], 267.05, [[594., 131.], [504.32, 37.51], [450., 32.72], [414., 51.21], [378., 89.5]], [[557.04, 179.67], [526.32, 152.75], [491.16, 66.38], [444.34, 22.], [420.8, 41.77], [409.76, 116.73], [398.18, 162.26]]),
        (false, [true, false, true, true, true], 251.52, [[594., 99.], [497.62, 27.], [450., 24.], [414., 33.38], [378., 71.69]], [[562.63, 153.53], [529.59, 131.89], [487.13, 54.23], [444.21, 13.69], [420.7, 24.16], [412.2, 104.29], [401.73, 150.64]]),
        (false, [true, true, true, true, true], 248.68, [[594., 75.], [522., 24.], [450., 24.], [414., 29.93], [378., 73.86]], [[567.45, 137.5], [534.8, 122.3], [505.8, 47.86], [442.93, 13.85], [420.12, 19.78], [417.45, 102.11], [411.58, 149.73]]),
        (false, [true, false, false, false, false], 229.22, [[630., 131.], [689.91, 36.68], [725.04, 24.], [746.04, 24.43], [793.12, 53.04]], [[650.03, 173.51], [675.04, 156.61], [701.44, 66.19], [728.71, 13.61], [737.02, 18.63], [773.45, 100.1], [796.15, 141.74]]),
        (false, [true, false, false, false, false], 217.91, [[630., 99.], [701.9, 27.], [741.83, 24.], [763.53, 27.], [806.33, 52.68]], [[645.9, 146.3], [673.33, 133.83], [710.44, 53.16], [747.32, 14.24], [755.51, 19.67], [779.33, 93.2], [795.44, 137.84]]),
        (false, [true, false, false, false, false], 211.6, [[630., 75.], [714.82, 27.], [757.12, 24.], [779.24, 27.], [817.1, 55.37]], [[643.76, 126.64], [673.71, 116.68], [720.95, 48.22], [764.23, 15.21], [772.43, 18.41], [785.29, 90.5], [795.71, 136.79]]),
        (false, [true, false, false, false, true], 239.7, [[702., 97.], [875., 27.], [942.3, 24.], [972.04, 27.], [1044., 74.]], [[778.02, 142.05], [822.96, 99.39], [886.24, 38.], [952.62, 16.44], [968.19, 15.42], [965.68, 91.79], [965.68, 130.8]]),
        (false, [true, false, false, false, true], 226.18, [[702., 79.], [873.76, 27.], [941.16, 24.], [971.37, 27.], [1044., 56.]], [[777.51, 126.29], [823.32, 85.02], [885.46, 34.95], [952.37, 17.82], [968.91, 15.05], [966.45, 77.76], [965.57, 118.28]]),
        (false, [true, false, false, false, true], 243.37, [[702., 70.63], [906.47, 27.], [945.95, 24.], [966.98, 27.], [1044., 43.]], [[769.07, 130.19], [819.72, 98.19], [904.65, 49.5], [954.87, 17.53], [962.53, 17.24], [960.83, 93.89], [967.1, 132.87]]),
    ];

    /// Each approved place with its board and what the approved drawing gives for it.
    fn approved() -> Vec<(String, Arc<Pose>, &'static Approved)> {
        let places = places();
        let cases = places
            .iter()
            .flat_map(|place| TALL.map(|tall| (place, tall)))
            .zip(&APPROVED);
        cases
            .map(|(((name, moment), tall), approved)| {
                let name = format!("{name}, keys {} high", tall[0]);
                (name, pose(moment, &board(tall)), approved)
            })
            .collect()
    }

    #[test]
    fn the_approved_hand_comes_first() {
        for (name, pose, approved) in approved() {
            assert_eq!(pose.at_rest, approved.0, "at rest: {name}");
        }
    }

    #[test]
    fn a_hand_is_the_approved_drawing_point_by_point() {
        for (name, pose, (_, _, wrist, tips, points)) in approved() {
            assert_eq!(pose.line.len(), 661, "{name}");
            for (at, point) in COMPARED.iter().zip(points) {
                let found = pose.line[*at];
                assert!(
                    near(found, *point, 0.05),
                    "{name}, point {at}: {found:?}, not {point:?}"
                );
            }
            for (finger, (found, tip)) in pose.tips.iter().zip(tips).enumerate() {
                assert!(
                    near(*found, *tip, 0.05),
                    "{name}, finger {}: {found:?}, not {tip:?}",
                    finger + 1
                );
            }
            assert!((pose.wrist - wrist).abs() < 0.05, "{name}: {}", pose.wrist);
        }
    }

    #[test]
    fn a_finger_at_rest_has_a_number_only_on_its_key() {
        for (name, pose, (_, on_key, ..)) in approved() {
            assert_eq!(pose.on_key, *on_key, "{name}");
        }
        // Only placed, the hand has its five numbers, and none of them plays.
        let placed = Moment {
            presses: Vec::new(),
            ..five_neighbours()
        };
        let frame = still(shown(&pose(&placed, &board(TALL[0]))));
        assert_eq!(fingers(&frame), [1, 2, 3, 4, 5]);
        assert!(frame.numbers.iter().all(|number| !number.plays));
    }

    #[test]
    fn the_hand_is_kept_at_an_octave() {
        for board in TALL.map(board) {
            for octave in [octave(), octave_on_black()] {
                let frame = still(shown(&pose(&octave, &board)));
                assert_eq!((frame.hand, frame.alone), (1., 0.), "{octave:?}, {board:?}");
                assert_eq!(fingers(&frame), [1, 5]);
            }
        }
    }

    #[test]
    fn a_hand_only_placed_is_kept_at_an_octave() {
        for board in TALL.map(board) {
            for octave in [octave(), octave_on_black()] {
                let placed = Moment {
                    presses: Vec::new(),
                    ..octave
                };
                let frame = still(shown(&pose(&placed, &board)));
                assert_eq!((frame.hand, frame.alone), (1., 0.), "{placed:?}, {board:?}");
                let ends = [1, 5].map(|finger| fingers(&frame).contains(&finger));
                assert_eq!(ends, [true, true]);
            }
        }
    }

    #[test]
    fn a_key_held_too_far_away_is_let_go() {
        let rests = [(1, 69), (2, 71), (3, 72), (4, 74)];
        let struck = moment(Hand::Right, &[(5, 76)], &rests);
        let mut both = struck.clone();
        both.presses.push(press(false)(&(1, 60)));
        let board = board(TALL[0]);
        let (found, expected) = (pose(&both, &board), pose(&struck, &board));
        assert!(found.holds(), "a hand is drawn");
        assert_eq!(found, expected);
    }

    #[test]
    fn a_key_held_has_its_number_and_does_not_play() {
        let mut held = moment(Hand::Right, &[(5, 67)], &[(1, 60), (3, 64)]);
        held.presses.push(press(false)(&(1, 60)));
        let frame = still(shown(&pose(&held, &board(TALL[0]))));
        let plays = |finger| {
            let mut numbers = frame.numbers.iter();
            let number = numbers.find(|number| number.finger == finger);
            number.map(|number| number.plays)
        };
        assert_eq!([plays(1), plays(5)], [Some(false), Some(true)]);
    }

    #[test]
    fn past_its_limits_the_hand_leaves_its_numbers_and_a_bracket() {
        for board in TALL.map(board) {
            let frame = still(shown(&pose(&tenth(), &board)));
            assert_eq!((frame.hand, frame.alone), (0., 1.), "{board:?}");
            assert!(frame.line.is_empty());
            assert_eq!(fingers(&frame), [1, 5]);
            assert!(frame.numbers.iter().all(|number| number.plays));
            // From a pixel inside the first key to one inside the last.
            assert_eq!(frame.bracket, [702. - 17., 1044. + 17.]);
        }
    }

    #[test]
    fn a_thumb_passing_under_has_the_hand_of_the_next_place() {
        let next = [(1, 76), (2, 77), (3, 79), (4, 81), (5, 83)];
        let moved = moment(Hand::Right, &next[..1], &next[1..]);
        let board = board(TALL[0]);
        let expected = pose(&moved, &board);
        // The thumb is struck while the third finger still holds its key, before the hand is said to
        // have moved, then after.
        let presses = vec![press(false)(&(3, 74)), press(true)(&next[0])];
        let before = Moment {
            hand: Hand::Right,
            place: five(&[(1, 71), (2, 72), (3, 74), (4, 76), (5, 77)]),
            next: Some(five(&next)),
            presses: presses.clone(),
        };
        let after = Moment { presses, ..moved };
        for passing in [before, after] {
            let pose = pose(&passing, &board);
            assert_eq!(pose.tips, expected.tips, "{passing:?}");
            assert_eq!(pose, expected, "{passing:?}");
        }
    }

    #[test]
    fn a_finger_passing_over_the_thumb_has_the_hand_of_the_next_place() {
        // The left hand, whose second finger goes over the thumb, up the keys.
        let next = [(1, 65), (2, 64), (3, 62), (4, 60), (5, 59)];
        let moved = moment(
            Hand::Left,
            &next[1..2],
            &[next[0], next[2], next[3], next[4]],
        );
        let board = board(TALL[0]);
        let passing = Moment {
            place: five(&[(1, 62), (2, 60), (3, 59), (4, 57), (5, 55)]),
            next: Some(five(&next)),
            presses: vec![press(true)(&next[1]), press(false)(&(1, 62))],
            ..moved.clone()
        };
        let (found, expected) = (pose(&passing, &board), pose(&moved, &board));
        assert_eq!(found.tips, expected.tips);
        assert_eq!(found, expected);
    }

    #[test]
    fn keys_struck_together_that_cross_have_no_hand() {
        let crossed = moment(Hand::Right, &[(1, 67), (2, 64)], &[]);
        let frame = still(shown(&pose(&crossed, &board(TALL[0]))));
        assert_eq!((frame.hand, frame.alone), (0., 1.));
        assert_eq!(fingers(&frame), [1, 2]);
    }

    /// What is drawn of moments that can or cannot be.
    fn drawn(can: &[bool]) -> Vec<bool> {
        let mut steady = Steady::default();
        (0..can.len())
            .map(|moment| {
                let first = steady.draws(moment, |at| can.get(at).copied());
                // Every frame of the moment says the same.
                assert_eq!(steady.draws(moment, |at| can.get(at).copied()), first);
                first
            })
            .collect()
    }

    #[test]
    fn a_hand_gone_comes_back_only_when_two_moments_can_be_drawn() {
        let can = [true, false, true, false, true, true, false, true];
        let expected = [true, false, false, false, true, true, false, true];
        assert_eq!(drawn(&can), expected);
        // Elsewhere in the piece, it starts afresh.
        let mut steady = Steady::default();
        assert!(!steady.draws(1, |at| can.get(at).copied()));
        assert!(!steady.draws(2, |at| can.get(at).copied()));
        assert!(steady.draws(0, |at| can.get(at).copied()));
        assert!(steady.draws(usize::MAX, |_| Some(true)));
        assert!(steady.draws(0, |at| can.get(at).copied()));
        // A window made larger: the hand that could not be drawn at this moment now can.
        assert!(!steady.draws(1, |at| can.get(at).copied()));
        assert!(steady.draws(1, |_| Some(true)));
    }

    #[test]
    fn the_left_hand_is_the_right_one_in_a_mirror() {
        // Around a D, the keys are their own mirror.
        let mirror = |key: Option<u8>| key.map(|key| 2 * 62 - key);
        for (name, moment) in places() {
            let board = board(TALL[1]);
            let other = Moment {
                hand: match moment.hand {
                    Hand::Right => Hand::Left,
                    Hand::Left => Hand::Right,
                },
                place: moment.place.map(mirror),
                next: None,
                presses: moment.presses.clone(),
            };
            let presses = other.presses.iter().map(|press| Press {
                key: 2 * 62 - press.key,
                ..*press
            });
            let other = Moment {
                presses: presses.collect(),
                ..other
            };
            let (one, other) = (pose(&moment, &board), pose(&other, &board));
            let axis = 2. * board.middle(62).unwrap();
            let points = one.line.iter().chain(&one.tips);
            for (point, across) in points.zip(other.line.iter().chain(&other.tips)) {
                let mirrored = [axis - across[0], across[1]];
                assert!(
                    near(*point, mirrored, 0.05),
                    "{name}: {point:?}, not {mirrored:?}"
                );
            }
            assert_eq!(one.on_key, other.on_key, "{name}");
        }
    }

    #[test]
    fn a_slide_blends_two_ready_outlines_point_by_point() {
        let board = board(TALL[0]);
        let far = moment(
            Hand::Right,
            &[(3, 83)],
            &[(1, 79), (2, 81), (4, 84), (5, 86)],
        );
        let (from, to) = (pose(&five_neighbours(), &board), pose(&far, &board));
        let frame = between(shown(&from), shown(&to), 0.25);
        assert_eq!(frame.line.len(), 661);
        for ((found, a), b) in frame.line.iter().zip(&from.line).zip(&to.line) {
            let expected = [0, 1].map(|i| a[i] * 0.75 + b[i] * 0.25);
            assert!(
                near(*found, expected, 0.01),
                "{found:?}, not {expected:?}, between {a:?} and {b:?}"
            );
        }
        let wrist = from.wrist * 0.75 + to.wrist * 0.25;
        assert!((frame.wrist - wrist).abs() < 0.01);
        assert_eq!(fingers(&frame), [1, 2, 3, 4, 5]);
        assert_eq!(between(shown(&from), shown(&to), 0.), still(shown(&from)));
        assert_eq!(between(shown(&from), shown(&to), 1.), still(shown(&to)));
        assert_eq!(
            between(shown(&from), shown(&to), f32::NAN),
            still(shown(&to))
        );
    }

    #[test]
    fn a_hand_gives_way_to_the_bracket_never_both_at_once() {
        let board = board(TALL[0]);
        let (from, to) = (pose(&five_neighbours(), &board), pose(&tenth(), &board));
        let at = |part| {
            let there = between(shown(&from), shown(&to), part);
            let back = between(shown(&to), shown(&from), 1. - part);
            assert_eq!((there.hand, there.alone), (back.hand, back.alone));
            assert_eq!(there.bracket, to.bracket);
            assert_eq!(back.bracket, to.bracket);
            assert_eq!(fingers(&there), [1, 5], "the numbers that play never leave");
            (there.hand, there.alone)
        };
        assert_eq!(at(0.25), (0.5, 0.));
        assert_eq!(at(0.5), (0., 0.));
        assert_eq!(at(0.75), (0., 0.5));
        // Kept from blinking, a hand that could be drawn has its numbers alone too.
        let gone = Shown {
            pose: &from,
            hand: false,
        };
        let frame = still(gone);
        assert_eq!((frame.hand, frame.alone), (0., 1.));
        assert_eq!(fingers(&frame), [3]);
    }

    #[test]
    fn a_pose_is_worked_out_once_for_a_place_and_a_size() {
        let mut poses = Poses::default();
        let [one, other] = [board(TALL[0]), board(TALL[1])];
        let first = poses.at(&octave(), &one).unwrap();
        assert!(Arc::ptr_eq(&first, &poses.at(&octave(), &one).unwrap()));
        assert!(!Arc::ptr_eq(&first, &poses.at(&octave(), &other).unwrap()));
        assert_eq!(poses.kept.len(), 2);
    }

    #[test]
    fn the_poses_kept_are_bounded_the_least_used_forgotten() {
        let mut poses = Poses::default();
        let at = |left: usize| Board {
            left: left as f32,
            ..board(TALL[0])
        };
        let first = poses.at(&five_neighbours(), &at(0)).unwrap();
        for left in 1..MOST_KEPT + 10 {
            poses.at(&five_neighbours(), &at(left)).unwrap();
            // Asked again and again, the first one stays.
            let again = poses.at(&five_neighbours(), &at(0)).unwrap();
            assert!(poses.kept.len() <= MOST_KEPT, "{} kept", poses.kept.len());
            assert!(Arc::ptr_eq(&first, &again), "forgotten at {left}");
        }
    }

    #[test]
    fn odd_input_gives_a_sound_hand_or_none() {
        let sizes = [0., -36., 1e-30, 0.5, 1., 4., 36., 1e6, f32::MAX, f32::NAN];
        let mut boards: Vec<Board> = boards();
        for white in sizes {
            for tall in sizes {
                boards.push(Board {
                    white,
                    ..board([tall, tall / 2.])
                });
            }
        }
        for left in [f32::NAN, f32::INFINITY] {
            boards.push(Board {
                left,
                ..board(TALL[0])
            });
        }
        let hand = |plays: &[(u8, u8)], rests: &[(u8, u8)]| {
            let mut moment = moment(Hand::Right, &[], rests);
            moment.presses = plays.iter().map(press(true)).collect();
            moment
        };
        let odd = [
            hand(&[], &[]),
            hand(&[(3, 60)], &[]),
            // One finger on two keys, two on one, and no finger of a hand.
            hand(&[(2, 60), (2, 64)], &[(1, 57)]),
            hand(&[(2, 60), (3, 60)], &[]),
            hand(&[(0, 60), (6, 62), (255, 64)], &[]),
            // Off the keyboard, in part then whole.
            hand(&[(1, 95), (5, 102)], &[(2, 96)]),
            hand(&[(1, 0), (5, 255)], &[(2, 20)]),
            // The two ends of it, and the wrong way round.
            hand(&[(1, 36), (5, 95)], &[]),
            hand(&[(1, 95), (3, 60), (5, 36)], &[]),
        ];
        let mut poses = Poses::default();
        for board in &boards {
            for moment in &odd {
                let Some(pose) = poses.at(moment, board) else {
                    continue;
                };
                let frame = still(shown(&pose));
                let points = pose.line.iter().chain(&pose.tips).flatten();
                let mut all = points.chain(&frame.bracket).chain([&frame.wrist]);
                assert!(all.all(|v| v.is_finite()), "{moment:?} on {board:?}");
            }
        }
        let on = |moment: &Moment| Poses::default().at(moment, &board(TALL[0]));
        assert_eq!(on(&odd[0]), None, "no key");
        assert_eq!(on(&odd[4]), None, "no finger");
        assert_eq!(on(&odd[6]), None, "off the keyboard");
        let numbers = |moment: &Moment| fingers(&still(shown(&on(moment).unwrap())));
        assert_eq!(numbers(&odd[1]), [3]);
        assert!(numbers(&odd[2]).contains(&2));
        assert_eq!(numbers(&odd[3]), [2]);
        assert_eq!(numbers(&odd[5]), [1]);
        for size in [[0., 0.], [f32::NAN, 60.]] {
            assert_eq!(Poses::default().at(&octave(), &board(size)), None);
        }
    }

    #[test]
    fn the_numbers_sit_on_the_right_keys() {
        numbers_on_their_keys(&places());
    }

    /// The left hand on D over F sharp, whose fourth finger lies on a G, between two black keys and a
    /// finger on one of them.
    fn beside_black(plays: &[(u8, u8)]) -> Moment {
        let place = [(1, 62), (2, 59), (3, 57), (4, 55), (5, 54)];
        Moment {
            presses: plays.iter().map(press(true)).collect(),
            ..moment(Hand::Left, &[], &place)
        }
    }

    #[test]
    fn a_hand_only_placed_has_its_numbers_on_their_keys() {
        numbers_on_their_keys(&[("only placed", beside_black(&[]))]);
    }

    #[test]
    fn a_finger_that_plays_beside_a_black_key_has_its_number_on_its_own() {
        let fourth = beside_black(&[(4, 55)]);
        numbers_on_their_keys(&[("the fourth finger plays", fourth.clone())]);
        let frame = still(shown(&pose(&fourth, &board(TALL[0]))));
        assert!(fingers(&frame).contains(&4));
    }

    fn numbers_on_their_keys(moments: &[(&str, Moment)]) {
        for board in boards() {
            for (name, moment) in moments {
                let pose = pose(moment, &board);
                for number in still(shown(&pose)).numbers {
                    let [x, y] = number.at;
                    let under = |key: &u8| {
                        let (left, width) = board.keyboard.place(*key);
                        let x = (x - board.left) / board.white - left;
                        let tall = if is_black(*key) {
                            board.black_tall
                        } else {
                            board.tall
                        };
                        (0. ..width).contains(&x) && (0. ..tall).contains(&y)
                    };
                    let (blacks, whites): (Vec<u8>, Vec<u8>) =
                        board.keyboard.keys().partition(|key| is_black(*key));
                    let key = blacks.iter().chain(&whites).copied().find(under);
                    let expected = moment.place[usize::from(number.finger) - 1];
                    assert_eq!(key, expected, "{name}, {number:?} on {board:?}");
                }
            }
        }
    }

    /// The points before two lines of the outline that cross.
    fn crossings(line: &[[f32; 2]]) -> Vec<(usize, usize)> {
        let turn = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
            let [a, b, c] = [a, b, c].map(|p| p.map(f64::from));
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };
        let mut found = Vec::new();
        for (i, ab) in line.windows(2).enumerate() {
            for (j, cd) in line.windows(2).enumerate().skip(i + 2) {
                let (a, b, c, d) = (ab[0], ab[1], cd[0], cd[1]);
                if turn(a, b, c) * turn(a, b, d) < 0. && turn(c, d, a) * turn(c, d, b) < 0. {
                    found.push((i, j));
                }
            }
        }
        found
    }

    #[test]
    fn the_outline_does_not_cross_itself() {
        for (name, pose, (at_rest, ..)) in approved() {
            let found = crossings(&pose.line);
            if *at_rest {
                assert!(found.is_empty(), "{name}: {found:?}");
            }
            // Two long fingers on touching keys overlap, as the approved drawing's do: from the end
            // of one to the end of the next, and nothing else.
            let fingers = [220..=330, 330..=440, 440..=550];
            let overlap = |(i, j): &(usize, usize)| {
                fingers.iter().any(|two| two.contains(i) && two.contains(j))
            };
            assert!(
                !pose.holds() || found.iter().all(overlap),
                "{name}: {found:?}"
            );
        }
    }

    #[test]
    fn narrower_keys_have_the_same_hand_smaller() {
        for (name, moment) in places() {
            let whole = board(TALL[0]);
            let half = Board {
                white: whole.white / 2.,
                ..board(TALL[0].map(|tall| tall / 2.))
            };
            let (whole, half) = (pose(&moment, &whole), pose(&moment, &half));
            for (a, b) in whole.line.iter().zip(&half.line) {
                assert!(near(*a, b.map(|v| v * 2.), 0.01), "{name}: {a:?}, {b:?}");
            }
            assert_eq!(whole.holds, half.holds, "{name}");
        }
    }

    #[test]
    fn the_keys_are_where_the_falling_notes_draw_them() {
        for width in [560., 1_100., 1_905.] {
            let layout = Layout::new(Keyboard::fit(48, 71), width, 500.);
            let board = Board {
                keyboard: layout.keyboard,
                left: layout.left,
                white: layout.key(60).1,
                ..board(TALL[0])
            };
            for key in board.keyboard.keys() {
                let (left, wide) = layout.key(key);
                let middle = board.middle(key).unwrap();
                assert!(
                    (middle - (left + wide / 2.)).abs() <= 0.5,
                    "key {key}: {middle}, not {left} and half of {wide}"
                );
            }
        }
    }

    #[test]
    fn a_pose_costs_little() {
        let mut longest = Duration::ZERO;
        let start = Instant::now();
        for (_, moment) in places() {
            for tall in TALL {
                let start = Instant::now();
                pose(&moment, &board(tall));
                longest = longest.max(start.elapsed());
            }
        }
        let mean = start.elapsed() / APPROVED.len() as u32;
        let board = board(TALL[0]);
        let start = Instant::now();
        let rest = pose(&five_neighbours(), &board);
        let at_rest = start.elapsed();
        let wide = pose(&octave(), &board);
        let start = Instant::now();
        for _ in 0..100 {
            std::hint::black_box(between(shown(&rest), shown(&wide), 0.3));
        }
        let slide = start.elapsed() / 100;
        let said = format!(
            "a pose: {mean:?}, {longest:?} at most, {at_rest:?} at rest; a frame of a slide: {slide:?}"
        );
        // Straight to the output: a test's own is kept from it.
        let mut out = std::io::stderr();
        writeln!(out, "{said}").unwrap();
        // Not optimised, on a machine that does other things.
        assert!(mean < Duration::from_millis(MOST_MS), "{said}");
    }

    const MOST_MS: u64 = 0;
}
