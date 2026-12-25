//! What opens over the piece on the play screen (design §8.1): the lists of its buttons ("More", the
//! hands, the speed), the bars to repeat and how many rounds, all the steps ("Where you are"), and the full pause between two steps. As
//! `play_view.rs`, it draws what it is given and says what is asked.
//!
//! "More" shows only what can be used now. The lists wait to be in the kit: its own have no second
//! line that wraps, no switch and no colour of a hand.

use std::rc::Rc;

use gpui_design_system::color::hex;
use gpui_design_system::{
    Button, Icon, Palette, Type as _, hoverable, icon, open_overlay, palette, selectable,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::{Air, BODY, Display as _, Face, SMALL, surface};
use crate::icons;
use crate::ladder::CLEAN_RUNS;
use crate::main_button::MainButton;
use crate::play_parts::{CELL_GAP, Cell, Choices, Chosen, CountChoice, One, hand_mark, tries};
use crate::play_view::{SPEEDS, hands_offered, hands_words, speed_words, title_foot};
use crate::practice::Playing;
use crate::repeat::{Goal, MOST_ROUNDS};
use crate::tally::grouped;
use crate::theme;

/// How wide "More" is, and the lists of the hands and of the speeds.
const MORE: f32 = 372.;
const HANDS: f32 = 330.;
const SPEED: f32 = 200.;

/// The lines of "More", by what they do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum More {
    /// The music waits for him, or not.
    Wait,
    /// Bars to repeat are to be chosen.
    Repeat,
    /// The bars most missed of the run that ended.
    Rework,
    /// The notes of the part, one by one.
    LearnNotes,
    /// The falling notes whole, or fading.
    BringBack,
    /// Which hand plays each line of the music.
    MixedUp,
    /// The light and sparks of the keys, on or off.
    Effects,
    /// The hands on the keys and the fingers suggested, shown or not.
    Hands,
    Help,
    /// What is shown, by its place among the views.
    Show(usize),
}

/// What "More" holds now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offers {
    /// Whether the music waits; none where it cannot.
    pub wait: Option<bool>,
    pub repeat: bool,
    /// The speed the bars most missed are practised at, once a run ended.
    pub rework: Option<u32>,
    pub learn_notes: bool,
    /// Whether the falling notes were brought back; none where they do not fade.
    pub brought_back: Option<bool>,
    /// The view chosen, by its place; none for a piece with no score.
    pub show: Option<usize>,
    pub mixed_up: bool,
    /// Whether the light and sparks are on; none where he presses no key.
    pub effects: Option<bool>,
    /// Whether the hands are shown on the keys; none where the keys are not.
    pub hands: Option<bool>,
}

type OnClick = Box<dyn Fn(&mut Window, &mut App)>;

/// What is asked by a click, handed to the play screen.
pub type On<T> = Rc<dyn Fn(T, &mut Window, &mut App)>;

/// Closes what is open.
type Close = Rc<dyn Fn(&mut Window, &mut App)>;

/// A line of a list: what stands before it, its words over what they mean, what stands after.
struct Line {
    id: &'static str,
    before: AnyElement,
    words: SharedString,
    means: Option<&'static str>,
    after: Option<AnyElement>,
}

fn line(line: Line, p: &Palette, on_click: OnClick) -> AnyElement {
    let ground = p.hover;
    let row = div()
        .id(line.id)
        .aria_label(line.words.clone())
        .flex_none()
        .flex()
        .items_center()
        .gap(px(14.))
        .w_full()
        .px(px(12.))
        .py(px(10.))
        .rounded(px(10.))
        .face(Face(14., 20.))
        .text_color(p.text)
        .cursor_pointer()
        .child(
            div()
                .flex_none()
                .w(px(22.))
                .flex()
                .justify_center()
                .child(line.before),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().medium().child(line.words))
                .children(
                    line.means
                        .map(|means| div().face(Face(13., 18.)).text_color(p.mute).child(means)),
                ),
        )
        .children(line.after)
        .on_click(move |_, window, cx| on_click(window, cx));
    hoverable(row, move |row, hover| row.bg(ground.opacity(hover))).into_any_element()
}

/// A switch as it stands at the end of a line: the line is what is clicked.
fn switch(on: bool, p: &Palette) -> AnyElement {
    div()
        .flex_none()
        .w(px(36.))
        .h(px(22.))
        .p(px(3.))
        .rounded_full()
        .bg(if on { p.acc } else { p.line2 })
        .child(
            div()
                .size(px(16.))
                .rounded_full()
                .bg(white())
                .when(on, |knob| knob.ml(px(14.))),
        )
        .into_any_element()
}

/// Where a list stands: its edge and its height from the top or the bottom of the screen.
enum Place {
    TopRight(Pixels),
    Bottom(Pixels),
    BottomRight(Pixels),
    /// In the middle, under the title.
    Top(Pixels),
}

