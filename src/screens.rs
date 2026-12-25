//! The window's screens and the way between them: the home screen, the page of the pieces, the page of
//! one, a piece played, the repositories' pages, the help, the settings, the connection of a piano and
//! About. A piece clicked, wherever it
//! is listed, opens its page (`piece_page.rs`), where the way to play it is chosen; the home screen's
//! button goes on with the piece played last without it. The way back of each (or Escape) comes home,
//! whose library is read again (the piece played is now first); that of the repositories, to the page of
//! the pieces; that of a piece's page, of the help, of the settings, of the connection and of About, to
//! where each was opened from; and that of a piece played, to its page, wherever it was opened from: a file
//! that is not in the library has none, and comes home. A piece they were opened over is there again as it
//! was left.
//!
//! The library and the repositories (`shelf.rs`) are one for the window: a download goes on
//! whichever screen shows. A piece downloaded to be played opens only from the screens that list
//! pieces: it never takes the place of the one being played.
//!
//! The toasts are the window's: one stack above whichever screen shows; MIDI in (`midi_in.rs`)
//! too, which listens to the keyboards for as long as the window is open, whichever screen shows. So is
//! what looks for the settings changed elsewhere (`settings_watch.rs`).

use std::sync::Arc;

use gpui_design_system::{Toast, ToastStack, toast};
use gpui_kit::*;

use crate::about::{self, AboutPage};
use crate::connect::{self, ConnectPage};
use crate::daily::{self, Clock, Daily};
use crate::doc_page::OpenPiano;
use crate::exercise_card::Given;
use crate::help::{self, HelpPage};
use crate::home::{self, Home};
use crate::library::Piece;
use crate::listening::Output;
use crate::midi_in::MidiIn;
use crate::midi_out::{Alsa, Ports};
use crate::offers::{self, Offers};
use crate::piano_here::{self, PianoHere};
use crate::piece_page::{self, PiecePage};
use crate::pieces_page::{self, PiecesPage};
use crate::play_screen::{self, Opening, PlayScreen};
use crate::progress::Store;
use crate::repositories_page::{self, RepositoriesPage};
use crate::settings::{self, Folders, SettingsPage};
use crate::settings_watch::{self, Input, Seen};
use crate::shelf::{Listen, Play, Shelf};
use crate::soundfont::Font;
use crate::update::Here;
use crate::updates::Updates;
use crate::way::Way;
use crate::{config, effects, exercises, paths};

enum Screen {
    Home,
    Pieces,
    Piece {
        screen: Entity<PiecePage>,
        /// Where it was opened from, and what had the keyboard there.
        from: Box<Screen>,
        focus: Option<FocusHandle>,
        _asked: [Subscription; 3],
    },
    Play {
        screen: Entity<PlayScreen>,
        /// The piece's page it was opened from, or the home screen.
        from: Box<Screen>,
        _asked: [Subscription; 3],
    },
    Repositories {
        screen: Entity<RepositoriesPage>,
        _asked: [Subscription; 2],
    },
    Help {
        screen: Entity<HelpPage>,
        /// Where it was opened from, as for the three below.
        from: Box<Screen>,
        _asked: [Subscription; 2],
    },
    Settings {
        screen: Entity<SettingsPage>,
        from: Box<Screen>,
        _asked: [Subscription; 4],
    },
    Connect {
        screen: Entity<ConnectPage>,
        from: Box<Screen>,
        _asked: [Subscription; 3],
    },
    About {
        screen: Entity<AboutPage>,
        from: Box<Screen>,
        _asked: [Subscription; 2],
    },
}

impl Screen {
    /// As a way back to it says it.
    fn name(&self) -> &'static str {
        match self {
            Screen::Pieces => "Pieces",
            Screen::Piece { .. } | Screen::Play { .. } => "Piece",
            Screen::Repositories { .. } => "More pieces",
            Screen::Settings { .. } => "Settings",
            Screen::Connect { .. } => "Connect your piano",
            Screen::About { .. } => "About",
            Screen::Help { .. } => "Help",
            Screen::Home => "Home",
        }
    }

    /// What a page that is read or set was opened from.
    fn from(&self) -> Option<&Screen> {
        match self {
            Screen::Help { from, .. }
            | Screen::Settings { from, .. }
            | Screen::Connect { from, .. }
            | Screen::About { from, .. } => Some(from),
            _ => None,
        }
    }

    fn into_from(self) -> Screen {
        match self {
            Screen::Help { from, .. }
            | Screen::Settings { from, .. }
            | Screen::Connect { from, .. }
            | Screen::About { from, .. } => *from,
            _ => Screen::Home,
        }
    }
}

pub struct Screens {
    home: Entity<Home>,
    pieces: Entity<PiecesPage>,
    shelf: Entity<Shelf>,
    screen: Screen,
    /// The machine's MIDI ports, one client for the screens that list or use them.
    ports: Arc<dyn Ports>,
    /// The player's keyboards, to the play screen; the settings page chooses which.
    midi_in: MidiIn,
    toasts: Entity<ToastStack>,
    /// A newer build looked for, said and installed; told when a piece is open.
    updates: Entity<Updates>,
    /// Where the settings are kept.
    folders: Folders,
    _asked: [Subscription; 13],
}

impl Screens {
    /// The home screen, or `opening` played over it; `here` is the build that runs, and `seen` the files of
    /// the settings it started with.
    pub fn new(
        opening: Option<Opening>,
        here: Option<Here>,
        seen: Seen,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let playing = opening.is_some();
        let updates = cx.new(|cx| Updates::new(here, paths::config(), playing, cx));
        let shelf = cx.new(Shelf::new);
        let ports: Arc<dyn Ports> = Arc::new(Alsa::default());
        // The settings are a file read: on MIDI in's own thread.
        let input = Input::default();
        cx.set_global(input.clone());
        let midi_in = MidiIn::start(ports.clone(), move || {
            let chosen = config::load().0.midi_in;
            input.set(chosen.clone());
            chosen
        });
        let keyboard = midi_in.clone();
        let listening = move || keyboard.listening_to_any();
        let daily = cx.new(|cx| Daily::new(Store::open(), Clock::local(), listening, cx));
        daily::share(daily, cx);
        let offers = cx.new(|cx| Offers::new(exercises::folder(), cx));
        offers::share(offers, cx);
        let mut screens = Self::with(shelf, updates, ports, midi_in, window, cx);
        settings_watch::start(&screens.folders, seen, cx);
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
        let keyboard = midi_in.clone();
        let here = cx.new(|cx| PianoHere::new(move || keyboard.listening_to_any(), cx));
        piano_here::share(here, cx);
        let home = cx.new(|cx| Home::new(shelf.clone(), updates.clone(), cx));
        let heard_on = Output::chosen(ports.clone());
        let pieces = cx.new(|cx| PiecesPage::new(shelf.clone(), updates.clone(), heard_on, cx));
        let play = cx.subscribe_in(&shelf, window, |this, _, Play(piece), window, cx| {
            this.piece(piece, window, cx);
        });
        let listen = cx.subscribe_in(&shelf, window, |this, _, Listen(piece, at), window, cx| {
            this.listen(piece, *at, window, cx);
        });
        let carry_on = cx.subscribe_in(
            &home,
            window,
            |this, _, home::CarryOn(piece), window, cx| {
                this.play_piece(piece, Way::Guide, 0., None, window, cx);
            },
        );
        let start_exercise = cx.subscribe_in(
            &home,
            window,
            |this, _, home::StartExercise(piece, way, given), window, cx| {
                this.play_piece(piece, *way, 0., Some(given.clone()), window, cx);
            },
        );
        let open_pieces = cx.subscribe_in(
            &home,
            window,
            |this, _, home::OpenPieces(level), window, cx| this.pieces(*level, window, cx),
        );
        let open_yours = cx.subscribe_in(&home, window, |this, _, home::OpenYours, window, cx| {
            this.home.update(cx, |home, cx| home.leave(cx));
            this.pieces
                .update(cx, |page, cx| page.enter_yours(window, cx));
            this.screen = Screen::Pieces;
            cx.notify();
        });
        let import = cx.subscribe_in(&home, window, |this, _, home::Import(paths), window, cx| {
            this.pieces(None, window, cx);
            let paths = paths.clone();
            this.pieces.update(cx, |page, cx| page.import(paths, cx));
        });
        let leave_pieces = cx.subscribe(&pieces, |this, _, pieces_page::Back, cx| this.home(cx));
        let open_repositories = cx.subscribe_in(
            &pieces,
            window,
            |this, _, pieces_page::OpenRepositories, window, cx| this.repositories(window, cx),
        );
        let pieces_piano =
            cx.subscribe_in(&pieces, window, |this, _, _: &OpenPiano, window, cx| {
                this.piano(window, cx)
            });
        let open_help = cx.subscribe_in(&home, window, |this, _, home::OpenHelp, window, cx| {
            this.help(window, cx)
        });
        let open_settings =
            cx.subscribe_in(&home, window, |this, _, home::OpenSettings, window, cx| {
                this.settings(window, cx)
            });
        let open_piano = cx.subscribe_in(&home, window, |this, _, _: &OpenPiano, window, cx| {
            this.piano(window, cx)
        });
        Self {
            home,
            pieces,
            shelf,
            screen: Screen::Home,
            ports,
            midi_in,
            toasts,
            updates,
            folders: Folders::own(),
            _asked: [
                play,
                listen,
                carry_on,
                start_exercise,
                open_pieces,
                open_yours,
                import,
                leave_pieces,
                open_repositories,
                pieces_piano,
                open_help,
                open_settings,
                open_piano,
            ],
        }
    }

