//! What stands around the music on the play screen (design §8.1): the top, the one sentence with the
//! game's figures in its corners, and the row at the bottom. It draws what it is given and says what is
//! asked ([`Act`]); `play_screen.rs` knows and does.

use std::rc::Rc;

use gpui_design_system::{Button, Icon, Palette, Type as _, palette};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::{Air, Display as _, Face, surface};
use crate::end_page::at_speed;
use crate::icons;
use crate::instruction::{Ink, Said};
use crate::ladder::{CLEAN_RUNS, STEPS};
use crate::piano_here;
use crate::play_parts::{
    AddButton, Chip, Choices, One, Picker, PlayButton, Stepper, Strip, ink, main_pill, narrow,
    pill, pill_of, sentence_height, tries, width_of,
};
use crate::practice::Playing;
use crate::repeat::{Edge, Goal};
use crate::tally::{COMBO_CAP, grouped};

/// The speeds offered, in percent.
pub const SPEEDS: [u32; 4] = [25, 50, 75, 100];

/// What the screen's controls ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Back,
    /// Be guided, from where the guide was left.
    Guide,
    /// Leave the guide.
    Choose,
    /// Back to the exercise he was given, as it was prepared.
    Exercise,
    Open(Panel),
    /// Whatever is open over the piece closes.
    Close,
    StopRepeating,
    Piano,
    Connect,
    Play,
    Hands(Playing),
    Speed(u32),
    Repeat(Edit),
}

/// A change of what he repeats. A passage is said by its place, a bar by its place in the order of play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    /// Bars to repeat are to be chosen.
    Choose,
    TakeOut(usize),
    /// The edge of a passage a bar later, or earlier.
    Move(usize, Edge, bool),
    /// A bar added, or taken out when it is in.
    Bar(usize),
    /// The music of a bar is shown, nothing changed.
    Look(usize),
    Until(Goal),
    /// What the message offers.
    Again,
}

/// What opens over the piece, one at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    /// All the steps: where the player is.
    Steps,
    /// What the exercise is, why, and when it is done.
    Why,
    More,
    Hands,
    Speed,
    /// The bars to repeat, by their numbers.
    Bars,
    /// How many rounds.
    Rounds,
    /// A passage, by its place, in the title: from which bar to which.
    Passage(usize),
}

pub type OnAct = Rc<dyn Fn(Act, &mut Window, &mut App)>;

/// A click that asks `act`.
fn asks(on: &OnAct, act: Act) -> impl Fn(&mut Window, &mut App) + 'static {
    let on = on.clone();
    move |window, cx| on(act, window, cx)
}

/// The words of the hands chosen, short in a narrow window.
pub fn hands_words(playing: Playing, short: bool) -> &'static str {
    match (playing, short) {
        (Playing::Right, false) => "Right hand",
        (Playing::Right, true) => "Right",
        (Playing::Left, false) => "Left hand",
        (Playing::Left, true) => "Left",
        (Playing::Both, false) => "Both hands",
        (Playing::Both, true) => "Both",
        (Playing::Listen, false) => "Just listen",
        (Playing::Listen, true) => "Listen",
    }
}

/// "Half speed", "60 % speed".
pub fn speed_words(percent: u32) -> String {
    match percent {
        50 => "Half speed".to_owned(),
        100 => "Full speed".to_owned(),
        percent => format!("{percent} % speed"),
    }
}

/// The hands that can be chosen: without a piano, only what there is to hear.
pub fn hands_offered(piano: bool) -> &'static [Playing] {
    const OFFERED: [Playing; 4] = [
        Playing::Right,
        Playing::Left,
        Playing::Both,
        Playing::Listen,
    ];
    match piano {
        true => &OFFERED,
        false => &OFFERED[..3],
    }
}

/// How high it is, by the room the window has.
const TOP: [f32; 4] = [48., 60., 60., 60.];

/// What is left over the sentence, under its row and at its sides.
const COACH: [(f32, f32, f32); 4] = [
    (0., 4., 20.),
    (0., 8., 20.),
    (10., 16., 24.),
    (10., 16., 24.),
];

/// How far under the sentence its row is.
const ROW_AWAY: [f32; 4] = [1., 3., 8., 8.];

/// How far apart the line and the step are on two rows, and how high the step is.
const ROWS_APART: f32 = 6.;
const STEP: f32 = 32.;

/// How high the row at the bottom is.
const BAR: [f32; 4] = [56., 62., 72., 72.];

