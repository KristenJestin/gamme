//! What the game wins, as it is drawn (README, "Brand"): the stars of a run and of a piece. They are
//! the kit's icons, like the rest; only their sizes are the game's.

use gpui_design_system::{icon, palette};
use gpui_kit::{AnyElement, App, IntoElement as _, Styled as _, px};

use crate::{icons, stars};

/// The stars of a run, as many as the most, the first `earned` filled, `size` pixels wide.
pub fn stars_of(earned: u8, size: f32, cx: &App) -> Vec<AnyElement> {
    let p = palette(cx);
    (0..stars::MOST)
        .map(|at| {
            let (star, ink) = match at < earned {
                true => (icons::STAR_FILL, p.acc),
                // Still to win: there, and no more.
                false => (icons::STAR, p.line2),
            };
            icon(star)
                .flex_none()
                .size(px(size))
                .text_color(ink)
                .into_any_element()
        })
        .collect()
}