/// A list over the piece, on a ground that takes the click that closes it.
fn list(
    id: &'static str,
    wide: f32,
    place: Place,
    lines: Vec<AnyElement>,
    close: Close,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let dismiss = close.clone();
    open_overlay(
        ElementId::Name(id.into()),
        move |window, cx| dismiss(window, cx),
        cx,
    );
    let card = div()
        .id(id)
        .occlude()
        .flex_none()
        .w(px(wide))
        .max_h(window.viewport_size().height - px(130.))
        .overflow_y_scroll()
        .p(px(8.))
        .rounded(px(16.))
        .bg(surface(&p))
        .border_1()
        .border_color(p.line2)
        .shadow(vec![BoxShadow {
            color: p.shadow.opacity(0.5),
            offset: point(px(0.), px(20.)),
            blur_radius: px(50.),
            spread_radius: px(0.),
            inset: false,
        }])
        .flex()
        .flex_col()
        .children(lines)
        .test_support();
    div()
        .id("play-list-ground")
        .absolute()
        .size_full()
        .top_0()
        .left_0()
        .occlude()
        .flex()
        .map(|ground| match place {
            Place::TopRight(top) => ground.items_start().justify_end().pt(top).pr(px(20.)),
            Place::Bottom(bottom) => ground.items_end().justify_center().pb(bottom),
            Place::BottomRight(bottom) => ground.items_end().justify_end().pb(bottom).pr(px(20.)),
            Place::Top(top) => ground.items_start().justify_center().pt(top),
        })
        .on_mouse_down(MouseButton::Left, move |_, window, cx| close(window, cx))
        .child(card)
        .test_support()
        .into_any_element()
}

/// How far over the bottom row a list stands.
fn over_the_bar(window: &Window) -> Pixels {
    px(Air::of(window).pick([64., 72., 82., 82.]))
}

/// The two ways a finger is written on a note, and what each means.
fn whose_fingers(p: &Palette) -> AnyElement {
    let sample = |plated: bool| {
        let figure = div()
            .size(px(18.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .when(plated, |plate| plate.bg(hex(theme::PAPER)))
            .child("3");
        div()
            .flex_none()
            .size(px(24.))
            .rounded(px(6.))
            .bg(hex(theme::ACCENT))
            .flex()
            .items_center()
            .justify_center()
            .face(Face(13., 18.))
            .semibold()
            .text_color(hex(theme::NIGHT))
            .child(figure)
    };
    let one = |plated, words: &'static str| {
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(sample(plated))
            .child(words)
    };
    let words = "In a white circle: written in the music. Without: suggested by Gamme. \
                 If your teacher says another finger, follow your teacher.";
    div()
        .id("more-whose-fingers")
        .aria_label(words)
        .flex_none()
        .pl(px(48.))
        .pr(px(12.))
        .pb(px(8.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .face(Face(13., 18.))
        .text_color(p.mute)
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_x(px(20.))
                .gap_y(px(6.))
                .child(one(true, "written in the music"))
                .child(one(false, "suggested by Gamme")),
        )
        .child("If your teacher says another finger, follow your teacher.")
        .test_support()
        .into_any_element()
}

/// "More".
pub fn more(
    offers: &Offers,
    on: On<More>,
    close: Close,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let glyph = |glyph: Icon| {
        icon(glyph)
            .size(px(18.))
            .text_color(p.text)
            .into_any_element()
    };
    let next = || {
        icon(Icon::Next)
            .size(px(16.))
            .text_color(p.faint)
            .into_any_element()
    };
    let item = |id, before: Icon, words: &'static str, means, after, what: More| {
        let on = on.clone();
        let row = Line {
            id,
            before: glyph(before),
            words: words.into(),
            means: Some(means),
            after,
        };
        line(row, &p, Box::new(move |window, cx| on(what, window, cx)))
    };
    let mut first = Vec::new();
    if let Some(waits) = offers.wait {
        first.push(item(
            "more-wait",
            icons::PAUSE,
            "Wait for me",
            "The music stops until you press the right key.",
            Some(switch(waits, &p)),
            More::Wait,
        ));
    }
    if offers.repeat {
        first.push(item(
            "more-repeat",
            icons::REPEAT,
            "Repeat a few bars",
            "Choose them, and how many rounds.",
            None,
            More::Repeat,
        ));
    }
    if let Some(speed) = offers.rework {
        let how = match speed {
            25 => "The ones you missed most, at 25 % speed.",
            _ => "The ones you missed most, at half speed.",
        };
        first.push(item(
            "transport-rework",
            icons::REPEAT,
            "Practise the hard bars",
            how,
            None,
            More::Rework,
        ));
    }
    if offers.learn_notes {
        first.push(item(
            "more-learn-notes",
            icons::KEYBOARD,
            "Learn its notes one by one",
            "Find each key without the rhythm.",
            None,
            More::LearnNotes,
        ));
    }
    if let Some(back) = offers.brought_back {
        first.push(item(
            "more-bring-back",
            icons::GUIDE,
            "Bring back the falling notes",
            "Show them in full again.",
            Some(switch(back, &p)),
            More::BringBack,
        ));
    }
    let mut lines = first;
    if !lines.is_empty() {
        lines.push(
            div()
                .flex_none()
                .h(px(1.))
                .mx(px(12.))
                .my(px(6.))
                .bg(p.line)
                .into_any_element(),
        );
    }
    if let Some(shown) = offers.show {
        let one = |id: &'static str, label: &'static str| One {
            id: id.into(),
            label: label.into(),
            hands: None,
        };
        let views = vec![
            one("play-view-both", "Both"),
            one("play-view-falling", "Falling notes"),
            one("play-view-score", "Music"),
        ];
        let on = on.clone();
        lines.push(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(14.))
                .px(px(12.))
                .py(px(8.))
                .child(glyph(icons::SHOW))
                .child(
                    div()
                        .flex_1()
                        .face(Face(14., 20.))
                        .medium()
                        .text_color(p.text)
                        .child("Show"),
                )
                .child(Choices::new(
                    "play-view",
                    "What is shown (v)",
                    views,
                    shown,
                    move |at, window, cx| on(More::Show(at), window, cx),
                ))
                .into_any_element(),
        );
    }
    if let Some(shown) = offers.hands {
        lines.push(item(
            "more-hands",
            icons::HAND,
            "Hands and fingers",
            "Where your hands go, and which finger plays.",
            Some(switch(shown, &p)),
            More::Hands,
        ));
        if shown {
            lines.push(whose_fingers(&p));
        }
    }
    if offers.mixed_up {
        lines.push(item(
            "play-hands",
            icons::HAND,
            "The hands are mixed up?",
            "Say which hand plays each line of the music.",
            Some(next()),
            More::MixedUp,
        ));
    }
    if let Some(on) = offers.effects {
        lines.push(item(
            "more-effects",
            icons::SPARKS,
            "Light and sparks",
            "When you press a right key.",
            Some(switch(on, &p)),
            More::Effects,
        ));
    }
    lines.push(item(
        "more-help",
        icons::HELP,
        "How does this work?",
        "Steps, points and stars, in pictures.",
        None,
        More::Help,
    ));
    let top = px(Air::of(window).pick([46., 56., 56., 56.]));
    // Wider where the words of the views need it.
    let wide = if offers.show.is_some() {
        MORE + 48.
    } else {
        MORE
    };
    list(
        "play-more-list",
        wide,
        Place::TopRight(top),
        lines,
        close,
        window,
        cx,
    )
}