/// The top of the screen.
pub struct Top {
    /// Where the way back goes, and as its tooltip says it.
    pub back: (&'static str, &'static str),
    pub title: SharedString,
    /// Whether the piece has a guide, and whether it leads, or gave him an exercise; none without one.
    pub guided: Option<bool>,
    /// Whether the exercise the piece was opened for is what he plays; none without one.
    pub exercise: Option<bool>,
}

pub fn top(top: Top, on: &OnAct, window: &Window, cx: &App) -> AnyElement {
    let p = palette(cx);
    let (air, short) = (Air::of(window), narrow(window));
    let back = {
        let go = asks(on, Act::Back);
        let (label, whole) = top.back;
        Button::quiet("play-back", label)
            .leading(Icon::Previous)
            .tooltip(format!("{whole} (Escape)"))
            .on_click(move |_, window, cx| go(window, cx))
    };
    let title = (!short).then(|| {
        div()
            .id("play-title")
            .aria_label(top.title.clone())
            .min_w_0()
            .face(Face(15., 22.))
            .medium()
            .text_color(p.text)
            .truncate()
            .child(top.title)
            .test_support()
    });
    let ways = (top.guided.is_some() || top.exercise.is_some()).then(|| {
        let on = on.clone();
        let one = |id, label: &'static str| One {
            id,
            label: label.into(),
            hands: None,
        };
        let exercise = top
            .exercise
            .map(|_| (Act::Exercise, one("play-exercise", "Exercise")));
        let guide = top
            .guided
            .map(|_| (Act::Guide, one("play-guide", "Guide me")));
        let choose = (Act::Choose, one("rail-leave", "I\u{2019}ll choose"));
        let ways = exercise.into_iter().chain(guide).chain([choose]);
        let (acts, ways): (Vec<Act>, Vec<One>) = ways.unzip();
        let now = match (top.exercise, top.guided) {
            (Some(true), _) => Act::Exercise,
            (_, Some(true)) => Act::Guide,
            _ => Act::Choose,
        };
        let chosen = acts.iter().position(|act| *act == now);
        Choices::new(
            "play-way",
            "How you play the piece",
            ways,
            chosen.unwrap_or(0),
            move |at, window, cx| on(acts[at], window, cx),
        )
    });
    let more = {
        let go = asks(on, Act::Open(Panel::More));
        Button::quiet("play-more", "More")
            .leading(icons::OPTIONS)
            .on_click(move |_, window, cx| go(window, cx))
    };
    let side = || div().flex_1().min_w_0().flex().items_center().gap(px(6.));
    div()
        .id("play-top")
        .flex_none()
        .w_full()
        .h(px(air.pick(TOP)))
        .px(px(20.))
        .flex()
        .items_center()
        .gap(px(12.))
        .child(side().child(back).children(title))
        .children(ways)
        .child(
            side()
                .justify_end()
                .children(piano_here::chip(false, asks(on, Act::Piano), cx))
                .child(more),
        )
        .test_support()
        .into_any_element()
}

/// What the game counts, beside the sentence.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Figures {
    pub points: u64,
    /// What the keys held earned, apart from the points; nothing is said of none.
    pub bonus: u64,
    pub row: u32,
    pub longest: u32,
    /// What the points of the whole piece are compared with, at its speed; none for a run no best
    /// score is kept of.
    pub whole: Option<Best>,
    /// That speed, in percent.
    pub speed: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Best {
    None,
    Of(u64),
}

/// The line under the points, and whether it is good news; `wide` where there is room for the speed.
fn best_words(figures: &Figures, wide: bool) -> Option<(String, bool)> {
    match figures.whole? {
        Best::None => Some(("No best score yet".to_owned(), false)),
        Best::Of(best) if figures.points > best => Some(("New best score".to_owned(), true)),
        Best::Of(best) => {
            let best = grouped(best);
            let words = match wide {
                true => format!("Best {}: {best}", at_speed(figures.speed)),
                false => format!("Best: {best}"),
            };
            Some((words, false))
        }
    }
}

/// What the keys in a row are worth, under them: in the whole piece, where the points are compared.
fn times_words(figures: &Figures) -> Option<String> {
    let times = figures.row.min(COMBO_CAP);
    (figures.whole.is_some() && times > 1).then(|| format!("{times} times the points"))
}

