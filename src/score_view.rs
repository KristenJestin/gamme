//! The score on screen, as the play screen holds it: its pages as images, on the screen's own
//! ground, and with them, drawn every frame, the cursor (a column under the notes), the notes that
//! sound in their hand's ink, and the judgements on the notes they judged (`flash.rs`), fading.
//!
//! It fills its room with the pages, or is a strip ([`ScoreView::set_strip`]): the system played,
//! whole and in the middle, the view going from one to the next. The notes of the hand the player
//! leaves are drawn fainter on the pages themselves ([`ScoreView::set_quiet`]). Measures are framed
//! ([`ScoreView::set_framed`]), or chosen by dragging over them ([`ScoreView::set_choosing`]), which
//! says [`Bars`].
//!
//! To learn the notes one by one (`warm_up.rs`) it is read, not played: the note asked in colour, its
//! column under it ([`Reading`]).
//!
//! The fingers suggested on the notes the score writes none on ([`ScoreView::suggest`]) are part of the
//! pages' images (`score_fingers.rs`): placed once, and nothing more at a frame.
//!
//! The pages are rasterized off the main thread, again when the window's width, the zoom, the quiet
//! hand, the hands whose fingers are shown or the theme's ink changes; meanwhile the images already there
//! are drawn at the new size, so a resize never waits for them. Those of a long score are not all
//! kept: the pages in view, those the play goes to, then those around, up to [`MOST`]. The view goes
//! to a page once it is drawn, so that none is seen blank. The play screen passes on `+` and `-` (zoom out and back) and
//! `0` (fit the width).

use std::cmp::Ordering;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use gpui_design_system::color::{hex, readable};
use gpui_design_system::theme::target_palette;
use gpui_design_system::{Palette, Skeleton, Type as _, awaiting, palette, space, typography};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::clock::Spans;
use crate::flash::{self, Flash, Inks};
use crate::hand_view::Plan;
use crate::piece_file::Kind;
use crate::raster::{self, Sheet};
use crate::score::{Area, Cursor, Measure, Moment, Placed, Score};
use crate::score_fingers::{Hands, Numbers, Shown};
use crate::theme;
use crate::timeline::{BARLINE_MS, Hand, PartHand, Timeline};

/// Around the pages and between them.
const PAGE_GAP: Pixels = space::XL;
/// The widest a page is drawn, at full zoom.
const PAGE_MAX: f32 = 1600.;
const ZOOM_STEP: f32 = 1.15;
const ZOOM_MIN: f32 = 0.5;
/// The least kept over the system followed, and under it: the cursor and a frame go past it.
const ABOVE_SYSTEM: f32 = 20.;
/// The cursor: how wide it is, how round, how strong its ink, and how far past its system it goes.
const CURSOR_WIDE: f32 = 28.;
const CURSOR_ROUND: Pixels = px(12.);
const CURSOR_INK: f32 = 0.2;
const CURSOR_OVER: f32 = 14.;
/// The same in a strip: the piece's title, or the next system, may start just past this one's ink.
const STRIP_OVER: f32 = 4.;
/// How far past its system the frame of the measures chosen goes, around the cursor.
const FRAME_OVER: f32 = 18.;
/// How far the view goes toward the cursor at each frame while it follows it.
const FOLLOW: f32 = 0.12;

/// The most the images of the pages weigh, in bytes, but for those in view and those the view goes
/// to, always kept. The window makes a copy of each to draw it, so they cost twice this. It holds the
/// seven pages of the longest piece Gamme publishes at their widest, on a screen that draws at twice
/// the size (328 MiB), and four times as many on one that does not.
const MOST: usize = 384 << 20;
/// How many pages the play comes to, out of view, are drawn before those around it.
const AHEAD: usize = 3;
/// How many pages are drawn at once when none is waited for; one while the piece plays: the window
/// copies each as it is first shown, between two frames.
const AT_ONCE: usize = 4;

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

/// The least contrast of a lit note with its page.
const LIT_CONTRAST: f32 = 4.5;

/// The ink of what is lit on the score while it is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LitInk {
    Right,
    Left,
    Hit,
}

impl LitInk {
    fn of(self, p: &Palette) -> Hsla {
        let ink = match self {
            LitInk::Right => hex(theme::ACCENT),
            LitInk::Left => hex(theme::SECOND),
            LitInk::Hit => hex(theme::HIT),
        };
        readable(ink, p.bg, LIT_CONTRAST)
    }
}

impl From<Hand> for LitInk {
    fn from(hand: Hand) -> Self {
        match hand {
            Hand::Right => LitInk::Right,
            Hand::Left => LitInk::Left,
        }
    }
}

/// Something of a page drawn again over it, in colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Lit {
    /// What is drawn: a note's head, a key signature's sign.
    pub from: Placed,
    pub ink: LitInk,
}

/// The score as it is read, not played.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reading {
    /// Drawn in this order.
    pub lit: Vec<Lit>,
    /// Where the note asked is, across its system, and its hand: a column is under it, as the cursor is
    /// under those played.
    pub at: Option<(Cursor, Hand)>,
}

/// What is lit, as images of its own: made again when something of `of` changes.
struct LitImages {
    /// With what each one's page was drawn for.
    of: (Reading, Vec<Option<Look>>, [Rgba; 3]),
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

/// What the pages are rasterized for: their width in device pixels, their ink, the staves whose notes
/// are faint (empty for none), and the fingers suggested on them.
#[derive(Clone, PartialEq)]
struct Look {
    width: u32,
    ink: Rgba,
    quiet: Arc<[bool]>,
    fingers: Option<Shown>,
}

/// The staves of `staves` that are the hand `quiet`'s alone; empty when there is none.
fn quiet_staves(staves: &[PartHand], quiet: Option<Hand>) -> Arc<[bool]> {
    let quiet = quiet.map(|hand| match hand {
        Hand::Right => PartHand::Right,
        Hand::Left => PartHand::Left,
    });
    let quiet: Vec<bool> = staves.iter().map(|hand| Some(*hand) == quiet).collect();
    match quiet.contains(&true) {
        true => quiet.into(),
        false => Arc::default(),
    }
}

/// A head that sounds, drawn over its page in its hand's ink: made again when one of these changes.
struct Struck {
    head: Placed,
    ink: Rgba,
    look: Look,
    image: Arc<RenderImage>,
    /// Where the image is on its page, in its units.
    place: [f32; 4],
}

/// A head as it is looked for among those whose hand is known.
type HeadKey = (usize, [u32; 4]);

fn head_key(head: Placed) -> HeadKey {
    let a = head.area;
    let place = [a.left, a.top, a.right, a.bottom];
    (head.page, place.map(f32::to_bits))
}

/// Half the width of a head, in the page's units: the cursor is given by a head's left edge.
fn half_head(score: &Score) -> f32 {
    let first = |measure: &Measure| Some(score.at(measure.at).sounding.first()?.area.width());
    let mut wide: Vec<f32> = score.measures().iter().filter_map(first).collect();
    wide.sort_by(f32::total_cmp);
    wide.get(wide.len() / 2).map_or(0., |wide| wide / 2.)
}

/// The measures the player chose with the mouse, from the first to the last, both in: their places in
/// [`Score::measures`], the order of play, from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bars(pub usize, pub usize);

impl EventEmitter<Bars> for ScoreView {}

/// Measures being chosen: the one pressed, and those between it and the mouse.
#[derive(Clone, Copy)]
struct Drag {
    from: usize,
    bars: (usize, usize),
}

/// How far a point is from `area`, down the page then across it.
fn away(area: Area, (x, y): (f32, f32)) -> (f32, f32) {
    let out = |from: f32, to: f32, at: f32| (from - at).max(at - to).max(0.);
    (out(area.top, area.bottom, y), out(area.left, area.right, x))
}

/// How long there is between `stands` and the play of the measures `first` to `last`, in ms: none
/// while they are played, and some as soon as they are over.
fn time_away(score: &Score, (first, last): (usize, usize), stands: f64) -> f64 {
    let measures = score.measures();
    let next = measures.get(last + 1);
    let end = next.map_or(score.duration(), |next| next.at);
    match stands >= end {
        true => stands - end + 1.,
        false => (measures[first].at - stands).max(0.),
    }
}

/// The measure of `page` nearest to `point`, and how far it is; of the times it is played, the one
/// nearest to `stands`.
fn nearest_measure(
    score: &Score,
    page: usize,
    point: (f32, f32),
    stands: f64,
) -> Option<(usize, (f32, f32))> {
    let measures = score.measures().iter().enumerate();
    measures
        .filter(|(_, measure)| measure.page == page)
        .map(|(index, measure)| (index, away(measure.area, point)))
        .min_by(|(a, a_far), (b, b_far)| {
            let time = |index: usize| time_away(score, (index, index), stands);
            let down = a_far.0.total_cmp(&b_far.0);
            down.then(a_far.1.total_cmp(&b_far.1))
                .then_with(|| time(*a).total_cmp(&time(*b)))
        })
}

/// The measure at `point` of `page`, in the page's units, by its place in the order of play: of the
/// times a repeat plays it, the one nearest to `stands`, in ms. None off the systems.
pub fn measure_at(score: &Score, page: usize, point: (f32, f32), stands: f64) -> Option<usize> {
    let (measure, far) = nearest_measure(score, page, point, stands)?;
    (far == (0., 0.)).then_some(measure)
}

/// The measures played from one of `a` and `b` to the other, whichever the page has first: a repeat
/// plays them more than once, and it is the shortest way, then the nearest to `stands`.
fn measures_between(score: &Score, a: usize, b: usize, stands: f64) -> (usize, usize) {
    let measures = score.measures();
    let plays = |of: usize| -> Vec<usize> {
        let of = &measures[of];
        let same = |index: &usize| {
            let it = &measures[*index];
            it.page == of.page && it.area == of.area
        };
        (0..measures.len()).filter(same).collect()
    };
    let place = |index: usize| {
        let measure = &measures[index];
        Placed {
            page: measure.page,
            area: measure.area,
        }
    };
    let (first, last) = match by_place(&place(a), &place(b)) {
        Ordering::Greater => (b, a),
        _ => (a, b),
    };
    let lasts = plays(last);
    let ways = plays(first)
        .into_iter()
        .flat_map(|from| lasts.iter().map(move |to| (from, *to)))
        .filter(|(from, to)| from <= to);
    let nearest = ways.min_by(|x, y| {
        let time = |way: (usize, usize)| time_away(score, way, stands);
        let long = (x.1 - x.0).cmp(&(y.1 - y.0));
        long.then_with(|| time(*x).total_cmp(&time(*y)))
    });
    nearest.unwrap_or((a.min(b), a.max(b)))
}

/// The order of the page: system after system, from left to right.
fn by_place(a: &Placed, b: &Placed) -> Ordering {
    let system = a.page.cmp(&b.page).then(a.area.top.total_cmp(&b.area.top));
    system.then(a.area.left.total_cmp(&b.area.left))
}

/// What frames the measures `first` to `last` of the order of play: one area a system, more when a
/// repeat among them leaves out measures between.
fn frames(score: &Score, (first, last): (usize, usize)) -> Vec<Placed> {
    let measures = score.measures().iter();
    let measures = measures.take(last.saturating_add(1)).skip(first);
    let mut bars: Vec<Placed> = measures
        .map(|measure| Placed {
            page: measure.page,
            area: measure.area,
        })
        .collect();
    bars.sort_by(by_place);
    let mut frames: Vec<Placed> = Vec::new();
    for bar in bars {
        // Two measures side by side share a barline, but for a rounding.
        let slack = score.page_size(bar.page).0 * 0.01;
        match frames.last_mut() {
            Some(frame)
                if frame.page == bar.page
                    && frame.area.top == bar.area.top
                    && bar.area.left <= frame.area.right + slack =>
            {
                frame.area.right = frame.area.right.max(bar.area.right);
            }
            _ => frames.push(bar),
        }
    }
    frames
}

/// A page's image, and what it was drawn for.
struct Drawn {
    sheet: Sheet,
    look: Look,
}

/// `sheet` over the whole of its page. The parts of a page cut in several are one under another,
/// each its share of the height.
fn printed(sheet: &Sheet) -> Vec<AnyElement> {
    if let [whole] = &sheet.parts[..] {
        return vec![img(whole.clone()).size_full().into_any_element()];
    }
    let all = sheet.size().1 as f32;
    let part = |(at, part): (usize, &Arc<RenderImage>)| {
        let share = part.size(0).height.0 as f32 / all;
        div()
            .id(("score-part", at))
            .flex_none()
            .w_full()
            .h(relative(share))
            // Fitted, it could leave a line between two.
            .child(img(part.clone()).size_full().object_fit(ObjectFit::Fill))
            .test_support()
            .into_any_element()
    };
    sheet.parts.iter().enumerate().map(part).collect()
}

/// Where the pages are down the score, from top to bottom, the room over the first and under the
/// last, and the height of the view.
struct Layout {
    pages: Vec<Range<f32>>,
    edge: f32,
    view: f32,
}

impl Layout {
    /// The height of all of it.
    fn high(&self) -> f32 {
        self.pages.last().map_or(0., |last| last.end) + self.edge
    }

