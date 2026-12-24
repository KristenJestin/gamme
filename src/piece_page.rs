//! The page of a piece, between its choice and the play screen, which answers one question: be guided,
//! or choose? The ways in are side by side: the guide, lit, with the page's one large button, which is
//! the one to take first; then the hands to play, or listening. Each opens the play screen in its own
//! [`Way`].
//!
//! Over them, the bars that come next; under them, what the stars are for. What was done of the piece is
//! said in words: its parts learned (`learning.rs`), its best score at each speed, the stars earned.
//!
//! Without a piano, the same ways listen, and say so.
//!
//! The buttons of the hands are waiting to be in the kit.

use std::collections::BTreeMap;

use gpui_design_system::color::{hex, mix};
use gpui_design_system::{Button, Icon, Type as _, hoverable, icon, palette, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::{self, Air, Display as _, Face, surface};
use crate::doc_page::OpenPiano;
use crate::excerpt::ExcerptView;
use crate::glow::corner_glow;
use crate::icons;
use crate::learning::{self, Learning, Standing, Wanted};
use crate::library::Piece;
use crate::main_button::MainButton;
use crate::piano_here::{self, NoPiano};
use crate::practice::Playing;
use crate::progress::Progress;
use crate::run_end::star_icons;
use crate::shelf::Shelf;
use crate::shelf_view::is_narrow;
use crate::tally::grouped;
use crate::theme;
use crate::timeline::Hand;
use crate::top_bar::TopBar;
use crate::way::Way;

/// Under this width, the ways in have no room side by side.
const TIGHT: Pixels = px(760.);

/// Under this width, what the stars are for is a little smaller.
const CLOSE: Pixels = px(1_000.);

/// The page asks to go back to where it was opened from.
pub struct Back;

/// The page asks for its piece to be opened this way.
pub struct Open(pub Way);

pub struct PiecePage {
    shelf: Entity<Shelf>,
    piece: Piece,
    /// The page it was opened from, as its way back says it.
    from: &'static str,
    /// Whether it is Gamme's own first piece, whose hands stay in one place.
    own_first: bool,
    learning: Entity<Learning>,
    bars: Entity<ExcerptView>,
    /// What was kept of its runs; none until it is read.
    progress: Option<Progress>,
    focus: FocusHandle,
    _reading: Task<()>,
}

impl EventEmitter<Back> for PiecePage {}
impl EventEmitter<OpenPiano> for PiecePage {}
impl EventEmitter<Open> for PiecePage {}

/// What the page says, by what was done of the piece and whether a piano is there.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Said {
    /// Under its title: "Carl Czerny · 24 bars · 2 of 6 parts learned".
    by: String,
    guide: String,
    button: String,
    /// The other way in, and how it goes.
    choose: &'static str,
    how: &'static str,
}

/// What is known of the piece.
#[derive(Clone, Copy, Default)]
struct Known<'a> {
    composer: Option<&'a str>,
    own_first: bool,
    /// None while it is read, or when it cannot be.
    standing: Option<&'a Standing>,
    /// Whether a step of it was ever passed.
    begun: bool,
}

/// Which hands have notes, right and left: both, as long as it is not known.
fn hands(standing: Option<&Standing>) -> [bool; 2] {
    standing.map_or([true, true], |standing| standing.hands)
}

fn said(known: Known, piano: bool) -> Said {
    let standing = known.standing;
    let mut by: Vec<String> = known.composer.map(str::to_owned).into_iter().collect();
    by.extend(standing.map(|standing| match standing.count {
        1 => "1 bar".to_owned(),
        count => format!("{count} bars"),
    }));
    match standing {
        Some(Standing { learnt, parts, .. }) if *learnt > 0 => {
            by.push(format!("{learnt} of {parts} parts learned"));
        }
        _ if known.own_first => by.push("your hands stay in one place".to_owned()),
        _ => {}
    }
    let next = standing.and_then(|standing| standing.next.as_ref());
    let learnt = standing.is_some() && next.is_none();
    let both = hands(standing) == [true, true];
    let guide = match (next, piano) {
        (None, true) if learnt => {
            "You learned every part. Play the whole piece, at full speed.".to_owned()
        }
        (None, false) if learnt => {
            "You learned every part. Listen to the whole piece, at full speed.".to_owned()
        }
        (Some(next), true) if known.begun => {
            let waits = if next.waits {
                " The music waits for you."
            } else {
                ""
            };
            format!(
                "Go on with {}: {}, {}.{waits}",
                next.bars, next.hands, next.how
            )
        }
        (Some(next), false) if known.begun => {
            format!("Hear {}: {}, {}.", next.bars, next.hands, next.how)
        }
        _ => {
            let (start, end) = match piano {
                true => (
                    "Four bars at a time",
                    " The music waits for you, and speeds up as you learn.",
                ),
                false => ("Hear four bars at a time, slowly", ""),
            };
            let order = if both {
                ": one hand, the other, then both"
            } else {
                ""
            };
            format!("{start}{order}. A bar is the space between two vertical lines.{end}")
        }
    };
    let button = match (next, piano) {
        (None, true) if learnt => "Play it again".to_owned(),
        (None, false) if learnt => "Listen to it".to_owned(),
        (Some(_), true) if known.begun => "Carry on".to_owned(),
        // A piece starts with the right hand, unless it has none: said once it is read.
        (next, true) => {
            format!(
                "Start with {}",
                next.map_or("the right hand", |it| it.hands)
            )
        }
        (next, false) => format!("Listen to {}", next.map_or("the right hand", |it| it.hands)),
    };
    let (choose, how) = match (piano, both) {
        (true, true) => (
            "I\u{2019}ll choose",
            "Play the whole piece your own way. If you play one hand, the computer plays the other.",
        ),
        (true, false) => ("I\u{2019}ll choose", "Play the whole piece your own way."),
        (false, _) => (
            "I\u{2019}ll choose what to hear",
            "The whole piece, at the speed you like. You can also play along on a piano that has no \
             cable.",
        ),
    };
    Said {
        by: by.join(" \u{b7} "),
        guide,
        button,
        choose,
        how,
    }
}

