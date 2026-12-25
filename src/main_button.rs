//! The large main button (design §8.1): what to do now, one a page at most, and those beside it in
//! its row, which have its size and none of its colour. The kit's buttons are 30 px high, whatever
//! they do; these wait to be in it.

use gpui_design_system::color::mix;
use gpui_design_system::motion::{HOVER, PRESSED};
use gpui_design_system::{Icon, Type as _, fade, icon, palette, pressable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::Air;

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct MainButton {
    id: SharedString,
    label: SharedString,
    leading: Option<Icon>,
    beside: bool,
    disabled: bool,
    on_click: Option<OnClick>,
}

impl MainButton {
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            leading: None,
            beside: false,
            disabled: false,
            on_click: None,
        }
    }

    /// Another thing to do, in the row of the main one: as large, with an edge and no fill.
    pub fn beside(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            beside: true,
            ..Self::new(id, label)
        }
    }

    /// A sign before its words. The main one is then wide, however short they are.
    pub fn leading(mut self, glyph: Icon) -> Self {
        self.leading = Some(glyph);
        self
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
        let (label, beside, leading) = (self.label.clone(), self.beside, self.leading);
        let ink = if beside { p.text } else { p.on_acc };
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
            .text_color(ink)
            .when(leading.is_some() && !beside, |button| {
                button.min_w(px(180.))
            })
            .opacity(0.35 + 0.65 * enabled)
            .when_some(on_click, |button, on_click| {
                button.cursor_pointer().on_click(on_click)
            });
        pressable(button, move |button, hover, press| {
            // As the kit's: GPUI cannot scale an element, its ground shrinks instead.
            let inset = px(high * (1. - PRESSED) / 2. * press);
            let ground = div()
                .absolute()
                .top(inset)
                .bottom(inset)
                .left(inset)
                .right(inset)
                .rounded(px(14.));
            button
                .child(match beside {
                    // As the kit's secondary button.
                    true => ground
                        .bg(p.hover.opacity(hover))
                        .border_1()
                        .border_color(mix(p.line2, p.focus_line, hover)),
                    false => ground.bg(mix(p.acc, p.on_acc, 0.08 * hover)),
                })
                .child(
                    div()
                        .relative()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .children(leading.map(|glyph| icon(glyph).size(px(18.)).text_color(ink)))
                        .child(label),
                )
        })
    }
}

#[cfg(test)]
pub mod testing {
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{VisualTestContext, px, size};

    use crate::doc_page::testing::SIZES;

    /// The buttons `ids` are as high as the first of them, the main one, in a window of every size.
    pub fn one_height(cx: &mut VisualTestContext, ids: &[&'static str]) {
        for (width, height) in SIZES {
            cx.simulate_resize(size(px(width), px(height)));
            cx.run_until_parked();
            let high = |cx: &mut VisualTestContext, id: &'static str| {
                cx.update(|window, _| window.find(id).bounds().size.height)
            };
            let main = high(cx, ids[0]);
            for &id in ids {
                assert_eq!(high(cx, id), main, "{id} in {width} by {height}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Context, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, Window, div,
    };

    use super::MainButton;
    use crate::theme;

    struct Row;

    impl Render for Row {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .items_center()
                .child(MainButton::new("main", "Play it again"))
                .child(MainButton::beside("beside", "Play it again"))
        }
    }

    /// The same words take the same room: the height and the text are the same.
    #[gpui_kit::test]
    fn a_button_beside_the_main_one_has_its_size(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let (_, cx) = cx.add_window_view(|_, _| Row);
        cx.run_until_parked();
        let [main, beside] =
            ["main", "beside"].map(|id| cx.update(|window, _| window.find(id).bounds().size));
        assert_eq!(beside, main);
    }
}
