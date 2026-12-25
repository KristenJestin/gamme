//! The fingers suggested on the score (`fingering.rs`), over the notes it writes none on: a small number
//! in its hand's ink, in the letters of the window, where the score's own are in its serif and its ink.
//!
//! - **They touch nothing**: each is put where the page has no ink, read from the page itself drawn once
//!   small, so slurs, ledger lines, the fingers written and all else it holds keep their room. One that
//!   finds none near its note is left out.
//! - **The right hand's are over its staff, the left hand's under it**, on the other side when there is no
//!   room there; those of a chord one over the other, the highest note's on top, or some over the staff and
//!   the others under it, all of them or none.
//! - **They belong to their system**: what is between two is shared where the most numbers have room, and
//!   none is on the title's lines.
//! - **A finger written says it all**: its note has no other, nor have those of a chord whose written
//!   fingers could not be told apart (`engraver.rs`). Beside a written one, the others of its chord are only
//!   where they still read in the order of the notes.
//!
//! They are placed once a piece, off the main thread, then drawn into the images of its pages
//! (`raster.rs`): a frame does nothing for them.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::Rgba;
use resvg::{tiny_skia, usvg};

use crate::fingering::{Finger, Fingering};
use crate::raster;
use crate::score::{Area, Placed, Score};
use crate::timeline::{Hand, Timeline};

// In the spaces of a staff, from one line to the next.

/// The size of the letters, how high a figure is, how wide the widest, and from one to the next of a
/// chord.
const SIZE: f32 = 1.65;
const HIGH: f32 = SIZE * 0.742;
const WIDE: f32 = SIZE * 0.553;
const LINE: f32 = 1.45;
/// What is kept free around each.
const CLEAR: f32 = 0.2;
/// How near its staff or its note a number is, how far at most, and the step between two tries.
const NEAR: f32 = 0.4;
const FAR: f32 = 4.;
const STEP: f32 = 0.25;
/// What is kept free on this side of where the next system has its own, or of what is printed there.
const APART: f32 = 0.3;
const UNDER_TITLE: f32 = 0.7;
/// Two things this near across the page are at the same moment.
const SAME: f32 = 0.8;

/// How many pixels a space is on the page read for its ink, and how many pages are read at once.
const FINE: f32 = 8.;
const AT_ONCE: usize = 4;

/// Notes this near, in ms, are struck together (`fingering.rs`'s).
const TOGETHER_MS: f64 = 15.;
/// Those of a rolled chord are one over the other, and this near.
const ROLLED_MS: f64 = 300.;

/// The figures 1 to 5 of Geist Medium (SIL Open Font License), the window's letters, as outlines: the
/// tree of a page takes no font from the window. A thousand units to the size, the foot at 0.
const FIGURES: [&str; 5] = [
    "M189 0L189 -506L39 -506L39 -593L100 -593Q161 -593 186.5 -618Q212 -643 212 -710L297 -710L297 0L189 0Z",
    "M59 0Q59 -80 83 -143Q107 -206 165 -260Q223 -314 325 -368Q374 -393 403.5 -414Q433 -435 446 -458.5Q459 -482 459 -515Q459 -565 427 -596Q395 -627 331 -627Q263 -627 223.5 -590.5Q184 -554 174 -486L62 -493Q74 -601 143 -663.5Q212 -726 331 -726Q445 -726 508 -668Q571 -610 571 -517Q571 -463 553 -424Q535 -385 493 -351.5Q451 -318 379 -280Q287 -231 240 -183Q193 -135 190 -99L571 -99L571 0L59 0Z",
    "M309 16Q186 16 119.5 -41Q53 -98 48 -191L159 -197Q165 -136 205.5 -109.5Q246 -83 309 -83Q351 -83 386.5 -94.5Q422 -106 443.5 -132.5Q465 -159 465 -202Q465 -266 422 -296.5Q379 -327 308 -327L249 -327L249 -421L308 -421Q365 -421 403 -444.5Q441 -468 441 -524Q441 -574 408.5 -600.5Q376 -627 311 -627Q246 -627 213.5 -602Q181 -577 175 -534L64 -540Q74 -623 137.5 -674.5Q201 -726 311 -726Q425 -726 489 -673.5Q553 -621 553 -532Q553 -418 430 -380Q499 -361 538 -313.5Q577 -266 577 -198Q577 -131 543.5 -83Q510 -35 449.5 -9.5Q389 16 309 16Z",
    "M386 0L386 -148L28 -148L28 -240L373 -710L494 -710L494 -246L581 -246L581 -148L494 -148L494 0L386 0ZM151 -246L386 -246L386 -560L151 -246Z",
    "M319 16Q201 16 133.5 -40Q66 -96 59 -187L170 -194Q178 -138 217.5 -110.5Q257 -83 319 -83Q389 -83 429.5 -122Q470 -161 470 -231Q470 -300 429.5 -340.5Q389 -381 318 -381Q270 -381 233.5 -360.5Q197 -340 181 -306L69 -306L117 -710L533 -710L533 -611L213 -611L188 -414Q215 -443 255.5 -458Q296 -473 343 -473Q415 -473 468.5 -441.5Q522 -410 552 -355.5Q582 -301 582 -231Q582 -157 548.5 -101.5Q515 -46 456 -15Q397 16 319 16Z",
];
/// The top and the foot of the tallest of them, and the left and the right edge of each.
const TOP: f32 = -726.;
const FOOT: f32 = 16.;
const EDGES: [(f32, f32); 5] = [
    (39., 297.),
    (59., 571.),
    (48., 577.),
    (28., 581.),
    (59., 582.),
];

