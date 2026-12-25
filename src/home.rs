//! The home screen, which answers one question: what do I do now? One piece and one large button: a
//! first piece for who never played, then the piece played last, at the place where it was left
//! (`learning.rs`). Under it, what a missing piano changes, the daily goal once a piece was played
//! (`goal_card.rs`, and its page, `goal_page.rs`), the pieces played last and the ways to the others.
//!
//! An exercise prepared for the player (`exercises.rs`) takes the place of that piece, which is then one
//! line under it (`exercise_card.rs`). One that arrives while the page shows is only said: it takes its
//! place once asked for, or at the next visit.
//!
//! The lists, the imports and the downloads are a page of their own (`pieces_page.rs`); a file dropped
//! here goes there.
//!
//! When a newer build can be installed, a button at the top says so and opens its dialog
//! (`updates.rs`, `update_view.rs`); Help goes in the "⋯" menu meanwhile.

use std::path::PathBuf;

use gpui_design_system::color::mix;
use gpui_design_system::{
    Button, Icon, Menu, Toast, Type as _, hoverable, icon, palette, space, toast,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::daily;
use crate::display::{self, Air, Display as _, Hello, surface};
use crate::doc_page::OpenPiano;
use crate::excerpt::ExcerptView;
use crate::exercise_card::{self, Bars, Given, Instead, Offered};
use crate::exercises::{self, Change, Exercise};
use crate::glow::glow;
use crate::goal_card::goal_card;
use crate::goal_page::GoalPage;
use crate::icons;
use crate::learning::{self, FIRST_ID, Learning, Standing, Wanted};
use crate::library::Piece;
use crate::main_button::MainButton;
use crate::meter;
use crate::offers::{self, Offers};
use crate::piano_here::{self, NoPiano};
use crate::piece_file::shown;
use crate::piece_list::{self, YOURS};
use crate::play_parts::Message;
use crate::repository::LEVELS;
use crate::run_end::star_icons;
use crate::shelf::{Fetch, Row, Shelf};
use crate::shelf_view::{LEVEL_NAMES, is_narrow};
use crate::top_bar::TopBar;
use crate::update_view;
use crate::updates::{State, Updates};
use crate::way::{Set, Way};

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

/// The home screen asks for the piece of an exercise, opened this way.
pub struct StartExercise(pub Piece, pub Way, pub Box<Given>);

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
    /// Under the button. Without a piano, that one is needed.
    why: Option<String>,
}

/// What the main card holds, from its top.
struct Card {
    title: String,
    by: String,
    /// What is to be played of it, when it is an exercise.
    about: Option<AnyElement>,
    bars: Option<Entity<ExcerptView>>,
    buttons: AnyElement,
    /// Under the buttons.
    why: Option<String>,
    /// Whether that is what a piano is needed for: the way to connect one is beside it.
    needs_piano: bool,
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
    /// The exercises of the window; none in a page tested alone.
    offers: Option<Entity<Offers>>,
    /// Those that have their place on the page, by their ids; none before they were first known.
    taken: Option<Vec<String>>,
    offered: Offered,
    /// At which changes of the shelf and of the exercises that was looked for.
    offered_at: Option<(usize, usize)>,
    /// How many arrived since the page shows.
    arrived: usize,
    /// Those put aside until the page is left, the last one last.
    refused: Vec<String>,
    /// Whether all of them are shown.
    all_exercises: bool,
    exercise_bars: Entity<Bars>,
    exercise_view: Entity<ExcerptView>,
    /// How many times the page was left or shown again, or an exercise started: one whose bars are still
    /// looked for opens over nothing else.
    turns: u64,
}

impl EventEmitter<OpenSettings> for Home {}
impl EventEmitter<OpenPiano> for Home {}
impl EventEmitter<OpenHelp> for Home {}
impl EventEmitter<OpenPieces> for Home {}
impl EventEmitter<OpenYours> for Home {}
impl EventEmitter<Import> for Home {}
impl EventEmitter<CarryOn> for Home {}
impl EventEmitter<StartExercise> for Home {}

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
            false => "Listen to it, and watch which keys are played.",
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
                Some("You need a piano to play it yourself. Listening needs none.".to_owned())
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
            .then(|| "You need a piano to play it yourself. What you learned is kept.".to_owned()),
    }
}

