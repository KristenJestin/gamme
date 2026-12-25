//! The end of a piece as a page (design §5.3 and §8.1): the points and what they are beside the best
//! score, the stars and what earned them, the hardest bars, and one thing to do next. Without a piano
//! nothing was counted: it says so, and offers what there is to hear.
//!
//! What it says is made of a run's [`Summary`] and of what the run did to what is kept ([`Outcome`]),
//! both pure ([`Played::of`]); [`EndPage`] draws it over the play screen, and says what is asked
//! ([`Do`]).

use std::rc::Rc;
use std::sync::Arc;

use gpui_design_system::{Button, Icon, Type as _, icon, palette};
use gpui_kit::*;

use crate::display::{Air, BODY, Display as _, Face, SMALL, surface};
use crate::excerpt::{Excerpt, ExcerptView};
use crate::figures;
use crate::glow::round_glow;
use crate::icons;
use crate::main_button::MainButton;
use crate::piano_here::{self, NoPiano};
use crate::play_view::speed_words;
use crate::practice::Playing;
use crate::progress::Outcome;
use crate::run_end::{Faults, MOST_MISSED, Summary, measure_name};
use crate::stars;
use crate::tally::grouped;
use crate::timeline::Hand;
use crate::top_bar::TopBar;

/// What the page asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// The hardest bars, again and again, slower.
    Practise,
    /// The whole piece again, as it was played or heard.
    Again,
    /// The same at another speed, in percent.
    AtSpeed(u32),
    /// The piece again, these hands heard.
    Hear(Playing),
    /// The whole piece, stopped at its start.
    Whole,
    /// Leave the piece.
    Back,
    /// The chip of the piano.
    Piano,
    Connect,
}

type On = Rc<dyn Fn(Do, &mut Window, &mut App)>;

/// A result: a figure over its words.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Tile {
    id: &'static str,
    figure: String,
    words: String,
}

/// What the bars most missed are called, and how much of the mistakes is theirs.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Hard {
    title: String,
    share: String,
}

/// The piece's stars, kept ones among them, of the `most` it has, and what is said of them: that they
/// are the player's reward, then what wins the next one.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Stars {
    won: u8,
    most: u8,
    title: String,
    line: &'static str,
}

/// The end of a piece the player played.
#[derive(Clone, Debug, PartialEq)]
pub struct Played {
    stars: Stars,
    new_best: bool,
    title: String,
    line: String,
    tiles: Vec<Tile>,
    today: Option<String>,
    hard: Option<Hard>,
    main: (Do, String),
    second: Option<(Do, String)>,
}

/// "at half speed", "at 75 % speed".
pub fn at_speed(percent: u32) -> String {
    let words = speed_words(percent);
    let mut letters = words.chars();
    let first = letters.next().map(|first| first.to_ascii_lowercase());
    format!(
        "at {}",
        first.into_iter().chain(letters).collect::<String>()
    )
}

/// "6 and 7", "3, 5 and 7".
fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => format!("{} and {last}", first.join(", ")),
    }
}

/// The names of `bars`, as the score prints them, each once: what a repeat plays again is one bar.
fn printed(bars: impl Iterator<Item = usize>, names: &[impl AsRef<str>]) -> Vec<String> {
    let mut printed: Vec<String> = Vec::new();
    for bar in bars {
        let name = match names.get(bar) {
            Some(name) => name.as_ref().to_owned(),
            None => measure_name(bar, names),
        };
        if !printed.contains(&name) {
            printed.push(name);
        }
    }
    printed
}

/// The hardest bars of the run, `names` those of the piece in the order of play; none when nothing was
/// missed. The mistakes of a bar are counted each time it is played.
fn hard(summary: &Summary, names: &[impl AsRef<str>]) -> Option<(Hard, usize)> {
    let plan = summary.rework.as_ref()?;
    let bars = printed(plan.measures.iter().copied(), names);
    let of = |faults: &Faults| faults.missed + faults.wrong + faults.late;
    let all: u32 = summary.faults.iter().map(of).sum();
    let theirs: u32 = summary
        .faults
        .iter()
        .filter(|faults| {
            let one = printed(std::iter::once(faults.measure), names);
            bars.contains(&one[0])
        })
        .map(of)
        .sum();
    let missed = summary.faults.iter().all(|it| it.wrong + it.late == 0);
    let what = match (missed, all) {
        (true, 1) => "missed note",
        (true, _) => "missed notes",
        (false, 1) => "mistake",
        (false, _) => "mistakes",
    };
    let share = match (theirs == all, all) {
        (true, 1) => format!("the only {what}"),
        (true, _) => format!("all {all} {what}"),
        (false, _) => format!("{theirs} of the {all} {what}"),
    };
    let title = match bars.len() {
        1 => format!("Bar {} was the hardest", bars[0]),
        _ => format!("Bars {} were the hardest", listed(&bars)),
    };
    Some((Hard { title, share }, bars.len()))
}

/// The line under the points: what they are beside the best score of the same hand and speed, or why they
/// are not.
fn line(summary: &Summary, kept: Option<&Outcome>) -> String {
    let (score, speed) = (summary.standing.score, at_speed(summary.feat.speed));
    let Some(kept) = kept else {
        return format!("You played it {speed}.");
    };
    let Some(compared) = kept.compared() else {
        return match () {
            () if score == 0 => "Play it again whenever you like.",
            () if summary.feat.waited => "A best score is kept when the music does not wait.",
            () => "A best score is kept for the whole piece, from its first note.",
        }
        .to_owned();
    };
    let speed = match compared.hand {
        Some(Hand::Right) => format!("{speed} with the right hand"),
        Some(Hand::Left) => format!("{speed} with the left hand"),
        None => speed,
    };
    match compared.before {
        None => format!("Your first score {speed}."),
        Some(best) if score > best => format!(
            "{} more than your last best, {speed}.",
            grouped(score - best)
        ),
        Some(best) if score == best => format!("The same as your best {speed}."),
        Some(best) => format!(
            "Your best {speed} is still {}: {} to go.",
            grouped(best),
            grouped(best - score)
        ),
    }
}

