//! The shelf: the library and the repositories (`library.rs`, `repositories.rs`) as the window knows
//! them, and what is being downloaded, one state for the home screen and the pages of the pieces.
//! Their work is blocking and runs off the main thread; this only puts its results in place, and
//! says them in toasts.
//!
//! The lists are read again when the window opens, at most once a day each, and when the player
//! asks. A piece is downloaded by its row, alone; several, of a repository or of a level, in one
//! [`Job`], one at a time, which goes on whatever the screen.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use gpui_design_system::{Toast, toast};
use gpui_kit::{App, Context, EventEmitter};

use crate::last_writes;
use crate::library::{Library, Piece, Version};
use crate::piece_file;
use crate::progress::{Glance, Store};
use crate::repositories::{
    Found, Leaving, ListError, Lists, PieceError, Repositories, Repository, Standing, Step,
    begun_as,
};
use crate::repository::{Entry, LEVELS};
use crate::web::{self, Cancel};

/// How often the library's folder is looked at, for what another window did there.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// A piece of a repository: the repository's id, and the piece's name in its list.
pub type Place = (String, String);

/// What to download of a repository: the names of its pieces in its list, each with the piece it is the new
/// file of.
pub type Part = (Repository, Vec<(String, Option<String>)>);

/// Where a piece of a repository stands, as its row shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stand {
    Missing,
    /// It is here, as the piece of this id.
    Here(String),
    /// It is here, and its repository has a newer file.
    Changed(String),
}

impl Stand {
    /// The piece of the library it is, when it is there.
    pub fn piece(&self) -> Option<&str> {
        match self {
            Stand::Missing => None,
            Stand::Here(id) | Stand::Changed(id) => Some(id),
        }
    }
}

/// What is under way for a piece, or why it did not come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fetch {
    Waiting,
    Getting,
    Failed(String),
}

/// A row of a level: a piece of a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    pub place: Place,
    pub title: String,
    pub composer: Option<String>,
    /// The repository's name, when it is not Gamme's own.
    pub from: Option<String>,
    pub level: Option<u8>,
    /// The weight of its file.
    pub bytes: u64,
    pub stand: Stand,
}

/// A piece that did not come.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    place: Place,
    pub title: String,
}

/// The download of several pieces, of one repository or more.
#[derive(Default)]
pub struct Job {
    /// The repositories they are of.
    repositories: Vec<String>,
    /// The name of the one they are all of, when it is not Gamme's own.
    pub from: Option<String>,
    /// How many pieces it fetches, and how many arrived.
    pub total: usize,
    pub arrived: usize,
    /// Those of the total it has still to say something of: that they arrived, or not, or are not
    /// wanted any more.
    due: HashSet<Place>,
    pub failed: Vec<Failure>,
    /// What the one before did not get, and this one does not ask for: said again with its own
    /// failures, once it is over.
    earlier: Vec<Failure>,
    /// Those that were here at some time since it started, whatever they came from, but for one the
    /// player asked for again once it was removed.
    here: HashSet<Place>,
    /// Those of `here` removed since, and those the player opened before their turn, for its thread,
    /// which leaves them out when their turn comes, or their file: for good, as one asked for again is
    /// downloaded alone.
    gone: Arc<Mutex<HashSet<Place>>>,
    /// The way to stop each repository's part, for one that is removed meanwhile.
    parts: HashMap<String, Cancel>,
    pub running: bool,
    /// Tells it from another: the steps of one that was put away are not the next one's.
    number: usize,
    cancel: Cancel,
}

impl Job {
    /// Whether it was asked to stop, and has not yet.
    pub fn stopping(&self) -> bool {
        self.cancel.cancelled()
    }
}

/// The shelf asks for a piece to be played: a click on its row, once it is downloaded.
pub struct Play(pub Piece);

/// The shelf asks for a piece to be listened to, from this moment of it, in ms: no piano is there to
/// play it.
pub struct Listen(pub Piece, pub f64);

/// What a piece is downloaded for.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Then {
    Nothing,
    Play,
    Listen,
    /// Heard from its list (`listening.rs`), which looks for it and says what came of it.
    Hear,
}

/// What the library and the repositories hold, read together.
struct Read {
    /// [`Library::changed_at`], just before the pieces were read.
    changed_at: Option<SystemTime>,
    /// [`Library::versions`], just before them too.
    versions: BTreeMap<OsString, Version>,
    /// [`Store::changed_at`], just before the progress was read.
    progress_at: Option<SystemTime>,
    /// [`Repositories::versions`], just before the lists were read.
    lists: Lists,
    pieces: Vec<Piece>,
    glances: HashMap<String, Glance>,
    begun: HashSet<Place>,
    kept: HashSet<String>,
    repositories: Vec<Repository>,
}

impl Read {
    /// What they hold now. It only reads, and is blocking.
    fn now(library: &Library, repositories: Option<&Repositories>, store: Option<&Store>) -> Self {
        // Before the pieces: a change made as they are read is seen at the next look.
        let (changed_at, versions) = (library.changed_at(), library.versions());
        let progress_at = store.and_then(Store::changed_at);
        let lists = repositories.map(Repositories::versions).unwrap_or_default();
        let mut pieces = library.list();
        pieces.iter_mut().for_each(clean);
        let repositories = repositories.map(|all| all.list()).unwrap_or_default();
        Self {
            changed_at,
            versions,
            progress_at,
            lists,
            begun: store
                .map(|store| begun(store, &repositories, &pieces))
                .unwrap_or_default(),
            kept: store
                .map(|store| {
                    let ids = pieces.iter().map(|piece| &piece.id);
                    ids.filter(|id| store.has(id)).cloned().collect()
                })
                .unwrap_or_default(),
            glances: store
                .map(|store| store.glances(pieces.iter().map(|piece| piece.id.as_str())))
                .unwrap_or_default(),
            repositories,
            pieces,
        }
    }
}

/// The pieces of the lists that have a progress kept, here or removed since ([`begun_as`]), unless it
/// is that of another of `pieces`, those of the library: that one is begun, whatever its file is now.
fn begun(store: &Store, repositories: &[Repository], pieces: &[Piece]) -> HashSet<Place> {
    let places = repositories.iter().flat_map(|repository| {
        repository.entries().iter().filter_map(|entry| {
            begun_as(store, repositories, repository, entry, pieces)?;
            Some((repository.id.clone(), entry.key.clone()))
        })
    });
    places.collect()
}

pub struct Shelf {
    /// `None` when there is no home folder to keep anything in.
    library: Option<Library>,
    repositories: Option<Repositories>,
    store: Option<Store>,
    pub pieces: Vec<Piece>,
    /// What was kept of each piece's runs, by its id.
    pub glances: HashMap<String, Glance>,
    /// The pieces of the lists the player began.
    begun: HashSet<Place>,
    /// The pieces of the library that have a progress kept, by their id.
    kept: HashSet<String>,
    pub sources: Vec<Repository>,
    /// Every piece of every list, in order.
    rows: Vec<Row>,
    /// How many times the pieces or the lists changed.
    changes: usize,
    /// Whether the library was read once: until then it is not empty, only unknown.
    pub loaded: bool,
    fetches: HashMap<Place, Fetch>,
    /// The way to stop a piece downloaded alone, until its download ends. One stopped then asked for
    /// again has another there: that of the download to come after the one that ends.
    alone: HashMap<Place, Cancel>,
    /// What each of these is for, as asked last, and each asked for as a job was getting it.
    thens: HashMap<Place, Then>,
    pub job: Option<Job>,
    /// Those of a job the player opened before their turn, until their own download ends: one that
    /// fails is said with what the job did not get, even once it is over.
    ahead: HashSet<Place>,
    /// The repositories whose list is being read.
    reading: HashSet<String>,
    /// Those whose list could not be, since the window opened.
    unread: HashSet<String>,
    /// How many times the library was asked for: only the last answer is put in place.
    asked: usize,
    /// Which of them the last answer put in place was for.
    answered: usize,
    /// When the library's folder had last changed, as of that answer.
    changed_at: Option<SystemTime>,
    /// Which metadata its pieces had, as of that answer.
    versions: BTreeMap<OsString, Version>,
    /// When a progress was last written, as of that answer.
    progress_at: Option<SystemTime>,
    /// Which files the repositories had, as of that answer.
    lists: Lists,
    /// Whether what another window does inside a piece is looked for too ([`Shelf::look_inside`]).
    looks_inside: bool,
    /// How many pieces a download put in place: an answer asked for before one may not know it.
    arrivals: usize,
    /// Whether the lists that are due are to be asked for, once the repositories are known.
    lists_due: bool,
    /// How many jobs there were.
    jobs: usize,
}

impl EventEmitter<Play> for Shelf {}
impl EventEmitter<Listen> for Shelf {}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

/// "1 piece", "3 pieces".
pub fn pieces(count: usize) -> String {
    match count {
        1 => "1 piece".to_owned(),
        count => format!("{count} pieces"),
    }
}

