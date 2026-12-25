//! The commands that read what Gamme knows, without a window: as text, or as JSON for a program.
//! `docs/cli.md` describes them, and what their JSON holds.
//!
//! - **They only read.** Every store is asked by the functions that take no lock, put nothing back and
//!   repair nothing: a Gamme that is open never waits for a command, nor finds anything changed. Nothing
//!   is asked of the network either.
//! - **The figures are the window's**, from the code that makes them there: the shelf and its lists
//!   (`shelf.rs`, `piece_list.rs`), the ladder (`learning.rs`), the end of a run (`run_end.rs`), the
//!   daily goal (`daily.rs`), the recorded sessions (`sessions.rs`).
//! - **What cannot be read** is said on the error output, and the rest is given.
//!
//! Those that change something are in `manage.rs`: [`run`] hands them over.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{self, Write as _};
use std::process::ExitCode;

use serde_json::{Value, json};

use crate::config::{self, Settings};
use crate::daily::{self, plural};
use crate::effects::Effect;
use crate::exercises::{self, Exercise};
use crate::history::{self, Locks, Next, Span, Won};
use crate::library::{self, Library, Piece};
use crate::midi_out::{self, Alsa, PortInfo, Ports};
use crate::piece_file::shown;
use crate::piece_list::{Item, places};
use crate::practice::Playing;
use crate::progress::{self, How, Progress, Run};
use crate::repositories::{Repositories, Repository, begun_as};
use crate::sessions::{self, Counts, Session, Unread};
use crate::shelf::{Place, Row, Shelf, Stand};
use crate::spelling::{NoteNames, key_name};
use crate::update::Here;
use crate::week::DayMark;
use crate::{appearance, learning, manage, midi_in, paths, run_end, when};

/// The format of the JSON. Keys may be added to it: another number is for a change that a program
/// reading this one would not understand.
const FORMAT: u64 = 1;

pub const USAGE: &str = "usage: gamme history [--since <when>] [--json]
       gamme pieces [--json]
       gamme pieces show <piece> [--json]
       gamme progress show <piece> [--json]
       gamme sessions [--piece <piece>] [--since <when>] [--json]
       gamme sessions show <session> [--notes] [--json]
       gamme exercises [--json]
       gamme exercises show <exercise> [--json]
       gamme goal [--json]
       gamme settings [--json]
       gamme repositories [--json]
       gamme midi [--json]

Read what Gamme knows, without a window: nothing is changed, and nothing is asked of the network.
A <piece> is what `gamme pieces` names it by, a <session> what `gamme sessions` does, an
<exercise> what `gamme exercises` does. <when> is a date
(2026-01-31), a date and a time (2026-01-31T18:05, with Z or +01:00 for another place than here), or
milliseconds since 1970: what was played, or written, since then.
--json is for programs, and docs/cli.md describes it. What cannot be read is said on the error
output, and the rest is given. The exit code is 0 done, 1 failed, 2 wrong use.";

/// The words that are commands here: a file named so is opened by its path, `./goal`.
const COMMANDS: [&str; 9] = [
    "history",
    "pieces",
    "progress",
    "sessions",
    "exercises",
    "goal",
    "settings",
    "repositories",
    "midi",
];

pub fn is_command(word: &str) -> bool {
    COMMANDS.contains(&word)
}

/// Why a command gives nothing.
#[derive(Debug)]
pub enum Fail {
    /// It was not asked as it should be.
    Use(String),
    Failed(String),
}

/// What is asked.
#[derive(Debug, PartialEq)]
enum Asked {
    Help,
    History {
        since: Option<u64>,
    },
    Pieces,
    Piece(String),
    Progress(String),
    Sessions {
        piece: Option<String>,
        since: Option<u64>,
    },
    Session {
        piece: String,
        name: String,
        notes: bool,
    },
    Exercises,
    Exercise(String),
    Goal,
    Settings,
    Repositories,
    Midi,
}

/// What a command says, both ways.
pub struct Told {
    /// What the JSON names it by.
    pub key: &'static str,
    pub json: Value,
    pub text: Text,
    /// What the JSON has beside it.
    pub more: Vec<(&'static str, Value)>,
}

impl Told {
    /// What is written of it.
    pub fn said(self, as_json: bool) -> String {
        if !as_json {
            return self.text.0;
        }
        let mut file = json!({"version": FORMAT});
        file[self.key] = self.json;
        for (key, value) in self.more {
            file[key] = value;
        }
        format!("{file:#}\n")
    }
}

/// Lines for a person: what does not show in them, or would act on a terminal, is taken out, for a
/// title or a name may come from outside.
#[derive(Default)]
pub struct Text(String);

impl Text {
    pub fn line(&mut self, words: impl AsRef<str>) {
        self.0.push_str(&shown(words.as_ref()));
        self.0.push('\n');
    }

    /// A line under another.
    fn under(&mut self, words: impl AsRef<str>) {
        self.0.push_str("  ");
        self.line(words);
    }
}

/// Runs `command`, one of [`COMMANDS`].
pub fn run(command: &str, args: Vec<String>) -> ExitCode {
    if manage::is_asked(command, &args) {
        return manage::run(command, args);
    }
    let told = parse(command, args).and_then(|(asked, as_json)| {
        let told = match asked {
            Asked::Help => return Ok(format!("{USAGE}\n\n{}\n", manage::USAGE)),
            Asked::History { since } => history(since)?,
            Asked::Pieces => pieces()?,
            Asked::Piece(piece) => piece_told(&piece)?,
            Asked::Progress(piece) => progress(&piece)?,
            Asked::Sessions { piece, since } => sessions(piece.as_deref(), since)?,
            Asked::Session { piece, name, notes } => session(&piece, &name, notes)?,
            Asked::Exercises => exercises_told()?,
            Asked::Exercise(id) => exercise_told(&id)?,
            Asked::Goal => goal()?,
            Asked::Settings => settings(),
            Asked::Repositories => repositories()?,
            Asked::Midi => midi_told(&Alsa::default(), &kept_settings()),
        };
        Ok(told.said(as_json))
    });
    end(command, told)
}

/// Writes what a command says, or why it says nothing: how it ends.
pub fn end(command: &str, told: Result<String, Fail>) -> ExitCode {
    match told {
        Ok(told) => print(&told),
        Err(Fail::Use(why)) => {
            // It may name what was read, such as a piano's port.
            warn(format!("{why} (see gamme {command} --help)"));
            ExitCode::from(2)
        }
        Err(Fail::Failed(why)) => {
            warn(why);
            ExitCode::FAILURE
        }
    }
}

fn print(text: &str) -> ExitCode {
    let mut out = io::stdout().lock();
    match out.write_all(text.as_bytes()).and_then(|()| out.flush()) {
        Ok(()) => ExitCode::SUCCESS,
        // Who reads it had enough: `gamme pieces | head`.
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("gamme: it cannot be written: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Says what is left out, on the error output.
pub fn warn(words: impl AsRef<str>) {
    eprintln!("gamme: {}", shown(words.as_ref()));
}

fn parse(command: &str, args: Vec<String>) -> Result<(Asked, bool), Fail> {
    let wrong = |why: String| Err(Fail::Use(why));
    let (mut as_json, mut notes) = (false, false);
    let (mut piece, mut since) = (None, None);
    let mut words = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok((Asked::Help, false)),
            "--json" => as_json = true,
            "--notes" => notes = true,
            "--piece" | "--since" => {
                let Some(value) = args.next() else {
                    return wrong(format!("{arg} needs a value"));
                };
                match arg.as_str() {
                    "--piece" => piece = Some(piece_name(value)?),
                    _ => match when::parse(&value) {
                        Some(ms) => since = Some(ms),
                        None => {
                            return wrong(format!("--since takes a date or a moment, not {value}"));
                        }
                    },
                }
            }
            _ if arg.starts_with('-') => return wrong(format!("unknown argument {arg}")),
            _ => words.push(arg),
        }
    }
    let mut words = words.into_iter();
    let asked = match (command, words.next().as_deref(), words.next()) {
        ("history", None, _) => Asked::History {
            since: since.take(),
        },
        ("pieces", None, _) => Asked::Pieces,
        ("pieces", Some("show"), Some(piece)) => Asked::Piece(piece_name(piece)?),
        ("progress", Some("show"), Some(piece)) => Asked::Progress(piece_name(piece)?),
        ("pieces" | "progress", Some("show"), None) => {
            return wrong(format!("gamme {command} show needs a piece"));
        }
        ("sessions", None, _) => Asked::Sessions {
            piece: piece.take(),
            since: since.take(),
        },
        ("sessions", Some("show"), Some(session)) => match session.split_once('/') {
            Some((piece, name)) if library::is_id(piece) && !name.contains('/') => Asked::Session {
                piece: piece.to_owned(),
                name: name.to_owned(),
                notes: std::mem::take(&mut notes),
            },
            _ => return wrong(format!("{session} is not a session")),
        },
        ("sessions", Some("show"), None) => {
            return wrong("gamme sessions show needs a session".to_owned());
        }
        ("exercises", None, _) => Asked::Exercises,
        ("exercises", Some("show"), Some(id)) => Asked::Exercise(id),
        ("exercises", Some("show"), None) => {
            return wrong("gamme exercises show needs an exercise".to_owned());
        }
        ("goal", None, _) => Asked::Goal,
        ("settings", None, _) => Asked::Settings,
        ("repositories", None, _) => Asked::Repositories,
        ("midi", None, _) => Asked::Midi,
        (_, None, _) => return wrong(format!("gamme {command} needs to be told what to do")),
        (_, Some(word), _) => return wrong(format!("unknown argument {word}")),
    };
    if let Some(more) = words.next() {
        return wrong(format!("unknown argument {more}"));
    }
    // What was not taken above is not for this command.
    for (given, option) in [
        (notes, "--notes"),
        (piece.is_some(), "--piece"),
        (since.is_some(), "--since"),
    ] {
        if given {
            return wrong(format!("{option} is not for this command"));
        }
    }
    Ok((asked, as_json))
}

/// A piece as the commands name it: its id in the library, or `<repository>/<key>` for one that a
/// list has.
pub fn piece_name(name: String) -> Result<String, Fail> {
    let plain = |key: &str| {
        let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
        !key.is_empty() && key.bytes().all(plain)
    };
    let listed = name.split_once('/');
    if library::is_id(&name) || listed.is_some_and(|(id, key)| library::is_id(id) && plain(key)) {
        return Ok(name);
    }
    Err(Fail::Use(format!("{name} is not a piece")))
}

pub fn homeless() -> Fail {
    Fail::Failed("HOME is not set: there is no library to read".to_owned())
}

/// Why the library is there and cannot be read.
fn library_unread() -> Option<String> {
    match std::fs::read_dir(paths::library()?) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Some(format!("the library cannot be read: {error}"))
        }
        _ => None,
    }
}