impl Stars {
    /// `won` are the piece's, this run's among them.
    fn of(summary: &Summary, won: u8) -> Self {
        // A piece with no score to read has no third star (`stars.rs`).
        let most = match summary.feat.engraved {
            true => stars::MOST,
            false => stars::MOST - 1,
        };
        let most = most.max(won);
        let title = match won {
            0 => "Stars are your reward for this piece".to_owned(),
            _ => {
                let won_said = match won {
                    1 => "1 star".to_owned(),
                    won if won < most => format!("{won} stars"),
                    2 => "both stars".to_owned(),
                    won => format!("all {won} stars"),
                };
                // Those of an earlier run: this one won fewer.
                let kept = if summary.stars < won { ", kept" } else { "" };
                format!("Your reward for this piece: {won_said}{kept}")
            }
        };
        let line = match won {
            0 => {
                "First star: the whole piece at half speed or faster, 9 notes in 10 on time, and the \
                 music does not wait."
            }
            1 => {
                "Next star: the whole piece at 75 % speed or faster, 9 notes in 10 on time, and the \
                 music does not wait."
            }
            2 if most > 2 => {
                "Next star: the whole piece at full speed, without the falling notes, 9 notes in 10 \
                 on time, and the music does not wait."
            }
            2 => "A piece with no score to read has two stars.",
            _ => "Won at full speed, without the falling notes, 9 notes in 10 on time.",
        };
        Self {
            won,
            most,
            title,
            line,
        }
    }
}

impl Played {
    /// The end of the run `summary`, `names` the bars as the score prints them, in the order of play;
    /// `kept` what the run did to what is kept of the piece, none until it is, or when it is not;
    /// `known` the piece's stars all the same; `today` the day's minutes and whether its goal is
    /// reached, none without a goal.
    pub fn of(
        summary: &Summary,
        names: &[impl AsRef<str>],
        kept: Option<&Outcome>,
        known: u8,
        today: Option<(String, bool)>,
    ) -> Self {
        let (score, feat) = (summary.standing.score, &summary.feat);
        let stars = summary.stars.max(known);
        let stars = stars.max(kept.map_or(0, |kept| kept.stars));
        let reward = Stars::of(summary, stars);
        let (struck, owed) = summary.struck;
        let longest = summary.standing.best_combo;
        let mut tiles = Vec::new();
        if struck > 0 {
            tiles.push(Tile {
                id: "end-notes",
                figure: format!("{struck} of {owed}"),
                words: "notes played".to_owned(),
            });
        }
        // Never a zero.
        if longest > 1 {
            tiles.push(Tile {
                id: "end-row",
                figure: longest.to_string(),
                words: "right keys in a row".to_owned(),
            });
        }
        // Apart from the points, which are what the best score is compared with.
        if summary.standing.bonus > 0 {
            tiles.push(Tile {
                id: "end-held",
                figure: format!("+{}", grouped(summary.standing.bonus)),
                words: "bonus for keys held".to_owned(),
            });
        }

        // The star after the one this run earned, at the speed it asks.
        let compared = kept.and_then(Outcome::compared);
        let before = compared.and_then(|compared| compared.before);
        let beaten = before.is_none_or(|best| score > best);
        let next = (summary.stars > 0 && summary.stars == stars && stars < reward.most)
            .then(|| stars::SPEEDS[usize::from(stars)]);
        let faster = next
            .filter(|&speed| beaten && speed > feat.speed)
            .map(|speed| {
                let speed_said = match speed {
                    100 => "full speed".to_owned(),
                    speed => format!("{speed} % speed"),
                };
                (
                    Do::AtSpeed(speed),
                    format!("Try {speed_said}, for star {}", stars + 1),
                )
            });
        let again = (Do::Again, "Play it all again".to_owned());
        let hard = hard(summary, names);
        let (main, second) = match (&hard, faster) {
            (Some((_, bars)), faster) => {
                let bars = match bars {
                    1 => "this bar",
                    2 => "these two bars",
                    _ => "these three bars",
                };
                (
                    (Do::Practise, format!("Practise {bars}")),
                    Some(faster.unwrap_or(again)),
                )
            }
            (None, Some(faster)) => (faster, Some(again)),
            (None, None) => (again, None),
        };
        Self {
            stars: reward,
            new_best: compared.is_some_and(|compared| compared.new_best),
            title: match score {
                0 => "That was the whole piece".to_owned(),
                score => format!("{} points", grouped(score)),
            },
            line: line(summary, kept),
            tiles,
            today: today.map(|(minutes, reached)| match reached {
                true => format!("Daily goal reached: {minutes}"),
                false => format!("Daily goal: {minutes}"),
            }),
            hard: hard.map(|(hard, _)| hard),
            main,
            second,
        }
    }
}

/// The end of a piece heard without a piano, `heard` the hands it was heard with.
fn hear_next(heard: Playing, both: bool) -> Option<(Do, &'static str)> {
    // A piece written for one hand has no other to hear.
    both.then_some(match heard {
        Playing::Both | Playing::Listen => (Do::Hear(Playing::Right), "Hear the right hand alone"),
        Playing::Right => (Do::Hear(Playing::Left), "Hear the left hand alone"),
        Playing::Left => (Do::Hear(Playing::Both), "Hear both hands"),
    })
}

