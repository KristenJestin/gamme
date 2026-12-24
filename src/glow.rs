//! The light behind what matters most on a page (design §8.1): the accent, brightest above the top of
//! its card and gone two thirds of the way down. GPUI fills with straight gradients only: it is a small
//! image, stretched. Of two cards side by side, it comes from the corner of the one to take first. It
//! waits to be in the kit.

use std::sync::Arc;

use gpui_design_system::palette;
use gpui_kit::*;

/// The image's size: smooth as it is, it is stretched without a trace.
const WIDE: u32 = 192;
const HIGH: u32 = 80;

/// Where a light comes from.
#[derive(Clone, Copy)]
struct Light {
    /// How far it reaches, in widths and heights of the card.
    reach: (f32, f32),
    /// Where its middle is.
    middle: (f32, f32),
    /// Where in its reach it is gone.
    gone: f32,
}

const ABOVE: Light = Light {
    reach: (1.2, 1.3),
    middle: (0.5, -0.2),
    gone: 0.62,
};

const CORNER: Light = Light {
    reach: (1.3, 1.2),
    middle: (0., 0.),
    gone: 0.65,
};

const AROUND: Light = Light {
    reach: (1., 1.),
    middle: (0.5, 0.5),
    gone: 0.5,
};

/// How strong the light is at a place of the card, across and down from 0 to 1.
fn strength(light: Light, x: f32, y: f32) -> f32 {
    let (dx, dy) = (
        (x - light.middle.0) / light.reach.0,
        (y - light.middle.1) / light.reach.1,
    );
    (1. - dx.hypot(dy) / light.gone).max(0.)
}

fn image(light: Light, ink: Rgba) -> RenderImage {
    let at = |n: u32, of: u32| (n as f32 + 0.5) / of as f32;
    let byte = |share: f32| (share.clamp(0., 1.) * 255.).round() as u8;
    let buffer = image::RgbaImage::from_fn(WIDE, HIGH, |x, y| {
        let light = strength(light, at(x, WIDE), at(y, HIGH)) * ink.a;
        // BGRA, not premultiplied, as GPUI's images are.
        image::Rgba([byte(ink.b), byte(ink.g), byte(ink.r), byte(light)])
    });
    RenderImage::new(vec![image::Frame::new(buffer)])
}

/// The light, drawn for one ink.
struct Drawn {
    ink: Rgba,
    image: Arc<RenderImage>,
}

/// The light, over the whole of its parent, whose corners are rounded by `corner`. `id` keeps it from
/// one frame to the next.
pub fn glow(
    id: &'static str,
    corner: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    lit(ABOVE, id, corner, window, cx)
}

/// The same, from the top left corner.
pub fn corner_glow(
    id: &'static str,
    corner: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    lit(CORNER, id, corner, window, cx)
}

/// The same, round its middle and gone before its sides.
pub fn round_glow(id: &'static str, window: &mut Window, cx: &mut App) -> impl IntoElement + use<> {
    lit(AROUND, id, px(0.), window, cx)
}

fn lit(
    light: Light,
    id: &'static str,
    corner: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let p = palette(cx);
    // Less of it on a light page, where it would be a stain.
    let share = if p.bg.l < 0.5 { 0.22 } else { 0.14 };
    let ink = p.acc.opacity(share).to_rgb();
    let drawn = window.use_keyed_state(id, cx, |_, _| Drawn {
        ink,
        image: Arc::new(image(light, ink)),
    });
    let shown = drawn.update(cx, |drawn, cx| {
        if drawn.ink != ink {
            let old = std::mem::replace(&mut drawn.image, Arc::new(image(light, ink)));
            drawn.ink = ink;
            cx.defer(move |cx| cx.drop_image(old, None));
        }
        drawn.image.clone()
    });
    img(shown)
        .absolute()
        .inset_0()
        .size_full()
        .object_fit(ObjectFit::Fill)
        .rounded(corner)
}

#[cfg(test)]
mod tests {
    use super::{ABOVE, AROUND, CORNER, strength};

    #[test]
    fn the_light_comes_from_above_and_is_gone_before_the_bottom() {
        let at = |x, y| strength(ABOVE, x, y);
        assert!(at(0.5, 0.) > at(0.5, 0.3));
        assert!(at(0.5, 0.) > at(0., 0.));
        assert_eq!(at(0.2, 0.1), at(0.8, 0.1));
        assert_eq!(at(0.5, 0.7), 0.);
    }

    #[test]
    fn the_light_of_a_corner_is_gone_before_the_other_sides() {
        let at = |x, y| strength(CORNER, x, y);
        assert!(at(0., 0.) > at(0.3, 0.) && at(0., 0.) > at(0., 0.3));
        assert_eq!((at(0.9, 0.), at(0., 0.8)), (0., 0.));
    }

    #[test]
    fn the_light_round_a_star_is_gone_at_its_sides() {
        let at = |x, y| strength(AROUND, x, y);
        assert_eq!(at(0.5, 0.5), 1.);
        assert!(at(0.5, 0.25) > 0.4 && at(0.25, 0.5) > 0.4);
        assert_eq!((at(0., 0.5), at(0.5, 1.), at(0., 0.)), (0., 0., 0.));
    }
}
