//! A bar of a few choices, one of them taken: the levels of the pieces. The kit's `Segmented` takes
//! three at most, and is small; this one waits to be in it. Its choices go on a second line where the
//! first has no room.

use std::rc::Rc;

use gpui_design_system::color::mix;
use gpui_design_system::{Type as _, palette, selectable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::{Display as _, Face};

type OnChoose = Rc<dyn Fn(usize, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct ChoiceBar {
    id: SharedString,
    label: SharedString,
    choices: Vec<(SharedString, SharedString)>,
    chosen: usize,
    tight: bool,
    on_choose: OnChoose,
}

impl ChoiceBar {
    /// `label` says what it chooses. `on_choose` gets the place of the one clicked, when it is not the
    /// `chosen` one.
    pub fn new(
        id: impl Into<SharedString>,
        label: impl Into<SharedString>,
        chosen: usize,
        on_choose: impl Fn(usize, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            choices: Vec::new(),
            chosen,
            tight: false,
            on_choose: Rc::new(on_choose),
        }
    }

    /// One more choice, whose id is `key`.
    pub fn choice(mut self, key: impl Into<SharedString>, words: impl Into<SharedString>) -> Self {
        self.choices.push((key.into(), words.into()));
        self
    }

    /// Smaller, where there is less room.
    pub fn tight(mut self, tight: bool) -> Self {
        self.tight = tight;
        self
    }
}

impl RenderOnce for ChoiceBar {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        // The page's own ground on a light page, a lighter one than the bar's on a dark one.
        let ground = match p.bg.l < 0.5 {
            true => mix(p.bg, p.text, 0.21),
            false => p.bg,
        };
        let (pad, size) = if self.tight { (10., 13.5) } else { (13., 14.) };
        let (chosen, on_choose) = (self.chosen, self.on_choose);
        let choices = self
            .choices
            .into_iter()
            .enumerate()
            .map(|(at, (key, words))| {
                let on_choose = on_choose.clone();
                let choice = div()
                    .id(key)
                    .aria_label(words.clone())
                    .aria_selected(at == chosen)
                    .flex_none()
                    .flex()
                    .items_center()
                    .h(px(32.))
                    .px(px(pad))
                    .rounded(px(9.))
                    .face(Face(size, 20.))
                    .medium()
                    .whitespace_nowrap()
                    .child(words)
                    .when(at != chosen, |choice| {
                        choice
                            .cursor_pointer()
                            .on_click(move |_, window, cx| on_choose(at, window, cx))
                    });
                selectable(choice, at == chosen, move |choice, hover, chosen| {
                    choice
                        .text_color(mix(p.mute, p.text, hover.max(chosen)))
                        .bg(ground.opacity(chosen))
                })
            });
        // As wide as its choices, not as its column.
        div().w_full().flex().child(
            div()
                .id(self.id)
                .aria_label(self.label)
                .min_w_0()
                .flex()
                .flex_wrap()
                .gap(px(2.))
                .p(px(3.))
                .rounded(px(12.))
                .bg(p.card2)
                .children(choices)
                .test_support(),
        )
    }
}
