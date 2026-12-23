//! The light behind what matters most on a page (design §8.1): the accent, brightest above the top of
//! its card and gone two thirds of the way down. GPUI fills with straight gradients only: it is a small
//! image, stretched. It waits to be in the kit.

use std::sync::Arc;

use gpui_design_system::palette;
use gpui_kit::*;

/// The image's size: smooth as it is, it is stretched without a trace.
const WIDE: u32 = 192;
const HIGH: u32 = 80;

/// How far the light reaches, in widths and heights of the card, where its middle is, and where in
/// that it is gone.
const REACH: (f32, f32) = (1.2, 1.3);
const MIDDLE: (f32, f32) = (0.5, -0.2);
const GONE: f32 = 0.62;

/// How strong the light is at a place of the card, across and down from 0 to 1.
fn strength(x: f32, y: f32) -> f32 {
    let (dx, dy) = ((x - MIDDLE.0) / REACH.0, (y - MIDDLE.1) / REACH.1);
    (1. - dx.hypot(dy) / GONE).max(0.)
}

fn image(ink: Rgba) -> RenderImage {
    let at = |n: u32, of: u32| (n as f32 + 0.5) / of as f32;
    let byte = |share: f32| (share.clamp(0., 1.) * 255.).round() as u8;
    let buffer = image::RgbaImage::from_fn(WIDE, HIGH, |x, y| {
        let light = strength(at(x, WIDE), at(y, HIGH)) * ink.a;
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
    let p = palette(cx);
    // Less of it on a light page, where it would be a stain.
    let share = if p.bg.l < 0.5 { 0.22 } else { 0.14 };
    let ink = p.acc.opacity(share).to_rgb();
    let drawn = window.use_keyed_state(id, cx, |_, _| Drawn {
        ink,
        image: Arc::new(image(ink)),
    });
    let shown = drawn.update(cx, |drawn, cx| {
        if drawn.ink != ink {
            let old = std::mem::replace(&mut drawn.image, Arc::new(image(ink)));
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
    use super::strength;

    #[test]
    fn the_light_comes_from_above_and_is_gone_before_the_bottom() {
        assert!(strength(0.5, 0.) > strength(0.5, 0.3));
        assert!(strength(0.5, 0.) > strength(0., 0.));
        assert_eq!(strength(0.2, 0.1), strength(0.8, 0.1));
        assert_eq!(strength(0.5, 0.7), 0.);
    }
}
