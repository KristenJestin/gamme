//! Gamme's own faces, pixel fonts (README, "Brand"): Jersey 10 for the titles and the controls,
//! Gamme Dot (DotGothic16 on its grid, its "ç" put back on the baseline, `tools/fonts.py`) for the
//! text.
//! Both are bundled, under the SIL Open Font License (the licences are beside the files); the kit
//! draws its components in them (`look.rs`).
//!
//! A pixel font stays sharp only at its own size or a whole multiple of it, where each of its
//! pixels covers whole pixels of the screen: the sizes Gamme sets are those ([`Pixel`]). It is drawn
//! in greyscale too: subpixel smoothing puts coloured fringes on every upright of a pixel letter.

use std::borrow::Cow;

use gpui_design_system::{Type as _, typography};
use gpui_kit::{App, Styled, TextRenderingMode, px};

/// The titles, the controls, and the judgements' words over the keys (`falling.rs`).
pub const TITLE: &str = "Jersey 10";
/// The interface's text.
pub const TEXT: &str = "Gamme Dot";

/// Jersey 10 draws its capitals 10 pixels high, on 1400 / 75 pixels to the em: 18.667. A hair more,
/// so that letters added up never fall short of a pixel.
pub const TITLE_GRID: f32 = 18.67;
/// Gamme Dot draws on 16 pixels to the em.
pub const TEXT_GRID: f32 = 16.;

const FILES: [&[u8]; 2] = [
    include_bytes!("../assets/fonts/Jersey10-Regular.ttf"),
    include_bytes!("../assets/fonts/GammeDot-Regular.ttf"),
];

/// Hands the faces to the window's text system, once at start-up, before the look names them.
pub fn register(cx: &mut App) {
    typography::add_fonts(FILES.iter().map(|bytes| Cow::Borrowed(*bytes)), cx);
    cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
}

/// The pixel faces at their own sizes, for the texts Gamme sets itself (the kit sets its own).
pub trait Pixel: Styled + Sized {
    /// The interface's face (Gamme Dot) at its own size, on lines of 24 pixels.
    fn pixel_text(self) -> Self {
        self.ui_text()
            .text_size(px(TEXT_GRID))
            .line_height(px(TEXT_GRID * 1.5))
    }

    /// The title face (Jersey 10) at `times` its own size, on lines of 24 pixels each time.
    fn pixel_title(self, times: f32) -> Self {
        let times = times.round().max(1.);
        self.ui_text()
            .title_text()
            .text_size(px(TITLE_GRID * times))
            .line_height(px(24. * times))
    }
}

impl<T: Styled> Pixel for T {}

#[cfg(test)]
mod tests {
    use super::*;

    use resvg::{tiny_skia, usvg};

    #[test]
    fn each_file_is_the_family_its_name_says() {
        // Read as a text system reads it: the families its name table gives.
        for (file, name) in FILES.into_iter().zip([TITLE, TEXT]) {
            let mut fonts = usvg::fontdb::Database::new();
            fonts.load_font_data(file.to_vec());
            let families: Vec<_> = fonts
                .faces()
                .flat_map(|face| face.families.iter().map(|(family, _)| family.as_str()))
                .collect();
            assert!(!families.is_empty(), "{name}");
            assert!(
                families.iter().all(|family| *family == name),
                "{families:?}"
            );
        }
    }

    /// How much of each pixel `text` covers, 0 to 255, in `family` at `size`, from a whole pixel.
    fn coverage(family: &str, size: f32, text: &str) -> Vec<u8> {
        let mut options = usvg::Options::default();
        for file in FILES {
            options.fontdb_mut().load_font_data(file.to_vec());
        }
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="400" height="80"><text x="8" y="56" font-family="'{family}'" font-size="{size}">{text}</text></svg>"#
        );
        let tree = usvg::Tree::from_str(&svg, &options).unwrap();
        let mut pixmap = tiny_skia::Pixmap::new(400, 80).unwrap();
        resvg::render(
            &tree,
            tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        pixmap.pixels().iter().map(|pixel| pixel.alpha()).collect()
    }

    #[test]
    fn the_letters_cover_whole_pixels_at_gamme_s_sizes() {
        // The hair of `TITLE_GRID` leaves a trace at an edge, never a grey a reader sees.
        let soft = |family: &str, size: f32, text: &str| {
            let pixels = coverage(family, size, text);
            assert!(pixels.iter().any(|&a| a > 0), "{family} draws {text}");
            pixels.iter().filter(|&&a| (16..=239).contains(&a)).count()
        };
        for times in [1., 2.] {
            let text = "Première leçon: 0123 (45 %)";
            assert_eq!(soft(TEXT, TEXT_GRID * times, text), 0, "{times}");
            assert_eq!(soft(TITLE, TITLE_GRID * times, "missed 048"), 0, "{times}");
        }
        // Off its grid a face is soft: the measure sees it.
        assert!(soft(TEXT, 13.5, "Measure") > 0);
    }

    #[test]
    fn gamme_s_texts_are_whole_multiples_of_their_face_s_grid() {
        let size = |mut element: gpui_kit::Div| match element.style().text.font_size {
            Some(gpui_kit::AbsoluteLength::Pixels(size)) => f32::from(size),
            other => panic!("{other:?}"),
        };
        assert_eq!(size(gpui_kit::div().pixel_text()), TEXT_GRID);
        // Rounded to whole times its grid.
        assert_eq!(size(gpui_kit::div().pixel_title(2.4)), 2. * TITLE_GRID);
        assert_eq!(size(gpui_kit::div().pixel_title(0.)), TITLE_GRID);
    }
}
