//! The repositories' pages: their list, with the dialogs that add one (its address, what it holds,
//! then a yes) and remove one (what becomes of its pieces), and the page of each: where it comes
//! from, its pieces by level, and the download of all of them.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui_design_system::{
    Button, Confirm, EmptyLine, Field, Icon, ListCard, ListRow, Menu, Modal, PageHeader,
    RadioChoices, Section, Tabs, Type as _, follow_theme, icon, palette, space,
};
use gpui_kit::base::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::icons;
use crate::long_card::LongCard;
use crate::meter;
use crate::repositories::{Found, Leaving, ListError, Repository};
use crate::repository::LEVELS;
use crate::shelf::{Row, Shelf, pieces};
use crate::shelf_view::{
    LEVEL_NAMES, PieceDialogs, ago, credit_line, facts, has_menu, is_narrow, job_card, level_row,
    level_row_kind, megabytes, summary,
};
use crate::web::{self, Cancel};

/// The pages ask to go back to the pieces.
pub struct Back;

/// Which page is shown.
#[derive(Clone, Debug, PartialEq, Eq)]
enum At {
    List,
    One(String),
}

/// The dialog that adds a repository.
#[derive(Default)]
struct Adding {
    open: bool,
    /// The way to stop the check under way.
    checking: Option<Cancel>,
    error: Option<ListError>,
    /// What the address holds, to be said yes to. It stays while the dialog fades away.
    found: Option<Found>,
    /// The yes was given: the repository is being kept.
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
    dialogs: Entity<PieceDialogs>,
    at: At,
    /// The level shown of a repository, by its place in its tabs.
    tab: usize,
    menus: HashMap<String, Entity<Menu>>,
    address: Entity<InputState>,
    adding: Adding,
    removing: Option<Removing>,
    focus: FocusHandle,
    _watch: [Subscription; 2],
}

impl EventEmitter<Back> for RepositoriesPage {}

const LEAVINGS: [Leaving; 3] = [Leaving::All, Leaving::Progress, Leaving::Nothing];

/// The tabs of a repository's page: its levels that have a piece, then the pieces with none.
fn tabs_of(source: &Repository) -> Vec<Option<u8>> {
    let has = |level: Option<u8>| source.entries().iter().any(|entry| entry.level == level);
    (1..=LEVELS)
        .map(Some)
        .chain([None])
        .filter(|level| has(*level))
        .collect()
}

