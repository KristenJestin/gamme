//! A few bars of a score, for a page that is not the play screen: engraved apart, evenly wide on one
//! line ([`Excerpt::apart`]), or cut out of the pages of the play screen, after what their line starts
//! with, its clefs and its key ([`Excerpt::of`]). They are drawn as large as the room given lets them
//! be.

use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use gpui_design_system::color::{TEXT_CONTRAST, readable};
use gpui_design_system::motion::PANEL;
use gpui_design_system::{fade, palette};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::surface;
use crate::engraver::{Engraved, Layout, Source};
use crate::meter;
use crate::raster;
use crate::score::{Area, Measure, Page, Placed, Score};
use crate::score_process::Left;

/// How long a room keeps its size before the bars are engraved again for it.
pub const SETTLE: Duration = Duration::from_millis(250);

/// How much longer than its room a line is engraved: a hair less high than it, it goes from one side to
/// the other whatever is around its bars.
const SPARE: f32 = 1.05;

/// How far before its first bar a line starts, in the page's units: the brace of its staves.
const BRACE: f32 = 14.;

/// What is left around the bars, in the same units, for no ink to be cut.
const MARGIN: f32 = 3.;

/// How far past the end of a bar its line is drawn, in the same units.
const BAR_LINE: f32 = 0.5;

/// The window's engraver.
#[cfg(not(test))]
fn engraver() -> &'static crate::engraver::Engraver {
    crate::engraver::shared()
}

/// The tests' own, whose resources are in a temporary folder.
#[cfg(test)]
fn engraver() -> &'static crate::engraver::Engraver {
    use std::sync::OnceLock;

    use crate::engraver::Engraver;

    static APART: OnceLock<(tempfile::TempDir, Engraver)> = OnceLock::new();
    let (_, engraver) = APART.get_or_init(|| {
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        (cache, engraver)
    });
    engraver
}

/// A few bars, and the page they are on.
pub struct Excerpt {
    /// The piece they are of.
    piece: String,
    /// The bars drawn, in the order of play: those asked, or the first ones of them.
    pub measures: Range<usize>,
    page: Page,
    /// Which page of the score it is.
    at: usize,
    /// The heads of the notes marked, on that page.
    pub marks: Vec<Area>,
    /// Left, top, width and height of each strip, side by side, all as high.
    strips: Vec<[f32; 4]>,
    /// Where the bars marked are across the strips put side by side: their left and their width.
    marked: Vec<[f32; 2]>,
    /// Those bars, in the order of play.
    hard: Vec<usize>,
    /// The score they are engraved again from ([`Excerpt::fitted`]).
    source: Option<Source>,
}

/// What the music of the bars the player chooses is called.
const CHOSEN: &str = "The music of the bars you choose";

/// The bars drawn around one that is marked.
const AROUND: usize = 4;

/// Bars side by side on a line, by their places in the order of play.
struct Cut {
    measures: Range<usize>,
    /// The page they are on, and the strips of it that show them.
    page: usize,
    strips: Vec<[f32; 4]>,
}

impl Cut {
    /// Whether `head` is on what it shows.
    fn holds(&self, head: &Placed) -> bool {
        let area = head.area;
        let (x, y) = ((area.left + area.right) / 2., (area.top + area.bottom) / 2.);
        head.page == self.page
            && self.strips.iter().any(|&[left, top, wide, high]| {
                (left..=left + wide).contains(&x) && (top..=top + high).contains(&y)
            })
    }
}

/// Whether two measures are on one line of the score.
fn together(one: &Measure, other: &Measure) -> bool {
    one.page == other.page && one.area.top == other.area.top && one.area.bottom == other.area.bottom
}

impl Excerpt {
    /// The bars `measures` of `score`, that of `piece`, in the order of play: from the first of them, as
    /// many as follow it on its line. What is said of them names those ([`Excerpt::measures`]). None
    /// when there is none.
    pub fn of(piece: &str, score: &Score, measures: Range<usize>) -> Option<Self> {
        let cut = Self::cut(score, measures)?;
        Some(Self::drawn(piece, score, cut, &[]))
    }

    /// What `cut` shows, `marks` marked.
    fn drawn(piece: &str, score: &Score, cut: Cut, marks: &[Placed]) -> Self {
        Self {
            piece: piece.to_owned(),
            measures: cut.measures,
            page: score.pages()[cut.page].clone(),
            at: cut.page,
            marks: marks.iter().map(|head| head.area).collect(),
            strips: cut.strips,
            marked: Vec::new(),
            hard: Vec::new(),
            source: score.source().cloned(),
        }
    }

