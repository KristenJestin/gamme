//! The choice of the bars to repeat (design §8.1): the whole music, scrolled, in the place of the piece. The
//! player clicks the first bar then the last one, in either order, or drags across them; an end of the frame
//! is pulled to change them; other groups are added. A piece with no score to read has a cell for each bar,
//! and the same gestures.
//!
//! - **What is chosen** is pure ([`Pick`]): the groups, the bar clicked first, what the mouse is choosing.
//!   Nothing of it is played before the main button is clicked: the piece stands as it was, and leaving the
//!   page changes nothing of it.
//! - **Where the bars are** is pure too ([`Sheet::placed`]): the lines of the score one under another, two
//!   side by side where the window is wide, a number over each bar.
//! - **Only the lines in view are drawn**, and those about to be: off the main thread, those of a page of the
//!   score together, and given back once they are far. A long piece costs no more than a short one.
//!
//! A bar a repeat sign has played twice is on the page once: the bars between two clicks are the shortest way
//! from one to the other, the first time through.

use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use gpui_design_system::color::{TEXT_CONTRAST, readable};
use gpui_design_system::{Button, Icon, Palette, Type as _, palette};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::{Air, Display as _, Face};
use crate::ladder::CLEAN_RUNS;
use crate::main_button::MainButton;
use crate::play_parts::{Choices, One, narrow};
use crate::raster;
use crate::repeat::{Goal, Passages, Repeat};
use crate::run_end;
use crate::score::Score;
use crate::score_view::{frames, measures_between};

/// How many rounds "5 times" is.
const TIMES: u32 = 5;

/// From this width on, two lines are side by side.
const TWO: f32 = 1_300.;

/// The widest a line is drawn, alone or beside another.
const WIDEST: [f32; 2] = [860., 900.];

/// Around the music, and between its lines, across then down.
const SIDE: f32 = 32.;
const EDGE: f32 = 14.;
const GAP: (f32, f32) = (36., 14.);

/// The room of the numbers over a line.
const NUMBERS: f32 = 18.;

/// A cell of a piece with no score, its number in it, and what is between two.
const CELL: (f32, f32) = (64., 44.);
const CELL_GAP: f32 = 6.;

/// What is around the ink of a line, in the page's units, for none to be cut, and the brace before it.
const MARGIN: f32 = 3.;
const BRACE: f32 = 14.;

/// How far past its bars a frame goes, up and down.
const OVER: f32 = 4.;

/// How wide the end of a frame is to the mouse.
const GRIP: f32 = 22.;

/// So near the edge of the view, a drag scrolls it, by so much each time the mouse moves.
const NEAR: f32 = 36.;
const STEP: f32 = 18.;

/// Under these widths, what the rounds are about is left out, then their words are short.
const NAMED: f32 = 1_090.;
const WORDY: f32 = 1_280.;

/// The most characters the main button names bars with where there is little room.
const SHORT: usize = 20;

/// What is asked once he is done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Done {
    /// These bars are repeated, at once.
    Repeat(Repeat),
    /// No bar was chosen: the whole piece plays, at once.
    Whole,
}

/// The mouse choosing bars.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Drag {
    /// The bar pressed, or that at the other end of the group pulled.
    from: usize,
    /// The bar the mouse is on.
    to: usize,
    /// Whether an end of a group is pulled: let go where it was, it is no click.
    pulls: bool,
    /// The groups that stay as they are.
    rest: Passages,
}

/// What is chosen, bars by their places in the order of play.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Pick {
    groups: Passages,
    /// The bar clicked first, the last one still to be.
    first: Option<usize>,
    /// Whether another group is being chosen: those there stay.
    adding: bool,
    drag: Option<Drag>,
}

/// The bars from one to another, whichever comes first.
type Between<'a> = &'a dyn Fn(usize, usize) -> (usize, usize);

impl Pick {
    fn of(groups: Passages) -> Self {
        Self {
            groups,
            ..Self::default()
        }
    }

    /// The groups another choice leaves there.
    fn rest(&self) -> Passages {
        match self.adding {
            true => self.groups.clone(),
            false => Passages::default(),
        }
    }

    /// `rest` with the bars from `a` to `b`.
    fn with(rest: &Passages, (a, b): (usize, usize)) -> Passages {
        Passages::of(rest.as_slice().iter().copied().chain([(a, b)]))
    }

    fn press(&mut self, bar: usize) {
        self.drag = Some(Drag {
            from: bar,
            to: bar,
            pulls: false,
            rest: self.rest(),
        });
    }

    /// An end of the group at `group` is pulled: its first bar, or its `last` one.
    fn pull(&mut self, group: usize, last: bool) {
        let Some(&(first, end)) = self.groups.as_slice().get(group) else {
            return;
        };
        let (from, to) = if last { (first, end) } else { (end, first) };
        let others = self.groups.as_slice().iter().enumerate();
        let others = others.filter(|(at, _)| *at != group).map(|(_, &it)| it);
        self.drag = Some(Drag {
            from,
            to,
            pulls: true,
            rest: Passages::of(others),
        });
    }

    /// The mouse, choosing, comes to `bar`.
    fn to(&mut self, bar: usize) {
        if let Some(drag) = &mut self.drag {
            drag.to = bar;
        }
    }

