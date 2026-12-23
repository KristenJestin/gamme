//! What the pieces of the shelf (`shelf.rs`) look like, on the home screen and on a repository's
//! page: their rows, here or not, with what is under way for each; their "⋯" menus; the two
//! dialogs these open, about a piece and to remove one; and the card of a whole repository's
//! download.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui_design_system::{
    Button, Card, Confirm, Icon, ListRow, Menu, Modal, Type as _, icon, palette, space,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::icons;
use crate::library::Piece;
use crate::long_card::Room;
use crate::progress::Glance;
use crate::progress_bar::ProgressBar;
use crate::repository::is_gammes;
use crate::run_end::star_icons;
use crate::shelf::{Fetch, Place, Row, Shelf, Stand, pieces};
use crate::tally::grouped;

/// Under this width a row has no room beside its title: what stood there goes under it.
const NARROW: Pixels = px(640.);

pub fn is_narrow(window: &Window) -> bool {
    window.viewport_size().width < NARROW
}

/// The names of the levels (`docs/pdmx.md`, section 3), and what each asks.
pub const LEVEL_NAMES: [(&str, &str); 5] = [
    ("First pieces", "One note per hand, small moves, slow."),
    ("Beginner", "Both hands moving, short chords, first jumps."),
    ("Lower intermediate", "Longer pieces, faster runs, octaves."),
    (
        "Upper intermediate",
        "Chords and jumps together, harder keys.",
    ),
    ("Advanced", "Speed, wide chords and jumps at once."),
];

/// When a piece was played, in the words of a list: "just now", "5 min ago", "3 h ago", "2 d ago".
pub fn ago(now: u64, then: u64) -> String {
    let seconds = now.saturating_sub(then);
    match seconds {
        0..=59 => "just now".to_owned(),
        60..=3_599 => format!("{} min ago", seconds / 60),
        3_600..=86_399 => format!("{} h ago", seconds / 3_600),
        _ => format!("{} d ago", seconds / 86_400),
    }
}

pub fn megabytes(bytes: u64) -> String {
    format!("{:.1} MB", (bytes as f64 / 1e6).max(0.1))
}

/// How many of `rows` are here, and the stars they have, when there is one and the window is not
/// `narrow`.
pub fn summary<'a>(rows: impl Iterator<Item = &'a Row>, shelf: &Shelf, narrow: bool) -> String {
    let (mut here, mut all, mut stars) = (0, 0, 0);
    for row in rows {
        all += 1;
        if let Some(id) = row.stand.piece() {
            here += 1;
            stars += shelf
                .glances
                .get(id)
                .map_or(0, |glance| glance.stars.into());
        }
    }
    if narrow {
        return format!("{here} of {all}");
    }
    let downloaded = format!("{here} of {all} downloaded");
    match stars {
        0 => downloaded,
        stars => format!("{downloaded} \u{b7} {stars} of {} stars", all * 3),
    }
}

fn named(text: String) -> ElementId {
    ElementId::Name(text.into())
}

/// A piece's name in the ids of its rows: its repository's id, and its own there.
pub fn id_of((repository, key): &Place) -> String {
    format!("{repository}-{key}")
}

/// The name of a row's menu, and what tells it from the row's others: its entries are given once, so
/// another standing, or another piece, is another menu.
fn menu_key(name: &str, stand: Option<&Stand>, piece: Option<&str>) -> String {
    let stand = match stand {
        Some(Stand::Missing) => "missing",
        Some(Stand::Changed(_)) => "changed",
        _ => "here",
    };
    format!("{name}-{stand}-{}", piece.unwrap_or_default())
}

fn row_name(row: &Row) -> String {
    format!("row-{}", id_of(&row.place))
}

/// What a dialog says of a piece.
#[derive(Clone, Default)]
struct About {
    title: String,
    composer: Option<String>,
    lines: Vec<(&'static str, String)>,
    credit: Option<String>,
}

/// The piece whose removal is asked.
#[derive(Clone)]
struct Removal {
    id: String,
    title: String,
    downloaded: bool,
    /// Whether it can be downloaded again.
    offered: bool,
}

/// The menus of the rows, which keep their state while the rows stay, and the dialogs they open.
/// A screen draws it last, once.
pub struct PieceDialogs {
    shelf: Entity<Shelf>,
    /// Not written through the entity: a row asks for its menu while the page is laid out, and an
    /// entity written then has GPUI paint the page whole again at each step of a scroll.
    menus: RefCell<HashMap<String, Entity<Menu>>>,
    /// Each dialog keeps what it says while it fades away.
    about: (About, bool),
    removal: (Option<Removal>, bool),
}

impl PieceDialogs {
    pub fn new(shelf: Entity<Shelf>, _: &mut Context<Self>) -> Self {
        Self {
            shelf,
            menus: RefCell::default(),
            about: Default::default(),
            removal: (None, false),
        }
    }

