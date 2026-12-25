//! The strip over the music (design §8.1): it always names what is played, says where that is, and holds the
//! one way back to the whole piece. Its words are pure ([`words`]), made of what the play screen knows
//! ([`Told`]); it draws what it is given, and says what is asked ([`Act`]).
//!
//! - **Two lines**: what is on, then what goes with it: whether the music waits, the round, the times without
//!   a mistake. Stopped, the first says what to press, in the accent, and does what the button does.
//! - **The figures**, on the right: the points over the best score of the same hand and speed, or the points
//!   alone where no best score is kept. What a key held earns shows beside them, in a room always kept.
//! - **What can be asked there**: the wait and a few bars to repeat, of the whole piece; to change the bars,
//!   of a repeat; and "Back to the whole piece", everywhere else.
//!
//! It keeps its height whatever it says: the music under it never moves.

use gpui_design_system::{Button, Icon, Palette, Switch, Type as _, hoverable, icon, palette};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::{Air, Display as _, Face, surface};
use crate::icons;
use crate::ladder::{CLEAN_RUNS, STEPS};
use crate::play_parts::{ink, tries};
use crate::play_view::{Act, OnAct, asks, hands_words, speed_words};
use crate::practice::Playing;
use crate::repeat::Goal;
use crate::tally::grouped;
use crate::timeline::Hand;

/// Under this width, what goes without saying is left out of the second line, and the buttons are short.
const LONG: Pixels = px(1_090.);

/// The bars that are played, as they are named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bars {
    /// "bars 5 to 8".
    pub named: String,
    /// How many groups of bars that is.
    pub groups: usize,
}

/// What is played.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mode {
    Whole,
    /// Bars the player chose, until `goal`; `over` rounds of them were played.
    Repeat {
        bars: Bars,
        goal: Goal,
        over: u32,
    },
    /// The hardest bars of the run that ended.
    Hard(Bars),
    /// A step of the guide, from 0.
    Step {
        step: usize,
        bars: Bars,
    },
    /// An exercise prepared for the player.
    Exercise(Bars),
}

/// Where the music is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stand {
    /// Stopped where it starts.
    Start,
    Playing,
    /// Stopped in this bar.
    Paused(String),
    /// Stopped at the end of the piece.
    Over,
}

impl Stand {
    /// The word of the main button, and of the strip's when it says to press it.
    pub fn button(&self) -> &'static str {
        match self {
            Stand::Start => "Start",
            Stand::Playing => "Pause",
            Stand::Paused(_) => "Go on",
            Stand::Over => "Again",
        }
    }
}

/// What the strip is told.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Told {
    pub mode: Mode,
    pub stand: Stand,
    /// The hands of his part, or those he hears.
    pub playing: Playing,
    /// In percent.
    pub speed: u32,
    /// Whether the music waits for him.
    pub waits: bool,
    pub piano: bool,
    /// Whether nothing is his to play: he listens, or no piano is there.
    pub listens: bool,
    /// The times in a row without a mistake, where 3 of them end what is played.
    pub clean: Option<u32>,
    /// Whether a mistake was made in the round under way.
    pub fault: bool,
}

/// The colour of a piece of the first line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tint {
    Plain,
    Of(Hand),
    /// The word of the main button.
    Press,
}

/// What the strip says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    pub first: Vec<(String, Tint)>,
    pub second: String,
    /// The marks of the times without a mistake, before `counted`.
    pub marks: Option<u32>,
}

impl Words {
    pub fn first_line(&self) -> String {
        self.first.iter().map(|(words, _)| words.as_str()).collect()
    }

    /// The second line whole, the words beside the marks included.
    pub fn second_line(&self) -> String {
        let counted = self.marks.map(counted);
        let said = [Some(self.second.clone()), counted];
        let said = said.into_iter().flatten().filter(|words| !words.is_empty());
        said.collect::<Vec<_>>().join(" ")
    }
}

/// "1 of 3 in a row without a mistake".
fn counted(clean: u32) -> String {
    format!("{clean} of {CLEAN_RUNS} in a row without a mistake")
}

/// "The music keeps going, even if you miss a note.", or that it waits.
pub fn flows(waits: bool) -> &'static str {
    match waits {
        true => "The music stops at each note until you play it.",
        false => "The music keeps going, even if you miss a note.",
    }
}

