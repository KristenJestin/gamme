//! The commands that change what Gamme keeps, without a window: its pieces, its repositories, its settings,
//! the daily goal, the recorded sessions and the exercises prepared for the player. Playing has none. `docs/cli.md` describes them.
//!
//! - **They do what the window does**, by the same functions, with the same checks and in the same turns
//!   among the Gammes open (`library.rs`, `repositories.rs`, `config.rs`, `daily.rs`, `sessions.rs`). A
//!   window that is open sees the change by looking at the files.
//! - **What erases asks first**, or takes `--yes`. With nobody to ask, it refuses.
//! - **Of several things asked, one that fails stops none of the others**: what was done and what was not
//!   are both said, and the command fails.

use std::io::{IsTerminal as _, stderr, stdin};
use std::path::PathBuf;
use std::process::ExitCode;

use serde_json::{Value, json};

use crate::appearance::{self, Colours, Shade};
use crate::cli::{self, Fail, Text, Told, find, homeless, listed, no_piece, warn};
use crate::config::{self, Settings};
use crate::daily::{self, GOALS};
use crate::exercises::{self, Wanted};
use crate::latency::LIMIT_MS;
use crate::library::{self, Library};
use crate::midi_out::{self, Alsa, Ports};
use crate::piece_file::shown;
use crate::piece_list::{place, places, to_keep};
use crate::play_view::SPEEDS;
use crate::practice::Playing;
use crate::repositories::{Leaving, Repository, Step};
use crate::repositories_page::{REMOVAL, leaving_words, why};
use crate::repository::LEVELS;
use crate::shelf::{Row, Shelf, Stand, not_removed, pieces, said};
use crate::shelf_view::removal_words;
use crate::spelling::NoteNames;
use crate::touch::Touch;
use crate::update::Here;
use crate::web::Cancel;
use crate::{paths, progress, sessions, soundfont};

pub const USAGE: &str = "usage: gamme pieces add <file>... [--json]
       gamme pieces download <piece> | --level <1 to 5> | --repository <repository> [--json]
       gamme pieces update [<piece>] [--json]
       gamme pieces remove <piece> [--yes] [--json]
       gamme repositories add <address> [--json]
       gamme repositories check [<repository>] [--json]
       gamme repositories remove <repository> [--with-pieces | --with-progress] [--yes] [--json]
       gamme settings set <setting> <value> [--json]
       gamme goal set <minutes> | gamme goal off [--json]
       gamme sessions erase <piece> | --all [--yes] [--json]
       gamme exercises prepare <piece> --bars <first>-<last> --hands right|left|both
                               --speed 25|50|75|100 [--wait] --why <sentence> [--json]
       gamme exercises remove <exercise> [--yes] [--json]

Change what Gamme keeps, as its window does. A window that is open shows it by itself.
`update` takes the new file of a piece, or of every piece that has one. `check` reads the lists again.
`remove` leaves the downloaded pieces of a repository; --with-pieces removes them too, and
--with-progress removes them and what was learned of them.
`prepare` offers an exercise on the home page: these bars of a piece, as its score numbers them, with a
sentence of 200 characters at most that says why. With --wait, the music waits for each note.
`set` names a setting as `gamme settings --json` does, and says what it takes when it is given another.
What removes or erases asks first; --yes answers, and is needed with --json or without a terminal.";

/// The words that make a command one of these.
const VERBS: [(&str, &[&str]); 6] = [
    ("pieces", &["add", "download", "update", "remove"]),
    ("repositories", &["add", "check", "remove"]),
    ("settings", &["set"]),
    ("goal", &["set", "off"]),
    ("sessions", &["erase"]),
    ("exercises", &["prepare", "remove"]),
];

/// Whether `command` is asked to change something.
pub fn is_asked(command: &str, args: &[String]) -> bool {
    let verb = args.iter().find(|arg| !arg.starts_with('-'));
    let of = |(of, verbs): &(&str, &[&str])| {
        *of == command && verb.is_some_and(|verb| verbs.contains(&verb.as_str()))
    };
    VERBS.iter().any(of)
}

/// Which pieces to download.
#[derive(Clone, Debug, PartialEq)]
enum Which {
    Piece(String),
    Level(u8),
    Repository(String),
}

#[derive(Debug, PartialEq)]
enum Asked {
    Help,
    Add(Vec<PathBuf>),
    Download(Which),
    Update(Option<String>),
    Remove(String),
    AddRepository(String),
    Check(Option<String>),
    RemoveRepository(String, Leaving),
    Set(String, String),
    Goal(u32),
    /// The sessions of one piece, or all.
    Erase(Option<String>),
    /// An exercise on a piece.
    Prepare(String, Wanted),
    /// The exercise of this id is taken back.
    TakeBack(String),
}

/// What was given of an exercise to prepare.
#[derive(Default)]
struct Given {
    bars: Option<(String, String)>,
    hands: Option<Playing>,
    speed: Option<u32>,
    wait: bool,
    why: Option<String>,
}

impl Given {
    /// Takes the value of one of its options.
    fn put(&mut self, option: &str, value: String) -> Result<(), Fail> {
        match option {
            "--bars" => {
                let (first, last) = value.split_once('-').unwrap_or((&value, &value));
                let (first, last) = (first.trim(), last.trim());
                if first.is_empty() || last.is_empty() {
                    return wrong(format!("--bars is a bar or two, such as 5-8, not {value}"));
                }
                self.bars = Some((first.to_owned(), last.to_owned()));
            }
            "--hands" => {
                let hands = [
                    ("right", Playing::Right),
                    ("left", Playing::Left),
                    ("both", Playing::Both),
                ];
                self.hands = Some(one_of(option, &value, &hands)?);
            }
            "--speed" => match value.parse() {
                Ok(speed) if SPEEDS.contains(&speed) => self.speed = Some(speed),
                _ => {
                    let speeds = SPEEDS.map(|speed| speed.to_string());
                    let speeds = any_of(&speeds.each_ref().map(String::as_str));
                    return wrong(format!("--speed is {speeds} percent, not {value}"));
                }
            },
            _ => self.why = Some(exercises::reason(&value).map_err(Fail::Use)?),
        }
        Ok(())
    }

