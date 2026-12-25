//! "Choose a piece": every piece at its level (`piece_list.rs`), what was done of it beside it. The
//! player's own (those played, the files added, those with no level) are a sixth choice after the
//! levels, the last played first, there when there is one. Under them, the ways to more: a file of the
//! player's (a file picker, or a file dropped on the window), the lists of the web
//! (`repositories_page.rs`), and keeping pieces on this computer: those of a level, or all of Gamme's
//! own.
//!
//! A piece is heard from its list too, the page staying (`listening.rs`): for as long as its row, with
//! the button that stops it, is on the page.
//!
//! The home screen (`home.rs`) opens it, at a level, at the player's own or not, and it goes back
//! there.
//!
//! The library's work (reading, copying, listing) is blocking and runs off the main thread; the
//! page only puts its results in place and says them in toasts.
//!
//! One for the window, shown or not: its imports go on, and hold a restart (`updates.rs`).

use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_design_system::{Button, EmptyLine, Icon, Modal, Toast, layer, palette, space, toast};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::choice_bar::ChoiceBar;
use crate::display::{self, Air, Display as _, Heading};
use crate::doc_page::OpenPiano;
use crate::icons;
use crate::last_writes;
use crate::library::{ImportError, Piece};
use crate::listening::{Listening, Output};
use crate::meter;
use crate::notice::Notice;
use crate::piano_here;
use crate::piece_list::{self, Item, Pieces, YOURS, is_tight};
use crate::shelf::{Listen, Place, Play, Row, Shelf};
use crate::shelf_view::{LEVEL_NAMES, is_narrow, job_card, megabytes};
use crate::top_bar::TopBar;
use crate::updates::Updates;

/// The page asks to go back to the home screen.
pub struct Back;

/// The page asks for the pages of the lists of the web.
pub struct OpenRepositories;

pub struct PiecesPage {
    shelf: Entity<Shelf>,
    pieces: Entity<Pieces>,
    /// The piece heard from the list.
    listening: Entity<Listening>,
    /// The pieces of each level, then the player's own.
    places: [Rc<Vec<Item>>; YOURS + 1],
    /// How many pieces they are: one may be in two of them.
    count: usize,
    /// Which of them shows: none until one is chosen.
    chosen: Option<usize>,
    /// The piece played last, whose list shows until then. While the page is `open` it stays the one it
    /// was: another window that plays a piece does not move the list under the player.
    last: Option<String>,
    /// Where that piece is listed, or was: another window that removes it does not move the list either.
    last_at: Option<usize>,
    open: bool,
    /// Whether the library was read when `last` was looked for.
    settled: bool,
    /// A piece just added, to be shown where it is.
    added: Option<String>,
    /// Whether the dialog that adds a file is open.
    adding: bool,
    /// How many imports are under way.
    importing: usize,
    updates: Entity<Updates>,
    /// Where the page is scrolled to: it is found there again after a piece's page.
    scroll: ScrollHandle,
    focus: FocusHandle,
}

impl EventEmitter<Back> for PiecesPage {}
impl EventEmitter<OpenRepositories> for PiecesPage {}
impl EventEmitter<OpenPiano> for PiecesPage {}

/// The name of a level, shorter where there is less room.
pub fn level_name(at: usize, tight: bool) -> String {
    let (name, _) = LEVEL_NAMES[at];
    match tight {
        true => name.replace("intermediate", "mid"),
        false => name.to_owned(),
    }
}

/// A number that starts a sentence, in words when it is under a hundred.
pub fn in_words(number: usize) -> String {
    const UNITS: [&str; 20] = [
        "No",
        "One",
        "Two",
        "Three",
        "Four",
        "Five",
        "Six",
        "Seven",
        "Eight",
        "Nine",
        "Ten",
        "Eleven",
        "Twelve",
        "Thirteen",
        "Fourteen",
        "Fifteen",
        "Sixteen",
        "Seventeen",
        "Eighteen",
        "Nineteen",
    ];
    const TENS: [&str; 8] = [
        "Twenty", "Thirty", "Forty", "Fifty", "Sixty", "Seventy", "Eighty", "Ninety",
    ];
    match number {
        0..=19 => UNITS[number].to_owned(),
        20..=99 => match (TENS[number / 10 - 2], number % 10) {
            (tens, 0) => tens.to_owned(),
            (tens, unit) => format!("{tens}-{}", UNITS[unit].to_lowercase()),
        },
        _ => number.to_string(),
    }
}

impl PiecesPage {
    /// Its pieces are heard on `output`.
    pub fn new(
        shelf: Entity<Shelf>,
        updates: Entity<Updates>,
        output: Output,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&shelf, |this, _, cx| {
            this.hold_updates(cx);
            // First: a piece that arrives may have another row.
            this.listening
                .update(cx, |listening, cx| listening.follow(cx));
            this.place(cx);
            this.hush(cx);
            cx.notify();
        })
        .detach();
        // The page of the piece takes its place.
        cx.subscribe(&shelf, |this, _, _: &Play, cx| this.look_inside(false, cx))
            .detach();
        cx.subscribe(&shelf, |this, _, _: &Listen, cx| {
            this.look_inside(false, cx)
        })
        .detach();
        let listening = cx.new(|cx| Listening::new(shelf.clone(), output, cx));
        let scroll = ScrollHandle::new();
        let pieces = cx.new(|cx| {
            Pieces::new(shelf.clone(), cx).heard_by(listening.clone(), scroll.clone(), cx)
        });
        cx.observe(&pieces, |_, _, cx| cx.notify()).detach();
        let mut page = Self {
            shelf,
            pieces,
            listening,
            places: Default::default(),
            count: 0,
            chosen: None,
            last: None,
            last_at: None,
            open: false,
            settled: false,
            added: None,
            adding: false,
            importing: 0,
            updates,
            scroll,
            focus: cx.focus_handle(),
        };
        page.place(cx);
        page
    }

    /// The page is shown, with the keyboard: Escape goes back. It is at `level`, or where it was.
    pub fn enter(&mut self, level: Option<u8>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(level) = level {
            self.chosen = Some(usize::from(level.max(1)) - 1);
        }
        // Emptied since, it is no longer a choice.
        if self.chosen == Some(YOURS) && self.places[YOURS].is_empty() {
            self.chosen = None;
        }
        self.look_inside(true, cx);
        self.pieces.update(cx, |pieces, cx| pieces.read(cx));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// The page shows, or no more: only then does it follow what another window does of the pieces
    /// ([`Shelf::look_inside`]).
    fn look_inside(&mut self, open: bool, cx: &mut Context<Self>) {
        // As it is found, then as it was.
        self.open = false;
        self.find_last(cx);
        self.open = open;
        self.shelf.update(cx, |shelf, _| shelf.look_inside(open));
    }

    /// Which piece was played last, unless the page holds to the one it was, and where it is listed.
    fn find_last(&mut self, cx: &App) {
        let shelf = self.shelf.read(cx);
        if !self.open || !self.settled {
            let last = shelf.pieces.first();
            let last = last.filter(|piece| piece.last_played.is_some());
            self.last = last.map(|piece| piece.id.clone());
            self.last_at = None;
        }
        self.settled = shelf.loaded;
        let at = self.last.as_deref().and_then(|last| self.place_of(last));
        self.last_at = at.or(self.last_at);
    }

    /// The page is shown, as [`PiecesPage::enter`] does, at the player's own pieces.
    pub fn enter_yours(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = Some(YOURS);
        self.enter(None, window, cx);
    }

    /// Another page takes its place.
    fn leave(&mut self, cx: &mut Context<Self>) {
        self.adding = false;
        self.look_inside(false, cx);
        self.pieces.update(cx, |pieces, cx| pieces.rest(cx));
        self.listening
            .update(cx, |listening, cx| listening.stop(cx));
    }

    /// Silence, once the piece heard is not in the list shown: nothing there would stop it.
    fn hush(&mut self, cx: &mut Context<Self>) {
        let items = &self.places[self.shown()];
        let listening = self.listening.read(cx);
        if !items.iter().any(|item| listening.is_of(item)) {
            self.listening
                .update(cx, |listening, cx| listening.stop(cx));
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            // A dialog or a menu takes its own Escape before this.
            "escape" => self.back(cx),
            "tab" => self.step(event.keystroke.modifiers.shift, window, cx),
            _ => {}
        }
    }

    /// The keyboard goes from a button that plays a piece to the next, or to the one before; past the
    /// last one, to the page.
    fn step(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let pieces = self.pieces.clone();
        let dialogs = pieces.read(cx).dialogs.clone();
        if self.adding || dialogs.read(cx).is_open(cx) {
            return;
        }
        let items = self.places[self.shown()].clone();
        if !pieces.update(cx, |pieces, cx| pieces.step(&items, back, window, cx)) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self.leave(cx);
        self.scroll.set_offset(Point::default());
        cx.emit(Back);
    }

    /// Lists the pieces again, once the shelf changed.
    fn place(&mut self, cx: &mut Context<Self>) {
        let (places, count) = piece_list::places(self.shelf.read(cx));
        self.places = places.map(Rc::new);
        self.count = count;
        self.find_last(cx);
        if let Some(at) = self.added.as_deref().and_then(|added| self.place_of(added)) {
            self.chosen = Some(at);
            self.added = None;
        }
    }

    /// Where the piece `id` of the library is listed: its level, when it has one.
    fn place_of(&self, id: &str) -> Option<usize> {
        let has = |items: &Rc<Vec<Item>>| items.iter().any(|item| item.piece() == Some(id));
        self.places.iter().position(has)
    }

    /// Which list shows: the one chosen, even emptied since, else the one of the piece played last, else
    /// the first with a piece.
    fn shown(&self) -> usize {
        let first = || self.places.iter().position(|items| !items.is_empty());
        let known = self.chosen.or(self.last_at);
        known.or_else(first).unwrap_or(0)
    }

    /// A restart waits for the imports and the downloads of pieces, whichever screen shows.
    fn hold_updates(&self, cx: &mut Context<Self>) {
        let held = self.importing > 0 || self.shelf.read(cx).is_downloading();
        self.updates
            .update(cx, |updates, cx| updates.hold(held, cx));
    }

    /// The dialog that adds a file goes, and the page has the keyboard again.
    fn close_adding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding = false;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// The file picker; what it returns is imported.
    fn pick(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Add".into()),
        });
        cx.spawn(async move |this, cx| match chosen.await {
            Ok(Ok(Some(paths))) => {
                this.update(cx, |this, cx| this.import(paths, cx)).ok();
            }
            Ok(Err(error)) => {
                this.update(cx, |_, cx| {
                    toast(
                        Toast::failure("The file picker did not open").detail(error.to_string()),
                        cx,
                    );
                })
                .ok();
            }
            // Cancelled.
            _ => {}
        })
        .detach();
    }

    /// Imports files, one after the other, off the main thread, then lists the library again, where
    /// the first of them is.
    pub fn import(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let Some(library) = self.shelf.read(cx).library().cloned() else {
            toast(
                Toast::failure("Nowhere to keep the pieces")
                    .detail("Gamme found no home folder to keep them in."),
                cx,
            );
            return;
        };
        self.importing += 1;
        self.hold_updates(cx);
        cx.notify();
        // Gamme quitting waits for it.
        let import = async move {
            let results = paths.iter().map(|path| library.import(path));
            results.collect::<Vec<Result<Piece, ImportError>>>()
        };
        let imported = last_writes::spawn_uncounted(import, cx);
        cx.spawn(async move |this, cx| {
            let Ok(results) = imported.recv().await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.importing -= 1;
                this.hold_updates(cx);
                let mut added = results.iter().filter_map(|result| result.as_ref().ok());
                if let Some(piece) = added.next() {
                    this.added = Some(piece.id.clone());
                }
                this.shelf.update(cx, |shelf, cx| shelf.refresh(cx));
                announce(results, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The levels, and the player's own pieces when there are some, or they show.
    fn levels(&self, shown: usize, tight: bool, cx: &mut Context<Self>) -> ChoiceBar {
        let this = cx.entity().downgrade();
        let choose = move |at: usize, _: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.chosen = Some(at);
                this.hush(cx);
                cx.notify();
            })
            .ok();
        };
        let mut bar = ChoiceBar::new("levels", "The level", shown, choose).tight(tight);
        for at in 0..YOURS {
            bar = bar.choice(format!("level-{}", at + 1), level_name(at, tight));
        }
        match self.places[YOURS].is_empty() && shown != YOURS {
            true => bar,
            false => bar.choice("level-yours", "Your pieces"),
        }
    }

    /// The pieces listed at a level that are missing or changed: those its button keeps here.
    fn to_keep(&self, level: usize) -> impl Iterator<Item = &Row> {
        piece_list::to_keep(&self.places[level])
    }

    /// The ways to more pieces, and to keep some here.
    fn ways(&self, shown: usize, cx: &mut Context<Self>) -> Div {
        let importing = self.importing > 0;
        let add = Button::secondary(
            "import",
            if importing {
                "Adding…"
            } else {
                "Add my own music"
            },
        )
        .leading(Icon::Plus)
        .disabled(importing)
        .on_click(cx.listener(|this, _, _, cx| {
            this.adding = true;
            cx.notify();
        }));
        let web = Button::quiet("repositories", "More pieces from the web").on_click(cx.listener(
            |this, _, _, cx| {
                this.leave(cx);
                cx.emit(OpenRepositories);
            },
        ));
        let shelf = self.shelf.read(cx);
        let busy = shelf.job.as_ref().is_some_and(|job| job.running);
        let own = shelf.sources.iter().find(|source| source.own());
        let count = own.map_or(0, |own| own.entries().len());
        let (all, weight) = shelf.to_keep();
        let (mut some, mut some_weight, mut added) = (0, 0, false);
        for row in (shown < YOURS)
            .then(|| self.to_keep(shown))
            .into_iter()
            .flatten()
        {
            some += 1;
            some_weight += row.bytes;
            added |= row.from.is_some();
        }
        // The level's own goes when it would do the same as the other.
        let same = some == all && !added;
        let of_level = (!busy && some > 0 && !same).then(|| {
            let words = format!("Keep this level for offline ({})", megabytes(some_weight));
            Button::quiet("keep-level", words).on_click(cx.listener(move |this, _, _, cx| {
                let rows = this.to_keep(shown);
                let places: HashSet<Place> = rows.map(|row| row.place.clone()).collect();
                this.shelf.update(cx, |shelf, cx| shelf.keep(&places, cx));
            }))
        });
        let of_all = (!busy && all > 0).then(|| {
            let which = match all {
                all if all == count => format!("all {all}"),
                1 => "the last one".to_owned(),
                all => format!("the other {all}"),
            };
            let words = format!("Keep {which} for offline ({})", megabytes(weight));
            let shelf = self.shelf.clone();
            Button::quiet("keep-all", words).on_click(move |_, _, cx| {
                shelf.update(cx, |shelf, cx| shelf.keep_own(cx));
            })
        });
        div()
            .w_full()
            .mt(px(22.))
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .child(add)
            .child(web)
            // At the right, together: on a line of their own where there is no room beside the others.
            .child(
                div()
                    .ml_auto()
                    .max_w_full()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(10.))
                    .children(of_level)
                    .children(of_all),
            )
    }

    /// Says that Gamme's own list could not be read, and is not known.
    fn no_list(&self, cx: &App) -> Option<Notice> {
        self.shelf.read(cx).no_list().then(|| {
            let shelf = self.shelf.clone();
            let again = Button::secondary("levels-again", "Try again")
                .on_click(move |_, _, cx| shelf.update(cx, |shelf, cx| shelf.try_again(cx)));
            Notice::new(
                "levels-none",
                Icon::Warning,
                "Gamme could not get its list of pieces",
                "Check that this computer is on the internet. You can still add your own music.",
            )
            .action(again)
        })
    }

    /// The dialog that adds a file. A file is dropped on it as on the page.
    fn dialog(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let this = cx.entity().downgrade();
        let dialog = Modal::new("add-music", "Add my own music")
            .sentence(
                "Choose a file from your computer, or drop it anywhere on this window. Gamme keeps \
                 a copy.",
            )
            .takes_focus()
            .open(self.adding)
            .on_close(move |window, cx| {
                this.update(cx, |this, cx| this.close_adding(window, cx))
                    .ok();
            })
            .child(Notice::new(
                "add-music-files",
                icons::BOOK,
                "Files that work",
                "Sheet music saved as MusicXML or MEI. MIDI files too, with falling notes only: \
                 they hold no sheet music.",
            ))
            .action(
                Button::primary("add-music-choose", "Choose a file").on_click(cx.listener(
                    |this, _, window, cx| {
                        this.close_adding(window, cx);
                        this.pick(cx);
                    },
                )),
            );
        // The dialog takes what is meant for the page: this is over both, and lets the rest through.
        let room = window.viewport_size();
        let catch = self.adding.then(|| {
            let catch = div()
                .id("add-music-drop")
                .w(room.width)
                .h(room.height)
                .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                    this.close_adding(window, cx);
                    this.import(paths.paths().to_vec(), cx);
                }));
            // From the window's corner, wherever the page is scrolled to.
            let catch = anchored().position(point(px(0.), px(0.))).child(catch);
            deferred(catch).with_priority(layer::MODAL + 1)
        });
        div().absolute().child(dialog).children(catch)
    }
}