/// The shelf of the window, read once; what in it cannot be read is said.
pub fn shelf() -> Result<Shelf, Fail> {
    let library = Library::open().ok_or_else(homeless)?;
    if let Some(why) = library_unread() {
        return Err(Fail::Failed(why));
    }
    let repositories = Repositories::open(library.clone());
    let shelf = Shelf::still(library, repositories, progress::Store::open());
    say_lists_unread(&shelf);
    Ok(shelf)
}

/// Says which repositories, and which of their lists, are there and cannot be read.
fn say_lists_unread(shelf: &Shelf) {
    let Some(root) = paths::repositories() else {
        return;
    };
    let entries = match std::fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return,
        Err(error) => return warn(format!("the repositories cannot be read: {error}")),
    };
    let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    let mut ids: Vec<String> = names.filter(|name| library::is_id(name)).collect();
    ids.sort();
    for id in ids {
        match shelf.source(&id) {
            None => warn(format!("the repository {id} cannot be read: left out")),
            Some(source) if source.list.is_none() && root.join(&id).join("list.json").exists() => {
                warn(format!("the list of the repository {id} cannot be read"));
            }
            Some(_) => {}
        }
    }
}

/// A piece of the library or of a list, once whatever has it.
pub struct Listed<'a> {
    pub piece: Option<&'a Piece>,
    pub title: String,
    composer: Option<String>,
    level: Option<u8>,
    /// Its rows in the lists; one that is not here has one at least, the one it is got from first.
    pub rows: Vec<&'a Row>,
    /// The id its progress and its sessions are kept under; none when it is not here and was never
    /// begun.
    id: Option<String>,
    begun: bool,
    stars: u8,
}

impl Listed<'_> {
    /// What the commands name it by.
    fn name(&self) -> String {
        match (self.piece, self.rows.first()) {
            (Some(piece), _) => piece.id.clone(),
            (None, Some(row)) => format!("{}/{}", row.place.0, row.place.1),
            (None, None) => String::new(),
        }
    }

    fn json(&self, shelf: &Shelf) -> Value {
        let lists: Vec<Value> = self
            .rows
            .iter()
            .map(|row| {
                json!({
                    "repository": row.place.0,
                    "name": shelf.source(&row.place.0).map(|source| source.name()),
                    "key": row.place.1,
                    "newer_file": matches!(row.stand, Stand::Changed(_)),
                })
            })
            .collect();
        json!({
            "piece": self.name(),
            "title": self.title,
            "composer": self.composer,
            "kind": self.piece.map(|piece| piece.kind),
            "level": self.level,
            "downloaded": self.piece.is_some(),
            "lists": lists,
            "stars": self.stars,
            "begun": self.begun,
            "added": self.piece.map(|piece| ms(piece.imported_at)),
            "last_played": self.piece.and_then(|piece| piece.last_played).map(ms),
        })
    }

    /// What is said of it after its name.
    fn words(&self, shelf: &Shelf) -> String {
        let mut words = vec![self.title.clone()];
        words.extend(self.composer.clone());
        words.extend(self.level.map(|level| format!("level {level}")));
        let list = self.rows.first().and_then(|row| shelf.source(&row.place.0));
        words.extend(list.map(|source| source.name().to_owned()));
        if self.stars > 0 {
            words.push(plural(usize::from(self.stars), "star"));
        }
        if self.piece.is_none() {
            words.push("not downloaded".to_owned());
        }
        if self.is_changed() {
            words.push("a new version is ready".to_owned());
        }
        words.join(" \u{b7} ")
    }

    fn is_changed(&self) -> bool {
        let mut rows = self.rows.iter();
        rows.any(|row| matches!(row.stand, Stand::Changed(_)))
    }
}

/// Seconds as ms.
fn ms(seconds: u64) -> u64 {
    seconds.saturating_mul(1_000)
}

/// The id the progress of a piece of a list is kept under, as the window finds it.
fn kept_as(shelf: &Shelf, (repository, key): &Place) -> Option<String> {
    let source = shelf.source(repository)?;
    let entry = source.entries().iter().find(|entry| entry.key == *key)?;
    begun_as(shelf.store()?, &shelf.sources, source, entry, &shelf.pieces)
}

/// The library, the last played first, then what the lists have that is not here, by level. Which list
/// gives a piece its level and its title is said by the pages' own [`places`].
pub fn listed(shelf: &Shelf) -> Vec<Listed<'_>> {
    let mut here: HashMap<String, Item> = HashMap::new();
    let mut away: Vec<Row> = Vec::new();
    let mut seen: HashSet<Place> = HashSet::new();
    for item in places(shelf).0.into_iter().flatten() {
        match (item.piece().map(str::to_owned), item) {
            (Some(id), item) => {
                here.entry(id).or_insert(item);
            }
            (None, Item::Row(row)) if seen.insert(row.place.clone()) => away.push(row),
            (None, _) => {}
        }
    }
    let files: Vec<(&Row, &str)> = shelf.files().collect();
    let of_place: HashMap<&Place, &str> = files.iter().map(|(row, of)| (&row.place, *of)).collect();
    let mut known: HashSet<&str> = away
        .iter()
        .filter_map(|row| of_place.get(&row.place).copied())
        .collect();
    // Those with no level that were never begun are on their list's own page alone.
    for (row, file) in &files {
        if row.stand == Stand::Missing && known.insert(file) {
            away.push((*row).clone());
        }
    }

    let library = shelf.pieces.iter().map(|piece| {
        let is_it = |row: &&Row| row.stand.piece() == Some(piece.id.as_str());
        let rows: Vec<&Row> = shelf.rows().iter().filter(is_it).collect();
        let (title, composer, level) = match here.get(&piece.id) {
            Some(Item::Row(row)) => (row.title.clone(), row.composer.clone(), row.level),
            _ => {
                let level = piece.source.as_ref().and_then(|source| source.level);
                (piece.title.clone(), piece.composer.clone(), level)
            }
        };
        let begun = rows.iter().any(|row| shelf.is_begun(&row.place));
        Listed {
            piece: Some(piece),
            title,
            composer,
            level,
            rows,
            id: Some(piece.id.clone()),
            begun: begun || shelf.has_progress(&piece.id),
            stars: shelf.glances.get(&piece.id).map_or(0, |it| it.stars),
        }
    });
    let mut all: Vec<Listed> = library.collect();
    all.extend(away.into_iter().map(|row| {
        let file = of_place.get(&row.place).copied();
        let same = files.iter().filter(|(_, of)| Some(*of) == file);
        let mut rows: Vec<&Row> = same.map(|(row, _)| *row).collect();
        // Stable: the others stay in the order of the lists.
        rows.sort_by_key(|it| it.place != row.place);
        let id = kept_as(shelf, &row.place);
        let kept = id.as_ref().zip(shelf.store());
        Listed {
            piece: None,
            title: row.title,
            composer: row.composer,
            level: row.level,
            rows,
            begun: id.is_some(),
            stars: kept.map_or(0, |(id, store)| store.load(id).glance().stars),
            id,
        }
    }));
    all
}

/// What a piece does without: damaged, the library leaves it out and lists the piece all the same.
const DETAILS: [(&str, &str); 4] = [
    ("composer", "its composer"),
    ("last_played", "when it was last played"),
    ("hands", "the hands of its parts"),
    ("practice", "how it is practised"),
];

