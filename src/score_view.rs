//! The score on screen, as the play screen holds it: its pages as images, and over them, drawn
//! every frame, the measure being played, the cursor, the notes that sound, and the judgements
//! on the notes they judged (`flash.rs`), fading.
//!
//! For the warm-up (`warm_up.rs`) it is read, not played: no cursor, the pages dimmed but what their
//! system starts with, and the notes asked, in colour ([`Reading`]).
//!
//! The pages are rasterized off the main thread, again when the window's width, what stands beside
//! the score (the ladder), the zoom or the theme's ink changes; meanwhile the images already there
//! are drawn at the new size, so a resize never waits for them. Those of a long score are not all
//! kept: the pages in view, those the play goes to, then those around, up to [`MOST`]. The view goes
//! to a page once it is drawn, so that none is seen blank. The play screen passes on `+` and `-` (zoom out and back) and
//! `0` (fit the width).

use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use gpui_design_system::color::{hex, readable};
use gpui_design_system::theme::{radius, target_palette};
use gpui_design_system::{Palette, Skeleton, Type as _, awaiting, palette, space};
use gpui_kit::*;

use crate::clock::Spans;
use crate::flash::{self, Flash, Inks};
use crate::pixel::{self, Greyscale};
use crate::raster;
use crate::score::{Cursor, Moment, Placed, Score};
use crate::theme;
use crate::timeline::BARLINE_MS;

/// Around the pages and between them.
const PAGE_GAP: Pixels = space::XL;
/// The widest a page is drawn, at full zoom.
const PAGE_MAX: f32 = 1600.;
const ZOOM_STEP: f32 = 1.15;
const ZOOM_MIN: f32 = 0.5;
/// The least kept over the system followed: the cursor goes a little past it.
const ABOVE_SYSTEM: f32 = 8.;
/// How far the view goes toward the cursor at each frame while it follows it.
const FOLLOW: f32 = 0.12;

/// The most the images of the pages weigh, in bytes, but for those in view and those the view goes
/// to, always kept. The window makes a copy of each to draw it, so they cost twice this. It holds the
/// seven pages of the longest piece Gamme publishes at their widest, on a screen that draws at twice
/// the size (328 MiB), and four times as many on one that does not.
const MOST: usize = 384 << 20;
/// How many pages the play comes to are drawn before those around the view.
const AHEAD: usize = 4;
/// How many pages are drawn at once when none is waited for.
const AT_ONCE: usize = 4;

/// The size of a note's name over it, in pixels.
const NAME_SIZE: f32 = 13.;

/// Where the play is, read by the score at every frame. The clock is one.
pub trait Playhead: 'static {
    /// The position in the piece, in ms at the piece's own tempo, as Verovio's timemap counts.
    fn position(&self) -> f64;
    /// Whether it moves: the score is drawn every frame, the view following the cursor, while
    /// it does.
    fn moving(&self) -> bool;
    /// The measures it goes round, in the order of play: it comes back to the start of each.
    fn looped(&self) -> Spans {
        Spans::NONE
    }
}

/// Where the score is read for a piece that stands at `position`. The score counts as the timemap
/// does, a rounding after the notes at some barlines (`timeline.rs`): a piece that stands on such
/// a barline is at the start of the measure, not at the end of the one before.
fn read_at(score: &Score, position: f64) -> f64 {
    let measures = score.measures();
    let next = measures.partition_point(|measure| measure.at <= position);
    match measures.get(next) {
        Some(measure) if measure.at - position <= BARLINE_MS => measure.at,
        _ => position,
    }
}

/// The judgements shown on the notes: the flashes, and the head of each note of the timeline
/// (by its place there) on the pages.
struct Judged {
    flashes: flash::Shared,
    heads: Vec<Option<Placed>>,
}

/// How strong the pages are while a note of theirs is asked.
const DIM: f32 = 0.45;

/// The least contrast of a lit note with its page.
const LIT_CONTRAST: f32 = 4.5;

/// The ink of what is lit on the score while it is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LitInk {
    Right,
    Left,
    Hit,
    Fail,
}

impl LitInk {
    fn of(self, p: &Palette) -> Hsla {
        let ink = match self {
            LitInk::Right => hex(theme::ACCENT),
            LitInk::Left => hex(theme::SECOND),
            LitInk::Hit => hex(theme::HIT),
            LitInk::Fail => p.fail,
        };
        readable(ink, p.card, LIT_CONTRAST)
    }
}

/// Something of a page drawn again over it, in colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Lit {
    /// What is drawn: a note's head, a key signature's sign.
    pub from: Placed,
    /// How far from there it is drawn, right and down the page: the key struck beside a note.
    pub moved: (f32, f32),
    pub ink: LitInk,
    /// Said over it.
    pub name: Option<SharedString>,
}

/// The score as it is read, not played.
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    /// Drawn in this order.
    pub lit: Vec<Lit>,
    /// Whether the pages are dimmed, but this part of them.
    pub dim: bool,
    pub clear: Option<Placed>,
    /// The measure kept in view, across its system.
    pub at: Option<Placed>,
}

/// What is lit, as images of its own: made again when something of `of` changes.
struct LitImages {
    /// With what each one's page was drawn for.
    of: (Reading, Vec<Option<Look>>, [Rgba; 4]),
    /// By their place in [`Reading::lit`]: the image, and where it is on its page, in its units.
    images: Vec<Option<(Arc<RenderImage>, [f32; 4])>>,
}

impl LitImages {
    fn drawn(self) -> impl Iterator<Item = Arc<RenderImage>> {
        self.images.into_iter().flatten().map(|(image, _)| image)
    }
}

/// Gives images back to the windows: once none is being updated, which would keep them.
fn give_back(images: Vec<Arc<RenderImage>>, cx: &mut App) {
    cx.defer(move |cx| {
        for image in images {
            cx.drop_image(image, None);
        }
    });
}

/// What the pages are rasterized for: their width in device pixels and their ink.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    width: u32,
    ink: Rgba,
}

/// A page's image, and what it was drawn for.
struct Drawn {
    image: Arc<RenderImage>,
    look: Look,
}

/// Where the pages are down the score, from top to bottom, and the height of the view.
struct Layout {
    pages: Vec<Range<f32>>,
    view: f32,
}

impl Layout {
    /// How far down the view goes at most.
    fn foot(&self) -> f32 {
        let last = self.pages.last().map_or(0., |last| last.end);
        (last + f32::from(PAGE_GAP) - self.view).max(0.)
    }

    /// The pages seen while the view is scrolled from `from` to `to`.
    fn seen(&self, from: f32, to: f32) -> Range<usize> {
        let first = self.pages.partition_point(|page| page.end <= from);
        let after = self
            .pages
            .partition_point(|page| page.start < to + self.view);
        first..after.max(first)
    }
}

/// The pages whose images are kept, those wanted first before the others.
struct Wanted {
    pages: Vec<usize>,
    /// How many of them are waited for: in view, or where the view goes.
    now: usize,
}