/// What a choice of hands means.
fn hands_mean(playing: Playing, piano: bool) -> &'static str {
    match (playing, piano) {
        (Playing::Right, true) => "The computer plays the left",
        (Playing::Left, true) => "The computer plays the right",
        (Playing::Both, true) => "You play all of it",
        (Playing::Listen, _) => "The computer plays all of it",
        (Playing::Both, false) => "Hear the whole piece",
        (_, false) => "Hear it on its own",
    }
}

/// The hands, while guided, or in an `exercise`: that is what is chosen, and any other hands leave it
/// (none: it stays).
pub fn hands(
    piano: bool,
    exercise: bool,
    on: On<Option<Playing>>,
    close: Close,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let choose = |what: Option<Playing>| -> OnClick {
        let on = on.clone();
        Box::new(move |window, cx| on(what, window, cx))
    };
    let guide = Line {
        id: "hands-guide",
        before: icon(icons::GUIDE)
            .size(px(18.))
            .text_color(p.text)
            .into_any_element(),
        words: if exercise {
            "As in the exercise"
        } else {
            "Guide me"
        }
        .into(),
        means: Some(if exercise {
            "Another choice leaves the exercise"
        } else {
            "Right, left, then both, step by step"
        }),
        after: Some(
            icon(Icon::Check)
                .size(px(18.))
                .text_color(p.text)
                .into_any_element(),
        ),
    };
    let mut lines = vec![line(guide, &p, choose(None))];
    let ids = ["hands-right", "hands-left", "hands-both", "hands-listen"];
    for (&playing, id) in hands_offered(piano).iter().zip(ids) {
        let row = Line {
            id,
            before: hand_mark(playing, &p),
            words: hands_words(playing, false).into(),
            means: Some(hands_mean(playing, piano)),
            after: None,
        };
        lines.push(line(row, &p, choose(Some(playing))));
    }
    let place = Place::Bottom(over_the_bar(window));
    list("play-hands-list", HANDS, place, lines, close, window, cx)
}

/// How wide "Why this?" is.
const WHY: f32 = 440.;

