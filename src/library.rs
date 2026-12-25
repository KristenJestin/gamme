//! The library: the pieces the player imported or downloaded, kept under
//! `$XDG_DATA_HOME/gamme/library`.
//!
//! One folder per piece. An imported one is named by the first bytes of the sum of its file, so that
//! the same score imported twice is the same piece; one downloaded from a repository
//! (`repositories.rs`) by the repository and the piece's name in it, so that it stays the same
//! piece, with its progress, when its file changes there. `<id>/score.<ext>` is the file as it came,
//! or the score out of its archive for a compressed one, `<id>/piece.json` its metadata. A piece is put in place whole (written aside, then renamed), so
//! that a crash leaves no half piece. Everything here is blocking work: the window runs it off its
//! main thread.
//!
//! **The metadata loses nothing it holds.** A change writes what it changes and leaves the rest as it
//! is, what this version does not know included (a newer Gamme's). What a piece does without and
//! that cannot be read (its hands, say) is left out, and the file kept beside as
//! `piece.json.unreadable-<seconds>` before it is written over, once for the same content. A file that is no piece's metadata
//! any more is never written over by a change: its piece is not listed, and once added again takes
//! back what can be read there of what the player chose ([`rescue`]), that file kept beside too.

use std::cmp::Reverse;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::fmt;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest as _, Sha256};

use crate::config;
use crate::piece_file::{self, Kind};
use crate::practice::{Choice, Chosen, Playing};
use crate::timeline::PartHand;

const METADATA: &str = "piece.json";

/// One piece of the library.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    /// The folder's name, 24 hex digits (see the module).
    pub id: String,
    pub title: String,
    pub composer: Option<String>,
    pub kind: Kind,
    /// The score's file name inside the piece's folder.
    pub file: String,
    /// When it was imported, in seconds since the epoch.
    pub imported_at: u64,
    /// When it was last played: `None` for a piece never played.
    pub last_played: Option<u64>,
    /// The hand of each part of the piece (`timeline.rs`: a staff, a MIDI file's track), in order,
    /// as the player corrected them: `None` until they do, and the timeline's guess holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hands: Option<Vec<PartHand>>,
    /// The hands the player plays, whether the clock waits for them, and the speed (`practice.rs`), as
    /// he left them: `None` until he chooses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub practice: Option<Choice>,
    /// Where it was downloaded from: `None` for a file the player imported.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
}

/// The repository a piece was downloaded from, and what its list said of it: kept with the piece,
/// so that it is still told once the repository is removed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    /// The repository's id (`repositories.rs`).
    pub repository: String,
    pub repository_name: String,
    /// The piece's own name in the repository's list.
    pub key: String,
    pub level: Option<u8>,
    /// Where the score comes from, in the repository's words.
    pub origin: String,
    pub licence: String,
    pub credit: Option<String>,
    /// The sum of the file downloaded, in 64 hex digits.
    pub sha256: String,
}

