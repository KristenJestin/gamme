//! The page of a piece, between its choice and the play screen (design §8.2). Its first card, lit, plays the
//! whole piece, as it is set there: the hands, the speed, the wait, then one large button. Beside it are the
//! two other ways to play: led by the guide, and a few bars again and again. Each opens the play screen in
//! its own [`Way`].
//!
//! Under them, what is seldom changed: which hand plays each row of the music; and what was done of the
//! piece: its best scores, the stars earned.
//!
//! What is chosen here is kept with the piece at once (`library.rs`, `piece_saves.rs`): it is what the play
//! screen starts with, and what is chosen there is here on the way back.
//!
//! Without a piano, the same ways listen, and say so.

use std::collections::BTreeMap;

use gpui_design_system::color::mix;
use gpui_design_system::{
    Button, Icon, Palette, Switch, Type as _, hoverable, icon, palette, space,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::{self, Air, Display as _, Face, surface};
use crate::doc_page::OpenPiano;
use crate::glow::glow;
use crate::icons;
use crate::learning::{Learning, Standing, Wanted};
use crate::library::{Library, Piece};
use crate::main_button::MainButton;
use crate::piano_here;
use crate::piece_saves::{self, Unsaved};
use crate::play_parts::{Choices, One, ink, narrow};
use crate::play_screen::HANDS_UNFIT;
use crate::play_view::hands_words;
use crate::practice::{Choice, Chosen, Playing, SPEEDS};
use crate::progress::{OneHand, Progress};
use crate::run_end::star_icons;
use crate::shelf::Shelf;
use crate::shelf_view::is_narrow;
use crate::tally::grouped;
use crate::timeline::{Hand, PartHand};
use crate::top_bar::TopBar;
use crate::way::Way;

/// Under this width, two cards have no room side by side.
const TIGHT: Pixels = px(760.);

/// Under this width, what the stars are for is a little smaller.
const CLOSE: Pixels = px(1_000.);

/// How wide the words before a choice are, so that the choices begin at one place.
const ABOUT: Pixels = px(64.);

/// The page asks to go back to where it was opened from.
pub struct Back;

/// The page asks for its piece to be opened this way.
pub struct Open(pub Way);

pub struct PiecePage {
    shelf: Entity<Shelf>,
    /// With the hands and the setting chosen last, here or as it was played.
    piece: Piece,
    /// The page it was opened from, as its way back says it.
    from: &'static str,
    learning: Entity<Learning>,
    /// What was kept of its runs; none until it is read.
    progress: Option<Progress>,
    /// How many times something was chosen here: what was read of the piece before is then late.
    choices: u64,
    focus: FocusHandle,
    _reading: Task<()>,
}

impl EventEmitter<Back> for PiecePage {}
impl EventEmitter<OpenPiano> for PiecePage {}
impl EventEmitter<Open> for PiecePage {}

/// Which hands have notes, right and left: both, as long as it is not known.
fn hands(standing: Option<&Standing>) -> [bool; 2] {
    standing.map_or([true, true], |standing| standing.hands)
}

/// What is known of the piece, under its title: "Carl Czerny, 24 bars, 2 of 6 parts learned".
fn by(composer: Option<&str>, standing: Option<&Standing>) -> String {
    let mut by: Vec<String> = composer.map(str::to_owned).into_iter().collect();
    if let Some(standing) = standing {
        by.push(match standing.count {
            1 => "1 bar".to_owned(),
            count => format!("{count} bars"),
        });
        if standing.learnt > 0 {
            by.push(format!(
                "{} of {} parts learned",
                standing.learnt, standing.parts
            ));
        }
    }
    by.join(", ")
}

/// The hands there are to play, or to hear without a piano, of a piece whose hands have notes as `has` says.
fn offered([right, left]: [bool; 2], piano: bool) -> Vec<Playing> {
    let all = [
        (Playing::Right, right),
        (Playing::Left, left),
        (Playing::Both, right && left),
        (Playing::Listen, piano),
    ];
    let there = all.into_iter().filter(|(_, is_there)| *is_there);
    there.map(|(playing, _)| playing).collect()
}

/// What happens once it starts, under the title of the main card.
fn what_happens(set: Choice, has: [bool; 2], piano: bool) -> String {
    let both = has == [true, true];
    let who = match set.playing {
        _ if !piano => {
            return "No piano is connected: the computer plays, and nothing is counted.".to_owned();
        }
        Playing::Listen if both => {
            return "The computer plays both hands. You only listen.".to_owned();
        }
        Playing::Listen => return "The computer plays it. You only listen.".to_owned(),
        Playing::Right if both => "You play the right hand, the computer plays the left.",
        Playing::Left if both => "You play the left hand, the computer plays the right.",
        Playing::Right => "You play the right hand.",
        Playing::Left => "You play the left hand.",
        Playing::Both => "You play both hands.",
    };
    let flows = match set.wait {
        true => "The music stops at each note until you play it.",
        false => "The music keeps going, even if you miss a note.",
    };
    format!("{who} {flows}")
}

/// "Upper row": the staff `at` of `count`.
fn row_name(at: usize, count: usize) -> String {
    match (count, at) {
        (1, _) => "The only row".to_owned(),
        (2, 0) => "Upper row".to_owned(),
        (2, _) => "Lower row".to_owned(),
        (3, 0) => "Top row".to_owned(),
        (3, 1) => "Middle row".to_owned(),
        (3, _) => "Bottom row".to_owned(),
        (_, at) => format!("Row {}", at + 1),
    }
}

/// What the rows are, and when to change the hand of one; `written` for a piece that has a score.
fn rows_words(written: bool, count: usize) -> String {
    let some = match count {
        1 => "one".to_owned(),
        2 => "two".to_owned(),
        3 => "three".to_owned(),
        4 => "four".to_owned(),
        count => count.to_string(),
    };
    let s = if count == 1 { "" } else { "s" };
    let what = match written {
        true => format!("The music is written on {some} row{s} of lines."),
        false => format!("The piece has {some} track{s}."),
    };
    format!("{what} Change a hand only if the app gives you the notes of the wrong one.")
}

/// A speed, as a sentence says it.
fn speed_words(speed: u32) -> String {
    match speed {
        50 => "half speed".to_owned(),
        100 => "full speed".to_owned(),
        speed => format!("{speed} % speed"),
    }
}

/// The best scores of the whole piece with `hands`, a line for each speed: "Both hands, half speed:
/// 30 100 points.".
fn best_lines(hands: &str, best: &BTreeMap<u32, u64>) -> Vec<String> {
    let line = |(speed, score): (&u32, &u64)| {
        format!(
            "{hands}, {}: {} points.",
            speed_words(*speed),
            grouped(*score)
        )
    };
    best.iter().map(line).collect()
}

/// The best scores to be told, or that there is none, of a piece whose hands have notes and whose rows are
/// given as `rows` says. As long as the music is not read, nothing is: which hand a score is of is not known.
/// Read, and it cannot be, they are of the whole piece, no hand said.
fn best_scores(
    progress: &Progress,
    rows: Option<([bool; 2], Vec<PartHand>)>,
    is_read: bool,
) -> Vec<String> {
    let mut lines = Vec::new();
    match rows {
        None if !is_read => return lines,
        None => lines.extend(best_lines("Whole piece", &progress.best)),
        Some((has, rows)) => {
            let whole = match has {
                [true, false] => Playing::Right,
                [false, true] => Playing::Left,
                _ => Playing::Both,
            };
            for playing in [Playing::Right, Playing::Left] {
                let hand = OneHand::of(playing, &rows).filter(|_| whole == Playing::Both);
                if let Some(hand) = hand {
                    let hands = hands_words(playing, false);
                    lines.extend(best_lines(hands, &progress.bests_of(&hand)));
                }
            }
            lines.extend(best_lines(hands_words(whole, false), &progress.best));
        }
    }
    if lines.is_empty() {
        lines.push("None yet. Play the whole piece to its end, without the wait.".to_owned());
    }
    lines
}

/// The staves of a piece of `count`, the staff `at` drawn darker than the others.
fn drawn_rows(at: usize, count: usize, p: &Palette) -> Div {
    let staff = |of: usize| {
        let line = if of == at { p.text } else { p.line2 };
        let lines = (0..5).map(move |_| div().h(px(1.)).w_full().bg(line));
        div().flex().flex_col().gap(px(1.5)).children(lines)
    };
    div()
        .flex_none()
        .w(px(60.))
        .flex()
        .flex_col()
        .gap(px(5.))
        .children((0..count).map(staff))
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
        let mut page = Self {
            shelf,
            piece,
            from,
            learning,
            progress: None,
            choices: 0,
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

    /// Has the piece read: how it is set, where the player stands in it, and what its runs earned.
    fn look(&mut self, cx: &mut Context<Self>) {
        let shelf = self.shelf.read(cx);
        let listed = shelf.pieces.iter().find(|piece| piece.id == self.piece.id);
        if let Some(listed) = listed.cloned() {
            // The listing may date from before what was chosen last.
            self.piece = Piece {
                hands: self.piece.hands.take(),
                practice: self.piece.practice,
                ..listed
            };
        }
        let (library, store) = (shelf.library().cloned(), shelf.store().cloned());
        self.learn(cx);
        let (id, choices) = (self.piece.id.clone(), self.choices);
        self._reading = cx.spawn(async move |this, cx| {
            let (progress, piece) = cx
                .background_executor()
                .spawn(async move {
                    let progress = store.map(|store| store.load(&id));
                    (progress, library.and_then(|library| library.piece(&id)))
                })
                .await;
            this.update(cx, |this, cx| {
                if progress.is_some() {
                    this.progress = progress;
                }
                if let Some(piece) = piece.filter(|_| this.choices == choices) {
                    let given = this.piece.hands != piece.hands;
                    (this.piece.hands, this.piece.practice) = (piece.hands, piece.practice);
                    if given {
                        this.learn(cx);
                    }
                }
                cx.notify();
            })
            .ok();
        });
    }

    /// Has where the player stands read, with the hands the piece has now.
    fn learn(&self, cx: &mut Context<Self>) {
        let shelf = self.shelf.read(cx);
        let wanted = shelf
            .library()
            .map(|library| Wanted::piece(library, &self.piece, false));
        let store = shelf.store().cloned();
        self.learning.update(cx, |learning, cx| {
            learning.show(wanted.into_iter().collect(), store, cx);
        });
    }

    /// How the player set the piece, one never set included: what it is opened with, saved or not.
    pub fn own(&self) -> Choice {
        self.piece.practice.unwrap_or(Choice::FIRST)
    }

    /// How it is played as it is set, with the hands that have notes.
    fn setting(&self, cx: &App) -> Choice {
        let standing = self.learning.read(cx).standing(&self.piece.id);
        Choice::of(self.piece.practice, hands(standing))
    }

    /// Sets the piece otherwise, and keeps it so.
    fn set(&mut self, chosen: Chosen, cx: &mut Context<Self>) {
        let now = self.own().with(chosen);
        self.choices += 1;
        self.piece.practice = Some(now);
        if let Some(library) = self.shelf.read(cx).library().cloned() {
            library.give_practice(&self.piece.id, chosen, now);
            let what = Unsaved::Practice;
            piece_saves::keep_given(&library, &self.piece, what, Library::keep_practice, cx);
        }
        cx.notify();
    }

    /// The hand of each row: those the player gave, where they fit the piece, else as they are guessed.
    fn hands_given(&self, standing: &Standing) -> Vec<PartHand> {
        let rows = &standing.rows;
        let given = self.piece.hands.as_ref();
        match given.filter(|hands| hands.len() == rows.len()) {
            Some(hands) => hands.clone(),
            None => rows.iter().map(|row| row.hand).collect(),
        }
    }

    /// Gives a row to another hand, and keeps it so.
    fn give(&mut self, row: usize, hand: PartHand, cx: &mut Context<Self>) {
        let Some(standing) = self.learning.read(cx).standing(&self.piece.id) else {
            return;
        };
        let mut hands = self.hands_given(standing);
        match hands.get_mut(row) {
            Some(slot) if *slot != hand => *slot = hand,
            _ => return,
        }
        self.choices += 1;
        self.piece.hands = Some(hands.clone());
        if let Some(library) = self.shelf.read(cx).library().cloned() {
            library.give_hands(&self.piece.id, hands);
            let what = Unsaved::Hands;
            piece_saves::keep_given(&library, &self.piece, what, Library::keep_hands, cx);
        }
        self.learn(cx);
        cx.notify();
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

    /// One of the choices of the main card: what it is about, then `of`.
    fn row(about: &'static str, of: Vec<AnyElement>, air: Air, p: &Palette) -> Div {
        div()
            .max_w_full()
            .mt(px(air.pick([10., 10., 14., 14.])))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(14.))
            .face(display::BODY)
            .child(
                div()
                    .w(ABOUT)
                    .text_right()
                    .whitespace_nowrap()
                    .text_color(p.mute)
                    .child(about),
            )
            .children(of)
    }

    /// The whole piece: how it is set, and the page's one large button.
    fn whole(
        &self,
        has: [bool; 2],
        piano: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (p, air, short) = (palette(cx), Air::of(window), narrow(window));
        let set = self.setting(cx);
        let listens = !piano || set.playing == Playing::Listen;
        let title = match listens {
            true => "Hear the whole piece",
            false => "Play the whole piece",
        };
        let words = what_happens(set, has, piano);

        let offered = offered(has, piano);
        // Without a piano, what is heard when nothing is played is both hands.
        let shown = match set.playing {
            Playing::Listen if !piano => Playing::Both,
            playing => playing,
        };
        let chosen = offered.iter().position(|playing| *playing == shown);
        let one = |playing: &Playing| One {
            id: match playing {
                Playing::Right => "piece-right",
                Playing::Left => "piece-left",
                Playing::Both => "piece-both",
                Playing::Listen => "piece-listen",
            }
            .into(),
            label: hands_words(*playing, short).into(),
            hands: Some(*playing),
        };
        let about = if piano { "You play" } else { "You hear" };
        let this = cx.entity().downgrade();
        let hands = Choices::new(
            "piece-hands",
            about,
            offered.iter().map(one).collect(),
            chosen.unwrap_or(0),
            move |at, _, cx| {
                let playing = offered[at];
                this.update(cx, |this, cx| this.set(Chosen::Playing(playing), cx))
                    .ok();
            },
        );

        let one = |speed: u32| One {
            id: format!("piece-speed-{speed}").into(),
            label: format!("{speed} %").into(),
            hands: None,
        };
        let chosen = SPEEDS.iter().position(|speed| *speed == set.speed);
        let this = cx.entity().downgrade();
        let speeds = Choices::new(
            "piece-speed",
            "Speed",
            SPEEDS.into_iter().map(one).collect(),
            chosen.unwrap_or(0),
            move |at, _, cx| {
                let speed = SPEEDS[at];
                this.update(cx, |this, cx| this.set(Chosen::Speed(speed), cx))
                    .ok();
            },
        );
        let wait = (!listens).then(|| {
            Switch::new("piece-wait", set.wait, "Wait for me")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.set(Chosen::Wait(!this.own().wait), cx);
                }))
                .into_any_element()
        });
        let speeds = [speeds.into_any_element()].into_iter().chain(wait);

        let start = MainButton::new("piece-start", "Start")
            .leading(Icon::Play)
            .on_click(cx.listener(|this, _, _, cx| this.open(Way::Whole, cx)));
        let connect = (!piano).then(|| {
            MainButton::beside("piece-connect", "How to connect a piano")
                .leading(icons::PLUG)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenPiano)))
        });
        let light = glow("piece-glow", px(28.), window, cx);
        div()
            .id("piece-whole")
            .relative()
            .w_full()
            .px(px(air.pick([24., 28., 32., 32.])))
            .py(px(air.pick([14., 18., 26., 26.])))
            .rounded(px(28.))
            .bg(surface(&p))
            .border_1()
            .border_color(p.line)
            .text_color(p.text)
            .child(light)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_col()
                    .items_center()
                    .text_center()
                    .child(
                        div()
                            .id("piece-whole-title")
                            .aria_label(title)
                            .face(air.pick([
                                Face(23., 30.),
                                Face(23., 30.),
                                Face(27., 34.),
                                Face(27., 34.),
                            ]))
                            .semibold()
                            .child(title)
                            .test_support(),
                    )
                    .child(
                        div()
                            .id("piece-whole-words")
                            .aria_label(words.clone())
                            .max_w_full()
                            .face(display::BODY)
                            .text_color(p.mute)
                            .child(words)
                            .test_support(),
                    )
                    .child(Self::row(about, vec![hands.into_any_element()], air, &p))
                    .child(Self::row("Speed", speeds.collect(), air, &p))
                    .child(
                        div()
                            .mt(px(air.pick([14., 14., 20., 20.])))
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .gap(px(12.))
                            .child(start)
                            .children(connect),
                    ),
            )
            .test_support()
            .into_any_element()
    }

    /// Another way to play: the whole card is its button.
    fn other(
        (id, glyph): (&'static str, Icon),
        (title, words): (&'static str, &'static str),
        way: Way,
        air: Air,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let card = div()
            .id(id)
            .aria_label(title)
            .flex()
            .flex_col()
            .min_w_0()
            .px(px(24.))
            .py(px(air.pick([18., 22., 22., 22.])))
            .rounded(px(20.))
            .bg(surface(&p))
            .border_1()
            .cursor_pointer()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .face(display::SECTION)
                    .semibold()
                    .text_color(p.text)
                    .child(
                        icon(glyph)
                            .flex_none()
                            .size(px(18.))
                            .text_color(ink(Hand::Right, &p)),
                    )
                    .child(title),
            )
            .child(
                div()
                    .id(SharedString::from(format!("{id}-words")))
                    .aria_label(words)
                    .mt(px(4.))
                    .face(display::BODY)
                    .text_color(p.mute)
                    .child(words)
                    .test_support(),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.open(way, cx)));
        hoverable(card, move |card, hover| {
            card.border_color(mix(p.line, p.focus_line, hover))
        })
        .into_any_element()
    }

    /// A card of what is seldom looked at: its title, then the rest.
    fn quiet(id: &'static str, title: &'static str, p: &Palette) -> Div {
        div()
            .w_full()
            .mt(px(16.))
            .px(px(24.))
            .py(px(22.))
            .rounded(px(20.))
            .bg(surface(p))
            .border_1()
            .border_color(p.line)
            .flex()
            .flex_col()
            .face(display::BODY)
            .text_color(p.text)
            .child(
                div()
                    .id(id)
                    .aria_label(title)
                    .face(display::SECTION)
                    .semibold()
                    .child(title)
                    .test_support(),
            )
    }

    /// Which hand plays each row of the music, or each track of a MIDI file; none before it is known.
    fn rows(&self, standing: &Standing, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (p, count) = (palette(cx), standing.rows.len());
        if count == 0 {
            return None;
        }
        let written = self.piece.kind.engraved();
        let hands = self.hands_given(standing);
        let mut rows: Vec<AnyElement> = Vec::new();
        for ((at, row), hand) in standing.rows.iter().enumerate().zip(hands) {
            let name = match written {
                true => row_name(at, count),
                false => row.name.clone(),
            };
            let all = [
                (PartHand::Right, "right", "Right hand", Some(Playing::Right)),
                (PartHand::Left, "left", "Left hand", Some(Playing::Left)),
                (
                    PartHand::Split,
                    "split",
                    "Both: high notes right, low notes left",
                    None,
                ),
            ];
            let one =
                |(_, id, label, hands): &(PartHand, &str, &'static str, Option<Playing>)| One {
                    id: format!("piece-row-{at}-{id}").into(),
                    label: (*label).into(),
                    hands: *hands,
                };
            let chosen = all.iter().position(|(of, ..)| *of == hand);
            let this = cx.entity().downgrade();
            let choices = Choices::new(
                format!("piece-row-{at}"),
                format!("Hand of: {name}"),
                all.iter().map(one).collect(),
                chosen.unwrap_or(0),
                move |chosen, _, cx| {
                    let hand = all[chosen].0;
                    this.update(cx, |this, cx| this.give(at, hand, cx)).ok();
                },
            );
            let row = div()
                .mt(px(14.))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(16.))
                .children(written.then(|| drawn_rows(at, count, &p)))
                .child(div().flex_1().min_w(px(160.)).medium().child(name))
                .child(choices);
            rows.push(row.into_any_element());
        }
        let given = self.piece.hands.as_ref();
        let unfit = given.is_some_and(|hands| hands.len() != count);
        let unfit = unfit.then(|| {
            div()
                .id("piece-hands-unfit")
                .aria_label(HANDS_UNFIT)
                .mt(px(8.))
                .child(HANDS_UNFIT)
                .test_support()
        });
        let words = rows_words(written, count);
        let card = Self::quiet("piece-rows-title", "Which hand plays what", &p)
            .child(
                div()
                    .id("piece-rows-words")
                    .aria_label(words.clone())
                    .text_color(p.mute)
                    .child(words)
                    .test_support(),
            )
            .children(unfit)
            .children(rows);
        Some(card.into_any_element())
    }

    /// What is said of them; nothing before they are read.
    fn bests(&self, standing: Option<&Standing>, piano: bool, cx: &App) -> AnyElement {
        let p = palette(cx);
        let rows = standing.map(|standing| (standing.hands, self.hands_given(standing)));
        let is_read = self.learning.read(cx).is_known(&self.piece.id);
        let progress = self.progress.as_ref();
        let lines = match (piano, progress) {
            (false, _) => vec!["Connect a piano to have a score.".to_owned()],
            (true, None) => Vec::new(),
            (true, Some(progress)) => best_scores(progress, rows, is_read),
        };
        let lines = lines.into_iter().enumerate().map(|(at, line)| {
            div()
                .id(SharedString::from(format!("piece-best-{at}")))
                .aria_label(line.clone())
                .child(line)
                .test_support()
        });
        Self::quiet("piece-bests", "Your best scores", &p)
            .children(lines)
            .into_any_element()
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
        let standing = self.learning.read(cx).standing(&self.piece.id).cloned();
        let has = hands(standing.as_ref());
        let learnt = standing.as_ref().is_some_and(|it| it.next.is_none());

        let back = Button::quiet("piece-back", self.from)
            .leading(Icon::Previous)
            .tooltip("Go back (Escape)")
            .on_click(cx.listener(|this, _, _, cx| this.back(cx)));
        let this = cx.entity().downgrade();
        let to_piano = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |_, cx| cx.emit(OpenPiano)).ok();
        };
        let chip = piano_here::chip(is_narrow(window), to_piano, cx);

        let title = self.piece.title.clone();
        let heading = div()
            .id("piece-title")
            .aria_label(title.clone())
            .max_w_full()
            .text_center()
            .face(air.pick([
                Face(27., 32.),
                Face(30., 36.),
                Face(36., 44.),
                Face(36., 44.),
            ]))
            .semibold()
            .text_color(p.text)
            .child(title)
            .test_support();
        let known = by(self.piece.composer.as_deref(), standing.as_ref());
        let known = div()
            .id("piece-by")
            .aria_label(known.clone())
            .max_w_full()
            .mt(px(air.pick([2., 4., 4., 4.])))
            .mb(px(air.pick([10., 14., 20., 20.])))
            .text_center()
            .face(display::BODY)
            .text_color(p.mute)
            // Its room, until it is known.
            .min_h(px(display::BODY.1))
            .child(known)
            .test_support();

        let whole = self.whole(has, piano, window, cx);
        let (guide, way) = match piano {
            true => ("Guide me step by step", Way::Guide),
            false => ("Hear it step by step", Way::HearNext),
        };
        let steps = match (learnt, has) {
            (true, _) => "You learned every part.",
            (false, [true, true]) => {
                "Four bars at a time: one hand, the other, then both. The app says what comes next."
            }
            (false, _) => "Four bars at a time. The app says what comes next.",
        };
        let glyph = ("piece-guide", icons::STEPS);
        let guide = Self::other(glyph, (guide, steps), way, air, cx);
        let repeat = "You choose the bars. They come again and again until you stop.";
        let repeat = Self::other(
            ("piece-repeat", icons::REPEAT),
            ("Repeat a few bars", repeat),
            Way::Bars,
            air,
            cx,
        );
        let others = div()
            .w_full()
            .mt(px(16.))
            .grid()
            .grid_cols(if tight { 1 } else { 2 })
            .gap(px(16.))
            .child(guide)
            .child(repeat);
        let rows = standing.as_ref().and_then(|it| self.rows(it, cx));
        let bests = self.bests(standing.as_ref(), piano, cx);
        let stars = self.stars(window, cx);

        div()
            .id("piece-page")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .bg(p.bg)
            .overflow_y_scroll()
            .child(
                div()
                    .w_full()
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
                            .px(space::XXL)
                            .pt(px(8.))
                            .pb(px(air.pick([24., 24., 48., 48.])))
                            .flex()
                            .flex_col()
                            .items_center()
                            .child(heading)
                            .child(known)
                            .child(whole)
                            .child(others)
                            .children(rows)
                            .child(bests)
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

    use super::{
        Back, HANDS_UNFIT, Open, PiecePage, best_lines, best_scores, by, offered, row_name,
        rows_words, what_happens,
    };
    use crate::doc_page::OpenPiano;
    use crate::library::Piece;
    use crate::piano_here::{self, PianoHere};
    use crate::practice::{Choice, Playing};
    use crate::progress::{OneHand, Progress, Run};
    use crate::repositories::testing::World;
    use crate::shelf::Shelf;
    use crate::theme;
    use crate::timeline::PartHand;
    use crate::way::Way;

    /// The sizes a page is tried at.
    const SIZES: [(f32, f32); 3] = [(1_100., 700.), (1_100., 560.), (900., 560.)];

    /// Eight bars, in two parts then joined; the second part is the right hand's alone.
    const EIGHT_BARS: &str = "tests/fixtures/notes-to-read.musicxml";
    /// Gamme's own first piece: 24 bars in six parts.
    const SIX_PARTS: &str = "pieces/scores/czerny-recreation-1.mxl";
    /// Its hands are guessed: right, right, left.
    const THREE_STAVES: &str = "tests/fixtures/three-staves.musicxml";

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
        page_in(world, piece, piano, cx)
    }

    /// The page of `piece`, of the library of `world`.
    fn page_in(world: World, piece: Piece, piano: bool, cx: &mut TestAppContext) -> Shown<'_> {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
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

        fn label(&mut self, id: &'static str) -> String {
            self.cx.run_until_parked();
            self.cx.update(|window, _| {
                let found = window.try_find(id).unwrap_or_else(|| panic!("no {id}"));
                found.label().unwrap_or_default().to_owned()
            })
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

        /// The piece as the library has it on the disk.
        fn kept(&self) -> Piece {
            self.world.library().list().remove(0)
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
    }

    const FLOWS: &str = "The music keeps going, even if you miss a note.";

    #[gpui_kit::test]
    fn a_piece_never_set_is_played_whole_with_the_right_hand_slowly(cx: &mut TestAppContext) {
        let mut shown = page(SIX_PARTS, &[], &[], true, cx);
        assert_eq!(shown.label("piece-whole-title"), "Play the whole piece");
        let words = format!("You play the right hand, the computer plays the left. {FLOWS}");
        assert_eq!(shown.label("piece-whole-words"), words);
        // Every bar is played twice there: counted once.
        assert_eq!(shown.label("piece-by"), "Carl Czerny, 24 bars");
        shown.says(&[
            "Piano connected",
            "Four bars at a time: one hand, the other, then both. The app says what comes next.",
            "You choose the bars. They come again and again until you stop.",
            "None yet. Play the whole piece to its end, without the wait.",
            "Whole piece at half speed",
            "75 % speed",
        ]);
        assert!(!shown.has("piece-connect"));
        assert_eq!(shown.click("piece-start"), [Asked::Open(Way::Whole)]);
        assert_eq!(shown.click("piece-guide"), [Asked::Open(Way::Guide)]);
        assert_eq!(shown.click("piece-repeat"), [Asked::Open(Way::Bars)]);
        assert_eq!(shown.kept().practice, None, "he chose nothing");
    }

    #[gpui_kit::test]
    fn a_hand_and_a_speed_are_played_in_three_clicks_and_kept(cx: &mut TestAppContext) {
        let mut shown = page(EIGHT_BARS, &[], &[], true, cx);
        assert_eq!(shown.click("piece-left"), []);
        assert_eq!(shown.click("piece-speed-75"), []);
        let words = format!("You play the left hand, the computer plays the right. {FLOWS}");
        assert_eq!(shown.label("piece-whole-words"), words);
        assert_eq!(shown.click("piece-start"), [Asked::Open(Way::Whole)]);
        let kept = Choice {
            playing: Playing::Left,
            wait: false,
            speed: 75,
        };
        assert_eq!(shown.kept().practice, Some(kept));
        // What it is opened with.
        let piece = shown
            .page
            .read_with(shown.cx, |page, _| page.piece().clone());
        assert_eq!(piece.practice, Some(kept));
    }

    #[gpui_kit::test]
    fn the_wait_is_a_switch_that_listening_has_not(cx: &mut TestAppContext) {
        let mut shown = page(EIGHT_BARS, &[], &[], true, cx);
        shown.click("piece-both");
        shown.click("piece-wait");
        let words = "You play both hands. The music stops at each note until you play it.";
        assert_eq!(shown.label("piece-whole-words"), words);
        assert!(shown.kept().practice.unwrap().wait);

        shown.click("piece-listen");
        assert_eq!(shown.label("piece-whole-title"), "Hear the whole piece");
        let words = "The computer plays both hands. You only listen.";
        assert_eq!(shown.label("piece-whole-words"), words);
        assert!(!shown.has("piece-wait"));
        // It is there again, as it was, with a hand.
        shown.click("piece-right");
        assert!(shown.has("piece-wait") && shown.kept().practice.unwrap().wait);
        shown.click("piece-wait");
        assert!(!shown.kept().practice.unwrap().wait);
    }

    #[gpui_kit::test]
    fn what_was_chosen_as_it_was_played_is_there_on_the_way_back(cx: &mut TestAppContext) {
        let mut shown = page(EIGHT_BARS, &[], &[], true, cx);
        shown.click("piece-left");
        shown.click("piece-start");
        let id = shown.kept().id;
        let then = Choice {
            playing: Playing::Both,
            wait: true,
            speed: 100,
        };
        // Given, and not written yet.
        shown.world.library().give_whole_practice(&id, then);
        let page = shown.page.clone();
        shown.cx.update(|window, cx| {
            page.update(cx, |page, cx| page.enter(window, cx));
        });
        shown.settle();
        let words = "You play both hands. The music stops at each note until you play it.";
        assert_eq!(shown.label("piece-whole-words"), words);
        shown.click("piece-speed-25");
        assert_eq!(shown.kept().practice, Some(Choice { speed: 25, ..then }));
    }

    /// The page of another window, open since before.
    #[gpui_kit::test]
    fn a_speed_chosen_leaves_the_hands_another_window_chose(cx: &mut TestAppContext) {
        let mut shown = page(EIGHT_BARS, &[], &[], true, cx);
        shown.click("piece-right");
        let id = shown.kept().id;
        let both = Choice {
            playing: Playing::Both,
            ..Choice::FIRST
        };
        shown.world.library().set_practice(&id, both).unwrap();
        shown.click("piece-speed-75");
        assert_eq!(
            shown.kept().practice,
            Some(Choice { speed: 75, ..both }),
            "the hands of the other window are lost"
        );
    }

    /// Both hands chosen, then every row given to the right one: that is what is played, and what he chose is
    /// still there once the left one has a row again.
    #[gpui_kit::test]
    fn both_hands_stay_chosen_while_only_one_has_notes(cx: &mut TestAppContext) {
        let mut shown = page(EIGHT_BARS, &[], &[], true, cx);
        shown.click("piece-both");
        shown.click("piece-row-1-right");
        shown.settle();
        let words = format!("You play the right hand. {FLOWS}");
        assert_eq!(shown.label("piece-whole-words"), words);
        shown.click("piece-speed-75");
        let kept = shown.kept().practice.unwrap();
        assert_eq!(
            (kept.playing, kept.speed),
            (Playing::Both, 75),
            "the hands he chose are lost"
        );
        shown.click("piece-row-1-left");
        shown.settle();
        let words = format!("You play both hands. {FLOWS}");
        assert_eq!(shown.label("piece-whole-words"), words);
    }

    #[gpui_kit::test]
    fn without_a_piano_the_same_ways_listen_and_lead_to_one(cx: &mut TestAppContext) {
        let mut shown = page(EIGHT_BARS, &[], &[(50, 80_540, 1)], false, cx);
        assert_eq!(shown.label("piece-whole-title"), "Hear the whole piece");
        shown.says(&[
            "No piano connected",
            "No piano is connected: the computer plays, and nothing is counted.",
            "You hear",
            "Hear it step by step",
            "Connect a piano to have a score.",
        ]);
        assert!(!shown.has("piece-listen") && !shown.has("piece-wait"));
        assert!(!shown.has("piece-best-1"), "no figure without a piano");
        assert_eq!(shown.click("piece-connect"), [Asked::Piano]);
        assert_eq!(shown.click("piano-chip"), [Asked::Piano]);
        assert_eq!(shown.click("piece-guide"), [Asked::Open(Way::HearNext)]);
        assert_eq!(shown.click("piece-start"), [Asked::Open(Way::Whole)]);
        // The page changes as soon as a piano is found.
        shown.plugged.set(true);
        shown.settle();
        assert_eq!(shown.label("piece-whole-title"), "Play the whole piece");
        assert!(shown.has("piece-listen") && !shown.has("piece-connect"));
        shown.says(&["Both hands, half speed: 80\u{202f}540 points."]);
    }

    #[gpui_kit::test]
    fn a_piece_learnt_says_so_with_its_scores_and_its_stars(cx: &mut TestAppContext) {
        let passed = [("1-4", 8), ("5-8", 8), ("1-8", 8)];
        let runs = [(50, 2_000, 1), (75, 3_500, 2), (100, 12_345, 3)];
        let mut shown = page(EIGHT_BARS, &passed, &runs, true, cx);
        assert_eq!(shown.label("piece-guide-words"), "You learned every part.");
        assert_eq!(shown.click("piece-guide"), [Asked::Open(Way::Guide)]);
        assert!(shown.label("piece-by").ends_with("2 of 2 parts learned"));
        shown.says(&[
            "Both hands, half speed: 2\u{202f}000 points.",
            "Both hands, 75 % speed: 3\u{202f}500 points.",
            "Both hands, full speed: 12\u{202f}345 points.",
            "Whole piece at half speed, earned",
            "75 % speed, earned",
            "Full speed, without the falling notes, earned",
        ]);
    }

    #[gpui_kit::test]
    fn each_hand_has_its_best_scores_while_it_has_the_same_rows(cx: &mut TestAppContext) {
        use PartHand::{Left, Right};
        let mut shown = page(EIGHT_BARS, &[], &[(50, 30_100, 1)], true, cx);
        let id = shown.kept().id;
        let hand = OneHand::of(Playing::Right, &[Right, Left]).unwrap();
        let alone = Run {
            both: Some(false),
            ..run((50, 21_450, 0))
        };
        let store = shown.world.store();
        store.record_played(&id, alone, None, Some(&hand)).unwrap();
        let page = shown.page.clone();
        shown.cx.update(|window, cx| {
            page.update(cx, |page, cx| page.enter(window, cx));
        });
        shown.settle();
        let right = "Right hand, half speed: 21\u{202f}450 points.";
        let both = "Both hands, half speed: 30\u{202f}100 points.";
        assert_eq!(shown.label("piece-best-0"), right);
        assert_eq!(shown.label("piece-best-1"), both);
        // Other rows are other notes.
        shown.click("piece-row-0-split");
        shown.settle();
        assert_eq!(shown.label("piece-best-0"), both);
        shown.click("piece-row-0-right");
        shown.settle();
        assert_eq!(shown.label("piece-best-0"), right);
    }

    #[gpui_kit::test]
    fn a_row_given_to_another_hand_is_kept_and_changes_the_hands_there_are(
        cx: &mut TestAppContext,
    ) {
        use PartHand::{Left, Right};
        let mut shown = page(EIGHT_BARS, &[], &[], true, cx);
        shown.says(&["Which hand plays what"]);
        // What is chosen already changes nothing.
        shown.click("piece-row-0-right");
        assert_eq!(shown.kept().hands, None);
        shown.click("piece-row-1-right");
        assert_eq!(shown.kept().hands, Some(vec![Right, Right]));
        shown.settle();
        // No note is left to the left hand.
        assert!(!shown.has("piece-left") && !shown.has("piece-both"));
        let words = format!("You play the right hand. {FLOWS}");
        assert_eq!(shown.label("piece-whole-words"), words);
        shown.click("piece-row-1-left");
        assert_eq!(shown.kept().hands, Some(vec![Right, Left]));
        shown.settle();
        assert!(shown.has("piece-left") && shown.has("piece-both"));
        // Both rows changed one after the other, before the piece is read again.
        shown.click("piece-row-0-split");
        shown.click("piece-row-1-split");
        assert_eq!(shown.kept().hands, Some(vec![PartHand::Split; 2]));
    }

    #[gpui_kit::test]
    fn hands_kept_that_do_not_fit_are_said_until_one_is_changed(cx: &mut TestAppContext) {
        use PartHand::{Left, Right, Split};
        let world = World::new();
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(THREE_STAVES);
        let id = world.library().import(&file).unwrap().id;
        world.library().set_hands(&id, &[Split, Split]).unwrap();
        let piece = world.library().piece(&id).unwrap();
        let mut shown = page_in(world, piece, true, cx);
        shown.says(&[HANDS_UNFIT]);
        // Choosing what is chosen already changes nothing.
        shown.click("piece-row-1-right");
        assert_eq!(shown.kept().hands, Some(vec![Split, Split]));
        shown.click("piece-row-1-left");
        assert_eq!(shown.kept().hands, Some(vec![Right, Left, Left]));
        assert!(!shown.has("piece-hands-unfit"));
    }

    /// As the window comes back to it from the play screen (`Screens::leave_play`).
    #[gpui_kit::test]
    fn a_star_saved_after_the_piece_was_left_is_shown(cx: &mut TestAppContext) {
        let mut shown = page(EIGHT_BARS, &[], &[], true, cx);
        let id = shown.kept().id;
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
    fn the_button_at_the_top_and_escape_go_back(cx: &mut TestAppContext) {
        let mut shown = page(EIGHT_BARS, &[], &[], true, cx);
        assert_eq!(shown.click("piece-back"), [Asked::Back]);
        shown.cx.simulate_keystrokes("escape");
        shown.cx.run_until_parked();
        assert_eq!(*shown.asked.borrow(), [Asked::Back]);
    }

    #[gpui_kit::test]
    fn what_starts_is_seen_without_a_scroll_and_the_last_control_is_scrolled_to_and_clicked(
        cx: &mut TestAppContext,
    ) {
        for piano in [true, false] {
            let mut shown = page(SIX_PARTS, &[], &[], piano, cx);
            for (width, height) in SIZES {
                shown.cx.simulate_resize(size(px(width), px(height)));
                shown.settle();
                shown.turn(100_000.);
                for id in ["piece-title", "piece-hands", "piece-speed", "piece-start"] {
                    assert!(shown.sees(id), "{id} at {width} by {height}");
                }
                shown.turn(-100_000.);
                assert!(shown.sees("piece-star-3"), "{width} by {height}");
                // The last there is to click, one way then the other.
                let given = [("piece-row-1-split", PartHand::Split)];
                for (last, hand) in given
                    .into_iter()
                    .chain([("piece-row-1-left", PartHand::Left)])
                {
                    assert!(shown.sees(last), "{last} at {width} by {height}");
                    shown.click(last);
                    assert_eq!(shown.kept().hands.unwrap()[1], hand);
                    shown.settle();
                }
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
                    true => ["piece-wait", "piece-listen"],
                    false => ["piece-connect", "piece-both"],
                };
                for id in [
                    "piece-back",
                    "piano-chip",
                    "piece-title",
                    "piece-hands",
                    "piece-speed",
                    "piece-start",
                    "piece-guide",
                    "piece-repeat",
                    "piece-row-0",
                    "piece-row-1-split",
                    "piece-best-0",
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
        use Playing::{Both, Left, Listen, Right};
        assert_eq!(offered([true, false], true), [Right, Listen]);
        assert_eq!(offered([false, true], false), [Left]);
        assert_eq!(offered([true, true], false), [Right, Left, Both]);
        assert_eq!(offered([true, true], true), [Right, Left, Both, Listen]);
        let set = |playing| Choice {
            playing,
            ..Choice::default()
        };
        let words = |playing| what_happens(set(playing), [false, true], true);
        assert_eq!(words(Left), format!("You play the left hand. {FLOWS}"));
        assert_eq!(words(Listen), "The computer plays it. You only listen.");
    }

    #[test]
    fn what_is_not_known_yet_is_not_said() {
        assert_eq!(by(Some("A. Writer"), None), "A. Writer");
        assert_eq!(by(None, None), "");
    }

    #[test]
    fn the_rows_are_named_by_their_place() {
        let names = |count| (0..count).map(|at| row_name(at, count)).collect::<Vec<_>>();
        assert_eq!(names(2), ["Upper row", "Lower row"]);
        assert_eq!(names(3), ["Top row", "Middle row", "Bottom row"]);
        assert_eq!(names(4)[3], "Row 4");
        let why = "Change a hand only if the app gives you the notes of the wrong one.";
        assert_eq!(
            rows_words(true, 2),
            format!("The music is written on two rows of lines. {why}")
        );
        assert_eq!(
            rows_words(true, 1),
            format!("The music is written on one row of lines. {why}")
        );
        assert_eq!(
            rows_words(false, 5),
            format!("The piece has 5 tracks. {why}")
        );
    }

    /// A score of the left hand's only is never told as one of both hands.
    #[test]
    fn no_hand_is_told_of_a_best_score_before_it_is_known() {
        let mut progress = Progress::default();
        progress.best.insert(50, 2_000);
        let told = |rows: Option<([bool; 2], &[PartHand])>, is_read| {
            let rows = rows.map(|(has, rows)| (has, rows.to_vec()));
            best_scores(&progress, rows, is_read)
        };
        let none: [String; 0] = [];
        assert_eq!(told(None, false), none, "it is being read");
        assert_eq!(
            told(None, true),
            ["Whole piece, half speed: 2\u{202f}000 points."]
        );
        assert_eq!(
            told(Some(([false, true], &[PartHand::Left][..])), true),
            ["Left hand, half speed: 2\u{202f}000 points."]
        );
        progress.best.clear();
        let nothing = "None yet. Play the whole piece to its end, without the wait.";
        assert_eq!(best_scores(&progress, None, true), [nothing]);
    }

    /// Its file is gone: its music is never known.
    #[gpui_kit::test]
    fn the_scores_of_a_piece_that_cannot_be_read_are_of_the_whole_piece(cx: &mut TestAppContext) {
        let world = World::new();
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join(EIGHT_BARS);
        let piece = world.library().import(&file).unwrap();
        world
            .store()
            .record(&piece.id, run((50, 2_000, 1)))
            .unwrap();
        std::fs::remove_file(world.library().file(&piece)).unwrap();
        let mut shown = page_in(world, piece, true, cx);
        let said = "Whole piece, half speed: 2\u{202f}000 points.";
        assert_eq!(shown.label("piece-best-0"), said);
        assert!(!shown.has("piece-best-1"));
    }

    #[test]
    fn the_best_scores_are_told_by_speed() {
        let best = BTreeMap::from([(25, 900), (100, 21_450)]);
        assert_eq!(
            best_lines("Left hand", &best),
            [
                "Left hand, 25 % speed: 900 points.",
                "Left hand, full speed: 21\u{202f}450 points."
            ]
        );
    }
}