    /// All of it, or the option that misses.
    fn whole(self) -> Result<Wanted, &'static str> {
        Ok(Wanted {
            bars: self.bars.ok_or("--bars")?,
            hands: self.hands.ok_or("--hands")?,
            speed: self.speed.ok_or("--speed")?,
            wait: self.wait,
            why: self.why.ok_or("--why")?,
        })
    }
}

#[derive(Debug, PartialEq)]
struct Order {
    asked: Asked,
    as_json: bool,
    yes: bool,
}

/// What a command did, and whether something of it failed.
struct Outcome {
    told: Told,
    failed: bool,
}

impl Outcome {
    fn done(key: &'static str, json: Value, text: Text) -> Self {
        Self {
            told: Told {
                key,
                json,
                text,
                more: Vec::new(),
            },
            failed: false,
        }
    }

    /// The same, with what was not done, each said on the error output too.
    fn but(mut self, failed: Vec<Value>) -> Self {
        self.failed = !failed.is_empty();
        self.told.more.push(("failed", failed.into()));
        self
    }
}

pub fn run(command: &str, args: Vec<String>) -> ExitCode {
    let order = match parse(command, args) {
        Ok(order) => order,
        Err(why) => return cli::end(command, Err(why)),
    };
    if order.asked == Asked::Help {
        return cli::end(command, Ok(format!("{USAGE}\n")));
    }
    let as_json = order.as_json;
    match act(order) {
        Ok(Outcome { told, failed }) => {
            let written = cli::end(command, Ok(told.said(as_json)));
            if failed { ExitCode::FAILURE } else { written }
        }
        Err(why) => cli::end(command, Err(why)),
    }
}

fn act(order: Order) -> Result<Outcome, Fail> {
    let Order {
        asked,
        as_json,
        yes,
    } = order;
    let agree = |words: &[String]| match yes {
        true => Ok(()),
        false => ask(words, as_json),
    };
    match asked {
        Asked::Help => Err(Fail::Use("it was not told what to do".to_owned())),
        Asked::Add(files) => add(&Library::open().ok_or_else(homeless)?, &files),
        Asked::Download(which) => download(&cli::shelf()?, &which),
        Asked::Update(piece) => update(&cli::shelf()?, piece.as_deref()),
        Asked::Remove(piece) => remove(&cli::shelf()?, &piece, agree),
        Asked::AddRepository(address) => add_repository(&cli::shelf()?, &address),
        Asked::Check(id) => check(&cli::shelf()?, id.as_deref()),
        Asked::RemoveRepository(id, leaving) => {
            remove_repository(&cli::shelf()?, &id, leaving, agree)
        }
        Asked::Set(name, value) => set(&name, &value),
        Asked::Goal(minutes) => {
            let store = progress::Store::open().ok_or_else(homeless)?;
            daily::keep_goal(&store, &daily::Clock::local(), minutes)
                .map_err(|error| Fail::Failed(format!("the goal was not kept: {error}")))?;
            let told = cli::goal()?;
            Ok(Outcome {
                told,
                failed: false,
            })
        }
        Asked::Erase(piece) => erase(piece.as_deref(), agree),
        Asked::Prepare(piece, wanted) => prepare(&cli::shelf()?, &piece, wanted),
        Asked::TakeBack(id) => take_back(&id, agree),
    }
}

/// Says what goes and what stays, then waits for a yes. Nobody can give one without a terminal, and a
/// program that reads JSON gives it with `--yes`.
fn ask(words: &[String], as_json: bool) -> Result<(), Fail> {
    for words in words {
        eprintln!("{}", shown(words));
    }
    if as_json || !stdin().is_terminal() || !stderr().is_terminal() {
        return Err(Fail::Use(
            "nothing was changed: --yes is needed with --json or without a terminal".to_owned(),
        ));
    }
    eprint!("Go on? [y/N] ");
    let mut answer = String::new();
    stdin().read_line(&mut answer).ok();
    match answer.trim().to_lowercase().as_str() {
        "y" | "yes" => Ok(()),
        _ => Err(Fail::Failed("nothing was changed".to_owned())),
    }
}

/// `words`, one after the other: "a, b or c".
fn any_of(words: &[&str]) -> String {
    match words {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [many @ .., last] => format!("{} or {last}", many.join(", ")),
    }
}

fn wrong<T>(why: impl Into<String>) -> Result<T, Fail> {
    Err(Fail::Use(why.into()))
}

fn repository_id(id: String) -> Result<String, Fail> {
    match library::is_id(&id) {
        true => Ok(id),
        false => wrong(format!("{id} is not a repository")),
    }
}

