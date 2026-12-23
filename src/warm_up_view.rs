//! What the warm-up (`warm_up.rs`) looks like on the play screen, in the place of the ladder and of
//! the falling notes: its column, what is said of the note asked, and the keyboard. The score above
//! them is the piece's own (`score_view.rs`), which [`reading`] says what to light on.
//!
//! As in the rail, what is won or played is the game's (`figures.rs`, `falling.rs`): the count, the
//! dots of the notes and the keyboard.

use std::rc::Rc;
use std::time::Instant;

use gpui_design_system::color::hex;
use gpui_design_system::{Button, Icon, Palette, Type as _, palette, space};
use gpui_kit::*;

use crate::falling::{self, KeyMark};
use crate::figures;
use crate::flash::Flashes;
use crate::icons;
use crate::keyboard::{Keyboard, Lights};
use crate::practice::Playing;
use crate::progress::BestKept;
use crate::rail;
use crate::score::{Placed, Score};
use crate::score_view::{Lit, LitInk, Reading};
use crate::spelling::{NoteNames, fault, place, struck_above};
use crate::theme;
use crate::timeline::Hand;
use crate::warm_up::{Mark, Read, Status, WarmUp};

/// How far a key struck may be from its note, in steps, to be drawn beside it on the staff: further,
/// it would be on another staff, or off the page.
const BESIDE: i16 = 7;

/// How many words of the notes to see again are said, at most: a line or two of the column each.
const AGAIN: usize = 12;

/// What the column's buttons ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// Back to the ladder as it was.
    Ladder,
    /// Back to it, and its step started.
    Start,
    /// The notes missed or slow, again.
    Missed,
    /// The other hand's.
    Other(Playing),
}

/// How a button asks it.
pub type Act = Rc<dyn Fn(Do, &mut App)>;

/// A warm-up under way, as the play screen shows it.
pub struct Shown<'a> {
    pub warm: &'a WarmUp,
    /// "Measures 1–4".
    pub title: &'a str,
    pub playing: Playing,
    pub names: NoteNames,
    /// Whether a keyboard is listened to.
    pub keyboard: bool,
    /// Whether it is on the notes missed only.
    pub part: bool,
    /// The ladder's step to start next, from 1; none when it is under way already.
    pub start: Option<usize>,
    /// The other hand, when it has notes.
    pub other: Option<Playing>,
    /// The best before it, or what it did to it once it is over and kept.
    pub best: Option<BestKept>,
}

/// "right hand".
pub fn hand_words(playing: Playing) -> &'static str {
    match playing {
        Playing::Right => "right hand",
        Playing::Left => "left hand",
        Playing::Both | Playing::Listen => "both hands",
    }
}

fn ink_of(hand: Hand) -> LitInk {
    match hand {
        Hand::Right => LitInk::Right,
        Hand::Left => LitInk::Left,
    }
}

/// What the score lights: the note asked and, struck wrong, the key struck beside it and the sign of
/// the key signature it was missed for; at the end, the notes missed and the slow ones, named.
pub fn reading(warm: &WarmUp, names: NoteNames, score: &Score) -> Reading {
    let lit = |note: &Read, ink| {
        Some(Lit {
            from: score.head(&note.element)?,
            moved: (0., 0.),
            ink,
            name: None,
        })
    };
    if warm.over() {
        let named = |(note, _): (&Read, _)| {
            Some(Lit {
                name: Some(note.pitch.name(names).into()),
                ..lit(note, LitInk::Fail)?
            })
        };
        let again = warm.went(Mark::Missed).chain(warm.went(Mark::Slow));
        let lit: Vec<Lit> = again.filter_map(named).collect();
        let first = lit.first().map(|lit| lit.from);
        let at = first.or_else(|| score.head(&warm.note().element));
        return Reading {
            lit,
            dim: false,
            clear: None,
            at: at.and_then(|head| system(score, head)),
        };
    }
    let note = warm.note();
    let ink = match warm.status() {
        Status::Right => LitInk::Hit,
        Status::Asked | Status::Wrong(_) | Status::Shown => ink_of(note.hand),
    };
    let head = lit(note, ink);
    let written = score.reading(&note.element);
    let mut all = Vec::new();
    if let (Status::Wrong(struck), Some(head), Some(written)) = (warm.status(), &head, written) {
        let steps = struck_above(note.pitch, struck);
        if steps == 0 {
            all.extend(written.sign.map(|sign| Lit {
                from: sign,
                ..head.clone()
            }));
        } else if steps.abs() <= BESIDE {
            let aside = head.from.area.width() * 1.3;
            all.push(Lit {
                moved: (aside, -f32::from(steps) * written.step),
                ink: LitInk::Fail,
                ..head.clone()
            });
        }
    }
    let from = head.as_ref().map(|head| head.from);
    let measure = from.and_then(|head| score.measure_of(head));
    all.extend(head);
    Reading {
        lit: all,
        dim: true,
        clear: measure.and_then(|measure| score.start_of_system(measure)),
        at: from.and_then(|head| system(score, head)),
    }
}