    /// Whether a piece is on screen: not one another page covers.
    pub fn is_on_a_piece(&self) -> bool {
        matches!(self.screen, Screen::Play { .. })
    }

    /// The settings' page, shown or under those opened from it.
    fn settings_page(&self) -> Option<&Entity<SettingsPage>> {
        let mut pages = std::iter::successors(Some(&self.screen), |page| page.from());
        pages.find_map(|page| match page {
            Screen::Settings { screen, .. } => Some(screen),
            _ => None,
        })
    }

    /// Uses the settings as they are kept now, changed elsewhere (`settings_watch.rs`). Those a piece is
    /// made with are read as it opens, or comes back.
    pub fn take_settings(&mut self, settings: config::Settings, cx: &mut Context<Self>) {
        let input = cx.default_global::<Input>().clone();
        if input.is_other(settings.midi_in.as_deref()) {
            input.set(settings.midi_in.clone());
            self.midi_in.choose(settings.midi_in.clone());
        }
        effects::take(settings.effects, cx);
        let checks = settings.check_updates;
        self.updates
            .update(cx, |updates, cx| updates.set_checks(checks, cx));
        if let Some(page) = self.settings_page() {
            page.update(cx, |page, cx| page.take(settings, cx));
        }
    }

    /// [`Updates::look_at_channel`].
    pub fn look_at_channel(&self, cx: &mut Context<Self>) -> Task<()> {
        self.updates
            .update(cx, |updates, cx| updates.look_at_channel(cx))
    }

    /// Opens the page of a piece, over the list it was asked from.
    fn piece(&mut self, piece: &Piece, window: &mut Window, cx: &mut Context<Self>) {
        let from = match self.screen {
            Screen::Home => "Home",
            Screen::Pieces => "Pieces",
            Screen::Repositories { .. } => "More pieces",
            _ => {
                toast(Toast::success("Downloaded ").quoted_title(&piece.title), cx);
                return;
            }
        };
        self.home.update(cx, |home, cx| home.leave(cx));
        let focus = window.focused(cx);
        let (piece, shelf) = (piece.clone(), self.shelf.clone());
        let screen = cx.new(|cx| PiecePage::new(piece, from, shelf, window, cx));
        let back = cx.subscribe_in(&screen, window, |this, _, piece_page::Back, window, cx| {
            this.leave_piece(window, cx)
        });
        let piano = cx.subscribe_in(&screen, window, |this, _, _: &OpenPiano, window, cx| {
            this.piano(window, cx)
        });
        let open = cx.subscribe_in(
            &screen,
            window,
            |this, page, piece_page::Open(way), window, cx| {
                let page = page.read(cx);
                let (piece, own) = (page.piece().clone(), page.own());
                // As the page shows it, though it could not be saved.
                if let Some(opening) = this.opening(&piece, *way, cx) {
                    let own = Some(own);
                    this.play(Opening { own, ..opening }, window, cx);
                }
            },
        );
        self.screen = Screen::Piece {
            screen,
            from: Box::new(std::mem::replace(&mut self.screen, Screen::Home)),
            focus,
            _asked: [back, piano, open],
        };
        cx.notify();
    }

    /// Back from the page of a piece to where it was opened from.
    fn leave_piece(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.screen, Screen::Home) {
            Screen::Piece { from, focus, .. } if !matches!(*from, Screen::Home) => {
                self.return_to(*from, window, cx);
                if let Some(focus) = focus {
                    window.focus(&focus, cx);
                }
            }
            _ => self.home(cx),
        }
    }

    /// Shows again, as it was left, the page another was opened from.
    fn return_to(&mut self, from: Screen, window: &mut Window, cx: &mut Context<Self>) {
        match &from {
            Screen::Pieces => self
                .pieces
                .update(cx, |page, cx| page.enter(None, window, cx)),
            Screen::Piece { screen, .. } => screen.update(cx, |page, cx| page.enter(window, cx)),
            Screen::Repositories { screen, .. } => {
                screen.update(cx, |page, cx| page.enter(window, cx));
            }
            Screen::Play { screen, .. } => {
                screen.update(cx, |piece, cx| piece.come_back(window, cx));
            }
            Screen::Help { screen, .. } => screen.update(cx, |page, cx| page.enter(window, cx)),
            Screen::Settings { screen, .. } => screen.update(cx, |page, cx| page.enter(window, cx)),
            Screen::Connect { screen, .. } => screen.update(cx, |page, cx| page.enter(window, cx)),
            Screen::About { screen, .. } => screen.update(cx, |page, cx| page.enter(window, cx)),
            _ => return self.home(cx),
        }
        self.screen = from;
        cx.notify();
    }

    /// A piece to be listened to, from `at`: one never played has its page first, as it says how.
    fn listen(&mut self, piece: &Piece, at: f64, window: &mut Window, cx: &mut Context<Self>) {
        match piece.last_played {
            Some(_) if matches!(self.screen, Screen::Home) => {
                self.play_piece(piece, Way::HearNext, at, None, window, cx);
            }
            _ => self.piece(piece, window, cx),
        }
    }

    /// Opens a piece on the play screen this way, for an `exercise` or not; `at`, where it starts when
    /// nothing else says it.
    fn play_piece(
        &mut self,
        piece: &Piece,
        way: Way,
        at: f64,
        exercise: Option<Box<Given>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(opening) = self.opening(piece, way, cx) {
            let opening = Opening {
                at,
                exercise,
                ..opening
            };
            self.play(opening, window, cx);
        }
    }

    /// What opens a piece of the library this way.
    fn opening(&self, piece: &Piece, way: Way, cx: &App) -> Option<Opening> {
        let library = self.shelf.read(cx).library().cloned()?;
        Some(Opening {
            way: Some(way),
            ..Opening::piece(library, piece.clone())
        })
    }

    /// The page of the pieces, at a level or not.
    fn pieces(&mut self, level: Option<u8>, window: &mut Window, cx: &mut Context<Self>) {
        self.home.update(cx, |home, cx| home.leave(cx));
        self.pieces
            .update(cx, |page, cx| page.enter(level, window, cx));
        self.screen = Screen::Pieces;
        cx.notify();
    }

    fn repositories(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shelf = self.shelf.clone();
        let screen = cx.new(|cx| RepositoriesPage::new(shelf, window, cx));
        let back = cx.subscribe_in(
            &screen,
            window,
            |this, _, repositories_page::Back, window, cx| this.pieces(None, window, cx),
        );
        let piano = cx.subscribe_in(&screen, window, |this, _, _: &OpenPiano, window, cx| {
            this.piano(window, cx)
        });
        self.screen = Screen::Repositories {
            screen,
            _asked: [back, piano],
        };
        cx.notify();
    }

    fn play(&mut self, opening: Opening, window: &mut Window, cx: &mut Context<Self>) {
        self.updates
            .update(cx, |updates, cx| updates.set_playing(true, cx));
        self.home.update(cx, |home, cx| home.leave(cx));
        if let Some(daily) = daily::current(cx) {
            daily.update(cx, |daily, cx| daily.open(cx));
        }
        self.open(opening, window, cx);
    }

    fn open(&mut self, opening: Opening, window: &mut Window, cx: &mut Context<Self>) {
        let (ports, midi_in) = (self.ports.clone(), self.midi_in.clone());
        let screen = cx.new(|cx| PlayScreen::new(opening, ports, &midi_in, window, cx));
        self.show(screen, window, cx);
    }

    /// A piece's screen, until its way back is asked for.
    pub fn show(
        &mut self,
        screen: Entity<PlayScreen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let back = cx.subscribe_in(&screen, window, |this, _, play_screen::Back, window, cx| {
            this.leave_play(window, cx)
        });
        let open = cx.subscribe_in(
            &screen,
            window,
            |this, screen, open: &play_screen::Open, window, cx| match open {
                play_screen::Open::Piano => this.piano(window, cx),
                play_screen::Open::Connect => this.connect(window, cx),
                play_screen::Open::Help => this.help(window, cx),
                play_screen::Open::Again => {
                    let opening = screen.read(cx).opening();
                    this.open(opening, window, cx);
                }
            },
        );
        let then = cx.subscribe_in(
            &screen,
            window,
            |this, _, then: &play_screen::Then, window, cx| match then {
                play_screen::Then::Exercise(next) => {
                    let (exercise, piece) = &**next;
                    this.home
                        .update(cx, |home, cx| home.start(exercise, piece, true, cx));
                }
                play_screen::Then::CarryOn(piece) => {
                    this.play_piece(piece, Way::Guide, 0., None, window, cx);
                }
                play_screen::Then::Choose => {
                    this.home(cx);
                    this.pieces(None, window, cx);
                }
            },
        );
        let from = match std::mem::replace(&mut self.screen, Screen::Home) {
            page @ Screen::Piece { .. } => Box::new(page),
            // The same piece again, or what an exercise done led to.
            Screen::Play { from, .. } => from,
            _ => Box::new(Screen::Home),
        };
        self.screen = Screen::Play {
            screen,
            from,
            _asked: [back, open, then],
        };
        cx.notify();
    }

    /// Back from a piece, to its page: the one it was opened from, or its own over the home screen.
    fn leave_play(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match std::mem::replace(&mut self.screen, Screen::Home) {
            Screen::Play { screen, from, .. } if matches!(*from, Screen::Piece { .. }) => {
                let saving = screen.read(cx).saving(cx);
                self.return_to(*from, window, cx);
                self.played(saving, cx);
            }
            played => {
                let piece = match &played {
                    Screen::Play { screen, .. } => screen.read(cx).opening().library,
                    _ => None,
                };
                self.screen = played;
                self.home(cx);
                if let Some((_, piece)) = piece {
                    self.piece(&piece, window, cx);
                }
            }
        }
    }

    fn help(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.cover(cx);
        let screen = cx.new(|cx| HelpPage::new(from, window, cx));
        let asked = [
            cx.subscribe_in(&screen, window, |this, _, help::Back, window, cx| {
                this.leave(window, cx)
            }),
            cx.subscribe_in(&screen, window, |this, _, _: &OpenPiano, window, cx| {
                this.piano(window, cx)
            }),
        ];
        self.screen = Screen::Help {
            screen,
            from: Box::new(std::mem::replace(&mut self.screen, Screen::Home)),
            _asked: asked,
        };
        cx.notify();
    }

    /// What is said of the piano was clicked: how to connect one when there is none, or the settings.
    fn piano(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match piano_here::is_here(cx) {
            Some(false) => self.connect(window, cx),
            _ => self.settings(window, cx),
        }
    }

    fn settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.back_to(|it| matches!(it, Screen::Settings { .. }), window, cx) {
            return;
        }
        let from = self.cover(cx);
        let (ports, midi_in) = (self.ports.clone(), self.midi_in.clone());
        let (updates, folders) = (self.updates.clone(), self.folders.clone());
        let screen =
            cx.new(|cx| SettingsPage::new(from, folders, ports, midi_in, updates, window, cx));
        let asked = [
            cx.subscribe_in(&screen, window, |this, _, settings::Back, window, cx| {
                this.leave(window, cx)
            }),
            cx.subscribe_in(
                &screen,
                window,
                |this, _, settings::OpenConnect, window, cx| this.connect(window, cx),
            ),
            cx.subscribe_in(
                &screen,
                window,
                |this, _, settings::OpenAbout(font), window, cx| this.about(*font, window, cx),
            ),
            cx.subscribe_in(&screen, window, |this, _, _: &OpenPiano, window, cx| {
                this.piano(window, cx)
            }),
        ];
        self.screen = Screen::Settings {
            screen,
            from: Box::new(std::mem::replace(&mut self.screen, Screen::Home)),
            _asked: asked,
        };
        cx.notify();
    }

    /// The page that helps to connect a piano.
    fn connect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.back_to(|it| matches!(it, Screen::Connect { .. }), window, cx) {
            return;
        }
        let from = self.cover(cx);
        let (config, midi_in) = (self.folders.config.clone(), self.midi_in.clone());
        let screen = cx.new(|cx| ConnectPage::new(config, from, midi_in, window, cx));
        let asked = [
            cx.subscribe_in(&screen, window, |this, _, connect::Back, window, cx| {
                this.leave(window, cx)
            }),
            cx.subscribe_in(
                &screen,
                window,
                |this, _, connect::OpenSettings, window, cx| this.settings(window, cx),
            ),
            cx.subscribe_in(&screen, window, |this, _, _: &OpenPiano, window, cx| {
                this.piano(window, cx)
            }),
        ];
        self.screen = Screen::Connect {
            screen,
            from: Box::new(std::mem::replace(&mut self.screen, Screen::Home)),
            _asked: asked,
        };
        cx.notify();
    }

    /// About, which credits `font`, the piano chosen.
    fn about(&mut self, font: Font, window: &mut Window, cx: &mut Context<Self>) {
        let from = self.cover(cx);
        let screen = cx.new(|cx| AboutPage::new(from, font, window, cx));
        let asked = [
            cx.subscribe_in(&screen, window, |this, _, about::Back, window, cx| {
                this.leave(window, cx)
            }),
            cx.subscribe_in(&screen, window, |this, _, _: &OpenPiano, window, cx| {
                this.piano(window, cx)
            }),
        ];
        self.screen = Screen::About {
            screen,
            from: Box::new(std::mem::replace(&mut self.screen, Screen::Home)),
            _asked: asked,
        };
        cx.notify();
    }

    /// Another page is about to cover the one shown, whose name is given for the way back.
    fn cover(&self, cx: &mut Context<Self>) -> &'static str {
        self.home.update(cx, |home, cx| home.leave(cx));
        if let Screen::Settings { screen, .. } = &self.screen {
            screen.update(cx, |page, cx| page.leave(cx));
        }
        self.screen.name()
    }

    /// Back from a page that is read or set, to where it was opened from.
    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let from = std::mem::replace(&mut self.screen, Screen::Home).into_from();
        self.return_to(from, window, cx);
    }

    /// Shows the page that `is` the one asked, if it is this one or under it: pages that lead to each
    /// other do not pile up.
    fn back_to(
        &mut self,
        is: fn(&Screen) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if is(&self.screen) {
            return true;
        }
        let mut pages = std::iter::successors(self.screen.from(), |page| page.from());
        if !pages.any(is) {
            return false;
        }
        while !is(&self.screen) {
            self.screen = std::mem::replace(&mut self.screen, Screen::Home).into_from();
        }
        let page = std::mem::replace(&mut self.screen, Screen::Home);
        self.return_to(page, window, cx);
        true
    }

    fn home(&mut self, cx: &mut Context<Self>) {
        let saving = match &self.screen {
            Screen::Play { screen, .. } => screen.read(cx).saving(cx),
            _ => Vec::new(),
        };
        // The play screen goes, and its piano with it.
        self.screen = Screen::Home;
        self.home.update(cx, |home, cx| home.enter(cx));
        self.played(saving, cx);
        cx.notify();
    }

    /// No piece is open any more; the library is read again once what the last one is `saving` is.
    fn played(&mut self, saving: Vec<async_channel::Receiver<()>>, cx: &mut Context<Self>) {
        self.updates
            .update(cx, |updates, cx| updates.set_playing(false, cx));
        self.shelf
            .update(cx, |shelf, cx| shelf.refresh_after(saving, cx));
        if let Some(daily) = daily::current(cx) {
            daily.update(cx, |daily, cx| daily.leave(cx));
        }
    }
}

