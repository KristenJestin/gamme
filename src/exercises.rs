//! The exercises prepared for the player (`docs/cli.md`): some bars of a piece of the library, with a hand,
//! a speed, the music waiting or not, and a sentence that says why. A command prepares them
//! (`manage.rs`); the home screen offers them (`offers.rs`, `exercise_card.rs`). They are not the bars the
//! player repeats by himself, nor those the end of a piece proposes.
//!
//! They are one file, `$XDG_DATA_HOME/gamme/exercises/exercises.json`, in the order they were prepared,
//! changed in its turn among every window and command ([`config::turn`]) and replaced whole.
//!
//! What this version does not understand is not lost:
//! - a file it cannot read at all is left as it is: nothing is offered, and nothing is changed;
//! - one of a newer format is read as far as it can be, and never changed;
//! - an exercise it cannot read, or a key it does not know, is written back as it was.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::library::{Library, Piece};
use crate::piece_file::shown;
use crate::play_view::SPEEDS;
use crate::practice::Playing;
use crate::timeline::{Hand, Timeline};
use crate::way::Set;
use crate::{config, learning, paths};

/// The most characters the sentence has.
pub const MOST_WHY: usize = 200;

/// The most exercises that wait for the player: a program that goes on preparing them is stopped there.
const MOST_WAITING: usize = 50;

/// How many of those finished or put aside are kept, the last ones.
const MOST_OVER: usize = 200;

/// How many of the sessions an exercise was played in are kept, the last ones.
const MOST_SESSIONS: usize = 100;

/// The format of the file.
const FORMAT: u64 = 1;

const FILE: &str = "exercises.json";

/// A piece of a repository's list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Origin {
    pub repository: String,
    pub key: String,
    /// The sum of the file the bars were found in: the list may have another one since.
    #[serde(default)]
    pub sha256: Option<String>,
    /// What a newer Gamme says of it.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Exercise {
    /// When it was prepared, in ms, or the next number that was free: another at each.
    pub id: String,
    /// The piece's id in the library.
    pub piece: String,
    /// As it was then, to be named once the piece is removed.
    pub title: String,
    #[serde(default)]
    pub composer: Option<String>,
    /// Where the piece was downloaded from; none for a file of the player's own.
    #[serde(default)]
    pub origin: Option<Origin>,
    /// Its first and last bars, as the score prints them.
    pub first_bar: String,
    pub last_bar: String,
    /// The same by their places in the order of play, from 0.
    pub measures: (usize, usize),
    pub hands: Playing,
    /// In percent.
    pub speed: u32,
    /// Whether the music waits for each note.
    pub wait: bool,
    pub why: String,
    /// Moments, in ms since the epoch.
    pub prepared: u64,
    #[serde(default)]
    pub started: Option<u64>,
    #[serde(default)]
    pub finished: Option<u64>,
    #[serde(default)]
    pub put_aside: Option<u64>,
    /// Those it was played in, as `gamme sessions` names them.
    #[serde(default)]
    pub sessions: Vec<String>,
    /// Whether the player hid the line that says it is done.
    #[serde(default)]
    pub hidden: bool,
    /// What a newer Gamme says of it.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// What became of an exercise.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Waiting,
    /// Opened, and not finished: it still waits on the home screen.
    Started,
    Finished,
    PutAside,
}

impl State {
    /// As the commands' JSON names it.
    pub fn id(self) -> &'static str {
        match self {
            State::Waiting => "waiting",
            State::Started => "started",
            State::Finished => "finished",
            State::PutAside => "put_aside",
        }
    }
}

/// What the player does of an exercise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Started(u64),
    Finished(u64),
    /// Notes of it are in this session, as `gamme sessions` names it.
    PlayedIn(String),
    PutAside(u64),
    /// It was put aside by mistake.
    Offered,
    /// The line that says it is done is not shown any more.
    Hidden,
}

impl Exercise {
    pub fn state(&self) -> State {
        match (self.finished, self.put_aside, self.started) {
            (Some(_), _, _) => State::Finished,
            (None, Some(_), _) => State::PutAside,
            (None, None, Some(_)) => State::Started,
            (None, None, None) => State::Waiting,
        }
    }

