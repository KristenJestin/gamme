//! The window's screens and the way between them: the home screen, a piece played, the
//! repositories' pages, the help and the settings. A row opens its piece, the home screen's buttons
//! the repositories, the help and the settings; the way back of each (or Escape) comes home, whose
//! list is read again (the piece played is now first).
//!
//! The library and the repositories (`shelf.rs`) are one for the window: a download goes on
//! whichever screen shows. A piece downloaded to be played opens only from the screens that list
//! pieces: it never takes the place of the one being played.
//!
//! The toasts are the window's: one stack above whichever screen shows; MIDI in (`midi_in.rs`)
//! too, which listens to the keyboards for as long as the window is open, whichever screen shows.

use std::sync::Arc;

use gpui_design_system::{Toast, ToastStack, toast};
use gpui_kit::*;

use crate::daily::{self, Clock, Daily};
use crate::help::{self, HelpPage};
use crate::home::{self, Home};
use crate::library::Piece;
use crate::midi_in::MidiIn;
use crate::midi_out::{Alsa, Ports};
use crate::play_screen::{self, Opening, PlayScreen};
use crate::progress::Store;
use crate::repositories_page::{self, RepositoriesPage};
use crate::settings::{self, SettingsPage};
use crate::shelf::{Play, Shelf};
use crate::update::Here;
use crate::updates::Updates;
use crate::{config, paths};

enum Screen {
    Home,
    Play {
        screen: Entity<PlayScreen>,
        _back: Subscription,
    },
    Repositories {
        screen: Entity<RepositoriesPage>,
        _back: Subscription,
    },
    Help {
        screen: Entity<HelpPage>,
        _back: Subscription,
    },
    Settings {
        screen: Entity<SettingsPage>,
        _back: Subscription,
    },
}

pub struct Screens {
    home: Entity<Home>,
    shelf: Entity<Shelf>,
    screen: Screen,
    /// The machine's MIDI ports, one client for the screens that list or use them.
    ports: Arc<dyn Ports>,
    /// The player's keyboards, to the play screen; the settings page chooses which.
    midi_in: MidiIn,
    toasts: Entity<ToastStack>,
    /// A newer build looked for, said and installed; told when a piece is open.
    updates: Entity<Updates>,
    _asked: [Subscription; 4],
}

impl Screens {
    /// The home screen, or `opening` played over it; `here` is the build that runs.
    pub fn new(
        opening: Option<Opening>,
        here: Option<Here>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let playing = opening.is_some();
        let updates = cx.new(|cx| Updates::new(here, paths::config(), playing, cx));
        let shelf = cx.new(Shelf::new);
        let ports: Arc<dyn Ports> = Arc::new(Alsa::default());
        // The settings are a file read: on MIDI in's own thread.
        let midi_in = MidiIn::start(ports.clone(), || config::load().0.midi_in);
        let keyboard = midi_in.clone();
        let listening = move || keyboard.listening_to_any();
        let daily = cx.new(|cx| Daily::new(Store::open(), Clock::local(), listening, cx));
        daily::share(daily, cx);
        let mut screens = Self::with(shelf, updates, ports, midi_in, window, cx);
        if let Some(opening) = opening {
            screens.play(opening, window, cx);
        }
        screens
    }

    /// The home screen, on what the window shares.
    pub fn with(
        shelf: Entity<Shelf>,
        updates: Entity<Updates>,
        ports: Arc<dyn Ports>,
        midi_in: MidiIn,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let toasts = cx.new(ToastStack::new);
        let home = cx.new(|cx| Home::new(shelf.clone(), updates.clone(), cx));
        let play = cx.subscribe_in(&shelf, window, |this, _, Play(piece), window, cx| {
            this.play_piece(piece, window, cx);
        });
        let open_repositories = cx.subscribe_in(
            &home,
            window,
            |this, _, home::OpenRepositories, window, cx| this.repositories(window, cx),
        );
        let open_help = cx.subscribe_in(&home, window, |this, _, home::OpenHelp, window, cx| {
            this.help(window, cx)
        });
        let open_settings =
            cx.subscribe_in(&home, window, |this, _, home::OpenSettings, window, cx| {
                this.settings(window, cx)
            });
        Self {
            home,
            shelf,
            screen: Screen::Home,
            ports,
            midi_in,
            toasts,
            updates,
            _asked: [play, open_repositories, open_help, open_settings],
        }
    }

