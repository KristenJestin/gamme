//! The home screen, which answers one question: what do I do now? One piece and one large button: a
//! first piece for who never played, then the piece played last, at the place where it was left
//! (`learning.rs`). Under it, what a missing piano changes, the daily goal once a piece was played
//! (`goal_card.rs`, and its page, `goal_page.rs`), the pieces played last and the ways to the others.
//!
//! The lists, the imports and the downloads are a page of their own (`pieces_page.rs`); a file dropped
//! here goes there.
//!
//! When a newer build can be installed, a button at the top says so and opens its dialog
//! (`updates.rs`, `update_view.rs`); Help goes in the "⋯" menu meanwhile.

use std::path::PathBuf;

use gpui_design_system::color::mix;
use gpui_design_system::{Button, Icon, Menu, Type as _, hoverable, icon, palette, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::daily;
use crate::display::{self, Air, Display as _, Hello, surface};
use crate::doc_page::OpenPiano;
use crate::excerpt::ExcerptView;
use crate::glow::glow;
use crate::goal_card::goal_card;
use crate::goal_page::GoalPage;
use crate::icons;
use crate::learning::{self, FIRST_ID, Learning, Standing, Wanted};
use crate::library::Piece;
use crate::main_button::MainButton;
use crate::meter;
use crate::piano_here::{self, NoPiano};
use crate::piece_list::{self, YOURS};
use crate::repository::LEVELS;
use crate::run_end::star_icons;
use crate::shelf::{Fetch, Row, Shelf};
use crate::shelf_view::{LEVEL_NAMES, is_narrow};
use crate::top_bar::TopBar;
use crate::update_view;
use crate::updates::{State, Updates};

/// How many of the pieces played last are listed.
const FEW: usize = 5;

/// Under this width, the levels and the pieces have no room side by side.
const TIGHT: Pixels = px(760.);

/// The home screen asks for the settings page.
pub struct OpenSettings;

/// The home screen asks for the help page.
pub struct OpenHelp;

/// The home screen asks for the page of the pieces, at a level or not.
pub struct OpenPieces(pub Option<u8>);

/// The home screen asks for the player's own pieces.
pub struct OpenYours;

/// The home screen asks for the piece played last to go on where it stopped, without its page.
pub struct CarryOn(pub Piece);

/// Files were dropped on the home screen, to be imported.
pub struct Import(pub Vec<PathBuf>);

/// What there is to do now.
#[derive(Clone, Debug, Default, PartialEq)]
enum Now {
    /// The library is being read.
    #[default]
    Unknown,
    /// Gamme's list of pieces is, for the first time.
    Reading,
    /// It could not be, and nothing is here.
    NoList,
    /// A first piece, of a repository: here or not.
    First(Row),
    /// A piece of the library, never played.
    New(Piece),
    /// The piece played last.
    Begun(Piece),
}

/// What the page takes from the whole of the lists, which may be of thousands of pieces: looked for
/// when the shelf changes, never as the page is drawn.
#[derive(Default)]
struct Seen {
    /// At which of the shelf's changes; none before the first look.
    at: Option<usize>,
    now: Now,
    /// Whether that is the first piece whose file comes with Gamme (`learning.rs`).
    own_first: bool,
    /// How many pieces the list of the player's own has.
    yours: usize,
    /// How many pieces the list of each level has.
    levels: [usize; LEVELS as usize],
}

impl Seen {
    fn of(shelf: &Shelf) -> Self {
        let now = now(shelf);
        let (lists, _) = piece_list::places(shelf);
        Self {
            at: Some(shelf.changes()),
            own_first: matches!(&now, Now::First(row) if is_own_first(shelf, row)),
            now,
            yours: lists[YOURS].len(),
            levels: std::array::from_fn(|at| lists[at].len()),
        }
    }
}

/// Whether `row` is the piece whose file comes with Gamme.
fn is_own_first(shelf: &Shelf, row: &Row) -> bool {
    let (repository, key) = &row.place;
    shelf.source(repository).is_some_and(|source| {
        let mut entries = source.entries().iter();
        entries.any(|entry| entry.key == *key && learning::is_first(&entry.sha256))
    })
}

/// What the page says of it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Said {
    title: String,
    line: String,
    /// Whose the piece is, and where the player stands in it.
    by: String,
    button: &'static str,
    /// Under the button.
    why: Option<String>,
}

pub struct Home {
    shelf: Entity<Shelf>,
    seen: Seen,
    learning: Entity<Learning>,
    bars: Entity<ExcerptView>,
    /// Whether another page is shown: nothing is read for this one.
    away: bool,
    updates: Entity<Updates>,
    /// Whether the dialog of the update is open: a click on its button opens it.
    update_open: bool,
    /// The "⋯" at the top, where Help is while an update is offered.
    more: Entity<Menu>,
    goal: GoalPage,
}

impl EventEmitter<OpenSettings> for Home {}
impl EventEmitter<OpenPiano> for Home {}
impl EventEmitter<OpenHelp> for Home {}
impl EventEmitter<OpenPieces> for Home {}
impl EventEmitter<OpenYours> for Home {}
impl EventEmitter<Import> for Home {}
impl EventEmitter<CarryOn> for Home {}

/// What is done now, by what the shelf holds.
fn now(shelf: &Shelf) -> Now {
    if !shelf.loaded {
        return Now::Unknown;
    }
    let last = shelf.pieces.first();
    if let Some(last) = last.filter(|piece| piece.last_played.is_some()) {
        return Now::Begun(last.clone());
    }
    match (shelf.first_to_open(), last) {
        (Some(first), _) => Now::First(first),
        (None, Some(piece)) => Now::New(piece.clone()),
        (None, None) if shelf.no_list() || shelf.library().is_none() => Now::NoList,
        (None, None) => Now::Reading,
    }
}

/// "Carl Czerny · 2 of 6 parts learned".
fn by(composer: Option<&str>, more: Option<String>) -> String {
    let parts = composer.map(str::to_owned).into_iter().chain(more);
    parts.collect::<Vec<_>>().join(" \u{b7} ")
}

/// "2 of 6 parts learned", "6 parts to learn".
fn parts(standing: &Standing) -> String {
    let Standing { learnt, parts, .. } = standing;
    match (learnt, parts) {
        (0, 1) => "1 part to learn".to_owned(),
        (0, _) => format!("{parts} parts to learn"),
        _ => format!("{learnt} of {parts} parts learned"),
    }
}

/// What is said to who never played.
fn first(composer: Option<&str>, own: bool, level: Option<u8>, piano: bool) -> Said {
    let asks = level.map(|level| LEVEL_NAMES[usize::from(level.clamp(1, LEVELS)) - 1].1);
    Said {
        title: format!("{} your first piece", if piano { "Play" } else { "Hear" }),
        line: match piano {
            true => "A few notes at a time. The music waits until you find each one.",
            false => {
                "Watch which keys are played. When your piano is connected, play them yourself."
            }
        }
        .to_owned(),
        // Checked on its notes.
        by: by(
            composer,
            own.then(|| "your hands stay in one place".to_owned()),
        ),
        button: if piano {
            "Start here"
        } else {
            "Start by listening"
        },
        why: match (piano, own) {
            (false, _) => {
                Some("No piano needed for this. Nothing is marked right or wrong.".to_owned())
            }
            (true, true) => Some("Short and slow, for a very first time at the piano.".to_owned()),
            (true, false) => asks.map(str::to_owned),
        },
    }
}

/// What is said of the piece played last: `standing` in it, none while it is not known, or when it
/// cannot be (`known`); `again` on another day than it was played.
fn begun(
    piece: &Piece,
    standing: Option<&Standing>,
    known: bool,
    piano: bool,
    again: bool,
) -> Said {
    let learnt = standing.is_some_and(|standing| standing.next.is_none());
    let next = standing.and_then(|standing| standing.next.as_ref());
    Said {
        title: match (again, learnt) {
            (true, _) => "Good to see you again",
            (false, true) => "You know this piece",
            (false, false) => "Carry on where you stopped",
        }
        .to_owned(),
        line: match (next, piano) {
            (Some(next), true) => {
                format!("Next: {} of {}, {}.", next.hands, next.bars, next.how)
            }
            (Some(next), false) => format!("Next: listen from {}.", next.from),
            (None, true) if learnt => "Play it again, or find a new one below.".to_owned(),
            (None, false) if learnt => "Listen to it again, or find a new one below.".to_owned(),
            (None, _) if known => "Gamme kept your place.".to_owned(),
            // Its room, until it is known.
            (None, _) => "\u{a0}".to_owned(),
        },
        by: by(piece.composer.as_deref(), standing.map(parts)),
        button: match (piano, learnt) {
            (false, _) => "Listen to it",
            (true, true) => "Play it again",
            (true, false) => "Carry on",
        },
        why: (!piano)
            .then(|| "Connect your piano to go on learning. What you learned is kept.".to_owned()),
    }
}