    /// Whether the home screen offers it.
    pub fn is_offered(&self) -> bool {
        matches!(self.state(), State::Waiting | State::Started)
    }

    /// When it was finished or put aside.
    fn over(&self) -> Option<u64> {
        self.finished.or(self.put_aside)
    }

    /// Made twice, a change is the same as once: one finished and played again stays finished, since then.
    pub fn take(&mut self, change: &Change) {
        match change {
            Change::Started(at) => self.started = self.started.or(Some(*at)),
            Change::Finished(at) => self.finished = self.finished.or(Some(*at)),
            Change::PlayedIn(session) if self.sessions.contains(session) => {}
            Change::PlayedIn(session) => {
                self.sessions.push(session.clone());
                let before = self.sessions.len().saturating_sub(MOST_SESSIONS);
                self.sessions.drain(..before);
            }
            Change::PutAside(at) => self.put_aside = self.put_aside.or(Some(*at)),
            Change::Offered => self.put_aside = None,
            Change::Hidden => self.hidden = true,
        }
    }

    /// Whether it is one that can be offered: a file may have been edited by hand.
    fn is_sound(&self) -> bool {
        let moments = [
            Some(self.prepared),
            self.started,
            self.finished,
            self.put_aside,
        ];
        self.hands != Playing::Listen
            && SPEEDS.contains(&self.speed)
            && self.measures.0 <= self.measures.1
            && self.measures.1 < usize::MAX
            && moments
                .into_iter()
                .flatten()
                .all(|at| i64::try_from(at).is_ok())
            && self.why.chars().count() <= MOST_WHY
    }

    /// What the play screen opens the piece with.
    pub fn set(&self) -> Set {
        Set {
            measures: self.measures,
            playing: self.hands,
            speed: self.speed,
            wait: self.wait,
        }
    }

    /// Whether `piece` still has the file its bars were found in. A file of the player's own never
    /// becomes another under the same id.
    pub fn is_on(&self, piece: &Piece) -> bool {
        let sum = self.origin.as_ref().and_then(|it| it.sha256.as_deref());
        sum.map_or(piece.id == self.piece, |sum| piece.has_file(sum))
    }

    /// [`Exercise::set`] on `piece` as it is now: when its file is another one since, the bars are looked
    /// for again by their names. The error says why it cannot be played. Blocking.
    pub fn set_on(&self, library: &Library, piece: &Piece) -> Result<Set, String> {
        if self.is_on(piece) {
            return Ok(self.set());
        }
        let bars = (&*self.first_bar, &*self.last_bar);
        let measures = find_bars(library, piece, &piece.shown_title(), bars, self.hands)?;
        Ok(Set {
            measures,
            ..self.set()
        })
    }

    /// Its piece among `pieces`: by its id, or by where it was downloaded from, for its file may have
    /// changed in the list since.
    pub fn piece_in<'a>(&self, pieces: &'a [Piece]) -> Option<&'a Piece> {
        let is_same = |piece: &&Piece| {
            let origin = piece.source.as_ref().zip(self.origin.as_ref());
            origin.is_some_and(|(its, of)| its.repository == of.repository && its.key == of.key)
        };
        let by_id = pieces.iter().find(|piece| piece.id == self.piece);
        by_id.or_else(|| pieces.iter().find(is_same))
    }

    /// "Bars 5 to 8", "Bars 5 and 6", "Bar 5".
    pub fn bars(&self) -> String {
        let (first, last) = (shown(&self.first_bar), shown(&self.last_bar));
        match self.measures.1 - self.measures.0 {
            0 => format!("Bar {first}"),
            1 => format!("Bars {first} and {last}"),
            _ => format!("Bars {first} to {last}"),
        }
    }

    /// What the music does at each note.
    pub fn waits(&self) -> &'static str {
        match self.wait {
            true => "The music waits for each note",
            false => "The music keeps going",
        }
    }

    pub fn hand(&self) -> &'static str {
        match self.hands {
            Playing::Right => "Right hand",
            Playing::Left => "Left hand",
            Playing::Both | Playing::Listen => "Both hands",
        }
    }

    pub fn pace(&self) -> String {
        match self.speed {
            100 => "Full speed".to_owned(),
            50 => "Half speed".to_owned(),
            speed => format!("{speed} % speed"),
        }
    }

    /// "Bars 5 to 8, right hand, half speed".
    pub fn facts(&self) -> String {
        let (hand, pace) = (self.hand().to_lowercase(), self.pace().to_lowercase());
        format!("{}, {hand}, {pace}", self.bars())
    }
}

