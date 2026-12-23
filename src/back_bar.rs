//! The top of a page opened from another (design §8.1): the way back on the left, and on the right
//! whether a piano is connected, where the home screen says it (`top_bar.rs`). It waits to be in the
//! kit.

use gpui_design_system::{Button, Icon};
use gpui_kit::*;

use crate::display::Air;
use crate::piano_here;
use crate::shelf_view::is_narrow;

type Handler = Box<dyn Fn(&mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct BackBar {
    id: SharedString,
    label: SharedString,
    on_back: Option<Handler>,
    on_piano: Option<Handler>,
}

impl BackBar {
    /// `label` is the page it goes back to; the button is `id`.
    pub fn new(id: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            on_back: None,
            on_piano: None,
        }
    }

    pub fn on_back(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_back = Some(Box::new(f));
        self
    }

    /// A click on what is said of the piano.
    pub fn on_piano(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_piano = Some(Box::new(f));
        self
    }
}

impl RenderOnce for BackBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (on_back, on_piano) = (self.on_back, self.on_piano);
        let mut back = Button::quiet(self.id, self.label)
            .leading(Icon::Previous)
            .tooltip("Go back (Escape)");
        if let Some(on_back) = on_back {
            back = back.on_click(move |_, window, cx| on_back(window, cx));
        }
        let piano = move |window: &mut Window, cx: &mut App| {
            if let Some(on_piano) = &on_piano {
                on_piano(window, cx);
            }
        };
        div()
            .flex_none()
            .w_full()
            .h(px(Air::of(window).pick([52., 64., 64., 64.])))
            .px(px(28.))
            .flex()
            .items_center()
            .justify_between()
            .child(div().ml(px(-8.)).child(back))
            .children(piano_here::chip(is_narrow(window), piano, cx))
    }
}
