//! A few bars of a score, for a page that is not the play screen: engraved apart, evenly wide on one
//! line ([`Excerpt::apart`]), or cut out of the pages of the play screen, after what their line starts
//! with, its clefs and its key ([`Excerpt::of`]). They are drawn as large as the room given lets them
//! be.

use std::ops::Range;
use std::sync::Arc;

use gpui_design_system::motion::PANEL;
use gpui_design_system::{fade, palette};
use gpui_kit::*;
use resvg::usvg;

use crate::engraver::Engraved;
use crate::raster;
use crate::score::{Measure, Score};

/// How far before its first bar a line starts, in the page's units: the brace of its staves.
const BRACE: f32 = 14.;

/// What is left around the bars, in the same units, for no ink to be cut.
const MARGIN: f32 = 3.;

/// How far past the end of a bar its line is drawn, in the same units.
const BAR_LINE: f32 = 0.5;

/// A few bars, and the page they are on.
pub struct Excerpt {
    /// The piece they are of.
    piece: String,
    /// The bars drawn, in the order of play: those asked, or the first ones of them.
    pub measures: Range<usize>,
    page: usvg::Tree,
    /// Left, top, width and height of each strip, side by side, all as high.
    strips: Vec<[f32; 4]>,
    /// Where the bars marked are across the strips put side by side: their left and their width.
    marked: Vec<[f32; 2]>,
}

/// The bars drawn around one that is marked.
const AROUND: usize = 4;

/// Whether two measures are on one line of the score.
fn together(one: &Measure, other: &Measure) -> bool {
    one.page == other.page && one.area.top == other.area.top && one.area.bottom == other.area.bottom
}

impl Excerpt {
    /// The bars `measures` of `score`, that of `piece`, in the order of play: from the first of them, as
    /// many as follow it on its line. What is said of them names those ([`Excerpt::measures`]). None
    /// when there is none.
    pub fn of(piece: &str, score: &Score, measures: Range<usize>) -> Option<Self> {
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
        Some(Self {
            piece: piece.to_owned(),
            measures: measures.start..measures.start + count,
            page: score.pages()[line.page].clone(),
            strips,
            marked: Vec::new(),
        })
    }

    /// The bars `marked` of `score`, that of `piece`, in the order of play, each marked and each drawn:
    /// those that follow one another on a line together, the others apart. One excerpt alone has the
    /// bars around them too. A bar a repeat plays again is drawn once.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn around(piece: &str, score: &Score, marked: &[usize]) -> Vec<Self> {
        let all = score.measures();
        let same = |one: usize, other: usize| {
            (all[one].page, all[one].area) == (all[other].page, all[other].area)
        };
        let mut printed: Vec<usize> = Vec::new();
        for &bar in marked.iter().filter(|&&bar| bar < all.len()) {
            if !printed
                .iter()
                .any(|&known| known != bar && same(known, bar))
            {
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
            part.marked = printed
                .iter()
                .filter(|bar| bars.contains(bar))
                .map(|&bar| part.place(&all[bar]))
                .collect();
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
}

/// What an image was drawn for.
#[derive(Clone, PartialEq)]
struct Drawn {
    of: Arc<Excerpt>,
    /// Device pixels for a unit.
    scale: f32,
    ink: Rgba,
}

/// The same bars are cut again each time the progress of their piece is read.
impl PartialEq for Excerpt {
    fn eq(&self, other: &Self) -> bool {
        // Bars engraved apart are all as wide: which ones they are tells them from each other.
        self.piece == other.piece
            && self.measures == other.measures
            && self.strips == other.strips
            && self.page.size() == other.page.size()
    }
}

/// The bars shown, drawn off the main thread: those before stay until the next ones are there.
#[derive(Default)]
pub struct ExcerptView {
    of: Option<Arc<Excerpt>>,
    room: (f32, f32),
    asked: Option<Drawn>,
    image: Option<(Drawn, Arc<RenderImage>)>,
}

impl ExcerptView {
    /// The bars to show, whole in `room` (its width and height, in pixels); none leaves the room
    /// empty.
    pub fn show(&mut self, of: Option<Arc<Excerpt>>, room: (f32, f32)) {
        self.of = of;
        self.room = room;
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
                    let Drawn { of, scale, ink } = &wanted;
                    let image = raster::strips(&of.page, &of.strips, *scale, *ink);
                    (wanted, image)
                })
                .await;
            this.update(cx, |this, cx| {
                if this.asked.as_ref() != Some(&drawn) {
                    return;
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
            let ink = palette(cx).text.to_rgb();
            self.draw(Drawn { of, scale, ink }, cx);
        }
        let image = self.image.as_ref().filter(|_| self.of.is_some());
        let shown = fade("excerpt", image.is_some(), PANEL, window, cx);
        let p = palette(cx);
        let marks = image.map(|(drawn, _)| {
            let (of, k) = (&drawn.of, drawn.scale / device);
            let high = of.size().1 * k;
            let ground = p.fail.opacity(0.2);
            of.marked.iter().map(move |&[left, wide]| {
                div()
                    .absolute()
                    .top_0()
                    .left(px(left * k + 1.))
                    .w(px((wide * k - 2.).max(1.)))
                    .h(px(high))
                    .rounded(px(9.))
                    .bg(ground)
            })
        });
        let marks: Vec<Div> = marks.into_iter().flatten().collect();
        let marked = self.of.as_ref().is_some_and(|of| !of.marked.is_empty());
        div()
            .id("excerpt")
            .aria_label(match marked {
                true => "The music of the hardest bars",
                false => "The music of what comes next",
            })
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::Excerpt;
    use crate::engraver::Engraver;
    use crate::score::Score;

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
}