/// The sum of a file, in 64 hex digits.
pub fn sum(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The id that goes with a sum: its first 24 digits.
pub fn id_of(sum: &str) -> String {
    sum.chars().take(24).collect()
}

/// Why a file was not imported, or not opened, as a sentence the player can read.
#[derive(Debug, PartialEq, Eq)]
pub struct ImportError(String);

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ImportError {}

/// The name a file is told by.
fn name_of(file: &Path) -> String {
    file.file_name()
        .unwrap_or(file.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// Why the file `name` is refused: `why` is a phrase that goes after its name.
fn refused(name: &str, why: &str) -> ImportError {
    ImportError(format!("“{name}” {why}."))
}

/// A file whole, unless it is too large to be a score. The error is a phrase that goes after its
/// name.
fn read_file(file: &Path) -> Result<Vec<u8>, String> {
    let unread = |error: io::Error| match error.kind() {
        io::ErrorKind::NotFound => "does not exist".to_owned(),
        _ => format!("cannot be read ({error})"),
    };
    // A named pipe would be waited for until something writes in it.
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(file)
        .map_err(unread)?;
    let kind = file.metadata().map_err(unread)?.file_type();
    if kind.is_dir() {
        return Err("is a folder: import the score files in it one by one".into());
    }
    if !kind.is_file() {
        return Err("is not a file".into());
    }
    // Bounded as it is read: it may grow meanwhile.
    let mut bytes = Vec::new();
    file.take(piece_file::MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(unread)?;
    if bytes.len() as u64 > piece_file::MAX_BYTES {
        return Err("is too large to be a score".into());
    }
    Ok(bytes)
}

/// What a file that is opened is, and the score in it, out of its archive when it is in one, within the bounds of
/// an import and refused in the same words. What is opened after is this, never the file again.
pub fn open_score(file: &Path) -> Result<(Kind, Vec<u8>), ImportError> {
    open_summed(file).map(|(opened, _)| opened)
}

/// [`open_score`], and the [`sum`] of the file.
pub fn open_summed(file: &Path) -> Result<((Kind, Vec<u8>), String), ImportError> {
    let name = name_of(file);
    let opened = read_file(file).and_then(|bytes| {
        let (read, score) = piece_file::read_imported(&name, &bytes)?;
        Ok(((read.kind, score), sum(&bytes)))
    });
    opened.map_err(|why| refused(&name, &why))
}

/// Where a downloaded file goes.
#[derive(Clone, Copy)]
pub enum Spot<'a> {
    /// The piece of this id, made when it is not there: unless the player removed it while its file
    /// came, which is asked in the library's turn, or has that very file as another piece.
    At(&'a str, &'a dyn Fn() -> bool),
    /// The piece of this id, which was there when its new file was asked for: removed since, it does
    /// not come back.
    Of(&'a str),
}

/// The library folder; clones are cheap, and nothing is held open.
#[derive(Clone, Debug)]
pub struct Library {
    root: PathBuf,
    /// [`OTHERS`], but in the tests.
    wait: Duration,
}

impl Library {
    /// The library of the data folder, `None` when there is no home to keep it in.
    pub fn open() -> Option<Self> {
        Some(Self::at(crate::paths::library()?))
    }

    pub fn at(root: PathBuf) -> Self {
        Self { root, wait: OTHERS }
    }

    /// The folder of the repositories, beside the library's (`paths::repositories`).
    pub fn repositories(&self) -> PathBuf {
        self.root.with_file_name("repositories")
    }

    /// The same library, whose changes wait for another Gamme's for `wait` at most.
    #[cfg(test)]
    pub fn waiting(self, wait: Duration) -> Self {
        Self { wait, ..self }
    }

    /// The pieces, the last played first, then the latest imported. A folder that is not a piece
    /// (a leftover of a crash, a file a player dropped there) is skipped. A metadata that is still the
    /// file it was the last time is not read again ([`Version`]).
    pub fn list(&self) -> Vec<Piece> {
        let mut pieces = Vec::new();
        let mut folders = HashSet::new();
        for (_, folder) in self.folders() {
            pieces.extend(with_given(&folder, read_listed));
            folders.insert(folder);
        }
        // Not those of the pieces that left.
        listed().retain(|folder, _| {
            folder.parent() != Some(self.root.as_path()) || folders.contains(folder)
        });
        pieces.sort_by(|a, b| {
            (Reverse(a.last_played), Reverse(a.imported_at), &a.title).cmp(&(
                Reverse(b.last_played),
                Reverse(b.imported_at),
                &b.title,
            ))
        });
        pieces
    }

    /// What may be a piece, by its name, and its folder.
    fn folders(&self) -> impl Iterator<Item = (OsString, PathBuf)> {
        let entries = fs::read_dir(&self.root).into_iter().flatten();
        entries
            .filter_map(Result::ok)
            .map(|entry| (entry.file_name(), entry.path()))
            .filter(|(name, _)| !name.to_string_lossy().starts_with('.'))
    }

    /// Which metadata each piece has now, by any window: another once anything changes inside a piece,
    /// which [`changed_at`](Self::changed_at) does not tell.
    pub fn versions(&self) -> BTreeMap<OsString, Version> {
        let versions = self.folders();
        versions
            .filter_map(|(name, folder)| Some((name, Version::of(&folder)?)))
            .collect()
    }

    /// When a piece was last put in the folder or taken out of it, by any window: a change inside a
    /// piece does not count. `None` while there is no folder.
    pub fn changed_at(&self) -> Option<SystemTime> {
        fs::metadata(&self.root).ok()?.modified().ok()
    }

    /// Copies a file into the library, with its metadata. The error is the sentence to show.
    pub fn import(&self, source: &Path) -> Result<Piece, ImportError> {
        let name = name_of(source);
        let refuse = |why: String| refused(&name, &why);

        let bytes = read_file(source).map_err(refuse)?;
        let (found, score) = piece_file::read_imported(&name, &bytes).map_err(refuse)?;

        // Of the file as it came, for the same one to be known again.
        let sum = sum(&bytes);
        let id = id_of(&sum);
        let unkept =
            |error: io::Error| refuse(format!("could not be kept in the library ({error})"));
        // Before the look: a download puts no same file there between it and the writing.
        let _turn = config::private_folder(&self.root)
            .and_then(|()| self.turn())
            .map_err(unkept)?;
        if let Some(already) = self.with_file(&sum).or_else(|| self.piece(&id)) {
            return Err(refuse(format!(
                "is already in the library, as “{}”",
                already.shown_title()
            )));
        }
        let title = found.title.unwrap_or_else(|| stem(&name));
        let piece = Piece {
            id,
            title,
            composer: found.composer,
            kind: found.kind,
            file: format!("score.{}", found.extension),
            imported_at: now(),
            last_played: None,
            hands: None,
            practice: None,
            source: None,
        };
        self.keep(piece, &score).map_err(unkept)
    }

    /// The piece whose file has this sum, imported or downloaded.
    pub fn with_file(&self, sum: &str) -> Option<Piece> {
        self.list().into_iter().find(|piece| piece.has_file(sum))
    }

    /// Puts a file downloaded from a repository in place, at `spot`: a new piece, or the new file of
    /// the one that is there, which keeps all the player made of it; `NotFound` for one that was
    /// removed meanwhile. A file that came by another way since is not kept twice: the piece it is
    /// is given back. `found` is what `piece_file` read in `bytes`.
    pub fn place(
        &self,
        spot: Spot,
        title: &str,
        composer: Option<&str>,
        source: Source,
        found: &piece_file::Read,
        bytes: &[u8],
    ) -> io::Result<Piece> {
        let (Spot::At(id, _) | Spot::Of(id)) = spot;
        check_id(id)?;
        // A removal takes its turn too: none comes between this look and the writing.
        let _turn = self.turn()?;
        let folder = self.root.join(id);
        let existing = read_metadata(&folder).ok();
        if existing.is_none() {
            let removed = match spot {
                Spot::At(_, removed) => removed(),
                Spot::Of(_) => true,
            };
            if removed {
                return Err(io::Error::new(
                    io::ErrorKind::NotFound,
                    "it was removed meanwhile",
                ));
            }
            if let Some(piece) = self.with_file(&source.sha256) {
                return Ok(piece);
            }
        }
        // Another piece than the one asked for: one the player imported, or another repository's.
        if let Some(Metadata { piece, .. }) = &existing
            && piece
                .source
                .as_ref()
                .is_none_or(|it| (&it.repository, &it.key) != (&source.repository, &source.key))
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("its place is “{}”'s", piece.shown_title()),
            ));
        }
        // Two downloads of it at once: the first one's file may be open already.
        if let Some(Metadata { piece, .. }) = &existing
            && piece.has_file(&source.sha256)
            && folder.join(&piece.file).is_file()
        {
            return Ok(piece.clone());
        }
        let Some(read) = existing else {
            let piece = Piece {
                id: id.to_owned(),
                title: title.to_owned(),
                composer: composer.map(str::to_owned),
                kind: found.kind,
                file: format!("score.{}", found.extension),
                imported_at: now(),
                last_played: None,
                hands: None,
                practice: None,
                source: Some(source),
            };
            return self.keep(piece, bytes);
        };
        let mut piece = read.piece.clone();
        // The new file has a name of its own, and the metadata, replaced whole, goes from the one
        // to the other: a crash leaves the piece with its old file or its new one.
        let file = format!("score-{}.{}", id_of(&source.sha256), found.extension);
        config::write_private(&folder, &file, bytes)?;
        // Hands were given to the parts of a kind of file: a MIDI's tracks are not staves.
        let other_kind = piece.kind != found.kind;
        if other_kind {
            piece.hands = None;
        }
        let old = std::mem::replace(&mut piece.file, file);
        piece.title = title.to_owned();
        piece.composer = composer.map(str::to_owned);
        piece.kind = found.kind;
        piece.source = Some(source);
        if let Err(error) = read.write_over(&folder, &piece) {
            // The piece stays as it was, and nothing names the new file.
            if old != piece.file {
                fs::remove_file(folder.join(&piece.file)).ok();
            }
            return Err(error);
        }
        if other_kind && let Some(given) = given().get_mut(&folder) {
            given.hands = None;
        }
        if old != piece.file {
            // Best effort: nothing names it any more.
            fs::remove_file(folder.join(old)).ok();
        }
        Ok(piece)
    }

    /// Keeps what a repository's list says of a piece now, its file staying as it is: `source` but
    /// for its sum, which is the file's. A piece that is no longer the repository's stays as it is.
    pub fn describe(
        &self,
        id: &str,
        title: &str,
        composer: Option<&str>,
        source: Source,
    ) -> io::Result<()> {
        self.change(id, |piece| {
            let Some(kept) = &piece.source else { return };
            if (&kept.repository, &kept.key) != (&source.repository, &source.key) {
                return;
            }
            let sha256 = kept.sha256.clone();
            piece.title = title.to_owned();
            piece.composer = composer.map(str::to_owned);
            piece.source = Some(Source { sha256, ..source });
        })
    }

    /// Puts a piece in place whole: written in a folder of its own that the listing skips, then
    /// renamed. The piece as it is kept. In a [`Library::turn`].
    fn keep(&self, piece: Piece, bytes: &[u8]) -> io::Result<Piece> {
        static KEPT: AtomicU64 = AtomicU64::new(0);
        config::private_folder(&self.root)?;
        let folder = self.root.join(&piece.id);
        if read_piece(&folder).is_some() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "another Gamme has just put it there",
            ));
        }
        if fs::symlink_metadata(&folder).is_ok() {
            return take_up(&folder, piece, bytes);
        }
        // Its own, for another Gamme may be keeping the same piece.
        let staging = self.root.join(format!(
            ".import-{}-{}-{}",
            piece.id,
            std::process::id(),
            KEPT.fetch_add(1, Relaxed)
        ));
        let written = config::write_private(&staging, &piece.file, bytes)
            .and_then(|()| write_metadata(&staging, &piece));
        let placed = written.and_then(|()| fs::rename(&staging, &folder));
        match placed {
            Ok(()) => sync(&self.root),
            Err(_) => {
                fs::remove_dir_all(&staging).ok();
            }
        }
        placed.map(|()| piece)
    }

    /// Removes a piece and its file. A piece that is not there is already removed. From then on it is
    /// removed, even if its files cannot all go: [`Library::sweep`] tries again. `then` is called once
    /// it has left, still in the library's turn, for what would bring it back to know before it can;
    /// never when the removal fails.
    pub fn remove_then(&self, id: &str, then: impl FnOnce()) -> io::Result<()> {
        let mut removal = self.removal()?;
        removal.take(&[id])?;
        then();
        removal.done();
        Ok(())
    }

    /// [`Library::remove_then`], with nothing to do then.
    #[cfg(test)]
    pub fn remove(&self, id: &str) -> io::Result<()> {
        self.remove_then(id, || ())
    }

    /// The removal of pieces together, all of them or none. It has the library's turn until it is
    /// over: nothing is removed yet when that turn does not come.
    pub fn removal(&self) -> io::Result<Removal> {
        Ok(Removal {
            turn: Some(self.turn()?),
            root: self.root.clone(),
            aside: Vec::new(),
        })
    }

    /// Puts back the pieces whose removal a crash interrupted before it was sure: whether any was.
    /// One that is there again since stays as it is. For the window's start.
    pub fn put_back(&self) -> bool {
        let interrupted = || {
            let entries = fs::read_dir(&self.root).into_iter().flatten();
            entries.filter_map(Result::ok).filter_map(|entry| {
                let name = entry.file_name();
                let (id, process) = maker(name.to_str()?.strip_prefix(REMOVING)?)?;
                config::is_gone(process).then(|| (self.root.join(id), entry.path()))
            })
        };
        if interrupted().next().is_none() {
            return false;
        }
        // A removal under way has its turn: those seen in ours are of none.
        let Ok(_turn) = self.turn() else {
            return false;
        };
        let mut any = false;
        for (folder, aside) in interrupted().collect::<Vec<_>>() {
            any |= fs::rename(aside, folder).is_ok();
        }
        if any {
            sync(&self.root);
        }
        any
    }

    /// Removes what a crash left of the pieces being kept or removed: old, their process gone
    /// ([`config::is_abandoned`]). Best effort, and what is not sure stays. For the window's start.
    pub fn sweep(&self) {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return;
        };
        for entry in entries.filter_map(Result::ok) {
            let Some(process) = entry.file_name().to_str().and_then(process_of) else {
                continue;
            };
            // Not what a link leads to: the entry itself.
            let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
            if is_folder && config::is_abandoned(&entry, process) {
                fs::remove_dir_all(entry.path()).ok();
            }
        }
    }

    /// Says a piece was played, at `at` seconds since the epoch: the home screen lists it first.
    pub fn mark_played(&self, id: &str, at: u64) -> io::Result<()> {
        self.change(id, |piece| piece.last_played = Some(at))
    }

    /// The hands the player gave the parts of a piece: read from now on ([`Library::piece`],
    /// [`Library::list`]), and written by [`Library::keep_hands`]. It waits for no disk: the
    /// window's to call.
    pub fn give_hands(&self, id: &str, hands: Vec<PartHand>) {
        given().entry(self.root.join(id)).or_default().hands = Some((next_given(), hands));
    }

    /// What the player just chose of a piece's practice, as [`Library::give_hands`] does his hands: written
    /// by [`Library::keep_practice`], over what the disk has then, for what another window chose of the rest
    /// to stay. It is all of `now` where nothing was chosen before.
    pub fn give_practice(&self, id: &str, chosen: Chosen, now: Choice) {
        let mut given = given();
        let practice = &mut given.entry(self.root.join(id)).or_default().practice;
        let mut chose = practice.map_or_else(|| Chose::first(now), |(_, chose)| chose);
        chose.take(chosen);
        *practice = Some((next_given(), chose));
    }

    /// Writes the hands given last to a piece, unless a write before took them already. They are
    /// forgotten once they are on the disk, or cannot be: the disk says then what is kept. Whether
    /// there were any left to write.
    pub fn keep_hands(&self, id: &str) -> io::Result<bool> {
        self.keep_given(
            id,
            |given| &mut given.hands,
            |piece, hands| piece.hands = Some(hands),
        )
    }

    /// Writes the practice given last to a piece, as [`Library::keep_hands`] does the hands.
    pub fn keep_practice(&self, id: &str) -> io::Result<bool> {
        self.keep_given(
            id,
            |given| &mut given.practice,
            |piece, chose| piece.practice = Some(chose.over(piece.practice)),
        )
    }

    /// Writes one of the things given to a piece, `of` them all, where `put` says.
    fn keep_given<T: Clone>(
        &self,
        id: &str,
        of: fn(&mut Given) -> &mut Option<(u64, T)>,
        put: fn(&mut Piece, T),
    ) -> io::Result<bool> {
        let folder = self.root.join(id);
        let look = || given().get_mut(&folder).and_then(|given| of(given).clone());
        let mut written = look();
        if written.is_none() {
            return Ok(false);
        }
        let kept = self.change(id, |piece| {
            // Read again in the write's turn: an earlier choice never lands after a later one.
            written = look();
            if let Some((_, written)) = &written {
                put(piece, written.clone());
            }
        });
        if let Some(given) = given().get_mut(&folder) {
            let given = of(given);
            // Another given meanwhile, the same even, is written by its own call.
            if given.as_ref().map(|given| given.0) == written.as_ref().map(|written| written.0) {
                *given = None;
            }
        }
        kept.map(|()| written.is_some())
    }

    /// [`Library::give_hands`] then [`Library::keep_hands`].
    #[cfg(test)]
    pub fn set_hands(&self, id: &str, hands: &[PartHand]) -> io::Result<()> {
        self.give_hands(id, hands.to_vec());
        self.keep_hands(id).map(|_| ())
    }

    /// [`Library::give_practice`], of all of `choice`.
    #[cfg(test)]
    pub fn give_whole_practice(&self, id: &str, choice: Choice) {
        for chosen in [
            Chosen::Playing(choice.playing),
            Chosen::Wait(choice.wait),
            Chosen::Speed(choice.speed),
        ] {
            self.give_practice(id, chosen, choice);
        }
    }

    /// [`Library::give_whole_practice`] then [`Library::keep_practice`].
    #[cfg(test)]
    pub fn set_practice(&self, id: &str, choice: Choice) -> io::Result<()> {
        self.give_whole_practice(id, choice);
        self.keep_practice(id).map(|_| ())
    }

    /// A piece's metadata as it is now; none when it is not there.
    pub fn piece(&self, id: &str) -> Option<Piece> {
        is_id(id).then(|| read_now(&self.root.join(id)))?
    }

    /// The score's file of a piece.
    pub fn file(&self, piece: &Piece) -> PathBuf {
        self.root.join(&piece.id).join(&piece.file)
    }

    /// Reads a piece's metadata, changes it and writes it again. One change at a time:
    /// two at once (the hands and the practice kept off the main thread, a piece marked played)
    /// would each write what it read, and the one written last lose the other's. `NotFound` for a
    /// piece that is not there, [`Damaged`] for one whose metadata is no piece's any more.
    fn change(&self, id: &str, change: impl FnOnce(&mut Piece)) -> io::Result<()> {
        check_id(id)?;
        let _turn = self.turn()?;
        let folder = self.root.join(id);
        let read = read_metadata(&folder)?;
        let mut piece = read.piece.clone();
        change(&mut piece);
        read.write_over(&folder, &piece)
    }

    /// The turn of one change of the library: in this process ([`CHANGES`]), then among all the
    /// Gammes open, by a lock on the folder, which goes with the process that has it. A change lasts
    /// milliseconds: one that is still not over after [`OTHERS`] is of a Gamme that hangs, and
    /// `TimedOut` says so, for each would undo the other's. Where there is no such lock (no folder
    /// yet, a file system that has none), the change is made all the same.
    fn turn(&self) -> io::Result<Turn> {
        let here = CHANGES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Ok((here, self.held(&self.root)?))
    }

    /// `folder`, locked against the other Gammes: the library's, for its turn, or that of what goes
    /// with it (`repositories.rs`).
    pub fn held(&self, folder: &Path) -> io::Result<Option<fs::File>> {
        config::held(folder, self.wait)
    }
}