    /// How far down the view goes at most.
    fn foot(&self) -> f32 {
        (self.high() - self.view).max(0.)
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
    /// Whether the view shows one system, whole and in the middle, whatever the window's height.
    strip: bool,
    /// The hand of each staff, from the top.
    staves: Vec<PartHand>,
    /// The hand of each note, by its head.
    hands: HashMap<HeadKey, Hand>,
    /// The other hand of a note both play, one of a beam that is stood for on another staff.
    others: HashMap<HeadKey, Hand>,
    /// The hand the player does not play.
    quiet: Option<Hand>,
    /// Whether that hand does not sound either.
    silent: bool,
    /// Its staves, as the pages are drawn for them.
    quiet_staves: Arc<[bool]>,
    /// The fingers suggested, once they are placed, and the hands whose are shown.
    fingers: Option<Arc<Numbers>>,
    fingers_of: Hands,
    placing: Option<Task<()>>,
    /// Half the width of a head, in the page's units.
    half_head: f32,
    /// The passages framed, but while others are being chosen, and the one played, by its place.
    framed: Vec<(usize, usize)>,
    played: Option<usize>,
    /// Whether the mouse chooses measures, and those it is choosing.
    choosing: bool,
    drag: Option<Drag>,
    /// The height of the view the pages were last fitted to: known once what stands around the
    /// score is laid out, and without a limit until then.
    room: f32,
    /// The height a strip is given, known before it is laid out: its pages have their size from the
    /// first frame. Without a limit when nothing says it.
    given: f32,
    scroll: ScrollHandle,
    judged: Option<Judged>,
    /// What is lit while the score is read; none while it is played.
    reading: Option<Reading>,
    lit: Option<LitImages>,
    /// The heads that sound.
    struck: Vec<Struck>,
}

impl ScoreView {
    pub fn new(score: Arc<Score>, playhead: Box<dyn Playhead>) -> Self {
        let images = score.pages().iter().map(|_| None).collect();
        let half_head = half_head(&score);
        Self {
            score,
            playhead,
            judged: None,
            reading: None,
            lit: None,
            struck: Vec::new(),
            strip: false,
            staves: Vec::new(),
            hands: HashMap::new(),
            others: HashMap::new(),
            quiet: None,
            silent: false,
            quiet_staves: Arc::default(),
            fingers: None,
            fingers_of: Hands::default(),
            placing: None,
            half_head,
            framed: Vec::new(),
            played: None,
            choosing: false,
            drag: None,
            zoom: 1.,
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
            given: f32::INFINITY,
            scroll: ScrollHandle::new(),
        }
    }

    /// Shows the judgements of `flashes` on the notes judged, `heads` the head of each note of
    /// the timeline, by its place there.
    pub fn judged(mut self, flashes: flash::Shared, heads: Vec<Option<Placed>>) -> Self {
        self.judged = Some(Judged { flashes, heads });
        self
    }

    /// Says who plays what: the hand of each staff, from the top (a timeline's hands), and that of
    /// each note, with its head. Without it every note is the right hand's, and none is ever faint.
    pub fn set_hands(
        &mut self,
        staves: Vec<PartHand>,
        notes: impl IntoIterator<Item = (Placed, Hand)>,
        cx: &mut Context<Self>,
    ) {
        self.staves = staves;
        // In any other score, two hands in one place are two notes drawn there: it is the last one's.
        let source = self.score.source();
        let stands = source.is_some_and(|it| it.0 == Kind::Mei && it.1.contains("sameas"));
        self.hands.clear();
        self.others.clear();
        for (head, hand) in notes {
            let before = self.hands.insert(head_key(head), hand);
            if let Some(before) = before.filter(|&before| stands && before != hand) {
                self.others.insert(head_key(head), before);
            }
        }
        self.quiet_staves = quiet_staves(&self.staves, self.quiet);
        cx.notify();
    }

    /// Whether nobody plays the quiet hand: its notes are not lit as they pass.
    pub fn set_silent(&mut self, silent: bool, cx: &mut Context<Self>) {
        self.silent = silent;
        cx.notify();
    }

    #[cfg(test)]
    pub fn silent(&self) -> bool {
        self.silent
    }

    /// Has the notes of `quiet`, the hand the player does not play, faint; none: all whole. A staff
    /// both hands share is never faint.
    pub fn set_quiet(&mut self, quiet: Option<Hand>, cx: &mut Context<Self>) {
        self.quiet = quiet;
        self.quiet_staves = quiet_staves(&self.staves, quiet);
        cx.notify();
    }

    /// Has the fingers `plan` suggests for `timeline` on the notes the score writes none on, once they
    /// are placed, off the main thread, for the hands [`ScoreView::show_fingers`] says.
    pub fn suggest(&mut self, timeline: Arc<Timeline>, plan: Arc<Plan>, cx: &mut Context<Self>) {
        self.fingers = None;
        let score = self.score.clone();
        let placed = cx.background_executor().spawn(async move {
            let started = Instant::now();
            let numbers = Numbers::of(&score, &timeline, plan.fingering());
            timing(format_args!(
                "placed {} fingers on the score, {} without room, in {} ms",
                numbers.count(),
                numbers.left_out,
                started.elapsed().as_millis()
            ));
            Arc::new(numbers)
        });
        // One asked for before is given up.
        self.placing = Some(cx.spawn(async move |this, cx| {
            let numbers = placed.await;
            this.update(cx, |this, cx| {
                this.fingers = Some(numbers);
                this.spread(cx);
            })
            .ok();
        }));
        cx.notify();
    }

    /// Shows the fingers suggested for `hands`, and no other.
    pub fn show_fingers(&mut self, hands: Hands, cx: &mut Context<Self>) {
        if self.fingers_of != hands {
            self.fingers_of = hands;
            self.spread(cx);
        }
    }

    /// The systems take another room with the fingers on them: one shown whole is fitted again.
    fn spread(&mut self, cx: &mut Context<Self>) {
        if self.strip || self.whole_under.is_some() {
            self.reveal(cx);
        }
        cx.notify();
    }

    /// Those shown; none while the score is read: a note is asked there, not played.
    fn fingers_on(&self) -> Option<&Arc<Numbers>> {
        let fingers = self.fingers.as_ref();
        fingers.filter(|_| self.fingers_of.any() && self.reading.is_none())
    }

    /// The fingers suggested that are shown, and for which hands.
    #[cfg(test)]
    pub fn fingers_shown(&self) -> Option<(Arc<Numbers>, Hands)> {
        Some((self.fingers_on()?.clone(), self.fingers_of))
    }

    /// The fingers the pages are drawn with, each hand's in its ink.
    fn fingers_drawn(&self, cx: &App) -> Option<Shown> {
        let p = target_palette(cx);
        Some(Shown {
            numbers: self.fingers_on()?.clone(),
            hands: self.fingers_of,
            inks: [LitInk::Right, LitInk::Left].map(|ink| ink.of(&p).to_rgb()),
        })
    }

    /// The system of `page` from `top` to `bottom`, with the fingers shown on it.
    fn span(&self, page: usize, (top, bottom): (f32, f32)) -> (f32, f32) {
        match self.fingers_on() {
            Some(fingers) => fingers.span(page, (top, bottom), self.fingers_of),
            None => (top, bottom),
        }
    }

    /// Frames passages, each from its first measure to its last, both in, by their places in
    /// [`Score::measures`] (the order of play, from 0); the one at `played` stands out.
    pub fn set_framed(
        &mut self,
        bars: Vec<(usize, usize)>,
        played: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        (self.framed, self.played) = (bars, played);
        cx.notify();
    }

    /// Has the mouse choose measures: framed while they are, then said once ([`Bars`]), and framed
    /// no more unless [`ScoreView::set_framed`] says so.
    pub fn set_choosing(&mut self, on: bool, cx: &mut Context<Self>) {
        self.choosing = on;
        self.drag = None;
        cx.notify();
    }

    /// The page nearest to `position` in the window, and where that is on it, in its units.
    fn point(&self, position: Point<Pixels>, window: &Window) -> Option<(usize, (f32, f32))> {
        if !self.begun {
            return None;
        }
        let bounds = self.scroll.bounds();
        let left = (f32::from(bounds.size.width) - self.wide) / 2.;
        let x = f32::from(position.x - bounds.left()) - left;
        let y = f32::from(position.y - bounds.top()) + self.scrolled();
        let layout = self.layout(self.wide, window);
        let far = |page: &Range<f32>| (page.start - y).max(y - page.end).max(0.);
        let pages = layout.pages.iter().enumerate();
        let (page, at) = pages.min_by(|a, b| far(a.1).total_cmp(&far(b.1)))?;
        let k = self.score.page_size(page).0 / self.wide;
        Some((page, (x * k, (y - at.start) * k)))
    }

    /// Where the piece stands, as the score counts.
    fn stands(&self) -> f64 {
        read_at(&self.score, self.playhead.position())
    }

    /// Chooses the measure under the mouse, if there is one.
    fn press(&mut self, position: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let Some((page, point)) = self.point(position, window) else {
            return;
        };
        self.drag = measure_at(&self.score, page, point, self.stands()).map(|from| Drag {
            from,
            bars: (from, from),
        });
        cx.notify();
    }

