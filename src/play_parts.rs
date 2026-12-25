//! The controls of the play screen that the kit does not have (design §8.1), waiting to be in it: a
//! switch of a few choices that can hold the colours of the hands, the button of a list with what it is
//! about, a pill, the play button with its word, and the three marks of the tries; and those of a list
//! edited in a sentence: a chip with its name and its cross ([`Chip`]), a strip of them between two arrows
//! ([`Strip`]), a number with its "-" and its "+" ([`Stepper`]), the same as one of a few choices
//! ([`CountChoice`]), the button that adds to the list ([`AddButton`]), a cell of a grid that is in it or
//! not ([`Cell`]), and a message with what it offers ([`Message`]).
//!
//! The right hand is violet, the left one turquoise, wherever a hand is named here.

use std::rc::Rc;

use gpui_design_system::color::{TEXT_CONTRAST, hex, mix, readable};
use gpui_design_system::{
    Button, Icon, Palette, Type as _, hoverable, icon, palette, pressable, selectable, typography,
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
    let before = before.map(|glyph| pill_icon(glyph, p.text));
    pill_of(id, label, (before, after), false, p, on_click)
}

/// An icon takes no colour from what holds it: without its own, it is not drawn.
fn pill_icon(glyph: Icon, ink: Hsla) -> AnyElement {
    icon(glyph).size(px(16.)).text_color(ink).into_any_element()
}

/// [`pill`], filled: the one that says a change is done.
pub fn main_pill(
    id: &'static str,
    label: impl Into<SharedString>,
    before: Icon,
    p: &Palette,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let before = pill_icon(before, p.on_acc);
    pill_of(id, label, (Some(before), None), true, p, on_click)
}

/// A pill with anything before its words, `main` or not.
pub fn pill_of(
    id: &'static str,
    label: impl Into<SharedString>,
    (before, after): (Option<AnyElement>, Option<Icon>),
    main: bool,
    p: &Palette,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let label = label.into();
    let (ink, edge) = match main {
        true => (p.on_acc, p.acc),
        false => (p.text, p.line2),
    };
    let (ground, over) = match main {
        true => (p.acc, mix(p.acc, p.on_acc, 0.08)),
        false => (p.hover.opacity(0.), p.hover),
    };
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
        .border_color(edge)
        .face(LABEL)
        .medium()
        .whitespace_nowrap()
        .text_color(ink)
        .cursor_pointer()
        .children(before)
        .child(label)
        .children(after.map(|glyph| pill_icon(glyph, ink)))
        .on_click(move |_, window, cx| on_click(window, cx));
    hoverable(button, move |button, hover| {
        button.bg(match main {
            true => mix(ground, over, hover),
            false => over.opacity(hover),
        })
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

/// What a row edited in a sentence is as high as.
pub fn sentence_height(air: Air) -> f32 {
    air.pick([36., 38., 42., 48.])
}

/// The controls in that row.
fn control_height(air: Air) -> f32 {
    air.pick([34., 38., 38., 42.])
}

/// The words of those controls.
fn control_face(window: &Window) -> Face {
    match (narrow(window), Air::of(window)) {
        (true, _) => Face(15., 20.),
        (false, Air::Large) => Face(19., 26.),
        (false, _) => Face(17., 24.),
    }
}

/// How wide `words` are on one line at `size`, rounded up.
pub fn width_of(words: &str, size: f32, weight: FontWeight, window: &Window) -> f32 {
    let words = SharedString::from(words.to_owned());
    let run = TextRun {
        font: Font {
            weight,
            ..font(typography::UI)
        },
        ..window.text_style().to_run(words.len())
    };
    let line = window
        .text_system()
        .shape_line(words, px(size), &[run], None);
    f32::from(line.width()).ceil() + 1.
}

/// What a control that cannot be used now is drawn with.
const OFF: f32 = 0.4;

/// One of a list, by its name, which opens it, and the cross that takes it out. `on` outlines the one
/// that is under way.
#[derive(IntoElement)]
pub struct Chip {
    id: SharedString,
    label: SharedString,
    on: bool,
    open: OnClick,
    out: OnClick,
}

impl Chip {
    /// Its name is the button `<id>`, its cross `<id>-out`.
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        on: bool,
        open: impl Fn(&mut Window, &mut App) + 'static,
        out: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            on,
            open: Box::new(open),
            out: Box::new(out),
        }
    }

    /// How wide its name's side is, and its cross's.
    fn sides(&self, window: &Window) -> [f32; 2] {
        let (before, cross) = if narrow(window) {
            (11., 28.)
        } else {
            (14., 32.)
        };
        let Face(size, _) = control_face(window);
        let words = width_of(&self.label, size, FontWeight::SEMIBOLD, window);
        [before + words + 5. + 13. + 4., cross]
    }

    /// How wide it is.
    pub fn wide(&self, window: &Window) -> f32 {
        self.sides(window).into_iter().sum()
    }
}

impl RenderOnce for Chip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let high = px(control_height(Air::of(window)));
        let [name, cross] = self.sides(window);
        let (open, out) = (self.open, self.out);
        let (ground, edge) = match self.on {
            true => (p.sel, p.acc),
            false => (p.card2, p.line2),
        };
        let words = SharedString::from(format!("Take out {}", lower(&self.label)));
        let name = div()
            .id(ElementId::Name(self.id.clone()))
            .aria_label(self.label.clone())
            .flex_none()
            .w(px(name))
            .h_full()
            .flex()
            .items_center()
            .gap(px(5.))
            .pl(px(if narrow(window) { 11. } else { 14. }))
            .rounded_l(px(12.))
            .face(control_face(window))
            .semibold()
            .whitespace_nowrap()
            .text_color(p.text)
            .cursor_pointer()
            .child(self.label)
            .child(icon(icons::DOWN).size(px(13.)).text_color(p.mute))
            .on_click(move |_, window, cx| open(window, cx));
        let name = hoverable(name, move |name, hover| name.bg(p.hover.opacity(hover)));
        let cross = div()
            .id(ElementId::Name(format!("{}-out", self.id).into()))
            .aria_label(words)
            .flex_none()
            .w(px(cross))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .rounded_r(px(12.))
            .cursor_pointer()
            .child(icon(Icon::Close).size(px(15.)).text_color(p.mute))
            .on_click(move |_, window, cx| out(window, cx));
        let cross = hoverable(cross, move |cross, hover| {
            cross.bg(p.fail.opacity(0.22 * hover))
        });
        // The edge is over them: one twice as thick moves nothing.
        let edge = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .rounded(px(12.))
            .border_color(edge)
            .map(|edge| match self.on {
                true => edge.border_2(),
                false => edge.border_1(),
            });
        div()
            .relative()
            .flex_none()
            .h(high)
            .flex()
            .rounded(px(12.))
            .bg(ground)
            .child(edge)
            .child(name)
            .child(cross)
    }
}