/// Those of `file`, a piece's metadata, that cannot be read: it is no piece's with one of them alone.
fn details_unread(file: &serde_json::Map<String, Value>) -> Vec<&'static str> {
    let is_unread = |kept: &str| {
        let mut file = file.clone();
        file.retain(|key, _| key == kept || DETAILS.iter().all(|(detail, _)| key != detail));
        serde_json::from_value::<Piece>(Value::Object(file)).is_err()
    };
    let unread = DETAILS.iter().filter(|(detail, _)| is_unread(detail));
    unread.map(|(_, words)| *words).collect()
}

/// Says which details of a piece of the library are damaged.
fn say_details_unread(shelf: &Shelf, piece: &Piece) {
    let Some(library) = shelf.library() else {
        return;
    };
    let file = library.file(piece).with_file_name("piece.json");
    // Gone or no piece's since it was listed: there is nothing to say of its details.
    let file = std::fs::read(file).ok();
    let Some(file) = file.and_then(|file| serde_json::from_slice(&file).ok()) else {
        return;
    };
    let unread = details_unread(&file);
    if !unread.is_empty() {
        warn(format!(
            "the piece {} is damaged: {} cannot be read, the rest is given",
            piece.id,
            unread.join(", ")
        ));
    }
}

/// Says that not all of a progress could be read.
fn say_trouble(name: &str, progress: &Progress) {
    if let Some(trouble) = progress.trouble() {
        warn(format!(
            "the progress of {name} {trouble}: what can be read of it is given"
        ));
    }
}

fn pieces() -> Result<Told, Fail> {
    let shelf = shelf()?;
    let listed = listed(&shelf);
    let mut text = Text::default();
    for piece in &listed {
        if let Some(piece) = piece.piece {
            say_details_unread(&shelf, piece);
        }
        if let Some((id, store)) = piece.id.as_ref().zip(shelf.store()) {
            say_trouble(&piece.name(), &store.load(id));
        }
        text.line(format!("{}  {}", piece.name(), piece.words(&shelf)));
    }
    if listed.is_empty() {
        text.line("No piece yet.");
    }
    Ok(Told {
        key: "pieces",
        json: listed.iter().map(|piece| piece.json(&shelf)).collect(),
        text,
        more: Vec::new(),
    })
}

/// The one of `listed` that is named so, by its id or its place in a list.
pub fn find<'a, 'b>(listed: &'b [Listed<'a>], name: &str) -> Option<&'b Listed<'a>> {
    let is_place = |row: &&Row| {
        name.split_once('/')
            .is_some_and(|(id, key)| (row.place.0.as_str(), row.place.1.as_str()) == (id, key))
    };
    listed.iter().find(|piece| {
        piece.piece.is_some_and(|piece| piece.id == name) || piece.rows.iter().any(is_place)
    })
}

pub fn no_piece(name: &str) -> Fail {
    Fail::Failed(format!(
        "there is no piece {name}: `gamme pieces` names those there are"
    ))
}

fn piece_told(name: &str) -> Result<Told, Fail> {
    let shelf = shelf()?;
    let listed = listed(&shelf);
    let piece = find(&listed, name).ok_or_else(|| no_piece(name))?;
    if let Some(piece) = piece.piece {
        say_details_unread(&shelf, piece);
    }
    let file = shelf.library().zip(piece.piece);
    let file = file.map(|(library, piece)| library.file(piece));
    let source = match (piece.piece, piece.rows.first()) {
        (Some(piece), _) => piece.source.as_ref().map(|from| {
            json!({
                "repository": from.repository, "name": from.repository_name, "key": from.key,
                "origin": from.origin, "licence": from.licence, "credit": from.credit,
            })
        }),
        (None, Some(row)) => shelf.source(&row.place.0).and_then(|from| {
            let entry = from.entries().iter().find(|it| it.key == row.place.1)?;
            let credit = from.list.as_ref().and_then(|list| list.credit.clone());
            Some(json!({
                "repository": from.id, "name": from.name(), "key": entry.key,
                "origin": entry.source, "licence": entry.licence, "credit": credit,
            }))
        }),
        (None, None) => None,
    };

    let mut text = Text::default();
    text.line(&piece.title);
    text.line(piece.name());
    if let Some(composer) = &piece.composer {
        text.line(format!("By {composer}"));
    }
    if let Some(level) = piece.level {
        text.line(format!("Level {level}"));
    }
    text.line(match (piece.piece, piece.is_changed()) {
        (None, _) => "Not downloaded",
        (Some(_), true) => "Here, and a new version is ready",
        (Some(_), false) => "Here",
    });
    match &source {
        Some(source) => {
            let of = |key: &str| source[key].as_str().unwrap_or_default().to_owned();
            text.line(format!("From {}: {}", of("name"), of("origin")));
            text.line(format!("Licence: {}", of("licence")));
            if source["credit"].is_string() {
                text.line(of("credit"));
            }
        }
        None => text.line("Added from a file"),
    }
    if let Some(at) = piece.piece.and_then(|piece| piece.last_played) {
        text.line(format!("Last played {}", when::shown(ms(at))));
    }
    if piece.stars > 0 {
        text.line(plural(usize::from(piece.stars), "star"));
    }
    if let Some(file) = &file {
        text.line(file.to_string_lossy());
    }

    let mut json = piece.json(&shelf);
    json["file"] = json!(file.map(|file| file.to_string_lossy().into_owned()));
    json["source"] = source.unwrap_or(Value::Null);
    Ok(Told {
        key: "piece",
        json,
        text,
        more: Vec::new(),
    })
}

/// A piece whose progress or sessions are asked for: the id they are kept under, none when nothing is,
/// and its title. One removed since is known by its id alone.
pub struct Player<'a> {
    pub id: Option<String>,
    pub title: Option<String>,
    piece: Option<&'a Piece>,
}

pub fn player<'a>(shelf: &'a Shelf, name: &str) -> Result<Player<'a>, Fail> {
    if let Some(found) = find(&listed(shelf), name) {
        return Ok(Player {
            id: found.id.clone(),
            title: Some(found.title.clone()),
            piece: found.piece,
        });
    }
    let played = || {
        let recorded = sessions::Store::open().and_then(|store| store.recorded().ok());
        recorded.is_some_and(|ids| ids.iter().any(|id| id == name))
    };
    if shelf.store().is_some_and(|store| store.has(name)) || played() {
        return Ok(Player {
            id: Some(name.to_owned()),
            title: None,
            piece: None,
        });
    }
    Err(no_piece(name))
}

/// The exercises prepared, those that cannot be read said.
fn kept_exercises() -> Result<exercises::Kept, Fail> {
    let folder = exercises::folder().ok_or_else(homeless)?;
    let kept = exercises::read(&folder).map_err(Fail::Failed)?;
    if kept.is_newer {
        warn("a newer Gamme keeps the exercises: what can be read of them is given");
    }
    match kept.unread() {
        0 => {}
        count => warn(format!(
            "{} cannot be read: left out",
            plural(count, "exercise")
        )),
    }
    Ok(kept)
}

/// Why the exercise `id` is not found in `kept`.
pub fn no_exercise(kept: &exercises::Kept, id: &str) -> Fail {
    Fail::Failed(match kept.is_unread(id) {
        true => format!("the exercise {id} cannot be read: it is left as it is"),
        false => format!("there is no exercise {id}: `gamme exercises` names those there are"),
    })
}

pub fn exercise_json(exercise: &Exercise, pieces: &[Piece]) -> Value {
    json!({
        "exercise": exercise.id,
        "piece": exercise.piece,
        "title": exercise.title,
        "piece_here": exercise.piece_in(pieces).is_some(),
        "first_bar": exercise.first_bar,
        "last_bar": exercise.last_bar,
        "hands": exercise.hands,
        "speed": exercise.speed,
        "wait": exercise.wait,
        "why": exercise.why,
        "state": exercise.state().id(),
        "prepared": exercise.prepared,
        "started": exercise.started,
        "finished": exercise.finished,
        "put_aside": exercise.put_aside,
        "sessions": exercise.sessions,
    })
}

/// What became of it, in words.
fn became(exercise: &Exercise) -> String {
    let at = |words: &str, at: Option<u64>| format!("{words} {}", when::shown(at.unwrap_or(0)));
    match exercise.state() {
        exercises::State::Waiting => "waiting".to_owned(),
        exercises::State::Started => at("started", exercise.started),
        exercises::State::Finished => at("finished", exercise.finished),
        exercises::State::PutAside => at("put aside", exercise.put_aside),
    }
}

fn exercises_told() -> Result<Told, Fail> {
    let (kept, shelf) = (kept_exercises()?, shelf()?);
    let mut text = Text::default();
    for it in kept.exercises() {
        let (id, facts) = (&it.id, it.facts());
        text.line(format!(
            "{id}  {} \u{b7} {facts} \u{b7} {}",
            it.title,
            became(it)
        ));
    }
    if kept.exercises().next().is_none() {
        text.line("No exercise is prepared.");
    }
    let all = kept.exercises();
    Ok(Told {
        key: "exercises",
        json: all.map(|it| exercise_json(it, &shelf.pieces)).collect(),
        text,
        more: Vec::new(),
    })
}