    /// Where the first of the bars `measures` are, with those that follow it on its line.
    fn cut(score: &Score, measures: Range<usize>) -> Option<Cut> {
        let all = score.measures();
        let asked = all.get(measures.clone())?;
        let line = asked.first()?;
        // A repeat goes back on the line, or over a bar of it: what follows is not beside.
        let beside = |pair: &&[Measure]| {
            let (from, to) = (pair[0].area.left, pair[1].area.left);
            let between = |it: &Measure| from < it.area.left && it.area.left < to;
            let mut of_line = all.iter().filter(|it| together(line, it));
            together(line, &pair[1]) && from < to && !of_line.any(between)
        };
        let count = 1 + asked.windows(2).take_while(beside).count();
        let on_line = |it: &&Measure| together(line, it);
        let edge = |left: f32, it: &Measure| left.min(it.area.left);
        let start = all.iter().filter(on_line).fold(f32::INFINITY, edge);
        let (left, right) = (line.area.left, asked[count - 1].area.right);
        // The staff goes on past them into the next bar: they end on their own bar line.
        let goes_on = all
            .iter()
            .filter(on_line)
            .any(|it| it.area.right > right + MARGIN);
        let right = right + if goes_on { BAR_LINE } else { MARGIN };
        let (top, high) = (line.area.top - MARGIN, line.area.height() + 2. * MARGIN);
        let strip = |from: f32, to: f32| [from, top, to - from, high];
        let start_of_line = (start - BRACE).max(0.);
        let strips = match score.start_of_system(line) {
            // What the line starts with, then its bars.
            Some(head) if left > start => vec![
                strip(start_of_line, head.area.right.min(left)),
                strip(left, right),
            ],
            None if left > start => vec![strip(left, right)],
            _ => vec![strip(start_of_line, right)],
        };
        Some(Cut {
            measures: measures.start..measures.start + count,
            page: line.page,
            strips,
        })
    }

    /// The bars `marked` of `score`, that of `piece`, in the order of play, each marked and each drawn:
    /// those that follow one another on a line together, the others apart. One excerpt alone has the
    /// bars around them too. A bar a repeat plays again is drawn once.
    pub fn around(piece: &str, score: &Score, marked: &[usize]) -> Vec<Self> {
        let all = score.measures();
        let same = |one: usize, other: usize| {
            (all[one].page, all[one].area) == (all[other].page, all[other].area)
        };
        let mut printed: Vec<usize> = Vec::new();
        for &bar in marked.iter().filter(|&&bar| bar < all.len()) {
            if !printed.iter().any(|&known| same(known, bar)) {
                printed.push(bar);
            }
        }
        let mut groups: Vec<Range<usize>> = Vec::new();
        for &bar in &printed {
            match groups.last_mut() {
                Some(group) if group.end == bar => group.end += 1,
                _ => groups.push(bar..bar + 1),
            }
        }
        let mut drawn = Vec::new();
        for group in groups {
            let mut from = group.start;
            // A line holds only the first ones of them: the others are on the next.
            while from < group.end {
                let Some(part) = Self::of(piece, score, from..group.end) else {
                    break;
                };
                from = part.measures.end;
                drawn.push(part);
            }
        }
        if let [one] = &mut drawn[..] {
            let asked = one.measures.clone();
            let to = |from: usize| from..(from + AROUND).max(asked.end).min(all.len());
            let wider = [asked.start.saturating_sub(1), asked.start]
                .into_iter()
                .filter_map(|from| Self::of(piece, score, to(from)))
                .find(|it| it.measures.start <= asked.start && it.measures.end >= asked.end);
            if let Some(wider) = wider {
                *one = wider;
            }
        }
        for part in &mut drawn {
            let bars = part.measures.clone();
            let hard = printed.iter().copied().filter(|bar| bars.contains(bar));
            part.hard = hard.collect();
            part.marked = part.hard.iter().map(|&bar| part.place(&all[bar])).collect();
        }
        drawn
    }

    /// Where `bar`, one of those drawn, is across the strips put side by side.
    fn place(&self, bar: &Measure) -> [f32; 2] {
        // The bars are in the last strip, what their line starts with before them.
        let (last, before) = self.strips.split_last().expect("bars are drawn");
        let before: f32 = before.iter().map(|[_, _, wide, _]| wide).sum();
        [before + bar.area.left - last[0], bar.area.width()]
    }