    /// The menu of a piece of the library.
    pub fn piece_menu(this: &Entity<Self>, piece: &Piece, cx: &mut App) -> Entity<Menu> {
        Self::menu(this, piece_name(piece), None, Some(piece.id.clone()), cx)
    }

    /// The menu of a row of a level; it changes with where the piece stands.
    pub fn row_menu(this: &Entity<Self>, row: &Row, cx: &mut App) -> Entity<Menu> {
        let here = row.stand.piece().map(str::to_owned);
        let place = Some((row.place.clone(), row.stand.clone()));
        Self::menu(this, row_name(row), place, here, cx)
    }

    /// The key of the menu that is open or has the keyboard, if one does: its row stays drawn when
    /// it leaves the screen, or the keys would go nowhere.
    pub fn held(&self, window: &Window, cx: &App) -> Option<String> {
        let held = |menu: &Entity<Menu>| {
            let menu = menu.read(cx);
            menu.is_open() || menu.focus_handle(cx).is_focused(window)
        };
        let menus = self.menus.borrow();
        let (key, _) = menus.iter().find(|(_, menu)| held(menu))?;
        Some(key.clone())
    }

    fn menu(
        this: &Entity<Self>,
        name: String,
        row: Option<(Place, Stand)>,
        piece: Option<String>,
        cx: &mut App,
    ) -> Entity<Menu> {
        let stand = row.as_ref().map(|(_, stand)| stand);
        let key = menu_key(&name, stand, piece.as_deref());
        if let Some(menu) = this.read(cx).menus.borrow().get(&key) {
            return menu.clone();
        }
        let (dialogs, this) = (this, this.downgrade());
        let menu = cx.new(|cx| {
            let mut menu = Menu::new(named(format!("{name}-more")), "Actions of this piece", cx);
            if let Some((place, stand)) = row.clone()
                && !matches!(stand, Stand::Here(_))
            {
                let this = this.clone();
                let label = match stand {
                    Stand::Changed(_) => "Get the new file",
                    _ => "Download",
                };
                let id = named(format!("{name}-download"));
                menu = menu.entry(id, label, Some(icons::DOWNLOAD), move |_, cx| {
                    this.update(cx, |this, cx| {
                        this.shelf
                            .update(cx, |shelf, cx| shelf.download(&place, false, cx));
                    })
                    .ok();
                });
            }
            let about = {
                let (this, piece) = (this.clone(), piece.clone());
                let place = row.map(|(place, _)| place);
                move |_: &mut Window, cx: &mut App| {
                    this.update(cx, |this, cx| {
                        this.show_about(place.as_ref(), piece.as_deref(), cx);
                    })
                    .ok();
                }
            };
            menu = menu.entry(
                named(format!("{name}-about")),
                "About this piece…",
                Some(Icon::Text),
                about,
            );
            if let Some(piece) = piece {
                menu = menu.danger(
                    named(format!("{name}-remove")),
                    "Remove…",
                    move |_, cx| {
                        this.update(cx, |this, cx| this.ask_removal(&piece, cx))
                            .ok();
                    },
                );
            }
            menu
        });
        let menus = &dialogs.read(cx).menus;
        menus.borrow_mut().insert(key, menu.clone());
        menu
    }

