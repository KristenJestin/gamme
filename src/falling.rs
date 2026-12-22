//! The falling notes: each note drops toward the key that plays it, its length how long it is
//! held, and reaches the keyboard at the moment it is due. Drawn at every frame in one canvas, in
//! pixel art (#29): everything lies on a grid of [`CELL`] pixels, a cell the art's pixel, so that
//! each is a whole number of the screen's pixels at every whole scale.
//!
//! The right hand is the accent, the left the second colour; a note on a black key is darker. A
//! note is outlined in a darker shade of its colour, lit along its left edge, and dithered at its
//! top, where it ends. A key sounds in its hand's colour while the piece plays it, and in the hit
//! colour while it is lit from outside ([`Lights`]: the keys the player strikes); a key that
//! sounds is pressed: it sinks into its front edge. The black keys are the night's colour, or a
//! slate where the night would melt into the ground above them.
//!
//! A judgement (`flash.rs`) flashes in its grade's colour on the note it judged, while that note
//! is near the keys, and on its key, and its word rises over the key and fades, a cell at a time:
//! one word for the notes of a chord judged alike.
//!
//! The hit effects (`effects.rs`) are drawn over them when they are chosen; off, as they are by
//! default, nothing here changes.

use std::sync::Arc;
use std::time::Instant;

use gpui_design_system::Palette;
use gpui_design_system::color::{contrast, hex, mix};
use gpui_kit::*;

use crate::effects::{self, Effects};
use crate::flash::{self, Flashes, Inks};
use crate::keyboard::{Keyboard, Lights, is_black};
use crate::meter;
use crate::pixel::{self, CELL};
use crate::theme;
use crate::timeline::{Hand, Timeline};

/// How much of the piece the falling area shows ahead of now, in ms at its own tempo.
pub const LOOKAHEAD_MS: f64 = 3_000.;

/// How many cells a key's front edge is high; a pressed key sinks by as much.
pub const LIP: f32 = 2.;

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

    /// The outline of a note of `color`.
    fn outline(color: Hsla) -> Hsla {
        mix(color, hex(theme::NIGHT), 0.55)
    }

    /// The lit left edge of a note, and of a white key at rest.
    fn light(color: Hsla) -> Hsla {
        mix(color, hex(0xFFFFFF), 0.4)
    }
}

/// A rectangle in whole cells, from the canvas's top left corner.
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

/// Where things go in a canvas of `width` by `height` pixels, in cells.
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
}

impl Layout {
    pub fn new(keyboard: Keyboard, width: f32, height: f32) -> Self {
        let (width, height) = ((width / CELL).floor(), (height / CELL).floor());
        let whites = keyboard.whites().max(1) as f32;
        let white = (width / whites).floor().max(1.);
        let keys = (height * 0.2)
            .clamp(40. / CELL, 120. / CELL)
            .min(height)
            .round();
        Self {
            keyboard,
            wide: width,
            left: ((width - white * whites) / 2.).floor().max(0.),
            white,
            area: (height - keys).max(0.),
            keys,
        }
    }

    /// The keyboard's width.
    pub fn across(&self) -> f32 {
        self.white * self.keyboard.whites() as f32
    }

    /// The left edge and the width of `key`.
    pub fn key(&self, key: u8) -> (f32, f32) {
        let (left, width) = self.keyboard.place(key);
        (
            (self.left + left * self.white).round(),
            (width * self.white).round(),
        )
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
        self.area / LOOKAHEAD_MS as f32
    }

    /// Where a note from `on_ms` to `off_ms` is drawn at `position`, cut to the falling area;
    /// none when it is not in it.
    fn note(&self, key: u8, on_ms: f64, off_ms: f64, position: f64) -> Option<Rect> {
        if off_ms <= position || on_ms > position + LOOKAHEAD_MS || !self.keyboard.shows(key) {
            return None;
        }
        let y = |ms: f64| (self.area - (ms - position) as f32 * self.per_ms()).round();
        let bottom = y(on_ms).min(self.area);
        let top = y(off_ms).max(0.);
        let (x, w) = self.key(key);
        // A cell apart from its neighbours, and from the note after it on the same key.
        Some(Rect::new(
            x + 1.,
            top,
            (w - 2.).max(1.),
            (bottom - top - 1.).max(2.),
        ))
    }
}