/// An exercise of the file, or what is there in its place.
#[derive(Clone, Debug, PartialEq)]
enum Entry {
    Read(Box<Exercise>),
    Unread(Value),
}

impl Entry {
    fn of(value: Value) -> Self {
        let read = serde_json::from_value::<Exercise>(value.clone()).ok();
        match read.filter(Exercise::is_sound) {
            Some(exercise) => Entry::Read(Box::new(exercise)),
            None => Entry::Unread(value),
        }
    }

    fn exercise(&self) -> Option<&Exercise> {
        match self {
            Entry::Read(exercise) => Some(exercise),
            Entry::Unread(_) => None,
        }
    }

    fn id(&self) -> Option<&str> {
        match self {
            Entry::Read(exercise) => Some(&exercise.id),
            Entry::Unread(value) => value.get("id")?.as_str(),
        }
    }
}

/// A change that made something of an exercise.
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub exercise: String,
    /// The id of its piece.
    pub piece: String,
    pub change: Change,
}

/// The file, as it was read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    entries: Vec<Entry>,
    /// Whether a newer Gamme wrote it, in a format this one does not know.
    pub is_newer: bool,
    /// The keys of the file this version does not know.
    extra: Map<String, Value>,
}

impl Kept {
    /// Those that can be read, in the order they were prepared.
    pub fn exercises(&self) -> impl Iterator<Item = &Exercise> {
        self.entries.iter().filter_map(Entry::exercise)
    }

    pub fn find(&self, id: &str) -> Option<&Exercise> {
        self.exercises().find(|exercise| exercise.id == id)
    }

    /// How many cannot be read.
    pub fn unread(&self) -> usize {
        self.entries.len() - self.exercises().count()
    }

    /// Whether `id` is one that cannot be read.
    pub fn is_unread(&self, id: &str) -> bool {
        let mut unread = self.entries.iter().filter(|it| it.exercise().is_none());
        unread.any(|it| it.id() == Some(id))
    }

    /// Gives what was made: nothing for a change made already, nor for an exercise that is gone.
    fn take(&mut self, id: &str, change: &Change) -> Option<Made> {
        let mut made = None;
        for entry in &mut self.entries {
            if let Entry::Read(exercise) = entry
                && exercise.id == id
            {
                let before = exercise.clone();
                exercise.take(change);
                if *exercise != before {
                    made = Some(Made {
                        exercise: id.to_owned(),
                        piece: exercise.piece.clone(),
                        change: change.clone(),
                    });
                }
            }
        }
        made
    }

    /// Adds one at the end, under an id nothing has. Past [`MOST_OVER`], those that are over for the
    /// longest go.
    fn add(&mut self, mut exercise: Exercise) -> io::Result<Exercise> {
        if self.exercises().filter(|it| it.is_offered()).count() >= MOST_WAITING {
            return Err(io::Error::other(format!(
                "{MOST_WAITING} exercises wait for the player already"
            )));
        }
        let mut id = exercise.prepared;
        while self
            .entries
            .iter()
            .any(|it| it.id() == Some(&id.to_string()))
        {
            id += 1;
        }
        exercise.id = id.to_string();
        self.entries.push(Entry::Read(Box::new(exercise.clone())));
        let mut over: Vec<u64> = self.exercises().filter_map(Exercise::over).collect();
        over.sort_unstable_by(|a, b| b.cmp(a));
        let mut going = over.split_off(over.len().min(MOST_OVER));
        self.entries.retain(|entry| {
            let over = entry.exercise().and_then(Exercise::over);
            let goes = over.and_then(|over| going.iter().position(|&at| at == over));
            goes.map(|at| going.swap_remove(at)).is_none()
        });
        Ok(exercise)
    }

