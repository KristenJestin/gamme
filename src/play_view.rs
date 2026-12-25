//! What stands around the music on the play screen (design §8.1): the top, and the row at the bottom, where
//! every choice is in sight; the strip between the top and the music is `strip.rs`'s. It draws what it is
//! given and says what is asked ([`Act`]); `play_screen.rs` knows and does.

use std::rc::Rc;

use gpui_design_system::{Button, Icon, Type as _, palette, tipped_when_cut};
use gpui_kit::*;

use crate::display::{Air, Display as _, Face, surface};
use crate::icons;
use crate::piano_here;
use crate::play_parts::{Choices, One, PlayButton, hand_mark, narrow};
use crate::practice::Playing;
pub use crate::practice::SPEEDS;
use crate::repeat::Goal;
use crate::strip::{self, Stand};

/// What the screen's controls ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Back,
    /// Back to the whole piece, stopped at its start.
    Whole,
    Open(Panel),
    /// Whatever is open over the piece closes.
    Close,
    Piano,
    Play,
    /// From the first bar, at once.
    FromStart,
    Hands(Playing),
    Speed(u32),
    /// The music waits for him, or no more.
    Wait,
    /// Bars to repeat are to be chosen, or those repeated changed.
    Bars,
    Repeat(Edit),
}

/// A change of what he repeats, a bar said by its place in the order of play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    /// A bar added, or taken out when it is in.
    Bar(usize),
    /// The music of a bar is shown, nothing changed.
    Look(usize),
    Until(Goal),
}

/// What opens over the piece, one at a time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    /// All the steps: where the player is.
    Steps,
    /// What the exercise is, why, and when it is done.
    Why,
    More,
    /// The bars to repeat, by their numbers.
    Bars,
    /// How many rounds.
    Rounds,
}

pub type OnAct = Rc<dyn Fn(Act, &mut Window, &mut App)>;

/// A click that asks `act`.
pub fn asks(on: &OnAct, act: Act) -> impl Fn(&mut Window, &mut App) + 'static {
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

/// How high the top is, by the room the window has, and the row at the bottom.
const TOP: [f32; 4] = [48., 56., 60., 60.];
const BAR: [f32; 4] = [56., 64., 72., 72.];

/// Under these widths, what the choices of the bottom are about is left out, then the hands are one word.
const NAMED: Pixels = px(1_280.);
const WORDY: Pixels = px(1_180.);

/// The top of the screen.
pub struct Top {
    /// Where the way back goes, and as its tooltip says it.
    pub back: (&'static str, &'static str),
    pub title: SharedString,
}

pub fn top(top: Top, on: &OnAct, window: &mut Window, cx: &mut App) -> AnyElement {
    let (p, air) = (palette(cx), Air::of(window));
    let back = {
        let go = asks(on, Act::Back);
        let (label, whole) = top.back;
        Button::quiet("play-back", label)
            .leading(Icon::Previous)
            .tooltip(format!("{whole} (Escape)"))
            .on_click(move |_, window, cx| go(window, cx))
    };
    let title = div()
        .id("play-title")
        .aria_label(top.title.clone())
        .min_w_0()
        .face(Face(15., 22.))
        .medium()
        .text_color(p.text)
        .truncate()
        .child(top.title.clone());
    let title = tipped_when_cut(title, top.title, window, cx);
    let more = {
        let go = asks(on, Act::Open(Panel::More));
        Button::quiet("play-more", "More")
            .leading(icons::OPTIONS)
            .on_click(move |_, window, cx| go(window, cx))
    };
    let chip = piano_here::chip(false, asks(on, Act::Piano), cx);
    div()
        .id("play-top")
        .flex_none()
        .w_full()
        .h(px(air.pick(TOP)))
        .px(px(20.))
        .flex()
        .items_center()
        .gap(px(6.))
        .child(div().flex_none().child(back))
        .child(div().flex_1().min_w_0().flex().child(title))
        .children(chip)
        .child(div().flex_none().child(more))
        .test_support()
        .into_any_element()
}

/// How far down the window the strip ends.
pub fn strip_foot(window: &Window) -> f32 {
    let air = Air::of(window);
    air.pick(TOP) + strip::height(air)
}

/// What is left to the score and the falling notes: what stands around them has one height, whatever is said.
pub fn music_room(window: &Window) -> f32 {
    let high = f32::from(window.viewport_size().height);
    high - strip_foot(window) - Air::of(window).pick(BAR)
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
    /// It gives its word to the button.
    pub stand: Stand,
    /// The first bar of what is played, as the music prints it, while it is stopped after it.
    pub from: Option<String>,
    /// The bar the piece is in, and how many it has: not said of a part of it.
    pub at: (String, Option<usize>),
    /// How far the piece is, from 0 to 1.
    pub gone: f32,
    pub hands: Playing,
    /// In percent.
    pub speed: u32,
    pub piano: bool,
    /// Who set the hands and the speed, when they cannot be changed: "set by the guide".
    pub set: Option<&'static str>,
}