/// What the page is about.
pub enum End {
    Played(Box<Played>),
    /// Heard, with no piano: the hands it was heard with, and whether the piece is written for both.
    Heard {
        heard: Playing,
        both: bool,
    },
}

impl End {
    /// What the main button asks.
    pub fn main(&self) -> Do {
        match self {
            End::Played(played) => played.main.0,
            End::Heard { heard, both } => {
                hear_next(*heard, *both).map_or(Do::Again, |(what, _)| what)
            }
        }
    }
}

/// The hardest bars, made when they are first shown.
pub type Bars = Rc<dyn Fn(&App) -> Vec<Excerpt>>;

#[derive(IntoElement)]
pub struct EndPage {
    end: End,
    /// Where the way back goes, as the play screen says it.
    back: &'static str,
    bars: Option<Bars>,
    /// What could not be saved.
    unsaved: Option<AnyElement>,
    on: On,
}

/// The music of the hardest bars, kept from one frame to the next.
struct Music {
    bars: Vec<Arc<Excerpt>>,
    views: [Entity<ExcerptView>; MOST_MISSED],
}

const TITLE: [Face; 4] = [
    Face(34., 40.),
    Face(34., 42.),
    Face(44., 52.),
    Face(56., 64.),
];
const LINE: [Face; 4] = [
    Face(16., 24.),
    Face(16., 24.),
    Face(18., 27.),
    Face(20., 30.),
];

/// The room of the page's column, and that of the music in it: its width and its height.
const COLUMN: [f32; 4] = [764., 764., 820., 1_016.];
const MUSIC: [f32; 4] = [104., 104., 130., 168.];
/// The widest the music gets, in the middle of its card: in a low window, less than the card.
const WIDEST: [f32; 4] = [620., 620., f32::INFINITY, f32::INFINITY];
/// The light of each star won, and how far it goes round it.
const STAR_LIGHTS: [&str; stars::MOST as usize] = ["end-star-1", "end-star-2", "end-star-3"];
const STAR_LIGHT: f32 = 26.;
/// What is left at each side of the music in its card.
const INSIDE: f32 = 24.;

impl EndPage {
    pub fn new(
        end: End,
        back: &'static str,
        on: impl Fn(Do, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            end,
            back,
            bars: None,
            unsaved: None,
            on: Rc::new(on),
        }
    }

    /// The music of the hardest bars; none for a piece without a score.
    pub fn bars(mut self, bars: Option<Bars>) -> Self {
        self.bars = bars;
        self
    }

    pub fn unsaved(mut self, unsaved: Option<AnyElement>) -> Self {
        self.unsaved = unsaved;
        self
    }
}

/// The large words of the page and the line under them.
fn words(title: String, line: String, air: Air, cx: &App) -> [impl IntoElement + use<>; 2] {
    let p = palette(cx);
    let (title, line) = (SharedString::from(title), SharedString::from(line));
    [
        div()
            .id("end-title")
            .aria_label(title.clone())
            .face(air.pick(TITLE))
            .semibold()
            .text_color(p.text)
            .child(title)
            .test_support(),
        div()
            .id("end-line")
            .aria_label(line.clone())
            .mt(px(air.pick([2., 4., 6., 8.])))
            .face(air.pick(LINE))
            .text_color(p.mute)
            .child(line)
            .test_support(),
    ]
}

fn tile(tile: Tile, air: Air, cx: &App) -> AnyElement {
    let p = palette(cx);
    let said = SharedString::from(format!("{} {}", tile.figure, tile.words));
    div()
        .id(tile.id)
        .aria_label(said)
        .flex_none()
        .min_w(px(air.pick([190., 190., 190., 240.])))
        .px(px(16.))
        .py(px(air.pick([6., 7., 12., 14.])))
        .rounded(px(16.))
        .bg(surface(&p))
        .border_1()
        .border_color(p.line)
        .flex()
        .flex_col()
        .items_center()
        .child(
            div()
                .face(air.pick([
                    Face(20., 27.),
                    Face(20., 27.),
                    Face(24., 32.),
                    Face(30., 38.),
                ]))
                .semibold()
                .text_color(p.text)
                .child(tile.figure),
        )
        .child(div().face(SMALL).text_color(p.mute).child(tile.words))
        .test_support()
        .into_any_element()
}