/// What a piece of the list says of what was done of it, under its stars.
fn done(piece: &Piece, stars: u8, standing: Option<&Standing>) -> String {
    match (stars, standing) {
        (0, _) if piece.last_played.is_none() => "Not played yet".to_owned(),
        (0, Some(standing)) if standing.learnt == 0 => "Just begun".to_owned(),
        (0, Some(standing)) => parts(standing),
        (0, None) => "Begun".to_owned(),
        (1, _) => "Whole piece, at half speed".to_owned(),
        (2, _) => "Whole piece, at 75 % speed".to_owned(),
        _ => "Whole piece, at full speed".to_owned(),
    }
}

impl Home {
    pub fn new(shelf: Entity<Shelf>, updates: Entity<Updates>, cx: &mut Context<Self>) -> Self {
        cx.observe(&updates, |_, _, cx| cx.notify()).detach();
        if let Some(daily) = daily::current(cx) {
            cx.observe(&daily, |_, _, cx| cx.notify()).detach();
        }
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
        let this = cx.entity().downgrade();
        let more = cx.new(|cx| {
            Menu::new("home-more", "More", cx).entry(
                "home-more-help",
                "Help",
                Some(icons::HELP),
                move |_, cx| {
                    this.update(cx, |_, cx| cx.emit(OpenHelp)).ok();
                },
            )
        });
        let mut home = Self {
            shelf,
            seen: Seen::default(),
            learning,
            bars: cx.new(|_| ExcerptView::default()),
            away: false,
            updates,
            update_open: false,
            more,
            goal: GoalPage::default(),
        };
        home.look_inside(true, cx);
        home.look(cx);
        home
    }

    /// What another window does of the pieces is followed only while the page is shown
    /// ([`Shelf::look_inside`]).
    fn look_inside(&self, shown: bool, cx: &mut Context<Self>) {
        self.shelf.update(cx, |shelf, _| shelf.look_inside(shown));
    }

