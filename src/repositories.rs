//! The repositories the library takes pieces from: Gamme's own, always there, and those the player
//! adds. Each is a folder of `$XDG_DATA_HOME/gamme/repositories`, named by its id: `about.json` its
//! address and when its list was read, `list.json` that list as it came, checked again each time it
//! is read back. What is downloaded goes to the library (`library.rs`), with what the list said of
//! it: a repository removed takes nothing with it unless the player asks. `<id>.links.json`, beside its
//! folder, then keeps which of its pieces were begun as other files, and not its address.
//!
//! Nothing from outside is trusted: `web.rs` bounds and vets what is fetched, `repository.rs`
//! checks the lists, and a piece's file must be the one its list announces (its size, its sum) and
//! a score, before the library sees it.
//!
//! Everything here is blocking: the window runs it off its main thread.

use std::collections::{BTreeMap, HashMap};
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

use crate::library::{self, Library, Piece, Source, Spot};
use crate::progress::Store;
use crate::repository::{Address, AddressError, Entry, LIST, List, MAX_LIST, is_gammes, message};
use crate::web::{self, Cancel, Web};
use crate::{config, paths, piece_file, sessions};

/// Where Gamme's own pieces are: the `pieces/` folder of its Git repository, as `dev` has it, so
/// that they can change without a new version of the app.
pub const OWN: &str = "https://raw.githubusercontent.com/KristenJestin/gamme/dev/pieces/";

/// What Gamme's own repository is named by, rather than by its address: its pieces keep their
/// progress should they move.
const OWN_NAME: &str = "gamme";

/// How long a list is good for before it is read again, in seconds: a day.
const FRESH: u64 = 24 * 60 * 60;

/// The most repositories a player may have.
const MOST: usize = 50;

/// How many pieces in a row may find nobody at the address before the others are given up on.
const GIVE_UP: usize = 3;

const ABOUT: &str = "about.json";
const KEPT_LIST: &str = "list.json";

/// Beside the folder of a repository, by its id: what is kept of it once it is removed.
const LEFT: &str = ".links.json";

/// An older Gamme that writes it again drops the maps it does not know: a piece begun as a file its
/// list has replaced may then come as a new one, its progress still kept, and found again if the list
/// has that file again. A file of their own would not keep them all: that Gamme replaces the list too,
/// and notes nothing of what a map it does not know would say.
#[derive(Serialize, Deserialize)]
struct About {
    address: String,
    added_at: u64,
    /// When its list was last read, in seconds since the epoch.
    read_at: Option<u64>,
    /// When it could not be, since then.
    #[serde(default)]
    failed_at: Option<u64>,
    /// [`Repository::replaced`]: none in a file written before Gamme kept them.
    #[serde(
        default,
        deserialize_with = "or_none",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    replaced: BTreeMap<String, String>,
    /// [`Repository::earlier`], apart: a Gamme that knows `replaced` alone still reads it.
    #[serde(
        default,
        deserialize_with = "or_none",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    earlier: BTreeMap<String, Vec<String>>,
    /// [`Repository::updated`].
    #[serde(
        default,
        deserialize_with = "or_none",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    updated: BTreeMap<String, String>,
}

/// The links to the begun pieces of a repository removed since, for it to have them again once it is
/// added again: nothing else is kept of it, its address neither.
#[derive(Default, Serialize, Deserialize)]
struct Links {
    #[serde(default, deserialize_with = "or_none")]
    replaced: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "or_none")]
    earlier: BTreeMap<String, Vec<String>>,
    #[serde(default, deserialize_with = "or_none")]
    updated: BTreeMap<String, String>,
}

impl Links {
    /// Adds those of `before`, which come after its own.
    fn join(&mut self, before: Self) {
        for (key, id) in before.updated {
            self.updated.entry(key).or_insert(id);
        }
        let replaced = before.replaced.into_iter().map(|(key, id)| (key, vec![id]));
        for (key, ids) in replaced.chain(before.earlier) {
            for id in ids {
                let now = self.replaced.entry(key.clone()).or_insert(id.clone());
                let earlier = self.earlier.entry(key.clone()).or_default();
                if *now != id && !earlier.contains(&id) {
                    earlier.push(id);
                }
            }
        }
        self.earlier.retain(|_, ids| !ids.is_empty());
    }
}

/// A map that cannot be read is lost alone: the repository is still there.
fn or_none<'de, D: Deserializer<'de>, T: DeserializeOwned + Default>(
    map: D,
) -> Result<T, D::Error> {
    let map = serde_json::Value::deserialize(map)?;
    Ok(serde_json::from_value(map).unwrap_or_default())
}

/// One repository, as it is known here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repository {
    /// 24 hex digits: its folder's name, and what its pieces say they come from.
    pub id: String,
    pub address: Address,
    /// The last list read; none before the first.
    pub list: Option<List>,
    pub added_at: u64,
    pub read_at: Option<u64>,
    /// When its list could not be read, if that is the last thing that happened.
    pub failed_at: Option<u64>,
    /// The pieces the player has or began as a file of his own, which its list has replaced since, or
    /// no longer has: by their name in the list, the id of that file, which their progress is kept
    /// under and nothing else tells once they are removed. A piece may be missing from one reading of
    /// the list only: its links stay.
    pub replaced: BTreeMap<String, String>,
    /// The files `replaced` had for them before, the latest first: one begun later does not lose them.
    pub earlier: BTreeMap<String, Vec<String>>,
    /// The pieces that kept the id of another file as they got theirs from its list: what was learned
    /// is theirs, whoever still has that file.
    pub updated: BTreeMap<String, String>,
}

impl Repository {
    fn new(address: Address) -> Self {
        Self {
            id: id_of(&address),
            address,
            list: None,
            added_at: 0,
            read_at: None,
            failed_at: None,
            replaced: BTreeMap::new(),
            earlier: BTreeMap::new(),
            updated: BTreeMap::new(),
        }
    }

    /// Itself, with the links to the begun pieces that `other` has.
    fn linked_as(self, other: &Self) -> Self {
        Self {
            replaced: other.replaced.clone(),
            earlier: other.earlier.clone(),
            updated: other.updated.clone(),
            ..self
        }
    }

    /// Gamme's own cannot be removed.
    pub fn own(&self) -> bool {
        self.id == own_id()
    }

    /// Whether its list gives it Gamme's name, which it does not get.
    pub fn takes_gammes_name(&self) -> bool {
        !self.own() && self.list.as_ref().is_some_and(|it| is_gammes(&it.name))
    }

    pub fn name(&self) -> &str {
        match &self.list {
            Some(list) if self.own() => &list.name,
            Some(list) => name_of(list, &self.address),
            None if self.own() => "Gamme's pieces",
            None => self.address.short(),
        }
    }

    pub fn entries(&self) -> &[Entry] {
        self.list.as_ref().map_or(&[], |list| &list.pieces)
    }

    /// Whether its list is to be read again at `now`. A clock set back does not put it off.
    pub fn due(&self, now: u64) -> bool {
        self.list.is_none() || self.read_at.is_none_or(|at| now < at || now - at >= FRESH)
    }

    /// Where each of its pieces stands, in the order of its list.
    pub fn standings<'a>(&'a self, pieces: &'a [Piece]) -> Vec<(&'a Entry, Standing<'a>)> {
        let mut downloaded: HashMap<&str, &Piece> = HashMap::new();
        let mut files: HashMap<&str, &Piece> = HashMap::new();
        for piece in pieces {
            match &piece.source {
                Some(source) => {
                    if source.repository == self.id {
                        downloaded.insert(&source.key, piece);
                    }
                    files.insert(&source.sha256, piece);
                }
                None => {
                    files.insert(&piece.id, piece);
                }
            }
        }
        self.entries()
            .iter()
            .map(|entry| {
                let standing = match downloaded.get(entry.key.as_str()) {
                    Some(piece) if piece.has_file(&entry.sha256) => Standing::Here(piece),
                    Some(piece) => Standing::Changed(piece),
                    // The same file imported by the player, or got from another repository.
                    None => files
                        .get(entry.sha256.as_str())
                        .or_else(|| files.get(&entry.sha256[..24]))
                        .map_or(Standing::Missing, |piece| Standing::Here(piece)),
                };
                (entry, standing)
            })
            .collect()
    }
}

/// Where a piece of a list stands on this computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing<'a> {
    Missing,
    Here(&'a Piece),
    /// It is here, with a file its repository has since replaced.
    Changed(&'a Piece),
}

/// What the folder `id` of `root` says of its repository, and its address.
fn read_about(root: &Path, id: &str) -> Option<(About, Address)> {
    if !library::is_id(id) {
        return None;
    }
    let about = fs::read(root.join(id).join(ABOUT)).ok()?;
    let about: About = serde_json::from_slice(&about).ok()?;
    let address = Address::parse(&about.address).ok()?;
    Some((about, address))
}

/// The last list read of the repository in `folder`: none before the first, or when it no longer
/// reads.
fn read_list(folder: &Path) -> Option<List> {
    #[cfg(test)]
    testing::LISTS_READ.set(testing::LISTS_READ.get() + 1);
    let bytes = fs::read(folder.join(KEPT_LIST)).ok()?;
    List::parse(&bytes).ok()
}

/// What a piece from `source` needs back before it can be downloaded again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Needs {
    /// Its repository is here, as [`Repositories::list`] has it, and nothing says that it no longer
    /// lists the piece.
    Nothing,
    /// Its repository is here, and the last list read of it no longer has the piece.
    Listing,
    /// The same, but that list has its very file under another id, and no piece here has it: it can
    /// be downloaded, as a new piece.
    NewPiece,
    /// Its repository, removed since: the name it had, none when that name is Gamme's or empty. Its
    /// address went with it, unless it was named by it ([`name_of`]).
    Repository(Option<String>),
}

/// What a piece of `library` from `source` needs. Blocking.
pub fn needs(library: &Library, source: &Source) -> Needs {
    let id = &source.repository;
    let root = library.repositories();
    let about = read_about(&root, id);
    // With no list read, now or ever, nothing is known of what it lists.
    let list = about.as_ref().and_then(|_| read_list(&root.join(id)));
    if *id == own_id() || about.is_some_and(|(_, it)| id_of(&it) == *id) {
        let Some(list) = list else {
            return Needs::Nothing;
        };
        let has = |is: fn(&Entry, &Source) -> bool| list.pieces.iter().any(|it| is(it, source));
        return if has(|entry, source| entry.key == source.key) {
            Needs::Nothing
        } else if has(|entry, source| entry.sha256 == source.sha256)
            && library.with_file(&source.sha256).is_none()
        {
            Needs::NewPiece
        } else {
            Needs::Listing
        };
    }
    let name = source.repository_name.trim();
    let named = !name.is_empty() && !is_gammes(name);
    Needs::Repository(named.then(|| name.to_owned()))
}

/// The changes of the repositories' files take turns: a list read again while its repository is
/// removed does not bring it back.
static CHANGES: Mutex<()> = Mutex::new(());

fn own_id() -> String {
    library::id_of(&library::sum(OWN_NAME.as_bytes()))
}

fn id_of(address: &Address) -> String {
    match address.as_str() {
        OWN => own_id(),
        address => library::id_of(&library::sum(address.as_bytes())),
    }
}

/// What an address holds, before it is added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub address: Address,
    pub list: List,
    bytes: Vec<u8>,
}

impl Found {
    /// The name it will have once added.
    pub fn name(&self) -> &str {
        name_of(&self.list, &self.address)
    }
}

/// The name of a repository that is not Gamme's own: the one its list gives, or its address when
/// that name is Gamme's, for its pieces not to pass for Gamme's.
fn name_of<'a>(list: &'a List, address: &'a Address) -> &'a str {
    match is_gammes(&list.name) {
        true => address.short(),
        false => &list.name,
    }
}

/// Why a list was not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListError {
    Address(AddressError),
    Already,
    TooMany,
    Web(web::Error),
    /// It is no list Gamme reads: why, for whoever publishes it.
    Broken(String),
    Disk(String),
}

impl std::fmt::Display for ListError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Address(error) => error.fmt(f),
            Self::Already => f.write_str("This repository is already in your list."),
            Self::TooMany => write!(f, "Gamme keeps {MOST} repositories at most."),
            Self::Web(web::Error::NoAnswer(_)) => {
                f.write_str("This address does not answer. Check it, or try again later.")
            }
            Self::Web(web::Error::Refused(404)) => {
                f.write_str("There is no list of pieces at this address.")
            }
            Self::Web(web::Error::TooLarge) | Self::Broken(_) => f.write_str(
                "This address answers, but not with a list of pieces that Gamme can read.",
            ),
            Self::Web(error) => write!(f, "The list was not read: {error}."),
            Self::Disk(why) => write!(f, "The repository could not be kept ({why})."),
        }
    }
}

impl ListError {
    /// What whoever publishes the list needs to know.
    pub fn for_publisher(&self) -> Option<&str> {
        match self {
            Self::Broken(why) => Some(why),
            _ => None,
        }
    }
}

/// Why a piece was not downloaded.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PieceError {
    Web(web::Error),
    /// The file is not the one the list announces.
    NotTheOne,
    /// It is, and it is not a score: why, as a phrase that goes after its name.
    NotAScore(String),
    /// The player removed the piece meanwhile: it stays removed.
    Removed,
    Disk(String),
}

impl std::fmt::Display for PieceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Web(error) => write!(f, "{error}"),
            Self::NotTheOne => f.write_str("the file is not the one its repository announces"),
            Self::NotAScore(why) => write!(f, "the file {why}"),
            Self::Removed => f.write_str("the piece was removed meanwhile"),
            Self::Disk(why) => write!(f, "it could not be kept ({why})"),
        }
    }
}

/// What becomes of a repository's downloaded pieces when it is removed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Leaving {
    #[default]
    All,
    Progress,
    Nothing,
}

/// One step of a download of several pieces, by the piece's name in its list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Step {
    Started(String),
    Arrived(String, Box<Piece>),
    /// It is no longer wanted: the player removed it before its file came, or has it already.
    Unwanted(String),
    Failed(String, PieceError),
}

/// Which file says what is kept of each repository, by the name of its folder: another one takes its place
/// at each change, that of its list too.
pub type Lists = BTreeMap<OsString, (Option<SystemTime>, u64)>;

/// The repositories; clones are cheap, and nothing is held open.
#[derive(Clone)]
pub struct Repositories {
    root: PathBuf,
    library: Library,
    store: Option<Store>,
    /// The sessions recorded of the pieces: they go with the pieces' progress.
    sessions: Option<sessions::Store>,
    web: Arc<dyn Web>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

impl Repositories {
    /// The repositories of the data folder, `None` when there is no home to keep them in.
    pub fn open(library: Library) -> Option<Self> {
        let web = Arc::new(web::Curl::default());
        let at = Self::at(paths::repositories()?, library, Store::open(), web);
        Some(Self {
            sessions: sessions::Store::open(),
            ..at
        })
    }

    pub fn at(root: PathBuf, library: Library, store: Option<Store>, web: Arc<dyn Web>) -> Self {
        Self {
            root,
            library,
            store,
            sessions: None,
            web,
        }
    }