    fn written(&self) -> io::Result<Vec<u8>> {
        let entries = self.entries.iter().map(|entry| match entry {
            Entry::Read(exercise) => serde_json::to_value(exercise),
            Entry::Unread(value) => Ok(value.clone()),
        });
        let entries: Vec<Value> = entries.collect::<Result<_, _>>()?;
        let mut file = self.extra.clone();
        file.insert("version".to_owned(), json!(FORMAT));
        file.insert("exercises".to_owned(), Value::Array(entries));
        Ok(serde_json::to_vec_pretty(&file)?)
    }
}

/// `$XDG_DATA_HOME/gamme/exercises`.
pub fn folder() -> Option<PathBuf> {
    Some(paths::data()?.join("exercises"))
}

pub fn file(folder: &Path) -> PathBuf {
    folder.join(FILE)
}

/// The exercises kept in `folder`: none when there is no file, and why when there is one that cannot be
/// read. Reads a file: not for the main thread.
pub fn read(folder: &Path) -> Result<Kept, String> {
    let why = |error: &dyn std::fmt::Display| format!("{FILE}: {error}");
    let bytes = match std::fs::read(file(folder)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Kept::default()),
        Err(error) => return Err(why(&error)),
    };
    let mut file: Map<String, Value> =
        serde_json::from_slice(&bytes).map_err(|error| why(&error))?;
    let version = file.remove("version").and_then(|it| it.as_u64());
    match (version, file.remove("exercises")) {
        (Some(version), Some(Value::Array(entries))) if version >= FORMAT => Ok(Kept {
            entries: entries.into_iter().map(Entry::of).collect(),
            is_newer: version > FORMAT,
            extra: file,
        }),
        _ => Err(why(&"it is not a list of exercises")),
    }
}

/// Makes one change of the exercises kept in `folder`, as they are there now, in its turn among the
/// Gammes open. Nothing is written when nothing is another. A file that cannot be read, or of a newer
/// Gamme, is an error and stays as it is. It may wait: never on the main thread.
fn change<T>(folder: &Path, change: impl FnOnce(&mut Kept) -> io::Result<T>) -> io::Result<T> {
    let _turn = config::turn(folder, config::OTHERS)?;
    let before = read(folder).map_err(io::Error::other)?;
    if before.is_newer {
        return Err(io::Error::other(
            "a newer Gamme keeps the exercises: update this one",
        ));
    }
    let mut kept = before.clone();
    let made = change(&mut kept)?;
    if kept != before {
        config::write_private(folder, FILE, &kept.written()?)?;
    }
    Ok(made)
}

/// Keeps `exercise`, and gives it with its id.
pub fn add(folder: &Path, exercise: Exercise) -> io::Result<Exercise> {
    change(folder, |kept| kept.add(exercise))
}

/// Takes the exercise `id` back: whether it was there. One that cannot be read stays, whatever its id.
pub fn remove(folder: &Path, id: &str) -> io::Result<bool> {
    change(folder, |kept| {
        let before = kept.entries.len();
        kept.entries
            .retain(|it| it.exercise().is_none_or(|it| it.id != id));
        Ok(kept.entries.len() < before)
    })
}

/// Keeps what the player did of exercises, named by their ids, in order; nothing of one that was taken
/// back meanwhile. Gives those that changed something, by what the file had.
pub fn mark(folder: &Path, done: &[(String, Change)]) -> io::Result<Vec<Made>> {
    change(folder, |kept| {
        let made = done.iter().filter_map(|(id, of_it)| kept.take(id, of_it));
        Ok(made.collect())
    })
}

/// Now, in ms since the epoch.
pub fn now() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as u64)
}

/// What a command asks to prepare, of a piece.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    /// The first and the last bar, as the score prints them.
    pub bars: (String, String),
    pub hands: Playing,
    pub speed: u32,
    pub wait: bool,
    pub why: String,
}

/// `why` as it is kept: on one line, without what does not show in it. The error says what is wrong.
pub fn reason(why: &str) -> Result<String, String> {
    let why = shown(why).trim().to_owned();
    match why.chars().count() {
        0 => Err("--why needs a sentence".to_owned()),
        count if count > MOST_WHY => Err(format!(
            "--why has {MOST_WHY} characters at most, not {count}"
        )),
        _ => Ok(why),
    }
}