fn exercise_told(id: &str) -> Result<Told, Fail> {
    let (kept, shelf) = (kept_exercises()?, shelf()?);
    let it = kept.find(id).ok_or_else(|| no_exercise(&kept, id))?;
    let mut text = Text::default();
    text.line(&it.title);
    text.line(it.facts());
    text.line(it.waits());
    text.line(format!("Why: {}", it.why));
    text.line(format!("Prepared {}", when::shown(it.prepared)));
    text.line(run_end::capitalised(&became(it)));
    if it.piece_in(&shelf.pieces).is_none() {
        text.line("Its piece was removed");
    }
    for session in &it.sessions {
        text.line(format!("Session {session}"));
    }
    Ok(Told {
        key: "exercise",
        json: exercise_json(it, &shelf.pieces),
        text,
        more: Vec::new(),
    })
}

fn run_json(run: &Run) -> Value {
    json!({
        "ended": ms(run.at),
        "speed": run.speed,
        "score": run.score,
        "accuracy": run.accuracy,
        "best_combo": run.best_combo,
        "stars": run.stars,
        "waited": run.waited,
        "falling_notes": run.aided,
        "whole": run.whole,
        "both_hands": run.both,
    })
}

/// What a run came to, after when it ended.
fn run_when(run: &Run) -> String {
    format!("{} \u{b7} {}", when::shown(ms(run.at)), run_words(run))
}

fn run_words(run: &Run) -> String {
    let mut words = vec![
        format!("{} % speed", run.speed),
        format!("{} points", run.score),
    ];
    words.extend(run.accuracy.map(|share| format!("accuracy {share} %")));
    if run.stars > 0 {
        words.push(plural(usize::from(run.stars), "star"));
    }
    words.join(" \u{b7} ")
}

/// The bars named by the window for what comes next; none when those it draws could not be engraved here.
fn next_bars(next: &learning::Next, is_drawn: bool) -> Option<&str> {
    is_drawn.then_some(next.bars.as_str())
}

fn progress(name: &str) -> Result<Told, Fail> {
    let shelf = shelf()?;
    let player = player(&shelf, name)?;
    let kept = player.id.as_ref().zip(shelf.store());
    let progress = kept.map(|(id, store)| store.load(id)).unwrap_or_default();
    say_trouble(name, &progress);
    if let Some(piece) = player.piece {
        say_details_unread(&shelf, piece);
    }
    let parts = shelf.library().zip(player.piece).and_then(|(library, it)| {
        learning::standing_in(library, it, &progress.ladder).unwrap_or_else(|why| {
            warn(format!("the parts learned of {name} cannot be told: {why}"));
            None
        })
    });

    if let Some((learning::Standing { next: Some(_), .. }, false)) = &parts {
        warn(format!(
            "the bars that come next in {name} cannot be told: they could not be engraved"
        ));
    }

    let mut text = Text::default();
    text.line(player.title.as_deref().unwrap_or(name));
    text.line(plural(usize::from(progress.stars), "star"));
    if let Some((parts, is_drawn)) = &parts {
        let mut words = format!("{} of {} parts learned", parts.learnt, parts.parts);
        if let Some(next) = &parts.next {
            let bars = next_bars(next, *is_drawn).unwrap_or("bars not known");
            words += &format!(". Next: {} of {bars}, {}", next.hands, next.how);
        }
        text.line(words);
    }
    if !progress.best.is_empty() {
        let best = progress.best.iter();
        let best: Vec<String> = best
            .map(|(speed, score)| format!("{score} at {speed} %"))
            .collect();
        text.line(format!("Best scores: {}", best.join(", ")));
    }
    if !progress.history.is_empty() {
        text.line("Runs, the last one first:");
        for run in progress.history.iter().rev() {
            text.under(run_when(run));
        }
    }

    let parts = parts.map(|(parts, is_drawn)| {
        let next = parts.next.map(|next| {
            let bars = next_bars(&next, is_drawn);
            json!({"hands": next.hands, "bars": bars, "how": next.how})
        });
        json!({"learned": parts.learnt, "count": parts.parts, "next": next})
    });
    let best = progress.best.iter();
    let best = best.map(|(speed, score)| json!({"speed": speed, "score": score}));
    let steps = progress.ladder.iter();
    let steps = steps.map(|(passage, passed)| json!({"passage": passage, "passed": passed}));
    let reading = progress.reading.iter().flat_map(|(passage, hands)| {
        hands.iter().map(move |(hand, best)| {
            json!({"passage": passage, "hand": hand, "right": best.right, "of": best.of})
        })
    });
    Ok(Told {
        key: "progress",
        json: json!({
            "piece": name,
            "title": player.title,
            "stars": progress.stars,
            "best": best.collect::<Vec<_>>(),
            "parts": parts,
            "steps": steps.collect::<Vec<_>>(),
            "reading": reading.collect::<Vec<_>>(),
            "runs": progress.history.iter().map(run_json).collect::<Vec<_>>(),
        }),
        text,
        more: Vec::new(),
    })
}

/// What the commands name a session by.
fn session_name(piece: &str, file: &str) -> String {
    format!("{piece}/{}", file.trim_end_matches(".jsonl"))
}

fn counts_json(counts: &Counts) -> Value {
    json!({
        "right": counts.right, "late": counts.late, "missed": counts.missed,
        "wrong": counts.wrong, "early": counts.early,
    })
}

/// "5 right, 2 missed": those there are.
fn counts_words(counts: &Counts) -> String {
    let words = [
        (counts.right, "right"),
        (counts.late, "late"),
        (counts.missed, "missed"),
        (counts.wrong, "wrong"),
        (counts.early, "too early"),
    ];
    let words = words.into_iter().filter(|(count, _)| *count > 0);
    let words: Vec<String> = words.map(|(count, of)| format!("{count} {of}")).collect();
    match words.is_empty() {
        true => "nothing judged".to_owned(),
        false => words.join(", "),
    }
}

/// "12 min", "40 s".
fn length(ms: u64) -> String {
    match ms / 1_000 {
        seconds @ 0..60 => format!("{seconds} s"),
        seconds => format!("{} min", seconds / 60),
    }
}

fn hands_words(hands: &[Playing]) -> String {
    let word = |hands: &Playing| match hands {
        Playing::Listen => "listening",
        Playing::Right => "right hand",
        Playing::Left => "left hand",
        Playing::Both => "both hands",
    };
    hands.iter().map(word).collect::<Vec<_>>().join(", ")
}

fn glance_json(piece: &str, title: Option<&str>, glance: &sessions::Glance, state: State) -> Value {
    json!({
        "session": session_name(piece, &glance.name),
        "piece": piece,
        "title": title,
        "started": glance.started,
        "ended": glance.ended,
        "recording": state.recording,
        "closed": state.closed,
        "played_ms": glance.played,
        "hands": glance.hands,
        "speeds": glance.speeds,
        "bars": glance.bars,
        "judged": glance.judged,
        "counts": counts_json(&glance.counts),
    })
}

fn glance_words(glance: &sessions::Glance, state: State) -> String {
    let speeds = glance.speeds.iter().map(|speed| format!("{speed} %"));
    let words = [
        format!("{} played", length(glance.played)),
        hands_words(&glance.hands),
        speeds.collect::<Vec<_>>().join(", "),
        counts_words(&glance.counts),
        match state {
            State {
                recording: Some(true),
                ..
            } => "being recorded".to_owned(),
            State {
                closed: Some(false),
                ..
            } => "cut short".to_owned(),
            _ => String::new(),
        },
    ];
    let words = words.into_iter().filter(|words| !words.is_empty());
    words.collect::<Vec<_>>().join(" \u{b7} ")
}

/// Says that some lines of a session are left out.
fn say_lines_unread(name: &str, session: &Session) {
    if session.unread > 0 {
        let lines = plural(session.unread, "line");
        warn(format!(
            "{lines} of the session {name} cannot be read: left out"
        ));
    }
}

/// The titles of the pieces of the library, by their ids. One that cannot be read costs only them.
fn titles() -> Result<HashMap<String, String>, Fail> {
    let library = Library::open().ok_or_else(homeless)?;
    if let Some(why) = library_unread() {
        warn(format!("{why}: no title is known"));
    }
    let pieces = library.list().into_iter();
    let titles = pieces.map(|piece| (piece.id.clone(), piece.shown_title()));
    Ok(titles.collect())
}

/// How a session stands; none for what cannot be known.
#[derive(Clone, Copy)]
struct State {
    /// Whether it is being recorded.
    recording: Option<bool>,
    /// Whether Gamme ended it itself: false when something cut it ([`Session::was_closed`]).
    closed: Option<bool>,
}

/// What a session says once it is known whether it is still recorded, `read` just before: its window may
/// have ended it in between, and its mark would seem to miss. It is read `again` then, and nothing
/// more is written of it. When it cannot be (it was erased), nothing is said of its end. One that could
/// not be read is read again too: it may have been made just then, its first line written since.
fn settled(
    read: Result<Session, Unread>,
    recording: Option<bool>,
    again: impl FnOnce() -> Result<Session, Unread>,
) -> Result<Session, Unread> {
    match read {
        Ok(read) if read.was_closed(recording) == Some(false) => again().or(Ok(Session {
            ends: false,
            ..read
        })),
        Err(Unread::Damaged(_)) => again(),
        read => read,
    }
}

/// A session's file, and what there is to know of it.
struct Recorded {
    file: String,
    written: Option<u64>,
    /// Whether it is being recorded; none when that cannot be known.
    recording: Option<bool>,
    /// Whether there is nothing in it: a power cut left it as it was made, before anything was played.
    is_empty: bool,
    session: Result<Session, Unread>,
}

