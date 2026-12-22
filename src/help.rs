//! The help page (design §4.4): how the ladder works, why the falling notes fade, and what needs a
//! teacher. Opened from the home screen, which it replaces until one of its three ways back: the
//! button above its title, the one at its end, or Escape.
//!
//! It is read in about two minutes, so it says what the player meets and no more. Its pictures are
//! the app's own parts, still: the rail's steps and cells (`rail.rs`), the boxes and the stars
//! (`pixel.rs`), and the falling notes (`falling.rs`) at three steps' strengths (`aid.rs`). The four
//! notes engraved over them are two SVGs, one per width, their glyphs taken from Bravura.

use std::sync::Arc;
use std::time::Instant;

use gpui_design_system::{Button, Icon, PageHeader, Palette, Section, Type as _, palette, space};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::aid;
use crate::falling::{LOOKAHEAD_MS, faded};
use crate::flash::Flashes;
use crate::keyboard::{Keyboard, Lights};
use crate::pixel::{self, CELL, RunBox};
use crate::rail;
use crate::timeline::{Hand, Note, Timeline};

/// Under this window's width, what stands side by side goes one above the other.
const NARROW: f32 = 720.;

/// The width of the pictures beside a text.
const PICTURE: f32 = 300.;

/// The tune's keys, a quarter note each: E, G, F, D.
const TUNE: [u8; 4] = [64, 67, 65, 62];
const QUARTER_MS: f64 = 700.;
/// When its first note is due: not yet, or its key would be down.
const FIRST_MS: f64 = 50.;

/// The steps whose falling notes are shown, by their place in the ladder, and what they are called.
const SHOWN: [(usize, &str); 3] = [(0, "First steps"), (5, "Later"), (7, "Last step")];

/// The tune engraved, at the width of each keyboard.
const ENGRAVED: Engraved = Engraved {
    file: include_bytes!("../assets/help/tune.svg"),
    wide: 252.,
    high: 56.,
};
const ENGRAVED_SMALL: Engraved = Engraved {
    file: include_bytes!("../assets/help/tune-small.svg"),
    wide: 120.,
    high: 40.,
};

struct Engraved {
    file: &'static [u8],
    wide: f32,
    high: f32,
}

/// The falling notes' height, their keys included.
const FALL: f32 = 172.;

/// The way back is asked: the window shows the home screen again.
pub struct Back;

pub struct HelpPage {
    focus: FocusHandle,
    tune: Arc<Timeline>,
    /// No key is struck in a picture.
    lights: Lights,
}

impl EventEmitter<Back> for HelpPage {}

/// The four notes of the picture.
fn tune() -> Timeline {
    let notes = TUNE.iter().enumerate().map(|(n, &key)| {
        let on_ms = FIRST_MS + n as f64 * QUARTER_MS;
        Note {
            key,
            velocity: 80,
            on_ms,
            off_ms: on_ms + QUARTER_MS,
            hand: Hand::Right,
            part: 0,
            measure: 0,
            element: None,
        }
    });
    Timeline::new(notes.collect(), vec![0.], LOOKAHEAD_MS)
}

/// How wide the page's column is inside a card, in a window `width` wide.
fn inside(width: f32) -> f32 {
    let page = width.min(f32::from(space::COLUMN)) - 2. * f32::from(space::XL);
    // The card's padding and its edges.
    page - 2. * f32::from(space::LG) - 2.
}

/// The width of each of the three pictures of the falling notes, and the keys they show, so that
/// they stand side by side in `inside`: an octave, or its first five keys when there is less room.
fn stage(inside: f32) -> (f32, Keyboard) {
    // The two gaps, and the two edges of each.
    let most = (inside - 2. * f32::from(space::MD)) / 3. - 2.;
    if most >= ENGRAVED.wide {
        return (ENGRAVED.wide, Keyboard::part(60, 71));
    }
    let keyboard = Keyboard::part(60, 67);
    let across = keyboard.whites() as f32 * CELL;
    let cells = (most / across).floor().clamp(4., 9.);
    (cells * across, keyboard)
}

