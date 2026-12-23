//! What the game counts and wins, as it is drawn (README, "Brand"): the figures of a run, its stars,
//! the boxes of the clean runs and the dots of the warm-up's notes. They are in the kit's typeface,
//! plain shapes and its icons, like the rest; only their sizes are the game's.

use gpui_design_system::{Icon, Type as _, icon, palette};
use gpui_kit::{
    AnyElement, App, Div, Hsla, IntoElement, ParentElement as _, SharedString, Styled as _, div, px,
};

use crate::{icons, stars};

/// How high the line of a figure is, in pixels.
pub const TALL: f32 = 24.;

/// The size of a figure's text, in pixels.
const SIZE: f32 = 16.;

/// The size of a run's star, in pixels.
const STAR: f32 = 20.;

/// A figure of the run (its score, combo or accuracy), in `ink`.
pub fn figure(text: &str, ink: Hsla) -> Div {
    figure_of(text, ink, 1.)
}

/// The same, twice as large.
pub fn large_figure(text: &str, ink: Hsla) -> Div {
    figure_of(text, ink, 2.)
}

fn figure_of(text: &str, ink: Hsla, times: f32) -> Div {
    div()
        .ui_text()
        .semibold()
        .text_size(px(SIZE * times))
        .line_height(px(TALL * times))
        .whitespace_nowrap()
        .text_color(ink)
        .child(SharedString::from(text.to_owned()))
}

/// The stars of a run, as many as the most, the first `earned` filled.
pub fn stars(earned: u8, cx: &App) -> Vec<AnyElement> {
    stars_of(earned, STAR, cx)
}

/// The same, `size` pixels wide.
pub fn stars_of(earned: u8, size: f32, cx: &App) -> Vec<AnyElement> {
    let p = palette(cx);
    (0..stars::MOST)
        .map(|at| {
            let (star, ink) = match at < earned {
                true => (icons::STAR_FILL, p.acc),
                false => (icons::STAR, p.faint),
            };
            icon(star)
                .flex_none()
                .size(px(size))
                .text_color(ink)
                .into_any_element()
        })
        .collect()
}

/// A dot for a note: filled with `ink`, or its outline.
pub fn dot(ink: Hsla, filled: bool) -> Div {
    let dot = div().flex_none().size(px(12.)).rounded_full();
    match filled {
        true => dot.bg(ink),
        false => dot.border_2().border_color(ink),
    }
}

/// One of the boxes of the clean runs in a row (`rail.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunBox {
    Empty,
    /// A clean run.
    Clean,
    /// Emptied by a fault.
    Lost,
}

/// A box of the clean runs, with its mark.
pub fn run_box(state: RunBox, cx: &App) -> impl IntoElement {
    let p = palette(cx);
    let (edge, ground, mark) = match state {
        RunBox::Empty => (p.line2, p.field, None),
        RunBox::Clean => (p.ok, p.ok, Some((Icon::Check, p.bg))),
        RunBox::Lost => (p.fail, p.fail_bg, Some((Icon::Close, p.fail))),
    };
    div()
        .flex_none()
        .w(px(64.))
        .h(px(36.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(10.))
        .border_2()
        .border_color(edge)
        .bg(ground)
        .children(mark.map(|(mark, ink)| icon(mark).size(px(18.)).text_color(ink)))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use gpui_kit::{Styled as _, hsla, px};

    use super::{SIZE, TALL, figure, large_figure};

    #[test]
    fn the_figures_are_in_the_kit_s_typeface() {
        let ink = hsla(0., 0., 1., 1.);
        for (mut figure, times) in [
            (figure("1\u{202f}240", ink), 1.),
            (large_figure("3 of 8", ink), 2.),
        ] {
            let text = &figure.style().text;
            assert_eq!(text.font_family.as_deref(), Some("Geist"));
            assert_eq!(text.font_size, Some(px(SIZE * times).into()));
            assert_eq!(text.line_height, Some(px(TALL * times).into()));
        }
    }
}