/// `words` as they go on in a sentence.
fn lower(words: &str) -> String {
    let mut letters = words.chars();
    let first = letters.next().into_iter().flat_map(char::to_lowercase);
    first.chain(letters).collect()
}

/// The gap between the items of a [`Strip`], and how wide each of its arrows is.
const STRIP_GAP: f32 = 8.;
const ARROW: f32 = 28.;

/// Items side by side on one line, in the room given: where they do not all fit, they scroll between two
/// arrows. Its owner keeps the place they are scrolled to, and brings one into view.
#[derive(IntoElement)]
pub struct Strip {
    id: &'static str,
    /// Each with its width.
    items: Vec<(f32, AnyElement)>,
    room: f32,
    scroll: ScrollHandle,
}

impl Strip {
    /// Its arrows are `<id>-before` and `<id>-after`.
    pub fn new(
        id: &'static str,
        items: Vec<(f32, AnyElement)>,
        room: f32,
        scroll: ScrollHandle,
    ) -> Self {
        Self {
            id,
            items,
            room,
            scroll,
        }
    }
}

impl RenderOnce for Strip {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let gaps = STRIP_GAP * self.items.len().saturating_sub(1) as f32;
        let wide = gaps + self.items.iter().map(|(wide, _)| wide).sum::<f32>();
        let items = self.items.into_iter().map(|(_, item)| item);
        let row = div().flex_none().flex().items_center().gap(px(STRIP_GAP));
        if wide <= self.room {
            return row.children(items).into_any_element();
        }
        let inside = (self.room - 2. * (ARROW + STRIP_GAP)).max(0.);
        let high = px(control_height(Air::of(window)));
        let arrow = |after: bool| {
            let (what, words, glyph) = match after {
                true => ("after", "Later ones", Icon::Next),
                false => ("before", "Earlier ones", Icon::Previous),
            };
            let scroll = self.scroll.clone();
            let button = div()
                .id(ElementId::Name(format!("{}-{what}", self.id).into()))
                .aria_label(words)
                .flex_none()
                .w(px(ARROW))
                .h(high)
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(9.))
                .cursor_pointer()
                .child(icon(glyph).size(px(18.)).text_color(p.mute))
                .on_click(move |_, window, _| {
                    let by = px(inside * 0.8);
                    let by = if after { -by } else { by };
                    let (at, most) = (scroll.offset(), px(wide - inside));
                    let x = (at.x + by).min(px(0.)).max(-most);
                    scroll.set_offset(point(x, at.y));
                    window.refresh();
                });
            let ground = p.hover;
            hoverable(button, move |button, hover| {
                button.bg(ground.opacity(hover))
            })
        };
        let (before, after) = (arrow(false), arrow(true));
        row.child(before)
            .child(
                div()
                    .id(self.id)
                    .flex_none()
                    .w(px(inside))
                    .flex()
                    .items_center()
                    .gap(px(STRIP_GAP))
                    .overflow_x_scroll()
                    .track_scroll(&self.scroll)
                    .children(items)
                    .test_support(),
            )
            .child(after)
            .into_any_element()
    }
}