/// What [`Library::turn`] gives: the turn lasts as long as it is kept.
type Turn = (MutexGuard<'static, ()>, Option<fs::File>);

/// Pieces being removed ([`Library::removal`]). Each takes a name the listing skips first: a crash,
/// or a change made at the same time, leaves no half piece. They are removed once it is
/// [`done`](Removal::done), and are all back in their place if it is dropped before, or at the next
/// start after a crash ([`Library::put_back`]).
pub struct Removal {
    turn: Option<Turn>,
    root: PathBuf,
    /// The folder of each piece taken, and the one it is in meanwhile.
    aside: Vec<(PathBuf, PathBuf)>,
}

impl Removal {
    /// Takes these pieces out of the library. One that is not there is already removed.
    pub fn take(&mut self, ids: &[impl AsRef<str>]) -> io::Result<()> {
        static COUNT: AtomicU64 = AtomicU64::new(0);
        for id in ids {
            let id = id.as_ref();
            check_id(id)?;
            let folder = self.root.join(id);
            let aside = self.root.join(format!(
                "{REMOVING}{id}-{}-{}",
                std::process::id(),
                COUNT.fetch_add(1, Relaxed)
            ));
            match fs::rename(&folder, &aside) {
                Ok(()) => self.aside.push((folder, aside)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    given().remove(&folder);
                }
                Err(error) => return Err(error),
            }
        }
        // On the disk before what goes with them does, their progress say.
        if !self.aside.is_empty() {
            sync(&self.root);
        }
        Ok(())
    }

    /// The pieces taken are removed for good.
    pub fn done(mut self) {
        let aside = std::mem::take(&mut self.aside);
        for (folder, _) in &aside {
            // Not for the piece that may be imported there next.
            given().remove(folder);
        }
        // From here on they do not come back.
        let mut removed = Vec::new();
        for (_, aside) in aside {
            let name = aside.file_name().unwrap_or_default().to_string_lossy();
            let gone = self.root.join(name.replacen(REMOVING, REMOVED, 1));
            match fs::rename(&aside, &gone) {
                Ok(()) => removed.push(gone),
                Err(error) => eprintln!("gamme: {} is left behind: {error}", aside.display()),
            }
        }
        if !removed.is_empty() {
            sync(&self.root);
        }
        // No one else looks at what is left to do, however long it takes.
        drop(self.turn.take());
        for folder in removed {
            if let Err(error) = fs::remove_dir_all(&folder) {
                eprintln!("gamme: {} is left behind: {error}", folder.display());
            }
        }
    }
}

impl Drop for Removal {
    fn drop(&mut self) {
        if self.aside.is_empty() {
            return;
        }
        for (folder, aside) in self.aside.drain(..) {
            // One that is there since is not written over: a folder takes the place of an empty one only.
            if let Err(error) = fs::rename(&aside, &folder) {
                eprintln!("gamme: {} is not put back: {error}", aside.display());
            }
        }
        sync(&self.root);
    }
}

impl Piece {
    /// Its title as it can be shown: an older Gamme kept it with what hides or reorders a text. One
    /// that has nothing to show is left for what it is.
    pub fn shown_title(&self) -> String {
        let title = piece_file::shown(&self.title);
        match title.is_empty() {
            true => self.title.clone(),
            false => title,
        }
    }

    /// Whether its file has this sum. An imported piece keeps it as its id only.
    pub fn has_file(&self, sum: &str) -> bool {
        match &self.source {
            Some(source) => source.sha256 == sum,
            None => self.id == id_of(sum),
        }
    }
}

fn check_id(id: &str) -> io::Result<()> {
    if is_id(id) {
        return Ok(());
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidInput,
        format!("{id:?} is not a piece's id"),
    ))
}

/// The longest a change waits for those of another Gamme: as a piece's progress does.
const OTHERS: Duration = Duration::from_secs(5);

/// What a piece's folder is named by while its removal can still be undone.
const REMOVING: &str = ".removing-";

/// The same, once it cannot.
const REMOVED: &str = ".removed-";

/// The process that made the folder `name`, as [`Library::keep`] and [`Removal::done`] name
/// theirs: `.import-<id>-<process>-<count>`, `.removed-<id>-<process>-<count>`.
fn process_of(name: &str) -> Option<u32> {
    let kinds = [".import-", REMOVED];
    let rest = kinds.iter().find_map(|kind| name.strip_prefix(kind))?;
    maker(rest).map(|(_, process)| process)
}

/// The piece and the process of `<id>-<process>-<count>`.
fn maker(rest: &str) -> Option<(&str, u32)> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let mut parts = rest.split('-');
    match (parts.next(), parts.next(), parts.next(), parts.next()) {
        (Some(id), Some(process), Some(count), None)
            if is_id(id) && digits(process) && digits(count) =>
        {
            Some((id, process.parse().ok()?))
        }
        _ => None,
    }
}

/// A 24-digit hex id: nothing that could leave the library's folder.
pub(crate) fn is_id(id: &str) -> bool {
    id.len() == 24 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Whether `file` is the name of a file, and no path that would lead out of the piece's folder.
fn is_plain_name(file: &str) -> bool {
    let mut parts = Path::new(file).components();
    matches!(
        (parts.next(), parts.next()),
        (Some(std::path::Component::Normal(name)), None) if name == file
    )
}

/// A piece's metadata as its file has it.
struct Metadata {
    piece: Piece,
    /// The whole file, with what this version does not know, but for what could not be read.
    file: Map<String, Value>,
    /// The file as it came, when something in it could not be read.
    unread: Option<Vec<u8>>,
}

impl Metadata {
    /// Writes what `piece` changes of it over the file in `folder`, kept beside first if something in
    /// it could not be read.
    fn write_over(self, folder: &Path, piece: &Piece) -> io::Result<()> {
        let mut file = self.file;
        overlay(&mut file, &object(&self.piece)?, &object(piece)?);
        if let Some(unread) = self.unread {
            put_aside(folder, METADATA, &unread)?;
        }
        write_metadata(folder, &file)
    }
}

/// Why a piece whose metadata is there is no piece.
#[derive(Debug)]
pub struct Damaged {
    why: String,
    /// What the player chose for the piece, of [`CHOSEN`], that could not be read there: the rest is
    /// the piece's again once it is added again. From a text that is not JSON, it may be that he
    /// never chose it.
    pub lost: Vec<&'static str>,
}

impl fmt::Display for Damaged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "not a piece's metadata: {}", self.why)
    }
}