/// The names of the bars in the order of play: numbers where the score gives none.
fn bar_names(timeline: &Timeline, names: Vec<String>) -> Vec<String> {
    let count = timeline.measure_count();
    match names.len() == count {
        true => names,
        false => (1..=count).map(|at| at.to_string()).collect(),
    }
}

/// Where the bars `first` to `last` are in the order of play. With bars a repeat plays again, they are
/// the shortest way from the one to the other, the first time.
fn place(names: &[String], first: &str, last: &str) -> Option<(usize, usize)> {
    let mut ends = (0..names.len()).filter(|&at| names[at] == last);
    ends.find_map(|end| {
        let start = names[..=end].iter().rposition(|name| name == first)?;
        Some((start, end))
    })
}

/// Where the bars `first` to `last` of `piece`, called `title`, are in the order of play, or why `hands`
/// cannot play them. Blocking: the score is engraved, to know its bars.
fn find_bars(
    library: &Library,
    piece: &Piece,
    title: &str,
    (first, last): (&str, &str),
    hands: Playing,
) -> Result<(usize, usize), String> {
    let (timeline, names) = learning::made_of(library, piece)
        .map_err(|error| format!("“{title}” cannot be read: {error}"))?;
    let names = bar_names(&timeline, names);
    let measures = place(&names, first, last).ok_or_else(|| {
        let asked = match first == last {
            true => format!("bar {first}"),
            false => format!("bars {first} to {last}"),
        };
        let ends = names.first().zip(names.last());
        let (from, to) = ends.map_or(("0", "0"), |(from, to)| (from, to));
        format!("there is no {asked} in “{title}”, whose bars go from {from} to {to}")
    })?;
    let is_asked = |hand: Hand| match hands {
        Playing::Right => hand == Hand::Right,
        Playing::Left => hand == Hand::Left,
        Playing::Both => true,
        Playing::Listen => false,
    };
    let is_in = |measure: u32| (measures.0..=measures.1).contains(&(measure as usize));
    let mut notes = timeline.notes().iter();
    if !notes.any(|note| is_in(note.measure) && is_asked(note.hand)) {
        let who = match hands {
            Playing::Right => "the right hand has",
            Playing::Left => "the left hand has",
            Playing::Both | Playing::Listen => "the hands have",
        };
        return Err(format!("{who} nothing to play in these bars of “{title}”"));
    }
    Ok(measures)
}

/// The exercise `wanted` on `piece`, called `title`, or why it cannot be played. Blocking, as
/// [`find_bars`].
pub fn prepare(
    library: &Library,
    piece: &Piece,
    title: &str,
    wanted: Wanted,
) -> Result<Exercise, String> {
    let (first, last) = wanted.bars;
    let measures = find_bars(library, piece, title, (&first, &last), wanted.hands)?;
    Ok(Exercise {
        id: String::new(),
        piece: piece.id.clone(),
        title: title.to_owned(),
        composer: piece.composer.clone(),
        origin: piece.source.as_ref().map(|source| Origin {
            repository: source.repository.clone(),
            key: source.key.clone(),
            sha256: Some(source.sha256.clone()),
            extra: Map::new(),
        }),
        first_bar: first,
        last_bar: last,
        measures,
        hands: wanted.hands,
        speed: wanted.speed,
        wait: wanted.wait,
        why: wanted.why,
        prepared: now(),
        started: None,
        finished: None,
        put_aside: None,
        sessions: Vec::new(),
        hidden: false,
        extra: Map::new(),
    })
}

#[cfg(test)]
pub mod testing {
    use super::*;
    use crate::piece_file::Kind;

    pub fn piece() -> Piece {
        Piece {
            id: "0123456789abcdef01234567".to_owned(),
            title: "Little Song".to_owned(),
            composer: None,
            kind: Kind::MusicXml,
            file: "score.musicxml".to_owned(),
            imported_at: 1,
            last_played: None,
            hands: None,
            practice: None,
            source: None,
        }
    }

