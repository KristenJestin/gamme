//! The falling notes: each note drops toward the key that plays it, its length how long it is
//! held, and reaches the keyboard at the moment it is due. Drawn at every frame in one canvas, in
//! plain shapes ([`Shape`]) on whole pixels of the window.
//!
//! The keys are never wider than 36 pixels: what is left of the width shows more of the piano around
//! the piece's octaves, and the taller the area, the more of the piece is seen ahead
//! ([`Layout::new`]).
//!
//! The right hand is the accent, the left the second colour; a note on a black key is darker. A
//! note is one rounded shape, a little lighter toward its top. A key sounds in its hand's colour
//! while the piece plays it, and in the hit colour while it is lit from outside ([`Lights`]: the
//! keys the player strikes); a key that sounds is pressed: its front edge is out of sight. The black
//! keys are the night's colour, or a slate where the night would melt into the ground above them.
//!
//! The finger the score writes on a note (§4.3 of `docs/design.md`) is a figure at its foot, the end
//! that reaches the key, in the ink that reads best on the note: larger where the note has room,
//! smaller where it has less. A note too short for it has it in the text's ink, just above itself in
//! its own column; where even that would touch another note, the finger is left to the score
//! ([`Layout::finger`]).
//!
//! A judgement (`flash.rs`) flashes in its grade's colour on the note it judged, while that note
//! is near the keys, and on its key, and its word rises over the key and fades: one word for the
//! notes of a chord judged alike.
//!
//! The notes may be weaker than whole ([`faded`], from the ladder's step: `aid.rs`), down to none:
//! fainter, their fingers with them, and shown later, never shorter. One that comes in is seen
//! through until it is there: it hides neither the line nor the note behind it. A note judged is
//! whole again as its judgement flashes. The rest is as it is with whole notes: the keyboard, the keys that
//! sound, the lines of the measures, the judgements.
//!
//! The hit effects (`effects.rs`) are drawn over them when they are chosen; off, as they are by
//! default, nothing here changes.

use std::sync::Arc;
use std::time::Instant;

use gpui_design_system::color::{TEXT_CONTRAST, contrast, hex, mix, readable};
use gpui_design_system::{Palette, Type as _};
use gpui_kit::*;

use crate::aid::{self, Shows};
use crate::effects::{self, Effects};
use crate::flash::{self, Flashes, Inks};
use crate::keyboard::{Keyboard, Lights, is_black};
use crate::meter;
use crate::theme;
use crate::timeline::{Hand, Note, Timeline};

/// How much of the piece the falling area shows ahead of now at least, in ms at its own tempo: what
/// a low one shows. The ladder's weaker notes come late against it at any height (`aid.rs`): how far
/// ahead they are seen is a step of the learning, not a matter of room.
pub const LOOKAHEAD_MS: f64 = 3_000.;

/// The most it shows, in a tall area.
const LOOKAHEAD_MOST_MS: f64 = 10_000.;

/// How many pixels a second of the piece takes, between the two: an eighth note of an easy piece
/// still has the room of its finger.
const SECOND_TALL: f64 = 75.;

/// The widest a white key is, in pixels: those of a whole piano on a wide window. The room left
/// shows more keys, never wider ones.
const WHITE_MOST: f32 = 36.;

/// The narrowest, in pixels.
const WHITE_LEAST: f32 = 4.;

/// How many times as high as wide a white key is, where the canvas has the height.
const KEY_TALL: f32 = 3.5;

/// How many pixels of the piece around the falling area count for where the fingers go: more than
/// a finger's plate and what is kept free around it.
const FINGER_REACH: f32 = 48.;

/// How high a key's front edge is, in pixels; none of it shows while the key is pressed.
pub const LIP: f32 = 4.;

/// What is left free between a note and the one after it on the same key, in pixels.
const APART: f32 = 4.;

/// What is left free on each side of a note over its key, in pixels.
const ASIDE: f32 = 2.;

/// The least height of a note, in pixels, however short it is.
const LEAST: f32 = 8.;

/// How round the corners of a note are, and those of a key's foot, in pixels.
const NOTE_ROUND: f32 = 6.;
const KEY_ROUND: f32 = 5.;

/// The colours of the falling notes and the keyboard.
#[derive(Clone, Copy)]
struct Look {
    ground: Hsla,
    line: Hsla,
    now: Hsla,
    white: Hsla,
    black: Hsla,
    /// Around a black key.
    rim: Hsla,
    gap: Hsla,
    /// A finger written on the ground.
    text: Hsla,
    inks: Inks,
}

/// The least contrast of a black key with the ground above it, and with the white keys.
const KEY_CONTRAST: f32 = 3.;

impl Look {
    fn of(p: &Palette) -> Self {
        let (paper, night) = (hex(theme::PAPER), hex(theme::NIGHT));
        let gap = mix(night, paper, 0.35);
        let (black, rim) = if contrast(night, p.card) >= KEY_CONTRAST {
            (night, gap)
        } else {
            // Halfway for the eye between a dark ground and the white keys, rimmed by the night.
            (mix(night, paper, 0.46), night)
        };
        Self {
            ground: p.card,
            line: p.line,
            now: p.line2,
            white: paper,
            black,
            rim,
            gap,
            text: p.text,
            inks: Inks::of(p),
        }
    }

    fn hand(hand: Hand, black: bool) -> Hsla {
        let color = match hand {
            Hand::Right => hex(theme::ACCENT),
            Hand::Left => hex(theme::SECOND),
        };
        match black {
            true => mix(color, hex(theme::NIGHT), 0.3),
            false => color,
        }
    }

    /// The ink that reads best on `color`: the paper, or one darker than the night.
    fn ink_on(color: Hsla) -> Hsla {
        let (light, dark) = (
            hex(theme::PAPER),
            mix(hex(theme::NIGHT), hex(0x000000), 0.8),
        );
        match contrast(light, color) >= contrast(dark, color) {
            true => light,
            false => dark,
        }
    }

    /// A white key at rest: in the shade of what is above it.
    fn at_rest() -> Background {
        let paper = hex(theme::PAPER);
        let shade = mix(paper, hex(theme::NIGHT), 0.12);
        down(linear_color_stop(shade, 0.), linear_color_stop(paper, 0.14))
    }
}

/// A gradient from the top of a shape to its foot.
fn down(top: LinearColorStop, foot: LinearColorStop) -> Background {
    linear_gradient(180., top, foot)
}

/// `color`, with `share` of white at the top.
fn lit_from_above(color: Hsla, share: f32) -> Background {
    let top = mix(color, hex(0xFFFFFF), share);
    down(linear_color_stop(top, 0.), linear_color_stop(color, 1.))
}

/// What a note of `color` is filled with.
pub fn note_fill(color: Hsla) -> Background {
    lit_from_above(color, 0.18)
}

/// What the top of a key of `color` is filled with, but a white one at rest.
pub fn key_fill(color: Hsla) -> Background {
    lit_from_above(color, 0.22)
}

/// A rectangle in pixels, from the canvas's top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
}

/// A shape of the canvas: where it is, how round its corners are, and what it is filled with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub rect: Rect,
    /// The radius of the corners at its top, and at its foot.
    round: (f32, f32),
    pub fill: Background,
}

impl Shape {
    pub fn plain(rect: Rect, fill: impl Into<Background>) -> Self {
        Self {
            rect,
            round: (0., 0.),
            fill: fill.into(),
        }
    }

    /// Its corners as round as `radius`, or as it has room for.
    pub fn round(rect: Rect, radius: f32, fill: impl Into<Background>) -> Self {
        let radius = radius.min(rect.w / 2.).min(rect.h / 2.);
        Self {
            round: (radius, radius),
            ..Self::plain(rect, fill)
        }
    }

    /// Round at its foot alone, as a key is.
    fn key(rect: Rect, fill: impl Into<Background>) -> Self {
        let (_, foot) = Self::round(rect, KEY_ROUND, transparent_black()).round;
        Self {
            round: (0., foot),
            ..Self::plain(rect, fill)
        }
    }

    fn paint(self, origin: Point<Pixels>, window: &mut Window) {
        let Self { rect, round, fill } = self;
        let at = point(origin.x + px(rect.x), origin.y + px(rect.y));
        let bounds = Bounds::new(at, size(px(rect.w), px(rect.h)));
        let (top, foot) = (px(round.0), px(round.1));
        window.paint_quad(gpui_kit::fill(bounds, fill).corner_radii(Corners {
            top_left: top,
            top_right: top,
            bottom_right: foot,
            bottom_left: foot,
        }));
    }
}

/// The room a finger's figure takes, and the size of its text, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Plate {
    w: f32,
    h: f32,
    text: f32,
}

/// The plates, the most readable first.
const PLATES: [Plate; 3] = [
    Plate {
        w: 16.,
        h: 24.,
        text: 19.,
    },
    Plate {
        w: 12.,
        h: 12.,
        text: 13.,
    },
    Plate {
        w: 8.,
        h: 12.,
        text: 12.,
    },
];

