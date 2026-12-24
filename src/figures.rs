//! What the game counts and wins, as it is drawn (README, "Brand"): the figures of a run and its
//! stars. They are in the kit's typeface and its icons, like the rest; only their sizes are the game's.

use gpui_design_system::{Type as _, icon, palette};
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
    div()
        .ui_text()
        .semibold()
        .text_size(px(SIZE))
        .line_height(px(TALL))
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

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use gpui_kit::{Styled as _, hsla, px};

    use super::{SIZE, TALL, figure};

    #[test]
    fn the_figures_are_in_the_kit_s_typeface() {
        let ink = hsla(0., 0., 1., 1.);
        let mut figure = figure("1\u{202f}240", ink);
        let text = &figure.style().text;
        assert_eq!(text.font_family.as_deref(), Some("Geist"));
        assert_eq!(text.font_size, Some(px(SIZE).into()));
        assert_eq!(text.line_height, Some(px(TALL).into()));
    }
}
