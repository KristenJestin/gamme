//! The home screen: the pieces of the library, the last played first, then the pieces of the
//! repositories by level, here or to download. It imports a file (a file picker, or a file dropped
//! on the window) and opens the repositories' pages, the help and the settings; what a row does
//! (play, download, remove) goes through the shelf (`shelf.rs`), which asks for the piece to be played.
//!
//! A level is a [`LongCard`]: it makes and draws only its rows on screen, however many it has. So is
//! the first list once it shows more than [`WHOLE`] pieces.
//!
//! The library's work (reading, copying, listing) is blocking and runs off the main thread; the
//! screen only puts its results in place and says them in toasts.
//!
//! When a newer build can be installed, a button of the header says so and opens its dialog
//! (`updates.rs`, `update_view.rs`). The header holds two buttons: that one takes the place of Help,
//! which goes in the header's "⋯" menu meanwhile.
//!
//! The daily goal has a card above the pieces (`goal_card.rs`), offered once a piece was played.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_design_system::{
    Button, Card, EmptyLine, Icon, ListCard, ListRow, Listing, Menu, PageHeader, Section, Toast,
    Type as _, icon, palette, space, toast,
};
use gpui_kit::*;

use crate::daily;
use crate::goal_card::GoalCard;
use crate::icons;
use crate::library::{ImportError, Piece};
use crate::long_card::{LongCard, Room};
use crate::meter;
use crate::repository::LEVELS;
use crate::shelf::{Fetch, Shelf};
use crate::shelf_view::{
    LEVEL_NAMES, PieceDialogs, has_menu, has_piece_menu, is_narrow, job_card, level_row,
    level_row_kind, megabytes, notice, piece_row, piece_row_kind, summary,
};
use crate::update_view;
use crate::updates::{State, Updates};

/// How many pieces are listed before the levels, until all are asked for.
const FEW: usize = 3;

/// The most pieces the first list draws whole, each row moving as the list changes. A row costs a
/// tenth of a millisecond a frame: past this, only those in view are drawn, and nothing moves.
const WHOLE: usize = 40;

/// The first row of a level's card, which folds it, as a kind of row: none of [`level_row_kind`]'s.
const HEAD: u8 = u8::MAX;

/// A row of the first list: a piece, and the menu of its "⋯" button.
#[derive(Clone)]
struct Row {
    piece: Piece,
    menu: Entity<Menu>,
}

/// The home screen asks for the settings page.
pub struct OpenSettings;

/// The home screen asks for the help page.
pub struct OpenHelp;

/// The home screen asks for the repositories' pages.
pub struct OpenRepositories;

pub struct Home {
    shelf: Entity<Shelf>,
    dialogs: Entity<PieceDialogs>,
    listing: Listing<Row>,
    /// Whether every piece of the library is listed, not the first ones alone.
    all: bool,
    /// Whether that list is drawn as a long one.
    long: bool,
    /// The levels unfolded.
    unfolded: [bool; LEVELS as usize],
    /// How many imports are under way.
    importing: usize,
    updates: Entity<Updates>,
    /// Whether the dialog of the update is open: a click on its button opens it.
    update_open: bool,
    /// The header's "⋯", where Help is while an update is offered.
    more: Entity<Menu>,
    goal: GoalCard,
}

impl EventEmitter<OpenSettings> for Home {}
impl EventEmitter<OpenHelp> for Home {}
impl EventEmitter<OpenRepositories> for Home {}

impl Home {
    pub fn new(shelf: Entity<Shelf>, updates: Entity<Updates>, cx: &mut Context<Self>) -> Self {
        cx.observe(&updates, |_, _, cx| cx.notify()).detach();
        if let Some(daily) = daily::current(cx) {
            cx.observe(&daily, |_, _, cx| cx.notify()).detach();
        }
        cx.observe(&shelf, |this, _, cx| {
            this.hold_updates(cx);
            cx.notify();
        })
        .detach();
        let mut unfolded = [false; LEVELS as usize];
        unfolded[0] = true;
        let this = cx.entity().downgrade();
        let more = cx.new(|cx| {
            Menu::new("home-more", "More", cx).entry(
                "home-more-help",
                "Help",
                Some(icons::HELP),
                move |_, cx| {
                    this.update(cx, |_, cx| cx.emit(OpenHelp)).ok();
                },
            )
        });
        Self {
            dialogs: cx.new(|cx| PieceDialogs::new(shelf.clone(), cx)),
            shelf,
            listing: Listing::default(),
            all: false,
            long: false,
            unfolded,
            importing: 0,
            updates,
            update_open: false,
            more,
            goal: GoalCard::default(),
        }
    }

    /// Closes the dialog of the update: it does not come back by itself.
    pub fn close_update(&mut self) {
        self.update_open = false;
    }

    /// A restart waits for the imports and the downloads of pieces, whichever screen shows.
    fn hold_updates(&self, cx: &mut Context<Self>) {
        let held = self.importing > 0 || self.shelf.read(cx).is_downloading();
        self.updates
            .update(cx, |updates, cx| updates.hold(held, cx));
    }