impl EndPage {
    fn asks(on: &On, what: Do) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let on = on.clone();
        move |_, window, cx| on(what, window, cx)
    }

    /// The row of what can be done now: the main thing, another, and the way out.
    fn acts(on: &On, main: (Do, String), second: Option<(Do, String)>) -> Div {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .child(MainButton::new("end-main", main.1).on_click(Self::asks(on, main.0)))
            .children(second.map(|(what, words)| {
                MainButton::beside("end-second", words).on_click(Self::asks(on, what))
            }))
            .child(
                MainButton::beside("end-whole", "Back to the whole piece")
                    .on_click(Self::asks(on, Do::Whole)),
            )
    }

    /// The stars won, a lock for each still to win, and what they are beside them.
    fn stars(stars: Stars, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
        let (p, air) = (palette(cx), Air::of(window));
        let count = format!("{} of {} stars", stars.won, stars.most);
        let row = figures::reward(stars.won, stars.most, air.pick([42., 44., 48., 54.]), cx);
        let row: Vec<_> = row
            .into_iter()
            .zip(STAR_LIGHTS)
            .enumerate()
            .map(|(at, (star, id))| {
                let light = (at < usize::from(stars.won)).then(|| {
                    div()
                        .absolute()
                        .inset(px(-STAR_LIGHT))
                        .child(round_glow(id, window, cx))
                });
                div().relative().flex_none().children(light).child(star)
            })
            .collect();
        let row = div()
            .id("end-star-row")
            .aria_label(SharedString::from(count))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(air.pick([10., 10., 12., 14.])))
            .children(row)
            .test_support();
        let words = div()
            .id("end-stars")
            .aria_label(SharedString::from(format!(
                "{}. {}",
                stars.title, stars.line
            )))
            .min_w_0()
            // Two lines of about one length, rather than a word alone on the second.
            .max_w(px(480.))
            .text_left()
            .child(
                div()
                    .face(BODY)
                    .semibold()
                    .text_color(p.text)
                    .child(stars.title),
            )
            .child(div().face(SMALL).text_color(p.mute).child(stars.line))
            .test_support();
        div()
            .max_w_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(20.))
            .mb(px(air.pick([6., 14., 18., 20.])))
            .child(row)
            .child(words)
    }

    /// The card of the hardest bars.
    fn hard(hard: Hard, bars: Option<Bars>, window: &mut Window, cx: &mut App) -> AnyElement {
        let (p, air) = (palette(cx), Air::of(window));
        let music = bars.map(|bars| {
            window.use_keyed_state("end-music", cx, |_, cx| Music {
                bars: bars(cx).into_iter().map(Arc::new).collect(),
                views: std::array::from_fn(|_| cx.new(|_| ExcerptView::default())),
            })
        });
        let music = music.map(|music| {
            let music = music.read(cx);
            let views: Vec<_> = music
                .bars
                .iter()
                .cloned()
                .zip(music.views.iter().cloned())
                .collect();
            let gap = 16.;
            let count = views.len().max(1) as f32;
            let column = air
                .pick(COLUMN)
                .min(f32::from(window.viewport_size().width) - 56.);
            // Between the card's borders.
            let all = (column - 2. * INSIDE - 2.).min(air.pick(WIDEST));
            let wide = (all - gap * (count - 1.)) / count;
            let room = (wide, air.pick(MUSIC));
            div()
                .mt(px(air.pick([4., 8., 14., 18.])))
                .mx_auto()
                .w(px(all))
                .flex()
                .gap(px(gap))
                .children(views.into_iter().map(|(bars, view)| {
                    view.update(cx, |view, cx| view.fill(bars, room, cx));
                    div().flex_1().min_w_0().child(view)
                }))
        });
        let title = SharedString::from(hard.title);
        div()
            .id("end-hard")
            .w_full()
            .px(px(INSIDE))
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
                            .id("end-hard-title")
                            .aria_label(title.clone())
                            .flex_1()
                            .min_w_0()
                            .text_left()
                            .face(Face(17., 24.))
                            .semibold()
                            .text_color(p.text)
                            .child(title)
                            .test_support(),
                    )
                    .child(
                        div()
                            .flex_none()
                            .face(BODY)
                            .text_color(p.mute)
                            .child(hard.share),
                    ),
            )
            .children(music)
            .test_support()
            .into_any_element()
    }

    fn played(
        played: Played,
        bars: Option<Bars>,
        on: &On,
        window: &mut Window,
        cx: &mut App,
    ) -> Div {
        let (p, air) = (palette(cx), Air::of(window));
        let stars = Self::stars(played.stars, window, cx);
        let new_best = played.new_best.then(|| {
            div()
                .id("end-new-best")
                .aria_label("New best score")
                .px(px(12.))
                .py(px(2.))
                .rounded_full()
                .bg(p.ok_bg)
                .face(Face(14., 22.))
                .semibold()
                .text_color(p.ok)
                .child("New best score")
                .test_support()
        });
        let tiles: Vec<AnyElement> = played
            .tiles
            .into_iter()
            .map(|one| tile(one, air, cx))
            .collect();
        // None when no note was struck.
        let tiles = (!tiles.is_empty()).then(|| {
            div()
                .mt(px(air.pick([10., 12., 18., 20.])))
                .flex()
                .flex_wrap()
                .justify_center()
                .gap(px(14.))
                .children(tiles)
        });
        let today = played.today.map(|today| {
            let today = SharedString::from(today);
            div()
                .id("end-today")
                .aria_label(today.clone())
                .mt(px(air.pick([6., 8., 10., 10.])))
                .face(SMALL)
                .text_color(p.mute)
                .child(today)
                .test_support()
        });
        let hard = played.hard.map(|hard| Self::hard(hard, bars, window, cx));
        let gap = px(air.pick([12., 16., 22., 26.]));
        div()
            .flex()
            .flex_col()
            .items_center()
            .child(stars)
            .children(new_best)
            .children(words(played.title, played.line, air, cx))
            .children(tiles)
            .child(div().h(gap))
            .children(hard.map(|hard| div().w_full().mb(gap).child(hard)))
            .child(Self::acts(on, played.main, played.second))
            .children(today)
    }

    fn heard(heard: Playing, both: bool, on: &On, window: &Window, cx: &App) -> Div {
        let (p, air) = (palette(cx), Air::of(window));
        let again = (Do::Again, "Listen again".to_owned());
        let (main, second) = match hear_next(heard, both) {
            Some((what, words)) => ((what, words.to_owned()), Some(again)),
            None => (again, None),
        };
        let connect = on.clone();
        let said = "No piano was connected, so there are no points and no stars.";
        div()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .size(px(54.))
                    .mb(px(10.))
                    .rounded_full()
                    .bg(p.card2)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon(icons::LISTEN).size(px(26.)).text_color(p.text)),
            )
            .children(words(
                "That was the whole piece".to_owned(),
                said.to_owned(),
                air,
                cx,
            ))
            .child(div().h(px(air.pick([20., 26., 30., 34.]))))
            .child(Self::acts(on, main, second))
            .child(
                div()
                    .w_full()
                    .mt(px(air.pick([20., 28., 32., 36.])))
                    .text_left()
                    .child(NoPiano::new(
                        "Ready to try it yourself? Plug your piano in: it is found on its own.",
                        move |window, cx| connect(Do::Connect, window, cx),
                    )),
            )
    }
}