    /// The mouse lets go.
    fn release(&mut self, between: Between) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if !drag.pulls && drag.from == drag.to {
            return self.click(drag.from, between);
        }
        self.choose(&drag.rest, between(drag.from, drag.to));
    }

    fn click(&mut self, bar: usize, between: Between) {
        match self.first.take() {
            Some(first) => self.choose(&self.rest(), between(first, bar)),
            None => {
                // Another choice than the one there, unless he is adding to it.
                self.groups = self.rest();
                self.first = Some(bar);
            }
        }
    }

    fn choose(&mut self, rest: &Passages, bars: (usize, usize)) {
        self.groups = Self::with(rest, bars);
        (self.first, self.adding) = (None, false);
    }

    /// The groups as they are framed now.
    fn framed(&self, between: Between) -> Passages {
        match &self.drag {
            Some(drag) if drag.pulls || drag.from != drag.to => {
                Self::with(&drag.rest, between(drag.from, drag.to))
            }
            _ => self.groups.clone(),
        }
    }

    /// The groups the main button repeats: a bar alone, clicked, is one.
    fn chosen(&self) -> Passages {
        match self.first {
            Some(bar) => Self::with(&self.groups, (bar, bar)),
            None => self.groups.clone(),
        }
    }

    /// Whether another group can be added to those there.
    fn can_add(&self) -> bool {
        !self.groups.is_empty() && self.first.is_none() && !self.adding && !self.groups.full()
    }

    fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.first.is_none()
    }
}

/// Bars side by side.
struct Line {
    /// Each by the first of its places in the order of play, with where it is across the line and how wide.
    bars: Vec<(usize, f32, f32)>,
    /// Where the line starts and ends across its page, and how high it is.
    from: f32,
    to: f32,
    high: f32,
    /// The page it is on, and the strip of it to draw.
    page: usize,
    strip: [f32; 4],
}

/// The bars there are to choose from.
pub struct Sheet {
    /// None for a piece with no score to read: each bar is a cell.
    score: Option<Arc<Score>>,
    /// As the music prints them, in the order of play; empty when they are counted.
    names: Vec<SharedString>,
    count: usize,
    /// The lines of the score, from its top.
    lines: Vec<Line>,
    /// The line of each bar, in the order of play, and its place on it.
    spots: Vec<(usize, usize)>,
}

/// A line where it is on the page, in pixels.
#[derive(Clone, Debug, PartialEq)]
struct Row {
    /// Its place among the lines.
    line: usize,
    left: f32,
    /// The top of its numbers, and that of its music.
    top: f32,
    music: f32,
    wide: f32,
    high: f32,
    /// Each bar, where it is across the page and how wide.
    bars: Vec<(usize, f32, f32)>,
}

impl Row {
    fn foot(&self) -> f32 {
        self.music + self.high
    }
}

/// Bars side by side in a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Frame {
    left: f32,
    top: f32,
    wide: f32,
    high: f32,
}

/// Where everything is.
struct Placed {
    rows: Vec<Row>,
    wide: f32,
    high: f32,
    /// How many pixels a unit of the score is.
    scale: f32,
}

/// What a point of the page is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum On {
    /// An end of the group at this place: its first bar, or its last one.
    End(usize, bool),
    Bar(usize),
}