    /// Chooses the measures from the one pressed to the nearest to the mouse.
    fn stretch(&mut self, event: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            // Let go where the window did not hear of it.
            self.drag = None;
        } else if let Some((page, point)) = self.point(event.position, window)
            && let Some((to, _)) = nearest_measure(&self.score, page, point, self.stands())
        {
            let bars = measures_between(&self.score, drag.from, to, self.stands());
            self.drag = Some(Drag { bars, ..drag });
        }
        cx.notify();
    }

    /// Says the measures chosen.
    fn let_go(&mut self, cx: &mut Context<Self>) {
        if let Some(Drag { bars, .. }) = self.drag.take() {
            cx.emit(Bars(bars.0, bars.1));
            cx.notify();
        }
    }

    /// Has the score read rather than played, or played again. What is read is brought into view
    /// when it is on another system than before.
    pub fn set_reading(&mut self, reading: Option<Reading>, cx: &mut Context<Self>) {
        let system = |reading: &Option<Reading>| {
            let (at, _) = reading.as_ref()?.at?;
            Some((at.page, at.top))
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
        images.extend(self.struck.drain(..).map(|struck| struck.image));
        images
    }

    /// What the page has at `at`, in `ink` and never faint: its image, and where that is on the page,
    /// in its units. None when the page is not drawn.
    fn inked(&self, at: Placed, ink: Rgba) -> Option<(Arc<RenderImage>, [f32; 4])> {
        let page = self.images.get(at.page)?.as_ref()?;
        let k = page.sheet.size().0 as f32 / self.score.page_size(at.page).0;
        let a = at.area;
        let area = [a.left, a.top, a.width(), a.height()].map(|at| at * k);
        let hand = self.hands.get(&head_key(at)).copied();
        let faint = !page.look.quiet.is_empty() && hand.is_some() && hand == self.quiet;
        let gain = if faint { 1. / raster::QUIET } else { 1. };
        let (image, place) = raster::part(&page.sheet, area, ink, gain)?;
        Some((Arc::new(image), place.map(|at| at / k)))
    }

    /// Draws the heads that sound in their hand's ink, but those that are drawn already, and gives
    /// back the others.
    fn strike(&mut self, heads: &[Placed], cx: &mut App) {
        let p = target_palette(cx);
        let mut before = std::mem::take(&mut self.struck);
        for &head in heads {
            let Some(page) = self.images.get(head.page).and_then(Option::as_ref) else {
                continue;
            };
            let look = page.look.clone();
            let mut hand = self.hands.get(&head_key(head)).copied();
            if self.silent && hand.is_some() && hand == self.quiet {
                let Some(&other) = self.others.get(&head_key(head)) else {
                    continue;
                };
                hand = Some(other);
            }
            let ink = LitInk::from(hand.unwrap_or(Hand::Right)).of(&p).to_rgb();
            let same = |it: &Struck| it.head == head && it.ink == ink && it.look == look;
            let struck = match before.iter().position(same) {
                Some(at) => Some(before.swap_remove(at)),
                None => self.inked(head, ink).map(|(image, place)| Struck {
                    head,
                    ink,
                    look,
                    image,
                    place,
                }),
            };
            self.struck.extend(struck);
        }
        if !before.is_empty() {
            give_back(before.into_iter().map(|struck| struck.image).collect(), cx);
        }
    }

    #[cfg(test)]
    pub fn reading(&self) -> Option<&Reading> {
        self.reading.as_ref()
    }

    /// The images of the pages kept.
    #[cfg(test)]
    pub fn images(&self) -> Vec<Arc<RenderImage>> {
        let drawn = self.images.iter().flatten();
        drawn.flat_map(|drawn| drawn.sheet.parts.clone()).collect()
    }

    /// Draws what is lit, unless it is drawn already, where its page is.
    fn light(&mut self, cx: &App) {
        let p = target_palette(cx);
        let inks = [LitInk::Right, LitInk::Left, LitInk::Hit];
        let inks = inks.map(|ink| ink.of(&p).to_rgb());
        let wanted = self.reading.clone().map(|reading| {
            let look = |lit: &Lit| Some(self.images.get(lit.from.page)?.as_ref()?.look.clone());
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
        let image = |lit: &Lit| self.inked(lit.from, lit.ink.of(&p).to_rgb());
        let images = of.0.lit.iter().map(image).collect();
        self.lit = Some(LitImages { of, images });
    }

    /// What is lit on `page`, drawn `k` times the size it has there.
    fn lit(&self, page: usize, k: f32) -> Vec<AnyElement> {
        let (Some(reading), Some(lit)) = (&self.reading, &self.lit) else {
            return Vec::new();
        };
        let lit = reading.lit.iter().zip(&lit.images).enumerate();
        lit.filter(|(_, (lit, _))| lit.from.page == page)
            .filter_map(|(at, (_, image))| {
                let (image, [left, top, wide, high]) = image.as_ref()?;
                let drawn = div()
                    .id(("score-lit", at))
                    .absolute()
                    .left(px(left * k))
                    .top(px(top * k))
                    .w(px(wide * k))
                    .h(px(high * k))
                    .child(img(image.clone()).size_full())
                    .test_support();
                Some(drawn.into_any_element())
            })
            .collect()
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

    /// Has every system seen whole in a window lower than `under`, the pages drawn smaller if they
    /// must; none: at their own size, whatever the window's height.
    pub fn set_whole_under(&mut self, under: Option<Pixels>, cx: &mut Context<Self>) {
        self.whole_under = under;
        self.room = f32::INFINITY;
        self.reveal(cx);
    }

    /// Whether the window is lower than the height under which a whole system is shown.
    fn low(&self, window: &Window) -> bool {
        let low = |under: Pixels| window.viewport_size().height < under;
        self.whole_under.is_some_and(low)
    }

    /// Has the view be a strip: it shows the system played, whole and in the middle, the pages drawn
    /// smaller if they must, and goes from one to the next. Off, the pages fill the view.
    pub fn set_strip(&mut self, strip: bool, cx: &mut Context<Self>) {
        if self.strip != strip {
            self.strip = strip;
            self.room = f32::INFINITY;
            self.reveal(cx);
        }
    }

    /// The height the tallest system wants with the pages as wide as the window lets them, what the
    /// cursor and a frame take around it included.
    pub fn strip_height(&self, window: &Window) -> Pixels {
        px((self.tallest() * self.full_width(window) + 2. * ABOVE_SYSTEM).ceil())
    }

    /// The height a strip has where `left` is what it can take: what it wants when that is less, and
    /// never so little that a system would be cut.
    pub fn strip_within(&self, left: f32, window: &Window) -> Pixels {
        let smallest = self.tallest() * self.full_width(window) * ZOOM_MIN + 2. * ABOVE_SYSTEM;
        self.strip_height(window).min(px(left.max(smallest).ceil()))
    }

    /// Says the height the view is about to be given; none: what it is laid out in.
    pub fn give(&mut self, height: Option<Pixels>) {
        self.given = height.map_or(f32::INFINITY, f32::from);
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

    /// The widest a page is drawn, in logical pixels.
    fn full_width(&self, window: &Window) -> f32 {
        let width = window.viewport_size().width;
        let room = f32::from(width) - 2. * f32::from(PAGE_GAP);
        room.clamp(1., PAGE_MAX)
    }

    /// The width a page is drawn at, in logical pixels.
    fn page_width(&self, window: &Window) -> f32 {
        let width = self.full_width(window);
        let whole = match self.strip || self.low(window) {
            // Never smaller than the zoom goes: a system is to be read, not only seen.
            true => self.whole_width().max(width * ZOOM_MIN),
            false => f32::INFINITY,
        };
        // Zoomed out from there, so that each step is seen.
        (width.min(whole) * self.zoom).max(width * ZOOM_MIN)
    }

    /// The height of the tallest system, for a page one wide.
    fn tallest(&self) -> f32 {
        let fingers = self.fingers_on();
        let fingered = fingers.map_or(0., |it| it.tallest(&self.score, self.fingers_of));
        self.score
            .measures()
            .iter()
            .map(|measure| measure.area.height() / self.score.page_size(measure.page).0)
            .fold(fingered, f32::max)
    }

    /// The width of a page at which the tallest system fits in the view, the cursor with it.
    fn whole_width(&self) -> f32 {
        let room = match self.strip {
            true => self.room.min(self.given),
            false => self.room,
        };
        (room - 2. * ABOVE_SYSTEM) / self.tallest()
    }

    /// How high the tallest system is as the pages are drawn, what is kept around it included, and how
    /// wide they are of the widest they can be.
    #[cfg(test)]
    pub fn drawn(&self, window: &Window) -> (f32, f32) {
        let high = self.tallest() * self.wide + 2. * ABOVE_SYSTEM;
        (high, self.wide / self.full_width(window))
    }

    /// Lays its pages out without ever drawing them, which is long.
    #[cfg(test)]
    pub fn leave_undrawn(&mut self) {
        self.drawing = Some(Look {
            width: 0,
            ink: Rgba::default(),
            quiet: Arc::default(),
            fingers: None,
        });
    }

    /// Rasterizes the pages `wanted` that are not drawn for `look`, some at a time, the last look
    /// asked for once those under way are done: those waited for first, all together.
    fn redraw(&mut self, look: Look, wanted: &Wanted, cx: &mut Context<Self>) {
        if self.drawing.is_some() {
            return;
        }
        let missing = |pages: &[usize], most: usize| -> Vec<usize> {
            let drawn = |page: usize| self.images[page].as_ref().map(|drawn| &drawn.look);
            let pages = pages.iter().copied();
            pages
                .filter(|&page| drawn(page) != Some(&look))
                .take(most)
                .collect()
        };
        let mut pages = missing(&wanted.pages[..wanted.now], usize::MAX);
        if pages.is_empty() {
            let most = match self.playhead.moving() {
                true => 1,
                false => AT_ONCE,
            };
            pages = missing(&wanted.pages, most);
        }
        if pages.is_empty() {
            return;
        }
        self.drawing = Some(look.clone());
        let score = self.score.clone();
        cx.spawn(async move |this, cx| {
            let started = Instant::now();
            let of = look.clone();
            let images = cx
                .background_executor()
                .spawn(async move {
                    let fingers = of.fingers.as_ref();
                    let images =
                        raster::pages(&score, &pages, of.width, of.ink, &of.quiet, fingers);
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
                        images.extend(pages.flat_map(|drawn| drawn.sheet.parts));
                        give_back(images, cx);
                    })
                    .detach();
                }
                let mut old = Vec::new();
                for (page, sheet) in images {
                    let look = look.clone();
                    let before = this.images[page].replace(Drawn { sheet, look });
                    old.extend(before.into_iter().flat_map(|drawn| drawn.sheet.parts));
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

    /// The height of the view: not laid out yet, it is the window's at most.
    fn view_height(&self, window: &Window) -> f32 {
        match f32::from(self.scroll.bounds().size.height) {
            view if view > 0. => view,
            _ => f32::from(window.viewport_size().height),
        }
    }

    /// The room over the first page and under the last: in a strip, enough for their first and last
    /// systems to come to its middle.
    fn edge(&self, window: &Window) -> f32 {
        let (gap, scale) = (f32::from(PAGE_GAP), window.scale_factor());
        match self.strip {
            true => gap.max((self.view_height(window) / 2. * scale).ceil() / scale),
            false => gap,
        }
    }

    fn layout(&self, page_width: f32, window: &Window) -> Layout {
        let (gap, scale) = (f32::from(PAGE_GAP), window.scale_factor());
        let edge = self.edge(window);
        let mut top = edge;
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
        let view = self.view_height(window);
        Layout { pages, edge, view }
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
    /// or higher for the whole of it to be seen in a low one; in the middle of a strip.
    fn target(&self, layout: &Layout, page: usize, system: (f32, f32)) -> f32 {
        let (top, bottom) = self.span(page, system);
        let at = &layout.pages[page];
        let k = (at.end - at.start) / self.score.page_size(page).1;
        let view = layout.view;
        let middle = (view - (bottom - top) * k) / 2.;
        let above = match self.strip {
            true => middle,
            false => middle.min(view / 3.),
        };
        let above = above.max(ABOVE_SYSTEM);
        (at.start + top * k - above).min(layout.foot()).max(0.)
    }

    /// The pages whose images are kept, `width` device pixels wide: those in view, those around
    /// `cursor`, the next one the play comes to after `measure`, those it comes back to, those after, then the nearest ones.
    fn wanted(
        &self,
        layout: &Layout,
        width: u32,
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
        let looped = self.playhead.looped();
        // From 1: the place of the next one.
        let next = measure.unwrap_or(measures.len());
        // The play goes no further than the end of the loop's part it is in.
        let mut parts = looped.as_slice().iter();
        let end = parts
            .find(|(_, last)| *last + 1 >= next)
            .map_or(measures.len(), |(_, last)| *last + 1);
        let (mut ahead, mut system) = (Vec::new(), None);
        for next in measures.iter().take(end).skip(next) {
            if ahead.len() >= AHEAD {
                break;
            }
            if system.replace((next.page, next.area.top)) != Some((next.page, next.area.top)) {
                let pages = around(next.page, next.area.top, next.area.bottom);
                ahead.extend(
                    pages
                        .filter(|page| !first.contains(page) && !ahead.contains(page))
                        .collect::<Vec<_>>(),
                );
            }
        }
        let mut ahead = ahead.into_iter();
        first.extend(ahead.next());
        for &(start, _) in looped.as_slice() {
            let start = measures.get(start).into_iter();
            first.extend(start.flat_map(|it| around(it.page, it.area.top, it.area.bottom)));
        }
        first.extend(ahead);
        let nearest = (0..count).flat_map(|away| {
            let after = Some(seen.end + away).filter(|&page| page < count);
            let before = seen.start.checked_sub(away + 1);
            [after, before].into_iter().flatten()
        });
        // Round a loop, those drawn already before others: the parts of one may be far apart, and what
        // is around each would be drawn again at each round.
        let round = !looped.as_slice().is_empty();
        let drawn = nearest
            .clone()
            .filter(|&page| round && self.images[page].is_some());
        let mut wanted = Wanted {
            pages: Vec::new(),
            now: 0,
        };
        let mut left = MOST;
        let mut taken = vec![false; count];
        for (place, page) in first.into_iter().chain(drawn).chain(nearest).enumerate() {
            if std::mem::replace(&mut taken[page], true) {
                continue;
            }
            let weight = raster::weight(self.score.page_size(page), width);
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
        let left: Vec<_> = left.flat_map(|drawn| drawn.sheet.parts).collect();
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
            // It goes there even if the piece is paused meanwhile.
            self.shown = false;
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
            Some(reading) => Moment {
                cursor: reading.at.map(|(at, _)| at),
                ..Moment::default()
            },
            None => score.at(read_at(&score, self.playhead.position())),
        };
        let measure = moment.measure.map(|m| m.number);
        if measure != self.followed {
            self.followed = measure;
            self.shown &= self.playhead.moving();
        }
        // Over the fingers of its system too.
        let cursor = moment.cursor.map(|at| {
            let (top, bottom) = self.span(at.page, (at.top, at.bottom));
            Cursor { top, bottom, ..at }
        });
        let layout = self.layout(page_width, window);
        self.stay(&layout, page_width, window);
        if let Some(cursor) = cursor
            && self.begun
            && (self.playhead.moving() || !self.shown)
        {
            // The first jump is tried again until it lands: what stands around the score may still
            // change its room, and an offset beyond it is cut short.
            let there = self.follow(cursor, &layout, !self.shown);
            self.shown |= there;
            if std::mem::take(&mut self.settling) {
                self.shown = false;
            }
            if !self.shown {
                window.request_animation_frame();
            }
        }
        let wanted = self.wanted(&layout, look.width, cursor, measure);
        self.keep(&wanted, cx);
        self.redraw(look, &wanted, cx);
        self.light(cx);
        self.strike(moment.sounding, cx);
        if !self.begun {
            return Vec::new();
        }
        let seen = self.seen(&layout);
        let dragged = self.drag.map(|drag| [drag.bars]);
        let passages = dragged.as_ref().map_or(&self.framed[..], |bars| &bars[..]);
        let played = if dragged.is_some() {
            Some(0)
        } else {
            self.played
        };
        // A bar a repeat plays again is framed once, as it is played when it is.
        let mut framed: Vec<(Placed, bool)> = Vec::new();
        for (at, &bars) in passages.iter().enumerate() {
            for mut frame in frames(&score, bars) {
                let a = &mut frame.area;
                (a.top, a.bottom) = self.span(frame.page, (a.top, a.bottom));
                let now = played == Some(at);
                let same = |it: &&mut (Placed, bool)| it.0 == frame;
                match framed.iter_mut().find(same) {
                    Some(known) => known.1 |= now,
                    None => framed.push((frame, now)),
                }
            }
        }
        // A strip is the system played alone, unless the player looks elsewhere in the pages.
        let there = (self.scrolled() - self.placed).abs() < 1. && self.drag.is_none();
        let alone = cursor.filter(|_| self.strip && there);
        // Past the fingers the next system may be nearer still.
        let beyond = self.fingers_on().map_or(0., |fingers| fingers.beyond());
        let past = |k: f32| {
            let of = |fingered: bool| match (self.strip, fingered) {
                (true, true) => STRIP_OVER.min(beyond * k),
                (true, false) => STRIP_OVER,
                (false, _) => CURSOR_OVER,
            };
            let ends = cursor.zip(moment.cursor);
            ends.map_or((0., 0.), |(with, own)| {
                (of(with.top < own.top), of(with.bottom > own.bottom))
            })
        };
        // The hand of the note asked, or the one played; the right one's for both.
        let asked = self.reading.as_ref().and_then(|reading| reading.at);
        let hand = match (asked, self.quiet) {
            (Some((_, Hand::Left)), _) | (None, Some(Hand::Right)) => theme::SECOND,
            _ => theme::ACCENT,
        };
        self.images
            .iter()
            .enumerate()
            .map(|(page, drawn)| {
                let sheet = drawn.as_ref().map(|drawn| &drawn.sheet);
                let (width, height) = score.page_size(page);
                let k = page_width / width;
                // Where the player scrolls faster than the pages are drawn.
                let waiting = (sheet.is_none() && seen.contains(&page))
                    .then(|| Skeleton::new(("score-skeleton", page)))
                    .map(|skeleton| skeleton.w(px(page_width)).h(px(height * k)));
                let place = |left: f32, top: f32, w: f32, h: f32| {
                    div()
                        .absolute()
                        .left(px(left * k))
                        .top(px(top * k))
                        .w(px(w * k))
                        .h(px(h * k))
                };
                let frames = framed.iter().enumerate();
                // Those of the other lines are hidden with them.
                let frames = frames.filter(|(_, (at, _))| {
                    let middle = (at.area.top + at.area.bottom) / 2.;
                    at.page == page
                        && alone
                            .is_none_or(|c| c.page == page && (c.top..c.bottom).contains(&middle))
                });
                let frames = frames.map(|(at, &(frame, now))| {
                    let a = frame.area;
                    let (edge, ground) = if now { (1., 0.07) } else { (0.4, 0.) };
                    div()
                        .id(("score-frame", at))
                        .absolute()
                        .left(px(a.left * k))
                        .top(px(a.top * k - FRAME_OVER))
                        .w(px(a.width() * k))
                        .h(px(a.height() * k + 2. * FRAME_OVER))
                        .rounded(CURSOR_ROUND)
                        .border_2()
                        .border_color(p.acc.opacity(edge))
                        .bg(p.acc.opacity(ground))
                        .test_support()
                });
                let struck = self.struck.iter().filter(|it| it.head.page == page);
                let heads = struck.map(|it| {
                    let [left, top, wide, high] = it.place;
                    place(left, top, wide, high).child(img(it.image.clone()).size_full())
                });
                // A halo around each note judged. Where no keyboard is under the pages to say its
                // word, that word is over it, rising; the newest by its note, an older one in its way
                // lifted over it.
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
                    if self.strip && !self.low(window) {
                        continue;
                    }
                    let word = ("score-word", said.len());
                    let size = flash::SCORE_WORD_SIZE;
                    let text = SharedString::from(flash.says());
                    let tall = (size * 1.3).round();
                    let run = TextRun {
                        font: Font {
                            weight: FontWeight::SEMIBOLD,
                            ..font(typography::UI)
                        },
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
                    words.push(
                        div()
                            .id(word)
                            .absolute()
                            .left(px(place.left))
                            .top(px(place.top))
                            .w(px(place.wide))
                            .px(px(flash::WORD_PAD))
                            .bg(p.bg.opacity(flash::WORD_GROUND * strength))
                            .rounded(px(3.))
                            .whitespace_nowrap()
                            .font_family(typography::UI)
                            .semibold()
                            .text_size(px(size))
                            .line_height(px(tall))
                            .text_color(ink.opacity(strength))
                            .child(text)
                            .test_support(),
                    );
                }
                let (up, down) = past(k);
                let line = cursor.filter(|c| c.page == page).map(|c| {
                    div()
                        .id("score-cursor")
                        .absolute()
                        .left(px((c.x + self.half_head) * k - CURSOR_WIDE / 2.))
                        .top(px(c.top * k - up))
                        .w(px(CURSOR_WIDE))
                        .h(px((c.bottom - c.top) * k + up + down))
                        .rounded(CURSOR_ROUND)
                        .bg(hex(hand).opacity(CURSOR_INK))
                        .test_support()
                });
                // The title, and the systems before and after.
                let hidden = alone.map(|c| match c.page == page {
                    true => [(0., c.top * k - up), (c.bottom * k + down, height * k)],
                    false => [(0., height * k), (0., 0.)],
                });
                let hidden = hidden.into_iter().flatten().enumerate();
                let hidden = hidden.map(|(part, (from, to))| {
                    div()
                        .id(("score-hidden", 2 * page + part))
                        .absolute()
                        .left_0()
                        .top(px(from))
                        .w_full()
                        .h(px((to - from).max(0.)))
                        .bg(p.bg)
                        .test_support()
                });
                let printed = div()
                    .size_full()
                    .children(sheet.into_iter().flat_map(printed))
                    .children(waiting);
                div()
                    .id(("score-page", page))
                    .relative()
                    .flex_none()
                    .w(px(page_width))
                    .h(px(height * k))
                    // Under the notes, to hide none.
                    .children(line)
                    .child(printed)
                    .children(hidden)
                    // Over what is hidden, which starts within them.
                    .children(frames)
                    .children(self.lit(page, k))
                    .children(heads)
                    .children(judged)
                    .children(words)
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
        // Unless the player scrolled away from the cursor.
        let follows = (self.scrolled() - self.placed).abs() < 1.;
        if self.window != size {
            self.window = size;
            // The room left is known once this frame is laid out: the next one fits the pages to it.
            window.request_animation_frame();
            if follows {
                self.shown = false;
                self.settling = true;
            }
        }
        // While it settles, the view still has the height it had before.
        let laid_out = f32::from(self.scroll.bounds().size.height);
        if !self.settling && laid_out > 0. {
            if self.strip && follows && self.room != laid_out {
                // A strip of another height has another middle.
                self.shown = false;
            }
            self.room = laid_out;
        }
        let page_width = self.page_width(window);
        let look = Look {
            width: (page_width * window.scale_factor()).round() as u32,
            // The ink the theme heads to: a theme's fade is not rasterized frame by frame.
            ink: target_palette(cx).text.to_rgb(),
            quiet: self.quiet_staves.clone(),
            fingers: self.fingers_drawn(cx),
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
        let high = self.layout(page_width, window).high();
        // No higher than a score of a few systems, which would cut it as it fades in.
        let room = (high - 2. * f32::from(PAGE_GAP)).max(0.);
        let block = Skeleton::new("score-skeleton")
            .w(px(page_width))
            .h(px((page_width * 1.3).min(room)));
        // As high as the pages that take its place, and where the view is: they have all their room as
        // soon as they fade in, and a score opened far down is not seen going there.
        let skeleton = div().relative().w_full().h(px(high)).child(
            div()
                .absolute()
                .top(px(self.scrolled()) + PAGE_GAP)
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .child(block),
        );
        let content = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(PAGE_GAP)
            .py(px(self.edge(window)))
            .children(pages);
        div()
            .id("score-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .when(self.choosing, |score| {
                score
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseDownEvent, window, cx| {
                            this.press(event.position, window, cx);
                        }),
                    )
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        this.stretch(event, window, cx);
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, cx| this.let_go(cx)),
                    )
                    .on_mouse_up_out(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, cx| this.let_go(cx)),
                    )
            })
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
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::sync::{Arc, OnceLock};
    use std::time::Duration;

    use gpui_design_system::color::hex;
    use gpui_design_system::theme::{set_palette, target_palette};
    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Context, Entity, IntoElement, Modifiers, MouseButton, ParentElement as _,
        Pixels, Point, Render, RenderImage, Rgba, Styled as _, TestAppContext, VisualTestContext,
        Window, div, point, px, size,
    };

    use super::{
        ABOVE_SYSTEM, Bars, CURSOR_OVER, CURSOR_WIDE, FRAME_OVER, Lit, LitInk, Playhead, Reading,
        ScoreView, frames, measure_at, measures_between, quiet_staves, read_at,
    };
    use crate::clock::Spans;
    use crate::engraver::Engraver;
    use crate::hand_view::Plan;
    use crate::piece_file::Kind;
    use crate::raster::{self, Sheet};
    use crate::score::{Cursor, Placed, Score, pages_read_here};
    use crate::score_fingers::{self, Hands};
    use crate::theme;
    use crate::timeline::{Hand, PartHand, Timeline, testing};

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
        let (host, cx) = opening(score, head, cx);
        settle(cx);
        (host, cx)
    }

    /// A window that shows `score`, at its first frame.
    fn opening(
        score: Arc<Score>,
        head: Box<dyn Playhead>,
        cx: &mut TestAppContext,
    ) -> (Entity<Host>, &mut VisualTestContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        cx.add_window_view(|_, cx| Host {
            score: Some(cx.new(|_| ScoreView::new(score, head))),
            shown: true,
        })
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
            let at = Cursor {
                page: from.page,
                x: from.area.left,
                top: from.area.top,
                bottom: from.area.bottom,
            };
            let reading = Reading {
                lit: vec![Lit { from, ink }],
                at: Some((at, Hand::Right)),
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
    fn notes_left_midway_keep_no_image_whatever_is_shown_next(cx: &mut TestAppContext) {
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
        shown(long_score(), head, cx)
    }

    fn long_score() -> Arc<Score> {
        static SCORE: OnceLock<Arc<Score>> = OnceLock::new();
        let score = SCORE.get_or_init(|| Arc::new(engraved(long_song(1_000))));
        score.clone()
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

    /// The pages a part of which was painted at the last frame: neither out of view, nor cut off by
    /// what they fade in.
    fn painted(view: &Entity<ScoreView>, cx: &mut VisualTestContext) -> Vec<usize> {
        let count = view.read_with(cx, |view, _| view.score.pages().len());
        cx.update(|window, _| {
            let bounds = |id: &'static str| window.find(id).bounds();
            let within = bounds("score-scroll").intersect(&bounds("score-pages"));
            let is_painted = |page: &usize| {
                let page = window.find(("score-page", *page)).bounds();
                page.top() < within.bottom() && page.bottom() > within.top()
            };
            (0..count).filter(is_painted).collect()
        })
    }

    #[gpui_kit::test]
    fn no_page_is_painted_blank_as_a_long_score_opened_in_its_middle_fades_in(
        cx: &mut TestAppContext,
    ) {
        let score = long_score();
        let head = Sent::default();
        head.at.set(score.duration() * 0.5);
        let middle = score.at(head.at.get()).cursor.unwrap().page;
        let (host, cx) = opening(score, Box::new(head), cx);
        let view = host.read_with(cx, |host, _| host.score.clone().unwrap());
        cx.run_until_parked();
        assert!(is_drawn(&view, middle, cx), "its first images are there");
        let (mut blank, mut away) = (Vec::new(), Vec::new());
        // 280 ms, and some more.
        for frame in 0..30 {
            cx.executor().advance_clock(Duration::from_millis(17));
            cx.update(|window, _| window.refresh());
            let painted = painted(&view, cx);
            if !painted.contains(&middle) {
                let room = cx.update(|window, _| window.find("score-pages").bounds());
                away.push((frame, painted.clone(), room.size.height));
            }
            let is_blank = |page: &usize| !is_drawn(&view, *page, cx);
            blank.extend(painted.into_iter().filter(is_blank).map(|it| (frame, it)));
            if frame % 4 == 3 {
                cx.run_until_parked();
            }
        }
        // With the height the pages had then: less than theirs, it cuts the way to the middle short.
        let said = format!("off page {middle}, (frame, pages, height of them all): {away:?}");
        assert!(blank.is_empty(), "(frame, page) blank: {blank:?}, {said}");
        assert!(away.is_empty(), "{said}");
    }

    /// A score of one page, 100 wide and `high`, all ink.
    fn one_page(high: usize) -> Arc<Score> {
        let mut engraved = testing::engraved_apart();
        engraved.pages = vec![format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="100" height="{high}"><path d="M0 0 L100 0 L100 {high} L0 {high} Z"/></svg>"#
        )];
        Arc::new(Score::place(engraved).unwrap())
    }

    #[gpui_kit::test]
    fn what_waits_for_a_short_score_is_no_higher_than_its_page(cx: &mut TestAppContext) {
        let (_, cx) = opening(one_page(40), Box::new(Still), cx);
        let (block, room) = cx.update(|window, _| {
            let bounds = |id: &'static str| window.find(id).bounds();
            (bounds("score-skeleton"), bounds("score-pages"))
        });
        assert!(
            block.bottom() <= room.bottom(),
            "{block:?} is cut by {room:?}"
        );
    }

    /// On a screen that draws at twice the size.
    #[gpui_kit::test]
    fn a_page_higher_than_a_card_takes_is_shown_whole_and_sharp(cx: &mut TestAppContext) {
        let (host, cx) = hosting(one_page(800), Box::new(Still), cx);
        cx.simulate_resize(size(px(864.), px(900.)));
        settle(cx);
        let view = host.read_with(cx, |host, _| host.score.clone().unwrap());
        let parts: Vec<(f32, f32)> = view.read_with(cx, |view, _| {
            let sizes = view.images().into_iter().map(|part| part.size(0));
            sizes
                .map(|it| (it.width.0 as f32, it.height.0 as f32))
                .collect()
        });
        for (_, high) in &parts {
            assert!(*high <= 8_192., "an image is {high} pixels high");
        }
        assert!(parts.len() > 1, "the page is not that high: {parts:?}");
        let (scale, page, shown) = cx.update(|window, _| {
            let part = |part: usize| window.find(("score-part", part)).bounds();
            let shown: Vec<_> = (0..parts.len()).map(part).collect();
            let page = window.find(("score-page", 0usize)).bounds();
            (window.scale_factor(), page, shown)
        });
        let mut top = page.top();
        for ((wide, high), at) in parts.into_iter().zip(shown) {
            assert_eq!(at.top(), top, "nothing is between two");
            top = at.bottom();
            // A pixel of the image for each of the screen.
            let there = at.size.map(|side| f32::from(side) * scale);
            let near = (there.width - wide).abs() < 1.5 && (there.height - high).abs() < 1.5;
            assert!(near, "{wide} by {high} pixels in {there:?}");
        }
        assert_eq!(top, page.bottom(), "all of the page");
    }

    #[gpui_kit::test]
    fn the_shapes_of_a_long_score_are_kept_for_a_few_pages(cx: &mut TestAppContext) {
        let head = Sent::default();
        let (_, score, cx) = long(&head, cx);
        for share in [0., 0.5, 1.] {
            head.at.set((score.duration() - 1.) * share);
            settle(cx);
            let (kept, pages) = (score.shapes_kept().len(), score.pages().len());
            assert!(kept <= 8, "the shapes of {kept} pages of {pages} are kept");
        }
    }

    /// Sent to the end of `score`, then scrolled back by the player to its first page, let go since.
    fn back_to_a_page_let_go(
        view: &Entity<ScoreView>,
        score: &Score,
        head: &Sent,
        cx: &mut VisualTestContext,
    ) {
        head.at.set(score.duration() - 1.);
        settle(cx);
        assert!(!is_drawn(view, 0, cx), "the first page is still there");
        view.update(cx, |view, cx| {
            view.scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        });
    }

    #[gpui_kit::test]
    fn a_page_let_go_is_never_empty_when_the_player_comes_back_to_it(cx: &mut TestAppContext) {
        let head = Sent::default();
        let (view, score, cx) = long(&head, cx);
        back_to_a_page_let_go(&view, &score, &head, cx);
        let mut waited = false;
        for frame in 0..12 {
            cx.update(|window, _| window.refresh());
            for page in painted(&view, cx) {
                let drawn = is_drawn(&view, page, cx);
                let waits = ("score-skeleton", page);
                let waits = cx.update(|window, _| window.try_find(waits).is_some());
                assert!(drawn || waits, "page {page} is empty at frame {frame}");
                waited |= waits;
            }
            if frame % 4 == 3 {
                cx.run_until_parked();
            }
        }
        assert!(waited, "it was there at once");
        assert!(is_drawn(&view, 0, cx), "it is not drawn again");
    }

    #[gpui_kit::test]
    fn a_page_let_go_is_read_again_off_the_thread_of_the_interface(cx: &mut TestAppContext) {
        // Its own: no other test has its pages read.
        let score = Arc::new(engraved(long_song(1_000)));
        let head = Sent::default();
        let (view, score, cx) = shown(score, &head, cx);
        head.at.set(score.duration() - 1.);
        settle(cx);
        let kept = score.shapes_kept();
        assert!(!kept.contains(&0), "nothing is to be read again: {kept:?}");
        let before = pages_read_here();
        back_to_a_page_let_go(&view, &score, &head, cx);
        settle(cx);
        assert!(is_drawn(&view, 0, cx), "it is not drawn again");
        assert_eq!(pages_read_here() - before, 0, "pages read here");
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

    #[gpui_kit::test]
    fn the_images_of_the_pages_left_are_given_back(cx: &mut TestAppContext) {
        let head = Sent::default();
        let (view, score, cx) = long(&head, cx);
        let old = view.read_with(cx, |view, _| view.images());
        head.at.set(score.duration() - 1.);
        settle(cx);
        let new = view.read_with(cx, |view, _| view.images());
        let is_left = |old: &Arc<RenderImage>| !new.iter().any(|new| Arc::ptr_eq(old, new));
        let left: Vec<_> = old.into_iter().filter(is_left).collect();
        assert!(!left.is_empty(), "no page is left");
        assert_eq!(kept(&left, cx), 0, "of {} the window keeps", left.len());
    }

    #[gpui_kit::test]
    fn a_piece_paused_before_its_page_is_drawn_still_shows_its_cursor(cx: &mut TestAppContext) {
        let head = Sent::default();
        let (view, score, cx) = long(&head, cx);
        head.moving.set(true);
        head.at.set(score.duration() - 1.);
        cx.update(|window, _| window.refresh());
        assert!(!is_drawn(&view, score.pages().len() - 1, cx));
        head.moving.set(false);
        never_blank(&view, "paused", cx);
    }

    /// As Rework does: once each part was played, nothing is drawn any more.
    #[gpui_kit::test]
    fn a_loop_of_parts_far_apart_draws_each_page_once(cx: &mut TestAppContext) {
        let parts = [0, 500, 999];
        let head = Sent {
            looped: Spans::of(parts.map(|part| (part, part))),
            ..Sent::default()
        };
        head.moving.set(true);
        let (view, score, cx) = long(&head, cx);
        let round = |cx: &mut VisualTestContext| {
            let mut images = Vec::new();
            for part in parts {
                head.at.set(score.measures()[part].at);
                settle(cx);
                images.extend(view.read_with(cx, |view, _| view.images()));
            }
            images
        };
        round(cx);
        let before = round(cx);
        let again = round(cx);
        let is_new = |new: &&Arc<RenderImage>| !before.iter().any(|old| Arc::ptr_eq(old, new));
        let drawn = again.iter().filter(is_new).count();
        assert_eq!(drawn, 0, "images drawn again");
    }

    #[gpui_kit::test]
    fn the_next_page_comes_before_the_start_of_the_loop(cx: &mut TestAppContext) {
        let head = Sent {
            looped: Spans::of([(0, 999)]),
            ..Sent::default()
        };
        let (view, score, cx) = long(&head, cx);
        let measure = score.measures().iter().find(|it| it.page == 5).unwrap();
        head.at.set(measure.at);
        settle(cx);
        let wanted = view.update_in(cx, |view, window, _| {
            let width = view.images[5].as_ref().unwrap().look.width;
            let layout = view.layout(view.wide, window);
            let cursor = view.score.at(measure.at).cursor;
            view.wanted(&layout, width, cursor, Some(measure.number))
        });
        let next = wanted.pages[..wanted.now].iter().max().unwrap() + 1;
        assert_eq!(wanted.pages[wanted.now], next, "{:?}", wanted.pages);
    }

    /// Each image is copied for the window as it is first shown: one at a time, not to hold a frame up.
    #[gpui_kit::test]
    fn the_pages_around_are_drawn_one_by_one_while_the_piece_plays(cx: &mut TestAppContext) {
        let head = Sent::default();
        let (view, score, cx) = long(&head, cx);
        head.moving.set(true);
        head.at.set(score.duration() - 1.);
        cx.update(|window, _| window.refresh());
        let last = score.pages().len() - 1;
        let (mut before, mut waited) = (view.read_with(cx, |view, _| view.images()), true);
        let mut most = 0;
        while cx.executor().tick() {
            let now = view.read_with(cx, |view, _| view.images());
            let is_new = |new: &&Arc<RenderImage>| !before.iter().any(|old| Arc::ptr_eq(old, new));
            let new = now.iter().filter(is_new).count();
            if !waited {
                most = most.max(new);
            }
            waited &= !is_drawn(&view, last, cx);
            before = now;
        }
        assert_eq!(most, 1, "pages drawn at once");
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
    fn a_piece_closed_as_its_notes_are_read_keeps_no_image(cx: &mut TestAppContext) {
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

    /// A score, and each note's hand.
    type Handed = (Arc<Score>, Vec<(Placed, Hand)>);

    /// Two staves, 108 measures on three pages, the first eight played twice.
    fn exercise() -> Handed {
        static EXERCISE: OnceLock<Handed> = OnceLock::new();
        let engrave = || {
            let folder = tempfile::tempdir().unwrap();
            let engraver = Engraver::start(Some(folder.path().join("gamme")));
            let piece = include_str!("../tests/fixtures/exercise-in-c.musicxml").to_owned();
            let engraved = engraver.engrave_score(Kind::MusicXml, piece).unwrap();
            let timeline =
                Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)
                    .unwrap();
            assert_eq!(timeline.hands(), HANDS);
            let score = Score::place(engraved).unwrap();
            let notes = timeline.notes().iter();
            let notes = notes
                .filter_map(|note| Some((score.head(timeline.element(note)?)?, note.hand)))
                .collect();
            (Arc::new(score), notes)
        };
        EXERCISE.get_or_init(engrave).clone()
    }

    const HANDS: [PartHand; 2] = [PartHand::Right, PartHand::Left];

    /// The first measure of a system that is not the first, by its place in the order of play.
    fn next_system(score: &Score) -> usize {
        let measures = score.measures();
        let other = |at: &usize| {
            let (before, it) = (&measures[at - 1], &measures[*at]);
            it.page == before.page && it.area.top > before.area.top
        };
        (1..measures.len()).find(other).unwrap()
    }

    /// The system played at `at` is whole in the view with its cursor, and in the middle of it.
    fn is_centred(score: &Score, at: f64, what: &str, cx: &mut VisualTestContext) {
        let measure = score.at(at).measure.unwrap();
        let (page, all) = cx.update(|window, _| {
            let page = window.find(("score-page", measure.page)).bounds();
            (page, window.find("score-scroll").bounds())
        });
        let k = f32::from(page.size.width) / score.page_size(measure.page).0;
        let down = |y: f32| f32::from(page.top() - all.top()) + y * k;
        let (top, bottom) = (down(measure.area.top), down(measure.area.bottom));
        let high = f32::from(all.size.height);
        let whole = top - CURSOR_OVER >= -1. && bottom + CURSOR_OVER <= high + 1.;
        assert!(whole, "{what}: {top} to {bottom} in {high}");
        let off = (top + bottom) / 2. - high / 2.;
        assert!(off.abs() < 2., "{what}: {off} off the middle");
    }

    #[gpui_kit::test]
    fn a_strip_shows_the_system_played_whole_and_in_its_middle(cx: &mut TestAppContext) {
        let (score, _) = exercise();
        let head = Sent::default();
        let (view, _, cx) = shown(score.clone(), &head, cx);
        view.update(cx, |view, cx| view.set_strip(true, cx));
        for wide in [900., 1_100., 1_900.] {
            cx.simulate_resize(size(px(wide), px(700.)));
            settle(cx);
            let tall = view.update_in(cx, |view, window, _| view.strip_height(window));
            for share in [0.75, 1.5] {
                cx.simulate_resize(size(px(wide), (tall * share).round()));
                settle(cx);
                // Its first system, one sent to, and its last.
                for part in [0., 0.5, 1.] {
                    let at = (score.duration() - 1.) * part;
                    head.at.set(at);
                    settle(cx);
                    let what = format!("{wide} wide, {share} of its height, at {part}");
                    is_centred(&score, at, &what, cx);
                }
            }
        }
    }

    #[gpui_kit::test]
    fn a_strip_as_high_as_it_asks_has_its_pages_at_their_full_width(cx: &mut TestAppContext) {
        let (score, _) = exercise();
        let (view, _, cx) = shown(score, &Sent::default(), cx);
        cx.simulate_resize(size(px(1_100.), px(700.)));
        settle(cx);
        let full = view.read_with(cx, |view, _| view.wide);
        let tall = view.update_in(cx, |view, window, _| view.strip_height(window));
        view.update(cx, |view, cx| view.set_strip(true, cx));
        for (height, is_full) in [(tall, true), (tall * 0.75, false)] {
            cx.simulate_resize(size(px(1_100.), height));
            settle(cx);
            let wide = view.read_with(cx, |view, _| view.wide);
            assert_eq!((wide - full).abs() < 0.5, is_full, "{wide} of {full}");
        }
    }

    #[gpui_kit::test]
    fn a_strip_goes_to_the_next_system_as_the_play_does(cx: &mut TestAppContext) {
        let (score, _) = exercise();
        let next = next_system(&score);
        let head = Sent::default();
        let (view, _, cx) = shown(score.clone(), &head, cx);
        view.update(cx, |view, cx| view.set_strip(true, cx));
        let tall = view.update_in(cx, |view, window, _| view.strip_height(window));
        cx.simulate_resize(size(px(1_664.), tall));
        head.moving.set(true);
        for index in [next - 1, next] {
            let at = score.measures()[index].at;
            head.at.set(at);
            for _ in 0..4 {
                settle(cx);
            }
            is_centred(&score, at, &format!("measure {index}"), cx);
        }
    }

    #[gpui_kit::test]
    fn the_cursor_is_a_column_around_the_note_over_its_system(cx: &mut TestAppContext) {
        let (score, _) = exercise();
        let (_, _, cx) = shown(score.clone(), &Sent::default(), cx);
        let moment = score.at(0.);
        let (cursor, note) = (moment.cursor.unwrap(), moment.sounding[0].area);
        let (page, line) = cx.update(|window, _| {
            let page = window.find(("score-page", cursor.page)).bounds();
            (page, window.find("score-cursor").bounds())
        });
        let k = f32::from(page.size.width) / score.page_size(cursor.page).0;
        let near = |a: Pixels, b: f32| assert!((f32::from(a) - b).abs() < 1.5, "{a:?}, {b}");
        near(line.size.width, CURSOR_WIDE);
        let middle = (note.left + note.right) / 2. * k;
        near(line.center().x - page.left(), middle);
        near(line.top() - page.top(), cursor.top * k - CURSOR_OVER);
        near(line.bottom() - page.top(), cursor.bottom * k + CURSOR_OVER);
    }

    /// How much ink there is at `head` on the image of its page.
    fn coverage(sheet: &Sheet, score: &Score, head: Placed) -> f32 {
        let k = sheet.size().0 as f32 / score.page_size(head.page).0;
        let a = head.area;
        let area = [a.left, a.top, a.width(), a.height()].map(|at| at * k);
        let (part, _) = raster::part(sheet, area, Rgba::default(), 1.).unwrap();
        let alphas = part.as_bytes(0).unwrap().iter().skip(3).step_by(4);
        alphas.map(|alpha| f32::from(*alpha)).sum()
    }

    #[gpui_kit::test]
    fn the_notes_of_the_quiet_hand_alone_are_faint(cx: &mut TestAppContext) {
        let (score, notes) = exercise();
        let (view, _, cx) = shown(score.clone(), &Sent::default(), cx);
        let image = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| view.images[0].as_ref().unwrap().sheet.clone())
        };
        let whole = image(cx);
        view.update(cx, |view, cx| {
            view.set_hands(HANDS.to_vec(), notes.clone(), cx);
        });
        for quiet in [Hand::Left, Hand::Right] {
            let before = image(cx);
            view.update(cx, |view, cx| view.set_quiet(Some(quiet), cx));
            cx.update(|window, _| window.refresh());
            let same = Arc::ptr_eq(&before.parts[0], &image(cx).parts[0]);
            assert!(same, "the old one meanwhile");
            settle(cx);
            let now = image(cx);
            for (head, hand) in notes.iter().filter(|(head, _)| head.page == 0) {
                let share = coverage(&now, &score, *head) / coverage(&whole, &score, *head);
                match *hand == quiet {
                    true => assert!(share < 0.85, "{hand:?} at {share}"),
                    false => assert!((share - 1.).abs() < 0.03, "{hand:?} at {share}"),
                }
            }
        }
        view.update(cx, |view, cx| view.set_quiet(None, cx));
        settle(cx);
        assert_eq!(image(cx).parts[0].as_bytes(0), whole.parts[0].as_bytes(0));
    }

    #[test]
    fn a_staff_both_hands_share_is_never_quiet() {
        let staves = [PartHand::Right, PartHand::Split];
        assert_eq!(quiet_staves(&staves, Some(Hand::Right))[..], [true, false]);
        assert!(quiet_staves(&staves, Some(Hand::Left)).is_empty());
        assert!(quiet_staves(&staves, None).is_empty());
    }

    #[gpui_kit::test]
    fn the_heads_that_sound_are_in_the_ink_of_their_hand(cx: &mut TestAppContext) {
        let (score, notes) = exercise();
        let hand = |head: &Placed| notes.iter().find(|(it, _)| it == head).unwrap().1;
        let both = |at: &f64| {
            let hands: Vec<Hand> = score.at(*at).sounding.iter().map(hand).collect();
            hands.contains(&Hand::Right) && hands.contains(&Hand::Left)
        };
        let mut starts = score.measures().iter().map(|measure| measure.at);
        let at = starts.find(both).unwrap();
        let head = Sent::default();
        head.at.set(at);
        let (view, _, cx) = shown(score.clone(), &head, cx);
        view.update(cx, |view, cx| {
            view.set_hands(HANDS.to_vec(), notes.clone(), cx);
        });
        settle(cx);
        view.read_with(cx, |view, cx| {
            let p = target_palette(cx);
            assert_eq!(view.struck.len(), score.at(at).sounding.len());
            for struck in &view.struck {
                let ink = LitInk::from(hand(&struck.head)).of(&p).to_rgb();
                assert_eq!(struck.ink, ink);
            }
        });
    }

    #[gpui_kit::test]
    fn a_quiet_hand_that_is_silent_lights_no_head(cx: &mut TestAppContext) {
        let (score, notes) = exercise();
        let hand = |head: &Placed| notes.iter().find(|(it, _)| it == head).unwrap().1;
        let both = |at: &f64| {
            let hands: Vec<Hand> = score.at(*at).sounding.iter().map(hand).collect();
            hands.contains(&Hand::Right) && hands.contains(&Hand::Left)
        };
        let mut starts = score.measures().iter().map(|measure| measure.at);
        let head = Sent::default();
        head.at.set(starts.find(both).unwrap());
        let (view, _, cx) = shown(score.clone(), &head, cx);
        view.update(cx, |view, cx| {
            view.set_hands(HANDS.to_vec(), notes.clone(), cx);
            view.set_quiet(Some(Hand::Left), cx);
        });
        for silent in [false, true] {
            view.update(cx, |view, cx| view.set_silent(silent, cx));
            settle(cx);
            let lit = view.read_with(cx, |view, _| {
                let hands = view.struck.iter().map(|struck| hand(&struck.head));
                [Hand::Right, Hand::Left].map(|hand| hands.clone().any(|it| it == hand))
            });
            assert_eq!(lit, [true, !silent]);
        }
    }

    /// The beam is the right hand's, and what stands for it, two beats later, is the silent left hand's: its
    /// first note is lit on its own beat, in the right hand's ink.
    #[gpui_kit::test]
    fn a_note_the_silent_hand_plays_too_is_lit_for_the_other(cx: &mut TestAppContext) {
        let dance = include_str!("../tests/fixtures/short-dance.mei");
        let (start, rest) = dance.split_once("<layer n=\"1\">").unwrap();
        let (_, end) = rest.split_once("</staff>").unwrap();
        let staff = r#"<staffDef n="1" lines="5" clef.shape="G" clef.line="2"/>"#;
        let staves = format!("{staff}{}", staff.replace("n=\"1\"", "n=\"2\""));
        let bar = r##"<layer n="1"><beam xml:id="o"><note xml:id="p" pname="d" oct="4" dur="8"/><note xml:id="q" pname="f" oct="4" dur="8"/></beam></layer></staff><staff n="2"><layer n="1"><space dur="2"/><beam sameas="#o"/></layer></staff>"##;
        let piece = format!("{}{bar}{end}", start.replace(staff, &staves));
        let folder = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(folder.path().join("gamme")));
        let engraved = engraver.engrave_score(Kind::Mei, piece).unwrap();
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        let score = Arc::new(Score::place(engraved).unwrap());
        let first = score.head("p").unwrap();
        let notes = timeline.notes().iter();
        let notes: Vec<_> = notes
            .filter_map(|note| Some((score.head(timeline.element(note)?)?, note.hand)))
            .collect();
        assert!(notes.contains(&(first, Hand::Left)));

        let (view, _, cx) = shown(score, &Sent::default(), cx);
        view.update(cx, |view, cx| {
            view.set_hands(timeline.hands(), notes, cx);
            view.set_quiet(Some(Hand::Left), cx);
            view.set_silent(true, cx);
        });
        settle(cx);
        let lit = view.read_with(cx, |view, cx| {
            let right = LitInk::from(Hand::Right).of(&target_palette(cx)).to_rgb();
            let struck = view.struck.iter();
            let lit = struck.map(|struck| (struck.head == first, struck.ink == right));
            lit.collect::<Vec<_>>()
        });
        assert_eq!(lit, [(true, true)]);
    }

    /// The piece's title, and the systems before and after, in the room over and under it.
    #[gpui_kit::test]
    fn a_strip_shows_nothing_but_the_system_played(cx: &mut TestAppContext) {
        let (score, _) = exercise();
        let head = Sent::default();
        let (view, _, cx) = shown(score.clone(), &head, cx);
        let hidden = |page: usize, cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                let sheet = window.find(("score-page", page)).bounds();
                [0, 1].map(|part| {
                    let band = window.try_find(("score-hidden", 2 * page + part))?;
                    let band = band.bounds();
                    let down = |y: gpui_kit::Pixels| f32::from(y - sheet.top());
                    Some((down(band.top()), down(band.bottom()), sheet.size))
                })
            })
        };
        settle(cx);
        assert!(hidden(0, cx).iter().all(Option::is_none), "the pages whole");
        view.update(cx, |view, cx| view.set_strip(true, cx));
        cx.simulate_resize(size(px(1_100.), px(400.)));
        for part in [0., 0.5, 1.] {
            let at = (score.duration() - 1.) * part;
            head.at.set(at);
            settle(cx);
            let measure = score.at(at).measure.unwrap();
            let [over, under] = hidden(measure.page, cx);
            let (over, under) = (over.expect("over it"), under.expect("under it"));
            let k = f32::from(over.2.width) / score.page_size(measure.page).0;
            let (top, bottom) = (measure.area.top * k, measure.area.bottom * k);
            let near = |a: f32, b: f32| assert!((a - b).abs() < 1.5, "{a} for {b}, at {part}");
            near(over.0, 0.);
            // Close to its ink: what is drawn just over it may be the title's.
            near(over.1, (top - 4.).max(0.));
            near(under.0, bottom + 4.);
            near(under.1, f32::from(under.2.height).max(under.0));
            let (line, sheet) = cx.update(|window, _| {
                let sheet = window.find(("score-page", measure.page)).bounds();
                (window.find("score-cursor").bounds(), sheet)
            });
            near(f32::from(line.top() - sheet.top()), top - 4.);
            near(f32::from(line.bottom() - sheet.top()), bottom + 4.);
        }
    }

    /// A song of a few systems in a strip, the fingers suggested on it placed, shown for no hand yet.
    fn fingered<'a>(
        head: &Sent,
        cx: &'a mut TestAppContext,
    ) -> (Entity<ScoreView>, Arc<Score>, &'a mut VisualTestContext) {
        let (score, timeline, _) = score_fingers::testing::numbered(
            Kind::MusicXml,
            include_str!("../tests/fixtures/exercise-in-c.musicxml").to_owned(),
        );
        let (view, score, cx) = shown(score, head, cx);
        let plan = Arc::new(Plan::of(&timeline));
        view.update(cx, |view, cx| {
            view.set_strip(true, cx);
            view.suggest(Arc::new(timeline), plan, cx);
        });
        cx.simulate_resize(size(px(1_100.), px(400.)));
        settle(cx);
        (view, score, cx)
    }

    const BOTH: Hands = Hands {
        right: true,
        left: true,
    };

    fn first_page(view: &Entity<ScoreView>, cx: &mut VisualTestContext) -> Vec<u8> {
        view.read_with(cx, |view, _| {
            let page = view.images[0].as_ref().unwrap();
            page.sheet.parts[0].as_bytes(0).unwrap().to_vec()
        })
    }

    #[gpui_kit::test]
    fn the_fingers_suggested_are_on_the_score_while_they_are_shown(cx: &mut TestAppContext) {
        let (view, _, cx) = fingered(&Sent::default(), cx);
        view.update(cx, |view, cx| view.set_strip(false, cx));
        settle(cx);
        let none = first_page(&view, cx);
        let shown = |hands: Hands, cx: &mut VisualTestContext| {
            view.update(cx, |view, cx| view.show_fingers(hands, cx));
            settle(cx);
            first_page(&view, cx)
        };
        let both = shown(BOTH, cx);
        assert!(both != none, "they are drawn");
        let right = Hands {
            left: false,
            ..BOTH
        };
        let right = shown(right, cx);
        assert!(right != both && right != none, "those of one hand");
        assert!(shown(Hands::default(), cx) == none, "no more");
        shown(BOTH, cx);
        view.update(cx, |view, cx| {
            view.set_reading(Some(Reading::default()), cx);
        });
        settle(cx);
        assert!(first_page(&view, cx) == none, "nor where a note is asked");
    }

    #[gpui_kit::test]
    fn a_strip_shows_the_fingers_of_its_system_whole(cx: &mut TestAppContext) {
        let head = Sent::default();
        let (view, score, cx) = fingered(&head, cx);
        view.update(cx, |view, cx| view.show_fingers(BOTH, cx));
        settle(cx);
        let (tall, full, beyond) = view.update_in(cx, |view, window, _| {
            let beyond = view.fingers.as_ref().unwrap().beyond();
            let tall = f32::from(view.strip_height(window));
            (tall, view.full_width(window), beyond)
        });
        let mut past = 0;
        for measure in score.measures().iter().step_by(4) {
            head.at.set(measure.at);
            settle(cx);
            let own = (measure.area.top, measure.area.bottom);
            let (top, bottom) = view.read_with(cx, |view, _| view.span(measure.page, own));
            past += usize::from((top, bottom) != own);
            // As high as it asks to be, it has its pages at their full width.
            let high = (bottom - top) * full / score.page_size(measure.page).0;
            assert!(high + 2. * ABOVE_SYSTEM <= tall + 1., "{high} in {tall}");
            let (sheet, over, under, all) = cx.update(|window, _| {
                let hidden = |part| window.find(("score-hidden", 2 * measure.page + part));
                (
                    window.find(("score-page", measure.page)).bounds(),
                    hidden(0).bounds().bottom(),
                    hidden(1).bounds().top(),
                    window.find("score-scroll").bounds(),
                )
            });
            let k = f32::from(sheet.size.width) / score.page_size(measure.page).0;
            let down = |y: f32| sheet.top() + px(y * k);
            assert!(over <= down(top) + px(1.), "{}", measure.name);
            assert!(under >= down(bottom) - px(1.), "{}", measure.name);
            // Nothing of the next system is.
            let mut others = score.measures().iter();
            let next = others.find(|it| it.page == measure.page && it.area.top > own.0);
            let next = next.map_or(sheet.bottom(), |it| down(it.area.top));
            assert!(under <= next.max(down(own.1) + px(4.)), "{}", measure.name);
            if bottom > own.1 {
                let near = down(bottom) + px(beyond * k + 0.5);
                assert!(under <= near, "{under} past {near}");
            }
            assert!(down(top) >= all.top() - px(1.), "{}", measure.name);
            assert!(down(bottom) <= all.bottom() + px(1.), "{}", measure.name);
        }
        assert!(past > 0, "some go past their system");
    }

    #[gpui_kit::test]
    fn a_frame_draws_no_finger_again(cx: &mut TestAppContext) {
        let head = Sent::default();
        let (view, score, cx) = fingered(&head, cx);
        view.update(cx, |view, cx| view.show_fingers(BOTH, cx));
        settle(cx);
        let page = |cx: &mut VisualTestContext| {
            view.read_with(cx, |view, _| {
                let sheet = &view.images[0].as_ref().unwrap().sheet;
                (sheet.parts[0].clone(), view.fingers.clone().unwrap())
            })
        };
        let (image, placed) = page(cx);
        head.moving.set(true);
        for part in 0..8 {
            head.at.set(score.measures()[1].at * f64::from(part) / 8.);
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
        let (again, still) = page(cx);
        assert!(Arc::ptr_eq(&image, &again), "the image of the page");
        assert!(Arc::ptr_eq(&placed, &still), "where they are");
    }

    #[test]
    fn measures_are_framed_once_a_system() {
        let (score, _) = exercise();
        let measures = score.measures();
        let next = next_system(&score);
        let one = frames(&score, (next, next + 1));
        assert_eq!(one.len(), 1);
        assert_eq!(one[0].area.left, measures[next].area.left);
        assert_eq!(one[0].area.right, measures[next + 1].area.right);
        let two = frames(&score, (next - 1, next));
        let of = |index: usize| Placed {
            page: measures[index].page,
            area: measures[index].area,
        };
        assert_eq!(two, [of(next - 1), of(next)]);
        // From the end of the repeat back to its start, what is between is not played.
        assert_eq!(frames(&score, (7, 8)), [of(8), of(7)]);
    }

    /// The frames drawn, by their places.
    fn framed(cx: &mut VisualTestContext) -> usize {
        cx.update(|window, _| {
            let is_there = |at: &usize| window.try_find(("score-frame", *at)).is_some();
            (0..10).filter(is_there).count()
        })
    }

    #[gpui_kit::test]
    fn on_one_line_the_measures_of_the_others_are_not_framed(cx: &mut TestAppContext) {
        let (score, _) = exercise();
        let next = next_system(&score);
        let (view, _, cx) = shown(score, &Sent::default(), cx);
        view.update(cx, |view, cx| {
            view.set_framed(vec![(0, 0), (next, next)], Some(0), cx);
        });
        settle(cx);
        assert_eq!(framed(cx), 2);
        view.update(cx, |view, cx| view.set_strip(true, cx));
        settle(cx);
        assert_eq!(framed(cx), 1);
    }

    #[gpui_kit::test]
    fn the_measures_framed_are_until_they_are_no_more(cx: &mut TestAppContext) {
        let (score, _) = exercise();
        let next = next_system(&score);
        let (view, _, cx) = shown(score.clone(), &Sent::default(), cx);
        for (bars, count) in [
            (vec![(1, 1)], 1),
            (vec![(next - 1, next)], 2),
            (vec![(0, 0), (2, 2), (next, next)], 3),
            (Vec::new(), 0),
        ] {
            view.update(cx, |view, cx| view.set_framed(bars.clone(), Some(0), cx));
            settle(cx);
            assert_eq!(framed(cx), count, "{bars:?}");
        }
        view.update(cx, |view, cx| view.set_framed(vec![(1, 1)], Some(0), cx));
        settle(cx);
        let (page, frame) = cx.update(|window, _| {
            let page = window.find(("score-page", 0_usize)).bounds();
            (page, window.find(("score-frame", 0_usize)).bounds())
        });
        let k = f32::from(page.size.width) / score.page_size(0).0;
        let area = score.measures()[1].area;
        let near = |a: Pixels, b: f32| assert!((f32::from(a) - b).abs() < 1.5, "{a:?}, {b}");
        near(frame.left() - page.left(), area.left * k);
        near(frame.right() - page.left(), area.right * k);
        near(frame.top() - page.top(), area.top * k - FRAME_OVER);
        near(frame.bottom() - page.top(), area.bottom * k + FRAME_OVER);
    }

    #[test]
    fn a_point_of_the_page_is_in_the_measure_played_nearest() {
        let (score, _) = exercise();
        let measures = score.measures();
        for (index, measure) in measures.iter().enumerate() {
            let a = measure.area;
            let middle = ((a.left + a.right) / 2., (a.top + a.bottom) / 2.);
            let found = measure_at(&score, measure.page, middle, measure.at);
            assert_eq!(found, Some(index));
        }
        assert_eq!(measure_at(&score, 0, (0., 0.), 0.), None);
    }

    #[test]
    fn the_measures_between_two_are_those_of_one_time_through_a_repeat() {
        let (score, _) = exercise();
        let at = |index: usize| score.measures()[index].at;
        // Whichever is said first, and whichever time of each: that of where the piece stands.
        for (a, b) in [(1, 3), (3, 1), (9, 3), (3, 9)] {
            assert_eq!(measures_between(&score, a, b, at(2)), (1, 3));
            assert_eq!(measures_between(&score, a, b, at(12)), (9, 11));
        }
        // Past the repeat, its second time leads there.
        assert_eq!(measures_between(&score, 0, 17, at(0)), (8, 17));
        assert_eq!(measures_between(&score, 2, 2, at(0)), (2, 2));
    }

    /// The middle of the measure at `index` in the window.
    fn spot(score: &Score, index: usize, cx: &mut VisualTestContext) -> Point<Pixels> {
        let measure = &score.measures()[index];
        let page = cx.update(|window, _| window.find(("score-page", measure.page)).bounds());
        let k = f32::from(page.size.width) / score.page_size(measure.page).0;
        let a = measure.area;
        let (x, y) = ((a.left + a.right) / 2. * k, (a.top + a.bottom) / 2. * k);
        page.origin + point(px(x), px(y))
    }

    /// What the view says is chosen from now on.
    fn heard(view: &Entity<ScoreView>, cx: &mut VisualTestContext) -> Rc<RefCell<Vec<Bars>>> {
        let heard = Rc::new(RefCell::new(Vec::new()));
        let said = heard.clone();
        cx.update(|_, cx| {
            cx.subscribe(view, move |_, bars: &Bars, _| said.borrow_mut().push(*bars))
                .detach();
        });
        heard
    }

    #[gpui_kit::test]
    fn measures_are_chosen_by_a_drag_either_way_or_a_click(cx: &mut TestAppContext) {
        let (score, _) = exercise();
        let next = next_system(&score);
        let (view, _, cx) = shown(score.clone(), &Sent::default(), cx);
        let heard = heard(&view, cx);
        view.update(cx, |view, cx| view.set_choosing(true, cx));
        settle(cx);
        let none = Modifiers::default();
        for (from, to) in [(1, 2), (2, 1), (1, next), (next, 1)] {
            let (start, end) = (spot(&score, from, cx), spot(&score, to, cx));
            let chosen = measures_between(&score, from, to, 0.);
            assert!(chosen.0 < chosen.1);
            cx.simulate_mouse_down(start, MouseButton::Left, none);
            cx.simulate_mouse_move(end, MouseButton::Left, none);
            settle(cx);
            assert_eq!(framed(cx), frames(&score, chosen).len(), "framed meanwhile");
            assert!(heard.borrow().is_empty(), "not let go yet");
            cx.simulate_mouse_up(end, MouseButton::Left, none);
            assert_eq!(heard.take(), [Bars(chosen.0, chosen.1)]);
        }
        let place = spot(&score, 2, cx);
        cx.simulate_click(place, none);
        assert_eq!(heard.take(), [Bars(2, 2)]);
        settle(cx);
        assert_eq!(framed(cx), 0, "it is the listener's to frame");
    }

    #[gpui_kit::test]
    fn nothing_is_chosen_while_choosing_is_off(cx: &mut TestAppContext) {
        let (score, _) = exercise();
        let (view, _, cx) = shown(score.clone(), &Sent::default(), cx);
        let heard = heard(&view, cx);
        let (start, end) = (spot(&score, 1, cx), spot(&score, 2, cx));
        let none = Modifiers::default();
        // Off from the start, then put off midway.
        for on in [false, true] {
            view.update(cx, |view, cx| view.set_choosing(on, cx));
            settle(cx);
            cx.simulate_mouse_down(start, MouseButton::Left, none);
            cx.simulate_mouse_move(end, MouseButton::Left, none);
            view.update(cx, |view, cx| view.set_choosing(false, cx));
            settle(cx);
            cx.simulate_mouse_up(end, MouseButton::Left, none);
            settle(cx);
            assert_eq!(framed(cx), 0);
            assert!(heard.borrow().is_empty());
        }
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
