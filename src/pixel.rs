//! The pixel art of the game (#29, README, "Brand"): what the falling notes, the keyboard and the
//! judgements (`falling.rs`, `flash.rs`), the run's figures and the end's stars are drawn with.
//! What is read or set (titles, texts, controls) stays in the kit's own look.
//!
//! - The grid: a [`CELL`] is the art's pixel.
//! - The face of the figures and of the judgements' words: Jersey 10, bundled as its author
//!   publishes it, under the SIL Open Font License (`assets/fonts/Jersey10-OFL.txt`). A pixel font
//!   is sharp only at its own size ([`SIZE`]) or a whole multiple of it, and in greyscale:
//!   subpixel smoothing puts coloured fringes on every upright of a pixel letter. Greyscale is a
//!   setting of the whole window, so it is on only while such a text is painted ([`greyscale`]).

use std::borrow::Cow;

use gpui_design_system::palette;
use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, FontWeight, GlobalElementId, Hsla,
    InspectorElementId, IntoElement, LayoutId, ParentElement as _, Pixels, SharedString,
    Styled as _, TextRenderingMode, Window, canvas, div, fill, point, px, size,
};

use crate::stars;

/// One pixel of the art, in pixels of the window.
pub const CELL: f32 = 4.;

/// The face of the run's figures and of the judgements' words.
pub const FACE: &str = "Jersey 10";

/// The face's own size: its capitals are 10 pixels high, on 1400 / 75 pixels to the em, 18.667. A
/// hair more, so that letters added up never fall short of a pixel.
pub const SIZE: f32 = 18.67;

const FILE: &[u8] = include_bytes!("../assets/fonts/Jersey10-Regular.ttf");

/// Hands the face to the window's text system, once at start-up.
pub fn register(cx: &mut App) {
    if let Err(error) = cx.text_system().add_fonts(vec![Cow::Borrowed(FILE)]) {
        eprintln!("gamme: the game's font could not be loaded: {error}");
    }
}

/// Paints in greyscale, then puts the window's own text rendering back: the texts around stay as
/// the kit draws them.
pub fn greyscale<R>(
    window: &mut Window,
    cx: &mut App,
    paint: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    let own = cx.text_rendering_mode();
    cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
    let painted = paint(window, cx);
    cx.set_text_rendering_mode(own);
    painted
}

/// An element painted in [`greyscale`], laid out as it is on its own.
pub struct Greyscale(AnyElement);

impl Greyscale {
    pub fn new(child: impl IntoElement) -> Self {
        Self(child.into_any_element())
    }
}