impl Render for Screens {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let screen = match &self.screen {
            Screen::Home => self.home.clone().into_any_element(),
            Screen::Pieces => self.pieces.clone().into_any_element(),
            Screen::Piece { screen, .. } => screen.clone().into_any_element(),
            Screen::Play { screen, .. } => screen.clone().into_any_element(),
            Screen::Repositories { screen, .. } => screen.clone().into_any_element(),
            Screen::Help { screen, .. } => screen.clone().into_any_element(),
            Screen::Settings { screen, .. } => screen.clone().into_any_element(),
            Screen::Connect { screen, .. } => screen.clone().into_any_element(),
            Screen::About { screen, .. } => screen.clone().into_any_element(),
        };
        div().size_full().child(screen).child(self.toasts.clone())
    }
}

#[cfg(test)]
pub mod testing {
    use std::process::Command;

    /// Says that a test is run again in a home of its own.
    const INSIDE: &str = "GAMME_TEST_SCREENS";

    /// Runs `test`, named with its module, again in a home of its own, with no program to download by,
    /// unless this is that run: the play screen and the settings' page read what is kept there.
    pub fn at_home(test: &str) -> bool {
        if std::env::var_os(INSIDE).is_some() {
            return true;
        }
        let home = tempfile::tempdir().unwrap();
        let mut run = Command::new(std::env::current_exe().unwrap());
        run.args(["--exact", test, "--nocapture"]).env(INSIDE, "1");
        for variable in [
            "HOME",
            "PATH",
            "XDG_STATE_HOME",
            "XDG_CONFIG_HOME",
            "XDG_DATA_HOME",
            "XDG_CACHE_HOME",
        ] {
            run.env(variable, home.path().join(variable));
        }
        let run = run.output().unwrap();
        let said = String::from_utf8_lossy(&run.stdout);
        let ran = run.status.success() && said.contains("1 passed");
        assert!(ran, "{said}{}", String::from_utf8_lossy(&run.stderr));
        false
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        AppContext as _, Entity, EntityId, Modifiers, ScrollDelta, ScrollWheelEvent, SharedString,
        TestAppContext, VisualTestContext, point, px, size,
    };

    use super::{Screen, Screens};
    use crate::exercises::testing::exercise;
    use crate::exercises::{self, Exercise};
    use crate::midi_in::MidiIn;
    use crate::midi_out::testing::FakePorts;
    use crate::offers::{self, Offers};
    use crate::play_screen;
    use crate::practice::{Choice, Playing};
    use crate::repositories::OWN;
    use crate::repositories::testing::{World, score};
    use crate::settings::testing::hold_writes;
    use crate::settings::{Folders, keep_effects};
    use crate::shelf::Shelf;
    use crate::touch::Touch;
    use crate::update::Here;
    use crate::update::testing::Fake;
    use crate::updates::Updates;
    use crate::way::Way;
    use crate::{appearance, config, effects, paths, settings_watch, theme};