    /// Gamme's own, then the others in the order they were added. A folder that is not a
    /// repository is skipped, and a list that no longer reads is as if it had not been read.
    pub fn list(&self) -> Vec<Repository> {
        let own = Repository::new(Address::parse(OWN).expect("Gamme's own address is one"));
        let mut all = vec![self.read(&own.id).unwrap_or(own)];
        let mut others: Vec<_> = fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .filter_map(|entry| self.read(entry.file_name().to_str()?))
            .filter(|repository| !repository.own())
            .collect();
        others.sort_by(|a, b| (a.added_at, &a.id).cmp(&(b.added_at, &b.id)));
        all.extend(others);
        all
    }

    /// Which files they have now: what tells, without reading them, that another Gamme changed them.
    pub fn versions(&self) -> Lists {
        let folders = fs::read_dir(&self.root).into_iter().flatten();
        let folders = folders.filter_map(Result::ok).filter_map(|entry| {
            let about = fs::metadata(entry.path().join(ABOUT)).ok()?;
            Some((entry.file_name(), (about.modified().ok(), about.ino())))
        });
        folders.collect()
    }

    fn read(&self, id: &str) -> Option<Repository> {
        let repository = self.read_but_list(id)?;
        Some(Repository {
            list: read_list(&self.root.join(id)),
            ..repository
        })
    }

    /// [`read`](Self::read) but for the list, which takes long to read when it is.
    fn read_but_list(&self, id: &str) -> Option<Repository> {
        let (about, address) = read_about(&self.root, id)?;
        let repository = Repository {
            id: id_of(&address),
            address,
            list: None,
            added_at: about.added_at,
            read_at: about.read_at,
            failed_at: about.failed_at,
            replaced: about.replaced,
            earlier: about.earlier,
            updated: about.updated,
        };
        // Gamme's own may have moved since: its folder says where it was.
        if id == own_id() {
            return Some(Repository {
                id: own_id(),
                address: Address::parse(OWN).ok()?,
                ..repository
            });
        }
        (repository.id == id).then_some(repository)
    }

    /// The turn of one change of the repositories' files: in this process ([`CHANGES`]), then among
    /// all the Gammes open, for none to write over what another has just kept ([`Library::held`]).
    /// The library's own turn is taken after this one, never before.
    fn turn(&self) -> io::Result<(MutexGuard<'static, ()>, Option<fs::File>)> {
        let here = CHANGES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Ok((here, self.library.held(&self.root)?))
    }

    fn write_about(&self, repository: &Repository) -> io::Result<()> {
        let about = About {
            address: repository.address.as_str().to_owned(),
            added_at: repository.added_at,
            read_at: repository.read_at,
            failed_at: repository.failed_at,
            replaced: repository.replaced.clone(),
            earlier: repository.earlier.clone(),
            updated: repository.updated.clone(),
        };
        let json = serde_json::to_vec_pretty(&about).map_err(io::Error::other)?;
        config::private_folder(&self.root)?;
        config::write_private(&self.root.join(&repository.id), ABOUT, &json)
    }

    fn fetch_list(&self, address: &Address, cancel: &Cancel) -> Result<Found, ListError> {
        let bytes = self
            .web
            .get(&address.file(LIST), MAX_LIST, cancel)
            .map_err(ListError::Web)?;
        let list = List::parse(&bytes).map_err(ListError::Broken)?;
        Ok(Found {
            address: address.clone(),
            list,
            bytes,
        })
    }

    /// Reads what the address the player typed holds. Nothing is kept.
    pub fn check(&self, typed: &str, cancel: &Cancel) -> Result<Found, ListError> {
        let address = Address::parse(typed).map_err(ListError::Address)?;
        self.room_for(&address)?;
        self.fetch_list(&address, cancel)
    }

    fn room_for(&self, address: &Address) -> Result<(), ListError> {
        let all = self.list();
        let id = id_of(address);
        if all.iter().any(|repository| repository.id == id) {
            return Err(ListError::Already);
        }
        if all.len() >= MOST {
            return Err(ListError::TooMany);
        }
        Ok(())
    }

    /// Adds what [`check`](Self::check) found. None of its pieces is downloaded.
    pub fn add(&self, found: &Found) -> Result<Repository, ListError> {
        let disk = |error: io::Error| ListError::Disk(error.to_string());
        // There before the turn, which is a lock on it.
        config::private_folder(&self.root).map_err(disk)?;
        let _turn = self.turn().map_err(disk)?;
        self.room_for(&found.address)?;
        let repository = Repository::new(found.address.clone());
        // As it was left, if it was there before.
        let links = self.links_left(&repository.id);
        let repository = Repository {
            added_at: now(),
            replaced: links.replaced,
            earlier: links.earlier,
            updated: links.updated,
            ..repository
        };
        let repository = self.keep(repository, found)?;
        fs::remove_file(self.root.join(format!("{}{LEFT}", repository.id))).ok();
        Ok(repository)
    }

    /// The links left of a repository that was removed, none when nothing is.
    fn links_left(&self, id: &str) -> Links {
        let links = fs::read(self.root.join(format!("{id}{LEFT}"))).ok();
        let links = links.and_then(|links| serde_json::from_slice(&links).ok());
        links.unwrap_or_default()
    }

    /// Keeps the links of a repository about to be removed ([`Links`]), as they are once no list has
    /// its pieces any more, but for those to the progress `erased` with it. They go with what was left
    /// before: another window may have removed it already, or an older Gamme, which does not take them
    /// back, added it again since.
    ///
    /// On a full disk, its last list makes room for them, and is `freed`: the caller puts it back if the
    /// repository stays. After a crash, it reads its list again, with these links
    /// ([`refresh`](Self::refresh)): only between the two writes are those of that list alone not there.
    fn leave_links(
        &self,
        repository: &Repository,
        erased: &[String],
        freed: &mut Option<Vec<u8>>,
    ) -> io::Result<()> {
        let name = format!("{}{LEFT}", repository.id);
        let kept = self.read(&repository.id);
        let kept = kept.map(|kept| self.relinked(kept.clone(), &kept, None));
        let mut links = kept.map_or_else(Links::default, |kept| Links {
            replaced: kept.replaced,
            earlier: kept.earlier,
            updated: kept.updated,
        });
        links.join(self.links_left(&repository.id));
        links.replaced.retain(|_, id| !erased.contains(id));
        links.updated.retain(|_, id| !erased.contains(id));
        links.earlier.retain(|_, ids| {
            ids.retain(|id| !erased.contains(id));
            !ids.is_empty()
        });
        if links.replaced.is_empty() && links.earlier.is_empty() && links.updated.is_empty() {
            fs::remove_file(self.root.join(name)).ok();
            return Ok(());
        }
        let json = serde_json::to_vec_pretty(&links).map_err(io::Error::other)?;
        let folder = self.root.join(&repository.id);
        let write = || {
            #[cfg(test)]
            testing::ask_room(&folder)?;
            config::write_private(&self.root, &name, &json)
        };
        let list = folder.join(KEPT_LIST);
        let mut written = write();
        if written.as_ref().is_err_and(is_full)
            && let Ok(bytes) = fs::read(&list)
            && fs::remove_file(&list).is_ok()
        {
            *freed = Some(bytes);
            // Some file systems give the room back only then.
            if let Ok(folder) = fs::File::open(&folder) {
                folder.sync_all().ok();
            }
            written = write();
        }
        written?;
        // On the disk before the repository goes.
        fs::File::open(&self.root)?.sync_all().ok();
        Ok(())
    }

    /// Keeps a list just read. The list first: a folder with no `about.json` is no repository.
    fn keep(&self, repository: Repository, found: &Found) -> Result<Repository, ListError> {
        let disk = |error: io::Error| ListError::Disk(error.to_string());
        let repository = Repository {
            list: Some(found.list.clone()),
            read_at: Some(now()),
            failed_at: None,
            ..repository
        };
        self.write_about(&repository).map_err(disk)?;
        config::write_private(&self.root.join(&repository.id), KEPT_LIST, &found.bytes)
            .map_err(disk)?;
        Ok(repository)
    }

    /// Reads a repository's list again. A failure is noted, and the last list stays.
    pub fn refresh(
        &self,
        repository: &Repository,
        cancel: &Cancel,
    ) -> Result<Repository, ListError> {
        let disk = |error: io::Error| ListError::Disk(error.to_string());
        let found = match self.fetch_list(&repository.address, cancel) {
            Ok(found) => found,
            Err(ListError::Web(web::Error::Cancelled)) => {
                return Err(ListError::Web(web::Error::Cancelled));
            }
            Err(error) => {
                // Removed meanwhile, it does not come back; Gamme's own has no folder before its
                // first list, and needs none to have failed. The note itself is best effort.
                if let Ok(_turn) = self.turn()
                    && let Some(kept) = self.read(&repository.id)
                {
                    let failed = Repository {
                        failed_at: Some(now()),
                        ..repository.clone().linked_as(&kept)
                    };
                    self.write_about(&failed).ok();
                }
                return Err(error);
            }
        };
        let repository = {
            // There before the turn, which is a lock on it.
            config::private_folder(&self.root).map_err(disk)?;
            let _turn = self.turn().map_err(disk)?;
            // As it is now: another window may have read its list since.
            let kept = self.read(&repository.id);
            if !repository.own() && kept.is_none() {
                return Err(ListError::Web(web::Error::Cancelled));
            }
            let mut repository = repository.clone();
            if let Some(kept) = kept {
                repository = self.relinked(repository, &kept, Some(&found.list));
                // A removal that did not end may have taken the list that told some of them.
                if kept.list.is_none() {
                    let mut links = Links {
                        replaced: std::mem::take(&mut repository.replaced),
                        earlier: std::mem::take(&mut repository.earlier),
                        updated: std::mem::take(&mut repository.updated),
                    };
                    links.join(self.links_left(&repository.id));
                    repository = Repository {
                        replaced: links.replaced,
                        earlier: links.earlier,
                        updated: links.updated,
                        ..repository
                    };
                }
                // Before the list, which tells them no more once it is replaced.
                let links = kept.clone().linked_as(&repository);
                if links != kept {
                    self.write_about(&links).map_err(disk)?;
                }
            }
            self.keep(repository, &found)?
        };
        self.describe_pieces(&repository);
        Ok(repository)
    }

    /// `repository` with its links to the begun pieces, once `list` takes the place of the one of
    /// `kept`, or nothing does.
    fn relinked(
        &self,
        repository: Repository,
        kept: &Repository,
        list: Option<&List>,
    ) -> Repository {
        let files = list.into_iter().flat_map(|list| &list.pieces);
        let files: HashMap<&str, &str> = files
            .map(|entry| (entry.key.as_str(), entry.sha256.as_str()))
            .collect();
        let mut linked = repository.linked_as(kept);
        // Those here that an older Gamme got, which did not note it.
        for piece in self.library.list() {
            if let Some(key) = updated_as(kept, &piece) {
                linked.updated.insert(key.to_owned(), piece.id.clone());
            }
        }
        let Some(store) = &self.store else {
            return linked;
        };
        for entry in kept.entries() {
            let new = files.get(entry.key.as_str()).copied();
            let imported = library::id_of(&entry.sha256);
            // One still here may be begun later.
            let known = || store.has(&imported) || self.library.piece(&imported).is_some();
            if new != Some(entry.sha256.as_str()) && known() {
                let before = linked.replaced.insert(entry.key.clone(), imported.clone());
                if let Some(before) = before.filter(|before| *before != imported) {
                    let earlier = linked.earlier.entry(entry.key.clone()).or_default();
                    earlier.retain(|id| *id != imported && *id != before);
                    earlier.insert(0, before);
                }
            }
        }
        linked
    }

    /// The pieces downloaded from a repository say what its list now says of them. Best effort:
    /// one that cannot be written keeps the words it had, and so do all those left once another
    /// Gamme that hangs was waited for, until the list is read again.
    fn describe_pieces(&self, repository: &Repository) {
        let pieces = self.library.list();
        for (entry, standing) in repository.standings(&pieces) {
            let (Standing::Here(piece) | Standing::Changed(piece)) = standing else {
                continue;
            };
            let Some(kept) = piece
                .source
                .as_ref()
                .filter(|source| source.repository == repository.id)
            else {
                continue;
            };
            let source = Source {
                sha256: kept.sha256.clone(),
                ..source_of(repository, entry)
            };
            if piece.title != entry.title || piece.composer != entry.composer || *kept != source {
                let described = self.library.describe(
                    &piece.id,
                    &entry.title,
                    entry.composer.as_deref(),
                    source,
                );
                if described.is_err_and(|error| error.kind() == io::ErrorKind::TimedOut) {
                    return;
                }
            }
        }
    }

    /// Removes a repository the player added, and of its downloaded pieces what `leaving` says. A
    /// piece the player imported himself is never one of them. All of it or nothing: a removal that
    /// fails leaves the repository, its pieces and their progress as they were.
    pub fn remove(&self, repository: &Repository, leaving: Leaving) -> io::Result<()> {
        if repository.own() {
            return Err(io::Error::other("Gamme's own repository stays"));
        }
        // From here on, a download that ends keeps nothing.
        let _turn = self.turn()?;
        let mut freed = None;
        let removed = self.take_out(repository, leaving, &mut freed);
        if removed.is_err()
            && let Some(list) = freed
        {
            let folder = self.root.join(&repository.id);
            // With no room for it any more, it is read again, and the links just left stay.
            config::write_private(&folder, KEPT_LIST, &list).ok();
        }
        removed
    }

