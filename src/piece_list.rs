//! The pieces as the pages list them: by level, then the player's own, each once in a list, whatever
//! holds it (the library, a repository, or both), with what was done of it in words. Two columns where
//! there is room for them.
//!
//! What a click on a piece does is in one place, [`Pieces::open`]. Its other actions are in its "⋯"
//! menu (`shelf_view.rs`), which takes the place of its arrow under the pointer, and opens on a right
//! click too.
//!
//! On "Choose a piece", each has a button that plays it from there (`listening.rs`). The kit's buttons
//! have no keyboard: these have theirs, and the page goes from one to the next with Tab.
//!
//! A list may be of a thousand pieces: [`PieceGrid`] makes and draws only those in view. It scrolls
//! with its page and has no scroll of its own, so where it stands in the view is only known once the
//! page is laid out, and that is when they are chosen. They are all as high as each other.
//!
//! How many parts of a piece are learned is read from its file (`learning.rs`), which is slow: only
//! for those that were in view, and never while a piece opens.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_design_system::{
    Button, Icon, Type as _, hoverable, icon, palette, space, tipped, tipped_when_cut,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::display::{self, Display as _, surface};
use crate::learning::{Learning, Standing, Wanted};
use crate::library::Piece;
use crate::listening::{Listening, Says};
use crate::repository::LEVELS;
use crate::run_end::star_icons;
use crate::shelf::{Fetch, Listen, Play, Row, Shelf, Stand};
use crate::shelf_view::{PieceDialogs, has_menu, has_piece_menu, piece_name, row_name};

/// How high a piece is, the line above it included.
const HIGH: f32 = 68.;

/// Under this width, the pieces have no room side by side.
const ALONE: Pixels = px(760.);

/// Under this width, they are closer to their edges.
const TIGHT: Pixels = px(1_000.);

/// The most pieces whose parts are kept in mind.
const MOST: usize = 200;

pub fn is_tight(window: &Window) -> bool {
    window.viewport_size().width < TIGHT
}

/// A piece of a list.
#[derive(Clone)]
pub enum Item {
    /// A repository's, here or not.
    Row(Row),
    /// One of the library that no repository lists.
    Piece(Piece),
}

impl Item {
    /// What its elements are named by.
    pub fn name(&self) -> String {
        match self {
            Item::Row(row) => row_name(row),
            Item::Piece(piece) => piece_name(piece),
        }
    }

    pub fn title(&self) -> &str {
        match self {
            Item::Row(row) => &row.title,
            Item::Piece(piece) => &piece.title,
        }
    }

    /// The id it has in the library, when it is there.
    pub fn piece(&self) -> Option<&str> {
        match self {
            Item::Row(row) => row.stand.piece(),
            Item::Piece(piece) => Some(&piece.id),
        }
    }

    /// Whose it is, under its title.
    fn whose(&self) -> Option<String> {
        match self {
            Item::Row(row) => match (&row.composer, &row.from) {
                (Some(composer), Some(from)) => Some(format!("{composer} \u{b7} {from}")),
                (composer, from) => composer.clone().or(from.clone()),
            },
            Item::Piece(piece) => match (&piece.composer, piece.kind.engraved()) {
                (Some(composer), _) => Some(composer.clone()),
                (None, false) => Some("Falling notes only, no sheet music".to_owned()),
                (None, true) => None,
            },
        }
    }
}

/// The place of the player's own pieces, after the levels'.
pub const YOURS: usize = LEVELS as usize;

/// The pieces of each level, then the player's own.
pub type Lists = [Vec<Item>; YOURS + 1];