impl Shelf {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let library = Library::open();
        let repositories = library.clone().and_then(Repositories::open);
        Self::with(library, repositories, Store::open(), cx)
    }

    pub fn with(
        library: Option<Library>,
        repositories: Option<Repositories>,
        store: Option<Store>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut shelf = Self::unread(library, repositories, store);
        if let Some(library) = shelf.library.clone() {
            let store = shelf.store.clone();
            let back = cx.background_executor().spawn(async move {
                library.sweep();
                let progress = store.is_some_and(|store| store.put_back());
                library.put_back() || progress
            });
            cx.spawn(async move |this, cx| {
                if back.await {
                    this.update(cx, |this, cx| this.refresh(cx)).ok();
                }
            })
            .detach();
        }
        shelf.refresh(cx);
        shelf.look(cx);
        shelf
    }

    /// The shelf as it is now, for who only looks at it (`cli.rs`): nothing is put back nor swept, as at
    /// the window's start, no list is asked for, and it does not change. Blocking.
    pub fn still(
        library: Library,
        repositories: Option<Repositories>,
        store: Option<Store>,
    ) -> Self {
        let read = Read::now(&library, repositories.as_ref(), store.as_ref());
        let mut shelf = Self::unread(Some(library), repositories, store);
        shelf.put(read);
        shelf
    }

    /// One that was not read yet.
    fn unread(
        library: Option<Library>,
        repositories: Option<Repositories>,
        store: Option<Store>,
    ) -> Self {
        Self {
            // With no library there is nothing to read.
            loaded: library.is_none(),
            library,
            repositories,
            store,
            pieces: Vec::new(),
            glances: HashMap::new(),
            begun: HashSet::new(),
            kept: HashSet::new(),
            sources: Vec::new(),
            rows: Vec::new(),
            changes: 0,
            fetches: HashMap::new(),
            alone: HashMap::new(),
            thens: HashMap::new(),
            job: None,
            ahead: HashSet::new(),
            reading: HashSet::new(),
            unread: HashSet::new(),
            asked: 0,
            answered: 0,
            changed_at: None,
            versions: BTreeMap::new(),
            progress_at: None,
            lists: Lists::new(),
            looks_inside: false,
            arrivals: 0,
            lists_due: true,
            jobs: 0,
        }
    }

    /// Puts what was read in place.
    fn put(&mut self, read: Read) {
        self.changed_at = read.changed_at;
        self.versions = read.versions;
        self.progress_at = read.progress_at;
        self.lists = read.lists;
        self.pieces = read.pieces;
        self.glances = read.glances;
        self.begun = read.begun;
        self.kept = read.kept;
        self.sources = read.repositories;
        self.loaded = true;
        self.settle();
    }

    /// Reads the library again each time its folder is no longer as it was read: another window, or a
    /// command (`manage.rs`), put a piece there, or removed one. So it is with the repositories. What it did
    /// inside a piece counts only while a page wants it.
    fn look(&self, cx: &mut Context<Self>) {
        let Some(library) = self.library.clone() else {
            return;
        };
        let (repositories, store) = (self.repositories.clone(), self.store.clone());
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK_EVERY).await;
                let Ok(inside) = this.update(cx, |this, _| this.looks_inside) else {
                    break;
                };
                let (library, repositories) = (library.clone(), repositories.clone());
                let store = store.clone();
                let (changed_at, inside, lists) = cx
                    .background_executor()
                    .spawn(async move {
                        // The progress too: a Gamme that quits may still be writing its last stars.
                        let progress_at = || store.as_ref().and_then(Store::changed_at);
                        let inside = inside.then(|| (library.versions(), progress_at()));
                        let lists = repositories.map(|all| all.versions()).unwrap_or_default();
                        (library.changed_at(), inside, lists)
                    })
                    .await;
                let looked = this.update(cx, |this, cx| {
                    // An answer on its way is waited for: asked for again each time, a slow one would
                    // never be the last.
                    let inside = inside.is_some_and(|(versions, progress_at)| {
                        this.looks_inside
                            && (this.versions != versions || this.progress_at != progress_at)
                    });
                    let changed = this.changed_at != changed_at || this.lists != lists || inside;
                    if this.answered == this.asked && changed {
                        this.refresh(cx);
                    }
                });
                if looked.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Whether what another window does inside a piece (it plays it, wins stars, or gets its new file) is
    /// seen at once too. Only for a page that lists pieces, while it shows: each time the shelf changes, the
    /// page of a piece reads it again, even under the play screen.
    pub fn look_inside(&mut self, looks: bool) {
        self.looks_inside = looks;
    }

    pub fn library(&self) -> Option<&Library> {
        self.library.as_ref()
    }

    /// Where the pieces' progress is kept.
    pub fn store(&self) -> Option<&Store> {
        self.store.as_ref()
    }

    /// Reads the library and the lists kept again, off the main thread; the first time, then asks
    /// the repositories for those that are due.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(library) = self.library.clone() else {
            return;
        };
        let (repositories, store) = (self.repositories.clone(), self.store.clone());
        self.asked += 1;
        let (asked, arrivals) = (self.asked, self.arrivals);
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { Read::now(&library, repositories.as_ref(), store.as_ref()) })
                .await;
            this.update(cx, |this, cx| {
                if this.asked != asked {
                    // A later answer is on its way.
                    return;
                }
                if this.arrivals != arrivals {
                    // A piece arrived meanwhile, which this answer may not know.
                    this.refresh(cx);
                    return;
                }
                this.answered = asked;
                this.put(read);
                cx.notify();
                if std::mem::take(&mut this.lists_due) {
                    this.read_due(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// [`Shelf::refresh`] now, and again once `saving` are over: what a piece just left is still
    /// writing may not be there yet, and may take long (another window in the way). Each closes once
    /// written.
    pub fn refresh_after(
        &mut self,
        saving: Vec<async_channel::Receiver<()>>,
        cx: &mut Context<Self>,
    ) {
        self.refresh(cx);
        if saving.is_empty() {
            return;
        }
        cx.spawn(async move |this, cx| {
            for over in saving {
                over.recv().await.ok();
            }
            this.update(cx, |this, cx| this.refresh(cx)).ok();
        })
        .detach();
    }

    /// Works the rows out again, once the pieces or the lists changed.
    fn settle(&mut self) {
        self.changes += 1;
        self.rows = self
            .sources
            .iter()
            .flat_map(|source| {
                let from = (!source.own()).then(|| source.name().to_owned());
                source
                    .standings(&self.pieces)
                    .into_iter()
                    .map(move |(entry, standing)| Row {
                        place: (source.id.clone(), entry.key.clone()),
                        title: entry.title.clone(),
                        composer: entry.composer.clone(),
                        from: from.clone(),
                        level: entry.level,
                        bytes: entry.bytes,
                        stand: match standing {
                            Standing::Missing => Stand::Missing,
                            Standing::Here(piece) => Stand::Here(piece.id.clone()),
                            Standing::Changed(piece) => Stand::Changed(piece.id.clone()),
                        },
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        // One that came another way did arrive.
        for row in &self.rows {
            if matches!(row.stand, Stand::Here(_))
                && matches!(self.fetches.get(&row.place), Some(Fetch::Failed(_)))
            {
                self.fetches.remove(&row.place);
            }
        }
        if let Some(job) = &mut self.job {
            let here: HashSet<_> = here(&self.rows).collect();
            job.here.extend(here.iter().cloned());
            for place in job.here.difference(&here) {
                job.gone.lock().unwrap().insert(place.clone());
                // The job has nothing more to get for it: the player may ask for it again.
                let fetch = self.fetches.get(place);
                if matches!(fetch, Some(Fetch::Waiting | Fetch::Getting))
                    && !self.alone.contains_key(place)
                {
                    self.fetches.remove(place);
                }
            }
        }
    }

    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// Tells whether the pieces or the lists changed since another time: a step of a download that
    /// brings none leaves it as it was.
    pub fn changes(&self) -> usize {
        self.changes
    }

    /// The rows, each with the sum of its file: they are the entries of the lists, in their order.
    pub fn files(&self) -> impl Iterator<Item = (&Row, &str)> {
        let entries = self.sources.iter().flat_map(|source| source.entries());
        let files = entries.map(|entry| entry.sha256.as_str());
        self.rows.iter().zip(files)
    }

    /// The row to get a file from, by its sum, when another list that has it will not do as well: the
    /// one of a piece here that it is the new file of, else the one it was begun from.
    pub fn preferred(&self) -> HashMap<&str, &Row> {
        let mut preferred: HashMap<&str, &Row> = HashMap::new();
        let changed = |row: &Row| matches!(row.stand, Stand::Changed(_));
        for (row, file) in self.files().filter(|(row, _)| changed(row)) {
            preferred.entry(file).or_insert(row);
        }
        let missing = |row: &Row| row.stand == Stand::Missing && self.is_begun(&row.place);
        for (row, file) in self.files().filter(|(row, _)| missing(row)) {
            preferred.entry(file).or_insert(row);
        }
        preferred
    }

    /// Whether the player began the piece `place`, here or removed since.
    pub fn is_begun(&self, place: &Place) -> bool {
        self.begun.contains(place)
    }

    /// Whether the piece `id` of the library has a progress kept, whatever the lists say of it now.
    pub fn has_progress(&self, id: &str) -> bool {
        self.kept.contains(id)
    }

    /// The pieces of a level, Gamme's own first.
    pub fn level(&self, level: u8) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(move |row| row.level == Some(level))
    }

    /// The first piece of the lowest level, for a player who has none.
    pub fn first(&self) -> Option<&Row> {
        (1..=LEVELS).find_map(|level| self.level(level).next())
    }

    /// [`Shelf::first`], from the list that keeps it the piece it was ([`Shelf::preferred`]).
    pub fn first_to_open(&self) -> Option<Row> {
        let first = self.first()?;
        let mut from = first;
        if first.stand == Stand::Missing {
            let (_, file) = self.files().find(|(row, _)| row.place == first.place)?;
            from = self.preferred().get(file).copied().unwrap_or(first);
        }
        Some(Row {
            level: first.level,
            ..from.clone()
        })
    }

    pub fn source(&self, id: &str) -> Option<&Repository> {
        self.sources.iter().find(|source| source.id == id)
    }

    /// Whether a piece can be downloaded again: its repository is still there, and still has it.
    pub fn offered(&self, piece: &Piece) -> bool {
        piece.source.as_ref().is_some_and(|from| {
            self.source(&from.repository)
                .is_some_and(|source| source.entries().iter().any(|entry| entry.key == from.key))
        })
    }

    fn own(&self) -> Option<&Repository> {
        self.sources.iter().find(|source| source.own())
    }

    /// How many pieces of a repository are here, of how many.
    pub fn count(&self, id: &str) -> (usize, usize) {
        let rows = self.rows.iter().filter(|row| row.place.0 == id);
        rows.fold((0, 0), |(here, all), row| {
            (here + usize::from(row.stand != Stand::Missing), all + 1)
        })
    }

    /// How many pieces of the repositories of a job are here, of how many.
    pub fn count_of(&self, job: &Job) -> (usize, usize) {
        let counts = job.repositories.iter().map(|id| self.count(id));
        counts.fold((0, 0), |sum, count| (sum.0 + count.0, sum.1 + count.1))
    }

    /// How many pieces of a repository are missing, or changed.
    pub fn wanted(&self, id: &str) -> usize {
        let wanted = |row: &&Row| row.place.0 == id && !matches!(row.stand, Stand::Here(_));
        self.rows.iter().filter(wanted).count()
    }

    /// Nothing for one that was stopped, though it may take a while to end.
    pub fn fetch(&self, place: &Place) -> Option<&Fetch> {
        self.fetches.get(place).filter(|_| !self.stopped(place))
    }

    /// Whether the piece `place`, downloaded alone, was stopped, and has not ended.
    fn stopped(&self, place: &Place) -> bool {
        self.alone.get(place).is_some_and(Cancel::cancelled)
    }

    /// Whether the piece `place` can be stopped on its own.
    pub fn stoppable(&self, place: &Place) -> bool {
        self.alone.contains_key(place) && !self.stopped(place)
    }

    pub fn is_reading(&self, id: &str) -> bool {
        self.reading.contains(id)
    }

    /// Whether Gamme's own list is being read, for the first time.
    pub fn first_reading(&self) -> bool {
        self.own()
            .is_some_and(|own| own.list.is_none() && self.is_reading(&own.id))
    }

    /// Whether Gamme's own list was never read, and could not be now.
    pub fn no_list(&self) -> bool {
        self.own()
            .is_some_and(|own| own.list.is_none() && self.unread.contains(&own.id))
    }

    /// Asks the repositories for the lists that are due, without a word if one does not answer.
    fn read_due(&mut self, cx: &mut Context<Self>) {
        let now = now();
        let due: Vec<_> = self
            .sources
            .iter()
            .filter(|source| source.due(now))
            .map(|source| source.id.clone())
            .collect();
        for id in due {
            self.read_list(&id, false, cx);
        }
    }

    /// Reads a repository's list again; `asked` by the player, it says what came of it.
    pub fn read_list(&mut self, id: &str, asked: bool, cx: &mut Context<Self>) {
        let (Some(repositories), Some(source)) =
            (self.repositories.clone(), self.source(id).cloned())
        else {
            return;
        };
        if !self.reading.insert(id.to_owned()) {
            return;
        }
        cx.notify();
        cx.spawn(async move |this, cx| {
            let before = source.list.clone();
            let id = source.id.clone();
            let read = web::apart(cx.background_executor().clone(), move || {
                repositories.refresh(&source, &Cancel::default())
            })
            .await;
            this.update(cx, |this, cx| {
                this.reading.remove(&id);
                match read {
                    Ok(source) => {
                        this.unread.remove(&id);
                        if asked {
                            let same = source.list == before;
                            toast(
                                Toast::success(if same { "Nothing new in " } else { "Read " })
                                    .quoted_title(source.name()),
                                cx,
                            );
                        }
                    }
                    Err(error) => {
                        this.unread.insert(id);
                        if asked {
                            toast(
                                Toast::failure("The list was not read").detail(error.to_string()),
                                cx,
                            );
                        }
                    }
                }
                this.refresh(cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Asks again for Gamme's own list, when there is none.
    pub fn try_again(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.own().map(|own| own.id.clone()) {
            self.read_list(&id, true, cx);
        }
    }

    /// Asks for a piece of the library to be played.
    pub fn play(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(piece) = self.pieces.iter().find(|piece| piece.id == id) {
            cx.emit(Play(piece.clone()));
        }
    }

    /// Asks for a piece of the library to be listened to, from `at`, in ms.
    pub fn listen(&mut self, id: &str, at: f64, cx: &mut Context<Self>) {
        if let Some(piece) = self.pieces.iter().find(|piece| piece.id == id) {
            cx.emit(Listen(piece.clone(), at));
        }
    }

    /// The piece of a row, played when it is here, else downloaded then played.
    pub fn open(&mut self, place: &Place, cx: &mut Context<Self>) {
        self.open_to(place, Then::Play, cx);
    }

    /// The same, to be listened to from its start.
    pub fn open_to_listen(&mut self, place: &Place, cx: &mut Context<Self>) {
        self.open_to(place, Then::Listen, cx);
    }

    /// Downloads the piece of a row, which is not here, to be heard from its list: no page opens.
    pub fn fetch_to_hear(&mut self, place: &Place, cx: &mut Context<Self>) {
        self.download_to(place, Then::Hear, cx);
    }

    fn open_to(&mut self, place: &Place, then: Then, cx: &mut Context<Self>) {
        let Some(row) = self.rows.iter().find(|row| &row.place == place) else {
            return;
        };
        match row.stand.piece().map(str::to_owned) {
            Some(id) => self.go_on(&id, then, cx),
            None => self.download_to(place, then, cx),
        }
    }

    fn go_on(&mut self, id: &str, then: Then, cx: &mut Context<Self>) {
        match then {
            Then::Nothing | Then::Hear => {}
            Then::Play => self.play(id, cx),
            Then::Listen => self.listen(id, 0., cx),
        }
    }

    fn busy(&self, place: &Place) -> bool {
        matches!(
            self.fetches.get(place),
            Some(Fetch::Waiting | Fetch::Getting)
        )
    }

    /// Downloads one piece; then plays it, if that is what was asked.
    pub fn download(&mut self, place: &Place, play: bool, cx: &mut Context<Self>) {
        let then = if play { Then::Play } else { Then::Nothing };
        self.download_to(place, then, cx);
    }

    fn download_to(&mut self, place: &Place, then: Then, cx: &mut Context<Self>) {
        if self.stopped(place) {
            // It starts again once it has ended, unless this one is stopped too: two at once would write
            // the same piece.
            if self.listed(place).is_some() {
                self.fetches.insert(place.clone(), Fetch::Getting);
                self.alone.insert(place.clone(), Cancel::default());
                self.thens.insert(place.clone(), then);
                cx.notify();
            }
            return;
        }
        if then != Then::Nothing
            && self.fetches.get(place) == Some(&Fetch::Waiting)
            && !self.alone.contains_key(place)
            && let Some(job) = &self.job
        {
            // Its turn among the others may be long to come: it is fetched now, alone, and they go on
            // without it.
            job.gone.lock().unwrap().insert(place.clone());
            self.ahead.insert(place.clone());
            self.begin(place, then, Cancel::default(), cx);
            return;
        }
        if self.busy(place) || self.alone.contains_key(place) {
            // It is for what was asked last.
            if then != Then::Nothing && self.fetches.get(place) == Some(&Fetch::Getting) {
                self.thens.insert(place.clone(), then);
            }
            return;
        }
        self.begin(place, then, Cancel::default(), cx);
    }

    /// The piece `place` in the list of its repository.
    fn listed(&self, place: &Place) -> Option<(Repository, Entry)> {
        let source = self.source(&place.0)?;
        let entry = source.entries().iter().find(|entry| entry.key == place.1)?;
        Some((source.clone(), entry.clone()))
    }

    /// Starts the download of a piece that has none, which `cancel` stops.
    fn begin(&mut self, place: &Place, then: Then, cancel: Cancel, cx: &mut Context<Self>) {
        let listed = self.listed(place);
        let (Some(repositories), Some((source, entry))) = (self.repositories.clone(), listed)
        else {
            return;
        };
        // Asked for again since it was removed, it is one to try again.
        let row = self.rows.iter().find(|row| row.place == *place);
        if row.is_some_and(|row| row.stand == Stand::Missing)
            && let Some(job) = &mut self.job
        {
            job.here.remove(place);
        }
        self.fetches.insert(place.clone(), Fetch::Getting);
        self.alone.insert(place.clone(), cancel.clone());
        self.thens.insert(place.clone(), then);
        cx.notify();
        let place = place.clone();
        let held = last_writes::writing();
        cx.spawn(async move |this, cx| {
            let title = entry.title.clone();
            let stop = cancel.clone();
            let got = web::apart(cx.background_executor().clone(), move || {
                let _held = held;
                repositories.download(&source, &entry, &stop)
            })
            .await;
            this.update(cx, |this, cx| {
                let stopped = cancel.cancelled();
                // The way to stop what was asked last, when that is still wanted.
                let last = this.alone.remove(&place);
                let wanted = last.filter(|last| !last.cancelled());
                this.fetches.remove(&place);
                let ahead = this.ahead.remove(&place);
                let asked = this.thens.remove(&place).unwrap_or(then);
                // Stopped too late, it is here, and no more.
                let then = if wanted.is_some() {
                    asked
                } else {
                    Then::Nothing
                };
                match got {
                    Ok(piece) => {
                        let id = piece.id.clone();
                        this.arrived(piece);
                        // For its stars, if it was here before.
                        this.refresh(cx);
                        match then {
                            Then::Nothing => {
                                toast(Toast::success("Downloaded ").quoted_title(&title), cx);
                            }
                            then => this.go_on(&id, then, cx),
                        }
                    }
                    Err(error) => match (error, wanted) {
                        // Asked for again since it was stopped.
                        (_, Some(cancel)) if stopped => {
                            if ahead {
                                this.ahead.insert(place.clone());
                            }
                            this.begin(&place, then, cancel, cx);
                        }
                        (_, None) => {}
                        (PieceError::Web(web::Error::Cancelled) | PieceError::Removed, _) => {}
                        (error, _) => {
                            if ahead {
                                this.failed_ahead(&place, &title);
                            }
                            this.fetches.insert(place, Fetch::Failed(error.to_string()));
                            // Its row says it.
                            if then != Then::Hear {
                                toast(
                                    Toast::failure("Not downloaded: ")
                                        .quoted_title(&title)
                                        .detail(said(&error)),
                                    cx,
                                );
                            }
                        }
                    },
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The piece `place`, opened before its turn, did not come: it is said with what its job did not
    /// get, or alone once that one is over.
    fn failed_ahead(&mut self, place: &Place, title: &str) {
        let failure = Failure {
            place: place.clone(),
            title: title.to_owned(),
        };
        let mut job = self.job.take().unwrap_or_default();
        // Counted out already, if its turn came.
        job.total += usize::from(!job.due.remove(place));
        job.failed.push(failure);
        match job.running {
            true => self.job = Some(job),
            false => self.say_failures(job),
        }
    }

    /// Stops the download of one piece.
    pub fn stop_one(&mut self, place: &Place, cx: &mut Context<Self>) {
        if let Some(cancel) = self.alone.get(place) {
            cancel.cancel();
            cx.notify();
        }
    }

    /// Puts a piece just downloaded in place, before the library is read again.
    fn arrived(&mut self, mut piece: Piece) {
        // An older Gamme may have imported it meanwhile.
        clean(&mut piece);
        self.arrivals += 1;
        self.pieces.retain(|other| other.id != piece.id);
        let at = self
            .pieces
            .iter()
            .position(|other| {
                (other.last_played, other.imported_at) <= (piece.last_played, piece.imported_at)
            })
            .unwrap_or(self.pieces.len());
        self.pieces.insert(at, piece);
        self.settle();
    }

    /// How many of Gamme's own pieces are missing or changed, and their weight.
    pub fn to_keep(&self) -> (usize, u64) {
        let own = self.rows.iter().filter(|row| row.from.is_none());
        let wanted = own.filter(|row| !matches!(row.stand, Stand::Here(_)));
        wanted.fold((0, 0), |(count, bytes), row| (count + 1, bytes + row.bytes))
    }

    /// Downloads them, each from the list that keeps it the piece it was ([`Shelf::preferred`]).
    pub fn keep_own(&mut self, cx: &mut Context<Self>) {
        let preferred = self.preferred();
        let own = self.files().filter(|(row, _)| row.from.is_none());
        let places = own.map(|(row, file)| match row.stand {
            Stand::Missing => preferred.get(file).map_or(&row.place, |row| &row.place),
            _ => &row.place,
        });
        let places: HashSet<Place> = places.cloned().collect();
        self.keep(&places, cx);
    }

    /// Downloads what is missing or changed of these pieces, whatever lists have them.
    pub fn keep(&mut self, places: &HashSet<Place>, cx: &mut Context<Self>) {
        self.download_those(|row| places.contains(&row.place), cx);
    }

    /// Downloads what is missing or changed of a repository.
    pub fn download_all(&mut self, id: &str, cx: &mut Context<Self>) {
        self.download_those(|row| row.place.0 == id, cx);
    }

    /// Downloads what is missing or changed of the rows that `asked` takes, a repository after the
    /// other.
    fn download_those(&mut self, asked: impl Fn(&Row) -> bool, cx: &mut Context<Self>) {
        let Some(repositories) = self.repositories.clone() else {
            return;
        };
        if self.job.as_ref().is_some_and(|job| job.running) {
            toast(
                Toast::failure("Another download is under way")
                    .detail("Wait for its end, or stop it first."),
                cx,
            );
            return;
        }
        let rows = self.rows.iter();
        let rows = rows.filter(|row| !matches!(row.stand, Stand::Here(_)) && asked(row));
        // One just stopped has its own download again, as when it is asked for alone.
        let stopped = rows.clone().filter(|row| self.stopped(&row.place));
        let stopped: Vec<Place> = stopped.map(|row| row.place.clone()).collect();
        let parts = self.parts(rows.filter(|row| !self.busy(&row.place)));
        for place in &stopped {
            self.download_to(place, Then::Nothing, cx);
        }
        if parts.is_empty() {
            return;
        }
        let mut due = HashSet::new();
        for (source, wanted) in &parts {
            for (key, _) in wanted {
                let place = (source.id.clone(), key.clone());
                self.fetches.insert(place.clone(), Fetch::Waiting);
                due.insert(place);
            }
        }
        // What the last one did not get is still to be tried again after this one.
        let mut earlier = match self.job.take() {
            Some(job) => self.left(&job.failed, &job.here),
            None => Vec::new(),
        };
        earlier.retain(|it| self.fetches.get(&it.place) != Some(&Fetch::Waiting));
        let from = match parts.as_slice() {
            [(source, _)] if !source.own() => Some(source.name().to_owned()),
            _ => None,
        };
        let cancel = Cancel::default();
        let stops = parts
            .iter()
            .map(|(source, _)| (source.id.clone(), Cancel::default()));
        let stops: HashMap<_, _> = stops.collect();
        self.jobs += 1;
        let number = self.jobs;
        let gone = Arc::<Mutex<HashSet<Place>>>::default();
        self.job = Some(Job {
            repositories: parts.iter().map(|(source, _)| source.id.clone()).collect(),
            from,
            total: due.len(),
            arrived: 0,
            due,
            failed: Vec::new(),
            earlier,
            here: here(&self.rows).collect(),
            gone: gone.clone(),
            parts: stops.clone(),
            running: true,
            number,
            cancel: cancel.clone(),
        });
        cx.notify();
        let (send, steps) = async_channel::unbounded();
        let executor = cx.background_executor().clone();
        cx.background_executor()
            .spawn(web::apart(executor, move || {
                for (source, wanted) in &parts {
                    if cancel.cancelled() {
                        return;
                    }
                    let id = &source.id;
                    let gone = |key: &str| {
                        let place = (id.clone(), key.to_owned());
                        gone.lock().unwrap().contains(&place)
                    };
                    repositories.download_all(source, wanted, gone, &stops[id], |step| {
                        send.try_send((id.clone(), step)).ok();
                    });
                }
            }))
            .detach();
        cx.spawn(async move |this, cx| {
            while let Ok((id, step)) = steps.recv().await {
                if this
                    .update(cx, |this, cx| this.stepped(number, id, step, cx))
                    .is_err()
                {
                    return;
                }
            }
            this.update(cx, |this, cx| this.finished(number, cx)).ok();
        })
        .detach();
    }

    /// What to download for these rows, a repository after the other.
    pub fn parts<'a>(&self, rows: impl Iterator<Item = &'a Row>) -> Vec<Part> {
        // With the piece each is the new file of: gone by its turn, it was removed.
        let mut wanted: HashMap<String, Vec<(String, Option<String>)>> = HashMap::new();
        for row in rows {
            let (id, key) = row.place.clone();
            let piece = row.stand.piece().map(str::to_owned);
            wanted.entry(id).or_default().push((key, piece));
        }
        let sources = self.sources.iter();
        let parts = sources.filter_map(|source| {
            let wanted = wanted.remove(&source.id)?;
            Some((source.clone(), wanted))
        });
        parts.collect()
    }

    fn stepped(&mut self, number: usize, id: String, step: Step, cx: &mut Context<Self>) {
        let job = self.job.as_mut().filter(|job| job.number == number);
        // One of a repository removed since is no longer its own.
        let Some(job) = job.filter(|job| job.repositories.contains(&id)) else {
            return;
        };
        match step {
            Step::Started(key) => {
                let place = (id, key);
                // Removed as its turn came, and the library read again since: it is left out.
                if !job.gone.lock().unwrap().contains(&place) {
                    self.fetches.insert(place, Fetch::Getting);
                }
            }
            Step::Arrived(key, piece) => {
                job.arrived += 1;
                let stopping = job.stopping();
                let place = (id, key);
                job.due.remove(&place);
                self.fetches.remove(&place);
                let id = piece.id.clone();
                self.arrived(*piece);
                // Asked for on its way, unless by a download of its own, or all were stopped since.
                if !stopping
                    && !self.alone.contains_key(&place)
                    && let Some(then) = self.thens.remove(&place)
                {
                    self.go_on(&id, then, cx);
                }
            }
            Step::Unwanted(key) => {
                let place = (id, key);
                // One opened before its turn that did not come is still of the total.
                if !job.failed.iter().any(|it| it.place == place) {
                    job.total -= 1;
                }
                job.due.remove(&place);
                // Asked for again, it has a download of its own, or what that one said.
                let its_own = self.alone.contains_key(&place)
                    || matches!(self.fetches.get(&place), Some(Fetch::Failed(_)));
                if !its_own {
                    self.fetches.remove(&place);
                }
            }
            Step::Failed(key, error) => {
                let place = (id, key);
                job.due.remove(&place);
                let row = self.rows.iter().find(|row| row.place == place);
                job.failed.push(Failure {
                    title: row.map_or_else(|| place.1.clone(), |row| row.title.clone()),
                    place: place.clone(),
                });
                self.fetches.insert(place, Fetch::Failed(error.to_string()));
            }
        }
        cx.notify();
    }

    /// Those of `failed` still to get: neither come another way since, nor removed by the player, as is
    /// one that was `here` and is not any more.
    fn left(&self, failed: &[Failure], here: &HashSet<Place>) -> Vec<Failure> {
        let left = |row: &&Row| match row.stand {
            Stand::Here(_) => false,
            Stand::Missing => !here.contains(&row.place),
            Stand::Changed(_) => true,
        };
        let left: HashSet<_> = self
            .rows
            .iter()
            .filter(left)
            .map(|row| &row.place)
            .collect();
        let failed = failed.iter().filter(|it| left.contains(&it.place));
        failed.cloned().collect()
    }

    /// What `job`, once over, has to say of the pieces that did not come: one that came since, or that
    /// the player removed, is not said.
    pub fn failures(&self, job: &Job) -> Vec<Failure> {
        self.left(&job.failed, &job.here)
    }

    /// The job is over: done, stopped, or with pieces that did not come.
    fn finished(&mut self, number: usize, cx: &mut Context<Self>) {
        let Some(job) = self.job.take_if(|job| job.number == number) else {
            return;
        };
        self.thens.retain(|place, _| self.alone.contains_key(place));
        // A piece being downloaded alone was never the job's.
        self.fetches.retain(|place, fetch| {
            self.alone.contains_key(place) || !matches!(fetch, Fetch::Waiting | Fetch::Getting)
        });
        if job.cancel.cancelled() {
            let (here, all) = self.count_of(&job);
            let detail =
                format!("{here} of {all} pieces are here. The others can be downloaded later.");
            toast(Toast::success("Download stopped").detail(detail), cx);
        } else if job.arrived == 0 && job.failed.is_empty() {
            // Each was removed before its file came, or was here already: nothing to say of it.
        } else if job.failed.is_empty() {
            toast(
                Toast::success(format!("Downloaded {}", pieces(job.arrived)))
                    .detail("They work without a network."),
                cx,
            );
        }
        self.say_failures(job);
        self.refresh(cx);
        cx.notify();
    }

    /// A job that is over stays while there are pieces that did not come to say, the earlier ones too.
    fn say_failures(&mut self, mut job: Job) {
        let mut failed = self.left(&job.earlier, &job.here);
        failed.append(&mut job.failed);
        if failed.is_empty() {
            return;
        }
        for it in &failed {
            if !job.repositories.contains(&it.place.0) {
                job.repositories.push(it.place.0.clone());
            }
        }
        job.failed = failed;
        job.earlier.clear();
        job.running = false;
        self.job = Some(job);
    }

    /// Stops the download of several pieces, at the one it is at.
    pub fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = &self.job {
            job.cancel.cancel();
            job.parts.values().for_each(Cancel::cancel);
            cx.notify();
        }
    }

    /// Downloads again what the last job did not get, but for a piece the player removed since: one
    /// that was here and is not any more.
    pub fn retry(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.job.take_if(|job| !job.running) {
            self.forget_failures(&job);
            let left = self.failures(&job).into_iter();
            let left: HashSet<Place> = left.map(|it| it.place).collect();
            self.keep(&left, cx);
            cx.notify();
        }
    }

    fn forget_failures(&mut self, job: &Job) {
        self.fetches.retain(|(id, _), fetch| {
            !job.repositories.contains(id) || !matches!(fetch, Fetch::Failed(_))
        });
    }

    /// Puts away what the last job said of its failures.
    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        if let Some(job) = self.job.take_if(|job| !job.running) {
            self.forget_failures(&job);
            cx.notify();
        }
    }

    /// Whether something is being written: the window waits for it before it restarts.
    pub fn is_downloading(&self) -> bool {
        !self.alone.is_empty() || self.job.as_ref().is_some_and(|job| job.running)
    }

    /// What reads an address, for the page that adds one: blocking, to run off the main thread.
    pub fn checker(&self) -> Option<Repositories> {
        self.repositories.clone()
    }

    /// Adds a repository that was checked, then calls `done` with its id, or why it was not.
    pub fn add(
        &mut self,
        found: Found,
        done: impl FnOnce(Result<String, ListError>, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) {
        let Some(repositories) = self.repositories.clone() else {
            return;
        };
        // Gamme quitting waits for it.
        let adding = last_writes::spawn(async move { repositories.add(&found) }, cx);
        cx.spawn(async move |this, cx| {
            let Ok(added) = adding.recv().await else {
                return;
            };
            this.update(cx, |this, cx| {
                let added = added.map(|source| {
                    toast(Toast::success("Added ").quoted_title(source.name()), cx);
                    let id = source.id.clone();
                    // Here at once, for the page that opens on it.
                    this.asked += 1;
                    this.sources.push(source);
                    this.settle();
                    this.refresh(cx);
                    cx.notify();
                    id
                });
                done(added, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Removes a piece from the library, whatever it came from; its progress stays.
    pub fn remove_piece(&mut self, id: &str, cx: &mut Context<Self>) {
        let piece = self.pieces.iter().find(|piece| piece.id == id);
        let (Some(library), Some(piece)) = (self.library.clone(), piece.cloned()) else {
            return;
        };
        let repositories = self.repositories.clone();
        // Its downloads stop as it leaves, before its turn in a job, or its file, can come; a removal
        // that fails leaves them be.
        let places = self.rows.iter().filter(|row| row.stand.piece() == Some(id));
        let places: Vec<Place> = places.map(|row| row.place.clone()).collect();
        let alone: Vec<Cancel> = places
            .iter()
            .filter_map(|place| self.alone.get(place).cloned())
            .collect();
        let gone = self.job.as_ref().map(|job| job.gone.clone());
        let stop = move || {
            alone.iter().for_each(Cancel::cancel);
            if let Some(gone) = gone {
                gone.lock().unwrap().extend(places);
            }
        };
        let title = piece.title.clone();
        // Gamme quitting waits for it.
        let remove = async move {
            match repositories {
                Some(repositories) => repositories.remove_piece(&piece.id, stop),
                None => library.remove_then(&piece.id, stop),
            }
        };
        let removing = last_writes::spawn(remove, cx);
        cx.spawn(async move |this, cx| {
            let Ok(removed) = removing.recv().await else {
                return;
            };
            this.update(cx, |this, cx| {
                match removed {
                    Ok(()) => toast(Toast::success("Removed ").quoted_title(&title), cx),
                    Err(error) => toast(
                        Toast::failure("The piece was not removed").detail(error.to_string()),
                        cx,
                    ),
                }
                this.refresh(cx);
            })
            .ok();
        })
        .detach();
    }

    /// The job goes on without the pieces of the repository `id`, or stops when it has no others.
    fn leave_out(&mut self, id: &str) {
        let Some(mut job) = self.job.take() else {
            return;
        };
        let its = |place: &Place| place.0 == id;
        // Those it still had to get, one the player just removed too, and those it did not.
        let due = job.due.iter().filter(|place| its(place));
        let failed = job.failed.iter().filter(|it| its(&it.place));
        // One of an earlier job is not in the total.
        job.total = job.total.saturating_sub(due.count() + failed.count());
        job.due.retain(|place| !its(place));
        job.repositories.retain(|it| it != id);
        job.failed.retain(|it| !its(&it.place));
        job.earlier.retain(|it| !its(&it.place));
        let alone = &self.alone;
        self.thens
            .retain(|place, _| !its(place) || alone.contains_key(place));
        if let Some(part) = job.parts.get(id) {
            part.cancel();
        }
        if job.running && job.repositories.is_empty() {
            job.cancel.cancel();
            // What is left of it is no longer its thread's.
            self.jobs += 1;
            job.number = self.jobs;
            self.say_failures(job);
        } else if job.running || !job.failed.is_empty() {
            self.job = Some(job);
        }
    }

    /// How many pieces downloaded from a repository are here: what its removal is about. One the
    /// player imported himself is not one of them.
    pub fn downloaded(&self, id: &str) -> usize {
        self.pieces
            .iter()
            .filter(|piece| {
                piece
                    .source
                    .as_ref()
                    .is_some_and(|source| source.repository == id)
            })
            .count()
    }

    pub fn remove_source(&mut self, id: &str, leaving: Leaving, cx: &mut Context<Self>) {
        let (Some(repositories), Some(source)) =
            (self.repositories.clone(), self.source(id).cloned())
        else {
            return;
        };
        // Its downloads stop: one that ends after the removal keeps nothing (`repositories.rs`).
        self.leave_out(id);
        for (_, cancel) in self.alone.iter().filter(|((of, _), _)| of == id) {
            cancel.cancel();
        }
        self.fetches.retain(|(of, _), _| of != id);
        let count = self.downloaded(id);
        let name = source.name().to_owned();
        // Gamme quitting waits for it.
        let remove = async move { repositories.remove(&source, leaving) };
        let removing = last_writes::spawn(remove, cx);
        cx.spawn(async move |this, cx| {
            let Ok(removed) = removing.recv().await else {
                return;
            };
            this.update(cx, |this, cx| {
                match removed {
                    Ok(()) => {
                        let title = Toast::success("Removed ").quoted_title(&name);
                        let kept = pieces(count);
                        toast(
                            match leaving {
                                _ if count == 0 => title,
                                Leaving::All => {
                                    title.detail(format!("{kept} downloaded from it stay here."))
                                }
                                Leaving::Progress => {
                                    title.detail(format!("{kept} removed, their progress kept."))
                                }
                                Leaving::Nothing => {
                                    title.detail(format!("{kept} removed, with their progress."))
                                }
                            },
                            cx,
                        );
                    }
                    Err(error) => {
                        let why = not_removed(&error);
                        toast(Toast::failure("The list was not removed").detail(why), cx)
                    }
                }
                this.refresh(cx);
            })
            .ok();
        })
        .detach();
    }
}

/// The title and composer of a piece as they can be shown: an older Gamme kept them with what hides
/// or reorders a text. Its file stays as it is.
fn clean(piece: &mut Piece) {
    piece.title = piece.shown_title();
    let composer = piece.composer.as_deref().map(piece_file::shown);
    piece.composer = composer.filter(|composer| !composer.is_empty());
}

/// The pieces of the lists that are here, in `rows`.
fn here(rows: &[Row]) -> impl Iterator<Item = Place> {
    let here = rows.iter().filter(|row| row.stand != Stand::Missing);
    here.map(|row| row.place.clone())
}

/// Why a list was not removed.
pub fn not_removed(error: &io::Error) -> String {
    match error.kind() {
        // The system has an error of this kind too, which says something else.
        io::ErrorKind::TimedOut if error.raw_os_error().is_none() => {
            "Nothing was removed. Close the other Gamme window, then try again.".to_owned()
        }
        _ => error.to_string(),
    }
}

/// Why a piece did not come, as a sentence, with what to look at.
pub fn said(error: &PieceError) -> String {
    match error {
        PieceError::Web(web::Error::NoAnswer(_)) => {
            "Its address does not answer: check the network. The pieces already here still play."
                .to_owned()
        }
        error => {
            let error = error.to_string();
            let mut letters = error.chars();
            let first = letters.next().map(|first| first.to_uppercase().to_string());
            format!("{}{}.", first.unwrap_or_default(), letters.as_str())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::Ordering::Relaxed;

    use gpui_design_system::ToastStack;
    use gpui_kit::{AppContext as _, Entity, TestAppContext};

    use super::*;
    use crate::last_writes::testing::{after_gpui, run_then_quit};
    use crate::progress::Run;
    use crate::repositories::testing::{ADDRESS, Apart, World, score, until};

    fn shelf(world: &World, cx: &mut TestAppContext) -> Entity<Shelf> {
        let (library, store) = (world.library().clone(), world.store().clone());
        let repositories = world.repositories.clone();
        let shelf = cx.new(|cx| Shelf::with(Some(library), Some(repositories), Some(store), cx));
        cx.run_until_parked();
        shelf
    }

    /// Gamme's own repository, with these pieces.
    fn own(world: &World, keys: &[&str]) {
        let scores: Vec<_> = keys.iter().map(|key| score(key)).collect();
        let pieces: Vec<_> = keys
            .iter()
            .zip(&scores)
            .map(|(key, bytes)| (*key, bytes.as_slice()))
            .collect();
        world.publish(crate::repositories::OWN, &pieces);
    }

    fn own_id(shelf: &Entity<Shelf>, cx: &mut TestAppContext) -> String {
        shelf.read_with(cx, |shelf, _| shelf.own().unwrap().id.clone())
    }

    #[gpui_kit::test]
    fn the_first_launch_reads_the_list_and_a_click_downloads_and_plays(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1", "2"]);
        let shelf = shelf(&world, cx);
        let first = shelf.read_with(cx, |shelf, _| {
            assert!(shelf.pieces.is_empty());
            assert!(!shelf.no_list());
            shelf.first().unwrap().clone()
        });
        let played = Rc::new(RefCell::new(Vec::new()));
        let heard = played.clone();
        cx.update(|cx| {
            cx.subscribe(&shelf, move |_, Play(piece), _| {
                heard.borrow_mut().push(piece.title.clone());
            })
            .detach();
        });
        shelf.update(cx, |shelf, cx| shelf.open(&first.place, cx));
        cx.run_until_parked();
        assert_eq!(*played.borrow(), ["Study 1"]);
        // Here now, it is played with nothing asked of the network.
        world.lose_network();
        shelf.update(cx, |shelf, cx| shelf.open(&first.place, cx));
        cx.run_until_parked();
        assert_eq!(played.borrow().len(), 2);
        shelf.read_with(cx, |shelf, _| assert_eq!(shelf.pieces.len(), 1));
    }

    #[gpui_kit::test]
    fn a_first_launch_with_no_network_says_so_until_the_list_is_read(cx: &mut TestAppContext) {
        let world = World::new();
        let shelf = shelf(&world, cx);
        shelf.read_with(cx, |shelf, _| {
            assert!(shelf.loaded);
            assert!(shelf.no_list());
            assert!(shelf.first().is_none());
        });
        own(&world, &["1"]);
        shelf.update(cx, |shelf, cx| {
            shelf.try_again(cx);
            assert!(shelf.first_reading());
        });
        cx.run_until_parked();
        shelf.read_with(cx, |shelf, _| {
            assert!(!shelf.no_list());
            assert!(shelf.first().is_some());
        });
    }

    #[gpui_kit::test]
    fn a_list_read_today_is_not_asked_for_again(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1"]);
        shelf(&world, cx);
        world.forget_asked();
        let again = shelf(&world, cx);
        assert!(world.asked().is_empty());
        again.read_with(cx, |shelf, _| assert_eq!(shelf.rows().len(), 1));
    }

    #[gpui_kit::test]
    fn all_are_downloaded_and_the_one_that_failed_is_tried_again(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1", "2", "3"]);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let url = format!("{}scores/2.musicxml", crate::repositories::OWN);
        world.give(&url, Err(web::Error::Refused(500)));
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        cx.run_until_parked();
        shelf.read_with(cx, |shelf, _| {
            let job = shelf.job.as_ref().unwrap();
            assert!(!job.running);
            let failed: Vec<_> = job.failed.iter().map(|it| it.title.as_str()).collect();
            assert_eq!((job.arrived, failed.as_slice()), (2, &["Study 2"][..]));
            assert_eq!(shelf.count(&id), (2, 3));
            assert!(matches!(
                shelf.fetch(&(id.clone(), "2".into())),
                Some(Fetch::Failed(_))
            ));
        });
        world.give(&url, Ok(score("2")));
        world.forget_asked();
        shelf.update(cx, |shelf, cx| shelf.retry(cx));
        cx.run_until_parked();
        assert_eq!(world.asked(), [url]);
        shelf.read_with(cx, |shelf, _| {
            assert!(shelf.job.is_none());
            assert_eq!(shelf.wanted(&id), 0);
        });
    }

    #[gpui_kit::test]
    fn what_failed_is_tried_again_and_not_what_was_removed_meanwhile(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1", "2", "3"]);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        cx.run_until_parked();
        // Their files change, and two of the new ones do not come.
        let scores = ["1 again", "2 again", "3 again"].map(score);
        let [one, two, three] = &scores;
        world.publish(
            crate::repositories::OWN,
            &[("1", one), ("2", two), ("3", three)],
        );
        shelf.update(cx, |shelf, cx| shelf.read_list(&id, true, cx));
        cx.run_until_parked();
        let url = |key: &str| format!("{}scores/{key}.musicxml", crate::repositories::OWN);
        for key in ["2", "3"] {
            world.give(&url(key), Err(web::Error::Refused(500)));
        }
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        cx.run_until_parked();
        world.give(&url("2"), Ok(two.clone()));
        world.give(&url("3"), Ok(three.clone()));
        // The player removes one that came and one that did not.
        for title in ["Study 1", "Study 3"] {
            shelf.update(cx, |shelf, cx| {
                let piece = shelf.pieces.iter().find(|piece| piece.title == title);
                let piece = piece.unwrap().id.clone();
                shelf.remove_piece(&piece, cx);
            });
            cx.run_until_parked();
        }
        world.forget_asked();
        shelf.update(cx, |shelf, cx| shelf.retry(cx));
        cx.run_until_parked();
        assert_eq!(world.asked(), [url("2")]);
        shelf.read_with(cx, |shelf, _| {
            assert!(shelf.job.is_none());
            assert_eq!(shelf.pieces.len(), 1);
        });
    }

    #[gpui_kit::test]
    fn what_failed_then_came_and_was_removed_is_not_tried_again(cx: &mut TestAppContext) {
        came_then_removed(false, cx);
    }

    #[gpui_kit::test]
    fn what_failed_then_was_imported_and_removed_is_not_tried_again(cx: &mut TestAppContext) {
        came_then_removed(true, cx);
    }

    /// "2" fails, comes by its own row or as a file the player has, and is removed.
    fn came_then_removed(imported: bool, cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1", "2"]);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let url = format!("{}scores/2.musicxml", crate::repositories::OWN);
        world.give(&url, Err(web::Error::Refused(500)));
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        cx.run_until_parked();
        world.give(&url, Ok(score("2")));
        // It comes by its own row, or the player has its file.
        if imported {
            let file = world.home.path().join("mine.musicxml");
            std::fs::write(&file, score("2")).unwrap();
            world.library().import(&file).unwrap();
            shelf.update(cx, |shelf, cx| shelf.refresh(cx));
        } else {
            shelf.update(cx, |shelf, cx| {
                shelf.download(&(id.clone(), "2".into()), false, cx);
            });
        }
        cx.run_until_parked();
        shelf.update(cx, |shelf, cx| {
            assert_eq!(shelf.count(&id), (2, 2));
            let row = shelf.rows().iter().find(|row| row.place.1 == "2");
            let piece = row.unwrap().stand.piece().unwrap().to_owned();
            shelf.remove_piece(&piece, cx);
        });
        cx.run_until_parked();
        shelf.read_with(cx, |shelf, _| assert_eq!(shelf.count(&id), (1, 2)));
        world.forget_asked();
        shelf.update(cx, |shelf, cx| shelf.retry(cx));
        cx.run_until_parked();
        let back = world.asked();
        assert!(
            back.is_empty(),
            "removed, it came back (imported: {imported}): {back:?}"
        );
        shelf.read_with(cx, |shelf, _| {
            assert!(shelf.job.is_none());
            assert_eq!(shelf.count(&id), (1, 2));
        });
    }

    #[gpui_kit::test]
    fn what_was_removed_then_asked_for_again_is_tried_again(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1", "2"]);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let place = (id.clone(), "2".to_owned());
        let url = format!("{}scores/2.musicxml", crate::repositories::OWN);
        world.give(&url, Err(web::Error::Refused(500)));
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        cx.run_until_parked();
        world.give(&url, Ok(score("2")));
        shelf.update(cx, |shelf, cx| shelf.download(&place, false, cx));
        cx.run_until_parked();
        shelf.update(cx, |shelf, cx| {
            let row = shelf.rows().iter().find(|row| row.place == place);
            let piece = row.unwrap().stand.piece().unwrap().to_owned();
            shelf.remove_piece(&piece, cx);
        });
        cx.run_until_parked();
        // The player wants it back, and it does not come.
        world.give(&url, Err(web::Error::Refused(500)));
        shelf.update(cx, |shelf, cx| shelf.download(&place, false, cx));
        cx.run_until_parked();
        world.give(&url, Ok(score("2")));
        world.forget_asked();
        shelf.update(cx, |shelf, cx| shelf.retry(cx));
        cx.run_until_parked();
        assert_eq!(world.asked(), [url], "wanted again, it was left out");
        shelf.read_with(cx, |shelf, _| assert_eq!(shelf.count(&id), (2, 2)));
    }

    #[gpui_kit::test]
    fn a_changed_piece_asked_for_alone_then_removed_is_not_tried_again(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1"]);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        cx.run_until_parked();
        let again = score("1 again");
        world.publish(crate::repositories::OWN, &[("1", &again)]);
        shelf.update(cx, |shelf, cx| shelf.read_list(&id, true, cx));
        cx.run_until_parked();
        let url = format!("{}scores/1.musicxml", crate::repositories::OWN);
        world.give(&url, Err(web::Error::Refused(500)));
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        cx.run_until_parked();
        // Its new file does not come by its own row either.
        shelf.update(cx, |shelf, cx| {
            shelf.download(&(id.clone(), "1".into()), false, cx);
        });
        cx.run_until_parked();
        world.give(&url, Ok(again));
        shelf.update(cx, |shelf, cx| {
            let piece = shelf.pieces[0].id.clone();
            shelf.remove_piece(&piece, cx);
        });
        cx.run_until_parked();
        world.forget_asked();
        shelf.update(cx, |shelf, cx| shelf.retry(cx));
        cx.run_until_parked();
        let back = world.asked();
        assert!(back.is_empty(), "removed, it came back: {back:?}");
    }

    #[gpui_kit::test]
    fn a_changed_piece_removed_just_before_a_new_try_stays_removed(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1"]);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        cx.run_until_parked();
        let again = score("1 again");
        world.publish(crate::repositories::OWN, &[("1", &again)]);
        shelf.update(cx, |shelf, cx| shelf.read_list(&id, true, cx));
        cx.run_until_parked();
        let url = format!("{}scores/1.musicxml", crate::repositories::OWN);
        world.give(&url, Err(web::Error::Refused(500)));
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        cx.run_until_parked();
        world.give(&url, Ok(again));
        let piece = shelf.read_with(cx, |shelf, _| shelf.pieces[0].id.clone());
        shelf.update(cx, |shelf, cx| shelf.remove_piece(&piece, cx));
        // Until it has left the disk, and no further: the window does not know it yet.
        while world.library().piece(&piece).is_some() {
            assert!(cx.executor().tick(), "nothing removes it");
        }
        world.forget_asked();
        shelf.update(cx, |shelf, cx| {
            assert_eq!(shelf.rows()[0].stand, Stand::Changed(piece.clone()));
            shelf.retry(cx);
        });
        cx.run_until_parked();
        let back = world.asked();
        assert!(back.is_empty(), "removed, it came back: {back:?}");
        shelf.read_with(cx, |shelf, _| {
            assert!(shelf.job.is_none());
            assert!(shelf.pieces.is_empty());
        });
    }

    #[gpui_kit::test]
    fn what_came_and_was_removed_during_a_new_try_stays_removed(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1", "2"]);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let url = |key: &str| format!("{}scores/{key}.musicxml", crate::repositories::OWN);
        for key in ["1", "2"] {
            world.give(&url(key), Err(web::Error::Refused(500)));
        }
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        cx.run_until_parked();
        for key in ["1", "2"] {
            world.give(&url(key), Ok(score(key)));
        }
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("2")).unwrap();
        let mine = world.library().import(&file).unwrap();
        world.library().remove(&mine.id).unwrap();
        world.forget_asked();
        shelf.update(cx, |shelf, cx| {
            shelf.retry(cx);
            // The window sees it come, then go, before its turn.
            shelf.pieces.push(mine);
            shelf.settle();
            assert_eq!(shelf.count(&id), (1, 2));
            shelf.pieces.clear();
            shelf.settle();
        });
        cx.run_until_parked();
        assert_eq!(world.asked(), [url("1")], "removed, it came back");
        shelf.read_with(cx, |shelf, _| {
            assert!(shelf.job.is_none());
            assert_eq!(shelf.count(&id), (1, 2));
            assert_eq!(shelf.fetch(&(id.clone(), "2".into())), None);
        });
    }

    #[gpui_kit::test]
    fn what_was_removed_during_a_new_try_can_be_asked_for_again(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1", "2"]);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let place = (id.clone(), "2".to_owned());
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("2")).unwrap();
        let mine = world.library().import(&file).unwrap();
        world.library().remove(&mine.id).unwrap();
        world.forget_asked();
        shelf.update(cx, |shelf, cx| {
            shelf.download_all(&id, cx);
            shelf.pieces.push(mine);
            shelf.settle();
            shelf.pieces.clear();
            shelf.settle();
            assert_eq!(shelf.fetch(&place), None, "it still waits for its turn");
            shelf.download(&place, false, cx);
            assert_eq!(shelf.fetch(&place), Some(&Fetch::Getting));
        });
        cx.run_until_parked();
        let mut asked = world.asked();
        asked.sort();
        let url = |key: &str| format!("{}scores/{key}.musicxml", crate::repositories::OWN);
        assert_eq!(asked, [url("1"), url("2")], "each once");
        shelf.read_with(cx, |shelf, _| assert_eq!(shelf.count(&id), (2, 2)));
    }

    #[gpui_kit::test]
    fn a_piece_is_left_out_of_a_new_try_from_the_moment_it_is_removed(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1", "2"]);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("2")).unwrap();
        let mine = world.library().import(&file).unwrap();
        let gone = shelf.update(cx, |shelf, cx| {
            shelf.download_all(&id, cx);
            shelf.pieces.push(mine.clone());
            shelf.settle();
            shelf.remove_piece(&mine.id, cx);
            shelf.job.as_ref().unwrap().gone.clone()
        });
        // Until it has left the disk, and no further: the library is not read again yet.
        while world.library().piece(&mine.id).is_some() {
            assert!(cx.executor().tick(), "nothing removes it");
        }
        let removed = (id.clone(), "2".to_owned());
        assert_eq!(*gone.lock().unwrap(), HashSet::from([removed]));
        cx.run_until_parked();
        shelf.read_with(cx, |shelf, _| assert_eq!(shelf.count(&id), (1, 2)));
    }

    #[gpui_kit::test]
    fn a_piece_removed_while_its_file_arrives_with_the_others_stays_removed(
        cx: &mut TestAppContext,
    ) {
        removed_on_its_way(false, cx);
    }

    #[gpui_kit::test]
    fn a_piece_removed_while_its_file_arrives_alone_stays_removed(cx: &mut TestAppContext) {
        removed_on_its_way(true, cx);
    }

    /// The file of "1" is on its way, asked for `alone` or with its whole repository, when the player
    /// imports it, then removes it.
    fn removed_on_its_way(alone: bool, cx: &mut TestAppContext) {
        let mut world = World::new();
        own(&world, &["1"]);
        // A window reads the list; the web is slow for the next one.
        shelf(&world, cx);
        let slow = world.slow_down();
        let _apart = Apart::new(cx);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let place = (id.clone(), "1".to_owned());
        shelf.update(cx, |shelf, cx| match alone {
            true => shelf.download(&place, false, cx),
            false => shelf.download_all(&id, cx),
        });
        until(cx, |_| slow.waiting.load(Relaxed) == 1);
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("1")).unwrap();
        let mine = world.library().import(&file).unwrap();
        shelf.update(cx, |shelf, cx| shelf.refresh(cx));
        cx.run_until_parked();
        shelf.update(cx, |shelf, cx| {
            assert_eq!(shelf.count(&id), (1, 1));
            shelf.remove_piece(&mine.id, cx);
        });
        cx.run_until_parked();
        assert!(world.library().list().is_empty());
        let shown = shelf.read_with(cx, |shelf, _| shelf.fetch(&place).cloned());
        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        assert!(!slow.held.load(Relaxed), "the removal waited for the web");
        let back = world.library().list();
        assert!(back.is_empty(), "removed, it came back: {back:?}");
        shelf.read_with(cx, |shelf, _| {
            assert!(shelf.job.is_none());
            assert_eq!(shelf.fetch(&place), None);
        });
        // Alone, its download is stopped, and says so until it has ended.
        if !alone {
            assert_eq!(shown, None, "removed, it was still said to download");
        }

        // The player wants it again.
        shelf.update(cx, |shelf, cx| shelf.download(&place, false, cx));
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        shelf.read_with(cx, |shelf, _| assert_eq!(shelf.count(&id), (1, 1)));
    }

    #[gpui_kit::test]
    fn a_piece_removed_as_its_turn_comes_is_not_said_to_download(cx: &mut TestAppContext) {
        let mut world = World::new();
        own(&world, &["1", "2"]);
        // A window reads the list; the web is slow for the next one.
        shelf(&world, cx);
        let slow = world.slow_down();
        let _apart = Apart::new(cx);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let place = (id.clone(), "2".to_owned());
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        until(cx, |_| slow.waiting.load(Relaxed) == 1);
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("2")).unwrap();
        let mine = world.library().import(&file).unwrap();
        shelf.update(cx, |shelf, cx| shelf.refresh(cx));
        cx.run_until_parked();
        shelf.update(cx, |shelf, cx| shelf.remove_piece(&mine.id, cx));
        cx.run_until_parked();
        let shown = shelf.update(cx, |shelf, cx| {
            assert_eq!(shelf.count(&id), (0, 2));
            assert_eq!(shelf.fetch(&place), None);
            // The job looked whether it was removed just before it was, and for it on the disk just
            // after: its step comes once the library is read again.
            let number = shelf.job.as_ref().unwrap().number;
            shelf.stepped(number, id.clone(), Step::Started("2".into()), cx);
            shelf.fetch(&place).cloned()
        });
        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        assert_eq!(shown, None, "removed, it is said to download again");
    }

    /// Where the only row stands a moment later: nothing is asked of this window, only time passes.
    fn stands_later(shelf: &Entity<Shelf>, cx: &mut TestAppContext) -> Stand {
        cx.executor().advance_clock(2 * LOOK_EVERY);
        cx.run_until_parked();
        shelf.read_with(cx, |shelf, _| shelf.rows()[0].stand.clone())
    }

    /// The file of "1", imported.
    fn import_one(world: &World) -> Piece {
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("1")).unwrap();
        world.library().import(&file).unwrap()
    }

    #[gpui_kit::test]
    fn a_piece_another_window_imports_is_shown_so(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1"]);
        let shelf = shelf(&world, cx);
        assert_eq!(stands_later(&shelf, cx), Stand::Missing);
        let mine = import_one(&world);
        assert_eq!(
            stands_later(&shelf, cx),
            Stand::Here(mine.id),
            "imported by another window, it is still to download"
        );
    }

    #[gpui_kit::test]
    fn a_piece_another_window_removes_is_shown_so(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1"]);
        let mine = import_one(&world);
        let shelf = shelf(&world, cx);
        assert_eq!(stands_later(&shelf, cx), Stand::Here(mine.id.clone()));
        world.library().remove(&mine.id).unwrap();
        assert_eq!(
            stands_later(&shelf, cx),
            Stand::Missing,
            "removed by another window, it is still here"
        );
    }

    /// The Gamme closed just before may still be writing them.
    #[gpui_kit::test]
    fn stars_another_gamme_writes_late_are_shown(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1"]);
        let mine = import_one(&world);
        let shelf = shelf(&world, cx);
        shelf.update(cx, |shelf, _| shelf.look_inside(true));
        stands_later(&shelf, cx);
        let run = Run {
            at: 1_767_200_000,
            speed: 100,
            score: 900,
            accuracy: Some(95),
            best_combo: 12,
            stars: 2,
            waited: false,
            aided: false,
            whole: true,
            both: Some(true),
        };
        world.store().record(&mine.id, run).unwrap();
        stands_later(&shelf, cx);
        let stars = shelf.read_with(cx, |shelf, _| {
            shelf.glances.get(&mine.id).map(|glance| glance.stars)
        });
        assert_eq!(stars, Some(2), "the stars shown are the old ones");
    }

    /// Gamme quits right after `act`, while another one has the turn of `folder`, which it lets go of
    /// once GPUI waits no more.
    fn quit_after(
        world: &World,
        folder: &str,
        act: impl FnOnce(&mut Shelf, &mut Context<Shelf>) + 'static,
    ) {
        let folder = world.home.path().join("data/gamme").join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let other = std::fs::File::open(folder).unwrap();
        other.lock().unwrap();
        let (library, store) = (world.library().clone(), world.store().clone());
        let repositories = world.repositories.clone();
        let start = move |cx: &mut App| {
            let shelf = cx.new(|_| Shelf::still(library, Some(repositories), Some(store)));
            shelf.update(cx, act);
            after_gpui(move || other.unlock().unwrap(), cx);
        };
        run_then_quit(start, Duration::from_secs(60));
    }

    #[test]
    fn a_piece_removed_just_before_the_quit_is_removed_on_a_slow_disk() {
        let world = World::new();
        let mine = import_one(&world).id;
        quit_after(&world, "library", move |shelf, cx| {
            shelf.remove_piece(&mine, cx);
        });
        assert!(
            world.library().list().is_empty(),
            "the piece removed is back"
        );
    }

    #[test]
    fn a_repository_added_just_before_the_quit_is_kept_on_a_slow_disk() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("1"))]);
        let found = world.repositories.check(ADDRESS, &Cancel::default());
        let found = found.unwrap();
        quit_after(&world, "repositories", move |shelf, cx| {
            shelf.add(found, |_, _| {}, cx);
        });
        let added = world.repositories.list().iter().any(|it| !it.own());
        assert!(added, "the repository added is lost");
    }

    #[test]
    fn a_repository_removed_just_before_the_quit_is_removed_whole_on_a_slow_disk() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("1"))]);
        let list = world.add();
        world.all(&list);
        assert_eq!(world.library().list().len(), 1);
        quit_after(&world, "library", move |shelf, cx| {
            shelf.remove_source(&list.id, Leaving::Progress, cx);
        });
        let there = world.repositories.list().iter().any(|it| !it.own());
        let pieces = world.library().list().len();
        assert_eq!(
            (there, pieces),
            (false, 0),
            "the repository removed is back"
        );
    }

    /// A download is not waited for: the web keeps it for 10 s, and says then that it was held.
    #[test]
    fn gamme_quits_without_the_downloads_and_nothing_is_left_of_them() {
        let mut world = World::new();
        world.publish(ADDRESS, &[("1", &score("1")), ("2", &score("2"))]);
        let list = world.add();
        let slow = world.slow_down();
        let before = world.files();
        let (library, store) = (world.library().clone(), world.store().clone());
        let repositories = world.repositories.clone();
        // On threads of their own, as in the window.
        web::APART.set(true);
        let start = move |cx: &mut App| {
            let shelf = cx.new(|_| Shelf::still(library, Some(repositories), Some(store)));
            shelf.update(cx, |shelf, cx| {
                shelf.download(&(list.id.clone(), "1".into()), false, cx);
                shelf.download_all(&list.id, cx);
            });
        };
        run_then_quit(start, Duration::from_secs(60));
        web::APART.set(false);
        let held = slow.held.load(Relaxed);
        let after = world.files();
        // What still waits gets nothing.
        world.lose_network();
        slow.answer();
        assert!(!held, "the quit waited for the downloads");
        assert!(after == before, "something is left of the downloads");
    }

    /// An older Gamme got the new file of a piece begun as a file of the player's, and noted nothing;
    /// another list still has the old file.
    #[gpui_kit::test]
    fn a_new_file_an_older_gamme_got_is_known_though_removed_before_its_list_is_read(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        let cancel = Cancel::default();
        world.publish(ADDRESS, &[("new", &score("1"))]);
        let list = world.add();
        let mine = import_one(&world);
        world.store().pass_step(&mine.id, "1-4", 0).unwrap();
        world.library().remove(&mine.id).unwrap();
        world.publish(ADDRESS, &[("new", &score("1 again"))]);
        let list = world.repositories.refresh(&list, &cancel).unwrap();
        let get = || {
            let mut lists = world.repositories.list().into_iter();
            let list = lists.find(|it| it.id == list.id).unwrap();
            let got = world
                .repositories
                .download(&list, &list.entries()[0], &cancel);
            got.unwrap().id
        };
        assert_eq!(get(), mine.id);
        let about = world.home.path().join("data/gamme/repositories");
        let about = about.join(&list.id).join("about.json");
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&about).unwrap()).unwrap();
        assert!(json.as_object_mut().unwrap().remove("updated").is_some());
        std::fs::write(&about, json.to_string()).unwrap();
        let others = "https://example.org/others/";
        world.publish(others, &[("old", &score("1"))]);
        let found = world.repositories.check(others, &cancel).unwrap();
        world.repositories.add(&found).unwrap();

        let shelf = shelf(&world, cx);
        shelf.update(cx, |shelf, cx| shelf.remove_piece(&mine.id, cx));
        cx.run_until_parked();
        assert!(world.library().list().is_empty());
        assert_eq!(get(), mine.id, "what was learned is the old file's now");
    }

    #[gpui_kit::test]
    fn a_piece_kept_for_offline_opens_once_asked_for_on_its_way(cx: &mut TestAppContext) {
        opened_on_its_way(true, cx);
    }

    #[gpui_kit::test]
    fn a_piece_kept_with_the_others_opens_once_asked_for_on_its_way(cx: &mut TestAppContext) {
        opened_on_its_way(false, cx);
    }

    /// "1" is on its way to be kept, `alone` or with its whole repository, when it is opened.
    fn opened_on_its_way(alone: bool, cx: &mut TestAppContext) {
        let mut world = World::new();
        own(&world, &["1", "2"]);
        // A window reads the list; the web is slow for the next one.
        shelf(&world, cx);
        let slow = world.slow_down();
        let _apart = Apart::new(cx);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let played = Rc::new(RefCell::new(Vec::new()));
        let heard = played.clone();
        cx.update(|cx| {
            cx.subscribe(&shelf, move |_, Play(piece), _| {
                heard.borrow_mut().push(piece.title.clone());
            })
            .detach();
        });
        let place = (id.clone(), "1".to_owned());
        shelf.update(cx, |shelf, cx| match alone {
            true => shelf.download(&place, false, cx),
            false => shelf.download_all(&id, cx),
        });
        until(cx, |cx| {
            slow.waiting.load(Relaxed) == 1
                && shelf.read_with(cx, |it, _| it.fetch(&place) == Some(&Fetch::Getting))
        });
        shelf.update(cx, |shelf, cx| shelf.open(&place, cx));
        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        assert_eq!(*played.borrow(), ["Study 1"], "it was not opened, once");
    }

    /// "2" waits for its turn behind "1", which does not come.
    #[gpui_kit::test]
    fn a_piece_waiting_for_its_turn_opens_once_asked_for(cx: &mut TestAppContext) {
        let mut world = World::new();
        own(&world, &["1", "2"]);
        // A window reads the list; the web is slow for the next one.
        shelf(&world, cx);
        world.forget_asked();
        let slow = world.slow_down();
        let _apart = Apart::new(cx);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let played = Rc::new(RefCell::new(Vec::new()));
        let heard = played.clone();
        cx.update(|cx| {
            cx.subscribe(&shelf, move |_, Play(piece), _| {
                heard.borrow_mut().push(piece.title.clone());
            })
            .detach();
        });
        let place = (id.clone(), "2".to_owned());
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        until(cx, |_| slow.waiting.load(Relaxed) == 1);
        let fetch = shelf.update(cx, |shelf, cx| {
            assert_eq!(shelf.fetch(&place), Some(&Fetch::Waiting));
            shelf.open(&place, cx);
            shelf.fetch(&place).cloned()
        });
        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        assert_eq!(*played.borrow(), ["Study 2"], "it was not opened, once");
        assert_eq!(fetch, Some(Fetch::Getting), "it still waits for the others");
        assert_eq!(world.asked().len(), 2, "it is fetched twice");
        shelf.read_with(cx, |shelf, _| {
            assert!(shelf.job.is_none());
            assert_eq!(shelf.count(&id), (2, 2));
        });
    }

    #[gpui_kit::test]
    fn a_piece_opened_before_its_turn_that_does_not_come_is_tried_again_with_the_others(
        cx: &mut TestAppContext,
    ) {
        let mut world = World::new();
        own(&world, &["1", "2"]);
        // A window reads the list; the web is slow for the next one.
        shelf(&world, cx);
        let url = format!("{}scores/2.musicxml", crate::repositories::OWN);
        world.give(&url, Err(web::Error::Refused(500)));
        let fast = world.repositories.clone();
        let slow = world.slow_down();
        let _apart = Apart::new(cx);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let place = (id.clone(), "2".to_owned());
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        until(cx, |_| slow.waiting.load(Relaxed) == 1);
        shelf.update(cx, |shelf, cx| {
            // Its own download has its answer while "1" still waits.
            shelf.repositories = Some(fast);
            shelf.open(&place, cx);
        });
        let is_failed = |shelf: &Shelf| matches!(shelf.fetch(&place), Some(Fetch::Failed(_)));
        until(cx, |cx| shelf.read_with(cx, |shelf, _| is_failed(shelf)));
        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        shelf.read_with(cx, |shelf, _| {
            let said = shelf.job.as_ref();
            let said = said.map(|job| (job.arrived, job.total, failed(shelf)));
            let wanted = Some((1, 2, vec!["Study 2".to_owned()]));
            assert_eq!(said, wanted, "it is not said to have failed");
        });
    }

    /// "2", opened before its turn, is still on its way when the job is over.
    #[gpui_kit::test]
    fn a_piece_opened_before_its_turn_that_fails_after_the_others_is_said_and_tried_again(
        cx: &mut TestAppContext,
    ) {
        let mut world = World::new();
        own(&world, &["1", "2"]);
        // A window reads the list; the web is slow for the next one.
        shelf(&world, cx);
        let url = format!("{}scores/2.musicxml", crate::repositories::OWN);
        world.give(&url, Err(web::Error::Refused(500)));
        let others = world.slow_down();
        let _apart = Apart::new(cx);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let place = (id.clone(), "2".to_owned());
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        until(cx, |_| others.waiting.load(Relaxed) == 1);
        let its_own = world.slow_down();
        shelf.update(cx, |shelf, cx| {
            shelf.repositories = Some(world.repositories.clone());
            shelf.open(&place, cx);
        });
        until(cx, |_| its_own.waiting.load(Relaxed) == 1);
        others.answer();
        until(cx, |cx| shelf.read_with(cx, |shelf, _| shelf.job.is_none()));
        its_own.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        let said = shelf.read_with(cx, |shelf, _| failed(shelf));
        assert_eq!(said, ["Study 2"], "it is not said to have failed");

        world.give(&url, Ok(score("2")));
        shelf.update(cx, |shelf, cx| shelf.retry(cx));
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        shelf.read_with(cx, |shelf, _| {
            assert!(shelf.job.is_none());
            assert_eq!(shelf.count(&id), (2, 2));
        });
    }

    /// "a", of an added list, is still on its way when a later download, of Gamme's list alone, is over.
    #[gpui_kit::test]
    fn a_piece_that_fails_after_a_download_of_another_list_counts_its_own(cx: &mut TestAppContext) {
        let mut world = World::new();
        own(&world, &["1", "2"]);
        world.publish(ADDRESS, &[("a", &score("a"))]);
        let added = world.add();
        // A window reads the list; the web is slow for the next one.
        shelf(&world, cx);
        for url in [
            format!("{}scores/2.musicxml", crate::repositories::OWN),
            format!("{ADDRESS}scores/a.musicxml"),
        ] {
            world.give(&url, Err(web::Error::Refused(500)));
        }
        let fast = world.repositories.clone();
        let others = world.slow_down();
        let _apart = Apart::new(cx);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let place = (added.id.clone(), "a".to_owned());
        let both = HashSet::from([(id.clone(), "1".to_owned()), place.clone()]);
        shelf.update(cx, |shelf, cx| shelf.keep(&both, cx));
        until(cx, |_| others.waiting.load(Relaxed) == 1);
        let its_own = world.slow_down();
        shelf.update(cx, |shelf, cx| {
            shelf.repositories = Some(world.repositories.clone());
            shelf.open(&place, cx);
        });
        until(cx, |_| its_own.waiting.load(Relaxed) == 1);
        others.answer();
        until(cx, |cx| shelf.read_with(cx, |shelf, _| shelf.job.is_none()));
        shelf.update(cx, |shelf, cx| {
            shelf.repositories = Some(fast);
            shelf.download_all(&id, cx);
        });
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| failed(shelf) == ["Study 2"])
        });
        its_own.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        shelf.read_with(cx, |shelf, _| {
            assert_eq!(failed(shelf), ["Study 2", "Study a"]);
            let counted = shelf.count_of(shelf.job.as_ref().unwrap());
            assert_eq!(counted, (1, 3), "its list is not counted");
        });
    }

    #[gpui_kit::test]
    fn a_piece_asked_for_on_its_way_does_not_open_once_the_others_are_stopped(
        cx: &mut TestAppContext,
    ) {
        let mut world = World::new();
        own(&world, &["1", "2"]);
        // A window reads the list; the web is slow for the next one.
        shelf(&world, cx);
        let fast = world.repositories.clone();
        let slow = world.slow_down();
        let _apart = Apart::new(cx);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let place = (id.clone(), "1".to_owned());
        let played = Rc::new(RefCell::new(0));
        let heard = played.clone();
        cx.update(|cx| {
            cx.subscribe(&shelf, move |_, _: &Play, _| *heard.borrow_mut() += 1)
                .detach();
        });
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        until(cx, |cx| {
            shelf.read_with(cx, |it, _| it.fetch(&place) == Some(&Fetch::Getting))
        });
        shelf.update(cx, |shelf, cx| {
            shelf.open(&place, cx);
            shelf.stop(cx);
            // Its file was put in place just before the stop: its step comes after.
            let source = shelf.source(&id).unwrap();
            let got = fast.download(source, &source.entries()[0], &Cancel::default());
            let step = Step::Arrived("1".into(), Box::new(got.unwrap()));
            let number = shelf.job.as_ref().unwrap().number;
            shelf.stepped(number, id.clone(), step, cx);
        });
        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        assert_eq!(*played.borrow(), 0, "stopped, it opened");
    }

    #[gpui_kit::test]
    fn a_level_kept_just_after_one_of_its_pieces_was_stopped_has_it_too(cx: &mut TestAppContext) {
        let mut world = World::new();
        own(&world, &["1", "2"]);
        // A window reads the list; the web is slow for the next one.
        shelf(&world, cx);
        let slow = world.slow_down();
        let _apart = Apart::new(cx);
        let shelf = shelf(&world, cx);
        let place = (own_id(&shelf, cx), "1".to_owned());
        shelf.update(cx, |shelf, cx| shelf.download(&place, false, cx));
        until(cx, |_| slow.waiting.load(Relaxed) == 1);
        shelf.update(cx, |shelf, cx| {
            shelf.stop_one(&place, cx);
            let level: HashSet<_> = shelf.level(1).map(|row| row.place.clone()).collect();
            assert_eq!(level.len(), 2);
            shelf.keep(&level, cx);
        });
        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        let both = ["Study 1", "Study 2"].map(str::to_owned);
        assert_eq!(world.titles(), both.into(), "the one stopped is skipped");
    }

    #[gpui_kit::test]
    fn a_new_file_stopped_then_asked_for_again_does_not_bring_back_a_piece_removed(
        cx: &mut TestAppContext,
    ) {
        let mut world = World::new();
        own(&world, &["1"]);
        let before = shelf(&world, cx);
        let id = own_id(&before, cx);
        before.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        cx.run_until_parked();
        world.publish(crate::repositories::OWN, &[("1", &score("1 again"))]);
        before.update(cx, |shelf, cx| shelf.read_list(&id, true, cx));
        cx.run_until_parked();
        let slow = world.slow_down();
        let _apart = Apart::new(cx);
        let shelf = shelf(&world, cx);
        let place = (id, "1".to_owned());
        shelf.update(cx, |shelf, cx| shelf.download(&place, false, cx));
        until(cx, |_| slow.waiting.load(Relaxed) == 1);
        shelf.update(cx, |shelf, cx| {
            shelf.stop_one(&place, cx);
            shelf.download(&place, false, cx);
            let piece = shelf.rows()[0].stand.piece().unwrap().to_owned();
            shelf.remove_piece(&piece, cx);
        });
        cx.run_until_parked();
        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        let back = world.library().list();
        assert!(back.is_empty(), "removed, it came back: {back:?}");
    }

    #[gpui_kit::test]
    fn a_piece_that_cannot_be_removed_still_gets_its_new_file_alone(cx: &mut TestAppContext) {
        not_removed_on_its_way(true, cx);
    }

    #[gpui_kit::test]
    fn a_piece_that_cannot_be_removed_still_gets_its_new_file_with_the_others(
        cx: &mut TestAppContext,
    ) {
        not_removed_on_its_way(false, cx);
    }

    /// The new file of "2" is on its way, asked for `alone`, or waits for its turn with its whole
    /// repository, when its removal fails.
    fn not_removed_on_its_way(alone: bool, cx: &mut TestAppContext) {
        use std::os::unix::fs::PermissionsExt as _;

        let mut world = World::new();
        own(&world, &["1", "2"]);
        let before = shelf(&world, cx);
        let id = own_id(&before, cx);
        before.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        cx.run_until_parked();
        let scores = ["1 again", "2 again"].map(score);
        let [one, two] = &scores;
        world.publish(crate::repositories::OWN, &[("1", one), ("2", two)]);
        before.update(cx, |shelf, cx| shelf.read_list(&id, true, cx));
        cx.run_until_parked();
        let slow = world.slow_down();
        let _apart = Apart::new(cx);
        let shelf = shelf(&world, cx);
        let place = (id.clone(), "2".to_owned());
        shelf.update(cx, |shelf, cx| match alone {
            true => shelf.download(&place, false, cx),
            false => shelf.download_all(&id, cx),
        });
        until(cx, |_| slow.waiting.load(Relaxed) == 1);
        let stand = |shelf: &Shelf| {
            let row = shelf.rows().iter().find(|row| row.place == place);
            row.unwrap().stand.clone()
        };
        let library = world.home.path().join("data/gamme/library");
        let allow = |mode| {
            let mode = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(&library, mode).unwrap();
        };
        allow(0o500);
        shelf.update(cx, |shelf, cx| {
            let piece = stand(shelf).piece().unwrap().to_owned();
            shelf.remove_piece(&piece, cx);
        });
        cx.run_until_parked();
        allow(0o700);
        assert_eq!(world.library().list().len(), 2, "it was removed");
        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        let stand = shelf.read_with(cx, |shelf, _| stand(shelf));
        assert!(
            matches!(stand, Stand::Here(_)),
            "its new file was lost: {stand:?}"
        );
    }

    #[gpui_kit::test]
    fn a_piece_imported_before_a_whole_download_looks_is_not_counted_in_it(
        cx: &mut TestAppContext,
    ) {
        let mut world = World::new();
        own(&world, &["1", "2"]);
        // A window reads the list; the web is slow for the next one.
        shelf(&world, cx);
        let slow = world.slow_down();
        let _apart = Apart::new(cx);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let place = (id.clone(), "2".to_owned());
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("2")).unwrap();
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        // Before the job looks at the library.
        world.library().import(&file).unwrap();
        until(cx, |_| slow.waiting.load(Relaxed) == 1);
        cx.run_until_parked();
        let shown = shelf.read_with(cx, |shelf, _| {
            let total = shelf.job.as_ref().unwrap().total;
            (total, shelf.fetch(&place).cloned())
        });
        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        assert_eq!(shown, (1, None), "it is here, and still waited for");
    }

    #[gpui_kit::test]
    fn a_download_that_finds_an_older_gammes_piece_shows_its_title_clean(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1"]);
        let shelf = shelf(&world, cx);
        let place = (own_id(&shelf, cx), "1".to_owned());
        let seen = Rc::new(RefCell::new(Vec::new()));
        let heard = seen.clone();
        cx.update(|cx| {
            // At once: the library is read again after it.
            cx.subscribe(&shelf, move |shelf, Play(piece), cx| {
                let listed = shelf.read(cx).pieces[0].title.clone();
                heard.borrow_mut().push((listed, piece.title.clone()));
            })
            .detach();
        });
        // Another window, of an older Gamme, imports it: this one does not know.
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("1")).unwrap();
        let piece = world.library().import(&file).unwrap();
        let kept = world.library().file(&piece).with_file_name("piece.json");
        let mut old: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&kept).unwrap()).unwrap();
        old["title"] = "Lit\u{202e}tle\u{2800}Étude\u{200b}".into();
        let old = old.to_string();
        std::fs::write(&kept, &old).unwrap();
        shelf.update(cx, |shelf, cx| shelf.open(&place, cx));
        cx.run_until_parked();
        let clean = "Little Étude".to_owned();
        assert_eq!(*seen.borrow(), [(clean.clone(), clean)]);
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), old);
    }

    #[gpui_kit::test]
    fn a_download_with_nothing_left_to_fetch_says_nothing(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1"]);
        let toasts = cx.new(ToastStack::new);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("1")).unwrap();
        world.forget_asked();
        shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
        // Before the job looks at the library.
        world.library().import(&file).unwrap();
        cx.run_until_parked();
        assert!(world.asked().is_empty());
        let said: Vec<_> = toasts.read_with(cx, |toasts, _| {
            let titles = toasts.toasts().map(|toast| toast.title().to_string());
            titles.collect()
        });
        assert!(said.is_empty(), "nothing was downloaded: {said:?}");
        shelf.read_with(cx, |shelf, _| {
            assert!(shelf.job.is_none());
            assert_eq!(shelf.count(&id), (1, 1));
        });
    }

    #[gpui_kit::test]
    fn a_title_kept_by_an_older_gamme_is_cleaned_as_shown_and_not_on_the_disk(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("mine")).unwrap();
        let piece = world.library().import(&file).unwrap();
        let kept = world.library().file(&piece).with_file_name("piece.json");
        let mut old: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&kept).unwrap()).unwrap();
        old["title"] = "Lit\u{202e}tle\u{2800}Étude\u{200b}".into();
        old["composer"] = "A. Wri\u{200d}ter".into();
        let old = old.to_string();
        std::fs::write(&kept, &old).unwrap();
        let shelf = shelf(&world, cx);
        shelf.read_with(cx, |shelf, _| {
            assert_eq!(shelf.pieces[0].title, "Little Étude");
            assert_eq!(shelf.pieces[0].composer.as_deref(), Some("A. Writer"));
        });
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), old);
    }

    /// The titles said not to have come.
    fn failed(shelf: &Shelf) -> Vec<String> {
        let job = shelf.job.iter().filter(|job| !job.running);
        let failed = job.flat_map(|job| shelf.failures(job));
        failed.map(|it| it.title).collect()
    }

    #[gpui_kit::test]
    fn what_failed_before_is_said_again_however_the_next_download_ends(cx: &mut TestAppContext) {
        for ends in ["stopped", "its list removed", "come alone"] {
            let world = World::new();
            own(&world, &["1", "2"]);
            world.publish(ADDRESS, &[("e", &score("e")), ("f", &score("f"))]);
            let added = world.add();
            let shelf = shelf(&world, cx);
            let id = own_id(&shelf, cx);
            let url = format!("{}scores/2.musicxml", crate::repositories::OWN);
            world.give(&url, Err(web::Error::Refused(500)));
            shelf.update(cx, |shelf, cx| shelf.download_all(&id, cx));
            cx.run_until_parked();
            assert_eq!(shelf.read_with(cx, |it, _| failed(it).len()), 1);
            world.give(&url, Ok(score("2")));
            shelf.update(cx, |shelf, cx| {
                shelf.download_all(&added.id, cx);
                assert!(failed(shelf).is_empty(), "it downloads");
                match ends {
                    "stopped" => shelf.stop(cx),
                    "its list removed" => shelf.remove_source(&added.id, Leaving::All, cx),
                    _ => shelf.download(&(id.clone(), "2".into()), false, cx),
                }
            });
            cx.run_until_parked();
            if ends == "come alone" {
                shelf.read_with(cx, |shelf, _| {
                    assert!(failed(shelf).is_empty(), "{ends}");
                    assert_eq!(shelf.fetch(&(id.clone(), "2".into())), None);
                    assert_eq!(shelf.count(&id), (2, 2));
                });
                continue;
            }
            assert_eq!(world.titles().len(), 1, "{ends}");
            shelf.read_with(cx, |it, _| assert_eq!(failed(it), ["Study 2"], "{ends}"));
            shelf.update(cx, |shelf, cx| shelf.retry(cx));
            cx.run_until_parked();
            shelf.read_with(cx, |shelf, _| {
                assert!(shelf.job.is_none(), "{ends}");
                assert_eq!(shelf.count(&id), (2, 2), "{ends}");
            });
        }
    }

    #[gpui_kit::test]
    fn a_list_removed_while_a_level_downloads_leaves_the_others_go_on(cx: &mut TestAppContext) {
        let mut world = World::new();
        own(&world, &["1", "2"]);
        world.publish(ADDRESS, &[("e", &score("e")), ("f", &score("f"))]);
        let added = world.add();
        // A window reads the lists; the web is slow for the next one.
        shelf(&world, cx);
        let slow = world.slow_down();
        let _apart = Apart::new(cx);
        let shelf = shelf(&world, cx);
        shelf.update(cx, |shelf, cx| {
            let places = shelf.rows().iter().map(|row| row.place.clone()).collect();
            shelf.keep(&places, cx);
        });
        until(cx, |_| slow.waiting.load(Relaxed) == 1);
        shelf.update(cx, |shelf, cx| {
            assert_eq!(shelf.job.as_ref().unwrap().total, 4);
            shelf.remove_source(&added.id, Leaving::Nothing, cx);
            let job = shelf.job.as_ref().unwrap();
            assert!(job.running && !job.stopping());
            assert_eq!(job.total, 2);
        });
        cx.run_until_parked();
        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        let titles = ["Study 1", "Study 2"].map(str::to_owned);
        assert_eq!(world.titles(), titles.into());
        assert_eq!(slow.waiting.load(Relaxed), 2, "the removed list was asked");
        shelf.read_with(cx, |shelf, _| assert!(shelf.job.is_none()));
    }

    #[gpui_kit::test]
    fn a_changed_piece_removed_then_its_list_are_out_of_the_total(cx: &mut TestAppContext) {
        let mut world = World::new();
        own(&world, &["1"]);
        world.publish(ADDRESS, &[("e", &score("e"))]);
        let added = world.add();
        world.all(&added);
        let piece = world.library().list().remove(0);
        world.publish(ADDRESS, &[("e", &score("e again"))]);
        let cancel = Cancel::default();
        world.repositories.refresh(&added, &cancel).unwrap();
        // A window reads the lists; the web is slow for the next one.
        shelf(&world, cx);
        let slow = world.slow_down();
        let _apart = Apart::new(cx);
        let shelf = shelf(&world, cx);
        shelf.update(cx, |shelf, cx| {
            let places = shelf.rows().iter().map(|row| row.place.clone()).collect();
            shelf.keep(&places, cx);
            assert_eq!(shelf.job.as_ref().unwrap().total, 2);
        });
        until(cx, |_| slow.waiting.load(Relaxed) == 1);
        shelf.update(cx, |shelf, cx| shelf.remove_piece(&piece.id, cx));
        cx.run_until_parked();
        let total = shelf.update(cx, |shelf, cx| {
            assert!(shelf.pieces.is_empty());
            shelf.remove_source(&added.id, Leaving::All, cx);
            shelf.job.as_ref().unwrap().total
        });
        slow.answer();
        until(cx, |cx| {
            shelf.read_with(cx, |shelf, _| !shelf.is_downloading())
        });
        assert_eq!(world.titles(), ["Study 1".to_owned()].into());
        assert_eq!(total, 1, "the piece removed is still in the total");
    }

    #[gpui_kit::test]
    fn a_stop_keeps_what_arrived_and_waits_for_nothing(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1", "2", "3"]);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        shelf.update(cx, |shelf, cx| {
            shelf.download_all(&id, cx);
            assert!(shelf.is_downloading());
            shelf.stop(cx);
        });
        cx.run_until_parked();
        shelf.read_with(cx, |shelf, _| {
            assert!(shelf.job.is_none());
            assert!(!shelf.is_downloading());
            assert!(
                shelf
                    .rows()
                    .iter()
                    .all(|row| shelf.fetch(&row.place).is_none())
            );
        });
    }

    #[gpui_kit::test]
    fn the_end_of_a_whole_download_leaves_a_piece_downloaded_alone_under_way(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        own(&world, &["1", "2"]);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let slow = (id.clone(), "1".to_owned());
        shelf.update(cx, |shelf, cx| {
            // As `download` leaves it until its file is here.
            shelf.fetches.insert(slow.clone(), Fetch::Getting);
            shelf.alone.insert(slow.clone(), Cancel::default());
            shelf.download_all(&id, cx);
        });
        cx.run_until_parked();
        shelf.read_with(cx, |shelf, _| {
            assert!(shelf.job.is_none());
            assert_eq!(shelf.count(&id), (1, 2));
            assert_eq!(shelf.fetch(&slow), Some(&Fetch::Getting));
            assert!(shelf.stoppable(&slow));
            assert!(shelf.is_downloading());
        });
    }

    #[gpui_kit::test]
    fn a_piece_that_arrives_while_the_library_is_read_hides_no_change(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1", "2"]);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("mine")).unwrap();
        world.library().import(&file).unwrap();
        let source = shelf.read_with(cx, |shelf, _| shelf.source(&id).unwrap().clone());
        let piece = world
            .repositories
            .download(&source, &source.entries()[0], &Cancel::default())
            .unwrap();
        shelf.update(cx, |shelf, cx| {
            shelf.refresh(cx);
            // Before the answer, and nothing else asks for one after it.
            shelf.arrived(piece);
            assert_eq!(shelf.pieces.len(), 1);
        });
        cx.run_until_parked();
        shelf.read_with(cx, |shelf, _| assert_eq!(shelf.pieces.len(), 2));
    }

    #[gpui_kit::test]
    fn a_piece_that_arrives_while_the_library_is_read_hides_no_removal(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1", "2"]);
        let shelf = shelf(&world, cx);
        let id = own_id(&shelf, cx);
        let source = shelf.read_with(cx, |shelf, _| shelf.source(&id).unwrap().clone());
        let download = |index: usize| {
            let entry = &source.entries()[index];
            let got = world
                .repositories
                .download(&source, entry, &Cancel::default());
            got.unwrap()
        };
        let (first, second) = (download(0), download(1));
        shelf.update(cx, |shelf, cx| shelf.refresh(cx));
        cx.run_until_parked();
        world.library().remove(&first.id).unwrap();
        shelf.update(cx, |shelf, cx| {
            assert_eq!(shelf.pieces.len(), 2);
            shelf.refresh(cx);
            // Before the answer: a new file of the second.
            shelf.arrived(second.clone());
        });
        cx.run_until_parked();
        shelf.read_with(cx, |shelf, _| assert_eq!(shelf.pieces, [second]));
    }

    #[gpui_kit::test]
    fn what_a_crash_left_in_the_library_goes_at_the_next_start(cx: &mut TestAppContext) {
        use std::time::Duration;

        let world = World::new();
        let file = world.home.path().join("mine.musicxml");
        std::fs::write(&file, score("mine")).unwrap();
        let piece = world.library().import(&file).unwrap();
        let folder = world.library().file(&piece);
        let library = folder.parent().unwrap().parent().unwrap();
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        ended.wait().unwrap();
        let (ended, alive, id) = (ended.id(), std::process::id(), &piece.id);
        let day = Duration::from_secs(24 * 60 * 60);
        let old = |path: &std::path::Path, age| {
            let at = SystemTime::now() - age;
            std::fs::File::open(path).unwrap().set_modified(at).unwrap();
        };
        let leave = |name: String, age| {
            let path = library.join(name);
            std::fs::create_dir(&path).unwrap();
            std::fs::write(path.join("score.musicxml"), "half").unwrap();
            old(&path, age);
            path
        };
        let gone = [
            leave(format!(".removed-{id}-{ended}-0"), day),
            leave(format!(".import-{id}-{ended}-3"), day),
        ];
        let plain = library.join(format!(".import-{id}-{ended}-5"));
        std::fs::write(&plain, "x").unwrap();
        old(&plain, day);
        let elsewhere = world.home.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("file"), "x").unwrap();
        old(&elsewhere, day);
        let link = library.join(format!(".removed-{id}-{ended}-6"));
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();
        let kept = [
            // Another Gamme is still at it, however long it takes.
            leave(format!(".import-{id}-{alive}-0"), day),
            leave(format!(".removed-{id}-{alive}-0"), day),
            // Made a moment ago: its process may be one not seen from here.
            leave(format!(".import-{id}-{ended}-4"), Duration::ZERO),
            // Not named as Gamme's are.
            leave(".import-leftover".into(), day),
            leave(format!(".removed-{id}-{ended}"), day),
            leave(format!("removed-{id}-{ended}-0"), day),
            plain,
            link,
            elsewhere.join("file"),
        ];

        let shelf = shelf(&world, cx);
        for path in gone {
            assert!(!path.exists(), "{}", path.display());
        }
        for path in kept {
            assert!(path.exists(), "{}", path.display());
        }
        shelf.read_with(cx, |shelf, _| assert_eq!(shelf.pieces, [piece]));
    }

    #[gpui_kit::test]
    fn a_piece_a_crash_took_in_a_removal_is_listed_at_the_start_with_its_stars(
        cx: &mut TestAppContext,
    ) {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("1"))]);
        world.all(&world.add());
        let piece = world.library().list().remove(0);
        let run = crate::progress::Run {
            at: 1_700_000_000,
            speed: 75,
            score: 4_200,
            accuracy: Some(95),
            best_combo: 12,
            stars: 2,
            waited: false,
            aided: true,
            whole: true,
            both: Some(true),
        };
        world.store().record(&piece.id, run).unwrap();
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        ended.wait().unwrap();
        let (id, ended) = (&piece.id, ended.id());
        let library = world.home.path().join("data/gamme/library");
        let aside = library.join(format!(".removing-{id}-{ended}-0"));
        std::fs::rename(library.join(id), aside).unwrap();
        let progress = world.home.path().join("state/gamme/progress");
        let aside = progress.join(format!("{id}.json.forgotten-{ended}-0"));
        std::fs::rename(progress.join(format!("{id}.json")), aside).unwrap();

        let shelf = shelf(&world, cx);
        shelf.read_with(cx, |shelf, _| {
            assert_eq!(
                shelf.pieces,
                std::slice::from_ref(&piece),
                "the piece is back"
            );
            assert_eq!(shelf.glances[&piece.id].stars, 2, "and its stars");
        });
    }

    #[gpui_kit::test]
    fn the_lists_are_asked_for_though_the_first_answer_is_overtaken(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1"]);
        let (library, store) = (world.library().clone(), world.store().clone());
        let repositories = world.repositories.clone();
        let shelf = cx.new(|cx| {
            let mut shelf = Shelf::with(Some(library), Some(repositories), Some(store), cx);
            shelf.refresh(cx);
            shelf
        });
        cx.run_until_parked();
        assert_eq!(world.asked().len(), 1);
        shelf.read_with(cx, |shelf, _| assert_eq!(shelf.rows().len(), 1));
    }

    #[gpui_kit::test]
    fn a_repository_not_removed_for_another_window_says_what_to_do(cx: &mut TestAppContext) {
        for held in ["data/gamme/library", "state/gamme/progress"] {
            let world = World::new();
            world.publish(ADDRESS, &[("1", &score("1"))]);
            let repository = world.add();
            world.all(&repository);
            let progress = world.home.path().join("state/gamme/progress");
            std::fs::create_dir_all(progress).unwrap();
            let soon = std::time::Duration::from_millis(50);
            let library = world.library().clone().waiting(soon);
            let store = world.store().clone().waiting(soon);
            let repositories = Repositories::at(
                world.home.path().join("data/gamme/repositories"),
                library.clone(),
                Some(store.clone()),
                world.web.clone(),
            );
            let toasts = cx.new(ToastStack::new);
            let shelf =
                cx.new(|cx| Shelf::with(Some(library), Some(repositories), Some(store), cx));
            cx.run_until_parked();
            let other = std::fs::File::open(world.home.path().join(held)).unwrap();
            other.lock().unwrap();
            shelf.update(cx, |shelf, cx| {
                shelf.remove_source(&repository.id, Leaving::Nothing, cx);
            });
            cx.run_until_parked();
            other.unlock().unwrap();
            let said: Vec<_> = toasts.read_with(cx, |toasts, _| {
                let lines = toasts.toasts().map(|toast| {
                    let detail = toast.second_line().unwrap_or_default();
                    format!("{}: {detail}", toast.title())
                });
                lines.collect()
            });
            let why = "The list was not removed: Nothing was removed. Close the other Gamme \
                       window, then try again.";
            assert_eq!(said, [why], "{held}");
            shelf.read_with(cx, |shelf, _| {
                assert_eq!((shelf.sources.len(), shelf.pieces.len()), (2, 1));
            });
        }
    }

    #[gpui_kit::test]
    fn a_repository_is_added_and_removed_with_its_pieces_kept(cx: &mut TestAppContext) {
        let world = World::new();
        own(&world, &["1"]);
        world.publish(ADDRESS, &[("e", &score("e"))]);
        let shelf = shelf(&world, cx);
        let found = world
            .repositories
            .check(ADDRESS, &Cancel::default())
            .unwrap();
        let added = Rc::new(RefCell::new(None));
        let told = added.clone();
        shelf.update(cx, |shelf, cx| {
            shelf.add(
                found,
                move |id, _| *told.borrow_mut() = Some(id.unwrap()),
                cx,
            );
        });
        cx.run_until_parked();
        let id = added.borrow().clone().unwrap();
        shelf.update(cx, |shelf, cx| {
            assert_eq!(shelf.level(1).count(), 2);
            shelf.download(&(id.clone(), "e".into()), false, cx);
        });
        cx.run_until_parked();
        shelf.update(cx, |shelf, cx| {
            assert_eq!(shelf.downloaded(&id), 1);
            assert!(shelf.offered(&shelf.pieces[0]));
            shelf.remove_source(&id, Leaving::All, cx);
        });
        cx.run_until_parked();
        shelf.read_with(cx, |shelf, _| {
            assert_eq!(shelf.sources.len(), 1);
            assert_eq!(shelf.level(1).count(), 1);
            assert_eq!(shelf.pieces[0].title, "Study e");
            assert!(!shelf.offered(&shelf.pieces[0]), "nowhere to get it again");
        });
    }
}