/// The figures of the fingers.
const FINGERS: [&str; 5] = ["1", "2", "3", "4", "5"];

/// Where a note's finger is written.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Finger {
    x: f32,
    plate: Plate,
    /// Just above the note, which is too short to hold it.
    above: bool,
    /// How many pixels of the note show under it.
    lift: f32,
}

/// Where things go in a canvas of `width` by `height`, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub keyboard: Keyboard,
    /// The canvas's width.
    pub wide: f32,
    /// The keyboard's left edge, centred.
    pub left: f32,
    /// A white key's width.
    white: f32,
    /// The falling area's height; the keys are under it.
    pub area: f32,
    keys: f32,
    /// How much of the piece the falling area shows ahead of now.
    ahead_ms: f64,
}

impl Layout {
    /// `keyboard` is what must be shown; the layout's own has the keys there is room for around it.
    pub fn new(keyboard: Keyboard, width: f32, height: f32) -> Self {
        let (width, height) = (width.floor(), height.floor());
        let needed = keyboard.whites().max(1) as f32;
        let white = (width / needed).floor().clamp(WHITE_LEAST, WHITE_MOST);
        let keyboard = keyboard.widened((width / white) as usize);
        let across = white * keyboard.whites() as f32;
        let keys = (white * KEY_TALL)
            .min(height * 0.25)
            .max(40.)
            .min(height)
            .round();
        let area = (height - keys).max(0.);
        Self {
            keyboard,
            wide: width,
            left: ((width - across) / 2.).floor().max(0.),
            white,
            area,
            keys,
            ahead_ms: (f64::from(area) / SECOND_TALL * 1e3).clamp(LOOKAHEAD_MS, LOOKAHEAD_MOST_MS),
        }
    }

    /// The same with `area` pixels over the keys, which take the rest.
    fn with_area(self, area: f32) -> Self {
        let height = self.area + self.keys;
        let area = area.min(height);
        Self {
            area,
            keys: height - area,
            ..self
        }
    }

    /// The keyboard's width.
    pub fn across(&self) -> f32 {
        self.white * self.keyboard.whites() as f32
    }

    /// The left edge and the width of `key`.
    pub fn key(&self, key: u8) -> (f32, f32) {
        let (left, width) = self.keyboard.place(key);
        if !is_black(key) {
            return (self.left + left * self.white, self.white);
        }
        // Rounded up: at a white key's widest, a black one's note has the room of a large finger.
        let wide = (width * self.white - 0.01).ceil();
        let middle = (self.left + (left + width / 2.) * self.white).round();
        ((middle - wide / 2.).round(), wide)
    }

    /// The left edge of a key `w` wide at `x` shaken `aside`, kept in the canvas.
    fn shaken(&self, x: f32, w: f32, aside: f32) -> f32 {
        if aside == 0. {
            return x;
        }
        (x + aside).min(self.wide - w).max(0.)
    }

    /// The height of `ms` of the piece in the falling area.
    fn per_ms(&self) -> f32 {
        self.area / self.ahead_ms as f32
    }

    /// The left edge and the width of the notes on `key`: apart from their neighbours.
    fn column(&self, key: u8) -> (f32, f32) {
        let (x, w) = self.key(key);
        (x + ASIDE, (w - 2. * ASIDE).max(1.))
    }

    /// The row `ms` is at when the piece is at `position`, which may be out of the area.
    fn row(&self, ms: f64, position: f64) -> f32 {
        (self.area - (ms - position) as f32 * self.per_ms()).round()
    }

    /// Where the finger of `notes[own]` is written, among the `notes` around it, in the piece's
    /// order. It hides no part of another note, and no other note hides a part of it: none when
    /// there is no such place. It does not depend on the moment, so it never jumps as it falls.
    fn finger(&self, own: usize, notes: &[&Note]) -> Option<Finger> {
        let note = notes[own];
        let (x, w) = self.column(note.key);
        let per_ms = self.per_ms();
        if per_ms <= 0. {
            return None;
        }
        let ms = |pixels: f32| f64::from(pixels / per_ms);
        // The least height it is drawn with; the hair is for the division above.
        let tall = ((note.off_ms - note.on_ms) as f32 * per_ms + 1e-3).floor() - APART;
        // The columns to try for a plate `wide`: the middle, then either side.
        let columns = |wide: f32| {
            let slack = w - wide;
            [(slack / 2.).floor(), 0., slack].map(|aside| x + aside)
        };
        // Free of the others from `from` to `to`: of those drawn over the note only when the plate
        // lies on the note itself, of all of them when it does not.
        let free = |left: f32, wide: f32, from: f64, to: f64, on_note: bool| {
            notes.iter().enumerate().all(|(other, near)| {
                let over = (is_black(near.key), other) > (is_black(note.key), own);
                // The plate is within the note, whatever comes once it is over.
                if other == own || (on_note && (!over || near.on_ms >= note.off_ms)) {
                    return true;
                }
                // The shortest still has its least height, from its end down.
                let start = near.on_ms.min(near.off_ms - ms(LEAST));
                let mut end = near.off_ms;
                // The other's finger may be out of it too: above it, or wider than it.
                if !on_note && near.key != note.key {
                    end += ms(PLATES[2].h);
                }
                if start >= to || end <= from {
                    return true;
                }
                let (mut x, mut w) = self.column(near.key);
                let wider = PLATES[2].w - w;
                if !on_note && wider > 0. {
                    (x, w) = (x - wider, w + 2. * wider);
                }
                x >= left + wide || x + w <= left
            })
        };
        for plate in PLATES.into_iter().filter(|plate| plate.h <= tall) {
            // A thin note may be hidden behind its finger, never far to a side.
            let on_note = plate.w <= w;
            if !on_note && (plate != PLATES[2] || w + 4. < plate.w) {
                continue;
            }
            let lift = if tall >= plate.h + 8. { 4. } else { 0. };
            // Two pixels more, for the rounding.
            let to = note.on_ms + ms(plate.h + lift + APART + 2.);
            let found = columns(plate.w)
                .into_iter()
                .find(|&x| free(x, plate.w, note.on_ms, to, on_note));
            if let Some(x) = found {
                return Some(Finger {
                    x,
                    plate,
                    above: false,
                    lift,
                });
            }
        }
        if tall >= PLATES[2].h {
            // It has the room, but others lie over its foot: above it, the figure would be far
            // from where it is played.
            return None;
        }
        let plate = PLATES[2];
        let to = note.off_ms + ms(plate.h + 2.);
        columns(plate.w)
            .into_iter()
            .find(|&x| free(x, plate.w, note.off_ms, to, false))
            .map(|x| Finger {
                x,
                plate,
                above: true,
                lift: 0.,
            })
    }

    /// The plate of `finger`, of `note`, at `position`; none while a part of it is still to come or
    /// once the keys hide it whole.
    fn plate(&self, finger: &Finger, note: &Note, position: f64) -> Option<Rect> {
        let bottom = match finger.above {
            true => self.row(note.off_ms, position),
            false => self.row(note.on_ms, position) - APART - finger.lift,
        };
        let top = bottom - finger.plate.h;
        (top >= 0. && top < self.area)
            .then(|| Rect::new(finger.x, top, finger.plate.w, finger.plate.h))
    }

    /// Where a note from `on_ms` to `off_ms` is drawn at `position`, cut to the falling area;
    /// none when it is not in it.
    fn note(&self, key: u8, on_ms: f64, off_ms: f64, position: f64) -> Option<Rect> {
        if off_ms <= position || on_ms > position + self.ahead_ms || !self.keyboard.shows(key) {
            return None;
        }
        let bottom = self.row(on_ms, position).min(self.area);
        let end = self.row(off_ms, position);
        // Apart from the note after it on the same key. Its height is taken before the cut:
        // one just coming in would be lower than it is, over the finger of a short note under it.
        let foot = end + (bottom - end - APART).max(LEAST);
        let top = end.max(0.);
        let (x, w) = self.column(key);
        (foot > top).then(|| Rect::new(x, top, w, foot - top))
    }
}

/// How tall a word's box is.
fn word_tall() -> f32 {
    (flash::WORD_SIZE * 1.4).round()
}

/// Where a word `text` pixels wide goes over the keys whose middle is at `middle`, risen by `rise`
/// (0 to 1) from the bottom of an area `area` high, in a canvas `width` wide: on whole pixels.
fn word_place(middle: f32, text: f32, rise: f32, area: f32, width: f32) -> flash::Place {
    let wide = (text + 2. * flash::WORD_SIDE).ceil();
    let most = (width - wide).floor().max(0.);
    flash::Place {
        left: (middle - wide / 2.).round().clamp(0., most),
        top: (area - APART - word_tall() - flash::RISE * rise).round(),
        wide,
    }
}

/// A finger as it was written: a window of the tests does not say its texts.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Written {
    finger: u8,
    plate: Rect,
    ink: Hsla,
}

