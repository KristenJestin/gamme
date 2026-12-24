//! What the game wins, as it is drawn (README, "Brand"): the stars of a run and of a piece. They are
//! the kit's icons, like the rest; only their sizes are the game's.

use gpui_design_system::{Icon, icon, palette};
use gpui_kit::{AnyElement, App, IntoElement as _, ParentElement as _, Styled as _, div, px};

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

/// What stands for each of the `most` stars of a reward: a star for one `earned`, a lock for one still
/// to win. An empty star, that large, would look like a rating to give.
fn marks(earned: u8, most: u8) -> Vec<Icon> {
    (0..most)
        .map(|at| match at < earned {
            true => icons::STAR_FILL,
            false if most == 0 => icons::LOCK,
            false => icons::STAR,
        })
        .collect()
}

/// The stars as the player's reward, large, each `size` pixels wide: those `earned`, then a lock for
/// each one still to win, up to `most`.
pub fn reward(earned: u8, most: u8, size: f32, cx: &App) -> Vec<AnyElement> {
    let p = palette(cx);
    let drawn = |mark: Icon| match mark == icons::STAR_FILL {
        true => icon(mark)
            .flex_none()
            .size(px(size))
            .text_color(p.acc)
            .into_any_element(),
        false => div()
            .flex_none()
            .size(px(size))
            .rounded_full()
            .bg(p.card2)
            .flex()
            .items_center()
            .justify_center()
            .child(
                icon(mark)
                    .size(px((size * 0.42).round()))
                    .text_color(p.mute),
            )
            .into_any_element(),
    };
    marks(earned, most).into_iter().map(drawn).collect()
}

#[cfg(test)]
mod tests {
    use super::marks;
    use crate::icons::{LOCK, STAR_FILL};

    #[test]
    fn a_star_still_to_win_is_a_lock_and_never_an_empty_star() {
        assert_eq!(marks(0, 3), [LOCK, LOCK, LOCK]);
        assert_eq!(marks(1, 3), [STAR_FILL, LOCK, LOCK]);
        assert_eq!(marks(2, 2), [STAR_FILL, STAR_FILL]);
    }
}