impl Sheet {
    /// The bars of `score`, called `names`.
    pub fn of_score(score: Arc<Score>, names: Vec<SharedString>) -> Self {
        let mut lines: Vec<Line> = Vec::new();
        let mut spots = Vec::with_capacity(score.measures().len());
        for (index, measure) in score.measures().iter().enumerate() {
            let area = measure.area;
            let strip = [0., area.top - MARGIN, 0., area.height() + 2. * MARGIN];
            let same = |line: &Line| (line.page, line.strip) == (measure.page, strip);
            let at = lines.iter().position(same).unwrap_or_else(|| {
                lines.push(Line {
                    bars: Vec::new(),
                    from: f32::INFINITY,
                    to: 0.,
                    high: strip[3],
                    page: measure.page,
                    strip,
                });
                lines.len() - 1
            });
            let line = &mut lines[at];
            let bar = (index, area.left, area.width());
            let known = line
                .bars
                .iter()
                .position(|it| (it.1, it.2) == (bar.1, bar.2));
            let place = known.unwrap_or_else(|| {
                line.bars.push(bar);
                line.bars.len() - 1
            });
            (line.from, line.to) = (line.from.min(area.left), line.to.max(area.right));
            spots.push((at, place));
        }
        for line in &mut lines {
            line.from = (line.from - BRACE).max(0.);
            line.to += MARGIN;
            (line.strip[0], line.strip[2]) = (line.from, line.to - line.from);
        }
        // In the order of the page, whatever is played first.
        let mut order: Vec<usize> = (0..lines.len()).collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (&lines[a], &lines[b]);
            a.page.cmp(&b.page).then(a.strip[1].total_cmp(&b.strip[1]))
        });
        for (at, _) in &mut spots {
            let was = *at;
            let now = order.iter().position(|&line| line == was);
            *at = now.expect("each line has its place");
        }
        let mut all: Vec<Option<Line>> = lines.into_iter().map(Some).collect();
        let lines = order.iter().filter_map(|&at| all[at].take()).collect();
        Self {
            count: score.measures().len(),
            score: Some(score),
            names,
            lines,
            spots,
        }
    }

    /// `count` bars with no score.
    pub fn of_cells(count: usize) -> Self {
        Self {
            score: None,
            names: Vec::new(),
            count,
            lines: Vec::new(),
            spots: Vec::new(),
        }
    }

    /// The bars from `a` to `b`, whichever the page has first.
    fn between(&self, a: usize, b: usize) -> (usize, usize) {
        match &self.score {
            Some(score) => measures_between(score, a, b, 0.),
            None => (a.min(b), a.max(b)),
        }
    }

    /// The number of a bar, as the music prints it.
    fn name(&self, bar: usize) -> SharedString {
        let name = self.names.get(bar).filter(|name| !name.is_empty());
        name.cloned()
            .unwrap_or_else(|| (bar + 1).to_string().into())
    }

    /// Where all of it is on a page `wide` pixels wide.
    fn placed(&self, wide: f32) -> Placed {
        let inside = (wide - 2. * SIDE).max(CELL.0);
        if self.score.is_none() {
            return self.cells(inside);
        }
        let across = if wide >= TWO { 2 } else { 1 };
        let one = (inside - GAP.0 * (across - 1) as f32) / across as f32;
        let one = one.min(WIDEST[across - 1]);
        // A line that starts further in, the first one mostly, is drawn there.
        let from = self
            .lines
            .iter()
            .fold(f32::INFINITY, |a, it| a.min(it.from));
        let to = self.lines.iter().fold(0_f32, |a, it| a.max(it.to));
        let scale = one / (to - from).max(1.);
        let mut rows: Vec<Row> = Vec::with_capacity(self.lines.len());
        let mut top = 0.;
        for (at, side) in self.lines.chunks(across).enumerate() {
            let mut foot: f32 = top;
            for (column, line) in side.iter().enumerate() {
                let edge = column as f32 * (one + GAP.0);
                let x = |units: f32| edge + (units - from) * scale;
                let bars = line.bars.iter();
                let row = Row {
                    line: at * across + column,
                    left: x(line.from),
                    top,
                    music: top + NUMBERS,
                    wide: (line.to - line.from) * scale,
                    high: line.high * scale,
                    bars: bars
                        .map(|&(bar, left, wide)| (bar, x(left), wide * scale))
                        .collect(),
                };
                foot = foot.max(row.foot());
                rows.push(row);
            }
            top = foot + GAP.1;
        }
        Placed {
            rows,
            wide: across as f32 * one + (across - 1) as f32 * GAP.0,
            high: (top - GAP.1).max(0.),
            scale,
        }
    }

    /// The same, a cell for each bar.
    fn cells(&self, inside: f32) -> Placed {
        let inside = inside.min(WIDEST[0]);
        let across = ((inside + CELL_GAP) / (CELL.0 + CELL_GAP)).floor().max(1.);
        let wide = (inside - CELL_GAP * (across - 1.)) / across;
        let all: Vec<usize> = (0..self.count).collect();
        let rows = all.chunks(across as usize).enumerate().map(|(at, bars)| {
            let top = at as f32 * (CELL.1 + CELL_GAP + OVER);
            let bars = bars.iter().enumerate();
            Row {
                line: at,
                left: 0.,
                top,
                music: top,
                wide: inside,
                high: CELL.1,
                bars: bars
                    .map(|(place, &bar)| (bar, place as f32 * (wide + CELL_GAP), wide))
                    .collect(),
            }
        });
        let rows: Vec<Row> = rows.collect();
        Placed {
            wide: inside,
            high: rows.last().map_or(0., Row::foot),
            rows,
            scale: 1.,
        }
    }

    /// The frames of the bars from the first to the last of `group`: one a line, more where a repeat leaves
    /// out bars between.
    fn frames(&self, placed: &Placed, (first, last): (usize, usize)) -> Vec<Frame> {
        let frame = |row: &Row, left: f32, right: f32| Frame {
            left,
            top: row.music - OVER,
            wide: right - left,
            high: row.high + 2. * OVER,
        };
        let Some(score) = &self.score else {
            let within = |row: &Row| {
                let bars = row.bars.iter().filter(|it| (first..=last).contains(&it.0));
                let (left, right) = bars.fold((f32::INFINITY, 0_f32), |(a, b), it| {
                    (a.min(it.1), b.max(it.1 + it.2))
                });
                (left < right).then(|| frame(row, left, right))
            };
            return placed.rows.iter().filter_map(within).collect();
        };
        // They have the page's units: the line they are on says where that is here.
        let spot = |page: usize, top: f32| {
            let line = |line: &Line| line.page == page && line.strip[1] == top - MARGIN;
            let at = self.lines.iter().position(line)?;
            Some((&self.lines[at], &placed.rows[at]))
        };
        let on_line = |it: &crate::score::Placed| {
            let (line, row) = spot(it.page, it.area.top)?;
            let x = |units: f32| row.left + (units - line.from) * placed.scale;
            Some(frame(row, x(it.area.left), x(it.area.right)))
        };
        let mut found: Vec<Frame> = frames(score, (first, last))
            .iter()
            .filter_map(on_line)
            .collect();
        found.sort_by(|a, b| a.top.total_cmp(&b.top).then(a.left.total_cmp(&b.left)));
        found
    }

    /// Where the bar `bar` of the order of play is, by its row and its place on it.
    fn spot(&self, placed: &Placed, bar: usize) -> Option<(usize, usize)> {
        match &self.score {
            Some(_) => self.spots.get(bar).copied(),
            None => {
                let across = placed.rows.first()?.bars.len();
                (bar < self.count).then(|| (bar / across, bar % across))
            }
        }
    }

    /// The two ends of the frame of `group`: where each is across the page, its top and its height.
    fn ends(&self, placed: &Placed, (first, last): (usize, usize)) -> Option<[Frame; 2]> {
        let end = |bar: usize, last: bool| {
            let (row, place) = self.spot(placed, bar)?;
            let row = &placed.rows[row];
            let &(_, left, wide) = row.bars.get(place)?;
            let at = if last { left + wide } else { left };
            Some(Frame {
                left: at - GRIP / 2.,
                top: row.music - OVER,
                wide: GRIP,
                high: row.high + 2. * OVER,
            })
        };
        Some([end(first, false)?, end(last, true)?])
    }

    /// What is under the point `at` of the page, `groups` being framed. None off the lines.
    fn under(&self, placed: &Placed, groups: &Passages, (x, y): (f32, f32)) -> Option<On> {
        let holds = |it: &Frame| {
            (it.left..it.left + it.wide).contains(&x) && (it.top..it.top + it.high).contains(&y)
        };
        for (at, &group) in groups.as_slice().iter().enumerate() {
            // The last one first: of two on one bar, it is the one the hand reaches for.
            let [first, last] = self.ends(placed, group)?;
            if holds(&last) || holds(&first) {
                return Some(On::End(at, holds(&last)));
            }
        }
        let row = |row: &&Row| {
            (row.top..row.foot() + OVER).contains(&y)
                && (row.left..row.left + row.wide).contains(&x)
        };
        let row = placed.rows.iter().find(row)?;
        nearest(row, x).map(On::Bar)
    }

    /// The bar nearest to a point: on the nearest line, down the page then across it.
    fn near(&self, placed: &Placed, (x, y): (f32, f32)) -> Option<usize> {
        let away = |from: f32, to: f32, at: f32| (from - at).max(at - to).max(0.);
        let row = placed.rows.iter().min_by(|a, b| {
            let down = |row: &Row| away(row.top, row.foot(), y);
            let across = |row: &Row| away(row.left, row.left + row.wide, x);
            down(a)
                .total_cmp(&down(b))
                .then_with(|| across(a).total_cmp(&across(b)))
        })?;
        nearest(row, x)
    }
}

