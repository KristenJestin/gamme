//! The controls of the play screen that the kit does not have (design §8.1), waiting to be in it: a
//! switch of a few choices that can hold the colours of the hands ([`Choices`]), the same with a number
//! among them, between its "-" and its "+" ([`CountChoice`]), the play button with its word
//! ([`PlayButton`]), the three marks of the tries, a cell of a grid that is in it or not ([`Cell`]), and a
//! message over a page with what it offers ([`Message`]), which the home screen has.
//!
//! The right hand is violet, the left one turquoise, wherever a hand is named here.

use std::rc::Rc;

use gpui_design_system::color::{TEXT_CONTRAST, hex, mix, readable};
use gpui_design_system::{
    Button, Icon, Palette, Type as _, hoverable, icon, palette, pressable, selectable,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::{Air, Display as _, Face, surface};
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

type OnChoose<T = usize> = Rc<dyn Fn(T, &mut Window, &mut App)>;
type OnClick = Box<dyn Fn(&mut Window, &mut App)>;

/// One of the choices of [`Choices`].
pub struct One {
    /// Its button's.
    pub id: SharedString,
    pub label: SharedString,
    /// The hands whose colours go before it.
    pub hands: Option<Playing>,
}

/// A switch of a few choices, on one line unless what holds it wraps it.
#[derive(IntoElement)]
pub struct Choices {
    id: SharedString,
    label: SharedString,
    of: Vec<One>,
    chosen: usize,
    on_choose: OnChoose,
}

impl Choices {
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        of: Vec<One>,
        chosen: usize,
        on_choose: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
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
                    .h(px(36.))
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
            .max_w_full()
            .flex()
            .flex_wrap()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(12.))
            .bg(p.card2)
            .children(buttons)
            .test_support()
    }
}

/// The play button, `transport-play`, with the word that says what it does now. `soft` where it is not what
/// to do next. One width whatever the word: what is beside it stays where it is.
#[derive(IntoElement)]
pub struct PlayButton {
    word: &'static str,
    glyph: Icon,
    soft: bool,
    on_click: OnClick,
}

impl PlayButton {
    pub fn new(
        word: &'static str,
        glyph: Icon,
        soft: bool,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            word,
            glyph,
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
        let wide = if narrow(window) { 98. } else { 112. };
        let on_click = self.on_click;
        let button = div()
            .id("transport-play")
            .aria_label(self.word)
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(9.))
            .h(high)
            .min_w(px(wide))
            .pl(px(13.))
            .pr(px(16.))
            .rounded(px(12.))
            .face(Face(15., 20.))
            .semibold()
            .whitespace_nowrap()
            .text_color(ink)
            .cursor_pointer()
            .child(icon(self.glyph).size(px(16.)).text_color(ink))
            .child(self.word)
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

/// What a control that cannot be used now is drawn with.
const OFF: f32 = 0.4;

/// The "-" or the "+" beside a number.
fn step_button(
    id: String,
    words: &'static str,
    glyph: Icon,
    on_click: Option<OnClick>,
    p: &Palette,
) -> AnyElement {
    let (ink, over) = (p.text, p.line2);
    let button = div()
        .id(ElementId::Name(id.into()))
        .aria_label(words)
        .flex_none()
        .size(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .border_1()
        .border_color(p.line2)
        .child(icon(glyph).size(px(16.)).text_color(ink));
    let Some(on_click) = on_click else {
        return button.opacity(OFF).test_support().into_any_element();
    };
    let button = button
        .cursor_pointer()
        .on_click(move |_, window, cx| on_click(window, cx));
    hoverable(button, move |button, hover| button.bg(over.opacity(hover))).into_any_element()
}

/// What was chosen of a [`CountChoice`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Chosen {
    Before,
    Count(u32),
    After,
}

/// A switch of a few choices, one of them a number that has its "-" and its "+", which choose it too.
#[derive(IntoElement)]
pub struct CountChoice {
    id: &'static str,
    label: SharedString,
    /// The choices beside the number, the first none where it cannot be had.
    before: Option<SharedString>,
    after: SharedString,
    chosen: Chosen,
    /// The number shown, chosen or not, from 1 to `most`, and its words.
    count: u32,
    most: u32,
    words: SharedString,
    on_choose: OnChoose<Chosen>,
}

impl CountChoice {
    /// Its choices are `<id>-before`, `<id>-count` with `<id>-less` and `<id>-more`, and `<id>-after`.
    pub fn new(
        id: &'static str,
        label: impl Into<SharedString>,
        (before, after): (Option<&'static str>, &'static str),
        chosen: Chosen,
        (count, most, words): (u32, u32, String),
        on_choose: impl Fn(Chosen, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id,
            label: label.into(),
            before: before.map(SharedString::from),
            after: after.into(),
            chosen,
            count,
            most,
            words: words.into(),
            on_choose: Rc::new(on_choose),
        }
    }
}

impl RenderOnce for CountChoice {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        const HIGH: f32 = 38.;
        let p = palette(cx);
        let raised = match p.bg.l < 0.5 {
            true => mix(p.bg, p.text, 0.21),
            false => p.bg,
        };
        let side = if narrow(window) { 11. } else { 14. };
        let id = self.id;
        let choose = |what: Chosen| -> OnClick {
            let on = self.on_choose.clone();
            Box::new(move |window, cx| on(what, window, cx))
        };
        let words = |what: &str, label: SharedString, on: bool, choose: OnClick| {
            let button = div()
                .id(ElementId::Name(format!("{id}-{what}").into()))
                .aria_label(label.clone())
                .flex_none()
                .h(px(HIGH))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(9.))
                .face(LABEL)
                .medium()
                .whitespace_nowrap()
                .cursor_pointer()
                .child(label)
                .on_click(move |_, window, cx| choose(window, cx));
            (button, on)
        };
        let lit = |(button, on): (Stateful<Div>, bool)| {
            hoverable(button, move |button, hover| {
                button.text_color(if on {
                    p.text
                } else {
                    mix(p.mute, p.text, hover)
                })
            })
        };
        let plain = |what: &str, label: SharedString, of: Chosen| {
            let on = self.chosen == of;
            let (button, on) = words(what, label, on, choose(of));
            lit((button.px(px(side)).when(on, |button| button.bg(raised)), on))
        };
        let counts = matches!(self.chosen, Chosen::Count(_));
        let less = (self.count > 1).then(|| choose(Chosen::Count(self.count - 1)));
        let more = (self.count < self.most).then(|| choose(Chosen::Count(self.count + 1)));
        let (value, on) = words(
            "count",
            self.words.clone(),
            counts,
            choose(Chosen::Count(self.count)),
        );
        let count = div()
            .flex_none()
            .h(px(HIGH))
            .px(px(3.))
            .flex()
            .items_center()
            .rounded(px(9.))
            .when(counts, |count| count.bg(raised))
            .child(step_button(
                format!("{id}-less"),
                "One less",
                Icon::Interrupted,
                less,
                &p,
            ))
            // One width whatever the number: the "+" stays where it is.
            .child(lit((value.w(px(84.)), on)))
            .child(step_button(
                format!("{id}-more"),
                "One more",
                Icon::Plus,
                more,
                &p,
            ));
        let before = self.before.clone();
        let before = before.map(|label| plain("before", label, Chosen::Before));
        let after = plain("after", self.after.clone(), Chosen::After);
        div()
            .id(id)
            .aria_label(self.label.clone())
            .flex_none()
            .flex()
            .gap(px(2.))
            .p(px(3.))
            .rounded(px(12.))
            .bg(p.card2)
            .children(before)
            .child(count)
            .child(after)
            .test_support()
    }
}

