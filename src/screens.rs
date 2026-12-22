//! The window's screens and the way between them: the home screen, a piece played, the
//! repositories' pages and the settings. A row opens its piece, the home screen's buttons the
//! repositories and the settings; the way back of each (or Escape) comes home, whose list is read
//! again (the piece played is now first).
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

use crate::home::{self, Home};
use crate::library::Piece;
use crate::midi_in::MidiIn;
use crate::midi_out::{Alsa, Ports};
use crate::play_screen::{self, Opening, PlayScreen};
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
    _asked: [Subscription; 3],
}

impl Screens {
    /// The home screen, or `opening` played over it; `here` is the build that runs.
    pub fn new(
        opening: Option<Opening>,
        here: Option<Here>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let toasts = cx.new(ToastStack::new);
        let playing = opening.is_some();
        let updates = cx.new(|cx| Updates::new(here, paths::config(), playing, cx));
        let shelf = cx.new(Shelf::new);
        let home = cx.new(|cx| Home::new(shelf.clone(), updates.clone(), cx));
        let play = cx.subscribe_in(&shelf, window, |this, _, Play(piece), window, cx| {
            this.play_piece(piece, window, cx);
        });
        let open_repositories = cx.subscribe_in(
            &home,
            window,
            |this, _, home::OpenRepositories, window, cx| this.repositories(window, cx),
        );
        let open_settings =
            cx.subscribe_in(&home, window, |this, _, home::OpenSettings, window, cx| {
                this.settings(window, cx)
            });
        let ports: Arc<dyn Ports> = Arc::new(Alsa::default());
        // The settings are a file read: on MIDI in's own thread.
        let midi_in = MidiIn::start(ports.clone(), || config::load().0.midi_in);
        let mut screens = Self {
            home,
            shelf,
            screen: Screen::Home,
            ports,
            midi_in,
            toasts,
            updates,
            _asked: [play, open_repositories, open_settings],
        };
        if let Some(opening) = opening {
            screens.play(opening, window, cx);
        }
        screens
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
        let (ports, midi_in) = (self.ports.clone(), self.midi_in.clone());
        let screen = cx.new(|cx| PlayScreen::new(opening, ports, &midi_in, window, cx));
        let back = cx.subscribe(&screen, |this, _, play_screen::Back, cx| this.home(cx));
        self.screen = Screen::Play {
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
        // The play screen goes, and its piano with it.
        self.screen = Screen::Home;
        self.updates
            .update(cx, |updates, cx| updates.set_playing(false, cx));
        self.shelf.update(cx, |shelf, cx| shelf.refresh(cx));
        cx.notify();
    }
}

impl Render for Screens {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let screen = match &self.screen {
            Screen::Home => self.home.clone().into_any_element(),
            Screen::Play { screen, .. } => screen.clone().into_any_element(),
            Screen::Repositories { screen, .. } => screen.clone().into_any_element(),
            Screen::Settings { screen, .. } => screen.clone().into_any_element(),
        };
        div().size_full().child(screen).child(self.toasts.clone())
    }
}