/// The bar of `row` nearest to `x`.
fn nearest(row: &Row, x: f32) -> Option<usize> {
    let away = |&(_, left, wide): &(usize, f32, f32)| (left - x).max(x - left - wide).max(0.);
    let bars = row.bars.iter();
    let bar = bars.min_by(|a, b| away(a).total_cmp(&away(b)))?;
    Some(bar.0)
}

/// What a line was drawn for: how many pixels of the screen a unit is, and its ink.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    scale: f32,
    ink: Rgba,
}

pub struct BarsPage {
    sheet: Arc<Sheet>,
    pick: Pick,
    until: Goal,
    /// How the bars will be played: "Right hand, half speed".
    set: String,
    /// Whether a mistake can be heard: three rounds without one can then be asked for.
    judged: bool,
    scroll: ScrollHandle,
    /// Whether the bars chosen were brought into view as the page opened.
    shown: bool,
    /// Where everything was at the last frame.
    placed: Option<Arc<Placed>>,
    /// The lines drawn, and what each is asked for.
    images: BTreeMap<usize, (Look, Arc<RenderImage>)>,
    asked: BTreeMap<usize, Look>,
}

impl EventEmitter<Done> for BarsPage {}

impl BarsPage {
    /// `before` is what is repeated already, to be changed; `set` how the bars will be played.
    pub fn new(
        sheet: Sheet,
        before: Option<Repeat>,
        set: String,
        judged: bool,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.on_release(|this, cx| {
            let images = std::mem::take(&mut this.images);
            give_back(images.into_values().map(|(_, image)| image).collect(), cx);
        })
        .detach();
        let before = before.unwrap_or_default();
        Self {
            sheet: Arc::new(sheet),
            pick: Pick::of(before.passages),
            until: before.goal,
            set,
            judged,
            scroll: ScrollHandle::new(),
            shown: false,
            placed: None,
            images: BTreeMap::new(),
            asked: BTreeMap::new(),
        }
    }

    /// A piano came, or went.
    pub fn set_judged(&mut self, judged: bool, cx: &mut Context<Self>) {
        if self.judged != judged {
            self.judged = judged;
            cx.notify();
        }
    }

    /// What the main button does.
    pub fn go(&mut self, cx: &mut Context<Self>) {
        let passages = self.pick.chosen();
        cx.emit(match passages.is_empty() {
            true => Done::Whole,
            false => Done::Repeat(Repeat {
                passages,
                goal: self.until.with(self.judged),
            }),
        });
    }

    /// Where a point of the window is on the page.
    fn point(&self, at: Point<Pixels>) -> Option<(Arc<Placed>, (f32, f32))> {
        let placed = self.placed.clone()?;
        let (view, offset) = (self.scroll.bounds(), self.scroll.offset());
        let side = (f32::from(view.size.width) - placed.wide) / 2.;
        let x = f32::from(at.x - view.left()) - side;
        let y = f32::from(at.y - view.top() - offset.y) - EDGE;
        Some((placed, (x, y)))
    }

    fn press(&mut self, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((placed, at)) = self.point(at) else {
            return;
        };
        match self.sheet.under(&placed, &self.pick.groups, at) {
            Some(On::End(group, last)) => self.pick.pull(group, last),
            Some(On::Bar(bar)) => self.pick.press(bar),
            None => return,
        }
        cx.notify();
    }

    fn stretch(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.pick.drag.is_none() {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            // Let go where the window did not hear of it.
            self.pick.drag = None;
            return cx.notify();
        }
        self.follow(event.position);
        let near = self
            .point(event.position)
            .and_then(|(placed, at)| self.sheet.near(&placed, at));
        if let Some(bar) = near {
            self.pick.to(bar);
        }
        cx.notify();
    }

    /// Scrolls the view as the mouse, choosing bars, comes to its edge.
    fn follow(&self, at: Point<Pixels>) {
        let (view, offset) = (self.scroll.bounds(), self.scroll.offset());
        let by = match () {
            () if at.y < view.top() + px(NEAR) => STEP,
            () if at.y > view.bottom() - px(NEAR) => -STEP,
            () => return,
        };
        let most = f32::from(self.scroll.max_offset().y);
        let y = (f32::from(offset.y) + by).clamp(-most.abs(), 0.);
        self.scroll.set_offset(point(offset.x, px(y)));
    }

    fn let_go(&mut self, cx: &mut Context<Self>) {
        let sheet = self.sheet.clone();
        self.pick.release(&|a, b| sheet.between(a, b));
        cx.notify();
    }

    /// The bars chosen, in words: "Bars 5 to 8", "3 groups of bars".
    fn named(&self, passages: &Passages) -> String {
        match passages.as_slice().len() {
            0 | 1 => run_end::capitalised(&passages.words(&self.sheet.names)),
            groups => format!("{groups} groups of bars"),
        }
    }