/// A cell of a grid, in or not; `tied` to the next one, which is in too.
#[derive(IntoElement)]
pub struct Cell {
    id: SharedString,
    label: SharedString,
    /// What it is, for who does not see the grid.
    says: SharedString,
    on: bool,
    tied: bool,
    size: (f32, f32),
    on_click: OnClick,
    on_hover: Option<OnClick>,
}

/// The gap between two cells, which one tied to the next fills.
pub const CELL_GAP: f32 = 4.;

impl Cell {
    /// `size` its width and its height.
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        says: impl Into<SharedString>,
        size: (f32, f32),
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            says: says.into(),
            on: false,
            tied: false,
            size,
            on_click: Box::new(on_click),
            on_hover: None,
        }
    }

    pub fn on(mut self, on: bool, tied: bool) -> Self {
        (self.on, self.tied) = (on, on && tied);
        self
    }

    /// `f` as the pointer moves over it.
    pub fn on_hover(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_hover = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Cell {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let (wide, high) = self.size;
        let (on_click, on_hover) = (self.on_click, self.on_hover);
        let cell = div()
            .id(ElementId::Name(self.id))
            .aria_label(self.says)
            .flex_none()
            .w(px(if self.tied { wide + CELL_GAP } else { wide }))
            .when(self.tied, |cell| cell.mr(px(-CELL_GAP)))
            .h(px(high))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .when(self.tied, |cell| cell.rounded_r(px(0.)))
            .border_2()
            .face(Face(14., 20.))
            .map(|cell| match self.on {
                true => cell.semibold().text_color(p.on_acc),
                false => cell.medium().text_color(p.text),
            })
            .whitespace_nowrap()
            .cursor_pointer()
            .child(self.label)
            .when_some(on_hover, |cell, on_hover| {
                // Its hover is the kit's to follow: one listener of it at most.
                cell.on_mouse_move(move |_, window, cx| on_hover(window, cx))
            })
            .on_click(move |_, window, cx| on_click(window, cx));
        selectable(cell, self.on, move |cell, hover, on| {
            cell.bg(mix(p.card2, p.acc, on))
                .border_color(p.acc.opacity(hover.max(on)))
        })
    }
}

/// A short message, with what it offers to do.
#[derive(IntoElement)]
pub struct Message {
    id: &'static str,
    words: SharedString,
    action: Option<(SharedString, OnClick)>,
}

impl Message {
    /// Its button is `<id>-action`.
    pub fn new(id: &'static str, words: impl Into<SharedString>) -> Self {
        Self {
            id,
            words: words.into(),
            action: None,
        }
    }

    pub fn action(
        mut self,
        label: impl Into<SharedString>,
        f: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        self.action = Some((label.into(), Box::new(f)));
        self
    }
}

impl RenderOnce for Message {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let action = self.action.map(|(label, on_click)| {
            let id = ElementId::Name(format!("{}-action", self.id).into());
            Button::secondary(id, label).on_click(move |_, window, cx| on_click(window, cx))
        });
        let high = Air::of(window).pick([5., 7., 9., 9.]);
        div()
            .id(self.id)
            .aria_label(self.words.clone())
            .occlude()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(14.))
            .pl(px(18.))
            .pr(px(if action.is_some() { 12. } else { 18. }))
            .py(px(high))
            .rounded(px(14.))
            .bg(surface(&p))
            .border_1()
            .border_color(p.line2)
            .shadow(vec![BoxShadow {
                color: p.shadow.opacity(0.4),
                offset: point(px(0.), px(8.)),
                blur_radius: px(24.),
                spread_radius: px(0.),
                inset: false,
            }])
            .face(LABEL)
            .whitespace_nowrap()
            .text_color(p.text)
            .child(self.words)
            .children(action)
            .test_support()
    }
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