impl Recorded {
    /// What the session comes to, when something may have been played or written of it since
    /// that moment. What cannot be read of it is said. `next` waits for the end of one still recorded.
    fn since(&self, piece: &str, since: Option<u64>, next: &mut Next) -> Option<sessions::Glance> {
        let is_recording = self.recording == Some(true);
        let is_since = |at: u64| since.is_none_or(|since| at >= since);
        let is_told = is_recording || is_since(self.written.unwrap_or(0));
        let name = session_name(piece, &self.file);
        let session = match &self.session {
            Ok(session) => session,
            Err(why) => {
                if is_told {
                    warn(format!("{}: left out", unread(&name, why)));
                }
                return None;
            }
        };
        let glance = session.glance(self.file.clone());
        if !is_told && !is_since(glance.ended) {
            return None;
        }
        say_lines_unread(&name, session);
        if is_recording {
            next.tell_again(self.written.unwrap_or(glance.ended));
        }
        Some(glance)
    }

    fn state(&self) -> State {
        let session = self.session.as_ref().ok();
        State {
            recording: self.recording,
            closed: session.and_then(|it| it.was_closed(self.recording)),
        }
    }

    /// When it was; none when it cannot be read. The number its name begins with is its place among
    /// the others, which may be no date.
    fn span(&self) -> Option<Span> {
        let session = self.session.as_ref().ok()?;
        let runs = session.runs.iter();
        Some(Span {
            name: self.file.clone(),
            from: session.started,
            to: session.started.saturating_add(session.length),
            runs: runs.map(|(_, ended)| *ended).collect(),
            says_all: self.state().closed == Some(true),
        })
    }

    /// Whether what cannot be read of it may be a run that ended at `ended` (seconds since the epoch):
    /// one of before its last write, and of after it began when that can be read. Its name is no date.
    fn may_hide(&self, ended: u64) -> bool {
        let written = self.written.unwrap_or(u64::MAX);
        let from = match &self.session {
            Ok(session) if session.unread == 0 => return false,
            // Begun after it was written, it was dated by a wrong clock.
            Ok(session) if session.started <= written => session.started,
            Err(_) if self.is_empty => return false,
            _ => 0,
        };
        (from / 1_000..=written / 1_000).contains(&ended)
    }
}

/// The session of a run that ended at `ended` (seconds since the epoch), one of `count` kept that did:
/// the one that says so, or else the one its time tells ([`history::session_of`]), unless it may be a
/// run of another that cannot be read whole. `spans` are those of `recorded`.
fn session_of<'a>(
    recorded: &'a [Recorded],
    spans: &[Span],
    ended: u64,
    count: usize,
) -> Option<&'a Recorded> {
    let name = &history::session_of(spans, ended, count)?.name;
    let said = spans.iter().flat_map(|it| &it.runs);
    let is_said = said.filter(|run| **run == ended).count() == count;
    let mut others = recorded.iter().filter(|it| it.file != *name);
    if !is_said && others.any(|it| it.may_hide(ended)) {
        return None;
    }
    recorded.iter().find(|it| it.file == *name)
}

/// The sessions of a piece, the oldest first; that they cannot be read is said.
fn recorded(store: &sessions::Store, locks: &Locks, piece: &str) -> Vec<Recorded> {
    let each = match store.each(piece) {
        Ok(each) => each,
        Err(error) => {
            warn(format!("the sessions of {piece} cannot be read: {error}"));
            return Vec::new();
        }
    };
    let folder = paths::sessions().unwrap_or_default().join(piece);
    let each = each.map(|(file, session)| {
        let path = folder.join(&file);
        let recording = locks.is_recording(&path);
        // Before it is read again: one found with something in it has its first line then.
        let is_empty = std::fs::metadata(&path).is_ok_and(|it| it.len() == 0);
        let session = settled(session, recording, || store.session(piece, &file));
        Recorded {
            written: history::written(&path),
            recording,
            is_empty,
            file,
            session,
        }
    });
    each.collect()
}

pub fn sessions_unread(error: io::Error) -> Fail {
    Fail::Failed(format!("the sessions cannot be read: {error}"))
}

fn sessions(piece: Option<&str>, since: Option<u64>) -> Result<Told, Fail> {
    let mut next = Next::from_now();
    let locks = Locks::now();
    let store = sessions::Store::open().ok_or_else(homeless)?;
    let (pieces, titles) = match piece {
        None => (store.recorded().map_err(sessions_unread)?, titles()?),
        Some(name) => {
            let shelf = shelf()?;
            let player = player(&shelf, name)?;
            let titles = player.id.clone().zip(player.title).into_iter().collect();
            (player.id.into_iter().collect(), titles)
        }
    };
    let mut told = Vec::new();
    for piece in pieces {
        for it in recorded(&store, &locks, &piece) {
            if let Some(glance) = it.since(&piece, since, &mut next) {
                told.push((piece.clone(), it.state(), glance));
            }
        }
    }
    told.sort_by(|(_, _, a), (_, _, b)| (a.started, &a.name).cmp(&(b.started, &b.name)));

    let mut text = Text::default();
    for (piece, state, glance) in &told {
        let title = titles.get(piece).map(|title| format!("{title} \u{b7} "));
        text.line(format!(
            "{}  {}{} \u{b7} {}",
            session_name(piece, &glance.name),
            title.unwrap_or_default(),
            when::shown(glance.started),
            glance_words(glance, *state)
        ));
    }
    if told.is_empty() {
        text.line("No session.");
    }
    let json = told.iter().map(|(piece, state, glance)| {
        let title = titles.get(piece).map(String::as_str);
        glance_json(piece, title, glance, *state)
    });
    Ok(Told {
        key: "sessions",
        json: json.collect(),
        text,
        more: vec![("next", json!(next.ms()))],
    })
}

/// An entry of the history: `about` with what every one has. `id` is its own among those of its kind.
fn entry(kind: &str, id: &str, at: Option<u64>, about: Value) -> Value {
    let mut entry = json!({"kind": kind, "id": format!("{kind}:{id}"), "at": at});
    if let (Value::Object(entry), Value::Object(about)) = (&mut entry, about) {
        entry.extend(about);
    }
    entry
}

/// The ids of the pieces that have a progress. One whose removal a crash cut is set aside until a window
/// starts, and is then back as it was: `next` waits for it, as nothing will say that it was written.
fn progressed(store: &progress::Store, next: &mut Next) -> Result<Vec<String>, Fail> {
    let entries = match std::fs::read_dir(store.folder()) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            let why = format!("the progress cannot be read: {error}");
            return Err(Fail::Failed(why));
        }
    };
    let mut ids = Vec::new();
    let names = entries.filter_map(|entry| entry.ok()?.file_name().into_string().ok());
    for name in names {
        if let Some((was, _)) = progress::forgotten(&name) {
            let written = |name: &str| history::written(&store.folder().join(name));
            // It may be put back, or gone for good, just now.
            if let Some(at) = written(&name).or_else(|| written(was)) {
                next.tell_again(at);
            }
        } else if let Some(id) = name.strip_suffix(".json").filter(|id| library::is_id(id)) {
            ids.push(id.to_owned());
        }
    }
    Ok(ids)
}

/// How many of `runs` ended in the same second as `run`.
fn count_with(runs: &[Run], run: &Run) -> usize {
    runs.iter().filter(|it| it.at == run.at).count()
}

/// What the history has of the steps passed and of the best results on the notes one by one: those kept
/// with their time, each at its own. Whether there are others.
fn learned_told(
    piece: &str,
    title: Option<&str>,
    progress: &Progress,
    is_told: impl Fn(u64) -> bool,
    entries: &mut Vec<(u64, Value, String)>,
) -> bool {
    let of = title.unwrap_or(piece);
    let mut is_undated = false;
    let mut tell = |kind: &str, id: String, at: Option<u64>, about: Value, words: String| {
        let Some(at) = at else {
            is_undated = true;
            return;
        };
        if !is_told(at) {
            return;
        }
        let mut about = about;
        about["piece"] = json!(piece);
        about["title"] = json!(title);
        let id = format!("{piece}/{id}");
        let words = format!("{of} \u{b7} {words}");
        entries.push((at, entry(kind, &id, Some(at), about), words));
    };
    for (passage, passed) in &progress.ladder {
        for step in passed {
            let id = format!("{passage}/{step}");
            let about = json!({"passage": passage, "step": step});
            let words = format!("step {} of bars {passage} passed", u64::from(*step) + 1);
            let at = progress.step_at(passage, *step);
            tell("step", id, at, about, words);
        }
    }
    for (passage, hands) in &progress.reading {
        for (hand, best) in hands {
            let at = progress.reading_at(passage, hand);
            // A better one later is another.
            let id = format!("{passage}/{hand}/{}", at.unwrap_or(0));
            let (right, of) = (best.right, best.of);
            let about = json!({"passage": passage, "hand": hand, "right": right, "of": of});
            let words = format!("notes of bars {passage} one by one: {right} of {of} right");
            tell("reading", id, at, about, words);
        }
    }
    is_undated
}