/// The measure of `head`, across its system.
fn system(score: &Score, head: Placed) -> Option<Placed> {
    let measure = score.measure_of(head)?;
    Some(Placed {
        page: measure.page,
        area: measure.area,
    })
}

/// "F♯, on the top line".
fn named(note: &Read, names: NoteNames) -> String {
    let name = note.pitch.name(names);
    match note.place {
        Some(steps) => format!("{name}, {}", place(steps)),
        None => name,
    }
}

/// What is said under the score: a line, in red when it is of a wrong key, and what to do after it.
pub fn words(shown: &Shown) -> (String, Option<String>) {
    let (warm, names) = (shown.warm, shown.names);
    let wrong = |note: &Read, struck| fault(note.pitch, note.key, note.accidental, struck, names);
    if warm.over() {
        let missed = warm.went(Mark::Missed).next();
        let slow = warm.went(Mark::Slow).next();
        let said = match (missed, slow) {
            (Some((note, Some(struck))), _) => {
                let said = wrong(note, struck).replacen("That was", "you struck", 1);
                format!("On {}: {said}", note.pitch.name(names))
            }
            (_, Some(_)) => "Every note came right; the slow ones are marked.".to_owned(),
            _ if shown.part => "You found them all.".to_owned(),
            _ => "You read every note at once.".to_owned(),
        };
        return (said, None);
    }
    if !shown.keyboard {
        let said = "Plug in a MIDI keyboard: the warm-up listens to it.";
        return (said.to_owned(), None);
    }
    let note = warm.note();
    match warm.status() {
        Status::Right => (format!("{}.", named(note, names)), None),
        Status::Wrong(struck) => {
            let then = format!("This is {}. Strike it to go on.", named(note, names));
            (wrong(note, struck), Some(then))
        }
        Status::Asked if warm.again() => {
            ("Again, a note you missed: strike its key.".to_owned(), None)
        }
        Status::Asked => ("Strike the key of the lit note.".to_owned(), None),
        Status::Shown => (format!("This is {}.", named(note, names)), None),
    }
}

/// A text found by its words.
fn said(id: &'static str, text: String, ink: Hsla) -> Stateful<Div> {
    div()
        .id(id)
        .aria_label(SharedString::from(text.clone()))
        .ui_text()
        .text_color(ink)
        .child(text)
}

/// [`words`], in the room they always have, so that nothing moves as they come and go.
pub fn saying(shown: &Shown, p: &Palette) -> Div {
    let (first, then) = words(shown);
    let wrong = then.is_some();
    let ink = match () {
        () if wrong => p.fail,
        () if shown.warm.status() == Status::Right && !shown.warm.over() => p.text,
        () => p.mute,
    };
    // Not in bold, whose sharps and flats come from another face, with a gap around them.
    let first = said("warm-said", first, ink).text_center();
    div()
        .flex_none()
        .h(px(52.))
        .px(space::XL)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .child(first.test_support())
        .children(then.map(|then| said("warm-then", then, p.text).test_support()))
}

/// The keyboard under it, the note's own key shown once a wrong one was struck.
pub fn keys(
    shown: &Shown,
    keyboard: Keyboard,
    lights: Lights,
    flashes: Flashes,
    now: Instant,
    p: &Palette,
) -> impl IntoElement {
    let note = shown.warm.note();
    let mark = |key, ink, down| KeyMark { key, ink, down };
    let own = match note.hand {
        Hand::Right => theme::ACCENT,
        Hand::Left => theme::SECOND,
    };
    let marks = match shown.warm.status() {
        _ if shown.warm.over() => Vec::new(),
        Status::Asked => Vec::new(),
        Status::Right => vec![mark(note.key, hex(theme::HIT), true)],
        Status::Shown => vec![mark(note.key, hex(own), false)],
        Status::Wrong(struck) => {
            vec![mark(struck, p.fail, true), mark(note.key, hex(own), false)]
        }
    };
    falling::keys(keyboard, marks, lights, flashes, now, p)
}