    /// What is to be done now, and the line under it.
    fn words(&self) -> (String, String) {
        let sheet = &self.sheet;
        let framed = self.pick.framed(&|a, b| sheet.between(a, b));
        let dragged = framed != self.pick.groups;
        match (self.pick.first, self.pick.adding) {
            (Some(bar), _) if !dragged => {
                let alone = Passages::of([(bar, bar)]).words(&sheet.names);
                let line = format!("Or repeat {alone} alone.");
                ("Now click the last bar to repeat".to_owned(), line)
            }
            (None, true) if !dragged => (
                "Click the first of the other bars, then the last".to_owned(),
                "Or drag across them.".to_owned(),
            ),
            _ if framed.is_empty() => (
                "Click the first bar to repeat, then the last one".to_owned(),
                "Or drag across the music. With no bars chosen, the whole piece is played."
                    .to_owned(),
            ),
            _ => {
                let line = format!("{}. Pull an end of the frame to change the bars.", self.set);
                (self.named(&framed), line)
            }
        }
    }

    /// The main button's words, short where there is little room.
    fn main_words(&self, short: bool) -> String {
        let chosen = self.pick.chosen();
        let words = match chosen.alone() {
            Some(_) => format!("Repeat {}", chosen.words(&self.sheet.names)),
            None if chosen.is_empty() => return "Play the whole piece instead".to_owned(),
            None => String::new(),
        };
        match words.is_empty() || (short && words.chars().count() > SHORT) {
            true => "Repeat these bars".to_owned(),
            false => words,
        }
    }

    /// Asks for the lines `wanted` as `look` has them, off the main thread, and gives back the others.
    fn draw(&mut self, wanted: &[usize], look: Look, cx: &mut Context<Self>) {
        let mut far = Vec::new();
        self.images.retain(|line, (_, image)| {
            let stays = wanted.contains(line);
            if !stays {
                far.push(image.clone());
            }
            stays
        });
        give_back(far, cx);
        self.asked.retain(|line, _| wanted.contains(line));
        let Some(score) = self.sheet.score.clone() else {
            return;
        };
        // By page: its shapes are read once for all of its lines.
        let mut pages: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for &line in wanted {
            if self.asked.get(&line) != Some(&look) {
                self.asked.insert(line, look);
                let page = self.sheet.lines[line].page;
                pages.entry(page).or_default().push(line);
            }
        }
        for (page, lines) in pages {
            let (score, sheet) = (score.clone(), self.sheet.clone());
            cx.spawn(async move |this, cx| {
                let drawn = cx
                    .background_executor()
                    .spawn(async move {
                        let tree = score.pages()[page].tree();
                        let draw = |line: usize| {
                            let strip = [sheet.lines[line].strip];
                            let none = (&[][..], look.ink);
                            let image = raster::strips(&tree, &strip, look.scale, look.ink, none);
                            Some((line, Arc::new(image?)))
                        };
                        lines.into_iter().filter_map(draw).collect::<Vec<_>>()
                    })
                    .await;
                this.update(cx, |this, cx| this.put(drawn, look, cx)).ok();
            })
            .detach();
        }
    }

    /// Lines that were `drawn`: dropped when they are far since, or wanted otherwise.
    fn put(&mut self, drawn: Vec<(usize, Arc<RenderImage>)>, look: Look, cx: &mut Context<Self>) {
        let mut old = Vec::new();
        for (line, image) in drawn {
            if self.asked.get(&line) == Some(&look)
                && let Some((_, before)) = self.images.insert(line, (look, image))
            {
                old.push(before);
            }
        }
        give_back(old, cx);
        cx.notify();
    }

    /// The lines that are drawn: those in view, and those half a view away.
    fn wanted(placed: &Placed, seen: Range<f32>) -> Vec<usize> {
        let more = (seen.end - seen.start) / 2.;
        let near = |row: &&Row| row.foot() >= seen.start - more && row.top <= seen.end + more;
        let rows = placed.rows.iter().filter(near);
        rows.map(|row| row.line).collect()
    }

    /// The numbers of a line, its music, and what takes the mouse over each of its bars.
    fn row_shown(&self, row: &Row, chosen: &Passages, p: &Palette) -> Vec<AnyElement> {
        let image = self.images.get(&row.line).map(|(_, image)| image.clone());
        let music = image.map(|image| {
            div()
                .id(("bars-line", row.line))
                .absolute()
                .left(px(row.left))
                .top(px(row.music))
                .w(px(row.wide))
                .h(px(row.high))
                .child(img(image).size_full().object_fit(ObjectFit::Fill))
                .test_support()
                .into_any_element()
        });
        let cells = self.sheet.score.is_none();
        let accent = readable(p.acc, p.bg, TEXT_CONTRAST);
        let bars = row.bars.iter().map(|&(bar, left, wide)| {
            // Played again by a repeat, it is chosen whichever time is.
            let on = self.is_in(chosen, bar) || self.pick.first == Some(bar);
            let name = self.sheet.name(bar);
            let label = match on {
                true => format!("Bar {name}, chosen"),
                false => format!("Bar {name}"),
            };
            let over = p.hover;
            div()
                .id(ElementId::Name(format!("bar-{bar}").into()))
                .aria_label(SharedString::from(label))
                .absolute()
                .left(px(left))
                .top(px(row.top))
                .w(px(wide))
                .h(px(row.foot() - row.top))
                .rounded(px(9.))
                .face(Face(12., 16.))
                .text_color(if on { accent } else { p.faint })
                .cursor_pointer()
                .hover(move |bar| bar.bg(over))
                .map(|cell| match cells {
                    true => cell
                        .border_1()
                        .border_color(p.line2)
                        .flex()
                        .items_center()
                        .justify_center()
                        .face(Face(14., 20.))
                        .text_color(if on { accent } else { p.text }),
                    false => cell.pl(px(3.)),
                })
                .child(name)
                .test_support()
                .into_any_element()
        });
        bars.chain(music).collect()
    }

    /// Whether `bar`, or the same bar played again, is in `chosen`.
    fn is_in(&self, chosen: &Passages, bar: usize) -> bool {
        let Some(spot) = self.sheet.spots.get(bar) else {
            return chosen.at(bar).is_some();
        };
        let mut again = self.sheet.spots.iter().enumerate();
        again.any(|(at, other)| other == spot && chosen.at(at).is_some())
    }