    /// The lines of the bars `measures` of `score` that have one of `heads`, each once, with those
    /// marked; when there is none, every line, each of its bars once.
    pub fn lines(
        piece: &str,
        score: &Score,
        measures: Range<usize>,
        heads: &[Placed],
    ) -> Vec<Self> {
        // What each line is there for: what is marked on it, or its bars.
        let mut lines: Vec<(Cut, Vec<Placed>)> = Vec::new();
        let printed = |bar: &Measure| Placed {
            page: bar.page,
            area: bar.area,
        };
        let mut from = measures.start;
        while let Some(line) = Self::cut(score, from..measures.end) {
            from = line.measures.end;
            let has: Vec<Placed> = if heads.is_empty() {
                let bars = &score.measures()[line.measures.clone()];
                bars.iter().map(printed).collect()
            } else {
                let marks = heads.iter().filter(|head| line.holds(head));
                marks.copied().collect()
            };
            // A repeat plays bars again: what another line has is shown there.
            let within = |some: &[Placed], all: &[Placed]| some.iter().all(|it| all.contains(it));
            if lines.iter().any(|(_, others)| within(&has, others)) {
                continue;
            }
            lines.retain(|(_, others)| !within(others, &has));
            lines.push((line, has));
        }
        lines
            .into_iter()
            .map(|(line, has)| {
                let marks: &[Placed] = if heads.is_empty() { &[] } else { &has };
                Self::drawn(piece, score, line, marks)
            })
            .collect()
    }

    /// The bars from the one played `from`th on, `engraved` apart
    /// ([`Layout::Bars`](crate::engraver::Layout::Bars)): those its first line holds.
    pub fn apart(piece: &str, engraved: Engraved, from: usize) -> Option<Self> {
        let score = Score::place(engraved).ok()?;
        let drawn = Self::of(piece, &score, 0..score.measures().len())?;
        Some(Self {
            measures: from..from + drawn.measures.len(),
            ..drawn
        })
    }

    /// Its width and its height, in the page's units.
    fn size(&self) -> (f32, f32) {
        let wide = self.strips.iter().map(|[_, _, wide, _]| wide).sum();
        (wide, self.strips[0][3])
    }

    /// How many pixels a unit is, for it to be whole in `room`.
    fn scale(&self, room: (f32, f32)) -> f32 {
        let (wide, high) = self.size();
        (room.0 / wide).min(room.1 / high)
    }

    /// Whether they go from one side of `room` to the other.
    fn fills(&self, room: (f32, f32)) -> bool {
        self.size().0 * self.scale(room) >= 0.98 * room.0
    }

    /// The same bars engraved again, wide enough to fill `room` at its height; none when these do
    /// already, or when they cannot be. Blocking.
    fn fitted(&self, room: (f32, f32), left: &Left) -> Option<Self> {
        let mut made: Option<Self> = None;
        // Alone, they may be higher or lower than on the line they were cut from: the second time, it
        // is known.
        for _ in 0..2 {
            let now = made.as_ref().unwrap_or(self);
            if now.fills(room) {
                break;
            }
            let wide = SPARE * room.0 * now.size().1 / room.1;
            let Some(again) = self.engraved(wide, left).and_then(|it| self.again(it)) else {
                break;
            };
            made = Some(again);
        }
        made
    }

    /// These bars alone, on a line `wide` units long.
    fn engraved(&self, wide: f32, left: &Left) -> Option<Engraved> {
        let (kind, score) = &**self.source.as_ref()?;
        let layout = Layout::Wide {
            bars: self.measures.clone(),
            // The page is drawn at half its size, with a margin at each side.
            width: (2. * wide) as u32 + 100,
        };
        let started = meter::start();
        let engraved = engraver().draw_as(*kind, score, layout, left);
        meter::work(started, "the hardest bars engraved");
        engraved.ok()?.ok()
    }

    /// These bars as they are `engraved` alone, the same ones marked; none when one is left out.
    fn again(&self, engraved: Engraved) -> Option<Self> {
        let score = Score::place(engraved).ok()?;
        let all = score.measures();
        let mut drawn = Self::of(&self.piece, &score, 0..all.len())?;
        if drawn.measures.len() != self.measures.len() {
            return None;
        }
        let start = self.measures.start;
        let hard = self.hard.iter().map(|&bar| &all[bar - start]);
        drawn.marked = hard.map(|bar| drawn.place(bar)).collect();
        drawn.hard = self.hard.clone();
        drawn.measures = self.measures.clone();
        Some(drawn)
    }
}

/// What an image was drawn for.
#[derive(Clone, PartialEq)]
struct Drawn {
    of: Arc<Excerpt>,
    /// Device pixels for a unit.
    scale: f32,
    ink: Rgba,
    /// The ink of the notes marked.
    mark: Rgba,
}