    /// [`remove`](Self::remove), in its turn. `freed` is as [`leave_links`](Self::leave_links) says.
    fn take_out(
        &self,
        repository: &Repository,
        leaving: Leaving,
        freed: &mut Option<Vec<u8>>,
    ) -> io::Result<()> {
        // Dropped before they are done, they put back all they took.
        let (mut pieces, mut progress) = (None, None);
        let (mut sessions, mut ids) = (None, Vec::new());
        if leaving == Leaving::All {
            self.leave_links(repository, &[], freed)?;
        } else {
            // Every turn before anything is touched.
            let removal = pieces.insert(self.library.removal()?);
            if let (Leaving::Nothing, Some(store)) = (leaving, &self.store) {
                progress = Some(store.forgetting()?);
            }
            if let (Leaving::Nothing, Some(store)) = (leaving, &self.sessions) {
                sessions = Some(store.erasing()?);
            }
            for piece in self.library.list() {
                if piece
                    .source
                    .is_some_and(|source| source.repository == repository.id)
                {
                    ids.push(piece.id);
                }
            }
            // While the pieces are here to tell theirs.
            let erased = match leaving {
                Leaving::Nothing => ids.as_slice(),
                _ => &[],
            };
            self.leave_links(repository, erased, freed)?;
            // The pieces first: a crash in between never leaves one without its stars.
            removal.take(&ids)?;
            if let Some(progress) = &mut progress {
                for id in &ids {
                    progress.take(id)?;
                }
            }
        }
        let folder = self.root.join(&repository.id);
        // Without it, the folder is no repository: it is removed from here on, whatever becomes of
        // the rest, which the same one takes again when it is added again.
        match fs::remove_file(folder.join(ABOUT)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        // On the disk before what cannot be undone.
        if let Ok(folder) = fs::File::open(&folder) {
            folder.sync_all().ok();
        }
        fs::remove_dir_all(folder).ok();
        // The pieces first here too: after a crash in between, only the progress is back.
        if let Some(pieces) = pieces {
            pieces.done();
        }
        if let Some(progress) = progress {
            progress.done();
        }
        // Last: erased, they do not come back.
        if let Some(sessions) = sessions {
            for id in &ids {
                if let Err(error) = sessions.erase(id) {
                    eprintln!("gamme: the sessions of a piece removed are not erased: {error}");
                }
            }
        }
        Ok(())
    }

    /// Removes a piece from the library ([`Library::remove_then`]), once it is noted that it has the id
    /// of another file, if it does: an older Gamme that got its new file did not, and nothing tells it
    /// any more once it is removed.
    pub fn remove_piece(&self, id: &str, then: impl FnOnce()) -> io::Result<()> {
        if let Some(piece) = self.library.piece(id)
            && let Some(source) = &piece.source
            && let Some(kept) = self.read_but_list(&source.repository)
            && updated_as(&kept, &piece).is_some()
            && let Ok(_turn) = self.turn()
            && let Some(kept) = self.read_but_list(&source.repository)
        {
            self.note_updated(kept, &piece);
        }
        self.library.remove_then(id, then)
    }

    /// Downloads one piece into the library: a new one, or the new file of one that is there.
    /// Nothing changes in the library until the whole file is here and checked. A piece that is
    /// there now and removed before that stays removed, and so does one whose download is stopped.
    pub fn download(
        &self,
        repository: &Repository,
        entry: &Entry,
        cancel: &Cancel,
    ) -> Result<Piece, PieceError> {
        let there = self.downloaded(repository, entry).map(|piece| piece.id);
        let stopped = || cancel.cancelled();
        self.fetch(repository, entry, there.as_deref(), &stopped, cancel)
    }

    /// [`download`](Self::download), as the new file of the piece `of` when there is one. One that
    /// is `gone` once its file is here, come by another way and removed meanwhile, stays removed.
    fn fetch(
        &self,
        repository: &Repository,
        entry: &Entry,
        of: Option<&str>,
        gone: &dyn Fn() -> bool,
        cancel: &Cancel,
    ) -> Result<Piece, PieceError> {
        // Not even asked for. It is looked for again once the file is here, as it is put in place.
        if of.is_some_and(|id| self.library.piece(id).is_none()) {
            return Err(PieceError::Removed);
        }
        let bytes = self
            .web
            .get(&repository.address.file(&entry.file), entry.bytes, cancel)
            .map_err(|error| match error {
                web::Error::TooLarge => PieceError::NotTheOne,
                error => PieceError::Web(error),
            })?;
        if bytes.len() as u64 != entry.bytes || library::sum(&bytes) != entry.sha256 {
            return Err(PieceError::NotTheOne);
        }
        let (found, score) = piece_file::read_untrusted(&entry.file, &bytes)
            .map_err(|why| PieceError::NotAScore(message(&why)))?;
        let turn = self.turn();
        let _turn = turn.map_err(|error| PieceError::Disk(error.to_string()))?;
        // Its repository removed meanwhile, the piece does not come after it.
        let kept = self.read_but_list(&repository.id);
        let orphan = !repository.own() && kept.is_none();
        if orphan || cancel.cancelled() {
            return Err(PieceError::Web(web::Error::Cancelled));
        }
        // Even if it is there again: it was asked for again since, by another download.
        if gone() {
            return Err(PieceError::Removed);
        }
        let source = source_of(repository, entry);
        let made;
        let spot = match of {
            Some(id) => Spot::Of(id),
            None => {
                // Its links as they are now: another window may have changed them.
                made = self.id_for(kept.as_ref().unwrap_or(repository), entry);
                Spot::At(&made, gone)
            }
        };
        let piece = self
            .library
            .place(
                spot,
                &entry.title,
                entry.composer.as_deref(),
                source,
                &found,
                &score,
            )
            .map_err(|error| match (spot, error.kind()) {
                (Spot::Of(id), io::ErrorKind::NotFound) if self.library.piece(id).is_none() => {
                    PieceError::Removed
                }
                (Spot::At(_, gone), io::ErrorKind::NotFound) if gone() => PieceError::Removed,
                _ => PieceError::Disk(error.to_string()),
            })?;
        if let Some(kept) = kept {
            self.note_updated(kept, &piece);
        }
        Ok(piece)
    }

    /// Keeps that `piece`, just downloaded, has the id of another file ([`Repository::updated`]). Best
    /// effort: the piece is here all the same, and it is noted when its list is read again.
    fn note_updated(&self, mut kept: Repository, piece: &Piece) {
        let key = updated_as(&kept, piece).map(str::to_owned);
        if let Some(key) = key.filter(|key| kept.updated.get(key) != Some(&piece.id)) {
            kept.updated.insert(key, piece.id.clone());
            self.write_about(&kept).ok();
        }
    }

    /// The piece of the library that was downloaded as this one of its repository.
    fn downloaded(&self, repository: &Repository, entry: &Entry) -> Option<Piece> {
        self.library.list().into_iter().find(|piece| {
            piece
                .source
                .as_ref()
                .is_some_and(|source| source.repository == repository.id && source.key == entry.key)
        })
    }

    /// Whether this piece of its repository is here now, with the file its list announces.
    fn is_here(&self, repository: &Repository, entry: &Entry) -> bool {
        let pieces = self.library.list();
        let mut standings = repository.standings(&pieces).into_iter();
        standings.any(|(it, standing)| it.key == entry.key && matches!(standing, Standing::Here(_)))
    }

    /// The id of a piece in the library: the one it has there, else one made of its repository and
    /// its name in it, which a new file does not change. One begun before keeps the id its progress is
    /// under ([`begun_as`]).
    fn id_for(&self, repository: &Repository, entry: &Entry) -> String {
        if let Some(piece) = self.downloaded(repository, entry) {
            return piece.id;
        }
        // Reading every list again for each piece downloaded is long.
        let store = self.store.as_ref();
        let store = store.filter(|store| may_be_begun(store, repository, entry));
        let begun = store.and_then(|store| {
            let pieces = self.library.list();
            begun_as(store, &self.list(), repository, entry, &pieces)
        });
        begun.unwrap_or_else(|| named(repository, &entry.key))
    }

    /// Downloads those of `wanted` that are missing or changed, one after the other, and says each
    /// step: each its name in the list, with the piece it was seen to be here as, which stays
    /// removed when it is not there any more. One that is `gone` before its file is here, come and
    /// removed meanwhile, stays removed too, whatever becomes of its file, and one that is here by its
    /// turn is not asked for. One that fails does not stop the others, unless nobody answers any
    /// more; a stop leaves what arrived.
    pub fn download_all(
        &self,
        repository: &Repository,
        wanted: &[(String, Option<String>)],
        gone: impl Fn(&str) -> bool,
        cancel: &Cancel,
        mut said: impl FnMut(Step),
    ) {
        let pieces = self.library.list();
        let entries: Vec<_> = repository
            .standings(&pieces)
            .into_iter()
            .filter_map(|(entry, standing)| {
                let (_, seen) = wanted.iter().find(|(key, _)| *key == entry.key)?;
                match standing {
                    Standing::Here(_) => {
                        said(Step::Unwanted(entry.key.clone()));
                        None
                    }
                    Standing::Changed(piece) => Some((entry, Some(piece.id.as_str()))),
                    Standing::Missing => Some((entry, seen.as_deref())),
                }
            })
            .collect();
        let mut unanswered = 0;
        for (entry, of) in entries {
            if cancel.cancelled() {
                return;
            }
            // In that order: one removed between the two looks is gone.
            if self.is_here(repository, entry) || gone(&entry.key) {
                said(Step::Unwanted(entry.key.clone()));
                continue;
            }
            if unanswered >= GIVE_UP {
                let nobody = web::Error::NoAnswer("the others found nobody".into());
                said(Step::Failed(entry.key.clone(), PieceError::Web(nobody)));
                continue;
            }
            said(Step::Started(entry.key.clone()));
            match self.fetch(repository, entry, of, &|| gone(&entry.key), cancel) {
                Ok(piece) => {
                    unanswered = 0;
                    said(Step::Arrived(entry.key.clone(), Box::new(piece)));
                }
                Err(PieceError::Web(web::Error::Cancelled)) => return,
                Err(PieceError::Removed) => said(Step::Unwanted(entry.key.clone())),
                Err(_) if gone(&entry.key) => said(Step::Unwanted(entry.key.clone())),
                Err(error) => {
                    unanswered = match error {
                        PieceError::Web(web::Error::NoAnswer(_)) => unanswered + 1,
                        _ => 0,
                    };
                    said(Step::Failed(entry.key.clone(), error));
                }
            }
        }
    }
}

/// Whether there is no room left to write.
fn is_full(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
    )
}

/// The id made of a piece's repository and its name in it.
fn named(repository: &Repository, key: &str) -> String {
    let named = format!("{}\n{key}", repository.id);
    library::id_of(&library::sum(named.as_bytes()))
}

/// The name in `repository` of a piece of the library that came from it and kept the id of another
/// file ([`Repository::updated`]).
fn updated_as<'a>(repository: &Repository, piece: &'a Piece) -> Option<&'a str> {
    let source = piece.source.as_ref()?;
    let kept = source.repository == repository.id
        && piece.id != library::id_of(&source.sha256)
        && piece.id != named(repository, &source.key);
    kept.then_some(source.key.as_str())
}

/// Whether a progress is kept under one of the ids [`begun_as`] may find, but the one a download gives.
fn may_be_begun(store: &Store, repository: &Repository, entry: &Entry) -> bool {
    let key = &entry.key;
    let earlier = repository.earlier.get(key).into_iter().flatten();
    let linked = [&repository.updated, &repository.replaced];
    let mut linked = linked.iter().filter_map(|it| it.get(key)).chain(earlier);
    store.has(&library::id_of(&entry.sha256)) || linked.any(|id| store.has(id))
}

/// The id a piece of `repository` has a progress kept under, none for one never begun: the one a
/// download gives it, else that of its file imported by the player, or of one it had before
/// ([`Repository::updated`], [`Repository::replaced`], [`Repository::earlier`]), unless one of
/// `pieces`, those of the library, has that id. What was learned is of one piece among those of `all`
/// the repositories that would come back with it: the one that kept its id with a new file, else those
/// that have the file played.
pub fn begun_as(
    store: &Store,
    all: &[Repository],
    repository: &Repository,
    entry: &Entry,
    pieces: &[Piece],
) -> Option<String> {
    let named = named(repository, &entry.key);
    if store.has(&named) {
        return Some(named);
    }
    let free = |id: &str| store.has(id) && !pieces.iter().any(|piece| piece.id == id);
    let has_file = |entry: &Entry, id: &str| entry.sha256.starts_with(id);
    let here = |of: &Repository, entry: &Entry| {
        pieces.iter().any(|piece| {
            let source = piece.source.as_ref();
            source.is_some_and(|it| it.repository == of.id && it.key == entry.key)
                || piece.has_file(&entry.sha256)
        })
    };
    let updated = |of: &Repository, entry: &Entry, id: &str| {
        of.updated.get(&entry.key).is_some_and(|it| it == id) && !has_file(entry, id)
    };
    // Another piece that is so, and that a download would bring back as `id`: it is not here, whatever
    // its id, and none that goes before has a progress.
    let another = |id: &str, is_so: &dyn Fn(&Repository, &Entry) -> bool| {
        let mut others = all
            .iter()
            .flat_map(|of| of.entries().iter().map(move |entry| (of, entry)));
        others.any(|(of, other)| {
            (&of.id, &other.key) != (&repository.id, &entry.key) && is_so(of, other) && {
                !here(of, other)
                    && !store.has(&self::named(of, &other.key))
                    && (has_file(other, id) || !free(&library::id_of(&other.sha256)))
            }
        })
    };
    let imported = library::id_of(&entry.sha256);
    if free(&imported) && !another(&imported, &|of, it| updated(of, it, &imported)) {
        return Some(imported);
    }
    if let Some(id) = repository.updated.get(&entry.key).filter(|id| free(id)) {
        return Some(id.clone());
    }
    let earlier = repository.earlier.get(&entry.key).into_iter().flatten();
    let mut before = repository
        .replaced
        .get(&entry.key)
        .into_iter()
        .chain(earlier);
    let played = |id: &str| another(id, &|of, it| has_file(it, id) || updated(of, it, id));
    before.find(|id| free(id) && !played(id)).cloned()
}

/// What is kept with a piece of where it came from.
fn source_of(repository: &Repository, entry: &Entry) -> Source {
    Source {
        repository: repository.id.clone(),
        repository_name: repository.name().to_owned(),
        key: entry.key.clone(),
        level: entry.level,
        origin: entry.source.clone(),
        licence: entry.licence.clone(),
        credit: repository
            .list
            .as_ref()
            .and_then(|list| list.credit.clone()),
        sha256: entry.sha256.clone(),
    }
}

/// A home of its own and a web in memory, for the tests of what uses the repositories.
#[cfg(test)]
pub(crate) mod testing {
    use std::collections::BTreeSet;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
    use std::sync::{Condvar, Mutex};
    use std::time::{Duration, Instant};

    use gpui_kit::TestAppContext;
    use serde_json::{Value, json};
    use url::Url;

    use super::*;

    pub const ADDRESS: &str = "https://example.org/etudes/";

    thread_local! {
        /// How many times this thread read a list kept.
        pub static LISTS_READ: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// The room this thread finds on the disk for the links of a repository it removes.
        pub static ROOM: std::cell::Cell<Room> = const { std::cell::Cell::new(Room::Enough) };
    }

    #[derive(Clone, Copy, Debug)]
    pub enum Room {
        Enough,
        /// That of the list of the repository, once it is not there any more.
        OfItsList,
        Never,
    }

    /// Fails as a full disk does, for the links of the repository in `folder`.
    pub fn ask_room(folder: &Path) -> io::Result<()> {
        let full = match ROOM.get() {
            Room::Enough => false,
            Room::OfItsList => folder.join(KEPT_LIST).exists(),
            Room::Never => true,
        };
        match full {
            true => Err(io::ErrorKind::StorageFull.into()),
            false => Ok(()),
        }
    }

    /// The web, in memory: what each address gives, and what was asked of it, in order.
    #[derive(Default)]
    pub struct Fake {
        pub files: Mutex<HashMap<String, Result<Vec<u8>, web::Error>>>,
        asked: Mutex<Vec<String>>,
        /// Stops the download once this many files were given.
        pub stop_after: Mutex<Option<(usize, Cancel)>>,
    }

    impl Web for Fake {
        fn get(&self, url: &Url, most: u64, cancel: &Cancel) -> Result<Vec<u8>, web::Error> {
            let mut asked = self.asked.lock().unwrap();
            asked.push(url.to_string());
            if let Some((count, stop)) = &*self.stop_after.lock().unwrap()
                && asked.len() > *count
            {
                stop.cancel();
            }
            if cancel.cancelled() {
                return Err(web::Error::Cancelled);
            }
            let nobody = Err(web::Error::NoAnswer("nobody".into()));
            let files = self.files.lock().unwrap();
            let bytes = files.get(url.as_str()).cloned().unwrap_or(nobody)?;
            match bytes.len() as u64 > most {
                true => Err(web::Error::TooLarge),
                false => Ok(bytes),
            }
        }
    }

    /// A web that takes the calls and lets them wait. One nobody lets go of in [`PATIENCE`] was
    /// waited for by what had to go on without it (`held`): the test fails rather than hangs.
    pub struct Slow {
        web: Arc<Fake>,
        answers: Mutex<bool>,
        told: Condvar,
        /// How many calls came.
        pub waiting: AtomicUsize,
        pub held: AtomicBool,
    }