/// A text, found by its words.
fn said(text: impl Into<SharedString>, ink: Hsla) -> Stateful<Div> {
    let text = text.into();
    div()
        .id(ElementId::Name(text.clone()))
        .aria_label(text.clone())
        .min_w_0()
        .ui_text()
        .text_color(ink)
        .child(text)
}

/// The words under or beside a picture.
fn caption(text: &'static str, p: &Palette) -> impl IntoElement {
    said(text, p.mute)
        .text_size(px(12.5))
        .line_height(px(19.))
        .test_support()
}

/// A few words in bold, and what they mean.
fn point(title: &'static str, text: impl Into<SharedString>, p: &Palette) -> Div {
    div()
        .min_w_0()
        .flex()
        .flex_col()
        .child(said(title, p.text).semibold().test_support())
        .child(said(text, p.mute).test_support())
}

fn card(p: &Palette) -> Div {
    div()
        .p(space::LG)
        .rounded(px(12.))
        .border_1()
        .border_color(p.line)
        .bg(p.card)
}

/// Two texts and the picture that goes with them.
fn pictured(texts: [Div; 2], picture: impl IntoElement, narrow: bool, p: &Palette) -> Div {
    let texts = div()
        .min_w_0()
        .flex()
        .flex_col()
        .gap(space::MD)
        .children(texts);
    let picture = div()
        .flex_none()
        .flex()
        .flex_col()
        .items_center()
        .child(picture);
    let card = card(p).flex();
    match narrow {
        true => card.flex_col().gap(space::LG).child(texts).child(picture),
        false => card
            .items_center()
            .gap(space::XXL)
            .child(texts.flex_1())
            .child(picture.w(px(PICTURE))),
    }
}

/// Two texts side by side, or one above the other.
fn pair(texts: [Div; 2], narrow: bool) -> Div {
    let pair = div().flex();
    match narrow {
        true => pair.flex_col().gap(space::LG).children(texts),
        false => pair
            .gap(space::XXL)
            .children(texts.map(|text| text.flex_1())),
    }
}

/// The boxes of a step's three runs, under what they mean.
fn runs(what: &'static str, boxes: [RunBox; 3], p: &Palette, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(caption(what, p))
        .child(
            div()
                .flex()
                .gap(space::SM)
                .children(boxes.map(|state| pixel::run_box(state, cx))),
        )
}

/// A row of the map of the passages, under what it is.
fn level(what: &'static str, cells: &[(f32, Hsla)], p: &Palette) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(space::XS)
        .child(caption(what, p))
        .child(
            div().flex().w_full().gap(space::XS).children(
                cells
                    .iter()
                    .map(|&(share, ink)| rail::cell(share, ink, p).flex_1()),
            ),
        )
}