/// The cells of a note of `color` in `rect`: its outline, its body, its lit left edge and the
/// dither of its top two rows. A note too thin for an inside is its outline.
fn note_cells(rect: Rect, color: Hsla) -> Vec<(Rect, Hsla)> {
    let outline = Look::outline(color);
    let mut cells = vec![(rect, outline)];
    if rect.w < 3. || rect.h < 3. {
        return cells;
    }
    let inside = Rect::new(rect.x + 1., rect.y + 1., rect.w - 2., rect.h - 2.);
    cells.push((inside, color));
    cells.push((
        Rect::new(inside.x, inside.y, 1., inside.h),
        Look::light(color),
    ));
    // A checkerboard of the outline over the first two rows: the note's end, frayed.
    for row in 0..2u8.min(inside.h as u8) {
        let y = inside.y + f32::from(row);
        let mut x = inside.x + 1. + f32::from(row % 2);
        while x < inside.x + inside.w {
            cells.push((Rect::new(x, y, 1., 1.), outline));
            x += 2.;
        }
    }
    cells
}

/// `pixels` on the grid: the nearest whole number of cells.
fn on_grid(pixels: f32) -> f32 {
    (pixels / CELL).round() * CELL
}

/// How tall a word's box is: its line, in whole cells.
fn word_tall() -> f32 {
    (flash::WORD_SIZE * 1.2 / CELL).ceil() * CELL
}

/// Where a word `text` pixels wide goes over the keys whose middle is at `middle`, risen by `rise`
/// (0 to 1) from the bottom of an area `area` cells high, in a canvas `width` wide: whole cells.
fn word_place(middle: f32, text: f32, rise: f32, area: f32, width: f32) -> flash::Place {
    let wide = ((text + 2. * flash::WORD_PAD) / CELL).ceil() * CELL;
    let most = (((width - wide) / CELL).floor() * CELL).max(0.);
    flash::Place {
        left: on_grid(middle - wide / 2.).clamp(0., most),
        top: on_grid(area * CELL - CELL - word_tall() - flash::RISE * rise),
        wide,
    }
}

/// The falling notes of `timeline` at `position`, over its keyboard, filling their parent, with
/// the judgements of `flashes` as they stand at `now`; their words in the title face.
pub fn falling(
    timeline: Arc<Timeline>,
    keyboard: Keyboard,
    position: f64,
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
                lights: &lights,
                flashes: &flashes,
                now,
                effects: effects::current(cx),
            };
            let started = meter::start();
            paint(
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
    // The canvas paints its words in the text style around it.
    div()
        .size_full()
        .font_family(pixel::FACE)
        .text_size(px(flash::WORD_SIZE))
        .child(notes)
}