    const PATIENCE: Duration = Duration::from_secs(10);

    impl Slow {
        pub fn answer(&self) {
            *self.answers.lock().unwrap() = true;
            self.told.notify_all();
        }

        /// Runs `work`, and `meanwhile` while the web keeps it waiting; the web answers then.
        pub fn during<T: Send>(
            &self,
            work: impl FnOnce() -> T + Send,
            meanwhile: impl FnOnce(),
        ) -> T {
            let asked = self.waiting.load(Relaxed);
            std::thread::scope(|scope| {
                let working = scope.spawn(work);
                while self.waiting.load(Relaxed) == asked {
                    assert!(!working.is_finished(), "it asked nothing of the web");
                    std::thread::sleep(Duration::from_millis(1));
                }
                meanwhile();
                self.answer();
                working.join().unwrap()
            })
        }
    }

    /// While it is there, what waits for the network is on threads of its own in this test, as in
    /// the window.
    pub struct Apart;

    impl Apart {
        pub fn new(cx: &TestAppContext) -> Self {
            cx.executor().allow_parking();
            web::APART.set(true);
            Self
        }
    }

    impl Drop for Apart {
        fn drop(&mut self) {
            web::APART.set(false);
        }
    }

    /// Lets the window go on until `done`, which threads of their own bring about.
    pub fn until(cx: &mut TestAppContext, done: impl Fn(&mut TestAppContext) -> bool) {
        let since = Instant::now();
        while !done(cx) {
            assert!(since.elapsed() < Duration::from_secs(30), "it never came");
            std::thread::sleep(Duration::from_millis(5));
            cx.run_until_parked();
        }
    }

    impl Web for Slow {
        fn get(&self, url: &Url, most: u64, cancel: &Cancel) -> Result<Vec<u8>, web::Error> {
            self.waiting.fetch_add(1, Relaxed);
            let answers = self.answers.lock().unwrap();
            let (mut answers, waited) = self
                .told
                .wait_timeout_while(answers, PATIENCE, |answers| !*answers)
                .unwrap();
            if waited.timed_out() {
                self.held.store(true, Relaxed);
                *answers = true;
                self.told.notify_all();
            }
            drop(answers);
            self.web.get(url, most, cancel)
        }
    }

    /// A score that reads, unlike any other of another `name`.
    pub fn score(name: &str) -> Vec<u8> {
        format!(
            "<score-partwise version=\"4.0\"><work><work-title>{name}</work-title></work>\
             <part-list><score-part id=\"P1\"><part-name>Piano</part-name></score-part></part-list>\
             <part id=\"P1\"><measure number=\"1\"><note><pitch><step>C</step><octave>4</octave>\
             </pitch><duration>4</duration></note></measure></part></score-partwise>"
        )
        .into_bytes()
    }

    pub struct World {
        pub home: tempfile::TempDir,
        pub web: Arc<Fake>,
        pub repositories: Repositories,
    }

    impl World {
        pub fn new() -> Self {
            let home = tempfile::tempdir().unwrap();
            let web = Arc::new(Fake::default());
            let mut repositories = Repositories::at(
                home.path().join("data/gamme/repositories"),
                Library::at(home.path().join("data/gamme/library")),
                Some(Store::at(&home.path().join("state/gamme"))),
                web.clone(),
            );
            let sessions = home.path().join("data/gamme/sessions");
            repositories.sessions = Some(sessions::Store::at(sessions));
            Self {
                home,
                web,
                repositories,
            }
        }

        pub fn store(&self) -> &Store {
            self.repositories.store.as_ref().unwrap()
        }

        pub fn library(&self) -> &Library {
            &self.repositories.library
        }

        pub fn give(&self, url: &str, answer: Result<Vec<u8>, web::Error>) {
            self.web.files.lock().unwrap().insert(url.into(), answer);
        }

        /// `address` publishes these pieces: their names, and what is in their files.
        pub fn publish(&self, address: &str, pieces: &[(&str, &[u8])]) {
            let entries: Vec<Value> = pieces
                .iter()
                .map(|(key, bytes)| {
                    let file = format!("scores/{key}.musicxml");
                    self.give(&format!("{address}{file}"), Ok(bytes.to_vec()));
                    json!({
                        "id": key, "title": format!("Study {key}"), "composer": "A. Writer",
                        "level": 1, "source": "Written for this list", "licence": "CC0 1.0",
                        "file": file, "bytes": bytes.len(), "sha256": library::sum(bytes),
                    })
                })
                .collect();
            let list = json!({"format": 1, "name": "Example Études", "pieces": entries});
            self.give(
                &format!("{address}{LIST}"),
                Ok(list.to_string().into_bytes()),
            );
        }

        /// What `address` publishes takes another name.
        pub fn rename(&self, address: &str, name: &str) {
            let url = format!("{address}{LIST}");
            let list = self.web.files.lock().unwrap()[&url].clone().unwrap();
            let mut list: Value = serde_json::from_slice(&list).unwrap();
            list["name"] = name.into();
            self.give(&url, Ok(list.to_string().into_bytes()));
        }

        /// From here on the web is slow: it answers once `Slow::answer` is called.
        pub fn slow_down(&mut self) -> Arc<Slow> {
            let slow = Arc::new(Slow {
                web: self.web.clone(),
                answers: Mutex::new(false),
                told: Condvar::new(),
                waiting: AtomicUsize::new(0),
                held: AtomicBool::new(false),
            });
            self.repositories.web = slow.clone();
            slow
        }

        pub fn add(&self) -> Repository {
            let found = self.repositories.check(ADDRESS, &Cancel::default());
            self.repositories.add(&found.unwrap()).unwrap()
        }

        pub fn all(&self, repository: &Repository) -> Vec<Step> {
            self.some(repository, &Cancel::default())
        }

        pub fn some(&self, repository: &Repository, cancel: &Cancel) -> Vec<Step> {
            let wanted: Vec<_> = repository
                .entries()
                .iter()
                .map(|entry| (entry.key.clone(), None))
                .collect();
            let mut steps = Vec::new();
            self.repositories.download_all(
                repository,
                &wanted,
                |_| false,
                cancel,
                |step| steps.push(step),
            );
            steps
        }

        pub fn titles(&self) -> BTreeSet<String> {
            let pieces = self.library().list();
            pieces.into_iter().map(|piece| piece.title).collect()
        }

        /// Every file under the temporary home, with what it holds.
        pub fn files(&self) -> HashMap<PathBuf, Vec<u8>> {
            fn walk(folder: &Path, into: &mut HashMap<PathBuf, Vec<u8>>) {
                for entry in fs::read_dir(folder).unwrap().map(Result::unwrap) {
                    match entry.file_type().unwrap().is_dir() {
                        true => walk(&entry.path(), into),
                        false => {
                            into.insert(entry.path(), fs::read(entry.path()).unwrap());
                        }
                    }
                }
            }
            let mut files = HashMap::new();
            walk(self.home.path(), &mut files);
            files
        }

        /// Nobody answers any more.
        pub fn lose_network(&self) {
            self.web.files.lock().unwrap().clear();
        }

        pub fn forget_asked(&self) {
            self.web.asked.lock().unwrap().clear();
        }

        pub fn asked(&self) -> Vec<String> {
            self.web.asked.lock().unwrap().clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::io::Write as _;
    use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
    use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};

    use super::testing::{ADDRESS, LISTS_READ, ROOM, Room, World, score};
    use super::*;
    use crate::practice::Choice;
    use crate::progress::Run;