impl HelpPage {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // For Escape.
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            focus,
            tune: Arc::new(tune()),
            lights: Lights::default(),
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key == "escape" {
            cx.emit(Back);
        }
    }

    fn ladder(&self, narrow: bool, p: &Palette, cx: &App) -> Section {
        let steps = pictured(
            [
                point(
                    "Short passages",
                    "Gamme cuts the piece into passages of about four measures. You learn them in \
                     order: the next one opens when this one is learnt.",
                    p,
                ),
                point(
                    "Eight steps",
                    "First at half speed, and the piece waits for you at each note: right hand, \
                     left hand, both. Then it no longer waits. Then it speeds up, to 100 %.",
                    p,
                ),
            ],
            rail::picture(2, p),
            narrow,
            p,
        );
        let clean = pictured(
            [
                point(
                    "Three clean runs in a row",
                    "They pass the step. Clean means no missed note and no wrong key and, once the \
                     piece no longer waits, no late note. After a mistake, you count from zero \
                     again.",
                    p,
                ),
                point(
                    "Then a pause",
                    "When a step is passed, the piece stops until you press Go on. Your steps are \
                     kept, and you can play any of them again.",
                    p,
                ),
            ],
            div()
                .flex()
                .flex_col()
                .gap(space::MD)
                .child(runs(
                    "Two clean runs, one to go",
                    [RunBox::Clean, RunBox::Clean, RunBox::Empty],
                    p,
                    cx,
                ))
                .child(runs(
                    "A mistake: start the three again",
                    [RunBox::Lost, RunBox::Lost, RunBox::Empty],
                    p,
                    cx,
                )),
            narrow,
            p,
        );
        let joined = pictured(
            [
                point(
                    "Passages join up",
                    "When every short passage is learnt, they are joined two by two, up to the \
                     whole piece. A joined passage starts with both hands, at half speed, without \
                     waiting: you know its notes already.",
                    p,
                ),
                point(
                    "Your way out",
                    "You can leave the ladder at any time and play the piece freely. The ladder \
                     needs a MIDI keyboard, to hear what you play.",
                    p,
                ),
            ],
            div()
                .w(px(236.))
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(level("The whole piece", &[(0., p.acc)], p))
                // Three of the five steps of a joined passage.
                .child(level("Joined two by two", &[(0.6, p.acc), (0., p.acc)], p))
                .child(level("Short passages, all learnt", &[(1., p.ok); 4], p)),
            narrow,
            p,
        );
        Section::new("help-ladder", "The ladder")
            .sentence("You learn a piece a few measures at a time, one step after the other.")
            .child(steps)
            .child(clean)
            .child(joined)
    }

    /// The tune engraved, over its falling notes as `step` has them.
    fn fading(
        &self,
        (step, name): (usize, &'static str),
        (wide, keyboard): (f32, Keyboard),
        p: &Palette,
    ) -> Div {
        let engraved = match wide >= ENGRAVED.wide {
            true => ENGRAVED,
            false => ENGRAVED_SMALL,
        };
        let high = engraved.high * wide / engraved.wide;
        let notes = faded(
            self.tune.clone(),
            keyboard,
            0.,
            aid::of_step(step),
            self.lights.clone(),
            Flashes::default(),
            Instant::now(),
            p,
        );
        div()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .gap(space::SM)
            .child(
                svg()
                    .data(engraved.file)
                    .flex_none()
                    .w(px(wide))
                    .h(px(high))
                    .text_color(p.text),
            )
            .child(
                div()
                    .id(ElementId::Name(format!("help-notes-{}", step + 1).into()))
                    .aria_label(name)
                    .flex_none()
                    .border_1()
                    .border_color(p.line2)
                    .child(div().w(px(wide)).h(px(FALL)).child(notes))
                    .test_support(),
            )
            .child(caption(name, p))
    }

    fn notes(&self, width: f32, narrow: bool, p: &Palette, cx: &App) -> Section {
        let stage = stage(inside(width));
        let pictures = div()
            .flex()
            .justify_between()
            .gap(space::MD)
            .children(SHOWN.map(|shown| self.fading(shown, stage, p)));
        let why = pair(
            [
                point(
                    "Why they fade",
                    "If you only follow falling notes, you learn to follow, not to read. So once \
                     the piece no longer waits, they get fainter and come later at each step, and \
                     at the last step they are gone. The score stays.",
                    p,
                ),
                point(
                    "Bring them back",
                    format!(
                        "If you are lost without them, turn on \u{201c}{}\u{201d}, beside the \
                         views: the step still counts. Only the third star has to be played \
                         without them. The notes of a MIDI piece never fade: it has no score to \
                         read.",
                        aid::BRING_BACK
                    ),
                    p,
                ),
            ],
            narrow,
        );
        let star = |earned: u8, what: &'static str| {
            let star = div()
                .min_w_0()
                .flex()
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .gap(space::XS)
                        .children(pixel::stars(earned, cx)),
                )
                .child(caption(what, p));
            match narrow {
                true => star.items_center().gap(space::MD),
                false => star.flex_1().flex_col().gap(px(6.)),
            }
        };
        let stars = div()
            .flex()
            .gap(space::MD)
            .when(narrow, |stars| stars.flex_col())
            .pt(space::LG)
            .border_t_1()
            .border_color(p.line)
            .child(star(1, "The whole piece at 50 %"))
            .child(star(2, "At 75 %"))
            .child(star(3, "At 100 %, without the falling notes"));
        Section::new("help-notes", "The falling notes")
            .sentence("A help to start with. The score is what you learn to read.")
            .child(
                card(p)
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .child(pictures)
                    .child(why)
                    .child(stars)
                    .child(caption(
                        "Each star needs 90 % of the notes on time, with the wait off. A MIDI file \
                         has no score, so it stops at two.",
                        p,
                    )),
            )
    }

    fn teacher(narrow: bool, p: &Palette) -> Section {
        Section::new("help-teacher", "What needs a teacher")
            .sentence(
                "Gamme checks which keys you play, and when. It does not see your hands, and does \
                 not judge how the music sounds.",
            )
            .child(
                card(p)
                    .flex()
                    .flex_col()
                    .gap(space::LG)
                    .child(pair(
                        [
                            point(
                                "Posture",
                                "How you sit, and how you hold your back, arms and wrists.",
                                p,
                            ),
                            point(
                                "Technique",
                                "How your fingers move, and how the weight of your hand goes into \
                                 the keys.",
                                p,
                            ),
                        ],
                        narrow,
                    ))
                    .child(pair(
                        [
                            point(
                                "Pedalling",
                                "When to press the pedal, and when to let it go.",
                                p,
                            ),
                            point(
                                "Expression",
                                "Loud and soft, and the shape of a phrase: what turns notes into \
                                 music.",
                                p,
                            ),
                        ],
                        narrow,
                    )),
            )
            .child(
                said(
                    "You do not have to wait for a teacher to start. Learn your notes here, and \
                     take the rest from a teacher, even now and then, or from a good video course. \
                     If playing hurts, stop and ask one.",
                    p.text,
                )
                .max_w(px(640.))
                .test_support(),
            )
    }
}