/// What the history has of a piece's runs: each with its session when one alone may have it, then what it
/// won. A file saved since the moment asked is given whole: a run may have been saved long after it ended.
fn runs_told(
    piece: &str,
    title: Option<&str>,
    progress: &Progress,
    recorded: &[Recorded],
    is_told: impl Fn(u64) -> bool,
    entries: &mut Vec<(u64, Value, String)>,
) {
    let of = title.unwrap_or(piece);
    let spans: Vec<Span> = recorded.iter().filter_map(Recorded::span).collect();
    let won = history::won(progress);
    let mut before = None;
    for (n, run) in progress.history.iter().enumerate() {
        let count = count_with(&progress.history, run);
        let file = session_of(recorded, &spans, run.at, count);
        let session = file.map(|it| it.file.as_str());
        let way = file.and_then(|it| history::way(it.session.as_ref().ok()?, it.written, run.at));
        // Two runs are not the same one of a session.
        let one = way.as_ref().map(|way| (session, way.run));
        let way = way.filter(|_| one != before);
        before = one.or(before);
        // What was kept with the run, or else what its session tells.
        let way = way.map(|way| How {
            hands: way.hands,
            bars: way.bars,
        });
        let way = progress.how(n).or(way);
        if !is_told(run.at) {
            continue;
        }

        let same = progress.history[..n].iter().filter(|it| it.at == run.at);
        let id = match same.count() {
            0 => format!("{piece}/{}", run.at),
            more => format!("{piece}/{}-{}", run.at, more + 1),
        };
        let at = ms(run.at);
        let mut about = run_json(run);
        about["piece"] = json!(piece);
        about["title"] = json!(title);
        about["session"] = json!(session.map(|file| session_name(piece, file)));
        about["hands"] = json!(way.as_ref().map(|way| way.hands));
        about["bars"] = json!(way.as_ref().map(|way| &way.bars));
        let mut words = vec![of.to_owned(), "run to the end".to_owned()];
        words.extend(way.map(|way| hands_words(&[way.hands])));
        words.push(run_words(run));
        let words = words.join(" \u{b7} ");
        entries.push((at, entry("run", &id, Some(at), about), words));

        for (_, won) in won.iter().filter(|(of, _)| *of == n) {
            let (kind, about, words) = match won {
                Won::Best {
                    speed,
                    score,
                    before,
                } => (
                    "best",
                    json!({"speed": speed, "score": score, "before": before}),
                    format!("best score at {speed} % speed: {score} points"),
                ),
                Won::Stars { stars, before } => (
                    "stars",
                    json!({"stars": stars, "before": before}),
                    plural(usize::from(*stars), "star"),
                ),
            };
            let mut about = about;
            about["piece"] = json!(piece);
            about["title"] = json!(title);
            let words = format!("{of} \u{b7} {words}");
            entries.push((at, entry(kind, &id, Some(at), about), words));
        }
    }
}

fn history(since: Option<u64>) -> Result<Told, Fail> {
    let mut next = Next::from_now();
    let locks = Locks::now();
    let store = sessions::Store::open().ok_or_else(homeless)?;
    let kept = progress::Store::open().ok_or_else(homeless)?;
    let titles = titles()?;
    let is_since = |at: u64| since.is_none_or(|since| at >= since);
    let is_saved = |file: &str| {
        let written = history::written(&kept.folder().join(file));
        written.is_some_and(is_since)
    };
    let mut pieces: BTreeSet<String> = progressed(&kept, &mut next)?.into_iter().collect();
    pieces.extend(store.recorded().map_err(sessions_unread)?);

    // When each was, for their order: a day has no moment, and is put at its end.
    let mut entries: Vec<(u64, Value, String)> = Vec::new();
    let mut undated = Vec::new();
    for piece in &pieces {
        let title = titles.get(piece).map(String::as_str);
        let recorded = recorded(&store, &locks, piece);
        for it in &recorded {
            let Some(glance) = it.since(piece, since, &mut next) else {
                continue;
            };
            let about = glance_json(piece, title, &glance, it.state());
            let id = session_name(piece, &glance.name);
            let words = glance_words(&glance, it.state());
            let words = format!("{} \u{b7} {words}", title.unwrap_or(piece));
            let at = glance.started;
            entries.push((at, entry("session", &id, Some(at), about), words));
        }
        let is_saved = is_saved(&format!("{piece}.json"));
        let progress = kept.load(piece);
        let is_told = |at: u64| is_saved || is_since(at);
        let is_undated = learned_told(piece, title, &progress, is_told, &mut entries);
        if is_saved {
            say_trouble(piece, &progress);
            if is_undated {
                undated.push(piece);
            }
        }
        // It ended within its second.
        let is_told = |at: u64| is_saved || is_since(ms(at).saturating_add(999));
        runs_told(piece, title, &progress, &recorded, is_told, &mut entries);
    }

    let daily = daily::Kept::read(&kept, &daily::Clock::local());
    let is_saved = is_saved(daily::FILE);
    if is_saved {
        say_daily(&daily);
    }
    for day in daily.days {
        let ended = u64::try_from(day.ended).unwrap_or(0).saturating_mul(1_000);
        if !is_saved && !is_since(ended) {
            continue;
        }
        let about = json!({
            "date": day.date, "played_ms": day.ms, "minutes": (day.goal > 0).then_some(day.goal),
            "reached": day.reached, "reached_at": day.reached_at,
        });
        let goal = match (day.goal, day.reached) {
            (0, _) => String::new(),
            (goal, true) => {
                let at = day.reached_at.map(|at| format!(" at {}", when::shown(at)));
                format!(", the goal of {goal} min reached{}", at.unwrap_or_default())
            }
            (goal, false) => format!(", of a goal of {goal} min"),
        };
        let words = format!("The day of {}: {} played{goal}", day.date, length(day.ms));
        entries.push((ended, entry("day", &day.date, None, about), words));
    }
    entries.sort_by_key(|(at, ..)| *at);

    let mut text = Text::default();
    for (at, entry, words) in &entries {
        // What was only saved since then is for a program to compare.
        if entry["kind"] == "session" || is_since(at.saturating_add(999)) {
            text.line(match entry["at"].is_null() {
                true => words.clone(),
                false => format!("{}  {words}", when::shown(*at)),
            });
        }
    }
    if text.0.is_empty() {
        text.line("Nothing played.");
    }
    Ok(Told {
        key: "history",
        json: entries.into_iter().map(|(_, entry, _)| entry).collect(),
        text,
        more: vec![
            ("next", json!(next.ms())),
            (
                "undated",
                json!({
                    "kinds": ["steps", "reading"], "command": "gamme progress show",
                    "pieces": undated,
                }),
            ),
        ],
    })
}

/// Why a session gives nothing.
fn unread(name: &str, why: &Unread) -> String {
    match why {
        Unread::Newer => format!("the session {name} is of a newer Gamme"),
        Unread::Damaged(error) => format!("the session {name} cannot be read ({error})"),
    }
}

/// The runs kept of `piece` that ended during the session in `file`, with the figures they were kept with.
fn runs_of(piece: &str, file: &str, recorded: &[Recorded]) -> Vec<Run> {
    let Some(progress) = progress::Store::open() else {
        return Vec::new();
    };
    let progress = progress.load(piece);
    say_trouble(piece, &progress);
    let spans: Vec<Span> = recorded.iter().filter_map(Recorded::span).collect();
    let runs = &progress.history;
    let is_its = |run: &&Run| {
        let session = session_of(recorded, &spans, run.at, count_with(runs, run));
        session.is_some_and(|it| it.file == file)
    };
    runs.iter().filter(is_its).cloned().collect()
}