/// A speed, as a sentence says it.
fn speed_words(speed: u32) -> String {
    match speed {
        50 => "half speed".to_owned(),
        100 => "full speed".to_owned(),
        speed => format!("{speed} % speed"),
    }
}

/// The best scores, each a figure and what it is of: of the whole piece, one for each speed.
fn best_words(best: &BTreeMap<u32, u64>, both: bool) -> Vec<(String, String)> {
    let hands = if both { "both hands" } else { "whole piece" };
    let mut scores = best.iter();
    match (scores.next(), best.len()) {
        (None, _) => vec![(
            "Best score: none yet.".to_owned(),
            "Right keys earn points.".to_owned(),
        )],
        (Some((speed, score)), 1) => vec![(
            format!("Best score: {}", grouped(*score)),
            format!("{hands}, {}", speed_words(*speed)),
        )],
        _ => {
            let each = |(speed, score): (&u32, &u64)| (grouped(*score), speed_words(*speed));
            let title = (format!("Best scores, {hands}:"), String::new());
            [title].into_iter().chain(best.iter().map(each)).collect()
        }
    }
}

/// One of the ways the player chooses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Choice {
    id: &'static str,
    words: &'static str,
    way: Way,
}

/// The hands there are to play, or to hear without a piano, then listening.
fn choices([right, left]: [bool; 2], piano: bool) -> Vec<Choice> {
    let choice = |id, words, playing, heard| Choice {
        id,
        words,
        way: match piano {
            true => Way::Play(playing),
            false => Way::Hear(heard),
        },
    };
    let mut all = Vec::new();
    if right {
        let heard = Some(Hand::Right);
        all.push(choice("piece-right", "Right hand", Playing::Right, heard));
    }
    if left {
        let heard = Some(Hand::Left);
        all.push(choice("piece-left", "Left hand", Playing::Left, heard));
    }
    if right && left {
        all.push(choice("piece-both", "Both hands", Playing::Both, None));
    }
    if piano {
        all.push(Choice {
            id: "piece-listen",
            words: "Just listen",
            way: Way::Hear(None),
        });
    }
    all
}

impl PiecePage {
    /// The page of `piece`, opened from the page `from` names.
    pub fn new(
        piece: Piece,
        from: &'static str,
        shelf: Entity<Shelf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        if let Some(piano) = piano_here::current(cx) {
            cx.observe(&piano, |_, _, cx| cx.notify()).detach();
        }
        cx.observe(&shelf, |this, _, cx| {
            this.look(cx);
            cx.notify();
        })
        .detach();
        let learning = cx.new(|_| Learning::default());
        cx.observe(&learning, |_, _, cx| cx.notify()).detach();
        let source = piece.source.as_ref();
        let mut page = Self {
            own_first: source.is_some_and(|source| learning::is_first(&source.sha256)),
            shelf,
            piece,
            from,
            learning,
            bars: cx.new(|_| ExcerptView::default()),
            progress: None,
            focus: cx.focus_handle(),
            _reading: Task::ready(()),
        };
        page.enter(window, cx);
        page
    }

    pub fn piece(&self) -> &Piece {
        &self.piece
    }