    fn play_piece(&mut self, piece: &Piece, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.screen, Screen::Home | Screen::Repositories { .. }) {
            toast(Toast::success("Downloaded ").quoted_title(&piece.title), cx);
            return;
        }
        if let Some(library) = self.shelf.read(cx).library().cloned() {
            self.play(Opening::piece(library, piece.clone()), window, cx);
        }
    }

    fn repositories(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shelf = self.shelf.clone();
        let screen = cx.new(|cx| RepositoriesPage::new(shelf, window, cx));
        let back = cx.subscribe(&screen, |this, _, repositories_page::Back, cx| {
            this.home(cx)
        });
        self.screen = Screen::Repositories {
            screen,
            _back: back,
        };
        cx.notify();
    }

    fn play(&mut self, opening: Opening, window: &mut Window, cx: &mut Context<Self>) {
        self.updates
            .update(cx, |updates, cx| updates.set_playing(true, cx));
        self.home.update(cx, |home, _| home.close_update());
        if let Some(daily) = daily::current(cx) {
            daily.update(cx, |daily, cx| daily.open(cx));
        }
        let (ports, midi_in) = (self.ports.clone(), self.midi_in.clone());
        let screen = cx.new(|cx| PlayScreen::new(opening, ports, &midi_in, window, cx));
        self.show(screen, cx);
    }

    /// A piece's screen, until its way back is asked for.
    pub fn show(&mut self, screen: Entity<PlayScreen>, cx: &mut Context<Self>) {
        let back = cx.subscribe(&screen, |this, _, play_screen::Back, cx| this.home(cx));
        self.screen = Screen::Play {
            screen,
            _back: back,
        };
        cx.notify();
    }

    fn help(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let screen = cx.new(|cx| HelpPage::new(window, cx));
        let back = cx.subscribe(&screen, |this, _, help::Back, cx| this.home(cx));
        self.screen = Screen::Help {
            screen,
            _back: back,
        };
        cx.notify();
    }

    fn settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (ports, midi_in) = (self.ports.clone(), self.midi_in.clone());
        let updates = self.updates.clone();
        let screen = cx.new(|cx| SettingsPage::new(ports, midi_in, updates, window, cx));
        let back = cx.subscribe(&screen, |this, _, settings::Back, cx| this.home(cx));
        self.screen = Screen::Settings {
            screen,
            _back: back,
        };
        cx.notify();
    }

    fn home(&mut self, cx: &mut Context<Self>) {
        let saving = match &self.screen {
            Screen::Play { screen, .. } => screen.read(cx).saving(),
            _ => Vec::new(),
        };
        // The play screen goes, and its piano with it.
        self.screen = Screen::Home;
        self.updates
            .update(cx, |updates, cx| updates.set_playing(false, cx));
        self.shelf
            .update(cx, |shelf, cx| shelf.refresh_after(saving, cx));
        if let Some(daily) = daily::current(cx) {
            daily.update(cx, |daily, cx| daily.leave(cx));
        }
        cx.notify();
    }
}

impl Render for Screens {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let screen = match &self.screen {
            Screen::Home => self.home.clone().into_any_element(),
            Screen::Play { screen, .. } => screen.clone().into_any_element(),
            Screen::Repositories { screen, .. } => screen.clone().into_any_element(),
            Screen::Help { screen, .. } => screen.clone().into_any_element(),
            Screen::Settings { screen, .. } => screen.clone().into_any_element(),
        };
        div().size_full().child(screen).child(self.toasts.clone())
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::sync::Arc;

    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, px, size};

    use super::Screens;
    use crate::midi_in::MidiIn;
    use crate::midi_out::testing::FakePorts;
    use crate::repositories::testing::World;
    use crate::shelf::Shelf;
    use crate::updates::Updates;
    use crate::{pixel, theme};

    #[gpui_kit::test]
    fn the_help_opens_from_the_home_screen_and_each_way_back_returns_there(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
            pixel::register(cx);
        });
        let world = World::new();
        let (library, store) = (world.library().clone(), world.store().clone());
        let repositories = world.repositories.clone();
        let shelf = cx.new(|cx| Shelf::with(Some(library), Some(repositories), Some(store), cx));
        let updates = cx.new(|cx| Updates::new(None, None, false, cx));
        let ports = Arc::new(FakePorts::new(&[], &[]));
        let midi_in = MidiIn::start(ports.clone(), || None);
        let (_, cx) = cx.add_window_view(|window, cx| {
            Screens::with(shelf, updates, ports, midi_in, window, cx)
        });
        // As high as the whole page: its end is reached without scrolling (`help.rs` scrolls).
        cx.simulate_resize(size(px(1_100.), px(4_000.)));
        // Whether the home screen shows, and whether the help does.
        let shows = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, _| ["home-help", "help-end"].map(|id| window.try_find(id).is_some()))
        };
        assert_eq!(shows(cx), [true, false]);
        for back in ["help-back", "help-end", "escape"] {
            cx.update(|window, cx| window.click("home-help", cx));
            assert_eq!(shows(cx), [false, true], "before {back}");
            match back {
                "escape" => cx.simulate_keystrokes(back),
                button => cx.update(|window, cx| window.click(button, cx)),
            }
            assert_eq!(shows(cx), [true, false], "after {back}");
        }
    }
}