/// A finger suggested, where it is on its page, in the page's units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Number {
    /// 1 (the thumb) to 5.
    pub finger: u8,
    pub hand: Hand,
    pub area: Area,
}

/// A system, and how far up and down the numbers of each hand (the right, the left) go.
#[derive(Clone, Copy, Debug)]
struct System {
    page: usize,
    /// Its box, as a measure's ([`crate::score::Measure::area`]).
    top: f32,
    bottom: f32,
    /// Where a number of its own may be.
    from: f32,
    to: f32,
    reach: [(f32, f32); 2],
}

/// The hands whose fingers are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hands {
    pub right: bool,
    pub left: bool,
}

impl Hands {
    pub fn any(self) -> bool {
        self.right || self.left
    }

    fn has(self, hand: Hand) -> bool {
        match hand {
            _ if broken("hands") => true,
            Hand::Right => self.right,
            Hand::Left => self.left,
        }
    }
}

/// Never merged: whether two looks alike are taken for others, by turns, so that the drawing ends.
fn again() -> bool {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static TURN: AtomicUsize = AtomicUsize::new(0);
    broken("again") && TURN.fetch_add(1, Ordering::Relaxed) / 40 % 2 == 0
}

/// Never merged.
pub fn broken(rule: &str) -> bool {
    std::env::var("GAMME_BREAK").is_ok_and(|it| it == rule)
}

fn side_of(hand: Hand) -> usize {
    match hand {
        Hand::Right => 0,
        Hand::Left => 1,
    }
}

/// The fingers suggested on a score.
#[derive(Debug, Default)]
pub struct Numbers {
    /// By page.
    pages: Vec<Vec<Number>>,
    systems: Vec<System>,
    /// How many found no room.
    pub left_out: usize,
    /// From one line of a staff to the next, in the pages' units.
    space: f32,
}

/// Notes a hand strikes together on a staff.
struct Column {
    page: usize,
    hand: Hand,
    part: u16,
    on_ms: f64,
    /// Its middle, across the page.
    x: f32,
    /// Its heads, with the staff they are on when that is known.
    top: f32,
    bottom: f32,
    /// By key, each once.
    notes: Vec<(u8, Option<Finger>)>,
}

impl Column {
    fn is_written(&self) -> bool {
        let mut fingers = self.notes.iter().map(|(_, finger)| finger);
        fingers.any(|finger| matches!(finger, Some(Finger::Written(_))))
    }
}

fn middle(area: Area) -> f32 {
    (area.left + area.right) / 2.
}

/// The notes of `timeline` as they are on the page, once each: a repeat plays the same ones again.
fn columns(score: &Score, timeline: &Timeline, fingering: &Fingering, space: f32) -> Vec<Column> {
    let mut known = HashSet::new();
    let mut columns: Vec<Column> = Vec::new();
    for (index, note) in timeline.notes().iter().enumerate() {
        let Some(id) = timeline.element(note) else {
            continue;
        };
        let Some(head) = score
            .head(id)
            .filter(|_| known.insert(id) || broken("repeat"))
        else {
            continue;
        };
        let (x, a) = (middle(head.area), head.area);
        let y = (a.top + a.bottom) / 2.;
        // Its staff's lines, from its place on it: four spaces, a step half of one.
        let place = score.reading(id).and_then(|read| read.place);
        let foot = place.map(|place| y + f32::from(place) * space / 2.);
        let top = foot.map_or(a.top, |foot| a.top.min(foot - 4. * space));
        let bottom = foot.map_or(a.bottom, |foot| a.bottom.max(foot));
        let of = (note.key, fingering.finger(index));
        let mut before = columns.iter_mut().rev().take(8);
        let with = before.find(|it| {
            let (far, late) = ((it.x - x).abs() / space, (it.on_ms - note.on_ms).abs());
            let beside = late <= TOGETHER_MS && far < 1.6;
            let over = late <= ROLLED_MS && far < 0.3;
            (it.page, it.hand, it.part) == (head.page, note.hand, note.part) && (beside || over)
        });
        match with {
            Some(column) => {
                column.top = column.top.min(top);
                column.bottom = column.bottom.max(bottom);
                match column.notes.iter_mut().find(|(key, _)| *key == note.key) {
                    // Two voices on a key: what is written on one is for both.
                    Some(same) if matches!(of.1, Some(Finger::Written(_))) => *same = of,
                    Some(_) => {}
                    None => column.notes.push(of),
                }
            }
            None => columns.push(Column {
                page: head.page,
                hand: note.hand,
                part: note.part,
                on_ms: note.on_ms,
                x,
                top,
                bottom,
                notes: vec![of],
            }),
        }
    }
    columns
}

/// Which side of its staff a number is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Over,
    Under,
}

