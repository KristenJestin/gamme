//! The page that helps to connect a piano: three things to do, what Gamme finds meanwhile, said as it
//! happens, and what to try when it finds nothing.
//!
//! It asks MIDI in (`midi_in.rs`) every [`EVERY`] whether a piano is listened to, and whether a key was
//! struck: a connection may be dead without a sign, so only a key says that all is well.

use std::path::PathBuf;
use std::time::Duration;

use gpui_design_system::color::mix;
use gpui_design_system::{Button, Icon, Type as _, hoverable, icon, palette};
use gpui_kit::*;

use crate::config;
use crate::display::{self, Display as _, Face, surface};
use crate::doc_page::{Doc, OpenPiano};
use crate::midi_in::MidiIn;
use crate::piano_here::Ear;

/// How often MIDI in is asked.
const EVERY: Duration = Duration::from_millis(100);

/// How long "Look again" says that it looks: MIDI in lists the ports five times a second.
const LOOKS: Duration = Duration::from_secs(1);

/// The page's way back, and what is done once the piano is heard.
pub struct Back;

/// The page asks for the settings, where a piano is chosen.
pub struct OpenSettings;

/// What was found so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Found {
    Nothing,
    /// A piano, whose keys were not heard yet.
    Piano,
    /// A key of it.
    Key,
    /// It was there.
    Gone,
}

impl Found {
    /// What is known once MIDI in was asked again: whether a piano is `here`, and a key was `heard`.
    fn then(self, here: bool, heard: bool) -> Self {
        match (here, heard, self) {
            // Its key may come before its connection is known.
            (_, true, _) | (true, false, Found::Key) => Found::Key,
            (true, false, _) => Found::Piano,
            (false, _, Found::Nothing) => Found::Nothing,
            (false, _, _) => Found::Gone,
        }
    }

    /// In words: what is so, and what to do.
    fn said(self) -> (&'static str, &'static str) {
        match self {
            Found::Nothing => ("Looking for a piano.", "None found yet."),
            Found::Piano => (
                "Piano found.",
                "Press any key, to check that Gamme hears it.",
            ),
            Found::Key => ("Piano found.", "Gamme heard your key."),
            Found::Gone => (
                "Your piano was unplugged.",
                "Plug it in again: it is found on its own.",
            ),
        }
    }
}

pub struct ConnectPage {
    focus: FocusHandle,
    /// Where the way back leads.
    from: &'static str,
    /// Where the settings are kept, which say what piano is listened to.
    config: Option<PathBuf>,
    midi_in: MidiIn,
    ear: Ear,
    found: Found,
    /// "Look again" was just asked.
    looking: bool,
    _ask: Task<()>,
}

impl EventEmitter<Back> for ConnectPage {}
impl EventEmitter<OpenSettings> for ConnectPage {}
impl EventEmitter<OpenPiano> for ConnectPage {}

impl ConnectPage {
    /// `config` is where the settings are kept, `from` the page it goes back to.
    pub fn new(
        config: Option<PathBuf>,
        from: &'static str,
        midi_in: MidiIn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // For Escape.
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let ask = cx.spawn(async move |this, cx| {
            while this.update(cx, |this, cx| this.ask(cx)).is_ok() {
                cx.background_executor().timer(EVERY).await;
            }
        });
        Self {
            focus,
            from,
            config,
            ear: Ear::new(&midi_in),
            midi_in,
            found: Found::Nothing,
            looking: false,
            _ask: ask,
        }
    }