impl std::error::Error for Damaged {}

/// The metadata in `folder`: `NotFound` when there is none, [`Damaged`] when it is no piece's.
fn read_metadata(folder: &Path) -> io::Result<Metadata> {
    let bytes = fs::read(folder.join(METADATA)).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => {
            io::Error::new(io::ErrorKind::NotFound, "no such piece")
        }
        _ => error,
    })?;
    let read = || {
        let mut file: Map<String, Value> =
            serde_json::from_slice(&bytes).map_err(|error| error.to_string())?;
        let whole = file.len();
        leave_out_unread(&mut file);
        let piece: Piece = serde_json::from_value(Value::Object(file.clone()))
            .map_err(|error| error.to_string())?;
        if !is_of(folder, &piece.id) || !is_plain_name(&piece.file) {
            return Err("it says another piece or no file".to_owned());
        }
        Ok((piece, file.len() < whole, file))
    };
    match read() {
        Ok((piece, lossy, file)) => Ok(Metadata {
            piece,
            file,
            unread: lossy.then_some(bytes),
        }),
        Err(why) => {
            let (_, lost) = rescue(folder, &bytes);
            let damaged = Damaged { why, lost };
            Err(io::Error::new(io::ErrorKind::InvalidData, damaged))
        }
    }
}

/// Whether `id` is the piece's of `folder`.
fn is_of(folder: &Path, id: &str) -> bool {
    folder.file_name().is_some_and(|name| name == id)
}

/// Takes out of a metadata what a piece does without and that cannot be read.
fn leave_out_unread(file: &mut Map<String, Value>) {
    fn check<T: DeserializeOwned>(file: &mut Map<String, Value>, key: &str) {
        if file
            .get(key)
            .is_some_and(|value| Option::<T>::deserialize(value).is_err())
        {
            file.remove(key);
        }
    }
    check::<String>(file, "composer");
    check::<u64>(file, "last_played");
    check::<Vec<PartHand>>(file, "hands");
    check::<Choice>(file, "practice");
}

/// What the player made of a piece, as its metadata says it.
const CHOSEN: [&str; 2] = ["hands", "practice"];

/// What can still be read of a metadata that is no piece's any more, and what cannot of what the
/// player chose ([`Damaged::lost`]). From a text that is not JSON, what he made of the piece only.
fn rescue(folder: &Path, bytes: &[u8]) -> (Map<String, Value>, Vec<&'static str>) {
    if let Ok(mut file) = serde_json::from_slice::<Map<String, Value>>(bytes) {
        // Another piece's: nothing in it is this one's.
        let other = file.get("id").and_then(Value::as_str);
        if other.is_some_and(|id| !is_of(folder, id)) {
            return (Map::new(), CHOSEN.to_vec());
        }
        let mut lost = CHOSEN.to_vec();
        lost.retain(|key| file.contains_key(*key));
        leave_out_unread(&mut file);
        lost.retain(|key| !file.contains_key(*key));
        return (file, lost);
    }
    let text = String::from_utf8_lossy(bytes);
    let mut file = Map::new();
    for key in ["kind", "last_played"].into_iter().chain(CHOSEN) {
        let quoted = format!("\"{key}\"");
        let mut values = text.match_indices(&quoted).filter_map(|(at, _)| {
            let after = text[at + quoted.len()..].trim_start();
            after.strip_prefix(':')
        });
        // Written twice, neither is sure.
        if let (Some(value), None) = (values.next(), values.next())
            && let Some(Ok(value)) = serde_json::Deserializer::from_str(value)
                .into_iter::<Value>()
                .next()
        {
            file.insert(key.to_owned(), value);
        }
    }
    leave_out_unread(&mut file);
    let mut lost = CHOSEN.to_vec();
    lost.retain(|key| !file.contains_key(*key));
    (file, lost)
}

/// Puts a piece in the folder that is there under its name with no piece in it: its metadata is
/// damaged, or a crash or the player left something there. What the player made of the piece comes
/// back from it ([`rescue`]), its metadata stays beside, and so does all else but the score. The
/// metadata comes last: a crash leaves the folder as it was, or the piece.
fn take_up(folder: &Path, mut piece: Piece, bytes: &[u8]) -> io::Result<Piece> {
    fn read<T: DeserializeOwned>(file: &Map<String, Value>, key: &str) -> Option<T> {
        Option::<T>::deserialize(file.get(key)?).ok()?
    }
    config::write_private(folder, &piece.file, bytes)?;
    let path = folder.join(METADATA);
    let mut file = match fs::read(&path) {
        Ok(old) => {
            put_aside(folder, METADATA, &old)?;
            rescue(folder, &old).0
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Map::new(),
        // What it says is not known: it goes aside itself.
        Err(_) => {
            fs::rename(&path, folder.join(free_aside(folder, METADATA)))?;
            Map::new()
        }
    };
    // Hands were given to the parts of a kind of file, as in [`Library::place`].
    if read::<Kind>(&file, "kind").is_some_and(|kind| kind != piece.kind) {
        file.remove("hands");
    }
    piece.hands = read(&file, "hands");
    piece.practice = read(&file, "practice");
    piece.last_played = read(&file, "last_played");
    // The new file's, never the old one's.
    file.remove("source");
    let mut now = object(&piece)?;
    // These stay as they were written, with what this version does not know of them.
    for key in CHOSEN {
        if file.contains_key(key) {
            now.remove(key);
        }
    }
    overlay(&mut file, &Map::new(), &now);
    write_metadata(folder, &file)?;
    Ok(piece)
}

/// A piece as the object its metadata is.
fn object(piece: &Piece) -> io::Result<Map<String, Value>> {
    match serde_json::to_value(piece) {
        Ok(Value::Object(piece)) => Ok(piece),
        Ok(_) => Err(io::Error::other("a piece is an object")),
        Err(error) => Err(io::Error::other(error)),
    }
}

/// Puts in `file` what changed from `was` to `now`, key by key, in the objects it holds too. The rest
/// stays as it is: what is not known here, and what is known but was read as something near.
fn overlay(file: &mut Map<String, Value>, was: &Map<String, Value>, now: &Map<String, Value>) {
    for key in was.keys().filter(|key| !now.contains_key(*key)) {
        file.remove(key);
    }
    for (key, value) in now {
        let before = was.get(key);
        if before == Some(value) {
            continue;
        }
        if let Value::Object(value) = value
            && let Some(Value::Object(kept)) = file.get_mut(key)
        {
            let none = Map::new();
            overlay(
                kept,
                before.and_then(Value::as_object).unwrap_or(&none),
                value,
            );
        } else {
            file.insert(key.clone(), value.clone());
        }
    }
}

/// What the copies of the file `name` put aside are named by, before the time.
pub(crate) fn unreadable(name: &str) -> String {
    format!("{name}.unreadable-")
}

/// Keeps what the file `name` of `folder` holds beside it, unless a copy of it is there already: a
/// save that fails after this one, however often it is asked for again, leaves no second one. For a
/// piece's metadata, and its progress (`progress.rs`).
pub(crate) fn put_aside(folder: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let copies = unreadable(name);
    let same = |entry: fs::DirEntry| {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        name.starts_with(&copies)
            // One a crash left before it had its name goes in time ([`config::write_private`]).
            && config::writer_of(&name).is_none()
            && entry.file_type().is_ok_and(|kind| kind.is_file())
            && entry
                .metadata()
                .is_ok_and(|about| about.len() == bytes.len() as u64)
            && fs::read(entry.path()).is_ok_and(|kept| kept == bytes)
    };
    if fs::read_dir(folder)?.filter_map(Result::ok).any(same) {
        return Ok(());
    }
    config::write_private(folder, &free_aside(folder, name), bytes)
}

/// The name for a copy of the file `name` put aside now in `folder`: one nothing there has.
fn free_aside(folder: &Path, name: &str) -> String {
    let first = format!("{}{}", unreadable(name), now());
    let mut aside = first.clone();
    let mut copy = 1;
    while fs::symlink_metadata(folder.join(&aside)).is_ok() {
        copy += 1;
        aside = format!("{first}-{copy}");
    }
    aside
}

fn read_piece(folder: &Path) -> Option<Piece> {
    match read_metadata(folder) {
        Ok(read) => Some(read.piece),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => {
            eprintln!("gamme: {} is not read: {error}", folder.display());
            None
        }
    }
}

/// [`read_piece`], with what was given and not written yet. It is looked at first: gone from there,
/// it is on the disk, which is read after.
fn read_now(folder: &Path) -> Option<Piece> {
    with_given(folder, read_piece)
}

/// What `read` finds in `folder`, with what was given to that piece.
fn with_given(folder: &Path, read: fn(&Path) -> Option<Piece>) -> Option<Piece> {
    let given = given().get(folder).cloned().unwrap_or_default();
    let mut piece = read(folder)?;
    piece.hands = given.hands.map(|(_, hands)| hands).or(piece.hands);
    if let Some((_, chose)) = given.practice {
        piece.practice = Some(chose.over(piece.practice));
    }
    Some(piece)
}

/// Tells a piece's metadata from the one that takes its place: each write makes a file of its own
/// ([`write_metadata`]), in any Gamme.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    file: u64,
    modified: (i64, i64),
    changed: (i64, i64),
    bytes: u64,
}

