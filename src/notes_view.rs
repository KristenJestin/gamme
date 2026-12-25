//! "Learn the notes one by one": what the warm-up (`warm_up.rs`) looks like, a page over the piece
//! (design §4.5). One question at a time, in one sentence: which key is the lit note? A wrong key is
//! named with the note's own, which is then lit on the keyboard. With no piano, or when it is asked, the
//! key is shown and a button goes on; a piano that comes then (`WarmUp::plug`, never `hold` alone) finds
//! that note missed. The end names the notes that took longer, over their bars.
//!
//! The page places the score and the keyboard it is given; what they light is said by [`reading`] and
//! [`marks`].

use std::rc::Rc;

use gpui_design_system::color::{TEXT_CONTRAST, hex, readable};
use gpui_design_system::{Button, Icon, Palette, Type as _, hoverable, icon, palette};
use gpui_kit::*;

use crate::display::{Air, Display as _, Face, Hello, surface};
use crate::falling::KeyMark;
use crate::main_button::MainButton;
use crate::piano_here;
use crate::pieces_page::in_words;
use crate::score::{Cursor, Score};
use crate::score_view::{Lit, LitInk, Reading};
use crate::spelling::{NoteNames, fault, place, struck_above};
use crate::theme;
use crate::timeline::Hand;
use crate::top_bar::TopBar;
use crate::warm_up::{Mark, Read, Status, WarmUp};

/// Under this width, the page's name has no room between the way back and the piano.
const NAMED: Pixels = px(720.);

/// What the page asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Want {
    Back,
    /// How to connect a piano.
    Connect,
    /// The key of the note asked, shown.
    Show,
    /// The note after one whose key is shown.
    Next,
    /// The bars themselves, now that their notes were read.
    Play,
    /// The same notes, again.
    Again,
}

/// How a control asks it.
pub type Ask = Rc<dyn Fn(Want, &mut Window, &mut App)>;

/// What the page is on.
#[derive(Clone, Copy)]
pub struct Now<'a> {
    pub warm: &'a WarmUp,
    /// Whether a piano is listened to.
    pub piano: bool,
    pub names: NoteNames,
}

/// How a part of the sentence is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ink {
    Plain,
    /// The note's own name, in its hand's colour.
    Own,
    /// The wrong key's.
    Wrong,
}

/// What is said of the note asked: the sentence, in parts, and the line under it.
#[derive(Debug, PartialEq)]
struct Said {
    sentence: Vec<(Ink, String)>,
    line: String,
}

impl Said {
    fn sentence(&self) -> String {
        self.sentence
            .iter()
            .map(|(_, part)| part.as_str())
            .collect()
    }
}

/// Whether the key of the note asked is shown, and a button goes on: it was asked, or no piano is
/// there to find it on.
pub fn is_shown(now: Now) -> bool {
    match now.warm.status() {
        Status::Shown => true,
        Status::Right => false,
        Status::Asked | Status::Wrong(_) => !now.piano,
    }
}

