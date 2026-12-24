//! The controls of the play screen that the kit does not have (design §8.1), waiting to be in it: a
//! switch of a few choices that can hold the colours of the hands, the button of a list with what it is
//! about, a pill, the play button with its word, and the three marks of the tries.
//!
//! The right hand is violet, the left one turquoise, wherever a hand is named here.

use std::rc::Rc;

use gpui_design_system::color::{TEXT_CONTRAST, hex, mix, readable};
use gpui_design_system::{Icon, Palette, Type as _, hoverable, icon, palette, pressable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::{Air, Display as _, Face};
use crate::icons;
use crate::ladder::CLEAN_RUNS;
use crate::practice::Playing;
use crate::theme;
use crate::timeline::Hand;

/// Under this width a window has the short words, and leaves out what goes without saying.
pub const NARROW: Pixels = px(1_000.);

/// The text of these controls.
const LABEL: Face = Face(14., 20.);

pub fn narrow(window: &Window) -> bool {
    window.viewport_size().width < NARROW
}

/// The colour of a hand.
pub fn colour(hand: Hand) -> Hsla {
    match hand {
        Hand::Right => hex(theme::ACCENT),
        Hand::Left => hex(theme::SECOND),
    }
}

/// The colour of a hand as a text of the page reads in it.
pub fn ink(hand: Hand, p: &Palette) -> Hsla {
    readable(colour(hand), p.bg, TEXT_CONTRAST)
}

/// The dots of the hands `playing` plays; none when it plays nothing.
fn dots(playing: Playing) -> Option<Div> {
    let hands: &[Hand] = match playing {
        Playing::Listen => return None,
        Playing::Right => &[Hand::Right],
        Playing::Left => &[Hand::Left],
        Playing::Both => &[Hand::Right, Hand::Left],
    };
    let dot = |&hand: &Hand| {
        div()
            .flex_none()
            .size(px(9.))
            .rounded_full()
            .bg(colour(hand))
    };
    Some(
        div()
            .flex_none()
            .flex()
            .gap(px(2.))
            .children(hands.iter().map(dot)),
    )
}

/// What stands before the words of a hand: its colour, or the headphones of who listens.
pub fn hand_mark(playing: Playing, p: &Palette) -> AnyElement {
    match dots(playing) {
        Some(dots) => dots.into_any_element(),
        None => icon(icons::LISTEN)
            .size(px(18.))
            .text_color(p.text)
            .into_any_element(),
    }
}

type OnChoose = Rc<dyn Fn(usize, &mut Window, &mut App)>;
type OnClick = Box<dyn Fn(&mut Window, &mut App)>;

/// One of the choices of [`Choices`].
pub struct One {
    /// Its button's.
    pub id: &'static str,
    pub label: SharedString,
    /// The hands whose colours go before it.
    pub hands: Option<Playing>,
}

/// A switch of a few choices, on one line whatever its width.
#[derive(IntoElement)]
pub struct Choices {
    id: &'static str,
    label: SharedString,
    of: Vec<One>,
    chosen: usize,
    on_choose: OnChoose,
}

impl Choices {
    pub fn new(
        id: &'static str,
        label: impl Into<SharedString>,
        of: Vec<One>,
        chosen: usize,
        on_choose: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id,
            label: label.into(),
            of,
            chosen,
            on_choose: Rc::new(on_choose),
        }
    }
}

impl RenderOnce for Choices {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let side = if narrow(window) { 10. } else { 13. };
        // The chosen one is raised: lighter than the switch at night, the page itself by day.
        let raised = match p.bg.l < 0.5 {
            true => mix(p.bg, p.text, 0.21),
            false => p.bg,
        };
        let buttons: Vec<AnyElement> = self
            .of
            .into_iter()
            .enumerate()
            .map(|(at, one)| {
                let on = at == self.chosen;
                let choose = self.on_choose.clone();
                let button = div()
                    .id(one.id)
                    .aria_label(one.label.clone())
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .h(px(32.))
                    .px(px(side))
                    .rounded(px(9.))
                    .face(LABEL)
                    .medium()
                    .whitespace_nowrap()
                    .when(on, |button| button.bg(raised))
                    .cursor_pointer()
                    .children(one.hands.and_then(dots))
                    .child(one.label)
                    .on_click(move |_, window, cx| choose(at, window, cx));
                hoverable(button, move |button, hover| {
                    button.text_color(if on {
                        p.text
                    } else {
                        mix(p.mute, p.text, hover)
                    })
                })
                .into_any_element()
            })
            .collect();
        div()
            .id(self.id)
            .aria_label(self.label)
            .flex_none()
            .flex()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(12.))
            .bg(p.card2)
            .children(buttons)
            .test_support()
    }
}

/// The button of a list: what it is about, quiet, then what is chosen.
#[derive(IntoElement)]
pub struct Picker {
    id: &'static str,
    about: Option<SharedString>,
    hands: Option<Playing>,
    label: SharedString,
    on_click: OnClick,
}