fn parse(command: &str, args: Vec<String>) -> Result<Order, Fail> {
    let (mut as_json, mut yes, mut all) = (false, false, false);
    let (mut level, mut repository, mut leaving) = (None, None, None);
    let mut exercise = Given::default();
    let mut words = Vec::new();
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                return Ok(Order {
                    asked: Asked::Help,
                    as_json: false,
                    yes: false,
                });
            }
            "--json" => as_json = true,
            "--yes" => yes = true,
            "--all" => all = true,
            "--with-pieces" | "--with-progress" if leaving.is_some() => {
                return wrong("--with-pieces and --with-progress do not go together");
            }
            "--with-pieces" => leaving = Some(Leaving::Progress),
            "--with-progress" => leaving = Some(Leaving::Nothing),
            "--wait" => exercise.wait = true,
            "--bars" | "--hands" | "--speed" | "--why" => {
                let Some(value) = args.next() else {
                    return wrong(format!("{arg} needs a value"));
                };
                exercise.put(&arg, value)?;
            }
            "--level" | "--repository" => {
                let Some(value) = args.next() else {
                    return wrong(format!("{arg} needs a value"));
                };
                match arg.as_str() {
                    "--repository" => repository = Some(repository_id(value)?),
                    _ => match value.parse() {
                        Ok(value) if (1..=LEVELS).contains(&value) => level = Some(value),
                        _ => return wrong(format!("--level is 1 to {LEVELS}, not {value}")),
                    },
                }
            }
            // A latency may be under zero.
            _ if arg.starts_with('-') && arg.parse::<i64>().is_err() => {
                return wrong(format!("unknown argument {arg}"));
            }
            _ => words.push(arg),
        }
    }
    let mut words = words.into_iter();
    let verb = words.next().unwrap_or_default();
    let needs = |what: &str| Fail::Use(format!("gamme {command} {verb} needs {what}"));
    let asked = match (command, verb.as_str()) {
        ("pieces", "add") => {
            let files: Vec<PathBuf> = words.by_ref().map(PathBuf::from).collect();
            if files.is_empty() {
                return Err(needs("a file"));
            }
            Asked::Add(files)
        }
        ("pieces", "download") => {
            let piece = words.next().map(cli::piece_name).transpose()?;
            let asked = [
                piece.map(Which::Piece),
                level.take().map(Which::Level),
                repository.take().map(Which::Repository),
            ];
            let mut asked = asked.into_iter().flatten();
            match (asked.next(), asked.next()) {
                (Some(which), None) => Asked::Download(which),
                _ => return Err(needs("one of a piece, --level or --repository")),
            }
        }
        ("pieces", "update") => Asked::Update(words.next().map(cli::piece_name).transpose()?),
        ("pieces", "remove") => {
            let piece = words.next().ok_or_else(|| needs("a piece"))?;
            Asked::Remove(cli::piece_name(piece)?)
        }
        ("repositories", "add") => {
            Asked::AddRepository(words.next().ok_or_else(|| needs("an address"))?)
        }
        ("repositories", "check") => Asked::Check(words.next().map(repository_id).transpose()?),
        ("repositories", "remove") => {
            let id = words.next().ok_or_else(|| needs("a repository"))?;
            Asked::RemoveRepository(repository_id(id)?, leaving.take().unwrap_or_default())
        }
        ("settings", "set") => {
            let name = words.next().ok_or_else(|| {
                let names = SETTINGS.map(|(name, _)| name);
                needs(&format!("a setting: {}", any_of(&names)))
            })?;
            let value = words.next().ok_or_else(|| needs("a value"))?;
            Asked::Set(name, value)
        }
        ("goal", "off") => Asked::Goal(0),
        ("goal", "set") => {
            let value = words.next().ok_or_else(|| needs("a number of minutes"))?;
            match value.parse() {
                Ok(minutes) if GOALS.contains(&minutes) => Asked::Goal(minutes),
                _ => {
                    let goals = GOALS.map(|minutes| minutes.to_string());
                    let goals = goals.each_ref().map(String::as_str);
                    let goals = any_of(&goals);
                    return wrong(format!("the goal is {goals} minutes, not {value}"));
                }
            }
        }
        ("sessions", "erase") => {
            let piece = words.next().map(cli::piece_name).transpose()?;
            match (piece, std::mem::take(&mut all)) {
                (Some(piece), false) => Asked::Erase(Some(piece)),
                (None, true) => Asked::Erase(None),
                _ => return Err(needs("a piece, or --all")),
            }
        }
        ("exercises", "prepare") => {
            let piece = words.next().ok_or_else(|| needs("a piece"))?;
            let wanted = std::mem::take(&mut exercise).whole().map_err(needs)?;
            Asked::Prepare(cli::piece_name(piece)?, wanted)
        }
        ("exercises", "remove") => {
            Asked::TakeBack(words.next().ok_or_else(|| needs("an exercise"))?)
        }
        _ => return wrong(format!("unknown argument {verb}")),
    };
    if let Some(more) = words.next() {
        return wrong(format!("unknown argument {more}"));
    }
    let erases = matches!(
        asked,
        Asked::Remove(_) | Asked::RemoveRepository(..) | Asked::Erase(_) | Asked::TakeBack(_)
    );
    // What was not taken above is not for this command.
    for (given, option) in [
        (all, "--all"),
        (level.is_some(), "--level"),
        (repository.is_some(), "--repository"),
        (leaving == Some(Leaving::Progress), "--with-pieces"),
        (leaving == Some(Leaving::Nothing), "--with-progress"),
        (exercise.bars.is_some(), "--bars"),
        (exercise.hands.is_some(), "--hands"),
        (exercise.speed.is_some(), "--speed"),
        (exercise.wait, "--wait"),
        (exercise.why.is_some(), "--why"),
        (yes && !erases, "--yes"),
    ] {
        if given {
            return wrong(format!("{option} is not for this command"));
        }
    }
    Ok(Order {
        asked,
        as_json,
        yes,
    })
}

fn add(library: &Library, files: &[PathBuf]) -> Result<Outcome, Fail> {
    let mut text = Text::default();
    let (mut added, mut failed) = (Vec::new(), Vec::new());
    for file in files {
        let name = file.to_string_lossy();
        match library.import(file) {
            Ok(piece) => {
                let title = piece.shown_title();
                text.line(format!("Added “{title}”: {}", piece.id));
                added.push(json!({"file": name, "piece": piece.id, "title": title}));
            }
            Err(error) => {
                warn(format!("not added: {error}"));
                failed.push(json!({"file": name, "why": error.to_string()}));
            }
        }
    }
    Ok(Outcome::done("added", added.into(), text).but(failed))
}

/// That the list of `source` is not known here.
fn never_read(source: &Repository) -> String {
    format!(
        "the list of {} was not read yet: `gamme repositories check` reads it",
        source.name()
    )
}

fn no_repository(id: &str) -> Fail {
    Fail::Failed(format!(
        "there is no repository {id}: `gamme repositories` names those there are"
    ))
}

fn is_changed(row: &Row) -> bool {
    matches!(row.stand, Stand::Changed(_))
}

fn download(shelf: &Shelf, which: &Which) -> Result<Outcome, Fail> {
    let rows: Vec<Row> = match which {
        Which::Piece(name) => {
            let listed = listed(shelf);
            let found = find(&listed, name).ok_or_else(|| no_piece(name))?;
            // The one it is got from comes first.
            let mut rows = found.rows.iter();
            let row = rows.find(|row| !matches!(row.stand, Stand::Here(_)));
            row.map(|row| (*row).clone()).into_iter().collect()
        }
        Which::Level(level) => {
            let (lists, _) = places(shelf);
            let rows: Vec<Row> = to_keep(&lists[place(*level)]).cloned().collect();
            let mut unread = shelf.sources.iter().filter(|source| source.list.is_none());
            match unread.next() {
                Some(source) if rows.is_empty() => return Err(Fail::Failed(never_read(source))),
                Some(source) => warn(never_read(source)),
                None => {}
            }
            rows
        }
        Which::Repository(id) => {
            let source = shelf.source(id).ok_or_else(|| no_repository(id))?;
            if source.list.is_none() {
                return Err(Fail::Failed(never_read(source)));
            }
            let rows = shelf.rows().iter();
            let its = |row: &&Row| row.place.0 == *id && !matches!(row.stand, Stand::Here(_));
            rows.filter(its).cloned().collect()
        }
    };
    fetch(shelf, &rows, "Nothing to download: it is all here.")
}