pub struct ScoreView {
    score: Arc<Score>,
    playhead: Box<dyn Playhead>,
    zoom: f32,
    /// The width taken beside the score, that its pages leave.
    beside: Pixels,
    /// By page: none while it is not kept, or not drawn yet.
    images: Vec<Option<Drawn>>,
    /// Whether any page was drawn.
    begun: bool,
    /// The width of a page at the last frame.
    wide: f32,
    /// What is being drawn now, off the main thread.
    drawing: Option<Look>,
    /// Images replaced, given back to the window at the next frame.
    retired: Vec<Arc<RenderImage>>,
    /// Whether the cursor was brought into view since the score was shown.
    shown: bool,
    /// What stands around the score changed: the room it has is known once it is laid out, a frame
    /// later, and the cursor is brought into view again then.
    settling: bool,
    /// The measure (its number in the order of play) the view was last at: a still cursor that
    /// moves to another one (a seek) is brought into view.
    followed: Option<usize>,
    /// The window's size at the last frame: with another, the cursor is brought into view again,
    /// unless the player scrolled away from it.
    window: Size<Pixels>,
    /// Where the view was last scrolled to for the cursor.
    placed: f32,
    /// In a window lower than this, the pages are drawn smaller if a whole system needs it.
    whole_under: Option<Pixels>,
    /// The height of the view the pages were last fitted to: known once what stands around the
    /// score is laid out, and without a limit until then.
    room: f32,
    scroll: ScrollHandle,
    judged: Option<Judged>,
    /// What is lit while the score is read; none while it is played.
    reading: Option<Reading>,
    lit: Option<LitImages>,
}

impl ScoreView {
    pub fn new(score: Arc<Score>, playhead: Box<dyn Playhead>) -> Self {
        let images = score.pages().iter().map(|_| None).collect();
        Self {
            score,
            playhead,
            judged: None,
            reading: None,
            lit: None,
            zoom: 1.,
            beside: px(0.),
            images,
            begun: false,
            wide: 0.,
            drawing: None,
            retired: Vec::new(),
            shown: false,
            settling: false,
            followed: None,
            window: Size::default(),
            placed: 0.,
            whole_under: None,
            room: f32::INFINITY,
            scroll: ScrollHandle::new(),
        }
    }

    /// Shows the judgements of `flashes` on the notes judged, `heads` the head of each note of
    /// the timeline, by its place there.
    pub fn judged(mut self, flashes: flash::Shared, heads: Vec<Option<Placed>>) -> Self {
        self.judged = Some(Judged { flashes, heads });
        self
    }

    /// Has the score read rather than played, or played again. What is read is brought into view
    /// when it is on another system than before.
    pub fn set_reading(&mut self, reading: Option<Reading>, cx: &mut Context<Self>) {
        let system = |reading: &Option<Reading>| {
            let at = reading.as_ref()?.at?;
            Some((at.page, at.area.top))
        };
        if reading.is_some() != self.reading.is_some() || system(&reading) != system(&self.reading)
        {
            self.shown = false;
        }
        self.reading = reading;
        if self.reading.is_none() {
            // Not at the next frame: what is shown now may leave the score out.
            let lit = self.unlit();
            give_back(lit, cx);
        }
        cx.notify();
    }

    /// Takes what is lit, and all that waits to be given back.
    fn unlit(&mut self) -> Vec<Arc<RenderImage>> {
        let mut images = std::mem::take(&mut self.retired);
        images.extend(self.lit.take().into_iter().flat_map(LitImages::drawn));
        images
    }

    #[cfg(test)]
    pub fn reading(&self) -> Option<&Reading> {
        self.reading.as_ref()
    }

    /// The images of the pages kept.
    #[cfg(test)]
    fn images(&self) -> Vec<Arc<RenderImage>> {
        let drawn = self.images.iter().flatten();
        drawn.map(|drawn| drawn.image.clone()).collect()
    }

    /// Draws what is lit, unless it is drawn already, where its page is.
    fn light(&mut self, cx: &App) {
        let p = target_palette(cx);
        let inks = [LitInk::Right, LitInk::Left, LitInk::Hit, LitInk::Fail];
        let inks = inks.map(|ink| ink.of(&p).to_rgb());
        let wanted = self.reading.clone().map(|reading| {
            let look = |lit: &Lit| Some(self.images.get(lit.from.page)?.as_ref()?.look);
            let looks = reading.lit.iter().map(look).collect();
            (reading, looks, inks)
        });
        if self.lit.as_ref().map(|lit| &lit.of) == wanted.as_ref() {
            return;
        }
        if let Some(old) = self.lit.take() {
            self.retired.extend(old.drawn());
        }
        let Some(of) = wanted else {
            return;
        };
        let image = |lit: &Lit| {
            let page = &self.images.get(lit.from.page)?.as_ref()?.image;
            let k = page.size(0).width.0 as f32 / self.score.page_size(lit.from.page).0;
            let a = lit.from.area;
            let area = [a.left, a.top, a.width(), a.height()].map(|at| at * k);
            let (image, place) = raster::part(page, area, lit.ink.of(&p).to_rgb())?;
            Some((Arc::new(image), place.map(|at| at / k)))
        };
        let images = of.0.lit.iter().map(image).collect();
        self.lit = Some(LitImages { of, images });
    }

    /// What is lit on `page`, drawn `k` times the size it has there, with the names over it.
    fn lit(&self, page: usize, k: f32, window: &Window, p: &Palette) -> Vec<AnyElement> {
        let (Some(reading), Some(lit)) = (&self.reading, &self.lit) else {
            return Vec::new();
        };
        let mut drawn = Vec::new();
        let mut said: Vec<flash::Place> = Vec::new();
        for (at, (lit, image)) in reading.lit.iter().zip(&lit.images).enumerate() {
            let Some((image, [left, top, wide, high])) = image else {
                continue;
            };
            if lit.from.page != page {
                continue;
            }
            let (x, y) = ((left + lit.moved.0) * k, (top + lit.moved.1) * k);
            drawn.push(
                div()
                    .id(("score-lit", at))
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .w(px(wide * k))
                    .h(px(high * k))
                    .child(img(image.clone()).size_full())
                    .test_support()
                    .into_any_element(),
            );
            let Some(name) = &lit.name else {
                continue;
            };
            let run = window.text_style().to_run(name.len());
            let line = window
                .text_system()
                .shape_line(name.clone(), px(NAME_SIZE), &[run], None);
            let tall = (NAME_SIZE * 1.3).round();
            let wide_name = f32::from(line.width()) + 2. * flash::WORD_PAD;
            let left = x + (wide * k - wide_name) / 2.;
            let place = flash::lift(&said, left, wide_name, y - tall - 2., tall);
            said.push(place);
            drawn.push(
                div()
                    .absolute()
                    .left(px(place.left))
                    .top(px(place.top))
                    .px(px(flash::WORD_PAD))
                    .rounded(px(3.))
                    .bg(p.card.opacity(flash::WORD_GROUND))
                    .whitespace_nowrap()
                    .text_size(px(NAME_SIZE))
                    .line_height(px(tall))
                    .semibold()
                    .text_color(lit.ink.of(p))
                    .child(name.clone())
                    .into_any_element(),
            );
        }
        drawn
    }