#[cfg(test)]
thread_local! {
    /// The fingers of the last frame.
    static WRITTEN: std::cell::RefCell<Vec<Written>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The falling notes of `timeline` at `position`, over its keyboard, filling their parent, with
/// the judgements of `flashes` as they stand at `now`; their words in the kit's typeface.
pub fn falling(
    timeline: Arc<Timeline>,
    keyboard: Keyboard,
    position: f64,
    lights: Lights,
    flashes: Flashes,
    now: Instant,
    p: &Palette,
) -> impl IntoElement {
    faded(
        timeline,
        keyboard,
        position,
        aid::FULL,
        lights,
        flashes,
        now,
        p,
    )
}

/// [`falling`], its notes at `strength` (`aid.rs`).
#[expect(
    clippy::too_many_arguments,
    reason = "one canvas: what it draws, and how strong"
)]
pub fn faded(
    timeline: Arc<Timeline>,
    keyboard: Keyboard,
    position: f64,
    strength: f32,
    lights: Lights,
    flashes: Flashes,
    now: Instant,
    p: &Palette,
) -> impl IntoElement {
    let look = Look::of(p);
    let notes = canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let shown = Shown {
                strength,
                lights: &lights,
                flashes: &flashes,
                now,
                effects: effects::current(cx),
                marks: &[],
                alone: false,
            };
            let started = meter::start();
            let keyboard = paint(
                &timeline, keyboard, position, &shown, look, bounds, window, cx,
            );
            meter::painted(started, now);
            // The judgements ask for their frames (the play screen); a key struck on a piece
            // paused, for its own. By the time it is, not the frame's: one moment held still (the
            // effects' preview) asks for no more once it is past.
            if effects::moving(shown.effects, keyboard, shown.lights, Instant::now()) {
                window.request_animation_frame();
            }
        },
    )
    .size_full();
    written_in(notes)
}

/// The canvas paints its words and its fingers in the text style around it.
fn written_in(canvas: impl IntoElement) -> impl IntoElement {
    div().size_full().ui_text().semibold().child(canvas)
}

/// How many pixels are over the keys drawn alone: the room of a word that rises.
const OVER_KEYS: f32 = 40.;

/// A key coloured whatever else it does, and whether it is down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyMark {
    pub key: u8,
    pub ink: Hsla,
    pub down: bool,
}

/// The keyboard alone, no note falling, filling its parent: for the warm-up. The keys struck and
/// judged show as under the notes, but those of `marks`.
pub fn keys(
    keyboard: Keyboard,
    marks: Vec<KeyMark>,
    lights: Lights,
    flashes: Flashes,
    now: Instant,
    p: &Palette,
) -> impl IntoElement {
    let look = Look::of(p);
    let nothing = Timeline::new(Vec::new(), Vec::new(), 0.);
    let keys = canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let shown = Shown {
                strength: 0.,
                lights: &lights,
                flashes: &flashes,
                now,
                effects: effects::current(cx),
                marks: &marks,
                alone: true,
            };
            let keyboard = paint(&nothing, keyboard, 0., &shown, look, bounds, window, cx);
            if effects::moving(shown.effects, keyboard, shown.lights, Instant::now()) {
                window.request_animation_frame();
            }
        },
    )
    .size_full();
    written_in(keys)
}

/// How strong the notes are, and what is lit and judged from outside the piece, at the frame's
/// moment.
struct Shown<'a> {
    strength: f32,
    lights: &'a Lights,
    flashes: &'a Flashes,
    now: Instant,
    effects: Effects,
    marks: &'a [KeyMark],
    /// Whether the keyboard is all there is.
    alone: bool,
}