fn update(shelf: &Shelf, piece: Option<&str>) -> Result<Outcome, Fail> {
    let listed = listed(shelf);
    let asked = match piece {
        None => listed.iter().collect::<Vec<_>>(),
        Some(name) => {
            let found = find(&listed, name).ok_or_else(|| no_piece(name))?;
            if found.piece.is_none() {
                return Err(Fail::Failed(format!(
                    "{name} is not here: `gamme pieces download` gets it"
                )));
            }
            vec![found]
        }
    };
    let rows = asked.into_iter().filter_map(|piece| {
        let mut rows = piece.rows.iter();
        rows.find(|row| is_changed(row)).map(|row| (*row).clone())
    });
    let rows: Vec<Row> = rows.collect();
    fetch(shelf, &rows, "Nothing to update.")
}

/// Downloads the pieces of these rows, one after the other; `none` is said when there are none.
fn fetch(shelf: &Shelf, rows: &[Row], none: &str) -> Result<Outcome, Fail> {
    let repositories = shelf.checker().ok_or_else(homeless)?;
    let mut text = Text::default();
    let (mut arrived, mut failed) = (Vec::new(), Vec::new());
    for (source, wanted) in shelf.parts(rows.iter()) {
        let title = |key: &str| {
            let row = rows
                .iter()
                .find(|row| (&row.place.0, row.place.1.as_str()) == (&source.id, key));
            row.map_or_else(|| key.to_owned(), |row| row.title.clone())
        };
        let mut fail = |key: &str, why: String| {
            let title = title(key);
            warn(format!("not downloaded: “{title}”. {why}"));
            failed.push(json!({
                "repository": source.id, "key": key, "title": title, "why": why,
            }));
        };
        let mut left: Vec<String> = wanted.iter().map(|(key, _)| key.clone()).collect();
        repositories.download_all(
            &source,
            &wanted,
            |_| false,
            &Cancel::default(),
            |step| match step {
                Step::Started(key) => {
                    if stderr().is_terminal() {
                        eprintln!("Downloading {}", shown(&title(&key)));
                    }
                }
                Step::Arrived(key, piece) => {
                    left.retain(|it| *it != key);
                    let title = piece.shown_title();
                    text.line(format!("Downloaded “{title}”: {}", piece.id));
                    arrived.push(json!({
                        "piece": piece.id, "title": title, "repository": source.id, "key": key,
                    }));
                }
                // It came another way meanwhile, or was removed.
                Step::Unwanted(key) => left.retain(|it| *it != key),
                Step::Failed(key, error) => {
                    left.retain(|it| *it != key);
                    fail(&key, said(&error));
                }
            },
        );
        // It stops for good when its repository is removed.
        for key in left {
            fail(&key, "Its list was removed meanwhile.".to_owned());
        }
    }
    if rows.is_empty() {
        text.line(none);
    }
    Ok(Outcome::done("downloaded", arrived.into(), text).but(failed))
}

fn remove(
    shelf: &Shelf,
    name: &str,
    agree: impl FnOnce(&[String]) -> Result<(), Fail>,
) -> Result<Outcome, Fail> {
    let listed = listed(shelf);
    let found = find(&listed, name).ok_or_else(|| no_piece(name))?;
    let Some(piece) = found.piece else {
        return Err(Fail::Failed(format!("{name} is not on this computer")));
    };
    let title = piece.shown_title();
    let progress = match piece.source {
        Some(_) => "The sessions recorded of it stay.",
        None => "Its stars, its progress and the sessions recorded of it stay.",
    };
    agree(&[
        format!("Remove “{title}”?"),
        removal_words(piece.source.is_some(), shelf.offered(piece)).to_owned(),
        progress.to_owned(),
    ])?;
    let repositories = shelf.checker().ok_or_else(homeless)?;
    repositories
        .remove_piece(&piece.id, || ())
        .map_err(|error| Fail::Failed(format!("the piece was not removed: {error}")))?;
    let mut text = Text::default();
    text.line(format!("Removed “{title}”. {progress}"));
    let json = json!({"piece": piece.id, "title": title});
    Ok(Outcome::done("removed", json, text))
}

/// Prepares an exercise for the home page of the window, open or not.
fn prepare(shelf: &Shelf, name: &str, wanted: Wanted) -> Result<Outcome, Fail> {
    let listed = listed(shelf);
    let found = find(&listed, name).ok_or_else(|| no_piece(name))?;
    let Some(piece) = found.piece else {
        return Err(Fail::Failed(format!(
            "{name} is not on this computer: `gamme pieces download` gets it"
        )));
    };
    let library = shelf.library().ok_or_else(homeless)?;
    let folder = exercises::folder().ok_or_else(homeless)?;
    let title = shown(&found.title);
    let exercise = exercises::prepare(library, piece, &title, wanted).map_err(Fail::Failed)?;
    let exercise = exercises::add(&folder, exercise)
        .map_err(|error| Fail::Failed(format!("the exercise was not kept: {error}")))?;
    let mut text = Text::default();
    text.line(format!("Prepared on “{title}”: {}", exercise.id));
    text.line(exercise.facts());
    let json = cli::exercise_json(&exercise, &shelf.pieces);
    Ok(Outcome::done("exercise", json, text))
}