    /// Says where a piece comes from: what was kept with it, else what its list says.
    fn show_about(&mut self, place: Option<&Place>, piece: Option<&str>, cx: &mut Context<Self>) {
        let shelf = self.shelf.read(cx);
        let piece = piece.and_then(|id| shelf.pieces.iter().find(|piece| piece.id == id));
        let level = |level: Option<u8>| match level {
            Some(level) => {
                let (name, _) = LEVEL_NAMES[usize::from(level.clamp(1, 5)) - 1];
                format!("{level}, {}", name.to_lowercase())
            }
            None => "None".to_owned(),
        };
        let about = match (piece, place) {
            (Some(piece), _) if piece.source.is_some() => {
                let source = piece.source.clone().expect("just looked at");
                let gone = shelf.source(&source.repository).is_none();
                // One kept under Gamme's name before that name was refused does not say it either.
                let name = match shelf.source(&source.repository) {
                    Some(now) => now.name().to_owned(),
                    None if is_gammes(&source.repository_name) => "Not Gamme's own".to_owned(),
                    None => source.repository_name,
                };
                About {
                    title: piece.title.clone(),
                    composer: piece.composer.clone(),
                    lines: vec![
                        ("Level", level(source.level)),
                        (
                            "Repository",
                            if gone {
                                format!("{name}, removed since")
                            } else {
                                name
                            },
                        ),
                        ("Source", source.origin),
                        ("Licence", source.licence),
                    ],
                    credit: source.credit,
                }
            }
            (Some(piece), _) => About {
                title: piece.title.clone(),
                composer: piece.composer.clone(),
                lines: vec![
                    ("Source", "Imported from a file of yours".to_owned()),
                    ("Level", "None: only a repository gives one".to_owned()),
                ],
                credit: None,
            },
            (None, Some((repository, key))) => {
                let Some(source) = shelf.source(repository) else {
                    return;
                };
                let Some(entry) = source.entries().iter().find(|entry| &entry.key == key) else {
                    return;
                };
                About {
                    title: entry.title.clone(),
                    composer: entry.composer.clone(),
                    lines: vec![
                        ("Level", level(entry.level)),
                        ("Repository", source.name().to_owned()),
                        ("Source", entry.source.clone()),
                        ("Licence", entry.licence.clone()),
                    ],
                    credit: source.list.as_ref().and_then(|list| list.credit.clone()),
                }
            }
            (None, None) => return,
        };
        self.about = (about, true);
        cx.notify();
    }

    fn ask_removal(&mut self, id: &str, cx: &mut Context<Self>) {
        let shelf = self.shelf.read(cx);
        if let Some(piece) = shelf.pieces.iter().find(|piece| piece.id == id) {
            let removal = Removal {
                id: piece.id.clone(),
                title: piece.title.clone(),
                downloaded: piece.source.is_some(),
                offered: shelf.offered(piece),
            };
            self.removal = (Some(removal), true);
            cx.notify();
        }
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.about.1 = false;
        self.removal.1 = false;
        cx.notify();
    }

    fn remove_asked(&mut self, cx: &mut Context<Self>) {
        if let (Some(removal), true) = &self.removal {
            let id = removal.id.clone();
            self.shelf
                .update(cx, |shelf, cx| shelf.remove_piece(&id, cx));
        }
        self.close(cx);
    }
}

impl Render for PieceDialogs {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let close = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| this.close(cx)).ok();
        };
        let (about, open) = &self.about;
        let mut dialog = Modal::new("about-piece", about.title.clone())
            .cancel_label("Close")
            .takes_focus()
            .open(*open)
            .on_close(close.clone())
            .child(facts("about-piece", &about.lines, cx));
        if let Some(composer) = &about.composer {
            dialog = dialog.sentence(composer.clone());
        }
        if let Some(credit) = &about.credit {
            dialog = dialog.child(credit_line("about-piece-credit", credit, cx));
        }

        let (removal, open) = &self.removal;
        let (question, sentence) = match removal {
            Some(Removal {
                title,
                downloaded,
                offered,
                ..
            }) => (
                format!("Remove “{title}”?"),
                match (downloaded, offered) {
                    (true, true) => {
                        "Its file leaves this computer. Its stars and progress are kept, and it \
                         can be downloaded again."
                    }
                    (true, false) => {
                        "Its file leaves this computer, and it cannot be downloaded again: its \
                         repository was removed, or no longer has it. Its stars and progress are \
                         kept."
                    }
                    (false, _) => {
                        "The piece leaves your library, with its copy of the file. The file you \
                         imported it from is not touched."
                    }
                },
            ),
            None => (String::new(), ""),
        };
        let this = cx.entity().downgrade();
        let confirm = Confirm::new("remove-piece", question)
            .sentence(sentence)
            .action("Remove piece")
            .open(*open)
            .on_confirm(move |_, cx| {
                this.update(cx, |this, cx| this.remove_asked(cx)).ok();
            })
            .on_cancel(close);
        div().absolute().child(dialog).child(confirm)
    }
}