/// The fingers to put together on one side of `column`, the highest note's first, and the sides to try.
fn stacks(column: &Column) -> Vec<(Vec<u8>, Vec<Side>)> {
    let mut notes = column.notes.clone();
    notes.sort_by_key(|(key, _)| std::cmp::Reverse(*key));
    if broken("order") {
        notes.reverse();
    }
    let suggested = |notes: &[(u8, Option<Finger>)]| -> Vec<u8> {
        let of = notes.iter().filter_map(|(_, finger)| match finger {
            Some(Finger::Suggested(finger)) => Some(*finger),
            Some(Finger::Written(finger)) if broken("written") => Some(*finger),
            _ => None,
        });
        of.collect()
    };
    let written = |it: &(u8, Option<Finger>)| {
        matches!(it.1, Some(Finger::Written(_))) && !broken("written") && !broken("beside")
    };
    let first = notes.iter().position(written);
    let last = notes.iter().rposition(written);
    let stacks = match first.zip(last) {
        None => {
            let sides = match column.hand {
                _ if broken("sides") => match column.hand {
                    Hand::Left => vec![Side::Over, Side::Under],
                    Hand::Right => vec![Side::Under, Side::Over],
                },
                Hand::Right => vec![Side::Over, Side::Under],
                Hand::Left => vec![Side::Under, Side::Over],
            };
            vec![(suggested(&notes), sides)]
        }
        // Whichever side the written ones are on, the others are past them, in the order of the notes.
        Some((first, last)) => vec![
            (suggested(&notes[..first]), vec![Side::Over]),
            (suggested(&notes[last + 1..]), vec![Side::Under]),
        ],
    };
    let some = stacks
        .into_iter()
        .filter(|(fingers, _)| !fingers.is_empty());
    some.collect()
}

/// Where a page has ink, on a grid of small squares.
struct Ink {
    wide: usize,
    high: usize,
    /// Squares for a unit of the page.
    scale: f32,
    there: Vec<bool>,
}

impl Ink {
    fn of(tree: &usvg::Tree, space: f32) -> Option<Self> {
        let size = tree.size();
        // A page however tall is read, coarser if it must.
        let most = (64e6 / (size.width() * size.height())).sqrt();
        let scale = (FINE / space).min(most);
        let device = |units: f32| (units * scale).ceil().max(1.) as u32;
        let (wide, high) = (device(size.width()), device(size.height()));
        let mut pixmap = tiny_skia::Pixmap::new(wide, high)?;
        let place = tiny_skia::Transform::from_scale(scale, scale);
        resvg::render(tree, place, &mut pixmap.as_mut());
        let there = pixmap.pixels().iter().map(|it| it.alpha() > 8).collect();
        Some(Self {
            wide: wide as usize,
            high: high as usize,
            scale,
            there,
        })
    }

    /// The columns and the rows of `area`; none when a part of it is off the page.
    fn squares(&self, area: Area) -> Option<(Range<usize>, Range<usize>)> {
        let [left, top] = [area.left, area.top].map(|at| (at * self.scale).floor());
        let [right, bottom] = [area.right, area.bottom].map(|at| (at * self.scale).ceil());
        let within =
            left >= 0. && top >= 0. && right <= self.wide as f32 && bottom <= self.high as f32;
        within.then_some((left as usize..right as usize, top as usize..bottom as usize))
    }

    fn is_free(&self, area: Area) -> bool {
        broken("ink")
            || self.squares(area).is_some_and(|(columns, mut rows)| {
                rows.all(|y| {
                    let row = &self.there[y * self.wide..][..self.wide];
                    !row[columns.clone()].contains(&true)
                })
            })
    }

    fn take(&mut self, area: Area) {
        if let Some((columns, rows)) = self.squares(area).filter(|_| !broken("take")) {
            for y in rows {
                self.there[y * self.wide..][..self.wide][columns.clone()].fill(true);
            }
        }
    }

    /// The nearest row with ink over `y`, and under it: the page's edges when there is none.
    fn rows_around(&self, y: f32) -> (f32, f32) {
        let at = ((y * self.scale).max(0.) as usize).min(self.high);
        let inked = |row: &usize| self.there[row * self.wide..][..self.wide].contains(&true);
        let over = (0..at).rev().find(inked).map_or(0, |row| row + 1);
        let under = (at..self.high).find(inked).unwrap_or(self.high);
        (over as f32 / self.scale, under as f32 / self.scale)
    }
}

/// The systems of `page`, from the top, with where each may have its numbers: what is between two is
/// still both's ([`share`]).
fn systems(score: &Score, page: usize, ink: &Ink, space: f32) -> Vec<System> {
    let measures = score.measures().iter().filter(|it| it.page == page);
    let mut boxes: Vec<(f32, f32)> = measures.map(|it| (it.area.top, it.area.bottom)).collect();
    boxes.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
    boxes.dedup();
    let system = |at: usize| {
        let (top, bottom) = boxes[at];
        // Its own lines go a hair past its box.
        let from = match at.checked_sub(1) {
            Some(before) => boxes[before].1 + APART * space,
            None => ink.rows_around(top - APART * space).0 + UNDER_TITLE * space,
        };
        let to = match boxes.get(at + 1) {
            Some(next) => next.0 - APART * space,
            None => ink.rows_around(bottom + APART * space).1 - UNDER_TITLE * space,
        };
        System {
            page,
            top,
            bottom,
            from: from.min(top),
            to: to.max(bottom),
            reach: [(top, bottom); 2],
        }
    };
    (0..boxes.len()).map(system).collect()
}

/// Where a stack of `count` numbers of `column` goes on `side`, where nothing is: the box of all of them.
fn room(
    column: &Column,
    count: usize,
    side: Side,
    system: &System,
    ink: &Ink,
    space: f32,
) -> Option<Area> {
    let high = (HIGH + (count - 1) as f32 * LINE) * space;
    let tries = (FAR / STEP) as usize;
    (0..=tries).find_map(|at| {
        let away = (NEAR + at as f32 * STEP) * space;
        let top = match side {
            Side::Over => column.top - away - high,
            Side::Under => column.bottom + away,
        };
        let area = Area {
            left: column.x - WIDE * space / 2.,
            right: column.x + WIDE * space / 2.,
            top,
            bottom: top + high,
        };
        let within = broken("system") || area.top >= system.from && area.bottom <= system.to;
        (within && ink.is_free(around(area, CLEAR * space))).then_some(area)
    })
}