/// The notes' names, one each, in the order they were asked: "F♯, B and D".
pub fn listed<'a>(notes: impl Iterator<Item = &'a Read>, names: NoteNames) -> Option<String> {
    let mut said: Vec<String> = Vec::new();
    for note in notes {
        let name = note.pitch.name(names);
        if !said.contains(&name) {
            said.push(name);
        }
    }
    let more = said.len().saturating_sub(AGAIN);
    said.truncate(AGAIN);
    if more > 0 {
        said.push(format!("{more} more"));
    }
    let last = said.pop()?;
    Some(match said.is_empty() {
        true => last,
        false => format!("{} and {last}", said.join(", ")),
    })
}

/// The column, in the ladder's place and as wide.
pub fn column(shown: &Shown, act: &Act, cx: &App) -> impl IntoElement + use<> {
    let p = palette(cx);
    let warm = shown.warm;
    let button = |button: Button, what: Do| {
        let act = act.clone();
        button.full_width().on_click(move |_, _, cx| act(what, cx))
    };
    let outcome = warm.outcome();
    let (title, count) = match warm.over() {
        true => ("Warm-up done", outcome.right as usize),
        false => ("Warm-up", warm.count()),
    };
    let count = format!("{count} of {}", outcome.of);
    let under = format!("{}, {}", shown.title, hand_words(shown.playing));
    let dots = warm
        .marks()
        .iter()
        .enumerate()
        .map(|(at, mark)| match mark {
            Some(Mark::Right) => figures::dot(p.ok, true),
            Some(Mark::Slow) => figures::dot(p.wait, true),
            Some(Mark::Missed) => figures::dot(p.fail, true),
            Some(Mark::Seen) => figures::dot(p.mute, true),
            None if at == warm.at() => figures::dot(p.text, false),
            None => figures::dot(p.line2, false),
        });
    let dots = div().flex().flex_wrap().gap(space::XS).children(dots);
    let mute = |id, text: &str| said(id, text.to_owned(), p.mute).test_support();
    let head = div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(space::SM)
        .child(
            said("warm-title", title.to_owned(), p.text)
                .semibold()
                .test_support(),
        )
        .child(mute("warm-under", &under))
        .child(
            div()
                .id("warm-count")
                .aria_label(SharedString::from(count.clone()))
                .child(figures::large_figure(&count, p.text))
                .test_support(),
        )
        .children(
            warm.over()
                .then(|| mute("warm-right", "right the first time")),
        )
        .child(dots);
    let best = shown.best.map(|kept| {
        let (right, of) = (kept.best.right, kept.best.of);
        let (text, ink) = match (warm.over(), kept.new_best) {
            (true, true) => ("Your new best!".to_owned(), p.ok),
            _ => (format!("Your best: {right} of {of}."), p.mute),
        };
        said("warm-best", text, ink).test_support()
    });
    let body = if warm.over() {
        let missed = listed(warm.went(Mark::Missed).map(|(note, _)| note), shown.names);
        let slow = listed(warm.went(Mark::Slow).map(|(note, _)| note), shown.names);
        let again = missed.is_some() || slow.is_some();
        let line = |id, text: String| said(id, text, p.text).test_support();
        let next = match shown.start {
            Some(step) => button(
                Button::primary("warm-start", format!("Start step {step}")).leading(Icon::Play),
                Do::Start,
            ),
            None => button(
                Button::primary("warm-ladder", "Back to the ladder"),
                Do::Ladder,
            ),
        };
        let missed_again = again.then(|| {
            button(
                Button::secondary("warm-missed", "Read these again").leading(icons::REPEAT),
                Do::Missed,
            )
        });
        let other = shown.other.map(|other| {
            let label = format!("Read the {}", hand_words(other));
            button(Button::secondary("warm-other", label), Do::Other(other))
        });
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(space::SM)
            .children(best)
            .children(missed.map(|notes| line("warm-again", format!("To see again: {notes}."))))
            .children(slow.map(|notes| line("warm-slow", format!("Slow to find: {notes}."))))
            .child(next)
            .children(missed_again)
            .children(other)
    } else {
        let how = "Each note once, out of order. One you miss comes back.";
        div()
            .flex_1()
            .flex()
            .flex_col()
            .gap(space::SM)
            .child(mute("warm-how", how))
            .children(best)
            .child(div().flex_1().min_h(space::SM))
            .child(button(
                Button::secondary("warm-ladder", "Back to the ladder"),
                Do::Ladder,
            ))
    };
    div()
        .id("warm-up")
        .aria_label("The warm-up")
        .flex_none()
        .w(rail::WIDTH)
        .h_full()
        .bg(p.side)
        .border_l_1()
        .border_color(p.line)
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .gap(space::LG)
        .p(space::LG)
        .child(head)
        .child(body)
        .test_support()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    // By name: the kit's own `test`, which a glob brings, would take the place of the usual one.
    use super::{Shown, listed, words};
    use crate::practice::Playing;
    use crate::spelling::{Accidental, NoteNames, Pitch};
    use crate::timeline::Hand;
    use crate::warm_up::{Mark, Read, WarmUp};

    fn read(letter: u8, alter: i8, key: u8, place: Option<i16>) -> Read {
        Read {
            key,
            hand: Hand::Right,
            part: 0,
            element: format!("n{key}"),
            pitch: Pitch::of(letter, alter, key).unwrap(),
            accidental: Accidental::Signature,
            place,
        }
    }

    fn shown(warm: &WarmUp, keyboard: bool) -> Shown<'_> {
        Shown {
            warm,
            title: "Measures 1\u{2013}4",
            playing: Playing::Right,
            names: NoteNames::Letters,
            keyboard,
            part: false,
            start: Some(1),
            other: None,
            best: None,
        }
    }

    #[test]
    fn what_is_said_follows_the_note_asked() {
        let now = Instant::now();
        let note = read(3, 1, 78, Some(8));
        let mut warm = WarmUp::new(&[note], Playing::Right, 1, now).unwrap();
        let first = |warm: &WarmUp| words(&shown(warm, true));
        assert_eq!(first(&warm).0, "Strike the key of the lit note.");
        assert_eq!(
            words(&shown(&warm, false)).0,
            "Plug in a MIDI keyboard: the warm-up listens to it."
        );
        warm.strike(77, now);
        let (said, then) = first(&warm);
        assert_eq!(said, "That was F. The key signature has F\u{266f}.");
        assert_eq!(
            then.unwrap(),
            "This is F\u{266f}, on the top line. Strike it to go on."
        );
        let mut syllables = shown(&warm, true);
        syllables.names = NoteNames::Syllables;
        assert!(words(&syllables).0.contains("fa\u{266f}"));
        warm.strike(78, now);
        assert_eq!(first(&warm).0, "F\u{266f}, on the top line.");
        warm.advance(now);
        assert!(first(&warm).0.starts_with("Again"));
        warm.strike(78, now);
        warm.advance(now);
        assert_eq!(
            first(&warm).0,
            "On F\u{266f}: you struck F. The key signature has F\u{266f}."
        );
    }

    #[test]
    fn the_end_names_what_was_slow() {
        let now = Instant::now();
        let mut warm = WarmUp::new(&[read(0, 0, 60, None)], Playing::Right, 1, now).unwrap();
        let late = now + Duration::from_secs(5);
        warm.strike(60, late);
        assert_eq!(
            words(&shown(&warm, true)).0,
            "C.",
            "no place on such a staff"
        );
        warm.advance(late);
        assert!(words(&shown(&warm, true)).0.contains("slow ones"));
        let slow = warm.went(Mark::Slow).map(|(note, _)| note);
        assert_eq!(listed(slow, NoteNames::Letters).unwrap(), "C");
    }

    #[test]
    fn the_notes_to_see_again_are_named_once_and_not_without_end() {
        let few = [
            read(3, 1, 78, None),
            read(3, 1, 66, None),
            read(6, 0, 71, None),
            read(1, 0, 74, None),
        ];
        let letters = NoteNames::Letters;
        assert_eq!(listed(few.iter(), letters).unwrap(), "F\u{266f}, B and D");
        assert_eq!(listed([].iter(), letters), None);
        let sharps = [
            (0, 61),
            (1, 63),
            (2, 65),
            (3, 66),
            (4, 68),
            (5, 70),
            (6, 72),
        ];
        let naturals = [
            (0, 60),
            (1, 62),
            (2, 64),
            (3, 65),
            (4, 67),
            (5, 69),
            (6, 71),
        ];
        let many: Vec<Read> = sharps
            .map(|(letter, key)| read(letter, 1, key, None))
            .into_iter()
            .chain(naturals.map(|(letter, key)| read(letter, 0, key, None)))
            .collect();
        assert!(
            listed(many.iter(), letters)
                .unwrap()
                .ends_with(" and 2 more")
        );
    }
}