fn take_back(id: &str, agree: impl FnOnce(&[String]) -> Result<(), Fail>) -> Result<Outcome, Fail> {
    let folder = exercises::folder().ok_or_else(homeless)?;
    let kept = exercises::read(&folder).map_err(Fail::Failed)?;
    let exercise = kept.find(id).ok_or_else(|| cli::no_exercise(&kept, id))?;
    let title = shown(&exercise.title);
    agree(&[
        format!("Take back the exercise on “{title}”? {}.", exercise.facts()),
        "The home page does not offer it any more, and what came of it is forgotten.".to_owned(),
        "The progress of the piece and the sessions recorded of it stay.".to_owned(),
    ])?;
    let not_taken = |why: String| Fail::Failed(format!("the exercise was not taken back: {why}"));
    match exercises::remove(&folder, id) {
        Ok(true) => {}
        Ok(false) => return Err(cli::no_exercise(&kept, id)),
        Err(error) => return Err(not_taken(error.to_string())),
    }
    let mut text = Text::default();
    text.line(format!("Took back the exercise on “{title}”."));
    let json = json!({"exercise": id, "piece": exercise.piece, "title": title});
    Ok(Outcome::done("removed", json, text))
}

fn add_repository(shelf: &Shelf, address: &str) -> Result<Outcome, Fail> {
    let repositories = shelf.checker().ok_or_else(homeless)?;
    let found = repositories.check(address, &Cancel::default());
    let added = found.and_then(|found| repositories.add(&found));
    let added = added.map_err(|error| {
        if let Some(why) = error.for_publisher() {
            warn(format!("for who publishes it: {why}"));
        }
        Fail::Failed(format!("nothing was added. {}", why(&error)))
    })?;
    let mut text = Text::default();
    let count = pieces(added.entries().len());
    text.line(format!(
        "Added “{}”: {count}, not checked by Gamme.",
        added.name()
    ));
    text.line(format!(
        "None is downloaded: `gamme pieces download --repository {}` gets them.",
        added.id
    ));
    // With what is already here of it.
    let library = shelf.library().cloned().ok_or_else(homeless)?;
    let now = Shelf::still(library, Some(repositories), shelf.store().cloned());
    let json = cli::repository_json(&now, &added);
    Ok(Outcome::done("repository", json, text))
}

fn check(shelf: &Shelf, id: Option<&str>) -> Result<Outcome, Fail> {
    let repositories = shelf.checker().ok_or_else(homeless)?;
    let sources: Vec<&Repository> = match id {
        None => shelf.sources.iter().collect(),
        Some(id) => vec![shelf.source(id).ok_or_else(|| no_repository(id))?],
    };
    let mut text = Text::default();
    let (mut checked, mut failed) = (Vec::new(), Vec::new());
    for source in sources {
        match repositories.refresh(source, &Cancel::default()) {
            Ok(now) => {
                let is_new = now.list != source.list;
                let words = if is_new { "Read" } else { "Nothing new in" };
                let count = now.entries().len();
                text.line(format!("{words} “{}”: {}", now.name(), pieces(count)));
                checked.push(json!({
                    "repository": now.id, "name": now.name(), "changed": is_new, "pieces": count,
                }));
            }
            Err(error) => {
                let why = why(&error);
                warn(format!("the list of {} was not read: {why}", source.name()));
                failed.push(json!({
                    "repository": source.id, "name": source.name(), "why": why,
                }));
            }
        }
    }
    Ok(Outcome::done("checked", checked.into(), text).but(failed))
}

fn remove_repository(
    shelf: &Shelf,
    id: &str,
    leaving: Leaving,
    agree: impl FnOnce(&[String]) -> Result<(), Fail>,
) -> Result<Outcome, Fail> {
    let source = shelf.source(id).ok_or_else(|| no_repository(id))?;
    if source.own() {
        return Err(Fail::Failed("Gamme's own list always stays".to_owned()));
    }
    let (name, count) = (source.name(), shelf.downloaded(id));
    let mut words = vec![format!("Remove “{name}”?"), REMOVAL.to_owned()];
    if count > 0 {
        let (choice, means) = leaving_words(leaving, count);
        words.push(format!("{choice}. {means}"));
        words.push(match leaving {
            Leaving::Nothing => "The recorded sessions are erased for good too.".to_owned(),
            _ => "The recorded sessions stay.".to_owned(),
        });
    }
    agree(&words)?;
    let repositories = shelf.checker().ok_or_else(homeless)?;
    repositories.remove(source, leaving).map_err(|error| {
        Fail::Failed(format!("the list was not removed: {}", not_removed(&error)))
    })?;
    let mut text = Text::default();
    text.line(format!("Removed “{name}”."));
    if count > 0 {
        text.line(match leaving {
            Leaving::All => format!("{} downloaded from it stay here.", pieces(count)),
            Leaving::Progress => format!("{} removed, their progress kept.", pieces(count)),
            Leaving::Nothing => format!("{} removed, with their progress.", pieces(count)),
        });
    }
    let json = json!({
        "repository": id, "name": name, "downloaded": count,
        "pieces_kept": leaving == Leaving::All, "progress_kept": leaving != Leaving::Nothing,
    });
    Ok(Outcome::done("removed", json, text))
}

/// The settings `set` takes, as `gamme settings --json` names them, and whether an open piece takes the
/// change only once it is opened again or come back to.
const SETTINGS: [(&str, bool); 13] = [
    ("piano", true),
    ("midi_out", true),
    ("midi_in", true),
    ("touch", true),
    ("latency_ms", true),
    ("effects", true),
    ("note_names", true),
    ("key_names", true),
    ("hands", true),
    ("check_updates", false),
    ("channel", false),
    ("colours", false),
    ("shade", false),
];