/// Shares what is between the systems `above` and `below` where the most numbers have their room: the
/// feet of those `under` the first and the tops of those `over` the second, each with how many it is.
fn share(
    (above, below): (&mut System, &mut System),
    under: &[(f32, usize)],
    over: &[(f32, usize)],
    space: f32,
) {
    /// For the roundings, in the page's units.
    const HAIR: f32 = 0.01;
    let apart = APART * space;
    let middle = (above.bottom + below.top) / 2.;
    let has = |at: f32| -> usize {
        let under = under.iter().filter(|(foot, _)| *foot <= at - apart + HAIR);
        let over = over.iter().filter(|(top, _)| *top >= at + apart - HAIR);
        under.chain(over).map(|(_, count)| count).sum()
    };
    let feet = under.iter().map(|(foot, _)| foot + apart);
    let tops = over.iter().map(|(top, _)| top - apart);
    let between = |at: &f32| (above.bottom..=below.top).contains(at);
    let mut best = (has(middle), middle);
    for at in feet
        .chain(tops)
        .filter(between)
        .filter(|_| !broken("share"))
    {
        let (count, far) = (has(at), (at - middle).abs());
        if count > best.0 || (count == best.0 && far < (best.1 - middle).abs()) {
            best = (count, at);
        }
    }
    above.to = (best.1 - apart + HAIR).max(above.bottom);
    below.from = (best.1 + apart - HAIR).min(below.top);
}

/// `area`, `by` larger on each side.
fn around(area: Area, by: f32) -> Area {
    Area {
        left: area.left - by,
        top: area.top - by,
        right: area.right + by,
        bottom: area.bottom + by,
    }
}

impl Numbers {
    /// The fingers `fingering` suggests for `timeline`, placed on `score`, its engraving. Off the main
    /// thread: each page is drawn once, small.
    pub fn of(score: &Score, timeline: &Timeline, fingering: &Fingering) -> Self {
        let heads = timeline.notes().iter();
        let heads = heads.filter_map(|note| score.head(timeline.element(note)?));
        let mut high: Vec<f32> = heads.map(|head| head.area.height()).collect();
        high.sort_by(f32::total_cmp);
        // A head is as high as a space.
        let Some(&space) = high.get(high.len() / 2).filter(|high| **high > 0.) else {
            return Self::default();
        };
        let columns = columns(score, timeline, fingering, space);
        let all: Vec<usize> = (0..score.pages().len()).collect();
        let mut placed = Vec::with_capacity(all.len());
        for some in all.chunks(AT_ONCE) {
            std::thread::scope(|scope| {
                let columns = &columns;
                let pages: Vec<_> = some
                    .iter()
                    .map(|&page| scope.spawn(move || place(score, page, columns, space)))
                    .collect();
                let pages = pages.into_iter();
                placed.extend(pages.map(|page| page.join().expect("numbers are placed")));
            });
        }
        let mut all = Self {
            space,
            ..Self::default()
        };
        for (numbers, systems, left_out) in placed {
            all.pages.push(numbers);
            all.systems.extend(systems);
            all.left_out += left_out;
        }
        all
    }

    /// How many there are.
    pub fn count(&self) -> usize {
        self.pages.iter().map(Vec::len).sum()
    }

    /// Those of `page`.
    #[cfg(test)]
    pub fn on(&self, page: usize) -> &[Number] {
        &self.pages[page]
    }

    /// How far up and down the system of `page` from `top` to `bottom` goes with the numbers of `hands`.
    pub fn span(&self, page: usize, (top, bottom): (f32, f32), hands: Hands) -> (f32, f32) {
        let same = |it: &&System| (it.page, it.top, it.bottom) == (page, top, bottom);
        let system = self.systems.iter().find(same);
        system.map_or((top, bottom), |it| it.span(hands))
    }

    /// How far past the numbers of a system nothing of the next one is, in the pages' units.
    pub fn beyond(&self) -> f32 {
        CLEAR * self.space
    }

    /// The height of the tallest system with the numbers of `hands`, for a page one wide.
    pub fn tallest(&self, score: &Score, hands: Hands) -> f32 {
        let high = self.systems.iter().map(|it| {
            let (top, bottom) = it.span(hands);
            (bottom - top) / score.page_size(it.page).0
        });
        high.fold(0., f32::max)
    }
}

impl System {
    fn span(&self, hands: Hands) -> (f32, f32) {
        let shown = [Hand::Right, Hand::Left].into_iter();
        let reach = shown.filter(|hand| hands.has(*hand));
        reach.fold((self.top, self.bottom), |(top, bottom), hand| {
            let (up, down) = self.reach[side_of(hand)];
            (top.min(up), bottom.max(down))
        })
    }
}