    /// The frames of the bars chosen, a handle at each end of a group, and that of a bar clicked first.
    fn frames_shown(&self, placed: &Placed, chosen: &Passages, p: &Palette) -> Vec<AnyElement> {
        let shape = |it: &Frame| {
            div()
                .absolute()
                .left(px(it.left))
                .top(px(it.top))
                .w(px(it.wide))
                .h(px(it.high))
        };
        let framed = |it: &Frame, p: &Palette| {
            shape(it)
                .id("bars-frame")
                .rounded(px(10.))
                .border_2()
                .border_color(p.acc)
                .bg(p.acc.opacity(0.16))
                .test_support()
                .into_any_element()
        };
        let mut shown = Vec::new();
        if let Some(bar) = self.pick.first.filter(|_| self.pick.drag.is_none()) {
            let frames = self.sheet.frames(placed, (bar, bar));
            shown.extend(frames.iter().map(|it| framed(it, p)));
        }
        for (at, &group) in chosen.as_slice().iter().enumerate() {
            let frames = self.sheet.frames(placed, group);
            shown.extend(frames.iter().map(|it| framed(it, p)));
            let ends = self.sheet.ends(placed, group).into_iter().flatten();
            for (end, (name, words)) in ends.zip([
                ("first", "Pull to change the first bar"),
                ("last", "Pull to change the last bar"),
            ]) {
                let tall = (end.high * 0.5).clamp(18., 40.);
                let handle = shape(&end)
                    .id(ElementId::Name(format!("bars-{name}-{at}").into()))
                    .aria_label(words)
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_ew_resize()
                    .child(
                        div()
                            .w(px(8.))
                            .h(px(tall))
                            .rounded(px(4.))
                            .border_1()
                            .border_color(p.bg)
                            .bg(p.acc),
                    );
                shown.push(handle.test_support().into_any_element());
            }
        }
        shown
    }

    /// The music, scrolled.
    fn music(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let view = window.viewport_size();
        let placed = Arc::new(self.sheet.placed(view.width.into()));
        self.placed = Some(placed.clone());
        let sheet = self.sheet.clone();
        let chosen = self.pick.framed(&|a, b| sheet.between(a, b));
        if !self.shown {
            self.shown = true;
            let first = chosen.as_slice().first();
            let row = first.and_then(|&(first, _)| sheet.spot(&placed, first));
            if let Some((row, _)) = row {
                let top = (placed.rows[row].top - NEAR).max(0.);
                self.scroll.set_offset(point(px(0.), px(-top)));
            }
        }
        let from = -f32::from(self.scroll.offset().y);
        let wanted = Self::wanted(&placed, from..from + f32::from(view.height));
        let look = Look {
            scale: placed.scale * window.scale_factor(),
            ink: p.text.to_rgb(),
        };
        self.draw(&wanted, look, cx);
        let rows = placed.rows.iter().filter(|row| wanted.contains(&row.line));
        let rows: Vec<AnyElement> = rows
            .flat_map(|row| self.row_shown(row, &chosen, &p))
            .collect();
        let content = div()
            .relative()
            .flex_none()
            .w(px(placed.wide))
            .h(px(placed.high))
            .children(rows)
            .children(self.frames_shown(&placed, &chosen, &p));
        div()
            .id("bars-music")
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .border_t_1()
            .border_b_1()
            .border_color(p.line)
            .child(
                div()
                    .w_full()
                    .py(px(EDGE))
                    .flex()
                    .justify_center()
                    .child(content),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| this.press(event.position, cx)),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.stretch(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.let_go(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.let_go(cx)),
            )
            .test_support()
            .into_any_element()
    }

    /// What is asked, over the music.
    fn head(&self, window: &Window, cx: &App) -> Div {
        let (p, air) = (palette(cx), Air::of(window));
        let (title, line) = self.words();
        let (title, line) = (SharedString::from(title), SharedString::from(line));
        div()
            .flex_none()
            .w_full()
            .px(px(20.))
            .pb(px(air.pick([5., 8., 12., 12.])))
            .text_center()
            .child(
                div()
                    .id("bars-title")
                    .aria_label(title.clone())
                    .face(air.pick([
                        Face(23., 30.),
                        Face(27., 35.),
                        Face(30., 38.),
                        Face(32., 40.),
                    ]))
                    .semibold()
                    .text_color(p.text)
                    .truncate()
                    .child(title)
                    .test_support(),
            )
            .child(
                div()
                    .id("bars-line")
                    .aria_label(line.clone())
                    .face(air.pick([
                        Face(14., 20.),
                        Face(15., 22.),
                        Face(16., 24.),
                        Face(16., 24.),
                    ]))
                    .text_color(p.mute)
                    .truncate()
                    .child(line)
                    .test_support(),
            )
    }

    /// Until when they are repeated.
    fn until(&self, wide: f32, cx: &Context<Self>) -> Vec<AnyElement> {
        let p = palette(cx);
        let clean = match wide >= WORDY {
            true => format!("Until {CLEAN_RUNS} in a row without a mistake"),
            false => format!("Until {CLEAN_RUNS} in a row"),
        };
        let mut goals = vec![
            (Goal::NoEnd, "bars-forever", "Again and again".to_owned()),
            (Goal::Rounds(TIMES), "bars-times", format!("{TIMES} times")),
        ];
        if self.judged {
            goals.push((Goal::Clean, "bars-clean", clean));
        }
        let chosen = goals
            .iter()
            .position(|(goal, ..)| *goal == self.until.with(self.judged));
        let ones = goals.iter().map(|(_, id, label)| One {
            id: (*id).into(),
            label: label.clone().into(),
            hands: None,
        });
        let ones = ones.collect();
        let goals: Vec<Goal> = goals.into_iter().map(|(goal, ..)| goal).collect();
        let this = cx.entity().downgrade();
        let choices = Choices::new(
            "bars-until",
            "Repeat them",
            ones,
            chosen.unwrap_or(0),
            move |at, _, cx| {
                let until = goals[at];
                this.update(cx, |this, cx| {
                    this.until = until;
                    cx.notify();
                })
                .ok();
            },
        );
        let about = (wide >= NAMED).then(|| {
            div()
                .flex_none()
                .face(Face(14., 20.))
                .whitespace_nowrap()
                .text_color(p.mute)
                .child("Repeat them")
                .into_any_element()
        });
        about
            .into_iter()
            .chain([choices.into_any_element()])
            .collect()
    }