fn session(piece: &str, name: &str, with_notes: bool) -> Result<Told, Fail> {
    let locks = Locks::now();
    let store = sessions::Store::open().ok_or_else(homeless)?;
    let file = format!("{name}.jsonl");
    let name = session_name(piece, &file);
    let recorded = recorded(&store, &locks, piece);
    let kept = recorded.iter().find(|it| it.file == file).ok_or_else(|| {
        Fail::Failed(format!(
            "there is no session {name}: `gamme sessions` names those there are"
        ))
    })?;
    let state = kept.state();
    let session = kept.session.as_ref();
    let session = session.map_err(|why| Fail::Failed(unread(&name, why)))?;
    let runs = runs_of(piece, &file, &recorded);
    say_lines_unread(&name, session);
    let glance = session.glance(file);
    let kept = Library::open().and_then(|library| library.piece(piece));
    let title = kept.map(|piece| piece.shown_title());
    let bars = session.bars();
    let most_missed = run_end::most_missed(&session.judgements());

    let mut text = Text::default();
    text.line(title.as_deref().unwrap_or(piece));
    text.line(&name);
    text.line(format!(
        "{} \u{b7} {}",
        when::shown(glance.started),
        glance_words(&glance, state)
    ));
    match runs.is_empty() {
        true => text.line("No run to the end is known, so no accuracy"),
        false => {
            text.line("Runs to the end:");
            runs.iter().for_each(|run| text.under(run_when(run)));
        }
    }
    if !most_missed.is_empty() {
        let bars = most_missed.iter();
        let bars: Vec<String> = bars
            .map(|faults| format!("bar {}", session.bar(faults.measure as u32)))
            .collect();
        text.line(format!("Most mistakes: {}", bars.join(", ")));
    }
    if !bars.is_empty() {
        text.line("By bar:");
    }
    for bar in &bars {
        let hands = [
            ("right hand", &bar.right),
            ("left hand", &bar.left),
            ("either hand", &bar.either),
        ];
        let hands = hands.into_iter();
        let hands = hands.filter(|(_, counts)| **counts != Counts::default());
        let hands: Vec<String> = hands
            .map(|(hand, counts)| format!("{hand}: {}", counts_words(counts)))
            .collect();
        text.under(format!(
            "bar {} \u{b7} {}",
            bar.name,
            hands.join(" \u{b7} ")
        ));
    }

    let mut json = glance_json(piece, title.as_deref(), &glance, state);
    json["runs"] = runs.iter().map(run_json).collect();
    let by_bar = bars.iter().map(|bar| {
        json!({
            "bar": bar.name,
            "measure": bar.first,
            "right_hand": counts_json(&bar.right),
            "left_hand": counts_json(&bar.left),
            "either_hand": counts_json(&bar.either),
        })
    });
    json["by_bar"] = by_bar.collect();
    let faults = most_missed.iter().map(|faults| {
        json!({
            "bar": session.bar(faults.measure as u32),
            "measure": faults.measure,
            "missed": faults.missed,
            "wrong": faults.wrong,
            "late": faults.late,
        })
    });
    json["most_missed"] = faults.collect();
    if with_notes {
        let names = kept_settings().note_names;
        text.line("Notes:");
        for note in &session.notes {
            text.under(note_words(session, note, names));
        }
        let notes = session.notes.iter().map(|note| {
            json!({
                "at": note.at,
                "key": note.key,
                "velocity": note.velocity,
                "bar": session.bar(note.measure),
                "measure": note.measure,
                "run": note.run,
                "pass": note.pass,
                "ms": note.ms,
                "hand": note.hand,
                "grade": note.grade,
                "offset": note.offset,
            })
        });
        json["notes"] = notes.collect();
    }
    Ok(Told {
        key: "session",
        json,
        text,
        more: Vec::new(),
    })
}

/// "1.0 s · bar 1 · C 72 · right hand · perfect · 12 ms".
fn note_words(session: &Session, note: &sessions::Note, names: NoteNames) -> String {
    use crate::timeline::Hand;

    let grade = note.grade.map(|grade| json!(grade));
    let mut words = vec![
        format!("{}.{} s", note.at / 1_000, note.at % 1_000 / 100),
        format!("bar {}", session.bar(note.measure)),
        format!("{} {}", key_name(note.key, names), note.key),
    ];
    words.extend(note.hand.map(|hand| match hand {
        Hand::Right => "right hand".to_owned(),
        Hand::Left => "left hand".to_owned(),
    }));
    words.push(match grade.as_ref().and_then(Value::as_str) {
        Some(_) if note.is_early() => "too early".to_owned(),
        Some(grade) => grade.to_owned(),
        None => "not judged".to_owned(),
    });
    words.extend(note.offset.map(|offset| format!("{offset} ms")));
    words.join(" \u{b7} ")
}

/// Says that not all of the days could be read.
fn say_daily(kept: &daily::Kept) {
    if let Some(trouble) = kept.trouble {
        warn(format!(
            "daily.json {trouble}: what can be read of it is given"
        ));
    }
}

pub fn goal() -> Result<Told, Fail> {
    let store = progress::Store::open().ok_or_else(homeless)?;
    let kept = daily::Kept::read(&store, &daily::Clock::local());
    say_daily(&kept);
    let mark = |mark: DayMark| match mark {
        DayMark::Played => "played",
        DayMark::Today => "today",
        DayMark::Open => "open",
    };
    let week = kept.look.week.iter().zip(&kept.week);
    let week: Vec<Value> = week
        .map(|(day, (date, ms))| {
            json!({"date": date, "day": day.name, "mark": mark(day.mark), "played_ms": ms})
        })
        .collect();

    let mut text = Text::default();
    if kept.goal == 0 {
        text.line("No daily goal.");
    } else {
        text.line(&kept.look.today);
        text.line(format!(
            "Streak: {}, the best {}",
            plural(kept.streak, "day"),
            plural(kept.best, "day")
        ));
        let days = kept.look.week.iter();
        let days: Vec<String> = days
            .map(|day| format!("{} {}", day.name, mark(day.mark)))
            .collect();
        text.line(days.join(" \u{b7} "));
    }
    let (date, played, reached) = &kept.today;
    Ok(Told {
        key: "goal",
        json: json!({
            "minutes": (kept.goal > 0).then_some(kept.goal),
            "today": {"date": date, "played_ms": played, "reached": reached},
            "streak": kept.streak,
            "best_streak": kept.best,
            "week": week,
        }),
        text,
        more: Vec::new(),
    })
}

/// The settings kept: the defaults for those that cannot be read, which is said, as in the window.
fn kept_settings() -> Settings {
    config::load().0
}

/// The channel new versions come from: none for a build made by hand, which follows none.
fn channel() -> Option<String> {
    let here = Here::new().filter(|here| !here.is_local())?;
    Some(here.following().channel)
}

pub fn settings() -> Told {
    let settings = kept_settings();
    for (key, read_as) in settings.read_otherwise() {
        warn(format!("settings.json: {key} is read as {read_as}"));
    }
    let colours = paths::state().map(|state| appearance::read(&state));
    let colours = colours.unwrap_or_else(|| Ok(Default::default()));
    let colours = colours.unwrap_or_else(|why| {
        warn(format!(
            "the kept appearance cannot be read, the default is given: {why}"
        ));
        Default::default()
    });
    let effects = settings.effects;
    let without = Effect::ALL.into_iter();
    let without = without.filter(|effect| !effects.chosen(*effect));
    let without: Vec<&str> = without.map(Effect::id).collect();
    let json = json!({
        "piano": settings.font().id,
        "midi_out": settings.midi_out,
        "midi_in": settings.midi_in,
        "touch": settings.touch.id(),
        "latency_ms": settings.latency_ms,
        "effects": {"strength": effects.strength.id(), "without": without},
        "note_names": settings.note_names.id(),
        "key_names": settings.key_names,
        "hands": settings.hands,
        "check_updates": settings.check_updates,
        "channel": channel(),
        "colours": colours.colours,
        "shade": colours.shade,
    });

    let yes = |on: bool| if on { "yes" } else { "no" };
    let mut text = Text::default();
    let output = settings.midi_out.as_deref().unwrap_or("this computer");
    text.line(format!("Sound: {output}"));
    text.line(format!("Built-in piano: {}", settings.font().id));
    let input = settings.midi_in.as_deref().unwrap_or("any piano");
    text.line(format!("Keys: {input}"));
    text.line(format!("Touch: {}", settings.touch.name()));
    text.line(format!("Latency: {} ms", settings.latency_ms));
    text.line(format!("Light and sparks: {}", effects.strength.id()));
    text.line(format!("Notes named: {}", settings.note_names.name()));
    text.line(format!("Names on the keys: {}", yes(settings.key_names)));
    text.line(format!("Hands on the keys: {}", yes(settings.hands)));
    text.line(format!(
        "Look for new versions: {}",
        yes(settings.check_updates)
    ));
    if let Some(channel) = json["channel"].as_str() {
        text.line(format!("Channel of the new versions: {channel}"));
    }
    let of = |key: &str| json[key].as_str().unwrap_or_default().to_owned();
    text.line(format!("Colours: {}, {}", of("colours"), of("shade")));
    Told {
        key: "settings",
        json,
        text,
        more: Vec::new(),
    }
}

fn repositories() -> Result<Told, Fail> {
    let shelf = shelf()?;
    let mut text = Text::default();
    for source in &shelf.sources {
        let read = source.list.is_some();
        let (here, count) = shelf.count(&source.id);
        text.line(format!(
            "{}  {} \u{b7} {} \u{b7} {}",
            source.id,
            source.name(),
            source.address.short(),
            match read {
                true => format!("{here} of {count} pieces downloaded"),
                false => "its list was not read yet".to_owned(),
            }
        ));
    }
    let sources = shelf.sources.iter();
    Ok(Told {
        key: "repositories",
        json: sources.map(|it| repository_json(&shelf, it)).collect(),
        text,
        more: Vec::new(),
    })
}

pub fn repository_json(shelf: &Shelf, source: &Repository) -> Value {
    let (here, count) = shelf.count(&source.id);
    json!({
        "repository": source.id,
        "name": source.name(),
        "address": source.address.as_str(),
        "own": source.own(),
        // Gamme's own is there without being added.
        "added": (source.added_at > 0).then(|| ms(source.added_at)),
        "read": source.read_at.map(ms),
        "pieces": source.list.is_some().then_some(count),
        "downloaded": here,
    })
}