    /// The score it shows.
    pub fn score(&self) -> &Arc<Score> {
        &self.score
    }

    /// Whether the cursor is in view for good: no frame is asked for to bring it there.
    #[cfg(test)]
    pub fn rests(&self) -> bool {
        self.shown && !self.settling
    }

    /// The judgements showing at `now`, each with the head of its note.
    fn marks(&self, now: Instant) -> Vec<(Flash, Placed)> {
        let Some(judged) = &self.judged else {
            return Vec::new();
        };
        judged
            .flashes
            .borrow()
            .live(now)
            .filter_map(|flash| Some((*flash, (*judged.heads.get(flash.note?)?)?)))
            .collect()
    }

    /// Brings the cursor into view at the next frame, as when the score is first shown: the
    /// score comes back from another view, or the cursor jumped while it was still.
    pub fn reveal(&mut self, cx: &mut Context<Self>) {
        self.shown = false;
        self.settling = true;
        cx.notify();
    }

    /// Leaves `beside` of the window's width to what stands beside the score. The pages change
    /// size with it, so the cursor is brought into view again, played or still.
    pub fn set_beside(&mut self, beside: Pixels, cx: &mut Context<Self>) {
        if self.beside != beside {
            self.beside = beside;
            self.reveal(cx);
        }
    }

    /// Has every system seen whole in a window lower than `under`, the pages drawn smaller if they
    /// must; none: at their own size, whatever the window's height.
    pub fn set_whole_under(&mut self, under: Option<Pixels>, cx: &mut Context<Self>) {
        self.whole_under = under;
        self.room = f32::INFINITY;
        self.reveal(cx);
    }