impl Render for HelpPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let width = f32::from(window.viewport_size().width);
        let narrow = width < NARROW;
        let back = |button: Button| {
            button
                .leading(Icon::Previous)
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Back)))
        };
        let above =
            back(Button::quiet("help-back", "Pieces")).tooltip("Back to the pieces (Escape)");
        let end = back(Button::secondary("help-end", "Back to the pieces"));
        div()
            .id("help")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .bg(p.bg)
            .overflow_y_scroll()
            .flex()
            .justify_center()
            // As high as what it holds: stretched to the window, it would leave nothing to scroll.
            .items_start()
            .child(
                div()
                    .w(space::COLUMN)
                    .max_w_full()
                    .min_h_full()
                    .px(space::XL)
                    .py(space::XXXL)
                    .flex()
                    .flex_col()
                    .gap(space::XXL)
                    .child(
                        PageHeader::new("help-header", "Help")
                            .crumb(div().flex().child(above))
                            .below(
                                said("What Gamme teaches, and what it does not.", p.mute)
                                    .test_support(),
                            ),
                    )
                    .child(self.ladder(narrow, &p, cx))
                    .child(self.notes(width, narrow, &p, cx))
                    .child(Self::teacher(narrow, &p))
                    .child(div().flex().child(end)),
            )
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        ScrollDelta, ScrollWheelEvent, TestAppContext, VisualTestContext, point, px, size,
    };

    use super::{Back, HelpPage, SHOWN, inside, stage, tune};
    use crate::falling::LOOKAHEAD_MS;
    use crate::{aid, pixel, theme};

    /// The page in a window `width` by `height`, and how many times it asked to go back.
    fn page(
        cx: &mut TestAppContext,
        width: f32,
        height: f32,
    ) -> (Rc<Cell<usize>>, &mut VisualTestContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
            pixel::register(cx);
        });
        let (page, cx) = cx.add_window_view(HelpPage::new);
        cx.simulate_resize(size(px(width), px(height)));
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
    fn the_button_above_the_title_goes_back(cx: &mut TestAppContext) {
        let (backs, cx) = page(cx, 1_100., 760.);
        cx.update(|window, cx| window.click("help-back", cx));
        cx.run_until_parked();
        assert_eq!(backs.get(), 1);
    }

    #[gpui_kit::test]
    fn the_button_at_the_end_is_scrolled_to_and_goes_back(cx: &mut TestAppContext) {
        for (width, height) in [(1_100., 760.), (1_100., 560.), (480., 760.)] {
            let (backs, cx) = page(cx, width, height);
            let bottom = |cx: &mut VisualTestContext| {
                cx.update(|window, _| window.find("help-end").bounds().bottom())
            };
            assert!(bottom(cx) > px(height), "out of view at first");
            cx.simulate_event(ScrollWheelEvent {
                position: point(px(200.), px(300.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(-10_000.))),
                ..Default::default()
            });
            cx.run_until_parked();
            assert!(bottom(cx) <= px(height), "{width} by {height}");
            cx.update(|window, cx| window.click("help-end", cx));
            cx.run_until_parked();
            assert_eq!(backs.get(), 1);
        }
    }

    #[gpui_kit::test]
    fn escape_goes_back_and_no_other_key(cx: &mut TestAppContext) {
        let (backs, cx) = page(cx, 1_100., 760.);
        cx.simulate_keystrokes("space n");
        assert_eq!(backs.get(), 0);
        cx.simulate_keystrokes("escape");
        assert_eq!(backs.get(), 1);
    }

    #[gpui_kit::test]
    fn everything_is_within_the_window_whatever_its_width(cx: &mut TestAppContext) {
        let (_, cx) = page(cx, 1_100., 4_000.);
        for width in [1_100., 800., 719., 480., 420.] {
            cx.simulate_resize(size(px(width), px(4_000.)));
            cx.run_until_parked();
            for id in [
                "ladder-picture-1",
                "Two clean runs, one to go",
                "Short passages, all learnt",
                "help-notes-1",
                "help-notes-8",
                "At 100 %, without the falling notes",
                "Expression",
                "help-end",
            ] {
                let bounds = cx.update(|window, _| window.find(id).bounds());
                assert!(bounds.left() >= px(24.), "{id} at {width}");
                assert!(bounds.right() <= px(width - 24.), "{id} at {width}");
            }
            // One picture after the other, none over the next.
            let [first, second, third] = SHOWN.map(|(step, _)| {
                let id = gpui_kit::SharedString::from(format!("help-notes-{}", step + 1));
                cx.update(|window, _| window.find(id).bounds())
            });
            assert!(first.right() < second.left() && second.right() < third.left());
        }
    }

    #[test]
    fn the_three_pictures_have_room_side_by_side() {
        let (wide, keyboard) = stage(inside(1_100.));
        assert_eq!((wide, keyboard.whites()), (252., 7));
        let (wide, keyboard) = stage(inside(480.));
        assert_eq!((wide, keyboard.whites()), (120., 5));
        for width in 380..1_200 {
            let inside = inside(width as f32);
            let (wide, _) = stage(inside);
            assert!(3. * (wide + 2.) + 24. <= inside, "{width}");
        }
    }

    #[test]
    fn the_pictures_show_every_note_then_some_then_none() {
        let tune = tune();
        let seen = SHOWN.map(|(step, _)| {
            let seen = |on_ms| {
                let shows = aid::shows(aid::of_step(step), on_ms, LOOKAHEAD_MS);
                shows.cover > 0. && shows.color > 0.
            };
            let notes = tune.notes().iter();
            notes.filter(|note| seen(note.on_ms)).count()
        });
        assert_eq!(seen, [4, 2, 0]);
    }
}