    /// It is shown again, with the keyboard and the piano's keys, which another page had.
    pub fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.ear = Ear::new(&self.midi_in);
        cx.notify();
    }

    fn ask(&mut self, cx: &mut Context<Self>) {
        let found = self
            .found
            .then(self.midi_in.listening_to_any(), self.ear.heard());
        // Looking again lets go of the piano for a moment: that is not one unplugged.
        if found == self.found || (self.looking && found == Found::Gone) {
            return;
        }
        self.found = found;
        cx.notify();
    }

    /// Connects again to the piano the settings choose, or to any: one listened to already may be dead
    /// without a sign.
    fn look_again(&mut self, cx: &mut Context<Self>) {
        self.looking = true;
        cx.notify();
        let (config, midi_in) = (self.config.clone(), self.midi_in.clone());
        cx.spawn(async move |this, cx| {
            let chosen = cx.background_executor().spawn(async move {
                // Settings that cannot be read choose none, as when Gamme starts.
                config.and_then(|config| config::read(&config).ok()?.midi_in)
            });
            midi_in.choose(chosen.await);
            cx.background_executor().timer(LOOKS).await;
            this.update(cx, |this, cx| {
                this.looking = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn steps(cx: &App) -> impl IntoElement {
        let p = palette(cx);
        let steps = [
            (
                "1",
                "Switch it on",
                "Some pianos are only seen once they are on.",
            ),
            (
                "2",
                "Plug it into this computer",
                "Use the piano’s USB socket, often marked “USB to host”.",
            ),
            (
                "3",
                "Press any key",
                "This page says so as soon as Gamme hears it.",
            ),
        ];
        div()
            .mt(px(28.))
            .mb(px(18.))
            .flex()
            .flex_wrap()
            .gap(px(16.))
            .children(steps.map(|(number, title, words)| {
                div()
                    .flex_1()
                    .min_w(px(200.))
                    .p(px(22.))
                    .rounded(px(18.))
                    .bg(surface(&p))
                    .border_1()
                    .border_color(p.line)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .size(px(32.))
                            .mb(px(14.))
                            .rounded_full()
                            .bg(p.sel)
                            .flex()
                            .items_center()
                            .justify_center()
                            .face(display::BODY)
                            .semibold()
                            .text_color(p.text)
                            .child(number),
                    )
                    .child(
                        div()
                            .mb(px(4.))
                            .face(Face(16., 23.))
                            .semibold()
                            .text_color(p.text)
                            .child(title),
                    )
                    .child(div().face(Face(14., 21.)).text_color(p.mute).child(words))
            }))
    }

    /// What was found so far, and what can be done about it.
    fn state(&self, cx: &Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let mark = match self.found {
            Found::Nothing | Found::Gone => div()
                .flex_none()
                .size(px(12.))
                .rounded_full()
                .border_3()
                .border_color(p.wait)
                .into_any_element(),
            Found::Piano => div()
                .flex_none()
                .size(px(12.))
                .rounded_full()
                .bg(p.ok)
                .into_any_element(),
            Found::Key => icon(Icon::Check)
                .size(px(20.))
                .text_color(p.ok)
                .into_any_element(),
        };
        let button = match self.found {
            Found::Key => Button::primary("connect-play", "Go and play")
                .on_click(cx.listener(|_, _, _, cx| cx.emit(Back))),
            _ => Button::secondary(
                "connect-look",
                if self.looking {
                    "Looking…"
                } else {
                    "Look again"
                },
            )
            .disabled(self.looking)
            .on_click(cx.listener(|this, _, _, cx| this.look_again(cx))),
        };
        let (so, then) = self.found.said();
        div()
            .id("connect-state")
            .aria_label(format!("{so} {then}"))
            .min_h(px(64.))
            .px(px(22.))
            .py(px(12.))
            .rounded(px(16.))
            .border_1()
            .border_color(p.line2)
            .flex()
            .items_center()
            .gap(px(14.))
            .child(mark)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_wrap()
                    .gap_x(px(5.))
                    .face(display::BODY)
                    .text_color(p.text)
                    .child(div().semibold().child(so))
                    .child(div().text_color(p.mute).child(then)),
            )
            .child(button)
            .test_support()
    }

    fn tips(cx: &Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let tip = |title: &'static str, words: &'static str| {
            div()
                .flex_1()
                .min_w(px(260.))
                .flex()
                .flex_col()
                .items_start()
                .gap(px(4.))
                .face(Face(14.5, 22.))
                .child(
                    div()
                        .face(display::BODY)
                        .semibold()
                        .text_color(p.text)
                        .child(title),
                )
                .child(div().text_color(p.mute).child(words))
        };
        let link = div()
            .id("connect-settings")
            .aria_label("choose the piano in Settings")
            .cursor_pointer()
            .medium()
            .border_b_1()
            .child("choose the piano in Settings")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenSettings)));
        let link = hoverable(link, move |link, hover| {
            link.text_color(mix(p.mute, p.text, hover))
                .border_color(mix(p.line2, p.text, hover))
        });
        div()
            .mt(px(28.))
            .flex()
            .flex_wrap()
            .gap(px(32.))
            .child(
                tip(
                    "Plugged in, but not found?",
                    "Try another cable: some only charge, and cannot send your notes. Then close \
                     other music programs.",
                )
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .text_color(p.mute)
                        .child(div().mr(px(4.)).child("You can also"))
                        .child(link)
                        .child("."),
                ),
            )
            .child(tip(
                "No USB socket on your piano?",
                "Play along with the screen all the same. Gamme cannot hear you, so it waits for \
                 nothing and marks nothing.",
            ))
    }
}