#[cfg(test)]
thread_local! {
    /// How many times [`places`] listed them in this test.
    pub static LISTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The pieces listed, and how many they are. A level has those its lists give it, a piece at the
/// level of the first list that gives it one, Gamme's own first, else at the one kept with it when it
/// was downloaded.
/// One that another list has a newer file of, as the list it was downloaded from, is that list's row
/// there: it says so, and gets it. So is one that is not here and was begun from another list: from
/// that one, it comes back with what was learned of it ([`Shelf::preferred`]).
///
/// The player's own are those played or begun, the files they added and those here with no level,
/// whatever level they are at too: the last played first, then those never played, then those begun
/// and removed since. One with no level that is not here and was never begun is on its list's own
/// page alone (`repositories_page.rs`).
pub fn places(shelf: &Shelf) -> (Lists, usize) {
    #[cfg(test)]
    LISTED.set(LISTED.get() + 1);
    let mut lists = Lists::default();
    let mut away = Vec::new();
    let mut count = 0;
    let newer = shelf.rows().iter().filter_map(|row| match &row.stand {
        Stand::Changed(id) => Some((id.as_str(), row)),
        _ => None,
    });
    let newer: HashMap<&str, &Row> = newer.collect();
    // Those here that the player began, whichever of the lists that have their file it was from.
    let begun = shelf.rows().iter().filter(|row| shelf.is_begun(&row.place));
    let begun: HashSet<&str> = begun.filter_map(|row| row.stand.piece()).collect();
    let preferred = shelf.preferred();
    // The same file in two lists is one piece, here or not: named by its id in the library, else by
    // its file.
    let mut rows = Vec::new();
    let mut levels: HashMap<&str, u8> = HashMap::new();
    for (row, file) in shelf.files() {
        let from = match row.stand {
            Stand::Missing => preferred.get(file).copied().unwrap_or(row),
            _ => row,
        };
        let name = from.stand.piece().unwrap_or(file);
        if let Some(level) = row.level {
            levels.entry(name).or_insert(level);
        }
        rows.push((from, file, name));
    }
    // The row of each piece of the library that a list has.
    let mut pieces: HashMap<&str, Row> = HashMap::new();
    let mut files = HashSet::new();
    for (from, file, name) in rows {
        // One left out here is still listed below, if it is in the library.
        let here = from.stand.piece();
        if here.is_some_and(|id| pieces.contains_key(id)) || !files.insert(file) {
            continue;
        }
        let from = here.and_then(|id| newer.get(id).copied()).unwrap_or(from);
        let begun = here.is_none() && shelf.is_begun(&from.place);
        let row = Row {
            level: levels.get(name).copied(),
            ..from.clone()
        };
        pieces.extend(here.map(|id| (id, row.clone())));
        if let Some(level) = row.level {
            lists[place(level)].push(Item::Row(row.clone()));
        }
        count += usize::from(row.level.is_some() || begun);
        if begun {
            away.push(Item::Row(row));
        }
    }
    // The library is in the order of the last played.
    for piece in &shelf.pieces {
        let (item, level) = match pieces.get(piece.id.as_str()) {
            Some(row) => {
                count += usize::from(row.level.is_none());
                (Item::Row(row.clone()), row.level)
            }
            None => {
                let level = piece.source.as_ref().and_then(|source| source.level);
                let item = Item::Piece(piece.clone());
                count += 1;
                if let Some(level) = level {
                    lists[place(level)].push(item.clone());
                }
                (item, level)
            }
        };
        // By its own id too: its list may have another file of it now, or be gone.
        let begun = begun.contains(piece.id.as_str()) || shelf.has_progress(&piece.id);
        if begun || level.is_none() || piece.source.is_none() || is_played(shelf, piece) {
            lists[YOURS].push(item);
        }
    }
    lists[YOURS].append(&mut away);
    (lists, count)
}

/// Those of a list that are missing or changed: what keeping it on this computer downloads.
pub fn to_keep(items: &[Item]) -> impl Iterator<Item = &Row> {
    items.iter().filter_map(|item| match item {
        Item::Row(row) if !matches!(row.stand, Stand::Here(_)) => Some(row),
        _ => None,
    })
}

/// The place of a level.
pub fn place(level: u8) -> usize {
    usize::from(level.clamp(1, LEVELS)) - 1
}

/// Whether the player ever played a piece of the library: one removed then added again has kept its
/// progress, and not when it was played.
fn is_played(shelf: &Shelf, piece: &Piece) -> bool {
    let glance = shelf.glances.get(&piece.id);
    piece.last_played.is_some() || glance.is_some_and(|glance| glance.played || glance.stars > 0)
}

/// What was done of a piece, in words: nothing of one never played. `standing` is where the player
/// stands in it, none while it is not known.
fn done(played: bool, stars: u8, standing: Option<&Standing>) -> Option<String> {
    let words = match (stars, standing) {
        (0, _) if !played => return None,
        (0, Some(standing)) if standing.learnt > 0 => {
            format!("{} of {} parts learned", standing.learnt, standing.parts)
        }
        (0, _) => "Just begun".to_owned(),
        (1, _) => "Whole piece, at half speed".to_owned(),
        (2, _) => "Whole piece, at 75 % speed".to_owned(),
        _ => "Whole piece, at full speed".to_owned(),
    };
    Some(words)
}

/// What a piece says at the end of its line.
#[derive(Default)]
struct Said {
    stars: u8,
    words: Option<String>,
    /// Why it did not arrive, or cannot be heard.
    failed: Option<String>,
    /// Whether that is said under its title too: the player asked to hear it.
    asked: bool,
}

/// What a page has whose pieces are heard from their list.
struct ByEar {
    listening: Entity<Listening>,
    /// The keyboard of each piece's button, by the piece's name.
    buttons: RefCell<HashMap<String, FocusHandle>>,
    /// The page's, which brings into view the button the keyboard goes to.
    scroll: ScrollHandle,
    /// Where the card starts in the page, scrolled to its top.
    top: Rc<Cell<Pixels>>,
}

/// How far from the edges of the window the keyboard brings a piece.
const CLEAR: Pixels = px(12.);

/// What the lists of a page share: their menus and dialogs, and where the player stands in their
/// pieces.
pub struct Pieces {
    shelf: Entity<Shelf>,
    pub dialogs: Entity<PieceDialogs>,
    learning: Entity<Learning>,
    /// The pieces whose parts were asked for, the last ones first.
    asked: Vec<String>,
    /// Those just drawn whose parts are not known. Not written through the entity: they are drawn while
    /// the page is laid out.
    unread: RefCell<Vec<String>>,
    by_ear: Option<ByEar>,
}

impl Pieces {
    pub fn new(shelf: Entity<Shelf>, cx: &mut Context<Self>) -> Self {
        let learning = cx.new(|_| Learning::default());
        cx.observe(&learning, |_, _, cx| cx.notify()).detach();
        // The piece that opens is alone.
        cx.subscribe(&shelf, |this, _, _: &Play, cx| this.rest(cx))
            .detach();
        cx.subscribe(&shelf, |this, _, _: &Listen, cx| this.rest(cx))
            .detach();
        Self {
            dialogs: cx.new(|cx| PieceDialogs::new(shelf.clone(), cx)),
            shelf,
            learning,
            asked: Vec::new(),
            unread: RefCell::default(),
            by_ear: None,
        }
    }

    /// The same, each piece with a button that has `listening` play it, on the page `scroll` moves.
    pub fn heard_by(
        mut self,
        listening: Entity<Listening>,
        scroll: ScrollHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe(&listening, |_, _, cx| cx.notify()).detach();
        self.by_ear = Some(ByEar {
            listening,
            buttons: RefCell::default(),
            scroll,
            top: Rc::default(),
        });
        self
    }

    /// The piece whose button that plays it has the keyboard, by its name.
    pub fn focused(&self, window: &Window) -> Option<String> {
        let buttons = self.by_ear.as_ref()?.buttons.borrow();
        let (name, _) = buttons.iter().find(|(_, focus)| focus.is_focused(window))?;
        Some(name.clone())
    }

    /// The keyboard goes to the button of the next of `items`, or of the one before, which comes into
    /// view; from elsewhere, to the first in view. False past the last one, or where there is none.
    pub fn step(&self, items: &[Item], back: bool, window: &mut Window, cx: &mut App) -> bool {
        let Some(by_ear) = self.by_ear.as_ref().filter(|_| !items.is_empty()) else {
            return false;
        };
        let last = items.len() - 1;
        let columns = columns(items.len(), window);
        let (top, offset) = (by_ear.top.get(), by_ear.scroll.offset());
        let at = self
            .focused(window)
            .and_then(|name| items.iter().position(|item| item.name() == name));
        let next = match (at, back) {
            (Some(at), true) => at.checked_sub(1),
            (Some(at), false) => Some(at + 1).filter(|at| *at <= last),
            (None, true) => Some(last),
            (None, false) => {
                let above = f32::from(-(top + offset.y)) / HIGH;
                Some((above.max(0.).ceil() as usize * columns).min(last))
            }
        };
        let Some(at) = next else {
            return false;
        };
        let start = top + px((at / columns) as f32 * HIGH);
        let lowest = CLEAR - start;
        let highest = window.viewport_size().height - CLEAR - px(HIGH) - start;
        let y = offset.y.min(highest).max(lowest).min(px(0.));
        by_ear.scroll.set_offset(point(offset.x, y));
        window.focus(&by_ear.button(&items[at], cx), cx);
        true
    }

    /// What a click on a piece does, here or not.
    pub fn open(shelf: &Entity<Shelf>, item: &Item, cx: &mut App) {
        shelf.update(cx, |shelf, cx| match item {
            Item::Row(row) => shelf.open(&row.place, cx),
            Item::Piece(piece) => shelf.play(&piece.id, cx),
        });
    }

    /// Nothing more is read of the pieces, until [`Pieces::read`].
    pub fn rest(&mut self, cx: &mut Context<Self>) {
        self.learning.update(cx, |learning, _| learning.rest());
    }

    /// Reads what was learned of the pieces asked for, again if it was: the page is shown, and it may
    /// have changed.
    pub fn read(&mut self, cx: &mut Context<Self>) {
        let shelf = self.shelf.read(cx);
        let Some(library) = shelf.library() else {
            return;
        };
        let piece = |id: &String| shelf.pieces.iter().find(|piece| piece.id == *id);
        let wanted = self.asked.iter().filter_map(piece);
        let wanted = wanted
            .map(|piece| Wanted::piece(library, piece, false))
            .collect();
        let store = shelf.store().cloned();
        self.learning
            .update(cx, |learning, cx| learning.show(wanted, store, cx));
    }

    /// Asks for the parts of a piece being drawn.
    fn ask(this: &Entity<Self>, id: &str, cx: &mut App) {
        let first = {
            let mut unread = this.read(cx).unread.borrow_mut();
            unread.push(id.to_owned());
            unread.len() == 1
        };
        if first {
            let this = this.downgrade();
            cx.defer(move |cx| {
                this.update(cx, |this, cx| {
                    let mut asked = this.unread.take();
                    asked.append(&mut this.asked);
                    asked.truncate(MOST);
                    this.asked = asked;
                    this.read(cx);
                })
                .ok();
            });
        }
    }

    /// What `item` says, and whether its parts are still to be asked for.
    fn said(&self, item: &Item, cx: &App) -> (Said, bool) {
        let shelf = self.shelf.read(cx);
        let id = item.piece();
        let stars = id.and_then(|id| shelf.glances.get(id));
        let stars = stars.map_or(0, |glance| glance.stars);
        let heard = self.by_ear.as_ref();
        match heard.and_then(|by_ear| by_ear.listening.read(cx).says(item)) {
            Some(Says::Doing(words)) => {
                let said = Said {
                    stars,
                    words: Some(words),
                    ..Said::default()
                };
                return (said, false);
            }
            Some(Says::Failed(why)) => {
                let words = match id {
                    Some(_) => "Cannot be heard",
                    None => "Did not arrive",
                };
                let said = Said {
                    stars,
                    words: Some(words.to_owned()),
                    failed: Some(why),
                    asked: true,
                };
                return (said, false);
            }
            None => {}
        }
        if let Item::Row(row) = item {
            let words = match shelf.fetch(&row.place) {
                Some(Fetch::Waiting) => Some("Waiting its turn"),
                Some(Fetch::Getting) => Some("Getting it…"),
                Some(Fetch::Failed(_)) => Some("Did not arrive"),
                None if matches!(row.stand, Stand::Changed(_)) => Some("A new version is ready"),
                None => None,
            };
            if let Some(words) = words {
                let said = Said {
                    stars,
                    words: Some(words.to_owned()),
                    failed: match shelf.fetch(&row.place) {
                        Some(Fetch::Failed(why)) => Some(why.clone()),
                        _ => None,
                    },
                    asked: false,
                };
                return (said, false);
            }
        }
        let Some(id) = id else {
            return (Said::default(), false);
        };
        let played = match item {
            Item::Piece(piece) => piece.last_played.is_some(),
            Item::Row(_) => shelf
                .pieces
                .iter()
                .any(|piece| piece.id == id && piece.last_played.is_some()),
        };
        let learning = self.learning.read(cx);
        let said = Said {
            stars,
            words: done(played, stars, learning.standing(id)),
            ..Said::default()
        };
        let known = learning.is_known(id) || self.asked.iter().any(|asked| asked == id);
        (said, played && stars == 0 && !known)
    }

    /// The list `id` of `items`.
    pub fn grid(
        this: &Entity<Self>,
        id: &'static str,
        items: Rc<Vec<Item>>,
        window: &Window,
        cx: &App,
    ) -> PieceGrid {
        let it = this.read(cx);
        let shelf = it.shelf.read(cx);
        let held = match it.focused(window) {
            Some(name) => items.iter().position(|item| item.name() == name),
            None => it.dialogs.read(cx).held(window, cx).and_then(|held| {
                items.iter().position(|item| match item {
                    Item::Row(row) => has_menu(row, shelf, &held),
                    Item::Piece(piece) => has_piece_menu(piece, &held),
                })
            }),
        };
        let columns = columns(items.len(), window);
        let placed = it.by_ear.as_ref();
        let placed = placed.map(|by_ear| (by_ear.top.clone(), by_ear.scroll.clone()));
        let (count, this) = (items.len(), this.clone());
        PieceGrid {
            id: id.into(),
            count,
            columns,
            held,
            placed,
            make: Box::new(move |at, window, cx| Self::cell(&this, &items[at], window, cx)),
        }
    }

    fn cell(this: &Entity<Self>, item: &Item, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        let p = palette(cx);
        let (said, unread) = this.read(cx).said(item, cx);
        if let Some(id) = item.piece().filter(|_| unread) {
            Self::ask(this, id, cx);
        }
        let dialogs = this.read(cx).dialogs.clone();
        let menu = match item {
            Item::Row(row) => PieceDialogs::row_menu(&dialogs, row, cx),
            Item::Piece(piece) => PieceDialogs::piece_menu(&dialogs, piece, cx),
        };
        let name = item.name();
        let part = |part: &str| ElementId::Name(format!("{name}-{part}").into());
        let title = div()
            .id(part("title"))
            .w_full()
            .medium()
            .truncate()
            .child(item.title().to_owned());
        let title = tipped_when_cut(title, item.title().to_owned(), window, cx);
        // Why it cannot be heard takes that line.
        let why = said.failed.clone().filter(|_| said.asked);
        let (whose_id, ink) = match why {
            Some(_) => (part("why"), p.fail),
            None => (part("whose"), p.mute),
        };
        let whose = why.or_else(|| item.whose()).map(|whose| {
            div()
                .id(whose_id)
                .aria_label(whose.clone())
                .w_full()
                .face(display::SMALL)
                .text_color(ink)
                .truncate()
                .child(whose)
                .test_support()
        });
        let listen = this.read(cx).by_ear.as_ref();
        let listen = listen.map(|by_ear| by_ear.draw(item, window, cx));
        let end = said.words.map(|words| {
            let label = match &said.failed {
                Some(why) => format!("{words}: {why}"),
                None => words.clone(),
            };
            let end = div()
                .id(part("done"))
                .aria_label(label)
                .flex_none()
                .flex()
                .flex_col()
                .items_end()
                .gap(space::XS)
                .face(display::SMALL)
                .text_color(if said.failed.is_some() {
                    p.fail
                } else {
                    p.mute
                })
                .whitespace_nowrap()
                .when(said.stars > 0, |end| {
                    let stars = star_icons(said.stars, cx);
                    end.child(div().flex().gap(px(5.)).children(stars))
                })
                .child(words);
            match said.failed {
                Some(why) => tipped(end, why, 20., window, cx).into_any_element(),
                None => end.test_support().into_any_element(),
            }
        });
        let tight = is_tight(window);
        // Its menu shows while it is open, or has the keyboard, wherever the pointer is.
        let open = menu.read(cx).is_open() || menu.focus_handle(cx).is_focused(window);
        let (clicked, chosen) = (this.clone(), item.clone());
        let pressed = menu.clone();
        let actions = part("actions");
        let cell = div()
            .id(ElementId::Name(name.clone().into()))
            .aria_label(item.title().to_owned())
            .size_full()
            .flex()
            .items_center()
            .gap(px(if tight { 10. } else { 16. }))
            .px(px(if tight { 16. } else { 22. }))
            .cursor_pointer()
            .children(listen)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(title)
                    .children(whose),
            )
            .children(end)
            .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                pressed.update(cx, |menu, cx| menu.open(window, cx));
            })
            .on_click(move |_, _, cx| {
                // At once, though the one chosen may be downloaded first.
                let by_ear = clicked.read(cx).by_ear.as_ref();
                if let Some(listening) = by_ear.map(|it| it.listening.clone()) {
                    listening.update(cx, |listening, cx| listening.stop(cx));
                }
                let shelf = clicked.read(cx).shelf.clone();
                Self::open(&shelf, &chosen, cx);
            });
        let cell = hoverable(cell, move |cell, hover| {
            let shown = if open { 1. } else { hover };
            let arrow = icon(Icon::Next).size(px(18.)).text_color(p.faint);
            let arrow = div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .opacity(1. - shown)
                .child(arrow);
            let menu = div()
                .id(actions)
                .absolute()
                .inset_0()
                .opacity(shown)
                // Its clicks are its own, not the piece's, which opens.
                .on_click(|_, _, cx| cx.stop_propagation())
                .child(menu);
            let end = div().relative().flex_none().size(px(28.)).mx(px(-5.));
            cell.bg(p.hover.opacity(hover))
                .child(end.child(arrow).child(menu))
        });
        div().id(part("cell")).child(cell)
    }
}