    /// The row under the music.
    fn foot(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let (air, wide) = (Air::of(window), f32::from(window.viewport_size().width));
        let none = self.pick.is_empty();
        let until = match none {
            true => Vec::new(),
            false => self.until(wide, cx),
        };
        let add = self.pick.can_add().then(|| {
            Button::quiet("bars-add", "Add other bars")
                .leading(Icon::Plus)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.pick.adding = true;
                    cx.notify();
                }))
        });
        let clear = (!none).then(|| {
            Button::quiet("bars-clear", "Clear").on_click(cx.listener(|this, _, _, cx| {
                this.pick = Pick::default();
                cx.notify();
            }))
        });
        let words = self.main_words(wide < WORDY);
        let main = match none {
            true => MainButton::beside("bars-main", words),
            false => MainButton::new("bars-main", words).leading(Icon::Play),
        };
        let main = main.on_click(cx.listener(|this, _, _, cx| this.go(cx)));
        let side = if narrow(window) { 12. } else { 20. };
        let whole = |child: AnyElement| div().flex_none().child(child);
        div()
            .id("bars-foot")
            .flex_none()
            .w_full()
            .h(px(air.pick([60., 68., 80., 80.])))
            .px(px(side))
            .flex()
            .items_center()
            .gap(px(if narrow(window) { 8. } else { 14. }))
            .children(until.into_iter().map(whole))
            .child(div().flex_1())
            .children(add.map(|it| whole(it.into_any_element())))
            .children(clear.map(|it| whole(it.into_any_element())))
            .child(whole(main.into_any_element()))
            .test_support()
            .into_any_element()
    }
}

/// Gives images back to the windows, once none is being drawn.
fn give_back(images: Vec<Arc<RenderImage>>, cx: &mut App) {
    if !images.is_empty() {
        cx.defer(move |cx| {
            for image in images {
                cx.drop_image(image, None);
            }
        });
    }
}