fn plain(words: impl Into<String>) -> (String, Tint) {
    (words.into(), Tint::Plain)
}

/// "right hand", in its colour.
fn hands(playing: Playing) -> (String, Tint) {
    match playing {
        Playing::Right => ("right hand".to_owned(), Tint::Of(Hand::Right)),
        Playing::Left => ("left hand".to_owned(), Tint::Of(Hand::Left)),
        Playing::Both | Playing::Listen => plain("both hands"),
    }
}

/// The name of what is played: "Guided, step 1 of 8: bars 1 to 4, right hand".
fn named(told: &Told) -> Vec<(String, Tint)> {
    let with_hands = |words: String| vec![plain(format!("{words}, ")), hands(told.playing)];
    match &told.mode {
        Mode::Whole if told.listens => vec![plain("Whole piece: listen")],
        Mode::Whole => with_hands("Whole piece".to_owned()),
        Mode::Repeat { bars, .. } if bars.groups > 1 => {
            vec![plain(format!("Repeating {} groups of bars", bars.groups))]
        }
        Mode::Repeat { bars, .. } | Mode::Hard(bars) => {
            with_hands(format!("Repeating {}", bars.named))
        }
        Mode::Step { step, bars } => with_hands(format!(
            "Guided, step {} of {}: {}",
            step + 1,
            STEPS.len(),
            bars.named
        )),
        Mode::Exercise(bars) => with_hands(format!("Exercise: {}", bars.named)),
    }
}

/// What the strip says of `told`; `long` where there is room for all of it.
pub fn words(told: &Told, long: bool) -> Words {
    let button = |before: &str| {
        let press = (told.stand.button().to_owned(), Tint::Press);
        vec![plain(before), press]
    };
    let said = |first, second: String| Words {
        first,
        second,
        marks: None,
    };
    let set = || {
        let hands = hands_words(told.playing, false);
        // Nothing to play, both hands are heard.
        let hands = match told.playing {
            Playing::Listen => hands_words(Playing::Both, false),
            _ => hands,
        };
        let speed = speed_words(told.speed);
        let mut letters = speed.chars();
        let first = letters.next().map(|first| first.to_ascii_lowercase());
        let speed: String = first.into_iter().chain(letters).collect();
        match told.listens {
            true => format!("{hands}, {speed}."),
            false => format!("{hands}, {speed}. {}", flows(told.waits)),
        }
    };
    let steps = matches!(told.mode, Mode::Step { .. } | Mode::Exercise(_));
    match (&told.stand, &told.mode) {
        (Stand::Paused(bar), _) => {
            let first = button(&format!("Paused at bar {bar}. Press "));
            let name: String = named(told).into_iter().map(|(words, _)| words).collect();
            let second = match told.clean.filter(|_| steps && !told.listens) {
                Some(clean) => format!("{name}. {clean} of {CLEAN_RUNS} in a row."),
                None => format!("{name}."),
            };
            return said(first, second);
        }
        (Stand::Start, Mode::Whole) => return said(button("Whole piece: press "), set()),
        (Stand::Over, Mode::Whole) => {
            let mut first = button("That was the whole piece. Press ");
            let again = match told.listens {
                true => " to hear it once more",
                false => " to play it once more",
            };
            first.push(plain(again));
            return said(first, String::new());
        }
        (Stand::Start, Mode::Repeat { .. } | Mode::Hard(_)) => {
            let name: String = named(told).into_iter().map(|(words, _)| words).collect();
            return said(button(&format!("{name}: press ")), set());
        }
        _ => {}
    }
    let first = named(told);
    let second = match &told.mode {
        Mode::Whole if told.listens => "It stops at the end.".to_owned(),
        Mode::Whole => flows(told.waits).to_owned(),
        Mode::Repeat { goal, over, .. } => match goal {
            Goal::NoEnd if long => format!(
                "Round {}. Again and again until you leave the repeat.",
                over + 1
            ),
            Goal::NoEnd => format!("Round {}. Again until you leave the repeat.", over + 1),
            Goal::Rounds(count) => format!("Round {} of {count}.", (over + 1).min(*count)),
            Goal::Clean => String::new(),
        },
        Mode::Step { .. } if !told.piano => "Connect a piano to learn them yourself.".to_owned(),
        Mode::Exercise(_) | Mode::Hard(_) if !told.piano => {
            "Connect a piano to play them yourself.".to_owned()
        }
        // A part played for him, though a piano is there.
        _ if told.listens => "It is played for you, once.".to_owned(),
        _ if told.fault => "A mistake: the count is back to 0.".to_owned(),
        Mode::Hard(_) => String::new(),
        _ if !long => String::new(),
        _ => match told.waits {
            true => "The music waits for you.".to_owned(),
            false => "The music does not wait.".to_owned(),
        },
    };
    Words {
        first,
        second,
        marks: told.clean.filter(|_| !told.listens),
    }
}

