//! The help page (design §4.4): the words of the play screen, each beside its picture, then what a
//! teacher adds. It is read in about two minutes, so it says what the player meets and no more.
//!
//! Its pictures are what the screens show, still: the steps and those passed, the times without a
//! mistake, the points, the falling notes, the fingers and the stars. They must change with them.

use gpui_design_system::color::mix;
use gpui_design_system::{Type as _, palette};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::{self, Display as _, Face, surface};
use crate::doc_page::{Doc, OpenPiano, card};
use crate::figures;
use crate::ladder::{CLEAN_RUNS, STEPS};
use crate::stars;
use crate::tally::grouped;

/// The hand of the picture, palm away, drawn 132 by 118 with a margin on each side: the thumb leans
/// out of the 132.
const HAND: &[u8] = include_bytes!("../assets/help/hand.svg");
const HAND_MARGIN: f32 = 6.;
const HAND_SCALE: f32 = 96. / 132.;
const HAND_WIDE: f32 = (132. + 2. * HAND_MARGIN) * HAND_SCALE;
const HAND_HIGH: f32 = 118. * HAND_SCALE;

/// Where the number of each finger is on it, the thumb's first: the middle of its foot.
const FINGERS: [(f32, f32); 5] = [(8., 76.), (43., 38.), (66., 24.), (89., 34.), (111.5, 56.)];

/// The way back is asked.
pub struct Back;

pub struct HelpPage {
    focus: FocusHandle,
    /// Where the way back leads.
    from: &'static str,
}

impl EventEmitter<Back> for HelpPage {}
impl EventEmitter<OpenPiano> for HelpPage {}

/// The six things explained: a title, and what it means.
const EXPLAINED: [(&str, &str); 6] = [
    (
        "Eight small steps",
        "Right hand, left hand, both: slowly, and the music waits for each note. Then it stops \
         waiting, and speeds up. When four bars are learned, you go on to the next four.",
    ),
    (
        "Three times without a mistake",
        "That finishes a step: three times in a row, with no missed note and no wrong key. After a \
         mistake, count again from one.",
    ),
    (
        "Points, and keys in a row",
        "A right key earns points. Several in a row earn more, up to ten times as much. A wrong key \
         only starts a new row: the points you have never go down. The whole piece, played with both \
         hands and without waiting, keeps your best score at each speed.",
    ),
    (
        "The falling notes fade",
        "They show which key comes next, in violet for the right hand and turquoise for the left. As \
         you learn, they grow fainter, so that you read the notes above them. “More”, at the top, \
         brings them back at any time.",
    ),
    (
        "Numbers are fingers",
        "On both hands, 1 is the thumb and 5 the little finger. They stand above or below the notes, \
         and on the falling notes.",
    ),
    (
        "Three stars for a piece",
        "One for the whole piece at half speed, two at 75 % speed, three at full speed without the \
         falling notes. Nine notes out of ten must be right, and the music does not wait.",
    ),
];

const TEACHER: &str = "Gamme hears which keys you press, and when. It cannot see how you sit, how \
                       your hands move, or tell you how to play with feeling. For that, see a \
                       teacher, even once in a while. If playing hurts, stop and ask one.";

/// The steps, the first two passed.
fn steps(cx: &App) -> Div {
    let p = palette(cx);
    let step = |at: usize| {
        let passed = at < 2;
        div()
            .flex_none()
            .size(px(25.))
            .rounded_full()
            .border_2()
            .border_color(if passed { p.acc } else { p.line2 })
            .when(passed, |step| step.bg(p.acc))
            .flex()
            .items_center()
            .justify_center()
            .face(Face(12.5, 16.))
            .semibold()
            .text_color(if passed { p.on_acc } else { p.mute })
            .child((at + 1).to_string())
    };
    // Four a row.
    div()
        .w(px(4. * 25. + 3. * 7.))
        .flex()
        .flex_wrap()
        .gap(px(7.))
        .children((0..STEPS.len()).map(step))
}