/// The sentence and what goes with it.
pub struct Coach {
    pub said: Said,
    /// The times in a row without a mistake, and how many bars that is: of the guide's part, or of those
    /// repeated; none elsewhere.
    pub tries: Option<(u32, usize)>,
    /// The step played, from 0; none out of the guide.
    pub step: Option<usize>,
    /// Whether he plays an exercise prepared for him, which can say why.
    pub why: bool,
    /// Whether bars go round that he can only stop: those of an exercise, or one end chosen.
    pub repeating: bool,
    /// Whether they are an exercise, whose bars he can take for his own.
    pub change: bool,
    /// Whether he plays the whole piece, and is offered to repeat a few bars.
    pub offers_repeat: bool,
    /// What he repeats, which the title holds.
    pub title: Option<Title>,
    /// None where nothing is counted.
    pub figures: Option<Figures>,
    /// What could not be saved.
    pub unsaved: Option<AnyElement>,
}

/// The title of what he repeats, in which he changes it.
pub struct Title {
    /// "Bar 2", "Bars 6 to 8", in the order of the piece; none while he has none.
    pub passages: Vec<SharedString>,
    /// The one played now, by its place.
    pub now: Option<usize>,
    /// Where the passages are scrolled to.
    pub scroll: ScrollHandle,
    /// "Round 2 of 5", and the marks of the rounds without a mistake where they end it.
    pub stands: String,
    pub clean: Option<u32>,
    /// The passage being changed.
    pub edited: Option<Edited>,
}

/// A passage as it is changed in the title.
pub struct Edited {
    pub at: usize,
    /// Its first and last bars, as the music prints them.
    pub from: String,
    pub to: String,
    /// How many bars it has.
    pub bars: usize,
    /// Whether its start can go earlier, or later, then its end.
    pub can: [bool; 4],
}

/// How far the corners reach from each side: the title stays between them.
fn corners_room(window: &Window) -> f32 {
    match (narrow(window), Air::of(window)) {
        (true, _) => 135.,
        (false, Air::Least | Air::Less) => 185.,
        (false, Air::Usual) => 200.,
        (false, Air::Large) => 300.,
    }
}

/// How high the row under the title is while he repeats bars: two lines, so that the music under it
/// never moves as what it says changes.
fn row_height(air: Air) -> f32 {
    let Face(_, line) = air.pick(LINE);
    (2. * line).max(32.)
}

/// How far down the window the title's controls end, and the row under it.
pub fn title_foot(window: &Window) -> [f32; 2] {
    let air = Air::of(window);
    let title = air.pick(TOP) + air.pick(COACH).0 + sentence_height(air);
    [title, title + air.pick(ROW_AWAY) + row_height(air)]
}

/// The least that is left to the score and the falling notes: what stands around them, at its highest.
/// Whatever is said meanwhile, it is the same.
pub fn music_room(window: &Window) -> f32 {
    let (air, [_, title]) = (Air::of(window), title_foot(window));
    let ((over, under, _), Face(_, sentence)) = (air.pick(COACH), air.pick(SENTENCE));
    let Face(_, line) = air.pick(LINE);
    // A long line is on two, or has the step under it.
    let row = match narrow(window) {
        true => (line + ROWS_APART + STEP).max(row_height(air)),
        false => row_height(air),
    };
    let said = air.pick(TOP) + over + sentence + air.pick(ROW_AWAY) + row;
    f32::from(window.viewport_size().height) - title.max(said) - under - air.pick(BAR)
}

/// The sentence that is edited, in the place of the one that says what to do.
fn edited_title(title: &Title, words: &str, on: &OnAct, window: &Window, cx: &App) -> AnyElement {
    let (p, air) = (palette(cx), Air::of(window));
    let face = match narrow(window) {
        true => Face(21., 28.),
        false => air.pick(SENTENCE),
    };
    let say = |words: &str| {
        div()
            .flex_none()
            .face(face)
            .semibold()
            .whitespace_nowrap()
            .text_color(p.text)
            .child(words.to_owned())
    };
    let gap = if narrow(window) { 7. } else { 10. };
    let row = div()
        .id("play-sentence")
        .aria_label(SharedString::from(words.to_owned()))
        .flex_none()
        .h(px(sentence_height(air)))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(gap));
    if let Some(edited) = &title.edited {
        let step = |id, value: &str, edge: Edge, [less, more]: [bool; 2]| {
            let go = |later| asks(on, Act::Repeat(Edit::Move(edited.at, edge, later)));
            Stepper::new(id, value.to_owned(), ("One bar earlier", "One bar later"))
                .less(less, go(false))
                .more(more, go(true))
        };
        let [from_less, from_more, to_less, to_more] = edited.can;
        return row
            .child(say("From bar"))
            .child(step(
                "passage-from",
                &edited.from,
                Edge::From,
                [from_less, from_more],
            ))
            .child(say("to bar"))
            .child(step("passage-to", &edited.to, Edge::To, [to_less, to_more]))
            .test_support()
            .into_any_element();
    }
    let add = AddButton::new("repeat-add", "Add bars", asks(on, Act::Open(Panel::Bars)));
    if title.passages.is_empty() {
        return row
            .child(say(words))
            .child(add)
            .test_support()
            .into_any_element();
    }
    let Face(size, _) = face;
    let lead = width_of("Repeating", size, FontWeight::SEMIBOLD, window);
    let room = f32::from(window.viewport_size().width) - 2. * corners_room(window);
    let room = room - lead - add.wide(window) - 2. * gap;
    let chips = title.passages.iter().enumerate().map(|(at, name)| {
        let chip = Chip::new(
            format!("passage-{at}"),
            name.clone(),
            title.now == Some(at),
            asks(on, Act::Open(Panel::Passage(at))),
            asks(on, Act::Repeat(Edit::TakeOut(at))),
        );
        (chip.wide(window), chip.into_any_element())
    });
    let chips = Strip::new("passages", chips.collect(), room, title.scroll.clone());
    row.child(say("Repeating"))
        .child(chips)
        .child(add)
        .test_support()
        .into_any_element()
}