    /// It is shown, with the keyboard: Escape goes back.
    pub fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.look(cx);
        cx.notify();
    }

    /// Has the piece read: where the player stands in it, and what its runs earned.
    fn look(&mut self, cx: &mut Context<Self>) {
        let shelf = self.shelf.read(cx);
        let listed = shelf.pieces.iter().find(|piece| piece.id == self.piece.id);
        if let Some(listed) = listed {
            self.piece = listed.clone();
        }
        let wanted = shelf
            .library()
            .map(|library| Wanted::piece(library, &self.piece, true));
        let store = shelf.store().cloned();
        self.learning.update(cx, |learning, cx| {
            learning.show(wanted.into_iter().collect(), store.clone(), cx);
        });
        let Some(store) = store else {
            return;
        };
        let id = self.piece.id.clone();
        self._reading = cx.spawn(async move |this, cx| {
            let progress = cx
                .background_executor()
                .spawn(async move { store.load(&id) })
                .await;
            this.update(cx, |this, cx| {
                this.progress = Some(progress);
                cx.notify();
            })
            .ok();
        });
    }

    /// The piece is opened, alone: nothing is read for this page any more.
    fn open(&mut self, way: Way, cx: &mut Context<Self>) {
        self.learning.update(cx, |learning, _| learning.rest());
        cx.emit(Open(way));
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self.learning.update(cx, |learning, _| learning.rest());
        cx.emit(Back);
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            self.back(cx);
        }
    }

    /// Gives the bars of what comes next to their view; whether they have their room: not once it is
    /// known that there are none.
    fn place_bars(&self, window: &Window, cx: &mut Context<Self>) -> bool {
        let learning = self.learning.read(cx);
        let id = self.piece.id.as_str();
        let bars = learning
            .standing(id)
            .and_then(|standing| standing.bars.clone());
        if !self.piece.kind.engraved() || (bars.is_none() && learning.is_known(id)) {
            return false;
        }
        let air = Air::of(window);
        let most: f32 = air.pick([500., 700., 900., 1_120.]);
        // The page's sides.
        let wide = f32::from(window.viewport_size().width) - 64.;
        let room = (most.min(wide.max(1.)), air.pick([86., 116., 150., 190.]));
        self.bars.update(cx, |view, _| view.show(bars, room));
        true
    }

    /// One of the two ways in: its title and how it goes, then what `end` has, at its foot. The one to
    /// take `first` is lit.
    fn card(
        id: &'static str,
        first: bool,
        (title, words): (&'static str, String),
        end: impl IntoElement,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        let (p, air) = (palette(cx), Air::of(window));
        let light = first.then(|| corner_glow("piece-glow", px(23.), window, cx));
        let heading = air.pick([
            Face(20., 26.),
            Face(23., 30.),
            Face(23., 30.),
            Face(27., 34.),
        ]);
        div()
            .id(id)
            .relative()
            .flex()
            .flex_col()
            .min_w_0()
            .px(px(air.pick([20., 22., 28., 34.])))
            .py(px(air.pick([18., 22., 28., 34.])))
            .rounded(px(24.))
            .bg(surface(&p))
            .border_1()
            .border_color(match first {
                true => mix(p.line, p.acc, 0.55),
                false => p.line,
            })
            .text_color(p.text)
            .children(light)
            .child(div().relative().face(heading).semibold().child(title))
            .child(
                div()
                    .id(SharedString::from(format!("{id}-words")))
                    .aria_label(words.clone())
                    .relative()
                    .mt(px(6.))
                    .mb(px(air.pick([14., 14., 20., 20.])))
                    .face(Self::body(air))
                    .text_color(p.mute)
                    .child(words)
                    .test_support(),
            )
            // At the foot of its card, as high as the other.
            .child(div().relative().mt_auto().flex().flex_col().child(end))
            .test_support()
            .into_any_element()
    }

    fn body(air: Air) -> Face {
        air.pick([display::BODY, display::BODY, display::BODY, Face(17., 26.)])
    }

    /// The hands to choose, two on a line.
    fn hands(
        &self,
        choices: Vec<Choice>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (p, air) = (palette(cx), Air::of(window));
        let count = choices.len();
        let dot = |ink: u32| div().flex_none().size(px(9.)).rounded_full().bg(hex(ink));
        let button = |(at, choice): (usize, Choice)| {
            let mark = div().flex_none().flex().gap(px(2.)).children(
                [
                    ("piece-right", theme::ACCENT),
                    ("piece-left", theme::SECOND),
                ]
                .into_iter()
                .filter(|(id, _)| [*id, "piece-both"].contains(&choice.id))
                .map(|(_, ink)| dot(ink)),
            );
            let mark = match choice.id {
                "piece-listen" => icon(icons::LISTEN)
                    .size(px(18.))
                    .text_color(p.text)
                    .into_any_element(),
                _ => mark.into_any_element(),
            };
            let button = div()
                .id(choice.id)
                .aria_label(choice.words)
                .flex()
                .items_center()
                .gap(px(12.))
                .h(px(air.pick([44., 52., 52., 58.])))
                .px(px(16.))
                .rounded(px(14.))
                .border_1()
                .border_color(p.line2)
                .face(air.pick([display::BODY, display::BODY, display::BODY, Face(16., 24.)]))
                .medium()
                .whitespace_nowrap()
                .cursor_pointer()
                // Alone on its line, it takes all of it.
                .when(at + 1 == count && count % 2 == 1, |it| it.col_span(2))
                .child(mark)
                .child(choice.words)
                .on_click(cx.listener(move |this, _, _, cx| this.open(choice.way, cx)));
            hoverable(button, move |button, hover| {
                button.bg(p.hover.opacity(hover))
            })
        };
        let buttons: Vec<_> = choices.into_iter().enumerate().map(button).collect();
        div().grid().grid_cols(2).gap(px(10.)).children(buttons)
    }

    /// The best scores of the piece; none until they are read.
    fn best(&self, both: bool, air: Air, cx: &App) -> Option<impl IntoElement + use<>> {
        let p = palette(cx);
        let words = best_words(&self.progress.as_ref()?.best, both);
        let all: Vec<_> = words
            .iter()
            .flat_map(|(figure, of)| [figure.as_str(), of.as_str()])
            .filter(|words| !words.is_empty())
            .collect();
        let line = div()
            .id("piece-best")
            .aria_label(all.join(" "))
            .mt(px(air.pick([10., 10., 14., 14.])))
            .flex()
            .flex_wrap()
            .gap_x(px(12.))
            .face(air.pick([
                Face(14., 20.),
                Face(14., 20.),
                Face(14., 20.),
                Face(17., 26.),
            ]))
            .text_color(p.mute)
            .children(words.into_iter().map(|(figure, of)| {
                div()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(8.))
                    .child(div().semibold().text_color(p.text).child(figure))
                    .when(!of.is_empty(), |it| it.child(of))
            }))
            .test_support();
        Some(line)
    }

    /// What the stars are for, and those earned.
    fn stars(&self, window: &Window, cx: &App) -> impl IntoElement + use<> {
        let (p, air) = (palette(cx), Air::of(window));
        let earned = self.progress.as_ref().map_or(0, |progress| progress.stars);
        let close = window.viewport_size().width < CLOSE;
        let each = [
            (1, "Whole piece at half speed"),
            (2, "75 % speed"),
            (3, "Full speed, without the falling notes"),
        ];
        // A piece with no score to read has no third star.
        let most = if self.piece.kind.engraved() { 3 } else { 2 };
        let each = each.into_iter().take(most).map(|(stars, words)| {
            let is_earned = stars <= earned;
            div()
                .id(SharedString::from(format!("piece-star-{stars}")))
                .aria_label(match is_earned {
                    true => format!("{words}, earned"),
                    false => words.to_owned(),
                })
                .flex()
                .items_center()
                .gap(px(9.))
                .whitespace_nowrap()
                .child(div().flex().gap(px(3.)).children(star_icons(stars, cx)))
                .child(words)
                .when(is_earned, |it| {
                    it.child(div().semibold().text_color(p.ok).child("Earned"))
                })
                .test_support()
        });
        let title = div()
            .medium()
            .whitespace_nowrap()
            .text_color(p.text)
            .child("Stars, for 9 notes in 10 on time");
        div()
            .id("piece-stars")
            .mt(px(air.pick([18., 18., 26., 26.])))
            .w_full()
            .flex()
            .flex_wrap()
            .justify_center()
            .gap_x(px(if close { 20. } else { 36. }))
            .gap_y(px(8.))
            .face(if close {
                Face(13., 21.)
            } else {
                Face(14., 21.)
            })
            .text_color(p.mute)
            .child(title)
            .children(each)
            .test_support()
    }
}