/// The numbers of `page`, its systems, and how many numbers found no room.
fn place(
    score: &Score,
    page: usize,
    columns: &[Column],
    space: f32,
) -> (Vec<Number>, Vec<System>, usize) {
    let Some(mut ink) = Ink::of(&score.pages()[page], space) else {
        return Default::default();
    };
    let mut systems = systems(score, page, &ink, space);
    let system_of = |y: f32, systems: &[System]| {
        systems
            .iter()
            .position(|it| (it.top..=it.bottom).contains(&y))
    };
    let y = |area: Area| (area.top + area.bottom) / 2.;
    let mut here: Vec<(&Column, usize)> = columns
        .iter()
        .filter(|column| column.page == page)
        .filter_map(|it| Some((it, system_of((it.top + it.bottom) / 2., &systems)?)))
        .collect();
    let printed = score.printed_fingers().iter();
    let printed: Vec<(f32, usize)> = printed
        .filter(|at| at.page == page)
        .filter_map(|at: &Placed| Some((middle(at.area), system_of(y(at.area), &systems)?)))
        .collect();
    let same = |a: (f32, usize), b: (f32, usize)| a.1 == b.1 && (a.0 - b.0).abs() < SAME * space;
    // A finger is printed there, and it is not known on which note.
    let read: Vec<(f32, usize)> = here
        .iter()
        .filter(|(column, _)| column.is_written())
        .map(|(column, system)| (column.x, *system))
        .collect();
    here.retain(|(column, system)| {
        let at = (column.x, *system);
        broken("doubled")
            || !printed.iter().any(|it| same(*it, at))
            || read.iter().any(|it| same(*it, at))
    });
    let stacks = here.iter().flat_map(|&(column, system)| {
        let stacks = stacks(column).into_iter();
        stacks.map(move |(fingers, sides)| (column, system, fingers, sides))
    });
    let mut left: Vec<_> = stacks.collect();
    // What each would take on its own side, by system.
    let mut wants = vec![(Vec::new(), Vec::new()); systems.len()];
    for (column, system, fingers, sides) in &left {
        let (over, under) = &mut wants[*system];
        let count = fingers.len();
        match room(column, count, sides[0], &systems[*system], &ink, space) {
            Some(area) if sides[0] == Side::Over => over.push((area.top, count)),
            Some(area) => under.push((area.bottom, count)),
            None => {}
        }
    }
    for below in 1..systems.len() {
        let (first, second) = systems.split_at_mut(below);
        let two = (&mut first[below - 1], &mut second[0]);
        share(two, &wants[below - 1].1, &wants[below].0, space);
    }
    let mut numbers = Vec::new();
    let mut put =
        |column: &Column, system: &mut System, fingers: &[u8], area: Area, ink: &mut Ink| {
            ink.take(area);
            let reach = &mut system.reach[side_of(column.hand)];
            *reach = (reach.0.min(area.top), reach.1.max(area.bottom));
            numbers.extend(fingers.iter().enumerate().map(|(at, &finger)| {
                let top = area.top + at as f32 * LINE * space;
                let bottom = top + HIGH * space;
                Number {
                    finger,
                    hand: column.hand,
                    area: Area {
                        top,
                        bottom,
                        ..area
                    },
                }
            }));
        };
    // Each on its own side first: one on the other takes only what is left there.
    for side in 0..2 {
        left.retain(|(column, system, fingers, sides)| {
            let Some(&side) = sides.get(side) else {
                return true;
            };
            let system = &mut systems[*system];
            let Some(area) = room(column, fingers.len(), side, system, &ink, space) else {
                return true;
            };
            put(column, system, fingers, area, &mut ink);
            false
        });
    }
    // Then a chord on both, its highest notes over the staff: in the order of its notes still.
    left.retain(|(column, system, fingers, sides)| {
        let system = &mut systems[*system];
        let mut parts: Vec<usize> = match sides.len() {
            2 => (1..fingers.len()).collect(),
            _ => Vec::new(),
        };
        // The most on the hand's own side.
        if column.hand == Hand::Right {
            parts.reverse();
        }
        let found = parts.into_iter().find_map(|part| {
            let (over, under) = (part, fingers.len() - part);
            let over = room(column, over, Side::Over, system, &ink, space)?;
            let under = room(column, under, Side::Under, system, &ink, space)?;
            Some((part, over, under))
        });
        let Some((part, over, under)) = found else {
            return true;
        };
        put(column, system, &fingers[..part], over, &mut ink);
        put(column, system, &fingers[part..], under, &mut ink);
        false
    });
    let without = left.iter().map(|(_, _, fingers, _)| fingers.len()).sum();
    (numbers, systems, without)
}

/// The numbers of the hands shown, each hand in its ink: what the pages are drawn with.
#[derive(Clone, Debug)]
pub struct Shown {
    pub numbers: Arc<Numbers>,
    pub hands: Hands,
    /// The right hand's, and the left hand's.
    pub inks: [Rgba; 2],
}

impl PartialEq for Shown {
    fn eq(&self, other: &Self) -> bool {
        !again()
            && Arc::ptr_eq(&self.numbers, &other.numbers)
            && (self.hands, self.inks) == (other.hands, other.inks)
    }
}

impl Shown {
    /// Draws those of `page` into its image, `scale` pixels for a unit of the page.
    pub fn draw(&self, page: usize, scale: f32, on: &mut image::RgbaImage) {
        let Some(numbers) = self.numbers.pages.get(page) else {
            return;
        };
        // From the outlines' units.
        let k = SIZE * self.numbers.space * scale / 1000.;
        let figures: Vec<_> = (0..FIGURES.len()).map(|at| figure(at, k)).collect();
        for number in numbers.iter().filter(|it| self.hands.has(it.hand)) {
            let at = usize::from(number.finger).wrapping_sub(1);
            let Some(Some(figure)) = figures.get(at) else {
                continue;
            };
            let [b, g, r] = raster::bgr(self.inks[side_of(number.hand)]);
            let (from, to) = EDGES[at];
            let left = (middle(number.area) * scale - (to - from) * k / 2.).round() as i64;
            let top = (number.area.top * scale).round() as i64;
            for (index, pixel) in figure.pixels().iter().enumerate() {
                let index = index as i64;
                let wide = i64::from(figure.width());
                let (x, y) = (left + index % wide, top + index / wide);
                let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y)) else {
                    continue;
                };
                if pixel.alpha() > 0
                    && let Some(there) = on.get_pixel_mut_checked(x, y)
                    // The page's own ink stays as it is, whatever is asked for.
                    && there.0[3] == 0
                {
                    there.0 = [b, g, r, pixel.alpha()];
                }
            }
        }
    }
}