    pub fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Back to a zoom [`ScoreView::zoom`] gave.
    pub fn set_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        self.zoom = zoom;
        cx.notify();
    }

    /// `+` or `=`, `-`, `0`: zooms, and says whether the key was one of them.
    pub fn zoom_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let zoom = match key {
            "+" | "=" => self.zoom * ZOOM_STEP,
            "-" => self.zoom / ZOOM_STEP,
            "0" => 1.,
            _ => return false,
        };
        self.zoom = zoom.clamp(ZOOM_MIN, 1.);
        cx.notify();
        true
    }

    /// The width a page is drawn at, in logical pixels.
    fn page_width(&self, window: &Window) -> f32 {
        let width = window.viewport_size().width - self.beside;
        let room = f32::from(width) - 2. * f32::from(PAGE_GAP);
        let width = room.clamp(1., PAGE_MAX);
        let low = |under: Pixels| window.viewport_size().height < under;
        let whole = match self.whole_under.is_some_and(low) {
            // Never smaller than the zoom goes: a system is to be read, not only seen.
            true => self.whole_width().max(width * ZOOM_MIN),
            false => f32::INFINITY,
        };
        // Zoomed out from there, so that each step is seen.
        (width.min(whole) * self.zoom).max(width * ZOOM_MIN)
    }

    /// The width of a page at which the tallest system fits in the view, the cursor with it.
    fn whole_width(&self) -> f32 {
        let tallest = self
            .score
            .measures()
            .iter()
            .map(|measure| measure.area.height() / self.score.page_size(measure.page).0)
            .fold(0., f32::max);
        (self.room - 2. * ABOVE_SYSTEM) / tallest
    }

    /// Rasterizes the pages `wanted` that are not drawn for `look`, some at a time, the last look
    /// asked for once those under way are done: those waited for first, all together.
    fn redraw(&mut self, look: Look, wanted: &Wanted, cx: &mut Context<Self>) {
        if self.drawing.is_some() {
            return;
        }
        let missing = |pages: &[usize], most: usize| -> Vec<usize> {
            let drawn = |page: usize| self.images[page].as_ref().map(|drawn| drawn.look);
            let pages = pages.iter().copied();
            pages
                .filter(|&page| drawn(page) != Some(look))
                .take(most)
                .collect()
        };
        let mut pages = missing(&wanted.pages[..wanted.now], usize::MAX);
        if pages.is_empty() {
            pages = missing(&wanted.pages, AT_ONCE);
        }
        if pages.is_empty() {
            return;
        }
        self.drawing = Some(look);
        let score = self.score.clone();
        cx.spawn(async move |this, cx| {
            let started = Instant::now();
            let images = cx
                .background_executor()
                .spawn(async move {
                    let images = raster::pages(&score, &pages, look.width, look.ink);
                    pages.into_iter().zip(images).collect::<Vec<_>>()
                })
                .await;
            this.update(cx, |this, cx| {
                timing(format_args!(
                    "rasterized {} pages {} px wide in {} ms",
                    images.len(),
                    look.width,
                    started.elapsed().as_millis()
                ));
                if !this.begun {
                    // The first images: the window keeps them after the score, unless told.
                    cx.on_release(|this, cx| {
                        let mut images = this.unlit();
                        let pages = this.images.drain(..).flatten();
                        images.extend(pages.map(|drawn| drawn.image));
                        give_back(images, cx);
                    })
                    .detach();
                }
                let mut old = Vec::new();
                for (page, image) in images {
                    let drawn = Drawn { image, look };
                    old.extend(this.images[page].replace(drawn).map(|drawn| drawn.image));
                }
                // Not at the next frame: the score may be hidden since, and draw none for long.
                give_back(old, cx);
                this.begun = true;
                this.drawing = None;
                cx.notify();
            })
        })
        .detach();
    }

    fn layout(&self, page_width: f32, window: &Window) -> Layout {
        let (gap, scale) = (f32::from(PAGE_GAP), window.scale_factor());
        let mut top = gap;
        let page = |page: usize| {
            let (width, height) = self.score.page_size(page);
            // As it is laid out, on whole device pixels: over many pages, a foot of the score counted
            // otherwise is never reached.
            let bottom = top + (height * page_width / width * scale).round() / scale;
            let place = top..bottom;
            top = bottom + gap;
            place
        };
        let pages = (0..self.images.len()).map(page).collect();
        // Not laid out yet, it is the window's at most.
        let view = match f32::from(self.scroll.bounds().size.height) {
            view if view > 0. => view,
            _ => f32::from(window.viewport_size().height),
        };
        Layout { pages, view }
    }

    /// How far down the view is.
    fn scrolled(&self) -> f32 {
        -f32::from(self.scroll.offset().y)
    }

    /// The pages in view: those at the foot of the score when it is now shorter than that.
    fn seen(&self, layout: &Layout) -> Range<usize> {
        let current = self.scrolled().min(layout.foot());
        layout.seen(current, current)
    }

    fn are_drawn(&self, mut pages: Range<usize>) -> bool {
        pages.all(|page| self.images[page].is_some())
    }

    /// Where the view goes for what is on `page` from `top` to `bottom`: a third of the way down it,
    /// or higher for the whole of it to be seen in a low one.
    fn target(&self, layout: &Layout, page: usize, (top, bottom): (f32, f32)) -> f32 {
        let at = &layout.pages[page];
        let k = (at.end - at.start) / self.score.page_size(page).1;
        let view = layout.view;
        let above = ((view - (bottom - top) * k) / 2.)
            .min(view / 3.)
            .max(ABOVE_SYSTEM);
        (at.start + top * k - above).min(layout.foot()).max(0.)
    }

    /// The pages whose images are kept for `look`: those in view, those around `cursor`, those the
    /// play comes back or comes to after `measure`, then the nearest ones.
    fn wanted(
        &self,
        layout: &Layout,
        look: Look,
        cursor: Option<Cursor>,
        measure: Option<usize>,
    ) -> Wanted {
        let count = layout.pages.len();
        let around = |page: usize, top: f32, bottom: f32| {
            let target = self.target(layout, page, (top, bottom));
            layout.seen(target, target)
        };
        let seen = self.seen(layout);
        let mut first: Vec<usize> = seen.clone().collect();
        first.extend(
            cursor
                .into_iter()
                .flat_map(|at| around(at.page, at.top, at.bottom)),
        );
        let waited = first.len();
        let measures = self.score.measures();
        for &(start, _) in self.playhead.looped().as_slice() {
            let start = measures.get(start).into_iter();
            first.extend(start.flat_map(|it| around(it.page, it.area.top, it.area.bottom)));
        }
        let (mut ahead, mut system) = (Vec::new(), None);
        for next in measures.iter().skip(measure.unwrap_or(measures.len())) {
            if ahead.len() >= AHEAD {
                break;
            }
            if system.replace((next.page, next.area.top)) != Some((next.page, next.area.top)) {
                let pages = around(next.page, next.area.top, next.area.bottom);
                ahead.extend(
                    pages
                        .filter(|page| !ahead.contains(page))
                        .collect::<Vec<_>>(),
                );
            }
        }
        first.extend(ahead);
        let nearest = (0..count).flat_map(|away| {
            let after = Some(seen.end + away).filter(|&page| page < count);
            let before = seen.start.checked_sub(away + 1);
            [after, before].into_iter().flatten()
        });
        let mut wanted = Wanted {
            pages: Vec::new(),
            now: 0,
        };
        let mut left = MOST;
        let mut taken = vec![false; count];
        for (place, page) in first.into_iter().chain(nearest).enumerate() {
            if std::mem::replace(&mut taken[page], true) {
                continue;
            }
            let weight = raster::weight(self.score.page_size(page), look.width);
            if place < waited {
                wanted.now += 1;
            } else if weight > left {
                break;
            }
            left = left.saturating_sub(weight);
            wanted.pages.push(page);
        }
        wanted
    }

    /// Gives back the images of the pages that are not `wanted`.
    fn keep(&mut self, wanted: &Wanted, cx: &mut App) {
        let mut kept = vec![false; self.images.len()];
        for &page in &wanted.pages {
            kept[page] = true;
        }
        let pages = self.images.iter_mut().zip(kept);
        let left = pages
            .filter(|(_, kept)| !kept)
            .filter_map(|(it, _)| it.take());
        let left: Vec<_> = left.map(|drawn| drawn.image).collect();
        if !left.is_empty() {
            give_back(left, cx);
        }
    }

    /// Leaves the view on the page it is on when the pages change size, if those that would come in
    /// its place are not drawn.
    fn stay(&mut self, layout: &Layout, page_width: f32, window: &Window) {
        let before = std::mem::replace(&mut self.wide, page_width);
        let current = self.scrolled();
        if before == page_width || !self.begun || self.are_drawn(self.seen(layout)) {
            return;
        }
        let old = self.layout(before, window);
        let page = old.seen(current, current).start.min(old.pages.len() - 1);
        let (from, to) = (&old.pages[page], &layout.pages[page]);
        let share = (current - from.start) / (from.end - from.start);
        let next = (to.start + share * (to.end - to.start)).max(0.);
        if (current - self.placed).abs() < 1. {
            self.placed = next;
        }
        self.scroll.set_offset(point(px(0.), px(-next)));
    }

    /// Scrolls toward the cursor's system: at once with `jump` or when a page on the way is not drawn,
    /// a step of the way otherwise; not before the pages it goes to are drawn. Whether the view is
    /// there.
    fn follow(&mut self, cursor: Cursor, layout: &Layout, jump: bool) -> bool {
        let target = self.target(layout, cursor.page, (cursor.top, cursor.bottom));
        let current = self.scrolled();
        if (target - current).abs() < 1. {
            self.placed = current;
            return true;
        }
        let way = layout.seen(current.min(target), current.max(target));
        let jump = jump || !self.are_drawn(way);
        if jump && !self.are_drawn(layout.seen(target, target)) {
            return false;
        }
        let next = match jump {
            true => target,
            false => current + (target - current) * FOLLOW,
        };
        self.scroll.set_offset(point(px(0.), px(-next)));
        self.placed = next;
        false
    }

    /// The pages as they are drawn at this frame; none before the first image.
    fn pages(
        &mut self,
        page_width: f32,
        look: Look,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let p = palette(cx);
        let inks = Inks::of(&p);
        let now = Instant::now();
        let marks = self.marks(now);
        let score = self.score.clone();
        let moment = match &self.reading {
            Some(_) => Moment::default(),
            None => score.at(read_at(&score, self.playhead.position())),
        };
        let measure = moment.measure.map(|m| m.number);
        if measure != self.followed {
            self.followed = measure;
            self.shown &= self.playhead.moving();
        }
        let read = self.reading.as_ref().and_then(|reading| reading.at);
        let read = read.map(|at| Cursor {
            page: at.page,
            x: at.area.left,
            top: at.area.top,
            bottom: at.area.bottom,
        });
        let dim = self.reading.as_ref().is_some_and(|reading| reading.dim);
        let clear = self.reading.as_ref().and_then(|reading| reading.clear);
        let cursor = moment.cursor.or(read);
        let layout = self.layout(page_width, window);
        self.stay(&layout, page_width, window);
        if let Some(cursor) = cursor
            && self.begun
            && (self.playhead.moving() || !self.shown)
        {
            // The first jump is tried again until it lands: while the pages fade in, the
            // room they take grows, and an offset beyond it is cut short.
            let there = self.follow(cursor, &layout, !self.shown);
            self.shown |= there;
            if std::mem::take(&mut self.settling) {
                self.shown = false;
            }
            if !self.shown {
                window.request_animation_frame();
            }
        }
        let wanted = self.wanted(&layout, look, cursor, measure);
        self.keep(&wanted, cx);
        self.redraw(look, &wanted, cx);
        self.light(cx);
        if !self.begun {
            return Vec::new();
        }
        let seen = self.seen(&layout);
        self.images
            .iter()
            .enumerate()
            .map(|(page, drawn)| {
                let image = drawn.as_ref().map(|drawn| &drawn.image);
                let (width, height) = score.page_size(page);
                let k = page_width / width;
                // Where the player scrolls faster than the pages are drawn.
                let waiting = (image.is_none() && seen.contains(&page))
                    .then(|| Skeleton::new(("score-waiting", page)))
                    .map(|waiting| waiting.w(px(page_width)).h(px(height * k)));
                let place = |left: f32, top: f32, w: f32, h: f32| {
                    div()
                        .absolute()
                        .left(px(left * k))
                        .top(px(top * k))
                        .w(px(w * k))
                        .h(px(h * k))
                };
                let band = moment.measure.filter(|m| m.page == page).map(|m| {
                    place(m.area.left, m.area.top, m.area.width(), m.area.height())
                        .id("score-measure")
                        .rounded(px(4.))
                        .bg(p.run.opacity(0.12))
                        .test_support()
                });
                let heads = moment
                    .sounding
                    .iter()
                    .filter(|head| head.page == page)
                    .map(|head| {
                        let a = head.area;
                        div()
                            .absolute()
                            .left(px(a.left * k - 2.))
                            .top(px(a.top * k - 2.))
                            .w(px(a.width() * k + 4.))
                            .h(px(a.height() * k + 4.))
                            .rounded(px(3.))
                            .bg(p.run.opacity(0.45))
                    });
                // A halo around each note judged, and its word over it, rising; the newest
                // word by its note, an older one in its way lifted over it.
                let mut judged = Vec::new();
                let mut words = Vec::new();
                let mut said: Vec<flash::Place> = Vec::new();
                for &(flash, head) in marks.iter().rev().filter(|(_, head)| head.page == page) {
                    let (ink, strength) = (inks.get(flash.grade), flash.strength(now));
                    let rise = flash.rise(now);
                    let halo = flash::HALO * (0.5 + 0.5 * rise);
                    let a = head.area;
                    judged.push(
                        div()
                            .absolute()
                            .left(px(a.left * k - halo))
                            .top(px(a.top * k - halo))
                            .w(px(a.width() * k + 2. * halo))
                            .h(px(a.height() * k + 2. * halo))
                            .rounded(px(halo + 2.))
                            .border_2()
                            .border_color(ink.opacity(strength))
                            .bg(ink.opacity(0.25 * strength)),
                    );
                    let size = flash::SCORE_WORD_SIZE;
                    let text = SharedString::from(flash.grade.word());
                    let tall = (size * 1.2).round();
                    let run = TextRun {
                        font: font(pixel::FACE),
                        ..window.text_style().to_run(text.len())
                    };
                    let line =
                        window
                            .text_system()
                            .shape_line(text.clone(), px(size), &[run], None);
                    let over = flash::over_note(
                        (a.left + a.right) / 2. * k,
                        a.top * k - halo - flash::RISE / 2. * rise,
                        f32::from(line.width()),
                        tall,
                    );
                    let place = flash::lift(&said, over.left, over.wide, over.top, tall);
                    said.push(place);
                    words.push(Greyscale::new(
                        div()
                            .absolute()
                            .left(px(place.left))
                            .top(px(place.top))
                            .w(px(place.wide))
                            .px(px(flash::WORD_PAD))
                            .bg(p.card.opacity(flash::WORD_GROUND * strength))
                            .whitespace_nowrap()
                            .font_family(pixel::FACE)
                            .text_size(px(size))
                            .line_height(px(tall))
                            .text_color(ink.opacity(strength))
                            .child(text),
                    ));
                }
                let line = moment.cursor.filter(|c| c.page == page).map(|c| {
                    div()
                        .id("score-cursor")
                        .absolute()
                        .left(px(c.x * k - 1.))
                        .top(px(c.top * k - 6.))
                        .w(px(2.))
                        .h(px((c.bottom - c.top) * k + 12.))
                        .rounded(px(1.))
                        .bg(p.run)
                        .test_support()
                });
                // The clefs and the key signature of the system read stay as they are printed.
                let clear = clear.filter(|at| dim && at.page == page).map(|at| {
                    let a = at.area;
                    place(a.left, a.top, a.width(), a.height())
                        .overflow_hidden()
                        .child(
                            div()
                                .absolute()
                                .left(px(-a.left * k))
                                .top(px(-a.top * k))
                                .w(px(page_width))
                                .h(px(height * k))
                                .children(image.map(|it| img(it.clone()).size_full())),
                        )
                });
                let printed = div()
                    .size_full()
                    .opacity(if dim { DIM } else { 1. })
                    .children(image.map(|it| img(it.clone()).size_full()))
                    .children(waiting);
                div()
                    .id(("score-page", page))
                    .relative()
                    .flex_none()
                    .w(px(page_width))
                    .h(px(height * k))
                    .rounded(radius::CARD)
                    .bg(p.card)
                    .overflow_hidden()
                    .child(printed)
                    .children(clear)
                    .children(self.lit(page, k, window, &p))
                    .children(band)
                    .children(heads)
                    .children(judged)
                    .children(words)
                    .children(line)
                    .test_support()
                    .into_any_element()
            })
            .collect()
    }
}

