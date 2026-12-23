//! The pages of a score as images: rasterized once per size, zoom and ink, never per frame
//! (about 100 ms for three pages). Off the main thread: the view puts the result in place.

use std::sync::Arc;

use gpui_kit::{RenderImage, Rgba};
use resvg::{tiny_skia, usvg};

use crate::score::Score;

/// The most an image is high, in pixels: what most graphics cards take. Nothing is drawn of an image
/// higher than its card takes.
const HIGHEST: f32 = 16_384.;

/// The most an image weighs, in bytes. A page of a published piece weighs less than half of it at
/// its widest, on a screen that draws at twice the size.
const HEAVIEST: f32 = 128. * 1024. * 1024.;

/// `pages` of `score`, `width` device pixels wide, each on a thread of its own, drawn in `ink` on
/// nothing: the page under it shows through, and the score takes the theme's colours.
pub fn pages(score: &Score, pages: &[usize], width: u32, ink: Rgba) -> Vec<Arc<RenderImage>> {
    std::thread::scope(|scope| {
        let pages: Vec<_> = pages
            .iter()
            .map(|&at| &score.pages()[at])
            .map(|tree| scope.spawn(move || page(tree, width, ink)))
            .collect();
        pages
            .into_iter()
            .map(|page| Arc::new(page.join().expect("a page rasterizes")))
            .collect()
    })
}

/// The width and the height of the image of a page of `size`, `width` device pixels wide: less for a
/// page so tall that its image would be too large, which is then drawn larger than it is.
fn image_size(size: (f32, f32), width: u32) -> (u32, u32) {
    let shape = size.1 / size.0;
    let most = (HIGHEST / shape).min((HEAVIEST / 4. / shape).sqrt());
    let width = width.min(most as u32).max(1);
    let height = (width as f32 * shape).ceil() as u32;
    (width, height.max(1))
}

/// What the image of a page of `size` weighs, `width` device pixels wide, in bytes.
pub fn weight(size: (f32, f32), width: u32) -> usize {
    let (width, height) = image_size(size, width);
    width as usize * height as usize * 4
}

/// One page, `width` device pixels wide.
pub fn page(tree: &usvg::Tree, width: u32, ink: Rgba) -> RenderImage {
    let size = (tree.size().width(), tree.size().height());
    let (width, height) = image_size(size, width);
    let scale = width as f32 / size.0;
    let mut pixmap = tiny_skia::Pixmap::new(width, height).expect("a page has a size");
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    inked(pixmap, ink)
}

/// What `pixmap` covers, in `ink`.
fn inked(pixmap: tiny_skia::Pixmap, ink: Rgba) -> RenderImage {
    let (width, height) = (pixmap.width(), pixmap.height());
    // Verovio draws in one colour: what it covered is the ink, at that coverage. GPUI's images
    // are BGRA, not premultiplied.
    let [b, g, r] = [ink.b, ink.g, ink.r].map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
    let mut data = pixmap.take();
    for pixel in data.as_chunks_mut::<4>().0 {
        let coverage = f32::from(pixel[3]) * ink.a.clamp(0., 1.);
        *pixel = [b, g, r, coverage.round() as u8];
    }
    let buffer = image::RgbaImage::from_raw(width, height, data).expect("the pixmap fits");
    RenderImage::new(vec![image::Frame::new(buffer)])
}

/// `strips` of a page, areas as high as each other in its units (left, top, width, height), put side
/// by side in one image, `scale` device pixels for a unit. None when there is nothing to draw.
pub fn strips(
    tree: &usvg::Tree,
    strips: &[[f32; 4]],
    scale: f32,
    ink: Rgba,
) -> Option<RenderImage> {
    let device = |units: f32| ((units * scale).round() as u32).min(HIGHEST as u32);
    let wide: u32 = strips.iter().map(|[_, _, wide, _]| device(*wide)).sum();
    let high = device(strips.first()?[3]);
    let mut whole = tiny_skia::Pixmap::new(wide, high)?;
    let mut from = 0;
    for [left, top, wide, _] in strips {
        // Drawn apart, for nothing beside it to come with it.
        let mut strip = tiny_skia::Pixmap::new(device(*wide), high)?;
        let place = tiny_skia::Transform::from_scale(scale, scale)
            .post_translate((-left * scale).round(), (-top * scale).round());
        resvg::render(tree, place, &mut strip.as_mut());
        let paint = tiny_skia::PixmapPaint::default();
        let still = tiny_skia::Transform::identity();
        whole.draw_pixmap(from as i32, 0, strip.as_ref(), &paint, still, None);
        from += strip.width();
    }
    Some(inked(whole, ink))
}