/// "Why this?": what the exercise is (`facts`), the sentence that says why, and when it is done.
pub fn why(facts: String, why: &str, close: Close, window: &Window, cx: &mut App) -> AnyElement {
    let p = palette(cx);
    let part =
        |id: &'static str, words: String| div().id(id).aria_label(words.clone()).child(words);
    let done =
        format!("It is done when you play it {CLEAN_RUNS} times in a row without a mistake.");
    let content = div()
        .px(px(14.))
        .py(px(12.))
        .flex()
        .flex_col()
        .gap(px(8.))
        .face(Face(15., 22.))
        .text_color(p.mute)
        .child(
            part("why-facts", facts)
                .semibold()
                .text_color(p.text)
                .test_support(),
        )
        .child(part("why-reason", format!("Why: {why}")).test_support())
        .child(part("why-done", done).test_support());
    let [title, _] = title_foot(window);
    let place = Place::Top(px(title + 42.));
    let lines = vec![content.into_any_element()];
    list("play-why", WHY, place, lines, close, window, cx)
}

/// The speeds.
pub fn speeds(speed: u32, on: On<u32>, close: Close, window: &Window, cx: &mut App) -> AnyElement {
    let p = palette(cx);
    let ids = ["speed-25", "speed-50", "speed-75", "speed-100"];
    let rows = SPEEDS.into_iter().zip(ids).map(|(percent, id)| {
        let on = on.clone();
        let check = match percent == speed {
            true => icon(Icon::Check).size(px(18.)).text_color(p.text),
            false => icon(Icon::Check)
                .size(px(18.))
                .text_color(transparent_black()),
        };
        let row = Line {
            id,
            before: check.into_any_element(),
            words: speed_words(percent).into(),
            means: None,
            after: None,
        };
        line(row, &p, Box::new(move |window, cx| on(percent, window, cx)))
    });
    let lines = rows.collect();
    let place = Place::BottomRight(over_the_bar(window));
    list("play-speed-list", SPEED, place, lines, close, window, cx)
}

/// How wide the grid of the bars is, and the choice of the rounds.
const BARS: f32 = 720.;
const ROUNDS: f32 = 484.;

/// The top of a list that is changed in place: what it asks, and the button that is done with it.
fn asked(
    id: &'static str,
    words: &'static str,
    done: &'static str,
    close: &Close,
    p: &Palette,
) -> AnyElement {
    let close = close.clone();
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .id(id)
                .aria_label(words)
                .flex_1()
                .min_w_0()
                .face(Face(18., 26.))
                .semibold()
                .text_color(p.text)
                .child(words)
                .test_support(),
        )
        .child(Button::primary(done, "Done").on_click(move |_, window, cx| close(window, cx)))
        .into_any_element()
}

/// One of the bars of the piece, in the grid.
pub struct Bar {
    /// As the music prints it.
    pub name: SharedString,
    /// The same, told from another of that name: "3 (second time)".
    pub whole: String,
    /// "2nd time", where a repeat sign has it played again; none the first time.
    pub time: Option<SharedString>,
    /// Whether it is repeated.
    pub on: bool,
}

/// The bars to repeat, by their numbers.
pub struct Bars {
    /// All of them, in the order of play.
    pub bars: Vec<Bar>,
    /// Why no other passage can be added; none while one can.
    pub full: Option<&'static str>,
    /// "Bars 6 and 7", and their music; none without a score.
    pub look: Option<(SharedString, AnyElement)>,
}

/// How high the music under the grid is, by the room the window has.
pub const LOOK: [f32; 4] = [84., 104., 124., 140.];

/// What is asked of a bar: that it is added or taken out, or that its music is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnBar {
    Click(usize),
    Look(usize),
}