impl Render for ConnectPage {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (this, that) = (cx.entity().downgrade(), cx.entity().downgrade());
        Doc::new(
            "connect",
            &self.focus,
            self.from,
            "Connect your piano",
            "Any digital piano or keyboard with a USB socket works.",
        )
        .on_back(move |_, cx| {
            this.update(cx, |_, cx| cx.emit(Back)).ok();
        })
        .on_piano(move |_, cx| {
            that.update(cx, |_, cx| cx.emit(OpenPiano)).ok();
        })
        .child(Self::steps(cx))
        .child(self.state(cx))
        .child(Self::tips(cx))
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{TestAppContext, VisualTestContext, px, size};

    use super::{Back, ConnectPage, EVERY, Found, LOOKS, OpenSettings};
    use crate::config::{self, Settings};
    use crate::doc_page::testing::{SIZES, click_the_last};
    use crate::midi_in::MidiIn;
    use crate::midi_out::testing::FakePorts;
    use crate::theme;

    const PIANO: &str = "Stage Keys MIDI 1 40:0";
    const KEY: [u8; 3] = [0x90, 60, 100];

    const LOOKING: &str = "Looking for a piano. None found yet.";
    const FOUND: &str = "Piano found. Press any key, to check that Gamme hears it.";
    const HEARD: &str = "Piano found. Gamme heard your key.";
    const GONE: &str = "Your piano was unplugged. Plug it in again: it is found on its own.";

    type Asked = Rc<RefCell<Vec<&'static str>>>;