pub fn bar(bar: Bar, on: &OnAct, window: &Window, cx: &App) -> AnyElement {
    let p = palette(cx);
    let (air, short) = (Air::of(window), narrow(window));
    let wide = window.viewport_size().width;
    let glyph = match bar.stand {
        Stand::Playing => icons::PAUSE,
        Stand::Over => icons::AGAIN,
        Stand::Start | Stand::Paused(_) => Icon::Play,
    };
    let playing = bar.stand == Stand::Playing;
    let play = PlayButton::new(bar.stand.button(), glyph, playing, asks(on, Act::Play));
    // Where there is little room, the strip alone says which bar it is paused at.
    let placed = !short || bar.from.is_none();
    let from = bar.from.map(|from| {
        let go = asks(on, Act::FromStart);
        Button::quiet("transport-from", format!("From bar {from}"))
            .leading(icons::FIRST)
            .on_click(move |_, window, cx| go(window, cx))
    });
    let (at, count) = bar.at;
    let count = count.map(|count| format!("of {count}"));
    let said = match &count {
        Some(count) => format!("Bar {at} {count}"),
        None => format!("Bar {at}"),
    };
    let place = div()
        .id("transport-position")
        .aria_label(SharedString::from(said))
        .flex()
        .gap(px(4.))
        .face(Face(14., 20.))
        .medium()
        .whitespace_nowrap()
        .text_color(p.text)
        .child(format!("Bar {at}"))
        .children(count.map(|count| div().text_color(p.faint).child(count)))
        .test_support();
    let about = |words: &'static str| {
        (wide >= NAMED).then(|| {
            div()
                .face(Face(14., 20.))
                .whitespace_nowrap()
                .text_color(p.mute)
                .child(words)
        })
    };
    // Without a piano, what is heard when nothing is played is both hands.
    let shown = match bar.hands {
        Playing::Listen if !bar.piano => Playing::Both,
        hands => hands,
    };
    let choices = match bar.set {
        Some(by) => {
            let hands = hands_words(shown, false);
            let mut speed = speed_words(bar.speed);
            speed.make_ascii_lowercase();
            let set = format!("{hands}, {speed}");
            vec![
                div()
                    .id("transport-set")
                    .aria_label(SharedString::from(format!("{set}, {by}")))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .face(Face(14., 20.))
                    .medium()
                    .whitespace_nowrap()
                    .text_color(p.text)
                    .child(hand_mark(shown, &p))
                    .child(match short {
                        true => set,
                        false => format!("{set},"),
                    })
                    .children((!short).then(|| div().text_color(p.mute).child(by)))
                    .test_support()
                    .into_any_element(),
            ]
        }
        None => {
            let offered = hands_offered(bar.piano);
            let one = |hands: &Playing| One {
                id: match hands {
                    Playing::Right => "transport-hands-right",
                    Playing::Left => "transport-hands-left",
                    Playing::Both => "transport-hands-both",
                    Playing::Listen => "transport-hands-listen",
                }
                .into(),
                label: hands_words(*hands, wide < WORDY).into(),
                hands: (*hands != Playing::Listen).then_some(*hands),
            };
            let chosen = offered.iter().position(|&hands| hands == shown);
            let words = if bar.piano { "You play" } else { "You hear" };
            let on_hands = on.clone();
            let hands = Choices::new(
                "transport-hands",
                words,
                offered.iter().map(one).collect(),
                chosen.unwrap_or(0),
                move |at, window, cx| on_hands(Act::Hands(offered[at]), window, cx),
            );
            let one = |speed: u32| One {
                id: format!("transport-speed-{speed}").into(),
                label: format!("{speed} %").into(),
                hands: None,
            };
            let chosen = SPEEDS.iter().position(|&speed| speed == bar.speed);
            let on_speed = on.clone();
            let speeds = Choices::new(
                "transport-speed",
                "Speed",
                SPEEDS.into_iter().map(one).collect(),
                // Another speed, a step's say, is none of them.
                chosen.unwrap_or(SPEEDS.len()),
                move |at, window, cx| on_speed(Act::Speed(SPEEDS[at]), window, cx),
            );
            let group = |about: Option<Div>, choices: Choices| {
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .children(about)
                    .child(choices)
                    .into_any_element()
            };
            vec![group(about(words), hands), group(about("Speed"), speeds)]
        }
    };
    let (inside, between) = if short { (14., 12.) } else { (20., 20.) };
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
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(if short { 9. } else { 12. }))
                .child(play)
                .children(from)
                .children(placed.then_some(place)),
        )
        .children(choices)
        .test_support()
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::hands_offered;
    use crate::practice::Playing;

    #[test]
    fn without_a_piano_there_are_only_hands_to_hear() {
        assert!(!hands_offered(false).contains(&Playing::Listen));
        assert_eq!(hands_offered(true).len(), 4);
    }
}