/// What the game counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Figures {
    pub points: u64,
    /// What the keys held now have earned beside them; none while none is.
    pub held: Option<u64>,
    /// The best score of the same hand and speed, none before the first; none at all where none is kept.
    pub best: Option<Option<u64>>,
}

/// The strip, as it is shown.
pub struct Strip {
    pub told: Told,
    /// None where nothing is counted.
    pub figures: Option<Figures>,
    /// Whether the music can wait for him, by his own choice.
    pub can_wait: bool,
    /// What could not be saved, under it.
    pub unsaved: Option<AnyElement>,
}

/// The first line, by the room the window has, then the second, and what is around them: over and under
/// them, and under the strip.
const FIRST: [Face; 4] = [
    Face(17., 23.),
    Face(18., 25.),
    Face(21., 28.),
    Face(24., 32.),
];
const SECOND: [Face; 4] = [
    Face(14., 20.),
    Face(14., 20.),
    Face(15., 22.),
    Face(16.5, 24.),
];
const INSIDE: [f32; 4] = [4., 7., 10., 10.];
const UNDER: [f32; 4] = [5., 8., 12., 12.];

/// How high the strip is, what is left under it included, whatever it says.
pub fn height(air: Air) -> f32 {
    let (Face(_, first), Face(_, second)) = (air.pick(FIRST), air.pick(SECOND));
    // Its edges too.
    first + second + 2. * air.pick(INSIDE) + 2. + air.pick(UNDER)
}

fn glyph(mode: &Mode) -> Icon {
    match mode {
        Mode::Whole => icons::MUSIC,
        Mode::Repeat { .. } | Mode::Hard(_) => icons::REPEAT,
        Mode::Step { .. } => icons::STEPS,
        Mode::Exercise(_) => icons::EXERCISE,
    }
}

/// The word of the main button in the first line, with its sign: a click does what the button does.
fn press(word: String, stand: &Stand, face: Face, on: &OnAct, p: &Palette) -> AnyElement {
    let sign = match stand {
        Stand::Over => icons::AGAIN,
        _ => Icon::Play,
    };
    let (accent, go) = (ink(Hand::Right, p), asks(on, Act::Play));
    let word = div()
        .id("play-press")
        .aria_label(SharedString::from(word.clone()))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(4.))
        .cursor_pointer()
        .child(icon(sign).size(px(face.0 - 3.)).text_color(accent))
        .child(word)
        .on_click(move |_, window, cx| go(window, cx));
    hoverable(word, move |word, hover| {
        word.text_color(accent.opacity(1. - 0.25 * hover))
    })
    .into_any_element()
}