pub fn bars(bars: Bars, on: On<OnBar>, close: Close, window: &Window, cx: &mut App) -> AnyElement {
    let (p, air) = (palette(cx), Air::of(window));
    let view = window.viewport_size();
    let wide = BARS.min(f32::from(view.width) - 40.);
    // As the list has it: its padding, its edges, then what is around the grid.
    let (edges, side) = (18., 10.);
    let inside = wide - edges - 2. * side;
    let across = if bars.bars.len() > 40 { 20 } else { 12 };
    let gaps = CELL_GAP * (across - 1) as f32;
    let cell = ((inside - gaps) / across as f32).floor();
    let high = air.pick([28., 32., 32., 36.]);
    let [top, _] = title_foot(window);
    let top = top + 4.;
    // What the grid leaves to the rest: the window's own bottom row stays in sight.
    let look = bars.look.is_some();
    let taken = 26. + 10. + 3. * 8. + 20. + if look { 24. + air.pick(LOOK) } else { 0. };
    let most = f32::from(view.height) - top - edges - taken - air.pick([60., 66., 76., 76.]);
    // The same numbers come again after a repeat sign: a word as wide as two cells says which time.
    let mut column = 0;
    let mut placed = Vec::with_capacity(bars.bars.len());
    for (at, bar) in bars.bars.iter().enumerate() {
        let before = at.checked_sub(1).and_then(|before| bars.bars.get(before));
        let word = before.filter(|before| before.time != bar.time).map(|_| {
            let first = SharedString::from("then");
            bar.time.clone().unwrap_or(first)
        });
        if word.is_some() {
            column = if column + 2 > across { 2 } else { column + 2 };
        }
        column = column % across + 1;
        placed.push((word, column));
    }
    let tied_to_next = |at: usize| {
        let next = placed.get(at + 1).zip(bars.bars.get(at + 1));
        next.is_some_and(|((word, column), bar)| bar.on && word.is_none() && *column != 1)
    };
    let cells = bars.bars.iter().enumerate().flat_map(|(at, bar)| {
        let (click, look) = (on.clone(), on.clone());
        let tied = tied_to_next(at);
        let says = match bar.on {
            true => format!("Bar {}, repeated", bar.whole),
            false => format!("Bar {}", bar.whole),
        };
        let word = placed[at].0.clone().map(|word| {
            div()
                .flex_none()
                .w(px(2. * cell + CELL_GAP))
                .h(px(high))
                .flex()
                .items_center()
                .justify_center()
                .whitespace_nowrap()
                .face(Face(12.5, 18.))
                .text_color(p.mute)
                .child(word)
                .into_any_element()
        });
        let cell = Cell::new(
            format!("bar-{at}"),
            bar.name.clone(),
            says,
            (cell, high),
            move |window, cx| click(OnBar::Click(at), window, cx),
        )
        .on(bar.on, tied)
        .on_hover(move |window, cx| look(OnBar::Look(at), window, cx));
        word.into_iter().chain([cell.into_any_element()])
    });
    let grid = div()
        .id("bars-grid")
        .flex_none()
        .w_full()
        .max_h(px(most.max(2. * high + CELL_GAP)))
        .overflow_y_scroll()
        .child(
            div()
                .w_full()
                .flex()
                .flex_wrap()
                .gap(px(CELL_GAP))
                .children(cells),
        )
        .test_support();
    let hint = |words: &'static str, ink: Hsla| {
        div()
            .id("bars-why")
            .aria_label(words)
            .face(Face(13., 18.))
            .text_color(ink)
            .child(words)
            .test_support()
    };
    let words = match bars.full {
        Some(full) => hint(full, p.text),
        None => hint("Click a chosen bar again to take it out.", p.mute),
    };
    let music = bars.look.map(|(name, music)| {
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .id("bars-look")
                    .aria_label(name.clone())
                    .face(Face(13., 18.))
                    .text_color(p.mute)
                    .child(name)
                    .test_support(),
            )
            .child(music)
    });
    let content = div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(8.))
        .px(px(side))
        .py(px(4.))
        .child(asked(
            "bars-title",
            "Click the bars to repeat",
            "bars-done",
            &close,
            &p,
        ))
        .child(grid)
        .child(words)
        .children(music);
    let lines = vec![content.into_any_element()];
    list(
        "play-bars",
        wide,
        Place::Top(px(top)),
        lines,
        close,
        window,
        cx,
    )
}

/// How many rounds: `count` the number shown, chosen or not; `judged` whether a mistake can be heard.
pub fn rounds(
    goal: Goal,
    count: u32,
    judged: bool,
    on: On<Goal>,
    close: Close,
    window: &Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let chosen = match goal {
        Goal::Clean => Chosen::Before,
        Goal::Rounds(count) => Chosen::Count(count),
        Goal::NoEnd => Chosen::After,
    };
    let words = match count {
        1 => "1 round".to_owned(),
        count => format!("{count} rounds"),
    };
    let choice = CountChoice::new(
        "rounds",
        "How many rounds",
        (judged.then_some("3 without a mistake"), "No end"),
        chosen,
        (count, MOST_ROUNDS, words),
        move |what, window, cx| {
            let goal = match what {
                Chosen::Before => Goal::Clean,
                Chosen::Count(count) => Goal::rounds(count),
                Chosen::After => Goal::NoEnd,
            };
            on(goal, window, cx);
        },
    );
    let means = SharedString::from(goal.means());
    let content = div()
        .flex_none()
        .flex()
        .flex_col()
        .items_start()
        .gap(px(10.))
        .px(px(10.))
        .py(px(4.))
        .child(div().w_full().child(asked(
            "rounds-title",
            "How many rounds?",
            "rounds-done",
            &close,
            &p,
        )))
        .child(choice)
        .child(
            div()
                .id("rounds-means")
                .aria_label(means.clone())
                .face(Face(14., 20.))
                .text_color(p.mute)
                .child(means)
                .test_support(),
        );
    let [_, row] = title_foot(window);
    let lines = vec![content.into_any_element()];
    let place = Place::Top(px(row + 4.));
    list("play-rounds", ROUNDS, place, lines, close, window, cx)
}

/// A part of the piece, on the page of the steps.
pub struct Part {
    pub words: SharedString,
    /// "You are here", "Learned", "Later".
    pub state: SharedString,
    /// Whether its steps are those shown.
    pub shown: bool,
}

/// One of the steps of the part shown.
pub struct StepLine {
    pub words: &'static str,
    pub means: SharedString,
    pub now: bool,
    pub done: bool,
    /// Whether it can be played.
    pub open: bool,
}

/// All the steps: where the player is.
pub struct Steps {
    pub parts: Vec<Part>,
    pub steps: Vec<StepLine>,
}

/// What the page of the steps asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnSteps {
    Close,
    Look(usize),
    Play(usize),
}