    /// The right hand of bars 5 to 8 of a piece, slowly, prepared at `prepared`.
    pub fn exercise(piece: &Piece, prepared: u64) -> Exercise {
        Exercise {
            id: prepared.to_string(),
            piece: piece.id.clone(),
            title: piece.title.clone(),
            composer: piece.composer.clone(),
            origin: None,
            first_bar: "5".to_owned(),
            last_bar: "8".to_owned(),
            measures: (4, 7),
            hands: Playing::Right,
            speed: 50,
            wait: true,
            why: "These bars go by too fast.".to_owned(),
            prepared,
            started: None,
            finished: None,
            put_aside: None,
            sessions: Vec::new(),
            hidden: false,
            extra: Map::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{exercise, piece};
    use super::*;

    /// Keeps one thing the player did.
    fn mark(folder: &Path, id: &str, change: Change) -> io::Result<()> {
        super::mark(folder, &[(id.to_owned(), change)]).map(|_| ())
    }

    fn ids(folder: &Path) -> Vec<String> {
        let kept = read(folder).unwrap();
        kept.exercises().map(|it| it.id.clone()).collect()
    }

    #[test]
    fn they_are_kept_in_the_order_they_were_prepared_each_under_its_own_id() {
        let folder = tempfile::tempdir().unwrap();
        // The clock went back, then stood still.
        for at in [20, 10, 10] {
            add(folder.path(), exercise(&piece(), at)).unwrap();
        }
        assert_eq!(ids(folder.path()), ["20", "10", "11"]);
        assert!(remove(folder.path(), "10").unwrap());
        assert!(!remove(folder.path(), "10").unwrap(), "it is gone already");
        assert_eq!(ids(folder.path()), ["20", "11"]);
    }

    #[test]
    fn what_the_window_and_a_command_change_is_kept_whichever_comes_first() {
        for window_first in [true, false] {
            let folder = tempfile::tempdir().unwrap();
            let folder = folder.path();
            add(folder, exercise(&piece(), 1)).unwrap();
            add(folder, exercise(&piece(), 2)).unwrap();
            let window = || mark(folder, "1", Change::PutAside(5)).unwrap();
            let command = || {
                add(folder, exercise(&piece(), 3)).unwrap();
                remove(folder, "2").unwrap();
            };
            if window_first {
                window();
                command();
            } else {
                command();
                window();
            }
            let kept = read(folder).unwrap();
            assert_eq!(kept.find("1").unwrap().state(), State::PutAside);
            assert_eq!(ids(folder), ["1", "3"], "window first: {window_first}");
        }
    }

    /// Another Gamme holds the folder, and keeps one of its own before it lets it go.
    #[test]
    fn one_prepared_while_another_gamme_writes_waits_for_its_turn() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let other = std::fs::File::open(folder).unwrap();
        other.lock().unwrap();
        std::thread::scope(|scope| {
            let adding = scope.spawn(|| add(folder, exercise(&piece(), 2)));
            std::thread::sleep(std::time::Duration::from_millis(200));
            let its = json!({"version": 1, "exercises": [exercise(&piece(), 1)]});
            std::fs::write(file(folder), its.to_string()).unwrap();
            other.unlock().unwrap();
            adding.join().unwrap().unwrap();
        });
        assert_eq!(ids(folder), ["1", "2"], "one of the two is lost");
    }

    #[test]
    fn one_finished_and_played_again_stays_finished_and_names_each_session_once() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        add(folder, exercise(&piece(), 1)).unwrap();
        let session = |name: &str| Change::PlayedIn(name.to_owned());
        for change in [
            Change::Started(2),
            session("a/1"),
            Change::Finished(3),
            session("a/1"),
            session("a/2"),
            Change::Finished(9),
        ] {
            mark(folder, "1", change).unwrap();
        }
        let one = read(folder).unwrap().find("1").unwrap().clone();
        assert_eq!((one.state(), one.finished), (State::Finished, Some(3)));
        assert_eq!(one.sessions, ["a/1", "a/2"]);
        let mut one = one;
        for at in 0..2 * MOST_SESSIONS {
            one.take(&session(&at.to_string()));
        }
        assert_eq!(one.sessions.len(), MOST_SESSIONS);
        assert_eq!(one.sessions.last().unwrap(), "199", "the last ones");
    }

