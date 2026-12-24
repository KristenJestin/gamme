//! "Choose a piece": every piece at its level (`piece_list.rs`), what was done of it beside it. The
//! player's own (those played, the files added, those with no level) are a sixth choice after the
//! levels, the last played first, there when there is one. Under them, the ways to more: a file of the
//! player's (a file picker, or a file dropped on the window), the lists of the web
//! (`repositories_page.rs`), and keeping pieces on this computer: those of a level, or all of Gamme's
//! own.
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
use crate::library::{ImportError, Piece};
use crate::meter;
use crate::notice::Notice;
use crate::piano_here;
use crate::piece_list::{self, Item, Pieces, YOURS, is_tight};
use crate::shelf::{Place, Row, Shelf, Stand};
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
    /// The pieces of each level, then the player's own.
    places: [Rc<Vec<Item>>; YOURS + 1],
    /// How many pieces they are: one may be in two of them.
    count: usize,
    /// Which of them shows: none until one is chosen.
    chosen: Option<usize>,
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
    pub fn new(shelf: Entity<Shelf>, updates: Entity<Updates>, cx: &mut Context<Self>) -> Self {
        cx.observe(&shelf, |this, _, cx| {
            this.hold_updates(cx);
            this.place(cx);
            cx.notify();
        })
        .detach();
        let pieces = cx.new(|cx| Pieces::new(shelf.clone(), cx));
        cx.observe(&pieces, |_, _, cx| cx.notify()).detach();
        let mut page = Self {
            shelf,
            pieces,
            places: Default::default(),
            count: 0,
            chosen: None,
            added: None,
            adding: false,
            importing: 0,
            updates,
            scroll: ScrollHandle::new(),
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
        self.pieces.update(cx, |pieces, cx| pieces.read(cx));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// The page is shown, as [`PiecesPage::enter`] does, at the player's own pieces.
    pub fn enter_yours(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.chosen = Some(YOURS);
        self.enter(None, window, cx);
    }

    /// Another page takes its place.
    fn leave(&mut self, cx: &mut Context<Self>) {
        self.adding = false;
        self.pieces.update(cx, |pieces, cx| pieces.rest(cx));
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        // A dialog or a menu takes its own Escape before this.
        if event.keystroke.key == "escape" {
            self.back(cx);
        }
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
    fn shown(&self, cx: &App) -> usize {
        let last = || {
            let last = self.shelf.read(cx).pieces.first();
            let last = last.filter(|piece| piece.last_played.is_some())?;
            self.place_of(&last.id)
        };
        let first = || self.places.iter().position(|items| !items.is_empty());
        self.chosen.or_else(last).or_else(first).unwrap_or(0)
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
        cx.spawn(async move |this, cx| {
            let results: Vec<Result<Piece, ImportError>> = cx
                .background_executor()
                .spawn(async move { paths.iter().map(|path| library.import(path)).collect() })
                .await;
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
        self.places[level].iter().filter_map(|item| match item {
            Item::Row(row) if !matches!(row.stand, Stand::Here(_)) => Some(row),
            _ => None,
        })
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
        let shown = self.shown(cx);
        let items = self.places[shown].clone();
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

    use gpui_design_system::{Identity, Menu, Theme};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, ElementId, Entity, ExternalPaths, FileDropEvent, ScrollDelta,
        ScrollWheelEvent, TestAppContext, VisualTestContext, point, px, size,
    };

    use super::{Back, PiecesPage, in_words};
    use crate::library::Piece;
    use crate::piece_file::Kind;
    use crate::piece_list::{Item, Pieces, YOURS};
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
        cx: &'a mut VisualTestContext,
    }

    fn page<'a>(world: &World, fake: Option<&Fake>, cx: &'a mut TestAppContext) -> Shown<'a> {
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
        let (page, cx) = cx.add_window_view(|_, cx| PiecesPage::new(of, with, cx));
        cx.simulate_resize(size(px(1_100.), px(1_400.)));
        cx.run_until_parked();
        Shown {
            page,
            shelf,
            updates,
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
            self.page.read_with(self.cx, |page, cx| page.shown(cx))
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
            let ids: Vec<_> = self.page.read_with(self.cx, |page, cx| {
                let items = page.places[page.shown(cx)].iter();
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
}