impl ByEar {
    fn button(&self, item: &Item, cx: &App) -> FocusHandle {
        let mut buttons = self.buttons.borrow_mut();
        let button = buttons.entry(item.name());
        button.or_insert_with(|| cx.focus_handle()).clone()
    }

    /// The button that plays `item`, or stops it.
    fn draw(&self, item: &Item, window: &Window, cx: &App) -> AnyElement {
        let p = palette(cx);
        let (name, focus) = (item.name(), self.button(item, cx));
        let on = self.listening.read(cx).is_on(item);
        let glyph = ElementId::Name(format!("{name}-listen-icon").into());
        let (button, label) = match on {
            true => (Button::round(glyph, Icon::Stopped, "Stop"), "Stop"),
            false => (Button::icon(glyph, Icon::Play, "Listen"), "Listen to"),
        };
        let ringed = focus.is_focused(window) && window.last_input_was_keyboard();
        let (listening, chosen) = (self.listening.clone(), item.clone());
        div()
            .id(ElementId::Name(format!("{name}-listen").into()))
            .aria_label(format!("{label} {}", item.title()))
            .track_focus(&focus)
            .flex_none()
            .size(px(36.))
            .mx(px(-4.))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .border_2()
            .border_color(p.focus_line.opacity(if ringed { 1. } else { 0. }))
            // Its click is its own, not the piece's, which opens.
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                listening.update(cx, |listening, cx| listening.toggle(&chosen, cx));
            })
            .child(button)
            .test_support()
            .into_any_element()
    }
}

