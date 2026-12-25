//! "More pieces from the web": the lists the pieces come from (the repositories, `repositories.rs`),
//! and adding one, on the page itself: its address, what it holds, then a yes. Removing one asks what
//! becomes of its pieces. "See its pieces" opens the page of one: its pieces by level, keeping all of
//! them on this computer, and where they come from.
//!
//! The player reads "a list", never "a repository" (design §2).

use std::rc::Rc;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_design_system::{
    Button, Confirm, EmptyLine, Icon, RadioChoices, Type as _, follow_theme, palette, space,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::choice_bar::ChoiceBar;
use crate::display::{self, Air, Display as _, Heading, surface};
use crate::doc_page::OpenPiano;
use crate::icons;
use crate::meter;
use crate::notice::Notice;
use crate::piano_here;
use crate::piece_list::{Item, Pieces, is_tight};
use crate::pieces_page::{in_words, level_name};
use crate::repositories::{Found, Leaving, ListError, Repository};
use crate::repository::{AddressError, Entry, LEVELS};
use crate::shelf::{Row, Shelf, pieces};
use crate::shelf_view::{LEVEL_NAMES, ago, credit_line, facts, is_narrow, job_card, megabytes};
use crate::top_bar::TopBar;
use crate::web::{self, Cancel};

/// The pages ask to go back to the pieces.
pub struct Back;

/// The widest these pages get, their sides included, but in a large window.
const COLUMN: f32 = 860.;
const LARGE: f32 = 980.;

/// Which page is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
enum At {
    List,
    One(String),
}

/// What is known of the address typed.
#[derive(Default)]
struct Adding {
    /// The way to stop the check under way.
    checking: Option<Cancel>,
    error: Option<ListError>,
    /// What the address holds, to be said yes to.
    found: Option<Found>,
    /// The yes was given: the list is being kept.
    keeping: bool,
}

/// The dialog that removes one: which, what becomes of its pieces, whether it is open.
struct Removing {
    id: String,
    name: String,
    count: usize,
    leaving: Leaving,
    open: bool,
}

pub struct RepositoriesPage {
    shelf: Entity<Shelf>,
    pieces: Entity<Pieces>,
    at: At,
    /// The level shown of a list, by its place in its bar.
    tab: usize,
    address: Entity<InputState>,
    adding: Adding,
    removing: Option<Removing>,
    /// Where the page shown is scrolled to: it is found there again after a piece's page.
    scroll: ScrollHandle,
    focus: FocusHandle,
    _watch: [Subscription; 3],
}

impl EventEmitter<Back> for RepositoriesPage {}
impl EventEmitter<OpenPiano> for RepositoriesPage {}

const LEAVINGS: [Leaving; 3] = [Leaving::All, Leaving::Progress, Leaving::Nothing];

/// The levels of a list that have a piece, then none for its pieces without one.
fn levels_of(source: &Repository) -> Vec<Option<u8>> {
    let has = |level: Option<u8>| source.entries().iter().any(|entry| entry.level == level);
    (1..=LEVELS)
        .map(Some)
        .chain([None])
        .filter(|level| has(*level))
        .collect()
}

/// The words of its licences, when they are few.
fn licences(source: &[Entry]) -> String {
    let mut all: Vec<&str> = Vec::new();
    for entry in source {
        if !all.contains(&entry.licence.as_str()) {
            all.push(&entry.licence);
        }
    }
    match all.as_slice() {
        [one] => (*one).to_owned(),
        [one, two] => format!("{one}; {two}"),
        all => format!("{} licences, told with each piece", all.len()),
    }
}

/// What the removal of a list does.
pub const REMOVAL: &str = "This list leaves Gamme. You can add it again by its address.";

/// What becomes of the `count` pieces downloaded from a list that is removed: the choice, and what it means.
pub fn leaving_words(leaving: Leaving, count: usize) -> (String, &'static str) {
    match (leaving, count) {
        (Leaving::All, 1) => (
            "Keep its downloaded piece".to_owned(),
            "It stays on this computer, with its stars and progress.",
        ),
        (Leaving::All, count) => (
            format!("Keep its {count} downloaded pieces"),
            "They stay on this computer, with their stars and progress.",
        ),
        (Leaving::Progress, 1) => (
            "Remove the piece, keep its progress".to_owned(),
            "Its stars come back if you download it again.",
        ),
        (Leaving::Progress, _) => (
            "Remove the pieces, keep their progress".to_owned(),
            "Their stars come back if you download them again.",
        ),
        // Short: the kit does not wrap it in a narrow window.
        (Leaving::Nothing, 1) => (
            "Remove the piece and its progress".to_owned(),
            "Stars, best scores and practice are lost for good.",
        ),
        (Leaving::Nothing, _) => (
            "Remove the pieces and their progress".to_owned(),
            "Stars, best scores and practice are lost for good.",
        ),
    }
}

/// Why an address was not added, in the words of the page.
pub fn why(error: &ListError) -> String {
    match error {
        ListError::Address(AddressError::Empty) => "Paste the address of a list first.".to_owned(),
        ListError::Address(AddressError::NotAnAddress) => {
            "This is not the address of a list of pieces.".to_owned()
        }
        ListError::Already => "You already have this list.".to_owned(),
        ListError::TooMany => {
            "You have as many lists as Gamme can keep. Remove one first.".to_owned()
        }
        ListError::Disk(why) => format!("The list could not be kept ({why})."),
        error => error.to_string(),
    }
}

/// What the page of the lists says of one, under its name.
fn line_of(source: &Repository) -> String {
    let count = pieces(source.entries().len());
    if source.own() {
        let levels = levels_of(source).into_iter().flatten().count();
        return match (source.list.is_some(), levels) {
            (false, _) => "Its pieces are not known yet. Comes with Gamme.".to_owned(),
            (true, 0) => format!("{count}. Comes with Gamme."),
            (true, 1) => format!("{count}, one level. Comes with Gamme."),
            (true, levels) => format!(
                "{count}, {} levels. Comes with Gamme.",
                in_words(levels).to_lowercase()
            ),
        };
    }
    let from = source.address.short();
    match &source.list {
        None => format!("From {from}. Its pieces are not known yet."),
        // Its address is its name.
        Some(_) if source.takes_gammes_name() => {
            format!("{count}. Shown by its address: it takes Gamme’s name. Not checked by Gamme.")
        }
        Some(_) => format!("{count}, from {from}. Not checked by Gamme."),
    }
}

impl RepositoriesPage {
    pub fn new(shelf: Entity<Shelf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("Paste its address here");
            follow_theme(&mut field, cx);
            field
        });
        let typed =
            cx.subscribe_in(
                &address,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::PressEnter { .. } => this.check(cx),
                    InputEvent::Change => this.forget(cx),
                    _ => {}
                },
            );
        let watch = cx.observe(&shelf, |this, shelf, cx| {
            // The page of a list that is no longer there is that of the lists.
            if let At::One(id) = &this.at
                && shelf.read(cx).source(id).is_none()
            {
                this.at = At::List;
            }
            cx.notify();
        });
        let pieces = cx.new(|cx| Pieces::new(shelf.clone(), cx));
        let learned = cx.observe(&pieces, |_, _, cx| cx.notify());
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            shelf,
            pieces,
            at: At::List,
            tab: 0,
            address,
            adding: Adding::default(),
            removing: None,
            scroll: ScrollHandle::new(),
            focus,
            _watch: [typed, watch, learned],
        }
    }

    /// The page is shown again as it was left, with the keyboard.
    pub fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pieces.update(cx, |pieces, cx| pieces.read(cx));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn show(&mut self, id: &str, cx: &mut Context<Self>) {
        self.at = At::One(id.to_owned());
        self.tab = 0;
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        self.pieces.update(cx, |pieces, cx| pieces.rest(cx));
        match self.at {
            At::List => {
                self.forget(cx);
                cx.emit(Back);
            }
            At::One(_) => {
                self.at = At::List;
                self.scroll.set_offset(Point::default());
                cx.notify();
            }
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        // A dialog takes its own Escape before this.
        if event.keystroke.key == "escape" {
            self.back(cx);
        }
    }

    /// The address changed: what was said of the one before goes, its check too.
    fn forget(&mut self, cx: &mut Context<Self>) {
        // Said yes to, it is being kept, whatever is typed.
        if self.adding.keeping {
            return;
        }
        if let Some(cancel) = self.adding.checking.take() {
            cancel.cancel();
        }
        self.adding = Adding::default();
        cx.notify();
    }

    /// Reads what the address typed holds, off the main thread.
    fn check(&mut self, cx: &mut Context<Self>) {
        if self.adding.checking.is_some() || self.adding.keeping {
            return;
        }
        let Some(repositories) = self.shelf.read(cx).checker() else {
            return;
        };
        let typed = self.address.read(cx).value().to_string();
        let cancel = Cancel::default();
        self.adding = Adding {
            checking: Some(cancel.clone()),
            ..Adding::default()
        };
        cx.notify();
        cx.spawn(async move |this, cx| {
            let asked = cancel.clone();
            let found = web::apart(cx.background_executor().clone(), move || {
                repositories.check(&typed, &asked)
            })
            .await;
            this.update(cx, |this, cx| {
                // Another address was typed meanwhile, and maybe looked at.
                if cancel.cancelled() {
                    return;
                }
                this.adding.checking = None;
                match found {
                    Ok(found) => this.adding.found = Some(found),
                    Err(error) => this.adding.error = Some(error),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(found) = self.adding.found.clone().filter(|_| !self.adding.keeping) else {
            return;
        };
        self.adding.keeping = true;
        let typed = self.address.read(cx).value();
        cx.notify();
        let (this, window) = (cx.entity().downgrade(), window.window_handle());
        self.shelf.update(cx, |shelf, cx| {
            shelf.add(
                found,
                move |added, cx| {
                    this.update(cx, |this, cx| {
                        this.adding = Adding {
                            // Back to the address, with why.
                            error: added.as_ref().err().cloned(),
                            ..Adding::default()
                        };
                        cx.notify();
                        let address = this.address.clone();
                        if added.is_ok() {
                            cx.defer(move |cx| {
                                window
                                    .update(cx, |_, window, cx| {
                                        address.update(cx, |field, cx| {
                                            // Another may have been typed meanwhile.
                                            if field.value() == typed {
                                                field.set_value("", window, cx);
                                            }
                                        });
                                    })
                                    .ok();
                            });
                        }
                    })
                    .ok();
                },
                cx,
            );
        });
    }

    fn ask_removal(&mut self, id: &str, cx: &mut Context<Self>) {
        let shelf = self.shelf.read(cx);
        if let Some(source) = shelf.source(id) {
            self.removing = Some(Removing {
                id: id.to_owned(),
                name: source.name().to_owned(),
                count: shelf.downloaded(id),
                leaving: Leaving::default(),
                open: true,
            });
            cx.notify();
        }
    }

    fn close_removal(&mut self, cx: &mut Context<Self>) {
        if let Some(removing) = &mut self.removing {
            removing.open = false;
            cx.notify();
        }
    }

    fn remove_asked(&mut self, cx: &mut Context<Self>) {
        if let Some(removing) = self.removing.as_ref().filter(|asked| asked.open) {
            let (id, leaving) = (removing.id.clone(), removing.leaving);
            self.shelf
                .update(cx, |shelf, cx| shelf.remove_source(&id, leaving, cx));
        }
        self.close_removal(cx);
    }

    /// A button that reads a list again.
    fn read_again(&self, source: &Repository, words: &'static str, cx: &App) -> Button {
        let (shelf, id) = (self.shelf.clone(), source.id.clone());
        let reading = shelf.read(cx).is_reading(&id);
        let words = if reading { "Looking…" } else { words };
        Button::quiet(named(&source.id, "read"), words)
            .disabled(reading)
            .on_click(move |_, _, cx| {
                shelf.update(cx, |shelf, cx| shelf.read_list(&id, true, cx));
            })
    }

    fn remove_button(&self, source: &Repository, cx: &mut Context<Self>) -> Button {
        let id = source.id.clone();
        Button::quiet(named(&source.id, "remove"), "Remove")
            .on_click(cx.listener(move |this, _, _, cx| this.ask_removal(&id, cx)))
    }

    /// The lists there are.
    fn lists(&self, now: u64, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = palette(cx);
        let sources = self.shelf.read(cx).sources.clone();
        let rows: Vec<_> = sources
            .iter()
            .enumerate()
            .map(|(at, source)| {
                let failed = source.failed_at.map(|at| {
                    let then = match source.list.is_some() {
                        true => " What it held before is still used.",
                        false => "",
                    };
                    let words = format!("It did not answer {}.{then}", ago(now, at));
                    div().text_color(p.fail).child(words)
                });
                let name = match source.own() {
                    true => "Gamme’s pieces".to_owned(),
                    false => source.name().to_owned(),
                };
                let end = div().flex_none().flex().items_center().gap(px(6.));
                let end = match source.own() {
                    true => {
                        let words = match source.failed_at {
                            Some(_) => "Try again",
                            None => "Look for new pieces",
                        };
                        end.child(self.read_again(source, words, cx))
                            .child(div().text_color(p.mute).child("Always here"))
                    }
                    false => {
                        let id = source.id.clone();
                        let see = Button::quiet(named(&source.id, "see"), "See its pieces")
                            .on_click(cx.listener(move |this, _, _, cx| this.show(&id, cx)));
                        end.child(see).child(self.remove_button(source, cx))
                    }
                };
                div()
                    .id(ElementId::Name(format!("repository-{}", source.id).into()))
                    .aria_label(name.clone())
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(20.))
                    .px(px(22.))
                    .py(space::LG)
                    .border_color(p.line)
                    .when(at > 0, |row| row.border_t_1())
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(220.))
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(div().medium().child(name))
                            .child(
                                div()
                                    .face(display::SMALL)
                                    .text_color(p.mute)
                                    .child(line_of(source))
                                    .children(failed),
                            ),
                    )
                    .child(end)
                    .test_support()
            })
            .collect();
        div()
            .id("repositories-list")
            .w_full()
            .rounded(px(18.))
            .bg(surface(&p))
            .border_1()
            .border_color(p.line)
            .face(display::BODY)
            .text_color(p.text)
            .children(rows)
            .test_support()
    }

    /// The address of another list, and what it holds.
    fn adding(&self, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let Adding {
            checking,
            error,
            found,
            keeping,
        } = &self.adding;
        let checking = checking.is_some();
        let input = div()
            .id("adding-address")
            .flex_1()
            .min_w(px(220.))
            .h(px(40.))
            .px(px(14.))
            .rounded(px(10.))
            .bg(p.field)
            .border_1()
            .border_color(p.line2)
            .flex()
            .items_center()
            .face(display::BODY)
            .text_color(p.text)
            .child(Input::new(&self.address))
            .test_support();
        let words = if checking { "Looking…" } else { "Look at it" };
        // The main thing to do, until there is a yes to give.
        let look = match found {
            Some(_) => Button::secondary("adding-check", words),
            None => Button::primary("adding-check", words),
        };
        let look = look
            .disabled(checking || *keeping)
            .on_click(cx.listener(|this, _, _, cx| this.check(cx)));
        let under = if let Some(found) = found {
            let from = found.address.short();
            let add = Button::primary("adding-add", "Add these pieces")
                .disabled(*keeping)
                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx)));
            Notice::new(
                "adding-found",
                icons::BOOK,
                format!("{}: {}", found.name(), pieces(found.list.pieces.len())),
                format!(
                    "From {from}. Gamme has not checked them. Only scores are taken from it, never \
                     a program."
                ),
            )
            .action(add)
            .into_any_element()
        } else if let Some(error) = error {
            let said = why(error);
            let publisher = error.for_publisher();
            let publisher = publisher.map(|why| format!("For who publishes it: {why}."));
            div()
                .id("adding-error")
                .aria_label(said.clone())
                .face(display::BODY)
                .child(div().text_color(p.fail).child(said))
                .children(publisher.map(|why| div().text_color(p.mute).child(why)))
                .child(div().text_color(p.mute).child("Nothing was added."))
                .test_support()
                .into_any_element()
        } else {
            div()
                .face(display::BODY)
                .text_color(p.mute)
                .child(match checking {
                    true => "Reading what it holds…",
                    false => "You see what it holds before anything is added.",
                })
                .into_any_element()
        };
        section("Add a list", cx)
            .child(
                div()
                    .w_full()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(10.))
                    .child(input)
                    .child(look),
            )
            .child(div().w_full().mt(px(14.)).child(under))
    }

    /// The page of the lists.
    fn list(&self, now: u64, cx: &mut Context<Self>) -> Div {
        let job = job_card(&self.shelf, cx).map(|job| div().w_full().mt(px(28.)).child(job));
        let lists = self.lists(now, cx);
        div()
            .w_full()
            .child(Heading::new(
                "repositories-title",
                "More pieces from the web",
                "Other people publish lists of pieces. Add one by its address, and its pieces join \
                 yours.",
            ))
            .children(job)
            .child(div().w_full().mt(px(28.)).child(lists))
            .child(self.adding(cx))
    }

    /// The page of a list.
    fn one(&self, source: &Repository, window: &Window, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let id = source.id.clone();
        let list = source.list.as_ref();
        let line = match list.and_then(|list| list.description.clone()) {
            Some(description) => description,
            None => line_of(source),
        };
        let shelf = self.shelf.read(cx);
        let (_, all) = shelf.count(&id);
        let wanted = shelf.wanted(&id);
        let busy = shelf.job.as_ref().is_some_and(|job| job.running);
        let keep = (wanted > 0 && !busy).then(|| {
            let words = match (wanted == all, list) {
                (true, Some(list)) => {
                    let weight = megabytes(list.bytes());
                    format!("Keep all {all} for offline ({weight})")
                }
                (_, _) if wanted == 1 => "Keep the last one for offline".to_owned(),
                _ => format!("Keep the other {wanted} for offline"),
            };
            let (shelf, id) = (self.shelf.clone(), id.clone());
            Button::secondary("repository-download", words)
                .leading(icons::DOWNLOAD)
                .on_click(move |_, _, cx| {
                    shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
                })
        });
        let actions = div()
            .w_full()
            .mt(space::LG)
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(10.))
            .children(keep)
            .child(self.read_again(source, "Look for new pieces", cx))
            .when(!source.own(), |row| {
                row.child(self.remove_button(source, cx))
            });

        let levels = levels_of(source);
        let content = if levels.is_empty() {
            EmptyLine::new(
                "repository-empty",
                icons::MUSIC,
                "Its pieces are not known yet: look for new pieces, above.",
            )
            .into_any_element()
        } else {
            let tight = is_tight(window);
            let tab = self.tab.min(levels.len() - 1);
            let this = cx.entity().downgrade();
            let choose = move |at: usize, _: &mut Window, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.tab = at;
                    cx.notify();
                })
                .ok();
            };
            let mut bar =
                ChoiceBar::new("repository-levels", "The level", tab, choose).tight(tight);
            for level in &levels {
                bar = match level {
                    Some(level) => bar.choice(
                        format!("repository-level-{level}"),
                        level_name(usize::from(*level) - 1, tight),
                    ),
                    None => bar.choice("repository-level-none", "No level"),
                };
            }
            let asks = match levels[tab] {
                Some(level) => LEVEL_NAMES[usize::from(level) - 1].1,
                None => "The list gives them no level.",
            };
            let rows = self.shelf.read(cx).rows().iter();
            let rows = rows.filter(|row| row.place.0 == id && row.level == levels[tab]);
            // Their page says whose they are.
            let items = rows.map(|row| {
                Item::Row(Row {
                    from: None,
                    ..row.clone()
                })
            });
            let items = Rc::new(items.collect());
            div()
                .w_full()
                .child(bar)
                .child(
                    div()
                        .mt(px(14.))
                        .mb(space::LG)
                        .face(display::BODY)
                        .text_color(p.mute)
                        .child(asks),
                )
                .child(Pieces::grid(
                    &self.pieces,
                    "repository-list",
                    items,
                    window,
                    cx,
                ))
                .into_any_element()
        };

        let mut lines = Vec::new();
        if !source.own() {
            lines.push(("Address", source.address.as_str().to_owned()));
            lines.push((
                "Checked by",
                "Whoever publishes it. Gamme has not checked these pieces.".to_owned(),
            ));
        }
        if !source.entries().is_empty() {
            lines.push(("Licence", licences(source.entries())));
        }
        let credit = list.and_then(|list| list.credit.as_ref());
        let origin = section("Where they come from", cx)
            .child(facts("repository-origin", &lines, cx))
            .children(credit.map(|credit| {
                div()
                    .mt(space::MD)
                    .child(credit_line("repository-credit", credit, cx))
            }));
        let job = job_card(&self.shelf, cx).map(|job| div().w_full().mt(space::XL).child(job));
        div()
            .w_full()
            .child(Heading::new(
                "repository-title",
                source.name().to_owned(),
                line,
            ))
            .child(actions)
            .children(job)
            .child(div().w_full().mt(space::XL).child(content))
            .child(origin)
    }

    fn removal(&self, cx: &mut Context<Self>) -> Confirm {
        let (name, count, leaving, open) = match &self.removing {
            Some(it) => (it.name.as_str(), it.count, it.leaving, it.open),
            None => ("", 0, Leaving::default(), false),
        };
        let action = match leaving {
            _ if count == 0 => "Remove this list".to_owned(),
            Leaving::All => "Remove this list".to_owned(),
            Leaving::Progress => format!("Remove it and {}", pieces(count)),
            Leaving::Nothing => format!("Remove it, {} and progress", pieces(count)),
        };
        let this = cx.entity().downgrade();
        let choose = this.clone();
        let (keep, kept) = leaving_words(Leaving::All, count);
        let (remove, removed) = leaving_words(Leaving::Progress, count);
        let (lose, lost) = leaving_words(Leaving::Nothing, count);
        let choices = RadioChoices::new("removal-choice", "What becomes of its pieces")
            .choice("keep", keep, kept)
            .choice("pieces", remove, removed)
            .choice("all", lose, lost)
            .chosen(
                LEAVINGS
                    .iter()
                    .position(|it| *it == leaving)
                    .unwrap_or_default(),
            )
            .on_choose(move |index, _, cx| {
                choose
                    .update(cx, |this, cx| {
                        if let Some(removing) = &mut this.removing {
                            removing.leaving = LEAVINGS[index];
                            cx.notify();
                        }
                    })
                    .ok();
            });
        let cancel = this.clone();
        let confirm = Confirm::new("remove-repository", format!("Remove “{name}”?"))
            .sentence(REMOVAL)
            .action(action)
            .open(open)
            .on_confirm(move |_, cx| {
                this.update(cx, |this, cx| this.remove_asked(cx)).ok();
            })
            .on_cancel(move |_, cx| {
                cancel.update(cx, |this, cx| this.close_removal(cx)).ok();
            });
        match count {
            0 => confirm,
            _ => confirm.child(choices),
        }
    }
}