fn capital(words: &str) -> String {
    let mut letters = words.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

/// What a wrong key is told when it is the note's own without its sharp or its flat: where that is
/// written.
fn forgotten(note: &Read, struck: u8, names: NoteNames) -> Option<String> {
    let near = struck_above(note.pitch, struck) == 0 && note.pitch.alter != 0;
    let said = near.then(|| fault(note.pitch, note.key, note.accidental, struck, names))?;
    let (_, where_from) = said.split_once(". ")?;
    Some(where_from.to_owned())
}

fn say(now: Now) -> Said {
    let Now { warm, names, .. } = now;
    let note = warm.note();
    let plain = |words: &str| (Ink::Plain, words.to_owned());
    let own = || (Ink::Own, note.pitch.name(names));
    if is_shown(now) {
        return Said {
            sentence: vec![plain("This note is "), own()],
            line: "Its key is lit. Look at where the note sits, then go on.".to_owned(),
        };
    }
    match warm.status() {
        Status::Wrong(struck) => {
            let said = fault(note.pitch, note.key, note.accidental, struck, names);
            // "That was F", without how far it was.
            let was = said.trim_start_matches("That was ");
            let was = was.split(['.', ',']).next().unwrap_or(was);
            // The same name an octave away: how far is all that tells the two apart.
            let far = (was == note.pitch.name(names)).then(|| said.split_once(", "));
            let far = far.flatten().map(|(_, far)| far);
            Said {
                sentence: vec![
                    plain(match far {
                        Some(_) => "That was another ",
                        None => "That was ",
                    }),
                    (Ink::Wrong, was.to_owned()),
                    plain(". This note is "),
                    own(),
                ],
                line: match (forgotten(note, struck, names), far) {
                    (Some(sign), _) => format!("{sign} Press the lit key to go on."),
                    (None, Some(far)) => format!("It was {far} Press the lit key to go on."),
                    (None, None) => {
                        "Press the lit key to go on. It will come back a little later.".into()
                    }
                },
            }
        }
        Status::Right => Said {
            sentence: vec![plain("Yes, this is "), own()],
            line: match note.place {
                Some(steps) => format!("{}.", capital(&place(steps))),
                // Its room.
                None => "\u{a0}".to_owned(),
            },
        },
        Status::Asked | Status::Shown => Said {
            sentence: vec![plain("Which key is the lit note?")],
            line: match warm.again() {
                true => "This one came back. Take your time: there is no clock.".to_owned(),
                false => "Find it on your piano. Take your time: there is no clock.".to_owned(),
            },
        },
    }
}

/// How many of the notes that took longer are named, at most.
const NAMED_MOST: usize = 12;

/// The notes' names, one each, in the order they were asked: "F♯, B and D".
fn listed<'a>(notes: impl Iterator<Item = &'a Read>, names: NoteNames) -> Option<String> {
    let mut said: Vec<String> = Vec::new();
    for note in notes {
        let name = note.pitch.name(names);
        if !said.contains(&name) {
            said.push(name);
        }
    }
    let more = said.len().saturating_sub(NAMED_MOST);
    said.truncate(NAMED_MOST);
    if more > 0 {
        said.push(format!("{more} more"));
    }
    let last = said.pop()?;
    Some(match said.is_empty() {
        true => last,
        false => format!("{} and {last}", said.join(", ")),
    })
}

/// What the end says: its sentence and the line under it.
fn ending(now: Now) -> (&'static str, String) {
    let Now { warm, names, .. } = now;
    let count = warm.marks().len();
    let notes = match count {
        1 => "One note.".to_owned(),
        _ => format!("{} notes.", in_words(count)),
    };
    let one = count == 1;
    if !warm.counted() {
        let them = if one { "it" } else { "them" };
        let how = match now.piano {
            true => "Go once more",
            false => "Connect your piano",
        };
        let line = format!("{notes} {how} to find {them} yourself.");
        return ("You saw every note", line);
    }
    let name = |note: &Read| note.pitch.name(names);
    let missed: Vec<&Read> = warm.went(Mark::Missed).collect();
    // A name is said once, though two notes have it.
    let said = |note: &&Read| missed.iter().any(|other| name(other) == name(note));
    let slow = warm.went(Mark::Slow);
    let slow: Vec<&Read> = slow.filter(|note| !said(note)).collect();
    let mut all: Vec<String> = missed.iter().chain(&slow).map(|note| name(note)).collect();
    all.sort_unstable();
    all.dedup();
    let marked = match all.len() {
        1 => "it is marked below",
        _ => "they are marked below",
    };
    let slow = listed(slow.into_iter(), names);
    let missed = listed(missed.iter().copied(), names);
    // Each starts a sentence, or follows a comma.
    let missed = missed.map(|names| capital(&names));
    let line = match (missed, slow) {
        (None, None) if one => format!("{notes} You knew it at once."),
        (None, None) => format!("{notes} You knew each one at once."),
        (Some(missed), None) => format!("{notes} {missed} came back: {marked}."),
        (None, Some(slow)) => {
            let slow = capital(&slow);
            format!("{notes} {slow} took you a little longer: {marked}.")
        }
        (Some(missed), Some(slow)) => {
            format!("{notes} {missed} came back, {slow} took you a little longer: {marked}.")
        }
    };
    ("You found every note", line)
}

fn colour(hand: Hand) -> Hsla {
    hex(match hand {
        Hand::Right => theme::ACCENT,
        Hand::Left => theme::SECOND,
    })
}

