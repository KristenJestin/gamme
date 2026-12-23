//! The large main button (design §8.1): what to do now, one a page at most. The kit's buttons are
//! 30 px high, whatever they do; this one waits to be in it.

use gpui_design_system::color::mix;
use gpui_design_system::motion::{HOVER, PRESSED};
use gpui_design_system::{Type as _, fade, palette, pressable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::Air;

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct MainButton {
    id: SharedString,
    label: SharedString,
    disabled: bool,
    on_click: Option<OnClick>,
}

impl MainButton {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            disabled: false,
            on_click: None,
        }
    }

    /// Faded, and a click does nothing: what it asked is under way.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for MainButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let high: f32 = Air::of(window).pick([46., 52., 52., 52.]);
        let enabled = fade(
            SharedString::from(format!("{}-enabled", self.id)),
            !self.disabled,
            HOVER,
            window,
            cx,
        );
        let on_click = self.on_click.filter(|_| !self.disabled);
        let label = self.label.clone();
        let button = div()
            .id(self.id)
            .aria_label(self.label)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(high))
            .px(px(28.))
            .ui_text()
            .text_size(px(17.))
            .line_height(px(24.))
            .semibold()
            .whitespace_nowrap()
            .text_color(p.on_acc)
            .opacity(0.35 + 0.65 * enabled)
            .when_some(on_click, |button, on_click| {
                button.cursor_pointer().on_click(on_click)
            });
        pressable(button, move |button, hover, press| {
            // As the kit's: GPUI cannot scale an element, its ground shrinks instead.
            let inset = px(high * (1. - PRESSED) / 2. * press);
            button
                .child(
                    div()
                        .absolute()
                        .top(inset)
                        .bottom(inset)
                        .left(inset)
                        .right(inset)
                        .rounded(px(14.))
                        .bg(mix(p.acc, p.on_acc, 0.08 * hover)),
                )
                .child(div().relative().child(label))
        })
    }
}