/// Facts, one a line: what each is, then its value, whole.
pub fn facts(id: &'static str, lines: &[(&'static str, String)], cx: &App) -> impl IntoElement {
    let p = palette(cx);
    div()
        .flex()
        .flex_col()
        .gap(space::SM)
        .ui_text()
        .text_size(px(13.))
        .children(lines.iter().map(|(what, value)| {
            div()
                .id(named(format!("{id}-{}", what.to_lowercase())))
                .aria_label(SharedString::from(format!("{what}: {value}")))
                .flex()
                .gap(space::MD)
                .child(
                    div()
                        .flex_none()
                        .w(px(92.))
                        .text_color(p.faint)
                        .child(*what),
                )
                .child(div().flex_1().min_w_0().child(value.clone()))
                .test_support()
        }))
}

/// The `https` addresses in a text, without the punctuation that follows them.
fn addresses(text: &str) -> Vec<std::ops::Range<usize>> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(at) = text[from..].find("https://") {
        let start = from + at;
        let rest = &text[start..];
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let address = rest[..end].trim_end_matches(['.', ',', ';', ':', ')', '”', '"', '\'']);
        found.push(start..start + address.len());
        from = start + end;
    }
    found
}

/// Whom the pieces are owed to, its addresses opened by a click.
pub fn credit_line(id: &'static str, credit: &str, cx: &App) -> impl IntoElement {
    let p = palette(cx);
    let found = addresses(credit);
    let link = HighlightStyle {
        color: Some(p.text),
        underline: Some(UnderlineStyle {
            thickness: px(1.),
            color: Some(p.line2),
            wavy: false,
        }),
        ..Default::default()
    };
    let links: Vec<_> = found
        .iter()
        .map(|range| credit[range.clone()].to_owned())
        .collect();
    let marks: Vec<_> = found.iter().map(|range| (range.clone(), link)).collect();
    let text = StyledText::new(credit.to_owned()).with_highlights(marks);
    div()
        .id(id)
        .aria_label(SharedString::from(credit.to_owned()))
        .pl(space::MD)
        .border_l_2()
        .border_color(p.line2)
        .ui_text()
        .text_size(px(12.5))
        .text_color(p.mute)
        .child(
            InteractiveText::new(named(format!("{id}-text")), text)
                .on_click(found, move |index, _, cx| cx.open_url(&links[index])),
        )
        .test_support()
}

/// The inside of a card that says something and offers what to do about it; the buttons go under
/// the words when there is no room beside them.
pub fn notice(
    id: &'static str,
    glyph: Option<Icon>,
    title: impl Into<SharedString>,
    words: String,
    actions: Vec<Button>,
    cx: &App,
) -> impl IntoElement {
    let p = palette(cx);
    let title = title.into();
    div()
        .id(id)
        .aria_label(title.clone())
        .p(space::LG)
        .flex()
        .flex_wrap()
        .items_center()
        .gap(space::MD)
        .children(glyph.map(|glyph| icon(glyph).text_color(p.fail)))
        .child(
            div()
                .flex_1()
                .min_w(px(220.))
                .flex()
                .flex_col()
                .gap(space::XS)
                .child(div().font_weight(FontWeight::MEDIUM).child(title))
                .child(div().text_size(px(13.)).text_color(p.mute).child(words)),
        )
        .child(div().flex_none().flex().gap(space::SM).children(actions))
        .test_support()
}

