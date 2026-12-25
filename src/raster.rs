//! The pages of a score as images: rasterized once per size, zoom and ink, never per frame
//! (about 100 ms for three pages). Off the main thread: the view puts the result in place.

use std::sync::Arc;

use gpui_kit::{RenderImage, Rgba};
use resvg::{tiny_skia, usvg};

use crate::score::Score;
use crate::score_fingers::Shown;

/// The most an image is high, in pixels: many graphics cards take no more, and nothing is drawn of an
/// image higher than its card takes. A page is never as wide.
const PART: usize = 16_384;

/// The most a page is high, in pixels, its parts together.
const HIGHEST: f32 = 16_384.;

/// The most the image of a page weighs, in bytes. A page of a published piece weighs less than half
/// of it at its widest, on a screen that draws at twice the size.
const HEAVIEST: f32 = 128. * 1024. * 1024.;

/// How strong the notes of a quiet staff are drawn.
pub const QUIET: f32 = 0.45;

/// What follows a staff's id in that of its top line, and a note's in that of its head: the ids
/// `score.rs` gives them, all that says what they are once a page is read.
const TOP: &str = "-top-line";
const HEAD: &str = "-head";

/// The image of a page, in parts one under another from its top, each [`PART`] high but the last.
#[derive(Clone)]
pub struct Sheet {
    pub parts: Vec<Arc<RenderImage>>,
}

impl Sheet {
    fn of(image: image::RgbaImage) -> Self {
        if image.height() as usize <= PART {
            return Self {
                parts: vec![Arc::new(rendered(image))],
            };
        }
        let (wide, row) = (image.width(), image.width() as usize * 4);
        let parts = image.as_raw().chunks(row * PART).map(|rows| {
            let high = (rows.len() / row) as u32;
            let part = image::RgbaImage::from_raw(wide, high, rows.to_vec());
            Arc::new(rendered(part.expect("whole rows make an image")))
        });
        Self {
            parts: parts.collect(),
        }
    }

    /// Its width and its height, in pixels.
    pub fn size(&self) -> (usize, usize) {
        let wide = self.parts.first().map_or(0, |part| part.size(0).width.0);
        let high: i32 = self.parts.iter().map(|part| part.size(0).height.0).sum();
        (wide as usize, high as usize)
    }

    /// The bytes of its row `y`, from the top.
    fn row(&self, y: usize) -> Option<&[u8]> {
        let bytes = self.parts.get(y / PART)?.as_bytes(0)?;
        let row = self.size().0 * 4;
        bytes.get(y % PART * row..)?.get(..row)
    }
}