    /// Gamme may end between the two writes of a list read again, as a quit does not wait for them.
    #[test]
    fn a_list_not_kept_to_the_end_leaves_the_last_one_still_due() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("One"))]);
        let id = world.add().id;
        let folder = world.repositories.root.join(&id);
        let about = fs::read(folder.join(ABOUT)).unwrap();
        let mut about: Value = serde_json::from_slice(&about).unwrap();
        about["read_at"] = 1.into();
        fs::write(folder.join(ABOUT), about.to_string()).unwrap();
        world.publish(ADDRESS, &[("1", &score("One")), ("2", &score("Two"))]);
        for (cut, pieces) in [(KEPT_LIST, 1), (ABOUT, 2)] {
            // Nothing can be written there: the reading stops at this one.
            let stuck = folder.join(format!("{cut}.{}.tmp", std::process::id()));
            fs::create_dir(&stuck).unwrap();
            let kept = world.repositories.read(&id).unwrap();
            let read = world.repositories.refresh(&kept, &Cancel::default());
            assert!(read.is_err(), "{cut} was written");
            fs::remove_dir(&stuck).unwrap();
            let kept = world.repositories.read(&id).unwrap();
            assert_eq!(kept.entries().len(), pieces, "{cut}");
            assert!(kept.due(now()), "it is not read again, cut at {cut}");
        }
    }

    /// What a piece needs is what the list of the repositories says, whatever their folders hold.
    #[test]
    fn a_piece_needs_its_repository_when_the_list_has_it_no_more() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("One"))]);
        let repository = world.add();
        let source = source_of(&repository, &repository.entries()[0]);
        let folder = world.repositories.root.join(&repository.id);
        let agree = |source: &Source, here: bool| {
            let all = world.repositories.list();
            assert_eq!(all.iter().any(|it| it.id == source.repository), here);
            let needed = needs(world.library(), source);
            assert_eq!(needed == Needs::Nothing, here, "{needed:?}");
        };
        agree(&source, true);
        fs::write(folder.join(KEPT_LIST), "not json").unwrap();
        agree(&source, true);
        fs::write(folder.join(ABOUT), "not json").unwrap();
        agree(&source, false);
        // Another repository's folder under its name.
        let other = r#"{"address":"https://example.org/other/","added_at":1,"read_at":null}"#;
        fs::write(folder.join(ABOUT), other).unwrap();
        agree(&source, false);
        let named = Needs::Repository(Some("Example Études".into()));
        assert_eq!(needs(world.library(), &source), named);

        // Gamme's own is always here, with no folder.
        let own = Source {
            repository: own_id(),
            ..source
        };
        agree(&own, true);
    }

    #[test]
    fn a_repository_kept_by_an_older_gamme_reads_as_before() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("One"))]);
        let repository = world.add();
        let about = world.repositories.root.join(&repository.id).join(ABOUT);
        let older =
            r#"{"address":"https://example.org/etudes/","added_at":1,"read_at":2,"failed_at":3}"#;
        fs::write(&about, older).unwrap();
        let before = world.files();
        let kept = world.repositories.list().into_iter().nth(1);
        let wanted = Repository {
            added_at: 1,
            read_at: Some(2),
            failed_at: Some(3),
            ..repository.clone()
        };
        assert_eq!(kept, Some(wanted), "it is not read as it was");
        assert_eq!(world.files(), before, "reading it wrote something");
        // With nothing begun that its list replaced, it is written as it was too.
        world.publish(ADDRESS, &[("1", &score("One again"))]);
        let cancel = Cancel::default();
        world.repositories.refresh(&repository, &cancel).unwrap();
        let about: Value = serde_json::from_slice(&fs::read(&about).unwrap()).unwrap();
        assert_eq!(about.get("replaced"), None);
    }

    /// A map that cannot be read, and a field of a newer Gamme's, as the map is for an older one.
    #[test]
    fn a_repository_with_a_damaged_map_loses_the_map_alone() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("One"))]);
        let repository = world.add();
        let about = world.repositories.root.join(&repository.id).join(ABOUT);
        let damaged = [
            json!(3),
            json!(null),
            json!(["1"]),
            json!({"1": 4}),
            json!({"1": {"id": "2"}}),
        ];
        for damaged in damaged {
            let json = json!({
                "address": ADDRESS, "added_at": 1, "read_at": 2, "later": {"1": [2]},
                "replaced": damaged,
            });
            fs::write(&about, json.to_string()).unwrap();
            let kept = world.repositories.list().into_iter().nth(1);
            let wanted = Repository {
                added_at: 1,
                read_at: Some(2),
                ..repository.clone()
            };
            assert_eq!(kept, Some(wanted), "more than the map is lost: {damaged}");
        }
    }

    /// The other maps too, each alone, as those of a later Gamme.
    #[test]
    fn a_damaged_link_loses_no_other() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("One"))]);
        let repository = world.add();
        let about = world.repositories.root.join(&repository.id).join(ABOUT);
        let link = BTreeMap::from([("1".to_owned(), "a".repeat(24))]);
        for damaged in ["earlier", "updated"] {
            for value in [json!(3), json!(null), json!(["1"]), json!({"1": 4})] {
                let mut json = json!({
                    "address": ADDRESS, "added_at": 1, "read_at": 2, "replaced": link,
                });
                json[damaged] = value;
                fs::write(&about, json.to_string()).unwrap();
                let kept = world.repositories.list().into_iter().nth(1);
                let kept = kept.map(|kept| kept.replaced);
                assert_eq!(kept.as_ref(), Some(&link), "more is lost: {json}");
            }
        }
    }

    #[test]
    fn what_is_kept_of_a_replaced_piece_outlives_its_place_in_the_list() {
        let world = World::new();
        let begun = library::id_of(&library::sum(&score("One")));
        world.store().pass_step(&begun, "1-4", 0).unwrap();
        world.publish(ADDRESS, &[("1", &score("One")), ("2", &score("Two"))]);
        let repository = world.add();
        let replaced = |pieces: &[(&str, &[u8])]| {
            world.publish(ADDRESS, pieces);
            let cancel = Cancel::default();
            world.repositories.refresh(&repository, &cancel).unwrap();
            world.repositories.list().remove(1).replaced
        };
        let new = score("One again");
        let kept = replaced(&[("1", &new), ("2", &score("Two again"))]);
        assert_eq!(kept, BTreeMap::from([("1".to_owned(), begun.clone())]));
        let left = replaced(&[("2", &score("Two again"))]);
        assert_eq!(left, kept, "its link is lost with it");
        assert!(world.store().has(&begun), "its progress stays");
    }

    /// What `address` publishes is read again.
    fn republish(world: &World, repository: &Repository, pieces: &[(&str, &[u8])]) -> Repository {
        world.publish(repository.address.as_str(), pieces);
        let read = world.repositories.refresh(repository, &Cancel::default());
        read.unwrap()
    }

    #[test]
    fn a_piece_missing_from_one_reading_of_its_list_keeps_what_was_learned() {
        let mut lost = Vec::new();
        for way in ["replaced before", "replaced meanwhile", "got since"] {
            let (world, list, id) = if way == "got since" {
                let (world, new, _, id) = got_again();
                (world, new, id)
            } else {
                let world = World::new();
                world.publish(ADDRESS, &[("new", &score("One"))]);
                let list = world.add();
                let id = begin(&world, &score("One")).id;
                world.library().remove(&id).unwrap();
                (world, list, id)
            };
            let again = score("One again");
            let mut list = list;
            if way == "replaced before" {
                list = republish(&world, &list, &[("new", &again)]);
            }
            list = republish(&world, &list, &[("2", &score("Two"))]);
            list = republish(&world, &list, &[("new", &again)]);
            if get(&world, &list) != id {
                lost.push(way);
            }
        }
        assert!(lost.is_empty(), "it came back as a new piece: {lost:?}");
    }

    #[test]
    fn a_repository_added_again_has_what_was_learned_of_its_pieces() {
        let mut lost = Vec::new();
        for leaving in [Leaving::All, Leaving::Progress] {
            // Begun, and its file replaced before the repository goes, or while it is not there.
            for before in [true, false] {
                let world = World::new();
                world.publish(ADDRESS, &[("1", &score("One"))]);
                let mut list = world.add();
                let id = begin(&world, &score("One")).id;
                world.library().remove(&id).unwrap();
                let again = score("One again");
                if before {
                    list = republish(&world, &list, &[("1", &again)]);
                }
                world.repositories.remove(&list, leaving).unwrap();
                world.publish(ADDRESS, &[("1", &again)]);
                if get(&world, &world.add()) != id {
                    lost.push(format!("{leaving:?}, replaced before: {before}"));
                }
            }
        }
        // Here with its new file, while another list still has the old one.
        let (world, new, _, id) = got_again();
        assert_eq!(get(&world, &new), id);
        world.repositories.remove(&new, Leaving::Progress).unwrap();
        if get(&world, &world.add()) != id {
            lost.push("got since".to_owned());
        }
        assert!(lost.is_empty(), "it came back as a new piece: {lost:?}");
    }

    /// Its links are left by the first removal: neither another window's, nor that of what an older
    /// Gamme, which does not know them, added again takes them away.
    #[test]
    fn a_repository_removed_more_than_once_leaves_its_links() {
        let mut lost = Vec::new();
        for way in ["by two windows", "added since by an older Gamme"] {
            let world = World::new();
            world.publish(ADDRESS, &[("1", &score("One"))]);
            let list = world.add();
            let id = begin(&world, &score("One")).id;
            world.library().remove(&id).unwrap();
            let list = republish(&world, &list, &[("1", &score("One again"))]);
            world.repositories.remove(&list, Leaving::All).unwrap();
            if way != "by two windows" {
                let root = &world.repositories.root;
                let left = world.files().into_iter();
                let left: Vec<_> = left.filter(|(path, _)| path.starts_with(root)).collect();
                let added = world.add();
                let plain = Repository {
                    replaced: BTreeMap::new(),
                    ..added
                };
                world.repositories.write_about(&plain).unwrap();
                for (path, bytes) in left {
                    fs::write(path, bytes).unwrap();
                }
            }
            world.repositories.remove(&list, Leaving::All).unwrap();
            if get(&world, &world.add()) != id {
                lost.push(way);
            }
        }
        assert!(lost.is_empty(), "it came back as a new piece: {lost:?}");
    }

    #[test]
    fn a_repository_removed_with_its_progress_leaves_no_link_to_it() {
        let (world, new, _, id) = got_again();
        assert_eq!(get(&world, &new), id);
        world.repositories.remove(&new, Leaving::Nothing).unwrap();
        assert!(!world.store().has(&id));
        let left = world.files().into_keys();
        let left = left.filter(|path| path.to_string_lossy().ends_with(LEFT));
        assert_eq!(left.count(), 0, "what was erased is still told of");
    }

    /// A repository with a piece begun as a file of the player's, removed since, and the id of that one:
    /// only its list tells it.
    fn begun_from_a_list() -> (World, Repository, String) {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("One")), ("2", &score("Two"))]);
        let list = world.add();
        let id = begin(&world, &score("One")).id;
        world.library().remove(&id).unwrap();
        world.all(&list);
        world.library().remove(&id).unwrap();
        (world, list, id)
    }

    #[test]
    fn a_repository_with_begun_pieces_is_removed_on_a_full_disk() {
        let mut wrong = Vec::new();
        for leaving in [Leaving::All, Leaving::Progress] {
            let (world, list, id) = begun_from_a_list();
            ROOM.set(Room::OfItsList);
            let removed = world.repositories.remove(&list, leaving);
            ROOM.set(Room::Enough);
            if let Err(error) = removed {
                wrong.push(format!("{leaving:?}: not removed ({error})"));
                continue;
            }
            assert_eq!(world.repositories.list().len(), 1);
            world.publish(ADDRESS, &[("1", &score("One again"))]);
            if get(&world, &world.add()) != id {
                wrong.push(format!("{leaving:?}: it came back as a new piece"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn a_repository_that_a_full_disk_keeps_from_going_keeps_its_list() {
        let (world, list, _) = begun_from_a_list();
        let before = world.files();
        ROOM.set(Room::Never);
        let removed = world.repositories.remove(&list, Leaving::All);
        ROOM.set(Room::Enough);
        removed.expect_err("there is no room");
        assert!(world.files() == before, "something was lost");

        // Its links have their room, and its pieces cannot go.
        let library = world.home.path().join(LIBRARY);
        let allow = |mode| fs::set_permissions(&library, fs::Permissions::from_mode(mode)).unwrap();
        allow(0o500);
        ROOM.set(Room::OfItsList);
        let removed = world.repositories.remove(&list, Leaving::Progress);
        ROOM.set(Room::Enough);
        allow(0o700);
        removed.expect_err("its pieces cannot go");
        let after = world.files();
        let lost: Vec<_> = before
            .iter()
            .filter(|(path, bytes)| after.get(*path) != Some(*bytes))
            .map(|(path, _)| path.file_name())
            .collect();
        assert!(lost.is_empty(), "lost: {lost:?}");
    }

    /// Its list made room for its links, then Gamme was killed before the repository went.
    #[test]
    fn a_removal_interrupted_on_a_full_disk_keeps_what_was_learned() {
        let (world, list, id) = begun_from_a_list();
        let mut freed = None;
        ROOM.set(Room::OfItsList);
        let left = world.repositories.leave_links(&list, &[], &mut freed);
        ROOM.set(Room::Enough);
        left.unwrap();
        assert!(freed.is_some());
        let kept = world.repositories.list().remove(1);
        assert_eq!(kept.list, None);
        let list = republish(&world, &kept, &[("1", &score("One again"))]);
        assert_eq!(get(&world, &list), id, "it came back as a new piece");
    }

    /// Two lists both replaced the file that was played, and nothing says which of them the player had
    /// it from: each shows it as begun, and the first one opened, whichever it is, gets it.
    #[test]
    fn the_first_opened_of_two_new_files_gets_what_was_learned_of_the_old_one() {
        let mut wrong = Vec::new();
        for first in [0, 1] {
            let world = World::new();
            let one = add_at(&world, ADDRESS, "a", "One");
            let other = add_at(&world, "https://example.org/others/", "b", "One");
            let id = begin(&world, &score("One")).id;
            world.store().record(&id, run(4_200)).unwrap();
            let learned = world.store().load(&id);
            world.library().remove(&id).unwrap();
            let lists = [
                republish(&world, &one, &[("a", &score("One again"))]),
                republish(&world, &other, &[("b", &score("One otherwise"))]),
            ];
            let begun = |list: &Repository| {
                let pieces = world.library().list();
                begun_as(world.store(), &lists, list, &list.entries()[0], &pieces)
            };
            assert_eq!(
                [0, 1].map(|at| begun(&lists[at])),
                [0, 1].map(|_| Some(id.clone()))
            );
            let progress = world.store().load(&get(&world, &lists[first]));
            if progress != learned || (progress.stars, progress.best[&75]) != (2, 4_200) {
                wrong.push(format!("{first} opened first comes without its progress"));
            }
            if begun(&lists[1 - first]).is_some() {
                wrong.push(format!(
                    "{first} opened first, the other still shows as begun"
                ));
            }
        }
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    /// Each took its time to read, for every piece: a long list was slow to download.
    #[test]
    fn pieces_never_begun_are_downloaded_without_reading_the_lists_again() {
        let world = World::new();
        let scores = ["1", "2", "3"].map(score);
        let [one, two, three] = &scores;
        world.publish(ADDRESS, &[("1", one), ("2", two), ("3", three)]);
        let repository = world.add();
        add_at(&world, "https://example.org/others/", "4", "4");
        LISTS_READ.set(0);
        assert_eq!(arrived(&world.all(&repository)).len(), 3);
        assert_eq!(LISTS_READ.get(), 0, "lists read for 3 pieces");
    }

    /// Each piece downloaded read them all again, three times.
    #[test]
    fn pieces_are_downloaded_without_reading_those_here_again() {
        const COUNT: usize = 12;
        let world = World::new();
        let scores: Vec<_> = (0..COUNT).map(|at| at.to_string()).collect();
        let scores: Vec<_> = scores.into_iter().map(|key| (score(&key), key)).collect();
        let pieces: Vec<_> = scores
            .iter()
            .map(|(bytes, key)| (key.as_str(), bytes.as_slice()))
            .collect();
        world.publish(ADDRESS, &pieces);
        let repository = world.add();
        library::LISTED.set(0);
        assert_eq!(arrived(&world.all(&repository)).len(), COUNT);
        let read = library::LISTED.get();
        assert!(read <= COUNT, "{read} pieces read, to download {COUNT}");
    }

    /// "2", come by another way before its turn, is removed as its turn comes, as soon as it is asked
    /// whether it was: the look on the disk must have come first.
    #[test]
    fn a_piece_removed_as_its_turn_comes_is_not_asked_for() {
        let world = World::new();
        let two = score("2");
        world.publish(ADDRESS, &[("1", &score("1")), ("2", &two)]);
        let repository = world.add();
        world.forget_asked();
        let file = world.home.path().join("mine.musicxml");
        fs::write(&file, &two).unwrap();
        let removed = AtomicBool::new(false);
        let mut steps = Vec::new();
        world.repositories.download_all(
            &repository,
            &[("1".into(), None), ("2".into(), None)],
            |key| {
                if key != "2" {
                    return false;
                }
                let before = removed.swap(true, Relaxed);
                if !before {
                    let two = library::id_of(&library::sum(&two));
                    world.library().remove(&two).unwrap();
                }
                before
            },
            &Cancel::default(),
            |step| {
                if step == Step::Started("1".into()) {
                    world.library().import(&file).unwrap();
                }
                steps.push(step);
            },
        );
        let first = format!("{ADDRESS}scores/1.musicxml");
        assert_eq!(world.asked(), [first], "removed, it is fetched: {steps:?}");
    }

    #[test]
    fn a_replaced_file_still_in_its_list_is_the_only_one_begun() {
        let world = World::new();
        let (old, new) = (score("One"), score("One again"));
        let begun = library::id_of(&library::sum(&old));
        world.store().pass_step(&begun, "1-4", 0).unwrap();
        world.publish(ADDRESS, &[("1", &old)]);
        let repository = world.add();
        // Its list keeps it under another name.
        world.publish(ADDRESS, &[("1", &new), ("1-old", &old)]);
        let cancel = Cancel::default();
        let read = world.repositories.refresh(&repository, &cancel).unwrap();
        let entries = read.entries().iter();
        let ids: Vec<_> = entries
            .map(|entry| {
                let all = std::slice::from_ref(&read);
                begun_as(world.store(), all, &read, entry, &[])
            })
            .collect();
        assert_eq!(ids, [None, Some(begun)], "another piece takes its progress");
    }

    #[test]
    fn a_file_replaced_before_it_is_begun_is_found_again() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("One"))]);
        let repository = world.add();
        let file = world.home.path().join("mine.musicxml");
        fs::write(&file, score("One")).unwrap();
        let piece = world.library().import(&file).unwrap();
        world.publish(ADDRESS, &[("1", &score("One again"))]);
        let cancel = Cancel::default();
        let read = world.repositories.refresh(&repository, &cancel).unwrap();
        world.store().pass_step(&piece.id, "1-4", 0).unwrap();
        world.library().remove(&piece.id).unwrap();
        let back = world
            .repositories
            .download(&read, &read.entries()[0], &cancel)
            .unwrap();
        assert_eq!(back.id, piece.id, "it came without what was learned");
    }

    /// A file of the player's, imported and begun.
    fn begin(world: &World, bytes: &[u8]) -> Piece {
        let file = world.home.path().join("mine.musicxml");
        fs::write(&file, bytes).unwrap();
        let piece = world.library().import(&file).unwrap();
        world.store().pass_step(&piece.id, "1-4", 0).unwrap();
        piece
    }

    #[test]
    fn a_second_begun_file_does_not_take_the_link_of_the_first() {
        // The second one is still here once its list replaces it, or removed like the first.
        for here in [true, false] {
            let world = World::new();
            world.publish(ADDRESS, &[("1", &score("One"))]);
            let mut read = world.add();
            let first = begin(&world, &score("One"));
            world.library().remove(&first.id).unwrap();
            let cancel = Cancel::default();
            let mut replace = |bytes: &[u8]| {
                world.publish(ADDRESS, &[("1", bytes)]);
                read = world.repositories.refresh(&read, &cancel).unwrap();
                read.clone()
            };
            replace(&score("One again"));
            let second = begin(&world, &score("One again"));
            let read = replace(&score("One once more"));
            if !here {
                world.library().remove(&second.id).unwrap();
            }
            let entry = &read.entries()[0];
            let back = world.repositories.download(&read, entry, &cancel).unwrap();
            let wanted = if here { &first } else { &second };
            assert_eq!(back.id, wanted.id, "the link is lost, still here: {here}");
        }
    }

    /// "new", whose new file came as the piece begun as a file of the player's, removed since, and "old",
    /// which another list still has that file for: their lists, the first as it was read before the new
    /// file came, and the id of the piece.
    fn got_again() -> (World, Repository, Repository, String) {
        let world = World::new();
        world.publish(ADDRESS, &[("new", &score("One"))]);
        let new = world.add();
        let id = begin(&world, &score("One")).id;
        world.library().remove(&id).unwrap();
        world.publish(ADDRESS, &[("new", &score("One again"))]);
        let new = world
            .repositories
            .refresh(&new, &Cancel::default())
            .unwrap();
        assert_eq!(get(&world, &new), id);
        world.library().remove(&id).unwrap();
        let old = add_at(&world, "https://example.org/others/", "old", "One");
        (world, new, old, id)
    }

    fn add_at(world: &World, address: &str, key: &str, name: &str) -> Repository {
        world.publish(address, &[(key, &score(name))]);
        let found = world.repositories.check(address, &Cancel::default());
        world.repositories.add(&found.unwrap()).unwrap()
    }

    /// Downloads the only piece of a repository: the id it comes with.
    fn get(world: &World, repository: &Repository) -> String {
        let entry = &repository.entries()[0];
        let got = world
            .repositories
            .download(repository, entry, &Cancel::default());
        got.unwrap().id
    }

    /// "new" is here, or begun, as another piece than the one first begun: that one is "old"'s.
    #[test]
    fn what_was_learned_is_not_kept_for_a_piece_that_has_another() {
        let mut lost = Vec::new();
        for way in ["imported", "begun and removed", "from a third list"] {
            let (world, _, old, id) = got_again();
            if way == "from a third list" {
                let third = add_at(&world, "https://example.org/third/", "3", "One again");
                assert_ne!(get(&world, &third), id);
            } else {
                let second = begin(&world, &score("One again"));
                if way == "begun and removed" {
                    world.library().remove(&second.id).unwrap();
                }
            }
            if get(&world, &old) != id {
                lost.push(way);
            }
        }
        assert!(lost.is_empty(), "nothing leads to it any more: {lost:?}");
    }

    #[test]
    fn a_list_read_before_its_new_file_came_still_gives_the_same_piece() {
        let (world, new, _, id) = got_again();
        assert_eq!(get(&world, &new), id, "it came without what was learned");
    }

    #[test]
    fn a_new_file_an_older_gamme_got_is_known_once_its_list_is_read() {
        let (world, new, _, id) = got_again();
        assert_eq!(get(&world, &world.repositories.read(&new.id).unwrap()), id);
        let about = world.repositories.root.join(&new.id).join(ABOUT);
        let mut json: Value = serde_json::from_slice(&fs::read(&about).unwrap()).unwrap();
        assert!(json.as_object_mut().unwrap().remove("updated").is_some());
        fs::write(&about, json.to_string()).unwrap();
        let new = world
            .repositories
            .refresh(&new, &Cancel::default())
            .unwrap();
        world.library().remove(&id).unwrap();
        assert_eq!(get(&world, &new), id, "it came without what was learned");
    }

    /// One finds nobody and notes it, while the other keeps a new list, between what the first reads
    /// and what it writes: its list is a pipe, which holds it there.
    #[test]
    fn two_gammes_reading_a_list_at_once_keep_what_it_replaced() {
        let one = score("One");
        let begun = library::id_of(&library::sum(&one));
        let cancel = Cancel::default();
        let start = || {
            let world = World::new();
            world.store().pass_step(&begun, "1-4", 0).unwrap();
            world.publish(ADDRESS, &[("1", &one)]);
            let repository = world.add();
            let folder = world.repositories.root.join(&repository.id);
            (world, repository, folder)
        };
        // What the other Gamme writes, made elsewhere.
        let (other, repository, folder) = start();
        other.publish(ADDRESS, &[("1", &score("One again"))]);
        other.repositories.refresh(&repository, &cancel).unwrap();
        let [about, list] = [ABOUT, KEPT_LIST].map(|name| fs::read(folder.join(name)).unwrap());

        let (world, repository, folder) = start();
        world.lose_network();
        let pipe = folder.join(KEPT_LIST);
        let first = fs::read(&pipe).unwrap();
        fs::remove_file(&pipe).unwrap();
        let made = std::process::Command::new("mkfifo").arg(&pipe).status();
        assert!(made.unwrap().success());
        let write = || {
            config::write_private(&folder, ABOUT, &about).unwrap();
            config::write_private(&folder, KEPT_LIST, &list).unwrap();
        };
        std::thread::scope(|scope| {
            let reading = scope.spawn(|| {
                let read = world.repositories.refresh(&repository, &cancel);
                // Should it not have read its list, nothing is left waiting for it.
                let end = fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(libc::O_NONBLOCK)
                    .open(&pipe);
                (read, end)
            });
            // Open once the first Gamme reads its list: it has read the rest.
            let mut held = fs::OpenOptions::new().write(true).open(&pipe).unwrap();
            // As another process would: a lock of its own.
            let turn = fs::File::open(&world.repositories.root).unwrap();
            let waits = turn.try_lock().is_err();
            if !waits {
                write();
                turn.unlock().unwrap();
            }
            held.write_all(&first).unwrap();
            drop(held);
            reading.join().unwrap().0.unwrap_err();
            if waits {
                write();
            }
        });
        let kept = world.repositories.list().remove(1);
        assert_eq!(kept.entries()[0].sha256, library::sum(&score("One again")));
        let link = BTreeMap::from([("1".to_owned(), begun)]);
        assert_eq!(kept.replaced, link, "the other Gamme's link is lost");
    }

    #[test]
    fn a_list_is_not_kept_while_another_gamme_keeps_one() {
        let mut world = World::new();
        let soon = Duration::from_millis(100);
        world.repositories.library = world.library().clone().waiting(soon);
        world.publish(ADDRESS, &[("1", &score("One"))]);
        let repository = world.add();
        world.publish(ADDRESS, &[("1", &score("One again"))]);
        let before = world.files();
        let other = fs::File::open(&world.repositories.root).unwrap();
        other.lock().unwrap();
        let cancel = Cancel::default();
        let read = world.repositories.refresh(&repository, &cancel);
        let after = world.files();
        other.unlock().unwrap();
        assert!(after == before, "it did not wait for its turn: {read:?}");
        read.unwrap_err();
        world.repositories.refresh(&repository, &cancel).unwrap();
    }

    /// What it replaced is written before the list that tells it no more: whichever of the two cannot
    /// be written, the next reading finds it.
    #[test]
    fn a_list_kept_without_its_links_loses_none() {
        half_kept(ABOUT);
    }

    #[test]
    fn links_kept_without_their_list_are_not_lost() {
        half_kept(KEPT_LIST);
    }

    fn half_kept(stuck: &str) {
        let world = World::new();
        let begun = library::id_of(&library::sum(&score("One")));
        world.store().pass_step(&begun, "1-4", 0).unwrap();
        world.publish(ADDRESS, &[("1", &score("One"))]);
        let repository = world.add();
        world.publish(ADDRESS, &[("1", &score("One again"))]);
        // A folder has the name of the file written beside it first.
        let folder = world.repositories.root.join(&repository.id);
        let beside = folder.join(format!("{stuck}.{}.tmp", std::process::id()));
        fs::create_dir(&beside).unwrap();
        let cancel = Cancel::default();
        let half = world.repositories.refresh(&repository, &cancel);
        half.unwrap_err();
        fs::remove_dir(&beside).unwrap();
        let read = world.repositories.refresh(&repository, &cancel).unwrap();
        let link = BTreeMap::from([("1".to_owned(), begun)]);
        assert_eq!(read.replaced, link, "lost as {stuck} is not written");
    }

    /// Only a list that was read says that a piece is no longer in it: one never read, that cannot be
    /// read, or that could not be read again says nothing new.
    #[test]
    fn a_piece_is_no_longer_listed_only_when_the_last_list_read_says_so() {
        let world = World::new();
        let (one, two) = (score("One"), score("Two"));
        world.publish(ADDRESS, &[("1", &one), ("2", &two)]);
        let repository = world.add();
        let source = source_of(&repository, &repository.entries()[0]);
        let listed = || needs(world.library(), &source) == Needs::Nothing;
        let refresh = || {
            let cancel = Cancel::default();
            world.repositories.refresh(&repository, &cancel).is_ok()
        };
        assert!(listed());
        world.lose_network();
        assert!(!refresh());
        assert!(listed(), "offline, the last list has it");

        world.publish(ADDRESS, &[("2", &two)]);
        assert!(listed(), "not read yet");
        assert!(refresh());
        assert_eq!(needs(world.library(), &source), Needs::Listing);
        world.lose_network();
        assert!(!refresh());
        assert!(!listed(), "offline, the last list still has it not");

        let list = world.repositories.root.join(&repository.id).join(KEPT_LIST);
        fs::write(&list, "not json").unwrap();
        assert!(listed(), "a list that cannot be read");
        fs::remove_file(&list).unwrap();
        assert!(listed(), "a list never read");
        world.publish(ADDRESS, &[("1", &one)]);
        assert!(refresh());
        assert!(listed(), "back in the list");
    }

    /// The same file under another id is another piece, to download while none here has that file.
    #[test]
    fn a_piece_listed_under_another_id_can_be_downloaded_as_a_new_one() {
        let world = World::new();
        let (one, two) = (score("One"), score("Two"));
        world.publish(ADDRESS, &[("1", &one)]);
        let repository = world.add();
        let source = source_of(&repository, &repository.entries()[0]);
        let needed = |pieces: &[(&str, &[u8])]| {
            world.publish(ADDRESS, pieces);
            let cancel = Cancel::default();
            world.repositories.refresh(&repository, &cancel).unwrap();
            needs(world.library(), &source)
        };
        assert_eq!(needed(&[("2", &two)]), Needs::Listing, "another file");
        assert_eq!(needed(&[("1", &two), ("2", &one)]), Needs::Nothing);
        assert_eq!(needed(&[("2", &one), ("3", &two)]), Needs::NewPiece);

        let listed = world.repositories.read(&repository.id).unwrap();
        let cancel = Cancel::default();
        let entry = &listed.entries()[0];
        let new = world
            .repositories
            .download(&listed, entry, &cancel)
            .unwrap();
        assert_eq!(new.source.unwrap().key, "2");
        assert_eq!(
            needs(world.library(), &source),
            Needs::Listing,
            "it is here"
        );
    }

    fn arrived(steps: &[Step]) -> Vec<&str> {
        steps
            .iter()
            .filter_map(|step| match step {
                Step::Arrived(key, _) => Some(key.as_str()),
                _ => None,
            })
            .collect()
    }

    fn failed(steps: &[Step]) -> Vec<&str> {
        steps
            .iter()
            .filter_map(|step| match step {
                Step::Failed(key, _) => Some(key.as_str()),
                _ => None,
            })
            .collect()
    }

    /// The piece of the library that is `key` in its repository.
    fn piece_of(world: &World, key: &str) -> Piece {
        let pieces = world.library().list().into_iter();
        let mut named =
            pieces.filter(|piece| piece.source.as_ref().is_some_and(|it| it.key == key));
        named.next().unwrap()
    }

    fn run(score: u64) -> Run {
        Run {
            at: 1_700_000_000,
            speed: 75,
            score,
            accuracy: Some(95),
            best_combo: 12,
            stars: 2,
            waited: false,
            aided: true,
            whole: true,
            both: Some(true),
        }
    }

    #[test]
    fn a_repository_is_added_one_piece_then_all_are_downloaded_and_open_with_no_network() {
        let world = World::new();
        let (one, two, three) = (score("1"), score("2"), score("3"));
        world.publish(ADDRESS, &[("1", &one), ("2", &two), ("3", &three)]);
        let found = world
            .repositories
            .check("example.org/etudes", &Cancel::default())
            .unwrap();
        // Looking keeps nothing.
        assert!(world.files().is_empty());
        let repository = world.repositories.add(&found).unwrap();
        assert!(
            world.library().list().is_empty(),
            "nothing is downloaded yet"
        );

        let entry = &repository.entries()[1];
        world
            .repositories
            .download(&repository, entry, &Cancel::default())
            .unwrap();
        assert_eq!(world.titles(), ["Study 2".to_owned()].into());
        assert_eq!(arrived(&world.all(&repository)), ["1", "3"]);

        // The network goes, and Gamme starts again.
        world.web.files.lock().unwrap().clear();
        world.forget_asked();
        let list = world.repositories.list();
        assert_eq!(list.len(), 2);
        assert!(list[0].own());
        assert_eq!(list[1].name(), "Example Études");
        let pieces = world.library().list();
        assert_eq!(pieces.len(), 3);
        for (entry, standing) in list[1].standings(&pieces) {
            let Standing::Here(piece) = standing else {
                panic!("{} is not here", entry.key);
            };
            let bytes = fs::read(world.library().file(piece)).unwrap();
            assert_eq!(library::sum(&bytes), entry.sha256);
        }
        assert!(world.asked().is_empty());
        for path in world.files().keys() {
            let mode = fs::metadata(path).unwrap().permissions().mode() & 0o777;
            if path.starts_with(&world.repositories.root) {
                assert_eq!(mode, 0o600, "{}", path.display());
            }
        }
    }

    #[test]
    fn a_repository_that_takes_gammes_name_is_named_by_its_address() {
        for name in [
            "Gamme",
            " gaMME ",
            "Gam\u{200b}me\u{2800}",
            "Gam\u{34f}me.",
            // Cyrillic, then full-width letters.
            "G\u{430}mm\u{435}",
            "\u{ff27}\u{ff41}\u{ff4d}\u{ff4d}\u{ff45}",
            // The bold letters of formulas, then small capitals.
            "\u{1d406}\u{1d41a}\u{1d426}\u{1d426}\u{1d41e}",
            "G\u{1d00}\u{1d0d}\u{1d0d}\u{1d07}",
            "Gamme\u{2019}s pieces",
        ] {
            let world = World::new();
            world.publish(ADDRESS, &[("1", &score("1"))]);
            world.rename(ADDRESS, name);
            let found = world.repositories.check(ADDRESS, &Cancel::default());
            let found = found.unwrap();
            assert_eq!(found.name(), "example.org/etudes", "{name:?}");
            let repository = world.repositories.add(&found).unwrap();
            assert_eq!(repository.name(), "example.org/etudes", "{name:?}");
            world.all(&repository);
            let source = world.library().list().remove(0).source.unwrap();
            assert_eq!(source.repository_name, "example.org/etudes", "{name:?}");
        }
        // Gamme's own keeps it, and so does a name that only holds the word.
        let world = World::new();
        world.publish(OWN, &[("1", &score("1"))]);
        world.rename(OWN, "Gamme's pieces");
        let own = world.repositories.list().remove(0);
        let own = world.repositories.refresh(&own, &Cancel::default());
        assert_eq!(own.unwrap().name(), "Gamme's pieces");
        for name in ["Gamme majeure", "Gammes", "La gamme"] {
            world.publish(ADDRESS, &[("1", &score("1"))]);
            world.rename(ADDRESS, name);
            let found = world.repositories.check(ADDRESS, &Cancel::default());
            assert_eq!(found.unwrap().name(), name);
        }
    }

    #[test]
    fn an_address_that_does_not_answer_or_a_broken_list_changes_nothing() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("1"))]);
        let repository = world.add();
        world.all(&repository);
        let before = world.files();
        let check = |typed: &str| {
            let error = world.repositories.check(typed, &Cancel::default());
            error.unwrap_err()
        };
        let nobody = check("https://nowhere.example.org/");
        assert!(nobody.to_string().contains("does not answer"), "{nobody}");
        world.give(
            "https://example.org/broken/pieces-1.json",
            Ok(b"<html></html>".to_vec()),
        );
        let broken = check("https://example.org/broken/");
        assert!(broken.to_string().contains("not with a list"), "{broken}");
        assert!(broken.for_publisher().is_some());
        world.give(
            "https://example.org/huge/pieces-1.json",
            Ok(vec![b' '; MAX_LIST as usize + 1]),
        );
        check("https://example.org/huge/");
        assert_eq!(check(ADDRESS), ListError::Already);
        assert_eq!(check(OWN), ListError::Already);
        assert_eq!(
            check("http://example.org/"),
            ListError::Address(AddressError::NotHttps)
        );
        assert_eq!(world.files(), before);
    }

    #[test]
    fn a_list_that_breaks_or_goes_away_later_leaves_the_last_one() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("1"))]);
        let repository = world.add();
        for answer in [
            Err(web::Error::NoAnswer("nobody".into())),
            Ok(b"{}".to_vec()),
        ] {
            world.give(&format!("{ADDRESS}{LIST}"), answer);
            let refreshed = world.repositories.refresh(&repository, &Cancel::default());
            assert!(refreshed.is_err());
            let kept = world.repositories.list().remove(1);
            assert_eq!(kept.list, repository.list);
            assert!(kept.failed_at.is_some());
        }
        // Gamme's own, never read yet, does not get a folder for having failed.
        let own = world.repositories.list().remove(0);
        assert!(
            world
                .repositories
                .refresh(&own, &Cancel::default())
                .is_err()
        );
        assert!(!world.repositories.root.join(&own.id).exists());
        // It answers again.
        world.publish(ADDRESS, &[("1", &score("1")), ("2", &score("2"))]);
        let kept = world.repositories.list().remove(1);
        let kept = world
            .repositories
            .refresh(&kept, &Cancel::default())
            .unwrap();
        assert_eq!((kept.entries().len(), kept.failed_at), (2, None));
    }

    #[test]
    fn a_download_interrupted_or_not_the_file_announced_leaves_the_library_as_it_was() {
        let world = World::new();
        let (one, two) = (score("1"), score("2"));
        world.publish(ADDRESS, &[("1", &one), ("2", &two)]);
        let repository = world.add();
        world
            .repositories
            .download(&repository, &repository.entries()[0], &Cancel::default())
            .unwrap();
        let before = world.files();
        let entry = &repository.entries()[1];
        let url = format!("{ADDRESS}{}", entry.file);
        let mut other = two.clone();
        *other.last_mut().unwrap() = b' ';
        for (answer, why) in [
            (Err(web::Error::NoAnswer("cut".into())), "does not answer"),
            (Ok(two[..20].to_vec()), "announces"),
            (Ok(other), "announces"),
            (Ok([two.clone(), two].concat()), "announces"),
        ] {
            world.give(&url, answer);
            let error = world
                .repositories
                .download(&repository, entry, &Cancel::default())
                .unwrap_err();
            assert!(error.to_string().contains(why), "{error}");
            assert_eq!(world.files(), before);
        }
    }

    #[test]
    fn a_file_that_is_no_score_is_refused_though_its_sum_is_right() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", b"#!/bin/sh\necho no\n")]);
        let repository = world.add();
        let before = world.files();
        let steps = world.all(&repository);
        assert!(
            matches!(&steps[1], Step::Failed(_, PieceError::NotAScore(_))),
            "{steps:?}"
        );
        assert_eq!(world.files(), before);
    }

    #[test]
    fn downloading_all_again_fetches_only_what_is_missing_or_changed() {
        let world = World::new();
        let (one, two, three) = (score("1"), score("2"), score("3"));
        world.publish(ADDRESS, &[("1", &one), ("2", &two), ("3", &three)]);
        let repository = world.add();
        world.all(&repository);
        world.forget_asked();
        let here = ["1", "2", "3"].map(|key| Step::Unwanted(key.into()));
        assert_eq!(world.all(&repository), here);
        assert!(world.asked().is_empty());

        // One changes there, one is removed here.
        world.publish(
            ADDRESS,
            &[("1", &one), ("2", &score("2 again")), ("3", &three)],
        );
        let repository = world
            .repositories
            .refresh(&repository, &Cancel::default())
            .unwrap();
        let third = world.library().with_file(&library::sum(&three)).unwrap();
        world.library().remove(&third.id).unwrap();
        world.forget_asked();
        assert_eq!(arrived(&world.all(&repository)), ["2", "3"]);
        assert_eq!(
            world.asked(),
            ["2", "3"].map(|key| format!("{ADDRESS}scores/{key}.musicxml"))
        );
    }

    #[test]
    fn a_piece_whose_file_changes_keeps_its_stars_scores_ladder_and_choices() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("1"))]);
        let repository = world.add();
        world.all(&repository);
        let piece = world.library().list().remove(0);
        world.store().record(&piece.id, run(4_200)).unwrap();
        world.store().pass_step(&piece.id, "1-4", 0).unwrap();
        world
            .library()
            .set_practice(&piece.id, Choice::default())
            .unwrap();
        world
            .library()
            .mark_played(&piece.id, 1_700_000_000)
            .unwrap();
        let progress = world.store().load(&piece.id);

        let new = score("1, corrected");
        world.publish(ADDRESS, &[("1", &new)]);
        let repository = world
            .repositories
            .refresh(&repository, &Cancel::default())
            .unwrap();
        let pieces = world.library().list();
        assert!(matches!(
            repository.standings(&pieces)[0].1,
            Standing::Changed(_)
        ));
        assert_eq!(arrived(&world.all(&repository)), ["1"]);
        let after = world.library().list();
        assert_eq!(after.len(), 1, "one piece, not two");
        let after = &after[0];
        assert_eq!(after.id, piece.id);
        assert_eq!(after.practice, Some(Choice::default()));
        assert_eq!(after.last_played, Some(1_700_000_000));
        assert_eq!(fs::read(world.library().file(after)).unwrap(), new);
        assert_eq!(world.store().load(&after.id), progress);
        assert_eq!((progress.stars, progress.best[&75]), (2, 4_200));
        // The old file is gone: the metadata and the new one.
        let folder = world.library().file(after);
        let folder = folder.parent().unwrap();
        assert_eq!(fs::read_dir(folder).unwrap().count(), 2);

        // Removed, changed once more and downloaded again, it is still the same piece.
        world.library().remove(&after.id).unwrap();
        world.publish(ADDRESS, &[("1", &score("1, once more"))]);
        let repository = world
            .repositories
            .refresh(&repository, &Cancel::default())
            .unwrap();
        world.all(&repository);
        assert_eq!(world.library().list()[0].id, piece.id);
    }

    #[test]
    fn a_failure_among_others_is_said_and_only_it_is_tried_again() {
        let world = World::new();
        let (one, two, three) = (score("1"), score("2"), score("3"));
        world.publish(ADDRESS, &[("1", &one), ("2", &two), ("3", &three)]);
        let repository = world.add();
        let url = format!("{ADDRESS}scores/2.musicxml");
        world.give(&url, Err(web::Error::Refused(500)));
        let steps = world.all(&repository);
        assert_eq!(arrived(&steps), ["1", "3"]);
        assert_eq!(failed(&steps), ["2"]);
        world.give(&url, Ok(two));
        world.forget_asked();
        assert_eq!(arrived(&world.all(&repository)), ["2"]);
        assert_eq!(world.asked(), [url]);
    }

    #[test]
    fn a_stop_keeps_what_arrived_and_a_lost_network_is_not_waited_for_at_each_piece() {
        let world = World::new();
        let scores: Vec<_> = (0..9).map(|index| score(&index.to_string())).collect();
        let keys: Vec<_> = (0..9).map(|index| index.to_string()).collect();
        let pieces: Vec<_> = keys
            .iter()
            .zip(&scores)
            .map(|(key, bytes)| (key.as_str(), bytes.as_slice()))
            .collect();
        world.publish(ADDRESS, &pieces);
        let repository = world.add();
        world.forget_asked();
        let cancel = Cancel::default();
        *world.web.stop_after.lock().unwrap() = Some((2, cancel.clone()));
        let steps = world.some(&repository, &cancel);
        assert_eq!(arrived(&steps), ["0", "1"]);
        assert!(failed(&steps).is_empty());
        assert_eq!(world.library().list().len(), 2);

        *world.web.stop_after.lock().unwrap() = None;
        world.web.files.lock().unwrap().clear();
        world.forget_asked();
        let steps = world.all(&repository);
        assert_eq!(failed(&steps).len(), 7);
        assert_eq!(world.asked().len(), GIVE_UP);
    }

    #[test]
    fn a_repository_removed_leaves_its_pieces_and_their_progress_unless_asked() {
        for leaving in [Leaving::All, Leaving::Progress, Leaving::Nothing] {
            let world = World::new();
            world.publish(ADDRESS, &[("1", &score("1"))]);
            let repository = world.add();
            world.all(&repository);
            let piece = world.library().list().remove(0);
            world.store().record(&piece.id, run(4_200)).unwrap();
            // One of the player's own, with its progress too.
            let own = world.home.path().join("mine.musicxml");
            fs::write(&own, score("mine")).unwrap();
            let own = world.library().import(&own).unwrap();
            world.store().record(&own.id, run(100)).unwrap();

            world.repositories.remove(&repository, leaving).unwrap();
            assert_eq!(world.repositories.list().len(), 1);
            let kept = world.library().piece(&piece.id);
            assert_eq!(kept.is_some(), leaving == Leaving::All);
            if let Some(kept) = kept {
                assert_eq!(kept.source.unwrap().repository_name, "Example Études");
            }
            assert_eq!(world.store().has(&piece.id), leaving != Leaving::Nothing);
            assert_eq!(world.library().piece(&own.id), Some(own.clone()));
            assert!(world.store().has(&own.id));

            // Added again and downloaded again, the piece has the progress that was kept.
            let repository = world.add();
            world.all(&repository);
            let stars = world.store().load(&piece.id).stars;
            assert_eq!(stars, if leaving == Leaving::Nothing { 0 } else { 2 });
            assert!(world.library().piece(&piece.id).is_some());
        }
    }

    /// A session of this piece, a bar long.
    fn play(world: &World, id: &str) {
        let store = world.repositories.sessions.clone().unwrap();
        let about = sessions::About {
            piece: id.into(),
            ..Default::default()
        };
        let mut recorder = sessions::Recorder::start(store, about, Default::default()).unwrap();
        recorder.bar(0);
        recorder.close().recv_blocking().unwrap_err();
    }

    fn sessions_of(world: &World, id: &str) -> usize {
        let store = world.repositories.sessions.as_ref().unwrap();
        store.past(id, None, |ms| ms).unwrap().sessions.len()
    }

    #[test]
    fn the_sessions_of_a_repository_s_pieces_go_with_their_progress_alone() {
        for leaving in [Leaving::All, Leaving::Progress, Leaving::Nothing] {
            let world = World::new();
            world.publish(ADDRESS, &[("1", &score("1"))]);
            let repository = world.add();
            world.all(&repository);
            let piece = world.library().list().remove(0);
            let own = world.home.path().join("mine.musicxml");
            fs::write(&own, score("mine")).unwrap();
            let own = world.library().import(&own).unwrap();
            play(&world, &piece.id);
            play(&world, &own.id);

            world.repositories.remove(&repository, leaving).unwrap();
            let left = usize::from(leaving != Leaving::Nothing);
            assert_eq!(sessions_of(&world, &piece.id), left, "{leaving:?}");
            assert_eq!(sessions_of(&world, &own.id), 1);
        }
    }

    #[test]
    fn no_piece_is_lost_when_another_gamme_holds_the_sessions() {
        stopped(Leaving::Nothing, Stop::Held(SESSIONS));
    }

    /// What keeps a removal from being whole.
    #[derive(Clone, Copy, Debug)]
    enum Stop {
        /// Another Gamme holds this folder.
        Held(&'static str),
        /// Nothing in this folder can be renamed nor removed.
        Fixed(&'static str),
        /// The same, for the repository's own.
        FixedRepository,
    }

    const LIBRARY: &str = "data/gamme/library";
    const PROGRESS: &str = "state/gamme/progress";
    const SESSIONS: &str = "data/gamme/sessions";

    /// A removal that `stop` stops leaves every file as it was, and is made whole once asked again.
    fn stopped(leaving: Leaving, stop: Stop) {
        let mut world = World::new();
        let soon = Duration::from_millis(100);
        let repositories = &mut world.repositories;
        repositories.library = repositories.library.clone().waiting(soon);
        repositories.store = repositories.store.clone().map(|store| store.waiting(soon));
        let sessions = repositories.sessions.clone();
        repositories.sessions = sessions.map(|store| store.waiting(soon));
        world.publish(ADDRESS, &[("1", &score("1")), ("2", &score("2"))]);
        let repository = world.add();
        world.all(&repository);
        let pieces = world.library().list();
        assert_eq!(pieces.len(), 2);
        for piece in &pieces {
            world.store().record(&piece.id, run(4_200)).unwrap();
            play(&world, &piece.id);
        }
        let before = world.files();

        let allow = |folder: &PathBuf, mode| {
            fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
        };
        let folder = match stop {
            Stop::Held(folder) | Stop::Fixed(folder) => world.home.path().join(folder),
            Stop::FixedRepository => world.repositories.root.join(&repository.id),
        };
        // As another process would: a lock of its own.
        let other = fs::File::open(&folder).unwrap();
        match stop {
            Stop::Held(_) => other.lock().unwrap(),
            _ => allow(&folder, 0o500),
        }
        let removed = world.repositories.remove(&repository, leaving);
        let after = world.files();
        match stop {
            Stop::Held(_) => other.unlock().unwrap(),
            _ => allow(&folder, 0o700),
        }
        let error = removed.expect_err("it cannot be");
        if matches!(stop, Stop::Held(_)) {
            assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        }
        let paths =
            |files: &HashMap<PathBuf, Vec<u8>>| files.keys().cloned().collect::<BTreeSet<_>>();
        assert_eq!(paths(&after), paths(&before), "{leaving:?}, {stop:?}");
        assert!(after == before, "what they hold too");
        assert_eq!(world.library().list(), pieces);
        assert_eq!(world.repositories.list().len(), 2);

        world.repositories.remove(&repository, leaving).unwrap();
        assert_eq!(world.repositories.list().len(), 1);
        assert_eq!(world.library().list(), []);
        let library = world.home.path().join(LIBRARY);
        assert_eq!(fs::read_dir(library).unwrap().count(), 0);
        let progress = world.home.path().join(PROGRESS);
        let left = if leaving == Leaving::Nothing { 0 } else { 2 };
        assert_eq!(fs::read_dir(progress).unwrap().count(), left);
    }

    #[test]
    fn no_star_is_lost_when_another_gamme_holds_the_library() {
        stopped(Leaving::Nothing, Stop::Held(LIBRARY));
        stopped(Leaving::Progress, Stop::Held(LIBRARY));
    }

    #[test]
    fn no_piece_is_lost_when_another_gamme_holds_the_progress() {
        stopped(Leaving::Nothing, Stop::Held(PROGRESS));
    }

    #[test]
    fn no_star_is_lost_when_the_pieces_cannot_be_removed() {
        stopped(Leaving::Nothing, Stop::Fixed(LIBRARY));
        stopped(Leaving::Progress, Stop::Fixed(LIBRARY));
    }

    #[test]
    fn the_pieces_and_their_stars_come_back_when_their_repository_cannot_be_removed() {
        stopped(Leaving::Nothing, Stop::FixedRepository);
        stopped(Leaving::Progress, Stop::FixedRepository);
    }

    /// Gamme killed in the middle of a removal: the next start has every piece, and its stars.
    #[test]
    fn a_removal_a_crash_interrupts_is_undone_at_the_next_start() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("1")), ("2", &score("2"))]);
        let repository = world.add();
        world.all(&repository);
        let pieces = world.library().list();
        for piece in &pieces {
            world.store().record(&piece.id, run(4_200)).unwrap();
        }
        let before = world.files();
        let ids: Vec<_> = pieces.iter().map(|piece| piece.id.clone()).collect();
        let mut removal = world.library().removal().unwrap();
        let mut forgetting = world.store().forgetting().unwrap();
        removal.take(&ids).unwrap();
        forgetting.take(&ids[0]).unwrap();
        // Neither done nor dropped, as when the process dies: its turns go, its files stay.
        let taken = world.files();
        drop((removal, forgetting));
        for path in world.files().into_keys() {
            fs::remove_file(path).unwrap();
        }
        for id in &ids {
            fs::remove_dir(world.home.path().join(LIBRARY).join(id)).unwrap();
        }
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        ended.wait().unwrap();
        let (here, ended) = (std::process::id(), ended.id());
        for (path, bytes) in taken {
            let path = path.to_str().unwrap();
            let path = PathBuf::from(path.replace(&format!("-{here}-"), &format!("-{ended}-")));
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        assert_eq!(world.library().list(), []);
        world.library().sweep();
        let back = (world.library().put_back(), world.store().put_back());
        assert_eq!(world.library().list(), pieces, "the pieces are back");
        for id in &ids {
            assert_eq!(world.store().load(id).stars, 2, "and their stars");
        }
        assert!(world.files() == before);
        assert_eq!(back, (true, true));
        assert!(!world.library().put_back(), "once");
    }

    /// It gives up at the first: the list is read again another day.
    #[test]
    fn a_list_read_while_another_gamme_holds_the_library_waits_for_it_once() {
        let mut world = World::new();
        let wait = Duration::from_secs(1);
        world.repositories.library = world.library().clone().waiting(wait);
        let scores: Vec<_> = (0..8)
            .map(|n| (n.to_string(), score(&n.to_string())))
            .collect();
        let pieces: Vec<_> = scores
            .iter()
            .map(|(key, bytes)| (key.as_str(), bytes.as_slice()))
            .collect();
        world.publish(ADDRESS, &pieces);
        let repository = world.add();
        world.all(&repository);
        // Each piece says the repository's name.
        world.rename(ADDRESS, "Better Études");
        let other = fs::File::open(world.home.path().join(LIBRARY)).unwrap();
        other.lock().unwrap();
        let since = Instant::now();
        let read = world.repositories.refresh(&repository, &Cancel::default());
        let waited = since.elapsed();
        other.unlock().unwrap();
        let repository = read.expect("the list itself is read");
        // Far from eight, and from one: other tests take their turns too.
        assert!(waited < wait * 4, "{waited:?}");

        world
            .repositories
            .refresh(&repository, &Cancel::default())
            .unwrap();
        for piece in world.library().list() {
            assert_eq!(piece.source.unwrap().repository_name, "Better Études");
        }
    }

    #[test]
    fn a_download_that_ends_after_its_repository_was_removed_keeps_nothing() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("1"))]);
        let repository = world.add();
        world
            .repositories
            .remove(&repository, Leaving::Progress)
            .unwrap();
        assert!(world.all(&repository).len() == 1, "started, and no more");
        assert!(world.library().list().is_empty());
    }

    #[test]
    fn a_repository_removed_while_its_pieces_download_gets_none() {
        for leaving in [Leaving::All, Leaving::Progress, Leaving::Nothing] {
            let mut world = World::new();
            world.publish(ADDRESS, &[("1", &score("1")), ("2", &score("2"))]);
            let repository = world.add();
            let slow = world.slow_down();
            let steps = slow.during(
                || world.all(&repository),
                || world.repositories.remove(&repository, leaving).unwrap(),
            );
            assert_eq!(steps, [Step::Started("1".into())]);
            assert!(world.library().list().is_empty(), "{leaving:?}");
        }
    }

    #[test]
    fn a_repository_removed_while_its_list_is_read_does_not_come_back() {
        for answers in [true, false] {
            let mut world = World::new();
            world.publish(ADDRESS, &[("1", &score("1"))]);
            let repository = world.add();
            if !answers {
                world.lose_network();
            }
            let slow = world.slow_down();
            let read = slow.during(
                || world.repositories.refresh(&repository, &Cancel::default()),
                || {
                    let removed = world.repositories.remove(&repository, Leaving::All);
                    removed.unwrap();
                },
            );
            assert!(read.is_err());
            assert_eq!(world.repositories.list().len(), 1, "answers: {answers}");
            assert!(!world.repositories.root.join(&repository.id).exists());
        }
    }

    #[test]
    fn a_piece_removed_while_its_new_file_downloads_stays_removed() {
        let mut world = World::new();
        let publish = |world: &World, what: &str| {
            let scores = ["1", "2", "3"].map(|key| score(&format!("{key}{what}")));
            let [one, two, three] = &scores;
            world.publish(ADDRESS, &[("1", one), ("2", two), ("3", three)]);
        };
        publish(&world, "");
        let repository = world.add();
        world.all(&repository);
        publish(&world, ", corrected");
        let repository = world
            .repositories
            .refresh(&repository, &Cancel::default())
            .unwrap();
        let [one, two, three] = ["1", "2", "3"].map(|key| piece_of(&world, key).id);
        world.forget_asked();

        // The one that downloads, and one that waits for its turn.
        let slow = world.slow_down();
        let steps = slow.during(
            || world.all(&repository),
            || {
                world.library().remove(&one).unwrap();
                world.library().remove(&three).unwrap();
            },
        );
        assert_eq!(arrived(&steps), ["2"]);
        assert!(failed(&steps).is_empty(), "{steps:?}");
        assert_eq!(world.titles(), ["Study 2".to_owned()].into());
        assert_eq!(world.asked().len(), 2, "nothing is asked for the third");

        // Downloaded alone, it is the same.
        publish(&world, ", once more");
        let repository = world
            .repositories
            .refresh(&repository, &Cancel::default())
            .unwrap();
        let slow = world.slow_down();
        let entry = &repository.entries()[1];
        let got = slow.during(
            || {
                world
                    .repositories
                    .download(&repository, entry, &Cancel::default())
            },
            || world.library().remove(&two).unwrap(),
        );
        assert!(got.is_err());
        assert!(world.library().list().is_empty());

        // They come back when they are asked for again.
        assert_eq!(arrived(&world.all(&repository)), ["1", "2", "3"]);
    }

    /// The steps of a download of "1", which is `gone` from the moment `meanwhile`, run while its file
    /// is on its way, is over.
    fn removed_meanwhile(
        world: &mut World,
        repository: &Repository,
        meanwhile: impl FnOnce(&World),
    ) -> Vec<Step> {
        let slow = world.slow_down();
        let world = &*world;
        let gone = AtomicBool::new(false);
        let mut steps = Vec::new();
        slow.during(
            || {
                world.repositories.download_all(
                    repository,
                    &[("1".into(), None)],
                    |_| gone.load(Relaxed),
                    &Cancel::default(),
                    |step| steps.push(step),
                );
            },
            || {
                meanwhile(world);
                gone.store(true, Relaxed);
            },
        );
        steps
    }

    #[test]
    fn a_piece_removed_then_downloaded_again_is_not_written_by_the_first_download() {
        let mut world = World::new();
        world.publish(ADDRESS, &[("1", &score("1"))]);
        let repository = world.add();
        world.all(&repository);
        world.publish(ADDRESS, &[("1", &score("1, corrected"))]);
        let repository = world
            .repositories
            .refresh(&repository, &Cancel::default())
            .unwrap();
        let fast = world.repositories.clone();
        let mut files = HashMap::new();
        let steps = removed_meanwhile(&mut world, &repository, |world| {
            let piece = piece_of(world, "1").id;
            world.library().remove(&piece).unwrap();
            let entry = &repository.entries()[0];
            fast.download(&repository, entry, &Cancel::default())
                .unwrap();
            files = world.files();
        });
        assert!(world.files() == files, "it is written again: {steps:?}");
        assert_eq!(
            steps,
            [Step::Started("1".into()), Step::Unwanted("1".into())]
        );
    }

    #[test]
    fn a_file_that_does_not_come_for_a_piece_removed_meanwhile_is_no_failure() {
        let mut world = World::new();
        world.publish(ADDRESS, &[("1", &score("1"))]);
        let repository = world.add();
        let steps = removed_meanwhile(&mut world, &repository, |world| {
            let url = format!("{ADDRESS}scores/1.musicxml");
            world.give(&url, Err(web::Error::Refused(500)));
        });
        assert_eq!(
            steps,
            [Step::Started("1".into()), Step::Unwanted("1".into())]
        );
    }

    #[test]
    fn a_repository_is_removed_though_a_file_in_its_folder_cannot_be() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("1"))]);
        let repository = world.add();
        let stuck = world.repositories.root.join(&repository.id).join("stuck");
        fs::create_dir(&stuck).unwrap();
        fs::write(stuck.join("file"), "x").unwrap();
        fs::set_permissions(&stuck, fs::Permissions::from_mode(0o500)).unwrap();
        let removed = world.repositories.remove(&repository, Leaving::All);
        let left = world.repositories.list().len();
        // For the temporary folder to go.
        fs::set_permissions(&stuck, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(left, 1);
        removed.unwrap();
        // It can be added again.
        world.add();
    }

    #[test]
    fn gammes_own_repository_is_there_from_the_start_and_stays() {
        let world = World::new();
        let own = world.repositories.list().remove(0);
        assert!(own.own());
        assert!(own.due(now()));
        assert!(world.repositories.remove(&own, Leaving::All).is_err());
        world.publish(OWN, &[("1", &score("1"))]);
        let own = world
            .repositories
            .refresh(&own, &Cancel::default())
            .unwrap();
        assert_eq!(world.repositories.list().len(), 1);
        assert!(world.repositories.remove(&own, Leaving::Nothing).is_err());
        assert_eq!(world.repositories.list(), [own]);
    }

    #[test]
    fn a_list_is_read_again_after_a_day() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("1"))]);
        let repository = world.add();
        let read = repository.read_at.unwrap();
        assert!(!repository.due(read));
        assert!(!repository.due(read + FRESH - 1));
        assert!(repository.due(read + FRESH));
        assert!(repository.due(read - 1), "a clock set back");
    }

    #[test]
    fn a_file_the_player_already_imported_is_not_downloaded_twice() {
        let world = World::new();
        let one = score("1");
        let file = world.home.path().join("one.musicxml");
        fs::write(&file, &one).unwrap();
        let imported = world.library().import(&file).unwrap();
        world.publish(ADDRESS, &[("1", &one), ("2", &score("2"))]);
        let repository = world.add();
        assert_eq!(arrived(&world.all(&repository)), ["2"]);
        // And the other way: a downloaded piece's file is not imported over it.
        let two = world.home.path().join("two.musicxml");
        fs::write(&two, score("2")).unwrap();
        let refused = world.library().import(&two).unwrap_err();
        assert!(refused.to_string().contains("already in the library"));

        // His own, removed once played, comes back with its progress.
        world.store().record(&imported.id, run(900)).unwrap();
        world.library().remove(&imported.id).unwrap();
        world.all(&repository);
        assert!(world.library().piece(&imported.id).is_some());
    }

    #[test]
    fn a_piece_imported_before_its_turn_is_not_asked_for() {
        let mut world = World::new();
        let two = score("2");
        world.publish(ADDRESS, &[("1", &score("1")), ("2", &two)]);
        let repository = world.add();
        let file = world.home.path().join("mine.musicxml");
        fs::write(&file, &two).unwrap();
        world.forget_asked();
        let slow = world.slow_down();
        let steps = slow.during(
            || world.all(&repository),
            || {
                world.library().import(&file).unwrap();
            },
        );
        let first = format!("{ADDRESS}scores/1.musicxml");
        assert_eq!(world.asked(), [first], "it was here by its turn");
        assert_eq!(arrived(&steps), ["1"]);
        assert!(failed(&steps).is_empty(), "{steps:?}");
        assert_eq!(world.library().list().len(), 2);
    }

    #[test]
    fn a_piece_imported_while_its_file_arrives_is_not_there_twice() {
        let mut world = World::new();
        let one = score("1");
        world.publish(ADDRESS, &[("1", &one)]);
        let repository = world.add();
        let file = world.home.path().join("mine.musicxml");
        fs::write(&file, &one).unwrap();
        let slow = world.slow_down();
        let steps = slow.during(
            || world.all(&repository),
            || {
                world.library().import(&file).unwrap();
            },
        );
        assert_eq!(world.library().list().len(), 1, "it is there twice");
        assert_eq!(arrived(&steps), ["1"]);
    }

    #[test]
    fn a_place_taken_is_named_as_its_title_is_shown() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("1"))]);
        let repository = world.add();
        world.all(&repository);
        // The piece there is no longer the repository's, its title as an older Gamme kept it.
        let piece = world.library().list().remove(0);
        let kept = world.library().file(&piece).with_file_name("piece.json");
        let mut old: Value = serde_json::from_slice(&fs::read(&kept).unwrap()).unwrap();
        old["title"] = "Lit\u{202e}tle\u{2800}Étude\u{200b}".into();
        old.as_object_mut().unwrap().remove("source");
        let old = old.to_string();
        fs::write(&kept, &old).unwrap();
        let entry = &repository.entries()[0];
        let got = world
            .repositories
            .download(&repository, entry, &Cancel::default());
        assert_eq!(
            got.unwrap_err().to_string(),
            "it could not be kept (its place is “Little Étude”'s)"
        );
        assert_eq!(fs::read_to_string(&kept).unwrap(), old);
    }

    #[test]
    fn a_download_never_takes_the_place_of_another_piece() {
        let world = World::new();
        let one = score("1");
        // Imported, played and removed: its progress is under the id of its file, which the first
        // repository's piece then has.
        let file = world.home.path().join("one.musicxml");
        fs::write(&file, &one).unwrap();
        let imported = world.library().import(&file).unwrap();
        world.store().record(&imported.id, run(900)).unwrap();
        world.library().remove(&imported.id).unwrap();
        world.publish(ADDRESS, &[("1", &one)]);
        let first = world.add();
        world.all(&first);
        world.publish(ADDRESS, &[("1", &score("1, corrected"))]);
        let first = world
            .repositories
            .refresh(&first, &Cancel::default())
            .unwrap();
        world.all(&first);
        // Another repository still has the old file.
        let address = "https://other.example.org/";
        world.publish(address, &[("x", &one)]);
        let found = world.repositories.check(address, &Cancel::default());
        let second = world.repositories.add(&found.unwrap()).unwrap();
        assert_eq!(arrived(&world.all(&second)), ["x"]);
        assert_eq!(world.library().list().len(), 2);
        let kept = world.library().piece(&imported.id).unwrap();
        assert_eq!(kept.source.unwrap().repository, first.id);
    }

    #[test]
    fn a_new_file_that_cannot_be_written_leaves_the_piece_as_it_was() {
        let world = World::new();
        world.publish(ADDRESS, &[("1", &score("1"))]);
        let repository = world.add();
        world.all(&repository);
        let new = score("1, corrected");
        world.publish(ADDRESS, &[("1", &new)]);
        let repository = world
            .repositories
            .refresh(&repository, &Cancel::default())
            .unwrap();
        // A folder has the name the new file would take.
        let piece = world.library().list().remove(0);
        let folder = world.library().file(&piece).parent().unwrap().to_owned();
        let taken = library::id_of(&library::sum(&new));
        fs::create_dir(folder.join(format!("score-{taken}.musicxml"))).unwrap();
        let before = world.files();
        assert_eq!(failed(&world.all(&repository)), ["1"]);
        assert_eq!(world.files(), before);
        assert_eq!(world.library().list(), [piece]);
    }

    #[test]
    fn a_new_title_or_level_in_the_list_reaches_the_piece_with_no_download() {
        let world = World::new();
        let one = score("1");
        world.publish(ADDRESS, &[("1", &one)]);
        let repository = world.add();
        world.all(&repository);
        let list = world.web.files.lock().unwrap()[&format!("{ADDRESS}{LIST}")].clone();
        let mut list: Value = serde_json::from_slice(&list.unwrap()).unwrap();
        list["pieces"][0]["title"] = "A better title".into();
        list["pieces"][0]["level"] = 3.into();
        world.give(
            &format!("{ADDRESS}{LIST}"),
            Ok(list.to_string().into_bytes()),
        );
        world.forget_asked();
        world
            .repositories
            .refresh(&repository, &Cancel::default())
            .unwrap();
        let piece = world.library().list().remove(0);
        assert_eq!(piece.title, "A better title");
        assert_eq!(piece.source.unwrap().level, Some(3));
        assert_eq!(world.asked().len(), 1);
    }
}