/// A page over the piece, scrolled when it is higher than the window.
fn page(id: &'static str, content: Div, cx: &App) -> AnyElement {
    let p = palette(cx);
    div()
        .id(id)
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .bg(p.bg)
        .overflow_y_scroll()
        .child(
            div()
                .min_h_full()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(content),
        )
        .test_support()
        .into_any_element()
}

const TITLE: [Face; 4] = [
    Face(26., 32.),
    Face(26., 32.),
    Face(32., 40.),
    Face(42., 50.),
];

/// How many parts stand on a line.
const PARTS: usize = 6;

pub fn steps(steps: Steps, on: On<OnSteps>, window: &Window, cx: &App) -> AnyElement {
    let (p, air) = (palette(cx), Air::of(window));
    let back = {
        let on = on.clone();
        Button::secondary("steps-back", "Back to playing")
            .on_click(move |_, window, cx| on(OnSteps::Close, window, cx))
    };
    let parts: Vec<AnyElement> = steps
        .parts
        .into_iter()
        .enumerate()
        .map(|(at, part)| {
            let (edge, ground) = (if part.shown { p.acc } else { p.line }, surface(&p));
            let on = on.clone();
            let hover_ground = p.hover;
            let tile = div()
                .id(ElementId::Name(format!("steps-part-{at}").into()))
                .aria_label(SharedString::from(format!(
                    "{}: {}",
                    part.words, part.state
                )))
                .w_full()
                .h_full()
                .px(px(15.))
                .py(px(air.pick([9., 12., 12., 12.])))
                .rounded(px(14.))
                .border_2()
                .border_color(edge)
                .bg(ground)
                .face(Face(13., 19.))
                .text_color(p.mute)
                .cursor_pointer()
                .child(
                    div()
                        .face(Face(15., 20.))
                        .semibold()
                        .text_color(p.text)
                        .child(part.words),
                )
                .child(part.state)
                .on_click(move |_, window, cx| on(OnSteps::Look(at), window, cx));
            let tile = hoverable(tile, move |tile, hover| match hover > 0. {
                true => tile.bg(gpui_design_system::color::mix(ground, hover_ground, hover)),
                false => tile,
            });
            div()
                .w(relative(1. / PARTS as f32))
                .p(px(5.))
                .child(tile)
                .into_any_element()
        })
        .collect();
    let mut columns = [Vec::new(), Vec::new()];
    let half = steps.steps.len().div_ceil(2);
    for (at, step) in steps.steps.into_iter().enumerate() {
        columns[usize::from(at >= half)].push(step_line(at, step, air, &on, &p));
    }
    let column = |lines: Vec<AnyElement>| {
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(air.pick([4., 4., 8., 8.])))
            .children(lines)
    };
    let [left, right] = columns.map(column);
    let content = div()
        .w_full()
        .max_w(px(air.pick([980., 980., 980., 1_180.])))
        .px(px(air.pick([28., 28., 32., 32.])))
        .py(px(air.pick([18., 18., 28., 28.])))
        .flex()
        .flex_col()
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .child(
                    div()
                        .id("steps-title")
                        .aria_label("Where you are")
                        .flex_1()
                        .face(air.pick(TITLE))
                        .semibold()
                        .text_color(p.text)
                        .child("Where you are")
                        .test_support(),
                )
                .child(back),
        )
        .child(
            div()
                .mt(px(4.))
                .face(Face(16., 24.))
                .text_color(p.mute)
                .child(
                    "You learn the piece a few bars at a time. Playing them three times in a row \
                     without a mistake finishes a step.",
                ),
        )
        .child(
            div()
                .mx(px(-5.))
                .my(px(air.pick([7., 9., 16., 20.])))
                .flex()
                .flex_wrap()
                .children(parts),
        )
        .child(div().flex().gap(px(14.)).child(left).child(right))
        .child(
            div()
                .mt(px(air.pick([10., 14., 20., 20.])))
                .face(BODY)
                .text_color(p.mute)
                .child(
                    "A finished step can be played again whenever you like. Later you play two \
                     parts in a row, then the whole piece.",
                ),
        );
    page("play-steps", content, cx)
}