/// How far the download of a whole repository is, or what it did not bring; none without one.
pub fn job_card(shelf: &Entity<Shelf>, cx: &App) -> Option<Card> {
    let it = shelf.read(cx);
    let job = it.job.as_ref()?;
    let act = |act: fn(&mut Shelf, &mut Context<Shelf>)| {
        let shelf = shelf.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| shelf.update(cx, act)
    };
    if job.running {
        let stopping = job.stopping();
        let stop = Button::secondary("job-stop", if stopping { "Stopping…" } else { "Stop" })
            .disabled(stopping)
            .on_click(act(Shelf::stop));
        // Gamme's own go without saying.
        let own = it.source(&job.repository).is_some_and(|it| it.own());
        let title = match own {
            true => format!("Downloading {}", pieces(job.total)),
            false => format!("Downloading {} from {}", pieces(job.total), job.name),
        };
        let done = job.arrived + job.failed.len();
        let share = done as f32 / job.total.max(1) as f32;
        let words = format!(
            "{} of {} downloaded. You can go on playing.",
            job.arrived, job.total
        );
        let bar = ProgressBar::new("job-bar", title.clone(), share);
        return Some(
            Card::new()
                .child(notice("job", None, title, words, vec![stop], cx))
                .child(div().px(space::LG).pb(space::LG).child(bar)),
        );
    }
    let (here, all) = it.count(&job.repository);
    let mut words = job
        .failed
        .iter()
        .take(3)
        .cloned()
        .collect::<Vec<_>>()
        .join("; ");
    if job.failed.len() > 3 {
        words = format!("{words}; and {} more", job.failed.len() - 3);
    }
    words.push('.');
    if here > 0 {
        words = format!("{words} {here} of {all} are here and work.");
    }
    let later = Button::quiet("job-dismiss", "Not now").on_click(act(Shelf::dismiss));
    let again = Button::primary("job-again", "Try again").on_click(act(Shelf::retry));
    Some(Card::new().child(notice(
        "job-failed",
        Some(Icon::Warning),
        format!("{} did not arrive", pieces(job.failed.len())),
        words,
        vec![later, again],
        cx,
    )))
}

/// The end of a row that was played: its stars.
fn stars(id: &str, glance: Glance, cx: &App) -> Option<AnyElement> {
    glance.played.then(|| {
        div()
            .id(named(format!("{id}-stars")))
            .aria_label(format!("{} of 3 stars", glance.stars))
            // Too high on purpose, to see the tests of a row's height fail; taken out next.
            .h(px(60.))
            .flex()
            .gap(space::XS)
            .children(star_icons(glance.stars, cx))
            .into_any_element()
    })
}

/// What a piece here says of its runs: its best score, and when it was played (`whole`), or the
/// first of the two alone.
fn played(piece: &Piece, glance: Glance, now: u64, whole: bool) -> String {
    let when = match piece.last_played {
        Some(at) => format!("played {}", ago(now, at)),
        None => "not played yet".to_owned(),
    };
    match glance.top {
        Some((speed, score)) if whole => {
            format!("best {} at {speed} % \u{b7} {when}", grouped(score))
        }
        Some((speed, score)) => format!("best {} at {speed} %", grouped(score)),
        None => when,
    }
}

/// The words under a title: whose it is, then `more` when the row is narrow.
fn under(who: Option<String>, more: Option<String>) -> Option<String> {
    match (who, more) {
        (Some(who), Some(more)) => Some(format!("{who} \u{b7} {more}")),
        (who, more) => who.or(more),
    }
}

/// Whether `held` ([`PieceDialogs::held`]) is the menu of this piece of the library.
pub fn has_piece_menu(piece: &Piece, held: &str) -> bool {
    menu_key(&piece_name(piece), None, Some(&piece.id)) == held
}

fn piece_name(piece: &Piece) -> String {
    format!("piece-{}", piece.id)
}

/// Whose a piece of the library is. One with no composer says what its kind gives, which MIDI has
/// less of.
fn whose(piece: &Piece) -> Option<&str> {
    match (&piece.composer, piece.kind.engraved()) {
        (Some(composer), _) => Some(composer),
        (None, false) => Some("Falling notes only, no score"),
        (None, true) => None,
    }
}

/// What makes a [`piece_row`] higher than another, for a [`LongCard`](crate::long_card::LongCard):
/// the line under its title.
pub fn piece_row_kind(piece: &Piece, narrow: bool) -> u8 {
    u8::from(narrow || whose(piece).is_some())
}

/// A piece of the library, on the home screen's first list. `shelf` and `room` are as
/// [`level_row`]'s; its height follows [`piece_row_kind`] alone.
pub fn piece_row(
    piece: &Piece,
    shelf: &Entity<Shelf>,
    room: Room,
    now: u64,
    narrow: bool,
    cx: &App,
) -> ListRow {
    let glances = &shelf.read(cx).glances;
    let glance = glances.get(&piece.id).copied().unwrap_or_default();
    let who = whose(piece).map(str::to_owned);
    let (shelf, played_id) = (shelf.clone(), piece.id.clone());
    let id = piece_name(piece);
    let said = played(piece, glance, now, !narrow);
    ListRow::new(named(id.clone()), piece.title.clone())
        .leading(icon(icons::MUSIC).text_color(palette(cx).faint))
        .when(!narrow, |row| {
            row.tag(piece.kind.label()).meta(said.clone())
        })
        .when_some(under(who, narrow.then_some(said)), |row, line| {
            row.line(line)
        })
        .when_some(stars(&id, glance, cx), |row, stars| row.trailing(stars))
        .decorate(move |row| room.keep(row))
        .on_click(move |_, _, cx| {
            shelf.update(cx, |shelf, cx| shelf.play(&played_id, cx));
        })
}