/// "2 of 3 times without a mistake", "These 4 bars, 3 times without a mistake".
pub fn tries_words(clean: u32, bars: usize) -> String {
    match (clean, bars) {
        (0, 1) => format!("This bar, {CLEAN_RUNS} times without a mistake"),
        (0, bars) => format!("These {bars} bars, {CLEAN_RUNS} times without a mistake"),
        (clean, _) => format!("{clean} of {CLEAN_RUNS} times without a mistake"),
    }
}

const SENTENCE: [Face; 4] = [
    Face(23., 29.),
    Face(26., 33.),
    Face(34., 42.),
    Face(40., 48.),
];
const LINE: [Face; 4] = [
    Face(14., 20.),
    Face(14.5, 22.),
    Face(16., 24.),
    Face(16., 24.),
];

/// The size of a figure and of its line, and that of the word beside it.
const FIGURE: [(f32, f32); 4] = [(19., 29.), (22., 33.), (26., 40.), (34., 46.)];
const WORD: [Face; 4] = [
    Face(14., 17.),
    Face(15., 18.),
    Face(15., 18.),
    Face(18., 22.),
];

/// The points and the bonus beside them, no wider than `room`, which the title leaves them: without the
/// bonus's word, then smaller, when they are long.
fn won(figures: &Figures, room: f32, p: &Palette, window: &Window) -> AnyElement {
    const GAP: f32 = 5.;
    let air = Air::of(window);
    let ((size, high), Face(small, _)) = (air.pick(FIGURE), air.pick(WORD));
    let (points, bonus) = (grouped(figures.points), grouped(figures.bonus));
    let of = |words: &str, size| width_of(words, size, FontWeight::SEMIBOLD, window);
    let lead = of(&points, size) + GAP;
    let mut said = format!("+{bonus} held");
    if lead + of(&said, small) > room {
        said = format!("+{bonus}");
    }
    let share = (room / (lead + of(&said, small))).min(1.);
    let words = |words: String, size: f32, ink| {
        div()
            .face(Face((size * share).floor(), high))
            .semibold()
            .text_color(ink)
            .child(words)
    };
    div()
        .flex()
        .items_baseline()
        .gap(px(GAP))
        .child(words(points, size, p.text))
        .child(words(said, small, p.ok).id("play-held").test_support())
        .into_any_element()
}

/// A figure with its word, larger than it.
fn figure(value: String, word: &'static str, value_ink: Hsla, air: Air) -> Div {
    let (size, high) = air.pick(FIGURE);
    div()
        .flex()
        .items_baseline()
        .gap(px(4.))
        .child(
            div()
                .face(Face(size, high))
                .semibold()
                .text_color(value_ink)
                .child(value),
        )
        .child(word)
}

