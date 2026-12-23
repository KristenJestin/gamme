//! A page that is read or set, not played (design §8.1): the way back and whether a piano is connected
//! at the top, a title and a line under it, then groups of rows, each a few words and one control. The
//! settings, the connection of a piano, About and the help are made of it. It waits to be in the kit.

use std::rc::Rc;

use gpui_design_system::{Button, Icon, Switch, Type as _, palette};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::{self, Air, Display as _, Face, surface};
use crate::piano_here;
use crate::shelf_view::is_narrow;
use crate::top_bar::TopBar;

/// What is said of the piano at the top was clicked: the settings when one is connected, how to connect
/// one otherwise.
pub struct OpenPiano;

type Act = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Doc {
    id: &'static str,
    focus: FocusHandle,
    from: SharedString,
    title: SharedString,
    line: SharedString,
    on_back: Act,
    on_piano: Act,
    children: Vec<AnyElement>,
}

impl Doc {
    /// The page `id`, its way back `<id>-back`, which says where it leads (`from`), as Escape does.
    pub fn new(
        id: &'static str,
        focus: &FocusHandle,
        from: impl Into<SharedString>,
        title: impl Into<SharedString>,
        line: impl Into<SharedString>,
    ) -> Self {
        Self {
            id,
            focus: focus.clone(),
            from: from.into(),
            title: title.into(),
            line: line.into(),
            on_back: Rc::new(|_, _| {}),
            on_piano: Rc::new(|_, _| {}),
            children: Vec::new(),
        }
    }

    pub fn on_back(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_back = Rc::new(f);
        self
    }

    /// A click on what is said of the piano.
    pub fn on_piano(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_piano = Rc::new(f);
        self
    }
}

impl ParentElement for Doc {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Doc {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let part = |name: &str| SharedString::from(format!("{}-{name}", self.id));
        let (back, escape, on_piano) = (self.on_back.clone(), self.on_back, self.on_piano);
        let back = Button::quiet(part("back"), self.from.clone())
            .leading(Icon::Previous)
            .tooltip(format!("Back to {} (Escape)", self.from))
            .on_click(move |_, window, cx| back(window, cx));
        let piano = piano_here::chip(
            is_narrow(window),
            move |window, cx| on_piano(window, cx),
            cx,
        );
        div()
            .id(self.id)
            .track_focus(&self.focus)
            .on_key_down(move |event, window, cx| {
                if event.keystroke.key == "escape" {
                    escape(window, cx);
                }
            })
            .size_full()
            .bg(p.bg)
            .overflow_y_scroll()
            .child(
                // As high as what it holds: held to the window, it would leave nothing to scroll.
                div()
                    .w_full()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(TopBar::default().child(back).children(piano))
                    .child(
                        div()
                            .w(px(Air::of(window).pick([860., 860., 860., 980.])))
                            .max_w_full()
                            .px(px(32.))
                            .pt(px(12.))
                            .pb(px(64.))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .id(part("title"))
                                    .aria_label(self.title.clone())
                                    .face(Face(36., 44.))
                                    .semibold()
                                    .text_color(p.text)
                                    .child(self.title)
                                    .test_support(),
                            )
                            .child(
                                div()
                                    .id(part("line"))
                                    .aria_label(self.line.clone())
                                    .mt(px(8.))
                                    .face(Face(17., 26.))
                                    .text_color(p.mute)
                                    .child(self.line)
                                    .test_support(),
                            )
                            .children(self.children),
                    ),
            )
    }
}

/// The card the rows of a page are in.
pub fn card(cx: &App) -> Div {
    let p = palette(cx);
    div()
        .w_full()
        .flex()
        .flex_col()
        .rounded(px(18.))
        .bg(surface(&p))
        .border_1()
        .border_color(p.line)
}

/// A title and the rows under it, in one card.
#[derive(IntoElement)]
pub struct Group {
    id: &'static str,
    title: SharedString,
    action: Option<Button>,
    rows: Vec<AnyElement>,
}

impl Group {
    pub fn new(id: &'static str, title: impl Into<SharedString>) -> Self {
        Self {
            id,
            title: title.into(),
            action: None,
            rows: Vec::new(),
        }
    }

    /// A button for the whole group, at the right of its title.
    pub fn action(mut self, action: Button) -> Self {
        self.action = Some(action);
        self
    }
}