    #[test]
    fn only_what_changed_something_is_said_to_be_made() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        add(folder, exercise(&piece(), 1)).unwrap();
        let made = |id: &str, change: Change| {
            let made = super::mark(folder, &[(id.to_owned(), change)]).unwrap();
            !made.is_empty()
        };
        assert!(made("1", Change::Started(2)));
        assert!(!made("1", Change::Started(3)), "it was started");
        assert!(!made("2", Change::Finished(3)), "there is none");
        assert!(!made("1", Change::Offered), "it was not put aside");
        assert!(made("1", Change::PutAside(4)) && made("1", Change::Offered));
    }

    #[test]
    fn a_change_of_one_taken_back_brings_nothing_back() {
        let folder = tempfile::tempdir().unwrap();
        add(folder.path(), exercise(&piece(), 1)).unwrap();
        remove(folder.path(), "1").unwrap();
        mark(folder.path(), "1", Change::Started(2)).unwrap();
        assert_eq!(ids(folder.path()), [""; 0]);
    }

    #[test]
    fn a_damaged_file_stays_as_it_is_and_is_not_changed() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        for damaged in [
            "{ not json",
            "[]",
            r#"{"version": 1}"#,
            r#"{"exercises": []}"#,
            "",
        ] {
            std::fs::write(file(folder), damaged).unwrap();
            assert!(read(folder).is_err(), "{damaged}");
            assert!(add(folder, exercise(&piece(), 1)).is_err(), "{damaged}");
            assert!(mark(folder, "1", Change::Offered).is_err(), "{damaged}");
            assert_eq!(std::fs::read_to_string(file(folder)).unwrap(), damaged);
        }
    }

    #[test]
    fn a_newer_file_is_read_and_not_changed() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let one = serde_json::to_value(exercise(&piece(), 1)).unwrap();
        let newer = json!({"version": 2, "exercises": [one, {"id": "2", "bars": "all"}]});
        std::fs::write(file(folder), newer.to_string()).unwrap();
        let kept = read(folder).unwrap();
        assert!(kept.is_newer);
        assert_eq!((ids(folder), kept.unread()), (vec!["1".to_owned()], 1));
        assert!(add(folder, exercise(&piece(), 3)).is_err());
        assert!(mark(folder, "1", Change::PutAside(3)).is_err());
        let now: Value = serde_json::from_slice(&std::fs::read(file(folder)).unwrap()).unwrap();
        assert_eq!(now, newer);
    }

    #[test]
    fn what_cannot_be_read_of_a_file_is_written_back_as_it_was() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let mut one = serde_json::to_value(exercise(&piece(), 1)).unwrap();
        one["fingers"] = json!([1, 2]);
        one["origin"] = json!({"repository": "r", "key": "k", "sha256": null, "page": 3});
        let mut fast = one.clone();
        (fast["id"], fast["speed"]) = (json!("2"), json!(900));
        let mut long = one.clone();
        (long["id"], long["why"]) = (json!("3"), json!("a".repeat(MOST_WHY + 1)));
        // It has the id of another one, and a moment that is none.
        let mut far = one.clone();
        far["finished"] = json!(u64::MAX);
        let was = json!({
            "version": 1, "teacher": "t", "exercises": [one, fast, long, far],
        });
        std::fs::write(file(folder), was.to_string()).unwrap();
        assert_eq!(ids(folder), ["1"]);
        // Its id is taken all the same.
        assert_eq!(add(folder, exercise(&piece(), 2)).unwrap().id, "4");
        let now: Value = serde_json::from_slice(&std::fs::read(file(folder)).unwrap()).unwrap();
        assert_eq!(now["teacher"], "t");
        let all = now["exercises"].as_array().unwrap();
        assert_eq!(all[..4], [one, fast.clone(), long.clone(), far.clone()]);
        assert_eq!(all.len(), 5);
        // One that is taken back takes none of them along.
        assert!(remove(folder, "1").unwrap());
        assert!(!remove(folder, "2").unwrap(), "it cannot be read");
        let now: Value = serde_json::from_slice(&std::fs::read(file(folder)).unwrap()).unwrap();
        assert_eq!(now["exercises"].as_array().unwrap()[..3], [fast, long, far]);
    }

    #[test]
    fn those_over_go_when_they_are_too_many_and_those_offered_have_a_limit() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        // The first prepared is the last put aside.
        let over = (0..MOST_OVER as u64).map(|at| Exercise {
            put_aside: Some(if at == 0 { 9_000 } else { at }),
            ..exercise(&piece(), at)
        });
        let waiting = (1_000..1_000 + MOST_WAITING as u64 - 1).map(|at| exercise(&piece(), at));
        let entries: Vec<_> = over.chain(waiting).collect();
        let was = json!({"version": 1, "exercises": entries});
        std::fs::write(file(folder), was.to_string()).unwrap();
        add(folder, exercise(&piece(), 5_000)).unwrap();
        assert_eq!(ids(folder).len(), MOST_OVER + MOST_WAITING);
        let refused = add(folder, exercise(&piece(), 6_000)).unwrap_err();
        assert!(refused.to_string().contains("50"), "{refused}");
        for id in ["1000", "1001"] {
            mark(folder, id, Change::PutAside(9_000)).unwrap();
        }
        add(folder, exercise(&piece(), 7_000)).unwrap();
        let ids = ids(folder);
        assert_eq!(ids[..2], ["0", "3"], "those over for the longest are gone");
        assert!(ids.iter().any(|id| id == "1000"));
    }

    #[test]
    fn one_put_aside_by_mistake_comes_back_to_its_place() {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        for at in [1, 2] {
            add(folder, exercise(&piece(), at)).unwrap();
        }
        mark(folder, "1", Change::Started(3)).unwrap();
        mark(folder, "1", Change::PutAside(4)).unwrap();
        mark(folder, "1", Change::Offered).unwrap();
        let kept = read(folder).unwrap();
        assert_eq!(kept.exercises().next().unwrap().state(), State::Started);
    }

    #[test]
    fn a_reason_is_one_line_of_plain_text_of_200_characters_at_most() {
        assert_eq!(
            reason(" Slowly\nfirst,\u{1b}[2J <b>then</b> \u{202e}faster. "),
            Ok("Slowly first, [2J <b>then</b> faster.".to_owned())
        );
        let most = "é".repeat(MOST_WHY);
        assert_eq!(reason(&most), Ok(most.clone()));
        let why = reason(&format!("{most}e")).unwrap_err();
        assert!(why.contains("200") && why.contains("201"), "{why}");
        assert!(reason(" \n ").is_err());
    }

    #[test]
    fn bars_are_found_by_what_the_score_prints() {
        let names = |names: &str| names.split(' ').map(str::to_owned).collect::<Vec<_>>();
        // A bar before the first, and four that are repeated.
        let score = names("0 1 2 3 4 1 2 3 4 5 6 7 8");
        for (first, last, at) in [
            ("1", "4", Some((1, 4))),
            ("0", "2", Some((0, 2))),
            ("3", "3", Some((3, 3))),
            // Without playing the repeat again.
            ("3", "6", Some((7, 10))),
            ("5", "8", Some((9, 12))),
            ("6", "5", None),
            ("7", "9", None),
            ("9", "9", None),
        ] {
            assert_eq!(place(&score, first, last), at, "{first} to {last}");
        }
    }

    #[test]
    fn it_says_what_is_played_in_the_words_of_the_pages() {
        let it = exercise(&piece(), 1);
        assert_eq!(it.facts(), "Bars 5 to 8, right hand, half speed");
        let two = Exercise {
            last_bar: "6".to_owned(),
            measures: (4, 5),
            hands: Playing::Both,
            speed: 75,
            ..it.clone()
        };
        assert_eq!(two.facts(), "Bars 5 and 6, both hands, 75 % speed");
        let one = Exercise {
            measures: (4, 4),
            hands: Playing::Left,
            speed: 100,
            ..it
        };
        assert_eq!(one.facts(), "Bar 5, left hand, full speed");
    }
}