/// What the imports said: one line for the pieces that came in, one toast for each that did not.
fn announce(results: Vec<Result<Piece, ImportError>>, cx: &mut App) {
    let mut added = Vec::new();
    for result in results {
        match result {
            Ok(piece) => added.push(piece),
            Err(error) => toast(Toast::failure("Not added").detail(error.to_string()), cx),
        }
    }
    match added.as_slice() {
        [] => {}
        [piece] => toast(Toast::success("Added ").quoted_title(&piece.title), cx),
        several => toast(
            Toast::success(format!("Added {} pieces", several.len())),
            cx,
        ),
    }
}

impl Render for PiecesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = meter::page("the page of the pieces");
        let p = palette(cx);
        let tight = is_tight(window);
        let shown = self.shown();
        let items = self.places[shown].clone();
        // The button that had the keyboard went with its piece: the page has it again.
        let focused = self.pieces.read(cx).focused(window);
        if focused.is_some_and(|name| !items.iter().any(|item| item.name() == name)) {
            let focus = self.focus.clone();
            window.defer(cx, move |window, cx| window.focus(&focus, cx));
        }
        let line = match self.count {
            0 => "Pick one to see it and hear it.".to_owned(),
            1 => "One piece. Pick it to see it and hear it.".to_owned(),
            count => format!(
                "{} pieces, from easy to hard. Pick one to see it and hear it.",
                in_words(count)
            ),
        };
        let asks = match shown {
            YOURS => "Those you played and the files you added, the last played first.",
            level => LEVEL_NAMES[level].1,
        };
        let list = match items.is_empty() {
            false => {
                Pieces::grid(&self.pieces, "pieces-list", items, window, cx).into_any_element()
            }
            true => EmptyLine::new(
                "pieces-empty",
                icons::MUSIC,
                match (shown, self.shelf.read(cx).first_reading()) {
                    (YOURS, _) => "Nothing here yet: play a piece, or add your own music below.",
                    (_, true) => "Gamme is getting its list of pieces…",
                    (_, false) => "No piece at this level yet.",
                },
            )
            .into_any_element(),
        };
        let back = Button::quiet("pieces-back", "Home")
            .leading(Icon::Previous)
            .tooltip("Go back (Escape)")
            .on_click(cx.listener(|this, _, _, cx| this.back(cx)));
        let this = cx.entity().downgrade();
        let to_piano = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.leave(cx);
                cx.emit(OpenPiano);
            })
            .ok();
        };
        let chip = piano_here::chip(is_narrow(window), to_piano, cx);
        let bar = TopBar::default().back(back).children(chip);
        let above = |element: AnyElement| div().w_full().mt(space::XL).child(element);
        let no_list = self.no_list(cx).map(|it| above(it.into_any_element()));
        let job = job_card(&self.shelf, cx).map(|it| above(it.into_any_element()));
        let levels = self.levels(shown, tight, cx);
        let ways = self.ways(shown, cx);
        // Nothing is said of them before the library was read.
        let known = self.shelf.read(cx).loaded;
        let dialogs = self.pieces.read(cx).dialogs.clone();

        div()
            .id("pieces-page")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .bg(p.bg)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            // A file dragged over the window says where it would go.
            .drag_over::<ExternalPaths>(|style, _, _, cx| style.bg(palette(cx).hover))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.import(paths.paths().to_vec(), cx);
            }))
            .child(
                // As high as what it holds: held to the window, it would leave nothing to scroll.
                div()
                    .w_full()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(bar)
                    .child(
                        div()
                            .w(Air::of(window).column())
                            .max_w_full()
                            .px(space::XXL)
                            .pt(space::MD)
                            .pb(px(64.))
                            .flex()
                            .flex_col()
                            .child(Heading::new("pieces-title", "Choose a piece", line))
                            .children(no_list)
                            .children(job)
                            .child(div().w_full().mt(space::XL).child(levels))
                            .child(
                                div()
                                    .mt(px(14.))
                                    .mb(space::LG)
                                    .face(display::BODY)
                                    .text_color(p.mute)
                                    .child(asks),
                            )
                            .when(known, |page| page.child(list))
                            .child(ways),
                    ),
            )
            .child(self.dialog(window, cx))
            .child(dialogs)
            .children(drawn)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::{Cell, RefCell};
    use std::collections::BTreeSet;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::Ordering::Relaxed;

    use std::time::{Duration, Instant};

    use gpui_design_system::{Identity, Menu, Theme};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        App, AppContext as _, ElementId, Entity, ExternalPaths, FileDropEvent, KeyUpEvent,
        Keystroke, ScrollDelta, ScrollWheelEvent, TestAppContext, VisualTestContext, point, px,
        size,
    };

    use super::{Back, PiecesPage, in_words};
    use crate::daily::testing::FakeClock;
    use crate::daily::{self, Daily};
    use crate::last_writes::testing::{after_gpui, run_then_quit};
    use crate::library::Piece;
    use crate::listening::testing::Silent;
    use crate::paths;
    use crate::piece_file::Kind;
    use crate::piece_list::{Item, Pieces, YOURS};
    use crate::progress::Store;
    use crate::repositories::testing::{ADDRESS, Apart, Slow, World, score, until};
    use crate::repositories::{Leaving, OWN, Repository};
    use crate::repository::{LEVELS, LIST};
    use crate::shelf::{Fetch, Play, Row, Shelf, Stand};
    use crate::shelf_view::{PieceDialogs, row_name};
    use crate::theme;
    use crate::update::testing::Fake;
    use crate::updates::Updates;
    use crate::web;

    /// The sizes of a window: normal, low, small, narrow.
    const SIZES: [(f32, f32); 4] = [(1_100., 700.), (1_100., 560.), (900., 560.), (480., 760.)];

    struct Shown<'a> {
        page: Entity<PiecesPage>,
        shelf: Entity<Shelf>,
        updates: Entity<Updates>,
        /// What its pieces are heard on.
        silent: Silent,
        cx: &'a mut VisualTestContext,
    }

    fn page<'a>(world: &World, fake: Option<&Fake>, cx: &'a mut TestAppContext) -> Shown<'a> {
        page_on(Silent::default(), world, fake, cx)
    }

    /// The same, its pieces heard on `silent`.
    fn page_on<'a>(
        silent: Silent,
        world: &World,
        fake: Option<&Fake>,
        cx: &'a mut TestAppContext,
    ) -> Shown<'a> {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let (library, store) = (world.library().clone(), world.store().clone());
        let repositories = world.repositories.clone();
        let shelf = cx.new(|cx| Shelf::with(Some(library), Some(repositories), Some(store), cx));
        let (here, config) = (fake.map(Fake::here), fake.map(Fake::config));
        let updates = cx.new(|cx| Updates::new(here, config, false, cx));
        let (of, with) = (shelf.clone(), updates.clone());
        let output = silent.output();
        let (page, cx) = cx.add_window_view(|_, cx| PiecesPage::new(of, with, output, cx));
        cx.simulate_resize(size(px(1_100.), px(1_400.)));
        cx.run_until_parked();
        Shown {
            page,
            shelf,
            updates,
            silent,
            cx,
        }
    }

    fn publish_at(world: &World, address: &str, keys: &[&str]) {
        let scores: Vec<_> = keys.iter().map(|key| score(key)).collect();
        let pieces: Vec<_> = keys
            .iter()
            .zip(&scores)
            .map(|(key, bytes)| (*key, bytes.as_slice()))
            .collect();
        world.publish(address, &pieces);
    }

    fn publish(world: &World, keys: &[&str]) {
        publish_at(world, OWN, keys);
    }

    /// The list at `address` changes.
    fn relist(world: &World, address: &str, change: impl FnOnce(&mut Vec<serde_json::Value>)) {
        let list = world.web.files.lock().unwrap()[&format!("{address}{LIST}")].clone();
        let mut list: serde_json::Value = serde_json::from_slice(&list.unwrap()).unwrap();
        change(list["pieces"].as_array_mut().unwrap());
        let list = list.to_string().into_bytes();
        world.give(&format!("{address}{LIST}"), Ok(list));
    }

    /// Gamme publishes this many pieces in each level, from the first.
    fn publish_levels(world: &World, counts: &[usize]) {
        let count: usize = counts.iter().sum();
        let keys: Vec<_> = (0..count).map(|index| index.to_string()).collect();
        let keys: Vec<_> = keys.iter().map(String::as_str).collect();
        publish(world, &keys);
        let levels = counts
            .iter()
            .enumerate()
            .flat_map(|(at, count)| std::iter::repeat_n(at + 1, *count));
        relist(world, OWN, |pieces| {
            for (piece, level) in pieces.iter_mut().zip(levels) {
                piece["level"] = level.into();
            }
        });
    }

    fn named(name: String) -> ElementId {
        ElementId::Name(name.into())
    }

    /// The row of a piece of a list.
    fn row_of(row: &Row) -> ElementId {
        named(row_name(row))
    }

    /// The row of a piece no list has.
    fn piece_of(piece: &Piece) -> ElementId {
        named(format!("piece-{}", piece.id))
    }

    impl Shown<'_> {
        fn has(&mut self, id: impl Into<ElementId>) -> bool {
            self.cx.run_until_parked();
            self.cx.update(|window, _| window.try_find(id).is_some())
        }

        /// The library holds `count` pieces of no list, some with no composer, some with no score.
        fn fill(&mut self, count: usize) {
            let piece = |index: usize| Piece {
                id: format!("{index:024x}"),
                title: format!("Study {index}"),
                composer: (!index.is_multiple_of(3)).then(|| "A. Writer".to_owned()),
                kind: match index % 4 {
                    0 => Kind::Midi,
                    _ => Kind::MusicXml,
                },
                file: "score.musicxml".to_owned(),
                imported_at: 1_700_000_000,
                last_played: None,
                hands: None,
                practice: None,
                source: None,
            };
            self.shelf.update(self.cx, |shelf, cx| {
                shelf.pieces = (0..count).map(piece).collect();
                cx.notify();
            });
            self.cx.run_until_parked();
        }

        fn first(&mut self) -> Row {
            self.shelf
                .read_with(self.cx, |shelf, _| shelf.first().unwrap().clone())
        }

        /// The last piece of a level.
        fn last(&mut self, level: u8) -> Row {
            self.shelf.read_with(self.cx, |shelf, _| {
                shelf.level(level).last().unwrap().clone()
            })
        }

        /// The titles listed, a level after the other.
        fn titles(&mut self) -> Vec<Vec<String>> {
            self.cx.run_until_parked();
            self.page.read_with(self.cx, |page, _| {
                let titles = page.places.iter().map(|items| {
                    let titles = items.iter().map(|item| item.title().to_owned());
                    titles.collect()
                });
                titles.collect()
            })
        }

        fn shows(&mut self) -> usize {
            self.cx.run_until_parked();
            self.page.read_with(self.cx, |page, _| page.shown())
        }

        fn resize(&mut self, (width, height): (f32, f32)) {
            self.cx.simulate_resize(size(px(width), px(height)));
            self.cx.run_until_parked();
        }

        /// Turns the wheel over the page, down when `by` is negative.
        fn turn(&mut self, by: f32) {
            self.cx.simulate_event(ScrollWheelEvent {
                position: point(px(200.), px(300.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(by))),
                ..Default::default()
            });
            self.cx.run_until_parked();
        }

        /// Whether `id` is whole in the window.
        fn sees(&mut self, id: impl Into<ElementId>) -> bool {
            self.cx.run_until_parked();
            self.cx.update(|window, _| {
                let height = window.viewport_size().height;
                window
                    .try_find(id)
                    .is_some_and(|it| it.bounds().top() >= px(0.) && it.bounds().bottom() <= height)
            })
        }

        fn click(&mut self, id: impl Into<ElementId>) {
            self.cx.update(|window, cx| window.click(id, cx));
            self.cx.run_until_parked();
        }

        /// Opens the menu of a row, then picks its entry `what`.
        fn pick(&mut self, row: &Row, what: &str) {
            let menu = self.menu(row);
            menu.update_in(self.cx, |menu, window, cx| menu.open(window, cx));
            self.cx.run_until_parked();
            self.click(named(format!("{}-{what}", row_name(row))));
        }

        fn menu(&mut self, row: &Row) -> Entity<Menu> {
            self.page.update(self.cx, |page, cx| {
                let dialogs = page.pieces.read(cx).dialogs.clone();
                PieceDialogs::row_menu(&dialogs, row, cx)
            })
        }

        /// The titles of the pieces played from here on.
        fn played(&mut self) -> Rc<RefCell<Vec<String>>> {
            let played = Rc::new(RefCell::new(Vec::new()));
            let (heard, shelf) = (played.clone(), self.shelf.clone());
            self.cx.update(|_, cx| {
                cx.subscribe(&shelf, move |_, Play(piece), _| {
                    heard.borrow_mut().push(piece.title.clone());
                })
                .detach();
            });
            played
        }

        /// How many of the pieces are drawn, in view or not.
        fn drawn(&mut self) -> usize {
            let ids: Vec<_> = self.page.read_with(self.cx, |page, _| {
                let items = page.places[page.shown()].iter();
                items.map(|item| named(item.name())).collect()
            });
            self.cx.update(|window, _| {
                let drawn = ids.into_iter().filter_map(|id| window.try_find(id));
                drawn.count()
            })
        }
    }

    #[test]
    fn a_number_under_a_hundred_is_in_words() {
        assert_eq!(in_words(2), "Two");
        assert_eq!(in_words(19), "Nineteen");
        assert_eq!(in_words(60), "Sixty");
        assert_eq!(in_words(72), "Seventy-two");
        assert_eq!(in_words(1_060), "1060");
    }

    #[gpui_kit::test]
    fn a_piece_is_listed_once_downloaded_or_not(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[2, 1]);
        // Another list has one of them too, and one of its own.
        publish_at(&world, ADDRESS, &["0", "e"]);
        world.add();
        let mut shown = page(&world, None, cx);
        let all = |shown: &mut Shown| -> Vec<String> {
            let mut all: Vec<_> = shown.titles().into_iter().flatten().collect();
            all.sort();
            all
        };
        let titles = ["Study 0", "Study 1", "Study 2", "Study e"];
        assert_eq!(all(&mut shown), titles);

        let played = shown.played();
        let row = shown.first();
        shown.click(row_of(&row));
        assert_eq!(played.borrow().len(), 1, "it is downloaded, and opens");
        shown.shelf.read_with(shown.cx, |shelf, _| {
            assert_eq!(shelf.pieces.len(), 1);
            assert!(matches!(shelf.first().unwrap().stand, Stand::Here(_)));
        });
        assert_eq!(all(&mut shown), titles);
        assert_eq!(shown.titles()[YOURS], [""; 0]);
        assert!(!shown.has("level-yours"));
    }

    #[gpui_kit::test]
    fn the_players_own_pieces_are_the_last_played_first_and_at_their_level_too(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        publish_levels(&world, &[2, 2]);
        // Kept for offline and never played: its level alone has it.
        let own = world.repositories.list().remove(0);
        let own = world
            .repositories
            .refresh(&own, &web::Cancel::default())
            .unwrap();
        world.all(&own);
        let library = world.library();
        for name in ["mine", "other"] {
            let file = world.home.path().join(format!("{name}.musicxml"));
            std::fs::write(&file, score(name)).unwrap();
            library.import(&file).unwrap();
        }
        for (title, at) in [("Study 0", 10), ("other", 20), ("Study 3", 30)] {
            let pieces = library.list();
            let piece = pieces.iter().find(|piece| piece.title == title).unwrap();
            library.mark_played(&piece.id, at).unwrap();
        }
        let mut shown = page(&world, None, cx);
        shown
            .page
            .update_in(shown.cx, |page, window, cx| page.enter_yours(window, cx));
        assert_eq!(shown.shows(), YOURS);
        let titles = shown.titles();
        assert_eq!(titles[YOURS], ["Study 3", "other", "Study 0", "mine"]);
        assert_eq!(titles[0], ["Study 0", "Study 1"]);
        assert_eq!(titles[1], ["Study 2", "Study 3"]);
        // One in two lists is one piece.
        assert_eq!(shown.page.read_with(shown.cx, |page, _| page.count), 6);
    }

    #[gpui_kit::test]
    fn a_piece_not_here_is_the_players_only_when_begun(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[2]);
        // Those of another list have no level.
        publish_at(&world, ADDRESS, &["e", "f"]);
        relist(&world, ADDRESS, |pieces| {
            for piece in pieces {
                piece.as_object_mut().unwrap().remove("level");
            }
        });
        let added = world.add();
        world.all(&added);
        let library = world.library();
        for piece in library.list() {
            if piece.title == "Study e" {
                let step = BTreeSet::from([("a passage".to_owned(), 1)]);
                world.store().pass_steps(&piece.id, &step).unwrap();
            }
            library.remove(&piece.id).unwrap();
        }
        let mut shown = page(&world, None, cx);
        let titles = shown.titles();
        assert_eq!(titles[YOURS], ["Study e"]);
        assert_eq!(titles[0], ["Study 0", "Study 1"]);
        assert_eq!(shown.page.read_with(shown.cx, |page, _| page.count), 3);
    }

    /// Gamme's list and an added one, given, have the file of "Study 0".
    fn publish_twice(world: &World) -> Repository {
        publish_levels(world, &[2]);
        publish_at(world, ADDRESS, &["0"]);
        world.add()
    }

    /// The only piece of the library is begun: a step is passed, and nothing says when it was played.
    fn begin(world: &World) -> Piece {
        let piece = world.library().list().remove(0);
        let step = BTreeSet::from([("a passage".to_owned(), 1)]);
        world.store().pass_steps(&piece.id, &step).unwrap();
        piece
    }

    #[gpui_kit::test]
    fn a_begun_piece_not_here_comes_back_from_its_own_list_though_gammes_has_it(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        world.all(&publish_twice(&world));
        let piece = begin(&world);
        world.library().remove(&piece.id).unwrap();
        let mut shown = page(&world, None, cx);
        let titles = shown.titles();
        assert_eq!(titles[YOURS], ["Study 0"], "the begun piece is missing");
        assert_eq!(titles[0], ["Study 0", "Study 1"], "and at its level, once");
        assert_eq!(shown.page.read_with(shown.cx, |page, _| page.count), 2);
        // At its level too, a click finds what was learned of it.
        for list in [0, YOURS] {
            let item = shown
                .page
                .read_with(shown.cx, |page, _| page.places[list][0].clone());
            let shelf = shown.shelf.clone();
            shown.cx.update(|_, cx| Pieces::open(&shelf, &item, cx));
            shown.cx.run_until_parked();
            let back = world.library().list();
            let ids: Vec<_> = back.iter().map(|piece| &piece.id).collect();
            assert_eq!(ids, [&piece.id], "it came without what was learned");
            assert_eq!(shown.titles()[YOURS], ["Study 0"]);
            world.library().remove(&piece.id).unwrap();
            shown.shelf.update(shown.cx, |shelf, cx| shelf.refresh(cx));
            shown.cx.run_until_parked();
        }
    }

    #[gpui_kit::test]
    fn a_begun_piece_here_is_the_players_though_gammes_list_has_it(cx: &mut TestAppContext) {
        let world = World::new();
        world.all(&publish_twice(&world));
        begin(&world);
        let mut shown = page(&world, None, cx);
        let titles = shown.titles();
        assert_eq!(titles[YOURS], ["Study 0"], "the begun piece is missing");
        assert_eq!(titles[0], ["Study 0", "Study 1"]);
    }

    #[gpui_kit::test]
    fn a_begun_piece_got_again_from_gammes_list_is_still_the_players(cx: &mut TestAppContext) {
        let world = World::new();
        world.all(&publish_twice(&world));
        let piece = begin(&world);
        world.library().remove(&piece.id).unwrap();
        let mut shown = page(&world, None, cx);
        let row = shown.first();
        shown
            .shelf
            .update(shown.cx, |shelf, cx| shelf.download(&row.place, false, cx));
        let titles = shown.titles();
        assert_eq!(world.library().list().len(), 1);
        assert_eq!(titles[YOURS], ["Study 0"], "the begun piece is missing");
    }

    #[gpui_kit::test]
    fn a_begun_piece_is_the_players_after_its_list_changes_its_file(cx: &mut TestAppContext) {
        let world = World::new();
        publish_at(&world, ADDRESS, &["e"]);
        let added = world.add();
        // Begun as a file of the player's, it keeps that name once its list gives it.
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("e")).unwrap();
        world.library().import(&file).unwrap();
        let piece = begin(&world);
        world.library().remove(&piece.id).unwrap();
        world.all(&added);
        assert_eq!(world.library().list()[0].id, piece.id);
        let new = score("e again");
        world.publish(ADDRESS, &[("e", &new)]);
        let cancel = web::Cancel::default();
        world.repositories.refresh(&added, &cancel).unwrap();
        let mut shown = page(&world, None, cx);
        let titles = shown.titles();
        assert_eq!(titles[YOURS], ["Study e"], "the begun piece is missing");
        assert_eq!(titles[0], ["Study e"]);
    }

    #[gpui_kit::test]
    fn a_begun_piece_is_kept_for_offline_from_its_own_list(cx: &mut TestAppContext) {
        let world = World::new();
        world.all(&publish_twice(&world));
        let piece = begin(&world);
        world.library().remove(&piece.id).unwrap();
        let mut shown = page(&world, None, cx);
        shown.click("keep-all");
        let ids: BTreeSet<_> = world.library().list().into_iter().map(|it| it.id).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&piece.id), "it came without what was learned");
        assert!(!shown.has("keep-all"));
    }

    #[gpui_kit::test]
    fn a_new_version_that_gammes_list_has_too_is_not_another_piece(cx: &mut TestAppContext) {
        let world = World::new();
        let added = publish_twice(&world);
        world.all(&added);
        let new = score("0 again");
        world.publish(OWN, &[("0", &new), ("1", &score("1"))]);
        world.publish(ADDRESS, &[("0", &new)]);
        let cancel = web::Cancel::default();
        world.repositories.refresh(&added, &cancel).unwrap();
        let mut shown = page(&world, None, cx);
        assert_eq!(shown.titles()[0], ["Study 0", "Study 1"], "listed twice");
        assert_eq!(shown.page.read_with(shown.cx, |page, _| page.count), 2);
        shown.click("keep-all");
        assert_eq!(world.library().list().len(), 2, "a second copy came");
    }

    #[gpui_kit::test]
    fn a_begun_piece_with_a_new_file_is_the_players_once(cx: &mut TestAppContext) {
        let world = World::new();
        publish_at(&world, ADDRESS, &["e"]);
        let added = world.add();
        // Begun as a file of the player's, it keeps that name once its list gives it.
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("e")).unwrap();
        world.library().import(&file).unwrap();
        let piece = begin(&world);
        world.library().remove(&piece.id).unwrap();
        world.all(&added);
        world.publish(ADDRESS, &[("e", &score("e again"))]);
        let cancel = web::Cancel::default();
        let added = world.repositories.refresh(&added, &cancel).unwrap();
        world.all(&added);
        assert_eq!(world.library().list()[0].id, piece.id);
        // Gamme's list still has the file it was begun with.
        publish(&world, &["e"]);
        let mut shown = page(&world, None, cx);
        assert_eq!(shown.titles()[YOURS], ["Study e"], "listed twice");
    }

    #[gpui_kit::test]
    fn a_piece_begun_as_a_file_comes_back_though_its_only_list_changed_it(cx: &mut TestAppContext) {
        let world = World::new();
        publish_at(&world, ADDRESS, &["e"]);
        let added = world.add();
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("e")).unwrap();
        world.library().import(&file).unwrap();
        let piece = begin(&world);
        world.library().remove(&piece.id).unwrap();
        // It changes twice, and does not answer after each, for a window that knows its first list.
        let cancel = web::Cancel::default();
        for new in ["e again", "e once more"] {
            world.publish(ADDRESS, &[("e", &score(new))]);
            world.repositories.refresh(&added, &cancel).unwrap();
            world.lose_network();
            world.repositories.refresh(&added, &cancel).unwrap_err();
        }
        world.publish(ADDRESS, &[("e", &score("e once more"))]);
        let mut shown = page(&world, None, cx);
        let titles = shown.titles();
        assert_eq!(titles[YOURS], ["Study e"], "the begun piece is missing");
        let item = shown
            .page
            .read_with(shown.cx, |page, _| page.places[YOURS][0].clone());
        let shelf = shown.shelf.clone();
        shown.cx.update(|_, cx| Pieces::open(&shelf, &item, cx));
        shown.cx.run_until_parked();
        let ids: Vec<_> = world.library().list().into_iter().map(|it| it.id).collect();
        assert_eq!(ids, [piece.id], "it came without what was learned");
    }

    /// "new", in a list that replaces the file the player began, and "old", in another that still has
    /// it. `updated`: the player got the new file as the piece begun before.
    fn begun_in_two_lists(updated: bool) -> (World, Piece) {
        let world = World::new();
        world.publish(ADDRESS, &[("new", &score("e"))]);
        let added = world.add();
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("e")).unwrap();
        world.library().import(&file).unwrap();
        let piece = begin(&world);
        world.library().remove(&piece.id).unwrap();
        world.publish(ADDRESS, &[("new", &score("e again"))]);
        let cancel = web::Cancel::default();
        let added = world.repositories.refresh(&added, &cancel).unwrap();
        if updated {
            world.all(&added);
            assert_eq!(world.library().list()[0].id, piece.id);
            world.library().remove(&piece.id).unwrap();
        }
        let other = "https://example.org/others/";
        world.publish(other, &[("old", &score("e"))]);
        let found = world.repositories.check(other, &cancel).unwrap();
        world.repositories.add(&found).unwrap();
        (world, piece)
    }

    /// Only the piece `key` is the player's; opened after the other, it has what was learned.
    fn goes_to(key: &str, world: &World, piece: &Piece, cx: &mut TestAppContext) {
        let mut shown = page(world, None, cx);
        let titles = shown.titles();
        assert_eq!(titles[YOURS], [format!("Study {key}")], "who is begun");
        let rows: Vec<Row> = shown
            .shelf
            .read_with(shown.cx, |shelf, _| shelf.rows().to_vec());
        let (its, others): (Vec<_>, Vec<_>) = rows.iter().partition(|row| row.place.1 == key);
        for row in others.into_iter().chain(its) {
            shown
                .shelf
                .update(shown.cx, |shelf, cx| shelf.download(&row.place, false, cx));
            shown.cx.run_until_parked();
        }
        let pieces = world.library().list();
        assert_eq!(pieces.len(), 2);
        let kept = pieces.iter().find(|it| it.id == piece.id).unwrap();
        assert_eq!(kept.source.as_ref().unwrap().key, key);
    }

    #[gpui_kit::test]
    fn what_was_learned_goes_to_the_file_played_though_a_list_replaced_it(cx: &mut TestAppContext) {
        let (world, piece) = begun_in_two_lists(false);
        goes_to("old", &world, &piece, cx);
    }

    #[gpui_kit::test]
    fn what_was_learned_stays_with_the_new_file_the_player_got(cx: &mut TestAppContext) {
        let (world, piece) = begun_in_two_lists(true);
        goes_to("new", &world, &piece, cx);
    }

    #[gpui_kit::test]
    fn a_file_is_at_the_level_of_the_first_list_that_gives_it_one(cx: &mut TestAppContext) {
        let world = World::new();
        let other = "https://example.org/others/";
        for address in [ADDRESS, other] {
            publish_at(&world, address, &["e"]);
            let found = world.repositories.check(address, &web::Cancel::default());
            world.repositories.add(&found.unwrap()).unwrap();
        }
        // Added in the same second, either is the first.
        let lists = world.repositories.list();
        for (list, level) in lists[1..].iter().zip([None, Some(2)]) {
            let address = list.address.as_str();
            relist(&world, address, |pieces| pieces[0]["level"] = level.into());
            let read = world.repositories.refresh(list, &web::Cancel::default());
            assert_eq!(read.unwrap().entries()[0].level, level);
        }
        // Not here, then here from the list that gives no level.
        let mut shown = page(&world, None, cx);
        for here in [false, true] {
            if here {
                world.all(&world.repositories.list()[1]);
                shown.shelf.update(shown.cx, |shelf, cx| shelf.refresh(cx));
                shown.cx.run_until_parked();
                assert_eq!(world.library().list().len(), 1);
            }
            let titles = shown.titles();
            assert_eq!(titles[1], ["Study e"], "at no level, here: {here}");
            assert!(titles[YOURS].is_empty(), "never played, here: {here}");
            assert_eq!(shown.page.read_with(shown.cx, |page, _| page.count), 1);
        }
    }

    #[gpui_kit::test]
    fn one_piece_is_kept_for_offline_by_its_menu(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[2, 1]);
        let mut shown = page(&world, None, cx);
        let played = shown.played();
        let row = shown.first();
        shown.pick(&row, "download");
        assert_eq!(world.titles(), BTreeSet::from(["Study 0".to_owned()]));
        assert!(played.borrow().is_empty(), "it does not open");
    }

    #[gpui_kit::test]
    fn a_level_is_downloaded_then_all_the_others(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[2, 3, 1]);
        let mut shown = page(&world, None, cx);
        shown.click("level-2");
        shown.click("keep-level");
        let titles = |keys: &[&str]| -> BTreeSet<String> {
            keys.iter().map(|key| format!("Study {key}")).collect()
        };
        assert_eq!(world.titles(), titles(&["2", "3", "4"]));
        assert!(!shown.has("keep-level"), "all of it is here");
        shown.click("keep-all");
        assert_eq!(world.titles(), titles(&["0", "1", "2", "3", "4", "5"]));
        assert!(!shown.has("keep-all"));
    }

    #[gpui_kit::test]
    fn a_level_is_kept_with_the_pieces_the_added_lists_have_in_it(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[2, 1]);
        // One file is in both lists, and one is of another level.
        publish_at(&world, ADDRESS, &["0", "e", "f"]);
        relist(&world, ADDRESS, |pieces| pieces[2]["level"] = 2.into());
        world.add();
        let mut shown = page(&world, None, cx);
        shown.click("level-1");
        shown.click("keep-level");
        let titles = ["Study 0", "Study 1", "Study e"].map(str::to_owned);
        assert_eq!(world.titles(), BTreeSet::from(titles));
        assert_eq!(
            world.library().list().len(),
            3,
            "the file of both came once"
        );
        assert!(!shown.has("keep-level") && shown.has("keep-all"));
    }

    #[gpui_kit::test]
    fn what_failed_is_still_tried_again_once_another_level_is_kept(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[2, 1]);
        let file = format!("{OWN}scores/0.musicxml");
        world.give(&file, Err(web::Error::Refused(500)));
        let mut shown = page(&world, None, cx);
        shown.click("level-1");
        shown.click("keep-level");
        assert!(shown.has("job-failed"));
        world.give(&file, Ok(score("0")));
        shown.click("level-2");
        shown.click("keep-level");
        assert!(shown.has("job-again"), "the first failure is forgotten");
        shown.click("job-again");
        let titles = ["Study 0", "Study 1", "Study 2"].map(str::to_owned);
        assert_eq!(world.titles(), BTreeSet::from(titles));
        assert!(!shown.has("job-failed"));
    }

    #[gpui_kit::test]
    fn a_new_version_shows_whichever_list_of_the_file_has_it(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[2]);
        publish_at(&world, ADDRESS, &["0"]);
        let added = world.add();
        world.all(&added);
        let new = score("0 again");
        world.publish(ADDRESS, &[("0", &new)]);
        relist(&world, ADDRESS, |pieces| pieces[0]["level"] = 3.into());
        let cancel = web::Cancel::default();
        world.repositories.refresh(&added, &cancel).unwrap();
        let mut shown = page(&world, None, cx);
        let titles = shown.titles();
        assert_eq!(
            titles[0],
            ["Study 0", "Study 1"],
            "where its first list has it"
        );
        assert!(titles[2].is_empty(), "once");
        let row = shown
            .page
            .read_with(shown.cx, |page, _| match &page.places[0][0] {
                Item::Row(row) => row.clone(),
                Item::Piece(_) => panic!("a list has it"),
            });
        assert!(matches!(row.stand, Stand::Changed(_)), "{:?}", row.stand);
        shown.pick(&row, "download");
        let pieces = world.library().list();
        assert_eq!(pieces.len(), 1);
        assert!(pieces[0].has_file(&crate::library::sum(&new)));
    }

    #[gpui_kit::test]
    fn why_a_piece_did_not_arrive_is_said_under_the_pointer(cx: &mut TestAppContext) {
        use gpui_design_system::motion::{HOVER, TOOLTIP};

        let world = World::new();
        publish(&world, &["1", "2"]);
        let file = format!("{OWN}scores/2.musicxml");
        world.give(&file, Err(web::Error::Refused(500)));
        let mut shown = page(&world, None, cx);
        shown.click("keep-all");
        let last = shown.last(1);
        let why = shown.shelf.read_with(shown.cx, |shelf, _| {
            let Some(Fetch::Failed(why)) = shelf.fetch(&last.place) else {
                panic!("it did not fail");
            };
            why.clone()
        });
        assert!(!why.is_empty());
        let done = format!("{}-done", row_name(&last));
        let tooltip = named(format!("{done}-tooltip"));
        assert!(!shown.has(tooltip.clone()));
        shown.cx.update(|window, cx| window.hover(named(done), cx));
        let step = std::time::Duration::from_millis(16);
        for _ in 0..(TOOLTIP + HOVER * 2).as_millis() / step.as_millis() + 1 {
            shown.cx.executor().advance_clock(step);
            shown.cx.update(|window, cx| window.simulate_next_frame(cx));
            shown.cx.run_until_parked();
        }
        shown.cx.update(|window, _| {
            let tooltip = window.try_find(tooltip).expect("nothing under the pointer");
            assert_eq!(tooltip.label(), Some(why.as_str()));
        });
    }

    #[gpui_kit::test]
    fn a_file_is_added_from_the_dialog_and_shown_where_it_is(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[2, 1]);
        let mut shown = page(&world, None, cx);
        assert!(!shown.has("level-yours"));
        assert!(!shown.has("add-music"));
        shown.click("import");
        assert!(shown.has("add-music-files"), "the kinds of file are said");

        // Dropped on the window, the dialog open.
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("mine")).unwrap();
        let position = point(px(40.), px(500.));
        let paths = ExternalPaths([file].into_iter().collect());
        shown
            .cx
            .simulate_event(FileDropEvent::Entered { position, paths });
        shown.cx.simulate_event(FileDropEvent::Submit { position });
        assert_eq!(shown.shows(), YOURS);
        assert_eq!(shown.titles()[YOURS], ["mine"]);
        assert!(!shown.page.read_with(shown.cx, |page, _| page.adding));

        // The very file of a listed piece is that piece, at its level, and one of the player's.
        let file = world.home.path().join("listed.musicxml");
        std::fs::write(&file, score("2")).unwrap();
        shown
            .page
            .update(shown.cx, |page, cx| page.import(vec![file], cx));
        assert_eq!(shown.shows(), 1);
        assert_eq!(shown.titles()[1].len(), 1);
        let yours: BTreeSet<_> = shown.titles().remove(YOURS).into_iter().collect();
        let both = ["mine", "Study 2"].map(str::to_owned);
        assert_eq!(yours, BTreeSet::from(both));
    }

    #[gpui_kit::test]
    fn the_players_pieces_emptied_while_they_show_say_what_to_do(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[2]);
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("mine")).unwrap();
        let mine = world.library().import(&file).unwrap();
        let mut shown = page(&world, None, cx);
        shown
            .page
            .update_in(shown.cx, |page, window, cx| page.enter_yours(window, cx));
        assert!(shown.has(piece_of(&mine)) && !shown.has("pieces-empty"));
        world.library().remove(&mine.id).unwrap();
        shown.shelf.update(shown.cx, |shelf, cx| shelf.refresh(cx));
        assert!(shown.has("pieces-empty") && shown.has("level-yours"));
        assert_eq!(shown.shows(), YOURS);
        assert!(shown.has("import"));
        // Left, it is no longer a choice.
        shown.click("level-1");
        assert!(!shown.has("level-yours") && !shown.has("pieces-empty"));
    }

    #[gpui_kit::test]
    fn a_piece_is_removed_by_its_menu_once_confirmed(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[2]);
        let mut shown = page(&world, None, cx);
        let row = shown.first();
        shown.pick(&row, "download");
        let row = shown.first();
        shown.pick(&row, "remove");
        assert_eq!(world.titles().len(), 1, "not before the yes");
        shown.click("remove-piece-action");
        assert!(world.titles().is_empty());
        assert_eq!(shown.titles()[0].len(), 2, "it can be downloaded again");
    }

    #[gpui_kit::test]
    fn nothing_of_a_library_with_an_added_list_is_lost(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[2, 1]);
        publish_at(&world, ADDRESS, &["e", "f", "g"]);
        relist(&world, ADDRESS, |pieces| {
            pieces[0]["level"] = 4.into();
            pieces[1].as_object_mut().unwrap().remove("level");
        });
        let added = world.add();
        world.all(&added);
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("mine")).unwrap();
        world.library().import(&file).unwrap();
        let before = world.files();
        let mut shown = page(&world, None, cx);
        let own = ["Study 0", "Study 1"];
        let titles = shown.titles();
        assert_eq!(titles[0], [own[0], own[1], "Study g"]);
        assert_eq!(titles[1], ["Study 2"]);
        assert_eq!(titles[3], ["Study e"]);
        let mine = |titles: &[Vec<String>]| -> BTreeSet<String> {
            titles[YOURS].iter().cloned().collect()
        };
        let both = BTreeSet::from(["mine", "Study f"].map(str::to_owned));
        assert_eq!(mine(&titles), both);
        // What was there is as it was: only Gamme's own list came.
        let after = world.files();
        assert!(before.iter().all(|(file, held)| after[file] == *held));

        // The list removed, its pieces kept are still where they were.
        shown.shelf.update(shown.cx, |shelf, cx| {
            shelf.remove_source(&added.id, Leaving::All, cx);
        });
        let titles = shown.titles();
        assert_eq!(titles[0], [own[0], own[1], "Study g"]);
        assert_eq!(titles[3], ["Study e"]);
        assert_eq!(mine(&titles), both);
    }

    #[gpui_kit::test]
    fn a_first_launch_with_no_network_says_so_and_still_adds_a_file(cx: &mut TestAppContext) {
        let world = World::new();
        let mut shown = page(&world, None, cx);
        assert!(shown.has("levels-none"));
        assert!(shown.has("pieces-empty"));
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("mine")).unwrap();
        shown
            .page
            .update(shown.cx, |page, cx| page.import(vec![file], cx));
        assert!(shown.has("pieces-list"));
        assert!(shown.has("levels-none"));
        publish(&world, &["1"]);
        shown.click("levels-again");
        assert!(!shown.has("levels-none"));
        assert_eq!(shown.titles()[0], ["Study 1"]);
    }

    #[gpui_kit::test]
    fn pieces_that_did_not_arrive_are_said_until_put_away(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world, &["1", "2"]);
        world.give(
            &format!("{OWN}scores/2.musicxml"),
            Err(web::Error::Refused(500)),
        );
        let mut shown = page(&world, None, cx);
        shown.click("keep-all");
        assert!(shown.has("job-failed"));
        let last = shown.last(1);
        assert!(shown.has(named(format!("{}-done", row_name(&last)))));
        shown.click("job-dismiss");
        assert!(!shown.has("job-failed"));
        assert!(!shown.has(named(format!("{}-done", row_name(&last)))));
    }

    /// A home with a list of `count` pieces, read already, whose server is slow from here on.
    fn slow_world(count: usize) -> (World, Arc<Slow>) {
        let mut world = World::new();
        let keys: Vec<_> = (0..count).map(|index| index.to_string()).collect();
        let keys: Vec<_> = keys.iter().map(String::as_str).collect();
        publish(&world, &keys);
        let own = world.repositories.list().remove(0);
        world
            .repositories
            .refresh(&own, &web::Cancel::default())
            .unwrap();
        let slow = world.slow_down();
        (world, slow)
    }

    /// A file is added and played, and another level shown, while `slow` is waited for, `count` times.
    fn goes_on(shown: &mut Shown, world: &World, slow: &Slow, count: usize) {
        until(shown.cx, |_| slow.waiting.load(Relaxed) == count);
        assert!(!slow.held.load(Relaxed), "the window waited for them");
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("mine")).unwrap();
        shown
            .page
            .update(shown.cx, |page, cx| page.import(vec![file], cx));
        assert!(shown.has("level-yours"));
        let played = shown.played();
        let mine = shown.shelf.read_with(shown.cx, |shelf, _| {
            let mut pieces = shelf.pieces.iter();
            pieces.find(|piece| piece.title == "mine").unwrap().clone()
        });
        shown.click(piece_of(&mine));
        assert_eq!(*played.borrow(), ["mine"]);
        shown.click("level-2");
        assert_eq!(shown.shows(), 1);
        assert!(!slow.held.load(Relaxed), "they waited for the servers");
    }

    #[gpui_kit::test]
    fn slow_servers_keep_nothing_else_waiting(cx: &mut TestAppContext) {
        let _apart = Apart::new(cx);
        // More than the window has background threads.
        let count = std::thread::available_parallelism().map_or(8, usize::from) + 2;
        let (world, slow) = slow_world(count);
        let mut shown = page(&world, None, cx);
        shown.shelf.update(shown.cx, |shelf, cx| {
            let places: Vec<_> = shelf.rows().iter().map(|row| row.place.clone()).collect();
            for place in places {
                shelf.download(&place, false, cx);
            }
        });
        goes_on(&mut shown, &world, &slow, count);
        let Shown { shelf, cx, .. } = shown;
        assert!(shelf.read_with(cx, |shelf, _| shelf.is_downloading()));

        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| shelf.pieces.len() == count + 1)
        });
    }

    #[gpui_kit::test]
    fn a_slow_server_keeps_nothing_waiting_while_all_is_downloaded(cx: &mut TestAppContext) {
        let _apart = Apart::new(cx);
        let (world, slow) = slow_world(3);
        let mut shown = page(&world, None, cx);
        shown.click("keep-all");
        // One piece after the other: the first is waited for.
        goes_on(&mut shown, &world, &slow, 1);
        assert!(shown.has("job"));
        let Shown { shelf, cx, .. } = shown;
        assert!(shelf.read_with(cx, |shelf, _| shelf.is_downloading()));

        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| {
                shelf.pieces.len() == 4 && !shelf.is_downloading()
            })
        });
    }

    #[gpui_kit::test]
    fn a_slow_server_keeps_nothing_waiting_while_its_list_is_read(cx: &mut TestAppContext) {
        let _apart = Apart::new(cx);
        let (world, slow) = slow_world(1);
        let mut shown = page(&world, None, cx);
        let id = shown.shelf.update(shown.cx, |shelf, cx| {
            let id = shelf.first().unwrap().place.0.clone();
            shelf.read_list(&id, true, cx);
            id
        });
        publish(&world, &["0", "1"]);
        goes_on(&mut shown, &world, &slow, 1);
        let Shown { shelf, cx, .. } = shown;
        assert!(shelf.read_with(cx, |shelf, _| shelf.is_reading(&id)));

        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| {
                !shelf.is_reading(&id) && shelf.rows().len() == 2
            })
        });
    }

    /// In a window of each size, scrolls from the top of the page to its end and clicks the row `id`,
    /// of the piece `title`, there.
    fn plays_the_last(shown: &mut Shown, id: ElementId, title: &str) {
        let played = shown.played();
        for size in SIZES {
            shown.resize(size);
            shown.turn(100_000.);
            assert!(!shown.sees(id.clone()), "in view at first, {size:?}");
            shown.turn(-100_000.);
            assert!(shown.sees(id.clone()), "{size:?}");
            shown.click(id.clone());
            assert_eq!(played.borrow_mut().pop().as_deref(), Some(title));
        }
    }

    #[gpui_kit::test]
    fn the_last_control_of_the_page_is_scrolled_to_and_clicked(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[12; LEVELS as usize]);
        // Its files do not come: there is always something left to keep.
        for key in 0..60 {
            let file = format!("{OWN}scores/{key}.musicxml");
            world.give(&file, Err(web::Error::Refused(500)));
        }
        let mut shown = page(&world, None, cx);
        for size in SIZES {
            shown.resize(size);
            shown.turn(100_000.);
            assert!(!shown.sees("keep-all"), "in view at first, {size:?}");
            shown.turn(-100_000.);
            assert!(shown.sees("keep-all"), "{size:?}");
            shown.click("keep-all");
            assert!(shown.has("job-failed"), "{size:?}");
            shown.shelf.update(shown.cx, |shelf, cx| shelf.dismiss(cx));
        }
    }

    #[gpui_kit::test]
    fn the_last_piece_of_a_level_is_scrolled_to_and_played(cx: &mut TestAppContext) {
        let world = World::new();
        // More than the largest of the windows has room for.
        publish_levels(&world, &[12, 12, 12, 12, 20]);
        let mut shown = page(&world, None, cx);
        shown.click("level-5");
        let last = shown.last(LEVELS);
        plays_the_last(&mut shown, row_of(&last), &last.title);
    }

    #[gpui_kit::test]
    fn a_level_of_a_thousand_pieces_draws_those_in_view_alone(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[1_000]);
        let mut shown = page(&world, None, cx);
        for size in SIZES {
            shown.resize(size);
            shown.turn(100_000.);
            for by in [0., -20_000., -100_000.] {
                shown.turn(by);
                let drawn = shown.drawn();
                // GPUI may keep two windows of rows around the one in view, to scroll through them.
                assert!((1..150).contains(&drawn), "{drawn} drawn after {by}");
            }
        }
        let last = shown.last(1);
        plays_the_last(&mut shown, row_of(&last), &last.title);
    }

    #[gpui_kit::test]
    fn a_thousand_pieces_of_the_player_draw_those_in_view_alone(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world, &["1"]);
        let mut shown = page(&world, None, cx);
        shown.fill(1_000);
        shown.click("level-yours");
        shown.resize(SIZES[0]);
        for by in [0., -20_000., -100_000.] {
            shown.turn(by);
            let drawn = shown.drawn();
            assert!((1..150).contains(&drawn), "{drawn} drawn after {by}");
        }
        let last = shown
            .shelf
            .read_with(shown.cx, |shelf, _| shelf.pieces[999].clone());
        plays_the_last(&mut shown, piece_of(&last), &last.title);
    }

    #[gpui_kit::test]
    fn a_shorter_level_is_in_view_when_chosen_from_the_end_of_a_long_one(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[300, 5]);
        let mut shown = page(&world, None, cx);
        shown.resize(SIZES[0]);
        shown.turn(-100_000.);
        shown.page.update(shown.cx, |page, cx| {
            page.chosen = Some(1);
            cx.notify();
        });
        let last = shown.last(2);
        assert!(shown.sees(row_of(&last)));
    }

    #[gpui_kit::test]
    fn a_download_goes_on_out_of_view_and_its_menu_still_stops_it(cx: &mut TestAppContext) {
        let _apart = Apart::new(cx);
        let (world, slow) = slow_world(100);
        let mut shown = page(&world, None, cx);
        shown.resize(SIZES[0]);
        let row = shown.first();
        shown.pick(&row, "download");
        until(shown.cx, |_| slow.waiting.load(Relaxed) == 1);
        // The menu that asked for it has the keyboard, which keeps its row drawn.
        shown.cx.update(|window, cx| {
            let elsewhere = cx.focus_handle();
            window.focus(&elsewhere, cx);
        });
        shown.turn(-100_000.);
        assert!(!shown.has(row_of(&row)));
        shown.shelf.read_with(shown.cx, |shelf, _| {
            assert_eq!(shelf.fetch(&row.place), Some(&Fetch::Getting));
        });
        shown.turn(100_000.);
        assert!(shown.sees(row_of(&row)));
        shown.pick(&row, "stop");
        slow.answer();
        let Shown { shelf, cx, .. } = shown;
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        assert!(shelf.read_with(cx, |shelf, _| shelf.pieces.is_empty()));
    }

    #[gpui_kit::test]
    fn the_piece_with_the_keyboard_keeps_it_out_of_view(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[300]);
        let mut shown = page(&world, None, cx);
        shown.resize(SIZES[0]);
        let row = shown.first();
        let menu = shown.menu(&row);
        let id = row_of(&row);
        // Opens it, then closes it with the keyboard, which it keeps.
        let escapes = |shown: &mut Shown| {
            menu.update_in(shown.cx, |menu, window, cx| menu.open(window, cx));
            shown.cx.run_until_parked();
            assert!(menu.read_with(shown.cx, |menu, _| menu.is_open()));
            shown.cx.simulate_keystrokes("escape");
            !menu.read_with(shown.cx, |menu, _| menu.is_open())
        };
        assert!(escapes(&mut shown));
        shown.turn(-100_000.);
        assert!(shown.has(id.clone()));
        assert!(!shown.sees(id.clone()));
        assert!(escapes(&mut shown), "the key did not reach it");

        // The keyboard elsewhere, it is a piece as the others.
        shown.cx.update(|window, cx| {
            let elsewhere = cx.focus_handle();
            window.focus(&elsewhere, cx);
        });
        assert!(!shown.has(id));
    }

    #[gpui_kit::test]
    fn the_page_opens_at_the_level_asked_for_or_of_the_piece_played_last(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[2, 2, 2]);
        let file = world.home.path().join("listed.musicxml");
        std::fs::write(&file, score("4")).unwrap();
        let piece = world.library().import(&file).unwrap();
        world
            .library()
            .mark_played(&piece.id, 1_700_000_000)
            .unwrap();
        let mut shown = page(&world, None, cx);
        let enter = |shown: &mut Shown, level: Option<u8>| {
            shown
                .page
                .update_in(shown.cx, |page, window, cx| page.enter(level, window, cx));
            shown.shows()
        };
        assert_eq!(enter(&mut shown, None), 2);
        assert_eq!(enter(&mut shown, Some(2)), 1);
        assert_eq!(enter(&mut shown, None), 1, "where it was");
    }

    /// Six pieces here, two a level, the last level's played last: what the page shows.
    fn page_of_six<'a>(world: &World, cx: &'a mut TestAppContext) -> Shown<'a> {
        publish_levels(world, &[2, 2, 2]);
        let own = world.repositories.list().remove(0);
        let own = world.repositories.refresh(&own, &web::Cancel::default());
        world.all(&own.unwrap());
        play_elsewhere(world, "Study 4", 10);
        let mut shown = page(world, None, cx);
        shown
            .page
            .update_in(shown.cx, |page, window, cx| page.enter(None, window, cx));
        assert_eq!(shown.shows(), 2);
        shown
    }

    /// Another window plays a piece, at `at`.
    fn play_elsewhere(world: &World, title: &str, at: u64) {
        let pieces = world.library().list();
        let piece = pieces.iter().find(|piece| piece.title == title).unwrap();
        world.library().mark_played(&piece.id, at).unwrap();
    }

    #[gpui_kit::test]
    fn a_piece_another_window_plays_is_the_players_at_once(cx: &mut TestAppContext) {
        let world = World::new();
        let mut shown = page_of_six(&world, cx);
        assert_eq!(shown.titles()[YOURS], ["Study 4"]);
        play_elsewhere(&world, "Study 0", 20);
        shown.cx.executor().advance_clock(Duration::from_secs(2));
        assert_eq!(
            shown.titles()[YOURS],
            ["Study 0", "Study 4"],
            "what another window played is not shown"
        );
    }

    #[gpui_kit::test]
    fn the_level_shown_stays_when_another_window_plays_a_piece(cx: &mut TestAppContext) {
        let world = World::new();
        let mut shown = page_of_six(&world, cx);
        play_elsewhere(&world, "Study 0", 20);
        shown.cx.executor().advance_clock(Duration::from_secs(2));
        assert_eq!(shown.titles()[YOURS].len(), 2);
        assert_eq!(shown.shows(), 2, "the level moved");
        // Opened again, it is at the piece played last, as ever.
        shown.page.update_in(shown.cx, |page, window, cx| {
            page.back(cx);
            page.enter(None, window, cx);
        });
        assert_eq!(shown.shows(), 0);
    }

    #[gpui_kit::test]
    fn the_level_shown_stays_when_another_window_removes_the_piece_played_last(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        let mut shown = page_of_six(&world, cx);
        let last = world.library().list().remove(0);
        assert_eq!(last.title, "Study 4");
        world.library().remove(&last.id).unwrap();
        shown.cx.executor().advance_clock(Duration::from_secs(2));
        assert!(shown.titles()[YOURS].is_empty(), "it is still there");
        assert_eq!(shown.shows(), 2, "the level moved");
        // Opened again, it is at the first level, as when nothing was played.
        shown.page.update_in(shown.cx, |page, window, cx| {
            page.back(cx);
            page.enter(None, window, cx);
        });
        assert_eq!(shown.shows(), 0);
    }

    /// Each time the shelf changes, the page of a piece reads it again, under the play screen too.
    #[gpui_kit::test]
    fn what_another_window_plays_waits_while_a_piece_is_open(cx: &mut TestAppContext) {
        let world = World::new();
        let mut shown = page_of_six(&world, cx);
        let opened = shown.last(3);
        let played = shown.played();
        shown.click(row_of(&opened));
        assert_eq!(played.borrow().len(), 1);
        let changes = |shown: &mut Shown| {
            shown.cx.executor().advance_clock(Duration::from_secs(2));
            shown.cx.run_until_parked();
            shown.shelf.read_with(shown.cx, |shelf, _| shelf.changes())
        };
        let before = changes(&mut shown);
        play_elsewhere(&world, "Study 0", 20);
        assert_eq!(changes(&mut shown), before, "the piece open is read again");
        shown
            .page
            .update_in(shown.cx, |page, window, cx| page.enter(None, window, cx));
        changes(&mut shown);
        assert_eq!(shown.titles()[YOURS], ["Study 0", "Study 4"]);
    }

    #[gpui_kit::test]
    fn the_button_above_the_title_and_escape_go_back(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[2, 2, 2]);
        let mut shown = page(&world, None, cx);
        let backs = Rc::new(Cell::new(0));
        let (heard, page) = (backs.clone(), shown.page.clone());
        shown.cx.update(|window, cx| {
            cx.subscribe(&page, move |_, _: &Back, _| heard.set(heard.get() + 1))
                .detach();
            page.update(cx, |page, cx| page.enter(None, window, cx));
        });
        // The dialog takes its own.
        shown.click("import");
        shown.cx.simulate_keystrokes("escape");
        shown.cx.run_until_parked();
        assert_eq!(backs.get(), 0);
        assert!(!page.read_with(shown.cx, |page, _| page.adding));
        shown.cx.simulate_keystrokes("escape");
        assert_eq!(backs.get(), 1);
        shown.click("pieces-back");
        assert_eq!(backs.get(), 2);
    }

    #[gpui_kit::test]
    fn a_restart_waits_for_the_download_of_a_piece(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        let world = World::new();
        publish(&world, &["1", "2"]);
        let shown = page(&world, Some(&fake), cx);
        let Shown {
            shelf, updates, cx, ..
        } = shown;
        updates.update(cx, |updates, cx| updates.download(cx));
        cx.run_until_parked();
        let can = |cx: &mut VisualTestContext| updates.read_with(cx, |it, _| it.can_restart());
        assert!(can(cx));

        // One alone, then all of a list.
        let place = shelf.read_with(cx, |shelf, _| shelf.first().unwrap().place.clone());
        shelf.update(cx, |shelf, cx| shelf.download(&place, false, cx));
        assert!(!can(cx));
        cx.run_until_parked();
        assert!(can(cx));
        shelf.update(cx, |shelf, cx| shelf.download_all(&place.0, cx));
        assert!(!can(cx));
        cx.run_until_parked();
        assert!(can(cx));
    }

    #[test]
    fn files_added_just_before_the_quit_are_kept_on_a_slow_disk() {
        let world = World::new();
        let files = ["1", "2"].map(|name| {
            let file = world.home.path().join(format!("{name}.musicxml"));
            std::fs::write(&file, score(name)).unwrap();
            file
        });
        // Another Gamme has the library's turn.
        let folder = world.home.path().join("data/gamme/library");
        std::fs::create_dir_all(&folder).unwrap();
        let other = std::fs::File::open(folder).unwrap();
        other.lock().unwrap();
        let (library, store) = (world.library().clone(), world.store().clone());
        let start = move |cx: &mut App| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
            let shelf = cx.new(|_| Shelf::still(library, None, Some(store)));
            let updates = cx.new(|cx| Updates::new(None, None, false, cx));
            let output = Silent::default().output();
            let page = cx.new(|cx| PiecesPage::new(shelf, updates, output, cx));
            page.update(cx, |page, cx| page.import(files.to_vec(), cx));
            after_gpui(move || other.unlock().unwrap(), cx);
        };
        run_then_quit(start, Duration::from_secs(60));
        assert_eq!(world.titles().len(), 2, "the files added are lost");
    }

    /// A piece of the tests' own, in the library.
    fn imported(world: &World, fixture: &str) -> Piece {
        let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        world.library().import(&folder.join(fixture)).unwrap()
    }

    /// A score with notes to hear, whose file is unlike any other of another number.
    fn song(number: usize) -> Vec<u8> {
        let song = include_str!("../tests/fixtures/little-song.musicxml");
        format!("{song}<!-- {number} -->\n").into_bytes()
    }

    /// Gamme publishes this many of them, at the first level.
    fn publish_songs(world: &World, count: usize) {
        let songs: Vec<_> = (0..count).map(|at| (at.to_string(), song(at))).collect();
        let songs: Vec<_> = songs
            .iter()
            .map(|(key, bytes)| (key.as_str(), bytes.as_slice()))
            .collect();
        world.publish(OWN, &songs);
    }

    /// The same, their list read already and their server slow from here on.
    fn slow_songs(count: usize) -> (World, Arc<Slow>) {
        let mut world = World::new();
        publish_songs(&world, count);
        let own = world.repositories.list().remove(0);
        world
            .repositories
            .refresh(&own, &web::Cancel::default())
            .unwrap();
        let slow = world.slow_down();
        (world, slow)
    }

    /// The button of a piece that plays it, by the name of its row.
    fn listen_to(name: &str) -> ElementId {
        named(format!("{name}-listen"))
    }

    fn name_of(piece: &Piece) -> String {
        format!("piece-{}", piece.id)
    }

    impl Shown<'_> {
        /// Lets the window go on until `done`, which threads of their own may bring about.
        #[track_caller]
        fn wait(&mut self, what: &str, done: impl Fn(&mut Self) -> bool) {
            let since = Instant::now();
            self.cx.run_until_parked();
            while !done(self) {
                assert!(since.elapsed() < Duration::from_secs(30), "never: {what}");
                std::thread::sleep(Duration::from_millis(2));
                self.cx.run_until_parked();
            }
        }

        /// Waits until these pieces sound and no other, by the order their outputs were opened in.
        #[track_caller]
        fn hears(&mut self, pieces: &[usize]) {
            self.wait(&format!("{pieces:?} heard"), |shown| {
                shown.silent.sounding() == pieces
            });
        }

        /// The time goes by, as the page looks at it.
        fn pass(&mut self, millis: u64) {
            for _ in 0..millis.div_ceil(50) {
                self.cx.executor().advance_clock(Duration::from_millis(50));
                self.cx.run_until_parked();
            }
        }

        /// Leaves the time to open to an output that should not: each opens on a thread of its own.
        fn settle(&mut self) {
            self.pass(500);
            std::thread::sleep(Duration::from_millis(200));
            self.pass(50);
        }

        fn label(&mut self, id: ElementId) -> Option<String> {
            self.cx.run_until_parked();
            self.cx.update(|window, _| {
                let found = window.try_find(id)?;
                Some(found.label().unwrap_or_default().to_owned())
            })
        }

        /// What a row says at its end.
        fn says(&mut self, name: &str) -> String {
            self.label(named(format!("{name}-done")))
                .unwrap_or_default()
        }

        /// Whether the button of a piece stops it.
        #[track_caller]
        fn stops(&mut self, name: &str) -> bool {
            let label = self.label(listen_to(name)).expect("its button");
            let stops = label.starts_with("Stop ");
            assert!(stops || label.starts_with("Listen to "), "{label}");
            stops
        }
    }

    #[gpui_kit::test]
    fn a_piece_here_is_played_and_stopped_by_its_button_and_the_page_stays(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        // One with a score, one with none.
        let pieces = ["little-song.musicxml", "a-tune.mid"].map(|it| imported(&world, it));
        let mut shown = page(&world, None, cx);
        let opened = shown.played();
        for (at, name) in pieces.iter().map(name_of).enumerate() {
            assert!(!shown.stops(&name));
            shown.click(listen_to(&name));
            shown.hears(&[at]);
            shown.pass(100);
            assert!(shown.stops(&name), "no way to stop it");
            assert_eq!(shown.says(&name), "Playing");
            assert_eq!(*opened.borrow(), [""; 0], "the page did not stay");

            shown.click(listen_to(&name));
            assert_eq!(shown.silent.sounding(), [0; 0], "it goes on");
            assert!(!shown.stops(&name));
            assert_eq!(shown.says(&name), "");
            shown.wait("its output closed", |it| it.silent.closed() == at + 1);
        }
    }

    #[gpui_kit::test]
    fn a_piece_not_here_is_fetched_then_played(cx: &mut TestAppContext) {
        let _apart = Apart::new(cx);
        let (world, slow) = slow_songs(1);
        let mut shown = page(&world, None, cx);
        let opened = shown.played();
        let name = row_name(&shown.first());
        shown.click(listen_to(&name));
        shown.wait("asked for", |_| slow.waiting.load(Relaxed) == 1);
        assert_eq!(shown.says(&name), "Getting it…");
        assert!(shown.stops(&name));
        assert_eq!(shown.silent.opened(), 0);

        slow.answer();
        shown.hears(&[0]);
        shown.pass(100);
        assert_eq!(shown.says(&name), "Playing");
        assert_eq!(*opened.borrow(), [""; 0], "the page did not stay");
        shown.click(listen_to(&name));
        assert_eq!(shown.silent.sounding(), [0; 0]);
    }

    #[gpui_kit::test]
    fn a_second_piece_stops_the_first(cx: &mut TestAppContext) {
        let world = World::new();
        let first = name_of(&imported(&world, "a-tune.mid"));
        let second = name_of(&imported(&world, "three-voices.mid"));
        let mut shown = page(&world, None, cx);
        shown.click(listen_to(&first));
        shown.hears(&[0]);
        shown.click(listen_to(&second));
        assert!(!shown.silent.sounding().contains(&0), "both are heard");
        shown.hears(&[1]);
        assert_eq!(shown.silent.closed(), 1, "opened before the first closed");
        assert!(!shown.stops(&first));
        assert!(shown.stops(&second));
    }

    #[gpui_kit::test]
    fn a_piece_being_read_as_another_is_asked_for_is_never_heard(cx: &mut TestAppContext) {
        let world = World::new();
        let first = name_of(&imported(&world, "little-song.musicxml"));
        let second = name_of(&imported(&world, "a-tune.mid"));
        let mut shown = page(&world, None, cx);
        shown.cx.update(|window, cx| {
            window.click(listen_to(&first), cx);
            window.click(listen_to(&second), cx);
        });
        shown.wait("one is heard", |it| it.silent.opened() > 0);
        shown.settle();
        assert_eq!(shown.silent.opened(), 1, "the first was played too");
        assert!(!shown.stops(&first));
        assert!(shown.stops(&second));
    }

    #[gpui_kit::test]
    fn a_piece_being_fetched_as_another_is_asked_for_is_never_heard(cx: &mut TestAppContext) {
        let _apart = Apart::new(cx);
        let (world, slow) = slow_songs(2);
        let mut shown = page(&world, None, cx);
        let (first, second) = (row_name(&shown.first()), row_name(&shown.last(1)));
        shown.click(listen_to(&first));
        shown.click(listen_to(&second));
        shown.wait("asked for", |_| slow.waiting.load(Relaxed) == 2);
        assert!(!shown.stops(&first));
        slow.answer();
        let shelf = shown.shelf.clone();
        shown.wait("both arrived", |it| {
            shelf.read_with(it.cx, |shelf, _| shelf.pieces.len() == 2)
        });
        shown.wait("one is heard", |it| it.silent.opened() > 0);
        shown.settle();
        assert_eq!(shown.silent.opened(), 1, "the first was played too");
        assert!(!shown.stops(&first));
        assert!(shown.stops(&second));
    }

    #[gpui_kit::test]
    fn a_piece_opened_silences_the_one_heard_then_opens(cx: &mut TestAppContext) {
        let world = World::new();
        publish_songs(&world, 2);
        let mut shown = page(&world, None, cx);
        let opened = shown.played();
        let (heard, other) = (shown.first(), shown.last(1));
        shown.click(listen_to(&row_name(&heard)));
        shown.hears(&[0]);
        // At once, though it is still to be downloaded.
        let silent = shown.silent.clone();
        let after = shown.cx.update(|window, cx| {
            window.click(row_of(&other), cx);
            silent.sounding()
        });
        assert_eq!(after, [0; 0], "it is heard over the piece that opens");
        shown.wait("it opens", |_| !opened.borrow().is_empty());
        assert_eq!(*opened.borrow(), ["Study 1"]);
        assert_eq!(shown.silent.opened(), 1);
    }

    #[gpui_kit::test]
    fn a_piece_on_its_way_to_be_heard_opens_in_silence_once_clicked(cx: &mut TestAppContext) {
        let _apart = Apart::new(cx);
        let (world, slow) = slow_songs(1);
        let mut shown = page(&world, None, cx);
        let opened = shown.played();
        let row = shown.first();
        shown.click(listen_to(&row_name(&row)));
        shown.wait("asked for", |_| slow.waiting.load(Relaxed) == 1);
        shown.click(row_of(&row));
        slow.answer();
        shown.wait("it opens", |_| !opened.borrow().is_empty());
        shown.settle();
        assert_eq!(shown.silent.opened(), 0);
    }

    /// The only piece of a slow list, asked for by its button `asked`, then stopped by its menu: its
    /// download has not ended.
    fn stopped_on_its_way(shown: &mut Shown, slow: &Slow, asked: fn(&Row) -> ElementId) -> Row {
        let row = shown.first();
        shown.click(asked(&row));
        shown.wait("asked for", |_| slow.waiting.load(Relaxed) == 1);
        shown.pick(&row, "stop");
        row
    }

    /// The button of a row that plays its piece from the list.
    fn by_ear(row: &Row) -> ElementId {
        listen_to(&row_name(row))
    }

    impl Shown<'_> {
        /// Lets every download end, then what could be heard after it.
        fn downloads_end(&mut self, slow: &Slow) {
            slow.answer();
            let shelf = self.shelf.clone();
            self.wait("the downloads over", |it| {
                shelf.read_with(it.cx, |shelf, _| !shelf.is_downloading())
            });
            self.settle();
        }

        fn has_no_piece(&mut self) -> bool {
            self.shelf
                .read_with(self.cx, |shelf, _| shelf.pieces.is_empty())
        }
    }

    #[gpui_kit::test]
    fn a_piece_stopped_on_its_way_is_heard_once_asked_for_again(cx: &mut TestAppContext) {
        let _apart = Apart::new(cx);
        let (world, slow) = slow_songs(1);
        let mut shown = page(&world, None, cx);
        let row = stopped_on_its_way(&mut shown, &slow, by_ear);
        let name = row_name(&row);
        shown.click(by_ear(&row));
        let (says, stops) = (shown.says(&name), shown.stops(&name));
        slow.answer();
        shown.hears(&[0]);
        assert_eq!(says, "Getting it…", "its row did not say it was on its way");
        assert!(stops, "no way to stop it");
    }

    #[gpui_kit::test]
    fn a_piece_stopped_on_its_way_opens_once_asked_for_again(cx: &mut TestAppContext) {
        let _apart = Apart::new(cx);
        let (world, slow) = slow_songs(1);
        let mut shown = page(&world, None, cx);
        let opened = shown.played();
        let row = stopped_on_its_way(&mut shown, &slow, row_of);
        shown.click(row_of(&row));
        let says = shown.says(&row_name(&row));
        slow.answer();
        shown.wait("it opens", |_| !opened.borrow().is_empty());
        assert_eq!(*opened.borrow(), ["Study 0"]);
        assert_eq!(says, "Getting it…", "its row did not say it was on its way");
    }

    #[gpui_kit::test]
    fn a_piece_asked_for_again_then_silenced_is_not_heard(cx: &mut TestAppContext) {
        let _apart = Apart::new(cx);
        let (world, slow) = slow_songs(1);
        let mut shown = page(&world, None, cx);
        let row = stopped_on_its_way(&mut shown, &slow, by_ear);
        shown.click(by_ear(&row));
        shown.click(by_ear(&row));
        shown.downloads_end(&slow);
        assert_eq!(shown.silent.opened(), 0, "it is heard though stopped again");
    }

    #[gpui_kit::test]
    fn a_download_asked_for_again_then_stopped_does_not_come(cx: &mut TestAppContext) {
        let _apart = Apart::new(cx);
        let (world, slow) = slow_songs(1);
        let mut shown = page(&world, None, cx);
        let opened = shown.played();
        let row = stopped_on_its_way(&mut shown, &slow, row_of);
        shown.click(row_of(&row));
        shown.pick(&row, "stop");
        shown.downloads_end(&slow);
        assert_eq!(*opened.borrow(), [""; 0], "it opens though stopped again");
        assert!(shown.has_no_piece(), "it came though stopped again");
        assert_eq!(shown.says(&row_name(&row)), "");
    }

    #[gpui_kit::test]
    fn a_piece_stopped_then_opened_then_listened_to_is_only_heard(cx: &mut TestAppContext) {
        does_the_last([row_of, by_ear], (1, 0), cx);
    }

    #[gpui_kit::test]
    fn a_piece_stopped_then_listened_to_then_opened_only_opens(cx: &mut TestAppContext) {
        does_the_last([by_ear, row_of], (0, 1), cx);
    }

    /// A piece stopped on its way is asked for by one of `asked`, then by the other: how many times it
    /// is heard, and opened.
    fn does_the_last(
        asked: [fn(&Row) -> ElementId; 2],
        done: (usize, usize),
        cx: &mut TestAppContext,
    ) {
        let _apart = Apart::new(cx);
        let (world, slow) = slow_songs(1);
        let mut shown = page(&world, None, cx);
        let opened = shown.played();
        let row = stopped_on_its_way(&mut shown, &slow, by_ear);
        for asked in asked {
            shown.click(asked(&row));
        }
        shown.downloads_end(&slow);
        let did = (shown.silent.opened(), opened.borrow().len());
        assert_eq!(did, done, "heard, then opened");
    }

    #[gpui_kit::test]
    fn a_piece_waits_for_the_piano_the_one_before_was_installing(cx: &mut TestAppContext) {
        let world = World::new();
        let first = name_of(&imported(&world, "a-tune.mid"));
        let second = name_of(&imported(&world, "three-voices.mid"));
        let silent = Silent::with_piano(world.home.path().join("data/gamme"));
        let mut shown = page_on(silent, &world, None, cx);
        shown.click(listen_to(&first));
        shown.wait("the piano being installed", |it| {
            it.pass(50);
            it.says(&first).starts_with("Getting the piano")
        });
        shown.click(listen_to(&second));
        let why = named(format!("{second}-why"));
        shown.wait("the second is heard, or says why not", |it| {
            it.pass(50);
            it.has(why.clone()) || !it.silent.sounding().is_empty()
        });
        assert_eq!(shown.label(why), None, "it did not wait for the piano");
        assert_eq!(shown.silent.opened(), 1, "the first is heard too");
    }

    #[gpui_kit::test]
    fn each_way_out_of_the_page_silences_the_piece(cx: &mut TestAppContext) {
        let world = World::new();
        let name = name_of(&imported(&world, "a-tune.mid"));
        let mut shown = page(&world, None, cx);
        for (at, way) in ["escape", "pieces-back", "repositories"]
            .into_iter()
            .enumerate()
        {
            shown
                .page
                .update_in(shown.cx, |page, window, cx| page.enter(None, window, cx));
            shown.click(listen_to(&name));
            shown.hears(&[at]);
            match way {
                "escape" => shown.cx.simulate_keystrokes(way),
                way => shown.click(way),
            }
            assert_eq!(shown.silent.sounding(), [0; 0], "{way}");
            shown.wait("its output closed", |it| it.silent.closed() == at + 1);
        }
        // Left before it was read, it does not start afterwards.
        shown.cx.update(|window, cx| {
            window.click(listen_to(&name), cx);
            window.click("pieces-back", cx);
        });
        shown.settle();
        assert_eq!(shown.silent.opened(), 3, "it started once left");
    }

    #[gpui_kit::test]
    fn the_window_closed_silences_the_piece(cx: &mut TestAppContext) {
        let world = World::new();
        let name = name_of(&imported(&world, "a-tune.mid"));
        let mut shown = page(&world, None, cx);
        shown.click(listen_to(&name));
        shown.hears(&[0]);
        let Shown {
            page, silent, cx, ..
        } = shown;
        drop(page);
        cx.update(|window, _| window.remove_window());
        cx.run_until_parked();
        assert_eq!(silent.sounding(), [0; 0]);
        assert_eq!(silent.closed(), 1, "the window did not wait for its output");
    }

    #[gpui_kit::test]
    fn the_app_quitting_silences_the_piece(cx: &mut TestAppContext) {
        let world = World::new();
        let name = name_of(&imported(&world, "a-tune.mid"));
        let mut shown = page(&world, None, cx);
        shown.click(listen_to(&name));
        shown.hears(&[0]);
        shown.cx.cx.update(|cx| cx.shutdown());
        assert_eq!(shown.silent.sounding(), [0; 0]);
        assert_eq!(shown.silent.closed(), 1, "it did not wait for its output");
    }

    #[gpui_kit::test]
    fn without_network_the_row_says_why_the_piece_cannot_be_heard(cx: &mut TestAppContext) {
        let world = World::new();
        publish_songs(&world, 1);
        let file = format!("{OWN}scores/0.musicxml");
        world.give(&file, Err(web::Error::NoAnswer("no network".into())));
        let mut shown = page(&world, None, cx);
        let name = row_name(&shown.first());
        let why = named(format!("{name}-why"));
        shown.click(listen_to(&name));
        let said = shown.label(why.clone());
        assert_eq!(said.as_deref(), Some("The address does not answer"));
        assert!(shown.says(&name).starts_with("Did not arrive"));
        assert!(!shown.stops(&name), "it cannot be tried again");
        assert_eq!(shown.silent.opened(), 0);

        world.give(&file, Ok(song(0)));
        shown.click(listen_to(&name));
        shown.hears(&[0]);
        assert!(!shown.has(why));
    }

    #[gpui_kit::test]
    fn a_piece_that_comes_after_all_no_longer_says_why_it_did_not(cx: &mut TestAppContext) {
        let world = World::new();
        publish_songs(&world, 1);
        let file = format!("{OWN}scores/0.musicxml");
        world.give(&file, Err(web::Error::NoAnswer("no network".into())));
        let mut shown = page(&world, None, cx);
        let row = shown.first();
        let why = named(format!("{}-why", row_name(&row)));
        shown.click(listen_to(&row_name(&row)));
        assert!(shown.has(why.clone()));
        world.give(&file, Ok(song(0)));
        shown.pick(&row, "download");
        assert!(!shown.has(why));
        assert_eq!(shown.says(&row_name(&row)), "");
        assert_eq!(
            shown.silent.opened(),
            0,
            "it was not asked to be heard again"
        );
    }

    #[gpui_kit::test]
    fn a_sound_that_does_not_open_is_said_on_the_row(cx: &mut TestAppContext) {
        let world = World::new();
        let name = name_of(&imported(&world, "a-tune.mid"));
        let mut shown = page(&world, None, cx);
        shown.silent.break_it(true);
        shown.click(listen_to(&name));
        let why = named(format!("{name}-why"));
        shown.wait("it says why", |it| {
            it.pass(50);
            it.has(why.clone())
        });
        assert_eq!(shown.label(why.clone()).as_deref(), Some("No sound card"));
        assert!(shown.says(&name).starts_with("Cannot be heard"));
        assert!(!shown.stops(&name));

        shown.silent.break_it(false);
        shown.click(listen_to(&name));
        shown.hears(&[0]);
        assert!(!shown.has(why));
    }

    #[gpui_kit::test]
    fn a_piece_whose_row_goes_is_silenced(cx: &mut TestAppContext) {
        let world = World::new();
        publish_songs(&world, 1);
        let piece = imported(&world, "a-tune.mid");
        let name = name_of(&piece);
        let mut shown = page(&world, None, cx);
        shown.click("level-yours");
        shown.click(listen_to(&name));
        shown.hears(&[0]);
        shown.click("level-1");
        assert_eq!(shown.silent.sounding(), [0; 0], "nothing there stops it");

        shown.click("level-yours");
        shown.click(listen_to(&name));
        shown.hears(&[1]);
        shown
            .shelf
            .update(shown.cx, |shelf, cx| shelf.remove_piece(&piece.id, cx));
        shown.cx.run_until_parked();
        assert_eq!(shown.silent.sounding(), [0; 0], "it is not here any more");
    }

    #[gpui_kit::test]
    fn every_button_that_plays_a_piece_is_reached_with_the_keyboard_at_every_size(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        publish_songs(&world, 13);
        let mut shown = page(&world, None, cx);
        let names: Vec<String> = shown.shelf.read_with(shown.cx, |shelf, _| {
            shelf.rows().iter().map(row_name).collect()
        });
        assert_eq!(names.len(), 13);
        let focused = |shown: &mut Shown| {
            shown.cx.run_until_parked();
            let pieces = shown
                .page
                .read_with(shown.cx, |page, _| page.pieces.clone());
            shown
                .cx
                .update(|window, cx| pieces.read(cx).focused(window))
        };
        let press = |shown: &mut Shown, key: &str| {
            shown.cx.simulate_keystrokes(key);
            let keystroke = Keystroke::parse(key).unwrap();
            shown.cx.simulate_event(KeyUpEvent { keystroke });
            shown.cx.run_until_parked();
        };
        for (turn, size) in SIZES.into_iter().take(3).enumerate() {
            shown.resize(size);
            shown.turn(100_000.);
            shown
                .page
                .update_in(shown.cx, |page, window, cx| page.enter(None, window, cx));
            for name in &names {
                press(&mut shown, "tab");
                assert_eq!(focused(&mut shown).as_ref(), Some(name), "{size:?}");
                assert!(shown.sees(listen_to(name)), "{name} out of view, {size:?}");
                let right = shown
                    .cx
                    .update(|window, _| window.find(listen_to(name)).bounds().right());
                assert!(right <= px(size.0), "{name} is cut, {size:?}");
            }
            // The last one: played, stopped, and left for the page, which keeps its own keys.
            press(&mut shown, "enter");
            shown.hears(&[turn]);
            press(&mut shown, "space");
            assert_eq!(shown.silent.sounding(), [0; 0], "{size:?}");
            press(&mut shown, "shift-tab");
            assert_eq!(focused(&mut shown).as_ref(), Some(&names[11]), "{size:?}");
            press(&mut shown, "tab");
            press(&mut shown, "tab");
            let own = shown.page.read_with(shown.cx, |page, _| page.focus.clone());
            assert!(shown.cx.update(|window, _| own.is_focused(window)));
        }
    }

    #[gpui_kit::test]
    fn every_button_that_plays_a_piece_is_scrolled_to_and_clicked_at_every_size(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        publish_songs(&world, 13);
        let mut shown = page(&world, None, cx);
        let rows: Vec<Row> = shown
            .shelf
            .read_with(shown.cx, |shelf, _| shelf.rows().to_vec());
        let mut heard = 0;
        for size in SIZES.into_iter().take(3) {
            shown.resize(size);
            for row in [&rows[0], &rows[1], &rows[12]] {
                shown.turn(100_000.);
                let button = listen_to(&row_name(row));
                for _ in 0..40 {
                    if shown.sees(button.clone()) {
                        break;
                    }
                    shown.turn(-60.);
                }
                assert!(shown.sees(button.clone()), "{} at {size:?}", row.title);
                shown.click(button.clone());
                shown.hears(&[heard]);
                shown.click(button);
                assert_eq!(shown.silent.sounding(), [0; 0]);
                heard += 1;
            }
        }
    }

    /// A piece here heard from its start to its end, with a goal for the day and a keyboard, and its
    /// name. In a home of its own: what a run leaves would go there.
    fn heard_to_its_end<'a>(world: &World, cx: &'a mut TestAppContext) -> (Shown<'a>, Piece) {
        let piece = imported(world, "a-tune.mid");
        let clock = FakeClock::at(18);
        let (store, days) = (world.store().clone(), clock.clock());
        let daily = cx.new(|cx| Daily::new(Some(store), days, || true, cx));
        cx.update(|cx| daily::share(daily.clone(), cx));
        daily.update(cx, |daily, cx| daily.set_goal(10, cx));
        let mut shown = page(world, None, cx);
        let name = name_of(&piece);
        shown.click(listen_to(&name));
        shown.hears(&[0]);
        for _ in 0..2_000 {
            shown.pass(500);
            clock.pass(1);
            if !shown.stops(&name) {
                break;
            }
        }
        assert!(!shown.stops(&name), "it does not end by itself");
        shown.wait("its output closed", |it| it.silent.closed() == 1);
        // What is written in the background is, and what is read again is shown.
        daily.update(shown.cx, |daily, cx| daily.leave(cx));
        shown.shelf.update(shown.cx, |shelf, cx| shelf.refresh(cx));
        shown.pass(2_000);
        (shown, piece)
    }

    /// Where a run would be kept: by the page's shelf, or by the play screen, in the test's own home.
    fn stores(world: &World) -> [Store; 2] {
        [world.store().clone(), Store::open().unwrap()]
    }

    /// [`crate::screens::testing::at_home`], for a test of this module.
    fn at_home(test: &str) -> bool {
        crate::screens::testing::at_home(&format!("pieces_page::tests::{test}"))
    }

    #[gpui_kit::test]
    fn a_piece_heard_from_its_list_is_no_run(cx: &mut TestAppContext) {
        if !at_home("a_piece_heard_from_its_list_is_no_run") {
            return;
        }
        let world = World::new();
        let (_, piece) = heard_to_its_end(&world, cx);
        for store in stores(&world) {
            assert_eq!(store.load(&piece.id).history.len(), 0, "a run is kept");
            assert!(!store.has(&piece.id), "a progress is kept");
        }
    }

    #[gpui_kit::test]
    fn a_piece_heard_from_its_list_earns_no_star(cx: &mut TestAppContext) {
        if !at_home("a_piece_heard_from_its_list_earns_no_star") {
            return;
        }
        let world = World::new();
        let (shown, piece) = heard_to_its_end(&world, cx);
        let stars = shown.shelf.read_with(shown.cx, |shelf, _| {
            shelf
                .glances
                .get(&piece.id)
                .map_or(0, |glance| glance.stars)
        });
        assert_eq!(stars, 0);
        for store in stores(&world) {
            assert_eq!(store.load(&piece.id).stars, 0);
        }
    }

    #[gpui_kit::test]
    fn a_piece_heard_from_its_list_is_not_begun(cx: &mut TestAppContext) {
        if !at_home("a_piece_heard_from_its_list_is_not_begun") {
            return;
        }
        let world = World::new();
        let (mut shown, piece) = heard_to_its_end(&world, cx);
        assert_eq!(shown.says(&name_of(&piece)), "");
        assert_eq!(world.library().list()[0].last_played, None);
    }

    #[gpui_kit::test]
    fn a_piece_heard_from_its_list_is_no_time_played(cx: &mut TestAppContext) {
        if !at_home("a_piece_heard_from_its_list_is_no_time_played") {
            return;
        }
        let world = World::new();
        let (shown, _) = heard_to_its_end(&world, cx);
        let kept = world.files().into_iter();
        let kept = kept.filter(|(path, _)| path.ends_with("daily.json"));
        let kept: Vec<_> = kept
            .map(|(_, bytes)| serde_json::from_slice::<serde_json::Value>(&bytes).unwrap())
            .collect();
        assert_eq!(kept.len(), 1, "the goal is kept");
        let days = &kept[0]["days"];
        let none = days.as_object().is_none_or(|days| days.is_empty());
        assert!(none, "{days}");
        drop(shown);
    }

    #[gpui_kit::test]
    fn a_piece_heard_from_its_list_is_no_session(cx: &mut TestAppContext) {
        if !at_home("a_piece_heard_from_its_list_is_no_session") {
            return;
        }
        let world = World::new();
        let (shown, _) = heard_to_its_end(&world, cx);
        // One is written by a thread of its own.
        std::thread::sleep(Duration::from_millis(300));
        let files = world.files().into_keys();
        let recorded: Vec<_> = files
            .filter(|path| path.components().any(|it| it.as_os_str() == "sessions"))
            .collect();
        assert!(recorded.is_empty(), "{recorded:?}");
        assert!(!paths::data().unwrap().join("sessions").exists());
        drop(shown);
    }
}