impl Picker {
    pub fn new(
        id: &'static str,
        label: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id,
            about: None,
            hands: None,
            label: label.into(),
            on_click: Box::new(on_click),
        }
    }

    pub fn about(mut self, about: Option<&'static str>) -> Self {
        self.about = about.map(SharedString::from);
        self
    }

    pub fn hands(mut self, playing: Playing) -> Self {
        self.hands = Some(playing);
        self
    }
}

impl RenderOnce for Picker {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let on_click = self.on_click;
        let said = match &self.about {
            Some(about) => format!("{about} {}", self.label),
            None => self.label.to_string(),
        };
        let button = div()
            .id(self.id)
            .aria_label(SharedString::from(said))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .h(px(38.))
            .pl(px(14.))
            .pr(px(12.))
            .rounded(px(12.))
            .face(LABEL)
            .medium()
            .whitespace_nowrap()
            .text_color(p.text)
            .cursor_pointer()
            .children(
                self.about
                    .map(|about| div().text_color(p.mute).child(about)),
            )
            .children(self.hands.and_then(dots))
            .child(self.label)
            .child(icon(icons::DOWN).size(px(15.)).text_color(p.faint))
            .on_click(move |_, window, cx| on_click(window, cx));
        hoverable(button, move |button, hover| {
            button.bg(mix(p.card2, p.line2, hover))
        })
    }
}

/// A small button in an outline, round at its ends, its icon before or after its words.
pub fn pill(
    id: &'static str,
    label: impl Into<SharedString>,
    (before, after): (Option<Icon>, Option<Icon>),
    p: &Palette,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let (label, hover_ground) = (label.into(), p.hover);
    // An icon takes no colour from what holds it: without its own, it is not drawn.
    let glyph = |glyph: Icon| icon(glyph).size(px(16.)).text_color(p.text);
    let button = div()
        .id(id)
        .aria_label(label.clone())
        .flex_none()
        .flex()
        .items_center()
        .gap(px(8.))
        .h(px(32.))
        .px(px(12.))
        .rounded_full()
        .border_1()
        .border_color(p.line2)
        .face(LABEL)
        .medium()
        .whitespace_nowrap()
        .text_color(p.text)
        .cursor_pointer()
        .children(before.map(glyph))
        .child(label)
        .children(after.map(glyph))
        .on_click(move |_, window, cx| on_click(window, cx));
    hoverable(button, move |button, hover| {
        button.bg(hover_ground.opacity(hover))
    })
    .into_any_element()
}

/// The play button, `transport-play`: round, or with a word that says what it does here. `soft` where
/// it is not what to do next.
#[derive(IntoElement)]
pub struct PlayButton {
    playing: bool,
    word: Option<&'static str>,
    soft: bool,
    on_click: OnClick,
}

impl PlayButton {
    pub fn new(
        playing: bool,
        word: Option<&'static str>,
        soft: bool,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            playing,
            word,
            soft,
            on_click: Box::new(on_click),
        }
    }
}

impl RenderOnce for PlayButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let high = px(Air::of(window).pick([38., 44., 44., 44.]));
        let (ground, over, ink) = match self.soft {
            true => (p.card2, p.line2, p.text),
            false => (p.acc, mix(p.acc, p.on_acc, 0.08), p.on_acc),
        };
        let glyph = if self.playing {
            icons::PAUSE
        } else {
            Icon::Play
        };
        let said = self.word.unwrap_or(match self.playing {
            true => "Pause",
            false => "Play",
        });
        let on_click = self.on_click;
        let button = div()
            .id("transport-play")
            .aria_label(said)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(9.))
            .h(high)
            .rounded_full()
            .map(|button| match self.word {
                Some(_) => button.pl(px(15.)).pr(px(18.)),
                None => button.w(high),
            })
            .face(LABEL)
            .semibold()
            .whitespace_nowrap()
            .text_color(ink)
            .cursor_pointer()
            .child(
                icon(glyph)
                    .size(px(if self.word.is_some() { 16. } else { 19. }))
                    .text_color(ink),
            )
            .children(self.word)
            .on_click(move |_, window, cx| on_click(window, cx));
        pressable(button, move |button, hover, press| {
            button.bg(mix(ground, over, hover.max(press)))
        })
    }
}

/// The three marks of the times without a mistake, the first `clean` filled. Their words go beside
/// them, always.
pub fn tries(clean: u32, p: &Palette) -> Div {
    let mark = |at: u32| {
        let mark = div().flex_none().size(px(14.)).rounded_full();
        match at < clean {
            true => mark.bg(p.ok),
            false => mark.border_2().border_color(p.line2),
        }
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(6.))
        .children((0..CLEAN_RUNS).map(mark))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use gpui_design_system::color::{TEXT_CONTRAST, contrast};
    use gpui_design_system::theme::Shade;

    use super::ink;
    use crate::theme::nocturne;
    use crate::timeline::Hand;

    #[test]
    fn a_hand_named_in_its_colour_reads_by_day_and_at_night() {
        for shade in [Shade::Light, Shade::Dark] {
            let p = nocturne(shade);
            for hand in [Hand::Right, Hand::Left] {
                let ratio = contrast(ink(hand, &p), p.bg);
                assert!(ratio >= TEXT_CONTRAST, "{shade:?} {hand:?}: {ratio:.2}");
            }
        }
    }
}