    /// The window on its home screen, on a library with nothing in it, as high as its pages: their
    /// ends are reached without scrolling.
    fn window<'a>(world: &World, cx: &'a mut TestAppContext) -> &'a mut VisualTestContext {
        screens(world, &[], cx).1
    }

    /// The same, with these pianos plugged in.
    fn window_with<'a>(
        world: &World,
        pianos: &[&str],
        cx: &'a mut TestAppContext,
    ) -> &'a mut VisualTestContext {
        screens(world, pianos, cx).1
    }

    /// The same, with what the window shows.
    fn screens<'a>(
        world: &World,
        pianos: &[&str],
        cx: &'a mut TestAppContext,
    ) -> (Entity<Screens>, &'a mut VisualTestContext) {
        screens_on(world, Arc::new(FakePorts::new(&[], pianos)), cx)
    }

    /// The same, on these ports.
    fn screens_on<'a>(
        world: &World,
        ports: Arc<FakePorts>,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Screens>, &'a mut VisualTestContext) {
        // Nothing of the player's is read or written.
        screens_of(world, ports, None, Folders::default(), cx)
    }

    /// The same, of this build, the settings kept in these folders, watched if there are any.
    fn screens_of<'a>(
        world: &World,
        ports: Arc<FakePorts>,
        here: Option<Here>,
        folders: Folders,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Screens>, &'a mut VisualTestContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let (library, store) = (world.library().clone(), world.store().clone());
        let repositories = world.repositories.clone();
        let shelf = cx.new(|cx| Shelf::with(Some(library), Some(repositories), Some(store), cx));
        let config = folders.config.clone();
        // As the start does: which files are there, then what they hold.
        let seen = settings_watch::Seen::now(&folders);
        if let Some(config) = &config {
            let kept = config::read(config).unwrap().effects;
            cx.update(|cx| effects::take(kept, cx));
        }
        let updates = cx.new(|cx| Updates::new(here, config, false, cx));
        let midi_in = MidiIn::start(ports.clone(), || None);
        let input = settings_watch::Input::default();
        input.set(None);
        cx.update(|cx| cx.set_global(input));
        let (screens, cx) = cx.add_window_view(|window, cx| {
            let mut screens = Screens::with(shelf, updates, ports, midi_in, window, cx);
            screens.folders = folders;
            settings_watch::start(&screens.folders, seen, cx);
            screens
        });
        cx.simulate_resize(size(px(1_100.), px(4_000.)));
        (screens, cx)
    }

    /// A library with one piece, never played, and the piece's id.
    fn world_with_a_piece() -> (World, String) {
        let world = World::new();
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/notes-to-read.musicxml");
        let piece = world.library().import(&file).unwrap();
        (world, piece.id)
    }

    /// Which page shows, by what only it has.
    fn page_shown(cx: &mut VisualTestContext) -> &'static str {
        cx.run_until_parked();
        let pages = [
            "home-settings",
            "piece-back",
            "pieces-back",
            "repositories-back",
            "help-back",
            "settings-back",
            "connect-back",
            "about-back",
        ];
        let there = |id: &&'static str| cx.update(|window, _| window.try_find(*id).is_some());
        pages.into_iter().find(there).expect("one of them shows")
    }

    /// Clicks once what unfolds has, and once it is known whether a piano is there.
    fn click_settled(cx: &mut VisualTestContext, id: &str) {
        for _ in 0..4 {
            cx.executor().advance_clock(Duration::from_millis(500));
            cx.update(|window, _| window.refresh());
            cx.run_until_parked();
        }
        let id = SharedString::from(id.to_owned());
        cx.update(|window, cx| window.click(id, cx));
    }

    /// Each click opens the page beside it, then the ways back show them again, last first: their
    /// buttons, then Escape.
    #[track_caller]
    fn there_and_back(cx: &mut VisualTestContext, way: &[(&str, &'static str)]) {
        for escape in [false, true] {
            let mut pages = vec![page_shown(cx)];
            for (button, page) in way {
                click_settled(cx, button);
                assert_eq!(page_shown(cx), *page, "{button} in {way:?}");
                pages.push(*page);
            }
            while let Some(page) = pages.pop() {
                assert_eq!(page_shown(cx), page, "back in {way:?}");
                match (pages.is_empty(), escape) {
                    (true, _) => {}
                    (false, true) => cx.simulate_keystrokes("escape"),
                    (false, false) => click_settled(cx, page),
                }
            }
        }
    }

    #[gpui_kit::test]
    fn how_to_connect_opens_from_each_page_and_goes_back_to_it(cx: &mut TestAppContext) {
        let (world, piece) = world_with_a_piece();
        let cx = window(&world, cx);
        let piece = format!("home-piece-{piece}");
        let (settings, about) = (
            ("home-settings", "settings-back"),
            ("settings-about", "about-back"),
        );
        for (home, page) in [
            ("no-piano-connect", "piece-connect"),
            ("piano-chip", "piano-chip"),
        ] {
            there_and_back(cx, &[(home, "connect-back")]);
            let connect = (page, "connect-back");
            there_and_back(cx, &[(piece.as_str(), "piece-back"), connect]);
        }
        for button in ["settings-connect", "piano-chip"] {
            there_and_back(cx, &[settings, (button, "connect-back")]);
        }
        let connect = ("piano-chip", "connect-back");
        there_and_back(cx, &[settings, about, connect]);
        there_and_back(cx, &[("home-help", "help-back"), connect]);
        let (pieces, lists) = (
            ("home-choose", "pieces-back"),
            ("repositories", "repositories-back"),
        );
        there_and_back(cx, &[pieces, connect]);
        there_and_back(cx, &[pieces, lists, connect]);
    }

    #[gpui_kit::test]
    fn about_opens_from_the_settings_and_goes_back_to_them(cx: &mut TestAppContext) {
        let world = World::new();
        let cx = window(&world, cx);
        there_and_back(
            cx,
            &[
                ("home-settings", "settings-back"),
                ("settings-about", "about-back"),
            ],
        );
    }

    #[gpui_kit::test]
    fn the_settings_and_the_connection_lead_to_each_other_without_piling_up(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        let cx = window(&world, cx);
        // Opened from the connection, the settings go back to it.
        there_and_back(
            cx,
            &[
                ("piano-chip", "connect-back"),
                ("connect-settings", "settings-back"),
            ],
        );
        // Each asked again from the other is the one already open: one way back leaves it.
        for (first, page, there, other, again) in [
            (
                "home-settings",
                "settings-back",
                "settings-connect",
                "connect-back",
                "connect-settings",
            ),
            (
                "piano-chip",
                "connect-back",
                "connect-settings",
                "settings-back",
                "settings-connect",
            ),
        ] {
            click_settled(cx, first);
            click_settled(cx, there);
            assert_eq!(page_shown(cx), other);
            click_settled(cx, again);
            assert_eq!(page_shown(cx), page);
            cx.simulate_keystrokes("escape");
            assert_eq!(page_shown(cx), "home-settings");
        }
    }

    #[gpui_kit::test]
    fn with_a_piano_what_is_said_of_it_opens_the_settings(cx: &mut TestAppContext) {
        let (world, piece) = world_with_a_piece();
        let cx = window_with(&world, &["Stage Keys MIDI 1 40:0"], cx);
        // MIDI in looks on a thread of its own.
        let started = Instant::now();
        while !cx.update(|window, _| window.try_find_by_label("Piano connected").is_some()) {
            assert!(started.elapsed() < Duration::from_secs(10), "no piano");
            std::thread::sleep(Duration::from_millis(2));
            cx.executor().advance_clock(Duration::from_millis(250));
            cx.run_until_parked();
        }
        let settings = ("piano-chip", "settings-back");
        there_and_back(cx, &[settings]);
        let piece = format!("home-piece-{piece}");
        there_and_back(cx, &[(piece.as_str(), "piece-back"), settings]);
        let (pieces, lists) = (
            ("home-choose", "pieces-back"),
            ("repositories", "repositories-back"),
        );
        there_and_back(cx, &[pieces, settings]);
        there_and_back(cx, &[pieces, lists, settings]);
        // From About, the settings are those it was opened from.
        click_settled(cx, "home-settings");
        click_settled(cx, "settings-about");
        click_settled(cx, "piano-chip");
        assert_eq!(page_shown(cx), "settings-back");
        cx.simulate_keystrokes("escape");
        assert_eq!(page_shown(cx), "home-settings");
    }

    #[gpui_kit::test]
    fn the_lists_open_from_the_home_screen_and_the_repositories_from_them(cx: &mut TestAppContext) {
        let world = World::new();
        let cx = window(&world, cx);
        // Which page shows, by what only it has.
        let shows = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            let pages = ["home-choose", "pieces-back", "repositories-back"];
            let there = |id: &&'static str| cx.update(|window, _| window.try_find(*id).is_some());
            pages.into_iter().find(there).expect("one of them shows")
        };
        assert_eq!(shows(cx), "home-choose");
        for escape in [false, true] {
            let back = |cx: &mut VisualTestContext, button: &'static str| match escape {
                true => cx.simulate_keystrokes("escape"),
                false => cx.update(|window, cx| window.click(button, cx)),
            };
            cx.update(|window, cx| window.click("home-choose", cx));
            assert_eq!(shows(cx), "pieces-back");
            assert!(cx.update(|window, _| window.try_find("import").is_some()));
            cx.update(|window, cx| window.click("repositories", cx));
            assert_eq!(shows(cx), "repositories-back");
            back(cx, "repositories-back");
            assert_eq!(shows(cx), "pieces-back");
            back(cx, "pieces-back");
            assert_eq!(shows(cx), "home-choose");
        }
    }

    #[gpui_kit::test]
    fn the_row_of_the_players_pieces_opens_them_the_last_played_first(cx: &mut TestAppContext) {
        let world = World::new();
        let library = world.library();
        let mut ids = Vec::new();
        for (name, played) in [("never", None), ("before", Some(10)), ("last", Some(20))] {
            let file = world.home.path().join(format!("{name}.musicxml"));
            std::fs::write(&file, score(name)).unwrap();
            let piece = library.import(&file).unwrap();
            if let Some(at) = played {
                library.mark_played(&piece.id, at).unwrap();
            }
            ids.insert(
                0,
                gpui_kit::SharedString::from(format!("piece-{}", piece.id)),
            );
        }
        let cx = window(&world, cx);
        cx.run_until_parked();
        cx.update(|window, cx| window.click("home-all", cx));
        cx.run_until_parked();
        let places = cx.update(|window, _| {
            let place = |id: gpui_kit::SharedString| {
                let bounds = window.find(id).bounds();
                (bounds.top(), bounds.left())
            };
            ids.into_iter().map(place).collect::<Vec<_>>()
        });
        assert!(places.is_sorted(), "{places:?}");
    }

    #[gpui_kit::test]
    fn a_piece_opens_on_its_page_which_goes_back_to_where_it_was_opened_from(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/notes-to-read.musicxml");
        let piece = world.library().import(&file).unwrap();
        let cx = window(&world, cx);
        let shows = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            let pages = ["piece-back", "home-settings", "pieces-back"];
            let there = |id: &&'static str| cx.update(|window, _| window.try_find(*id).is_some());
            pages.into_iter().find(there).expect("one of them shows")
        };
        let click = |cx: &mut VisualTestContext, id: &str| {
            // The rows of a list unfold as its page opens.
            for _ in 0..4 {
                cx.executor().advance_clock(Duration::from_millis(500));
                cx.update(|window, _| window.refresh());
                cx.run_until_parked();
            }
            let id = gpui_kit::SharedString::from(id.to_owned());
            cx.update(|window, cx| window.click(id, cx));
        };
        assert_eq!(shows(cx), "home-settings");
        // Never played, it is the one the button suggests too.
        for id in ["home-main", &format!("home-piece-{}", piece.id)] {
            click(cx, id);
            assert_eq!(shows(cx), "piece-back", "{id}");
            cx.simulate_keystrokes("escape");
            assert_eq!(shows(cx), "home-settings", "{id}");
        }

        // From the page of the pieces, whose own Escape still goes home afterwards.
        click(cx, "home-choose");
        assert_eq!(shows(cx), "pieces-back");
        click(cx, &format!("piece-{}", piece.id));
        assert_eq!(shows(cx), "piece-back");
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "pieces-back");
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "home-settings");
    }

    #[gpui_kit::test]
    fn a_piece_is_heard_from_its_list_where_the_settings_say_until_another_page_shows(
        cx: &mut TestAppContext,
    ) {
        const ALL_NOTES_OFF: [u8; 3] = [0xB0, 123, 0];
        let test = "a_piece_is_heard_from_its_list_where_the_settings_say_until_another_page_shows";
        if !at_home(test) {
            return;
        }
        let mut settings = config::Settings::default();
        settings.midi_out = Some("Digital Piano".into());
        config::save(&paths::config().unwrap(), &settings).unwrap();
        let world = World::new();
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let file = file.join("tests/fixtures/a-tune.mid");
        let piece = world.library().import(&file).unwrap();
        let listen = SharedString::from(format!("piece-{}-listen", piece.id));
        let ports = Arc::new(FakePorts::new(&["Digital Piano 20:0"], &[]));
        let (_, cx) = screens_on(&world, ports.clone(), cx);
        let until = |cx: &mut VisualTestContext, what: &str, done: &dyn Fn() -> bool| {
            let started = Instant::now();
            while !done() {
                assert!(started.elapsed() < Duration::from_secs(20), "never: {what}");
                std::thread::sleep(Duration::from_millis(2));
                cx.run_until_parked();
            }
        };
        let notes = || {
            let sent = ports.sent();
            let on = sent.iter().filter(|it| it[0] & 0xF0 == 0x90 && it[2] > 0);
            on.count()
        };
        let struck = || notes() > 0;
        let let_go = || ports.sent().last().is_some_and(|it| *it == ALL_NOTES_OFF);

        click_settled(cx, "home-choose");
        assert_eq!(page_shown(cx), "pieces-back");
        cx.update(|window, cx| window.click(listen, cx));
        until(cx, "a note", &struck);
        assert_eq!(page_shown(cx), "pieces-back", "the page did not stay");
        // No piano is there: this helps to connect one, over the page.
        cx.update(|window, cx| window.click("piano-chip", cx));
        assert_eq!(page_shown(cx), "connect-back");
        until(cx, "its notes let go", &let_go);
        assert!(notes() < 4, "it went on to its end");
        assert_eq!(ports.connections(), 1);
    }

    /// [`super::testing::at_home`], for a test of this module.
    fn at_home(test: &str) -> bool {
        super::testing::at_home(&format!("screens::tests::{test}"))
    }

    /// The window on a world whose library has one piece with no score, played before or not.
    fn with_a_piece<'a>(
        world: &World,
        cx: &'a mut TestAppContext,
        played: bool,
    ) -> (Entity<Screens>, &'a mut VisualTestContext) {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let file = file.join("tests/fixtures/a-tune.mid");
        let piece = world.library().import(&file).unwrap();
        if played {
            world.library().mark_played(&piece.id, 1).unwrap();
        }
        let (screens, cx) = screens(world, &[], cx);
        cx.run_until_parked();
        (screens, cx)
    }

    /// Which page shows, by its way back or by what only the home page has.
    fn shows(cx: &mut VisualTestContext) -> &'static str {
        cx.run_until_parked();
        let pages = [
            "home-settings",
            "piece-back",
            "play-back",
            "settings-back",
            "connect-back",
            "help-back",
        ];
        let there = |id: &&'static str| cx.update(|window, _| window.try_find(*id).is_some());
        pages.into_iter().find(there).expect("one of them shows")
    }

    fn click(cx: &mut VisualTestContext, id: &'static str) {
        cx.run_until_parked();
        cx.update(|window, cx| window.click(SharedString::from(id), cx));
    }

    fn label(cx: &mut VisualTestContext, id: &'static str) -> String {
        cx.run_until_parked();
        cx.update(|window, _| {
            let found = window.try_find(id).expect(id);
            found.label().unwrap_or_default().to_owned()
        })
    }

    /// The play screen on the window.
    fn played(screens: &Entity<Screens>, cx: &mut VisualTestContext) -> Option<EntityId> {
        cx.run_until_parked();
        screens.read_with(cx, |screens, _| match &screens.screen {
            Screen::Play { screen, .. } => Some(screen.entity_id()),
            _ => None,
        })
    }

    #[gpui_kit::test]
    fn a_piece_opened_from_its_page_goes_back_to_it(cx: &mut TestAppContext) {
        if !at_home("a_piece_opened_from_its_page_goes_back_to_it") {
            return;
        }
        let world = World::new();
        let (_, cx) = with_a_piece(&world, cx, false);
        click(cx, "home-main");
        assert_eq!(shows(cx), "piece-back");
        for escape in [true, false] {
            click(cx, "piece-guide");
            assert_eq!(shows(cx), "play-back");
            assert_eq!(label(cx, "play-back"), "Piece page");
            match escape {
                true => cx.simulate_keystrokes("escape"),
                false => click(cx, "play-back"),
            }
            assert_eq!(shows(cx), "piece-back");
        }
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "home-settings");
    }

    /// From the list to the music: the hand, the speed, then Start; and what it was set to is on its page on
    /// the way back.
    /// The piece asked for is read, and its score drawn.
    #[track_caller]
    fn until_opened(cx: &mut VisualTestContext) {
        let since = Instant::now();
        while !cx.update(|window, _| window.try_find("transport-play").is_some()) {
            assert!(since.elapsed() < Duration::from_secs(60), "it never opened");
            std::thread::sleep(Duration::from_millis(10));
            cx.run_until_parked();
        }
    }

    /// The disk takes nothing: a toast says so, and the piece is played as the page shows it.
    #[gpui_kit::test]
    fn a_piece_starts_as_its_page_shows_it_though_that_was_not_saved(cx: &mut TestAppContext) {
        use std::os::unix::fs::PermissionsExt as _;
        if !at_home("a_piece_starts_as_its_page_shows_it_though_that_was_not_saved") {
            return;
        }
        let (world, id) = world_with_a_piece();
        let library = world.library().clone();
        let file = library.file(&library.piece(&id).unwrap());
        let folder = file.parent().unwrap();
        let allow = |mode| {
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(folder, mode).unwrap();
        };
        let (screens, cx) = screens(&world, &[], cx);
        click_settled(cx, &format!("home-piece-{id}"));
        click(cx, "piece-both");
        cx.run_until_parked();
        let both = Choice {
            playing: Playing::Both,
            ..Choice::FIRST
        };
        assert_eq!(library.piece(&id).unwrap().practice, Some(both));
        allow(0o500);
        for id in ["piece-left", "piece-speed-75", "piece-start"] {
            click(cx, id);
        }
        until_opened(cx);
        allow(0o700);
        let kept = library.piece(&id).unwrap().practice;
        assert_eq!(kept, Some(both), "the rest is saved");
        let played = screens.read_with(cx, |screens, cx| match &screens.screen {
            Screen::Play { screen, .. } => screen.read(cx).set_as(cx),
            _ => panic!("no piece is shown"),
        });
        let shown = Choice {
            playing: Playing::Left,
            wait: false,
            speed: 75,
        };
        assert_eq!(played, Some(shown), "not what the page showed");
    }

    #[gpui_kit::test]
    fn the_whole_piece_starts_from_its_page_as_it_is_set_there(cx: &mut TestAppContext) {
        if !at_home("the_whole_piece_starts_from_its_page_as_it_is_set_there") {
            return;
        }
        let (world, id) = world_with_a_piece();
        let (screens, cx) = screens(&world, &[], cx);
        click_settled(cx, &format!("home-piece-{id}"));
        assert_eq!(shows(cx), "piece-back");
        for id in ["piece-left", "piece-speed-75", "piece-start"] {
            click(cx, id);
        }
        assert_eq!(shows(cx), "play-back");
        until_opened(cx);
        let set = Choice {
            playing: Playing::Left,
            wait: false,
            speed: 75,
        };
        let opening = screens.read_with(cx, |screens, cx| match &screens.screen {
            Screen::Play { screen, .. } => screen.read(cx).opening(),
            _ => panic!("no piece is shown"),
        });
        assert_eq!(opening.way, Some(Way::Whole));
        assert_eq!(opening.library.unwrap().1.practice, Some(set));
        assert_eq!(label(cx, "play-sentence"), "Whole piece: listen");
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "piece-back");
        assert_eq!(world.library().piece(&id).unwrap().practice, Some(set));
    }

    #[gpui_kit::test]
    fn a_piece_carried_on_goes_back_to_its_page_then_home(cx: &mut TestAppContext) {
        if !at_home("a_piece_carried_on_goes_back_to_its_page_then_home") {
            return;
        }
        let world = World::new();
        let (_, cx) = with_a_piece(&world, cx, true);
        for escape in [true, false] {
            click(cx, "home-main");
            assert_eq!(shows(cx), "play-back");
            assert_eq!(label(cx, "play-back"), "Piece page");
            match escape {
                true => cx.simulate_keystrokes("escape"),
                false => click(cx, "play-back"),
            }
            assert_eq!(shows(cx), "piece-back");
            assert_eq!(label(cx, "piece-back"), "Home");
            cx.simulate_keystrokes("escape");
            assert_eq!(shows(cx), "home-settings");
        }
    }

    #[gpui_kit::test]
    fn an_exercise_opens_its_piece_with_its_bars_and_one_that_arrives_waits_at_home(
        cx: &mut TestAppContext,
    ) {
        if !at_home("an_exercise_opens_its_piece_with_its_bars_and_one_that_arrives_waits_at_home")
        {
            return;
        }
        let (world, id) = world_with_a_piece();
        let piece = world.library().piece(&id).unwrap();
        let folder = world.home.path().join("data/gamme/exercises");
        let one = Exercise {
            first_bar: "2".to_owned(),
            last_bar: "4".to_owned(),
            measures: (1, 3),
            hands: Playing::Left,
            speed: 75,
            wait: false,
            ..exercise(&piece, 1)
        };
        let set = one.set();
        exercises::add(&folder, one).unwrap();
        let offers = cx.new(|cx| Offers::new(Some(folder.clone()), cx));
        cx.update(|cx| offers::share(offers, cx));
        let (screens, cx) = screens(&world, &["Stage Keys"], cx);
        click_settled(cx, "exercise-start");
        assert_eq!(shows(cx), "play-back");
        let way = screens.read_with(cx, |screens, cx| match &screens.screen {
            Screen::Play { screen, .. } => screen.read(cx).opening().way,
            _ => None,
        });
        assert_eq!(way, Some(Way::Exercise(set)));
        let since = Instant::now();
        while !cx.update(|window, _| window.try_find("transport-set").is_some()) {
            assert!(since.elapsed() < Duration::from_secs(60), "it never opened");
            std::thread::sleep(Duration::from_millis(10));
            cx.run_until_parked();
        }
        let said =
            |cx: &mut VisualTestContext| ["play-sentence", "transport-set"].map(|id| label(cx, id));
        let before = said(cx);
        assert_eq!(before[0], "Exercise: bars 2 to 4, left hand");
        assert_eq!(before[1], "Left hand, 75 % speed, set by the exercise");

        // Nothing of the play screen is another for one that arrives.
        exercises::add(&folder, exercise(&piece, 2)).unwrap();
        for _ in 0..3 {
            a_look(cx);
        }
        assert_eq!(said(cx), before);
        assert!(cx.update(|window, _| window.try_find("exercise-arrived").is_none()));
        click(cx, "play-back");
        click(cx, "piece-back");
        a_look(cx);
        assert_eq!(label(cx, "hello-title"), "Two exercises are ready for you");
    }

    #[gpui_kit::test]
    fn the_end_of_an_exercise_opens_the_next_or_the_guide_or_the_pieces(cx: &mut TestAppContext) {
        if !at_home("the_end_of_an_exercise_opens_the_next_or_the_guide_or_the_pieces") {
            return;
        }
        let (world, id) = world_with_a_piece();
        let piece = world.library().piece(&id).unwrap();
        let folder = world.home.path().join("data/gamme/exercises");
        for at in [1, 2] {
            let one = Exercise {
                measures: (0, 1),
                ..exercise(&piece, at)
            };
            exercises::add(&folder, one).unwrap();
        }
        let offers = cx.new(|cx| Offers::new(Some(folder.clone()), cx));
        cx.update(|cx| offers::share(offers, cx));
        let (screens, cx) = screens(&world, &["Stage Keys"], cx);
        // What the piece shown was opened for, and how.
        let opened = |cx: &mut VisualTestContext| {
            screens.read_with(cx, |screens, cx| match &screens.screen {
                Screen::Play { screen, .. } => {
                    let opening = screen.read(cx).opening();
                    let given = opening.exercise;
                    let given = given.map(|it| (it.exercise.id.clone(), it.others.len()));
                    (given, opening.way)
                }
                _ => panic!("no piece is shown"),
            })
        };
        let ends = |then: play_screen::Then, cx: &mut VisualTestContext| {
            let screen = screens.read_with(cx, |screens, _| match &screens.screen {
                Screen::Play { screen, .. } => screen.clone(),
                _ => panic!("no piece is shown"),
            });
            screen.update(cx, |_, cx| cx.emit(then));
            cx.run_until_parked();
        };
        let started = |id: &str| {
            let kept = exercises::read(&folder).unwrap();
            kept.find(id).unwrap().started.is_some()
        };
        click_settled(cx, "exercise-start");
        assert_eq!(opened(cx).0, Some(("1".to_owned(), 1)));
        // That it is started is written off the main thread.
        cx.run_until_parked();
        assert!(started("1") && !started("2"));
        let next = exercises::read(&folder).unwrap().find("2").unwrap().clone();
        let set = next.set();
        let next = Box::new((next, piece.clone()));
        ends(play_screen::Then::Exercise(next), cx);
        let (given, way) = opened(cx);
        assert_eq!(given.map(|it| it.0), Some("2".to_owned()));
        assert_eq!(way, Some(Way::Exercise(set)));
        assert!(started("2"));
        ends(play_screen::Then::CarryOn(Box::new(piece)), cx);
        assert_eq!(opened(cx), (None, Some(Way::Guide)));
        assert_eq!(label(cx, "play-back"), "Piece page");
        ends(play_screen::Then::Choose, cx);
        let pieces = screens.read_with(cx, |it, _| matches!(it.screen, Screen::Pieces));
        assert!(pieces, "the pieces are not shown");
    }

    #[gpui_kit::test]
    fn settings_and_help_opened_from_a_piece_go_back_to_it(cx: &mut TestAppContext) {
        if !at_home("settings_and_help_opened_from_a_piece_go_back_to_it") {
            return;
        }
        let world = World::new();
        let (screens, cx) = with_a_piece(&world, cx, true);
        click(cx, "home-main");
        let piece = played(&screens, cx);
        assert!(piece.is_some());
        click_settled(cx, "piano-chip");
        assert_eq!(shows(cx), "connect-back");
        assert_eq!(label(cx, "connect-back"), "Piece");
        // On to the settings, then back the same way.
        click_settled(cx, "connect-settings");
        assert_eq!(shows(cx), "settings-back");
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "connect-back");
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "play-back");
        assert_eq!(played(&screens, cx), piece, "the same, as it was left");
        click(cx, "play-more");
        click(cx, "more-help");
        assert_eq!(shows(cx), "help-back");
        cx.simulate_keystrokes("escape");
        assert_eq!(played(&screens, cx), piece, "the same, as it was left");
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "piece-back");
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "home-settings");
    }

    /// [`with_a_piece`], played before, the settings kept in the home of [`at_home`].
    fn with_settings<'a>(
        world: &World,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Screens>, &'a mut VisualTestContext) {
        let (screens, cx) = with_a_piece(world, cx, true);
        screens.update(cx, |screens, _| screens.folders = Folders::own());
        (screens, cx)
    }

    /// The settings are opened over the piece, by the page that helps to connect a piano.
    fn settings_over_the_piece(cx: &mut VisualTestContext) {
        click_settled(cx, "piano-chip");
        click_settled(cx, "connect-settings");
        assert_eq!(shows(cx), "settings-back");
    }

    /// Back from [`settings_over_the_piece`].
    fn back_to_the_piece(cx: &mut VisualTestContext) {
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "connect-back");
        cx.simulate_keystrokes("escape");
    }

    /// On the settings' page, the touch is chosen: a piece is made with it.
    fn press_hard(cx: &mut VisualTestContext) {
        for id in ["settings-touch", "settings-touch-heavy"] {
            click(cx, id);
            // The list fades.
            cx.executor().advance_clock(Duration::from_secs(1));
            cx.update(|window, _| window.refresh());
        }
        cx.run_until_parked();
    }

    /// The touch the piece on the window is played with.
    fn touch(screens: &Entity<Screens>, cx: &mut VisualTestContext) -> Touch {
        cx.run_until_parked();
        screens.read_with(cx, |screens, cx| match &screens.screen {
            Screen::Play { screen, .. } => screen.read(cx).settings().touch,
            _ => panic!("no piece is open"),
        })
    }

    #[gpui_kit::test]
    fn a_setting_changed_just_before_the_way_back_is_the_piece_s(cx: &mut TestAppContext) {
        if !at_home("a_setting_changed_just_before_the_way_back_is_the_piece_s") {
            return;
        }
        let world = World::new();
        let (screens, cx) = with_settings(&world, cx);
        click(cx, "home-main");
        let piece = played(&screens, cx);
        assert_eq!(touch(&screens, cx), Touch::default());
        settings_over_the_piece(cx);
        let hold = cx.update(|_, cx| hold_writes(cx));
        press_hard(cx);
        back_to_the_piece(cx);
        assert_eq!(shows(cx), "play-back", "the window waits for the disk");
        assert_eq!(played(&screens, cx), piece, "not written yet");
        drop(hold);
        assert_eq!(touch(&screens, cx), Touch::Heavy, "the change is ignored");
        assert_ne!(played(&screens, cx), piece, "it is made with the touch");
        assert!(cx.update(|window, _| window.try_find("transport-play").is_some()));
    }

    #[gpui_kit::test]
    fn a_piece_opened_as_a_setting_is_written_is_played_by_it(cx: &mut TestAppContext) {
        if !at_home("a_piece_opened_as_a_setting_is_written_is_played_by_it") {
            return;
        }
        let world = World::new();
        let (screens, cx) = with_settings(&world, cx);
        click(cx, "home-settings");
        assert_eq!(shows(cx), "settings-back");
        let hold = cx.update(|_, cx| hold_writes(cx));
        press_hard(cx);
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "home-settings");
        click(cx, "home-main");
        assert_eq!(shows(cx), "play-back", "the window waits for the disk");
        drop(hold);
        assert_eq!(touch(&screens, cx), Touch::Heavy, "the change is ignored");
        assert!(cx.update(|window, _| window.try_find("transport-play").is_some()));
    }

    #[gpui_kit::test]
    fn settings_opened_again_as_one_is_written_keep_it(cx: &mut TestAppContext) {
        if !at_home("settings_opened_again_as_one_is_written_keep_it") {
            return;
        }
        let world = World::new();
        let (_, cx) = with_settings(&world, cx);
        click(cx, "home-settings");
        let hold = cx.update(|_, cx| hold_writes(cx));
        press_hard(cx);
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "home-settings");
        click(cx, "home-settings");
        assert_eq!(shows(cx), "settings-back", "the window waits for the disk");
        drop(hold);
        click(cx, "settings-key-names");
        cx.run_until_parked();
        let kept = config::read(&paths::config().unwrap()).unwrap();
        assert_eq!(
            (kept.touch, kept.key_names),
            (Touch::Heavy, false),
            "one of the two changes is lost"
        );
    }

    #[gpui_kit::test]
    fn settings_opened_again_after_a_write_that_failed_can_be_changed(cx: &mut TestAppContext) {
        if !at_home("settings_opened_again_after_a_write_that_failed_can_be_changed") {
            return;
        }
        let world = World::new();
        let (_, cx) = with_settings(&world, cx);
        click(cx, "home-settings");
        no_settings_written();
        press_hard(cx);
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "home-settings");
        click(cx, "home-settings");
        assert_eq!(shows(cx), "settings-back");
        // Used at once, though not kept.
        assert_eq!(cx.update(|_, cx| effects::known(cx)), None);
        click(cx, "settings-effects");
        let chosen = cx.update(|_, cx| effects::known(cx));
        assert!(chosen.is_some(), "the page waits for a write that failed");
    }

    /// A folder stands where the settings are written before they take the place of the old ones.
    fn no_settings_written() {
        let taken = format!("settings.json.{}.tmp", std::process::id());
        std::fs::create_dir_all(paths::config().unwrap().join(taken)).unwrap();
    }

    /// The page is gone by the time its write fails.
    #[gpui_kit::test]
    fn a_setting_not_written_is_said_once_back_at_the_piece(cx: &mut TestAppContext) {
        if !at_home("a_setting_not_written_is_said_once_back_at_the_piece") {
            return;
        }
        let world = World::new();
        let (screens, cx) = with_settings(&world, cx);
        click(cx, "home-main");
        let piece = played(&screens, cx);
        settings_over_the_piece(cx);
        no_settings_written();
        let hold = cx.update(|_, cx| hold_writes(cx));
        press_hard(cx);
        back_to_the_piece(cx);
        assert_eq!(shows(cx), "play-back");
        drop(hold);
        assert_eq!(touch(&screens, cx), Touch::default());
        assert_eq!(played(&screens, cx), piece, "the same, as it was left");
        let toasts = screens.read_with(cx, |screens, _| screens.toasts.clone());
        let said = toasts.read_with(cx, |toasts, _| {
            let titles = toasts.toasts().map(|toast| toast.title().to_string());
            titles.collect::<Vec<_>>()
        });
        assert_eq!(said, ["The settings were not kept"]);

        // Nothing waits for that write any more.
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "piece-back");
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "home-settings");
        click(cx, "home-main");
        assert_eq!(shows(cx), "play-back");
        let ready = cx.update(|window, _| window.try_find("transport-play").is_some());
        assert!(ready, "the piece waits for a write that failed");
    }

    /// The folders of the settings of a test, in `folder`.
    fn folders_in(folder: &std::path::Path) -> Folders {
        Folders {
            config: Some(folder.join("config")),
            data: Some(folder.join("data")),
            state: Some(folder.join("state")),
        }
    }

    /// The window with its settings in `folder`, once it has looked at them: what is written there from
    /// then on is changed elsewhere, as by a command in a terminal.
    fn watching<'a>(
        world: &World,
        folder: &std::path::Path,
        cx: &'a mut TestAppContext,
    ) -> (Entity<Screens>, &'a mut VisualTestContext) {
        let ports = Arc::new(FakePorts::new(&[], &[]));
        let (screens, cx) = screens_of(world, ports, None, folders_in(folder), cx);
        a_look(cx);
        (screens, cx)
    }

    /// The time of one look at the files.
    fn a_look(cx: &mut VisualTestContext) {
        cx.run_until_parked();
        cx.executor().advance_clock(settings_watch::EVERY);
        cx.run_until_parked();
    }

    /// Whether "Light and sparks" is on in the window.
    fn lit(cx: &mut VisualTestContext) -> bool {
        cx.update(|_, cx| effects::current(cx)).on()
    }

    /// The colours the window shows, as they are kept.
    fn shows_shade(cx: &mut VisualTestContext, shade: appearance::Shade) -> bool {
        let kept = appearance::Kept {
            shade,
            ..appearance::Kept::default()
        };
        cx.update(|_, cx| gpui_design_system::appearance::shown(cx)) == kept.appearance()
    }

    /// What the settings' page has, shown or under another.
    fn on_the_page(screens: &Entity<Screens>, cx: &VisualTestContext) -> config::Settings {
        screens.read_with(cx, |screens, cx| {
            let page = screens.settings_page().expect("the settings are open");
            page.read(cx).settings().clone()
        })
    }

    #[gpui_kit::test]
    fn what_is_changed_elsewhere_is_used_without_a_restart(cx: &mut TestAppContext) {
        const STAGE: &str = "Stage Keys MIDI 1 40:0";
        const OLD: &str = "Old Keys MIDI 1 44:0";
        let (world, folder) = (World::new(), tempfile::tempdir().unwrap());
        let fake = Fake::new("0.3.0", "stable", "main");
        fake.release("0.3.0", "");
        let folders = folders_in(folder.path());
        let (config, state) = (folders.config.clone(), folders.state.clone());
        let (config, state) = (config.unwrap(), state.unwrap());
        let ports = Arc::new(FakePorts::new(&[], &[STAGE, OLD]));
        let (screens, cx) = screens_of(&world, ports.clone(), Some(fake.here()), folders, cx);
        // MIDI in connects on a thread of its own.
        let listens_to = |wanted: &[&str], connections: u32| {
            let started = Instant::now();
            while ports.listened() != wanted || ports.input_connections() != connections {
                let now = (ports.listened(), ports.input_connections());
                assert!(
                    started.elapsed() < Duration::from_secs(10),
                    "{now:?} are listened to, not {wanted:?}, connected {connections} times"
                );
                std::thread::sleep(Duration::from_millis(2));
            }
        };
        listens_to(&[STAGE, OLD], 2);
        click_settled(cx, "home-settings");
        a_look(cx);
        let updates = screens.read_with(cx, |screens, _| screens.updates.clone());
        assert!(lit(cx) && updates.read_with(cx, |updates, _| updates.checks()));

        config::change(&config, None, |it| {
            it.midi_in = Some("Stage Keys MIDI 1".into());
            it.effects = it.effects.switched(false);
            it.check_updates = false;
            it.hands = false;
        })
        .unwrap();
        appearance::change(&state, |it| it.shade = appearance::Shade::Light).unwrap();
        fake.here().follow("beta").unwrap();
        a_look(cx);
        assert!(!lit(cx), "the effects are those of before");
        let checks = updates.read_with(cx, |updates, _| updates.checks());
        assert!(!checks, "new versions are looked for still");
        let channel = updates.read_with(cx, |updates, _| updates.following().cloned());
        assert_eq!(channel.unwrap().channel, "beta");
        assert!(
            shows_shade(cx, appearance::Shade::Light),
            "the colours are those of before"
        );
        assert_eq!(on_the_page(&screens, cx), config::read(&config).unwrap());
        listens_to(&[STAGE], 3);

        // Something else is changed: the keyboard is not connected to again, but for the choice below.
        config::change(&config, None, |it| it.touch = Touch::Heavy).unwrap();
        a_look(cx);
        assert_eq!(on_the_page(&screens, cx).touch, Touch::Heavy);
        screens.read_with(cx, |screens, _| {
            screens.midi_in.choose(Some("Old Keys MIDI 1".into()));
        });
        listens_to(&[OLD], 4);
    }

    #[gpui_kit::test]
    fn the_settings_under_another_page_have_what_was_changed_elsewhere(cx: &mut TestAppContext) {
        let (world, folder) = (World::new(), tempfile::tempdir().unwrap());
        let config = folder.path().join("config");
        let (screens, cx) = watching(&world, folder.path(), cx);
        click_settled(cx, "home-settings");
        click_settled(cx, "settings-about");
        assert_eq!(page_shown(cx), "about-back");
        config::change(&config, None, |it| it.touch = Touch::Heavy).unwrap();
        a_look(cx);
        cx.simulate_keystrokes("escape");
        assert_eq!(page_shown(cx), "settings-back");
        assert_eq!(on_the_page(&screens, cx).touch, Touch::Heavy);
    }

    #[gpui_kit::test]
    fn a_choice_on_its_way_to_the_file_is_not_undone_by_a_look(cx: &mut TestAppContext) {
        let (world, folder) = (World::new(), tempfile::tempdir().unwrap());
        let config = folder.path().join("config");
        let (screens, cx) = watching(&world, folder.path(), cx);
        click_settled(cx, "home-settings");
        let hold = cx.update(|_, cx| hold_writes(cx));
        click(cx, "settings-key-names");
        config::change(&config, None, |it| it.latency_ms = 12).unwrap();
        a_look(cx);
        assert!(
            !on_the_page(&screens, cx).key_names,
            "what he chose is undone"
        );
        drop(hold);
        a_look(cx);
        let now = on_the_page(&screens, cx);
        assert_eq!((now.key_names, now.latency_ms), (false, 12));
        assert_eq!(config::read(&config).unwrap(), now);
    }

    #[gpui_kit::test]
    fn a_choice_made_during_a_look_is_not_undone_by_it(cx: &mut TestAppContext) {
        let (world, folder) = (World::new(), tempfile::tempdir().unwrap());
        let config = folder.path().join("config");
        let (_, cx) = watching(&world, folder.path(), cx);
        click_settled(cx, "home-settings");
        let first = cx.update(|_, cx| hold_writes(cx));
        click(cx, "settings-key-names");
        // The look waits for that write, and will read the file before the next one is made.
        a_look(cx);
        let second = cx.update(|_, cx| hold_writes(cx));
        click(cx, "settings-effects");
        assert!(!lit(cx));
        drop(first);
        cx.run_until_parked();
        let between = config::read(&config).unwrap();
        assert_eq!((between.key_names, between.effects.on()), (false, true));
        assert!(!lit(cx), "what he just chose is undone");
        drop(second);
        a_look(cx);
        assert!(!lit(cx) && !config::read(&config).unwrap().effects.on());
    }

    #[gpui_kit::test]
    fn a_choice_that_could_not_be_kept_stays_in_the_window(cx: &mut TestAppContext) {
        let (world, folder) = (World::new(), tempfile::tempdir().unwrap());
        let config = folder.path().join("config");
        let (_, cx) = watching(&world, folder.path(), cx);
        click_settled(cx, "home-settings");
        // A folder stands where the settings are written first.
        let taken = format!("settings.json.{}.tmp", std::process::id());
        std::fs::create_dir_all(config.join(taken)).unwrap();
        click(cx, "settings-effects");
        a_look(cx);
        assert!(config::read(&config).unwrap().effects.on(), "it was kept");
        assert!(!lit(cx), "what he chose is undone");
    }

    #[gpui_kit::test]
    fn a_choice_that_could_not_be_kept_before_the_first_look_stays_too(cx: &mut TestAppContext) {
        let (world, folder) = (World::new(), tempfile::tempdir().unwrap());
        let config = folder.path().join("config");
        let ports = Arc::new(FakePorts::new(&[], &[]));
        let (_, cx) = screens_of(&world, ports, None, folders_in(folder.path()), cx);
        // A folder stands where the settings are written first.
        let taken = format!("settings.json.{}.tmp", std::process::id());
        std::fs::create_dir_all(config.join(taken)).unwrap();
        cx.update(|_, cx| keep_effects(Some(config.clone()), false, cx));
        a_look(cx);
        assert!(config::read(&config).unwrap().effects.on(), "it was kept");
        assert!(!lit(cx), "what he chose is undone by the first look");
    }

    #[gpui_kit::test]
    fn what_is_changed_elsewhere_before_the_first_look_is_used(cx: &mut TestAppContext) {
        let (world, folder) = (World::new(), tempfile::tempdir().unwrap());
        let (config, state) = (folder.path().join("config"), folder.path().join("state"));
        let ports = Arc::new(FakePorts::new(&[], &[]));
        let (_, cx) = screens_of(&world, ports, None, folders_in(folder.path()), cx);
        config::change(&config, None, |it| it.effects = it.effects.switched(false)).unwrap();
        appearance::change(&state, |it| it.shade = appearance::Shade::Light).unwrap();
        a_look(cx);
        assert!(!lit(cx), "the effects are those of the start");
        assert!(
            shows_shade(cx, appearance::Shade::Light),
            "the colours are those of the start"
        );
    }

    #[gpui_kit::test]
    fn a_file_that_cannot_be_read_changes_nothing_in_the_window(cx: &mut TestAppContext) {
        let (world, folder) = (World::new(), tempfile::tempdir().unwrap());
        let (config, state) = (folder.path().join("config"), folder.path().join("state"));
        let (_, cx) = watching(&world, folder.path(), cx);
        config::change(&config, None, |it| it.effects = it.effects.switched(false)).unwrap();
        appearance::change(&state, |it| it.shade = appearance::Shade::Light).unwrap();
        a_look(cx);
        assert!(!lit(cx) && shows_shade(cx, appearance::Shade::Light));
        std::fs::write(config::file(&config), "not settings").unwrap();
        std::fs::write(appearance::file(&state), "no colours").unwrap();
        a_look(cx);
        assert!(!lit(cx), "the defaults are used");
        assert!(
            shows_shade(cx, appearance::Shade::Light),
            "the default colours are used"
        );
        // Repaired, it is used again.
        std::fs::write(config::file(&config), "{}").unwrap();
        a_look(cx);
        assert!(lit(cx));
    }

    #[gpui_kit::test]
    fn the_settings_changed_elsewhere_wait_for_the_piece_on_screen(cx: &mut TestAppContext) {
        if !at_home("the_settings_changed_elsewhere_wait_for_the_piece_on_screen") {
            return;
        }
        let world = World::new();
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let file = file.join("tests/fixtures/a-tune.mid");
        let piece = world.library().import(&file).unwrap();
        world.library().mark_played(&piece.id, 1).unwrap();
        let (config, state) = (paths::config().unwrap(), paths::state().unwrap());
        let ports = Arc::new(FakePorts::new(&[], &[]));
        let (_, cx) = screens_of(&world, ports, None, Folders::own(), cx);
        a_look(cx);
        assert!(lit(cx));
        let switch = |on| {
            config::change(&config, None, |it| it.effects = it.effects.switched(on)).unwrap();
        };

        click(cx, "home-main");
        assert_eq!(shows(cx), "play-back");
        switch(false);
        appearance::change(&state, |it| it.shade = appearance::Shade::Light).unwrap();
        a_look(cx);
        assert!(lit(cx), "they change under the piece");
        assert!(
            shows_shade(cx, appearance::Shade::Light),
            "the colours wait for it"
        );
        // Another page covers it.
        click(cx, "piano-chip");
        assert_eq!(shows(cx), "connect-back");
        a_look(cx);
        assert!(!lit(cx), "they wait for a piece that is covered");

        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "play-back");
        switch(true);
        a_look(cx);
        assert!(!lit(cx), "they change under the piece");
        // It is left.
        cx.simulate_keystrokes("escape");
        assert_eq!(shows(cx), "piece-back");
        a_look(cx);
        assert!(lit(cx), "they wait for a piece that is left");
    }

    #[gpui_kit::test]
    fn back_from_a_piece_returns_to_the_same_list_at_the_same_place(cx: &mut TestAppContext) {
        let world = World::new();
        let keys: Vec<_> = (0..40).map(|key| key.to_string()).collect();
        let scores: Vec<_> = keys.iter().map(|key| score(key)).collect();
        let pieces: Vec<_> = keys
            .iter()
            .zip(&scores)
            .map(|(key, bytes)| (key.as_str(), bytes.as_slice()))
            .collect();
        world.publish(OWN, &pieces);
        // Those added are in two lists, their level's having more: the one opened from comes back.
        for (key, score) in keys.iter().zip(&scores).take(30) {
            let file = world.home.path().join(format!("{key}.musicxml"));
            std::fs::write(&file, score).unwrap();
            world.library().import(&file).unwrap();
        }
        let cx = window(&world, cx);
        cx.simulate_resize(size(px(1_100.), px(700.)));
        cx.run_until_parked();
        let end = |cx: &mut VisualTestContext| {
            cx.simulate_event(ScrollWheelEvent {
                position: point(px(200.), px(300.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(-100_000.))),
                ..Default::default()
            });
            cx.run_until_parked();
        };
        end(cx);
        cx.update(|window, cx| window.click("home-all", cx));
        cx.run_until_parked();
        end(cx);
        let add =
            |cx: &mut VisualTestContext| cx.update(|window, _| window.find("import").bounds());
        let before = add(cx);
        // The last row in view, above the buttons.
        cx.simulate_click(
            point(px(200.), before.top() - px(50.)),
            Modifiers::default(),
        );
        cx.run_until_parked();
        assert!(cx.update(|window, _| window.try_find("piece-back").is_some()));
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        assert_eq!(add(cx), before, "scrolled to where it was");
        let yours = cx.update(|window, _| window.try_find("keep-level").is_none());
        assert!(yours, "a level has a button of its own");
    }

    #[gpui_kit::test]
    fn the_help_opens_from_the_home_screen_and_each_way_back_returns_there(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        let cx = window(&world, cx);
        there_and_back(cx, &[("home-help", "help-back")]);
    }
}