/// The words of its licences, when they are few.
fn licences(source: &[crate::repository::Entry]) -> String {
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

impl RepositoriesPage {
    pub fn new(shelf: Entity<Shelf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| {
            let mut field = InputState::new(window, cx).placeholder("https://example.org/pieces/");
            follow_theme(&mut field, cx);
            field
        });
        let typed =
            cx.subscribe_in(
                &address,
                window,
                |this, _, event: &InputEvent, _, cx| match event {
                    InputEvent::PressEnter { .. } => this.check(cx),
                    InputEvent::Change => {
                        this.adding.error = None;
                        cx.notify();
                    }
                    _ => {}
                },
            );
        let watch = cx.observe(&shelf, |this, shelf, cx| {
            // The page of a repository that is no longer there is the list.
            if let At::One(id) = &this.at
                && shelf.read(cx).source(id).is_none()
            {
                this.at = At::List;
            }
            cx.notify();
        });
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            dialogs: cx.new(|cx| PieceDialogs::new(shelf.clone(), cx)),
            shelf,
            at: At::List,
            tab: 0,
            menus: HashMap::new(),
            address,
            adding: Adding::default(),
            removing: None,
            focus,
            _watch: [typed, watch],
        }
    }

    fn show(&mut self, id: &str, cx: &mut Context<Self>) {
        self.at = At::One(id.to_owned());
        self.tab = 0;
        cx.notify();
    }

    fn back(&mut self, cx: &mut Context<Self>) {
        match self.at {
            At::List => cx.emit(Back),
            At::One(_) => {
                self.at = At::List;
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

    fn open_adding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding = Adding {
            open: true,
            ..Adding::default()
        };
        self.address.update(cx, |field, cx| {
            field.set_value("", window, cx);
            field.focus(window, cx);
        });
        cx.notify();
    }

    fn close_adding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.adding.open = false;
        if let Some(cancel) = self.adding.checking.take() {
            cancel.cancel();
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Reads what the address typed holds, off the main thread.
    fn check(&mut self, cx: &mut Context<Self>) {
        if !self.adding.open || self.adding.checking.is_some() || self.adding.found.is_some() {
            return;
        }
        let Some(repositories) = self.shelf.read(cx).checker() else {
            return;
        };
        let typed = self.address.read(cx).value().to_string();
        let cancel = Cancel::default();
        self.adding.checking = Some(cancel.clone());
        self.adding.error = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let asked = cancel.clone();
            let found = web::apart(cx.background_executor().clone(), move || {
                repositories.check(&typed, &asked)
            })
            .await;
            this.update(cx, |this, cx| {
                // The dialog was closed meanwhile, and maybe opened again.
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

    fn add(&mut self, cx: &mut Context<Self>) {
        let Some(found) = self.adding.found.clone().filter(|_| !self.adding.keeping) else {
            return;
        };
        self.adding.keeping = true;
        cx.notify();
        let this = cx.entity().downgrade();
        self.shelf.update(cx, |shelf, cx| {
            shelf.add(
                found,
                move |added, cx| {
                    this.update(cx, |this, cx| {
                        this.adding.keeping = false;
                        match added {
                            Ok(id) => {
                                this.adding.open = false;
                                this.show(&id, cx);
                            }
                            Err(error) => {
                                // Back to the address, with why.
                                this.adding.found = None;
                                this.adding.error = Some(error);
                                cx.notify();
                            }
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

    /// The menu of a repository, of its row or (`page`) of its page.
    fn menu(&mut self, source: &Repository, page: bool, cx: &mut Context<Self>) -> Entity<Menu> {
        let id = source.id.clone();
        let name = format!("repository-{id}{}", if page { "-page" } else { "" });
        if let Some(menu) = self.menus.get(&name) {
            return menu.clone();
        }
        let this = cx.entity().downgrade();
        let own = source.own();
        let part = |part: &str| ElementId::Name(format!("{name}-{part}").into());
        let (more, check, remove) = (part("more"), part("check"), part("remove"));
        let menu = cx.new(|cx| {
            let (shelf, asked) = (this.clone(), id.clone());
            let menu = Menu::new(more, "Actions of this repository", cx).entry(
                check,
                "Check for changes",
                Some(Icon::Restart),
                move |_, cx| {
                    shelf
                        .update(cx, |this, cx| {
                            this.shelf
                                .update(cx, |shelf, cx| shelf.read_list(&asked, true, cx));
                        })
                        .ok();
                },
            );
            match own {
                true => menu,
                false => menu.danger(remove, "Remove…", move |_, cx| {
                    this.update(cx, |this, cx| this.ask_removal(&id, cx)).ok();
                }),
            }
        });
        self.menus.insert(name, menu.clone());
        menu
    }

    fn list(&mut self, now: u64, narrow: bool, cx: &mut Context<Self>) -> Div {
        let p = palette(cx);
        let sources = self.shelf.read(cx).sources.clone();
        let mut card = ListCard::new("repositories-list");
        for source in &sources {
            let menu = self.menu(source, false, cx);
            let (here, all) = self.shelf.read(cx).count(&source.id);
            let this = cx.entity().downgrade();
            let id = source.id.clone();
            let count = match narrow {
                true => format!("{here} of {all}"),
                false => format!("{here} of {all} downloaded"),
            };
            let row = ListRow::new(
                ElementId::Name(format!("repository-{id}").into()),
                source.name().to_owned(),
            )
            .leading(icon(Icon::Service).text_color(p.faint))
            .when(source.own(), |row| row.tag("default"))
            .when(source.list.is_some(), |row| row.meta(count));
            let row = match source.failed_at {
                Some(at) if source.list.is_some() => {
                    row.below(div().text_size(px(12.5)).text_color(p.fail).child(format!(
                        "Did not answer {}. Its last list is used.",
                        ago(now, at)
                    )))
                }
                _ if source.list.is_none() => row.line("Its list was not read yet."),
                _ if source.own() => row.line("Comes with Gamme"),
                // Its address is its name already.
                _ if source.takes_gammes_name() => {
                    row.line("Shown by its address: it takes Gamme's name")
                }
                _ => row.line(source.address.short().to_owned()),
            };
            card = card.row(row.more(menu).on_click(move |_, _, cx| {
                this.update(cx, |this, cx| this.show(&id, cx)).ok();
            }));
        }
        let add = Button::secondary("add-repository", "Add")
            .leading(Icon::Plus)
            .tooltip("Add a repository by its address")
            .on_click(cx.listener(|this, _, window, cx| this.open_adding(window, cx)));
        let back = Button::quiet("repositories-back", "Pieces")
            .leading(Icon::Previous)
            .tooltip("Back to the pieces (Escape)")
            .on_click(cx.listener(|this, _, _, cx| this.back(cx)));
        column()
            .child(
                PageHeader::new("repositories-header", "Repositories")
                    .crumb(div().flex().child(back)),
            )
            .children(job_card(&self.shelf, cx))
            .child(
                Section::new("repositories", "Where pieces come from")
                    .count(sources.len().to_string())
                    .sentence(
                        "A repository is a list of pieces on a web site. Gamme reads it, and sends \
                         it nothing about you.",
                    )
                    .action(add)
                    .child(card),
            )
    }

    fn one(
        &mut self,
        source: &Repository,
        now: u64,
        narrow: bool,
        held: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = palette(cx);
        let id = source.id.clone();
        let menu = self.menu(source, true, cx);
        let shelf = self.shelf.read(cx);
        let (here, all) = shelf.count(&id);
        let wanted = shelf.wanted(&id);
        let busy = shelf.job.as_ref().is_some_and(|job| job.running);
        let back = Button::quiet("repository-back", "Repositories")
            .leading(Icon::Previous)
            .tooltip("Back to the repositories (Escape)")
            .on_click(cx.listener(|this, _, _, cx| this.back(cx)));
        let mut header = PageHeader::new("repository-header", source.name().to_owned())
            .crumb(div().flex().child(back))
            .more(menu);
        if wanted > 0 && !busy {
            let label = match wanted == all {
                true => format!("Download all {all}"),
                false => format!("Download {wanted}"),
            };
            let (shelf, id) = (self.shelf.clone(), id.clone());
            header = header.action(
                "repository-download",
                label,
                Some(icons::DOWNLOAD),
                move |_, cx| {
                    shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
                },
            );
        }
        let list = source.list.as_ref();
        let standing = match here {
            0 => list.map(|list| format!("{} in all.", megabytes(list.bytes()))),
            here if here == all => Some("All are downloaded.".to_owned()),
            here => Some(format!("{here} of {all} are downloaded.")),
        };
        let words: Vec<_> = list
            .and_then(|list| list.description.clone())
            .into_iter()
            .chain(standing)
            .collect();
        // As wide as the page: it wraps in a narrow window.
        let header = header.below(div().w_full().ui_text().text_color(p.mute).child(
            match words.is_empty() {
                true => "Its list was not read yet.".to_owned(),
                false => words.join(" "),
            },
        ));

        let mut lines = Vec::new();
        if !source.own() {
            lines.push(("Address", source.address.as_str().to_owned()));
            lines.push((
                "Checked by",
                "Its publisher. Gamme has not checked these pieces.".to_owned(),
            ));
        }
        if !source.entries().is_empty() {
            lines.push(("Licence", licences(source.entries())));
        }
        let credit = list.and_then(|list| list.credit.as_ref());
        let origin = Section::new("repository-origin", "Source and licence")
            .child(facts("repository-origin", &lines, cx))
            .when_some(credit, |section, credit| {
                section.child(credit_line("repository-credit", credit, cx))
            });

        let tabs = tabs_of(source);
        let mut section = Section::new("repository-pieces", "Pieces").count(all.to_string());
        if tabs.is_empty() {
            section = section.child(EmptyLine::new(
                "repository-empty",
                icons::MUSIC,
                "Its pieces are shown here once its list is read: “Check for changes”, in the menu above.",
            ));
        } else {
            let tab = self.tab.min(tabs.len() - 1);
            let mut switch = Tabs::new("repository-levels", "The levels", tab);
            for level in &tabs {
                switch = match level {
                    Some(level) => switch.tab(level.to_string(), format!("Level {level}")),
                    None => switch.tab("none", "No level"),
                };
            }
            let this = cx.entity().downgrade();
            let switch = switch.on_choose(move |index, _, cx| {
                this.update(cx, |this, cx| {
                    this.tab = index;
                    cx.notify();
                })
                .ok();
            });
            let level = tabs[tab];
            let rows: Vec<Row> = self
                .shelf
                .read(cx)
                .rows()
                .iter()
                .filter(|row| row.place.0 == id && row.level == level)
                // Its page says whose they are.
                .map(|row| Row {
                    from: None,
                    ..row.clone()
                })
                .collect();
            let said = summary(rows.iter(), self.shelf.read(cx), false);
            let (name, asks) = match level {
                Some(level) => LEVEL_NAMES[usize::from(level) - 1],
                None => ("No level", "Its repository gives none."),
            };
            let shelf = self.shelf.read(cx);
            let kinds = rows.iter().map(|row| level_row_kind(row, shelf, narrow));
            let kinds = kinds.collect();
            let held = held.and_then(|held| rows.iter().position(|row| has_menu(row, held)));
            let (shelf, dialogs) = (self.shelf.clone(), self.dialogs.clone());
            let card = LongCard::new("repository-list", kinds, move |index, room, cx| {
                let row = rows.get(index)?;
                let kept = room.unwrap_or_default();
                let drawn = level_row(row, &shelf, kept, now, narrow, cx);
                // A menu is drawn once: not in a row that is only measured, no higher with it.
                if room.is_none() {
                    return Some(drawn);
                }
                Some(drawn.more(PieceDialogs::row_menu(&dialogs, row, cx)))
            })
            .held(held);
            section = section
                .child(switch)
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_baseline()
                        .justify_between()
                        .gap(space::SM)
                        .text_size(px(13.))
                        .text_color(p.mute)
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(space::XS)
                                .child(div().text_color(p.text).child(format!("{name}.")))
                                .child(asks),
                        )
                        .child(div().mono(11.).text_color(p.faint).child(said)),
                )
                .child(card);
        }
        column()
            .child(header)
            .children(job_card(&self.shelf, cx))
            .child(origin)
            .child(section)
    }

    fn adding(&self, cx: &mut Context<Self>) -> Modal {
        let p = palette(cx);
        let this = cx.entity().downgrade();
        let dialog = |title: String| {
            Modal::new("adding", title)
                .open(self.adding.open)
                .on_close(move |window, cx| {
                    this.update(cx, |this, cx| this.close_adding(window, cx))
                        .ok();
                })
        };
        if let Some(found) = &self.adding.found {
            let list = &found.list;
            let mut levels: Vec<_> = list.pieces.iter().filter_map(|entry| entry.level).collect();
            levels.sort_unstable();
            let levels = match (levels.first(), levels.last()) {
                (Some(low), Some(high)) if low == high => format!(", level {low}"),
                (Some(low), Some(high)) => format!(", levels {low} to {high}"),
                _ => String::new(),
            };
            let some: Vec<_> = list
                .pieces
                .iter()
                .take(3)
                .map(|entry| entry.title.as_str())
                .collect();
            let lines = [
                ("Address", found.address.as_str().to_owned()),
                (
                    "Pieces",
                    format!(
                        "{}{levels}, {} in all",
                        list.pieces.len(),
                        megabytes(list.bytes())
                    ),
                ),
                ("For example", some.join("; ")),
                ("Licence", licences(&list.pieces)),
            ];
            let warning = div()
                .flex()
                .gap(space::SM)
                .ui_text()
                .text_size(px(13.))
                .text_color(p.mute)
                .child(icon(Icon::Warning).mt(px(3.)).text_color(p.mute))
                .child(div().flex_1().min_w_0().child(
                    "Gamme has not checked these pieces. It only takes score files from a \
                     repository, never a program.",
                ));
            let mut dialog = dialog(format!("Add “{}”?", found.name()))
                .takes_focus()
                .child(facts("adding", &lines, cx))
                .child(warning)
                .action(
                    Button::primary("adding-add", "Add repository")
                        .disabled(self.adding.keeping)
                        .on_click(cx.listener(|this, _, _, cx| this.add(cx))),
                );
            if let Some(description) = &list.description {
                dialog = dialog.sentence(description.clone());
            }
            return dialog;
        }
        let checking = self.adding.checking.is_some();
        let input = div()
            .h(px(34.))
            .px(px(10.))
            .rounded(px(8.))
            .bg(p.field)
            .border_1()
            .border_color(p.field_line)
            .flex()
            .items_center()
            .mono(12.5)
            .child(Input::new(&self.address));
        let error = self.adding.error.as_ref();
        let publisher = error.and_then(ListError::for_publisher);
        let hint = match (checking, error) {
            (true, _) => "Reading the list…".to_owned(),
            (false, None) => "Nothing is added before you have seen what it holds.".to_owned(),
            (false, Some(_)) => match publisher {
                Some(why) => format!("Nothing was added. For its publisher: {why}."),
                None => "Nothing was added.".to_owned(),
            },
        };
        dialog("Add a repository".to_owned())
            .sentence("Paste the address its publisher gives.")
            .child(
                Field::new("adding-address", "Address", input)
                    .hint(hint)
                    .error(error.map(|error| error.to_string().into())),
            )
            .action(
                Button::primary("adding-check", if checking { "Checking…" } else { "Check" })
                    .disabled(checking)
                    .on_click(cx.listener(|this, _, _, cx| this.check(cx))),
            )
    }

    fn removal(&self, cx: &mut Context<Self>) -> Confirm {
        let (name, count, leaving, open) = match &self.removing {
            Some(it) => (it.name.as_str(), it.count, it.leaving, it.open),
            None => ("", 0, Leaving::default(), false),
        };
        let action = match leaving {
            _ if count == 0 => "Remove repository".to_owned(),
            Leaving::All => "Remove repository".to_owned(),
            Leaving::Progress => format!("Remove it and {}", pieces(count)),
            Leaving::Nothing => format!("Remove it, {} and progress", pieces(count)),
        };
        let this = cx.entity().downgrade();
        let choose = this.clone();
        let choices = RadioChoices::new("removal-choice", "What becomes of its pieces")
            .choice(
                "keep",
                match count {
                    1 => "Keep its downloaded piece".to_owned(),
                    count => format!("Keep its {count} downloaded pieces"),
                },
                match count {
                    1 => "It stays in your pieces, with its stars and progress.",
                    _ => "They stay in your pieces, with their stars and progress.",
                },
            )
            .choice(
                "pieces",
                match count {
                    1 => "Remove the piece, keep its progress",
                    _ => "Remove the pieces, keep their progress",
                },
                match count {
                    1 => "Its stars come back if you download it again.",
                    _ => "Their stars come back if you download them again.",
                },
            )
            .choice(
                "all",
                match count {
                    1 => "Remove the piece and its progress",
                    _ => "Remove the pieces and their progress",
                },
                // Short: the kit does not wrap it in a narrow window.
                "Stars, best scores and practice are lost for good.",
            )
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
            .sentence("Its list leaves Gamme. You can add it again by its address.")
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

/// The column of a page.
fn column() -> Div {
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
}

impl Render for RepositoriesPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let drawn = meter::page("the repositories' page");
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs());
        let narrow = is_narrow(window);
        let source = match &self.at {
            At::List => None,
            At::One(id) => self.shelf.read(cx).source(id).cloned(),
        };
        let held = self.dialogs.read(cx).held(window, cx);
        let held = held.as_deref();
        let (scroll, page) = match &source {
            Some(source) => ("repository-page", self.one(source, now, narrow, held, cx)),
            None => ("repositories-page", self.list(now, narrow, cx)),
        };
        let (adding, removal) = (self.adding(cx), self.removal(cx));
        div()
            .id(scroll)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .bg(palette(cx).bg)
            .overflow_y_scroll()
            .flex()
            .justify_center()
            // As high as what it holds: stretched to the window, it would leave nothing to scroll.
            .items_start()
            .child(page)
            .child(adding)
            .child(removal)
            .child(self.dialogs.clone())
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

    use super::{At, RepositoriesPage};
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

    /// Scrolls from the top of the page to its end with the wheel, then clicks `id`, its last row.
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
        cx.update(|window, cx| window.click(id.clone(), cx));
        cx.run_until_parked();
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
        cx.simulate_resize(size(px(900.), px(1_400.)));
        cx.run_until_parked();
        (page, cx)
    }

    fn type_and_check(page: &Entity<RepositoriesPage>, typed: &str, cx: &mut VisualTestContext) {
        page.update_in(cx, |page, window, cx| {
            page.address.update(cx, |field, cx| {
                field.set_value(typed.to_owned(), window, cx)
            });
            page.check(cx);
        });
        cx.run_until_parked();
    }

    #[gpui_kit::test]
    fn a_repository_is_added_by_its_address_once_seen(cx: &mut TestAppContext) {
        let world = World::new();
        world.publish(ADDRESS, &[("e", &score("e"))]);
        let (page, cx) = page(&world, cx);
        page.update_in(cx, |page, window, cx| page.open_adding(window, cx));
        cx.run_until_parked();
        type_and_check(&page, "http://example.org/", cx);
        page.read_with(cx, |page, _| {
            let error = page.adding.error.as_ref().unwrap().to_string();
            assert!(error.contains("https://"), "{error}");
        });
        type_and_check(&page, "https://nowhere.example.org/", cx);
        page.read_with(cx, |page, cx| {
            let error = page.adding.error.as_ref().unwrap().to_string();
            assert!(error.contains("does not answer"), "{error}");
            assert_eq!(page.shelf.read(cx).sources.len(), 1);
        });
        type_and_check(&page, ADDRESS, cx);
        page.read_with(cx, |page, cx| {
            assert_eq!(page.adding.found.as_ref().unwrap().list.pieces.len(), 1);
            assert_eq!(page.shelf.read(cx).sources.len(), 1, "not before the yes");
        });
        page.update(cx, |page, cx| page.add(cx));
        cx.run_until_parked();
        page.read_with(cx, |page, cx| {
            assert!(!page.adding.open);
            assert!(matches!(page.at, At::One(_)));
            assert_eq!(page.shelf.read(cx).sources.len(), 2);
        });
        assert!(cx.update(|window, _| window.try_find("repository-download").is_some()));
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
        page.update_in(cx, |page, window, cx| page.open_adding(window, cx));
        type_and_check(&page, ADDRESS, cx);
        until(cx, |_| slow.waiting.load(Relaxed) == 1);
        assert!(!slow.held.load(Relaxed), "the window waited for it");

        // The library is read again, and another repository shown.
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
        assert!(cx.update(|window, _| window.try_find("repository-download").is_some()));
        assert!(!slow.held.load(Relaxed), "they waited for the address");

        slow.answer();
        until(cx, |cx| {
            page.read_with(cx, |page, _| page.adding.found.is_some())
        });
        page.update(cx, |page, cx| page.add(cx));
        cx.run_until_parked();
        page.read_with(cx, |page, cx| {
            assert_eq!(page.shelf.read(cx).sources.len(), 2);
        });
    }

    #[gpui_kit::test]
    fn the_last_repository_of_a_long_list_is_scrolled_to_and_opened(cx: &mut TestAppContext) {
        let world = World::new();
        for index in 0..20 {
            let address = format!("https://example.org/{index}/");
            world.publish(&address, &[("e", &score("e"))]);
            let found = world.repositories.check(&address, &Cancel::default());
            world.repositories.add(&found.unwrap()).unwrap();
        }
        let (page, cx) = page(&world, cx);
        let last = page.read_with(cx, |page, cx| {
            page.shelf.read(cx).sources.last().unwrap().id.clone()
        });
        let id = ElementId::Name(format!("repository-{last}").into());
        for size in SIZES {
            click_last(&id, size, cx);
            page.read_with(cx, |page, _| assert_eq!(page.at, At::One(last.clone())));
            page.update(cx, |page, cx| page.back(cx));
        }
    }

    /// The page of a repository of `count` pieces of one level, its id, and those of their rows.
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
    fn the_last_piece_of_a_long_repository_is_scrolled_to_and_played(cx: &mut TestAppContext) {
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
    fn a_repository_of_a_thousand_pieces_draws_those_in_view_alone(cx: &mut TestAppContext) {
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
            assert!((1..100).contains(&drawn), "{drawn} drawn after {by}");
        }
    }

    #[gpui_kit::test]
    fn the_row_with_the_keyboard_keeps_it_out_of_view(cx: &mut TestAppContext) {
        let world = World::new();
        let (page, rows, cx) = long(&world, 300, cx);
        cx.simulate_resize(size(px(1_100.), px(700.)));
        let menu = page.update(cx, |page, cx| {
            let shelf = page.shelf.read(cx);
            let mut there = shelf.rows().iter();
            let row = there.find(|row| row.from.is_some()).unwrap().clone();
            PieceDialogs::row_menu(&page.dialogs, &row, cx)
        });
        let has = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, _| window.try_find(rows[0].clone()).is_some())
        };
        menu.update_in(cx, |menu, window, cx| menu.open(window, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        assert!(!menu.read_with(cx, |menu, _| menu.is_open()));
        turn(-100_000., cx);
        assert!(has(cx), "the keyboard's row is gone");
        menu.update_in(cx, |menu, window, cx| menu.open(window, cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("escape");
        assert!(
            !menu.read_with(cx, |menu, _| menu.is_open()),
            "the key did not reach it"
        );

        // The keyboard elsewhere, it is a row as the others.
        page.update_in(cx, |page, window, cx| window.focus(&page.focus, cx));
        assert!(!has(cx));
    }

    #[gpui_kit::test]
    fn closing_the_dialog_forgets_the_check_under_way(cx: &mut TestAppContext) {
        let world = World::new();
        world.publish(ADDRESS, &[("e", &score("e"))]);
        let (page, cx) = page(&world, cx);
        page.update_in(cx, |page, window, cx| {
            page.open_adding(window, cx);
            page.address
                .update(cx, |field, cx| field.set_value(ADDRESS, window, cx));
            page.check(cx);
            page.close_adding(window, cx);
        });
        cx.run_until_parked();
        page.read_with(cx, |page, _| {
            assert!(page.adding.found.is_none());
            assert!(page.adding.error.is_none());
        });
    }

    #[gpui_kit::test]
    fn removing_one_keeps_its_pieces_unless_another_choice_is_made(cx: &mut TestAppContext) {
        let world = World::new();
        world.publish(ADDRESS, &[("e", &score("e"))]);
        let repository = world.add();
        world.all(&repository);
        let (page, cx) = page(&world, cx);
        page.update(cx, |page, cx| {
            page.show(&repository.id, cx);
            page.ask_removal(&repository.id, cx);
            let removing = page.removing.as_ref().unwrap();
            assert_eq!((removing.count, removing.leaving), (1, Leaving::All));
            page.remove_asked(cx);
        });
        cx.run_until_parked();
        page.read_with(cx, |page, cx| {
            assert_eq!(page.at, At::List);
            let shelf = page.shelf.read(cx);
            assert_eq!((shelf.sources.len(), shelf.pieces.len()), (1, 1));
        });
    }
}