fn step_line(at: usize, step: StepLine, air: Air, on: &On<OnSteps>, p: &Palette) -> AnyElement {
    let number = div()
        .flex_none()
        .size(px(30.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .face(Face(14., 20.))
        .semibold();
    let number = match (step.now, step.done) {
        (true, _) => number
            .bg(p.acc)
            .text_color(p.on_acc)
            .child((at + 1).to_string()),
        (_, true) => number
            .bg(p.ok_bg)
            .child(icon(Icon::Check).size(px(16.)).text_color(p.ok)),
        _ => number
            .border_2()
            .border_color(p.line2)
            .child((at + 1).to_string()),
    };
    let state = match () {
        () if step.now => "now",
        () if step.done => "done",
        () => "later",
    };
    let (chosen, hover_ground) = (p.sel, p.hover);
    let row = div()
        .id(ElementId::Name(format!("rail-step-{}", at + 1).into()))
        .aria_label(SharedString::from(format!(
            "Step {}: {}, {state}",
            at + 1,
            step.words
        )))
        .flex_none()
        .flex()
        .items_center()
        .gap(px(14.))
        .px(px(16.))
        .py(px(air.pick([5., 7., 11., 15.])))
        .rounded(px(14.))
        .face(Face(15., 20.))
        .text_color(if step.now { p.text } else { p.mute })
        .child(number)
        .child(
            div()
                .min_w_0()
                .child(div().medium().child(step.words))
                .child(div().face(Face(13., 18.)).child(step.means)),
        );
    if !step.open {
        return row
            .when(step.now, |row| row.bg(chosen))
            .test_support()
            .into_any_element();
    }
    let on = on.clone();
    let row = row
        .cursor_pointer()
        .on_click(move |_, window, cx| on(OnSteps::Play(at), window, cx));
    selectable(row, step.now, move |row, hover, now| {
        row.bg(gpui_design_system::color::mix(
            hover_ground.opacity(hover * (1. - now)),
            chosen,
            now,
        ))
    })
    .into_any_element()
}

/// What a pause says is done, before the points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Done {
    /// [`CLEAN_RUNS`](crate::ladder::CLEAN_RUNS) times in a row without a mistake.
    Clean,
    /// So many rounds, mistakes or not.
    Rounds(u32),
}

/// The pause between two steps, or once an exercise is done or a repeat is over: what is learned, what it earned, what
/// comes next.
pub struct Passed {
    /// "Right hand learned".
    pub title: String,
    /// "Bars 1 to 4, slowly."
    pub line: String,
    pub done: Done,
    /// Whether anything was counted: without a piano, nothing is.
    pub counted: bool,
    /// The points of the step, and its longest row.
    pub points: u64,
    pub longest: u32,
    /// "Next: the left hand, same bars", and "Step 2 of 8"; none once the piece is learned.
    pub next: Option<(String, String)>,
    /// The music of what comes next.
    pub music: Option<AnyElement>,
    /// "Go on", "Play the whole piece".
    pub go_on: &'static str,
    /// "Play the right hand again".
    pub again: String,
    /// "Stop for today", "Back to your results", "Change the bars".
    pub stop: &'static str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnPassed {
    GoOn,
    Again,
    Stop,
}

/// What a step earned: a figure or marks over its words.
fn earned(
    id: &'static str,
    figure: AnyElement,
    words: String,
    air: Air,
    p: &Palette,
) -> AnyElement {
    let (size, high) = air.pick([(20., 27.), (20., 27.), (24., 32.), (30., 40.)]);
    div()
        .id(id)
        .aria_label(SharedString::from(words.clone()))
        .flex_none()
        .min_w(px(air.pick([190., 190., 190., 240.])))
        .px(px(16.))
        .py(px(air.pick([7., 7., 12., 12.])))
        .rounded(px(16.))
        .bg(surface(p))
        .border_1()
        .border_color(p.line)
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .h(px(high))
                .flex()
                .items_center()
                .face(Face(size, high))
                .semibold()
                .text_color(p.text)
                .child(figure),
        )
        .child(div().face(SMALL).text_color(p.mute).child(words))
        .test_support()
        .into_any_element()
}