impl Render for ScoreView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for old in self.retired.drain(..) {
            cx.drop_image(old, Some(window));
        }
        let size = window.viewport_size();
        if self.window != size {
            self.window = size;
            // The room left is known once this frame is laid out: the next one fits the pages to it.
            window.request_animation_frame();
            if (f32::from(self.scroll.offset().y) + self.placed).abs() < 1. {
                self.shown = false;
                self.settling = true;
            }
        }
        // While it settles, the view still has the height it had before.
        let laid_out = f32::from(self.scroll.bounds().size.height);
        if !self.settling && laid_out > 0. {
            self.room = laid_out;
        }
        let page_width = self.page_width(window);
        let look = Look {
            width: (page_width * window.scale_factor()).round() as u32,
            // The ink the theme heads to: a theme's fade is not rasterized frame by frame.
            ink: target_palette(cx).text.to_rgb(),
        };
        let pages = self.pages(page_width, look, window, cx);
        let fading = self
            .judged
            .as_ref()
            .is_some_and(|judged| judged.flashes.borrow().any(Instant::now()));
        if fading || (self.playhead.moving() && self.playhead.position() <= self.score.duration()) {
            window.request_animation_frame();
        }
        let pending = pages.is_empty();
        let skeleton = div().flex().flex_col().items_center().py(PAGE_GAP).child(
            Skeleton::new("score-skeleton")
                .w(px(page_width))
                .h(px(page_width * 1.3)),
        );
        let content = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(PAGE_GAP)
            .py(PAGE_GAP)
            .children(pages);
        div()
            .id("score-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(awaiting("score-pages", pending, skeleton, content))
            .test_support()
    }
}