/// The points, over the best score, both aligned on the right: a key held has its own room beside them.
fn figures(figures: Figures, air: Air, p: &Palette) -> AnyElement {
    let (size, high) = air.pick([(14., 20.), (14., 20.), (14.5, 22.), (17., 24.)]);
    let line = |id: &'static str, label: &'static str, value: String, kept: bool| {
        div()
            .id(id)
            .aria_label(SharedString::from(format!("{label}: {value}")))
            .flex()
            .items_baseline()
            .justify_end()
            .gap(px(14.))
            .face(Face(size - 1., high))
            .text_color(p.mute)
            .child(label)
            .child(
                div()
                    .min_w(px(size * 4.2))
                    .text_right()
                    .face(Face(size, high))
                    .when(kept, |value| value.semibold().text_color(p.text))
                    .child(value),
            )
            .test_support()
    };
    let points = line("play-points", "Points", grouped(figures.points), true);
    let best = figures.best.map(|best| {
        let value = best.map_or_else(|| "none yet".to_owned(), grouped);
        line("play-best", "Your best", value, best.is_some())
    });
    let held = figures.held.map(|held| {
        let said = SharedString::from(format!("+{}", grouped(held)));
        div()
            .id("play-held")
            .aria_label(said.clone())
            .child(said)
            .test_support()
    });
    // Kept empty too, for nothing to move as a key is held.
    let room = div()
        .id("play-held-room")
        .flex_none()
        .w(px(size * 3.4))
        .h(px(high))
        .text_right()
        .whitespace_nowrap()
        .face(Face(size - 1.5, high))
        .semibold()
        .text_color(p.ok)
        .children(held)
        .test_support();
    div()
        .flex_none()
        .flex()
        .items_start()
        .gap(px(8.))
        .child(room)
        .child(
            div()
                .flex()
                .flex_col()
                .whitespace_nowrap()
                .child(points)
                .children(best),
        )
        .into_any_element()
}