    /// Another page takes its place, whose work is alone: the dialog of the update does not come back by
    /// itself.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.update_open = false;
        self.away = true;
        self.look_inside(false, cx);
        self.learning.update(cx, |learning, _| learning.rest());
    }

    /// It is shown again.
    pub fn enter(&mut self, cx: &mut Context<Self>) {
        self.away = false;
        self.look_inside(true, cx);
        self.look(cx);
        cx.notify();
    }

    /// Looks at the shelf again, and has the pieces shown read: where the player stands in each.
    fn look(&mut self, cx: &mut Context<Self>) {
        if self.away {
            return;
        }
        let shelf = self.shelf.read(cx);
        if self.seen.at != Some(shelf.changes()) {
            self.seen = Seen::of(shelf);
        }
        let now = &self.seen.now;
        let library = shelf.library();
        let here = |piece: &Piece, bars| Some(Wanted::piece(library?, piece, bars));
        let main = match now {
            Now::Begun(piece) | Now::New(piece) => here(piece, true),
            Now::First(_) if self.seen.own_first => Some(Wanted::first()),
            _ => None,
        };
        // The others say how far they are, unless their stars do.
        let tells = |piece: &&Piece| {
            let starred = shelf.glances.get(&piece.id).is_some_and(|it| it.stars > 0);
            let asked = matches!(now, Now::Begun(main) if main.id == piece.id);
            piece.last_played.is_some() && !starred && !asked
        };
        let others = shelf.pieces.iter().take(FEW).filter(tells);
        let others = others.filter_map(|piece| here(piece, false));
        let wanted: Vec<_> = main.into_iter().chain(others).collect();
        let store = shelf.store().cloned();
        self.learning
            .update(cx, |learning, cx| learning.show(wanted, store, cx));
    }

    /// The ways to the other pages, and whether a piano is connected.
    fn top(&self, narrow: bool, cx: &mut Context<Self>) -> TopBar {
        let this = cx.entity().downgrade();
        let mut top = TopBar::default().children(piano_here::chip(
            narrow,
            move |_, cx| {
                this.update(cx, |_, cx| cx.emit(OpenPiano)).ok();
            },
            cx,
        ));
        let settings = Button::quiet("home-settings", "Settings")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenSettings)));
        // Left of Settings: the button of the update while there is something to install, or Help.
        let Some(label) = self.updates.read(cx).button() else {
            let help = Button::quiet("home-help", "Help")
                .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenHelp)));
            return top.child(help).child(settings);
        };
        let glyph = match self.updates.read(cx).state() {
            State::Ready { .. } => Icon::Check,
            _ => icons::UPDATE,
        };
        let update = Button::secondary("home-update", label)
            .leading(glyph)
            .on_click(cx.listener(|this, _, _, cx| {
                this.update_open = true;
                cx.notify();
            }));
        top = top.child(update).child(settings);
        top.child(self.more.clone())
    }

    /// The piece and its button.
    fn hero(
        &self,
        title: String,
        said: &Said,
        button: MainButton,
        room: Option<(f32, f32)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let (p, air) = (palette(cx), Air::of(window));
        let light = glow("home-glow", px(27.), window, cx);
        let by = (!said.by.is_empty()).then(|| {
            div()
                .id("home-by")
                .aria_label(said.by.clone())
                .mt(space::XS)
                .text_color(p.mute)
                .child(said.by.clone())
                .test_support()
        });
        let why = said.why.clone().map(|why| {
            div()
                .id("home-why")
                .aria_label(why.clone())
                .mt(px(air.pick([9., 14., 14., 14.])))
                .face(display::Face(14., 21.))
                .text_color(p.mute)
                .child(why)
                .test_support()
        });
        div()
            .id("home-hero")
            .relative()
            .w_full()
            .mt(px(air.pick([12., 18., 30., 30.])))
            .px(px(air.pick([28., 36., 48., 48.])))
            .pt(px(air.pick([16., 22., 34., 34.])))
            .pb(px(air.pick([18., 24., 36., 36.])))
            .rounded(px(28.))
            .bg(surface(&p))
            .border_1()
            .border_color(p.line)
            .face(display::BODY)
            .text_color(p.text)
            .text_center()
            .child(light)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .id("home-piece")
                            .aria_label(title.clone())
                            .max_w_full()
                            .face(display::title(air))
                            .semibold()
                            .child(title)
                            .test_support(),
                    )
                    .children(by)
                    .child(
                        div()
                            .w_full()
                            .mt(px(air.pick([8., 10., 20., 20.])))
                            .mb(px(air.pick([10., 16., 24., 24.])))
                            .when(room.is_some(), |div| div.child(self.bars.clone())),
                    )
                    .child(button)
                    .children(why),
            )
            .test_support()
    }

    /// A title of the page, and what goes at the end of its line.
    fn section(
        id: &'static str,
        title: String,
        end: Option<AnyElement>,
        content: impl IntoElement,
        cx: &App,
    ) -> AnyElement {
        div()
            .id(id)
            .w_full()
            .mt(space::XXXL)
            .child(
                div()
                    .mb(px(14.))
                    .flex()
                    .flex_wrap()
                    .items_baseline()
                    .gap(space::MD)
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.))
                            .face(display::SECTION)
                            .semibold()
                            .text_color(palette(cx).text)
                            .child(title),
                    )
                    .children(end),
            )
            .child(content)
            .test_support()
            .into_any_element()
    }

    /// The pieces played last, and the way to all of them when there are more than one.
    fn pieces(&self, tight: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = palette(cx);
        let shelf = self.shelf.read(cx);
        let count = shelf.pieces.len();
        if count == 0 {
            return None;
        }
        let cell = |id: String, title: String, line: Option<String>, end: Option<Div>| {
            let named = title.clone();
            div()
                .id(SharedString::from(id))
                .aria_label(named)
                .flex()
                .items_center()
                .gap(space::LG)
                .min_h(px(68.))
                .px(px(22.))
                .py(space::MD)
                .cursor_pointer()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(div().medium().truncate().child(title))
                        .children(line.map(|line| {
                            div()
                                .face(display::SMALL)
                                .text_color(p.mute)
                                .truncate()
                                .child(line)
                        })),
                )
                .children(end)
                .child(icon(Icon::Next).size(px(18.)).text_color(p.faint))
        };
        let mut cells: Vec<Stateful<Div>> = Vec::new();
        for piece in shelf.pieces.iter().take(FEW) {
            let stars = shelf
                .glances
                .get(&piece.id)
                .map_or(0, |glance| glance.stars);
            let standing = self.learning.read(cx).standing(&piece.id);
            let done = done(piece, stars, standing);
            let end = div()
                .id(SharedString::from(format!("home-piece-{}-done", piece.id)))
                .aria_label(done.clone())
                .flex()
                .flex_col()
                .items_end()
                .gap(space::XS)
                .when(stars > 0, |end| {
                    end.child(div().flex().gap(px(3.)).children(star_icons(stars, cx)))
                })
                .child(done)
                .test_support();
            let end = div()
                .flex_none()
                .face(display::SMALL)
                .text_color(p.mute)
                .child(end);
            let (shelf, id) = (self.shelf.clone(), piece.id.clone());
            let row = cell(
                format!("home-piece-{id}"),
                piece.title.clone(),
                piece.composer.clone(),
                Some(end),
            );
            cells.push(row.on_click(move |_, _, cx| {
                shelf.update(cx, |shelf, cx| shelf.play(&id, cx));
            }));
        }
        let shown = cells.len();
        let columns = if tight || shown == 1 { 1 } else { 2 };
        // Those of the list it opens: none when every piece is only kept for offline.
        let yours = self.seen.yours;
        if yours > 0 {
            let all = cell(
                "home-all".to_owned(),
                "All your pieces".to_owned(),
                Some(format!("{yours}, the last played first")),
                None,
            );
            let all = all
                .aria_label(format!("All your pieces, {yours}"))
                .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenYours)));
            // Alone on its line, it takes all of it.
            cells.push(all.when(shown.is_multiple_of(columns), |all| {
                all.col_span(columns as u16)
            }));
        }
        let cells = cells.into_iter().enumerate().map(|(at, cell)| {
            let cell = cell
                .border_color(p.line)
                .when(at >= columns, |cell| cell.border_t_1())
                .when(at % columns > 0, |cell| cell.border_l_1());
            hoverable(cell, move |cell, hover| cell.bg(p.hover.opacity(hover)))
        });
        let list = div()
            .grid()
            .grid_cols(columns as u16)
            .rounded(px(18.))
            .overflow_hidden()
            .bg(surface(&p))
            .border_1()
            .border_color(p.line)
            .face(display::BODY)
            .text_color(p.text)
            .children(cells);
        let title = "Your pieces".to_owned();
        Some(Self::section("home-pieces", title, None, list, cx))
    }

    /// The levels, each a way to its pieces.
    fn levels(&self, new: bool, tight: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = palette(cx);
        let counts: Vec<(u8, usize)> = (1..=LEVELS)
            .zip(self.seen.levels)
            .filter(|(_, count)| *count > 0)
            .collect();
        let (_, each) = *counts.first()?;
        let all: usize = counts.iter().map(|(_, count)| count).sum();
        let title = match new {
            true => format!("Later, {all} pieces from easy to hard"),
            false => "Find a new piece".to_owned(),
        };
        let end = match new {
            true => {
                (counts.len() > 1 && counts.iter().all(|(_, count)| *count == each)).then(|| {
                    div()
                        .flex_none()
                        .face(display::BODY)
                        .text_color(p.faint)
                        .child(format!("{each} at each level"))
                        .into_any_element()
                })
            }
            false => Some(self.link("home-choose", "All pieces, or a file of yours", None, cx)),
        };
        let card = |(level, _): (u8, usize)| {
            let (name, asks) = LEVEL_NAMES[usize::from(level) - 1];
            let bars = (1..=LEVELS).map(|bar| {
                div()
                    .w(px(6.))
                    .h(px(4. * f32::from(bar)))
                    .rounded(px(2.))
                    .bg(if bar <= level { p.acc } else { p.line2 })
            });
            let card = div()
                .id(SharedString::from(format!("home-level-{level}")))
                .aria_label(format!("Level {level}, {name}"))
                .flex()
                .flex_col()
                .p(px(if tight { 14. } else { 18. }))
                .rounded(px(18.))
                .border_1()
                .cursor_pointer()
                .face(display::BODY)
                .text_color(p.text)
                .child(
                    div()
                        .h(px(20.))
                        .mb(px(14.))
                        .flex()
                        .items_end()
                        .gap(px(3.))
                        .children(bars),
                )
                .child(
                    div()
                        .face(display::Face(13., 22.))
                        .text_color(p.mute)
                        .child(format!("Level {level}")),
                )
                .child(div().semibold().child(name))
                .child(
                    div()
                        .mt(space::XS)
                        .face(display::Face(13., 19.))
                        .text_color(p.mute)
                        .child(asks.trim_end_matches('.')),
                )
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenPieces(Some(level)))));
            hoverable(card, move |card, hover| {
                card.bg(mix(surface(&p), p.hover, hover))
                    .border_color(mix(p.line, p.line2, hover))
            })
        };
        let columns = if tight { 2 } else { counts.len() as u16 };
        let cards: Vec<_> = counts.into_iter().map(card).collect();
        let cards = div()
            .grid()
            .grid_cols(columns)
            .gap(if tight { space::SM } else { space::MD })
            .children(cards);
        Some(Self::section("home-levels", title, end, cards, cx))
    }

    /// Words that lead to the page of the pieces.
    fn link(
        &self,
        id: &'static str,
        words: &'static str,
        level: Option<u8>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let link = div()
            .id(id)
            .aria_label(words)
            .flex_none()
            .cursor_pointer()
            .face(display::BODY)
            .medium()
            .text_color(p.mute)
            .border_b_1()
            .child(words)
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(OpenPieces(level))));
        hoverable(link, move |link, hover| {
            link.text_color(mix(p.mute, p.text, hover))
                .border_color(mix(p.line2, p.text, hover))
        })
        .into_any_element()
    }

    /// The main button of what there is to do.
    fn main(&self, now: &Now, said: &Said, piano: bool, cx: &Context<Self>) -> MainButton {
        let shelf = self.shelf.clone();
        let button = |label: &'static str| MainButton::new("home-main", label);
        match now {
            Now::First(row) => {
                let getting = matches!(
                    shelf.read(cx).fetch(&row.place),
                    Some(Fetch::Getting | Fetch::Waiting)
                );
                let place = row.place.clone();
                button(if getting {
                    "Getting it…"
                } else {
                    said.button
                })
                .disabled(getting)
                .on_click(move |_, _, cx| {
                    shelf.update(cx, |shelf, cx| match piano {
                        true => shelf.open(&place, cx),
                        false => shelf.open_to_listen(&place, cx),
                    });
                })
            }
            Now::Begun(piece) if piano => {
                let piece = piece.clone();
                button(said.button)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(CarryOn(piece.clone()))))
            }
            Now::New(piece) | Now::Begun(piece) => {
                let id = piece.id.clone();
                let standing = self.learning.read(cx).standing(&id);
                let next = standing.and_then(|standing| standing.next.as_ref());
                let at = next.map_or(0., |next| next.at);
                button(said.button).on_click(move |_, _, cx| {
                    shelf.update(cx, |shelf, cx| match piano {
                        true => shelf.play(&id, cx),
                        false => shelf.listen(&id, at, cx),
                    });
                })
            }
            _ => button("Try again").on_click(move |_, _, cx| {
                shelf.update(cx, |shelf, cx| shelf.try_again(cx));
            }),
        }
    }

    /// What the page says, by what there is to do.
    fn said(&self, now: &Now, piano: bool, cx: &App) -> Said {
        let only = |title: &str, line: &str| Said {
            title: title.to_owned(),
            line: line.to_owned(),
            ..Said::default()
        };
        match now {
            Now::Unknown => Said::default(),
            Now::Reading => only("One moment", "Gamme is getting its list of pieces."),
            Now::NoList => only(
                "Gamme needs the internet once",
                "It could not get its list of pieces. Once a piece is here, it works without it.",
            ),
            Now::First(row) => first(
                row.composer.as_deref(),
                self.seen.own_first,
                row.level,
                piano,
            ),
            Now::New(piece) => first(piece.composer.as_deref(), false, None, piano),
            Now::Begun(piece) => {
                let learning = self.learning.read(cx);
                let again = piece.last_played.is_some_and(|at| {
                    daily::current(cx).is_some_and(|daily| daily.read(cx).before_today(at))
                });
                begun(
                    piece,
                    learning.standing(&piece.id),
                    learning.is_known(&piece.id),
                    piano,
                    again,
                )
            }
        }
    }

    /// Gives the bars of what comes next to their view, and the room they take; none when there is
    /// none to show, or none to wait for.
    fn place_bars(&self, now: &Now, window: &Window, cx: &mut Context<Self>) -> Option<(f32, f32)> {
        let id = match now {
            Now::First(_) if self.seen.own_first => FIRST_ID,
            Now::New(piece) | Now::Begun(piece) if piece.kind.engraved() => piece.id.as_str(),
            _ => return None,
        };
        let learning = self.learning.read(cx);
        let bars = learning
            .standing(id)
            .and_then(|standing| standing.bars.clone());
        if bars.is_none() && learning.is_known(id) {
            return None;
        }
        let air = Air::of(window);
        let most: f32 = air.pick([480., 560., 660., 800.]);
        // The page's sides and the card's.
        let sides = 2. * (32. + air.pick([28., 36., 48., 48.]));
        let wide = f32::from(window.viewport_size().width) - sides;
        let room = (most.min(wide.max(1.)), air.pick([89., 108., 132., 160.]));
        self.bars.update(cx, |view, _| view.show(bars, room));
        Some(room)
    }
}

impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = meter::page("the home screen");
        let (p, air) = (palette(cx), Air::of(window));
        let narrow = is_narrow(window);
        let tight = window.viewport_size().width < TIGHT;
        let now = self.seen.now.clone();
        // Not known yet, one is there: nothing is said of a piano that may be found at once.
        let piano = piano_here::is_here(cx).unwrap_or(true);
        let said = self.said(&now, piano, cx);
        let new = matches!(now, Now::First(_) | Now::New(_));

        let title = match &now {
            Now::First(row) => Some(row.title.clone()),
            Now::New(piece) | Now::Begun(piece) => Some(piece.title.clone()),
            _ => None,
        };
        let button = self.main(&now, &said, piano, cx);
        let main = match title {
            Some(title) => {
                let room = self.place_bars(&now, window, cx);
                Some(
                    self.hero(title, &said, button, room, window, cx)
                        .into_any_element(),
                )
            }
            None => (now == Now::NoList && self.shelf.read(cx).library().is_some())
                .then(|| div().mt(space::XL).child(button).into_any_element()),
        };
        let level = match &now {
            Now::First(row) => row.level,
            _ => None,
        };
        let under = match now {
            Now::First(_) | Now::New(_) => Some((
                "Not this one?",
                self.link("home-choose", "Choose another first piece", level, cx),
            )),
            Now::NoList => Some((
                "A score of your own?",
                self.link("home-choose", "Open a file", None, cx),
            )),
            _ => None,
        };
        let under = under.map(|(words, link)| {
            div()
                .mt(px(18.))
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(px(5.))
                .face(display::BODY)
                .text_color(p.mute)
                .child(words)
                .child(link)
        });
        let no_piano = (!piano && now != Now::Unknown).then(|| {
            let words = match now {
                Now::Begun(_) => {
                    "Everything still plays, so you can listen and watch. Plug your piano in to go \
                     on: it is found on its own."
                }
                _ => {
                    "You can listen to every piece and watch which keys are played. To play \
                     yourself, plug your piano in: it is found on its own."
                }
            };
            let this = cx.entity().downgrade();
            let connect = move |_: &mut Window, cx: &mut App| {
                this.update(cx, |_, cx| cx.emit(OpenPiano)).ok();
            };
            div()
                .w_full()
                .mt(space::XL)
                .child(NoPiano::new(words, connect))
        });
        let mut pieces = self.shelf.read(cx).pieces.iter();
        let played = pieces.any(|piece| piece.last_played.is_some());
        let open_goal = cx.listener(|home, _: &ClickEvent, _, cx| {
            home.goal.open(cx);
            cx.notify();
        });
        let goal = goal_card(played, open_goal, cx);
        let goal_page = self.goal.draw(|home: &mut Self| &mut home.goal, cx);
        let goal = goal.map(|goal| div().w_full().mt(space::XL).child(goal));
        let pieces = self.pieces(tight, cx);
        let levels = self.levels(new, tight, cx);
        let this = cx.entity().downgrade();
        let update = update_view::dialog(
            &self.updates,
            self.update_open,
            move |_, cx| {
                this.update(cx, |home, cx| {
                    home.update_open = false;
                    cx.notify();
                })
                .ok();
            },
            cx,
        );
        let lost = update_view::lost_before(self.updates.read(cx), cx);
        let hello = (now != Now::Unknown).then(|| Hello::new(said.title, said.line));
        let top = self.top(narrow, cx);

        div()
            .id("home")
            .size_full()
            .bg(p.bg)
            .overflow_y_scroll()
            // A file dragged over the window says where it would go.
            .drag_over::<ExternalPaths>(|style, _, _, cx| style.bg(palette(cx).hover))
            .on_drop(cx.listener(|_, paths: &ExternalPaths, _, cx| {
                cx.emit(Import(paths.paths().to_vec()));
            }))
            .child(
                // As high as what it holds: held to the window, it would leave nothing to scroll.
                div()
                    .w_full()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(top)
                    .child(
                        div()
                            .w(air.column())
                            .max_w_full()
                            .px(space::XXL)
                            .pt(px(air.pick([8., 8., 28., 28.])))
                            .pb(px(56.))
                            .flex()
                            .flex_col()
                            .items_center()
                            .children(lost.map(|lost| div().w_full().mb(space::LG).child(lost)))
                            .children(hello)
                            .children(main)
                            .children(under)
                            .children(no_piano)
                            .children(goal)
                            .children(pieces)
                            .children(levels),
                    ),
            )
            .child(update)
            .children(goal_page)
            .children(drawn)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::{Cell, RefCell};
    use std::path::Path;
    use std::rc::Rc;
    use std::time::Duration;

    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        App, AppContext as _, ElementId, Entity, ScrollDelta, ScrollWheelEvent, SharedString,
        TestAppContext, VisualTestContext, Window, point, px, size,
    };

    use super::{CarryOn, Home, Now, OpenHelp, OpenPieces, OpenSettings, OpenYours};
    use crate::daily::testing::FakeClock;
    use crate::daily::{self, Daily};
    use crate::doc_page::OpenPiano;
    use crate::learning::Learning;
    use crate::library::Piece;
    use crate::piano_here::{self, PianoHere};
    use crate::piece_list::LISTED;
    use crate::progress::Run;
    use crate::repositories::testing::{ADDRESS, World, score};
    use crate::repositories::{Leaving, OWN};
    use crate::repository::{LEVELS, LIST};
    use crate::shelf::{Listen, Play, Shelf};
    use crate::theme;
    use crate::update::testing::Fake;
    use crate::updates::Updates;
    use crate::web::Cancel;

    /// The sizes a page is tried at.
    const SIZES: [(f32, f32); 3] = [(1_100., 700.), (1_100., 560.), (900., 560.)];

    /// When the days of the tests start, 2026-03-02 at 18:00 UTC, in seconds since the epoch.
    const TODAY: u64 = 1_772_474_400;
    const DAY: u64 = 24 * 3_600;

    /// Gamme's own first piece, as its repository publishes it.
    fn czerny() -> Vec<u8> {
        std::fs::read(file()).unwrap()
    }

    fn file() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("pieces/scores/czerny-recreation-1.mxl")
    }

    /// What the page asked for, in words.
    type Asked = Rc<RefCell<Vec<String>>>;

    struct Shown<'a> {
        home: Entity<Home>,
        shelf: Entity<Shelf>,
        updates: Entity<Updates>,
        asked: Asked,
        plugged: Rc<Cell<bool>>,
        cx: &'a mut VisualTestContext,
    }

    /// Gamme publishes twelve pieces at each level, the first its own first one.
    fn publish(world: &World) {
        let keys: Vec<_> = (0..12 * usize::from(LEVELS))
            .map(|at| at.to_string())
            .collect();
        let mut scores: Vec<_> = keys.iter().map(|key| score(key)).collect();
        scores[0] = czerny();
        let pieces: Vec<_> = keys
            .iter()
            .zip(&scores)
            .map(|(key, bytes)| (key.as_str(), bytes.as_slice()))
            .collect();
        world.publish(OWN, &pieces);
        let url = format!("{OWN}{LIST}");
        let list = world.web.files.lock().unwrap()[&url].clone().unwrap();
        let mut list: serde_json::Value = serde_json::from_slice(&list).unwrap();
        let pieces = list["pieces"].as_array_mut().unwrap();
        for (at, piece) in pieces.iter_mut().enumerate() {
            piece["level"] = (at / 12 + 1).into();
        }
        // It comes in an archive, as its name says.
        pieces[0]["file"] = "scores/0.mxl".into();
        world.give(&format!("{OWN}scores/0.mxl"), Ok(czerny()));
        world.give(&url, Ok(list.to_string().into_bytes()));
    }

    /// The library has the first piece, played at `at`: two of its parts are learnt, and one hand of
    /// the third.
    fn begin(world: &World, at: u64) -> Piece {
        let piece = world.library().import(&file()).unwrap();
        world.library().mark_played(&piece.id, at).unwrap();
        for (passage, steps) in [("1-4", 8), ("5-8", 8), ("9-12", 1)] {
            for step in 0..steps {
                world.store().pass_step(&piece.id, passage, step).unwrap();
            }
        }
        piece
    }

    /// The days of the window opened next, a goal set or not.
    fn days(world: &World, goal: u32, cx: &mut TestAppContext) -> (Entity<Daily>, FakeClock) {
        let (store, clock) = (world.store().clone(), FakeClock::at(18));
        let given = clock.clock();
        let daily = cx.new(|cx| Daily::new(Some(store), given, || true, cx));
        cx.run_until_parked();
        cx.update(|cx| daily::share(daily.clone(), cx));
        if goal > 0 {
            daily.update(cx, |daily, cx| daily.set_goal(goal, cx));
            cx.run_until_parked();
        }
        (daily, clock)
    }

    /// Plays for `minutes` of the day.
    fn play(daily: &Entity<Daily>, clock: &FakeClock, minutes: u64, cx: &mut TestAppContext) {
        for _ in 0..minutes * 6 {
            daily.update(cx, |daily, _| daily.key());
            clock.pass(10);
        }
        daily.update(cx, |daily, cx| daily.leave(cx));
        cx.run_until_parked();
    }

    /// The home screen, with a piano or not.
    fn home<'a>(
        world: &World,
        piano: bool,
        fake: Option<&Fake>,
        cx: &'a mut TestAppContext,
    ) -> Shown<'a> {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let plugged = Rc::new(Cell::new(piano));
        let heard = plugged.clone();
        let here = cx.new(|cx| PianoHere::new(move || heard.get(), cx));
        cx.update(|cx| piano_here::share(here, cx));
        let (library, store) = (world.library().clone(), world.store().clone());
        let repositories = world.repositories.clone();
        let shelf = cx.new(|cx| Shelf::with(Some(library), Some(repositories), Some(store), cx));
        let (here, config) = (fake.map(Fake::here), fake.map(Fake::config));
        let updates = cx.new(|cx| Updates::new(here, config, false, cx));
        let (of, with) = (shelf.clone(), updates.clone());
        let (home, cx) = cx.add_window_view(|_, cx| Home::new(of, with, cx));
        cx.simulate_resize(size(px(1_100.), px(2_400.)));
        let asked = Asked::default();
        cx.update(|_, cx| {
            let say = |asked: &Asked, words: String| asked.borrow_mut().push(words);
            let to = asked.clone();
            cx.subscribe(&shelf, move |_, Play(piece), _| {
                say(&to, format!("play {}", piece.title));
            })
            .detach();
            let to = asked.clone();
            cx.subscribe(&shelf, move |_, Listen(piece, at), _| {
                let from = if *at > 0. { "its place" } else { "its start" };
                say(&to, format!("listen to {} from {from}", piece.title));
            })
            .detach();
            let to = asked.clone();
            cx.subscribe(&home, move |_, CarryOn(piece), _| {
                say(&to, format!("carry on with {}", piece.title));
            })
            .detach();
            let to = asked.clone();
            cx.subscribe(&home, move |_, OpenPieces(level), _| {
                say(&to, format!("pieces {level:?}"));
            })
            .detach();
            let to = asked.clone();
            cx.subscribe(&home, move |_, _: &OpenYours, _| {
                say(&to, "yours".to_owned())
            })
            .detach();
            let to = asked.clone();
            cx.subscribe(&home, move |_, _: &OpenHelp, _| say(&to, "help".to_owned()))
                .detach();
            let to = asked.clone();
            cx.subscribe(&home, move |_, _: &OpenSettings, _| {
                say(&to, "settings".to_owned());
            })
            .detach();
            let to = asked.clone();
            cx.subscribe(&home, move |_, _: &OpenPiano, _| {
                say(&to, "piano".to_owned())
            })
            .detach();
        });
        let mut shown = Shown {
            home,
            shelf,
            updates,
            asked,
            plugged,
            cx,
        };
        shown.settle();
        shown
    }

    impl Shown<'_> {
        /// Lets the piano be known, the pieces be read and what fades in be there.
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

        fn says(&mut self, words: &str) -> bool {
            self.cx.run_until_parked();
            self.cx
                .update(|window, _| !window.find_all_by_label(words).is_empty())
        }

        fn click(&mut self, id: impl Into<ElementId>) {
            self.cx.update(|window, cx| window.click(id, cx));
            self.cx.run_until_parked();
        }

        /// What was asked since the last time.
        fn asked(&mut self) -> Vec<String> {
            self.cx.run_until_parked();
            std::mem::take(&mut *self.asked.borrow_mut())
        }

        fn resize(&mut self, (width, height): (f32, f32)) {
            self.cx.simulate_resize(size(px(width), px(height)));
            self.settle();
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

        /// Everything the page says is there.
        #[track_caller]
        fn says_all(&mut self, words: &[&str]) {
            for words in words {
                assert!(self.says(words), "it does not say: {words}");
            }
        }

        /// What a piano, or none, changes on every page.
        #[track_caller]
        fn says_the_piano(&mut self, piano: bool) {
            assert_eq!(self.says("Piano connected"), piano);
            assert_eq!(self.has("no-piano"), !piano);
            if !piano {
                self.click("no-piano-connect");
                self.click("piano-chip");
                assert_eq!(self.asked(), ["piano", "piano"]);
            }
        }
    }

    #[gpui_kit::test]
    fn an_empty_library_has_one_piece_and_one_button(cx: &mut TestAppContext) {
        for piano in [true, false] {
            let world = World::new();
            publish(&world);
            days(&world, 0, cx);
            let mut shown = home(&world, piano, None, cx);
            shown.says_the_piano(piano);
            shown.says_all(&["Study 0", "A. Writer \u{b7} your hands stay in one place"]);
            shown.says_all(match piano {
                true => &[
                    "Play your first piece",
                    "Start here",
                    "Short and slow, for a very first time at the piano.",
                ],
                false => &[
                    "Hear your first piece",
                    "Start by listening",
                    "No piano needed for this. Nothing is marked right or wrong.",
                ],
            });
            // Its bars, before it is downloaded.
            assert!(shown.has("excerpt-bars"));
            // No goal before the first practice, and no list of nothing.
            for not_yet in ["goal-offer", "goal-card", "home-pieces"] {
                assert!(!shown.has(not_yet), "{not_yet}");
            }
            shown.click("home-choose");
            assert_eq!(shown.asked(), ["pieces Some(1)"]);
            shown.click("home-main");
            let wanted = match piano {
                true => "play Study 0",
                false => "listen to Study 0 from its start",
            };
            assert_eq!(shown.asked(), [wanted]);
        }
    }

    #[gpui_kit::test]
    fn the_way_to_the_players_pieces_is_there_once_one_is_his(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        // Two of them kept for offline, never played.
        let own = world.repositories.list().remove(0);
        let own = world
            .repositories
            .refresh(&own, &Cancel::default())
            .unwrap();
        world.all(&own);
        let kept = world.library().list();
        assert!(kept.len() > 1);
        let mut shown = home(&world, true, None, cx);
        assert!(shown.has("home-pieces") && !shown.has("home-all"));

        world
            .library()
            .mark_played(&kept[0].id, 1_700_000_000)
            .unwrap();
        shown.shelf.update(shown.cx, |shelf, cx| shelf.refresh(cx));
        assert!(shown.has("home-all") && shown.says("All your pieces, 1"));
    }

    #[gpui_kit::test]
    fn the_counts_follow_the_shelf(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        begin(&world, TODAY - 60);
        world.publish(ADDRESS, &[("e", &score("e"))]);
        let found = world.repositories.check(ADDRESS, &Cancel::default());
        let mut shown = home(&world, true, None, cx);
        let own = shown
            .shelf
            .read_with(shown.cx, |shelf, _| shelf.sources[0].id.clone());
        let mut seen = Vec::new();
        let mut look = |shown: &mut Shown, after: &'static str| {
            let yours = (0..9).find(|yours| shown.says(&format!("All your pieces, {yours}")));
            let levels = shown.home.read_with(shown.cx, |home, _| home.seen.levels);
            seen.push((after, yours, levels.iter().sum::<usize>()));
        };
        let import = |shown: &mut Shown, name: &str| {
            let file = world.home.path().join(format!("{name}.musicxml"));
            std::fs::write(&file, score(name)).unwrap();
            let piece = world.library().import(&file).unwrap();
            shown.shelf.update(shown.cx, |shelf, cx| shelf.refresh(cx));
            piece.id
        };
        let remove = |shown: &mut Shown, id: &str| {
            shown
                .shelf
                .update(shown.cx, |shelf, cx| shelf.remove_piece(id, cx));
        };
        let titled = |title: &str| {
            let mut pieces = world.library().list().into_iter();
            pieces.find(|piece| piece.title == title).unwrap().id
        };
        look(&mut shown, "at first");

        let mine = import(&mut shown, "mine");
        look(&mut shown, "a file added");
        remove(&mut shown, &mine);
        look(&mut shown, "it is removed");

        shown.shelf.update(shown.cx, |shelf, cx| {
            shelf.download(&(own, "1".to_owned()), false, cx);
        });
        look(&mut shown, "one downloaded");
        let library = world.library();
        library.mark_played(&titled("Study 1"), TODAY).unwrap();
        shown.shelf.update(shown.cx, |shelf, cx| shelf.refresh(cx));
        look(&mut shown, "it is played");

        shown.shelf.update(shown.cx, |shelf, cx| {
            shelf.add(found.unwrap(), |_, _| {}, cx);
        });
        look(&mut shown, "a list added");
        let added = shown.shelf.read_with(shown.cx, |shelf, _| {
            let added = shelf.sources.iter().find(|source| !source.own());
            added.unwrap().id.clone()
        });
        shown.shelf.update(shown.cx, |shelf, cx| {
            shelf.download(&(added.clone(), "e".to_owned()), false, cx);
        });
        shown.cx.run_until_parked();
        let begun = titled("Study e");
        world.store().pass_step(&begun, "1-4", 0).unwrap();
        remove(&mut shown, &begun);
        look(&mut shown, "its piece begun, then removed");
        world.publish(ADDRESS, &[("f", &score("f")), ("g", &score("g"))]);
        shown.shelf.update(shown.cx, |shelf, cx| {
            shelf.read_list(&added, false, cx);
        });
        look(&mut shown, "the list has others instead");
        shown.shelf.update(shown.cx, |shelf, cx| {
            shelf.remove_source(&added, Leaving::All, cx);
        });
        look(&mut shown, "the list is removed");

        shown.home.update(shown.cx, |home, cx| home.leave(cx));
        import(&mut shown, "other");
        shown.cx.run_until_parked();
        shown.home.update(shown.cx, |home, cx| home.enter(cx));
        look(&mut shown, "a file added from another page");

        let wanted = [
            ("at first", Some(1), 60),
            ("a file added", Some(2), 60),
            ("it is removed", Some(1), 60),
            ("one downloaded", Some(1), 60),
            ("it is played", Some(2), 60),
            ("a list added", Some(2), 61),
            ("its piece begun, then removed", Some(3), 61),
            ("the list has others instead", Some(2), 62),
            ("the list is removed", Some(2), 60),
            ("a file added from another page", Some(3), 60),
        ];
        assert_eq!(seen, wanted, "a count is out of date");
    }

    #[gpui_kit::test]
    fn the_first_piece_begun_from_another_list_comes_back_with_what_was_learned(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        world.publish(OWN, &[("1", &score("1"))]);
        world.publish(ADDRESS, &[("1", &score("1"))]);
        world.all(&world.add());
        let begun = world.library().list().remove(0).id;
        world.store().pass_step(&begun, "1-4", 0).unwrap();
        world.library().remove(&begun).unwrap();
        let mut shown = home(&world, true, None, cx);
        shown.click("home-main");
        assert_eq!(shown.asked(), ["play Study 1"]);
        let ids: Vec<_> = world.library().list().into_iter().map(|it| it.id).collect();
        assert_eq!(ids, [begun], "it came without what was learned");
    }

    #[gpui_kit::test]
    fn a_file_in_two_lists_is_counted_once(cx: &mut TestAppContext) {
        let world = World::new();
        world.publish(OWN, &[("1", &score("1")), ("2", &score("2"))]);
        world.publish(ADDRESS, &[("1", &score("1")), ("3", &score("3"))]);
        world.add();
        let shown = home(&world, true, None, cx);
        let levels = shown.home.read_with(shown.cx, |home, _| home.seen.levels);
        assert_eq!(levels, [3, 0, 0, 0, 0], "counted twice");
    }

    #[gpui_kit::test]
    fn the_pieces_are_not_listed_again_at_each_draw(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        begin(&world, TODAY - 60);
        let mut shown = home(&world, true, None, cx);
        assert!(shown.says("All your pieces, 1"));
        LISTED.set(0);
        // Each turn draws the page.
        shown.settle();
        assert_eq!(LISTED.get(), 0, "listed by a draw");
    }

    #[gpui_kit::test]
    fn the_pieces_are_not_listed_again_when_a_download_only_goes_on(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        begin(&world, TODAY - 60);
        let mut shown = home(&world, true, None, cx);
        assert!(LISTED.get() > 0);
        LISTED.set(0);
        // As a step of a download does: no piece and no list is another.
        shown.shelf.update(shown.cx, |_, cx| cx.notify());
        shown.settle();
        assert_eq!(LISTED.get(), 0, "listed with nothing changed");
    }

    #[gpui_kit::test]
    fn one_piece_begun_goes_on_where_it_stopped(cx: &mut TestAppContext) {
        for piano in [true, false] {
            let world = World::new();
            publish(&world);
            let piece = begin(&world, TODAY - 60);
            days(&world, 0, cx);
            let mut shown = home(&world, piano, None, cx);
            shown.says_the_piano(piano);
            let by = format!(
                "{} \u{b7} 2 of 6 parts learned",
                piece.composer.as_deref().unwrap()
            );
            shown.says_all(&["Carry on where you stopped", &piece.title, &by]);
            shown.says_all(match piano {
                true => &["Next: the left hand of bars 9 to 12, slowly.", "Carry on"],
                false => &["Next: listen from bar 9.", "Listen to it"],
            });
            assert!(shown.has("excerpt-bars"));
            // The goal is offered from here on, and the piece is in its list, alone.
            assert!(shown.has("goal-offer") && shown.has("home-pieces"));
            assert!(shown.says("2 of 6 parts learned"));
            assert!(shown.has("home-all") && shown.says("All your pieces, 1"));
            shown.click("home-main");
            let wanted = match piano {
                true => format!("carry on with {}", piece.title),
                false => format!("listen to {} from its place", piece.title),
            };
            assert_eq!(shown.asked(), [wanted]);
            // From the list, its page opens.
            shown.click(SharedString::from(format!("home-piece-{}", piece.id)));
            assert_eq!(shown.asked(), [format!("play {}", piece.title)]);
        }
    }

    #[gpui_kit::test]
    fn the_card_does_not_move_when_its_bars_arrive(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        begin(&world, TODAY - 60);
        days(&world, 0, cx);
        let mut shown = home(&world, true, None, cx);
        for size in SIZES {
            shown.resize(size);
            let places = |shown: &mut Shown| {
                shown.cx.update(|window, _| {
                    ["home-hero", "excerpt", "home-main"].map(|id| window.find(id).bounds())
                })
            };
            // As before the piece is read: nothing is known of it.
            shown.home.update(shown.cx, |home, cx| {
                home.learning.update(cx, |it, _| *it = Learning::default());
                cx.notify();
            });
            shown.cx.run_until_parked();
            assert!(!shown.has("excerpt-bars"));
            let before = places(&mut shown);
            shown.home.update(shown.cx, |home, cx| home.look(cx));
            shown.settle();
            assert!(shown.has("excerpt-bars"));
            assert_eq!(places(&mut shown), before, "{size:?}");
        }
    }

    #[gpui_kit::test]
    fn a_full_library_lists_the_last_ones_and_says_what_was_done(cx: &mut TestAppContext) {
        for piano in [true, false] {
            let world = World::new();
            publish(&world);
            let first = begin(&world, TODAY - 60);
            let mut others = Vec::new();
            for (at, stars) in [(1, 1), (2, 2), (3, 3), (4, 0), (5, 0), (6, 0)] {
                let file = world.home.path().join(format!("{at}.musicxml"));
                // The one just begun is really read: it needs notes to play.
                let tune = match at {
                    4 => {
                        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
                        std::fs::read(fixtures.join("exercise-in-c.musicxml")).unwrap()
                    }
                    _ => score(&format!("Tune {at}")),
                };
                std::fs::write(&file, tune).unwrap();
                let piece = world.library().import(&file).unwrap();
                if at < 6 {
                    let played = TODAY - 60 * (at + 1);
                    world.library().mark_played(&piece.id, played).unwrap();
                }
                if stars > 0 {
                    let run = Run {
                        at: TODAY,
                        speed: 50,
                        score: 1_000,
                        accuracy: Some(95),
                        best_combo: 4,
                        stars,
                        waited: false,
                        aided: true,
                        whole: true,
                        both: Some(true),
                    };
                    world.store().record(&piece.id, run).unwrap();
                }
                others.push(piece);
            }
            days(&world, 0, cx);
            let mut shown = home(&world, piano, None, cx);
            shown.says_the_piano(piano);
            shown.says_all(&[
                "Carry on where you stopped",
                &first.title,
                "Whole piece, at half speed",
                "Whole piece, at 75 % speed",
                "Whole piece, at full speed",
                "Just begun",
            ]);
            // Five of them, then the way to all.
            assert!(shown.has(SharedString::from(format!("home-piece-{}", others[3].id))));
            assert!(!shown.has(SharedString::from(format!("home-piece-{}", others[4].id))));
            shown.click("home-all");
            shown.click("home-choose");
            assert_eq!(shown.asked(), ["yours", "pieces None"]);
            shown.click("home-main");
            let wanted = match piano {
                true => format!("carry on with {}", first.title),
                false => format!("listen to {} from its place", first.title),
            };
            assert_eq!(shown.asked(), [wanted]);
        }
    }

    #[gpui_kit::test]
    fn the_next_day_greets_and_goes_on_at_the_same_place(cx: &mut TestAppContext) {
        for piano in [true, false] {
            let world = World::new();
            publish(&world);
            let piece = begin(&world, TODAY);
            let (daily, clock) = days(&world, 10, cx);
            play(&daily, &clock, 10, cx);
            clock.pass(DAY);
            let mut shown = home(&world, piano, None, cx);
            shown.says_the_piano(piano);
            shown.says_all(&[
                "Good to see you again",
                "10 minutes for today",
                "You played yesterday.",
                "Mon, played",
                "Tue, today",
                "Wed, open",
            ]);
            assert_eq!(
                shown.says("Next: the left hand of bars 9 to 12, slowly."),
                piano
            );
            shown.click("home-main");
            let wanted = match piano {
                true => format!("carry on with {}", piece.title),
                false => format!("listen to {} from its place", piece.title),
            };
            assert_eq!(shown.asked(), [wanted]);
        }
    }

    #[gpui_kit::test]
    fn a_goal_under_way_then_reached_is_under_the_main_button(cx: &mut TestAppContext) {
        for piano in [true, false] {
            let world = World::new();
            publish(&world);
            begin(&world, TODAY - 60);
            let (daily, clock) = days(&world, 10, cx);
            play(&daily, &clock, 6, cx);
            let mut shown = home(&world, piano, None, cx);
            shown.says_the_piano(piano);
            shown.says_all(&["6 of 10 minutes today", "4 minutes to go.", "Mon, today"]);
            let top = |shown: &mut Shown, id: &'static str| {
                shown.cx.update(|window, _| window.find(id).bounds().top())
            };
            assert!(top(&mut shown, "home-main") < top(&mut shown, "goal-card"));
            assert!(top(&mut shown, "goal-card") < top(&mut shown, "home-pieces"));

            play(&daily, &clock, 6, shown.cx);
            shown.settle();
            shown.says_all(&[
                "Done for today: 12 minutes",
                "See you tomorrow.",
                "Mon, played",
            ]);
        }
    }

    #[gpui_kit::test]
    fn a_goal_is_offered_set_changed_and_turned_off(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        begin(&world, TODAY - 60);
        let (daily, _) = days(&world, 0, cx);
        let mut shown = home(&world, true, None, cx);
        let goal = |shown: &mut Shown| daily.read_with(shown.cx, |daily, _| daily.goal());
        assert!(shown.has("goal-offer"));
        // Its page, over this one: each time it fades in, then out.
        let turn_to = |shown: &mut Shown, id: &'static str| {
            shown.click(id);
            shown.settle();
        };
        turn_to(&mut shown, "goal-set");
        assert!(shown.has("goal-page"), "the card opens the goal's page");
        shown.says_all(&["How long each day?", "Set 10 minutes"]);
        turn_to(&mut shown, "goal-page-cancel");
        assert!(shown.has("goal-offer") && !shown.has("goal-page"));
        turn_to(&mut shown, "goal-set");
        turn_to(&mut shown, "goal-page-set");
        assert_eq!(goal(&mut shown), 10, "the one suggested");
        assert!(shown.has("goal-card") && !shown.has("goal-page"));

        turn_to(&mut shown, "goal-change");
        shown.click("goal-page-20");
        assert!(shown.says("Set 20 minutes"));
        assert_eq!(goal(&mut shown), 10, "not yet");
        turn_to(&mut shown, "goal-page-set");
        assert_eq!(goal(&mut shown), 20);
        turn_to(&mut shown, "goal-change");
        assert!(shown.says("Set 20 minutes"), "the goal there is");
        // Left without setting another, it stays as it was.
        shown.click("goal-page-5");
        turn_to(&mut shown, "goal-page-cancel");
        assert_eq!(goal(&mut shown), 20);
        turn_to(&mut shown, "goal-change");
        assert!(shown.says("Set 20 minutes"), "the one there is, again");
        shown.click("goal-page-5");
        shown.cx.simulate_keystrokes("escape");
        shown.settle();
        assert!(!shown.has("goal-page"), "Escape closes it");
        assert_eq!(goal(&mut shown), 20);
        turn_to(&mut shown, "goal-change");
        turn_to(&mut shown, "goal-page-none");
        assert_eq!(goal(&mut shown), 0);
        assert!(!shown.has("goal-card") && !shown.has("goal-offer"));
    }

    #[gpui_kit::test]
    fn no_goal_on_its_page_refuses_the_offer(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        begin(&world, TODAY - 60);
        let (daily, _) = days(&world, 0, cx);
        let mut shown = home(&world, true, None, cx);
        shown.click("goal-set");
        shown.settle();
        assert!(shown.has("goal-page"), "the card opens the goal's page");
        shown.click("goal-page-none");
        shown.settle();
        assert!(!shown.has("goal-page") && !shown.has("goal-offer"));
        assert!(!daily.read_with(shown.cx, |daily, _| daily.offers()));
    }

    #[gpui_kit::test]
    fn the_goals_page_is_whole_and_its_last_control_clicked_at_every_size(cx: &mut TestAppContext) {
        for size in SIZES {
            let world = World::new();
            publish(&world);
            begin(&world, TODAY - 60);
            let (daily, _) = days(&world, 10, cx);
            let mut shown = home(&world, true, None, cx);
            shown.click("goal-change");
            shown.resize(size);
            assert!(shown.has("goal-page"), "the card opens the goal's page");
            for id in ["goal-page-5", "goal-page-30", "goal-page-none"] {
                assert!(shown.sees(id), "{id} at {size:?}");
            }
            shown.click("goal-page-30");
            shown.turn(-100_000.);
            assert!(shown.sees("goal-page-set"), "{size:?}");
            shown.click("goal-page-set");
            let goal = daily.read_with(shown.cx, |daily, _| daily.goal());
            assert_eq!(goal, 30, "{size:?}");
        }
    }

    #[gpui_kit::test]
    fn an_offer_refused_goes_for_good(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        begin(&world, TODAY - 60);
        days(&world, 0, cx);
        let mut shown = home(&world, true, None, cx);
        assert!(shown.has("goal-offer"));
        shown.click("goal-refuse");
        assert!(!shown.has("goal-offer"));
    }

    #[gpui_kit::test]
    fn with_no_list_and_no_piece_the_button_asks_again(cx: &mut TestAppContext) {
        let world = World::new();
        let mut shown = home(&world, true, None, cx);
        shown.says_all(&["Gamme needs the internet once", "Try again"]);
        shown.click("home-choose");
        assert_eq!(shown.asked(), ["pieces None"]);
        publish(&world);
        shown.click("home-main");
        shown.settle();
        shown.says_all(&["Play your first piece", "Start here"]);
    }

    #[gpui_kit::test]
    fn a_piano_plugged_in_changes_the_words_at_once(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        let mut shown = home(&world, false, None, cx);
        assert!(shown.says("Start by listening"));
        shown.plugged.set(true);
        shown.settle();
        assert!(shown.says("Start here") && !shown.has("no-piano"));
    }

    #[gpui_kit::test]
    fn the_last_control_is_scrolled_to_and_clicked(cx: &mut TestAppContext) {
        for (piano, played) in [(true, false), (false, false), (true, true), (false, true)] {
            let world = World::new();
            publish(&world);
            if played {
                begin(&world, TODAY - 60);
            }
            days(&world, 10 * u32::from(played), cx);
            let mut shown = home(&world, piano, None, cx);
            for size in SIZES {
                shown.resize(size);
                shown.turn(100_000.);
                // What to do is there without a scroll.
                assert!(shown.sees("home-main"), "{size:?}");
                assert!(!shown.sees("home-level-5"), "in view at first, {size:?}");
                shown.turn(-100_000.);
                assert!(shown.sees("home-level-5"), "{size:?}");
                shown.click("home-level-5");
                assert_eq!(shown.asked(), ["pieces Some(5)"], "{size:?}");
            }
        }
    }

    #[gpui_kit::test]
    fn everything_is_within_the_window_whatever_its_width(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        begin(&world, TODAY - 60);
        days(&world, 10, cx);
        let mut shown = home(&world, false, None, cx);
        for width in [1_900., 1_100., 900., 759., 480.] {
            shown.resize((width, 4_000.));
            for id in [
                "piano-chip",
                "home-help",
                "home-settings",
                "hello-title",
                "home-hero",
                "home-main",
                "excerpt-bars",
                "no-piano-connect",
                "goal-week",
                "goal-change",
                "home-choose",
                "home-level-1",
                "home-level-5",
            ] {
                assert!(shown.sees(id), "{id} at {width}");
            }
        }
    }

    #[gpui_kit::test]
    fn help_is_a_button_or_in_the_menu_while_an_update_is_offered(cx: &mut TestAppContext) {
        let world = World::new();
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        for (offered, width) in [(false, 1_100.), (false, 480.), (true, 1_100.), (true, 480.)] {
            let mut shown = home(&world, true, offered.then_some(&fake), cx);
            shown.resize((width, 760.));
            let there: Vec<_> = ["home-update", "home-help", "home-settings", "home-more"]
                .into_iter()
                .filter(|&id| shown.has(id))
                .collect();
            let wanted: &[_] = match offered {
                true => &["home-update", "home-settings", "home-more"],
                false => &["home-help", "home-settings"],
            };
            assert_eq!(there, wanted, "{width}");
            // One after the other, within the window.
            let mut left = px(28.);
            for id in wanted {
                let bounds = shown.cx.update(|window, _| window.find(*id).bounds());
                assert!(bounds.left() >= left, "{id} at {width}");
                left = bounds.right();
            }
            assert!(left <= px(width - 28.), "{width}");
            let ways: &[_] = match offered {
                true => &["home-more", "home-more-help"],
                false => &["home-help"],
            };
            for id in ways {
                assert!(shown.asked().is_empty());
                shown.click(*id);
                // The menu fades in.
                shown.settle();
            }
            assert_eq!(shown.asked(), ["help"], "{width}");
        }
    }

    #[gpui_kit::test]
    fn a_channel_lost_by_an_update_is_said_once_at_the_next_start(cx: &mut TestAppContext) {
        const LOST: &str = "The last update worked, but “Try new things early” was not kept: it is \
                            off now. Turn it on again in Settings.";
        let says = |shown: &mut Shown| {
            shown.cx.run_until_parked();
            let there = |window: &mut Window, _: &mut App| window.try_find_by_label(LOST).is_some();
            shown.cx.update(there)
        };
        let world = World::new();
        let mut fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.4.0", "");
        fake.keep_no_channel();
        let mut shown = home(&world, true, Some(&fake), cx);
        let updates = shown.updates.clone();
        updates.update(shown.cx, |updates, cx| updates.download(cx));
        assert!(!says(&mut shown));
        assert_eq!(fake.installed(), "0.4.0");

        // Closed without a look at the update.
        fake.start_again();
        let mut next = home(&world, true, Some(&fake), cx);
        assert!(says(&mut next), "the next start");
        fake.start_again();
        let mut after = home(&world, true, Some(&fake), cx);
        assert!(!says(&mut after), "the one after");
    }

    /// The piece the page goes on with.
    fn goes_on_with(shown: &mut Shown) -> String {
        shown
            .home
            .read_with(shown.cx, |home, _| match &home.seen.now {
                Now::Begun(piece) => piece.title.clone(),
                now => format!("{now:?}"),
            })
    }

    /// A home with the first piece begun, and another one never played.
    fn two_pieces(world: &World) -> Piece {
        publish(world);
        begin(world, TODAY - 60);
        let file = world.home.path().join("other.musicxml");
        std::fs::write(&file, score("Other")).unwrap();
        world.library().import(&file).unwrap()
    }

    #[gpui_kit::test]
    fn a_piece_another_window_plays_is_the_one_to_go_on_with_at_once(cx: &mut TestAppContext) {
        let world = World::new();
        let other = two_pieces(&world);
        let mut shown = home(&world, true, None, cx);
        assert_ne!(goes_on_with(&mut shown), other.title);
        world.library().mark_played(&other.id, TODAY).unwrap();
        shown.settle();
        let now = goes_on_with(&mut shown);
        assert_eq!(now, other.title, "what another window played is not shown");
    }

    /// Each time the shelf changes, the page of a piece reads it again, under the play screen too.
    #[gpui_kit::test]
    fn what_another_window_plays_waits_until_the_page_is_shown_again(cx: &mut TestAppContext) {
        let world = World::new();
        let other = two_pieces(&world);
        let mut shown = home(&world, true, None, cx);
        let changes = |shown: &mut Shown| {
            shown.settle();
            shown.shelf.read_with(shown.cx, |shelf, _| shelf.changes())
        };
        shown.home.update(shown.cx, |home, cx| home.leave(cx));
        let before = changes(&mut shown);
        world.library().mark_played(&other.id, TODAY).unwrap();
        assert_eq!(changes(&mut shown), before, "the piece open is read again");
        shown.home.update(shown.cx, |home, cx| home.enter(cx));
        shown.settle();
        assert_eq!(goes_on_with(&mut shown), other.title);
    }

    #[gpui_kit::test]
    fn nothing_is_read_while_another_page_is_shown(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        begin(&world, TODAY - 60);
        let mut shown = home(&world, true, None, cx);
        let readings = |shown: &mut Shown| {
            shown.shelf.update(shown.cx, |shelf, cx| shelf.refresh(cx));
            shown.settle();
            let learning = shown
                .home
                .read_with(shown.cx, |home, _| home.learning.clone());
            learning.read_with(shown.cx, |learning, _| learning.readings())
        };
        let before = readings(&mut shown);
        shown.home.update(shown.cx, |home, cx| home.leave(cx));
        assert_eq!(readings(&mut shown), before);
        shown.home.update(shown.cx, |home, cx| home.enter(cx));
        assert!(readings(&mut shown) > before);
    }
}