impl Version {
    /// That of the metadata in `folder`, none when there is none to see.
    fn of(folder: &Path) -> Option<Self> {
        let about = fs::metadata(folder.join(METADATA)).ok()?;
        Some(Self {
            file: about.ino(),
            modified: (about.mtime(), about.mtime_nsec()),
            changed: (about.ctime(), about.ctime_nsec()),
            bytes: about.len(),
        })
    }
}

#[cfg(test)]
thread_local! {
    /// How many metadata this thread read to list pieces.
    pub static LISTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// [`read_piece`], or what it gave the last time while the metadata is still that file: reading them all
/// again for each piece downloaded was long. For a list only: what is changed is always read.
fn read_listed(folder: &Path) -> Option<Piece> {
    // Before the metadata: one written in between is read again the next time.
    let version = Version::of(folder);
    let kept = listed().get(folder).cloned();
    if let Some((of, piece)) = kept
        && Some(of) == version
    {
        return Some(piece);
    }
    #[cfg(test)]
    LISTED.set(LISTED.get() + 1);
    let piece = read_piece(folder)?;
    if let Some(version) = version {
        listed().insert(folder.to_owned(), (version, piece.clone()));
    }
    Some(piece)
}

/// The metadata read last, by the piece's folder. Held for a moment only, never while the disk is read
/// or written.
fn listed() -> MutexGuard<'static, HashMap<PathBuf, (Version, Piece)>> {
    static LISTED: LazyLock<Mutex<HashMap<PathBuf, (Version, Piece)>>> =
        LazyLock::new(Mutex::default);
    LISTED
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// What the player chose for a piece and is not written yet, each with its number ([`next_given`]).
#[derive(Clone, Debug, Default)]
struct Given {
    hands: Option<(u64, Vec<PartHand>)>,
    practice: Option<(u64, Chose)>,
}

/// What he chose of a piece's practice and is not written yet.
#[derive(Clone, Copy, Debug)]
struct Chose {
    playing: Option<Playing>,
    wait: Option<bool>,
    speed: Option<u32>,
    /// All of it, for a piece nothing was chosen for before.
    first: Choice,
}

impl Chose {
    fn first(first: Choice) -> Self {
        Self {
            playing: None,
            wait: None,
            speed: None,
            first,
        }
    }

    fn take(&mut self, chosen: Chosen) {
        match chosen {
            Chosen::Playing(playing) => self.playing = Some(playing),
            Chosen::Wait(wait) => self.wait = Some(wait),
            Chosen::Speed(speed) => self.speed = Some(speed),
        }
    }

    /// The practice `kept`, with what he chose since.
    fn over(self, kept: Option<Choice>) -> Choice {
        let kept = kept.unwrap_or(self.first);
        Choice {
            playing: self.playing.unwrap_or(kept.playing),
            wait: self.wait.unwrap_or(kept.wait),
            speed: self.speed.unwrap_or(kept.speed),
        }
    }
}

/// A number no other choice has: the same one chosen again is another.
fn next_given() -> u64 {
    static GIVEN: AtomicU64 = AtomicU64::new(0);
    GIVEN.fetch_add(1, Relaxed)
}

/// What was given to pieces and is not written yet, by the piece's folder. Held for a moment only,
/// never while the disk is read or written: the window takes it.
fn given() -> MutexGuard<'static, BTreeMap<PathBuf, Given>> {
    static GIVEN: Mutex<BTreeMap<PathBuf, Given>> = Mutex::new(BTreeMap::new());
    GIVEN
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The changes of pieces' metadata take turns ([`Library::change`]).
static CHANGES: Mutex<()> = Mutex::new(());

/// Written aside and renamed, so that a metadata file is never half there. The file aside is
/// this write's own: another write, of another process even, never renames it half written.
fn write_metadata(folder: &Path, metadata: &impl Serialize) -> io::Result<()> {
    static WRITES: AtomicU64 = AtomicU64::new(0);
    let json = serde_json::to_vec_pretty(metadata).map_err(io::Error::other)?;
    let aside = folder.join(format!(
        ".{METADATA}.{}.{}.new",
        std::process::id(),
        WRITES.fetch_add(1, Relaxed)
    ));
    let written = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&aside)?;
        file.write_all(&json)?;
        // On disk before it has its name: never an empty one under it, even after a power cut.
        file.sync_all()?;
        fs::rename(&aside, folder.join(METADATA))
    })();
    match written {
        Ok(()) => {
            // Two writes within one tick of the disk's clock may look the same.
            listed().remove(folder);
            sync(folder);
        }
        Err(_) => {
            fs::remove_file(&aside).ok();
        }
    }
    written
}

/// Puts a folder's names on disk. Best effort: some file systems do not take it.
fn sync(folder: &Path) {
    if let Ok(folder) = fs::File::open(folder) {
        folder.sync_all().ok();
    }
}