/// What is lit and judged from outside the piece, at the frame's moment.
struct Shown<'a> {
    lights: &'a Lights,
    flashes: &'a Flashes,
    now: Instant,
    effects: Effects,
}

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
) {
    let (now, effects) = (shown.now, shown.effects);
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let layout = Layout::new(keyboard, width, height);
    // The grid starts on a whole pixel of the window.
    let origin = point(bounds.origin.x.round(), bounds.origin.y.round());
    let mut quad = |rect: Rect, color: Hsla| {
        let at = point(origin.x + px(rect.x * CELL), origin.y + px(rect.y * CELL));
        let size = size(px(rect.w * CELL), px(rect.h * CELL));
        window.paint_quad(fill(Bounds::new(at, size), color));
    };

    quad(
        Rect::new(0., 0., (width / CELL).ceil(), (height / CELL).ceil()),
        look.ground,
    );
    // A line above each C, and across at each measure to come.
    for key in keyboard.keys().filter(|key| key % 12 == 0) {
        let (x, _) = layout.key(key);
        quad(Rect::new(x, 0., 1., layout.area), look.line);
    }
    let first = timeline.measure_at(position);
    for measure in first + 1.. {
        let Some(at) = timeline.measure_start_ms(measure) else {
            break;
        };
        if at > position + LOOKAHEAD_MS {
            break;
        }
        let y = (layout.area - (at - position) as f32 * layout.per_ms()).round();
        quad(Rect::new(layout.left, y, layout.across(), 1.), look.line);
    }

    // The notes on white keys first: those on black keys lie over them, as their keys do.
    let coming = &timeline.notes()[..timeline
        .notes()
        .partition_point(|note| note.on_ms <= position + LOOKAHEAD_MS)];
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
                let color = Look::hand(note.hand, black);
                let color = match shown.flashes.on_note(index, now) {
                    Some(f) if (note.on_ms - position).abs() <= flash::NEAR_MS => {
                        mix(color, look.inks.get(f.grade), flash::TINT * f.strength(now))
                    }
                    _ => color,
                };
                for (cell, color) in note_cells(rect, color) {
                    quad(cell, color);
                }
            }
        }
    }
    // Now: a dashed line across, where the notes meet the keys.
    let columns = (width / CELL).ceil();
    let mut x = 0.;
    while x < columns {
        quad(Rect::new(x, layout.area - 1., 2., 1.), look.now);
        x += 4.;
    }

    // The keys: a key struck by the player is the hit colour, one the piece plays its hand's;
    // either is pressed. A key judged takes its grade's colour, fading. With each, how many cells
    // of its front edge show (none pressed, but as it bounces), and how far aside it shakes.
    let pose = |key: u8, idle: Hsla| {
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
        (color, down, lip, aside)
    };
    let (top, keys) = (layout.area, layout.keys);
    let night = hex(theme::NIGHT);
    for key in keyboard.keys().filter(|&key| !is_black(key)) {
        let (x, w) = layout.key(key);
        let (fill, down, lip, aside) = pose(key, look.white);
        let sink = LIP - lip;
        quad(Rect::new(x, top, w, keys), look.gap);
        let x = layout.shaken(x, w, aside);
        quad(Rect::new(x + 1., top + sink, w - 1., keys - 1. - LIP), fill);
        quad(
            Rect::new(x + 1., top + keys - 1. - LIP + sink, w - 1., LIP - sink),
            mix(fill, night, 0.22),
        );
        if !down {
            quad(
                Rect::new(x + 1., top, 1., keys - 1. - LIP),
                Look::light(fill),
            );
        }
    }
    let black_height = (keys * 0.62).round();
    let paper = hex(theme::PAPER);
    for key in keyboard.keys().filter(|&key| is_black(key)) {
        let (x, w) = layout.key(key);
        let (fill, down, lip, aside) = pose(key, look.black);
        quad(Rect::new(x, top, w, black_height), look.rim);
        let x = layout.shaken(x, w, aside);
        quad(
            Rect::new(x + 1., top, (w - 2.).max(1.), black_height - 1.),
            fill,
        );
        if lip > 0. {
            quad(
                Rect::new(x + 1., top + black_height - 1. - lip, (w - 2.).max(1.), lip),
                mix(fill, paper, 0.22),
            );
        }
        if !down {
            quad(
                Rect::new(x + 1., top, 1., black_height - 1. - LIP),
                mix(fill, paper, 0.12),
            );
        }
    }

    effects::draw(
        effects,
        shown.flashes,
        shown.lights,
        now,
        &layout,
        &look.inks,
        &mut quad,
    );

    // The words, over the keys they say, rising as they fade, a cell at a time; the newest
    // nearest the keys, an older one in its way lifted over it. Each sits on whole cells.
    let style = window.text_style();
    let font_size = px(flash::WORD_SIZE);
    let tall = word_tall();
    let mut said: Vec<flash::Place> = Vec::new();
    for word in shown.flashes.words(now).iter().rev() {
        if !keyboard.shows(word.low) || !keyboard.shows(word.high) {
            continue;
        }
        let (low, _) = layout.key(word.low);
        let (high, high_width) = layout.key(word.high);
        let middle = (low + high + high_width) / 2. * CELL;
        let text = SharedString::from(word.grade.word());
        let run = TextRun {
            color: look.inks.get(word.grade).opacity(word.flash.strength(now)),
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
        let at = point(origin.x + px(place.left), origin.y + px(place.top.max(0.)));
        // On the ground's colour: a word over the note it judged, tinted alike, still reads.
        let ground = look
            .ground
            .opacity(flash::WORD_GROUND * word.flash.strength(now));
        window.paint_quad(fill(
            Bounds::new(at, size(px(place.wide), px(tall))),
            ground,
        ));
        // A word that cannot be shaped is not said; the flash on the key still shows.
        let text_at = point(at.x + px(((place.wide - wide) / 2.).round()), at.y);
        let _ = pixel::greyscale(window, cx, |window, cx| {
            line.paint(text_at, px(tall), TextAlign::Left, None, window, cx)
        });
    }

    // A step of the combo, over the middle of the keys, halfway up: on the ground's colour as
    // the words are, at a whole number of times the face's size.
    if let Some(counter) = effects.counter(shown.flashes, now) {
        let text = SharedString::from(counter.text);
        let run = TextRun {
            color: hex(theme::ACCENT).opacity(counter.opacity),
            ..style.to_run(text.len())
        };
        let line = window
            .text_system()
            .shape_line(text, font_size * counter.times, &[run], None);
        let tall = tall * counter.times;
        let wide = ((f32::from(line.width()) + 2. * flash::WORD_PAD) / CELL).ceil() * CELL;
        let middle = (layout.left + layout.across() / 2.) * CELL;
        let top = on_grid(layout.area * CELL / 2. - tall / 2.) - counter.rise * CELL;
        let at = point(
            origin.x + px(on_grid(middle - wide / 2.).max(0.)),
            origin.y + px(top.max(0.)),
        );
        window.paint_quad(fill(
            Bounds::new(at, size(px(wide), px(tall))),
            look.ground.opacity(flash::WORD_GROUND * counter.opacity),
        ));
        let text_at = point(at.x + px(flash::WORD_PAD), at.y);
        let _ = pixel::greyscale(window, cx, |window, cx| {
            line.paint(text_at, px(tall), TextAlign::Left, None, window, cx)
        });
    }
}