impl IntoElement for Greyscale {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Greyscale {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (self.0.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.0.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        greyscale(window, cx, |window, cx| self.0.paint(window, cx));
    }
}

/// A figure of the run (its score, combo or accuracy), in `ink`.
pub fn figure(text: &str, ink: Hsla) -> Greyscale {
    // The thousands' narrow space is not in the face: its own space is as narrow.
    let text = SharedString::from(text.replace('\u{202f}', " "));
    Greyscale::new(
        div()
            .font_family(FACE)
            .font_weight(FontWeight::NORMAL)
            .text_size(px(SIZE))
            .line_height(px(6. * CELL))
            .whitespace_nowrap()
            .text_color(ink)
            .child(text),
    )
}

/// The cells of a star, `X` the ink: whole when it is earned, its outline when it is not.
const STAR: Star = [
    ".....X.....",
    "....XXX....",
    "....XXX....",
    "XXXXXXXXXXX",
    ".XXXXXXXXX.",
    "..XXXXXXX..",
    "..XXXXXXX..",
    ".XXXXXXXXX.",
    ".XXXX.XXXX.",
    ".XX.....XX.",
];
const STAR_LEFT: Star = [
    ".....X.....",
    "....X.X....",
    "....X.X....",
    "XXXXX.XXXXX",
    ".X.......X.",
    "..X.....X..",
    "..X.....X..",
    ".X...X...X.",
    ".X.XX.XX.X.",
    ".XX.....XX.",
];
type Star = [&'static str; 10];
/// A star's cell, in pixels: half a [`CELL`], for a star the height of its line.
const STAR_CELL: f32 = CELL / 2.;

/// Each run of ink of a star, in cells: its left, its top and its width.
fn star_runs(star: Star) -> Vec<(usize, usize, usize)> {
    ink_runs(&star)
}

/// The same, of any drawing.
fn ink_runs(rows: &[&'static str]) -> Vec<(usize, usize, usize)> {
    let mut runs = Vec::new();
    for (y, row) in rows.iter().enumerate() {
        let mut x = 0;
        for part in row.split_inclusive('.') {
            let ink = part.trim_end_matches('.').len();
            if ink > 0 {
                runs.push((x, y, ink));
            }
            x += part.len();
        }
    }
    runs
}

/// The stars of a run, as many as the most, the first `earned` whole.
pub fn stars(earned: u8, cx: &App) -> Vec<AnyElement> {
    let p = palette(cx);
    (0..stars::MOST)
        .map(|at| {
            let (star, ink) = if at < earned {
                (STAR, p.acc)
            } else {
                (STAR_LEFT, p.faint)
            };
            canvas(
                |_, _, _| {},
                move |bounds, (), window, _| {
                    let origin = point(bounds.origin.x.round(), bounds.origin.y.round());
                    for (x, y, wide) in star_runs(star) {
                        let cells = |n: usize| px(n as f32 * STAR_CELL);
                        let at = point(origin.x + cells(x), origin.y + cells(y));
                        let run = Bounds::new(at, size(cells(wide), cells(1)));
                        window.paint_quad(fill(run, ink));
                    }
                },
            )
            .flex_none()
            .w(px(STAR[0].len() as f32 * STAR_CELL))
            .h(px(STAR.len() as f32 * STAR_CELL))
            .into_any_element()
        })
        .collect()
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

const CHECK: [&str; 6] = [
    ".......X", "......XX", "X....XX.", "XX..XX..", ".XXXX...", "..XX....",
];
const CROSS: [&str; 5] = ["XX..XX", ".XXXX.", "..XX..", ".XXXX.", "XX..XX"];

/// A box's size, in cells, its edge included.
const BOX: (usize, usize) = (16, 9);

/// A box of the clean runs: an edge of one cell, its corners cut, and a mark in half cells.
pub fn run_box(state: RunBox, cx: &App) -> impl IntoElement {
    let p = palette(cx);
    let (edge, ground, mark): (Hsla, Hsla, Option<(&[&'static str], Hsla)>) = match state {
        RunBox::Empty => (p.line2, p.field, None),
        RunBox::Clean => (p.ok, p.ok, Some((&CHECK, p.bg))),
        RunBox::Lost => (p.fail, p.fail_bg, Some((&CROSS, p.fail))),
    };
    let (wide, high) = (BOX.0 as f32 * CELL, BOX.1 as f32 * CELL);
    canvas(
        |_, _, _| {},
        move |bounds, (), window, _| {
            let origin = point(bounds.origin.x.round(), bounds.origin.y.round());
            let mut paint = |x: f32, y: f32, w: f32, h: f32, ink: Hsla| {
                let at = point(origin.x + px(x), origin.y + px(y));
                window.paint_quad(fill(Bounds::new(at, size(px(w), px(h))), ink));
            };
            let (inside_w, inside_h) = (wide - 2. * CELL, high - 2. * CELL);
            paint(CELL, 0., inside_w, high, edge);
            paint(0., CELL, wide, inside_h, edge);
            paint(CELL, CELL, inside_w, inside_h, ground);
            if let Some((rows, ink)) = mark {
                // In the middle, on a whole half cell.
                let middle = |room: f32, cells: usize| {
                    ((room / STAR_CELL - cells as f32) / 2.).floor() * STAR_CELL
                };
                let (left, top) = (middle(wide, rows[0].len()), middle(high, rows.len()));
                for (x, y, run) in ink_runs(rows) {
                    paint(
                        left + x as f32 * STAR_CELL,
                        top + y as f32 * STAR_CELL,
                        run as f32 * STAR_CELL,
                        STAR_CELL,
                        ink,
                    );
                }
            }
        },
    )
    .flex_none()
    .w(px(wide))
    .h(px(high))
}

#[cfg(test)]
mod tests {
    // Not `gpui_kit::*`: its own `test` attribute would come with it.
    use super::*;

    use gpui_design_system::{Identity, Theme, Type as _};
    use gpui_kit::{Context, Render, TestAppContext};
    use resvg::{tiny_skia, usvg};

    use crate::theme;

    fn init(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
            register(cx);
        });
    }

    #[test]
    fn the_file_is_the_family_its_name_says() {
        // Read as a text system reads it: the families its name table gives.
        let mut fonts = usvg::fontdb::Database::new();
        fonts.load_font_data(FILE.to_vec());
        let families: Vec<_> = fonts
            .faces()
            .flat_map(|face| face.families.iter().map(|(family, _)| family.as_str()))
            .collect();
        assert!(!families.is_empty());
        assert!(families.iter().all(|name| *name == FACE), "{families:?}");
    }

    /// How many pixels `text` covers in part only at `size`, and how many it covers at all.
    fn coverage(size: f32, text: &str) -> (usize, usize) {
        let mut options = usvg::Options::default();
        options.fontdb_mut().load_font_data(FILE.to_vec());
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="80"><text x="8" y="56" font-family="'{FACE}'" font-size="{size}">{text}</text></svg>"#
        );
        let tree = usvg::Tree::from_str(&svg, &options).unwrap();
        let mut pixmap = tiny_skia::Pixmap::new(400, 80).unwrap();
        resvg::render(
            &tree,
            tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        let alphas = || pixmap.pixels().iter().map(|pixel| pixel.alpha());
        // The hair of `SIZE` leaves a trace at an edge, never a grey a reader sees.
        let soft = alphas().filter(|a| (16..=239).contains(a)).count();
        (soft, alphas().filter(|&a| a > 0).count())
    }

    #[test]
    fn the_figures_and_the_words_cover_whole_pixels() {
        for times in [1., 2.] {
            for text in [
                "0123456789 %",
                "12 \u{d7}2",
                "perfect good late",
                "missed wrong",
            ] {
                let (soft, inked) = coverage(SIZE * times, text);
                assert!(inked > 0, "{text}");
                assert_eq!(soft, 0, "{text} at {times}");
            }
        }
        // Off its grid the face is soft: the measure sees it.
        assert!(coverage(13.5, "missed").0 > 0);
    }

    #[test]
    fn a_star_is_whole_cells_and_its_outline_is_inside_it() {
        for star in [STAR, STAR_LEFT] {
            assert!(star.iter().all(|row| row.len() == STAR[0].len()));
            let inked: usize = star_runs(star).iter().map(|run| run.2).sum();
            let drawn: usize = star.iter().map(|row| row.matches('X').count()).sum();
            assert_eq!(inked, drawn);
        }
        assert_eq!(star_runs(STAR)[..2], [(5, 0, 1), (4, 1, 3)]);
        assert_eq!(star_runs(STAR_LEFT)[1..3], [(4, 1, 1), (6, 1, 1)]);
        for (whole, left) in STAR.iter().zip(STAR_LEFT) {
            let mut cells = whole.bytes().zip(left.bytes());
            assert!(cells.all(|(whole, left)| left == b'.' || whole == b'X'));
        }
        assert_eq!(STAR_CELL.fract(), 0.);
    }

    #[test]
    fn the_marks_of_the_boxes_are_whole_rows_inside_them() {
        for mark in [&CHECK[..], &CROSS[..]] {
            assert!(mark.iter().all(|row| row.len() == mark[0].len()));
            assert!(mark[0].len() < 2 * (BOX.0 - 2) && mark.len() < 2 * (BOX.1 - 2));
        }
    }

    /// The game's parts beside a text of the kit.
    struct Beside;

    impl Render for Beside {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .flex()
                .child(div().ui_text().child("Score"))
                .child(figure("1\u{202f}240", palette(cx).text))
                .children(stars(2, cx))
        }
    }

    #[gpui_kit::test]
    fn the_stars_are_on_whole_pixels_and_the_texts_around_stay_the_kit_s(cx: &mut TestAppContext) {
        init(cx);
        let (_, cx) = cx.add_window_view(|_, _| Beside);
        cx.run_until_parked();
        let (quads, scale, mode, p) = cx.update(|window, cx| {
            (
                window.painted_quads(),
                window.scale_factor(),
                cx.text_rendering_mode(),
                palette(cx),
            )
        });
        // Greyscale is for the figure alone.
        assert_eq!(mode, TextRenderingMode::default());
        let count = |ink| {
            quads
                .iter()
                .filter(|quad| quad.background.as_solid() == Some(ink))
                .count()
        };
        assert_eq!(count(p.acc), 2 * star_runs(STAR).len());
        assert_eq!(count(p.faint), star_runs(STAR_LEFT).len());
        for quad in &quads {
            let b = quad.bounds;
            for value in [b.origin.x, b.origin.y, b.size.width, b.size.height] {
                assert_eq!((value.0 / scale).fract(), 0., "{b:?}");
            }
        }
    }

    #[test]
    fn the_kit_s_texts_have_their_regular_face_and_size() {
        let mut text = div().ui_text();
        let text = &text.style().text;
        assert_eq!(text.font_family.as_deref(), Some("Geist"));
        assert_eq!(text.font_size, Some(px(13.5).into()));
    }
}