impl Render for PiecePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (p, air) = (palette(cx), Air::of(window));
        let tight = window.viewport_size().width < TIGHT;
        // Not known yet, one is there: nothing is said of a piano that may be found at once.
        let piano = piano_here::is_here(cx).unwrap_or(true);
        let has_bars = self.place_bars(window, cx);
        let standing = self.learning.read(cx).standing(&self.piece.id);
        let hands = hands(standing);
        let ladder = self.progress.as_ref().map(|progress| &progress.ladder);
        let known = Known {
            composer: self.piece.composer.as_deref(),
            own_first: self.own_first,
            standing,
            begun: ladder.is_some_and(|ladder| ladder.values().any(|steps| !steps.is_empty())),
        };
        let said = said(known, piano);

        let back = Button::quiet("piece-back", self.from)
            .leading(Icon::Previous)
            .tooltip("Go back (Escape)")
            .on_click(cx.listener(|this, _, _, cx| this.back(cx)));
        let this = cx.entity().downgrade();
        let to_piano = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |_, cx| cx.emit(OpenPiano)).ok();
        };
        let chip = piano_here::chip(is_narrow(window), to_piano.clone(), cx);

        let title = self.piece.title.clone();
        let heading = div()
            .id("piece-title")
            .aria_label(title.clone())
            .max_w_full()
            .text_center()
            .face(air.pick([
                Face(29., 36.),
                Face(29., 36.),
                Face(36., 44.),
                Face(46., 54.),
            ]))
            .semibold()
            .text_color(p.text)
            .child(title)
            .test_support();
        let by = div()
            .id("piece-by")
            .aria_label(said.by.clone())
            .max_w_full()
            .text_center()
            .face(display::BODY)
            .text_color(p.mute)
            // Its room, until it is known.
            .min_h(px(display::BODY.1))
            .child(said.by)
            .test_support();
        let bars = div()
            .w_full()
            .mt(px(air.pick([10., 10., 18., 26.])))
            .mb(px(air.pick([14., 14., 22., 34.])))
            .when(has_bars, |it| it.child(self.bars.clone()));

        let guide_way = if piano { Way::Guide } else { Way::HearNext };
        let guide = MainButton::new("piece-guide", said.button)
            .on_click(cx.listener(move |this, _, _, cx| this.open(guide_way, cx)));
        let guide = Self::card(
            "piece-guided",
            true,
            ("Guide me", said.guide),
            guide,
            window,
            cx,
        );
        let both = hands == [true, true];
        let best = piano.then(|| self.best(both, air, cx)).flatten();
        let choose = div()
            .flex()
            .flex_col()
            .child(self.hands(choices(hands, piano), window, cx))
            .children(best);
        let choose = Self::card(
            "piece-chosen",
            false,
            (said.choose, said.how.to_owned()),
            choose,
            window,
            cx,
        );
        let ways = div()
            .w_full()
            .grid()
            .grid_cols(if tight { 1 } else { 2 })
            .gap(px(20.))
            .child(guide)
            .child(choose);
        let under = match piano {
            true => div()
                .mt(px(18.))
                .text_center()
                .face(display::BODY)
                .text_color(p.mute)
                .child("You can change your mind at any time while playing."),
            false => div().w_full().mt(px(20.)).child(NoPiano::new(
                "To play this piece yourself, plug your piano in. This page changes as soon as it is \
                 found.",
                to_piano,
            )),
        };
        let stars = self.stars(window, cx);

        div()
            .id("piece-page")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .bg(p.bg)
            .overflow_y_scroll()
            .child(
                // As high as what it holds, or as the window when that is less: its middle is then
                // the window's.
                div()
                    .w_full()
                    .min_h_full()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(TopBar::default().back(back).children(chip))
                    .child(
                        div()
                            .w(air.column())
                            .max_w_full()
                            .flex_none()
                            .my_auto()
                            .px(space::XXL)
                            .pt(px(8.))
                            .pb(px(air.pick([24., 24., 48., 48.])))
                            .flex()
                            .flex_col()
                            .items_center()
                            .child(heading)
                            .child(by)
                            .child(bars)
                            .child(ways)
                            .child(under)
                            .child(stars),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeMap;
    use std::path::Path;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, ElementId, Entity, ScrollDelta, ScrollWheelEvent, TestAppContext,
        VisualTestContext, point, px, size,
    };

    use super::{Back, Known, Open, PiecePage, best_words, choices, said};
    use crate::doc_page::OpenPiano;
    use crate::piano_here::{self, PianoHere};
    use crate::practice::Playing;
    use crate::progress::Run;
    use crate::repositories::testing::World;
    use crate::shelf::Shelf;
    use crate::theme;
    use crate::timeline::Hand;
    use crate::way::Way;

    /// The sizes a page is tried at.
    const SIZES: [(f32, f32); 3] = [(1_100., 700.), (1_100., 560.), (900., 560.)];

    /// Eight bars, in two parts then joined; the second part is the right hand's alone.
    const EIGHT_BARS: &str = "tests/fixtures/notes-to-read.musicxml";
    /// Gamme's own first piece: 24 bars in six parts.
    const SIX_PARTS: &str = "pieces/scores/czerny-recreation-1.mxl";

    /// What the page asked for.
    #[derive(Clone, Copy, Debug, PartialEq)]
    enum Asked {
        Back,
        Piano,
        Open(Way),
    }

    struct Shown<'a> {
        asked: Rc<RefCell<Vec<Asked>>>,
        plugged: Rc<Cell<bool>>,
        cx: &'a mut VisualTestContext,
        page: Entity<PiecePage>,
        shelf: Entity<Shelf>,
        /// The folders its files are in.
        world: World,
    }

    /// A whole run, both hands, of this speed, score and stars.
    fn run((speed, score, stars): (u32, u64, u8)) -> Run {
        Run {
            at: 1_772_474_400,
            speed,
            score,
            accuracy: Some(95),
            best_combo: 4,
            stars,
            waited: false,
            aided: true,
            whole: true,
            both: Some(true),
        }
    }

    /// The page of `file`, imported, the first steps of its parts passed, these runs kept (their speed,
    /// score and stars), with a piano or not.
    fn page<'a>(
        file: &str,
        passed: &[(&str, u32)],
        runs: &[(u32, u64, u8)],
        piano: bool,
        cx: &'a mut TestAppContext,
    ) -> Shown<'a> {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let world = World::new();
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(file);
        let piece = world.library().import(&file).unwrap();
        for &(passage, steps) in passed {
            for step in 0..steps {
                world.store().pass_step(&piece.id, passage, step).unwrap();
            }
        }
        for &kept in runs {
            world.store().record(&piece.id, run(kept)).unwrap();
        }
        let plugged = Rc::new(Cell::new(piano));
        let heard = plugged.clone();
        let here = cx.new(|cx| PianoHere::new(move || heard.get(), cx));
        cx.update(|cx| piano_here::share(here, cx));
        let (library, store) = (world.library().clone(), world.store().clone());
        let shelf = cx.new(|cx| Shelf::with(Some(library), None, Some(store), cx));
        let listed = shelf.clone();
        let (page, cx) =
            cx.add_window_view(|window, cx| PiecePage::new(piece, "Home", listed, window, cx));
        cx.simulate_resize(size(px(1_100.), px(1_400.)));
        let asked = Rc::new(RefCell::new(Vec::new()));
        cx.update(|_, cx| {
            let to = asked.clone();
            cx.subscribe(&page, move |_, _: &Back, _| {
                to.borrow_mut().push(Asked::Back)
            })
            .detach();
            let to = asked.clone();
            cx.subscribe(&page, move |_, _: &OpenPiano, _| {
                to.borrow_mut().push(Asked::Piano);
            })
            .detach();
            let to = asked.clone();
            cx.subscribe(&page, move |_, Open(way), _| {
                to.borrow_mut().push(Asked::Open(*way));
            })
            .detach();
        });
        let mut shown = Shown {
            asked,
            plugged,
            cx,
            page,
            shelf,
            world,
        };
        shown.settle();
        shown
    }

    impl Shown<'_> {
        /// Lets the piano be known, the piece be read and what fades in be there.
        fn settle(&mut self) {
            for _ in 0..8 {
                self.cx.run_until_parked();
                self.cx.executor().advance_clock(Duration::from_millis(250));
                self.cx.update(|window, _| window.refresh());
            }
            self.cx.run_until_parked();
        }

        fn has(&mut self, id: impl Into<ElementId>) -> bool {
            self.cx.run_until_parked();
            self.cx.update(|window, _| window.try_find(id).is_some())
        }

        #[track_caller]
        fn says(&mut self, words: &[&str]) {
            self.cx.run_until_parked();
            for words in words {
                let there = self
                    .cx
                    .update(|window, _| !window.find_all_by_label(words).is_empty());
                assert!(there, "it does not say: {words}");
            }
        }

        /// What a click on `id` asks for.
        fn click(&mut self, id: impl Into<ElementId>) -> Vec<Asked> {
            self.cx.update(|window, cx| window.click(id, cx));
            self.cx.run_until_parked();
            std::mem::take(&mut *self.asked.borrow_mut())
        }

        /// Turns the wheel over the page, down when `by` is negative.
        fn turn(&mut self, by: f32) {
            self.cx.simulate_event(ScrollWheelEvent {
                position: point(px(200.), px(300.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(by))),
                ..Default::default()
            });
            self.cx.run_until_parked();
        }

        /// Whether `id` is whole in the window.
        fn sees(&mut self, id: impl Into<ElementId>) -> bool {
            self.cx.run_until_parked();
            self.cx.update(|window, _| {
                let room = window.viewport_size();
                window.try_find(id).is_some_and(|it| {
                    let bounds = it.bounds();
                    bounds.top() >= px(0.)
                        && bounds.bottom() <= room.height
                        && bounds.left() >= px(0.)
                        && bounds.right() <= room.width
                })
            })
        }

        /// What a piano, or none, changes whatever was done of the piece.
        #[track_caller]
        fn says_the_piano(&mut self, piano: bool) {
            assert_eq!(self.has("no-piano"), !piano);
            assert_eq!(self.has("piece-best"), piano, "no figure without a piano");
            match piano {
                true => self.says(&["Piano connected", "Just listen"]),
                false => {
                    self.says(&["No piano connected"]);
                    assert!(!self.has("piece-listen"), "every way listens");
                    assert_eq!(self.click("no-piano-connect"), [Asked::Piano]);
                    assert_eq!(self.click("piano-chip"), [Asked::Piano]);
                }
            }
        }
    }

    #[gpui_kit::test]
    fn a_piece_never_opened_starts_with_the_right_hand(cx: &mut TestAppContext) {
        for piano in [true, false] {
            let mut shown = page(SIX_PARTS, &[], &[], piano, cx);
            shown.says_the_piano(piano);
            assert!(shown.has("excerpt-bars"));
            shown.says(match piano {
                true => &[
                    "Four bars at a time: one hand, the other, then both. A bar is the space \
                     between two vertical lines. The music waits for you, and speeds up as you \
                     learn.",
                    "Start with the right hand",
                    "Best score: none yet. Right keys earn points.",
                ],
                false => &[
                    "Hear four bars at a time, slowly: one hand, the other, then both. A bar is \
                     the space between two vertical lines.",
                    "Listen to the right hand",
                ],
            });
            shown.says(&["Whole piece at half speed", "75 % speed"]);
            let way = if piano { Way::Guide } else { Way::HearNext };
            assert_eq!(shown.click("piece-guide"), [Asked::Open(way)]);
        }
    }

    #[gpui_kit::test]
    fn a_piece_begun_goes_on_where_it_stopped(cx: &mut TestAppContext) {
        for piano in [true, false] {
            let passed = [("1-4", 8), ("5-8", 8), ("9-12", 1)];
            let mut shown = page(SIX_PARTS, &passed, &[(50, 80_540, 1)], piano, cx);
            shown.says_the_piano(piano);
            shown.says(match piano {
                true => &[
                    "Go on with bars 9 to 12: the left hand, slowly. The music waits for you.",
                    "Carry on",
                    "Best score: 80\u{202f}540 both hands, half speed",
                ],
                false => &[
                    "Hear bars 9 to 12: the left hand, slowly.",
                    "Listen to the left hand",
                ],
            });
            // Every bar is played twice there: counted once.
            shown.says(&["Carl Czerny \u{b7} 24 bars \u{b7} 2 of 6 parts learned"]);
            shown.says(&["Whole piece at half speed, earned", "75 % speed"]);
            let way = if piano { Way::Guide } else { Way::HearNext };
            assert_eq!(shown.click("piece-guide"), [Asked::Open(way)]);
        }
    }

    #[gpui_kit::test]
    fn a_piece_finished_is_played_again_whole(cx: &mut TestAppContext) {
        for piano in [true, false] {
            let passed = [("1-4", 8), ("5-8", 8), ("1-8", 8)];
            let runs = [(50, 2_000, 1), (75, 3_500, 2), (100, 12_345, 3)];
            let mut shown = page(EIGHT_BARS, &passed, &runs, piano, cx);
            shown.says_the_piano(piano);
            shown.says(match piano {
                true => &[
                    "You learned every part. Play the whole piece, at full speed.",
                    "Play it again",
                    "Best scores, both hands: 2\u{202f}000 half speed 3\u{202f}500 75 % speed \
                     12\u{202f}345 full speed",
                ],
                false => &[
                    "You learned every part. Listen to the whole piece, at full speed.",
                    "Listen to it",
                ],
            });
            shown.says(&[
                "Whole piece at half speed, earned",
                "75 % speed, earned",
                "Full speed, without the falling notes, earned",
            ]);
            let way = if piano { Way::Guide } else { Way::HearNext };
            assert_eq!(shown.click("piece-guide"), [Asked::Open(way)]);
        }
    }

    /// As the window comes back to it from the play screen (`Screens::leave_play`).
    #[gpui_kit::test]
    fn a_star_saved_after_the_piece_was_left_is_shown(cx: &mut TestAppContext) {
        let mut shown = page(EIGHT_BARS, &[], &[], true, cx);
        let id = shown.world.library().list()[0].id.clone();
        let (writing, over) = async_channel::bounded::<()>(1);
        let page = shown.page.clone();
        shown.cx.update(|window, cx| {
            page.update(cx, |page, cx| page.enter(window, cx));
        });
        shown
            .shelf
            .update(shown.cx, |shelf, cx| shelf.refresh_after(vec![over], cx));
        shown.settle();
        shown.says(&["Whole piece at half speed"]);
        let kept = run((50, 2_000, 1));
        shown.world.store().record(&id, kept).unwrap();
        drop(writing);
        shown.settle();
        shown.says(&["Whole piece at half speed, earned"]);
    }

    #[gpui_kit::test]
    fn each_hand_and_listening_open_their_own_way(cx: &mut TestAppContext) {
        let mut shown = page(EIGHT_BARS, &[], &[], true, cx);
        for (id, way) in [
            ("piece-right", Way::Play(Playing::Right)),
            ("piece-left", Way::Play(Playing::Left)),
            ("piece-both", Way::Play(Playing::Both)),
            ("piece-listen", Way::Hear(None)),
        ] {
            assert_eq!(shown.click(id), [Asked::Open(way)], "{id}");
        }
        shown.plugged.set(false);
        shown.settle();
        shown.says(&["Listen to the right hand"]);
        for (id, way) in [
            ("piece-right", Way::Hear(Some(Hand::Right))),
            ("piece-left", Way::Hear(Some(Hand::Left))),
            ("piece-both", Way::Hear(None)),
        ] {
            assert_eq!(shown.click(id), [Asked::Open(way)], "{id}");
        }
        // The page changes as soon as a piano is found.
        shown.plugged.set(true);
        shown.settle();
        shown.says(&["Start with the right hand"]);
    }

    #[gpui_kit::test]
    fn the_button_at_the_top_and_escape_go_back(cx: &mut TestAppContext) {
        let mut shown = page(EIGHT_BARS, &[], &[], true, cx);
        assert_eq!(shown.click("piece-back"), [Asked::Back]);
        shown.cx.simulate_keystrokes("escape");
        shown.cx.run_until_parked();
        assert_eq!(*shown.asked.borrow(), [Asked::Back]);
    }

    #[gpui_kit::test]
    fn the_last_control_is_scrolled_to_and_clicked(cx: &mut TestAppContext) {
        for piano in [true, false] {
            let mut shown = page(SIX_PARTS, &[], &[], piano, cx);
            for (width, height) in SIZES {
                shown.cx.simulate_resize(size(px(width), px(height)));
                shown.settle();
                shown.turn(100_000.);
                // Every way in is there without a scroll.
                for id in ["piece-guide", "piece-right", "piece-left", "piece-both"] {
                    assert!(shown.sees(id), "{id} at {width} by {height}");
                }
                shown.turn(-100_000.);
                assert!(shown.sees("piece-star-3"), "{width} by {height}");
                let (last, wanted) = match piano {
                    true => ("piece-listen", Asked::Open(Way::Hear(None))),
                    false => ("no-piano-connect", Asked::Piano),
                };
                assert!(shown.sees(last), "{last} at {width} by {height}");
                assert_eq!(shown.click(last), [wanted], "{width} by {height}");
            }
        }
    }

    #[gpui_kit::test]
    fn everything_is_within_the_window_whatever_its_width(cx: &mut TestAppContext) {
        for piano in [true, false] {
            let mut shown = page(SIX_PARTS, &[], &[(50, 80_540, 1)], piano, cx);
            for width in [1_900., 1_100., 900., 759., 480.] {
                shown.cx.simulate_resize(size(px(width), px(4_000.)));
                shown.settle();
                let there = match piano {
                    true => ["piece-best", "piece-listen"],
                    false => ["no-piano-connect", "piece-both"],
                };
                for id in [
                    "piece-back",
                    "piano-chip",
                    "piece-title",
                    "excerpt-bars",
                    "piece-guide",
                    "piece-left",
                    "piece-star-3",
                ]
                .into_iter()
                .chain(there)
                {
                    assert!(shown.sees(id), "{id} at {width}");
                }
            }
        }
    }

    #[test]
    fn a_piece_for_one_hand_offers_no_other() {
        let ids = |hands, piano| {
            let all = choices(hands, piano).into_iter();
            all.map(|choice| choice.id).collect::<Vec<_>>()
        };
        assert_eq!(ids([true, false], true), ["piece-right", "piece-listen"]);
        assert_eq!(ids([false, true], false), ["piece-left"]);
        assert_eq!(ids([true, true], false).len(), 3);
    }

    #[test]
    fn what_is_not_known_yet_is_not_said() {
        let known = Known {
            composer: Some("A. Writer"),
            own_first: true,
            ..Known::default()
        };
        let words = said(known, true);
        assert_eq!(words.by, "A. Writer \u{b7} your hands stay in one place");
        assert_eq!(words.button, "Start with the right hand");
        assert_eq!(said(Known::default(), false).by, "");
    }

    #[test]
    fn the_best_scores_are_told_by_speed() {
        let words = |best: &[(u32, u64)]| best_words(&BTreeMap::from_iter(best.to_vec()), true);
        let pair = |a: &str, b: &str| (a.to_owned(), b.to_owned());
        assert_eq!(
            words(&[(75, 900)]),
            [pair("Best score: 900", "both hands, 75 % speed")]
        );
        assert_eq!(
            words(&[(50, 900), (100, 800)]),
            [
                pair("Best scores, both hands:", ""),
                pair("900", "half speed"),
                pair("800", "full speed"),
            ]
        );
    }
}