    /// The file picker; what it returns is imported.
    fn pick(&mut self, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Import".into()),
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

    /// Imports files, one after the other, off the main thread, then lists the library again.
    fn import(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        let Some(library) = self.shelf.read(cx).library().cloned() else {
            toast(
                Toast::failure("Nowhere to keep the pieces")
                    .detail("Gamme found no home folder to keep its library in."),
                cx,
            );
            return;
        };
        self.importing += 1;
        self.hold_updates(cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let results: Vec<_> = cx
                .background_executor()
                .spawn(async move { paths.iter().map(|path| library.import(path)).collect() })
                .await;
            this.update(cx, |this, cx| {
                this.importing -= 1;
                this.hold_updates(cx);
                this.shelf.update(cx, |shelf, cx| shelf.refresh(cx));
                announce(results, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn fold(&mut self, level: usize, cx: &mut Context<Self>) {
        self.unfolded[level] = !self.unfolded[level];
        cx.notify();
    }

    /// For a player who has no piece: the first of the lowest level, a click away.
    fn start(&self, cx: &App) -> Option<Card> {
        let shelf = self.shelf.read(cx);
        if !shelf.loaded || !shelf.pieces.is_empty() || shelf.job.is_some() {
            return None;
        }
        let first = shelf.first()?;
        let list = shelf.source(&first.place.0)?.list.as_ref()?;
        let mut who = match &first.composer {
            Some(composer) => format!("{}, by {composer}.", first.title),
            None => format!("{}.", first.title),
        };
        // Gamme's own go without saying.
        if let Some(from) = &first.from {
            who = format!("{who} From {from}.");
        }
        let asks = first
            .level
            .map_or("", |level| LEVEL_NAMES[usize::from(level) - 1].1);
        let getting = matches!(
            shelf.fetch(&first.place),
            Some(Fetch::Getting | Fetch::Waiting)
        );
        let (all_shelf, repository) = (self.shelf.clone(), first.place.0.clone());
        let (play_shelf, place) = (self.shelf.clone(), first.place.clone());
        let count = list.pieces.len();
        let all = Button::secondary("start-all", format!("Download all {count}"))
            .leading(icons::DOWNLOAD)
            .on_click(move |_, _, cx| {
                all_shelf.update(cx, |shelf, cx| shelf.download_all(&repository, cx));
            });
        let play = Button::primary(
            "start-play",
            if getting { "Downloading…" } else { "Play it" },
        )
        .leading(Icon::Play)
        .disabled(getting)
        .on_click(move |_, _, cx| {
            play_shelf.update(cx, |shelf, cx| shelf.open(&place, cx));
        });
        let words = format!(
            "{who} {asks} All {count} pieces weigh {}; once downloaded, they work without a \
             network.",
            megabytes(list.bytes())
        );
        Some(Card::new().child(notice(
            "start",
            None,
            "Start with a first piece",
            words,
            vec![all, play],
            cx,
        )))
    }

    /// The library's pieces: the first ones, or all.
    fn pieces(
        &mut self,
        now: u64,
        narrow: bool,
        held: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Section {
        let shelf = self.shelf.read(cx);
        let (loaded, count) = (shelf.loaded, shelf.pieces.len());
        let choice = !shelf.rows().is_empty();
        // Once long, it stays so while all is shown: short again, all its rows would unfold anew.
        self.long = self.all && count > 0 && (self.long || count > WHOLE);
        let list = match self.long {
            true => Some(self.long_list(now, narrow, held, cx).into_any_element()),
            false => self
                .short_list(now, narrow, cx)
                .map(IntoElement::into_any_element),
        };

        let importing = self.importing > 0;
        let repositories = Button::quiet("repositories", "Repositories")
            .leading(Icon::Service)
            .tooltip("Where pieces are downloaded from")
            .on_click(cx.listener(|_, _, _, cx| cx.emit(OpenRepositories)));
        let import = Button::secondary("import", if importing { "Importing…" } else { "Import" })
            .leading(Icon::Plus)
            .tooltip("Import a MusicXML, MEI or MIDI file, or drop it on the window")
            .disabled(importing)
            .on_click(cx.listener(|this, _, _, cx| this.pick(cx)));
        let mut section = Section::new("pieces", "Pieces")
            .sentence("What is on this computer, the last played first.")
            .action(repositories)
            .action(import);
        if count > 0 {
            section = section.count(count.to_string());
        }
        if !loaded {
            return section;
        }
        let Some(list) = list else {
            return section.child(EmptyLine::new(
                "pieces-empty",
                icons::MUSIC,
                match choice {
                    true => {
                        "No piece yet. Choose one by its level below, or import a MusicXML, MEI \
                         or MIDI file, or drop it on this window."
                    }
                    false => {
                        "No piece yet. Import a MusicXML, MEI or MIDI file, or drop it on this \
                         window."
                    }
                },
            ));
        };
        section = section.child(list);
        if count > FEW {
            let label = match self.all {
                true => "Show fewer".to_owned(),
                false => format!("Show all {count}"),
            };
            let more =
                Button::quiet("pieces-all", label).on_click(cx.listener(|this, _, _, cx| {
                    this.all = !this.all;
                    cx.notify();
                }));
            section = section.child(div().flex().child(more));
        }
        section
    }

    /// The first list, each of its rows drawn: they unfold, fold away and slide as the pieces change.
    /// None when it has none.
    fn short_list(&mut self, now: u64, narrow: bool, cx: &mut Context<Self>) -> Option<ListCard> {
        let most = if self.all { WHOLE } else { FEW };
        let shown: Vec<Piece> = self
            .shelf
            .read(cx)
            .pieces
            .iter()
            .take(most)
            .cloned()
            .collect();
        let rows: Vec<_> = shown
            .into_iter()
            .map(|piece| {
                let menu = PieceDialogs::piece_menu(&self.dialogs, &piece, cx);
                (piece.id.clone(), Row { piece, menu })
            })
            .collect();
        let reduce = cx.reduce_motion();
        self.listing
            .sync(rows, cx.background_executor().now(), reduce);

        self.listing.rows().next()?;
        let mut list = ListCard::new("pieces-list");
        for slot in self.listing.rows() {
            let Row { piece, menu } = slot.value;
            let row = piece_row(piece, &self.shelf, Room::default(), now, narrow, cx);
            list = list.item(
                ElementId::Name(format!("piece-{}-item", slot.key).into()),
                slot.placement,
                row.more(menu.clone()),
            );
        }
        Some(list)
    }

    /// The first list when it is long: only its rows in view are drawn, and they change at once.
    fn long_list(
        &mut self,
        now: u64,
        narrow: bool,
        held: Option<&str>,
        cx: &Context<Self>,
    ) -> LongCard {
        // Once short again, it comes in as when the screen opens.
        self.listing = Listing::default();
        let pieces = &self.shelf.read(cx).pieces;
        let kinds = pieces.iter().map(|piece| piece_row_kind(piece, narrow));
        let held = held.and_then(|held| pieces.iter().position(|it| has_piece_menu(it, held)));
        let (shelf, dialogs) = (self.shelf.clone(), self.dialogs.clone());
        LongCard::new("pieces-list", kinds.collect(), move |index, room, cx| {
            let piece = shelf.read(cx).pieces.get(index)?.clone();
            let kept = room.unwrap_or_default();
            let drawn = piece_row(&piece, &shelf, kept, now, narrow, cx);
            // As in a level, below.
            if room.is_none() {
                return Some(drawn);
            }
            Some(drawn.more(PieceDialogs::piece_menu(&dialogs, &piece, cx)))
        })
        .held(held)
    }

    /// The repositories' pieces, a level under the other; none when there is nothing to say.
    fn levels(
        &self,
        now: u64,
        narrow: bool,
        held: Option<&str>,
        cx: &Context<Self>,
    ) -> Option<Section> {
        let shelf = self.shelf.read(cx);
        let (reading, no_list) = (shelf.first_reading(), shelf.no_list());
        let levels: Vec<(u8, Vec<_>)> = (1..=LEVELS)
            .map(|level| (level, shelf.level(level).collect::<Vec<_>>()))
            .filter(|(_, rows)| !rows.is_empty())
            .collect();
        if levels.is_empty() && !reading && !no_list {
            return None;
        }
        let mut section = Section::new("levels", "By level")
            .sentence("The pieces of your repositories. A click downloads one and opens it.");
        if reading {
            section = section.child(EmptyLine::new(
                "levels-reading",
                icons::MUSIC,
                "Reading the list of pieces…",
            ));
        } else if no_list {
            let shelf = self.shelf.clone();
            let again = Button::secondary("levels-again", "Try again")
                .leading(Icon::Restart)
                .on_click(move |_, _, cx| shelf.update(cx, |shelf, cx| shelf.try_again(cx)));
            section = section.child(
                EmptyLine::new(
                    "levels-none",
                    Icon::Warning,
                    "Gamme could not read its list of pieces: check the network. You can still \
                     import a MusicXML, MEI or MIDI file, or drop it on this window.",
                )
                .action(again),
            );
        }
        for (level, rows) in levels {
            let at = usize::from(level) - 1;
            let open = self.unfolded[at];
            let said = summary(rows.iter().copied(), shelf, narrow);
            let rows = if open { rows } else { Vec::new() };
            // The level leads its own card, which folds down to it.
            let kinds = std::iter::once(HEAD)
                .chain(rows.iter().map(|row| level_row_kind(row, shelf, narrow)))
                .collect();
            let held = held.and_then(|held| rows.iter().position(|row| has_menu(row, held)));
            let (home, dialogs) = (cx.entity().downgrade(), self.dialogs.clone());
            let shelf = self.shelf.clone();
            let card = LongCard::new(
                ElementId::Name(format!("level-{level}-list").into()),
                kinds,
                move |index, room, cx| {
                    let kept = room.unwrap_or_default();
                    let Some(index) = index.checked_sub(1) else {
                        let glyph = if open { Icon::Chevron } else { Icon::Next };
                        let home = home.clone();
                        let head = ListRow::new(
                            ElementId::Name(format!("level-{level}").into()),
                            format!("Level {level} \u{b7} {}", LEVEL_NAMES[at].0),
                        )
                        .leading(icon(glyph).text_color(palette(cx).faint))
                        .meta(said.clone())
                        .decorate(move |row| kept.keep(row).aria_expanded(open))
                        .on_click(move |_, _, cx| {
                            home.update(cx, |home, cx| home.fold(at, cx)).ok();
                        });
                        return Some(head);
                    };
                    let row = shelf.read(cx).level(level).nth(index)?.clone();
                    let drawn = level_row(&row, &shelf, kept, now, narrow, cx);
                    // A menu is drawn once: not in a row that is only measured, no higher with it.
                    if room.is_none() {
                        return Some(drawn);
                    }
                    Some(drawn.more(PieceDialogs::row_menu(&dialogs, &row, cx)))
                },
            );
            section = section.child(card.held(held.map(|row| row + 1)));
        }
        Some(section)
    }
}

/// What the imports said: one line for the pieces that came in, one toast for each that did not.
fn announce(results: Vec<Result<Piece, ImportError>>, cx: &mut App) {
    let mut imported = Vec::new();
    for result in results {
        match result {
            Ok(piece) => imported.push(piece),
            Err(error) => toast(Toast::failure("Not imported").detail(error.to_string()), cx),
        }
    }
    match imported.as_slice() {
        [] => {}
        [piece] => toast(Toast::success("Imported ").quoted_title(&piece.title), cx),
        several => toast(
            Toast::success(format!("Imported {} pieces", several.len())),
            cx,
        ),
    }
}

impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = meter::page("the home screen");
        let p = palette(cx);
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let narrow = is_narrow(window);
        let start = self.start(cx);
        let job = job_card(&self.shelf, cx);
        let played = |piece: &Piece| piece.last_played.is_some();
        let played = self.shelf.read(cx).pieces.iter().any(played);
        let goal = self.goal.draw(played, |home: &mut Self| &mut home.goal, cx);
        let held = self.dialogs.read(cx).held(window, cx);
        let pieces = self.pieces(now, narrow, held.as_deref(), cx);
        let levels = self.levels(now, narrow, held.as_deref(), cx);
        let home = cx.entity().downgrade();

        // Left of Settings: the button of the update while there is something to install, or Help.
        let mut header = PageHeader::new("home-header", "Gamme");
        if let Some(label) = self.updates.read(cx).button() {
            let glyph = match self.updates.read(cx).state() {
                State::Ready { .. } => Icon::Check,
                _ => icons::UPDATE,
            };
            let home = home.clone();
            header = header
                .action("home-update", label, Some(glyph), move |_, cx| {
                    home.update(cx, |home, cx| {
                        home.update_open = true;
                        cx.notify();
                    })
                    .ok();
                })
                .more(self.more.clone());
        } else {
            let home = home.clone();
            header = header.action("home-help", "Help", Some(icons::HELP), move |_, cx| {
                home.update(cx, |_, cx| cx.emit(OpenHelp)).ok();
            });
        }
        let update_home = home.clone();
        let update = update_view::dialog(
            &self.updates,
            self.update_open,
            move |_, cx| {
                update_home
                    .update(cx, |home, cx| {
                        home.close_update();
                        cx.notify();
                    })
                    .ok();
            },
            cx,
        );

        div()
            .id("home")
            .size_full()
            .bg(p.bg)
            .overflow_y_scroll()
            .flex()
            .justify_center()
            // As high as what it holds: stretched to the window, it would leave nothing to scroll.
            .items_start()
            // A file dragged over the window says where it would go.
            .drag_over::<ExternalPaths>(|style, _, _, cx| style.bg(palette(cx).hover))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.import(paths.paths().to_vec(), cx);
            }))
            .child(
                div()
                    .w(space::COLUMN)
                    .max_w_full()
                    .min_h_full()
                    .px(space::XL)
                    .pt(space::XXXL)
                    .pb(space::XXXL)
                    .flex()
                    .flex_col()
                    .gap(space::XL)
                    .child(
                        header
                            .action(
                                "home-settings",
                                "Settings",
                                Some(Icon::Settings),
                                move |_, cx| {
                                    home.update(cx, |_, cx| cx.emit(OpenSettings)).ok();
                                },
                            )
                            .below(div().ui_text().text_color(p.mute).child(
                                "Learn the piano: the score first, the falling notes as a help.",
                            )),
                    )
                    .children(update_view::lost_before(self.updates.read(cx), cx))
                    .children(goal)
                    .children(start)
                    .children(job)
                    .child(pieces)
                    .children(levels),
            )
            .child(update)
            .child(self.dialogs.clone())
            .children(drawn)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::sync::atomic::Ordering::Relaxed;
    use std::time::Duration;

    use gpui_design_system::{Identity, Menu, Theme};
    use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
    use gpui_kit::{
        App, AppContext as _, ElementId, Entity, ScrollDelta, ScrollWheelEvent, TestAppContext,
        VisualTestContext, Window, point, px, size,
    };

    use super::{Home, OpenHelp};
    use crate::daily::testing::FakeClock;
    use crate::daily::{self, Daily};
    use crate::library::{self, Piece};
    use crate::piece_file::Kind;
    use crate::progress::Glance;
    use crate::repositories::OWN;
    use crate::repositories::testing::{Apart, Slow, World, score, until};
    use crate::repository::{LEVELS, LIST};
    use crate::shelf::{Fetch, Play, Row, Shelf, Stand};
    use crate::shelf_view::{PieceDialogs, id_of};
    use crate::theme;
    use crate::update::testing::Fake;
    use crate::updates::Updates;
    use crate::web;

    struct Shown<'a> {
        home: Entity<Home>,
        shelf: Entity<Shelf>,
        updates: Entity<Updates>,
        cx: &'a mut VisualTestContext,
    }

    impl Shown<'_> {
        fn has(&mut self, id: impl Into<ElementId>) -> bool {
            self.cx.run_until_parked();
            self.cx.update(|window, _| window.try_find(id).is_some())
        }
    }

    fn home<'a>(world: &World, fake: Option<&Fake>, cx: &'a mut TestAppContext) -> Shown<'a> {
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
        let (home, cx) = cx.add_window_view(|_, cx| Home::new(of, with, cx));
        cx.simulate_resize(size(px(900.), px(1_400.)));
        cx.run_until_parked();
        Shown {
            home,
            shelf,
            updates,
            cx,
        }
    }

    fn publish(world: &World, keys: &[&str]) {
        let scores: Vec<_> = keys.iter().map(|key| score(key)).collect();
        let pieces: Vec<_> = keys
            .iter()
            .zip(&scores)
            .map(|(key, bytes)| (*key, bytes.as_slice()))
            .collect();
        world.publish(OWN, &pieces);
    }

    #[gpui_kit::test]
    fn a_first_launch_offers_a_first_piece_until_there_is_one(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world, &["1", "2"]);
        let mut shown = home(&world, None, cx);
        assert!(shown.has("start"));
        assert!(shown.has("pieces-empty"));
        // The first level is unfolded, and folds.
        let row = shown.shelf.read_with(shown.cx, |shelf, _| {
            ElementId::Name(format!("row-{}", id_of(&shelf.first().unwrap().place)).into())
        });
        assert!(shown.has(row.clone()));
        shown.home.update(shown.cx, |home, cx| home.fold(0, cx));
        assert!(shown.has("level-1"));
        assert!(!shown.has(row));

        shown.shelf.update(shown.cx, |shelf, cx| {
            let place = shelf.first().unwrap().place.clone();
            shelf.open(&place, cx);
        });
        assert!(shown.has("pieces-list"));
        assert!(!shown.has("start"));
        assert!(!shown.has("pieces-empty"));
    }

    #[gpui_kit::test]
    fn a_first_launch_with_no_network_says_so_and_still_imports(cx: &mut TestAppContext) {
        let world = World::new();
        let mut shown = home(&world, None, cx);
        assert!(shown.has("levels-none"));
        assert!(!shown.has("start"));
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("mine")).unwrap();
        shown
            .home
            .update(shown.cx, |home, cx| home.import(vec![file], cx));
        assert!(shown.has("pieces-list"));
        assert!(shown.has("levels-none"));
    }

    #[gpui_kit::test]
    fn pieces_that_did_not_arrive_are_said_until_put_away(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world, &["1", "2"]);
        world.give(
            &format!("{OWN}scores/2.musicxml"),
            Err(web::Error::Refused(500)),
        );
        let mut shown = home(&world, None, cx);
        shown.shelf.update(shown.cx, |shelf, cx| {
            let id = shelf.first().unwrap().place.0.clone();
            shelf.download_all(&id, cx);
        });
        assert!(shown.has("job-failed"));
        shown.shelf.update(shown.cx, |shelf, cx| shelf.dismiss(cx));
        assert!(!shown.has("job-failed"));
    }

    /// A home with a list of `count` pieces, read already, whose server is slow from here on.
    fn slow_world(count: usize) -> (World, std::sync::Arc<Slow>) {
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

    /// A file is imported and played, and a level folds, while `slow` is waited for, `count` times.
    fn goes_on(shown: &mut Shown, world: &World, slow: &Slow, count: usize) {
        until(shown.cx, |_| slow.waiting.load(Relaxed) == count);
        assert!(!slow.held.load(Relaxed), "the window waited for them");
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("mine")).unwrap();
        shown
            .home
            .update(shown.cx, |home, cx| home.import(vec![file], cx));
        assert!(shown.has("pieces-list"));
        let played = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let heard = played.clone();
        let shelf = shown.shelf.clone();
        shown.cx.update(|_, cx| {
            cx.subscribe(&shelf, move |_, Play(piece), _| {
                heard.borrow_mut().push(piece.title.clone());
            })
            .detach();
        });
        shown.shelf.update(shown.cx, |shelf, cx| {
            let id = shelf.pieces[0].id.clone();
            shelf.play(&id, cx);
        });
        shown.cx.update(|window, cx| window.click("level-1", cx));
        shown.cx.run_until_parked();
        assert_eq!(*played.borrow(), ["mine"]);
        assert!(!shown.home.read_with(shown.cx, |home, _| home.unfolded[0]));
        assert!(!slow.held.load(Relaxed), "they waited for the servers");
    }

    #[gpui_kit::test]
    fn slow_servers_keep_nothing_else_waiting(cx: &mut TestAppContext) {
        let _apart = Apart::new(cx);
        // More than the window has background threads.
        let count = std::thread::available_parallelism().map_or(8, usize::from) + 2;
        let (world, slow) = slow_world(count);
        let mut shown = home(&world, None, cx);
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
        let mut shown = home(&world, None, cx);
        shown.shelf.update(shown.cx, |shelf, cx| {
            let id = shelf.first().unwrap().place.0.clone();
            shelf.download_all(&id, cx);
        });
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
        let mut shown = home(&world, None, cx);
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

    /// The sizes of a window: normal, low, small, narrow.
    const SIZES: [(f32, f32); 4] = [(1_100., 700.), (1_100., 560.), (900., 560.), (480., 760.)];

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
        relist(world, |pieces| {
            for (piece, level) in pieces.iter_mut().zip(levels) {
                piece["level"] = level.into();
            }
        });
    }

    /// Gamme's list changes.
    fn relist(world: &World, change: impl FnOnce(&mut Vec<serde_json::Value>)) {
        let list = world.web.files.lock().unwrap()[&format!("{OWN}{LIST}")].clone();
        let mut list: serde_json::Value = serde_json::from_slice(&list.unwrap()).unwrap();
        change(list["pieces"].as_array_mut().unwrap());
        world.give(&format!("{OWN}{LIST}"), Ok(list.to_string().into_bytes()));
    }

    fn named(row: &Row) -> ElementId {
        ElementId::Name(format!("row-{}", id_of(&row.place)).into())
    }

    /// The row of a piece of the first list.
    fn listed(piece: &Piece) -> ElementId {
        ElementId::Name(format!("piece-{}", piece.id).into())
    }

    /// A run that earned two stars.
    const STARRED: Glance = Glance {
        stars: 2,
        top: Some((75, 4_200)),
        played: true,
    };

    impl Shown<'_> {
        /// The library holds `count` pieces, some with no composer, some with no score.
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

        /// Lets what unfolds or folds away end.
        fn settle(&mut self) {
            self.cx.executor().advance_clock(Duration::from_secs(1));
            self.cx.update(|window, _| window.refresh());
            self.cx.run_until_parked();
        }

        /// A piece of the library, by its place in the first list.
        fn piece(&mut self, at: usize) -> Piece {
            self.shelf
                .read_with(self.cx, |shelf, _| shelf.pieces[at].clone())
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

        fn unfold(&mut self) {
            self.home.update(self.cx, |home, cx| {
                home.all = true;
                home.unfolded = [true; LEVELS as usize];
                cx.notify();
            });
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

        /// The titles of the pieces played from here on.
        fn played(&mut self) -> std::rc::Rc<std::cell::RefCell<Vec<String>>> {
            let played = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let (heard, shelf) = (played.clone(), self.shelf.clone());
            self.cx.update(|_, cx| {
                cx.subscribe(&shelf, move |_, Play(piece), _| {
                    heard.borrow_mut().push(piece.title.clone());
                })
                .detach();
            });
            played
        }

        /// How many of the levels' rows are drawn, in view or not.
        fn drawn(&mut self) -> usize {
            let rows = self
                .shelf
                .read_with(self.cx, |shelf, _| shelf.rows().iter().map(named).collect());
            self.count(rows)
        }

        /// How many of the first list's rows are.
        fn drawn_pieces(&mut self) -> usize {
            let rows = self.shelf.read_with(self.cx, |shelf, _| {
                shelf.pieces.iter().map(listed).collect()
            });
            self.count(rows)
        }

        fn count(&mut self, rows: Vec<ElementId>) -> usize {
            self.cx.update(|window, _| {
                let drawn = rows.into_iter().filter_map(|id| window.try_find(id));
                drawn.count()
            })
        }
    }

    /// In a window of each size, scrolls from the top of the page to its end and clicks the last
    /// piece of `level`, there.
    fn plays_the_last(shown: &mut Shown, level: u8) {
        let last = shown.last(level);
        plays_at_the_end(shown, named(&last), &last.title);
    }

    /// The same of the row `id`, of the piece `title`.
    fn plays_at_the_end(shown: &mut Shown, id: ElementId, title: &str) {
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

    /// The days of the window opened next, on a clock of the test's, a goal set or not.
    fn days(world: &World, goal: u32, cx: &mut TestAppContext) -> (Entity<Daily>, FakeClock) {
        let (store, clock) = (world.store().clone(), FakeClock::at(18));
        let given = clock.clock();
        let daily = cx.new(|cx| Daily::new(Some(store), given, || true, cx));
        cx.run_until_parked();
        cx.update(|cx| daily::share(daily.clone(), cx));
        if goal > 0 {
            daily.update(cx, |daily, cx| daily.set_goal(goal, cx));
            cx.run_until_parked();
        }
        (daily, clock)
    }

    #[gpui_kit::test]
    fn a_goal_is_offered_after_a_first_piece_set_changed_and_turned_off(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world, &["1"]);
        let (daily, _) = days(&world, 0, cx);
        let mut shown = home(&world, None, cx);
        let goal = |shown: &mut Shown| daily.read_with(shown.cx, |daily, _| daily.goal());
        shown.fill(5);
        assert!(!shown.has("goal-offer"), "nothing was played yet");
        shown.shelf.update(shown.cx, |shelf, cx| {
            shelf.pieces[0].last_played = Some(1_700_000_000);
            cx.notify();
        });
        assert!(shown.has("goal-offer"));
        shown.resize(SIZES[0]);
        shown.click("goal-set");
        assert!(shown.has("goal-choice") && !shown.has("goal-off"));
        shown.click("goal-cancel");
        assert!(shown.has("goal-offer"));
        shown.click("goal-set");
        shown.click("goal-save");
        assert_eq!(goal(&mut shown), 10, "the one suggested");
        assert!(shown.has("goal-card") && !shown.has("goal-streak"));

        shown.click("goal-change");
        shown.click("goal-length");
        shown.settle();
        shown.click("goal-length-20");
        // The list goes away over the buttons.
        shown.settle();
        assert_eq!(goal(&mut shown), 10, "not yet");
        shown.click("goal-save");
        assert_eq!(goal(&mut shown), 20);
        shown.click("goal-change");
        shown.click("goal-off");
        assert_eq!(goal(&mut shown), 0);
        assert!(!shown.has("goal-card") && !shown.has("goal-offer"));
    }

    #[gpui_kit::test]
    fn an_offer_refused_goes_for_good(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world, &["1"]);
        days(&world, 0, cx);
        let mut shown = home(&world, None, cx);
        shown.fill(1);
        shown.shelf.update(shown.cx, |shelf, cx| {
            shelf.pieces[0].last_played = Some(1_700_000_000);
            cx.notify();
        });
        assert!(shown.has("goal-offer"));
        shown.click("goal-refuse");
        assert!(!shown.has("goal-offer"));
    }

    #[gpui_kit::test]
    fn under_the_goal_s_card_long_lists_draw_their_rows_in_view_and_the_last_plays(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        publish_levels(&world, &[1, 1, 1, 1, 300]);
        let (daily, clock) = days(&world, 10, cx);
        for _ in 0..12 {
            daily.update(cx, |daily, _| daily.key());
            clock.pass(10);
        }
        daily.update(cx, |daily, cx| daily.leave(cx));
        let mut shown = home(&world, None, cx);
        shown.fill(1_000);
        shown.unfold();
        shown.settle();
        for size in SIZES {
            shown.resize(size);
            shown.turn(100_000.);
            for part in ["goal-today", "goal-week", "goal-streak", "goal-change"] {
                assert!(shown.sees(part), "{part}, {size:?}");
                let right = shown
                    .cx
                    .update(|window, _| window.find(part).bounds().right());
                assert!(right <= px(size.0), "{part} at {right:?}, {size:?}");
            }
            for by in [0., -20_000., -100_000.] {
                shown.turn(by);
                let (levels, pieces) = (shown.drawn(), shown.drawn_pieces());
                assert!(levels < 100 && pieces < 100, "{levels} and {pieces}");
                assert!(levels + pieces > 0, "after {by}");
            }
        }
        plays_the_last(&mut shown, 5);
    }

    #[gpui_kit::test]
    fn the_first_list_of_a_thousand_pieces_draws_those_in_view_alone(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world, &["1"]);
        let mut shown = home(&world, None, cx);
        shown.fill(1_000);
        shown.resize(SIZES[0]);
        shown.settle();
        assert_eq!(shown.drawn_pieces(), 3, "the first ones alone");
        shown.click("pieces-all");
        shown.settle();
        for by in [0., -20_000., -100_000.] {
            shown.turn(by);
            let drawn = shown.drawn_pieces();
            // As in a level, below.
            assert!((1..100).contains(&drawn), "{drawn} drawn after {by}");
        }
        let last = shown.piece(999);
        plays_at_the_end(&mut shown, listed(&last), &last.title);

        // At the end of the page: it is short again, its first pieces there to click.
        shown.click("pieces-all");
        shown.settle();
        let first = shown.piece(0);
        assert!(shown.sees(listed(&first)));
        assert_eq!(shown.drawn_pieces(), 3);
    }

    #[gpui_kit::test]
    fn the_last_of_a_few_pieces_all_shown_is_scrolled_to_and_played(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world, &["1"]);
        let mut shown = home(&world, None, cx);
        shown.fill(30);
        shown.settle();
        shown.click("pieces-all");
        shown.settle();
        let last = shown.piece(29);
        plays_at_the_end(&mut shown, listed(&last), &last.title);
    }

    #[gpui_kit::test]
    fn the_last_piece_of_several_open_levels_is_scrolled_to_and_played(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[12; LEVELS as usize]);
        let mut shown = home(&world, None, cx);
        let repository = shown.first().place.0;
        shown
            .shelf
            .update(shown.cx, |shelf, cx| shelf.download_all(&repository, cx));
        shown.unfold();
        plays_the_last(&mut shown, LEVELS);
    }

    #[gpui_kit::test]
    fn a_level_of_a_thousand_pieces_draws_those_in_view_alone(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[1_000]);
        let mut shown = home(&world, None, cx);
        shown.resize(SIZES[0]);
        for by in [0., -20_000., -100_000.] {
            shown.turn(by);
            let drawn = shown.drawn();
            // GPUI may keep two windows of rows around the one in view, to scroll through them.
            assert!((1..100).contains(&drawn), "{drawn} drawn after {by}");
        }
        plays_the_last(&mut shown, 1);
    }

    /// The first level's card is as high as the room the page made for it, from its rows' kinds.
    fn fits(shown: &mut Shown) {
        for size in [(1_100., 1_400.), (480., 1_400.)] {
            shown.resize(size);
            let mut bounds =
                |id: &'static str| shown.cx.update(|window, _| window.find(id).bounds());
            let (card, next) = (bounds("level-1-list"), bounds("level-2-list"));
            assert_eq!(next.top() - card.bottom(), px(12.), "{size:?}");
        }
    }

    #[gpui_kit::test]
    fn a_row_is_as_high_as_its_kind_says_wherever_its_piece_stands(cx: &mut TestAppContext) {
        let mut world = World::new();
        publish_levels(&world, &[8, 1]);
        // Every other one has no composer.
        relist(&world, |pieces| {
            for piece in pieces.iter_mut().step_by(2) {
                piece.as_object_mut().unwrap().remove("composer");
            }
        });
        for key in ["2", "3"] {
            let file = format!("{OWN}scores/{key}.musicxml");
            world.give(&file, Err(web::Error::Refused(500)));
        }
        let mut shown = home(&world, None, cx);
        fits(&mut shown);
        // Here, not arrived, and missing.
        shown.shelf.update(shown.cx, |shelf, cx| {
            let places: Vec<_> = shelf.level(1).map(|row| row.place.clone()).collect();
            for place in &places[..4] {
                shelf.download(place, false, cx);
            }
        });
        shown.cx.run_until_parked();
        shown.shelf.read_with(shown.cx, |shelf, _| {
            let rows: Vec<_> = shelf.level(1).collect();
            assert!(matches!(rows[1].stand, Stand::Here(_)));
            let failed = shelf.fetch(&rows[3].place);
            assert!(matches!(failed, Some(Fetch::Failed(_))));
        });
        fits(&mut shown);

        // A new file for the first two.
        relist(&world, |pieces| {
            for piece in &mut pieces[..2] {
                piece["sha256"] = library::sum(b"another").into();
            }
        });
        shown.shelf.update(shown.cx, |shelf, cx| {
            let id = shelf.first().unwrap().place.0.clone();
            shelf.read_list(&id, true, cx);
        });
        shown.cx.run_until_parked();
        assert!(matches!(shown.first().stand, Stand::Changed(_)));
        fits(&mut shown);

        // On their way.
        let _apart = Apart::new(cx);
        let slow = world.slow_down();
        let mut shown = home(&world, None, cx);
        shown.shelf.update(shown.cx, |shelf, cx| {
            let places: Vec<_> = shelf.level(1).map(|row| row.place.clone()).collect();
            for place in &places[4..6] {
                shelf.download(place, false, cx);
            }
        });
        until(shown.cx, |_| slow.waiting.load(Relaxed) == 2);
        fits(&mut shown);
        slow.answer();
        let Shown { shelf, cx, .. } = shown;
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
    }

    #[gpui_kit::test]
    fn a_row_with_stars_is_as_high_as_one_without(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[4, 1]);
        let mut shown = home(&world, None, cx);
        shown.shelf.update(shown.cx, |shelf, cx| {
            let places: Vec<_> = shelf.level(1).map(|row| row.place.clone()).collect();
            for place in &places[..3] {
                shelf.download(place, false, cx);
            }
        });
        shown.cx.run_until_parked();
        fits(&mut shown);
        // The first of its kind has none: it is the one measured.
        shown.shelf.update(shown.cx, |shelf, cx| {
            let second = shelf.level(1).nth(1).unwrap();
            let id = second.stand.piece().unwrap().to_owned();
            shelf.glances.insert(id, STARRED);
            cx.notify();
        });
        fits(&mut shown);
    }

    #[gpui_kit::test]
    fn a_row_of_the_first_list_is_as_high_as_its_kind_says(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world, &["1"]);
        let mut shown = home(&world, None, cx);
        shown.fill(100);
        // From the card to the button under it: as under a card that is drawn whole.
        let gap = |shown: &mut Shown| {
            shown.settle();
            shown.cx.update(|window, _| {
                window.find("pieces-all").bounds().top()
                    - window.find("pieces-list").bounds().bottom()
            })
        };
        let whole = gap(&mut shown);
        shown.click("pieces-all");
        for size in [(1_100., 1_400.), (480., 1_400.)] {
            shown.resize(size);
            assert_eq!(gap(&mut shown), whole, "{size:?}");
        }
        // Of each kind, and none the first of it, which is the one measured.
        shown.shelf.update(shown.cx, |shelf, cx| {
            for at in [4, 5, 6] {
                let id = shelf.pieces[at].id.clone();
                shelf.glances.insert(id, STARRED);
            }
            cx.notify();
        });
        for size in [(1_100., 1_400.), (480., 1_400.)] {
            shown.resize(size);
            let starred = shown.piece(6);
            assert!(shown.sees(listed(&starred)));
            assert_eq!(gap(&mut shown), whole, "with stars, {size:?}");
        }
    }

    #[gpui_kit::test]
    fn a_level_folds_while_the_page_is_scrolled_down(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[300, 5]);
        let mut shown = home(&world, None, cx);
        let (first, second) = (shown.last(1), shown.last(2));
        let played = shown.played();
        for size in SIZES {
            shown.unfold();
            shown.resize(size);
            shown.turn(-100_000.);
            assert!(shown.sees(named(&second)), "{size:?}");
            assert!(!shown.sees("level-1"), "{size:?}");

            // The one in view: what is above it comes down, there to click.
            shown.click("level-2");
            assert!(!shown.has(named(&second)), "{size:?}");
            assert!(shown.sees("level-2"), "{size:?}");
            assert!(shown.sees(named(&first)), "{size:?}");
            shown.click(named(&first));
            assert_eq!(played.borrow_mut().pop(), Some(first.title.clone()));

            // The one that fills the window, its first row out of view: the page is short again.
            shown.home.update(shown.cx, |home, cx| home.fold(0, cx));
            assert!(shown.sees("level-1"), "{size:?}");
            assert!(shown.sees("level-2"), "{size:?}");
            assert_eq!(shown.drawn(), 0);
        }
    }

    #[gpui_kit::test]
    fn a_download_goes_on_out_of_view_and_its_row_still_stops_it(cx: &mut TestAppContext) {
        let _apart = Apart::new(cx);
        let (world, slow) = slow_world(100);
        let mut shown = home(&world, None, cx);
        shown.resize(SIZES[0]);
        let row = shown.first();
        let get = ElementId::Name(format!("row-{}-get", id_of(&row.place)).into());
        shown.click(get.clone());
        until(shown.cx, |_| slow.waiting.load(Relaxed) == 1);

        shown.turn(-100_000.);
        assert!(!shown.has(named(&row)));
        shown.shelf.read_with(shown.cx, |shelf, _| {
            assert_eq!(shelf.fetch(&row.place), Some(&Fetch::Getting));
        });
        shown.turn(100_000.);
        assert!(shown.sees(named(&row)));
        // The same button, which stops it now.
        shown.click(get);
        slow.answer();
        let Shown { shelf, cx, .. } = shown;
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        assert!(shelf.read_with(cx, |shelf, _| shelf.pieces.is_empty()));
    }

    #[gpui_kit::test]
    fn the_row_with_the_keyboard_keeps_it_out_of_view(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[300]);
        let mut shown = home(&world, None, cx);
        shown.resize(SIZES[0]);
        let row = shown.first();
        let menu = shown.home.update(shown.cx, |home, cx| {
            PieceDialogs::row_menu(&home.dialogs, &row, cx)
        });
        keeps_the_keyboard(&mut shown, named(&row), &menu);
    }

    #[gpui_kit::test]
    fn the_piece_with_the_keyboard_keeps_it_out_of_view(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world, &["1"]);
        let mut shown = home(&world, None, cx);
        shown.fill(300);
        shown.resize(SIZES[0]);
        shown.settle();
        shown.click("pieces-all");
        shown.settle();
        let piece = shown.piece(1);
        let menu = shown.home.update(shown.cx, |home, cx| {
            PieceDialogs::piece_menu(&home.dialogs, &piece, cx)
        });
        keeps_the_keyboard(&mut shown, listed(&piece), &menu);
    }

    #[gpui_kit::test]
    fn a_long_list_that_loses_a_piece_stays_where_it_is(cx: &mut TestAppContext) {
        let world = World::new();
        publish(&world, &["1"]);
        let mut shown = home(&world, None, cx);
        // One more than it draws whole.
        shown.fill(41);
        shown.resize(SIZES[0]);
        shown.settle();
        shown.click("pieces-all");
        shown.settle();
        shown.turn(-100_000.);
        let left = shown.piece(39);
        assert!(shown.sees(listed(&left)));
        shown.shelf.update(shown.cx, |shelf, cx| {
            shelf.pieces.pop();
            cx.notify();
        });
        shown.cx.run_until_parked();
        shown.settle();
        assert!(shown.sees(listed(&left)), "the page jumped");

        // The others go too: it is empty.
        shown.shelf.update(shown.cx, |shelf, cx| {
            shelf.pieces.clear();
            cx.notify();
        });
        shown.settle();
        shown.settle();
        assert!(shown.has("pieces-empty"));
    }

    #[gpui_kit::test]
    fn a_menu_left_open_by_a_row_that_changed_takes_no_keyboard(cx: &mut TestAppContext) {
        let world = World::new();
        publish_levels(&world, &[300]);
        let mut shown = home(&world, None, cx);
        shown.resize((1_100., 1_400.));
        let rows: Vec<Row> = shown.shelf.read_with(shown.cx, |shelf, _| {
            shelf.level(1).take(9).cloned().collect()
        });
        let menu = |shown: &mut Shown, row: &Row| {
            shown.home.update(shown.cx, |home, cx| {
                PieceDialogs::row_menu(&home.dialogs, row, cx)
            })
        };
        // Open as their pieces arrive: they have other menus from there on.
        for row in &rows[..8] {
            let menu = menu(&mut shown, row);
            menu.update_in(shown.cx, |menu, window, cx| menu.open(window, cx));
            shown
                .shelf
                .update(shown.cx, |shelf, cx| shelf.download(&row.place, false, cx));
        }
        shown.cx.run_until_parked();
        let last = menu(&mut shown, &rows[8]);
        keeps_the_keyboard(&mut shown, named(&rows[8]), &last);
    }

    /// The row `id`, in view at the top of the page, keeps the keyboard its `menu` has when it leaves
    /// the view, and is let go once the keyboard is elsewhere.
    fn keeps_the_keyboard(shown: &mut Shown, id: ElementId, menu: &Entity<Menu>) {
        // Opens it, then closes it with the keyboard, which it keeps.
        let escapes = |shown: &mut Shown| {
            menu.update_in(shown.cx, |menu, window, cx| menu.open(window, cx));
            shown.cx.run_until_parked();
            assert!(menu.read_with(shown.cx, |menu, _| menu.is_open()));
            shown.cx.simulate_keystrokes("escape");
            !menu.read_with(shown.cx, |menu, _| menu.is_open())
        };
        assert!(escapes(shown));
        shown.turn(-100_000.);
        assert!(shown.has(id.clone()));
        assert!(!shown.sees(id.clone()));
        assert!(escapes(shown), "the key did not reach it");
        shown.turn(100_000.);
        assert!(shown.sees(id.clone()));

        // The keyboard elsewhere, it is a row as the others.
        shown.turn(-100_000.);
        shown.cx.update(|window, cx| {
            let elsewhere = cx.focus_handle();
            window.focus(&elsewhere, cx);
        });
        assert!(!shown.has(id));
    }

    #[gpui_kit::test]
    fn help_is_a_button_or_in_the_menu_while_an_update_is_offered(cx: &mut TestAppContext) {
        let world = World::new();
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        for (offered, width) in [(false, 1_100.), (false, 480.), (true, 1_100.), (true, 480.)] {
            let mut shown = home(&world, offered.then_some(&fake), cx);
            shown.cx.simulate_resize(size(px(width), px(760.)));
            let there: Vec<_> = ["home-update", "home-help", "home-settings", "home-more"]
                .into_iter()
                .filter(|&id| shown.has(id))
                .collect();
            // Two buttons at most, and the "⋯".
            let wanted: &[_] = match offered {
                true => &["home-update", "home-settings", "home-more"],
                false => &["home-help", "home-settings"],
            };
            assert_eq!(there, wanted, "{width}");
            // One after the other, within the window.
            let mut left = px(24.);
            for id in wanted {
                let bounds = shown.cx.update(|window, _| window.find(*id).bounds());
                assert!(bounds.left() >= left, "{id} at {width}");
                left = bounds.right();
            }
            assert!(left <= px(width - 24.), "{width}");

            let asked = std::rc::Rc::new(std::cell::Cell::new(0));
            let heard = asked.clone();
            let Shown { home, cx, .. } = shown;
            cx.update(|_, cx| {
                cx.subscribe(&home, move |_, _: &OpenHelp, _| heard.set(heard.get() + 1))
                    .detach();
            });
            let ways: &[_] = match offered {
                true => &["home-more", "home-more-help"],
                false => &["home-help"],
            };
            for id in ways {
                assert_eq!(asked.get(), 0);
                cx.update(|window, cx| window.click(*id, cx));
                // The menu fades in.
                cx.executor().advance_clock(Duration::from_secs(1));
                cx.run_until_parked();
            }
            assert_eq!(asked.get(), 1, "{width}");
        }
    }

    #[gpui_kit::test]
    fn a_channel_lost_by_an_update_is_said_once_at_the_next_start(cx: &mut TestAppContext) {
        const LOST: &str = "The last update worked, but the Beta channel was not kept: Gamme now \
                            follows Stable. Choose Beta again in Settings.";
        let says = |shown: &mut Shown| {
            shown.cx.run_until_parked();
            let there = |window: &mut Window, _: &mut App| window.try_find_by_label(LOST).is_some();
            shown.cx.update(there)
        };
        let world = World::new();
        let mut fake = Fake::new("0.4.0-beta.2", "beta", "dev");
        fake.release("0.4.0", "");
        fake.keep_no_channel();
        let mut shown = home(&world, Some(&fake), cx);
        let updates = shown.updates.clone();
        updates.update(shown.cx, |updates, cx| updates.download(cx));
        assert!(!says(&mut shown));
        assert_eq!(fake.installed(), "0.4.0");

        // Closed without a look at the update.
        fake.start_again();
        assert!(says(&mut home(&world, Some(&fake), cx)), "the next start");
        fake.start_again();
        assert!(!says(&mut home(&world, Some(&fake), cx)), "the one after");
    }

    #[gpui_kit::test]
    fn a_restart_waits_for_the_download_of_a_piece(cx: &mut TestAppContext) {
        let fake = Fake::new("0.3.0", "stable", "");
        fake.release("0.4.0", "");
        let world = World::new();
        publish(&world, &["1", "2"]);
        let shown = home(&world, Some(&fake), cx);
        let Shown {
            shelf, updates, cx, ..
        } = shown;
        updates.update(cx, |updates, cx| updates.download(cx));
        cx.run_until_parked();
        let can = |cx: &mut VisualTestContext| updates.read_with(cx, |it, _| it.can_restart());
        assert!(can(cx));

        // One alone, then all of a repository.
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
