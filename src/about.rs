//! About: what Gamme is made with, by whom and under which licences. The credit of the piano's sound,
//! which its licence may ask for, is here and nowhere else in the window. Opened from the settings.

use gpui_kit::*;

use crate::doc_page::{Doc, Group, OpenPiano, Row};
use crate::soundfont::Font;

/// The way back is asked.
pub struct Back;

pub struct AboutPage {
    focus: FocusHandle,
    /// Where the way back leads.
    from: &'static str,
    /// The piano chosen.
    font: Font,
}

impl EventEmitter<Back> for AboutPage {}
impl EventEmitter<OpenPiano> for AboutPage {}

/// The name, the author and the licence of a piano's sound.
fn credit(font: &Font) -> String {
    format!(
        "{}, by {}. Licence: {}.",
        font.name, font.author, font.licence
    )
}

impl AboutPage {
    /// `from` is the page it goes back to, `font` the piano the settings choose.
    pub fn new(
        from: &'static str,
        font: Font,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // For Escape.
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { focus, from, font }
    }

    /// It is shown again, with the keyboard.
    pub fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        cx.notify();
    }
}

impl Render for AboutPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, that) = (cx.entity().downgrade(), cx.entity().downgrade());
        Doc::new(
            "about",
            &self.focus,
            self.from,
            "About Gamme",
            "Free software, under the AGPL. Nothing about you leaves this computer.",
        )
        .on_back(move |_, cx| {
            this.update(cx, |_, cx| cx.emit(Back)).ok();
        })
        .on_piano(move |_, cx| {
            that.update(cx, |_, cx| cx.emit(OpenPiano)).ok();
        })
        .child(
            Group::new("about-made-with", "Made with")
                .child(Row::new("about-piano", "Piano sound", credit(&self.font)))
                .child(Row::new(
                    "about-scores",
                    "Scores",
                    "Chosen from PDMX, written out by MuseScore contributors, in the public domain \
                     (CC0). Some files were changed for Gamme.",
                ))
                .child(Row::new(
                    "about-engraving",
                    "Music engraving",
                    "Verovio, under the LGPL, with the Bravura music font, under the Open Font \
                     License.",
                ))
                .child(Row::new(
                    "about-typeface",
                    "Typeface",
                    "Geist, under the Open Font License.",
                )),
        )
        .child(Group::new("about-version", "This version").child(Row::new(
            "about-build",
            "Gamme",
            env!("GAMME_VERSION"),
        )))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{TestAppContext, VisualTestContext, px, size};

    use super::{AboutPage, Back};
    use crate::doc_page::testing::{SIZES, click_the_last};
    use crate::soundfont::{CONCERT_GRAND, FONTS, Font};
    use crate::theme;

    /// The page, and how many times it asked to go back.
    fn page(font: Font, cx: &mut TestAppContext) -> (Rc<Cell<usize>>, &mut VisualTestContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let (page, cx) =
            cx.add_window_view(|window, cx| AboutPage::new("Settings", font, window, cx));
        cx.simulate_resize(size(px(1_100.), px(700.)));
        let backs = Rc::new(Cell::new(0));
        let heard = backs.clone();
        cx.update(|_, cx| {
            cx.subscribe(&page, move |_, _: &Back, _| heard.set(heard.get() + 1))
                .detach();
        });
        cx.run_until_parked();
        (backs, cx)
    }

    #[gpui_kit::test]
    fn the_piano_chosen_is_credited_with_its_author_and_its_licence(cx: &mut TestAppContext) {
        for font in FONTS {
            let (_, cx) = page(font, cx);
            let words = format!(
                "{}, by {}. Licence: {}.",
                font.name, font.author, font.licence
            );
            assert!(cx.update(|window, _| window.try_find_by_label(&words).is_some()));
        }
    }

    #[gpui_kit::test]
    fn the_way_back_says_where_it_leads_and_escape_goes_there_too(cx: &mut TestAppContext) {
        let (backs, cx) = page(CONCERT_GRAND, cx);
        assert!(cx.update(|window, _| window.try_find_by_label("Settings").is_some()));
        cx.update(|window, cx| window.click("about-back", cx));
        assert_eq!(backs.get(), 1);
        cx.simulate_keystrokes("space escape");
        assert_eq!(backs.get(), 2);
    }

    #[gpui_kit::test]
    fn the_last_line_is_scrolled_to(cx: &mut TestAppContext) {
        let (_, cx) = page(CONCERT_GRAND, cx);
        for size in SIZES {
            click_the_last(cx, size, "about-build");
        }
    }
}