/// The MIDI ports seen, and what the settings make of them. They are listed, never connected to.
fn midi(ports: &dyn Ports, settings: &Settings) -> Value {
    let Some(inputs) = ports.input_list() else {
        // The system cannot be asked: that is not to have none.
        return json!({"inputs": null, "outputs": null});
    };
    let outputs = ports.outputs();
    let listened = midi_in::wanted(&inputs, settings.midi_in.as_deref());
    let saved = settings.midi_out.as_deref();
    let chosen = saved.and_then(|saved| midi_out::find(&outputs, saved));
    let told = |ports: &[PortInfo], word: &str, is: &dyn Fn(&PortInfo) -> bool| -> Value {
        let names = midi_out::keys(ports).into_iter();
        let ports = names.zip(ports);
        ports
            .map(|(name, port)| json!({"name": name, word: is(port)}))
            .collect()
    };
    json!({
        "inputs": told(&inputs, "listened", &|port| listened.contains(&port)),
        "outputs": told(&outputs, "chosen", &|port| chosen == Some(port)),
    })
}

fn midi_told(ports: &dyn Ports, settings: &Settings) -> Told {
    let json = midi(ports, settings);
    let mut text = Text::default();
    for (side, title, word, used) in [
        ("inputs", "MIDI inputs", "listened", "listened to"),
        ("outputs", "MIDI outputs", "chosen", "chosen"),
    ] {
        match json[side].as_array() {
            None => text.line(format!("{title}: the system cannot be asked")),
            Some(ports) if ports.is_empty() => text.line(format!("{title}: none")),
            Some(ports) => {
                text.line(format!("{title}:"));
                for port in ports {
                    let name = port["name"].as_str().unwrap_or_default();
                    text.under(match port[word].as_bool() {
                        Some(true) => format!("{name} \u{b7} {used}"),
                        _ => name.to_owned(),
                    });
                }
            }
        }
    }
    Told {
        key: "midi",
        json,
        text,
        more: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::midi_out::testing::FakePorts;

    #[test]
    fn the_ports_are_named_as_the_settings_name_them() {
        let ports = FakePorts::new(
            &["Digital Piano MIDI 1 20:0"],
            &[
                "Keystation MIDI 1 40:0",
                "Keystation MIDI 1 41:0",
                "Midi Through:Midi Through Port-0 42:0",
            ],
        );
        let mut settings = Settings::default();
        let input = |name: &str, listened: bool| json!({"name": name, "listened": listened});
        let through = "Midi Through:Midi Through Port-0";
        assert_eq!(
            midi(&ports, &settings),
            json!({
                "inputs": [
                    input("Keystation MIDI 1", true),
                    input("Keystation MIDI 1 (2)", true),
                    input(through, false),
                ],
                "outputs": [{"name": "Digital Piano MIDI 1", "chosen": false}],
            })
        );
        settings.midi_in = Some("Keystation MIDI 1 (2)".to_owned());
        settings.midi_out = Some("Digital Piano MIDI 1".to_owned());
        assert_eq!(
            midi(&ports, &settings),
            json!({
                "inputs": [
                    input("Keystation MIDI 1", false),
                    input("Keystation MIDI 1 (2)", true),
                    input(through, false),
                ],
                "outputs": [{"name": "Digital Piano MIDI 1", "chosen": true}],
            })
        );
        assert_eq!(ports.input_connections() + ports.connections(), 0);
    }

    #[test]
    fn ports_that_cannot_be_asked_for_are_not_told_as_none() {
        let ports = FakePorts::new(&[], &[]);
        ports.cannot_look();
        let told = midi(&ports, &Settings::default());
        assert_eq!(told, json!({"inputs": null, "outputs": null}));
    }

    #[test]
    fn the_bars_that_could_not_be_engraved_are_not_guessed() {
        let next = learning::Next {
            hands: "both hands",
            bars: "bars 1 to 4".to_owned(),
            from: "bar 1".to_owned(),
            how: "slowly".to_owned(),
            waits: true,
            at: 0.,
        };
        assert_eq!(next_bars(&next, true), Some("bars 1 to 4"));
        assert_eq!(next_bars(&next, false), None);
    }

    /// Its window ended it between the look at the file and the one at the locks.
    #[test]
    fn a_session_closed_while_it_is_read_is_not_said_to_be_cut() {
        let read = |end: Option<u64>| Session {
            ends: true,
            end,
            ..Session::default()
        };
        let closed = |recording: Option<bool>, again: Option<u64>| {
            let session = settled(Ok(read(None)), recording, || Ok(read(again)));
            session.unwrap().was_closed(recording)
        };
        assert_eq!(closed(Some(false), Some(9)), Some(true));
        assert_eq!(closed(Some(false), None), Some(false));
        for recording in [Some(true), None] {
            assert_eq!(closed(recording, None), None, "it may go on");
        }
        // Erased since: what was read of it is given.
        let gone = || Err(io::Error::from(io::ErrorKind::NotFound).into());
        let kept = settled(Ok(read(None)), Some(false), gone).unwrap();
        assert_eq!(kept.was_closed(Some(false)), None);
    }

    #[test]
    fn a_session_begun_while_it_is_read_is_read_again() {
        let empty = Err(io::Error::from(io::ErrorKind::InvalidData).into());
        let read = settled(empty, Some(true), || Ok(Session::default()));
        assert!(read.is_ok(), "it is said to be damaged");
    }

    /// A session over, last written at `written`.
    fn kept(file: &str, written: u64, session: Result<Session, Unread>) -> Recorded {
        Recorded {
            file: file.to_owned(),
            written: Some(written),
            recording: Some(false),
            is_empty: false,
            session,
        }
    }

    /// One of a minute, of an older Gamme: it says none of its runs.
    fn older(started: u64) -> Recorded {
        let session = Session {
            started,
            length: 60_000,
            ..Session::default()
        };
        kept(
            &format!("{started}-77-1.jsonl"),
            started + 60_000,
            Ok(session),
        )
    }

    fn damaged(file: &str, written: u64) -> Recorded {
        let error = io::Error::from(io::ErrorKind::InvalidData);
        kept(file, written, Err(error.into()))
    }

    /// The file given the only run that ended at `ended`.
    fn given(recorded: &[Recorded], ended: u64) -> Option<&str> {
        let spans: Vec<Span> = recorded.iter().filter_map(Recorded::span).collect();
        session_of(recorded, &spans, ended, 1).map(|it| it.file.as_str())
    }

    #[test]
    fn a_session_that_cannot_be_read_is_not_dated_by_its_name() {
        let all = [damaged("1000000-77-0.jsonl", 9_000_000)];
        assert_eq!(
            given(&all, 3_000),
            None,
            "a run is given to a session by the number of its name"
        );
        // Its name puts it after that run, which may be its own all the same.
        let all = [older(2_000_000), damaged("3000000-77-2.jsonl", 9_000_000)];
        assert_eq!(given(&all, 2_030), None, "its name is taken for a date");
    }

    #[test]
    fn a_run_that_may_be_of_a_session_that_cannot_be_read_is_given_to_no_other() {
        let its = Some("2000000-77-1.jsonl");
        let mut all = [damaged("1000000-77-0.jsonl", 9_000_000), older(2_000_000)];
        assert_eq!(given(&all, 2_030), None, "it is given to a neighbour");
        // A session that says the run has it for sure.
        all[1].session.as_mut().unwrap().runs = vec![(0, 2_030)];
        assert_eq!(given(&all, 2_030), its, "what a session says is in doubt");
        all[1] = older(2_000_000);
        // Nothing was written of it since.
        all[0].written = Some(2_029_000);
        assert_eq!(given(&all, 2_030), its, "a run of after its last write");
        all[0] = damaged("1000000-77-0.jsonl", 9_000_000);
        all[0].is_empty = true;
        assert_eq!(given(&all, 2_030), its, "an empty file has no run");
    }

    #[test]
    fn a_session_cut_in_its_last_line_hides_no_run_of_before_it() {
        let home = tempfile::tempdir().unwrap();
        let piece = "0123456789abcdef01234567";
        let file = "5000000-77-2.jsonl";
        let store = sessions::Store::at(home.path().join("sessions"));
        let folder = home.path().join("sessions").join(piece);
        std::fs::create_dir_all(&folder).unwrap();
        let head = json!({"session": {"version": 1, "piece": piece, "started": 5_000_000}});
        let lines = format!("{head}\n{{\"bar\":{{\"at\":0,\"measure\":0}}}}\n{{\"run\":{{\"at\":");
        std::fs::write(folder.join(file), lines).unwrap();
        let cut = store.session(piece, file).unwrap();
        assert_eq!((cut.started, cut.unread), (5_000_000, 1));

        // Another window had one open, which the cut one was written after.
        let mut all = [
            older(2_000_000),
            older(5_100_000),
            kept(file, 5_200_000, Ok(cut)),
        ];
        let before = Some("2000000-77-1.jsonl");
        assert_eq!(
            given(&all, 2_030),
            before,
            "it hides one of before it began"
        );
        assert_eq!(given(&all, 5_140), None, "its run is given to a neighbour");
        // A wrong clock says that it began after it was written: that is no date.
        all[2].session.as_mut().unwrap().started = 9_000_000;
        assert_eq!(given(&all, 2_030), None, "a wrong clock dates it");
    }

    #[test]
    fn a_text_acts_on_no_terminal() {
        let mut text = Text::default();
        text.under("A \u{1b}[31mred\u{7} title\nof two lines");
        assert_eq!(text.0.lines().count(), 1);
        assert!(!text.0.contains(['\u{1b}', '\u{7}']), "{:?}", text.0);
    }
}