impl ParentElement for Group {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.rows.extend(elements);
    }
}

impl RenderOnce for Group {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let rows = self.rows.into_iter().enumerate().map(|(at, row)| {
            div()
                .when(at > 0, |line| line.border_t_1().border_color(p.line))
                .child(row)
        });
        div()
            .id(self.id)
            .aria_label(self.title.clone())
            .w_full()
            .mt(px(34.))
            .flex()
            .flex_col()
            .gap(px(14.))
            .child(
                div()
                    .min_h(px(30.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .face(display::SECTION)
                            .semibold()
                            .text_color(p.text)
                            .child(self.title),
                    )
                    .children(self.action),
            )
            .child(card(cx).children(rows))
            .test_support()
    }
}

/// A few words, a line under them, and what sets it on the right: under them where there is no room.
#[derive(IntoElement)]
pub struct Row {
    id: SharedString,
    title: SharedString,
    line: SharedString,
    lit: f32,
    controls: Vec<AnyElement>,
    below: Vec<AnyElement>,
}

impl Row {
    /// The row `id`, its line `<id>-line`.
    pub fn new(
        id: impl Into<SharedString>,
        title: impl Into<SharedString>,
        line: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            line: line.into(),
            lit: 0.,
            controls: Vec::new(),
            below: Vec::new(),
        }
    }

    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.controls.push(control.into_any_element());
        self
    }

    /// Lit in the colour of what is right, from 0 to 1.
    pub fn lit(mut self, lit: f32) -> Self {
        self.lit = lit;
        self
    }

    /// Under the words, the whole width of the row.
    pub fn below(mut self, below: impl IntoElement) -> Self {
        self.below.push(below.into_any_element());
        self
    }
}

impl RenderOnce for Row {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let line = SharedString::from(format!("{}-line", self.id));
        let words = div()
            .flex_1()
            .min_w(px(240.))
            .flex()
            .flex_col()
            .gap(px(1.))
            .child(
                div()
                    .face(display::BODY)
                    .medium()
                    .text_color(p.text)
                    .child(self.title.clone()),
            )
            .child(
                div()
                    .id(line)
                    .aria_label(self.line.clone())
                    .face(Face(13.5, 20.))
                    .text_color(p.mute)
                    .child(self.line)
                    .test_support(),
            );
        let controls = (!self.controls.is_empty()).then(|| {
            div()
                .flex_none()
                .max_w_full()
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(8.))
                .children(self.controls)
        });
        let light = (self.lit > 0.).then(|| {
            div()
                .absolute()
                .inset(px(5.))
                .rounded(px(13.))
                .bg(p.ok_bg.opacity(self.lit))
        });
        div()
            .id(self.id)
            .aria_label(self.title)
            .relative()
            .w_full()
            .px(px(22.))
            .py(px(16.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(light)
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_x(px(20.))
                    .gap_y(px(10.))
                    .child(words)
                    .children(controls),
            )
            .children(self.below)
            .test_support()
    }
}

/// The switch of a row, whose words are the row's: the kit's, which always leaves room for its own.
pub fn switch(
    id: &'static str,
    on: bool,
    disabled: bool,
    on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> Div {
    div().mr(px(-10.)).child(
        Switch::new(id, on, "")
            .disabled(disabled)
            .on_click(move |_, window, cx| on_change(!on, window, cx)),
    )
}

#[cfg(test)]
pub mod testing {
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{ScrollDelta, ScrollWheelEvent, VisualTestContext, point, px, size};

    /// The sizes a page is tried at.
    pub const SIZES: [(f32, f32); 3] = [(1_100., 700.), (1_100., 560.), (900., 560.)];

    /// In a window of this size, scrolls to the end of the page, where `last` is then in view, and
    /// clicks it.
    pub fn click_the_last(
        cx: &mut VisualTestContext,
        (width, height): (f32, f32),
        last: &'static str,
    ) {
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        cx.simulate_event(ScrollWheelEvent {
            position: point(px(200.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-10_000.))),
            ..Default::default()
        });
        cx.run_until_parked();
        let bounds = cx.update(|window, _| window.find(last).bounds());
        assert!(
            bounds.top() >= px(0.) && bounds.bottom() <= px(height),
            "{last} in {width} by {height}: {bounds:?}"
        );
        cx.update(|window, cx| window.click(last, cx));
        cx.run_until_parked();
    }
}