/// A part of what is shown of the list `id`.
fn named(id: &str, part: &str) -> ElementId {
    ElementId::Name(format!("repository-{id}-{part}").into())
}

/// A section of a page, under its title.
fn section(title: &'static str, cx: &App) -> Div {
    div().w_full().mt(px(34.)).child(
        div()
            .mb(px(14.))
            .face(display::SECTION)
            .semibold()
            .text_color(palette(cx).text)
            .child(title),
    )
}

impl Render for RepositoriesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = meter::page("the pages of the lists");
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let source = match &self.at {
            At::List => None,
            At::One(id) => self.shelf.read(cx).source(id).cloned(),
        };
        let (scroll, back, to, page) = match &source {
            Some(source) => (
                "repository-page",
                "repository-back",
                "More pieces",
                self.one(source, window, cx),
            ),
            None => (
                "repositories-page",
                "repositories-back",
                "Pieces",
                self.list(now, cx),
            ),
        };
        let back = Button::quiet(back, to)
            .leading(Icon::Previous)
            .tooltip("Go back (Escape)")
            .on_click(cx.listener(|this, _, _, cx| this.back(cx)));
        let this = cx.entity().downgrade();
        let to_piano = move |_: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.pieces.update(cx, |pieces, cx| pieces.rest(cx));
                cx.emit(OpenPiano);
            })
            .ok();
        };
        let chip = piano_here::chip(is_narrow(window), to_piano, cx);
        let bar = TopBar::default().back(back).children(chip);
        let removal = self.removal(cx);
        let dialogs = self.pieces.read(cx).dialogs.clone();
        // The pieces of a list have the room they have on their own page.
        let air = Air::of(window);
        let column = match &source {
            Some(_) => air.column(),
            None => px(air.pick([COLUMN, COLUMN, COLUMN, LARGE])),
        };
        div()
            .id(scroll)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .bg(palette(cx).bg)
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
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
                            .w(column)
                            .max_w_full()
                            .px(space::XXL)
                            .pt(space::MD)
                            .pb(px(64.))
                            .child(page),
                    ),
            )
            .child(removal)
            .child(dialogs)
            .children(drawn)
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use gpui_design_system::{Identity, Theme};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, ElementId, Entity, ScrollDelta, ScrollWheelEvent, TestAppContext,
        VisualTestContext, point, px, size,
    };

    use super::{At, RepositoriesPage, line_of, named, why};
    use crate::repositories::testing::{ADDRESS, Apart, World, score, until};
    use crate::repositories::{Leaving, OWN};
    use crate::shelf::{Play, Shelf};
    use crate::shelf_view::{PieceDialogs, id_of};
    use crate::theme;
    use crate::web::Cancel;

    /// The sizes of a window: normal, low, small, narrow.
    const SIZES: [(f32, f32); 4] = [(1_100., 700.), (1_100., 560.), (900., 560.), (480., 760.)];

    /// Turns the wheel over the page, down when `by` is negative.
    fn turn(by: f32, cx: &mut VisualTestContext) {
        cx.simulate_event(ScrollWheelEvent {
            position: point(px(200.), px(300.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(by))),
            ..Default::default()
        });
        cx.run_until_parked();
    }

    fn has(id: impl Into<ElementId>, cx: &mut VisualTestContext) -> bool {
        cx.run_until_parked();
        cx.update(|window, _| window.try_find(id).is_some())
    }

    fn click(id: impl Into<ElementId>, cx: &mut VisualTestContext) {
        cx.update(|window, cx| window.click(id, cx));
        cx.run_until_parked();
    }

    /// Scrolls from the top of the page to its end with the wheel, then clicks `id`, which is there.
    fn click_last(id: &ElementId, (width, height): (f32, f32), cx: &mut VisualTestContext) {
        cx.simulate_resize(size(px(width), px(height)));
        cx.run_until_parked();
        let mut seen = |by: f32| {
            turn(by, cx);
            cx.update(|window, _| {
                let row = window.try_find(id.clone());
                row.is_some_and(|row| row.bounds().bottom() <= px(height))
            })
        };
        assert!(!seen(100_000.), "in view at first");
        assert!(seen(-100_000.), "{width} by {height}");
        click(id.clone(), cx);
    }

    fn page<'a>(
        world: &World,
        cx: &'a mut TestAppContext,
    ) -> (Entity<RepositoriesPage>, &'a mut VisualTestContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        world.publish(OWN, &[("1", &score("1")), ("2", &score("2"))]);
        let (library, store) = (world.library().clone(), world.store().clone());
        let repositories = world.repositories.clone();
        let shelf = cx.new(|cx| Shelf::with(Some(library), Some(repositories), Some(store), cx));
        let (page, cx) = cx.add_window_view(|window, cx| RepositoriesPage::new(shelf, window, cx));
        cx.simulate_resize(size(px(1_100.), px(1_400.)));
        cx.run_until_parked();
        (page, cx)
    }

    /// Types an address, and looks at it.
    fn look_at(page: &Entity<RepositoriesPage>, typed: &str, cx: &mut VisualTestContext) {
        page.update_in(cx, |page, window, cx| {
            page.address.update(cx, |field, cx| {
                field.set_value(typed.to_owned(), window, cx)
            });
        });
        click("adding-check", cx);
    }

    #[gpui_kit::test]
    fn a_list_is_added_by_its_address_once_seen(cx: &mut TestAppContext) {
        let world = World::new();
        world.publish(ADDRESS, &[("e", &score("e"))]);
        let (page, cx) = page(&world, cx);
        look_at(&page, ADDRESS, cx);
        assert!(has("adding-found", cx));
        page.read_with(cx, |page, cx| {
            assert_eq!(page.adding.found.as_ref().unwrap().list.pieces.len(), 1);
            assert_eq!(page.shelf.read(cx).sources.len(), 1, "not before the yes");
        });
        assert_eq!(world.repositories.list().len(), 1);
        click("adding-add", cx);
        assert!(!has("adding-found", cx));
        let added = page.read_with(cx, |page, cx| {
            assert_eq!(page.at, At::List);
            assert_eq!(page.address.read(cx).value().to_string(), "");
            page.shelf.read(cx).sources[1].clone()
        });
        assert_eq!(world.repositories.list().len(), 2);
        assert_eq!(
            line_of(&added),
            "1 piece, from example.org/etudes. Not checked by Gamme."
        );
        // Its pieces, a click away.
        click(named(&added.id, "see"), cx);
        assert!(has("repository-list", cx));
        assert!(has("repository-download", cx));
    }

    #[gpui_kit::test]
    fn gammes_own_list_is_looked_at_again_when_asked(cx: &mut TestAppContext) {
        let world = World::new();
        let (page, cx) = page(&world, cx);
        let own = page.read_with(cx, |page, cx| page.shelf.read(cx).sources[0].id.clone());
        let look = named(&own, "read");
        assert!(has(look.clone(), cx), "nothing asks for it");
        let scores = ["1", "2", "3"].map(|key| (key, score(key)));
        let pieces = scores
            .each_ref()
            .map(|(key, bytes)| (*key, bytes.as_slice()));
        world.publish(OWN, &pieces);
        click(look, cx);
        page.read_with(cx, |page, cx| {
            assert_eq!(page.shelf.read(cx).rows().len(), 3);
        });
    }

    #[gpui_kit::test]
    fn an_address_typed_while_another_is_added_stays(cx: &mut TestAppContext) {
        let world = World::new();
        world.publish(ADDRESS, &[("e", &score("e"))]);
        let (page, cx) = page(&world, cx);
        look_at(&page, ADDRESS, cx);
        let next = "https://example.org/next/";
        page.update_in(cx, |page, window, cx| {
            page.add(window, cx);
            page.address
                .update(cx, |field, cx| field.set_value(next, window, cx));
        });
        cx.run_until_parked();
        page.read_with(cx, |page, cx| {
            assert_eq!(page.shelf.read(cx).sources.len(), 2);
            assert_eq!(page.address.read(cx).value().to_string(), next);
        });
    }

    #[gpui_kit::test]
    fn a_wrong_address_is_refused_and_says_why(cx: &mut TestAppContext) {
        let world = World::new();
        world.give(
            "https://example.org/broken/pieces-1.json",
            Ok(b"<html>".to_vec()),
        );
        world.publish(ADDRESS, &[("e", &score("e"))]);
        world.add();
        let (page, cx) = page(&world, cx);
        let refused = [
            ("", "Paste the address"),
            ("http://example.org/", "https://"),
            ("https://127.0.0.1/", "private network"),
            ("https://nowhere.example.org/", "does not answer"),
            ("https://example.org/broken/", "not with a list of pieces"),
            (ADDRESS, "already have this list"),
        ];
        for (typed, said) in refused {
            look_at(&page, typed, cx);
            assert!(has("adding-error", cx), "{typed}");
            assert!(!has("adding-add", cx), "{typed}");
            page.read_with(cx, |page, cx| {
                let error = why(page.adding.error.as_ref().unwrap());
                assert!(error.contains(said), "{typed}: {error}");
                assert!(!error.contains("repositor"), "{error}");
                assert_eq!(page.shelf.read(cx).sources.len(), 2);
            });
        }
        assert_eq!(world.repositories.list().len(), 2);
    }

    #[gpui_kit::test]
    fn another_address_forgets_what_was_said_of_the_one_before(cx: &mut TestAppContext) {
        let world = World::new();
        world.publish(ADDRESS, &[("e", &score("e"))]);
        let (page, cx) = page(&world, cx);
        // Changed while it is looked at.
        page.update_in(cx, |page, window, cx| {
            page.address
                .update(cx, |field, cx| field.set_value(ADDRESS, window, cx));
            page.check(cx);
            page.forget(cx);
        });
        cx.run_until_parked();
        page.read_with(cx, |page, _| {
            assert!(page.adding.found.is_none());
            assert!(page.adding.error.is_none());
        });
        // Then once it was.
        look_at(&page, ADDRESS, cx);
        assert!(has("adding-found", cx));
        page.update_in(cx, |page, window, cx| {
            page.address.update(cx, |field, cx| field.focus(window, cx));
        });
        cx.simulate_input("x");
        assert!(!has("adding-found", cx));
    }

    #[gpui_kit::test]
    fn a_slow_address_keeps_nothing_else_waiting_until_it_is_added(cx: &mut TestAppContext) {
        use std::sync::atomic::Ordering::Relaxed;

        let _apart = Apart::new(cx);
        let mut world = World::new();
        world.publish(ADDRESS, &[("e", &score("e"))]);
        world.publish(OWN, &[("1", &score("1")), ("2", &score("2"))]);
        // Read already: only the address typed is waited for.
        let own = world.repositories.list().remove(0);
        let own = world.repositories.refresh(&own, &Cancel::default());
        let own = own.unwrap().id;
        let slow = world.slow_down();
        let (page, cx) = page(&world, cx);
        look_at(&page, ADDRESS, cx);
        until(cx, |_| slow.waiting.load(Relaxed) == 1);
        assert!(!slow.held.load(Relaxed), "the window waited for it");

        // The library is read again, and another list shown.
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("mine")).unwrap();
        world.library().import(&file).unwrap();
        page.update(cx, |page, cx| {
            page.shelf.update(cx, |shelf, cx| shelf.refresh(cx));
            page.show(&own, cx);
        });
        cx.run_until_parked();
        page.read_with(cx, |page, cx| {
            assert_eq!(page.shelf.read(cx).pieces.len(), 1);
            assert!(page.adding.checking.is_some());
        });
        assert!(has("repository-download", cx));
        assert!(!slow.held.load(Relaxed), "they waited for the address");

        click("repository-back", cx);
        slow.answer();
        until(cx, |cx| {
            page.read_with(cx, |page, _| page.adding.found.is_some())
        });
        click("adding-add", cx);
        page.read_with(cx, |page, cx| {
            assert_eq!(page.shelf.read(cx).sources.len(), 2);
        });
    }

    #[gpui_kit::test]
    fn the_last_control_of_a_long_page_is_scrolled_to_and_clicked(cx: &mut TestAppContext) {
        let world = World::new();
        for index in 0..20 {
            let address = format!("https://example.org/{index}/");
            world.publish(&address, &[("e", &score("e"))]);
            let found = world.repositories.check(&address, &Cancel::default());
            world.repositories.add(&found.unwrap()).unwrap();
        }
        let (page, cx) = page(&world, cx);
        for size in SIZES {
            click_last(&"adding-check".into(), size, cx);
            assert!(has("adding-error", cx), "{size:?}");
            page.update(cx, |page, cx| page.forget(cx));
        }
        // The last list of them too.
        let last = page.read_with(cx, |page, cx| {
            page.shelf.read(cx).sources.last().unwrap().id.clone()
        });
        for size in SIZES {
            click_last(&named(&last, "see"), size, cx);
            page.read_with(cx, |page, _| assert_eq!(page.at, At::One(last.clone())));
            page.update(cx, |page, cx| page.back(cx));
            cx.run_until_parked();
        }
    }

    /// The page of a list of `count` pieces of one level, its id, and those of their rows.
    fn long<'a>(
        world: &World,
        count: usize,
        cx: &'a mut TestAppContext,
    ) -> (
        Entity<RepositoriesPage>,
        Vec<ElementId>,
        &'a mut VisualTestContext,
    ) {
        let keys: Vec<_> = (0..count).map(|index| index.to_string()).collect();
        let scores: Vec<_> = keys.iter().map(|key| score(key)).collect();
        let pieces: Vec<_> = keys
            .iter()
            .zip(&scores)
            .map(|(key, bytes)| (key.as_str(), bytes.as_slice()))
            .collect();
        world.publish(ADDRESS, &pieces);
        let repository = world.add();
        let (page, cx) = page(world, cx);
        page.update(cx, |page, cx| page.show(&repository.id, cx));
        cx.run_until_parked();
        let row = |key| {
            let place = (repository.id.clone(), key);
            ElementId::Name(format!("row-{}", id_of(&place)).into())
        };
        (page, keys.into_iter().map(row).collect(), cx)
    }

    #[gpui_kit::test]
    fn the_last_piece_of_a_long_list_is_scrolled_to_and_played(cx: &mut TestAppContext) {
        let world = World::new();
        let (page, rows, cx) = long(&world, 1_000, cx);
        let played = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let heard = played.clone();
        let shelf = page.read_with(cx, |page, _| page.shelf.clone());
        cx.update(|_, cx| {
            cx.subscribe(&shelf, move |_, Play(piece), _| {
                heard.borrow_mut().push(piece.title.clone());
            })
            .detach();
        });
        for size in SIZES {
            click_last(&rows[999], size, cx);
            assert_eq!(played.borrow_mut().pop().as_deref(), Some("Study 999"));
        }
    }

    #[gpui_kit::test]
    fn a_list_of_a_thousand_pieces_draws_those_in_view_alone(cx: &mut TestAppContext) {
        let world = World::new();
        let (_, rows, cx) = long(&world, 1_000, cx);
        cx.simulate_resize(size(px(1_100.), px(700.)));
        for by in [0., -20_000., -100_000.] {
            turn(by, cx);
            let drawn = cx.update(|window, _| {
                let drawn = rows.iter().filter_map(|id| window.try_find(id.clone()));
                drawn.count()
            });
            // GPUI may keep two windows of rows around the one in view, to scroll through them.
            assert!((1..150).contains(&drawn), "{drawn} drawn after {by}");
        }
    }

    #[gpui_kit::test]
    fn the_piece_with_the_keyboard_keeps_it_out_of_view(cx: &mut TestAppContext) {
        let world = World::new();
        let (page, rows, cx) = long(&world, 300, cx);
        cx.simulate_resize(size(px(1_100.), px(700.)));
        let menu = page.update(cx, |page, cx| {
            let mut there = page.shelf.read(cx).rows().iter();
            let row = there.find(|row| row.from.is_some()).unwrap().clone();
            let dialogs = page.pieces.read(cx).dialogs.clone();
            PieceDialogs::row_menu(&dialogs, &row, cx)
        });
        menu.update_in(cx, |menu, window, cx| menu.open(window, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        assert!(!menu.read_with(cx, |menu, _| menu.is_open()));
        turn(-100_000., cx);
        assert!(has(rows[0].clone(), cx), "the keyboard's row is gone");
        menu.update_in(cx, |menu, window, cx| menu.open(window, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        assert!(
            !menu.read_with(cx, |menu, _| menu.is_open()),
            "the key did not reach it"
        );

        // The keyboard elsewhere, it is a row as the others.
        page.update_in(cx, |page, window, cx| window.focus(&page.focus, cx));
        assert!(!has(rows[0].clone(), cx));
    }

    #[gpui_kit::test]
    fn removing_a_list_keeps_its_pieces_unless_another_choice_is_made(cx: &mut TestAppContext) {
        let world = World::new();
        world.publish(ADDRESS, &[("e", &score("e"))]);
        let repository = world.add();
        world.all(&repository);
        let (page, cx) = page(&world, cx);
        click(named(&repository.id, "remove"), cx);
        page.read_with(cx, |page, _| {
            let removing = page.removing.as_ref().unwrap();
            assert_eq!((removing.count, removing.leaving), (1, Leaving::All));
        });
        assert_eq!(world.repositories.list().len(), 2, "not before the yes");
        click("remove-repository-action", cx);
        page.read_with(cx, |page, cx| {
            let shelf = page.shelf.read(cx);
            assert_eq!((shelf.sources.len(), shelf.pieces.len()), (1, 1));
        });
    }
}