/// What the figure at `at` in [`FIGURES`] covers, `k` pixels for a unit of its outline, from its left
/// edge and the top of the tallest.
fn figure(at: usize, k: f32) -> Option<tiny_skia::Pixmap> {
    let (left, right) = EDGES[at];
    let device = |units: f32| (units * k).ceil().max(1.) as u32;
    let mut pixmap = tiny_skia::Pixmap::new(device(right - left), device(FOOT - TOP))?;
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{}" height="{}"><path transform="translate({} {})" d="{}"/></svg>"#,
        right - left,
        FOOT - TOP,
        -left,
        -TOP,
        FIGURES[at],
    );
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).ok()?;
    let place = tiny_skia::Transform::from_scale(k, k);
    resvg::render(&tree, place, &mut pixmap.as_mut());
    Some(pixmap)
}

#[cfg(test)]
pub mod testing {
    use std::sync::Arc;

    use super::Numbers;
    use crate::engraver::Engraver;
    use crate::fingering::Fingering;
    use crate::piece_file::Kind;
    use crate::score::Score;
    use crate::timeline::Timeline;

    /// `score` engraved, its notes with the fingers it writes, and those suggested on it.
    pub fn numbered(kind: Kind, score: String) -> (Arc<Score>, Timeline, Numbers) {
        let folder = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(folder.path().join("gamme")));
        let engraved = engraver.engrave_score(kind, score).unwrap();
        let timeline = Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)
            .unwrap()
            .with_fingers(&engraved.fingers);
        let score = Score::place(engraved).unwrap();
        let numbers = Numbers::of(&score, &timeline, &Fingering::of(&timeline));
        (Arc::new(score), timeline, numbers)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::testing::numbered;
    use super::*;
    use crate::piece_file::{self, Kind};

    const BOTH: Hands = Hands {
        right: true,
        left: true,
    };
    const BLACK: Rgba = Rgba {
        r: 0.,
        g: 0.,
        b: 0.,
        a: 1.,
    };
    const RED: Rgba = Rgba { r: 1., ..BLACK };

    /// A note of a quarter on `staff`, `with` what else it holds.
    fn quarter(name: &str, octave: u8, staff: u8, with: &str) -> String {
        let (before, after) = with.split_once('|').unwrap_or(("", with));
        format!(
            "<note>{before}<pitch><step>{name}</step><octave>{octave}</octave></pitch>\
<duration>1</duration><voice>{staff}</voice><type>quarter</type><staff>{staff}</staff>{after}</note>"
        )
    }

    fn written(finger: u8) -> String {
        format!("<notations><technical><fingering>{finger}</fingering></technical></notations>")
    }

    /// Bars of four quarters for two hands, each hand's notes given.
    fn bars(bars: &[(String, String)]) -> String {
        let bars: String = bars
            .iter()
            .enumerate()
            .map(|(at, (right, left))| {
                let attributes = match at {
                    0 => {
                        "<attributes><divisions>1</divisions><time><beats>4</beats>\
<beat-type>4</beat-type></time><staves>2</staves><clef number=\"1\"><sign>G</sign><line>2</line></clef>\
<clef number=\"2\"><sign>F</sign><line>4</line></clef></attributes>"
                    }
                    _ => "",
                };
                format!(
                    "<measure number=\"{}\">{attributes}{right}<backup><duration>4</duration></backup>{left}</measure>",
                    at + 1
                )
            })
            .collect();
        format!(
            "<?xml version=\"1.0\"?><score-partwise version=\"4.0\"><part-list><score-part id=\"P1\">\
<part-name>Piano</part-name></score-part></part-list><part id=\"P1\">{bars}</part></score-partwise>"
        )
    }

    fn line(notes: [(&str, u8); 4], staff: u8) -> String {
        let notes = notes.iter();
        notes
            .map(|(name, octave)| quarter(name, *octave, staff, ""))
            .collect()
    }

    fn right_hand() -> String {
        line([("C", 5), ("D", 5), ("E", 5), ("F", 5)], 1)
    }

    fn left_hand() -> String {
        line([("C", 3), ("D", 3), ("E", 3), ("F", 3)], 2)
    }

    fn numbered_bars(of: &[(String, String)]) -> (Arc<Score>, Timeline, Numbers) {
        numbered(Kind::MusicXml, bars(of))
    }

    /// Every number, its fingers by hand, in the order of the page.
    fn said(numbers: &Numbers, hand: Hand) -> Vec<u8> {
        let all = numbers.pages.iter().flatten();
        let mut all: Vec<&Number> = all.filter(|it| it.hand == hand).collect();
        all.sort_by(|a, b| {
            let across = middle(a.area).total_cmp(&middle(b.area));
            across.then(a.area.top.total_cmp(&b.area.top))
        });
        all.iter().map(|it| it.finger).collect()
    }

    /// The published pieces and the fixtures: dense ones, with slurs, ledger lines, fingers.
    fn pieces() -> Vec<(String, Arc<Score>, Numbers)> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let names = [
            "pieces/scores/joplin-maple-leaf.mxl",
            "pieces/scores/debussy-clair-de-lune.mxl",
            "pieces/scores/schumann-melody.mxl",
            "pieces/scores/steps-and-chords.musicxml",
            "tests/fixtures/five-fingers.musicxml",
            "tests/fixtures/far-ledger-lines.musicxml",
            "tests/fixtures/stacked-fingers.musicxml",
        ];
        let read = |name: &str| {
            let bytes = std::fs::read(root.join(name)).unwrap();
            let (read, score) = piece_file::read_untrusted(name, &bytes).unwrap();
            let (score, _, numbers) = numbered(read.kind, String::from_utf8(score).unwrap());
            (name.to_owned(), score, numbers)
        };
        names.into_iter().map(read).collect()
    }

    #[test]
    fn the_right_hand_s_are_over_its_staff_and_the_left_hand_s_under() {
        let (score, timeline, numbers) = numbered_bars(&[(right_hand(), left_hand())]);
        assert_eq!(said(&numbers, Hand::Right).len(), 4);
        assert_eq!(said(&numbers, Hand::Left).len(), 4);
        for number in numbers.on(0) {
            let mut notes = timeline.notes().iter().filter(|it| it.hand == number.hand);
            let over = notes.find_map(|note| {
                let head = score.head(timeline.element(note)?)?.area;
                let near = (middle(head) - middle(number.area)).abs() < numbers.space / 2.;
                near.then_some(number.area.bottom < head.top)
            });
            assert_eq!(over, Some(number.hand == Hand::Right), "{number:?}");
        }
    }

    #[test]
    fn a_chord_has_its_numbers_one_over_the_other_as_its_notes_are() {
        let chord = quarter("C", 5, 1, "")
            + &quarter("E", 5, 1, "<chord/>|")
            + &quarter("G", 5, 1, "<chord/>|");
        let rest = line([("C", 5), ("D", 5), ("E", 5), ("F", 5)], 1);
        let rest = rest.split_once("</note>").unwrap().1.to_owned();
        let (.., numbers) = numbered_bars(&[(chord + &rest, left_hand())]);
        let said = said(&numbers, Hand::Right);
        assert_eq!(said.len(), 6, "{said:?}");
        assert!(said[0] > said[1] && said[1] > said[2], "{said:?}");
    }

    #[test]
    fn a_note_whose_finger_is_written_has_no_other() {
        let first = quarter("C", 5, 1, &written(1));
        let rest = right_hand().split_once("</note>").unwrap().1.to_owned();
        let (.., numbers) = numbered_bars(&[(first + &rest, left_hand())]);
        assert_eq!(said(&numbers, Hand::Right).len(), 3);
    }

    #[test]
    fn a_chord_with_a_finger_written_reads_in_the_order_of_its_notes() {
        let chord = quarter("C", 5, 1, "")
            + &quarter("E", 5, 1, &format!("<chord/>|{}", written(3)))
            + &quarter("G", 5, 1, "<chord/>|");
        let rest = right_hand().split_once("</note>").unwrap().1.to_owned();
        let (score, _, numbers) = numbered_bars(&[(chord + &rest, left_hand())]);
        let printed = score.printed_fingers()[0].area;
        let mut beside: Vec<&Number> = numbers.on(0).iter().collect();
        beside.retain(|it| (middle(it.area) - middle(printed)).abs() < numbers.space);
        beside.retain(|it| it.hand == Hand::Right);
        beside.sort_by(|a, b| a.area.top.total_cmp(&b.area.top));
        let [high, low] = beside[..] else {
            panic!("{beside:?}");
        };
        assert!(
            high.finger > 3 && high.area.bottom < printed.top,
            "{high:?}"
        );
        assert!(low.finger < 3 && low.area.top > printed.bottom, "{low:?}");
    }

    #[test]
    fn a_finger_printed_that_is_of_no_known_note_is_not_doubled() {
        // Two fingers for three notes: they are of none in particular.
        let two = "<notations><technical><fingering>5\n1</fingering></technical></notations>";
        let chord = quarter("C", 5, 1, "")
            + &quarter("E", 5, 1, "<chord/>|")
            + &quarter("G", 5, 1, &format!("<chord/>|{two}"));
        let rest = right_hand().split_once("</note>").unwrap().1.to_owned();
        let (score, timeline, numbers) = numbered_bars(&[(chord + &rest, left_hand())]);
        assert!(!score.printed_fingers().is_empty());
        let mut notes = timeline.notes().iter();
        assert!(notes.all(|note| timeline.finger(note).is_none()));
        assert_eq!(
            said(&numbers, Hand::Right).len(),
            3,
            "the three notes after it"
        );
    }

    #[test]
    fn a_note_a_repeat_plays_again_has_one_number() {
        let score = bars(&[(right_hand(), left_hand())]);
        let repeat =
            "<barline location=\"right\"><repeat direction=\"backward\"/></barline></measure>";
        let score = score.replace("</measure>", repeat);
        let (_, timeline, numbers) = numbered(Kind::MusicXml, score);
        assert_eq!(timeline.notes().len(), 16, "played twice");
        assert_eq!(numbers.on(0).len(), 8);
    }

    /// Each number is drawn where the page has nothing: every pixel it had is as it was.
    #[test]
    fn nothing_of_the_page_is_changed_nor_touched() {
        for (name, score, numbers) in pieces() {
            let count: usize = numbers.pages.iter().map(Vec::len).sum();
            // All of those of one are printed.
            assert!(count > 0 || name.contains("stacked"), "{name}");
            for (page, tree) in score.pages().iter().enumerate() {
                let scale = 2.;
                let width = (score.page_size(page).0 * scale) as u32;
                let before = raster::page(tree, width, BLACK);
                let bytes = before.as_bytes(0).unwrap();
                let wide = before.size(0).width.0 as usize;
                for number in numbers.on(page) {
                    let area = around(number.area, 0.1 * numbers.space);
                    let [left, right] = [area.left, area.right].map(|x| (x * scale) as usize);
                    let [top, bottom] = [area.top, area.bottom].map(|y| (y * scale) as usize);
                    for y in top..=bottom {
                        let row = (left..=right).map(|x| bytes[(y * wide + x) * 4 + 3]);
                        let most = row.max().unwrap();
                        assert!(most < 32, "{name}, page {page}: {number:?} over ink");
                    }
                }
            }
        }
    }

    #[test]
    fn no_number_touches_another() {
        for (name, _, numbers) in pieces() {
            for numbers in &numbers.pages {
                for (at, one) in numbers.iter().enumerate() {
                    for other in &numbers[at + 1..] {
                        let (a, b) = (one.area, other.area);
                        let apart = a.right <= b.left
                            || b.right <= a.left
                            || a.bottom <= b.top
                            || b.bottom <= a.top;
                        assert!(apart, "{name}: {one:?} {other:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_number_stays_on_its_side_of_the_next_system() {
        let mut most = 0;
        for (name, _, numbers) in pieces() {
            let systems = numbers.systems.windows(2);
            for two in systems.filter(|two| two[0].page == two[1].page) {
                let (_, foot) = two[0].span(BOTH);
                let (top, _) = two[1].span(BOTH);
                // Their boxes may meet, never the numbers past them.
                if foot > two[0].bottom || top < two[1].top {
                    most += 1;
                    let apart = APART * numbers.space;
                    assert!(foot + apart <= top + 0.1, "{name}: {two:?}");
                }
            }
        }
        assert!(most > 0, "some go past their system");
    }

    #[test]
    fn what_is_between_two_systems_goes_where_the_most_numbers_are() {
        let system = |top: f32, bottom: f32| System {
            page: 0,
            top,
            bottom,
            from: 0.,
            to: 300.,
            reach: [(top, bottom); 2],
        };
        let shared = |under: &[(f32, usize)], over: &[(f32, usize)]| {
            let (mut above, mut below) = (system(0., 100.), system(200., 300.));
            share((&mut above, &mut below), under, over, 10.);
            (above.to, below.from)
        };
        let (to, from) = shared(&[], &[]);
        assert!((to - 147.).abs() < 0.1, "half each: {to}");
        assert!((from - 153.).abs() < 0.1, "half each: {from}");
        let (to, from) = shared(&[(180., 3)], &[(170., 1)]);
        assert!(to >= 180. && from > to, "{to} {from}");
        let (to, from) = shared(&[(180., 1)], &[(120., 3)]);
        assert!(from <= 120. && from > to, "{to} {from}");
    }

    #[test]
    fn a_number_without_room_is_left_out() {
        let column = Column {
            page: 0,
            hand: Hand::Right,
            part: 0,
            on_ms: 0.,
            x: 50.,
            top: 60.,
            bottom: 100.,
            notes: Vec::new(),
        };
        let system = System {
            page: 0,
            top: 40.,
            bottom: 120.,
            from: 0.,
            to: 200.,
            reach: [(40., 120.); 2],
        };
        let mut ink = Ink {
            wide: 100,
            high: 200,
            scale: 1.,
            there: vec![false; 100 * 200],
        };
        let over = |ink: &Ink, system: &System| room(&column, 1, Side::Over, system, ink, 10.);
        let free = over(&ink, &system).unwrap();
        assert!(free.bottom < column.top);
        // Another system is just there.
        let low = System {
            from: 55.,
            ..system
        };
        assert_eq!(over(&ink, &low), None);
        // Something is all over what is near.
        let all = Area {
            left: 0.,
            right: 100.,
            top: 0.,
            bottom: 60.,
        };
        ink.take(all);
        assert_eq!(over(&ink, &system), None);
    }

    #[test]
    fn only_the_numbers_of_the_hands_shown_are_drawn_each_in_its_ink() {
        let (score, _, numbers) = numbered_bars(&[(right_hand(), left_hand())]);
        let numbers = Arc::new(numbers);
        let green = Rgba { g: 1., ..BLACK };
        let drawn = |right: bool, left: bool| {
            let shown = Shown {
                numbers: numbers.clone(),
                hands: Hands { right, left },
                inks: [RED, green],
            };
            let images = raster::pages(&score, &[0], 1_100, BLACK, &[], Some(&shown));
            let pixels = images[0].as_bytes(0).unwrap().chunks(4);
            let mut there = (false, false);
            for pixel in pixels.filter(|pixel| pixel[3] > 200) {
                there.0 |= pixel[..3] == [0, 0, 255];
                there.1 |= pixel[..3] == [0, 255, 0];
            }
            there
        };
        for (right, left) in [(true, true), (true, false), (false, true), (false, false)] {
            assert_eq!(drawn(right, left), (right, left));
        }
    }
}