pub fn passed(passed: Passed, on: On<OnPassed>, window: &Window, cx: &App) -> AnyElement {
    let (p, air) = (palette(cx), Air::of(window));
    let seal = px(air.pick([40., 54., 76., 92.]));
    let clean = crate::ladder::CLEAN_RUNS;
    let points = format!("+{}", grouped(passed.points));
    let done = match passed.done {
        Done::Clean => (
            tries(clean, &p).into_any_element(),
            format!("{clean} times without a mistake"),
        ),
        Done::Rounds(1) => ("1".into_any_element(), "round".to_owned()),
        Done::Rounds(count) => (count.to_string().into_any_element(), "rounds".to_owned()),
    };
    let tiles = [
        earned("passed-tries", done.0, done.1, air, &p),
        earned(
            "passed-points",
            points.into_any_element(),
            "points".to_owned(),
            air,
            &p,
        ),
        earned(
            "passed-row",
            passed.longest.to_string().into_any_element(),
            "right keys in a row".to_owned(),
            air,
            &p,
        ),
    ];
    let next = passed.next.map(|(next, step)| {
        div()
            .w_full()
            .px(px(24.))
            .py(px(air.pick([10., 14., 20., 20.])))
            .rounded(px(22.))
            .bg(surface(&p))
            .border_1()
            .border_color(p.line)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .id("passed-next")
                            .aria_label(SharedString::from(next.clone()))
                            .flex_1()
                            .min_w_0()
                            .face(Face(17., 24.))
                            .semibold()
                            .text_color(p.text)
                            .child(next)
                            .test_support(),
                    )
                    .child(div().flex_none().face(BODY).text_color(p.mute).child(step)),
            )
            .children(passed.music)
    });
    let act = |what: OnPassed| {
        let on = on.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| on(what, window, cx)
    };
    let (title, line) = (
        SharedString::from(passed.title),
        SharedString::from(passed.line),
    );
    let gap = px(air.pick([12., 16., 24., 26.]));
    let content = div()
        .w_full()
        .max_w(px(air.pick([820., 820., 820., 1_080.])))
        .px(px(28.))
        .py(px(air.pick([8., 16., 28., 28.])))
        .flex()
        .flex_col()
        .items_center()
        .text_center()
        .child(
            div()
                .flex_none()
                .size(seal)
                .rounded_full()
                .bg(p.ok_bg)
                .flex()
                .items_center()
                .justify_center()
                .mb(px(air.pick([6., 10., 18., 18.])))
                .child(icon(Icon::Check).size(seal * 0.48).text_color(p.ok)),
        )
        .child(
            div()
                .id("passed-title")
                .aria_label(title.clone())
                .face(air.pick([
                    Face(32., 38.),
                    Face(32., 38.),
                    Face(42., 50.),
                    Face(54., 62.),
                ]))
                .semibold()
                .text_color(p.text)
                .child(title)
                .test_support(),
        )
        .child(
            div()
                .id("passed-line")
                .aria_label(line.clone())
                .mt(px(air.pick([4., 4., 8., 8.])))
                .face(air.pick([
                    Face(16., 23.),
                    Face(16., 23.),
                    Face(18., 27.),
                    Face(20., 30.),
                ]))
                .text_color(p.mute)
                .child(line)
                .test_support(),
        )
        .child(
            div()
                .mt(px(air.pick([12., 12., 20., 20.])))
                .flex()
                .justify_center()
                .gap(px(14.))
                .children(passed.counted.then_some(tiles).into_iter().flatten()),
        )
        .child(div().h(gap))
        .children(next)
        .child(
            div()
                .mt(gap)
                .flex()
                .flex_wrap()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .child(MainButton::new("rail-go-on", passed.go_on).on_click(act(OnPassed::GoOn)))
                .child(
                    MainButton::beside("passed-again", passed.again).on_click(act(OnPassed::Again)),
                )
                .child(
                    MainButton::beside("passed-stop", passed.stop).on_click(act(OnPassed::Stop)),
                ),
        );
    page("play-passed", content, cx)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_design_system::{Identity, Theme};
    use gpui_kit::{
        Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, Window, div,
    };

    use super::{Done, OnPassed, Passed, passed};
    use crate::doc_page::testing::{SIZES, click_the_last};
    use crate::main_button::testing::one_height;
    use crate::theme;

    /// The pause between two steps, or after an exercise, alone in a window, and what it asked.
    struct Pause {
        exercise: bool,
        asked: Rc<RefCell<Vec<OnPassed>>>,
    }

    impl Render for Pause {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let step = Passed {
                title: "Right hand learned".to_owned(),
                line: "Bars 1 to 4, slowly.".to_owned(),
                done: Done::Clean,
                counted: true,
                points: 1_200,
                longest: 24,
                next: Some((
                    "Next: the left hand, same bars".into(),
                    "Step 2 of 8".into(),
                )),
                music: None,
                go_on: "Go on",
                again: "Play the right hand again".to_owned(),
                stop: "Stop for today",
            };
            let exercise = Passed {
                title: "Bars 2, 6 and 13 learned".to_owned(),
                line: "Where you missed the most, at half speed.".to_owned(),
                done: Done::Clean,
                counted: true,
                points: 4_200,
                longest: 31,
                next: None,
                music: None,
                go_on: "Play it all again",
                again: "Practise them once more".to_owned(),
                stop: "Back to your results",
            };
            let earned = if self.exercise { exercise } else { step };
            let asked = self.asked.clone();
            let on = Rc::new(move |what, _: &mut Window, _: &mut gpui_kit::App| {
                asked.borrow_mut().push(what);
            });
            div().size_full().child(passed(earned, on, window, cx))
        }
    }

    fn one_height_and_in_reach(cx: &mut TestAppContext, exercise: bool) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let asked = Rc::new(RefCell::new(Vec::new()));
        let pause = Pause {
            exercise,
            asked: asked.clone(),
        };
        let (_, cx) = cx.add_window_view(move |_, _| pause);
        cx.run_until_parked();
        for size in SIZES {
            click_the_last(cx, size, "passed-stop");
            assert_eq!(asked.take(), [OnPassed::Stop], "{size:?}");
        }
        one_height(cx, &["rail-go-on", "passed-again", "passed-stop"]);
    }

    #[gpui_kit::test]
    fn the_buttons_of_a_pause_have_one_height_and_are_in_reach(cx: &mut TestAppContext) {
        one_height_and_in_reach(cx, false);
    }

    #[gpui_kit::test]
    fn the_buttons_after_an_exercise_have_one_height_and_are_in_reach(cx: &mut TestAppContext) {
        one_height_and_in_reach(cx, true);
    }
}