#[cfg(test)]
mod tests {
    // Not `gpui_kit::*`: its own `test` attribute would come with it.
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gpui_design_system::appearance::{Appearance, Source, appear};
    use gpui_design_system::color::{contrast, hex};
    use gpui_design_system::omarchy::palette_from_toml;
    use gpui_design_system::theme::Shade;
    use gpui_design_system::{Identity, Theme, palette};
    use gpui_kit::{
        Bounds, Context, Hsla, IntoElement, ParentElement as _, Render, ScaledPixels, Styled as _,
        TestAppContext, VisualTestContext, Window, div, px, size,
    };

    use super::{
        CELL, KEY_CONTRAST, LOOKAHEAD_MS, Layout, Look, Rect, falling, note_cells, on_grid,
        word_place, word_tall,
    };
    use crate::effects::{Effects, Strength};
    use crate::flash::{self, FLASH, Flashes};
    use crate::judge::{Grade, Judgement};
    use crate::keyboard::{Keyboard, Lights};
    use crate::theme;
    use crate::timeline::{Hand, Note, Timeline};

    /// Two octaves from C3, 14 white keys of 5 cells in 72 cells, over 125 cells of height.
    fn layout() -> Layout {
        Layout::new(Keyboard::fit(48, 71), 290., 500.)
    }

    #[test]
    fn the_keyboard_is_centred_on_whole_cells() {
        let layout = layout();
        assert_eq!(CELL, 4.);
        assert_eq!((layout.white, layout.left), (5., 1.));
        assert_eq!((layout.area, layout.keys), (100., 25.));
        assert_eq!(layout.key(48), (1., 5.));
        // C#3 across the line between C3 and D3 (at 6): from 4.5 cells, rounded.
        assert_eq!(layout.key(49), (5., 3.));
    }