/// What `set` changes.
enum Change {
    Settings(Box<dyn FnOnce(&mut Settings)>),
    Colours(Colours),
    Shade(Shade),
    Channel(&'static str),
}

/// The value named `value` among those a setting takes.
fn one_of<T: Clone>(name: &str, value: &str, among: &[(&str, T)]) -> Result<T, Fail> {
    match among.iter().find(|(id, _)| *id == value) {
        Some((_, found)) => Ok(found.clone()),
        None => {
            let ids: Vec<&str> = among.iter().map(|(id, _)| *id).collect();
            wrong(format!("{name} is {}, not {value}", any_of(&ids)))
        }
    }
}

/// The port named `value`: one that is there, as `gamme midi` names it, or the one `saved`, which may be
/// unplugged; none for the word `none`.
fn port(
    name: &str,
    value: &str,
    none: &str,
    there: &[midi_out::PortInfo],
    saved: Option<&str>,
) -> Result<Option<String>, Fail> {
    let keys = midi_out::keys(there);
    let mut among = vec![(none, None)];
    among.extend(keys.iter().map(|key| (key.as_str(), Some(key.clone()))));
    if let Some(saved) = saved.filter(|saved| !keys.iter().any(|key| key == saved)) {
        among.push((saved, Some(saved.to_owned())));
    }
    one_of(name, value, &among)
}

fn change(name: &str, value: &str, now: &Settings, ports: &dyn Ports) -> Result<Change, Fail> {
    let switch = || one_of(name, value, &[("on", true), ("off", false)]);
    let settings = |change: Box<dyn FnOnce(&mut Settings)>| Ok(Change::Settings(change));
    match name {
        "piano" => {
            let fonts = soundfont::FONTS.map(|font| (font.id, font.id));
            let id = one_of(name, value, &fonts)?;
            settings(Box::new(move |it| it.piano = id.to_owned()))
        }
        "midi_out" => {
            let there = ports.outputs();
            let port = port(name, value, "none", &there, now.midi_out.as_deref())?;
            settings(Box::new(move |it| it.midi_out = port))
        }
        "midi_in" => {
            let there = ports.input_list().unwrap_or_default();
            let port = port(name, value, "any", &there, now.midi_in.as_deref())?;
            settings(Box::new(move |it| it.midi_in = port))
        }
        "touch" => {
            let touch = one_of(name, value, &Touch::ALL.map(|touch| (touch.id(), touch)))?;
            settings(Box::new(move |it| it.touch = touch))
        }
        "latency_ms" => match value.parse::<i32>() {
            Ok(ms) if (-LIMIT_MS..=LIMIT_MS).contains(&ms) => {
                settings(Box::new(move |it| it.latency_ms = ms))
            }
            _ => wrong(format!(
                "{name} is a whole number from -{LIMIT_MS} to {LIMIT_MS}, not {value}"
            )),
        },
        "effects" => {
            let on = switch()?;
            settings(Box::new(move |it| it.effects = it.effects.switched(on)))
        }
        "note_names" => {
            let all = NoteNames::ALL.map(|names| (names.id(), names));
            let names = one_of(name, value, &all)?;
            settings(Box::new(move |it| it.note_names = names))
        }
        "key_names" => {
            let on = switch()?;
            settings(Box::new(move |it| it.key_names = on))
        }
        "hands" => {
            let on = switch()?;
            settings(Box::new(move |it| it.hands = on))
        }
        "check_updates" => {
            let on = switch()?;
            settings(Box::new(move |it| it.check_updates = on))
        }
        "channel" => {
            let channels = [("stable", "stable"), ("beta", "beta")];
            Ok(Change::Channel(one_of(name, value, &channels)?))
        }
        "colours" => {
            let all = [("gamme", Colours::Gamme), ("omarchy", Colours::Omarchy)];
            Ok(Change::Colours(one_of(name, value, &all)?))
        }
        "shade" => {
            let all = [("light", Shade::Light), ("dark", Shade::Dark)];
            Ok(Change::Shade(one_of(name, value, &all)?))
        }
        _ => {
            let names = SETTINGS.map(|(name, _)| name);
            wrong(format!(
                "there is no setting {name}: it is {}",
                any_of(&names)
            ))
        }
    }
}

/// Follows `channel`, as the window does.
fn follow(here: Option<&Here>, channel: &str) -> Result<(), Fail> {
    let not_kept = |why: String| Fail::Failed(format!("the channel was not kept: {why}"));
    let Some(here) = here else {
        return Err(not_kept(
            "Gamme cannot tell where it is installed".to_owned(),
        ));
    };
    if here.is_local() {
        let why = "this version was built on this computer, and follows none";
        return Err(not_kept(why.to_owned()));
    }
    here.follow(channel)
        .map_err(|error| not_kept(error.to_string()))
}

fn set(name: &str, value: &str) -> Result<Outcome, Fail> {
    let config = paths::config().ok_or_else(homeless)?;
    let state = paths::state().ok_or_else(homeless)?;
    let not_kept = |error: std::io::Error| Fail::Failed(format!("it was not kept: {error}"));
    // Only for the port that may be unplugged: the change reads them again in its turn.
    let now = config::read(&config).unwrap_or_default();
    match change(name, value, &now, &Alsa::default())? {
        Change::Settings(change) => {
            config::choose(name, &config, change).map_err(not_kept)?;
        }
        Change::Colours(colours) => {
            appearance::change(&state, |kept| kept.colours = colours).map_err(not_kept)?;
        }
        Change::Shade(shade) => {
            appearance::change(&state, |kept| kept.shade = shade).map_err(not_kept)?;
        }
        Change::Channel(channel) => follow(Here::new().as_ref(), channel)?,
    }
    let waits = SETTINGS.iter().any(|(it, waits)| *it == name && *waits);
    let mut text = Text::default();
    text.line(format!("Kept: {name} is now {value}."));
    if waits {
        text.line("A piece that is open takes it once it is opened again, or come back to.");
    }
    let kept = cli::settings().json[name].take();
    let json = json!({"name": name, "value": kept, "waits_for_open_piece": waits});
    Ok(Outcome::done("setting", json, text))
}

fn erase(
    piece: Option<&str>,
    agree: impl FnOnce(&[String]) -> Result<(), Fail>,
) -> Result<Outcome, Fail> {
    let store = sessions::Store::open().ok_or_else(homeless)?;
    let mut recorded = store.recorded().map_err(cli::sessions_unread)?;
    let mut of = pieces(recorded.len());
    if let Some(name) = piece {
        let shelf = cli::shelf()?;
        let player = cli::player(&shelf, name)?;
        recorded.retain(|id| player.id.as_ref() == Some(id));
        of = format!("“{}”", player.title.as_deref().unwrap_or(name));
    }
    let mut text = Text::default();
    if recorded.is_empty() {
        text.line("No session to erase.");
        return Ok(Outcome::done("erased", json!({"pieces": []}), text));
    }
    agree(&[
        format!("Erase the sessions recorded of {of}? They do not come back."),
        "The stars, the best scores and the progress stay.".to_owned(),
    ])?;
    let erased = match recorded.as_slice() {
        [id] if piece.is_some() => store.erase(id),
        _ => store.erase_all(),
    };
    erased.map_err(|error| Fail::Failed(format!("the sessions were not all erased: {error}")))?;
    text.line(format!("Erased the sessions recorded of {of}."));
    Ok(Outcome::done("erased", json!({"pieces": recorded}), text))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::time::Duration;

    use gpui_kit::{AppContext as _, Entity, TestAppContext};
    use serde_json::{Value, json};

    use super::{
        Change, Outcome, Which, add, add_repository, change, check, download, follow, remove,
        remove_repository, update,
    };
    use crate::cli::Fail;
    use crate::config::Settings;
    use crate::daily::testing::FakeClock;
    use crate::daily::{self, Daily};
    use crate::midi_out::testing::FakePorts;
    use crate::progress::Store;
    use crate::repositories::Leaving;
    use crate::repositories::testing::{ADDRESS, World, score};
    use crate::shelf::{Shelf, Stand};
    use crate::update::testing::Fake;
    use crate::web;

    /// What a command sees.
    fn now(world: &World) -> Shelf {
        let (library, store) = (world.library().clone(), world.store().clone());
        Shelf::still(library, Some(world.repositories.clone()), Some(store))
    }

    /// The shelf of a window that is open.
    fn window(world: &World, cx: &mut TestAppContext) -> Entity<Shelf> {
        let (library, store) = (world.library().clone(), world.store().clone());
        let repositories = world.repositories.clone();
        let shelf = cx.new(|cx| Shelf::with(Some(library), Some(repositories), Some(store), cx));
        cx.run_until_parked();
        shelf
    }

    /// Lets the window look at its files again.
    fn look(cx: &mut TestAppContext) {
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
    }

    fn publish(world: &World, keys: &[&str]) {
        let scores: Vec<_> = keys.iter().map(|key| score(key)).collect();
        let pieces = keys.iter().zip(&scores);
        let pieces: Vec<_> = pieces
            .map(|(key, score)| (*key, score.as_slice()))
            .collect();
        world.publish(ADDRESS, &pieces);
    }

    #[track_caller]
    fn done(outcome: Result<Outcome, Fail>) -> Outcome {
        match outcome {
            Ok(outcome) => outcome,
            Err(Fail::Use(why) | Fail::Failed(why)) => panic!("it failed: {why}"),
        }
    }

    /// The titles said under `key`.
    fn titles(told: &Value) -> Vec<&str> {
        let all = told.as_array().unwrap().iter();
        all.map(|it| it["title"].as_str().unwrap()).collect()
    }

    fn failed(outcome: &Outcome) -> &Value {
        let mut more = outcome.told.more.iter();
        &more.find(|(key, _)| *key == "failed").unwrap().1
    }

    #[test]
    fn a_repository_is_added_and_read_again_as_the_window_does() {
        let world = World::new();
        publish(&world, &["a"]);
        let added = done(add_repository(&now(&world), ADDRESS));
        assert_eq!(added.told.json["pieces"], 1);
        assert_eq!(added.told.json["downloaded"], 0);
        assert!(world.titles().is_empty(), "a piece came by itself");
        assert!(add_repository(&now(&world), ADDRESS).is_err(), "twice");

        let id = added.told.json["repository"].as_str().unwrap().to_owned();
        let read = done(check(&now(&world), Some(&id)));
        assert_eq!(read.told.json[0]["changed"], false);
        publish(&world, &["a", "b"]);
        // Gamme's own does not answer, and the other is read all the same.
        let read = done(check(&now(&world), None));
        assert_eq!(read.told.json[0]["changed"], true);
        assert_eq!(read.told.json[0]["pieces"], 2);
        assert!(read.failed);
        assert_eq!(failed(&read).as_array().unwrap().len(), 1);
    }

    #[test]
    fn a_piece_a_level_or_a_repository_is_downloaded() {
        for level in [true, false] {
            let world = World::new();
            publish(&world, &["a", "b", "c"]);
            let source = world.add();
            let one = Which::Piece(format!("{}/b", source.id));
            let got = done(download(&now(&world), &one));
            assert_eq!(titles(&got.told.json), ["Study b"]);
            let all = match level {
                true => Which::Level(1),
                false => Which::Repository(source.id.clone()),
            };
            let got = done(download(&now(&world), &all));
            assert_eq!(titles(&got.told.json), ["Study a", "Study c"]);
            assert!(!got.failed);
            let none = download(&now(&world), &all);
            if level {
                // Gamme's own list, which was never read, may have others of that level.
                let why = match none {
                    Err(Fail::Failed(why)) => why,
                    _ => panic!("it says that all of the level is here"),
                };
                assert!(why.contains("was not read yet"), "{why}");
            } else {
                let none = done(none);
                assert_eq!(none.told.json, json!([]));
                assert!(!none.failed);
            }
        }
    }

    #[test]
    fn one_that_does_not_come_stops_no_other_and_is_said() {
        let world = World::new();
        publish(&world, &["a", "b", "c"]);
        let source = world.add();
        let file = format!("{ADDRESS}scores/b.musicxml");
        world.give(&file, Err(web::Error::Refused(404)));
        let got = done(download(&now(&world), &Which::Repository(source.id)));
        assert_eq!(titles(&got.told.json), ["Study a", "Study c"]);
        assert_eq!(titles(failed(&got)), ["Study b"]);
        assert!(got.failed);
    }

    #[test]
    fn a_download_that_fails_leaves_the_library_as_it_was() {
        let world = World::new();
        publish(&world, &["a"]);
        let source = world.add();
        done(download(
            &now(&world),
            &Which::Repository(source.id.clone()),
        ));
        publish(&world, &["a", "b"]);
        done(check(&now(&world), Some(&source.id)));
        // Not the file its list announces.
        let file = format!("{ADDRESS}scores/b.musicxml");
        world.give(&file, Ok(score("another")));
        let before = world.files();
        let got = done(download(&now(&world), &Which::Repository(source.id)));
        assert!(got.failed);
        assert!(world.files() == before, "something was changed");
    }

    #[test]
    fn the_new_file_of_a_piece_takes_the_place_of_the_old_one() {
        let world = World::new();
        publish(&world, &["a", "b"]);
        let source = world.add();
        done(download(
            &now(&world),
            &Which::Repository(source.id.clone()),
        ));
        let before: Vec<String> = now(&world).pieces.iter().map(|it| it.id.clone()).collect();
        world.publish(
            ADDRESS,
            &[("a", &score("a again")[..]), ("b", &score("b")[..])],
        );
        assert_eq!(done(update(&now(&world), None)).told.json, json!([]));
        done(check(&now(&world), Some(&source.id)));
        let got = done(update(&now(&world), None));
        assert_eq!(titles(&got.told.json), ["Study a"]);
        let shelf = now(&world);
        let mut rows = shelf.rows().iter();
        assert!(rows.all(|row| matches!(row.stand, Stand::Here(_)) || row.from.is_none()));
        assert_eq!(shelf.pieces.len(), 2);
        assert!(shelf.pieces.iter().all(|piece| before.contains(&piece.id)));
    }

    #[test]
    fn what_is_not_agreed_to_is_not_done() {
        let world = World::new();
        publish(&world, &["a"]);
        let source = world.add();
        done(download(
            &now(&world),
            &Which::Repository(source.id.clone()),
        ));
        let shelf = now(&world);
        let before = world.files();
        let no = |_: &[String]| Err(Fail::Failed("no".to_owned()));
        assert!(remove(&shelf, &shelf.pieces[0].id, no).is_err());
        for leaving in [Leaving::All, Leaving::Progress, Leaving::Nothing] {
            assert!(remove_repository(&shelf, &source.id, leaving, no).is_err());
        }
        assert!(world.files() == before, "something was removed");
    }

    /// A command changes the library and the repositories as a window that is open does, before it and
    /// after it: each finds what the other did, and nothing is lost.
    #[gpui_kit::test]
    fn a_window_that_is_open_sees_what_a_command_does_and_neither_loses_anything(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        publish(&world, &["a", "b"]);
        let shelf = window(&world, cx);
        let added = done(add_repository(&now(&world), ADDRESS));
        let id = added.told.json["repository"].as_str().unwrap().to_owned();
        look(cx);
        shelf.read_with(cx, |shelf, _| {
            assert!(shelf.source(&id).is_some(), "the window has not seen it");
        });

        // The command, then the window, which has not looked again.
        let place = |key: &str| (id.clone(), key.to_owned());
        done(download(&now(&world), &Which::Piece(format!("{id}/a"))));
        shelf.update(cx, |shelf, cx| shelf.download(&place("b"), false, cx));
        cx.run_until_parked();
        look(cx);
        let here = |cx: &mut TestAppContext| {
            shelf.read_with(cx, |shelf, _| {
                let mut titles: Vec<_> = shelf.pieces.iter().map(|it| it.title.clone()).collect();
                titles.sort();
                titles
            })
        };
        assert_eq!(here(cx), ["Study a", "Study b"]);

        // The window, then the command.
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("Mine")).unwrap();
        let a = shelf.read_with(cx, |shelf, _| {
            let row = shelf.rows().iter().find(|row| row.place == place("a"));
            row.unwrap().stand.piece().unwrap().to_owned()
        });
        shelf.update(cx, |shelf, cx| shelf.remove_piece(&a, cx));
        cx.run_until_parked();
        done(add(world.library(), &[file]));
        look(cx);
        assert_eq!(here(cx), ["Mine", "Study b"]);

        let yes = |_: &[String]| Ok(());
        done(remove_repository(&now(&world), &id, Leaving::All, yes));
        look(cx);
        shelf.read_with(cx, |shelf, _| assert!(shelf.source(&id).is_none()));
        assert_eq!(here(cx), ["Mine", "Study b"]);
    }