/// The "-" or the "+" beside a number.
fn step_button(
    id: String,
    words: &'static str,
    glyph: Icon,
    (size, outlined): (f32, bool),
    on_click: Option<OnClick>,
    p: &Palette,
) -> AnyElement {
    let (ink, over, edge) = (p.text, p.line2, p.line2);
    let button = div()
        .id(ElementId::Name(id.into()))
        .aria_label(words)
        .flex_none()
        .size(px(size))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(if outlined { 7. } else { 12. }))
        .when(outlined, |button| button.border_1().border_color(edge))
        .child(icon(glyph).size(px(16.)).text_color(ink));
    let Some(on_click) = on_click else {
        return button.opacity(OFF).test_support().into_any_element();
    };
    let button = button
        .cursor_pointer()
        .on_click(move |_, window, cx| on_click(window, cx));
    hoverable(button, move |button, hover| button.bg(over.opacity(hover))).into_any_element()
}

/// A number between its "-" and its "+", each off where it cannot go. The room of the number is kept: the
/// buttons stay under the pointer.
#[derive(IntoElement)]
pub struct Stepper {
    id: &'static str,
    value: SharedString,
    /// What each does, for who does not see them.
    says: (&'static str, &'static str),
    less: Option<OnClick>,
    more: Option<OnClick>,
}

impl Stepper {
    /// The number is `<id>`, its buttons `<id>-less` and `<id>-more`.
    pub fn new(
        id: &'static str,
        value: impl Into<SharedString>,
        says: (&'static str, &'static str),
    ) -> Self {
        Self {
            id,
            value: value.into(),
            says,
            less: None,
            more: None,
        }
    }

    pub fn less(mut self, on: bool, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.less = on.then(|| Box::new(f) as OnClick);
        self
    }

    pub fn more(mut self, on: bool, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.more = on.then(|| Box::new(f) as OnClick);
        self
    }
}

impl RenderOnce for Stepper {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let air = Air::of(window);
        let high = control_height(air);
        let Face(size, line) = air.pick([
            Face(20., 26.),
            Face(22., 28.),
            Face(24., 30.),
            Face(28., 34.),
        ]);
        // Four figures at least, so that 9 to 10 to 100 moves nothing.
        let room = width_of(&self.value, size, FontWeight::SEMIBOLD, window);
        let room = room.max(width_of("8888", size, FontWeight::SEMIBOLD, window));
        let (id, says) = (self.id, self.says);
        let less = step_button(
            format!("{id}-less"),
            says.0,
            Icon::Interrupted,
            (high, false),
            self.less,
            &p,
        );
        let more = step_button(
            format!("{id}-more"),
            says.1,
            Icon::Plus,
            (high, false),
            self.more,
            &p,
        );
        div()
            .flex_none()
            .flex()
            .items_center()
            .h(px(high))
            .rounded(px(12.))
            .bg(p.card2)
            .child(less)
            .child(
                div()
                    .id(id)
                    .aria_label(self.value.clone())
                    .w(px(room))
                    .text_center()
                    .face(Face(size, line))
                    .semibold()
                    .text_color(p.text)
                    .child(self.value)
                    .test_support(),
            )
            .child(more)
    }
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
                (32., true),
                less,
                &p,
            ))
            // One width whatever the number: the "+" stays where it is.
            .child(lit((value.w(px(84.)), on)))
            .child(step_button(
                format!("{id}-more"),
                "One more",
                Icon::Plus,
                (32., true),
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

/// The button that adds to the list it follows, in a dashed outline.
#[derive(IntoElement)]
pub struct AddButton {
    id: &'static str,
    label: SharedString,
    on_click: OnClick,
}

impl AddButton {
    pub fn new(
        id: &'static str,
        label: impl Into<SharedString>,
        on_click: impl Fn(&mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id,
            label: label.into(),
            on_click: Box::new(on_click),
        }
    }

    /// How wide it is.
    pub fn wide(&self, window: &Window) -> f32 {
        11. + 16. + 7. + width_of(&self.label, 15., FontWeight::MEDIUM, window) + 14.
    }
}

impl RenderOnce for AddButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let wide = self.wide(window);
        let on_click = self.on_click;
        let button = div()
            .id(self.id)
            .aria_label(self.label.clone())
            .flex_none()
            .w(px(wide))
            .h(px(control_height(Air::of(window))))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(7.))
            .rounded(px(12.))
            .border_1()
            .border_dashed()
            .border_color(p.faint)
            .face(Face(15., 20.))
            .medium()
            .whitespace_nowrap()
            .text_color(p.text)
            .cursor_pointer()
            .child(icon(Icon::Plus).size(px(16.)).text_color(p.text))
            .child(self.label)
            .on_click(move |_, window, cx| on_click(window, cx));
        hoverable(button, move |button, hover| {
            button.bg(p.hover.opacity(hover))
        })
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