/// The times without a mistake, one to go.
fn times(cx: &App) -> Div {
    let p = palette(cx);
    let runs = CLEAN_RUNS as usize;
    div().flex().gap(px(9.)).children((0..runs).map(|at| {
        let time = div().flex_none().size(px(21.)).rounded_full();
        match at + 1 < runs {
            true => time.bg(p.ok),
            false => time.border_3().border_color(p.line2),
        }
    }))
}

fn points(cx: &App) -> Div {
    let p = palette(cx);
    let figure = |figure: String, what: &'static str| {
        div()
            .flex()
            .flex_col()
            .items_center()
            .whitespace_nowrap()
            .child(
                div()
                    .face(Face(22., 26.))
                    .semibold()
                    .text_color(p.text)
                    .child(figure),
            )
            .child(div().face(Face(13., 22.)).text_color(p.mute).child(what))
    };
    div()
        .flex()
        .gap(px(26.))
        .child(figure(grouped(3_250), "points"))
        .child(figure("11".to_owned(), "in a row"))
}

/// A falling note of the right hand, fainter and fainter.
fn fading(cx: &App) -> Div {
    let p = palette(cx);
    div()
        .flex()
        .gap(px(8.))
        .children([1., 0.6, 0.25].map(|left| {
            div()
                .flex_none()
                .w(px(26.))
                .h(px(52.))
                .rounded(px(8.))
                .bg(p.acc.opacity(left))
        }))
}

fn hand(cx: &App) -> Div {
    let p = palette(cx);
    div()
        .relative()
        .w(px(HAND_WIDE))
        .h(px(HAND_HIGH))
        .child(
            svg()
                .data(HAND)
                .size_full()
                .text_color(mix(surface(&p), p.acc, 0.3)),
        )
        .children(FINGERS.iter().enumerate().map(|(at, (x, y))| {
            div()
                .absolute()
                .left(px((x + HAND_MARGIN) * HAND_SCALE - 8.))
                .top(px(y * HAND_SCALE - 11.))
                .w(px(16.))
                .text_center()
                .face(Face(11., 14.))
                .semibold()
                .text_color(p.text)
                .child((at + 1).to_string())
        }))
}

fn stars(cx: &App) -> Div {
    div()
        .flex()
        .gap(px(5.))
        .children(figures::reward(2, stars::MOST, 26., cx))
}

impl HelpPage {
    /// `from` is the page it goes back to.
    pub fn new(from: &'static str, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // For Escape.
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { focus, from }
    }

    /// It is shown again, with the keyboard.
    pub fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// What is explained, each beside its picture, or under it where there is no room.
    fn explained(cx: &App) -> Div {
        let p = palette(cx);
        let pictures = [
            steps(cx),
            times(cx),
            points(cx),
            fading(cx),
            hand(cx),
            stars(cx),
        ];
        let rows = EXPLAINED.into_iter().zip(pictures).enumerate();
        card(cx)
            .mt(px(28.))
            .children(rows.map(|(at, ((title, words), picture))| {
                let picture = div()
                    .id(SharedString::from(format!("help-picture-{}", at + 1)))
                    .flex_none()
                    .w(px(150.))
                    .h(px(104.))
                    .rounded(px(14.))
                    .overflow_hidden()
                    .bg(p.rail)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(picture)
                    .test_support();
                let text = div()
                    .id(SharedString::from(format!("help-words-{}", at + 1)))
                    .aria_label(format!("{title}. {words}"))
                    .flex_1()
                    .min_w(px(240.))
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .child(
                        div()
                            .face(Face(17., 24.))
                            .semibold()
                            .text_color(p.text)
                            .child(title),
                    )
                    .child(div().face(display::BODY).text_color(p.mute).child(words))
                    .test_support();
                div()
                    .when(at > 0, |row| row.border_t_1().border_color(p.line))
                    .px(px(26.))
                    .py(px(22.))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(26.))
                    .gap_y(px(14.))
                    .child(picture)
                    .child(text)
            }))
    }

    fn teacher(cx: &App) -> impl IntoElement {
        let p = palette(cx);
        div()
            .id("help-teacher")
            .aria_label(TEACHER)
            .mt(px(34.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .face(display::SECTION)
                    .semibold()
                    .text_color(p.text)
                    .child("What a teacher adds"),
            )
            .child(div().face(Face(16., 25.)).text_color(p.mute).child(TEACHER))
            .test_support()
    }
}