impl Render for BarsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let music = self.music(window, cx);
        div()
            .id("bars-page")
            .size_full()
            .flex()
            .flex_col()
            .child(self.head(window, cx))
            .child(music)
            .child(self.foot(window, cx))
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::sync::Arc;

    use gpui_design_system::Identity;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, ElementId, Entity, ScrollDelta, ScrollWheelEvent, TestAppContext,
        VisualTestContext, point, px, size,
    };

    use super::{BarsPage, CELL, On, Pick, Sheet, TWO};
    use crate::excerpt::testing;
    use crate::repeat::Passages;

    fn straight(a: usize, b: usize) -> (usize, usize) {
        (a.min(b), a.max(b))
    }

    /// The mouse goes from one bar to another, or stays on it.
    fn drag(pick: &mut Pick, from: usize, to: usize) {
        pick.press(from);
        pick.to(to);
        pick.release(&straight);
    }

    fn click(pick: &mut Pick, bar: usize) {
        drag(pick, bar, bar);
    }

    #[test]
    fn two_clicks_in_either_order_or_a_drag_choose_the_same_bars() {
        for ways in [[4, 7], [7, 4]] {
            let mut pick = Pick::default();
            click(&mut pick, ways[0]);
            assert_eq!(pick.first, Some(ways[0]));
            assert!(pick.groups.is_empty() && !pick.is_empty());
            assert_eq!(pick.chosen().as_slice(), [(ways[0], ways[0])], "alone");
            click(&mut pick, ways[1]);
            assert_eq!(pick.groups.as_slice(), [(4, 7)]);
            let mut dragged = Pick::default();
            drag(&mut dragged, ways[0], ways[1]);
            assert_eq!(dragged, pick);
            // Another bar is another choice.
            click(&mut pick, 0);
            assert_eq!((pick.first, pick.groups.is_empty()), (Some(0), true));
        }
    }

    #[test]
    fn a_group_is_added_to_those_there_and_joins_the_one_it_touches() {
        let mut pick = Pick::of(Passages::of([(4, 7)]));
        assert!(pick.can_add());
        pick.adding = true;
        assert!(!pick.can_add());
        click(&mut pick, 10);
        assert_eq!(pick.chosen().as_slice(), [(4, 7), (10, 10)]);
        assert!(!pick.can_add(), "it is not whole");
        click(&mut pick, 9);
        assert_eq!(pick.groups.as_slice(), [(4, 7), (9, 10)]);
        assert!(pick.can_add());
        pick.adding = true;
        drag(&mut pick, 8, 8);
        drag(&mut pick, 8, 8);
        assert_eq!(pick.groups.as_slice(), [(4, 10)]);
    }

    #[test]
    fn an_end_pulled_past_the_other_turns_the_group_over() {
        let mut pick = Pick::of(Passages::of([(1, 1), (4, 7)]));
        pick.pull(1, true);
        pick.to(5);
        assert_eq!(pick.framed(&straight).as_slice(), [(1, 1), (4, 5)]);
        pick.to(3);
        pick.release(&straight);
        assert_eq!(pick.groups.as_slice(), [(1, 1), (3, 4)]);
        // Let go where it was, it is no click.
        pick.pull(1, false);
        pick.release(&straight);
        assert_eq!(pick.groups.as_slice(), [(1, 1), (3, 4)]);
        assert_eq!(pick.first, None);
    }

    fn sheet() -> Sheet {
        let full: Vec<usize> = (0..24).collect();
        Sheet::of_score(Arc::new(testing::score(&full)), Vec::new())
    }

    #[test]
    fn each_bar_of_a_score_is_found_where_it_is_and_two_lines_are_side_by_side_in_a_wide_window() {
        let sheet = sheet();
        assert!(sheet.lines.len() > 2, "{} lines", sheet.lines.len());
        for (wide, across) in [(900., 1), (TWO, 2)] {
            let placed = sheet.placed(wide);
            assert_eq!(placed.rows[0].top == placed.rows[1].top, across == 2);
            assert!(placed.wide <= wide);
            let all: Vec<usize> = placed
                .rows
                .iter()
                .flat_map(|row| row.bars.iter().map(|bar| bar.0))
                .collect();
            assert_eq!(all, (0..24).collect::<Vec<_>>());
            for row in &placed.rows {
                for &(bar, left, wide) in &row.bars {
                    // On its number too.
                    for y in [row.top + 2., row.music + row.high / 2.] {
                        let at = (left + wide / 2., y);
                        let found = sheet.under(&placed, &Passages::default(), at);
                        assert_eq!(found, Some(On::Bar(bar)));
                        assert_eq!(sheet.near(&placed, at), Some(bar));
                    }
                }
            }
            let below = (0., placed.high + 200.);
            assert_eq!(sheet.under(&placed, &Passages::default(), below), None);
            assert!(sheet.near(&placed, below).is_some());
        }
    }

    /// From the last bar of the first line to the first of the next: a frame on each, a handle at each end.
    #[test]
    fn a_group_on_two_lines_is_framed_on_both_with_an_end_on_each() {
        for sheet in [sheet(), Sheet::of_cells(24)] {
            let placed = sheet.placed(900.);
            let last = placed.rows[0].bars.last().unwrap().0;
            let group = (last, last + 1);
            let frames = sheet.frames(&placed, group);
            assert_eq!(frames.len(), 2);
            let [first, end] = sheet.ends(&placed, group).unwrap();
            assert!(first.top < end.top);
            let middle = |it: &super::Frame| (it.left + it.wide / 2., it.top + it.high / 2.);
            assert!((middle(&first).0 - frames[0].left).abs() < 1.);
            assert!((middle(&end).0 - frames[1].left - frames[1].wide).abs() < 1.);
            let groups = Passages::of([group]);
            let under = |at| sheet.under(&placed, &groups, at);
            assert_eq!(under(middle(&first)), Some(On::End(0, false)));
            assert_eq!(under(middle(&end)), Some(On::End(0, true)));
        }
    }

    #[test]
    fn only_the_lines_around_the_view_are_drawn() {
        let placed = Sheet::of_cells(5_000).placed(1_100.);
        let seen = |from: f32| BarsPage::wanted(&placed, from..from + 700.);
        let most = (1_400. / CELL.1) as usize + 2;
        for from in [0., placed.high / 2., placed.high - 700.] {
            let drawn = seen(from);
            assert!(drawn.len() <= most, "{} at {from}", drawn.len());
            let there = |row: &super::Row| row.foot() > from && row.top < from + 700.;
            let rows = placed.rows.iter().filter(|row| there(row));
            assert!(rows.map(|row| row.line).all(|line| drawn.contains(&line)));
        }
    }

    /// The page of `sheet` in a window of this size.
    fn shown(
        sheet: Sheet,
        (wide, high): (f32, f32),
        cx: &mut TestAppContext,
    ) -> (Entity<BarsPage>, &mut VisualTestContext) {
        cx.update(|cx| gpui_design_system::init(Identity::new("Gamme"), cx));
        let (page, cx) = cx.add_window_view(|_, cx| {
            BarsPage::new(sheet, None, "Both hands, half speed".to_owned(), true, cx)
        });
        cx.simulate_resize(size(px(wide), px(high)));
        cx.run_until_parked();
        (page, cx)
    }

    fn has(cx: &mut VisualTestContext, id: impl Into<ElementId>) -> bool {
        cx.update(|window, _| window.try_find(id).is_some())
    }

    #[gpui_kit::test]
    fn the_last_bar_of_a_long_piece_is_scrolled_to_and_chosen(cx: &mut TestAppContext) {
        let (page, cx) = shown(Sheet::of_cells(1_000), (1_100., 560.), cx);
        assert!(has(cx, "bar-0") && !has(cx, "bar-999"), "not drawn yet");
        let middle = cx.update(|window, _| window.find("bars-music").bounds().center());
        cx.simulate_event(ScrollWheelEvent {
            position: middle,
            delta: ScrollDelta::Pixels(point(px(0.), px(-1e6))),
            ..Default::default()
        });
        cx.run_until_parked();
        assert!(!has(cx, "bar-0"), "no more drawn");
        for _ in 0..2 {
            cx.update(|window, cx| window.click("bar-999", cx));
            cx.run_until_parked();
        }
        page.read_with(cx, |page, _| {
            assert_eq!(page.pick.groups.as_slice(), [(999, 999)]);
        });
    }

    #[gpui_kit::test]
    fn the_music_is_drawn_and_given_back_once_far(cx: &mut TestAppContext) {
        let (page, cx) = shown(sheet(), (900., 200.), cx);
        let drawn = |cx: &mut VisualTestContext| {
            page.read_with(cx, |page, _| {
                page.images.keys().copied().collect::<Vec<_>>()
            })
        };
        let first = drawn(cx);
        assert!(first.contains(&0) && has(cx, ("bars-line", 0_usize)));
        let count = page.read_with(cx, |page, _| page.sheet.lines.len());
        assert!(first.len() < count, "all {count} lines are drawn");
        let middle = cx.update(|window, _| window.find("bars-music").bounds().center());
        cx.simulate_event(ScrollWheelEvent {
            position: middle,
            delta: ScrollDelta::Pixels(point(px(0.), px(-1e6))),
            ..Default::default()
        });
        cx.run_until_parked();
        let last = drawn(cx);
        assert!(
            last.contains(&(count - 1)) && !last.contains(&0),
            "{last:?}"
        );
    }
}