/// The part of `page` (an image of [`page`]) that `area` covers, in its pixels: left, top, width and
/// height, drawn in `ink`. None when nothing of it is on the page.
pub fn part(page: &RenderImage, area: [f32; 4], ink: Rgba) -> Option<(RenderImage, [f32; 4])> {
    let size = page.size(0);
    let (wide, high) = (size.width.0 as usize, size.height.0 as usize);
    let [left, top, w, h] = area;
    let from = |at: f32| at.floor().max(0.) as usize;
    let to = |at: f32, most: usize| (at.ceil().max(0.) as usize).min(most);
    let (left, right) = (from(left), to(left + w, wide));
    let (top, bottom) = (from(top), to(top + h, high));
    if left >= right || top >= bottom {
        return None;
    }
    let bytes = page.as_bytes(0)?;
    let [b, g, r] = [ink.b, ink.g, ink.r].map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
    let data: Vec<u8> = (top..bottom)
        .flat_map(|y| (left..right).map(move |x| (y * wide + x) * 4 + 3))
        .flat_map(|alpha| [b, g, r, bytes.get(alpha).copied().unwrap_or(0)])
        .collect();
    let (w, h) = (right - left, bottom - top);
    let buffer = image::RgbaImage::from_raw(w as u32, h as u32, data)?;
    let place = [left as f32, top as f32, w as f32, h as f32];
    Some((RenderImage::new(vec![image::Frame::new(buffer)]), place))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="20">
<rect x="0" y="0" width="5" height="20" fill="black"/>
</svg>"#;

    #[test]
    fn a_page_is_drawn_in_the_ink_at_its_width_and_shape() {
        let tree = usvg::Tree::from_str(SQUARE, &usvg::Options::default()).unwrap();
        let ink = Rgba {
            r: 1.,
            g: 0.5,
            b: 0.,
            a: 1.,
        };
        let image = page(&tree, 40, ink);
        let size = image.size(0);
        assert_eq!((size.width.0, size.height.0), (40, 80));
        let bytes = image.as_bytes(0).unwrap();
        let at = |x: usize, y: usize| &bytes[(y * 40 + x) * 4..][..4];
        // BGRA: the ink where the rectangle is, nothing where it is not.
        assert_eq!(at(5, 40), [0, 128, 255, 255]);
        assert_eq!(at(30, 40)[3], 0);
    }

    #[test]
    fn strips_of_a_page_are_put_side_by_side() {
        let tree = usvg::Tree::from_str(SQUARE, &usvg::Options::default()).unwrap();
        let ink = Rgba {
            a: 1.,
            ..Rgba::default()
        };
        // The rectangle is the left half of the page: a bit of nothing, then its edge.
        let of = [[6., 4., 2., 5.], [4., 4., 2., 5.]];
        let image = strips(&tree, &of, 2., ink).unwrap();
        let size = image.size(0);
        assert_eq!((size.width.0, size.height.0), (8, 10));
        let row: Vec<u8> = image.as_bytes(0).unwrap()[..8 * 4]
            .iter()
            .skip(3)
            .step_by(4)
            .copied()
            .collect();
        assert_eq!(row, [0, 0, 0, 0, 255, 255, 0, 0]);
        assert!(strips(&tree, &[], 2., ink).is_none());
    }

    #[test]
    fn a_page_too_tall_for_an_image_is_drawn_smaller() {
        let tall = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="1000"/>"#;
        let tree = usvg::Tree::from_str(tall, &usvg::Options::default()).unwrap();
        let ink = Rgba::default();
        let size = page(&tree, 400, ink).size(0);
        let (wide, high) = (size.width.0, size.height.0);
        assert!(high <= 16_384, "{wide} by {high}");
        assert!((high - 100 * wide).abs() <= 1, "{wide} by {high}");
    }

    #[test]
    fn a_page_too_heavy_for_an_image_is_drawn_smaller() {
        let weight = weight((10., 40.), 4_000);
        assert!(weight <= 128 << 20, "{} MiB", weight >> 20);
        assert!(weight > 120 << 20, "{} MiB", weight >> 20);
    }

    #[test]
    fn a_part_of_a_page_is_what_is_there_in_another_ink() {
        let tree = usvg::Tree::from_str(SQUARE, &usvg::Options::default()).unwrap();
        let ink = |r, b| Rgba { r, g: 0., b, a: 1. };
        let page = page(&tree, 40, ink(1., 0.));
        // Across the edge of the rectangle, at 20: half of it is ink.
        let (part, place) = part(&page, [18.2, 10., 3.6, 2.], ink(0., 1.)).unwrap();
        assert_eq!(place, [18., 10., 4., 2.]);
        let bytes = part.as_bytes(0).unwrap();
        assert_eq!(bytes[..4], [255, 0, 0, 255]);
        assert_eq!(bytes[3 * 4 + 3], 0);
        // Cut at the page's edges, and nothing off it.
        let (_, place) = super::part(&page, [-5., 78., 10., 10.], ink(0., 1.)).unwrap();
        assert_eq!(place, [0., 78., 5., 2.]);
        assert!(super::part(&page, [50., 0., 5., 5.], ink(0., 1.)).is_none());
    }
}