    #[test]
    fn a_note_reaches_the_keys_when_it_is_due() {
        let layout = layout();
        // Due in half the look-ahead: its start is halfway down, it lasts 300 ms (10 cells).
        let half = LOOKAHEAD_MS / 2.;
        let rect = layout.note(60, half, half + 300., 0.).unwrap();
        assert_eq!(rect, Rect::new(37., 40., 3., 9.));
        // Sounding now: its bottom is on the keys, and what has sounded is gone.
        let now = layout.note(60, 0., 900., 300.).unwrap();
        assert_eq!(now.y + now.h + 1., layout.area);
        assert_eq!(now.h, 19.);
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
    fn a_note_is_outlined_lit_and_dithered_inside_itself() {
        let rect = Rect::new(10., 20., 5., 8.);
        let cells = note_cells(rect, hex(0x7C5CFF));
        // Outline, body, lit edge, then the dither: every cell inside the note.
        assert_eq!(cells[0].0, rect);
        assert_eq!(cells[1].0, Rect::new(11., 21., 3., 6.));
        for (cell, _) in &cells {
            assert!(
                cell.x >= rect.x && cell.x + cell.w <= rect.x + rect.w,
                "{cell:?}"
            );
            assert!(
                cell.y >= rect.y && cell.y + cell.h <= rect.y + rect.h,
                "{cell:?}"
            );
            assert_eq!((cell.x.fract(), cell.y.fract()), (0., 0.), "on the grid");
        }
        // Too thin for an inside: only its outline.
        assert_eq!(
            note_cells(Rect::new(0., 0., 2., 9.), hex(0x7C5CFF)).len(),
            1
        );
    }

    #[test]
    fn a_note_is_on_whole_cells_at_every_moment() {
        let layout = layout();
        for step in 0..200 {
            let position = f64::from(step) * 7.3;
            for key in [48, 49, 60, 71] {
                if let Some(rect) = layout.note(key, 900., 1_333., position) {
                    for value in [rect.x, rect.y, rect.w, rect.h] {
                        assert_eq!(value.fract(), 0., "{rect:?} at {position}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_word_is_on_whole_cells_inside_the_canvas_as_it_rises() {
        let width = 290.;
        for step in 0..=20 {
            let rise = step as f32 / 20.;
            for middle in [2., 91.3, 288.] {
                let place = word_place(middle, 47.3, rise, 100., width);
                for value in [place.left, place.top, place.wide, word_tall()] {
                    assert_eq!((value / CELL).fract(), 0., "{place:?}");
                }
                assert!(place.left >= 0. && place.left + place.wide <= width);
                assert!(place.wide >= 47.3 + 2. * flash::WORD_PAD);
            }
        }
        // It starts a cell over the keys, and rises.
        let top = |rise| word_place(91., 47., rise, 100., width).top;
        assert_eq!(top(0.) + word_tall() + CELL, 100. * CELL);
        assert_eq!(top(0.) - top(1.), flash::RISE);
    }

    #[test]
    fn a_word_rises_a_whole_cell_at_a_time() {
        assert_eq!(on_grid(13.9), 12.);
        assert_eq!(on_grid(14.1), 16.);
        assert_eq!(on_grid(-2.1), -4.);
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
    fn painted(cx: &mut VisualTestContext) -> Vec<(Bounds<ScaledPixels>, Hsla)> {
        cx.update(|window, _| window.painted_quads())
            .iter()
            .filter_map(|quad| Some((quad.bounds, quad.background.as_solid()?)))
            .collect()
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
        let kept = [theme::PAPER, theme::ACCENT, theme::SECOND].map(hex);
        let of = |quads: &[(Bounds<ScaledPixels>, Hsla)], color: Hsla| {
            quads.iter().filter(|(_, c)| *c == color).count()
        };
        let count = |quads: &[_]| kept.map(|color| of(quads, color));
        let black = |shade| Look::of(&theme::nocturne(shade)).black;
        let dark = painted(cx);
        assert_eq!(dark[0].1, ground(Shade::Dark));
        // Two octaves at rest: 14 white keys and 10 black ones; a note in each hand.
        assert_eq!(count(&dark), [14, 1, 1]);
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
        assert_eq!(light[0].1, ground(Shade::Light), "it was repainted");
        assert_eq!(of(&light, black(Shade::Light)), 10);
    }
}
