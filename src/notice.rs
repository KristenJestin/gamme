//! A plain notice: an icon, a few words in bold, what they mean, and what can be done about it. It
//! waits to be in the kit.

use gpui_design_system::{Button, Icon, Type as _, icon, palette};
use gpui_kit::*;

use crate::display::{self, Display as _, surface};

#[derive(IntoElement)]
pub struct Notice {
    id: SharedString,
    glyph: Icon,
    title: SharedString,
    words: SharedString,
    action: Option<Button>,
}

impl Notice {
    pub fn new(
        id: impl Into<SharedString>,
        glyph: Icon,
        title: impl Into<SharedString>,
        words: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            glyph,
            title: title.into(),
            words: words.into(),
            action: None,
        }
    }

    /// Its button, which goes under the words where there is no room beside them.
    pub fn action(mut self, action: Button) -> Self {
        self.action = Some(action);
        self
    }
}

impl RenderOnce for Notice {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        div()
            .id(self.id)
            .aria_label(self.title.clone())
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(18.))
            .px(px(22.))
            .py(px(18.))
            .rounded(px(16.))
            .bg(surface(&p))
            .border_1()
            .border_color(p.line)
            .face(display::BODY)
            .text_color(p.text)
            .child(icon(self.glyph).size(px(28.)).text_color(p.wait))
            .child(
                div()
                    .flex_1()
                    .min_w(px(220.))
                    .flex()
                    .flex_col()
                    .child(div().semibold().child(self.title))
                    .child(div().text_color(p.mute).child(self.words)),
            )
            .children(self.action)
            .test_support()
    }
}
