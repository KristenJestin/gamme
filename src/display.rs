//! The display sizes of the typeface (design §8.1): the one sentence that matters on a page, large,
//! and the titles under it. The kit's own sizes stop at 22 px; these wait to be in it.
//!
//! They follow the window ([`Air`]): a low window has the same things with less air, a large one the
//! same page larger, rather than a small one in a large void.

use gpui_design_system::color::hex;
use gpui_design_system::theme::Palette;
use gpui_design_system::{Type as _, palette};
use gpui_kit::*;

/// How much room the window has, which says the sizes of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Air {
    /// 600 px high at most.
    Least,
    /// 760 px high at most.
    Less,
    Usual,
    /// 1600 by 900 px at least.
    Large,
}

impl Air {
    pub fn of(window: &Window) -> Self {
        let size = window.viewport_size();
        Self::in_a_window(size.width.into(), size.height.into())
    }

    fn in_a_window(width: f32, height: f32) -> Self {
        if height <= 600. {
            Air::Least
        } else if height <= 760. {
            Air::Less
        } else if width >= 1_600. && height >= 900. {
            Air::Large
        } else {
            Air::Usual
        }
    }

    /// One of four values, by the room there is: the least, less, the usual one, the large one.
    pub fn pick<T: Copy>(self, of: [T; 4]) -> T {
        of[self as usize]
    }

    /// The widest a page's column gets, its padding included.
    pub fn column(self) -> Pixels {
        px(self.pick([1_080., 1_080., 1_080., 1_280.]))
    }
}

/// What a card of these pages is filled with: the palette's card, and white on a light page, where the
/// palette's is a grey. Every redesigned page takes it from here.
pub fn surface(p: &Palette) -> Hsla {
    if p.bg.l < 0.5 { p.card } else { hex(0xffffff) }
}

/// A size of the typeface, and the height of its line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face(pub f32, pub f32);

/// The sentence of the page.
const SENTENCE: [Face; 4] = [
    Face(29., 34.),
    Face(34., 40.),
    Face(44., 50.),
    Face(54., 62.),
];
/// The line under it.
const LINE: [Face; 4] = [
    Face(16., 24.),
    Face(16., 24.),
    Face(18., 27.),
    Face(20., 30.),
];
/// The title of what the page is about: a piece, a way to go on.
const TITLE: [Face; 4] = [
    Face(23., 30.),
    Face(23., 30.),
    Face(27., 34.),
    Face(31., 38.),
];

/// The title of a section of the page.
pub const SECTION: Face = Face(20., 28.);
/// The body of these pages, larger than the kit's.
pub const BODY: Face = Face(15., 22.);
/// What is said beside it, smaller.
pub const SMALL: Face = Face(13.5, 19.);

pub fn title(air: Air) -> Face {
    air.pick(TITLE)
}

/// The display sizes, applied to any styled element.
pub trait Display: Styled + Sized {
    /// The interface face at `face`'s size.
    fn face(self, face: Face) -> Self {
        self.ui_text().text_size(px(face.0)).line_height(px(face.1))
    }
}

impl<T: Styled> Display for T {}

/// The top of a page that is a list or a text: its title and a line under it, on the left, the same in
/// every window.
#[derive(IntoElement)]
pub struct Heading {
    id: SharedString,
    title: SharedString,
    line: SharedString,
}

impl Heading {
    /// The title is `id`, its line `<id>-line`.
    pub fn new(
        id: impl Into<SharedString>,
        title: impl Into<SharedString>,
        line: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            line: line.into(),
        }
    }
}

impl RenderOnce for Heading {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = palette(cx);
        let line = SharedString::from(format!("{}-line", self.id));
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                div()
                    .id(self.id)
                    .aria_label(self.title.clone())
                    .face(Face(36., 44.))
                    .semibold()
                    .text_color(p.text)
                    .child(self.title)
                    .test_support(),
            )
            .child(
                div()
                    .id(line)
                    .aria_label(self.line.clone())
                    .face(Face(17., 26.))
                    .text_color(p.mute)
                    .child(self.line)
                    .test_support(),
            )
    }
}

/// The top of a page: its sentence, large, and a line under it, both centred.
#[derive(IntoElement)]
pub struct Hello {
    title: SharedString,
    line: SharedString,
}

impl Hello {
    /// The sentence is `hello-title`, its line `hello-line`.
    pub fn new(title: impl Into<SharedString>, line: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            line: line.into(),
        }
    }
}

impl RenderOnce for Hello {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (p, air) = (palette(cx), Air::of(window));
        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .text_center()
            .child(
                div()
                    .id("hello-title")
                    .aria_label(self.title.clone())
                    .max_w_full()
                    .face(air.pick(SENTENCE))
                    .semibold()
                    .text_color(p.text)
                    .child(self.title)
                    .test_support(),
            )
            .child(
                div()
                    .id("hello-line")
                    .aria_label(self.line.clone())
                    .max_w_full()
                    .mt(px(air.pick([2., 4., 10., 10.])))
                    .face(air.pick(LINE))
                    .text_color(p.mute)
                    .child(self.line)
                    .test_support(),
            )
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use gpui_design_system::color::{TEXT_CONTRAST, contrast, hex};
    use gpui_design_system::theme::Shade;

    use super::{Air, Face, SENTENCE, surface};
    use crate::theme::nocturne;

    #[test]
    fn a_card_is_white_on_a_light_page_and_what_is_on_it_reads() {
        let light = nocturne(Shade::Light);
        assert_eq!(surface(&light), hex(0xffffff));
        let dark = nocturne(Shade::Dark);
        assert_eq!(surface(&dark), dark.card);
        for p in [light, dark] {
            let card = surface(&p);
            let inks = [("text", p.text), ("muted", p.mute), ("no piano", p.wait)];
            for (what, ink) in inks {
                let ratio = contrast(ink, card);
                assert!(ratio >= TEXT_CONTRAST, "{what} is {ratio:.2}");
            }
        }
        // Its edge is seen from both sides.
        for (what, on) in [("card", surface(&light)), ("page", light.bg)] {
            let ratio = contrast(light.line, on);
            assert!(ratio >= 1.15, "the edge on the {what} is {ratio:.2}");
        }
    }

    #[test]
    fn a_page_has_the_sizes_its_window_has_room_for() {
        let of = Air::in_a_window;
        assert_eq!(of(1_900., 1_020.), Air::Large);
        assert_eq!(of(1_900., 800.), Air::Usual, "wide, and not high");
        assert_eq!(of(1_100., 1_020.), Air::Usual, "high, and not wide");
        assert_eq!(of(1_100., 700.), Air::Less);
        assert_eq!(of(900., 560.), Air::Least);
        assert_eq!(Air::Large.pick(SENTENCE), Face(54., 62.));
        assert_eq!(Air::Least.pick(SENTENCE), Face(29., 34.));
    }
}