/// Whether `held` ([`PieceDialogs::held`]) is the menu of this row.
pub fn has_menu(row: &Row, held: &str) -> bool {
    menu_key(&row_name(row), Some(&row.stand), row.stand.piece()) == held
}

/// What makes a [`level_row`] higher than another, for a [`LongCard`](crate::long_card::LongCard):
/// the line under its title, and the tag beside it.
pub fn level_row_kind(row: &Row, shelf: &Shelf, narrow: bool) -> u8 {
    let here = row.stand.piece().is_some();
    let said = here || shelf.fetch(&row.place).is_some();
    let line = row.composer.is_some() || row.from.is_some() || (narrow && said);
    u8::from(line) + 2 * u8::from(here && !narrow)
}

/// A piece of a repository, here or not. `shelf` is the entity its button acts on, `room` the one it
/// keeps in a long card. Its height follows [`level_row_kind`] alone.
pub fn level_row(
    row: &Row,
    shelf: &Entity<Shelf>,
    room: Room,
    now: u64,
    narrow: bool,
    cx: &App,
) -> ListRow {
    let p = palette(cx);
    let it = shelf.read(cx);
    let id = row_name(row);
    let piece = row
        .stand
        .piece()
        .and_then(|id| it.pieces.iter().find(|piece| piece.id == id));
    let who = match (&row.composer, &row.from) {
        (Some(composer), Some(from)) => Some(format!("{composer} \u{b7} {from}")),
        (composer, from) => composer.clone().or(from.clone()),
    };
    let fetch = it.fetch(&row.place);
    let glance = piece
        .and_then(|piece| it.glances.get(&piece.id).copied())
        .unwrap_or_default();
    let said = match (fetch, piece) {
        (Some(Fetch::Waiting), _) => Some("waiting".to_owned()),
        (Some(Fetch::Getting), _) => Some("downloading…".to_owned()),
        (Some(Fetch::Failed(_)), _) => Some("did not arrive".to_owned()),
        (None, Some(_)) if matches!(row.stand, Stand::Changed(_)) => Some("new file".to_owned()),
        (None, Some(piece)) => Some(played(piece, glance, now, !narrow)),
        (None, None) => None,
    };
    // What the row does besides opening its piece.
    let button = match fetch {
        Some(Fetch::Getting) if it.stoppable(&row.place) => {
            Some((Icon::Close, "Stop this download".to_owned(), true))
        }
        Some(Fetch::Getting | Fetch::Waiting) => None,
        Some(Fetch::Failed(why)) => Some((Icon::Restart, format!("Try again: {why}"), false)),
        None => match row.stand {
            Stand::Missing => Some((icons::DOWNLOAD, "Download".to_owned(), false)),
            Stand::Changed(_) => Some((icons::DOWNLOAD, "Get the new file".to_owned(), false)),
            Stand::Here(_) => None,
        },
    };
    let trailing = match button {
        Some((glyph, tip, stop)) => {
            let (shelf, place) = (shelf.clone(), row.place.clone());
            let button =
                Button::icon(named(format!("{id}-get")), glyph, tip).on_click(move |_, _, cx| {
                    shelf.update(cx, |shelf, cx| match stop {
                        true => shelf.stop_one(&place, cx),
                        false => shelf.download(&place, false, cx),
                    });
                });
            Some(
                div()
                    .id(named(format!("{id}-button")))
                    // The button's clicks are its own, not the row's, which plays.
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(button)
                    .into_any_element(),
            )
        }
        None => stars(&id, glance, cx),
    };
    let (open, place) = (shelf.clone(), row.place.clone());
    let missing = row.stand == Stand::Missing;
    ListRow::new(named(id), row.title.clone())
        .leading(icon(icons::MUSIC).text_color(p.faint))
        .when_some(piece.filter(|_| !narrow), |row, piece| {
            row.tag(piece.kind.label())
        })
        .when_some(said.clone().filter(|_| !narrow), |row, said| row.meta(said))
        .when_some(under(who, said.filter(|_| narrow)), |row, line| {
            row.line(line)
        })
        .when_some(trailing, |row, trailing| row.trailing(trailing))
        // Not here: its title is fainter than those that are.
        .decorate(move |row| room.keep(row).when(missing, |row| row.text_color(p.mute)))
        .on_click(move |_, _, cx| {
            open.update(cx, |shelf, cx| shelf.open(&place, cx));
        })
}