    /// The page, of the settings kept in `config`, on these ports, and what it asked for.
    fn page<'a>(
        config: &Path,
        ports: &Arc<FakePorts>,
        cx: &'a mut TestAppContext,
    ) -> (Asked, &'a mut VisualTestContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let chosen = config::read(config).unwrap().midi_in;
        let midi_in = MidiIn::start(ports.clone(), move || chosen);
        let config = Some(config.to_owned());
        let (page, cx) =
            cx.add_window_view(|window, cx| ConnectPage::new(config, "Home", midi_in, window, cx));
        cx.simulate_resize(size(px(1_100.), px(700.)));
        let asked = Asked::default();
        let (back, settings) = (asked.clone(), asked.clone());
        cx.update(|_, cx| {
            cx.subscribe(&page, move |_, _: &Back, _| back.borrow_mut().push("back"))
                .detach();
            cx.subscribe(&page, move |_, _: &OpenSettings, _| {
                settings.borrow_mut().push("settings")
            })
            .detach();
        });
        cx.run_until_parked();
        (asked, cx)
    }

    /// Waits for MIDI in's own thread, then for the page to say so.
    fn says(cx: &mut VisualTestContext, words: &str) {
        let started = Instant::now();
        loop {
            cx.executor().advance_clock(EVERY);
            cx.run_until_parked();
            if cx.update(|window, _| window.try_find_by_label(words).is_some()) {
                return;
            }
            assert!(
                started.elapsed() < Duration::from_secs(10),
                "waited for: {words}"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn there(cx: &mut VisualTestContext, id: &'static str) -> bool {
        cx.update(|window, _| window.try_find(id).is_some())
    }

    #[gpui_kit::test]
    fn no_piano_then_one_then_its_key_then_none_are_each_said(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let ports = Arc::new(FakePorts::new(&[], &[]));
        let (asked, cx) = page(folder.path(), &ports, cx);
        says(cx, LOOKING);
        assert!(there(cx, "connect-look") && !there(cx, "connect-play"));

        ports.plug_input(PIANO, "40:0");
        says(cx, FOUND);
        assert!(!there(cx, "connect-play"), "its keys are not heard yet");

        assert!(ports.send_from(PIANO, &KEY));
        says(cx, HEARD);
        // It stays so once the key is up.
        assert!(ports.send_from(PIANO, &[0x80, 60, 0]));
        for _ in 0..5 {
            says(cx, HEARD);
        }

        ports.unplug_input(PIANO);
        says(cx, GONE);
        assert!(there(cx, "connect-look") && !there(cx, "connect-play"));

        // Again, a piano plugged back is not one whose keys are heard.
        ports.plug_input(PIANO, "40:0");
        says(cx, FOUND);
        assert!(ports.send_from(PIANO, &KEY));
        says(cx, HEARD);
        cx.update(|window, cx| window.click("connect-play", cx));
        cx.run_until_parked();
        assert_eq!(*asked.borrow(), ["back"]);
    }

    #[gpui_kit::test]
    fn look_again_repairs_a_dead_connection_and_keeps_the_piano_chosen(cx: &mut TestAppContext) {
        const OTHER: &str = "Other Keys MIDI 1 41:0";
        let folder = tempfile::tempdir().unwrap();
        let mut settings = Settings::default();
        settings.midi_in = Some("Stage Keys MIDI 1".to_owned());
        config::save(folder.path(), &settings).unwrap();
        let ports = Arc::new(FakePorts::new(&[], &[PIANO, OTHER]));
        let (_, cx) = page(folder.path(), &ports, cx);
        says(cx, FOUND);
        assert!(!ports.send_from(OTHER, &KEY), "not the one chosen");
        ports.replug_input_unseen(PIANO);
        assert!(!ports.send_from(PIANO, &KEY), "dead");

        cx.update(|window, cx| window.click("connect-look", cx));
        cx.run_until_parked();
        let started = Instant::now();
        while !ports.send_from(PIANO, &KEY) {
            assert!(started.elapsed() < Duration::from_secs(10), "no repair");
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!ports.send_from(OTHER, &KEY), "still not the one chosen");
        says(cx, HEARD);
        cx.executor().advance_clock(LOOKS);
        cx.run_until_parked();
        says(cx, HEARD);
        assert_eq!(config::read(folder.path()).unwrap(), settings);
    }

    #[gpui_kit::test]
    fn the_way_back_says_where_it_leads_and_escape_goes_there_too(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let ports = Arc::new(FakePorts::new(&[], &[]));
        let (asked, cx) = page(folder.path(), &ports, cx);
        assert!(cx.update(|window, _| window.try_find_by_label("Home").is_some()));
        cx.update(|window, cx| window.click("connect-back", cx));
        cx.simulate_keystrokes("space escape");
        assert_eq!(*asked.borrow(), ["back", "back"]);
    }

    #[gpui_kit::test]
    fn the_last_link_is_scrolled_to_and_opens_the_settings(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let ports = Arc::new(FakePorts::new(&[], &[]));
        let (asked, cx) = page(folder.path(), &ports, cx);
        for (at, size) in SIZES.into_iter().enumerate() {
            click_the_last(cx, size, "connect-settings");
            assert_eq!(*asked.borrow(), vec!["settings"; at + 1]);
        }
    }

    #[test]
    fn a_piano_is_gone_only_once_it_was_there() {
        let nothing = Found::Nothing;
        assert_eq!(nothing.then(false, false), Found::Nothing);
        assert_eq!(nothing.then(true, false), Found::Piano);
        assert_eq!(nothing.then(true, true), Found::Key);
        assert_eq!(Found::Key.then(true, false), Found::Key);
        for was in [Found::Piano, Found::Key, Found::Gone] {
            assert_eq!(was.then(false, false), Found::Gone);
        }
        assert_eq!(Found::Gone.then(true, false), Found::Piano);
    }
}