/// The large button of the main card. Without a piano it only has the piece heard: it is not filled as
/// the one that starts it is, for nobody to take it for the start.
fn large(id: &'static str, label: &'static str, piano: bool) -> MainButton {
    match piano {
        true => MainButton::new(id, label),
        false => MainButton::beside(id, label),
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
        let offers = offers::current(cx);
        if let Some(offers) = &offers {
            cx.observe(offers, |this, _, cx| {
                this.offer(cx);
                cx.notify();
            })
            .detach();
        }
        let exercise_bars = cx.new(|_| Bars::default());
        cx.observe(&exercise_bars, |_, _, cx| cx.notify()).detach();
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
            offers,
            taken: None,
            offered: Offered::default(),
            offered_at: None,
            arrived: 0,
            refused: Vec::new(),
            all_exercises: false,
            exercise_bars,
            exercise_view: cx.new(|_| ExcerptView::named("The music of the exercise")),
            turns: 0,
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
        self.turns += 1;
        self.look_inside(false, cx);
        self.learning.update(cx, |learning, _| learning.rest());
        self.exercise_bars.update(cx, |bars, _| bars.rest());
    }

    /// It is shown again.
    pub fn enter(&mut self, cx: &mut Context<Self>) {
        self.away = false;
        self.turns += 1;
        self.look_inside(true, cx);
        self.refused.clear();
        self.take_exercises(cx);
        self.look(cx);
        cx.notify();
    }

    /// Every exercise that waits has its place on the page from now on.
    fn take_exercises(&mut self, cx: &App) {
        let offers = self.offers.as_ref().map(|offers| offers.read(cx));
        self.taken = offers.filter(|offers| offers.is_loaded()).map(|offers| {
            let waiting = offers.kept().iter().filter(|it| it.is_offered());
            waiting.map(|it| it.id.clone()).collect()
        });
        self.offered_at = None;
        self.all_exercises = false;
    }

    /// Looks for the exercises shown again, once they or the shelf changed.
    fn offer(&mut self, cx: &mut Context<Self>) {
        if self.away {
            return;
        }
        if self.taken.is_none() {
            self.take_exercises(cx);
        }
        let (Some(offers), Some(taken)) = (&self.offers, &self.taken) else {
            return;
        };
        let (offers, shelf) = (offers.read(cx), self.shelf.read(cx));
        let at = (shelf.changes(), offers.changes());
        // The pieces are not there yet: none is said to be removed.
        if self.offered_at == Some(at) || !shelf.loaded {
            return;
        }
        let daily = daily::current(cx);
        let is_today = |ms: u64| {
            let daily = daily.as_ref();
            daily.is_none_or(|daily| !daily.read(cx).before_today(ms / 1_000))
        };
        let offered = Offered::of(offers.kept(), taken, shelf, is_today);
        let waiting = offers.kept().iter().filter(|it| it.is_offered());
        self.arrived = waiting.filter(|it| !taken.contains(&it.id)).count();
        let library = shelf.library().cloned();
        self.offered = offered;
        self.offered_at = Some(at);
        let first = self.offered.ready.first().zip(library.as_ref());
        let first = first.map(|((exercise, piece), library)| (exercise, piece, library));
        self.exercise_bars
            .update(cx, |bars, cx| bars.show(first, cx));
    }

    /// What the player does of the exercise `id` is kept.
    fn mark(&self, id: &str, change: Change, cx: &mut Context<Self>) {
        if let Some(offers) = &self.offers {
            offers.update(cx, |offers, cx| offers.mark(id, change, cx));
        }
    }

    /// Opens an exercise, from here or from the end of another. When its piece has another file since, its
    /// bars are looked for again first, off the main thread.
    pub fn start(
        &mut self,
        exercise: &Exercise,
        piece: &Piece,
        piano: bool,
        cx: &mut Context<Self>,
    ) {
        self.turns += 1;
        let library = self.shelf.read(cx).library().cloned();
        let Some(library) = library.filter(|_| !exercise.is_on(piece)) else {
            self.open(exercise, piece, exercise.set(), piano, cx);
            return;
        };
        let (exercise, piece) = (exercise.clone(), piece.clone());
        let turn = self.turns;
        cx.spawn(async move |this, cx| {
            let of = (exercise.clone(), piece.clone());
            let set = cx
                .background_executor()
                .spawn(async move { of.0.set_on(&library, &of.1) })
                .await;
            this.update(cx, |this, cx| match set {
                // The player went on to something else.
                _ if this.turns != turn => {}
                Ok(set) => this.open(&exercise, &piece, set, piano, cx),
                Err(why) => {
                    let said = Toast::failure("This exercise cannot be played any more");
                    toast(said.detail(why), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Opens `piece` on what `exercise` sets. One only listened to is not started.
    fn open(
        &self,
        exercise: &Exercise,
        piece: &Piece,
        set: Set,
        piano: bool,
        cx: &mut Context<Self>,
    ) {
        let others = self.offered.ready.iter();
        let given = Given {
            exercise: exercise.clone(),
            set,
            is_on: piano,
            others: others
                .filter(|(it, _)| it.id != exercise.id)
                .cloned()
                .collect(),
            instead: self.stopped(cx),
        };
        let way = match piano {
            true => {
                self.mark(&exercise.id, Change::Started(exercises::now()), cx);
                Way::Exercise(set)
            }
            false => Way::HearExercise(set),
        };
        cx.emit(StartExercise(piece.clone(), way, Box::new(given)));
    }

    /// The piece played last, before the exercises, and where the player stands in it.
    fn stopped(&self, cx: &App) -> Option<Instead> {
        let Now::Begun(piece) = &self.seen.now else {
            return None;
        };
        let standing = self.learning.read(cx).standing(&piece.id);
        Some(Instead {
            piece: piece.clone(),
            next: standing.and_then(|standing| standing.next.clone()),
            learnt: standing.is_some_and(|standing| standing.next.is_none()),
        })
    }

    fn refuse(&mut self, id: &str, cx: &mut Context<Self>) {
        self.refused.push(id.to_owned());
        self.mark(id, Change::PutAside(exercises::now()), cx);
    }

    /// Looks at the shelf again, and has the pieces shown read: where the player stands in each.
    fn look(&mut self, cx: &mut Context<Self>) {
        if self.away {
            return;
        }
        self.offer(cx);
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

    /// The main card: the piece and its button.
    fn hero(
        &self,
        card: Card,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let Card {
            title,
            by,
            about,
            bars,
            buttons,
            why,
            needs_piano,
        } = card;
        let (p, air) = (palette(cx), Air::of(window));
        let light = glow("home-glow", px(27.), window, cx);
        let by = (!by.is_empty()).then(|| {
            div()
                .id("home-by")
                .aria_label(by.clone())
                .mt(space::XS)
                .text_color(p.mute)
                .child(by)
                .test_support()
        });
        let why = why.map(|why| {
            let words = div()
                .id("home-why")
                .aria_label(why.clone())
                .max_w_full()
                .child(why)
                .test_support();
            let line = div()
                .max_w_full()
                .mt(px(air.pick([9., 14., 14., 14.])))
                .face(display::Face(14., 21.));
            if !needs_piano {
                return line.text_color(p.mute).child(words);
            }
            let connect = Button::secondary("no-piano-connect", "How to connect")
                .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenPiano)));
            line.flex()
                .flex_wrap()
                .justify_center()
                .items_center()
                .gap(px(10.))
                .child(icon(icons::PLUG).size(px(18.)).text_color(p.wait))
                .child(words)
                .child(connect)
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
                    .children(about)
                    .child(
                        div()
                            .w_full()
                            .mt(px(air.pick([8., 10., 20., 20.])))
                            .mb(px(air.pick([10., 16., 24., 24.])))
                            .children(bars),
                    )
                    .child(buttons)
                    .children(why),
            )
            .test_support()
    }

    /// "No thanks", which puts the exercise `id` aside. The second click of a double one is for nothing:
    /// another exercise may have come under the pointer.
    fn no_thanks(button: String, id: &str, cx: &Context<Self>) -> Button {
        let id = id.to_owned();
        Button::quiet(SharedString::from(button), "No thanks").on_click(cx.listener(
            move |this, click: &ClickEvent, _, cx| {
                if click.click_count() < 2 {
                    this.refuse(&id, cx);
                }
            },
        ))
    }

    /// What starts an exercise, or has it heard.
    fn starts(
        (exercise, piece): &(Exercise, Piece),
        piano: bool,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + use<> {
        let (exercise, piece) = (exercise.clone(), piece.clone());
        let this = cx.entity().downgrade();
        move |_, _, cx| {
            this.update(cx, |this, cx| this.start(&exercise, &piece, piano, cx))
                .ok();
        }
    }

    /// The main card of an exercise.
    fn exercise(
        &self,
        first: &(Exercise, Piece),
        piano: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (exercise, piece) = first;
        let air = Air::of(window);
        let bars = self.exercise_bars.read(cx);
        let (drawn, known) = (bars.drawn(), bars.is_known());
        let room = Self::room(
            air.pick([430., 560., 660., 800.]),
            air.pick([70., 96., 132., 160.]),
            window,
        );
        let has_bars = piece.kind.engraved() && (drawn.is_some() || !known);
        let view = self.exercise_view.clone();
        view.update(cx, |view, _| view.show(drawn, room));
        let label = if piano {
            "Start the exercise"
        } else {
            "Listen to it"
        };
        let start = large("exercise-start", label, piano).on_click(Self::starts(first, piano, cx));
        let buttons = div()
            .flex()
            .flex_wrap()
            .justify_center()
            .items_center()
            .gap(px(10.))
            .child(start)
            .child(Self::no_thanks(
                "exercise-refuse".to_owned(),
                &exercise.id,
                cx,
            ));
        let card = Card {
            title: piece.shown_title(),
            by: by(piece.composer.as_deref(), None),
            about: Some(exercise_card::about(exercise, piano, air, &palette(cx))),
            bars: has_bars.then_some(view),
            buttons: buttons.into_any_element(),
            why: (!piano).then(|| "You need a piano to play this exercise.".to_owned()),
            needs_piano: !piano,
        };
        self.hero(card, window, cx).into_any_element()
    }

    /// What the page would offer without the exercise, on one line.
    fn instead(
        &self,
        now: &Now,
        said: &Said,
        piano: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let button = |label: &'static str| Button::secondary("exercise-instead-go", label);
        let (title, words, button) = match now {
            Now::Begun(piece) => {
                let standing = self.learning.read(cx).standing(&piece.id);
                let learnt = standing.is_some_and(|standing| standing.next.is_none());
                let next = standing.and_then(|standing| standing.next.as_ref());
                let what = next.map(|next| match piano {
                    true => format!(": {} of {}, {}", next.hands, next.bars, next.how),
                    false => format!(": listen from {}", next.from),
                });
                let at = next.map_or(0., |next| next.at);
                let (shelf, of) = (self.shelf.clone(), piece.clone());
                let go = cx.listener(move |_, _: &ClickEvent, _, cx| match piano {
                    true => cx.emit(CarryOn(of.clone())),
                    false => shelf.update(cx, |shelf, cx| shelf.listen(&of.id, at, cx)),
                });
                let title = match learnt {
                    true => "Or play a piece you know",
                    false => "Or carry on where you stopped",
                };
                let words = format!("{}{}", piece.title, what.unwrap_or_default());
                (title, words, button(said.button).on_click(go))
            }
            _ => {
                let level = match now {
                    Now::First(row) => row.level,
                    _ => None,
                };
                let go = cx.listener(move |_, _: &ClickEvent, _, cx| cx.emit(OpenPieces(level)));
                (
                    "Or begin with a piece you like",
                    "Pick one by its level, or open a file of yours.".to_owned(),
                    button("Choose a piece").on_click(go),
                )
            }
        };
        let id = "exercise-instead".to_owned();
        let (air, p) = (Air::of(window), palette(cx));
        exercise_card::strip(id, None, title.to_owned(), words, vec![button], air, &p)
    }

    /// The exercises after the first.
    fn others(&self, piano: bool, cx: &Context<Self>) -> Option<AnyElement> {
        let p = palette(cx);
        let others = self.offered.ready.get(1..).unwrap_or_default();
        if others.is_empty() {
            return None;
        }
        let most = match self.all_exercises {
            true => others.len(),
            false => exercise_card::SHOWN - 1,
        };
        let rows = others.iter().take(most).enumerate().map(|(at, one)| {
            let (exercise, piece) = one;
            let label = if piano { "Start" } else { "Listen" };
            let start = SharedString::from(format!("exercise-{}-start", exercise.id));
            let start = Button::secondary(start, label).on_click(Self::starts(one, piano, cx));
            let refuse = format!("exercise-{}-refuse", exercise.id);
            let refuse = Self::no_thanks(refuse, &exercise.id, cx);
            exercise_card::row(exercise, piece, at == 0, [refuse, start], &p)
        });
        let left = others.len().saturating_sub(most);
        let more = (left > 0).then(|| {
            let more = Button::quiet("exercises-more", format!("Show {left} more"));
            div()
                .flex()
                .justify_center()
                .p(space::SM)
                .border_t_1()
                .border_color(p.line)
                .child(more.on_click(cx.listener(|this, _, _, cx| {
                    this.all_exercises = true;
                    cx.notify();
                })))
        });
        let list = div()
            .flex()
            .flex_col()
            .rounded(px(18.))
            .bg(surface(&p))
            .border_1()
            .border_color(p.line)
            .face(display::BODY)
            .text_color(p.text)
            .children(rows)
            .children(more);
        let title = match others.len() {
            1 => "The other exercise",
            _ => "The other exercises",
        };
        let title = title.to_owned();
        Some(Self::section("home-exercises", title, None, list, cx))
    }

    /// The exercises whose piece was removed, then the one done today: a line for each.
    fn lines(&self, piano: bool, window: &Window, cx: &Context<Self>) -> Vec<AnyElement> {
        let (air, p) = (Air::of(window), palette(cx));
        let facts = |it: &Exercise| exercise_card::lower(&it.facts());
        let gone = self.offered.gone.iter().map(|(exercise, place)| {
            let id = format!("exercise-{}-gone", exercise.id);
            let get = SharedString::from(format!("{id}-get"));
            let what = format!("{}: {}.", shown(&exercise.title), facts(exercise));
            let (words, button) = match place {
                Some(place) => {
                    let fetch = self.shelf.read(cx).fetch(place).cloned();
                    let getting = matches!(fetch, Some(Fetch::Getting | Fetch::Waiting));
                    let words = match fetch {
                        Some(Fetch::Failed(why)) => why,
                        _ => "Get the piece back to play it.".to_owned(),
                    };
                    let label = if getting {
                        "Getting it…"
                    } else {
                        "Get it back"
                    };
                    let (shelf, place) = (self.shelf.clone(), place.clone());
                    let button = Button::secondary(get, label).disabled(getting);
                    let button = button.on_click(move |_, _, cx| {
                        shelf.update(cx, |shelf, cx| shelf.download(&place, false, cx));
                    });
                    (words, button)
                }
                None => {
                    let go = cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(OpenPieces(None)));
                    (
                        "Add its file again to play it.".to_owned(),
                        Button::secondary(get, "Add the file").on_click(go),
                    )
                }
            };
            let refuse = Self::no_thanks(format!("{id}-refuse"), &exercise.id, cx);
            exercise_card::strip(
                id,
                Some((Icon::File, p.wait)),
                "An exercise needs a piece you removed".to_owned(),
                format!("{what} {words}"),
                vec![button, refuse],
                air,
                &p,
            )
        });
        let done = self.offered.done.as_ref().map(|one| {
            let (exercise, piece) = one;
            let id = exercise.id.clone();
            let again = Button::secondary("exercise-again", "Do it again")
                .on_click(Self::starts(one, piano, cx));
            let hide = Button::quiet("exercise-hide", "Hide")
                .on_click(cx.listener(move |this, _, _, cx| this.mark(&id, Change::Hidden, cx)));
            let words = format!(
                "{}: {}, three times in a row without a mistake.",
                piece.shown_title(),
                facts(exercise)
            );
            exercise_card::strip(
                "exercise-done".to_owned(),
                Some((Icon::Check, p.ok)),
                "Exercise done today".to_owned(),
                words,
                vec![again, hide],
                air,
                &p,
            )
        });
        gone.chain(done).collect()
    }

    /// What is said of the exercises over the page, which does not move for it.
    fn messages(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let arrived = (self.arrived > 0).then(|| {
            let this = cx.entity().downgrade();
            let words = exercise_card::title(self.arrived);
            Message::new("exercise-arrived", words).action("Show it", move |_, cx| {
                this.update(cx, |this, cx| {
                    this.take_exercises(cx);
                    this.offer(cx);
                    cx.notify();
                })
                .ok();
            })
        });
        // One whose refusal could not be kept is offered again: there is nothing to undo.
        let offers = self.offers.as_ref().map(|offers| offers.read(cx));
        let kept = offers.map_or(&[][..], |offers| offers.kept());
        let is_aside = |id: &&String| {
            let mut its = kept.iter().filter(|it| it.id == **id);
            its.any(|it| it.state() == exercises::State::PutAside)
        };
        let refused = self.refused.iter().rev().find(is_aside).cloned();
        let refused = refused.map(|id| {
            let this = cx.entity().downgrade();
            let words = "This exercise will not be offered again";
            Message::new("exercise-refused", words).action("Undo", move |_, cx| {
                this.update(cx, |this, cx| {
                    this.refused.retain(|refused| *refused != id);
                    this.mark(&id, Change::Offered, cx);
                })
                .ok();
            })
        });
        (arrived.is_some() || refused.is_some()).then(|| {
            div()
                .absolute()
                .bottom(space::XL)
                .left_0()
                .right_0()
                .flex()
                .flex_col()
                .items_center()
                .gap(space::SM)
                .children(refused)
                .children(arrived)
                .into_any_element()
        })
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
        let button = |label: &'static str| large("home-main", label, piano);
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
            _ => MainButton::new("home-main", "Try again").on_click(move |_, _, cx| {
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
        let room = Self::room(most, air.pick([89., 108., 132., 160.]), window);
        self.bars.update(cx, |view, _| view.show(bars, room));
        Some(room)
    }

    /// The room of the bars on the main card, `most` wide where the window lets them, and `high`.
    fn room(most: f32, high: f32, window: &Window) -> (f32, f32) {
        // The page's sides and the card's.
        let sides = 2. * (32. + Air::of(window).pick([28., 36., 48., 48.]));
        let wide = f32::from(window.viewport_size().width) - sides;
        (most.min(wide.max(1.)), high)
    }
}

impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = meter::page("the home screen");
        let (p, air) = (palette(cx), Air::of(window));
        let narrow = is_narrow(window);
        let tight = window.viewport_size().width < TIGHT;
        // The exercises come with the rest, not after it.
        let waits = self.offers.is_some() && self.taken.is_none();
        let now = match waits {
            true => Now::Unknown,
            false => self.seen.now.clone(),
        };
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
        let first = self.offered.ready.first().cloned();
        let first = first.filter(|_| now != Now::Unknown);
        let main = match (&first, title) {
            (Some(first), _) => Some(self.exercise(first, piano, window, cx)),
            (None, Some(title)) => {
                let room = self.place_bars(&now, window, cx);
                let card = Card {
                    title,
                    by: said.by.clone(),
                    about: None,
                    bars: room.map(|_| self.bars.clone()),
                    buttons: button.into_any_element(),
                    why: said.why.clone(),
                    needs_piano: !piano,
                };
                Some(self.hero(card, window, cx).into_any_element())
            }
            (None, None) => (now == Now::NoList && self.shelf.read(cx).library().is_some())
                .then(|| div().mt(space::XL).child(button).into_any_element()),
        };
        let instead = first
            .is_some()
            .then(|| self.instead(&now, &said, piano, window, cx));
        let others = first.as_ref().and_then(|_| self.others(piano, cx));
        let lines = match now {
            Now::Unknown => Vec::new(),
            _ => self.lines(piano, window, cx),
        };
        let messages = self.messages(cx);
        let level = match &now {
            Now::First(row) => row.level,
            _ => None,
        };
        let under = match now {
            // The line of the exercise leads there.
            _ if first.is_some() => None,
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
            // The main card says what needs a piano, and leads to connecting one: neither is said twice.
            let notice = match now {
                Now::Begun(_) => NoPiano::told(
                    "Everything still plays, so you can listen and watch. A piano is found on its own \
                     once plugged in.",
                ),
                Now::First(_) | Now::New(_) => NoPiano::told(
                    "You can listen to every piece and watch which keys are played. A piano is found \
                     on its own once plugged in.",
                ),
                _ => {
                    let this = cx.entity().downgrade();
                    NoPiano::new(
                        "You can listen to every piece and watch which keys are played. To play \
                         yourself, plug your piano in: it is found on its own.",
                        move |_: &mut Window, cx: &mut App| {
                            this.update(cx, |_, cx| cx.emit(OpenPiano)).ok();
                        },
                    )
                }
            };
            div().w_full().mt(space::XL).child(notice)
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
        let count = self.offered.ready.len();
        let hello = (now != Now::Unknown).then(|| match first {
            Some(_) => Hello::new(
                exercise_card::title(count),
                exercise_card::line(count, piano),
            ),
            None => Hello::new(said.title, said.line),
        });
        let top = self.top(narrow, cx);

        let page = div()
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
                            .children(instead)
                            .children(others)
                            .children(lines)
                            .children(under)
                            .children(no_piano)
                            .children(goal)
                            .children(pieces)
                            .children(levels),
                    ),
            )
            .child(update)
            .children(goal_page)
            .children(drawn);
        // What is said over the page does not go with it when it is scrolled.
        div().relative().size_full().child(page).children(messages)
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
        App, AppContext as _, ElementId, Entity, Modifiers, MouseButton, MouseDownEvent,
        MouseUpEvent, ScrollDelta, ScrollWheelEvent, SharedString, TestAppContext,
        VisualTestContext, Window, point, px, size,
    };

    use super::{CarryOn, Home, Now, OpenHelp, OpenPieces, OpenSettings, OpenYours, StartExercise};
    use crate::daily::testing::FakeClock;
    use crate::daily::{self, Daily};
    use crate::doc_page::OpenPiano;
    use crate::exercises::testing::exercise;
    use crate::exercises::{self, Exercise, Origin, State};
    use crate::learning::Learning;
    use crate::library::Piece;
    use crate::offers::{self, Offers};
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
    use crate::way::Way;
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
            cx.subscribe(&home, move |_, StartExercise(piece, way, _), _| {
                let (does, set) = match way {
                    Way::Exercise(set) => ("start", set),
                    Way::HearExercise(set) => ("hear", set),
                    way => panic!("{way:?} is no exercise"),
                };
                let (first, last) = set.measures;
                say(
                    &to,
                    format!(
                        "{does} {} at {} to {}, {:?}, {} %, waits: {}",
                        piece.title,
                        first + 1,
                        last + 1,
                        set.playing,
                        set.speed,
                        set.wait
                    ),
                );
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

        /// Time passes, and nothing asks for the page to be drawn again but the page itself.
        fn wait(&mut self) {
            for _ in 0..8 {
                self.cx.run_until_parked();
                self.cx.executor().advance_clock(Duration::from_millis(250));
            }
            self.cx.run_until_parked();
        }

        fn has(&mut self, id: impl Into<ElementId>) -> bool {
            self.cx.run_until_parked();
            self.cx.update(|window, _| window.try_find(id).is_some())
        }

        /// What `id` says; nothing when it is not there.
        fn label(&mut self, id: &'static str) -> String {
            self.cx.run_until_parked();
            self.cx.update(|window, _| {
                let found = window.try_find(id);
                let label = found.and_then(|it| it.label().map(str::to_owned));
                label.unwrap_or_default()
            })
        }

        /// The large button `id` of the main card and how it looks, then what is said by it, and the way
        /// to connect a piano when it is there. The pointer is on none of them.
        fn card(&mut self, id: &'static str) -> String {
            let label = self.label(id);
            let is_filled = self.cx.update(|window, _| {
                let place = window.find(id).bounds().scale(window.scale_factor());
                let (at, size) = (place.origin, place.size);
                let place = [at.x.0, at.y.0, size.width.0, size.height.0];
                window.painted_quads().iter().any(|quad| {
                    let (at, size) = (quad.bounds.origin, quad.bounds.size);
                    let its = [at.x.0, at.y.0, size.width.0, size.height.0];
                    let mut sides = its.iter().zip(place);
                    !quad.background.is_transparent()
                        && sides.all(|(its, side)| (its - side).abs() < 2.)
                })
            });
            let look = if is_filled { "filled" } else { "outlined" };
            let beside = [self.label("home-why"), self.label("no-piano-connect")];
            let beside = beside.into_iter().filter(|words| !words.is_empty());
            let all = std::iter::once(format!("{label}, {look}")).chain(beside);
            all.collect::<Vec<_>>().join(" | ")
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
                    "You need a piano to play it yourself. Listening needs none.",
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

    /// The folder of the exercises of `world`.
    fn prepared_in(world: &World) -> std::path::PathBuf {
        world.home.path().join("data/gamme/exercises")
    }

    /// The home screen of a window that knows the exercises of `world`.
    fn offering<'a>(world: &World, piano: bool, cx: &'a mut TestAppContext) -> Shown<'a> {
        let folder = prepared_in(world);
        let offers = cx.new(|cx| Offers::new(Some(folder), cx));
        cx.update(|cx| offers::share(offers, cx));
        home(world, piano, None, cx)
    }

    /// Prepares an exercise on `piece`, as a command does, and gives its id.
    fn prepare(world: &World, piece: &Piece, at: u64) -> String {
        let one = exercise(piece, at);
        exercises::add(&prepared_in(world), one).unwrap().id
    }

    fn state(world: &World, id: &str) -> State {
        let kept = exercises::read(&prepared_in(world)).unwrap();
        kept.find(id).expect("it is kept").state()
    }

    #[gpui_kit::test]
    fn an_exercise_takes_the_main_card_and_the_piece_is_a_line_under_it(cx: &mut TestAppContext) {
        for piano in [true, false] {
            let world = World::new();
            publish(&world);
            let piece = begin(&world, TODAY - 60);
            let id = prepare(&world, &piece, 1);
            let mut shown = offering(&world, piano, cx);
            shown.says_the_piano(piano);
            let facts = match piano {
                true => "Bars 5 to 8, right hand, half speed. The music waits for each note",
                false => "Bars 5 to 8, right hand, half speed",
            };
            shown.says_all(&[
                "An exercise is ready for you",
                &piece.title,
                facts,
                "Why: These bars go by too fast.",
                "Or carry on where you stopped",
            ]);
            assert!(shown.has("excerpt-bars"), "its bars are not drawn");
            let (instead, start) = match piano {
                true => (
                    "the left hand of bars 9 to 12, slowly",
                    "Start the exercise",
                ),
                false => ("listen from bar 9", "Listen to it"),
            };
            shown.says_all(&[&format!("{}: {instead}", piece.title), start]);
            for other in ["home-main", "home-exercises", "exercise-done"] {
                assert!(!shown.has(other), "{other}");
            }

            shown.click("exercise-start");
            let set = "5 to 8, Right, 50 %, waits: true";
            let wanted = match piano {
                true => format!("start {} at {set}", piece.title),
                false => format!("hear {} at {set}", piece.title),
            };
            assert_eq!(shown.asked(), [wanted]);
            shown.settle();
            let wanted = if piano {
                State::Started
            } else {
                State::Waiting
            };
            assert_eq!(state(&world, &id), wanted, "with a piano: {piano}");
            shown.click("exercise-instead-go");
            let wanted = match piano {
                true => format!("carry on with {}", piece.title),
                false => format!("listen to {} from its place", piece.title),
            };
            assert_eq!(shown.asked(), [wanted]);
        }
    }

    /// The main card of an exercise, as [`Shown::card`] says it, without a piano and with one.
    const HEARD: &str =
        "Listen to it, outlined | You need a piano to play this exercise. | How to connect";
    const STARTED: &str = "Start the exercise, filled";

    /// The home screen of `world`, with one exercise prepared.
    fn with_an_exercise<'a>(world: &World, piano: bool, cx: &'a mut TestAppContext) -> Shown<'a> {
        publish(world);
        let piece = begin(world, TODAY - 60);
        prepare(world, &piece, 1);
        offering(world, piano, cx)
    }

    #[gpui_kit::test]
    fn without_a_piano_the_card_says_by_its_button_that_one_is_needed(cx: &mut TestAppContext) {
        let world = World::new();
        let mut shown = with_an_exercise(&world, false, cx);
        assert_eq!(shown.card("exercise-start"), HEARD);
        shown.click("no-piano-connect");
        assert_eq!(shown.asked(), ["piano"]);
    }

    #[gpui_kit::test]
    fn with_a_piano_the_card_only_starts_the_exercise(cx: &mut TestAppContext) {
        let world = World::new();
        let mut shown = with_an_exercise(&world, true, cx);
        assert_eq!(shown.card("exercise-start"), STARTED);
        assert!(!shown.has("no-piano"));
    }

    #[gpui_kit::test]
    fn a_piano_plugged_in_while_the_page_shows_has_the_card_start(cx: &mut TestAppContext) {
        let world = World::new();
        let mut shown = with_an_exercise(&world, false, cx);
        let before = shown.card("exercise-start");
        shown.plugged.set(true);
        shown.wait();
        assert_eq!([before, shown.card("exercise-start")], [HEARD, STARTED]);
        shown.click("exercise-start");
        let asked = shown.asked();
        assert!(asked[0].starts_with("start "), "{asked:?}");
    }

    #[gpui_kit::test]
    fn a_piano_unplugged_while_the_page_shows_has_the_card_say_so(cx: &mut TestAppContext) {
        let world = World::new();
        let mut shown = with_an_exercise(&world, true, cx);
        let before = shown.card("exercise-start");
        shown.plugged.set(false);
        shown.wait();
        assert_eq!([before, shown.card("exercise-start")], [STARTED, HEARD]);
        shown.click("exercise-start");
        let asked = shown.asked();
        assert!(asked[0].starts_with("hear "), "{asked:?}");
    }

    #[gpui_kit::test]
    fn the_card_of_a_piece_says_that_a_piano_is_needed_too(cx: &mut TestAppContext) {
        for (played, piano, wanted) in [
            (
                true,
                false,
                "Listen to it, outlined | You need a piano to play it yourself. What you learned is \
                 kept. | How to connect",
            ),
            (true, true, "Carry on, filled"),
            (
                false,
                false,
                "Start by listening, outlined | You need a piano to play it yourself. Listening needs \
                 none. | How to connect",
            ),
            (
                false,
                true,
                "Start here, filled | Short and slow, for a very first time at the piano.",
            ),
        ] {
            let world = World::new();
            publish(&world);
            if played {
                begin(&world, TODAY - 60);
            }
            let mut shown = home(&world, piano, None, cx);
            assert_eq!(shown.card("home-main"), wanted);
        }
    }

    #[gpui_kit::test]
    fn what_a_piano_is_needed_for_is_said_once_on_the_page(cx: &mut TestAppContext) {
        for (played, prepared) in [(true, true), (true, false), (false, false)] {
            let world = World::new();
            publish(&world);
            if played {
                let piece = begin(&world, TODAY - 60);
                if prepared {
                    prepare(&world, &piece, 1);
                }
            }
            let mut shown = offering(&world, false, cx);
            let says = ["hello-line", "home-why", "no-piano-words"].map(|id| {
                let words = shown.label(id);
                let its = ["need a piano", "your piano", "yourself"];
                (id, its.iter().any(|it| words.contains(it)))
            });
            let wanted = [
                ("hello-line", false),
                ("home-why", true),
                ("no-piano-words", false),
            ];
            assert_eq!(says, wanted, "played: {played}, prepared: {prepared}");
            let ways =
                |window: &mut Window, _: &mut App| window.find_all_by_label("How to connect").len();
            assert_eq!(shown.cx.update(ways), 1);
            // The notice is still there.
            assert!(shown.has("no-piano") && shown.has("no-piano-words"));
        }
    }

    #[gpui_kit::test]
    fn the_need_of_a_piano_is_in_view_under_a_long_title_and_a_long_reason(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        publish(&world);
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        let tune = std::fs::read_to_string(root.join("notes-to-read.musicxml")).unwrap();
        let title = "Variations on a Slow Dance from the Old Mill, for Two Hands, in the Style of a \
                     Lullaby";
        let file = world.home.path().join("long.musicxml");
        std::fs::write(&file, tune.replace("Notes to read", title)).unwrap();
        let piece = world.library().import(&file).unwrap();
        assert_eq!(piece.title, title);
        let one = Exercise {
            why: "Slowly ".repeat(28),
            ..exercise(&piece, 1)
        };
        exercises::add(&prepared_in(&world), one).unwrap();
        let mut shown = offering(&world, false, cx);
        for size in SIZES {
            shown.resize(size);
            for id in [
                "hello-title",
                "exercise-start",
                "home-why",
                "no-piano-connect",
            ] {
                assert!(shown.sees(id), "{id} at {size:?}");
            }
        }
    }

    #[gpui_kit::test]
    fn without_an_exercise_the_page_is_the_one_it_was(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        begin(&world, TODAY - 60);
        let places = |shown: &mut Shown| {
            let ids = [
                "hello-title",
                "home-hero",
                "home-main",
                "home-pieces",
                "home-levels",
            ];
            ids.map(|id| shown.cx.update(|window, _| window.find(id).bounds()))
        };
        let before = places(&mut home(&world, true, None, cx));
        let mut shown = offering(&world, true, cx);
        assert_eq!(places(&mut shown), before);
        assert!(!shown.has("exercise-instead") && !shown.has("exercise-arrived"));
    }

    #[gpui_kit::test]
    fn who_never_played_has_the_exercise_and_a_way_to_a_first_piece(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        let piece = world.library().import(&file()).unwrap();
        prepare(&world, &piece, 1);
        let mut shown = offering(&world, true, cx);
        shown.says_all(&["An exercise is ready for you", "Choose a piece"]);
        assert!(!shown.says("Play your first piece") && !shown.has("home-choose"));
        shown.click("exercise-instead-go");
        let asked = shown.asked();
        assert!(asked[0].starts_with("pieces"), "{asked:?}");
    }

    #[gpui_kit::test]
    fn the_first_prepared_is_first_and_three_are_shown(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        let piece = begin(&world, TODAY - 60);
        let ids: Vec<_> = (0..5).map(|_| prepare(&world, &piece, 7)).collect();
        let mut shown = offering(&world, true, cx);
        let rows = |shown: &mut Shown| {
            let there = ids.iter().filter(|id| {
                let row = SharedString::from(format!("exercise-{id}"));
                shown.has(row)
            });
            there.cloned().collect::<Vec<_>>()
        };
        shown.says_all(&["Five exercises are ready for you", "Show 2 more"]);
        assert_eq!(rows(&mut shown), ids[1..3]);
        shown.click("exercises-more");
        assert_eq!(rows(&mut shown), ids[1..]);
        assert!(!shown.has("exercises-more"));
        let third = SharedString::from(format!("exercise-{}-refuse", ids[2]));
        shown.click(third);
        shown.settle();
        assert_eq!(state(&world, &ids[2]), State::PutAside);
        assert_eq!(state(&world, &ids[0]), State::Waiting);
        assert_eq!(rows(&mut shown).len(), 3);
        shown.click("exercise-start");
        shown.settle();
        assert_eq!(state(&world, &ids[0]), State::Started, "not the first one");
    }

    #[gpui_kit::test]
    fn no_thanks_puts_it_aside_for_good_unless_undone(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        let piece = begin(&world, TODAY - 60);
        let id = prepare(&world, &piece, 1);
        let mut shown = offering(&world, true, cx);
        shown.click("exercise-refuse");
        shown.settle();
        shown.says_all(&[
            "Carry on where you stopped",
            "This exercise will not be offered again",
        ]);
        assert!(!shown.has("exercise-start"));
        assert_eq!(state(&world, &id), State::PutAside);

        shown.click("exercise-refused-action");
        shown.settle();
        assert!(shown.has("exercise-start") && !shown.has("exercise-refused"));
        assert_eq!(state(&world, &id), State::Waiting);

        // Once the page is left, there is nothing to undo any more.
        shown.click("exercise-refuse");
        shown.settle();
        shown.home.update(shown.cx, |home, cx| home.leave(cx));
        shown.home.update(shown.cx, |home, cx| home.enter(cx));
        shown.settle();
        assert!(!shown.has("exercise-start") && !shown.has("exercise-refused"));
    }

    #[gpui_kit::test]
    fn each_one_put_aside_can_be_undone_even_once_another_arrived(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        let piece = begin(&world, TODAY - 60);
        let ids = [1, 2].map(|at| prepare(&world, &piece, at));
        let mut shown = offering(&world, true, cx);
        for _ in 0..2 {
            shown.click("exercise-refuse");
            shown.settle();
        }
        let states = |world: &World| ids.each_ref().map(|id| state(world, id));
        assert_eq!(states(&world), [State::PutAside; 2]);
        prepare(&world, &piece, 3);
        shown.settle();
        shown.click("exercise-arrived-action");
        shown.settle();
        shown.click("exercise-refused-action");
        shown.settle();
        assert_eq!(states(&world), [State::PutAside, State::Waiting]);
        shown.click("exercise-refused-action");
        shown.settle();
        assert_eq!(states(&world), [State::Waiting; 2]);
        assert!(!shown.has("exercise-refused"));
    }

    #[gpui_kit::test]
    fn the_second_click_of_a_double_one_puts_no_other_aside(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        let piece = begin(&world, TODAY - 60);
        let ids = [1, 2].map(|at| prepare(&world, &piece, at));
        let mut shown = offering(&world, true, cx);
        for click_count in [1, 2] {
            let button = |window: &mut Window, _: &mut App| window.find("exercise-refuse").bounds();
            let position = shown.cx.update(button).center();
            let (button, modifiers) = (MouseButton::Left, Modifiers::default());
            shown.cx.simulate_event(MouseDownEvent {
                position,
                button,
                modifiers,
                click_count,
                first_mouse: false,
            });
            shown.cx.simulate_event(MouseUpEvent {
                position,
                button,
                modifiers,
                click_count,
            });
            shown.settle();
        }
        assert_eq!(state(&world, &ids[0]), State::PutAside);
        assert_eq!(state(&world, &ids[1]), State::Waiting, "it was not refused");
    }

    /// The list has another file of the piece since: bars are found by their names, or it is not opened.
    #[gpui_kit::test]
    fn an_exercise_on_a_piece_that_changed_opens_the_bars_it_names(cx: &mut TestAppContext) {
        for (first, last, opens) in [("5", "8", true), ("95", "98", false)] {
            let world = World::new();
            publish(&world);
            let piece = begin(&world, TODAY - 60);
            let one = Exercise {
                first_bar: first.to_owned(),
                last_bar: last.to_owned(),
                measures: (0, 3),
                origin: Some(Origin {
                    repository: "a list".to_owned(),
                    key: "a piece".to_owned(),
                    sha256: Some("0".repeat(64)),
                    extra: Default::default(),
                }),
                ..exercise(&piece, 1)
            };
            exercises::add(&prepared_in(&world), one).unwrap();
            let mut shown = offering(&world, true, cx);
            assert_eq!(shown.has("excerpt-bars"), opens, "bars {first} to {last}");
            shown.click("exercise-start");
            shown.settle();
            let wanted = match opens {
                true => vec![format!(
                    "start {} at 5 to 8, Right, 50 %, waits: true",
                    piece.title
                )],
                false => Vec::new(),
            };
            assert_eq!(shown.asked(), wanted);
            let wanted = if opens {
                State::Started
            } else {
                State::Waiting
            };
            assert_eq!(state(&world, "1"), wanted);
        }
    }

    #[gpui_kit::test]
    fn one_that_arrives_is_said_and_moves_nothing_until_it_is_asked_for(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        let piece = begin(&world, TODAY - 60);
        let mut shown = offering(&world, true, cx);
        let hero = |shown: &mut Shown| {
            let main = |window: &mut Window, _: &mut App| window.find("home-main").bounds();
            shown.cx.update(main)
        };
        let before = hero(&mut shown);
        prepare(&world, &piece, 1);
        shown.settle();
        shown.says_all(&[
            "Carry on where you stopped",
            "An exercise is ready for you",
            "Show it",
        ]);
        assert!(!shown.has("exercise-start"), "the page changed by itself");
        assert_eq!(hero(&mut shown), before);
        shown.click("exercise-arrived-action");
        shown.settle();
        assert!(shown.has("exercise-start") && !shown.has("exercise-arrived"));

        // The next one has its place at the next visit, without a word.
        prepare(&world, &piece, 2);
        shown.settle();
        assert!(shown.has("exercise-arrived") && !shown.has("home-exercises"));
        shown.home.update(shown.cx, |home, cx| home.leave(cx));
        shown.home.update(shown.cx, |home, cx| home.enter(cx));
        shown.settle();
        assert!(shown.has("home-exercises") && !shown.has("exercise-arrived"));
    }

    #[gpui_kit::test]
    fn one_taken_back_by_a_command_is_not_offered_any_more(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        let piece = begin(&world, TODAY - 60);
        let id = prepare(&world, &piece, 1);
        let mut shown = offering(&world, true, cx);
        assert!(shown.has("exercise-start"));
        exercises::remove(&prepared_in(&world), &id).unwrap();
        shown.settle();
        assert!(!shown.has("exercise-start") && shown.has("home-main"));
    }

    #[gpui_kit::test]
    fn a_piece_removed_since_is_said_with_the_way_to_get_it_back(cx: &mut TestAppContext) {
        for listed in [true, false] {
            let world = World::new();
            publish(&world);
            let piece = begin(&world, TODAY - 60);
            let mut one = exercise(&piece, 1);
            if listed {
                let own = world.repositories.list().remove(0).id;
                one.origin = Some(Origin {
                    repository: own,
                    key: "0".to_owned(),
                    sha256: None,
                    extra: Default::default(),
                });
            }
            exercises::add(&prepared_in(&world), one).unwrap();
            world.library().remove(&piece.id).unwrap();
            let mut shown = offering(&world, true, cx);
            shown.says_all(&["An exercise needs a piece you removed"]);
            assert!(!shown.has("exercise-start") && shown.has("home-main"));
            shown.says_all(&[if listed {
                "Get it back"
            } else {
                "Add the file"
            }]);
            shown.click("exercise-1-gone-get");
            shown.settle();
            if listed {
                assert!(shown.has("exercise-start"), "the piece is back");
                assert!(!shown.has("exercise-1-gone"));
            } else {
                assert_eq!(shown.asked(), ["pieces None"]);
                shown.click("exercise-1-gone-refuse");
                assert!(!shown.has("exercise-1-gone"));
            }
        }
    }

    #[gpui_kit::test]
    fn one_done_today_is_a_line_that_offers_it_again_until_it_is_hidden(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        let piece = begin(&world, TODAY - 60);
        for (at, done) in [(1, TODAY - 2 * DAY), (2, TODAY)] {
            let one = Exercise {
                finished: Some(done * 1_000),
                ..exercise(&piece, at)
            };
            exercises::add(&prepared_in(&world), one).unwrap();
        }
        days(&world, 0, cx);
        let mut shown = offering(&world, true, cx);
        shown.says_all(&["Exercise done today", "Carry on where you stopped"]);
        shown.says_all(&[&format!(
            "{}: bars 5 to 8, right hand, half speed, three times in a row without a mistake.",
            piece.title
        )]);
        shown.click("exercise-again");
        assert!(shown.asked()[0].starts_with("start"));
        shown.click("exercise-hide");
        shown.settle();
        assert!(!shown.has("exercise-done"), "another day's is shown, or it");
        let mut again = offering(&world, true, cx);
        assert!(!again.has("exercise-done"), "it comes back");
    }

    #[gpui_kit::test]
    fn exercises_that_cannot_be_read_leave_the_page_as_it_was(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        begin(&world, TODAY - 60);
        let folder = prepared_in(&world);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(exercises::file(&folder), "{ not json").unwrap();
        let mut shown = offering(&world, true, cx);
        assert!(shown.has("home-main") && !shown.has("exercise-start"));
    }

    #[gpui_kit::test]
    fn a_refusal_that_cannot_be_kept_does_not_hide_the_exercise(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        let piece = begin(&world, TODAY - 60);
        prepare(&world, &piece, 1);
        let mut shown = offering(&world, true, cx);
        // A folder where the new file is written first: nobody can write there, whoever runs this.
        let beside = format!("exercises.json.{}.tmp", std::process::id());
        std::fs::create_dir(prepared_in(&world).join(beside)).unwrap();
        shown.click("exercise-refuse");
        shown.settle();
        assert!(shown.has("exercise-start"), "it is lost to the player");
        assert!(!shown.has("exercise-refused"), "it is said to be refused");
    }

    /// Everything at its longest: the page scrolls to its last control, which can be used.
    #[gpui_kit::test]
    fn the_page_scrolls_to_its_last_control_with_five_long_exercises(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world);
        let piece = begin(&world, TODAY - 60);
        for at in 1..=5 {
            let one = Exercise {
                why: "Slowly ".repeat(28),
                ..exercise(&piece, at)
            };
            exercises::add(&prepared_in(&world), one).unwrap();
        }
        for size in SIZES {
            let mut shown = offering(&world, true, cx);
            shown.resize(size);
            for id in ["hello-title", "exercise-why", "exercise-start"] {
                assert!(shown.sees(id), "{id} at {size:?}");
            }
            shown.turn(-10_000.);
            shown.settle();
            assert!(shown.sees("home-level-5"), "at {size:?}");
            shown.click("home-level-5");
            assert_eq!(shown.asked(), ["pieces Some(5)"], "at {size:?}");
        }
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