/// The file's name without its extension: the title of a score that names none.
fn stem(name: &str) -> String {
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    let stem = piece_file::shown(&stem.replace(['_', '-'], " "));
    if stem.is_empty() {
        piece_file::shown(name)
    } else {
        stem
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> (tempfile::TempDir, Library) {
        let home = tempfile::tempdir().unwrap();
        let library = Library::at(home.path().join("data/gamme/library"));
        (home, library)
    }

    #[test]
    fn a_title_made_of_a_files_name_hides_and_reorders_nothing() {
        assert_eq!(stem("Little_\u{202e}Song\u{200b}.mid"), "Little Song");
        assert_eq!(stem("\u{202e}.mid"), ".mid");
    }

    /// The fixtures are written by hand and free to use: `tests/fixtures/`.
    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    #[test]
    fn nothing_is_listed_before_a_piece_is_imported() {
        let (_home, library) = library();
        assert_eq!(library.list(), Vec::new());
    }

    #[test]
    fn one_file_of_each_kind_is_imported_and_listed_again_by_a_new_library() {
        let (home, library) = library();
        let wanted = [
            (
                "little-song.musicxml",
                Kind::MusicXml,
                "Little Song",
                Some("A. Writer"),
            ),
            (
                "little-song.mxl",
                Kind::MusicXml,
                "Little Song",
                Some("A. Writer"),
            ),
            (
                "short-dance.mei",
                Kind::Mei,
                "Short Dance",
                Some("C. Maker"),
            ),
            ("a-tune.mid", Kind::Midi, "A tune", None),
        ];
        // The .mxl is the .musicxml compressed, so it is the same piece but another file.
        for (file, kind, title, composer) in wanted {
            let piece = library
                .import(&fixture(file))
                .unwrap_or_else(|error| panic!("{file}: {error}"));
            assert_eq!(piece.kind, kind, "{file}");
            assert_eq!(piece.title, title, "{file}");
            assert_eq!(piece.composer.as_deref(), composer, "{file}");
            assert_eq!(piece.last_played, None);
            assert!(library.root.join(&piece.id).join(&piece.file).is_file());
        }
        // A restart: a library opened again on the same folder lists them all.
        let again = Library::at(home.path().join("data/gamme/library")).list();
        assert_eq!(again.len(), 4);
        let mut kinds: Vec<_> = again.iter().map(|p| p.kind.label()).collect();
        kinds.sort_unstable();
        assert_eq!(kinds, ["MEI", "MIDI", "MusicXML", "MusicXML"]);
    }

    #[test]
    fn the_file_is_copied_as_it_came() {
        let (_home, library) = library();
        let piece = library.import(&fixture("a-tune.mid")).unwrap();
        let kept = fs::read(library.root.join(&piece.id).join(&piece.file)).unwrap();
        assert_eq!(kept, fs::read(fixture("a-tune.mid")).unwrap());
        assert_eq!(piece.file, "score.mid");
    }

    #[test]
    fn a_broken_file_is_refused_with_a_sentence_that_says_why() {
        let (_home, library) = library();
        let error = library.import(&fixture("broken.mid")).unwrap_err();
        assert_eq!(
            error.to_string(),
            "“broken.mid” is not a MIDI file: it does not start with a MIDI header."
        );
        let error = library.import(&fixture("broken.musicxml")).unwrap_err();
        let sentence = error.to_string();
        assert!(
            sentence.starts_with("“broken.musicxml” is not well-formed XML (")
                && sentence.ends_with(")."),
            "{sentence}"
        );
        assert_eq!(library.list(), Vec::new());
        // Nothing was left behind in the folder either.
        let left: Vec<_> = fs::read_dir(&library.root)
            .map(|entries| entries.filter_map(Result::ok).collect())
            .unwrap_or_default();
        assert!(left.is_empty(), "{left:?}");
    }

    #[test]
    fn a_file_that_is_missing_or_a_folder_is_refused() {
        let (home, library) = library();
        let error = library.import(&home.path().join("gone.mid")).unwrap_err();
        assert_eq!(error.to_string(), "“gone.mid” does not exist.");
        let error = library.import(home.path()).unwrap_err();
        assert!(error.to_string().contains("is a folder"), "{error}");
    }

    #[test]
    fn a_named_pipe_is_refused_at_once() {
        use std::os::unix::ffi::OsStrExt as _;
        let (home, library) = library();
        let pipe = home.path().join("tune.mid");
        let path = std::ffi::CString::new(pipe.as_os_str().as_bytes()).unwrap();
        // SAFETY: `path` is a C string that lives through the call.
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        let (said, answers) = std::sync::mpsc::channel();
        let asked = pipe.clone();
        let asking = std::thread::spawn(move || {
            said.send(library.import(&asked).map(|_| ())).ok();
            said.send(open_score(&asked).map(|_| ())).ok();
        });
        let wait = std::time::Duration::from_secs(10);
        let answers = [answers.recv_timeout(wait), answers.recv_timeout(wait)];
        // What still waits for the other end of the pipe gets it.
        for _ in 0..2 {
            let end = fs::OpenOptions::new()
                .write(true)
                .custom_flags(libc::O_NONBLOCK)
                .open(&pipe);
            drop(end);
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        asking.join().unwrap();
        for answer in answers {
            let why = answer.expect("it waits for the pipe").unwrap_err();
            assert_eq!(why.to_string(), "“tune.mid” is not a file.");
        }
    }

    #[test]
    fn a_piece_is_not_removed_while_another_gamme_changes_one() {
        let (_home, library) = library();
        let id = library.import(&fixture("a-tune.mid")).unwrap().id;
        // As another process would: this lock is not the one of the library's own handle.
        let other = fs::File::open(&library.root).unwrap();
        other.lock().unwrap();
        std::thread::scope(|scope| {
            let removing = scope.spawn(|| library.remove(&id));
            std::thread::sleep(std::time::Duration::from_millis(200));
            let there = library.piece(&id).is_some();
            other.unlock().unwrap();
            assert!(there, "it did not wait for its turn");
            removing.join().unwrap().unwrap();
        });
        assert_eq!(library.piece(&id), None);
    }

    #[test]
    fn a_file_downloaded_just_before_its_import_has_its_turn_is_not_there_twice() {
        let (home, library) = library();
        let file = fixture("a-tune.mid");
        let bytes = fs::read(&file).unwrap();
        let (found, score) = piece_file::read_imported("a-tune.mid", &bytes).unwrap();
        let source = Source {
            repository: id_of(&sum(b"a repository")),
            repository_name: "Example Études".into(),
            key: "tune".into(),
            level: None,
            origin: "Written for this list".into(),
            licence: "CC0 1.0".into(),
            credit: None,
            sha256: sum(&bytes),
        };
        // Made elsewhere, for it to come in one go while the import waits.
        let apart = Library::at(home.path().join("apart"));
        let id = id_of(&sum(b"a piece"));
        let removed = || false;
        let piece = apart.place(
            Spot::At(&id, &removed),
            "A tune",
            None,
            source,
            &found,
            &score,
        );
        let piece = piece.unwrap();
        config::private_folder(&library.root).unwrap();
        let other = fs::File::open(&library.root).unwrap();
        other.lock().unwrap();
        let imported = std::thread::scope(|scope| {
            let importing = scope.spawn(|| library.import(&file));
            std::thread::sleep(Duration::from_millis(200));
            fs::rename(apart.root.join(&id), library.root.join(&id)).unwrap();
            other.unlock().unwrap();
            importing.join().unwrap()
        });
        assert_eq!(library.list(), [piece], "it is there twice");
        assert_eq!(
            imported.unwrap_err().to_string(),
            "“a-tune.mid” is already in the library, as “A tune”."
        );
    }

    /// The disk takes nothing any more in the middle of a removal: what cannot be put back then is at
    /// the next start, however old the piece is.
    #[test]
    fn a_piece_that_could_not_be_put_back_is_at_the_next_start() {
        let (_home, library) = library();
        let piece = library.import(&fixture("a-tune.mid")).unwrap();
        let old = SystemTime::now() - Duration::from_secs(48 * 60 * 60);
        let folder = fs::File::open(library.root.join(&piece.id)).unwrap();
        folder.set_modified(old).unwrap();
        let mut removal = library.removal().unwrap();
        removal.take(&[&piece.id]).unwrap();
        allow(&library.root, 0o500);
        drop(removal);
        allow(&library.root, 0o700);
        assert_eq!(library.list(), [], "it could not be put back");

        // This process ends: its folder is a dead one's.
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        ended.wait().unwrap();
        let entry = fs::read_dir(&library.root).unwrap().next().unwrap();
        let aside = entry.unwrap().path();
        let (here, ended) = (std::process::id(), ended.id());
        let name = name_of(&aside).replace(&format!("-{here}-"), &format!("-{ended}-"));
        fs::rename(&aside, library.root.join(name)).unwrap();

        library.sweep();
        let back = library.put_back();
        assert_eq!(library.list(), [piece], "the piece is back");
        assert!(back);
    }

    /// Made without its turn, a change could undo the other Gamme's.
    #[test]
    fn a_change_is_not_made_while_another_gamme_hangs_in_one() {
        let (_home, mut library) = library();
        library.wait = Duration::from_millis(100);
        let id = library.import(&fixture("a-tune.mid")).unwrap().id;
        let before = metadata(&library, &id);
        let other = fs::File::open(&library.root).unwrap();
        other.lock().unwrap();
        let error = library.mark_played(&id, 1_000).map_err(|e| e.kind());
        assert_eq!(error, Err(io::ErrorKind::TimedOut));
        assert_eq!(metadata(&library, &id), before);
        other.unlock().unwrap();
        library.mark_played(&id, 1_000).unwrap();
        assert_eq!(library.piece(&id).unwrap().last_played, Some(1_000));
    }

    /// The write that fails forgets what it had to write, not the same chosen again since.
    #[test]
    fn a_choice_made_again_while_its_write_fails_is_still_to_be_written() {
        let (_home, mut library) = library();
        library.wait = Duration::from_millis(500);
        let id = library.import(&fixture("a-tune.mid")).unwrap().id;
        let other = fs::File::open(&library.root).unwrap();
        other.lock().unwrap();
        library.give_whole_practice(&id, CHOICE);
        std::thread::scope(|scope| {
            let failing = scope.spawn(|| library.keep_practice(&id));
            std::thread::sleep(Duration::from_millis(100));
            library.give_whole_practice(&id, CHOICE);
            assert!(failing.join().unwrap().is_err());
        });
        other.unlock().unwrap();
        assert!(library.keep_practice(&id).unwrap());
        assert!(metadata(&library, &id).contains("practice"));
    }

    /// Two windows on one piece: each writes what was chosen in it, and nothing of what it was opened with.
    #[test]
    fn a_choice_leaves_what_another_window_chose_since() {
        use crate::practice::Playing::{Both, Right};
        let (_home, library) = library();
        let id = library.import(&fixture("a-tune.mid")).unwrap().id;
        let here = Choice {
            playing: Right,
            wait: false,
            speed: 50,
        };
        library.set_practice(&id, here).unwrap();
        // The other window writes the file: this one hears nothing of it.
        let there = Choice {
            playing: Both,
            wait: true,
            ..here
        };
        library.set_practice(&id, there).unwrap();
        library.give_practice(&id, Chosen::Speed(75), Choice { speed: 75, ..here });
        let both = Choice { speed: 75, ..there };
        // Read before it is written, and after.
        assert_eq!(library.piece(&id).unwrap().practice, Some(both));
        assert!(library.keep_practice(&id).unwrap());
        assert_eq!(library.piece(&id).unwrap().practice, Some(both));
    }

    /// Several choices made before the first is written are all of them written.
    #[test]
    fn choices_made_in_a_row_are_written_together_over_a_piece_never_set() {
        let (_home, library) = library();
        let id = library.import(&fixture("a-tune.mid")).unwrap().id;
        let mut now = Choice::FIRST;
        for chosen in [Chosen::Wait(true), Chosen::Speed(100)] {
            now = now.with(chosen);
            library.give_practice(&id, chosen, now);
        }
        library.keep_practice(&id).unwrap();
        let kept = Choice {
            wait: true,
            speed: 100,
            ..Choice::FIRST
        };
        assert_eq!(library.piece(&id).unwrap().practice, Some(kept));
    }

    /// Where a piece came from is the new file's to say.
    #[test]
    fn a_piece_whose_source_is_damaged_is_listed_once_added_again() {
        let (_home, library) = library();
        let with_source = |text: String| text.replacen('{', "{\"source\": \"somewhere\",", 1);
        let (id, _) = damaged(&library, with_source);
        assert_eq!(library.list(), []);
        let again = library.import(&fixture("a-tune.mid")).unwrap();
        assert_eq!(again.practice, Some(CHOICE));
        assert_eq!(library.piece(&id), Some(again));
    }

    const CHOICE: Choice = Choice {
        playing: crate::practice::Playing::Left,
        wait: true,
        speed: 75,
    };

    /// A piece's metadata as it is on the disk.
    fn metadata(library: &Library, id: &str) -> String {
        fs::read_to_string(library.root.join(id).join(METADATA)).unwrap()
    }

    /// What was put aside of a piece's metadata.
    fn asides(library: &Library, id: &str) -> Vec<PathBuf> {
        let entries = fs::read_dir(library.root.join(id)).unwrap();
        entries
            .map(|entry| entry.unwrap().path())
            .filter(|path| name_of(path).starts_with("piece.json.unreadable-"))
            .collect()
    }

    /// A tune with hands, a practice and a last time played, its metadata then as `damage` makes it.
    fn damaged(library: &Library, damage: impl FnOnce(String) -> String) -> (String, String) {
        let id = library.import(&fixture("a-tune.mid")).unwrap().id;
        library.set_hands(&id, &[PartHand::Split]).unwrap();
        library.set_practice(&id, CHOICE).unwrap();
        library.mark_played(&id, 1_000).unwrap();
        let text = damage(metadata(library, &id));
        fs::write(library.root.join(&id).join(METADATA), &text).unwrap();
        (id, text)
    }

    #[test]
    fn a_damaged_piece_added_again_keeps_what_was_chosen_for_it() {
        // Not JSON any more; then JSON, but with no title, and a key of a newer Gamme.
        let broken = |text: String| text.replacen("\"title\"", "\"tit", 1);
        let untitled = |text: String| text.replacen("\"title\"", "\"later\"", 1);
        for damage in [&broken as &dyn Fn(String) -> String, &untitled] {
            let (_home, library) = library();
            let (id, text) = damaged(&library, damage);
            assert_eq!(library.list(), [], "{text}");

            let again = library.import(&fixture("a-tune.mid")).unwrap();
            assert_eq!(again.id, id);
            assert_eq!(again.hands, Some(vec![PartHand::Split]), "{text}");
            assert_eq!(again.practice, Some(CHOICE), "{text}");
            assert_eq!(again.last_played, Some(1_000), "{text}");
            assert_eq!(library.list(), [again]);
            let kept = metadata(&library, &id).contains("\"later\"");
            assert_eq!(kept, text.contains("\"later\""));
            // The file that could not be read is still there.
            let asides = asides(&library, &id);
            assert_eq!(asides.len(), 1, "{asides:?}");
            assert_eq!(fs::read_to_string(&asides[0]).unwrap(), text);
        }
    }

    #[test]
    fn a_metadata_that_cannot_be_opened_is_put_aside_when_its_piece_is_added_again() {
        let (_home, library) = library();
        let (id, text) = damaged(&library, |text| text);
        allow(&library.root.join(&id).join(METADATA), 0o000);
        library.import(&fixture("a-tune.mid")).unwrap();
        assert_eq!(library.list().len(), 1);
        let asides = asides(&library, &id);
        assert_eq!(asides.len(), 1, "{asides:?}");
        allow(&asides[0], 0o600);
        assert_eq!(fs::read_to_string(&asides[0]).unwrap(), text);
    }

    #[test]
    fn a_file_dropped_where_a_piece_goes_stays() {
        let (_home, library) = library();
        let id = library.import(&fixture("a-tune.mid")).unwrap().id;
        library.remove(&id).unwrap();
        let notes = library.root.join(&id).join("notes.txt");
        fs::create_dir_all(library.root.join(&id)).unwrap();
        fs::write(&notes, "mine").unwrap();
        let again = library.import(&fixture("a-tune.mid")).unwrap();
        assert_eq!(library.list(), [again]);
        assert_eq!(fs::read_to_string(&notes).unwrap(), "mine");
    }

    /// Hands this version cannot read cost the hands only, and are kept aside from the next change.
    #[test]
    fn a_piece_is_not_lost_for_the_hands_that_cannot_be_read() {
        let (_home, library) = library();
        let (id, text) = damaged(&library, |text| text.replacen("\"split\"", "\"feet\"", 1));
        assert!(text.contains("feet"), "{text}");
        let piece = library.piece(&id).expect("it is still listed");
        assert_eq!((piece.hands, piece.practice), (None, Some(CHOICE)));

        library.mark_played(&id, 2_000).unwrap();
        // As an older Gamme reads it: whole, or not at all.
        let read: Piece = serde_json::from_str(&metadata(&library, &id)).unwrap();
        assert_eq!((read.hands, read.last_played), (None, Some(2_000)));
        let first = asides(&library, &id);
        assert_eq!(first.len(), 1, "{first:?}");
        assert_eq!(fs::read_to_string(&first[0]).unwrap(), text);
        library.set_hands(&id, &[PartHand::Left]).unwrap();
        assert_eq!(asides(&library, &id), first, "once");
    }

    /// A save puts the file aside before it writes over it: when that write fails, the file is there
    /// as it was for the next save.
    #[test]
    fn saves_that_fail_on_a_damaged_file_keep_one_copy_of_it() {
        let (_home, library) = library();
        let (id, text) = damaged(&library, |text| text.replacen("\"split\"", "\"feet\"", 1));
        let path = library.root.join(&id).join(METADATA);
        for at in 0..3 {
            fs::write(&path, &text).unwrap();
            library.mark_played(&id, at).unwrap();
        }
        let copies = asides(&library, &id);
        assert_eq!(copies.len(), 1, "{copies:?}");
        assert_eq!(fs::read_to_string(&copies[0]).unwrap(), text);

        // The same for a piece added again, whose file is damaged through and through.
        for _ in 0..3 {
            fs::write(&path, "not json").unwrap();
            library.import(&fixture("a-tune.mid")).unwrap();
        }
        assert_eq!(asides(&library, &id).len(), 2, "one of each");

        // Another damage is another copy.
        fs::write(&path, "not json!").unwrap();
        library.import(&fixture("a-tune.mid")).unwrap();
        assert_eq!(asides(&library, &id).len(), 3);
    }

    #[test]
    fn what_a_newer_gamme_wrote_of_a_piece_stays_when_it_changes() {
        use serde_json::{Value, json};
        let (_home, library) = library();
        let id = library.import(&fixture("a-tune.mid")).unwrap().id;
        library.set_practice(&id, CHOICE).unwrap();
        let mut newer: Value = serde_json::from_str(&metadata(&library, &id)).unwrap();
        newer["favourite"] = true.into();
        newer["marks"] = json!({"1-4": ["slow"]});
        newer["practice"]["playing"] = "feet".into();
        newer["practice"]["speed"] = 60.into();
        newer["practice"]["metronome"] = 60.into();
        let path = library.root.join(&id).join(METADATA);
        fs::write(path, newer.to_string()).unwrap();

        library.mark_played(&id, 1_000).unwrap();
        library.set_hands(&id, &[PartHand::Left]).unwrap();
        let read: Value = serde_json::from_str(&metadata(&library, &id)).unwrap();
        newer["last_played"] = 1_000.into();
        newer["hands"] = json!(["left"]);
        assert_eq!(read, newer);

        // Chosen again, the practice is the player's, and the rest of it stays.
        let choice = Choice {
            playing: crate::practice::Playing::Right,
            wait: false,
            speed: 100,
        };
        library.set_practice(&id, choice).unwrap();
        let read: Value = serde_json::from_str(&metadata(&library, &id)).unwrap();
        newer["practice"] =
            json!({"playing": "right", "wait": false, "speed": 100, "metronome": 60});
        assert_eq!(read, newer);
        assert_eq!(asides(&library, &id), [] as [PathBuf; 0]);
    }

    /// The hands and the wait an older Gamme kept are read at half speed; its file is not touched before he
    /// chooses, and then gains the speed alone.
    #[test]
    fn a_piece_kept_before_its_speed_was_loses_nothing() {
        use serde_json::{Value, json};
        let (_home, library) = library();
        let id = library.import(&fixture("a-tune.mid")).unwrap().id;
        library.set_hands(&id, &[PartHand::Split]).unwrap();
        let read = || serde_json::from_str::<Value>(&metadata(&library, &id)).unwrap();
        let mut older = read();
        older["practice"] = json!({"playing": "both", "wait": true});
        fs::write(library.root.join(&id).join(METADATA), older.to_string()).unwrap();

        let kept = Choice {
            playing: crate::practice::Playing::Both,
            wait: true,
            speed: 50,
        };
        assert_eq!(library.piece(&id).unwrap().practice, Some(kept));
        assert_eq!(library.list()[0].practice, Some(kept));
        library.mark_played(&id, 1_000).unwrap();
        older["last_played"] = 1_000.into();
        assert_eq!(read(), older);

        library
            .set_practice(&id, Choice { speed: 75, ..kept })
            .unwrap();
        older["practice"]["speed"] = 75.into();
        assert_eq!(read(), older);
        assert_eq!(library.piece(&id).unwrap().practice.unwrap().speed, 75);
        assert_eq!(asides(&library, &id), [] as [PathBuf; 0]);
    }

    #[test]
    fn the_same_file_twice_is_refused_by_naming_the_piece() {
        let (_home, library) = library();
        library.import(&fixture("short-dance.mei")).unwrap();
        let error = library.import(&fixture("short-dance.mei")).unwrap_err();
        assert_eq!(
            error.to_string(),
            "“short-dance.mei” is already in the library, as “Short Dance”."
        );
        assert_eq!(library.list().len(), 1);
    }

    #[test]
    fn a_file_already_there_is_named_as_its_title_is_shown() {
        let (_home, library) = library();
        let piece = library.import(&fixture("short-dance.mei")).unwrap();
        // As an older Gamme kept it.
        let kept = library.root.join(&piece.id).join(METADATA);
        let mut old: Value = serde_json::from_slice(&fs::read(&kept).unwrap()).unwrap();
        old["title"] = "Lit\u{202e}tle\u{2800}Étude\u{200b}".into();
        let old = old.to_string();
        fs::write(&kept, &old).unwrap();
        let error = library.import(&fixture("short-dance.mei")).unwrap_err();
        assert_eq!(
            error.to_string(),
            "“short-dance.mei” is already in the library, as “Little Étude”."
        );
        assert_eq!(fs::read_to_string(&kept).unwrap(), old);
    }

    #[test]
    fn a_piece_with_no_title_takes_its_file_name() {
        let (home, library) = library();
        let untitled = home.path().join("moonlit_walk-2.mid");
        // One note, no track name: the header, then a track of 12 bytes.
        let mut bytes = b"MThd\0\0\0\x06\0\0\0\x01\x01\xE0MTrk\0\0\0\x0C".to_vec();
        bytes.extend([0, 0x90, 60, 64, 0x60, 0x80, 60, 0, 0, 0xFF, 0x2F, 0]);
        fs::write(&untitled, bytes).unwrap();
        let piece = library.import(&untitled).unwrap();
        assert_eq!(piece.title, "moonlit walk 2");
    }

    #[test]
    fn the_last_played_comes_first_then_the_latest_imported() {
        let (_home, library) = library();
        let song = library.import(&fixture("little-song.musicxml")).unwrap();
        let dance = library.import(&fixture("short-dance.mei")).unwrap();
        let tune = library.import(&fixture("a-tune.mid")).unwrap();
        library.mark_played(&dance.id, 2_000).unwrap();
        library.mark_played(&song.id, 1_000).unwrap();
        let order: Vec<_> = library.list().into_iter().map(|p| p.id).collect();
        assert_eq!(order, [dance.id.clone(), song.id.clone(), tune.id.clone()]);
        library.mark_played(&tune.id, 3_000).unwrap();
        let first = library.list().remove(0);
        assert_eq!((first.id, first.last_played), (tune.id, Some(3_000)));
    }

    /// Another Gamme's writes, which this one knows only by the files.
    #[test]
    fn what_another_gamme_writes_of_a_piece_is_listed_and_the_rest_is_not_read_again() {
        let (_home, library) = library();
        let song = library.import(&fixture("little-song.musicxml")).unwrap();
        library.import(&fixture("a-tune.mid")).unwrap();
        library.list();
        let versions = library.versions();
        assert_eq!(versions.len(), 2);
        let folder = library.root.join(&song.id);
        for at in 1_001..1_010 {
            let piece = Piece {
                last_played: Some(at),
                ..song.clone()
            };
            let aside = folder.join("another's");
            fs::write(&aside, serde_json::to_vec_pretty(&piece).unwrap()).unwrap();
            fs::rename(&aside, folder.join(METADATA)).unwrap();
            LISTED.set(0);
            assert_eq!(library.list()[0].last_played, Some(at));
            assert_eq!(LISTED.get(), 1, "pieces read, for one that changed");
        }
        assert_ne!(library.versions(), versions);
        library.remove(&song.id).unwrap();
        assert_eq!(library.list().len(), 1);
        assert!(!listed().contains_key(&folder), "kept for ever");
    }

    #[test]
    fn the_hands_the_player_gave_are_kept_and_read_again() {
        let (home, library) = library();
        let tune = library.import(&fixture("a-tune.mid")).unwrap();
        assert_eq!(tune.hands, None);
        // A piece kept before hands existed reads as one with none.
        let json = fs::read_to_string(library.root.join(&tune.id).join(METADATA)).unwrap();
        assert!(!json.contains("hands"), "{json}");

        let hands = [PartHand::Left, PartHand::Right, PartHand::Split];
        library.set_hands(&tune.id, &hands).unwrap();
        let again = Library::at(home.path().join("data/gamme/library")).list();
        assert_eq!(again[0].hands.as_deref(), Some(&hands[..]));
        assert_eq!(again[0].title, tune.title, "the rest stays");
        assert_eq!(
            library.file(&again[0]),
            library.root.join(&tune.id).join("score.mid")
        );
        assert!(library.set_hands("../keep", &hands).is_err());
    }

    #[test]
    fn hands_given_are_read_before_they_are_written_and_the_last_are_the_ones_kept() {
        use PartHand::{Left, Right, Split};
        let (_home, library) = library();
        let id = library.import(&fixture("a-tune.mid")).unwrap().id;
        let on_disk = || read_piece(&library.root.join(&id)).unwrap().hands;

        library.give_hands(&id, vec![Left]);
        library.give_hands(&id, vec![Split]);
        assert_eq!(on_disk(), None);
        assert_eq!(library.piece(&id).unwrap().hands, Some(vec![Split]));
        assert_eq!(library.list()[0].hands, Some(vec![Split]));
        // Another change of the piece meanwhile takes nothing from them.
        library.mark_played(&id, 1_000).unwrap();
        assert_eq!(library.piece(&id).unwrap().hands, Some(vec![Split]));

        // One write for each, the last one's hands whichever runs first.
        library.keep_hands(&id).unwrap();
        assert_eq!(on_disk(), Some(vec![Split]));
        library.keep_hands(&id).unwrap();
        assert_eq!(on_disk(), Some(vec![Split]));
        assert_eq!(library.piece(&id).unwrap().last_played, Some(1_000));

        library.give_hands(&id, vec![Right]);
        assert_eq!(library.piece(&id).unwrap().hands, Some(vec![Right]));
        library.keep_hands(&id).unwrap();
        assert_eq!(on_disk(), Some(vec![Right]));
    }

    #[test]
    fn hands_given_to_a_piece_removed_are_not_the_next_one_s() {
        let (_home, library) = library();
        let id = library.import(&fixture("a-tune.mid")).unwrap().id;
        library.give_hands(&id, vec![PartHand::Left]);
        library.remove(&id).unwrap();
        library.import(&fixture("a-tune.mid")).unwrap();
        assert_eq!(library.piece(&id).unwrap().hands, None);
        library.keep_hands(&id).unwrap();
        assert_eq!(library.piece(&id).unwrap().hands, None);
    }

    #[test]
    fn the_practice_chosen_is_kept_with_the_piece_and_read_again() {
        use crate::practice::Playing;
        let (home, library) = library();
        let dance = library.import(&fixture("short-dance.mei")).unwrap();
        assert_eq!(dance.practice, None);
        let json = fs::read_to_string(library.root.join(&dance.id).join(METADATA)).unwrap();
        assert!(!json.contains("practice"), "{json}");

        let choice = Choice {
            playing: Playing::Right,
            wait: true,
            speed: 25,
        };
        library.set_practice(&dance.id, choice).unwrap();
        let again = Library::at(home.path().join("data/gamme/library")).list();
        assert_eq!(again[0].practice, Some(choice));
        assert_eq!(again[0].title, dance.title, "the rest stays");
        assert!(library.set_practice("../keep", choice).is_err());
    }

    #[test]
    fn changes_made_at_once_from_several_threads_lose_nothing() {
        use crate::practice::Playing;
        let (_home, library) = library();
        let tune = library.import(&fixture("a-tune.mid")).unwrap();
        let choice = Choice {
            playing: Playing::Left,
            wait: true,
            speed: 25,
        };
        let hands = [PartHand::Left];
        std::thread::scope(|scope| {
            for thread in 0..3 {
                let (library, id) = (&library, &tune.id);
                scope.spawn(move || {
                    for n in 0..30 {
                        match thread {
                            0 => library.set_hands(id, &hands).unwrap(),
                            1 => library.set_practice(id, choice).unwrap(),
                            _ => library.mark_played(id, n + 1).unwrap(),
                        }
                    }
                });
            }
        });
        let again = library.list();
        assert_eq!(again.len(), 1, "the piece is still there");
        assert_eq!(again[0].hands.as_deref(), Some(&hands[..]));
        assert_eq!(again[0].practice, Some(choice));
        assert_eq!(again[0].last_played, Some(30));
        let left: Vec<_> = fs::read_dir(library.root.join(&tune.id))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(left.len(), 2, "the score and its metadata only: {left:?}");
    }

    #[test]
    fn a_piece_is_removed_with_its_file_and_the_rest_stays() {
        let (_home, library) = library();
        let dance = library.import(&fixture("short-dance.mei")).unwrap();
        let tune = library.import(&fixture("a-tune.mid")).unwrap();
        library.remove(&dance.id).unwrap();
        assert_eq!(fs::read_dir(&library.root).unwrap().count(), 1);
        let left: Vec<_> = library.list().into_iter().map(|p| p.id).collect();
        assert_eq!(left, [tune.id]);
        // Removed twice is still removed.
        library.remove(&dance.id).unwrap();
        // It can be imported again afterwards.
        library.import(&fixture("short-dance.mei")).unwrap();
    }

    fn allow(folder: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(folder, fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn a_piece_is_removed_though_its_files_cannot_be() {
        let (_home, library) = library();
        let id = library.import(&fixture("a-tune.mid")).unwrap().id;
        allow(&library.root.join(&id), 0o500);
        let removed = library.remove(&id);
        let left = library.list();
        // For the temporary folder to go.
        for entry in fs::read_dir(&library.root).unwrap() {
            allow(&entry.unwrap().path(), 0o700);
        }
        assert_eq!(left, []);
        removed.unwrap();
        // It can be imported again, beside what is left of it.
        library.import(&fixture("a-tune.mid")).unwrap();
    }

    #[test]
    fn a_piece_that_cannot_be_removed_stays_with_its_hands() {
        let (_home, library) = library();
        let id = library.import(&fixture("a-tune.mid")).unwrap().id;
        library.give_hands(&id, vec![PartHand::Left]);
        allow(&library.root, 0o500);
        let removed = library.remove(&id);
        allow(&library.root, 0o700);
        assert!(removed.is_err());
        assert_eq!(
            library.piece(&id).unwrap().hands,
            Some(vec![PartHand::Left])
        );
    }

    #[test]
    fn a_piece_is_not_removed_in_the_middle_of_a_change() {
        let (_home, library) = library();
        let id = library.import(&fixture("a-tune.mid")).unwrap().id;
        let change = library.turn().unwrap();
        std::thread::scope(|scope| {
            let removing = scope.spawn(|| library.remove(&id));
            std::thread::sleep(std::time::Duration::from_millis(200));
            let there = library.piece(&id).is_some();
            drop(change);
            assert!(there, "it did not wait for its turn");
            removing.join().unwrap().unwrap();
        });
        assert_eq!(library.piece(&id), None);
    }

    #[test]
    fn an_id_that_leaves_the_folder_is_not_removed() {
        let (home, library) = library();
        let outside = home.path().join("data/gamme/keep");
        fs::create_dir_all(&outside).unwrap();
        assert!(library.remove("../keep").is_err());
        assert!(library.mark_played("../keep", 1).is_err());
        assert!(outside.exists());
    }

    #[test]
    fn a_folder_with_a_bad_or_misplaced_metadata_is_not_a_piece() {
        let (_home, library) = library();
        let piece = library.import(&fixture("a-tune.mid")).unwrap();
        let stray = library.root.join("0123456789abcdef01234567");
        fs::create_dir_all(&stray).unwrap();
        fs::write(stray.join(METADATA), "not json").unwrap();
        fs::create_dir_all(library.root.join(".import-leftover")).unwrap();
        fs::write(library.root.join("notes.txt"), "x").unwrap();
        // A metadata copied into another piece's folder says another id.
        let copied = library.root.join("fedcba9876543210fedcba98");
        fs::create_dir_all(&copied).unwrap();
        fs::copy(
            library.root.join(&piece.id).join(METADATA),
            copied.join(METADATA),
        )
        .unwrap();
        assert_eq!(library.list(), [piece]);
    }
}