    #[gpui_kit::test]
    fn a_goal_set_by_a_command_is_the_open_window_s_and_the_other_way(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        let store = Store::at(home.path());
        let clock = FakeClock::at(18);
        let daily = cx.new(|cx| Daily::new(Some(store.clone()), clock.clock(), || true, cx));
        cx.run_until_parked();
        let goal = |cx: &mut TestAppContext| daily.read_with(cx, |daily, _| daily.goal());
        daily::keep_goal(&store, &clock.clock(), 10).unwrap();
        clock.pass(20);
        look(cx);
        look(cx);
        assert_eq!(goal(cx), 10);
        daily.update(cx, |daily, cx| daily.set_goal(20, cx));
        cx.run_until_parked();
        daily::keep_goal(&store, &clock.clock(), 30).unwrap();
        clock.pass(20);
        look(cx);
        look(cx);
        assert_eq!(goal(cx), 30);
        assert_eq!(daily::Kept::read(&store, &clock.clock()).goal, 30);
    }

    #[test]
    fn a_port_is_one_that_is_there_or_the_one_chosen_already() {
        let ports = FakePorts::new(&["Digital Piano MIDI 1 20:0"], &["Stage Keys MIDI 1 40:0"]);
        let mut settings = Settings::default();
        let set = |name: &str, value: &str, settings: &mut Settings| {
            let change = change(name, value, settings, &ports);
            if let Ok(Change::Settings(change)) = change {
                change(settings);
                return true;
            }
            false
        };
        assert!(set("midi_in", "Stage Keys MIDI 1", &mut settings));
        assert_eq!(settings.midi_in.as_deref(), Some("Stage Keys MIDI 1"));
        assert!(set("midi_out", "Digital Piano MIDI 1", &mut settings));
        assert_eq!(settings.midi_out.as_deref(), Some("Digital Piano MIDI 1"));
        assert!(!set("midi_in", "Another Piano", &mut settings));
        settings.midi_in = Some("Unplugged Piano".to_owned());
        assert!(set("midi_in", "Unplugged Piano", &mut settings));
        assert!(set("midi_in", "any", &mut settings));
        assert_eq!(settings.midi_in, None);
    }

    #[test]
    fn the_channel_is_followed_but_by_a_build_made_by_hand() {
        let fake = Fake::new("0.3.0", "stable", "");
        follow(Some(&fake.here()), "beta").unwrap();
        assert_eq!(fake.here().following().channel, "beta");
        let local = Fake::new("0.3.0", "local", "");
        assert!(follow(Some(&local.here()), "beta").is_err());
        assert!(follow(None, "beta").is_err());
    }
}