/// The two corners: the points on the left, the right keys in a row on the right. Under two in a row,
/// the longest row is said instead: never a zero.
fn corners(figures: &Figures, window: &Window, cx: &App) -> [Stateful<Div>; 2] {
    let (p, air) = (palette(cx), Air::of(window));
    let far = px(if narrow(window) { 24. } else { 44. });
    let corner = |id: &'static str, said: String| {
        div()
            .id(id)
            .aria_label(SharedString::from(said))
            .absolute()
            .top(px(air.pick([0., 0., 10., 12.])))
            .face(air.pick(WORD))
            .whitespace_nowrap()
            .text_color(p.mute)
    };
    let points = grouped(figures.points);
    let (said, shown) = match figures.bonus {
        0 => (
            format!("{points} points"),
            figure(points, "points", p.text, air).into_any_element(),
        ),
        bonus => (
            format!("{points} points, {} more for keys held", grouped(bonus)),
            won(figures, corners_room(window) - f32::from(far), &p, window),
        ),
    };
    let best = best_words(figures, !narrow(window));
    let left = corner("play-points", said)
        .left(far)
        .child(shown)
        .children(best.map(|(words, new)| match new {
            true => div().text_color(p.ok).semibold().child(words),
            false => div().child(words),
        }));
    let (row, longest) = (figures.row, figures.longest);
    let right = match (row, longest) {
        (2.., _) => {
            let hot = match row >= 10 {
                true => ink(crate::timeline::Hand::Right, &p),
                false => p.text,
            };
            corner("play-row", format!("{row} in a row"))
                .text_right()
                .child(figure(row.to_string(), "in a row", hot, air).justify_end())
                .children(times_words(figures).map(|words| div().child(words)))
        }
        // A row that ended is said by the longest one, never by a zero.
        (_, 2..) => corner("play-row", format!("Longest: {longest} in a row"))
            .flex()
            .gap(px(4.))
            .child("Longest:")
            .child(
                div()
                    .semibold()
                    .text_color(p.text)
                    .child(format!("{longest} in a row")),
            ),
        _ => corner("play-row", String::new()),
    };
    [left, right.right(far)]
}