/// The same bars are cut again each time the progress of their piece is read.
impl PartialEq for Excerpt {
    fn eq(&self, other: &Self) -> bool {
        // Bars engraved apart are all as wide: which ones they are tells them from each other.
        self.piece == other.piece
            && self.measures == other.measures
            && self.strips == other.strips
            && (self.at, &self.marks) == (other.at, &other.marks)
            && self.page.size() == other.page.size()
    }
}

/// Bars engraved again for a room.
struct Fitting {
    of: Arc<Excerpt>,
    room: (f32, f32),
    /// Those shown: made for this room, or for the one before until then.
    made: Option<Arc<Excerpt>>,
    left: Left,
}

impl Drop for Fitting {
    fn drop(&mut self) {
        self.left.leave();
    }
}

/// The bars shown, drawn off the main thread: those before stay until the next ones are there.
#[derive(Default)]
pub struct ExcerptView {
    /// What it is called, when it is not what comes next.
    name: Option<&'static str>,
    /// Whether the bars marked are those he chose, framed in the accent, and not the hardest ones.
    chosen: bool,
    of: Option<Arc<Excerpt>>,
    room: (f32, f32),
    /// What is engraved again to fill the room ([`ExcerptView::fill`]).
    fitting: Option<Fitting>,
    asked: Option<Drawn>,
    image: Option<(Drawn, Arc<RenderImage>)>,
}

impl ExcerptView {
    pub fn named(name: &'static str) -> Self {
        Self {
            name: Some(name),
            ..Self::default()
        }
    }

    /// For bars the player chooses: those marked are framed in the accent.
    pub fn chosen() -> Self {
        Self {
            chosen: true,
            ..Self::named(CHOSEN)
        }
    }

    /// The image shown.
    #[cfg(test)]
    pub fn image(&self) -> Option<Arc<RenderImage>> {
        self.image.as_ref().map(|(_, image)| image.clone())
    }

    /// The bars to show, whole in `room` (its width and height, in pixels); none leaves the room
    /// empty.
    pub fn show(&mut self, of: Option<Arc<Excerpt>>, room: (f32, f32)) {
        self.of = of;
        self.room = room;
    }

    /// The bars `of`, then the same engraved again to fill `room`, off the main thread: at once the
    /// first time, then each time the room has kept another size for [`SETTLE`]. Meanwhile, and when
    /// they cannot be, those before stay, whole in the room.
    pub fn fill(&mut self, of: Arc<Excerpt>, room: (f32, f32), cx: &mut Context<Self>) {
        if self.wants(&of, room) {
            return;
        }
        let before = self.fitting.take();
        let before = before.filter(|before| Arc::ptr_eq(&before.of, &of));
        let (known, made) = (before.is_some(), before.and_then(|it| it.made.clone()));
        self.show(Some(made.clone().unwrap_or_else(|| of.clone())), room);
        let left = Left::default();
        self.fitting = Some(Fitting {
            of: of.clone(),
            room,
            made,
            left: left.clone(),
        });
        cx.spawn(async move |this, cx| {
            if known {
                cx.background_executor().timer(SETTLE).await;
            }
            // Another size since: nothing is engraved for this one.
            if !this
                .read_with(cx, |this, _| this.wants(&of, room))
                .unwrap_or(false)
            {
                return;
            }
            let bars = of.clone();
            let made = cx
                .background_executor()
                .spawn(async move { bars.fitted(room, &left) })
                .await;
            this.update(cx, |this, cx| this.put(&of, room, made, cx))
                .ok();
        })
        .detach();
    }

    /// What was `made` of the bars `of` for `room`: dropped when others are wanted since.
    fn put(
        &mut self,
        of: &Arc<Excerpt>,
        room: (f32, f32),
        made: Option<Excerpt>,
        cx: &mut Context<Self>,
    ) {
        if !self.wants(of, room) {
            return;
        }
        if let Some(fitting) = &mut self.fitting {
            fitting.made = made.map(Arc::new);
            self.of = Some(fitting.made.clone().unwrap_or_else(|| of.clone()));
            cx.notify();
        }
    }

    /// Whether the bars `of` are still to fill `room`.
    fn wants(&self, of: &Arc<Excerpt>, room: (f32, f32)) -> bool {
        let wanted = self.fitting.as_ref();
        wanted.is_some_and(|it| Arc::ptr_eq(&it.of, of) && it.room == room)
    }