#[cfg(test)]
mod tests {
    use gpui_design_system::{Identity, Theme};
    use gpui_kit::{AppContext as _, TestAppContext};

    use super::{PieceDialogs, addresses, ago};
    use crate::library::Source;
    use crate::repositories::testing::{ADDRESS, World, score};
    use crate::repositories::{Leaving, OWN};
    use crate::shelf::{Shelf, Stand};
    use crate::theme;

    #[gpui_kit::test]
    fn the_menu_of_a_row_is_about_the_piece_the_row_is_now(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let world = World::new();
        world.publish(OWN, &[("1", &score("1"))]);
        let (library, store) = (world.library().clone(), world.store().clone());
        let repositories = world.repositories.clone();
        let shelf = cx.new(|cx| Shelf::with(Some(library), Some(repositories), Some(store), cx));
        cx.run_until_parked();
        let mut row = shelf.read_with(cx, |shelf, _| shelf.rows()[0].clone());
        let dialogs = cx.new(|cx| PieceDialogs::new(shelf, cx));
        let mut menu = |id: &str| {
            row.stand = Stand::Here(id.to_owned());
            cx.update(|cx| PieceDialogs::row_menu(&dialogs, &row, cx))
        };
        // The same file, imported, then removed and downloaded: another piece.
        let imported = menu("imported");
        assert!(imported == menu("imported"));
        assert!(imported != menu("downloaded"));
    }

    #[gpui_kit::test]
    fn a_piece_kept_under_gammes_name_before_does_not_say_it(cx: &mut TestAppContext) {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("1"))]);
        let repository = world.add();
        world.all(&repository);
        let piece = world.library().list().remove(0);
        let source = Source {
            repository_name: "Gamme".to_owned(),
            ..piece.source.clone().unwrap()
        };
        world
            .library()
            .describe(&piece.id, &piece.title, None, source)
            .unwrap();
        let mut said = Vec::new();
        for removed in [false, true] {
            if removed {
                world
                    .repositories
                    .remove(&repository, Leaving::All)
                    .unwrap();
            }
            let (library, store) = (world.library().clone(), world.store().clone());
            let repositories = world.repositories.clone();
            let shelf =
                cx.new(|cx| Shelf::with(Some(library), Some(repositories), Some(store), cx));
            cx.run_until_parked();
            let dialogs = cx.new(|cx| PieceDialogs::new(shelf, cx));
            dialogs.update(cx, |dialogs, cx| {
                dialogs.show_about(None, Some(&piece.id), cx);
                said.push(dialogs.about.0.lines[1].1.clone());
            });
        }
        assert_eq!(said[0], repository.name());
        assert_eq!(said[1], "Not Gamme's own, removed since");
    }

    #[test]
    fn a_time_is_said_in_the_biggest_unit_it_fills() {
        assert_eq!(ago(1_000, 1_000), "just now");
        assert_eq!(ago(1_059, 1_000), "just now");
        assert_eq!(ago(1_060, 1_000), "1 min ago");
        assert_eq!(ago(1_000 + 3_599, 1_000), "59 min ago");
        assert_eq!(ago(1_000 + 3_600, 1_000), "1 h ago");
        assert_eq!(ago(1_000 + 86_400 * 3, 1_000), "3 d ago");
        // A clock set back is not a time to come.
        assert_eq!(ago(10, 1_000), "just now");
    }

    #[test]
    fn the_addresses_of_a_credit_are_found_without_their_punctuation() {
        let credit = "From A (https://example.org/a), then https://example.org/b?x=1. No http://c";
        let found: Vec<_> = addresses(credit)
            .into_iter()
            .map(|range| &credit[range])
            .collect();
        assert_eq!(
            found,
            ["https://example.org/a", "https://example.org/b?x=1"]
        );
        assert!(addresses("Written by A. Writer").is_empty());
    }
}