type Make = Box<dyn Fn(usize, &mut Window, &mut App) -> Stateful<Div>>;

/// A card of pieces, side by side, that makes and draws only those in view.
pub struct PieceGrid {
    id: ElementId,
    count: usize,
    columns: usize,
    /// The one drawn out of view too: the one with the keyboard, which would lose it.
    held: Option<usize>,
    /// Where the page is told that the card starts, scrolled to its top.
    placed: Option<(Rc<Cell<Pixels>>, ScrollHandle)>,
    make: Make,
}

/// How many pieces are side by side.
fn columns(count: usize, window: &Window) -> usize {
    match window.viewport_size().width < ALONE || count == 1 {
        true => 1,
        false => 2,
    }
}

/// How many lines `count` pieces take.
fn lines(count: usize, columns: usize) -> usize {
    count.div_ceil(columns)
}

/// The pieces to draw when `top..bottom` is what shows of the card: those in it, a line more on each
/// side, and `held`.
fn drawn(count: usize, columns: usize, top: f32, bottom: f32, held: Option<usize>) -> Vec<usize> {
    let mut drawn = Vec::new();
    let high = lines(count, columns) as f32 * HIGH;
    if top < bottom && bottom > 0. && top < high {
        let first = (top.max(0.) / HIGH) as usize;
        let after = (bottom.min(high) / HIGH).ceil() as usize;
        drawn.extend(first.saturating_sub(1) * columns..((after + 1) * columns).min(count));
    }
    if let Some(held) = held.filter(|held| *held < count && !drawn.contains(held)) {
        drawn.push(held);
    }
    drawn
}