/// What `tools/capture.sh` prints of a run (`GAMME_TIMING`).
pub fn timing(what: std::fmt::Arguments) {
    if std::env::var_os("GAMME_TIMING").is_some() {
        eprintln!("gamme: {what}");
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::{Arc, OnceLock};
    use std::time::Duration;

    use gpui_design_system::color::hex;
    use gpui_design_system::theme::{set_palette, target_palette};
    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, RenderImage,
        Styled as _, TestAppContext, VisualTestContext, Window, div, point, px, size,
    };

    use super::{Lit, LitInk, Playhead, Reading, ScoreView, read_at};
    use crate::clock::Spans;
    use crate::engraver::Engraver;
    use crate::piece_file::Kind;
    use crate::score::Score;
    use crate::theme;
    use crate::timeline::{Timeline, testing};

    /// A piece that stands at its start.
    struct Still;

    impl Playhead for Still {
        fn position(&self) -> f64 {
            0.
        }
        fn moving(&self) -> bool {
            false
        }
    }

    /// What holds the score, and may leave it out of what it shows, as the play screen does.
    struct Host {
        score: Option<Entity<ScoreView>>,
        shown: bool,
    }

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let score = self.score.clone().filter(|_| self.shown);
            div().size_full().children(score)
        }
    }

    fn hosted(cx: &mut TestAppContext) -> (Entity<Host>, &mut VisualTestContext) {
        let score = Score::place(testing::engraved_apart()).unwrap();
        hosting(Arc::new(score), Box::new(Still), cx)
    }

    fn hosting(
        score: Arc<Score>,
        head: Box<dyn Playhead>,
        cx: &mut TestAppContext,
    ) -> (Entity<Host>, &mut VisualTestContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let (host, cx) = cx.add_window_view(|_, cx| Host {
            score: Some(cx.new(|_| ScoreView::new(score, head))),
            shown: true,
        });
        settle(cx);
        (host, cx)
    }

    /// Frames enough for the pages to fade in.
    fn settle(cx: &mut VisualTestContext) {
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(10));
            cx.executor().advance_clock(Duration::from_millis(34));
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
    }

    /// Lights the first note of the piece in `ink`, and gives the image drawn for it.
    fn light(host: &Entity<Host>, ink: LitInk, cx: &mut VisualTestContext) -> Arc<RenderImage> {
        let view = host.read_with(cx, |host, _| host.score.clone().unwrap());
        view.update(cx, |view, cx| {
            let from = view.score.at(0.).sounding[0];
            let lit = Lit {
                from,
                moved: (0., 0.),
                ink,
                name: None,
            };
            let reading = Reading {
                lit: vec![lit],
                dim: true,
                clear: None,
                at: Some(from),
            };
            view.set_reading(Some(reading), cx);
        });
        cx.run_until_parked();
        view.read_with(cx, |view, _| {
            let lit = view.lit.as_ref().unwrap();
            lit.images[0].as_ref().unwrap().0.clone()
        })
    }

    /// How many of `images` the window keeps.
    fn kept(images: &[Arc<RenderImage>], cx: &mut VisualTestContext) -> usize {
        cx.update(|window, _| {
            let images = images.iter();
            images
                .filter(|image| window.has_image_atlas_entry(image))
                .count()
        })
    }

    #[gpui_kit::test]
    fn a_warm_up_left_midway_keeps_no_image_whatever_is_shown_next(cx: &mut TestAppContext) {
        let (host, cx) = hosted(cx);
        let mut made = Vec::new();
        for round in 0..6 {
            // The one before the last is still to be given back as it is left.
            for ink in [LitInk::Right, LitInk::Hit] {
                made.push(light(&host, ink, cx));
            }
            assert!(kept(&made, cx) > 0, "they are drawn");
            // Back to the score, or to the falling notes alone.
            let shown = round % 2 == 0;
            host.update(cx, |host, cx| {
                host.shown = shown;
                let score = host.score.as_ref().unwrap();
                score.update(cx, |score, cx| score.set_reading(None, cx));
                cx.notify();
            });
            cx.run_until_parked();
            assert_eq!(kept(&made, cx), 0, "round {round}, score shown: {shown}");
            host.update(cx, |host, cx| {
                host.shown = true;
                cx.notify();
            });
            cx.run_until_parked();
        }
    }

    /// The song of the fixtures, its one measure `measures` times: pages alike.
    fn long_song(measures: usize) -> String {
        let song = include_str!("../tests/fixtures/little-song.musicxml");
        let start = song.find("      <note>").unwrap();
        let end = song.find("    </measure>").unwrap();
        let again: String = (2..=measures)
            .map(|n| {
                let notes = &song[start..end];
                format!("    </measure>\n    <measure number=\"{n}\">\n{notes}")
            })
            .collect();
        format!("{}{again}{}", &song[..end], &song[end..])
    }

    fn engraved(score: String) -> Score {
        let folder = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(folder.path().join("gamme")));
        Score::place(engraver.engrave_score(Kind::MusicXml, score).unwrap()).unwrap()
    }

    /// What the pages' images weigh, without the copies the window makes to draw them.
    fn weight(view: &Entity<ScoreView>, cx: &mut VisualTestContext) -> usize {
        view.read_with(cx, |view, _| {
            let images = view.images().into_iter();
            images.map(|image| image.as_bytes(0).unwrap().len()).sum()
        })
    }

    /// A piece that stands, or plays, where the test says.
    #[derive(Clone, Default)]
    struct Sent {
        at: Rc<Cell<f64>>,
        moving: Rc<Cell<bool>>,
        looped: Spans,
    }

    impl Playhead for Sent {
        fn position(&self) -> f64 {
            self.at.get()
        }
        fn moving(&self) -> bool {
            self.moving.get()
        }
        fn looped(&self) -> Spans {
            self.looped
        }
    }

    /// A score of more pages than are kept, in a window as wide as they get.
    fn long<'a>(
        head: &Sent,
        cx: &'a mut TestAppContext,
    ) -> (Entity<ScoreView>, Arc<Score>, &'a mut VisualTestContext) {
        static SCORE: OnceLock<Arc<Score>> = OnceLock::new();
        let score = SCORE.get_or_init(|| Arc::new(engraved(long_song(1_000))));
        shown(score.clone(), head, cx)
    }

    fn shown<'a>(
        score: Arc<Score>,
        head: &Sent,
        cx: &'a mut TestAppContext,
    ) -> (Entity<ScoreView>, Arc<Score>, &'a mut VisualTestContext) {
        let (host, cx) = hosting(score.clone(), Box::new(head.clone()), cx);
        cx.simulate_resize(size(px(1_664.), px(900.)));
        settle(cx);
        let view = host.read_with(cx, |host, _| host.score.clone().unwrap());
        (view, score, cx)
    }

    fn is_drawn(view: &Entity<ScoreView>, page: usize, cx: &mut VisualTestContext) -> bool {
        view.read_with(cx, |view, _| view.images[page].is_some())
    }

    /// The pages in view at the last frame.
    fn seen(view: &Entity<ScoreView>, cx: &mut VisualTestContext) -> Vec<usize> {
        let count = view.read_with(cx, |view, _| view.score.pages().len());
        cx.update(|window, _| {
            let all = window.find("score-scroll").bounds();
            let is_seen = |page: &usize| {
                let page = window.find(("score-page", *page)).bounds();
                page.top() < all.bottom() && page.bottom() > all.top()
            };
            (0..count).filter(is_seen).collect()
        })
    }

    /// Frame after frame, no page in view is blank; the cursor is in view at the end.
    fn never_blank(view: &Entity<ScoreView>, what: &str, cx: &mut VisualTestContext) {
        for frame in 0..60 {
            cx.executor().advance_clock(Duration::from_millis(17));
            cx.update(|window, _| window.refresh());
            for page in seen(view, cx) {
                let drawn = is_drawn(view, page, cx);
                assert!(drawn, "{what}: page {page} is blank at frame {frame}");
            }
            // The pages take some frames to be drawn.
            if frame % 4 == 3 {
                cx.run_until_parked();
            }
        }
        let (line, all) = cx.update(|window, _| {
            let bounds = |id: &'static str| window.find(id).bounds();
            (bounds("score-cursor"), bounds("score-scroll"))
        });
        let there = line.top() >= all.top() && line.top() < all.bottom();
        assert!(there, "{what}: {line:?} in {all:?}");
    }

    #[gpui_kit::test]
    fn the_images_of_a_long_score_are_bounded(cx: &mut TestAppContext) {
        let head = Sent::default();
        let (view, score, cx) = long(&head, cx);
        let pages = score.pages().len();
        for share in [0., 0.5, 1.] {
            head.at.set((score.duration() - 1.) * share);
            settle(cx);
            let kept = weight(&view, cx) >> 20;
            assert!(kept <= 384, "{pages} pages keep {kept} MiB");
            assert!(kept > 128, "only {kept} MiB at {share}");
        }
    }

    #[gpui_kit::test]
    fn no_page_is_seen_blank_when_a_still_piece_is_sent_far(cx: &mut TestAppContext) {
        let head = Sent::default();
        let (view, score, cx) = long(&head, cx);
        for share in [1., 0., 0.5] {
            head.at.set((score.duration() - 1.) * share);
            never_blank(&view, &format!("sent to {share}"), cx);
        }
    }

    #[gpui_kit::test]
    fn no_page_is_seen_blank_when_a_piece_played_goes_far(cx: &mut TestAppContext) {
        let head = Sent::default();
        let (view, score, cx) = long(&head, cx);
        head.moving.set(true);
        for share in [0.9, 0., 0.5] {
            head.at.set((score.duration() - 1.) * share);
            never_blank(&view, &format!("played from {share}"), cx);
        }
    }

    #[gpui_kit::test]
    fn no_page_is_seen_blank_when_the_pages_change_size_or_ink(cx: &mut TestAppContext) {
        let head = Sent::default();
        let (view, score, cx) = long(&head, cx);
        head.at.set(score.duration() * 0.5);
        settle(cx);
        for wide in [1_000., 1_664.] {
            cx.simulate_resize(size(px(wide), px(900.)));
            never_blank(&view, &format!("{wide} wide"), cx);
        }
        let old = view.read_with(cx, |view, _| view.images());
        cx.update(|_, cx| {
            let mut palette = target_palette(cx);
            palette.text = hex(0xff0000);
            set_palette(palette, cx);
        });
        never_blank(&view, "another ink", cx);
        let new = view.read_with(cx, |view, _| view.images());
        let kept = old
            .iter()
            .filter(|old| new.iter().any(|it| Arc::ptr_eq(old, it)));
        assert_eq!(kept.count(), 0, "some keep the old ink");
        for zoom in [0.5, 1., 0.5] {
            view.update(cx, |view, cx| view.set_zoom(zoom, cx));
            // The view is not led by the cursor: only where the pages are says what is seen.
            for frame in 0..8 {
                cx.update(|window, _| window.refresh());
                for page in seen(&view, cx) {
                    let drawn = is_drawn(&view, page, cx);
                    assert!(drawn, "zoom {zoom}: page {page} is blank at frame {frame}");
                }
            }
            settle(cx);
        }
    }

    #[gpui_kit::test]
    fn the_start_of_a_loop_is_drawn_before_the_play_comes_back_to_it(cx: &mut TestAppContext) {
        let score = Arc::new(engraved(long_song(1_000)));
        let last = score.measures().len() - 1;
        let head = Sent {
            looped: Spans::of([(0, last)]),
            ..Sent::default()
        };
        head.at.set(score.measures()[last].at);
        let (view, _, cx) = shown(score, &head, cx);
        assert!(is_drawn(&view, 0, cx), "the start of the loop is not drawn");
    }

    #[gpui_kit::test]
    fn the_start_of_a_repeat_is_drawn_before_the_play_comes_back_to_it(cx: &mut TestAppContext) {
        let song = long_song(1_000);
        let end = song.rfind("    </measure>").unwrap();
        let sign = r#"<barline location="right"><repeat direction="backward"/></barline>"#;
        let score = engraved(format!("{}{sign}{}", &song[..end], &song[end..]));
        assert_eq!(score.measures().len(), 2_000);
        let head = Sent::default();
        head.at.set(score.measures()[998].at);
        let (view, _, cx) = shown(Arc::new(score), &head, cx);
        assert!(
            is_drawn(&view, 0, cx),
            "the start of the repeat is not drawn"
        );
    }

    #[gpui_kit::test]
    fn the_pages_the_player_scrolls_to_are_drawn(cx: &mut TestAppContext) {
        let head = Sent::default();
        let (view, score, cx) = long(&head, cx);
        let far = score.pages().len() - 2;
        assert!(!is_drawn(&view, far, cx), "it is drawn already");
        view.update(cx, |view, cx| {
            let down = view.wide * 1.35 * far as f32;
            view.scroll.set_offset(point(px(0.), px(-down)));
            cx.notify();
        });
        settle(cx);
        let seen = seen(&view, cx);
        assert!(!seen.is_empty() && !seen.contains(&0), "{seen:?}");
        for page in seen {
            assert!(is_drawn(&view, page, cx), "page {page} is blank");
        }
    }

    /// What the process holds in memory, in MiB.
    fn resident() -> usize {
        let said = std::fs::read_to_string("/proc/self/statm").unwrap();
        let pages: usize = said.split(' ').nth(1).unwrap().parse().unwrap();
        (pages * 4096) >> 20
    }

    /// Two staves of sixteenths, `measures` long.
    fn dense(measures: usize) -> String {
        let staff = |staff: u8, octave: u8| -> String {
            (0..16)
                .map(|n| {
                    let step = ["C", "E", "G", "B", "D", "F", "A", "C"][n % 8];
                    format!(
                        "<note><pitch><step>{step}</step><octave>{octave}</octave></pitch><duration>1</duration><voice>{staff}</voice><type>16th</type><staff>{staff}</staff></note>"
                    )
                })
                .collect()
        };
        let notes = format!(
            "{}<backup><duration>16</duration></backup>{}",
            staff(1, 5),
            staff(2, 3)
        );
        let all: String = (1..=measures)
            .map(|n| {
                let start = match n {
                    1 => "<attributes><divisions>4</divisions><time><beats>4</beats><beat-type>4</beat-type></time><staves>2</staves><clef number=\"1\"><sign>G</sign><line>2</line></clef><clef number=\"2\"><sign>F</sign><line>4</line></clef></attributes>",
                    _ => "",
                };
                format!("<measure number=\"{n}\">{start}{notes}</measure>")
            })
            .collect();
        format!(
            "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\"><part-name>Piano</part-name></score-part></part-list><part id=\"P1\">{all}</part></score-partwise>"
        )
    }

    /// Temporary: the figures of #208, said by failing.
    #[gpui_kit::test]
    fn measure_208(cx: &mut TestAppContext) {
        let mut said = Vec::new();
        let weigh = |score: &Score, wide: f32| {
            let page = |at| {
                let (w, h) = score.page_size(at);
                (wide * (wide * h / w).ceil() * 4.) as usize
            };
            (0..score.pages().len()).map(page).sum::<usize>() >> 20
        };
        let scores = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("pieces/scores");
        let mut published = Vec::new();
        for piece in std::fs::read_dir(scores).unwrap() {
            let piece = piece.unwrap().path();
            let name = piece.file_name().unwrap().to_str().unwrap().to_owned();
            let bytes = std::fs::read(&piece).unwrap();
            let (_, score) = crate::piece_file::read_untrusted(&name, &bytes).unwrap();
            let score = engraved(String::from_utf8(score).unwrap());
            published.push((score.pages().len(), name, score));
        }
        published.sort_by_key(|it| std::cmp::Reverse(it.0));
        let counts: Vec<_> = published.iter().map(|it| it.0).collect();
        said.push(format!("published, pages: {counts:?}"));
        let (_, name, largest) = published.swap_remove(0);
        drop(published);
        let mut cases = vec![(name, Some(largest))];
        cases.extend([100, 250, 500, 1_000, 2_000].map(|n| (n.to_string(), None)));
        let (host, cx) = hosted(cx);
        cx.simulate_resize(size(px(1_664.), px(900.)));
        for (name, score) in cases {
            let before = resident();
            let score = score.unwrap_or_else(|| engraved(dense(name.parse().unwrap())));
            let score = Arc::new(score);
            let pages = score.pages().len();
            let (one, two) = (weigh(&score, 1_600.), weigh(&score, 3_200.));
            said.push(format!(
                "{name}: {pages} pages, trees {} MiB, all images {one} MiB at x1, {two} at x2",
                resident().saturating_sub(before)
            ));
            for wide in [1_600, 3_200] {
                let started = std::time::Instant::now();
                let ink = gpui_kit::rgb(0x202020);
                let page = crate::raster::page(&score.pages()[pages / 2], wide, ink);
                said.push(format!("  a page {wide} wide in {:?}", started.elapsed()));
                drop(page);
            }
            if two > 6_000 {
                continue;
            }
            let before = resident();
            let started = std::time::Instant::now();
            let head = Sent::default();
            host.update(cx, |host, cx| {
                let head = Box::new(head.clone());
                host.score = Some(cx.new(|_| ScoreView::new(score.clone(), head)));
                cx.notify();
            });
            cx.run_until_parked();
            let opened = started.elapsed();
            settle(cx);
            let view = host.read_with(cx, |host, _| host.score.clone().unwrap());
            let (weight, held) = (weight(&view, cx), resident().saturating_sub(before));
            let started = std::time::Instant::now();
            head.at.set(score.duration() - 1.);
            cx.update(|window, _| window.refresh());
            view.update(cx, |_, cx| cx.notify());
            while !is_drawn(&view, pages - 1, cx) && cx.executor().tick() {}
            let shown = started.elapsed();
            cx.run_until_parked();
            said.push(format!(
                "  window: images {} MiB, resident +{held} MiB, opened in {opened:?}, sent to its end in {shown:?}, and those around in {:?}",
                weight >> 20,
                started.elapsed()
            ));
            // Played from its start: how many measures come before their page is drawn.
            head.at.set(0.);
            settle(cx);
            head.moving.set(true);
            let mut late = 0;
            for measure in score.measures() {
                late += usize::from(!is_drawn(&view, measure.page, cx));
                head.at.set(measure.at);
                cx.executor().advance_clock(Duration::from_millis(17));
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
            }
            said.push(format!("  played: {late} measures come before their page"));
        }
        panic!("{}", said.join("\n"));
    }

    /// The score gives way to the falling notes while its pages are drawn at another size.
    #[gpui_kit::test]
    fn pages_replaced_while_the_score_is_hidden_are_given_back(cx: &mut TestAppContext) {
        let (host, cx) = hosted(cx);
        let view = host.read_with(cx, |host, _| host.score.clone().unwrap());
        let old = view.read_with(cx, |view, _| view.images());
        assert!(kept(&old, cx) > 0, "they are drawn");
        view.update(cx, |view, cx| view.set_zoom(0.6, cx));
        cx.update(|window, _| window.refresh());
        let drawing = view.read_with(cx, |view, _| view.drawing.is_some());
        assert!(drawing, "others are being drawn");
        host.update(cx, |host, cx| {
            host.shown = false;
            cx.notify();
        });
        cx.run_until_parked();
        let new = view.read_with(cx, |view, _| view.images());
        assert!(!Arc::ptr_eq(&old[0], &new[0]), "they are replaced");
        assert_eq!(kept(&old, cx), 0, "the window keeps the old pages");
    }

    #[gpui_kit::test]
    fn a_piece_closed_in_its_warm_up_keeps_no_image(cx: &mut TestAppContext) {
        let (host, cx) = hosted(cx);
        let lit = [light(&host, LitInk::Right, cx)];
        let pages = host.read_with(cx, |host, cx| {
            host.score.as_ref().unwrap().read(cx).images()
        });
        assert!(kept(&lit, cx) > 0 && kept(&pages, cx) > 0, "they are drawn");
        host.update(cx, |host, cx| {
            host.score = None;
            cx.notify();
        });
        cx.run_until_parked();
        // The frame without the score lets go of it: GPUI releases it at the app's next update.
        cx.update(|_, _| {});
        assert_eq!((kept(&lit, cx), kept(&pages, cx)), (0, 0));
    }

    /// The clock is sent to where the notes start each measure, which the timemap rounds apart.
    #[test]
    fn a_piece_sent_to_a_barline_shows_the_measure_it_starts() {
        let engraved = testing::engraved_apart();
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        let score = Score::place(engraved).unwrap();
        let mut apart = 0;
        for index in 0..timeline.measure_count() {
            let start = timeline.measure_start_ms(index).unwrap();
            let shown = |ms: f64| score.at(ms).measure.unwrap().number;
            assert_eq!(shown(read_at(&score, start)), index + 1);
            apart += usize::from(shown(start) != index + 1);
            // Between barlines, where it stands.
            assert_eq!(read_at(&score, start + 500.), start + 500.);
        }
        assert!(apart > 0, "some barline is rounded apart");
    }
}