    fn draw(&mut self, wanted: Drawn, cx: &mut Context<Self>) {
        if self.asked.as_ref() == Some(&wanted) {
            return;
        }
        self.asked = Some(wanted.clone());
        cx.spawn(async move |this, cx| {
            let (drawn, image) = cx
                .background_executor()
                .spawn(async move {
                    let Drawn {
                        of,
                        scale,
                        ink,
                        mark,
                    } = &wanted;
                    let area = |a: &Area| [a.left, a.top, a.width(), a.height()];
                    let marks: Vec<_> = of.marks.iter().map(area).collect();
                    let marks = (&marks[..], *mark);
                    let page = of.page.tree();
                    let image = raster::strips(&page, &of.strips, *scale, *ink, marks);
                    (wanted, image)
                })
                .await;
            this.update(cx, |this, cx| {
                if this.asked.as_ref() != Some(&drawn) {
                    return;
                }
                if this.image.is_none() {
                    // The window keeps the image after this view, unless told.
                    cx.on_release(|this, cx| {
                        if let Some((_, image)) = this.image.take() {
                            cx.defer(move |cx| cx.drop_image(image, None));
                        }
                    })
                    .detach();
                }
                let image = image.map(|image| (drawn, Arc::new(image)));
                if let Some((_, old)) = std::mem::replace(&mut this.image, image) {
                    // Once this view is given back: the window forgets it too.
                    cx.defer(move |cx| cx.drop_image(old, None));
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

impl Render for ExcerptView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let device = window.scale_factor();
        if let Some(of) = self.of.clone() {
            let scale = of.scale(self.room) * device;
            let p = palette(cx);
            let ink = p.text.to_rgb();
            let mark = readable(p.wait, surface(&p), TEXT_CONTRAST).to_rgb();
            let wanted = Drawn {
                of,
                scale,
                ink,
                mark,
            };
            self.draw(wanted, cx);
        }
        let image = self.image.as_ref().filter(|_| self.of.is_some());
        let shown = fade("excerpt", image.is_some(), PANEL, window, cx);
        let p = palette(cx);
        let marks = image.map(|(drawn, _)| {
            let (of, k) = (&drawn.of, drawn.scale / device);
            let high = of.size().1 * k;
            let chosen = self.chosen;
            let ground = match chosen {
                true => p.acc.opacity(0.12),
                false => p.fail.opacity(0.2),
            };
            of.marked.iter().map(move |&[left, wide]| {
                div()
                    .absolute()
                    .top_0()
                    .left(px(left * k + 1.))
                    .w(px((wide * k - 2.).max(1.)))
                    .h(px(high))
                    .rounded(px(9.))
                    .bg(ground)
                    .when(chosen, |mark| mark.border_2().border_color(p.acc))
            })
        });
        let marks: Vec<Div> = marks.into_iter().flatten().collect();
        let marked = self.of.as_ref().is_some_and(|of| !of.marked.is_empty());
        div()
            .id("excerpt")
            .aria_label(self.name.unwrap_or(match marked {
                true => "The music of the hardest bars",
                false => "The music of what comes next",
            }))
            .w_full()
            .h(px(self.room.1))
            .flex()
            .items_center()
            .justify_center()
            .children(image.map(|(_, image)| {
                let size = image.size(0);
                // Drawn for the pixels of the screen: any other size would blur it.
                div()
                    .id("excerpt-bars")
                    .relative()
                    .flex_none()
                    .w(px(size.width.0 as f32 / device))
                    .h(px(size.height.0 as f32 / device))
                    .opacity(shown)
                    .children(marks)
                    .child(img(image.clone()).size_full())
                    .test_support()
            }))
            .test_support()
    }
}

/// A score for the tests of this module and of the page of the end.
#[cfg(test)]
pub mod testing {
    use crate::piece_file::Kind;
    use crate::score::Score;

    /// Twenty-four bars on two staves, a rest in each but the `full` ones, of four chords.
    pub fn bars(full: &[usize]) -> String {
        let chord = |octave: usize, staff: usize| -> String {
            ["C", "E", "G"]
                .iter()
                .enumerate()
                .map(|(at, step)| {
                    let with = if at > 0 { "<chord/>" } else { "" };
                    format!(
                        "<note>{with}<pitch><step>{step}</step><octave>{octave}</octave></pitch>\
                         <duration>1</duration><voice>{staff}</voice><type>quarter</type>\
                         <staff>{staff}</staff></note>"
                    )
                })
                .collect()
        };
        let hand = |bar: usize, octave: usize, staff: usize| match full.contains(&bar) {
            true => chord(octave, staff).repeat(4),
            false => format!(
                "<note><rest measure=\"yes\"/><duration>4</duration><voice>{staff}</voice>\
                 <staff>{staff}</staff></note>"
            ),
        };
        let bar = |bar: usize| {
            let start = match bar {
                0 => {
                    "<attributes><divisions>1</divisions><time><beats>4</beats>\
                     <beat-type>4</beat-type></time><staves>2</staves><clef number=\"1\">\
                     <sign>G</sign><line>2</line></clef><clef number=\"2\"><sign>F</sign>\
                     <line>4</line></clef></attributes>"
                }
                _ => "",
            };
            format!(
                "<measure number=\"{}\">{start}{}<backup><duration>4</duration></backup>{}</measure>",
                bar + 1,
                hand(bar, 5, 1),
                hand(bar, 3, 2),
            )
        };
        let bars: String = (0..24).map(bar).collect();
        format!(
            "<score-partwise version=\"4.0\"><part-list><score-part id=\"P1\"><part-name/>\
             </score-part></part-list><part id=\"P1\">{bars}</part></score-partwise>"
        )
    }

    /// [`bars`], engraved as a piece is.
    pub fn score(full: &[usize]) -> Score {
        let engraved = super::engraver().engrave_score(Kind::MusicXml, bars(full));
        Score::place(engraved.unwrap()).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::sync::Arc;

    use gpui_kit::{AppContext as _, Rgba, TestAppContext};

    use super::{Excerpt, ExcerptView, SETTLE, engraver, testing};
    use crate::engraver::{Engraver, Layout};
    use crate::piece_file::Kind;
    use crate::raster;
    use crate::score::{Placed, Score};
    use crate::score_process::Left;

    /// How much ink there is in a pixel's width of `of`, from one place across it to another.
    fn ink(of: &Excerpt, from: f32, to: f32) -> f32 {
        let black = Rgba {
            a: 1.,
            ..Rgba::default()
        };
        let page = of.page.tree();
        let image = raster::strips(&page, &of.strips, 1., black, (&[], black)).unwrap();
        let wide = image.size(0).width.0 as usize;
        let (from, to) = (from as usize, (to as usize).min(wide));
        let pixels = image.as_bytes(0).unwrap().chunks_exact(4).enumerate();
        let there = pixels.filter(|(at, _)| (from..to).contains(&(at % wide)));
        let ink: f32 = there.map(|(_, pixel)| f32::from(pixel[3]) / 255.).sum();
        ink / (to - from) as f32
    }

    /// The bars `hard`, the only ones with notes, as they are in the pages of their piece.
    fn cut(hard: &[usize]) -> Vec<Excerpt> {
        Excerpt::around("a", &testing::score(hard), hard)
    }

    #[test]
    fn bars_engraved_for_their_room_fill_it_with_the_same_ones_marked() {
        // The rooms of the end of a piece: a group alone, in each window, and one of two.
        for (hard, room) in [
            (&[5, 6][..], (620., 104.)),
            (&[5, 6][..], (966., 168.)),
            (&[5, 9][..], (302., 104.)),
        ] {
            for of in cut(hard) {
                assert!(
                    !of.fills(room),
                    "{hard:?} in {room:?}: there is nothing to do"
                );
                let made = of.fitted(room, &Left::default());
                let made = made.unwrap_or_else(|| panic!("{hard:?} are not made for {room:?}"));
                assert!(made.fills(room), "{hard:?} in {room:?}: {:?}", made.size());
                // Wider, not smaller.
                assert!(
                    made.scale(room) > 0.8 * of.scale(room),
                    "{hard:?} in {room:?}"
                );
                assert_eq!(made.measures, of.measures);
                assert_eq!(made.marked.len(), of.marked.len());
                for &[left, wide] in &made.marked {
                    let there = ink(&made, left + 2., left + wide - 2.);
                    if made.measures.len() > made.marked.len() {
                        let [last, its] = *made.marked.last().unwrap();
                        let after = ink(&made, last + its + 4., made.size().0 - 6.);
                        assert!(there > 1.2 * after, "{there} in the mark, {after} after");
                    }
                    assert!(left > 0. && left + wide <= made.size().0 + 1.);
                }
            }
        }
    }

    #[test]
    fn an_engraving_that_leaves_a_bar_out_is_not_shown() {
        let of = cut(&[5, 6]).remove(0);
        let source = testing::bars(&[5, 6]);
        let engraved = |bars| {
            let layout = Layout::Bars(bars);
            let left = Left::default();
            let engraved = engraver().draw_as(Kind::MusicXml, &source, layout, &left);
            engraved.unwrap().unwrap()
        };
        let bars = of.measures.clone();
        let whole = of.again(engraved(bars.clone()));
        assert!(whole.is_some_and(|it| it.measures == bars), "all are there");
        let some = |end| of.again(engraved(bars.start..end)).is_some();
        assert!(!some(6), "shown without a bar that is marked");
        assert!(!some(bars.end - 1), "shown without one around them");
    }

    /// What the view shows.
    fn shown(view: &gpui_kit::Entity<ExcerptView>, cx: &TestAppContext) -> Arc<Excerpt> {
        view.read_with(cx, |view, _| view.of.clone().unwrap())
    }

    #[gpui_kit::test]
    fn the_bars_are_engraved_again_once_the_room_keeps_its_size(cx: &mut TestAppContext) {
        let of = Arc::new(cut(&[5, 6]).remove(0));
        let view = cx.new(|_| ExcerptView::default());
        let fill = |room, cx: &mut TestAppContext| {
            view.update(cx, |view, cx| view.fill(of.clone(), room, cx));
        };
        let (first, between, last) = ((620., 104.), (700., 104.), (966., 168.));
        fill(first, cx);
        assert!(
            Arc::ptr_eq(&shown(&view, cx), &of),
            "those there are at once"
        );
        cx.run_until_parked();
        let made = shown(&view, cx);
        assert!(made.fills(first), "nothing is waited for at first");

        fill(between, cx);
        cx.executor().advance_clock(SETTLE / 2);
        fill(last, cx);
        cx.executor().advance_clock(SETTLE * 3 / 4);
        cx.run_until_parked();
        assert!(Arc::ptr_eq(&shown(&view, cx), &made), "it still changes");
        cx.executor().advance_clock(SETTLE);
        cx.run_until_parked();
        let settled = shown(&view, cx);
        assert!(!Arc::ptr_eq(&settled, &made) && settled.fills(last));
    }

    #[gpui_kit::test]
    fn bars_made_for_a_room_that_changed_since_are_dropped(cx: &mut TestAppContext) {
        let of = Arc::new(cut(&[5, 6]).remove(0));
        let view = cx.new(|_| ExcerptView::default());
        let (before, now) = ((620., 104.), (966., 168.));
        view.update(cx, |view, cx| {
            view.fill(of.clone(), before, cx);
            view.fill(of.clone(), now, cx);
            view.put(&of, before, Some(cut(&[5, 6]).remove(0)), cx);
        });
        assert!(Arc::ptr_eq(&shown(&view, cx), &of), "made for another size");
        let late = cut(&[5, 6]).remove(0);
        view.update(cx, |view, cx| view.put(&of, now, Some(late), cx));
        assert!(!Arc::ptr_eq(&shown(&view, cx), &of));
    }

    #[gpui_kit::test]
    fn bars_that_cannot_be_engraved_again_stay_as_they_are(cx: &mut TestAppContext) {
        let room = (620., 104.);
        let filled = |of: Excerpt, cx: &mut TestAppContext| {
            let of = Arc::new(of);
            let view = cx.new(|_| ExcerptView::default());
            view.update(cx, |view, cx| view.fill(of.clone(), room, cx));
            cx.run_until_parked();
            let shown = view.read_with(cx, |view, _| view.of.clone());
            shown.is_some_and(|shown| Arc::ptr_eq(&shown, &of))
        };
        let same = filled(cut(&[5, 6]).remove(0), cx);
        assert!(!same, "a good score is engraved again");
        for broken in ["<score-partwise/>", ""] {
            let mut of = cut(&[5, 6]).remove(0);
            of.source = Some(Arc::new((Kind::MusicXml, broken.to_owned())));
            assert!(filled(of, cx), "{broken:?}: those of today went");
        }
    }

    #[test]
    fn a_few_bars_are_cut_after_the_clefs_of_their_line() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let file =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/exercise-in-c.musicxml");
        let score = Score::place(engraver.engrave(&file).unwrap()).unwrap();
        let first = Excerpt::of("a", &score, 0..1).unwrap();
        assert_eq!(first.strips.len(), 1, "the line starts with it");
        assert!(
            first.strips[0][0] < score.measures()[0].area.left,
            "its brace"
        );

        // The last bar of the first line: what the line starts with comes before it.
        let line = score.measures()[0].area.top;
        let on_line = score.measures().iter();
        let last = on_line.take_while(|it| it.area.top == line).count() - 1;
        assert!(last > 0);
        let cut = Excerpt::of("a", &score, last..last + 1).unwrap();
        let [head, bar] = cut.strips[..] else {
            panic!("the start of the line, and the bar");
        };
        assert_eq!(bar[0], score.measures()[last].area.left);
        assert!(head[0] + head[2] <= bar[0]);
        assert_eq!((head[1], head[3]), (bar[1], bar[3]));

        // Asked for more than its line has: the bars drawn are said, and no other.
        let more = Excerpt::of("a", &score, last - 1..score.measures().len()).unwrap();
        assert_eq!(more.measures, last - 1..last + 1);
        assert_eq!(cut.measures, last..last + 1);

        // As large as the room lets it be.
        let (wide, high) = cut.size();
        assert_eq!(cut.scale((wide * 2., high * 3.)), 2.);
        assert_eq!(cut.scale((wide * 3., high * 2.)), 2.);
        let past = score.measures().len();
        assert!(Excerpt::of("a", &score, past..past + 1).is_none());
    }

    #[test]
    fn every_bar_marked_is_drawn_once_and_where_it_is() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let file =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/exercise-in-c.musicxml");
        let score = Score::place(engraver.engrave(&file).unwrap()).unwrap();
        let all = score.measures();
        let line = all.iter().take_while(|it| it.area.top == all[0].area.top);
        let on_line = line.count();
        assert!(on_line >= 2 && all.len() > on_line, "two lines");

        // Alone, it has bars around it.
        let one = Excerpt::around("a", &score, &[1]);
        assert_eq!(one.len(), 1);
        assert!(one[0].measures.start == 0 && one[0].measures.len() > 1);
        assert_eq!(one[0].marked.len(), 1);
        let [left, wide] = one[0].marked[0];
        assert_eq!(wide, all[1].area.width());
        assert_eq!(left, all[1].area.left - one[0].strips[0][0]);

        // Two that follow each other over the end of a line: each on its own.
        let two = Excerpt::around("a", &score, &[on_line - 1, on_line]);
        let drawn: Vec<_> = two.iter().map(|it| it.measures.clone()).collect();
        assert_eq!(drawn, [on_line - 1..on_line, on_line..on_line + 1]);
        assert!(two.iter().all(|it| it.marked.len() == 1));

        // The same again, and one the piece has not.
        assert_eq!(Excerpt::around("a", &score, &[1, 1, all.len()]).len(), 1);
        assert!(Excerpt::around("a", &score, &[]).is_empty());
    }

    #[test]
    fn the_lines_with_a_note_marked_are_shown_each_once() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let file =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/exercise-in-c.musicxml");
        let score = Score::place(engraver.engrave(&file).unwrap()).unwrap();
        let first = &score.measures()[0];
        let on_line =
            |it: &&crate::score::Measure| it.page == first.page && it.area.top == first.area.top;
        let second = score.measures().iter().take_while(on_line).count();
        let head = |measure: usize| score.at(score.measures()[measure].at).sounding[0];
        let shown = |heads: &[Placed]| -> Vec<(usize, usize)> {
            // From its first bar, and again as a repeat would have it.
            let lines = Excerpt::lines("a", &score, 0..second + 1, heads);
            let lines = lines.iter();
            lines
                .map(|line| (line.measures.start, line.marks.len()))
                .collect()
        };
        assert_eq!(shown(&[]), [(0, 0), (second, 0)], "every bar");
        assert_eq!(shown(&[head(0), head(1)]), [(0, 2)]);
        assert_eq!(shown(&[head(second)]), [(second, 1)]);
        assert_eq!(shown(&[head(second), head(0)]), [(0, 1), (second, 1)]);
    }

    /// Three bars, the first two played twice: the second time, the third follows them on the line.
    #[test]
    fn bars_played_again_are_shown_once_with_all_their_marks() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let file =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/five-fingers.musicxml");
        let score = Score::place(engraver.engrave(&file).unwrap()).unwrap();
        assert_eq!(score.measures().len(), 5);
        let head = |measure: usize| score.at(score.measures()[measure].at).sounding[0];
        let shown = |heads: &[Placed]| -> Vec<_> {
            let lines = Excerpt::lines("a", &score, 0..5, heads);
            let lines = lines.iter();
            lines
                .map(|line| (line.measures.clone(), line.marks.len()))
                .collect()
        };
        assert_eq!(shown(&[head(0), head(4)]), [(2..5, 2)]);
        assert_eq!(shown(&[head(0)]), [(0..2, 1)]);
        assert_eq!(shown(&[]), [(2..5, 0)], "every bar, once");
    }
}