pub fn strip(strip: Strip, on: &OnAct, window: &Window, cx: &App) -> AnyElement {
    let (p, air) = (palette(cx), Air::of(window));
    let long = window.viewport_size().width >= LONG;
    let told = &strip.told;
    let words = words(told, long);
    let (face, small) = (air.pick(FIRST), air.pick(SECOND));

    let sentence = SharedString::from(words.first_line());
    let pieces = words.first.iter().map(|(words, tint)| match tint {
        Tint::Press => press(words.clone(), &told.stand, face, on, &p),
        tint => {
            // A space at an end is a room between two pieces.
            let gap = |there: bool| px(if there { face.0 * 0.26 } else { 0. });
            div()
                .min_w_0()
                .truncate()
                .pr(gap(words.ends_with(' ')))
                .pl(gap(words.starts_with(' ')))
                .when_some(
                    match tint {
                        Tint::Of(hand) => Some(ink(*hand, &p)),
                        _ => None,
                    },
                    |piece, ink| piece.text_color(ink).flex_none(),
                )
                .child(words.trim().to_owned())
                .into_any_element()
        }
    });
    let pieces: Vec<AnyElement> = pieces.collect();
    let first = div()
        .id("play-sentence")
        .aria_label(sentence)
        .min_w_0()
        .h(px(face.1))
        .flex()
        .items_center()
        .overflow_hidden()
        .whitespace_nowrap()
        .face(face)
        .semibold()
        .text_color(p.text)
        .children(pieces)
        .test_support();
    let line = SharedString::from(words.second_line());
    let marks = words.marks.map(|clean| {
        div()
            .id("play-tries")
            .aria_label(SharedString::from(counted(clean)))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(9.))
            .child(tries(clean, &p))
            .child(counted(clean))
            .test_support()
    });
    let second = div()
        .id("play-line")
        .aria_label(line)
        .min_w_0()
        .h(px(small.1))
        .flex()
        .items_center()
        .gap(px(12.))
        .overflow_hidden()
        .whitespace_nowrap()
        .face(small)
        .text_color(match told.mode {
            Mode::Whole => p.mute,
            _ => p.text,
        })
        .when(!words.second.is_empty(), |line| {
            line.child(div().min_w_0().truncate().child(words.second.clone()))
        })
        .children(marks)
        .test_support();

    let own = matches!(told.mode, Mode::Whole | Mode::Repeat { .. });
    let wait = (own && strip.can_wait).then(|| {
        let go = asks(on, Act::Wait);
        let wait = Switch::new("play-wait", told.waits, "Wait for me")
            .on_click(move |_, window, cx| go(window, cx));
        // Its words stay on their line: the sentence gives way.
        div().flex_none().whitespace_nowrap().child(wait)
    });
    let button = |id: &'static str, words: &'static str, glyph: Option<Icon>, act: Act| {
        let go = asks(on, act);
        let button = Button::secondary(id, words);
        let button = match glyph {
            Some(glyph) => button.leading(glyph),
            None => button,
        };
        button.on_click(move |_, window, cx| go(window, cx))
    };
    let bars = match told.mode {
        Mode::Whole => Some(button(
            "play-repeat",
            "Repeat a few bars",
            Some(icons::REPEAT),
            Act::Bars,
        )),
        Mode::Repeat { .. } => {
            let words = if long { "Change the bars" } else { "Change" };
            Some(button("play-repeat", words, None, Act::Bars))
        }
        _ => None,
    };
    let whole = (told.mode != Mode::Whole)
        .then(|| button("play-whole", "Back to the whole piece", None, Act::Whole));

    // The colour of a mode, everywhere but in the whole piece.
    let (ground, edge) = match told.mode {
        Mode::Whole => (surface(&p), p.line),
        _ => (p.sel, p.sel),
    };
    let side = if long { 20. } else { 12. };
    let said = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .child(first)
        .child(second);
    let strip_shown = div()
        .id("play-strip")
        .flex_none()
        .mx(px(side))
        .mb(px(air.pick(UNDER)))
        .h(px(height(air) - air.pick(UNDER)))
        .pl(px(if long { 18. } else { 12. }))
        .pr(px(12.))
        .rounded(px(16.))
        .bg(ground)
        .border_1()
        .border_color(edge)
        .flex()
        .items_center()
        .gap(px(if long { 16. } else { 12. }))
        .child(
            icon(glyph(&told.mode))
                .flex_none()
                .size(px(24.))
                .text_color(ink(Hand::Right, &p)),
        )
        .child(said)
        .children(strip.figures.map(|it| figures(it, air, &p)))
        .children(wait)
        .children(bars)
        .children(whole)
        .test_support();
    div()
        .flex_none()
        .w_full()
        .flex()
        .flex_col()
        .child(strip_shown)
        .children(
            strip
                .unsaved
                .map(|unsaved| div().px(px(side + 18.)).pb(px(6.)).child(unsaved)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{Bars, Mode, Stand, Told, words};
    use crate::practice::Playing;
    use crate::repeat::Goal;

    fn bars(named: &str) -> Bars {
        Bars {
            named: named.to_owned(),
            groups: 1,
        }
    }

    fn told(mode: Mode, stand: Stand) -> Told {
        Told {
            mode,
            stand,
            playing: Playing::Right,
            speed: 50,
            waits: false,
            piano: true,
            listens: false,
            clean: None,
            fault: false,
        }
    }

    /// Both lines, where there is room.
    fn said(told: &Told) -> [String; 2] {
        let words = words(told, true);
        [words.first_line(), words.second_line()]
    }

    fn paused(bar: &str) -> Stand {
        Stand::Paused(bar.to_owned())
    }

    #[test]
    fn the_whole_piece_says_what_to_press_then_what_goes_on() {
        let of = |stand| told(Mode::Whole, stand);
        assert_eq!(
            said(&of(Stand::Start)),
            [
                "Whole piece: press Start",
                "Right hand, half speed. The music keeps going, even if you miss a note."
            ]
        );
        assert_eq!(
            said(&of(Stand::Playing)),
            [
                "Whole piece, right hand",
                "The music keeps going, even if you miss a note."
            ]
        );
        assert_eq!(
            said(&of(paused("7"))),
            ["Paused at bar 7. Press Go on", "Whole piece, right hand."]
        );
        assert_eq!(
            said(&of(Stand::Over))[0],
            "That was the whole piece. Press Again to play it once more"
        );
        let mut waits = of(Stand::Playing);
        waits.waits = true;
        let line = "The music stops at each note until you play it.";
        assert_eq!(said(&waits)[1], line);
    }

    #[test]
    fn a_piece_heard_says_so_and_that_it_ends() {
        let mut heard = told(Mode::Whole, Stand::Playing);
        (heard.listens, heard.playing) = (true, Playing::Listen);
        let lines = ["Whole piece: listen", "It stops at the end."];
        assert_eq!(said(&heard), lines);
        heard.stand = Stand::Start;
        let lines = ["Whole piece: press Start", "Both hands, half speed."];
        assert_eq!(said(&heard), lines);
    }

    #[test]
    fn a_repeat_says_its_bars_its_hand_and_its_round() {
        let of = |goal, over, stand| {
            let bars = bars("bars 5 to 8");
            told(Mode::Repeat { bars, goal, over }, stand)
        };
        let name = "Repeating bars 5 to 8, right hand";
        let again = of(Goal::NoEnd, 1, Stand::Playing);
        assert_eq!(
            said(&again),
            [name, "Round 2. Again and again until you leave the repeat."]
        );
        let short = words(&again, false).second_line();
        assert_eq!(short, "Round 2. Again until you leave the repeat.");
        let five = |over| said(&of(Goal::Rounds(5), over, Stand::Playing));
        assert_eq!(five(1), [name, "Round 2 of 5."]);
        assert_eq!(five(5)[1], "Round 5 of 5.", "the last is over");
        let mut clean = of(Goal::Clean, 4, Stand::Playing);
        clean.clean = Some(1);
        assert_eq!(said(&clean), [name, "1 of 3 in a row without a mistake"]);
        assert_eq!(words(&clean, true).marks, Some(1));
        assert_eq!(
            said(&of(Goal::NoEnd, 1, paused("6"))),
            [
                "Paused at bar 6. Press Go on",
                "Repeating bars 5 to 8, right hand."
            ]
        );
        let many = Mode::Repeat {
            bars: Bars {
                named: "bars 1, 3 and 5".to_owned(),
                groups: 3,
            },
            goal: Goal::NoEnd,
            over: 0,
        };
        let many = said(&told(many, Stand::Playing));
        assert_eq!(many[0], "Repeating 3 groups of bars");
    }

    #[test]
    fn a_step_says_its_place_and_its_count() {
        let mode = || Mode::Step {
            step: 0,
            bars: bars("bars 1 to 4"),
        };
        let mut step = told(mode(), Stand::Playing);
        (step.waits, step.clean) = (true, Some(1));
        let name = "Guided, step 1 of 8: bars 1 to 4, right hand";
        assert_eq!(
            said(&step),
            [
                name,
                "The music waits for you. 1 of 3 in a row without a mistake"
            ]
        );
        // Where there is less room, the count alone.
        let short = words(&step, false).second_line();
        assert_eq!(short, "1 of 3 in a row without a mistake");
        step.waits = false;
        assert!(said(&step)[1].starts_with("The music does not wait. "));
        (step.fault, step.clean) = (true, Some(0));
        for long in [true, false] {
            let line = words(&step, long).second_line();
            assert!(line.starts_with("A mistake: the count is back to 0. "));
        }
        step.stand = paused("3");
        step.clean = Some(1);
        assert_eq!(
            said(&step),
            [
                "Paused at bar 3. Press Go on",
                "Guided, step 1 of 8: bars 1 to 4, right hand. 1 of 3 in a row."
            ]
        );
        let mut heard = told(mode(), Stand::Playing);
        (heard.piano, heard.listens, heard.clean) = (false, true, Some(0));
        assert_eq!(said(&heard)[1], "Connect a piano to learn them yourself.");
    }

    #[test]
    fn an_exercise_and_the_hard_bars_say_which_bars_and_their_count() {
        let mut exercise = told(Mode::Exercise(bars("bars 9 to 12")), Stand::Playing);
        (exercise.playing, exercise.clean) = (Playing::Left, Some(2));
        assert_eq!(
            said(&exercise),
            [
                "Exercise: bars 9 to 12, left hand",
                "The music does not wait. 2 of 3 in a row without a mistake"
            ]
        );
        (exercise.piano, exercise.listens) = (false, true);
        assert_eq!(said(&exercise)[1], "Connect a piano to play them yourself.");
        let mut hard = told(Mode::Hard(bars("bars 6 and 7")), Stand::Playing);
        (hard.playing, hard.clean) = (Playing::Both, Some(0));
        assert_eq!(
            said(&hard),
            [
                "Repeating bars 6 and 7, both hands",
                "0 of 3 in a row without a mistake"
            ]
        );
    }

    #[test]
    fn the_word_to_press_is_that_of_the_button() {
        for (stand, word) in [
            (Stand::Start, "Start"),
            (Stand::Playing, "Pause"),
            (paused("2"), "Go on"),
            (Stand::Over, "Again"),
        ] {
            assert_eq!(stand.button(), word);
            let first = words(&told(Mode::Whole, stand.clone()), true).first_line();
            assert_eq!(first.contains(word), stand != Stand::Playing, "{first}");
        }
    }
}