/// What the score lights: the note asked, over its column, and the sign of the key signature it was
/// missed for.
pub fn reading(warm: &WarmUp, score: &Score) -> Reading {
    let note = warm.note();
    let Some(from) = score.head(&note.element) else {
        return Reading::default();
    };
    let ink = match warm.status() {
        Status::Right => LitInk::Hit,
        _ => note.hand.into(),
    };
    let forgotten =
        matches!(warm.status(), Status::Wrong(struck) if struck_above(note.pitch, struck) == 0);
    let written = score.reading(&note.element).filter(|_| forgotten);
    let sign = written.and_then(|written| written.sign);
    let at = score.measure_of(from).map(|measure| Cursor {
        page: from.page,
        x: from.area.left,
        top: measure.area.top,
        bottom: measure.area.bottom,
    });
    Reading {
        lit: [Some(from), sign]
            .into_iter()
            .flatten()
            .map(|from| Lit { from, ink })
            .collect(),
        at: at.map(|at| (at, note.hand)),
    }
}

/// The keys the keyboard lights: none while the note is asked.
pub fn marks(now: Now, p: &Palette) -> Vec<KeyMark> {
    let warm = now.warm;
    let note = warm.note();
    let mark = |key, ink, down| KeyMark { key, ink, down };
    let own = |down| mark(note.key, colour(note.hand), down);
    if warm.over() {
        return Vec::new();
    }
    match warm.status() {
        Status::Right => vec![mark(note.key, hex(theme::HIT), true)],
        Status::Wrong(struck) if now.piano => vec![mark(struck, p.fail, true), own(false)],
        _ if is_shown(now) => vec![own(false)],
        _ => Vec::new(),
    }
}

/// The page while there is a note to ask: the question, then `sheet` (the score) and `keys` (the
/// keyboard, as high as it is given).
pub fn question(
    now: Now,
    sheet: AnyElement,
    keys: AnyElement,
    ask: &Ask,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let (p, air) = (palette(cx), Air::of(window));
    let warm = now.warm;
    let said = say(now);
    let shown = is_shown(now);
    let wants = |want| {
        let ask = ask.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| ask(want, window, cx)
    };

    let hand = readable(colour(warm.note().hand), p.bg, TEXT_CONTRAST);
    let words = said.sentence();
    let mut inks = Vec::new();
    let mut from = 0;
    for (ink, part) in &said.sentence {
        let to = from + part.len();
        let color = match ink {
            Ink::Plain => None,
            Ink::Own => Some(hand),
            Ink::Wrong => Some(p.fail),
        };
        if color.is_some() {
            let style = HighlightStyle {
                color,
                ..HighlightStyle::default()
            };
            inks.push((from..to, style));
        }
        from = to;
    }
    let sentence = div()
        .id("notes-sentence")
        .aria_label(words.clone())
        .max_w_full()
        .text_color(p.text)
        .face(air.pick([
            Face(23., 29.),
            Face(26., 33.),
            Face(34., 42.),
            Face(40., 48.),
        ]))
        .semibold()
        .child(StyledText::new(words).with_highlights(inks))
        .test_support();
    let line = div()
        .id("notes-line")
        .aria_label(said.line.clone())
        .child(said.line)
        .test_support();
    let offers = now.piano && warm.status() == Status::Asked;
    let show = offers.then(|| {
        let show = div()
            .id("notes-show")
            .aria_label("Show me")
            .flex_none()
            .cursor_pointer()
            .medium()
            .border_b_1()
            .child("Show me")
            .on_click(wants(Want::Show));
        hoverable(show, move |show, hover| {
            show.text_color(if hover > 0.5 { p.text } else { p.mute })
                .border_color(p.line2)
        })
    });
    let count = format!("Note {} of {}", warm.count(), warm.marks().len());
    let count = div()
        .id("notes-count")
        .aria_label(count.clone())
        .flex_none()
        .child(count)
        .test_support();
    let coach = div()
        .flex_none()
        .w_full()
        .px(px(20.))
        .pt(px(air.pick([12., 16., 18., 18.])))
        .pb(px(air.pick([4., 8., 16., 16.])))
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .gap(px(air.pick([1., 3., 8., 8.])))
        .child(sentence)
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap_x(px(22.))
                .face(air.pick([
                    Face(14., 20.),
                    Face(14.5, 24.),
                    Face(16., 24.),
                    Face(16., 24.),
                ]))
                .text_color(p.mute)
                .child(line)
                .children(show)
                .child(count),
        );
    let next = shown.then(|| {
        div()
            .flex_none()
            .flex()
            .justify_center()
            .pb(px(air.pick([12., 22., 22., 22.])))
            .child(MainButton::new("notes-next", "Next note").on_click(wants(Want::Next)))
    });
    div()
        .id("notes-page")
        .size_full()
        .bg(p.bg)
        .flex()
        .flex_col()
        .child(top(ask, true, window, cx))
        .child(coach)
        .child(div().flex_1().min_h_0().child(sheet))
        .children(next)
        .child(keys)
        .test_support()
        .into_any_element()
}