impl RenderOnce for EndPage {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (p, air) = (palette(cx), Air::of(window));
        let Self {
            end,
            back,
            bars,
            unsaved,
            on,
        } = self;
        let chip = on.clone();
        let top = TopBar::default()
            .back(
                Button::quiet("end-back", back)
                    .leading(Icon::Previous)
                    .on_click(Self::asks(&on, Do::Back)),
            )
            .children(piano_here::chip(
                false,
                move |window, cx| chip(Do::Piano, window, cx),
                cx,
            ));
        let content = match end {
            End::Played(played) => Self::played(*played, bars, &on, window, cx),
            End::Heard { heard, both } => Self::heard(heard, both, &on, window, cx),
        };
        div()
            .id("play-end")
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
                    .child(top)
                    .child(
                        div()
                            .flex_1()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .justify_center()
                            .text_center()
                            .px(px(28.))
                            .pb(px(air.pick([14., 24., 40., 64.])))
                            .child(
                                content
                                    .w_full()
                                    .max_w(px(air.pick(COLUMN)))
                                    .children(unsaved),
                            ),
                    ),
            )
            .test_support()
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::RefCell;
    use std::rc::Rc;

    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext,
        VisualTestContext, Window, div, px,
    };

    use super::{Bars, Do, End, EndPage, Hard, Played, at_speed, hear_next};
    use crate::doc_page::testing::{SIZES, click_the_last};
    use crate::excerpt::{Excerpt, SETTLE};
    use crate::judge::{Grade, Judgement};
    use crate::main_button::testing::one_height;
    use crate::practice::Playing;
    use crate::progress::{Compared, Outcome};
    use crate::run_end::Summary;
    use crate::stars;
    use crate::theme;
    use crate::timeline::Hand;

    use Grade::{Late, Missed, Perfect, Wrong};

    fn judged(grade: Grade, note: usize, measure: u32, speed: f64) -> Judgement {
        Judgement {
            grade,
            key: 60,
            note: (grade != Wrong).then_some(note),
            measure,
            pass: 0,
            offset_ms: None,
            timed: true,
            speed,
            at_ms: note as f64 * 500.,
        }
    }

    /// Twenty bars of two notes at `speed`, those of `faults` as they are said there.
    fn run(speed: f64, faults: &[(usize, Grade)]) -> Vec<Judgement> {
        (0..40)
            .map(|note| {
                let fault = faults.iter().find(|(at, _)| *at == note);
                let grade = fault.map_or(Perfect, |(_, grade)| *grade);
                judged(grade, note, (note / 2) as u32, speed)
            })
            .collect()
    }

    fn summary(run: &[Judgement]) -> Summary {
        Summary::of(run, 40, true, true, true, &[25, 50])
    }

    fn names() -> Vec<String> {
        (1..=20).map(|n| n.to_string()).collect()
    }

    /// What the run did to a piece whose best at its speed was `before`, and which had `stars`.
    fn kept(summary: &Summary, before: Option<u64>, stars: u8) -> Outcome {
        Outcome {
            new_stars: summary.stars > stars,
            new_best: before.is_some_and(|best| summary.standing.score > best),
            counted: true,
            before,
            stars: stars.max(summary.stars),
            one_hand: None,
        }
    }

    fn ends(run: &[Judgement], before: Option<u64>, stars: u8) -> Played {
        let summary = summary(run);
        let kept = kept(&summary, before, stars);
        Played::of(&summary, &names(), Some(&kept), 0, None)
    }

    #[test]
    fn a_best_score_beaten_is_said_with_what_it_is_beaten_by() {
        let run = run(0.5, &[(10, Missed), (12, Missed)]);
        let score = summary(&run).standing.score;
        let end = ends(&run, Some(score - 1_200), 0);
        assert!(end.new_best);
        assert_eq!(
            end.line,
            "1\u{202f}200 more than your last best, at half speed."
        );
        // A first one beats nothing.
        let first = ends(&run, None, 0);
        assert!(!first.new_best);
        assert_eq!(first.line, "Your first score at half speed.");
    }

    #[test]
    fn a_best_score_not_beaten_is_said_with_what_is_left_to_it() {
        let run = run(0.5, &[(10, Missed), (12, Missed)]);
        let score = summary(&run).standing.score;
        let end = ends(&run, Some(score + 1_200), 1);
        assert!(!end.new_best);
        assert!(end.line.starts_with("Your best at half speed is still "));
        assert!(end.line.ends_with(": 1\u{202f}200 to go."), "{}", end.line);
        assert_eq!(end.second.unwrap().0, Do::Again, "not faster yet");
        assert_eq!(
            ends(&run, Some(score), 1).line,
            "The same as your best at half speed."
        );
    }

    /// Beside the best of that hand, though both hands have another.
    #[test]
    fn one_hand_alone_is_compared_with_its_own_best() {
        let mut summary = summary(&run(0.5, &[(10, Missed), (12, Missed)]));
        summary.both = false;
        let score = summary.standing.score;
        let end = |hand, before: Option<u64>| {
            let kept = Outcome {
                before: Some(1),
                one_hand: Some(Compared {
                    hand: Some(hand),
                    before,
                    new_best: before.is_some_and(|best| score > best),
                }),
                ..Outcome::default()
            };
            Played::of(&summary, &names(), Some(&kept), 0, None)
        };
        let first = end(Hand::Left, None);
        assert!(!first.new_best);
        assert_eq!(
            first.line,
            "Your first score at half speed with the left hand."
        );
        let beaten = end(Hand::Right, Some(score - 10));
        assert!(beaten.new_best);
        assert_eq!(
            beaten.line,
            "10 more than your last best, at half speed with the right hand."
        );
        let not = end(Hand::Right, Some(score + 10));
        assert!(!not.new_best);
        assert!(
            not.line
                .starts_with("Your best at half speed with the right hand is still ")
        );
    }

    #[test]
    fn a_run_no_best_score_is_kept_of_says_why() {
        let run = run(0.5, &[]);
        let whole = summary(&run);
        let line = |change: &dyn Fn(&mut Summary)| {
            let mut summary = whole.clone();
            change(&mut summary);
            let none = Outcome::default();
            Played::of(&summary, &names(), Some(&none), 0, None).line
        };
        assert!(line(&|it| it.feat.waited = true).contains("does not wait"));
        assert!(line(&|it| it.feat.whole = false).contains("the whole piece"));
        // A file opened from elsewhere: nothing is kept of it.
        let end = Played::of(&whole, &names(), None, 0, None);
        assert_eq!(end.line, "You played it at half speed.");
    }

    #[test]
    fn the_hardest_bars_are_what_to_do_next() {
        let faults = [(10, Missed), (11, Missed), (12, Missed), (13, Missed)];
        let end = ends(&run(0.5, &faults), None, 0);
        let hard = |title: &str, share: &str| {
            Some(Hard {
                title: title.to_owned(),
                share: share.to_owned(),
            })
        };
        assert_eq!(
            end.hard,
            hard("Bars 6 and 7 were the hardest", "all 4 missed notes")
        );
        assert_eq!(
            end.main,
            (Do::Practise, "Practise these two bars".to_owned())
        );
        assert_eq!(
            end.second,
            Some((Do::AtSpeed(75), "Try 75 % speed, for star 2".to_owned()))
        );
        // Among more, of every kind, their share is said.
        let more = [
            (2, Late),
            (10, Missed),
            (11, Missed),
            (20, Late),
            (30, Late),
        ];
        let end = ends(&run(0.5, &more), None, 0);
        assert_eq!(end.hard.unwrap().share, "4 of the 5 mistakes");
        let one = ends(&run(0.5, &[(10, Missed)]), None, 0);
        assert_eq!(
            one.hard,
            hard("Bar 6 was the hardest", "the only missed note")
        );
        assert_eq!(one.main.1, "Practise this bar");
    }

    #[test]
    fn a_bar_a_repeat_plays_again_is_named_once_with_all_its_mistakes() {
        let run = run(0.5, &[(10, Missed), (30, Missed)]);
        // Bars 1 to 10, twice.
        let names: Vec<String> = (0..20).map(|n| (n % 10 + 1).to_string()).collect();
        let end = Played::of(&summary(&run), &names, None, 0, None);
        let hard = end.hard.unwrap();
        assert_eq!(hard.title, "Bar 6 was the hardest");
        assert_eq!(hard.share, "all 2 missed notes");
        assert_eq!(end.main.1, "Practise this bar");
    }

    /// A run with too few notes on time for a star.
    fn poor(speed: f64) -> Vec<Judgement> {
        let faults: Vec<_> = (0..20).map(|note| (note, Missed)).collect();
        run(speed, &faults)
    }

    /// How many stars are won, of how many, and what is said of them.
    #[track_caller]
    fn assert_stars(end: &Played, won: (u8, u8), title: &str, line: &str) {
        let said = &end.stars;
        assert_eq!((said.won, said.most), won);
        assert_eq!((said.title.as_str(), said.line), (title, line));
    }

    const FIRST: &str = "First star: the whole piece at half speed or faster, 9 notes in 10 on \
                         time, and the music does not wait.";
    const SECOND: &str = "Next star: the whole piece at 75 % speed or faster, 9 notes in 10 on \
                          time, and the music does not wait.";
    const THIRD: &str = "Next star: the whole piece at full speed, without the falling notes, 9 \
                         notes in 10 on time, and the music does not wait.";

    #[test]
    fn with_no_star_they_are_said_to_be_a_reward_and_what_wins_the_first() {
        assert_eq!((stars::ACCURACY, stars::SPEEDS), (90, [50, 75, 100]));
        let end = ends(&poor(0.75), None, 0);
        assert_stars(&end, (0, 3), "Stars are your reward for this piece", FIRST);
    }

    #[test]
    fn with_one_star_what_wins_the_second_is_said() {
        let end = ends(&run(0.5, &[]), None, 0);
        assert_stars(&end, (1, 3), "Your reward for this piece: 1 star", SECOND);
    }

    #[test]
    fn with_two_stars_the_third_is_without_the_falling_notes() {
        let end = ends(&run(0.75, &[]), None, 0);
        assert_stars(&end, (2, 3), "Your reward for this piece: 2 stars", THIRD);
        // Nothing to practise: the next star.
        let next = "Try full speed, for star 3".to_owned();
        assert_eq!(end.main, (Do::AtSpeed(100), next));
    }

    #[test]
    fn with_every_star_what_won_them_is_said() {
        let all = Summary::of(&run(1., &[]), 40, true, false, true, &[25, 50]);
        let end = Played::of(&all, &names(), Some(&kept(&all, None, 0)), 0, None);
        let line = "Won at full speed, without the falling notes, 9 notes in 10 on time.";
        assert_stars(
            &end,
            (3, 3),
            "Your reward for this piece: all 3 stars",
            line,
        );
        assert_eq!((end.main.0, end.second), (Do::Again, None));
    }

    #[test]
    fn a_piece_with_no_score_has_two_stars_and_no_third_to_win() {
        let of = |run: &[Judgement]| {
            let all = Summary::of(run, 40, true, true, false, &[25, 50]);
            Played::of(&all, &names(), Some(&kept(&all, None, 0)), 0, None)
        };
        let line = "A piece with no score to read has two stars.";
        let title = "Your reward for this piece: both stars";
        assert_stars(&of(&run(1., &[])), (2, 2), title, line);
        let title = "Your reward for this piece: 1 star";
        assert_stars(&of(&run(0.5, &[])), (1, 2), title, SECOND);
    }

    #[test]
    fn stars_won_before_are_said_to_be_kept() {
        let title = "Your reward for this piece: 2 stars, kept";
        assert_stars(&ends(&poor(0.75), None, 2), (2, 3), title, THIRD);
        // They are said too while the run is not saved, or when it cannot be.
        let unsaved = Played::of(&summary(&poor(0.75)), &names(), None, 2, None);
        assert_stars(&unsaved, (2, 3), title, THIRD);
    }

    #[test]
    fn no_result_is_a_zero() {
        let faults: Vec<_> = (0..40).map(|note| (note, Missed)).collect();
        let end = ends(&run(0.5, &faults), None, 0);
        assert_eq!(end.title, "That was the whole piece");
        for tile in &end.tiles {
            assert!(!tile.figure.starts_with('0'), "{tile:?}");
        }
        let end = ends(&run(0.5, &[(39, Missed)]), None, 0);
        assert_eq!(end.tiles[0].figure, "39 of 40");
        assert_eq!(end.tiles[1].figure, "39");
        assert_eq!(at_speed(75), "at 75 % speed");
    }

    #[test]
    fn the_bonus_has_its_own_tile_and_the_points_are_those_without_it() {
        let run = run(0.5, &[(10, Missed)]);
        let mut summary = summary(&run);
        let kept = kept(&summary, Some(summary.standing.score + 10), 0);
        let of = |summary: &Summary| Played::of(summary, &names(), Some(&kept), 0, None);
        let without = of(&summary);
        assert!(without.tiles.iter().all(|tile| tile.id != "end-held"));
        summary.standing.bonus = 1_340;
        let with = of(&summary);
        let tile = with.tiles.last().unwrap();
        assert_eq!((tile.id, &*tile.figure), ("end-held", "+1\u{202f}340"));
        assert_eq!((with.title, with.line), (without.title, without.line));
    }

    #[test]
    fn without_a_piano_there_is_another_way_to_hear_it() {
        let next = |heard| hear_next(heard, true).unwrap().0;
        assert_eq!(next(Playing::Both), Do::Hear(Playing::Right));
        assert_eq!(next(Playing::Right), Do::Hear(Playing::Left));
        assert_eq!(next(Playing::Left), Do::Hear(Playing::Both));
        assert_eq!(hear_next(Playing::Right, false), None);
    }

    /// The page alone in a window, and what it asked.
    struct Shown {
        end: Box<dyn Fn() -> End>,
        bars: Option<Bars>,
        asked: Rc<RefCell<Vec<Do>>>,
    }

    impl Render for Shown {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let asked = self.asked.clone();
            let on = move |what, _: &mut Window, _: &mut gpui_kit::App| {
                asked.borrow_mut().push(what);
            };
            div()
                .size_full()
                .child(EndPage::new((self.end)(), "Home", on).bars(self.bars.clone()))
        }
    }

    fn shown(
        end: impl Fn() -> End + 'static,
        cx: &mut TestAppContext,
    ) -> (Rc<RefCell<Vec<Do>>>, &mut VisualTestContext) {
        shown_with(None, end, cx)
    }

    fn shown_with(
        bars: Option<Bars>,
        end: impl Fn() -> End + 'static,
        cx: &mut TestAppContext,
    ) -> (Rc<RefCell<Vec<Do>>>, &mut VisualTestContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let asked = Rc::new(RefCell::new(Vec::new()));
        let heard = asked.clone();
        let (_, cx) = cx.add_window_view(move |_, _| Shown {
            end: Box::new(end),
            bars,
            asked: heard,
        });
        cx.run_until_parked();
        (asked, cx)
    }

    /// Those every page is tried at, where this one is whole, and one it has to scroll in.
    fn sizes() -> impl Iterator<Item = (f32, f32)> {
        SIZES.into_iter().chain([(900., 320.)])
    }

    fn there(cx: &mut VisualTestContext, id: &'static str) -> bool {
        cx.update(|window, _| window.try_find(id).is_some())
    }

    #[gpui_kit::test]
    fn the_end_of_a_run_is_in_reach_to_its_last_control(cx: &mut TestAppContext) {
        let faults = [(10, Missed), (12, Missed)];
        let score = summary(&run(0.5, &faults)).standing.score;
        let end = move || End::Played(Box::new(ends(&run(0.5, &faults), Some(score - 100), 0)));
        let (asked, cx) = shown(end, cx);
        for size in sizes() {
            click_the_last(cx, size, "end-whole");
            for (id, what) in [("end-main", Do::Practise), ("end-second", Do::AtSpeed(75))] {
                cx.update(|window, cx| window.click(id, cx));
                assert_eq!(asked.borrow().last(), Some(&what), "{size:?}");
            }
            assert!(there(cx, "end-new-best") && there(cx, "end-hard"));
        }
        assert_eq!(asked.borrow()[0], Do::Whole);
        one_height(cx, &["end-main", "end-second", "end-whole"]);
    }

    #[gpui_kit::test]
    fn the_longest_bonus_has_a_tile_of_the_size_of_the_others_on_their_row(
        cx: &mut TestAppContext,
    ) {
        let end = || {
            let run = run(0.75, &[]);
            let mut summary = summary(&run);
            let kept = kept(&summary, None, 0);
            summary.standing.bonus = 1_234_567;
            End::Played(Box::new(Played::of(
                &summary,
                &names(),
                Some(&kept),
                0,
                None,
            )))
        };
        let (_, cx) = shown(end, cx);
        for (width, height) in SIZES {
            cx.simulate_resize(gpui_kit::size(px(width), px(height)));
            cx.run_until_parked();
            let tiles = ["end-notes", "end-row", "end-held"]
                .map(|id| cx.update(|window, _| window.find(id).bounds()));
            for tile in tiles {
                assert_eq!(tile.size, tiles[0].size, "{width} by {height}");
                assert_eq!(tile.top(), tiles[0].top(), "{width} by {height}");
            }
        }
    }

    #[gpui_kit::test]
    fn the_stars_are_shown_with_their_words_beside_them(cx: &mut TestAppContext) {
        let end = || End::Played(Box::new(ends(&run(0.75, &[]), None, 0)));
        let (_, cx) = shown(end, cx);
        for (width, height) in SIZES {
            cx.simulate_resize(gpui_kit::size(px(width), px(height)));
            cx.run_until_parked();
            let [row, words, title] = ["end-star-row", "end-stars", "end-title"]
                .map(|id| cx.update(|window, _| window.find(id).bounds()));
            assert!(words.left() > row.right(), "{width} by {height}");
            assert!(words.right() <= px(width), "{width} by {height}");
            assert!(words.bottom() <= title.top(), "{width} by {height}");
            // One star after the other, none taller than the next: a lock is as large as a star.
            assert!(row.size.width > row.size.height * 3., "{width} by {height}");
        }
        let said = format!("Your reward for this piece: 2 stars. {THIRD}");
        let found = cx.update(|window, _| window.find_all_by_label(&said).len());
        assert_eq!(found, 1);
    }

    /// At the widths of the approved mockup: 620 px in a low window, the whole card in a large one.
    #[gpui_kit::test]
    fn the_hardest_bars_come_as_wide_as_their_card_and_move_nothing(cx: &mut TestAppContext) {
        let hard = [5, 6];
        let score = Rc::new(crate::excerpt::testing::score(&hard));
        let bars: Bars = Rc::new(move |_| Excerpt::around("end", &score, &hard));
        let faults = [(10, Missed), (12, Missed)];
        let end = move || End::Played(Box::new(ends(&run(0.5, &faults), None, 0)));
        let (_, cx) = shown_with(Some(bars), end, cx);
        for (size, wanted) in [
            ((1_100., 700.), 620.),
            ((1_100., 560.), 620.),
            ((900., 560.), 620.),
            ((1_900., 1_020.), 966.),
        ] {
            cx.simulate_resize(gpui_kit::size(px(size.0), px(size.1)));
            cx.run_until_parked();
            let places = |cx: &mut VisualTestContext| {
                ["end-title", "end-hard", "end-main", "end-whole"]
                    .map(|id| cx.update(|window, _| window.find(id).bounds()))
            };
            let before = places(cx);
            assert!(there(cx, "excerpt-bars"), "{size:?}: bars at once");
            cx.executor().advance_clock(SETTLE);
            cx.run_until_parked();
            assert_eq!(places(cx), before, "{size:?}");
            let music = cx.update(|window, _| window.find("excerpt-bars").bounds());
            let wide = f32::from(music.size.width);
            assert!(
                (wide - wanted).abs() <= 0.02 * wanted,
                "{size:?}: {wide} px"
            );
            let aside = music.center().x - before[1].center().x;
            assert!(aside.abs() <= px(1.), "{size:?}: not in the middle");
            assert!(music.size.height <= before[1].size.height, "{size:?}");
        }
    }

    #[gpui_kit::test]
    fn the_end_without_a_piano_counts_nothing_and_leads_to_one(cx: &mut TestAppContext) {
        let end = || End::Heard {
            heard: Playing::Both,
            both: true,
        };
        let (asked, cx) = shown(end, cx);
        cx.update(|window, cx| window.click("end-back", cx));
        assert_eq!(asked.borrow().last(), Some(&Do::Back));
        for size in sizes() {
            click_the_last(cx, size, "no-piano-connect");
            assert_eq!(asked.borrow().last(), Some(&Do::Connect));
            for (id, what) in [
                ("end-main", Do::Hear(Playing::Right)),
                ("end-second", Do::Again),
                ("end-whole", Do::Whole),
            ] {
                cx.update(|window, cx| window.click(id, cx));
                assert_eq!(asked.borrow().last(), Some(&what), "{size:?}");
            }
            for id in ["end-star-row", "end-notes", "end-row", "end-stars"] {
                assert!(!there(cx, id), "{id}");
            }
        }
    }
}