pub fn coach(coach: Coach, on: &OnAct, window: &Window, cx: &App) -> AnyElement {
    let (p, air) = (palette(cx), Air::of(window));
    let words = SharedString::from(coach.said.sentence());
    let inks: Vec<(std::ops::Range<usize>, HighlightStyle)> = coach
        .said
        .title
        .iter()
        .scan(0, |from, (words, of)| {
            let range = *from..*from + words.len();
            *from = range.end;
            Some((range, *of))
        })
        .filter_map(|(range, of)| {
            let color = match of {
                Ink::Plain => return None,
                Ink::Of(hand) => ink(hand, &p),
                Ink::Wrong => p.fail,
            };
            Some((range, HighlightStyle::color(color)))
        })
        .collect();
    let title = coach.title.as_ref();
    let edited = title.map(|title| edited_title(title, &words, on, window, cx));
    let sentence = div()
        .id("play-sentence")
        .aria_label(words.clone())
        .max_w_full()
        .face(air.pick(SENTENCE))
        .semibold()
        .text_color(p.text)
        .child(StyledText::new(words).with_highlights(inks))
        .test_support()
        .into_any_element();
    let sentence = edited.unwrap_or(sentence);
    let line = div()
        .id("play-line")
        .aria_label(SharedString::from(coach.said.line.clone()))
        .min_w_0()
        .when(title.is_some(), |line| line.line_clamp(2).text_ellipsis())
        .child(coach.said.line)
        .test_support();
    // Beside what he changes, the chip at the top says the same.
    let connect = (coach.said.connect && title.is_none()).then(|| {
        let go = asks(on, Act::Connect);
        Button::quiet("play-connect", "Connect a piano")
            .on_click(move |_, window, cx| go(window, cx))
    });
    let count = coach.tries.map(|(clean, bars)| {
        let words = SharedString::from(tries_words(clean, bars));
        div()
            .id("play-tries")
            .aria_label(words.clone())
            .flex_none()
            .flex()
            .items_center()
            .gap(px(9.))
            .whitespace_nowrap()
            .child(tries(clean, &p))
            .child(words)
            .test_support()
    });
    let step = coach.step.map(|step| {
        let label = format!("Step {} of {}", step + 1, STEPS.len());
        let glyphs = (None, Some(icons::DOWN));
        pill(
            "play-step",
            label,
            glyphs,
            &p,
            asks(on, Act::Open(Panel::Steps)),
        )
    });
    // Short: beside the marks, a longer one would go under them, over the music.
    let why = coach.why.then(|| {
        let glyphs = (None, Some(icons::DOWN));
        let go = asks(on, Act::Open(Panel::Why));
        pill("exercise-why-this", "Why this?", glyphs, &p, go)
    });
    let stop = coach.repeating.then(|| {
        let glyphs = (Some(Icon::Close), None);
        let go = asks(on, Act::StopRepeating);
        pill("play-stop-repeating", "Stop repeating", glyphs, &p, go)
    });
    let change = coach.change.then(|| {
        let glyphs = (Some(Icon::Edit), None);
        pill("repeat-change", "Change", glyphs, &p, asks(on, Act::Choose))
    });
    let again = coach.offers_repeat.then(|| {
        let glyphs = (Some(icons::REPEAT), None);
        let go = asks(on, Act::Repeat(Edit::Choose));
        pill("repeat-choose", "Repeat a few bars", glyphs, &p, go)
    });
    let row_of_title: Vec<AnyElement> = match title {
        None => Vec::new(),
        Some(Title {
            edited: Some(edited),
            ..
        }) => {
            let out = asks(on, Act::Repeat(Edit::TakeOut(edited.at)));
            let glyphs = (Some(Icon::Close), None);
            vec![
                pill("passage-take-out", "Take out", glyphs, &p, out),
                main_pill(
                    "passage-done",
                    "Done",
                    Icon::Check,
                    &p,
                    asks(on, Act::Close),
                ),
            ]
        }
        Some(title) if title.passages.is_empty() => {
            let go = asks(on, Act::StopRepeating);
            let words = "Play the whole piece";
            vec![pill("play-stop-repeating", words, (None, None), &p, go)]
        }
        Some(title) => {
            let marks = title.clean.map(|clean| tries(clean, &p).into_any_element());
            let glyphs = (marks, Some(icons::DOWN));
            let go = asks(on, Act::Open(Panel::Rounds));
            let stop = asks(on, Act::StopRepeating);
            let cross = (Some(Icon::Close), None);
            vec![
                pill_of("repeat-rounds", title.stands.clone(), glyphs, false, &p, go),
                pill("play-stop-repeating", "Stop repeating", cross, &p, stop),
            ]
        }
    };
    let corners = coach
        .figures
        .as_ref()
        .map(|figures| corners(figures, window, cx).map(|corner| corner.test_support()));
    // Beside the line, what repeats bars would take it under the corners: it stays between them. While
    // bars are repeated they are one line high, over it: it has all the width.
    let choosing = title.is_some_and(|title| title.passages.is_empty());
    let beside = corners.is_some() && (coach.offers_repeat || choosing);
    // The best score, said of the whole piece, is wider than the points.
    let best = if narrow(window) { 40. } else { 90. };
    let between = f32::from(window.viewport_size().width) - 2. * (corners_room(window) + best);
    let (over, under, side) = air.pick(COACH);
    // Where there is room for one row, a long line is on two before the step goes under it: over the music,
    // a row more takes from the keys the height the hands need.
    let row = div().flex();
    let row = match (title.is_some(), narrow(window)) {
        (true, _) => row.h(px(row_height(air))),
        // The offer keeps the line on two rather than on a row of its own.
        (false, true) if !coach.offers_repeat => row.flex_wrap(),
        _ => row,
    };
    div()
        .id("play-coach")
        .relative()
        .flex_none()
        .w_full()
        .pt(px(over))
        .pb(px(under))
        .px(px(side))
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .children(corners.into_iter().flatten())
        .child(sentence)
        .child(
            row.mt(px(air.pick(ROW_AWAY)))
                .max_w_full()
                .when(beside, |row| row.max_w(px(between)))
                .items_center()
                .justify_center()
                .gap_x(px(22.))
                .gap_y(px(ROWS_APART))
                .face(air.pick(LINE))
                .text_color(p.mute)
                .child(line)
                .children(connect)
                .children(count)
                .children(step)
                .children(why)
                .children(change)
                .children(stop)
                .children(again)
                .children(row_of_title),
        )
        .children(coach.unsaved)
        .test_support()
        .into_any_element()
}