/// The page once every note was asked: what was found, over `bars` with the notes to see again marked.
pub fn end(now: Now, bars: AnyElement, ask: &Ask, window: &Window, cx: &App) -> AnyElement {
    let (p, air) = (palette(cx), Air::of(window));
    let (title, line) = ending(now);
    let wants = |want| {
        let ask = ask.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| ask(want, window, cx)
    };
    let seal = px(air.pick([40., 54., 76., 92.]));
    let seal = div()
        .flex_none()
        .size(seal)
        .mb(px(air.pick([6., 10., 18., 18.])))
        .rounded_full()
        .bg(p.ok_bg)
        .flex()
        .items_center()
        .justify_center()
        .child(icon(Icon::Check).size(seal * 0.47).text_color(p.ok));
    let bars = div()
        .id("notes-bars")
        .w_full()
        .my(px(air.pick([12., 16., 24., 24.])))
        .px(px(air.pick([22., 24., 28., 28.])))
        .py(px(air.pick([10., 14., 20., 20.])))
        .rounded(px(22.))
        .bg(surface(&p))
        .border_1()
        .border_color(p.line)
        .child(bars)
        .test_support();
    let play = if now.piano {
        "Now play them"
    } else {
        "Now hear them"
    };
    let actions = div()
        .flex()
        .flex_wrap()
        .items_center()
        .justify_center()
        .gap(px(12.))
        .child(MainButton::new("notes-play", play).on_click(wants(Want::Play)))
        .child(MainButton::beside("notes-again", "Once more").on_click(wants(Want::Again)));
    div()
        .id("notes-end")
        .size_full()
        .bg(p.bg)
        .flex()
        .flex_col()
        .child(top(ask, false, window, cx))
        .child(
            div()
                .id("notes-end-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .test_support()
                .child(
                    // As high as the room there is, for what it holds to be in the middle of it.
                    div()
                        .min_h_full()
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .w(px(air.pick([820., 820., 820., 1_080.])))
                                .max_w_full()
                                .px(px(28.))
                                .py(px(air.pick([8., 16., 28., 28.])))
                                .flex()
                                .flex_col()
                                .items_center()
                                .child(seal)
                                .child(Hello::new(title, line))
                                .child(bars)
                                .child(actions),
                        ),
                ),
        )
        .test_support()
        .into_any_element()
}