/// Paints it all, and gives the keys shown: `keyboard`'s and those the room left shows.
#[expect(
    clippy::too_many_arguments,
    reason = "one canvas's paint: what it draws, and where"
)]
fn paint(
    timeline: &Timeline,
    keyboard: Keyboard,
    position: f64,
    shown: &Shown,
    look: Look,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Keyboard {
    let (now, effects) = (shown.now, shown.effects);
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let layout = match shown.alone {
        true => Layout::new(keyboard, width, height).with_area(OVER_KEYS),
        false => Layout::new(keyboard, width, height),
    };
    let (keyboard, ahead_ms) = (layout.keyboard, layout.ahead_ms);
    // On whole pixels of the window.
    let origin = point(bounds.origin.x.round(), bounds.origin.y.round());
    let put = |shape: Shape, window: &mut Window| shape.paint(origin, window);

    let ground = Rect::new(0., 0., width.ceil(), height.ceil());
    put(Shape::plain(ground, look.ground), window);
    // A line above each C, and across at each measure to come.
    let lines = keyboard.keys().filter(|key| key % 12 == 0 && !shown.alone);
    for key in lines {
        let (x, _) = layout.key(key);
        let line = Rect::new(x, 0., 1., layout.area);
        put(Shape::plain(line, look.line), window);
    }
    let first = timeline.measure_at(position);
    for measure in first + 1.. {
        let Some(at) = timeline.measure_start_ms(measure) else {
            break;
        };
        if at > position + ahead_ms {
            break;
        }
        let y = layout.row(at, position);
        let line = Rect::new(layout.left, y, layout.across(), 1.);
        put(Shape::plain(line, look.line), window);
    }

    // The notes on white keys first: those on black keys lie over them, as their keys do.
    let coming = &timeline.notes()[..timeline
        .notes()
        .partition_point(|note| note.on_ms <= position + ahead_ms)];
    // A note's colour, its judgement flashing on it while it is near the keys.
    let color_of = |index: usize, note: &Note| {
        let color = Look::hand(note.hand, is_black(note.key));
        match shown.flashes.on_note(index, now) {
            Some(f) if (note.on_ms - position).abs() <= flash::NEAR_MS => {
                mix(color, look.inks.get(f.grade), flash::TINT * f.strength(now))
            }
            _ => color,
        }
    };
    // How a note shows: whole as its judgement flashes on it.
    let shows = |index: usize, note: &Note| {
        let due = note.on_ms - position;
        let mut shows = aid::shows(shown.strength, due, LOOKAHEAD_MS);
        if shows.cover > 0.
            && due.abs() <= flash::NEAR_MS
            && let Some(f) = shown.flashes.on_note(index, now)
        {
            shows.color = shows.color.max(f.strength(now));
            shows.cover = shows.cover.max(f.strength(now));
        }
        shows
    };
    // Mixed with the ground rather than seen through, so that a note that is there still hides what
    // it lies over; one coming in does not yet.
    let faint = |color: Hsla, shows: Shows| match shows.color < aid::FULL {
        true => mix(look.ground, color, shows.color),
        false => color,
    };
    let mut sounding: [Option<Hand>; 128] = [None; 128];
    for black in [false, true] {
        for (index, note) in coming
            .iter()
            .enumerate()
            .filter(|(_, note)| is_black(note.key) == black)
        {
            if note.on_ms <= position && note.off_ms > position {
                sounding[usize::from(note.key)] = Some(note.hand);
            }
            if let Some(rect) = layout.note(note.key, note.on_ms, note.off_ms, position) {
                let shows = shows(index, note);
                if shows.cover <= 0. {
                    continue;
                }
                let fill = note_fill(faint(color_of(index, note), shows)).opacity(shows.cover);
                put(Shape::round(rect, NOTE_ROUND, fill), window);
            }
        }
    }
    // Their fingers, over them all; the keys, drawn next, hide them as they hide the notes. The
    // notes around the area count too: one just gone or just to come leaves the places as they are.
    let around = f64::from(FINGER_REACH / layout.per_ms());
    let end = timeline
        .notes()
        .partition_point(|note| note.on_ms <= position + ahead_ms + around);
    let (indices, near): (Vec<usize>, Vec<&Note>) = timeline.notes()[..end]
        .iter()
        .enumerate()
        .filter(|(_, note)| note.off_ms > position - around && keyboard.shows(note.key))
        .unzip();
    let style = window.text_style();
    #[cfg(test)]
    WRITTEN.with_borrow_mut(Vec::clear);
    for (own, (&index, &note)) in indices.iter().zip(&near).enumerate() {
        let written = timeline.finger(note);
        let figure = written.and_then(|n| FINGERS.get(usize::from(n).checked_sub(1)?).copied());
        let Some(figure) = figure else {
            continue;
        };
        let shows = shows(index, note);
        if note.off_ms <= position || shows.cover <= 0. {
            continue;
        }
        let Some(finger) = layout.finger(own, &near) else {
            continue;
        };
        let Some(plate) = layout.plate(&finger, note, position) else {
            continue;
        };
        let ink = match finger.above {
            true => faint(look.text, shows),
            false => {
                let color = faint(color_of(index, note), shows);
                if plate.w > layout.column(note.key).1 {
                    let fill = color.opacity(shows.cover);
                    put(Shape::round(plate, NOTE_ROUND / 2., fill), window);
                }
                let ink = Look::ink_on(color);
                match shows.color < aid::FULL {
                    true => mix(color, ink, shows.color),
                    false => ink,
                }
            }
        };
        let ink = ink.opacity(shows.cover);
        #[cfg(test)]
        WRITTEN.with_borrow_mut(|fingers| {
            fingers.extend(written.map(|finger| Written { finger, plate, ink }));
        });
        let run = TextRun {
            color: ink,
            ..style.to_run(figure.len())
        };
        let text = SharedString::new_static(figure);
        let line = window
            .text_system()
            .shape_line(text, px(finger.plate.text), &[run], None);
        let aside = (plate.w - f32::from(line.width())) / 2.;
        let at = point(origin.x + px(plate.x + aside), origin.y + px(plate.y));
        // A figure that cannot be shaped is not written; the score has it.
        let _ = line.paint(at, px(plate.h), TextAlign::Left, None, window, cx);
    }
    // Now: a line across, where the notes meet the keys.
    let now_line = Rect::new(0., layout.area - 2., width.ceil(), 2.);
    put(Shape::plain(now_line, look.now), window);

    // The keys: a key struck by the player is the hit colour, one the piece plays its hand's;
    // either is pressed. A key judged takes its grade's colour, fading. With each, how much
    // of its front edge shows (none pressed, but as it bounces), and how far aside it shakes.
    let pose = |key: u8, idle: Hsla| {
        if let Some(mark) = shown.marks.iter().find(|mark| mark.key == key) {
            return (mark.ink, if mark.down { 0. } else { LIP }, 0.);
        }
        let (color, down) = match (shown.lights.lit(key), sounding[usize::from(key)]) {
            (true, _) => (hex(theme::HIT), true),
            (false, Some(hand)) => (Look::hand(hand, is_black(key)), true),
            (false, None) => (idle, false),
        };
        let (color, aside) = match shown.flashes.on_key(key, now) {
            Some(f) => {
                let color = mix(color, look.inks.get(f.grade), flash::TINT * f.strength(now));
                let heat = effects.heat(&f, now);
                let color = match heat > 0. {
                    true => mix(color, hex(0xFFFFFF), heat),
                    false => color,
                };
                (color, effects.shake(&f, now))
            }
            None => (color, 0.),
        };
        let lip = match down {
            true if shown.lights.lit(key) => effects.bounce(shown.lights.struck_ms(key, now)),
            true => 0.,
            false => LIP,
        };
        (color, lip, aside)
    };
    let (top, keys) = (layout.area, layout.keys);
    let (night, paper) = (hex(theme::NIGHT), hex(theme::PAPER));
    // Between the white keys, and at their foot.
    let behind = Rect::new(layout.left, top, layout.across(), keys);
    put(Shape::plain(behind, look.gap), window);
    for key in keyboard.keys().filter(|&key| !is_black(key)) {
        let (x, w) = layout.key(key);
        let (color, lip, aside) = pose(key, look.white);
        let x = layout.shaken(x, w, aside);
        let whole = Rect::new(x + 1., top, w - 1., keys - 1.);
        if lip > 0. {
            let edge = mix(color, night, 0.2);
            put(Shape::key(whole, edge), window);
        }
        let fill = match color == look.white {
            true => Look::at_rest(),
            false => key_fill(color),
        };
        let face = Rect::new(whole.x, top, whole.w, whole.h - lip);
        put(Shape::key(face, fill), window);
    }
    let black_height = (keys * 0.62).round();
    for key in keyboard.keys().filter(|&key| is_black(key)) {
        let (x, w) = layout.key(key);
        let (color, lip, aside) = pose(key, look.black);
        let x = layout.shaken(x, w, aside);
        put(
            Shape::key(Rect::new(x, top, w, black_height), look.rim),
            window,
        );
        let whole = Rect::new(x + 1., top, (w - 2.).max(1.), black_height - 1.);
        if lip > 0. {
            let edge = mix(color, paper, 0.22);
            put(Shape::key(whole, edge), window);
        }
        let face = Rect::new(whole.x, top, whole.w, whole.h - lip);
        let fill = match color == look.black {
            true => lit_from_above(color, 0.06),
            false => key_fill(color),
        };
        put(Shape::key(face, fill), window);
    }

    effects::draw(
        effects,
        shown.flashes,
        shown.lights,
        now,
        &layout,
        &look.inks,
        |shape| put(shape, window),
    );

    // The words, over the keys they say, rising as they fade; the newest nearest the keys, an
    // older one in its way lifted over it.
    let font_size = px(flash::WORD_SIZE);
    let tall = word_tall();
    let mut said: Vec<flash::Place> = Vec::new();
    for word in shown.flashes.words(now).iter().rev() {
        if !keyboard.shows(word.low) || !keyboard.shows(word.high) {
            continue;
        }
        let (low, _) = layout.key(word.low);
        let (high, high_width) = layout.key(word.high);
        let middle = (low + high + high_width) / 2.;
        let text = SharedString::from(word.grade.word());
        let strength = word.flash.strength(now);
        let ink = readable(look.inks.get(word.grade), look.ground, TEXT_CONTRAST);
        let run = TextRun {
            color: ink.opacity(strength),
            ..style.to_run(text.len())
        };
        let line = window
            .text_system()
            .shape_line(text, font_size, &[run], None);
        let wide = f32::from(line.width());
        let rise = effects.rise(&word.flash, now);
        let over = word_place(middle, wide, rise, layout.area, width);
        let place = flash::lift(&said, over.left, over.wide, over.top, tall);
        said.push(place);
        // On the ground's colour: a word over the note it judged, tinted alike, still reads.
        let ground = look.ground.opacity(flash::WORD_GROUND * strength);
        let chip = Rect::new(place.left, place.top.max(0.), place.wide, tall);
        put(Shape::round(chip, tall / 2., ground), window);
        let aside = ((chip.w - wide) / 2.).round();
        let at = point(origin.x + px(chip.x + aside), origin.y + px(chip.y));
        // A word that cannot be shaped is not said; the flash on the key still shows.
        let _ = line.paint(at, px(tall), TextAlign::Left, None, window, cx);
    }

    // A step of the combo, from the edge of the keys, over their middle and over the words said
    // there: on the ground's colour as they are.
    if let Some(counter) = effects.counter(shown.flashes, now) {
        let text = SharedString::from(counter.text);
        let ink = readable(hex(theme::ACCENT), look.ground, TEXT_CONTRAST);
        let run = TextRun {
            color: ink.opacity(counter.opacity),
            ..style.to_run(text.len())
        };
        let line = window
            .text_system()
            .shape_line(text, px(counter.size), &[run], None);
        let tall = (counter.size * 1.4).round();
        let wide = (f32::from(line.width()) + 2. * flash::WORD_SIDE).ceil();
        let left = (layout.left + (layout.across() - wide) / 2.).round();
        let top = layout.area - APART - tall - counter.rise;
        let place = flash::lift(&said, left.max(0.), wide, top, tall);
        let chip = Rect::new(place.left, place.top.max(0.), place.wide, tall);
        let ground = look.ground.opacity(flash::WORD_GROUND * counter.opacity);
        put(Shape::round(chip, tall / 2., ground), window);
        let at = point(
            origin.x + px(chip.x + flash::WORD_SIDE),
            origin.y + px(chip.y),
        );
        let _ = line.paint(at, px(tall), TextAlign::Left, None, window, cx);
    }
    keyboard
}

#[cfg(test)]
mod tests {
    // Not `gpui_kit::*`: its own `test` attribute would come with it.
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gpui_design_system::appearance::{Appearance, Source, appear};
    use gpui_design_system::color::{contrast, hex, mix};
    use gpui_design_system::omarchy::palette_from_toml;
    use gpui_design_system::theme::Shade;
    use gpui_design_system::{Identity, Theme, palette};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Background, Bounds, Context, IntoElement, ParentElement as _, Render, ScaledPixels,
        Styled as _, TestAppContext, VisualTestContext, Window, div, px, size,
    };

    use super::{
        APART, KEY_CONTRAST, LOOKAHEAD_MS, Layout, Look, PLATES, Rect, WRITTEN, Written, faded,
        falling, key_fill, lit_from_above, note_fill, word_place, word_tall,
    };
    use crate::aid;
    use crate::clock::Clock;
    use crate::effects::{Effects, Strength};
    use crate::engraver::Engraver;
    use crate::flash::{self, FLASH, Flashes};
    use crate::judge::{Grade, Judgement, Live};
    use crate::keyboard::{Keyboard, Lights, is_black};
    use crate::midi_in::{MidiIn, Played};
    use crate::midi_out::testing::FakePorts;
    use crate::play_screen::{Opening, PlayScreen, View};
    use crate::practice::{Chords, Playing};
    use crate::score::Score;
    use crate::theme;
    use crate::timeline::{Hand, Note, Timeline};

    /// Two octaves from C3, 14 white keys of 20 pixels in 290, a pixel 7.5 ms.
    fn layout() -> Layout {
        by_7_5_ms(Layout::new(Keyboard::fit(48, 71), 290., 500.))
    }

    /// `layout` with three seconds in 400 pixels over the keys.
    fn by_7_5_ms(layout: Layout) -> Layout {
        Layout {
            area: 400.,
            keys: 100.,
            ahead_ms: LOOKAHEAD_MS,
            ..layout
        }
    }

    #[test]
    fn the_keyboard_is_centred_on_whole_pixels() {
        let layout = layout();
        assert_eq!((layout.white, layout.left), (20., 5.));
        let whole = Layout::new(Keyboard::fit(48, 71), 290., 500.);
        assert_eq!((whole.area, whole.keys), (430., 70.));
        assert_eq!(layout.key(48), (5., 20.));
        // C#3 across the line between C3 and D3, at 25.
        assert_eq!(layout.key(49), (19., 12.));
    }

    #[test]
    fn a_note_reaches_the_keys_when_it_is_due() {
        let layout = layout();
        // Due in half the look-ahead: its start is halfway down, it lasts 300 ms (40 pixels).
        let half = LOOKAHEAD_MS / 2.;
        let rect = layout.note(60, half, half + 300., 0.).unwrap();
        assert_eq!(rect, Rect::new(147., 160., 16., 36.));
        // Sounding now: its bottom is on the keys, and what has sounded is gone.
        let now = layout.note(60, 0., 900., 300.).unwrap();
        assert_eq!(now.y + now.h + APART, layout.area);
        assert_eq!(now.h, 76.);
    }

    /// A piece whose tempo changes twice, as Verovio engraves it: the cursor, the falling notes, the
    /// judge and the loop over a change all stand on the same note at the same moment.
    #[test]
    fn a_tempo_change_is_followed_by_all_that_moves_with_the_piece() {
        // Quarter notes at 120, 120, 60 then 150 a minute, a measure each.
        let beats = [500_u32, 500, 1000, 400].map(|beat| [beat; 4]).concat();
        let mut onsets = vec![0];
        for beat in &beats {
            onsets.push(onsets.last().unwrap() + beat);
        }

        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let piece = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/changing-tempo.musicxml");
        let engraved = engraver.engrave(&piece).unwrap();
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        let score = Score::place(engraved).unwrap();
        let notes = timeline.notes();
        let struck: Vec<u32> = notes.iter().map(|n| n.on_ms.round() as u32).collect();
        assert_eq!(struck, onsets[..16]);

        let layout = Layout::new(Keyboard::fit(60, 86), 800., 500.);
        let written = notes.iter().zip(&onsets).zip(&beats);
        for ((note, &onset), &beat) in written.clone() {
            let now = f64::from(onset);
            // The cursor is on the note's head, in its measure.
            let head = score.head(timeline.element(note).unwrap()).unwrap();
            let shown = score.at(now);
            assert_eq!(shown.sounding, [head], "at {now}");
            assert_eq!(shown.cursor.unwrap().x, head.area.left, "at {now}");
            assert_eq!(shown.measure.unwrap().number, note.measure as usize + 1);
            // The falling note reaches the keys, as tall as its beat lasts.
            let rect = layout.note(note.key, note.on_ms, note.off_ms, now).unwrap();
            assert_eq!(rect.y + rect.h + APART, layout.area, "at {now}");
            let lasts = beat as f32 * layout.per_ms();
            assert!((rect.h + APART - lasts).abs() <= 1., "{rect:?} at {now}");
        }

        // Measures 2 and 3 looped, across the change to 60 and up to the change to 150: two passes,
        // each key struck on its beat.
        let marks = Chords::of(&timeline).marks(&timeline);
        let clock = Clock::with_marks(timeline.duration_ms(), &marks);
        clock.set_loop(Some((1, 2)));
        clock.seek_ms(f64::from(onsets[4]));
        let mut live = Live::new(&timeline, Playing::Both, 0., &clock).unwrap();
        clock.play();
        for pass in 0..2 {
            for (index, ((note, &onset), &beat)) in written.clone().enumerate().skip(4).take(8) {
                let snapshot = clock.snapshot();
                assert_eq!(snapshot.position_us, u64::from(onset) * 1000);
                let played = Played {
                    key: note.key,
                    velocity: 80,
                    at: Instant::now(),
                };
                let judged = live.key(played, &clock).unwrap();
                assert_eq!(
                    (judged.grade, judged.note, judged.pass),
                    (Grade::Perfect, Some(index), pass),
                    "{judged:?}"
                );
                clock.advance(&snapshot, u64::from(beat) * 1000);
            }
        }
        assert_eq!(live.run().judgements().len(), 16, "nothing missed");
    }

    #[test]
    fn notes_out_of_the_area_or_the_keyboard_are_not_drawn() {
        let layout = layout();
        assert_eq!(layout.note(60, 0., 100., 100.), None, "it has ended");
        assert_eq!(layout.note(60, LOOKAHEAD_MS + 1., 9e3, 0.), None, "not yet");
        assert_eq!(layout.note(90, 0., 100., 0.), None, "off the keyboard");
        // A long note is cut at the top of the area.
        assert_eq!(layout.note(60, 0., 1e6, 0.).unwrap().y, 0.);
    }

    #[test]
    fn a_note_comes_down_a_pixel_at_a_time() {
        let layout = layout();
        let at = |step: u32| {
            let rect = layout.note(60, 1_500., 2_100., f64::from(step) * 7.);
            rect.unwrap()
        };
        for step in 0..150 {
            let (before, after) = (at(step), at(step + 1));
            assert!([0., 1.].contains(&(after.y - before.y)), "{after:?}");
            for value in [after.x, after.y, after.w, after.h] {
                assert_eq!(value.fract(), 0., "{after:?}");
            }
        }
        assert!((0..4).all(|step| at(step + 1) != at(step)), "it moves");
    }

    #[test]
    fn a_word_is_on_whole_pixels_inside_the_canvas_as_it_rises() {
        let width = 290.;
        for step in 0..=20 {
            let rise = step as f32 / 20.;
            for middle in [2., 91.3, 288.] {
                let place = word_place(middle, 47.3, rise, 400., width);
                for value in [place.left, place.top, place.wide, word_tall()] {
                    assert_eq!(value.fract(), 0., "{place:?}");
                }
                assert!(place.left >= 0. && place.left + place.wide <= width);
                assert!(place.wide >= 47.3 + 2. * flash::WORD_SIDE);
            }
        }
        // It starts just over the keys, and rises.
        let top = |rise| word_place(91., 47., rise, 400., width).top;
        assert_eq!(top(0.) + word_tall() + APART, 400.);
        assert_eq!(top(0.) - top(1.), flash::RISE);
    }

    #[test]
    fn the_black_keys_stand_out_from_the_ground_and_from_the_white_keys() {
        let desktop = |background, foreground| {
            palette_from_toml(&format!(
                "background = \"{background}\"\nforeground = \"{foreground}\"\naccent = \"#7c5cff\"\n"
            ))
            .unwrap()
        };
        for (name, p) in [
            ("Nocturne, dark", theme::nocturne(Shade::Dark)),
            ("Nocturne, light", theme::nocturne(Shade::Light)),
            ("a dark desktop", desktop("#16141f", "#e8e6f0")),
            ("a light desktop", desktop("#f5f5fb", "#1a1830")),
        ] {
            let look = Look::of(&p);
            for (what, behind) in [("the ground", look.ground), ("a white key", look.white)] {
                let ratio = contrast(look.black, behind);
                assert!(ratio >= KEY_CONTRAST, "{name}: {ratio:.2} with {what}");
            }
        }
    }

    /// Two octaves from C3 with room: white keys of 36 pixels, one more at the left.
    fn roomy() -> Layout {
        Layout::new(Keyboard::fit(48, 71), 560., 500.)
    }

    fn note(key: u8, on_ms: f64, off_ms: f64) -> Note {
        Note {
            key,
            velocity: 80,
            on_ms,
            off_ms,
            hand: Hand::Right,
            part: 0,
            measure: 0,
            element: None,
        }
    }

    /// Where the finger of the first of `notes` goes: whether it is the largest, and whether it is
    /// above the note.
    fn first(layout: Layout, notes: &[Note]) -> Option<(bool, bool)> {
        let notes: Vec<&Note> = notes.iter().collect();
        let finger = layout.finger(0, &notes)?;
        Some((finger.plate == PLATES[0], finger.above))
    }

    /// A piece of these keys, struck one after the other.
    fn piece(keys: impl IntoIterator<Item = u8>) -> Timeline {
        let notes = keys.into_iter().enumerate().map(|(n, key)| {
            let on_ms = n as f64 * 500.;
            note(key, on_ms, on_ms + 500.)
        });
        Timeline::new(notes.collect(), vec![0.], 0.)
    }

    /// The pieces the sizes are tried on: two octaves, every key of a piano, its two ends alone.
    fn pieces() -> [(&'static str, Timeline); 3] {
        [
            ("two octaves", piece(60..=83)),
            ("the full range", piece(21..=108)),
            ("both ends", piece([21, 108])),
        ]
    }

    const WIDTHS: [f32; 4] = [900., 1_100., 1_900., 2_560.];

    #[test]
    fn a_white_key_is_neither_huge_nor_tiny_at_every_width() {
        for (name, piece) in pieces() {
            for width in WIDTHS {
                let layout = Layout::new(Keyboard::for_timeline(&piece), width, 800.);
                let white = layout.white;
                assert!(
                    (16. ..=36.).contains(&white),
                    "{name} at {width}: a white key is {white} px wide"
                );
            }
        }
    }

    #[test]
    fn every_note_is_on_the_keyboard_which_fills_the_width_or_is_centred() {
        for (name, piece) in pieces() {
            for width in WIDTHS {
                let layout = Layout::new(Keyboard::for_timeline(&piece), width, 800.);
                let keyboard = layout.keyboard;
                for note in piece.notes() {
                    let (x, w) = layout.key(note.key);
                    assert!(
                        keyboard.shows(note.key) && x >= 0. && x + w <= layout.wide,
                        "{name} at {width}: {} is out",
                        note.key
                    );
                }
                // As much room on either side, less than a key's each, but around a whole piano.
                let right = layout.wide - layout.left - layout.across();
                assert!((right - layout.left).abs() <= 1., "{name} at {width}");
                assert!(
                    keyboard.whites() == 52 || layout.left < layout.white,
                    "{name} at {width}: {} pixels left empty on each side",
                    layout.left
                );
                assert!(
                    *keyboard.keys().start() >= 21 && *keyboard.keys().end() <= 108,
                    "{name} at {width}: {keyboard:?} is more than a piano"
                );
            }
        }
    }

    #[test]
    fn the_keys_stay_in_proportion() {
        for (name, piece) in pieces() {
            for width in WIDTHS {
                let layout = Layout::new(Keyboard::for_timeline(&piece), width, 800.);
                let ratio = layout.keys / layout.white;
                assert!(
                    (3. ..=4.).contains(&ratio),
                    "{name} at {width}: a white key is {ratio:.1} times as high as wide"
                );
            }
        }
    }

    /// Two measures of four at 100 beats a minute last 4.8 s.
    #[test]
    fn several_measures_are_seen_ahead_in_a_tall_window() {
        let layout = Layout::new(Keyboard::fit(60, 83), 1_900., 800.);
        let third = layout.note(60, 4_800., 5_400., 0.);
        assert!(third.is_some(), "the third measure is not in view");
        // Low, as under the score: no less than before.
        let low = Layout::new(Keyboard::fit(60, 83), 1_900., 300.);
        assert!(low.note(60, 2_850., 3_500., 0.).is_some());
    }

    /// The ladder's fading is a time: the room there is changes nothing to it.
    #[gpui_kit::test]
    fn a_weaker_note_comes_as_late_whatever_the_height(cx: &mut TestAppContext) {
        let far = Timeline::new(vec![note(60, 2_450., 2_900.)], vec![0.], 4_000.);
        // At 80 %, notes show 2.4 s ahead.
        let [none, weak, whole] = at_strengths(cx, far, 0., false, [0., 0.8, 1.]);
        assert!(weak == none, "it is still to come");
        assert!(whole.len() > none.len(), "whole, it is there");
    }

    #[gpui_kit::test]
    fn a_key_struck_beside_the_piece_lights_where_it_is(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let lights = Lights::default();
        // An octave under the two of the piece.
        lights.press(40);
        let (_, cx) = cx.add_window_view(|_, _| Struck {
            lights,
            flashes: Flashes::default(),
            now: Instant::now(),
        });
        cx.simulate_resize(size(px(1_900.), px(600.)));
        cx.run_until_parked();
        let quads = painted(cx);
        let struck = key_fill(hex(theme::HIT));
        let lit = quads.iter().find(|quad| quad.1 == struck);
        let lit = lit.expect("the key struck is on the keyboard").0;
        let (x, w) = Layout::new(Keyboard::fit(48, 71), 1_900., 600.).key(40);
        let scale = quads[0].0.size.width.0 / 1_900.;
        let (from, to) = (lit.origin.x.0 / scale, lit.right().0 / scale);
        assert_eq!((from, to), (x + 1., x + w));
    }

    #[test]
    fn a_finger_is_at_the_foot_of_its_note_as_large_as_it_can_be() {
        let layout = by_7_5_ms(roomy());
        assert_eq!(first(layout, &[note(60, 0., 900.)]), Some((true, false)));
        let (long, position) = (note(60, 900., 1_800.), 300.);
        let finger = layout.finger(0, &[&long]).unwrap();
        let plate = layout.plate(&finger, &long, position).unwrap();
        let rect = layout.note(60, 900., 1_800., position).unwrap();
        // In its middle, the note showing under it.
        assert_eq!(
            plate,
            Rect::new(rect.x + 8., rect.y + rect.h - 28., 16., 24.)
        );
        // Less room, a smaller figure; a black key's note has enough for the large one.
        assert_eq!(first(layout, &[note(60, 0., 150.)]), Some((false, false)));
        assert_eq!(first(layout, &[note(61, 0., 900.)]), Some((true, false)));
        // Just long enough, and its key struck again at once: its finger is its own.
        let again = [note(60, 0., 135.), note(60, 135., 900.)];
        assert_eq!(first(layout, &again), Some((false, false)));
        // A keyboard of narrow keys: 16 pixels to a white key's note, 8 to a black one's.
        for (key, large) in [(60, true), (61, false)] {
            let narrow = first(self::layout(), &[note(key, 0., 900.)]);
            assert_eq!(narrow, Some((large, false)), "{key}");
        }
    }

    #[test]
    fn a_note_too_short_has_its_finger_above_it_where_nothing_else_is() {
        let layout = by_7_5_ms(roomy());
        let short = note(60, 0., 60.);
        assert_eq!(first(layout, &[short]), Some((false, true)));
        // Struck again at once: the figure would be on the next note. Later, there is room.
        assert_eq!(first(layout, &[short, note(60, 70., 900.)]), None);
        let later = [short, note(60, 210., 900.)];
        assert_eq!(first(layout, &later), Some((false, true)));
        // The keys around it do not count but where they reach into its column.
        let around = [short, note(59, 0., 900.), note(61, 0., 900.)];
        assert_eq!(first(layout, &around), Some((false, true)));
    }

    #[test]
    fn no_finger_hides_a_note_nor_is_hidden() {
        // Clusters of every length on neighbouring keys, black and white, against each other.
        let mut notes: Vec<Note> = (0..240u32)
            .map(|n| {
                let key = 54 + (n * 7 % 12) as u8;
                let on = f64::from(n / 3) * 90.;
                note(key, on, on + f64::from(40 + n * 53 % 400))
            })
            .collect();
        notes.sort_by(|a, b| a.on_ms.total_cmp(&b.on_ms).then(a.key.cmp(&b.key)));
        let notes: Vec<&Note> = notes.iter().collect();
        let apart = |a: Rect, b: Rect| {
            a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y
        };
        for layout in [layout(), by_7_5_ms(roomy()), roomy()] {
            let places: Vec<_> = (0..notes.len())
                .map(|own| layout.finger(own, &notes))
                .collect();
            assert!(places.iter().flatten().any(|f| f.above));
            assert!(places.iter().flatten().any(|f| !f.above));
            for step in 0..60 {
                let position = f64::from(step) * 47.3;
                let drawn: Vec<(usize, bool, Rect)> = places
                    .iter()
                    .enumerate()
                    .filter(|&(own, _)| notes[own].off_ms > position)
                    .filter_map(|(own, finger)| {
                        let finger = (*finger)?;
                        let plate = layout.plate(&finger, notes[own], position)?;
                        let rect = layout.column(notes[own].key);
                        let on_note = !finger.above && plate.w <= rect.1;
                        Some((own, on_note, plate))
                    })
                    .collect();
                for (at, &(own, on_note, plate)) in drawn.iter().enumerate() {
                    for (other, near) in notes.iter().enumerate() {
                        let over = (is_black(near.key), other) > (is_black(notes[own].key), own);
                        if other == own || (on_note && !over) {
                            continue;
                        }
                        let rect = layout.note(near.key, near.on_ms, near.off_ms, position);
                        assert!(
                            rect.is_none_or(|rect| apart(plate, rect)),
                            "{:?} has its finger on {near:?}",
                            notes[own]
                        );
                    }
                    for &(other, _, second) in &drawn[at + 1..] {
                        assert!(apart(plate, second), "{own} and {other} at {position}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_finger_reads_on_both_hands_and_on_the_ground_in_both_shades() {
        for hand in [Hand::Right, Hand::Left] {
            for black in [false, true] {
                let color = Look::hand(hand, black);
                let ratio = contrast(Look::ink_on(color), color);
                assert!(ratio >= 4.5, "{hand:?}, black key {black}: {ratio:.2}");
            }
        }
        for shade in [Shade::Dark, Shade::Light] {
            let look = Look::of(&theme::nocturne(shade));
            let ratio = contrast(look.text, look.ground);
            assert!(ratio >= 4.5, "{shade:?}: {ratio:.2}");
        }
    }

    #[gpui_kit::test]
    fn the_fingers_of_a_score_are_drawn_and_nothing_else_changes(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let folder = tempfile::tempdir().unwrap();
        let engraver = crate::engraver::Engraver::start(Some(folder.path().join("gamme")));
        let piece = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/five-fingers.musicxml");
        let engraved = engraver.engrave(&piece).unwrap();
        let plain =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        let fingered = plain.clone().with_fingers(&engraved.fingers);
        let mut draw = |timeline: Timeline| {
            let (_, cx) = cx.add_window_view(|_, _| Paused(Arc::new(timeline)));
            cx.simulate_resize(size(px(1_200.), px(600.)));
            cx.run_until_parked();
            (painted(cx), written())
        };
        let ((without, none), (with, fingers)) = (draw(plain), draw(fingered));
        assert!(none.is_empty() && !fingers.is_empty());
        // The figures lie on their notes, which they leave as they are.
        assert!(with == without);
    }

    /// The way of a piece the player opens, from its file to the falling notes. It is the play
    /// screen's own, which reads the settings and unpacks Verovio in the user's folders: the test runs
    /// again in a process of its own, whose folders are temporary.
    #[gpui_kit::test]
    fn a_score_opened_has_its_fingers_on_its_falling_notes(cx: &mut TestAppContext) {
        const INSIDE: &str = "GAMME_TEST_OPENS_A_SCORE";
        if std::env::var_os(INSIDE).is_none() {
            let home = tempfile::tempdir().unwrap();
            let name = "falling::tests::a_score_opened_has_its_fingers_on_its_falling_notes";
            let mut test = std::process::Command::new(std::env::current_exe().unwrap());
            test.args(["--exact", name]).env(INSIDE, "1");
            for (variable, folder) in [
                ("HOME", "home"),
                ("XDG_STATE_HOME", "state"),
                ("XDG_CONFIG_HOME", "config"),
                ("XDG_DATA_HOME", "data"),
                ("XDG_CACHE_HOME", "cache"),
            ] {
                test.env(variable, home.path().join(folder));
            }
            let run = test.output().unwrap();
            let said = String::from_utf8_lossy(&run.stdout);
            let ran = run.status.success() && said.contains("1 passed");
            assert!(ran, "{said}{}", String::from_utf8_lossy(&run.stderr));
            return;
        }
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let piece = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/five-fingers.musicxml");
        let opening = Opening {
            view: View::Falling,
            ..Opening::file(piece)
        };
        let (_, cx) = cx.add_window_view(move |window, cx| {
            let ports = Arc::new(FakePorts::new(&[], &[]));
            let midi_in = MidiIn::start(ports.clone(), || None);
            PlayScreen::new(opening, ports, &midi_in, window, cx)
        });
        cx.simulate_resize(size(px(1_200.), px(900.)));
        cx.run_until_parked();
        let places = || -> Vec<(u8, Rect)> {
            let written = written();
            written.iter().map(|w| (w.finger, w.plate)).collect()
        };
        let fingers = places();
        assert!(fingers.len() >= 3, "{fingers:?}");

        // The upper staff given to the left hand: its notes change colour, and keep their fingers.
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            cx.update(|window, cx| window.click(id, cx));
            cx.run_until_parked();
        };
        click(cx, "play-hands");
        let (before, fingers) = (painted(cx), places());
        click(cx, "play-hand-0-left");
        let after = painted(cx);
        let left = |quads: &[(Bounds<ScaledPixels>, Background)]| {
            let second = note_fill(hex(theme::SECOND));
            quads.iter().filter(|(_, fill)| *fill == second).count()
        };
        assert!(left(&after) > left(&before), "the staff changed hands");
        assert!(!fingers.is_empty());
        assert_eq!(places(), fingers);
    }

    /// A piece paused at its start, drawn as the play screen draws it: nothing asks for a frame.
    struct Paused(Arc<Timeline>);

    impl Render for Paused {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let p = palette(cx);
            div().size_full().child(falling(
                self.0.clone(),
                Keyboard::fit(48, 71),
                0.,
                Lights::default(),
                Flashes::default(),
                Instant::now(),
                &p,
            ))
        }
    }

    /// What the last frame painted, in order.
    fn painted(cx: &mut VisualTestContext) -> Vec<(Bounds<ScaledPixels>, Background)> {
        cx.update(|window, _| window.painted_quads())
            .iter()
            .map(|quad| (quad.bounds, quad.background))
            .collect()
    }

    /// The fingers the last frame wrote, in the order of the piece.
    fn written() -> Vec<Written> {
        WRITTEN.with_borrow(Vec::clone)
    }

    /// What a frame painted, and the fingers it wrote.
    type Frame = (Vec<(Bounds<ScaledPixels>, Background)>, Vec<Written>);

    /// A piece held at a moment, its notes at a strength of their own.
    struct Weaker {
        piece: Arc<Timeline>,
        position: f64,
        strength: f32,
        lights: Lights,
        flashes: Flashes,
        now: Instant,
    }

    impl Render for Weaker {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let p = palette(cx);
            div().size_full().child(faded(
                self.piece.clone(),
                Keyboard::fit(48, 71),
                self.position,
                self.strength,
                self.lights.clone(),
                self.flashes.clone(),
                self.now,
                &p,
            ))
        }
    }

    /// What is painted of `piece` at `position` for each of `strengths`, in the window of [`roomy`];
    /// `judged`: its first note struck there, perfect.
    fn at_strengths<const N: usize>(
        cx: &mut TestAppContext,
        piece: Timeline,
        position: f64,
        judged: bool,
        strengths: [f32; N],
    ) -> [Vec<(Bounds<ScaledPixels>, Background)>; N] {
        frames(cx, piece, position, judged, strengths).map(|frame| frame.0)
    }

    /// The same, with the fingers written.
    fn frames<const N: usize>(
        cx: &mut TestAppContext,
        piece: Timeline,
        position: f64,
        judged: bool,
        strengths: [f32; N],
    ) -> [Frame; N] {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let (lights, mut flashes, now) = (Lights::default(), Flashes::default(), Instant::now());
        if judged {
            let key = piece.notes()[0].key;
            lights.press_at(key, now);
            let judgement = Judgement {
                grade: Grade::Perfect,
                key,
                note: Some(0),
                measure: 0,
                pass: 0,
                offset_ms: Some(0.),
                timed: true,
                speed: 1.,
                at_ms: position,
            };
            flashes.add(&judgement, now);
        }
        let (view, cx) = cx.add_window_view(|_, _| Weaker {
            piece: Arc::new(piece),
            position,
            strength: 1.,
            lights,
            flashes,
            now,
        });
        cx.simulate_resize(size(px(560.), px(500.)));
        strengths.map(|strength| {
            view.update(cx, |view, cx| {
                view.strength = strength;
                cx.notify();
            });
            cx.run_until_parked();
            (painted(cx), written())
        })
    }

    #[gpui_kit::test]
    fn weaker_notes_are_fainter_and_come_later_never_shorter(cx: &mut TestAppContext) {
        let (near, far) = (note(60, 500., 1_700.), note(64, 2_500., 2_900.));
        let piece = Timeline::new(vec![near, far], vec![0.], 4_000.);
        let [whole, weak] = at_strengths(cx, piece, 0., false, [1., 0.6]);
        // The note three seconds ahead is still to come; everything else is where it was.
        assert_eq!(whole.len() - weak.len(), 1);
        let mut places = whole.iter().map(|quad| quad.0);
        assert!(weak.iter().all(|quad| places.any(|place| place == quad.0)));
        // The one near the keys is as long as before, in less of its colour.
        let ground = Look::of(&theme::nocturne(Shade::Dark)).ground;
        let body = |quads: &[(Bounds<ScaledPixels>, Background)], color| {
            let fill = note_fill(color);
            quads.iter().find(|quad| quad.1 == fill).map(|quad| quad.0)
        };
        let accent = hex(theme::ACCENT);
        assert_eq!(body(&weak, accent), None);
        let faint = body(&weak, mix(ground, accent, 0.6));
        assert!(faint.is_some());
        assert_eq!(faint, body(&whole, accent));
    }

    /// A black key's note over a white one's and over a measure's line: seen through as it comes
    /// in, it hides them once it is there.
    #[gpui_kit::test]
    fn a_note_coming_in_hides_neither_the_line_nor_the_note_behind_it(cx: &mut TestAppContext) {
        let (behind, over) = (note(60, 300., 2_300.), note(61, 1_700., 2_600.));
        let layout = roomy();
        let place = |note: &Note| layout.note(note.key, note.on_ms, note.off_ms, 0.).unwrap();
        let (under, rect) = (place(&behind), place(&over));
        assert!(under.x + under.w > rect.x && under.x + under.w < rect.x + rect.w);
        assert!((rect.y..rect.y + rect.h).contains(&layout.row(2_000., 0.)));
        let piece = Timeline::new(vec![behind, over], vec![0., 2_000.], 4_000.);
        let ground = Look::of(&theme::nocturne(Shade::Dark)).ground;
        let due = 1_700.;
        // Weaker, it is still coming at this moment; a little less so, it is there.
        for (strength, there) in [(0.6, false), (0.8, true)] {
            let [quads] = at_strengths(cx, piece.clone(), 0., false, [strength]);
            let shows = aid::shows(strength, due, LOOKAHEAD_MS);
            assert_eq!(shows.cover >= 1., there);
            assert!(shows.cover > 0.);
            // One shape, so nothing of it is seen twice where it is seen through.
            let color = mix(ground, Look::hand(Hand::Right, true), strength);
            let fill = note_fill(color).opacity(shows.cover);
            let drawn = quads.iter().filter(|quad| quad.1 == fill);
            assert_eq!(drawn.count(), 1, "at {strength}");
        }
    }

    #[gpui_kit::test]
    fn without_its_notes_the_keyboard_its_lit_keys_and_the_judgements_stay(
        cx: &mut TestAppContext,
    ) {
        // The first sounds, struck and judged; the piece plays the second.
        let notes = vec![note(64, 400., 1_400.), note(60, 500., 1_700.)];
        let count = notes.len();
        let piece = Timeline::new(notes, vec![0.], 4_000.);
        let [whole, gone] = at_strengths(cx, piece, 500., true, [1., 0.]);
        // One for one, in any order: a window sorts its quads by what they lie over.
        let mut left = whole;
        for quad in &gone {
            let same = left.iter().position(|other| other == quad);
            left.swap_remove(
                same.unwrap_or_else(|| panic!("{quad:?} is not there with the notes")),
            );
        }
        assert_eq!(left.len(), count, "only the notes are gone");
        // The key the piece plays is still in its hand's colour.
        let played = key_fill(hex(theme::ACCENT));
        assert!(gone.iter().any(|quad| quad.1 == played));
    }

    #[gpui_kit::test]
    fn a_weaker_note_is_whole_as_it_is_judged(cx: &mut TestAppContext) {
        let piece = Timeline::new(vec![note(60, 500., 1_700.)], vec![0.], 4_000.);
        let [whole, weak] = at_strengths(cx, piece, 500., true, [1., 0.3]);
        assert!(weak == whole);
    }

    #[gpui_kit::test]
    fn the_fingers_fade_with_their_notes(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let engraver = crate::engraver::Engraver::start(Some(folder.path().join("gamme")));
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/five-fingers.musicxml");
        let engraved = engraver.engrave(&file).unwrap();
        let piece = Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)
            .unwrap()
            .with_fingers(&engraved.fingers);
        let [whole, weak, gone] = frames(cx, piece, 0., false, [1., 0.6, 0.]).map(|frame| frame.1);
        let ground = Look::of(&theme::nocturne(Shade::Dark)).ground;
        let inks = |strength: f32| {
            [Hand::Right, Hand::Left].map(|hand| {
                let color = mix(ground, Look::hand(hand, false), strength);
                mix(color, Look::ink_on(color), strength)
            })
        };
        let wrote = |fingers: &[Written], inks: &[_]| fingers.iter().any(|w| inks.contains(&w.ink));
        let own = [Hand::Right, Hand::Left].map(|hand| Look::ink_on(Look::hand(hand, false)));
        assert!(wrote(&whole, &own));
        assert!(!wrote(&weak, &own) && wrote(&weak, &inks(0.6)));
        assert!(gone.is_empty());
    }

    /// Two keys struck and judged, seen at a moment of its own.
    struct Struck {
        lights: Lights,
        flashes: Flashes,
        now: Instant,
    }

    impl Render for Struck {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let p = palette(cx);
            div().size_full().child(falling(
                Arc::new(Timeline::new(Vec::new(), vec![0.], 2_000.)),
                Keyboard::fit(48, 71),
                0.,
                self.lights.clone(),
                self.flashes.clone(),
                self.now,
                &p,
            ))
        }
    }

    #[gpui_kit::test]
    fn the_effects_are_drawn_once_chosen_and_leave_nothing_behind(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let lights = Lights::default();
        let start = Instant::now();
        let mut flashes = Flashes::default();
        for (grade, key) in [(Grade::Perfect, 60), (Grade::Wrong, 66)] {
            lights.press_at(key, start);
            let judgement = Judgement {
                grade,
                key,
                note: None,
                measure: 0,
                pass: 0,
                offset_ms: None,
                timed: true,
                speed: 1.,
                at_ms: 0.,
            };
            flashes.add(&judgement, start);
        }
        let (view, cx) = cx.add_window_view(|_, _| Struck {
            lights,
            flashes,
            now: start,
        });
        cx.simulate_resize(size(px(580.), px(400.)));
        let at = |cx: &mut VisualTestContext, effects: Option<Effects>, ms: u64| {
            if let Some(effects) = effects {
                cx.update(|_, cx| cx.set_global(effects));
            }
            view.update(cx, |view, cx| {
                view.now = start + Duration::from_millis(ms);
                cx.notify();
            });
            cx.run_until_parked();
            painted(cx)
        };
        let over = FLASH.as_millis() as u64;
        // Never chosen, then off: the same quads, at the start and once all is over.
        let moments = [0, 50, 100, 200, over];
        let plain = moments.map(|ms| at(cx, None, ms));
        let off = Some(Effects::default());
        assert!(moments.map(|ms| at(cx, off, ms)) == plain);
        for strength in [Strength::Light, Strength::Medium, Strength::Strong] {
            let on = Some(Effects::new(strength));
            let drawn = moments.map(|ms| at(cx, on, ms));
            assert!(drawn[1].len() > plain[1].len(), "{strength:?}");
            assert!(drawn[4] == plain[4], "{strength:?}: nothing is left");
        }
        assert!(
            moments.map(|ms| at(cx, off, ms)) == plain,
            "switched off again"
        );
    }

    #[gpui_kit::test]
    fn the_keys_and_the_notes_stay_when_the_shade_changes_on_a_piece_paused(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            let identity = Identity::new("Gamme").themes([nocturne]);
            gpui_design_system::init(identity, cx);
        });
        let note = |key, hand| Note {
            key,
            velocity: 80,
            on_ms: 500.,
            off_ms: 1_500.,
            hand,
            part: 0,
            measure: 0,
            element: None,
        };
        let notes = vec![note(50, Hand::Left), note(64, Hand::Right)];
        let piece = Arc::new(Timeline::new(notes, vec![0.], 2_000.));
        let (_, cx) = cx.add_window_view(|_, _| Paused(piece));
        cx.simulate_resize(size(px(580.), px(400.)));
        cx.run_until_parked();

        // The ground is the palette's, the black keys follow it; the white keys and the notes keep
        // their colours in both shades.
        let ground = |shade| theme::nocturne(shade).card;
        let kept = [
            Look::at_rest(),
            note_fill(hex(theme::ACCENT)),
            note_fill(hex(theme::SECOND)),
        ];
        let of = |quads: &[(Bounds<ScaledPixels>, Background)], fill: Background| {
            quads.iter().filter(|(_, f)| *f == fill).count()
        };
        let count = |quads: &[_]| kept.map(|fill| of(quads, fill));
        let black = |shade| lit_from_above(Look::of(&theme::nocturne(shade)).black, 0.06);
        let dark = painted(cx);
        assert_eq!(dark[0].1, ground(Shade::Dark).into());
        // Two octaves at rest and a white key on each side, 16 with 10 black ones; a note in each
        // hand.
        assert_eq!(count(&dark), [16, 1, 1]);
        assert_eq!(of(&dark, black(Shade::Dark)), 10);
        cx.update(|_, cx| {
            let light = Appearance {
                source: Source::Theme(theme::ID.into()),
                shade: Shade::Light,
            };
            appear(light, cx);
        });
        // At every frame of the kit's cross-fade, and once it is over.
        for frame in 0..60 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.run_until_parked();
            let quads = painted(cx);
            assert_eq!(count(&quads), count(&dark), "frame {frame}");
            assert!(
                quads.iter().map(|q| q.0).eq(dark.iter().map(|q| q.0)),
                "frame {frame}: everything stays where it was"
            );
        }
        let light = painted(cx);
        assert_eq!(light[0].1, ground(Shade::Light).into(), "it was repainted");
        assert_eq!(of(&light, black(Shade::Light)), 10);
    }
}