/// What the numbers on the notes are, for who never read any: the fingers, over the falling notes.
pub fn fingers(cx: &App) -> AnyElement {
    let p = palette(cx);
    let skin = gpui_design_system::color::mix(surface(&p), p.acc, 0.35);
    // The thumb, then the four others: how high each starts, and how long it is.
    let finger = |(at, (top, long)): (usize, (f32, f32))| {
        div()
            .absolute()
            .left(px(at as f32 * 15.))
            .top(px(top))
            .w(px(13.))
            .h(px(long))
            .rounded(px(6.5))
            .bg(skin)
            .text_center()
            .face(Face(10., 13.))
            .semibold()
            .text_color(p.text)
            .child((at + 1).to_string())
    };
    let long = [(34., 34.), (9., 44.), (2., 48.), (7., 44.), (18., 36.)];
    let hand = div()
        .relative()
        .flex_none()
        .w(px(73.))
        .h(px(76.))
        .child(
            div()
                .absolute()
                .left(px(12.))
                .top(px(44.))
                .w(px(61.))
                .h(px(32.))
                .rounded(px(12.))
                .bg(skin),
        )
        .children(long.into_iter().enumerate().map(finger));
    div()
        .id("play-fingers")
        .aria_label("Numbers are fingers")
        .absolute()
        .top(px(12.))
        .right(px(16.))
        .flex()
        .items_center()
        .gap(px(18.))
        .pl(px(16.))
        .pr(px(20.))
        .py(px(12.))
        .rounded(px(16.))
        .bg(surface(&p))
        .border_1()
        .border_color(p.line2)
        .face(Face(14., 21.))
        .text_color(p.mute)
        .child(hand)
        .child(
            div()
                .w(px(142.))
                .child(
                    div()
                        .semibold()
                        .text_color(p.text)
                        .child("Numbers are fingers"),
                )
                .child("1 is the thumb, 5 the little finger, on both hands."),
        )
        .test_support()
        .into_any_element()
}

/// The row at the bottom.
pub struct Bar {
    pub playing: bool,
    /// The word of the play button, where it does not only play or pause.
    pub word: Option<&'static str>,
    pub soft: bool,
    /// The bar the piece is in, as the music prints it, and how many it has.
    pub at: (String, usize),
    /// How far the piece is, from 0 to 1.
    pub gone: f32,
    pub hands: Playing,
    pub guided: bool,
    /// Whether an exercise says what to play, and not the guide.
    pub exercise: bool,
    pub piano: bool,
    pub speed: u32,
}