/// The way back, the page's name while it asks (`named`), and whether a piano is connected.
fn top(ask: &Ask, named: bool, window: &Window, cx: &App) -> impl IntoElement + use<> {
    let p = palette(cx);
    let (back, connect) = (ask.clone(), ask.clone());
    let back = Button::quiet("notes-back", "Back to playing")
        .leading(Icon::Previous)
        .tooltip("Go back (Escape)")
        .on_click(move |_, window, cx| back(Want::Back, window, cx));
    let chip = piano_here::chip(
        false,
        move |window, cx| connect(Want::Connect, window, cx),
        cx,
    );
    let named = named && window.viewport_size().width >= NAMED;
    let name = named.then(|| {
        let name = "Learn the notes one by one";
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("notes-name")
                    .aria_label(name)
                    .face(Face(15.5, 24.))
                    .semibold()
                    .text_color(p.text)
                    .child(name)
                    .test_support(),
            )
    });
    div()
        .relative()
        .flex_none()
        .w_full()
        .children(name)
        .child(TopBar::default().back(back).children(chip))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use gpui_design_system::{Identity, Theme, palette};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Context, Entity, IntoElement, Render, ScrollDelta, ScrollWheelEvent,
        Styled as _, TestAppContext, VisualTestContext, Window, div, point, px, size,
    };

    use super::{Ask, Now, Want, end, ending, listed, marks, question, say};
    use crate::main_button::testing::one_height;
    use crate::piano_here::{self, PianoHere};
    use crate::practice::Playing;
    use crate::spelling::{Accidental, NoteNames, Pitch};
    use crate::theme;
    use crate::timeline::Hand;
    use crate::warm_up::{FOUND, Read, SLOW, WarmUp};

    /// The sizes a page is tried at.
    const SIZES: [(f32, f32); 3] = [(1_100., 700.), (1_100., 560.), (900., 560.)];

    fn read(letter: u8, alter: i8, key: u8, place: i16) -> Read {
        Read {
            key,
            hand: Hand::Right,
            part: 0,
            element: format!("n{key}"),
            pitch: Pitch::of(letter, alter, key).unwrap(),
            accidental: Accidental::Signature,
            place: Some(place),
        }
    }

    /// The page as the play screen will hold it: what it asks is done to the notes, or written down.
    struct Table {
        warm: WarmUp,
        piano: Rc<Cell<bool>>,
        asked: Rc<RefCell<Vec<Want>>>,
    }

    impl Table {
        fn now(&self) -> Now<'_> {
            Now {
                warm: &self.warm,
                piano: self.piano.get(),
                names: NoteNames::Letters,
            }
        }

        /// A piano comes or goes.
        fn plug(&mut self, there: bool) {
            self.piano.set(there);
            self.warm.plug(there, Instant::now());
        }
    }

    impl Render for Table {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let this = cx.entity().downgrade();
            let ask: Ask = Rc::new(move |want, _, cx| {
                this.update(cx, |this, cx| {
                    match want {
                        Want::Show => this.warm.show(),
                        Want::Next => this.warm.go_on(Instant::now()),
                        _ => this.asked.borrow_mut().push(want),
                    }
                    cx.notify();
                })
                .ok();
            });
            let sheet = div().h(px(170.)).into_any_element();
            match self.warm.over() {
                true => end(self.now(), sheet, &ask, window, cx),
                false => {
                    let keys = div().flex_none().h(px(112.)).into_any_element();
                    question(self.now(), sheet, keys, &ask, window, cx)
                }
            }
        }
    }

    struct Shown<'a> {
        table: Entity<Table>,
        asked: Rc<RefCell<Vec<Want>>>,
        cx: &'a mut VisualTestContext,
    }

    /// The page on `notes`, with a piano or not.
    fn page<'a>(notes: &[Read], piano: bool, cx: &'a mut TestAppContext) -> Shown<'a> {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let mut warm = WarmUp::new(notes, Playing::Right, 1, Instant::now()).unwrap();
        if !piano {
            warm.hold(false, Instant::now());
        }
        let (piano, asked) = (Rc::new(Cell::new(piano)), Rc::default());
        let heard = piano.clone();
        let here = cx.new(|cx| PianoHere::new(move || heard.get(), cx));
        cx.update(|cx| piano_here::share(here, cx));
        let to = Rc::clone(&asked);
        let (table, cx) = cx.add_window_view(|_, _| Table {
            warm,
            piano,
            asked: to,
        });
        cx.simulate_resize(size(px(1_100.), px(700.)));
        let mut shown = Shown { table, asked, cx };
        shown.settle();
        shown
    }

    impl Shown<'_> {
        /// Lets the piano be known, and what fades in be there.
        fn settle(&mut self) {
            for _ in 0..4 {
                self.cx.run_until_parked();
                self.cx.executor().advance_clock(Duration::from_millis(250));
                self.cx.update(|window, _| window.refresh());
            }
            self.cx.run_until_parked();
        }

        fn change(&mut self, what: impl FnOnce(&mut Table)) {
            self.table.update(self.cx, |table, cx| {
                what(table);
                cx.notify();
            });
            self.settle();
        }

        /// Strikes `key`; the note asked, found, gives way to the next.
        fn strike(&mut self, key: u8) {
            self.change(|table| {
                table.warm.strike(key, Instant::now());
                table.warm.advance(Instant::now());
            });
        }

        fn asks(&mut self) -> u8 {
            self.table
                .read_with(self.cx, |table, _| table.warm.note().key)
        }

        /// The keys the keyboard lights.
        fn lit(&mut self) -> Vec<u8> {
            self.table.read_with(self.cx, |table, cx| {
                let marks = marks(table.now(), &palette(cx));
                marks.into_iter().map(|mark| mark.key).collect()
            })
        }

        fn has(&mut self, id: &'static str) -> bool {
            self.cx.update(|window, _| window.try_find(id).is_some())
        }

        #[track_caller]
        fn says_all(&mut self, words: &[&str]) {
            for words in words {
                let said = self
                    .cx
                    .update(|window, _| !window.find_all_by_label(words).is_empty());
                assert!(said, "it does not say: {words}");
            }
        }

        fn click(&mut self, id: &'static str) {
            self.cx.update(|window, cx| window.click(id, cx));
            self.settle();
        }

        /// At each size, scrolls to `last` and clicks it.
        #[track_caller]
        fn reaches(&mut self, last: &'static str, wanted: Want) {
            for (width, height) in SIZES {
                self.cx.simulate_resize(size(px(width), px(height)));
                self.settle();
                self.cx.simulate_event(ScrollWheelEvent {
                    position: point(px(200.), px(300.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-100_000.))),
                    ..Default::default()
                });
                self.settle();
                let bounds = self.cx.update(|window, _| window.find(last).bounds());
                let seen = bounds.top() >= px(0.) && bounds.bottom() <= px(height);
                assert!(seen, "{last} at {width} by {height}: {bounds:?}");
                self.click(last);
                assert_eq!(self.asked.take(), [wanted], "{last} at {width} by {height}");
            }
        }
    }

    /// F, then C: asked C first, as two notes never come in the piece's order.
    fn two() -> [Read; 2] {
        [read(3, 0, 77, 8), read(0, 0, 72, 5)]
    }

    #[gpui_kit::test]
    fn a_note_is_asked_with_no_key_lit(cx: &mut TestAppContext) {
        let mut shown = page(&two(), true, cx);
        shown.says_all(&[
            "Learn the notes one by one",
            "Which key is the lit note?",
            "Find it on your piano. Take your time: there is no clock.",
            "Note 1 of 2",
            "Piano connected",
        ]);
        assert!(shown.has("notes-show") && !shown.has("notes-next"));
        assert_eq!(shown.lit(), [0_u8; 0], "that would be the answer");
        shown.click("notes-back");
        shown.click("piano-chip");
        assert_eq!(shown.asked.take(), [Want::Back, Want::Connect]);

        shown.strike(72);
        shown.says_all(&["Which key is the lit note?", "Note 2 of 2"]);
    }

    #[gpui_kit::test]
    fn a_note_found_is_named(cx: &mut TestAppContext) {
        let mut shown = page(&two(), true, cx);
        shown.change(|table| {
            table.warm.strike(72, Instant::now());
        });
        shown.says_all(&["Yes, this is C", "In the 3rd space."]);
        assert_eq!(shown.lit(), [72]);
        assert!(!shown.has("notes-show") && !shown.has("notes-next"));
    }

    #[gpui_kit::test]
    fn a_wrong_key_is_named_with_the_note_s_own_which_is_lit(cx: &mut TestAppContext) {
        let mut shown = page(&two(), true, cx);
        shown.strike(76);
        shown.says_all(&[
            "That was E. This note is C",
            "Press the lit key to go on. It will come back a little later.",
            "Note 1 of 2",
        ]);
        assert_eq!(shown.lit(), [76, 72]);
        assert!(!shown.has("notes-show") && !shown.has("notes-next"));
        shown.strike(72);
        shown.strike(77);
        assert_eq!(shown.asks(), 72);
        shown.says_all(&["This one came back. Take your time: there is no clock."]);
    }

    #[gpui_kit::test]
    fn a_sharp_forgotten_is_told_where_it_is_written(cx: &mut TestAppContext) {
        let mut shown = page(&[read(3, 1, 78, 8)], true, cx);
        shown.strike(77);
        shown.says_all(&[
            "That was F. This note is F\u{266f}",
            "The key signature has F\u{266f}. Press the lit key to go on.",
        ]);
    }

    #[test]
    fn the_same_note_an_octave_away_is_told_how_far_it_was() {
        let now = Instant::now();
        let notes = [read(0, 0, 72, 5)];
        let mut warm = WarmUp::new(&notes, Playing::Right, 1, now).unwrap();
        warm.strike(60, now);
        let names = NoteNames::Letters;
        let said = say(Now {
            warm: &warm,
            piano: true,
            names,
        });
        assert_eq!(said.sentence(), "That was another C. This note is C");
        assert_eq!(
            said.line,
            "It was an octave too low. Press the lit key to go on."
        );
    }

    #[test]
    fn the_notes_that_took_longer_are_named_once_and_not_without_end() {
        let few = [
            read(3, 1, 78, 8),
            read(3, 1, 66, 1),
            read(6, 0, 71, 4),
            read(1, 0, 74, 6),
        ];
        let letters = NoteNames::Letters;
        assert_eq!(listed(few.iter(), letters).unwrap(), "F\u{266f}, B and D");
        assert_eq!(listed([].iter(), letters), None);
        let keys = [0, 2, 4, 5, 7, 9, 11];
        let many: Vec<Read> = (0..14)
            .map(|at| {
                let (letter, alter) = (at % 7, at / 7);
                read(
                    letter,
                    alter as i8,
                    60 + keys[usize::from(letter)] + alter,
                    0,
                )
            })
            .collect();
        let said = listed(many.iter(), letters).unwrap();
        assert!(said.ends_with(" and 2 more"), "{said}");
    }

    /// What the end says of `notes`, those of `missed` missed first, the others slow.
    fn end_of(notes: &[Read], missed: &[u8], piano: bool, names: NoteNames) -> String {
        let mut at = Instant::now();
        let mut warm = WarmUp::new(notes, Playing::Right, 1, at).unwrap();
        warm.hold(piano, at);
        while !warm.over() {
            let key = warm.note().key;
            if !piano {
                warm.go_on(at);
                continue;
            }
            if missed.contains(&key) && !warm.again() {
                warm.strike(100, at);
            }
            at += SLOW * 2;
            warm.strike(key, at);
            warm.advance(at);
        }
        let now = Now {
            warm: &warm,
            piano,
            names,
        };
        ending(now).1
    }

    #[test]
    fn the_end_says_each_name_once_and_agrees_with_them() {
        let (letters, syllables) = (NoteNames::Letters, NoteNames::Syllables);
        let octave = [read(0, 0, 72, 5), read(0, 0, 60, -2)];
        for missed in [&[60, 72][..], &[60]] {
            assert_eq!(
                end_of(&octave, missed, true, letters),
                "Two notes. C came back: it is marked below."
            );
        }
        assert_eq!(
            end_of(&octave, &[60], true, syllables),
            "Two notes. Do came back: it is marked below."
        );
        assert_eq!(
            end_of(&two(), &[72], true, syllables),
            "Two notes. Do came back, fa took you a little longer: they are marked below."
        );
        assert_eq!(
            end_of(&octave[..1], &[], false, letters),
            "One note. Connect your piano to find it yourself."
        );
    }

    #[test]
    fn notes_passed_over_before_the_piano_came_are_not_said_found() {
        let now = Instant::now();
        let mut warm = WarmUp::new(&two(), Playing::Right, 1, now).unwrap();
        warm.strike(100, now);
        warm.hold(false, now);
        warm.go_on(now);
        warm.hold(true, now);
        warm.strike(77, now);
        warm.advance(now);
        let (title, line) = ending(Now {
            warm: &warm,
            piano: true,
            names: NoteNames::Letters,
        });
        assert_eq!(title, "You saw every note");
        assert_eq!(line, "Two notes. Go once more to find them yourself.");
    }

    #[gpui_kit::test]
    fn show_me_lights_the_key_and_the_note_comes_back(cx: &mut TestAppContext) {
        let mut shown = page(&two(), true, cx);
        shown.click("notes-show");
        shown.says_all(&[
            "This note is C",
            "Its key is lit. Look at where the note sits, then go on.",
        ]);
        assert_eq!(shown.lit(), [72]);
        assert!(!shown.has("notes-show"));
        shown.click("notes-next");
        assert_eq!(shown.asks(), 77);
        shown.strike(77);
        assert_eq!(shown.asks(), 72);
    }

    #[gpui_kit::test]
    fn without_a_piano_each_key_is_shown_up_to_an_end_that_counts_nothing(cx: &mut TestAppContext) {
        let mut shown = page(&two(), false, cx);
        for (key, name, count) in [(72, "C", 1), (77, "F", 2)] {
            shown.says_all(&[
                &format!("This note is {name}"),
                "Its key is lit. Look at where the note sits, then go on.",
                &format!("Note {count} of 2"),
                "No piano connected",
            ]);
            assert_eq!(shown.lit(), [key]);
            assert!(!shown.has("notes-show"));
            shown.click("notes-next");
        }
        shown.says_all(&[
            "You saw every note",
            "Two notes. Connect your piano to find them yourself.",
            "Now hear them",
        ]);
    }

    #[gpui_kit::test]
    fn a_piano_that_comes_or_goes_changes_the_question_at_once(cx: &mut TestAppContext) {
        let mut shown = page(&two(), false, cx);
        shown.change(|table| table.plug(true));
        // Its key was shown: it cannot be asked any more.
        shown.says_all(&["This note is C", "Piano connected"]);
        assert_eq!(shown.lit(), [72]);
        shown.click("notes-next");
        shown.says_all(&["Which key is the lit note?"]);
        assert_eq!(shown.lit(), [0_u8; 0]);
        shown.strike(76);
        shown.change(|table| table.plug(false));
        shown.says_all(&["This note is F", "No piano connected"]);
        assert_eq!(shown.lit(), [77]);
        assert!(shown.has("notes-next"));
    }

    #[gpui_kit::test]
    fn a_key_shown_before_the_piano_came_is_a_note_missed(cx: &mut TestAppContext) {
        let mut shown = page(&two(), false, cx);
        shown.change(|table| table.plug(true));
        shown.strike(72);
        shown.strike(77);
        assert_eq!(shown.asks(), 72, "the note whose key was shown comes back");
        shown.says_all(&["This one came back. Take your time: there is no clock."]);
        shown.strike(72);
        shown.says_all(&[
            "You found every note",
            "Two notes. C came back: it is marked below.",
        ]);
    }

    #[gpui_kit::test]
    fn the_end_names_the_notes_that_took_longer(cx: &mut TestAppContext) {
        // At once; one slow; one missed and one slow.
        let ends = [
            (
                [false, false],
                false,
                "Two notes. You knew each one at once.",
            ),
            (
                [false, true],
                false,
                "Two notes. F took you a little longer: it is marked below.",
            ),
            (
                [false, true],
                true,
                "Two notes. C came back, F took you a little longer: they are marked below.",
            ),
        ];
        for (slow, missed, line) in ends {
            let mut shown = page(&two(), true, cx);
            shown.change(|table| {
                std::thread::sleep(SLOW + Duration::from_millis(500));
                let warm = &mut table.warm;
                // Not from now: the page may have been long to draw.
                let mut at = warm.asked_at().unwrap();
                if missed {
                    warm.strike(100, at);
                }
                for slow in slow {
                    at += if slow { SLOW * 2 } else { Duration::ZERO };
                    warm.strike(warm.note().key, at);
                    at += FOUND;
                    warm.advance(at);
                }
                // The one that comes back.
                warm.strike(warm.note().key, at);
                warm.advance(at);
            });
            shown.says_all(&["You found every note", line, "Now play them"]);
            assert_eq!(shown.lit(), [0_u8; 0]);
            assert!(!shown.has("notes-name"), "the sentence is its name");
            shown.click("notes-play");
            assert_eq!(shown.asked.take(), [Want::Play]);
        }
    }

    #[gpui_kit::test]
    fn the_last_control_is_reached_at_every_size(cx: &mut TestAppContext) {
        let mut shown = page(&two(), true, cx);
        shown.reaches("piano-chip", Want::Connect);
        shown.strike(72);
        shown.strike(77);
        shown.reaches("notes-again", Want::Again);
    }

    #[gpui_kit::test]
    fn the_buttons_of_the_end_have_one_height(cx: &mut TestAppContext) {
        let mut shown = page(&two(), true, cx);
        shown.strike(72);
        shown.strike(77);
        one_height(shown.cx, &["notes-play", "notes-again"]);
    }

    #[gpui_kit::test]
    fn show_me_and_next_note_are_reached_at_every_size(cx: &mut TestAppContext) {
        for (width, height) in SIZES {
            for (piano, last) in [(true, "notes-show"), (false, "notes-next")] {
                let mut shown = page(&two(), piano, cx);
                shown.cx.simulate_resize(size(px(width), px(height)));
                shown.settle();
                let bounds = shown.cx.update(|window, _| window.find(last).bounds());
                assert!(bounds.bottom() <= px(height), "{last}: {bounds:?}");
                shown.click(last);
                let went = match piano {
                    true => shown.has("notes-next"),
                    false => shown.asks() == 77,
                };
                assert!(went, "{last} at {width} by {height}");
            }
        }
    }
}