impl Render for HelpPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, that) = (cx.entity().downgrade(), cx.entity().downgrade());
        Doc::new(
            "help",
            &self.focus,
            self.from,
            "How Gamme works",
            "You learn a piece four bars at a time. Two minutes to read, or just start playing.",
        )
        .on_back(move |_, cx| {
            this.update(cx, |_, cx| cx.emit(Back)).ok();
        })
        .on_piano(move |_, cx| {
            that.update(cx, |_, cx| cx.emit(OpenPiano)).ok();
        })
        .child(Self::explained(cx))
        .child(Self::teacher(cx))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{SharedString, TestAppContext, VisualTestContext, px, size};

    use super::{Back, EXPLAINED, HelpPage};
    use crate::doc_page::testing::{SIZES, click_the_last};
    use crate::{ladder, stars, tally, theme};

    /// The page, and how many times it asked to go back.
    fn page(cx: &mut TestAppContext) -> (Rc<Cell<usize>>, &mut VisualTestContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let (page, cx) = cx.add_window_view(|window, cx| HelpPage::new("Home", window, cx));
        cx.simulate_resize(size(px(1_100.), px(700.)));
        let backs = Rc::new(Cell::new(0));
        let heard = backs.clone();
        cx.update(|_, cx| {
            cx.subscribe(&page, move |_, _: &Back, _| heard.set(heard.get() + 1))
                .detach();
        });
        cx.run_until_parked();
        (backs, cx)
    }

    #[gpui_kit::test]
    fn the_way_back_says_where_it_leads_and_escape_goes_there_too(cx: &mut TestAppContext) {
        let (backs, cx) = page(cx);
        assert!(cx.update(|window, _| window.try_find_by_label("Home").is_some()));
        cx.update(|window, cx| window.click("help-back", cx));
        assert_eq!(backs.get(), 1);
        cx.simulate_keystrokes("space escape");
        assert_eq!(backs.get(), 2);
    }

    #[gpui_kit::test]
    fn the_last_words_are_scrolled_to(cx: &mut TestAppContext) {
        let (_, cx) = page(cx);
        for size in SIZES {
            click_the_last(cx, size, "help-teacher");
        }
    }

    #[gpui_kit::test]
    fn each_picture_is_beside_its_words_or_over_them_within_the_window(cx: &mut TestAppContext) {
        let (_, cx) = page(cx);
        for width in [1_900., 1_100., 900., 480.] {
            cx.simulate_resize(size(px(width), px(4_000.)));
            cx.run_until_parked();
            for at in 1..=EXPLAINED.len() {
                let [picture, words] = ["picture", "words"].map(|part| {
                    let id = SharedString::from(format!("help-{part}-{at}"));
                    cx.update(|window, _| window.find(id).bounds())
                });
                assert!(picture.left() >= px(24.), "{at} at {width}");
                assert!(words.right() <= px(width - 24.), "{at} at {width}");
                match width > 600. {
                    true => assert!(picture.right() < words.left(), "{at} at {width}"),
                    false => assert!(picture.bottom() < words.top(), "{at} at {width}"),
                }
            }
        }
    }

    /// The figures of the words are the game's.
    #[test]
    fn the_words_say_what_the_game_does() {
        assert_eq!(ladder::STEPS.len(), 8);
        assert_eq!(ladder::CLEAN_RUNS, 3);
        assert_eq!(tally::COMBO_CAP, 10);
        assert_eq!(stars::SPEEDS, [50, 75, 100]);
        assert_eq!(stars::ACCURACY, 90);
    }
}