pub fn bar(bar: Bar, on: &OnAct, window: &Window, cx: &App) -> AnyElement {
    let p = palette(cx);
    let (air, short) = (Air::of(window), narrow(window));
    let play = PlayButton::new(bar.playing, bar.word, bar.soft, asks(on, Act::Play));
    let (at, count) = bar.at;
    let place = div()
        .id("transport-position")
        .aria_label(SharedString::from(format!("Bar {at} of {count}")))
        .flex()
        .gap(px(4.))
        .face(Face(14., 20.))
        .medium()
        .whitespace_nowrap()
        .text_color(p.text)
        .child(format!("Bar {at}"))
        .child(div().text_color(p.faint).child(format!("of {count}")))
        .test_support();
    let offered = hands_offered(bar.piano);
    // Without a piano, what is heard when nothing is played is both hands.
    let shown = match bar.hands {
        Playing::Listen if !bar.piano => Playing::Both,
        hands => hands,
    };
    let hands = match bar.guided {
        true => Picker::new(
            "transport-hands",
            hands_words(shown, false),
            asks(on, Act::Open(Panel::Hands)),
        )
        .about(Some(if bar.exercise { "You play" } else { "Guided:" }))
        .hands(shown)
        .into_any_element(),
        false => {
            let ids = [
                "transport-hands-right",
                "transport-hands-left",
                "transport-hands-both",
                "transport-hands-listen",
            ];
            let of = offered.iter().zip(ids).map(|(&hands, id)| One {
                id,
                label: hands_words(hands, short).into(),
                hands: (hands != Playing::Listen).then_some(hands),
            });
            let chosen = offered.iter().position(|&hands| hands == shown);
            let on = on.clone();
            let about = if bar.piano { "You play" } else { "You hear" };
            let choices = Choices::new(
                "transport-hands",
                about,
                of.collect(),
                chosen.unwrap_or(0),
                move |at, window, cx| on(Act::Hands(offered[at]), window, cx),
            );
            let about = (!short).then(|| {
                div()
                    .face(Face(15., 22.))
                    .whitespace_nowrap()
                    .text_color(p.mute)
                    .child(about)
            });
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(12.))
                .children(about)
                .child(choices)
                .into_any_element()
        }
    };
    let speed = Picker::new(
        "transport-speed",
        speed_words(bar.speed),
        asks(on, Act::Open(Panel::Speed)),
    )
    .about((!short).then_some("Speed"));
    let side = || div().flex_1().flex().items_center();
    let (inside, between) = if short { (18., 12.) } else { (28., 20.) };
    div()
        .id("transport")
        .relative()
        .flex_none()
        .w_full()
        .h(px(air.pick(BAR)))
        .px(px(inside))
        .flex()
        .items_center()
        .gap(px(between))
        .bg(p.bg)
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(5.))
                .bg(p.card2)
                .child(div().h_full().w(relative(bar.gone.clamp(0., 1.))).bg(p.acc)),
        )
        .child(side().gap(px(16.)).child(play).child(place))
        .child(hands)
        .child(side().justify_end().child(speed))
        .test_support()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
        TestSupportExt as _, Window, div, px, size,
    };

    use super::{
        Best, Figures, best_words, corners, corners_room, hands_offered, speed_words, times_words,
        tries_words,
    };
    use crate::practice::Playing;
    use crate::theme;

    #[test]
    fn the_tries_are_said_with_their_marks_and_never_as_a_zero() {
        assert_eq!(tries_words(0, 4), "These 4 bars, 3 times without a mistake");
        assert_eq!(tries_words(0, 1), "This bar, 3 times without a mistake");
        assert_eq!(tries_words(2, 4), "2 of 3 times without a mistake");
    }

    #[test]
    fn the_whole_piece_is_compared_with_its_best_at_its_speed() {
        let at = |points, whole, wide| {
            let figures = Figures {
                points,
                whole,
                speed: 50,
                ..Figures::default()
            };
            best_words(&figures, wide)
        };
        let of = |points, whole| at(points, whole, false);
        assert_eq!(
            at(500, Some(Best::Of(600)), true),
            Some(("Best at half speed: 600".to_owned(), false)),
            "with its speed where there is room"
        );
        assert_eq!(of(500, None), None, "a step has no best");
        assert_eq!(
            of(0, Some(Best::None)),
            Some(("No best score yet".to_owned(), false))
        );
        assert_eq!(
            of(500, Some(Best::Of(500))),
            Some(("Best: 500".to_owned(), false))
        );
        assert_eq!(
            of(501, Some(Best::Of(500))),
            Some(("New best score".to_owned(), true))
        );
    }

    #[test]
    fn a_long_row_says_what_it_is_worth_ten_times_at_most() {
        let of = |row, whole| {
            times_words(&Figures {
                row,
                whole,
                ..Figures::default()
            })
        };
        let whole = Some(Best::None);
        assert_eq!(of(4, whole).as_deref(), Some("4 times the points"));
        assert_eq!(of(50, whole).as_deref(), Some("10 times the points"));
        assert_eq!(of(1, whole), None);
        assert_eq!(of(0, whole), None, "a broken row says nothing of it");
        assert_eq!(of(50, None), None, "a step has its own line");
    }

    /// The corners alone in a window.
    struct Corners(Figures);

    impl Render for Corners {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let corners = corners(&self.0, window, cx);
            let corners = corners.map(|corner| corner.test_support());
            div().size_full().relative().children(corners)
        }
    }

    #[gpui_kit::test]
    fn the_bonus_is_beside_the_points_and_moves_nothing_however_long(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let of = |points, bonus| Figures {
            points,
            bonus,
            whole: Some(Best::Of(1_234_567)),
            speed: 100,
            ..Figures::default()
        };
        let (view, cx) = cx.add_window_view(move |_, _| Corners(of(0, 0)));
        for (width, height) in [(1100., 700.), (1100., 560.), (900., 560.), (1900., 1020.)] {
            cx.simulate_resize(size(px(width), px(height)));
            let mut heights = Vec::new();
            for (points, bonus) in [
                (1_240, 0),
                (1_240, 340),
                (98_760, 41_230),
                (1_234_567, 617_283),
            ] {
                view.update(cx, |view, cx| {
                    view.0 = of(points, bonus);
                    cx.notify();
                });
                cx.run_until_parked();
                let (corner, won, room) = cx.update(|window, _| {
                    let bounds = |id| window.try_find(id).map(|found| found.bounds());
                    let corner = bounds("play-points").unwrap();
                    (corner, bounds("play-held"), corners_room(window))
                });
                // Nothing is said of a bonus before there is one.
                assert_eq!(won.is_some(), bonus > 0);
                if let Some(won) = won {
                    assert!(won.right() <= px(room + 0.5), "{width}, {bonus}: {won:?}");
                }
                heights.push(corner.size.height);
            }
            assert!(
                heights.iter().all(|it| *it == heights[0]),
                "{width}: {heights:?}"
            );
        }
    }

    #[test]
    fn without_a_piano_there_are_only_hands_to_hear() {
        assert!(!hands_offered(false).contains(&Playing::Listen));
        assert_eq!(hands_offered(true).len(), 4);
        assert_eq!(speed_words(50), "Half speed");
        assert_eq!(speed_words(60), "60 % speed");
    }
}
