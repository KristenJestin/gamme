//! The top of a page (design §8.1): the mark and Gamme's name on the left, then what the page gives,
//! small and on the right: whether a piano is connected, the ways to the other pages. A page one goes
//! back from has the way back in the mark's place.

use std::sync::Arc;

use gpui_design_system::{Button, Type as _, palette};
use gpui_kit::*;
use resvg::{tiny_skia, usvg};

use crate::display::Air;

/// The mark, as `tools/brand.py` writes it: its note in the text's ink, its key in the accent.
const MARK: &str = include_str!("../assets/brand/mark-accent.svg");

/// Its size, three pixels for each of its own.
const WIDE: f32 = 21.;
const HIGH: f32 = 24.;

/// The mark, `scale` device pixels for a pixel, its note in `ink`.
fn mark(ink: Rgba, scale: f32) -> RenderImage {
    let [r, g, b] = [ink.r, ink.g, ink.b].map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
    let svg = MARK.replace("currentColor", &format!("#{r:02x}{g:02x}{b:02x}"));
    let tree = usvg::Tree::from_str(&svg, &usvg::Options::default()).expect("the mark is an SVG");
    let (wide, high) = (
        (WIDE * scale).round().max(1.) as u32,
        (HIGH * scale).round().max(1.) as u32,
    );
    let mut pixmap = tiny_skia::Pixmap::new(wide, high).expect("the mark has a size");
    let size = tree.size();
    let fit =
        tiny_skia::Transform::from_scale(wide as f32 / size.width(), high as f32 / size.height());
    resvg::render(&tree, fit, &mut pixmap.as_mut());
    let mut data = Vec::with_capacity(pixmap.data().len());
    for pixel in pixmap.pixels() {
        // GPUI's images are BGRA, not premultiplied.
        let colour = pixel.demultiply();
        data.extend([colour.blue(), colour.green(), colour.red(), colour.alpha()]);
    }
    let buffer = image::RgbaImage::from_raw(wide, high, data).expect("the pixmap fits");
    RenderImage::new(vec![image::Frame::new(buffer)])
}

/// The mark, drawn for one ink and one screen.
struct Drawn {
    of: (Rgba, f32),
    image: Arc<RenderImage>,
}

#[derive(Default, IntoElement)]
pub struct TopBar {
    back: Option<Button>,
    children: Vec<AnyElement>,
}

impl TopBar {
    /// The way back, on the left.
    pub fn back(mut self, back: Button) -> Self {
        self.back = Some(back);
        self
    }
}

impl ParentElement for TopBar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for TopBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let high = Air::of(window).pick([52., 64., 64., 64.]);
        let bar = div()
            .id("top-bar")
            .flex_none()
            .w_full()
            .h(px(high))
            .px(px(28.))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_color(p.text);
        if let Some(back) = self.back {
            return bar
                // Its words, not its ground, are where the mark is.
                .child(div().flex_none().ml(px(-12.)).child(back))
                .child(div().flex_1())
                .children(self.children)
                .test_support();
        }
        let of = (p.text.to_rgb(), window.scale_factor());
        let drawn = window.use_keyed_state("top-bar-mark", cx, |_, _| Drawn {
            of,
            image: Arc::new(mark(of.0, of.1)),
        });
        let image = drawn.update(cx, |drawn, cx| {
            if drawn.of != of {
                let anew = Arc::new(mark(of.0, of.1));
                let old = std::mem::replace(&mut drawn.image, anew);
                drawn.of = of;
                cx.defer(move |cx| cx.drop_image(old, None));
            }
            drawn.image.clone()
        });
        bar.child(img(image).flex_none().w(px(WIDE)).h(px(HIGH)))
            .child(
                div()
                    .id("top-bar-name")
                    .aria_label("Gamme")
                    .flex_1()
                    .pl(px(4.))
                    .ui_text()
                    .text_size(px(18.))
                    .line_height(px(24.))
                    .semibold()
                    .child("Gamme"),
            )
            .children(self.children)
            .test_support()
    }
}