/// `pages` of `score`, `width` device pixels wide, each on a thread of its own, drawn in `ink` on
/// nothing: the page under it shows through, and the score takes the theme's colours. The notes of
/// the staves that are `quiet` (from the top, one for each of the piece; empty for none) are fainter.
/// The `fingers` suggested are drawn with them, in inks of their own.
pub fn pages(
    score: &Score,
    pages: &[usize],
    width: u32,
    ink: Rgba,
    quiet: &[bool],
    fingers: Option<&Shown>,
) -> Vec<Sheet> {
    std::thread::scope(|scope| {
        let pages: Vec<_> = pages
            .iter()
            .map(|&at| {
                scope.spawn(move || {
                    // Read here if it must be, not by who asks.
                    let tree = score.pages()[at].tree();
                    let mut image = quieted(&tree, width, ink, quiet);
                    if let Some(fingers) = fingers {
                        // As wide as the image came out, which may be less than asked.
                        let scale = image.width() as f32 / tree.size().width();
                        fingers.draw(at, scale, &mut image);
                    }
                    Sheet::of(image)
                })
            })
            .collect();
        pages
            .into_iter()
            .map(|page| page.join().expect("a page rasterizes"))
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

/// One page, `width` device pixels wide, all of it as strong, in one image however high.
#[cfg(test)]
pub fn page(page: &crate::score::Page, width: u32, ink: Rgba) -> RenderImage {
    rendered(quieted(&page.tree(), width, ink, &[]))
}

/// One page, `width` device pixels wide, the notes of its `quiet` staves fainter.
fn quieted(tree: &usvg::Tree, width: u32, ink: Rgba, quiet: &[bool]) -> image::RgbaImage {
    let size = (tree.size().width(), tree.size().height());
    let (width, height) = image_size(size, width);
    let scale = width as f32 / size.0;
    let blank = || tiny_skia::Pixmap::new(width, height).expect("a page has a size");
    let place = tiny_skia::Transform::from_scale(scale, scale);
    let mut pixmap = blank();
    if quiet.contains(&true) {
        let mut layers = Layers {
            quiet,
            notes: blank(),
            rest: pixmap,
        };
        layers.draw(tree.root(), place);
        pixmap = layers.rest;
        let paint = tiny_skia::PixmapPaint {
            opacity: QUIET,
            ..tiny_skia::PixmapPaint::default()
        };
        let still = tiny_skia::Transform::identity();
        pixmap.draw_pixmap(0, 0, layers.notes.as_ref(), &paint, still, None);
    } else {
        resvg::render(tree, place, &mut pixmap.as_mut());
    }
    coloured(pixmap, ink)
}

/// A page drawn in two: the notes of its quiet staves, and all the rest.
struct Layers<'a> {
    quiet: &'a [bool],
    notes: tiny_skia::Pixmap,
    rest: tiny_skia::Pixmap,
}

impl Layers<'_> {
    /// Draws what `group` holds, `place` its own transform composed with those above it.
    fn draw(&mut self, group: &usvg::Group, place: tiny_skia::Transform) {
        let count = group.children().iter().filter(|it| is_staff(it)).count();
        // A measure that has not the staves of the piece does not say whose each is: none is faint.
        let known = count == self.quiet.len();
        let mut staff = 0;
        for node in group.children() {
            match node {
                usvg::Node::Group(inner) if is_staff(node) => {
                    if known && self.quiet[staff] {
                        self.draw_quiet(inner, place.pre_concat(inner.transform()));
                    } else {
                        draw(node, place, &mut self.rest);
                    }
                    staff += 1;
                }
                usvg::Node::Group(inner) if holds(node, &|id| id.ends_with(TOP)) => {
                    self.draw(inner, place.pre_concat(inner.transform()));
                }
                _ => draw(node, place, &mut self.rest),
            }
        }
    }

    /// Draws a quiet staff: its lines, then its layers, where what holds a note (a chord, a beam) is
    /// faint as a whole, and the clefs and signatures are not.
    fn draw_quiet(&mut self, staff: &usvg::Group, place: tiny_skia::Transform) {
        let has_note = |node: &usvg::Node| holds(node, &|id| id.ends_with(HEAD));
        for node in staff.children() {
            match node {
                usvg::Node::Group(layer) if has_note(node) => {
                    let place = place.pre_concat(layer.transform());
                    for node in layer.children() {
                        let on = match has_note(node) {
                            true => &mut self.notes,
                            false => &mut self.rest,
                        };
                        draw(node, place, on);
                    }
                }
                _ => draw(node, place, &mut self.rest),
            }
        }
    }
}

/// Whether the id of `node`, or of something in it, is one `wanted`.
fn holds(node: &usvg::Node, wanted: &dyn Fn(&str) -> bool) -> bool {
    wanted(node.id())
        || matches!(node, usvg::Node::Group(group)
            if group.children().iter().any(|below| holds(below, wanted)))
}

fn is_staff(node: &usvg::Node) -> bool {
    let own = |id: &str| id.strip_suffix(TOP) == Some(node.id());
    !node.id().is_empty() && holds(node, &own)
}

/// Draws `node` where the page has it, `place` the transforms above it.
fn draw(node: &usvg::Node, place: tiny_skia::Transform, on: &mut tiny_skia::Pixmap) {
    // resvg draws no line of its own that is level or upright: a staff's, a barline.
    if let usvg::Node::Path(path) = node {
        return draw_path(path, place, on);
    }
    // It moves the corner of a node's box to the origin: moved back, whatever that box is worth.
    if let Some(corner) = node.abs_layer_bounding_box() {
        let place = place.pre_translate(corner.x(), corner.y());
        resvg::render_node(node, place, &mut on.as_mut());
    }
}

/// Draws what `path` covers: its colours do not count ([`coloured`]).
fn draw_path(path: &usvg::Path, place: tiny_skia::Transform, on: &mut tiny_skia::Pixmap) {
    if !path.is_visible() {
        return;
    }
    let paint = |opacity: usvg::Opacity| {
        let mut paint = tiny_skia::Paint::default();
        paint.set_color_rgba8(0, 0, 0, opacity.to_u8());
        paint.anti_alias = path.rendering_mode().use_shape_antialiasing();
        paint
    };
    let bounds = path.data().bounds();
    if let Some(fill) = path.fill()
        && bounds.width() > 0.
        && bounds.height() > 0.
    {
        let rule = match fill.rule() {
            usvg::FillRule::NonZero => tiny_skia::FillRule::Winding,
            usvg::FillRule::EvenOdd => tiny_skia::FillRule::EvenOdd,
        };
        on.fill_path(path.data(), &paint(fill.opacity()), rule, place, None);
    }
    if let Some(stroke) = path.stroke() {
        let paint = paint(stroke.opacity());
        on.stroke_path(path.data(), &paint, &stroke.to_tiny_skia(), place, None);
    }
}

/// `ink` as an image has it: GPUI's are BGRA, not premultiplied.
pub fn bgr(ink: Rgba) -> [u8; 3] {
    [ink.b, ink.g, ink.r].map(|c| (c.clamp(0., 1.) * 255.).round() as u8)
}

fn rendered(image: image::RgbaImage) -> RenderImage {
    RenderImage::new(vec![image::Frame::new(image)])
}

/// What `pixmap` covers, in `ink`.
fn coloured(pixmap: tiny_skia::Pixmap, ink: Rgba) -> image::RgbaImage {
    let (width, height) = (pixmap.width(), pixmap.height());
    // Verovio draws in one colour: what it covered is the ink, at that coverage.
    let [b, g, r] = bgr(ink);
    let mut data = pixmap.take();
    for pixel in data.as_chunks_mut::<4>().0 {
        let coverage = f32::from(pixel[3]) * ink.a.clamp(0., 1.);
        *pixel = [b, g, r, coverage.round() as u8];
    }
    image::RgbaImage::from_raw(width, height, data).expect("the pixmap fits")
}

/// `strips` of a page, areas as high as each other in its units (left, top, width, height), put side
/// by side in one image, `scale` device pixels for a unit. What is in `marks`, areas of the page too,
/// takes the ink given with them. None when there is nothing to draw.
pub fn strips(
    tree: &usvg::Tree,
    strips: &[[f32; 4]],
    scale: f32,
    ink: Rgba,
    marks: (&[[f32; 4]], Rgba),
) -> Option<RenderImage> {
    let device = |units: f32| ((units * scale).round() as u32).min(HIGHEST as u32);
    let wide: u32 = strips.iter().map(|[_, _, wide, _]| device(*wide)).sum();
    let high = device(strips.first()?[3]);
    let mut whole = tiny_skia::Pixmap::new(wide, high)?;
    let mut from = 0;
    let mut marked = Vec::new();
    for [left, top, wide, _] in strips {
        // Drawn apart, for nothing beside it to come with it.
        let mut strip = tiny_skia::Pixmap::new(device(*wide), high)?;
        let corner = ((-left * scale).round(), (-top * scale).round());
        let place =
            tiny_skia::Transform::from_scale(scale, scale).post_translate(corner.0, corner.1);
        resvg::render(tree, place, &mut strip.as_mut());
        for [x, y, w, h] in marks.0 {
            let across = |at: f32| (at * scale + corner.0).clamp(0., strip.width() as f32);
            let down = |at: f32| (at * scale + corner.1).clamp(0., high as f32);
            let columns = across(*x).floor() as u32..across(x + w).ceil() as u32;
            let rows = down(*y).floor() as u32..down(y + h).ceil() as u32;
            marked.push((from + columns.start..from + columns.end, rows));
        }
        let paint = tiny_skia::PixmapPaint::default();
        let still = tiny_skia::Transform::identity();
        whole.draw_pixmap(from as i32, 0, strip.as_ref(), &paint, still, None);
        from += strip.width();
    }
    let mut image = coloured(whole, ink);
    let own = bgr(marks.1);
    for (columns, rows) in marked {
        for (x, y) in rows.flat_map(|y| columns.clone().map(move |x| (x, y))) {
            image.get_pixel_mut(x, y).0[..3].copy_from_slice(&own);
        }
    }
    Some(RenderImage::new(vec![image::Frame::new(image)]))
}

/// What `area` covers of `page`, in its pixels: left, top, width and height, drawn in `ink`, `gain`
/// times as strong as it is there. None when nothing of it is on the page.
pub fn part(page: &Sheet, area: [f32; 4], ink: Rgba, gain: f32) -> Option<(RenderImage, [f32; 4])> {
    let (wide, high) = page.size();
    let [left, top, w, h] = area;
    let from = |at: f32| at.floor().max(0.) as usize;
    let to = |at: f32, most: usize| (at.ceil().max(0.) as usize).min(most);
    let (left, right) = (from(left), to(left + w, wide));
    let (top, bottom) = (from(top), to(top + h, high));
    if left >= right || top >= bottom {
        return None;
    }
    let [b, g, r] = bgr(ink);
    let data: Vec<u8> = (top..bottom)
        .flat_map(|y| {
            let row = page.row(y).unwrap_or_default();
            (left..right).map(move |x| row.get(x * 4 + 3).copied().unwrap_or(0))
        })
        .flat_map(|there| {
            let there = f32::from(there);
            [b, g, r, (there * gain).min(255.).round() as u8]
        })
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
        let image = rendered(quieted(&tree, 40, ink, &[]));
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
        let image = strips(&tree, &of, 2., ink, (&[], ink)).unwrap();
        let size = image.size(0);
        assert_eq!((size.width.0, size.height.0), (8, 10));
        let row: Vec<u8> = image.as_bytes(0).unwrap()[..8 * 4]
            .iter()
            .skip(3)
            .step_by(4)
            .copied()
            .collect();
        assert_eq!(row, [0, 0, 0, 0, 255, 255, 0, 0]);
        assert!(strips(&tree, &[], 2., ink, (&[], ink)).is_none());
    }

    #[test]
    fn what_is_marked_on_a_strip_has_an_ink_of_its_own() {
        let tree = usvg::Tree::from_str(SQUARE, &usvg::Options::default()).unwrap();
        let ink = Rgba {
            a: 1.,
            ..Rgba::default()
        };
        let mark = Rgba { r: 1., ..ink };
        // The edge of the rectangle, and one unit of it marked, two down.
        let of = [[6., 4., 2., 5.], [4., 4., 2., 5.]];
        let image = strips(&tree, &of, 2., ink, (&[[4., 6., 1., 1.]], mark)).unwrap();
        let bytes = image.as_bytes(0).unwrap();
        let at = |x: usize, y: usize| &bytes[(y * 8 + x) * 4..][..4];
        assert_eq!(at(4, 4), [0, 0, 255, 255], "marked");
        assert_eq!(at(5, 5), [0, 0, 255, 255], "marked");
        assert_eq!(at(4, 3), [0, 0, 0, 255], "over it");
        assert_eq!(at(4, 6), [0, 0, 0, 255], "under it");
        assert_eq!(at(7, 4)[3], 0, "nothing is there");
    }

    #[test]
    fn a_page_too_tall_for_an_image_is_drawn_smaller() {
        let tall = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="1000"/>"#;
        let tree = usvg::Tree::from_str(tall, &usvg::Options::default()).unwrap();
        let ink = Rgba::default();
        let (wide, high) = Sheet::of(quieted(&tree, 400, ink, &[])).size();
        assert!(high <= 16_384, "{wide} by {high}");
        assert!(high.abs_diff(100 * wide) <= 1, "{wide} by {high}");
    }

    /// A bar that leans from one side of the page to the other: no two rows alike.
    #[test]
    fn a_page_higher_than_a_card_takes_is_cut_in_parts_that_are_all_of_it() {
        let leaning = r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="1000">
<path d="M0 0 L5 0 L10 1000 L5 1000 Z"/></svg>"#;
        let tree = usvg::Tree::from_str(leaning, &usvg::Options::default()).unwrap();
        let ink = Rgba {
            a: 1.,
            ..Rgba::default()
        };
        let whole = quieted(&tree, 120, ink, &[]);
        assert_eq!(whole.dimensions(), (120, 12_000));
        let sheet = Sheet::of(whole.clone());
        for part in &sheet.parts {
            let high = part.size(0).height.0;
            assert!(high <= 8_192, "a part is {high} pixels high");
        }
        assert_eq!(sheet.size(), (120, 12_000), "as sharp");
        let parts = sheet.parts.iter().map(|part| part.as_bytes(0).unwrap());
        assert!(parts.collect::<Vec<_>>().concat() == *whole.as_raw());
        // What is on both sides of a cut.
        let (across, place) = part(&sheet, [50., 8_190., 60., 4.], ink, 1.).unwrap();
        assert_eq!(place, [50., 8_190., 60., 4.]);
        let there: Vec<u8> = (8_190..8_194)
            .flat_map(|y| (50..110).map(move |x| (x, y)))
            .flat_map(|(x, y)| whole.get_pixel(x, y).0)
            .collect();
        assert!(across.as_bytes(0).unwrap() == there);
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
        let page = Sheet::of(quieted(&tree, 40, ink(1., 0.), &[]));
        // Across the edge of the rectangle, at 20: half of it is ink.
        let (part, place) = part(&page, [18.2, 10., 3.6, 2.], ink(0., 1.), 1.).unwrap();
        assert_eq!(place, [18., 10., 4., 2.]);
        let bytes = part.as_bytes(0).unwrap();
        assert_eq!(bytes[..4], [255, 0, 0, 255]);
        assert_eq!(bytes[3 * 4 + 3], 0);
        // Cut at the page's edges, and nothing off it.
        let (_, place) = super::part(&page, [-5., 78., 10., 10.], ink(0., 1.), 1.).unwrap();
        assert_eq!(place, [0., 78., 5., 2.]);
        assert!(super::part(&page, [50., 0., 5., 5.], ink(0., 1.), 1.).is_none());
    }

    /// Two staves of a measure, moved down the page: a line, a note and a clef each.
    const STAVES: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="44">
<g id="m" transform="translate(0 4)">
<g id="s1"><path id="s1-top-line" d="M0 1 L40 1" stroke="black" stroke-width="2"/>
<g id="l1"><g id="c1"><rect x="4" y="8" width="4" height="4"/></g>
<g id="n1"><g id="n1-head"><rect x="14" y="8" width="4" height="4"/></g>
<g id="t1"><rect x="24" y="8" width="4" height="4"/></g></g></g></g>
<g id="s2"><path id="s2-top-line" d="M0 21 L40 21" stroke="black" stroke-width="2"/>
<g id="l2"><g id="n2"><g id="n2-head"><rect x="14" y="28" width="4" height="4"/></g></g></g></g>
</g></svg>"#;

    #[test]
    fn the_notes_of_a_quiet_staff_are_faint_and_nothing_else_is() {
        let tree = usvg::Tree::from_str(STAVES, &usvg::Options::default()).unwrap();
        let ink = Rgba {
            a: 1.,
            ..Rgba::default()
        };
        let strengths = |quiet: &[bool]| {
            let image = rendered(quieted(&tree, 40, ink, quiet));
            let bytes = image.as_bytes(0).unwrap();
            // The first staff's line, clef, head and stem, then the second's line and head.
            [(35, 4), (6, 14), (16, 14), (26, 14), (35, 24), (16, 34)]
                .map(|(x, y)| bytes[(y * 40 + x) * 4 + 3])
        };
        let [line, clef, head, stem, others @ ..] = strengths(&[true, false]);
        assert_eq!([line, clef], [255; 2]);
        let quiet = 255. * QUIET;
        for faint in [head, stem] {
            assert!((f32::from(faint) - quiet).abs() <= 2., "{faint}");
        }
        assert_eq!(others, [255; 2]);
        // Nor when the staves are not those of the piece.
        for quiet in [&[][..], &[false, false], &[true]] {
            assert_eq!(strengths(quiet), [255; 6], "{quiet:?}");
        }
    }

    #[test]
    fn a_part_of_a_quiet_staff_is_drawn_whole_again() {
        let tree = usvg::Tree::from_str(STAVES, &usvg::Options::default()).unwrap();
        let ink = Rgba {
            a: 1.,
            ..Rgba::default()
        };
        let page = Sheet::of(quieted(&tree, 40, ink, &[true, false]));
        let (part, _) = part(&page, [14., 12., 4., 4.], ink, 1. / QUIET).unwrap();
        assert!(part.as_bytes(0).unwrap()[3] >= 250);
    }
}