impl IntoElement for PieceGrid {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for PieceGrid {
    type RequestLayoutState = ();
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        // With its border.
        let high = lines(self.count, self.columns) as f32 * HIGH + 2.;
        style.size.height = px(high).into();
        style.flex_shrink = 0.;
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let p = palette(cx);
        if let Some((top, scroll)) = &self.placed {
            top.set(bounds.top() - scroll.offset().y);
        }
        // What the page shows; more, on the frames where GPUI keeps what is around it for the next
        // ones, which then only move it.
        let shown = window.content_mask().bounds;
        let (top, bottom) = (shown.top() - bounds.top(), shown.bottom() - bounds.top());
        let (count, columns) = (self.count, self.columns);
        let drawn = drawn(count, columns, top.into(), bottom.into(), self.held);
        if drawn.is_empty() {
            return None;
        }
        let wide = (bounds.size.width - px(2.)) / columns as f32;
        let cells: Vec<_> = drawn
            .into_iter()
            .map(|at| {
                let (line, column) = (at / columns, at % columns);
                // Alone on its line, it takes all of it.
                let whole = column == 0 && at + 1 == count;
                (self.make)(at, window, cx)
                    .absolute()
                    .top(px(line as f32 * HIGH))
                    .left(wide * column as f32)
                    .w(if whole { wide * columns as f32 } else { wide })
                    .h(px(HIGH))
                    .border_color(p.line)
                    .when(line > 0, |cell| cell.border_t_1())
                    .when(column > 0, |cell| cell.border_l_1())
            })
            .collect();
        let mut card = div()
            .id(self.id.clone())
            .relative()
            .w(bounds.size.width)
            .h(bounds.size.height)
            .rounded(px(18.))
            .overflow_hidden()
            .bg(surface(&p))
            .border_1()
            .border_color(p.line)
            .face(display::BODY)
            .text_color(p.text)
            .children(cells)
            .test_support()
            .into_any_element();
        let room = size(
            AvailableSpace::Definite(bounds.size.width),
            AvailableSpace::Definite(bounds.size.height),
        );
        card.prepaint_as_root(bounds.origin, room, window, cx);
        Some(card)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        card: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(card) = card {
            card.paint(window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{HIGH, done, drawn};
    use crate::learning::Standing;

    #[test]
    fn the_pieces_in_view_are_drawn_and_a_line_more_on_each_side() {
        let two = |top: f32, bottom: f32, held| drawn(101, 2, top * HIGH, bottom * HIGH, held);
        assert_eq!(two(0., 1., None), [0, 1, 2, 3]);
        assert_eq!(two(10., 11., None), [18, 19, 20, 21, 22, 23]);
        // The last line has one piece.
        assert_eq!(two(50., 90., None), [98, 99, 100]);
        // Out of view, before it and after it.
        assert!(two(-9., 0., None).is_empty());
        assert!(two(51., 60., None).is_empty());
        // The one held is drawn wherever it is, once.
        assert_eq!(two(0., 1., Some(60)), [0, 1, 2, 3, 60]);
        assert_eq!(two(0., 1., Some(1)), [0, 1, 2, 3]);
        assert_eq!(two(-9., 0., Some(60)), [60]);
        assert!(two(-9., 0., Some(101)).is_empty());
        assert_eq!(drawn(3, 1, 0., HIGH, None), [0, 1]);
    }

    #[test]
    fn what_was_done_of_a_piece_is_said_in_words() {
        let standing = |learnt| Standing {
            learnt,
            parts: 6,
            count: 24,
            hands: [true; 2],
            rows: Vec::new(),
            next: None,
            bars: None,
        };
        let said = |played, stars, standing: Option<Standing>| {
            done(played, stars, standing.as_ref()).unwrap_or_default()
        };
        assert_eq!(said(false, 0, None), "");
        assert_eq!(said(true, 0, None), "Just begun");
        assert_eq!(said(true, 0, Some(standing(0))), "Just begun");
        assert_eq!(said(true, 0, Some(standing(2))), "2 of 6 parts learned");
        assert_eq!(said(true, 1, None), "Whole piece, at half speed");
        assert_eq!(said(true, 2, None), "Whole piece, at 75 % speed");
        assert_eq!(said(true, 3, None), "Whole piece, at full speed");
    }
}
