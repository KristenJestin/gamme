//! The practice sessions (#39), note by note: what was played of each piece, when, and what the game
//! said of it. Kept on this computer only. `docs/sessions.md` has the format, for another reader.
//!
//! - **Where**: `$XDG_DATA_HOME/gamme/sessions/<piece>/<start>-<process>-<count>.jsonl`, a file for
//!   each session, the piece by its id in the library. Folders `0700`, files `0600`. The names are in
//!   the order the files were made, though the clock was wrong ([`Store::name_after`]).
//! - **Written as it goes**: lines are added at the end every [`SAVE_EVERY`] and put on the disk, so
//!   that a crash or a power cut costs the last seconds at most, and a line cut in two at worst.
//!   Not written beside and renamed as the progress is (`progress.rs`): an hour played would be
//!   written whole each time.
//! - **Marked at its end** ([`Line::End`]) once nothing more is written of it: one that Gamme did not
//!   end itself (a crash, a power cut) has no mark. Nor has one of an older Gamme, whose first line
//!   does not say that it would ([`Head::ends`]).
//! - **Two windows** write two files: neither waits for the other nor undoes it. A file is locked
//!   (`flock`) for as long as it is written, so that none is taken for an old one. A lock that fails
//!   as the file is made is tried again every [`SAVE_EVERY`], until it is had, on a thread of its own:
//!   a network folder may never answer, and what is played is written meanwhile ([`Open::hold`]).
//! - **Nothing is judged here.** A note has the judgement the game gave (`judge.rs`), or none when
//!   it gave none. While no piano is connected, or the player listens, the notes the piece went over
//!   are nobody's: what is said missed then is not kept ([`Setting::judges`]), nor in the moment a
//!   piano goes before it is found gone ([`Writer::hear`]).
//! - **The room taken**: past [`MOST`], the oldest sessions are removed whole, whatever their piece,
//!   when another begins. Never one being written or that may be, nor one of a newer format or that
//!   does not open.
//! - **An erase is final**: it says when in `erased.json`, and a window that begins a file leaves out
//!   what it still held from before. Both take turns (a lock on the folder), so that none begins one
//!   with what is being erased.
//! - **What cannot be read** is left out and counted, and changes nothing of the rest: a line in its
//!   file, a file in its folder. It is not repaired. What is no session's file by its name or its
//!   kind (a link, a pipe) is not looked at.
//!
//! - **Gamme quitting** waits for what is left to write, out of sight and for a bounded time
//!   (`last_writes.rs`): past it, the session is cut as by a crash.
//!
//! [`Recorder`] is what the play screen has: it only hands what happens to a thread of its own, and
//! never waits for the disk.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{self, BufRead as _, BufReader, Read as _};
use std::os::unix::fs::{FileExt as _, MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::judge::{Early, Grade, Judgement};
use crate::practice::Playing;
use crate::progress::How;
use crate::timeline::Hand;
use crate::{config, last_writes, library, paths};

/// The format this version writes.
pub const FORMAT: u64 = 1;

/// The most room all the sessions take, in bytes (see the module): about 2 million notes, at the 137
/// bytes measured for one, or some 54 hours of ten notes a second.
const MOST: u64 = 256 * 1024 * 1024;

/// A session's file goes on in another past this many bytes: one is read whole.
const LARGEST: u64 = 8 * 1024 * 1024;

/// How often what was played is written.
const SAVE_EVERY: Duration = Duration::from_secs(2);

/// Nothing for this long, and what comes next is another session.
const PAUSE: Duration = Duration::from_secs(30 * 60);

/// How long after its note the game may say a miss: its late window and what it waits for a key read
/// late (`judge.rs`), and some more for the window's own ticks.
const MISS_SAID: Duration = Duration::from_millis(400);

/// How long after a piano went Gamme may still think it there: how often its ports are looked at
/// (`midi_out::WATCH_EVERY`), and the window's own ticks. What was said missed meanwhile could not be
/// struck.
const UNPLUG_SEEN: Duration = Duration::from_millis(250);

/// How long what is not written yet is tried again once the piece is left, and how often.
const LAST_TRY: Duration = Duration::from_secs(5);
const TRY_AGAIN: Duration = Duration::from_millis(100);

/// How long a window waits for another that begins a file or erases, and how often it looks.
const WAIT: Duration = Duration::from_secs(5);
const LOOK: Duration = Duration::from_millis(2);

/// The most a wait between two lines counts as time played, in ms: as for the daily goal.
const KEEPS_GOING: u64 = 30_000;

const EXTENSION: &str = "jsonl";

/// The names that begin with this number or a higher one are not followed ([`Store::name_after`]), but
/// for those a Gamme gave ([`Head::place`]): no clock says so late a date, a file was named so by hand,
/// or after one that was. Far above any date, so that those named after a date never come to it, and far
/// below the highest number there is, so that those named after a file of just below it have room.
const BEYOND: u64 = 1 << 62;

/// How a file is locked, without waiting.
type Lock = fn(&fs::File) -> Result<(), fs::TryLockError>;

/// What a session is of.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct About {
    /// The piece's id in the library.
    pub piece: String,
    /// The sum of its file (`library::sum`): another version of it may have other bars.
    pub file: String,
    /// The bars as the score prints them, in the order of play; empty when it prints none, and they
    /// are counted from 1.
    pub bars: Vec<String>,
    /// The bar of the written score each of them is, from 0: the same one each time it is repeated,
    /// and another when a number is printed twice. Empty when nothing is repeated.
    pub written: Vec<u32>,
}

impl About {
    /// The measure `index`, of the order of play, as the player sees it.
    fn bar(&self, index: u32) -> String {
        let printed = self.bars.get(index as usize);
        let printed = printed.filter(|name| !name.is_empty()).cloned();
        printed.unwrap_or_else(|| (u64::from(index) + 1).to_string())
    }

    /// The first measure of the same written bar, for each measure `written` tells of.
    fn firsts(&self) -> Vec<u32> {
        let mut firsts = BTreeMap::new();
        let written = self.written.iter().zip(0..);
        written
            .map(|(bar, index)| *firsts.entry(*bar).or_insert(index))
            .collect()
    }

    /// The bars `measures` are, as the player sees them, in the order of the piece: one that is repeated
    /// is there once.
    pub fn bars_of(&self, measures: impl IntoIterator<Item = u32>) -> Vec<String> {
        let firsts = self.firsts();
        let first = |measure: u32| firsts.get(measure as usize).copied().unwrap_or(measure);
        let bars: BTreeSet<u32> = measures.into_iter().map(first).collect();
        bars.into_iter().map(|bar| self.bar(bar)).collect()
    }
}

/// A step of the practice ladder: its passage (`passages::Passage::id`) and its place, from 0.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub passage: String,
    pub step: u32,
}

/// How the piece is played from a moment on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Setting {
    /// The hands the player plays.
    pub hands: Playing,
    /// In percent.
    pub speed: u32,
    pub wait: bool,
    /// Whether a piano is connected.
    pub piano: bool,
    /// The measures looped, first and last, in the order of play from 0; none for the piece as it goes.
    #[serde(default, rename = "loop", skip_serializing_if = "Vec::is_empty")]
    pub looped: Vec<(u32, u32)>,
    /// The ladder's step, while it leads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<Step>,
}

impl Setting {
    /// Whether a note not struck is the player's miss.
    pub fn judges(&self) -> bool {
        self.piano && self.hands != Playing::Listen
    }
}

fn is_zero(number: &u32) -> bool {
    *number == 0
}

/// A key struck, or a note missed. Every time is in ms.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// When, since the session began: a miss is said some 350 ms after its note.
    pub at: u64,
    pub key: u8,
    /// None for a note missed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub velocity: Option<u8>,
    /// Its measure in the order of play, from 0 ([`About::bars`] has its bar).
    pub measure: u32,
    /// The run and its pass the judge had it in: one more run at each end of the piece and each
    /// other judge, one more pass at each turn of the loop and each seek.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub run: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pass: u32,
    /// Where in the piece at its own tempo: the note's moment (that of the note it was too early for,
    /// as its measure and its pass), or where a key for no note was struck.
    pub ms: u64,
    /// The hand of the note, or the only one played; none for a wrong key of both hands, which the
    /// game does not tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hand: Option<Hand>,
    /// What the game said; none when it said nothing of that key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<Grade>,
    /// How far after its note it was struck, before when negative; none when not timed. A wrong key
    /// that has one was too early for that note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<i32>,
}

impl Note {
    /// Whether it is a wrong key struck too early for a note.
    pub fn is_early(&self) -> bool {
        self.grade == Some(Grade::Wrong) && self.offset.is_some()
    }
}

/// A file's first line, after its format.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Head {
    version: u64,
    /// The Gamme that wrote it.
    #[serde(default)]
    app: String,
    piece: String,
    #[serde(default)]
    file: String,
    /// In ms since the epoch.
    started: u64,
    #[serde(default)]
    bars: Vec<String>,
    #[serde(default)]
    written: Vec<u32>,
    /// Whether its end is marked once it is over: false in a file of an older Gamme, whose want of a
    /// mark says nothing.
    #[serde(default)]
    ends: bool,
    /// What its name was made to begin with, from [`BEYOND`] on: the number alone does not tell such a
    /// file from one named by hand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    place: Option<u64>,
}

/// A line of a file.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Line {
    Session(Head),
    Setting {
        at: u64,
        #[serde(flatten)]
        setting: Setting,
    },
    /// The piece goes into a measure.
    Bar {
        at: u64,
        measure: u32,
    },
    Note(Note),
    /// A run to the end of the piece is over: `run` as its notes have it, `ended` as the progress keeps
    /// it (`progress::Run::at`), in seconds since the epoch.
    Run {
        at: u64,
        run: u32,
        ended: u64,
    },
    /// The session is over: nothing comes after it.
    End {
        at: u64,
    },
}

/// What is told of the piece being played.
#[derive(Clone, Debug)]
enum What {
    Setting(Setting),
    Bar(u32),
    /// Its `at` is its [`Said`]'s.
    Note(Note),
    Run {
        run: u32,
        ended: u64,
    },
    /// The session's id is asked, once all that was told before is written.
    Asked(mpsc::Sender<String>),
    /// The piece is left, or Gamme: the session is over once the rest is written.
    Left,
}

/// When something is told: by a clock nobody sets, and by the computer's (ms since the epoch), which
/// goes on while it sleeps; and in ms since the computer started, the same for every window.
#[derive(Clone, Copy, Debug)]
struct Stamp {
    at: Instant,
    epoch: u64,
    up: u64,
}

/// The time since the computer started, its sleep included, in ms.
fn up() -> u64 {
    let mut up = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: it writes the `timespec` it is given. Every Linux since 2.6.39 has this clock.
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut up) };
    up.tv_sec as u64 * 1_000 + up.tv_nsec as u64 / 1_000_000
}

impl Stamp {
    /// `at`, a moment before now.
    fn of(at: Instant) -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let ago = at.elapsed();
        let since = now.unwrap_or_default().saturating_sub(ago);
        Self {
            at,
            epoch: since.as_millis() as u64,
            // Never later than it was: what was played before an erase must not seem of after.
            up: up().saturating_sub(ago.as_millis() as u64 + 1),
        }
    }

    fn pauses_before(&self, next: &Stamp) -> bool {
        next.at.saturating_duration_since(self.at) >= PAUSE
            || next.epoch.saturating_sub(self.epoch) >= PAUSE.as_millis() as u64
    }
}

#[derive(Clone, Debug)]
struct Said {
    stamp: Stamp,
    what: What,
}

impl Said {
    /// Whether it is worth a session: a piece only opened has none.
    fn plays(&self) -> bool {
        matches!(self.what, What::Bar(_) | What::Note(_))
    }

    fn missed(&self) -> bool {
        matches!(&self.what, What::Note(note) if note.grade == Some(Grade::Missed))
    }

    /// When it was played, in ms since the computer started, or a little before: a miss is said after
    /// its note was due.
    fn played_at(&self) -> u64 {
        let late = if self.missed() {
            MISS_SAID
        } else {
            Duration::ZERO
        };
        self.stamp.up.saturating_sub(late.as_millis() as u64)
    }

    /// None for what is no line of its own.
    fn line(self, began: Instant) -> Option<Line> {
        let at = self.stamp.at.saturating_duration_since(began).as_millis() as u64;
        Some(match self.what {
            What::Setting(setting) => Line::Setting { at, setting },
            What::Bar(measure) => Line::Bar { at, measure },
            What::Note(note) => Line::Note(Note { at, ..note }),
            What::Run { run, ended } => Line::Run { at, run, ended },
            What::Asked(_) | What::Left => return None,
        })
    }
}

/// The run something was judged of last.
struct Judged {
    /// As its notes have it.
    run: u32,
    hands: Playing,
    measures: BTreeSet<u32>,
}

/// A run that just ended, for the progress to keep.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Over {
    /// In seconds since the epoch: `progress::Run::at`, by which its session is found again.
    pub at: u64,
    /// None when nothing of it was the player's.
    pub how: Option<How>,
}

impl Over {
    /// Now, nothing being recorded.
    pub fn unrecorded() -> Self {
        Self {
            at: Stamp::of(Instant::now()).epoch / 1_000,
            how: None,
        }
    }
}

/// Records a piece being played, on the window's thread: each call hands one thing to the thread that
/// writes. Dropped, what was told is still written ([`Recorder::close`] says when), and the session is
/// marked as over.
pub struct Recorder {
    said: mpsc::Sender<Said>,
    /// Closed once all is written.
    over: async_channel::Receiver<()>,
    setting: Setting,
    /// The measure last told.
    measure: Option<u32>,
    /// The runs of the judges before this one, and the last one of this one.
    before: u32,
    run: u32,
    /// The pass the judge last said something of.
    pass: u32,
    /// When a piano was plugged in, the piece open.
    plugged: Option<Instant>,
    about: About,
    judged: Option<Judged>,
}

impl Drop for Recorder {
    fn drop(&mut self) {
        // Taken away by a panic, the session is cut.
        if !std::thread::panicking() {
            self.say(Instant::now(), What::Left);
        }
    }
}

impl Recorder {
    /// Nothing is written before something is played.
    pub fn start(store: Store, about: About, setting: Setting) -> io::Result<Self> {
        Self::saving_every(SAVE_EVERY, store, about, setting)
    }

    fn saving_every(
        every: Duration,
        store: Store,
        about: About,
        setting: Setting,
    ) -> io::Result<Self> {
        let writer = Writer::new(store, about.clone(), setting.clone())?;
        let (said, heard) = mpsc::channel();
        let (writing, over) = async_channel::bounded(1);
        // From now on: what is told may be waiting to be written at any moment.
        let last = last_writes::writing();
        std::thread::Builder::new()
            .name("sessions".into())
            .spawn(move || {
                // Closed after the writer is gone, and with it the lock of its file: a session that
                // begins then finds this one over.
                let _writing = (writing, last);
                writer.run(&heard, every);
            })?;
        Ok(Self {
            said,
            over,
            setting,
            measure: None,
            before: 0,
            run: 0,
            pass: 0,
            plugged: None,
            about,
            judged: None,
        })
    }

    fn say(&self, at: Instant, what: What) {
        let stamp = Stamp::of(at);
        // Its thread gone, nothing can be kept: it said why.
        self.said.send(Said { stamp, what }).ok();
    }

    /// The hands, the speed, the wait, the loop, the step or the piano, as they are now.
    pub fn set(&mut self, setting: Setting) {
        if setting != self.setting {
            if setting.piano && !self.setting.piano {
                self.plugged = Some(Instant::now());
            }
            self.setting = setting.clone();
            self.say(Instant::now(), What::Setting(setting));
        }
    }

    /// The piece plays in this measure.
    pub fn bar(&mut self, measure: u32) {
        if self.measure.replace(measure) != Some(measure) {
            self.say(Instant::now(), What::Bar(measure));
        }
    }

    /// Another judge is made: it counts its runs from 0 again.
    pub fn judge_anew(&mut self) {
        self.before += self.run + 1;
        self.run = 0;
        self.pass = 0;
    }

    /// What the judge said in its run `run` (`judge::Live::runs`), of a note of `hand`, with the key
    /// that was struck, if one was: its velocity and when. `early` is the note a wrong key was too
    /// early for (`judge::Run::early`), and `hand` is that note's.
    pub fn judged(
        &mut self,
        judgement: &Judgement,
        early: Option<&Early>,
        run: u64,
        hand: Option<Hand>,
        struck: Option<(u8, Instant)>,
    ) {
        self.run = u32::try_from(run).unwrap_or(u32::MAX);
        self.pass = judgement.pass;
        // Played by nobody, not missed; nor when it was due before the piano was there.
        let just_plugged = self.plugged.is_some_and(|at| at.elapsed() < MISS_SAID);
        if judgement.grade == Grade::Missed && (!self.setting.judges() || just_plugged) {
            return;
        }
        let measure = early.map_or(judgement.measure, |early| early.measure);
        let run = self.before.saturating_add(self.run);
        match &mut self.judged {
            Some(judged) if judged.run == run => {
                judged.measures.insert(measure);
            }
            // Other hands are another run: those of its first note are its own.
            judged => {
                *judged = Some(Judged {
                    run,
                    hands: self.setting.hands,
                    measures: BTreeSet::from([measure]),
                });
            }
        }
        let only = match self.setting.hands {
            Playing::Right => Some(Hand::Right),
            Playing::Left => Some(Hand::Left),
            Playing::Both | Playing::Listen => None,
        };
        let offset = early.map_or(judgement.offset_ms, |early| Some(early.offset_ms));
        let note = Note {
            at: 0,
            key: judgement.key,
            velocity: struck.map(|(velocity, _)| velocity),
            measure,
            run,
            pass: early.map_or(judgement.pass, |early| early.pass),
            ms: early.map_or(judgement.at_ms, |early| early.at_ms).round() as u64,
            hand: hand.or(only),
            grade: Some(judgement.grade),
            offset: offset.map(|offset| offset.round() as i32),
        };
        let at = struck.map_or_else(Instant::now, |(_, at)| at);
        self.say(at, What::Note(note));
    }

    /// A key struck that the game says nothing of: on a pause, along with the computer, or again for a
    /// chord that waits. The piece stands at `ms`, in `measure`. A key let go (`velocity` 0) is nothing
    /// played, however often it is said: once for each keyboard that struck it.
    pub fn unjudged(&mut self, key: u8, velocity: u8, at: Instant, measure: u32, ms: f64) {
        if velocity == 0 {
            return;
        }
        let note = Note {
            at: 0,
            key,
            velocity: Some(velocity),
            measure,
            run: self.before.saturating_add(self.run),
            pass: self.pass,
            ms: ms.max(0.).round() as u64,
            hand: None,
            grade: None,
            offset: None,
        };
        self.say(at, What::Note(note));
    }

    /// The run judged last is over, the piece played to its end: told before anything of the next one is
    /// judged, and before another judge is made. It waits for nothing.
    pub fn run_over(&mut self) -> Over {
        let now = Instant::now();
        let at = Stamp::of(now).epoch / 1_000;
        let run = self.before.saturating_add(self.run);
        self.say(now, What::Run { run, ended: at });
        let judged = self.judged.as_ref().filter(|judged| judged.run == run);
        let how = judged.map(|judged| How {
            hands: judged.hands,
            bars: self.about.bars_of(judged.measures.iter().copied()),
        });
        Over { at, how }
    }

    /// Gives the session's id, as the command line takes it, once what was told until now is on the
    /// disk; closed without a word when there is no session, or it could not be written.
    pub fn written(&self) -> mpsc::Receiver<String> {
        let (ask, answer) = mpsc::channel();
        self.say(Instant::now(), What::Asked(ask));
        answer
    }

    /// What is closed once the recorder is gone and all of it is written, or was tried for
    /// [`LAST_TRY`].
    pub fn over(&self) -> async_channel::Receiver<()> {
        self.over.clone()
    }

    /// The piece is left: [`Recorder::over`].
    pub fn close(self) -> async_channel::Receiver<()> {
        self.over.clone()
    }
}

/// How a file being written stands with its lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// Not locked: another window may take it for an old one.
    Free,
    /// Not locked, and asked for: one request at a time.
    Asked,
    Held,
    /// Nothing more is written in it: a lock that comes now is let go.
    Over,
}

/// The file being written.
struct Open {
    /// `<piece>/<file>`, without its extension.
    id: String,
    file: fs::File,
    /// Shared with the thread that asks for the lock, and never kept while it waits.
    hold: Arc<Mutex<Hold>>,
    began: Instant,
    /// What is written of it for sure: what a write that failed left after it is written over.
    len: u64,
    last: Stamp,
}

impl Open {
    /// Whether it was removed since: the player erased the sessions.
    fn is_erased(&self) -> bool {
        self.file.metadata().is_ok_and(|file| file.nlink() == 0)
    }

    fn is_held(&self) -> bool {
        *now(&self.hold) == Hold::Held
    }

    /// Asks for its lock, unless it is had or asked for. It waits for no answer, nor does the end of
    /// Gamme.
    fn hold(&self, lock: Lock) {
        let mut hold = now(&self.hold);
        if *hold != Hold::Free {
            return;
        }
        // The same file, and so the same lock.
        let Ok(file) = self.file.try_clone() else {
            return;
        };
        let asked = Arc::clone(&self.hold);
        let ask = move || {
            let is_had = lock(&file).is_ok();
            let mut hold = now(&asked);
            match (*hold, is_had) {
                (Hold::Over, true) => _ = file.unlock(),
                (Hold::Over, false) => {}
                (_, true) => *hold = Hold::Held,
                (_, false) => *hold = Hold::Free,
            }
        };
        let thread = std::thread::Builder::new().name("session lock".into());
        if thread.spawn(ask).is_ok() {
            *hold = Hold::Asked;
        }
    }

    fn add(&mut self, lines: &[u8]) -> io::Result<()> {
        self.file.write_all_at(lines, self.len)?;
        self.file.sync_data()?;
        self.len += lines.len() as u64;
        Ok(())
    }

    /// The line that says it is over now.
    fn end(&self) -> Line {
        let at = self.began.elapsed().as_millis() as u64;
        Line::End { at }
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        let hold = std::mem::replace(&mut *now(&self.hold), Hold::Over);
        // Not only closed, as for a [`Turn`]: the copy a program being started holds would keep it
        // locked, as if it were still recorded, and it would make no room.
        if hold == Hold::Held {
            self.file.unlock().ok();
        }
    }
}

fn now(hold: &Mutex<Hold>) -> MutexGuard<'_, Hold> {
    hold.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Writes what is told, in one file after another. Blocking.
struct Writer {
    store: Store,
    about: About,
    /// The one of the lines written, or to be before the next.
    setting: Setting,
    open: Option<Open>,
    /// The files nothing more is written in, their ends not marked yet.
    over: Vec<Open>,
    /// Told and not written yet.
    said: Vec<Said>,
    /// Whether nothing more will be told: the file is marked as over with the last of it.
    left: bool,
    /// [`LARGEST`], but in the tests.
    largest: u64,
}

impl Writer {
    fn new(store: Store, about: About, setting: Setting) -> io::Result<Self> {
        // Refused at once rather than at the first note.
        store.folder(&about.piece)?;
        Ok(Self {
            store,
            about,
            setting,
            open: None,
            over: Vec::new(),
            said: Vec::new(),
            left: false,
            largest: LARGEST,
        })
    }

    /// Until the recorder goes. What cannot be written is kept, and tried again as often. No file is
    /// held any more once it returns.
    fn run(mut self, heard: &mpsc::Receiver<Said>, every: Duration) {
        let mut said_why = false;
        // Said once each time it stops working.
        let mut save = |writer: &mut Self, settled: bool| {
            let saved = match settled {
                true => writer.save_settled(Instant::now()),
                false => writer.save(),
            };
            let said = std::mem::replace(&mut said_why, saved.is_err());
            if let (Err(error), false) = (&saved, said) {
                eprintln!("gamme: what is played is not recorded: {error}");
            }
            saved.is_ok()
        };
        let mut due: Option<Instant> = None;
        loop {
            let next = match due {
                None => heard.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(due) => heard.recv_timeout(due.saturating_duration_since(Instant::now())),
            };
            match next {
                Ok(said) => {
                    self.hear(said);
                    due.get_or_insert_with(|| Instant::now() + every);
                }
                Err(RecvTimeoutError::Timeout) => {
                    // Once the piece is left, nothing comes that would leave something out, and nothing
                    // is written after the end.
                    let settled = !self.left;
                    save(&mut self, settled);
                    // Nothing played for a while, a file not locked yet may be removed all the same.
                    let is_held = self.open.as_ref().is_none_or(Open::is_held);
                    let is_done = self.said.is_empty() && is_held;
                    due = (!is_done).then(|| Instant::now() + every);
                }
                Err(RecvTimeoutError::Disconnected) => {
                    let until = Instant::now() + LAST_TRY;
                    while !save(&mut self, false) && Instant::now() < until {
                        std::thread::sleep(TRY_AGAIN);
                    }
                    return;
                }
            }
        }
    }

    /// Takes what is told. The piano found gone, it may have been for [`UNPLUG_SEEN`]: what was said
    /// missed since is left out.
    fn hear(&mut self, said: Said) {
        if matches!(said.what, What::Left) {
            self.left = true;
            return;
        }
        if matches!(&said.what, What::Setting(setting) if !setting.piano) {
            let gone = |it: &Said| {
                said.stamp.at.saturating_duration_since(it.stamp.at) <= UNPLUG_SEEN && it.missed()
            };
            self.said.retain(|it| !gone(it));
        }
        self.said.push(said);
    }

    /// [`Writer::save`], but for the last moments before `now`, which [`Writer::hear`] may yet leave
    /// something out of.
    fn save_settled(&mut self, now: Instant) -> io::Result<()> {
        let last = |it: &Said| now.saturating_duration_since(it.stamp.at) <= UNPLUG_SEEN;
        let from = self.said.iter().position(last);
        let last = self.said.split_off(from.unwrap_or(self.said.len()));
        let saved = self.save();
        self.said.extend(last);
        saved
    }

    /// Leaves out what was played before the sessions were erased, at `erased` (ms since the computer
    /// started). How it was set stays.
    fn forget(&mut self, erased: u64) {
        for said in std::mem::take(&mut self.said) {
            if said.played_at() > erased {
                self.said.push(said);
            } else if let What::Setting(setting) = said.what {
                self.setting = setting;
            }
        }
    }

    /// Marks the files that are over, and lets them go. One that cannot be is tried again with what is
    /// written next; one erased meanwhile is only let go.
    fn mark(&mut self) -> io::Result<()> {
        let mut marked = Ok(());
        self.over.retain_mut(|open| {
            if open.is_erased() {
                return false;
            }
            let mut line = Vec::new();
            let added = add_line(&mut line, &open.end()).and_then(|()| open.add(&line));
            let is_left = added.is_err();
            if is_left {
                marked = added;
            }
            is_left
        });
        marked
    }

    /// Takes what comes before the next thing played, which begins another session if any does: how it is
    /// set is how that one begins, and a run that ends is of the one before, though it lasted.
    fn settle(&mut self) -> io::Result<()> {
        let count = self.said.iter().take_while(|said| !said.plays()).count();
        if let Some(open) = self.open.as_mut().filter(|open| !open.is_erased()) {
            let mut lines = Vec::new();
            for said in &self.said[..count] {
                let run = Some(said).filter(|said| matches!(said.what, What::Run { .. }));
                if let Some(line) = run.and_then(|run| run.clone().line(open.began)) {
                    add_line(&mut lines, &line)?;
                }
            }
            if !lines.is_empty() {
                let added = open.add(&lines);
                // What is played next does not wait for it.
                if count == self.said.len() {
                    added?;
                }
            }
        }
        let open = self.open.as_ref().filter(|open| !open.is_erased());
        for said in self.said.drain(..count) {
            match (said.what, open) {
                (What::Setting(setting), _) => self.setting = setting,
                (What::Asked(ask), Some(open)) => _ = ask.send(open.id.clone()),
                _ => {}
            }
        }
        Ok(())
    }

    /// Writes what was told, and puts it on the disk; then marks what is over, for which nothing played
    /// waits.
    fn save(&mut self) -> io::Result<()> {
        // Once the piece is left, the files are over with this: none needs a lock any more.
        if !self.left {
            for open in self.open.iter().chain(&self.over) {
                open.hold(self.store.lock);
            }
        }
        let written = self.write();
        if self.left && written.is_ok() {
            self.over.extend(self.open.take());
        }
        let marked = self.mark();
        written?;
        match self.left {
            true => marked,
            false => Ok(()),
        }
    }

    fn write(&mut self) -> io::Result<()> {
        while let Some(first) = self.said.first() {
            let is_over = |open: &Open| {
                open.len >= self.largest
                    || open.last.pauses_before(&first.stamp)
                    || open.is_erased()
            };
            if self.open.as_ref().is_none_or(is_over) {
                self.settle()?;
                if self.said.is_empty() {
                    return Ok(());
                }
                self.over.extend(self.open.take());
                // Until the file is there for an erase to find, none comes in between.
                let turn = self.store.turn()?;
                if let Some(erased) = self.store.erased()?.of(&self.about.piece) {
                    self.forget(erased);
                }
                let Some(first) = self.said.first() else {
                    return Ok(());
                };
                if !first.plays() {
                    continue;
                }
                let open = self.store.create(&self.about, &self.setting, first.stamp)?;
                drop(turn);
                self.store.make_room(&open.id);
                self.open = Some(open);
            }
            let Some(open) = &mut self.open else {
                return Ok(());
            };
            let pairs = self.said.windows(2);
            let count = 1 + pairs
                .take_while(|pair| !pair[0].stamp.pauses_before(&pair[1].stamp))
                .count();
            let mut lines = Vec::new();
            for said in &self.said[..count] {
                if let Some(line) = said.clone().line(open.began) {
                    add_line(&mut lines, &line)?;
                }
            }
            // In the same write as the last of it, which waits for no other as Gamme quits.
            let ends = self.left && count == self.said.len();
            if ends {
                add_line(&mut lines, &open.end())?;
            }
            open.add(&lines)?;
            for said in self.said.drain(..count) {
                match said.what {
                    // Nothing was played.
                    What::Asked(ask) => {
                        ask.send(open.id.clone()).ok();
                        continue;
                    }
                    What::Setting(setting) => self.setting = setting,
                    _ => {}
                }
                open.last = said.stamp;
            }
            if ends {
                self.open = None;
            }
        }
        Ok(())
    }
}

fn add_line(lines: &mut Vec<u8>, line: &Line) -> io::Result<()> {
    serde_json::to_writer(&mut *lines, line)?;
    lines.push(b'\n');
    Ok(())
}

/// A session, as its file has it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Session {
    pub about: About,
    /// In ms since the epoch.
    pub started: u64,
    /// Each setting, from when on.
    pub settings: Vec<(u64, Setting)>,
    /// The measures the piece went into, in the order of play from 0, and when.
    pub measures: Vec<(u64, u32)>,
    /// In the order they were told.
    pub notes: Vec<Note>,
    /// The runs to the end of the piece that ended in it: which one, as its notes have it, and when, as
    /// the progress keeps it (`progress::Run::at`).
    pub runs: Vec<(u32, u64)>,
    /// When it was marked as over, in ms since it began; none when it was not ([`Session::was_closed`]).
    pub end: Option<u64>,
    /// Whether the Gamme that wrote it marks the end of its sessions, and all of the file was read.
    pub ends: bool,
    /// When the last thing played was told, in ms since it began.
    pub length: u64,
    /// The time played: the waits of more than half a minute are cut there.
    pub played: u64,
    /// How many lines could not be read.
    pub unread: usize,
}

/// What a session comes to, for a list of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Glance {
    /// The name of its file: what [`Store::session`] reads.
    pub name: String,
    /// The sum of the piece's file it was played on.
    pub file: String,
    /// In ms since the epoch.
    pub started: u64,
    pub ended: u64,
    /// The time played, in ms, long waits left out.
    pub played: u64,
    /// The hands and the speeds (in percent) it was played at, in order, each once.
    pub hands: Vec<Playing>,
    pub speeds: Vec<u32>,
    /// The bars the piece went into, as the player sees them, each once, in the order of play. Two
    /// bars of the same number are both there.
    pub bars: Vec<String>,
    /// Whether the game judged anything. When not, no piano was connected, or the player listened, or
    /// stopped before the first note: nothing was missed.
    pub judged: bool,
    pub counts: Counts,
}

/// How many notes the game said each of.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Perfect or good.
    pub right: u32,
    pub late: u32,
    pub missed: u32,
    /// Those too early for a note left out.
    pub wrong: u32,
    /// The keys struck too early for a note, wrong for the game. The note is counted too, missed
    /// unless it was struck again in time.
    pub early: u32,
}

impl Counts {
    /// Counts `note`, which the game said `grade` of.
    fn add(&mut self, note: &Note, grade: Grade) {
        let count = match grade {
            Grade::Wrong if note.is_early() => &mut self.early,
            Grade::Perfect | Grade::Good => &mut self.right,
            Grade::Late => &mut self.late,
            Grade::Missed => &mut self.missed,
            Grade::Wrong => &mut self.wrong,
        };
        *count += 1;
    }
}

/// What was said of a bar, by hand.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bar {
    /// As the player sees it. Two bars may have the same.
    pub name: String,
    /// The first measure it is, in the order of play from 0: what tells it from the others.
    pub first: u32,
    pub right: Counts,
    pub left: Counts,
    /// The wrong keys struck while both hands play: the game does not tell which struck them.
    pub either: Counts,
}

/// A piece's past sessions.
#[derive(Clone, Debug, PartialEq)]
pub struct Past<D> {
    /// The oldest first.
    pub sessions: Vec<Glance>,
    /// By day, the bars something was said of, in the order of the piece.
    pub days: BTreeMap<D, Vec<Bar>>,
    /// The files left out: of a newer format, and those that cannot be read.
    pub newer: usize,
    pub unread: usize,
}

impl Session {
    /// The measure `index`, of the order of play, as the player sees it: the same one each time it is
    /// repeated.
    pub fn bar(&self, index: u32) -> String {
        self.about.bar(index)
    }

    /// Whether Gamme ended it itself, when `recording` is whether it is still recorded: false when
    /// something cut it. None when that cannot be told: it is not over, or it is of a Gamme that marked no
    /// end.
    pub fn was_closed(&self, recording: Option<bool>) -> Option<bool> {
        match self.end {
            Some(_) => Some(true),
            None => (self.ends && recording == Some(false)).then_some(false),
        }
    }

    fn line(&mut self, line: Line) {
        let at = match line {
            Line::Setting { at, setting } => {
                self.settings.push((at, setting));
                at
            }
            Line::Bar { at, measure } => {
                self.measures.push((at, measure));
                at
            }
            Line::Note(note) => {
                let at = note.at;
                self.notes.push(note);
                at
            }
            // One a file only begins with.
            Line::Session(_) => {
                self.unread += 1;
                return;
            }
            // Nothing is played in these.
            Line::Run { run, ended, .. } => {
                self.runs.push((run, ended));
                return;
            }
            Line::End { at } => {
                self.end = Some(at);
                return;
            }
        };
        // A key is told a little after it was struck.
        let waited = at.saturating_sub(self.length).min(KEEPS_GOING);
        self.played = self.played.saturating_add(waited);
        self.length = self.length.max(at);
    }

    /// The setting of each note, in their order.
    fn settings_played(&self) -> Vec<&Setting> {
        let notes = self.notes.iter().map(|note| note.at);
        let mut times: Vec<u64> = notes.chain(self.measures.iter().map(|it| it.0)).collect();
        times.sort_unstable();
        let ends = self.settings.iter().skip(1).map(|(at, _)| Some(*at));
        let spans = self.settings.iter().zip(ends.chain([None]));
        let played = spans.filter(|((from, _), to)| {
            let first = times.get(times.partition_point(|at| at < from));
            first.is_some_and(|first| to.is_none_or(|to| *first < to))
        });
        played.map(|((_, setting), _)| setting).collect()
    }

    /// What it comes to; `name` is its file's.
    pub fn glance(&self, name: String) -> Glance {
        // A damaged file may hold any number of them.
        let (mut hands, mut speeds, mut seen) = (Vec::new(), Vec::new(), BTreeSet::new());
        for setting in self.settings_played() {
            if !hands.contains(&setting.hands) {
                hands.push(setting.hands);
            }
            if seen.insert(setting.speed) {
                speeds.push(setting.speed);
            }
        }
        let noted = self.notes.iter().filter(|note| note.grade.is_some());
        let measures = self.measures.iter().map(|(_, measure)| *measure);
        let measures = measures.chain(noted.map(|note| note.measure));
        let bars = self.about.bars_of(measures);
        let mut counts = Counts::default();
        let mut judged = false;
        for note in &self.notes {
            let Some(grade) = note.grade else { continue };
            counts.add(note, grade);
            judged = true;
        }
        Glance {
            name,
            file: self.about.file.clone(),
            started: self.started,
            ended: self.started.saturating_add(self.length),
            played: self.played,
            hands,
            speeds,
            bars,
            judged,
            counts,
        }
    }

    /// What was said of each bar, in the order of the piece.
    pub fn bars(&self) -> Vec<Bar> {
        let mut bars = BTreeMap::new();
        self.add_bars(&mut bars);
        bars.into_values().collect()
    }

    /// What the game said, as the judge says it (`run_end.rs` reads it so), a bar at the first measure it
    /// is. A key struck too early is a wrong one there.
    pub fn judgements(&self) -> Vec<Judgement> {
        let firsts = self.about.firsts();
        let first = |measure: u32| firsts.get(measure as usize).copied().unwrap_or(measure);
        let judged = self.notes.iter().filter_map(|note| {
            Some(Judgement {
                grade: note.grade?,
                key: note.key,
                note: None,
                measure: first(note.measure),
                pass: note.pass,
                offset_ms: note.offset.map(f64::from),
                timed: note.offset.is_some(),
                speed: 1.,
                at_ms: note.ms as f64,
            })
        });
        judged.collect()
    }

    /// Adds what was said of each bar to `bars`, each at the first measure it is.
    fn add_bars(&self, bars: &mut BTreeMap<u32, Bar>) {
        let firsts = self.about.firsts();
        for note in &self.notes {
            let Some(grade) = note.grade else { continue };
            let name = self.bar(note.measure);
            let first = firsts.get(note.measure as usize);
            let first = first.copied().unwrap_or(note.measure);
            let bar = bars.entry(first).or_insert_with(|| Bar {
                name,
                first,
                ..Bar::default()
            });
            let counts = match note.hand {
                Some(Hand::Right) => &mut bar.right,
                Some(Hand::Left) => &mut bar.left,
                None => &mut bar.either,
            };
            counts.add(note, grade);
        }
    }
}

/// Why a file is no session here.
#[derive(Debug)]
pub enum Unread {
    /// Of a format above [`FORMAT`].
    Newer,
    Damaged(io::Error),
}

impl From<io::Error> for Unread {
    fn from(error: io::Error) -> Self {
        Self::Damaged(error)
    }
}

/// The lines of a file, as far as one this version writes may go: a damaged one may have no end.
fn lines(path: &Path) -> io::Result<impl Iterator<Item = io::Result<Vec<u8>>>> {
    let file = fs::File::open(path)?;
    Ok(BufReader::new(file.take(4 * LARGEST)).split(b'\n'))
}

/// What a file begins with.
fn head(line: Option<io::Result<Vec<u8>>>) -> Result<Head, Unread> {
    let damaged = |why: &str| io::Error::new(io::ErrorKind::InvalidData, why);
    let line = line.ok_or_else(|| damaged("it is empty"))??;
    let head: Value = serde_json::from_slice(&line).map_err(io::Error::from)?;
    let version = head["session"]["version"].as_u64();
    if version.ok_or_else(|| damaged("it has no format"))? > FORMAT {
        return Err(Unread::Newer);
    }
    match serde_json::from_value(head).map_err(io::Error::from)? {
        Line::Session(head) => Ok(head),
        _ => Err(damaged("it does not begin with its session").into()),
    }
}

/// Whether a Gamme named the file at `path` so, `place` being what its name begins with: it says it.
fn was_given(path: &Path, place: u64) -> bool {
    // Opening a pipe would wait.
    let is_file = fs::symlink_metadata(path).is_ok_and(|it| it.is_file());
    let first = || lines(path).ok()?.next();
    is_file && head(first()).is_ok_and(|head| head.place == Some(place))
}

/// The place of a file among those removed to make room, the lowest first: that of its name, or when
/// its session began where that was given by hand ([`BEYOND`]). None for one that may not be removed:
/// another version's, or one that does not say.
fn place_to_go(kept: &Kept) -> Option<u64> {
    let first = lines(&kept.path).map(|mut lines| lines.next());
    let first = match first {
        Err(_) | Ok(Some(Err(_))) => return None,
        Ok(first) => first,
    };
    match head(first) {
        Err(Unread::Newer) => None,
        Ok(head) if kept.place >= BEYOND && head.place != Some(kept.place) => Some(head.started),
        _ => Some(kept.place),
    }
}

fn read(path: &Path) -> Result<Session, Unread> {
    let mut lines = lines(path)?;
    let head = head(lines.next())?;
    let mut session = Session {
        about: About {
            piece: head.piece,
            file: head.file,
            bars: head.bars,
            written: head.written,
        },
        started: head.started,
        ends: head.ends,
        ..Session::default()
    };
    for line in lines {
        let Ok(line) = line else {
            // The disk gives no more of it: whether its end was marked is not known.
            session.ends = false;
            session.unread += 1;
            break;
        };
        match serde_json::from_slice(&line) {
            Ok(line) => session.line(line),
            Err(_) => session.unread += 1,
        }
    }
    Ok(session)
}

/// The sessions' folder; clones are cheap, and nothing is held open. Everything here is blocking.
#[derive(Clone, Debug)]
pub struct Store {
    root: PathBuf,
    /// [`MOST`], but in the tests.
    most: u64,
    /// [`WAIT`], but in the tests.
    wait: Duration,
    /// [`fs::File::try_lock`], but in the tests: no file system there refuses a lock.
    lock: Lock,
}

/// The file that says what was erased, beside the pieces' folders.
const ERASED: &str = "erased.json";

/// When sessions were erased, in ms since the computer started: a clock nobody sets.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Erased {
    /// The system's name for that start.
    boot: String,
    /// Those of every piece.
    #[serde(default)]
    all: Option<u64>,
    /// Those of one, by its id.
    #[serde(default)]
    pieces: BTreeMap<String, u64>,
}

impl Erased {
    fn of(&self, piece: &str) -> Option<u64> {
        self.all.max(self.pieces.get(piece).copied())
    }
}

/// The system's name for this start of the computer, empty when it says none.
fn boot() -> String {
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
    boot.trim().to_owned()
}

/// The turn to erase, had before anything is: what it is part of may be given up until then.
pub struct Erasing {
    store: Store,
    _turn: Turn,
}

impl Erasing {
    /// [`Store::erase`].
    pub fn erase(&self, piece: &str) -> io::Result<()> {
        let folder = self.store.folder(piece)?;
        // First: a window that finds its file gone looks at it.
        let marked = self.store.mark_erased(Some(piece));
        marked.and(Store::erase_folder(&folder))
    }
}

/// The turn to begin a file or to erase, over when it goes.
struct Turn(fs::File);

impl Drop for Turn {
    fn drop(&mut self) {
        // Not only closed: a program spawned meanwhile holds a copy of it until it starts.
        self.0.unlock().ok();
    }
}

/// A session's file, without what it holds.
struct Kept {
    /// What its name begins with ([`place`]).
    place: u64,
    path: PathBuf,
    len: u64,
}

/// The place of a session's file among the others, by its name: when it began, or a little after the one
/// before it ([`Store::name_after`]). None for another file.
fn place(path: &Path) -> Option<u64> {
    let ours = path.extension().is_some_and(|it| it == EXTENSION);
    let name = path.file_name()?.to_str().filter(|_| ours)?;
    name.split('-').next()?.parse().ok()
}

impl Store {
    /// The store of the data folder, `None` when there is no home to keep it in.
    pub fn open() -> Option<Self> {
        Some(Self::at(paths::sessions()?))
    }

    pub fn at(root: PathBuf) -> Self {
        Self {
            root,
            most: MOST,
            wait: WAIT,
            lock: fs::File::try_lock,
        }
    }

    /// The same, which waits for another window no longer than this.
    #[cfg(test)]
    pub fn waiting(self, wait: Duration) -> Self {
        Self { wait, ..self }
    }

    /// Waits until no window begins a file nor erases, for [`WAIT`] at most.
    fn turn(&self) -> io::Result<Turn> {
        let until = Instant::now() + self.wait;
        loop {
            config::private_folder(&self.root)?;
            let folder = fs::File::open(&self.root)?;
            // Where folders cannot be locked, each goes on: the two at once are rare.
            if !matches!((self.lock)(&folder), Err(fs::TryLockError::WouldBlock)) {
                return Ok(Turn(folder));
            }
            if Instant::now() >= until {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "another Gamme does not finish with the sessions",
                ));
            }
            std::thread::sleep(LOOK);
        }
    }

    fn folder(&self, piece: &str) -> io::Result<PathBuf> {
        if library::is_id(piece) {
            return Ok(self.root.join(piece));
        }
        let why = format!("{piece:?} is not a piece's id");
        Err(io::Error::new(io::ErrorKind::InvalidInput, why))
    }

    /// What was erased since the computer started.
    fn erased(&self) -> io::Result<Erased> {
        let boot = boot();
        let read = match fs::read(self.root.join(ERASED)) {
            Ok(bytes) => serde_json::from_slice(&bytes).ok(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error),
        };
        // What is played now was not before the computer started.
        let read = read.filter(|erased: &Erased| erased.boot == boot);
        Ok(read.unwrap_or(Erased {
            boot,
            ..Erased::default()
        }))
    }

    /// Says that `piece`, or every one, is erased now: what a window has not written yet of what was
    /// played before never is.
    fn mark_erased(&self, piece: Option<&str>) -> io::Result<()> {
        let mut erased = self.erased().unwrap_or_else(|_| Erased {
            boot: boot(),
            ..Erased::default()
        });
        match piece {
            Some(piece) => {
                erased.pieces.insert(piece.to_owned(), up());
            }
            None => erased.all = Some(up()),
        }
        config::write_private(&self.root, ERASED, &serde_json::to_vec(&erased)?)
    }

    /// What the name of a file made now begins with: `epoch`, when its session begins, or right after
    /// the last of those there are, whatever their piece, when the clock says no later. It was wrong
    /// then or it is now: the names are in the order the files were made all the same. A name from
    /// [`BEYOND`] on is not followed, as nothing could come after the highest, unless a Gamme gave it: it
    /// came there one by one, after a file named by hand just below. A folder that cannot be listed is
    /// passed over: what is played is kept before its place is.
    fn name_after(&self, epoch: u64) -> u64 {
        let pieces = self.pieces().unwrap_or_default();
        let files = pieces.iter().filter_map(|piece| fs::read_dir(piece).ok());
        let files = files.flatten().filter_map(Result::ok);
        let places = files.filter_map(|file| Some((place(&file.path())?, file.path())));
        let mut places: Vec<(u64, PathBuf)> = places.collect();
        places.sort_unstable();
        // The last first: no more files are read than it takes to find it.
        let mut places = places.into_iter().rev();
        let last = places.find(|(place, path)| *place < BEYOND || was_given(path, *place));
        last.map_or(epoch, |(last, _)| epoch.max(last.saturating_add(1)))
    }

    /// A file for a session that begins at `began`, made in the [`Store::turn`] of this window.
    fn create(&self, about: &About, setting: &Setting, began: Stamp) -> io::Result<Open> {
        static CREATED: AtomicU64 = AtomicU64::new(0);
        let folder = self.folder(&about.piece)?;
        config::private_folder(&self.root)?;
        config::private_folder(&folder)?;
        let place = self.name_after(began.epoch);
        let (file, path, hold) = loop {
            let count = CREATED.fetch_add(1, Relaxed);
            let process = std::process::id();
            let path = folder.join(format!("{place}-{process}-{count}.{EXTENSION}"));
            let mut options = fs::OpenOptions::new();
            match options.write(true).create_new(true).mode(0o600).open(&path) {
                Ok(file) => {
                    // Another window that makes room may have taken it before it was locked. Where
                    // files cannot be locked, none does. A lock that fails this once is tried again
                    // ([`Writer::save`]).
                    let lock = (self.lock)(&file);
                    let taken = matches!(lock, Err(fs::TryLockError::WouldBlock));
                    if !taken && file.metadata()?.nlink() > 0 {
                        let is_had = lock.is_ok();
                        break (file, path, if is_had { Hold::Held } else { Hold::Free });
                    }
                    fs::remove_file(&path).ok();
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        };
        let name = path.file_stem().unwrap_or_default().to_string_lossy();
        let mut open = Open {
            id: format!("{}/{name}", about.piece),
            file,
            hold: Arc::new(Mutex::new(hold)),
            began: began.at,
            len: 0,
            last: began,
        };
        let mut lines = Vec::new();
        let head = Line::Session(Head {
            version: FORMAT,
            app: env!("GAMME_VERSION_NUMBER").to_owned(),
            piece: about.piece.clone(),
            file: about.file.clone(),
            started: began.epoch,
            bars: about.bars.clone(),
            written: about.written.clone(),
            ends: true,
            place: (place >= BEYOND).then_some(place),
        });
        add_line(&mut lines, &head)?;
        let setting = setting.clone();
        add_line(&mut lines, &Line::Setting { at: 0, setting })?;
        if let Err(error) = open.add(&lines) {
            // Tried again, it would leave one more each time.
            fs::remove_file(&path).ok();
            return Err(error);
        }
        // Its name, on the disk too.
        for folder in [&folder, &self.root] {
            fs::File::open(folder).and_then(|it| it.sync_all()).ok();
        }
        Ok(open)
    }

    /// The files of a piece's folder, the oldest session first.
    fn kept(folder: &Path) -> io::Result<Vec<Kept>> {
        let entries = match fs::read_dir(folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let mut kept: Vec<Kept> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let path = entry.path();
                let about = entry.metadata().ok().filter(fs::Metadata::is_file)?;
                Some(Kept {
                    place: place(&path)?,
                    len: about.len(),
                    path,
                })
            })
            .collect();
        kept.sort_by(|a, b| (a.place, &a.path).cmp(&(b.place, &b.path)));
        Ok(kept)
    }

    fn pieces(&self) -> io::Result<Vec<PathBuf>> {
        let entries = match fs::read_dir(&self.root) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            entries => entries?,
        };
        let folders = entries.filter_map(Result::ok).filter(|entry| {
            let is_piece = entry.file_name().to_str().is_some_and(library::is_id);
            is_piece && entry.file_type().is_ok_and(|kind| kind.is_dir())
        });
        Ok(folders.map(|entry| entry.path()).collect())
    }

    /// Removes the oldest sessions past the room they may take (see the module), never the one that
    /// begins, `begun` ([`Open::id`]): it may not be locked yet. Best effort: tried again at the next
    /// session.
    fn make_room(&self, begun: &str) {
        let begun = self.root.join(format!("{begun}.{EXTENSION}"));
        let pieces = self.pieces().unwrap_or_default();
        let kept = pieces.iter().filter_map(|piece| Self::kept(piece).ok());
        let mut kept: Vec<Kept> = kept.flatten().collect();
        let size = |kept: &[Kept]| {
            kept.iter()
                .fold(0_u64, |sum, it| sum.saturating_add(it.len))
        };
        if size(&kept) <= self.most {
            return;
        }
        // Another version's are not ours to count nor to remove.
        kept.retain_mut(|it| {
            let place = place_to_go(it);
            it.place = place.unwrap_or(it.place);
            place.is_some()
        });
        kept.sort_by_key(|it| it.place);
        let mut left = size(&kept);
        for it in &kept {
            if left <= self.most {
                break;
            }
            if it.path == begun {
                continue;
            }
            // To be written, though nothing is: NFS locks no other.
            let mut options = fs::OpenOptions::new();
            let Ok(file) = options.read(true).write(true).open(&it.path) else {
                continue;
            };
            // Being written, or it may be where files cannot be locked. Held until it is removed, no
            // other window begins to write it.
            if (self.lock)(&file).is_err() {
                continue;
            }
            match fs::remove_file(&it.path) {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    eprintln!("gamme: an old session is not removed: {error}");
                }
                _ => left = left.saturating_sub(it.len),
            }
        }
    }

    /// The ids of the pieces that have sessions, in order.
    pub fn recorded(&self) -> io::Result<Vec<String>> {
        let folders = self.pieces()?.into_iter();
        let names = folders.filter_map(|it| Some(it.file_name()?.to_str()?.to_owned()));
        let mut ids: Vec<String> = names.collect();
        ids.sort();
        Ok(ids)
    }

    /// Each session of a piece with the name of its file, the oldest first, read as it is come to; none
    /// of one erased since it was listed. No lock is taken: a window that begins or writes one never
    /// finds it held.
    pub fn each(
        &self,
        piece: &str,
    ) -> io::Result<impl Iterator<Item = (String, Result<Session, Unread>)> + use<>> {
        let kept = Self::kept(&self.folder(piece)?)?;
        Ok(kept.into_iter().filter_map(|it| {
            let name = it.path.file_name().unwrap_or_default().to_string_lossy();
            match read(&it.path) {
                Err(Unread::Damaged(error)) if error.kind() == io::ErrorKind::NotFound => None,
                session => Some((name.into_owned(), session)),
            }
        }))
    }

    /// The past sessions of a piece, and what was said of its bars each day. The bars are those of
    /// `file` (a sum) only when one is given: another version's may be others. `day_of` is the day of
    /// a moment (ms since the epoch); a session is of the day it began.
    pub fn past<D: Ord>(
        &self,
        piece: &str,
        file: Option<&str>,
        day_of: impl Fn(u64) -> D,
    ) -> io::Result<Past<D>> {
        let mut past = Past {
            sessions: Vec::new(),
            days: BTreeMap::new(),
            newer: 0,
            unread: 0,
        };
        let mut days: BTreeMap<D, BTreeMap<u32, Bar>> = BTreeMap::new();
        for (name, session) in self.each(piece)? {
            let session = match session {
                Ok(session) => session,
                Err(Unread::Newer) => {
                    past.newer += 1;
                    continue;
                }
                Err(Unread::Damaged(_)) => {
                    past.unread += 1;
                    continue;
                }
            };
            if file.is_none_or(|file| file == session.about.file) {
                session.add_bars(days.entry(day_of(session.started)).or_default());
            }
            past.sessions.push(session.glance(name));
        }
        days.retain(|_, bars| !bars.is_empty());
        let bars = |(day, bars): (D, BTreeMap<u32, Bar>)| (day, bars.into_values().collect());
        past.days = days.into_iter().map(bars).collect();
        Ok(past)
    }

    /// One session, note by note: `name` is its [`Glance::name`].
    pub fn session(&self, piece: &str, name: &str) -> Result<Session, Unread> {
        let folder = self.folder(piece)?;
        let kept = Self::kept(&folder)?;
        let it = kept
            .iter()
            .find(|it| it.path.file_name() == Some(name.as_ref()));
        read(
            &it.ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?
                .path,
        )
    }

    /// Erases every session of a piece, those that cannot be read and a newer version's included: the
    /// player asked for it. Final: what any window played before and has not written yet never is, and
    /// one being recorded goes on in a new file with what comes after. The stars, the best scores and
    /// the parts learnt are elsewhere (`progress.rs`). The error is the first one, the rest erased
    /// all the same; but nothing is when another window does not give its turn.
    pub fn erase(&self, piece: &str) -> io::Result<()> {
        self.folder(piece)?;
        self.erasing()?.erase(piece)
    }

    /// Waits for the turn to erase, as [`Store::erase`] does.
    pub fn erasing(&self) -> io::Result<Erasing> {
        let _turn = self.turn()?;
        let store = self.clone();
        Ok(Erasing { store, _turn })
    }

    /// [`Store::erase`], of every piece.
    pub fn erase_all(&self) -> io::Result<()> {
        let _turn = self.turn()?;
        let marked = self.mark_erased(None);
        let erased: Vec<_> = self
            .pieces()?
            .iter()
            .map(|it| Self::erase_folder(it))
            .collect();
        marked.and(erased.into_iter().collect())
    }

    fn erase_folder(folder: &Path) -> io::Result<()> {
        // What a link leads to is not Gamme's.
        if folder.is_symlink() {
            return Err(io::Error::other(
                "the piece's sessions are a link: left as they are",
            ));
        }
        let entries = match fs::read_dir(folder) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            entries => entries?,
        };
        let mut erased = Ok(());
        for entry in entries {
            let removed = entry.and_then(|entry| fs::remove_file(entry.path()));
            match removed {
                Err(error) if error.kind() != io::ErrorKind::NotFound => {
                    erased = erased.and(Err(error));
                }
                _ => {}
            }
        }
        // Not when a session began there meanwhile.
        fs::remove_dir(folder).ok();
        erased
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::os::unix::fs::PermissionsExt as _;
    use std::sync::atomic::AtomicBool;

    use super::*;
    use crate::judge::{Judge, Moment, Windows, expected};
    use crate::timeline::{self, Timeline};

    const ID: &str = "0123456789abcdef01234567";
    const OTHER: &str = "fedcba9876543210fedcba98";
    const HOUR: u64 = 60 * 60 * 1_000;

    fn store() -> (tempfile::TempDir, Store) {
        let home = tempfile::tempdir().unwrap();
        let store = Store::at(home.path().join("gamme/sessions"));
        (home, store)
    }

    #[test]
    fn the_session_is_named_once_it_is_on_the_disk() {
        let (_home, store) = store();
        let mut recorder = Recorder::start(store.clone(), about(ID), both()).unwrap();
        // Nothing is played: there is none to name.
        let nothing = recorder.written();
        recorder.bar(0);
        let session = recorder.written();
        let soon = Duration::from_secs(60);
        let id = session.recv_timeout(soon).unwrap();
        let (piece, name) = id.split_once('/').unwrap();
        assert_eq!(piece, ID);
        let kept = store.session(ID, &format!("{name}.{EXTENSION}")).unwrap();
        assert_eq!(kept.measures.len(), 1, "named before it was written");
        assert!(nothing.recv_timeout(soon).is_err());
        // Left right after, it is written at once.
        recorder.bar(1);
        let last = recorder.written();
        drop(recorder);
        assert_eq!(last.recv_timeout(soon).as_ref(), Ok(&id));
    }

    /// Four measures, the first two repeated.
    fn about(piece: &str) -> About {
        About {
            piece: piece.into(),
            file: "aa".into(),
            bars: ["1", "2", "1", "2", "3"].map(String::from).into(),
            written: vec![0, 1, 0, 1, 2],
        }
    }

    fn both() -> Setting {
        Setting {
            hands: Playing::Both,
            speed: 50,
            wait: false,
            piano: true,
            looped: Vec::new(),
            step: None,
        }
    }

    fn note(key: u8, measure: u32, hand: Option<Hand>, grade: Option<Grade>) -> Note {
        Note {
            at: 0,
            key,
            velocity: (grade != Some(Grade::Missed)).then_some(64),
            measure,
            run: 0,
            pass: 0,
            ms: u64::from(measure) * 2_000,
            hand,
            grade,
            offset: None,
        }
    }

    /// Tells a writer what happens, `ms` after the piece was opened at `epoch`.
    struct Told {
        writer: Writer,
        opened: Instant,
        epoch: u64,
        up: u64,
    }

    impl Told {
        fn to(store: &Store, piece: &str, epoch: u64) -> Self {
            Self {
                writer: Writer::new(store.clone(), about(piece), both()).unwrap(),
                opened: Instant::now(),
                epoch,
                up: up(),
            }
        }

        fn say(&mut self, ms: u64, what: What) {
            let stamp = Stamp {
                at: self.opened + Duration::from_millis(ms),
                epoch: self.epoch + ms,
                up: self.up + ms,
            };
            self.writer.hear(Said { stamp, what });
        }

        fn note(&mut self, ms: u64, note: Note) {
            self.say(ms, What::Note(note));
        }

        fn save(&mut self) {
            self.writer.save().unwrap();
        }
    }

    /// A session of `notes` right notes, a second apart, written and over.
    fn session(store: &Store, piece: &str, epoch: u64, notes: u8) {
        let mut told = Told::to(store, piece, epoch);
        for key in 0..notes {
            let right = note(key, 0, Some(Hand::Right), Some(Grade::Perfect));
            told.note(u64::from(key) * 1_000, right);
        }
        told.save();
    }

    fn past(store: &Store, piece: &str) -> Past<u64> {
        store.past(piece, None, |ms| ms / (24 * HOUR)).unwrap()
    }

    fn files(store: &Store, piece: &str) -> Vec<PathBuf> {
        let kept = Store::kept(&store.root.join(piece)).unwrap();
        kept.into_iter().map(|it| it.path).collect()
    }

    /// The only session of a piece, note by note.
    fn only(store: &Store, piece: &str) -> Session {
        let past = past(store, piece);
        assert_eq!(past.sessions.len(), 1, "one session: {past:?}");
        store.session(piece, &past.sessions[0].name).unwrap()
    }

    #[test]
    fn a_session_played_is_read_back_note_for_note_as_the_game_judged_it() {
        let (_home, store) = store();
        // Two hands, a chord of both each second for eight seconds.
        let notes = (0..16_u8).map(|at| timeline::Note {
            key: if at % 2 == 0 { 72 } else { 48 } + at / 2,
            velocity: 80,
            on_ms: f64::from(at / 2) * 1_000. + 1_000.,
            off_ms: f64::from(at / 2) * 1_000. + 1_500.,
            hand: if at % 2 == 0 { Hand::Right } else { Hand::Left },
            part: 0,
            measure: 0,
            element: None,
        });
        let measures = (0..5).map(|at| f64::from(at) * 2_000.).collect();
        let timeline = Timeline::new(notes.collect(), measures, 10_000.);
        let mut judge = Judge::new(
            expected(&timeline, Playing::Both),
            (0..5).map(|at| f64::from(at) * 2_000.).collect(),
            10_000.,
            Windows::DEFAULT,
            0.,
        );
        let moment = |ms: f64| Moment {
            seeks: 0,
            ms,
            published_ms: ms,
            speed: 1.,
            wait: false,
            playing: ms < 10_000.,
        };
        // The made-up keyboard: on time, good, late, too early, a wrong key, and the rest never struck.
        let keys = [
            (72, 1_010., 90),
            (48, 1_090., 70),
            (49, 2_000., 61),
            (73, 2_200., 60),
            (74, 2_800., 62),
            (50, 3_000., 63),
            (100, 3_400., 64),
            (75, 4_000., 65),
        ];
        let mut recorder = Recorder::start(store.clone(), about(ID), both()).unwrap();
        let hand = |judgement: &Judgement, early: Option<Early>| {
            let note = judgement.note.or(early.map(|early| early.note));
            note.map(|at| timeline.notes()[at].hand)
        };
        let mut said = Vec::new();
        judge.at(moment(0.));
        for (key, ms, velocity) in keys {
            for missed in judge.at(moment(ms)).to_vec() {
                recorder.judged(&missed, None, 0, hand(&missed, None), None);
                said.push((missed, None, None));
            }
            let judgement = judge.strike(key, moment(ms)).unwrap();
            let run = judge.run();
            let early = run.early(run.judgements().len() - 1).copied();
            let struck = Some((velocity, Instant::now()));
            let hand = hand(&judgement, early);
            recorder.judged(&judgement, early.as_ref(), 0, hand, struck);
            said.push((judgement, early, Some(velocity)));
        }
        for missed in judge.at(moment(10_000.)).to_vec() {
            recorder.judged(&missed, None, 0, hand(&missed, None), None);
            said.push((missed, None, None));
        }
        recorder.close().recv_blocking().unwrap_err();

        let read = only(&store, ID);
        assert_eq!(read.about, about(ID));
        assert_eq!(read.settings, [(0, both())]);
        assert_eq!(read.unread, 0);
        assert_eq!(read.notes.len(), said.len());
        for (note, (judgement, early, velocity)) in read.notes.iter().zip(&said) {
            assert_eq!(note.key, judgement.key);
            assert_eq!(note.velocity, *velocity);
            assert_eq!(note.grade, Some(judgement.grade));
            assert_eq!(note.pass, judgement.pass);
            assert_eq!(note.hand, hand(judgement, *early));
            if early.is_some() {
                continue;
            }
            assert_eq!(note.measure, judgement.measure);
            assert_eq!(note.ms, judgement.at_ms.round() as u64);
            let offset = judgement.offset_ms.map(|offset| offset.round() as i32);
            assert_eq!(note.offset, offset);
        }
        // Every judgement of the game was in it, none its own.
        assert_eq!(said.len(), judge.run().judgements().len());
        for grade in [
            Grade::Perfect,
            Grade::Good,
            Grade::Late,
            Grade::Missed,
            Grade::Wrong,
        ] {
            assert!(
                read.notes.iter().any(|note| note.grade == Some(grade)),
                "{grade:?}"
            );
        }
        // Too early for its note, which it says: wrong for the game all the same, and the note missed.
        let of_it = read.notes.iter().filter(|note| note.key == 74);
        let of_it: Vec<_> = of_it.map(|it| (it.grade, it.ms, it.offset)).collect();
        assert_eq!(
            of_it,
            [
                (Some(Grade::Wrong), 3_000, Some(-200)),
                (Some(Grade::Missed), 3_000, None),
            ]
        );
        let counts = past(&store, ID).sessions[0].counts;
        assert_eq!((counts.early, counts.wrong), (1, 1));
        let bar = &past(&store, ID).days.into_values().next().unwrap()[1];
        assert_eq!((bar.right.early, bar.either.early), (1, 0));
    }

    #[test]
    fn what_is_said_missed_as_the_piano_goes_is_not() {
        let (_home, store) = store();
        let mut told = Told::to(&store, ID, HOUR);
        let missed = || note(60, 0, Some(Hand::Right), Some(Grade::Missed));
        told.note(0, missed());
        told.note(1_000, note(62, 0, Some(Hand::Right), Some(Grade::Late)));
        told.note(1_100, missed());
        // What is written meanwhile leaves the last moments for later.
        let now = told.opened + Duration::from_millis(1_150);
        told.writer.save_settled(now).unwrap();
        assert_eq!(only(&store, ID).notes.len(), 1);
        let alone = Setting {
            piano: false,
            ..both()
        };
        told.say(1_200, What::Setting(alone));
        told.save();
        let notes = only(&store, ID).notes;
        let grades: Vec<_> = notes.iter().map(|it| it.grade).collect();
        assert_eq!(grades, [Some(Grade::Missed), Some(Grade::Late)]);
    }

    #[test]
    fn a_session_says_when_it_was_how_long_and_how_it_was_played() {
        let (_home, store) = store();
        let mut told = Told::to(&store, ID, 5 * HOUR);
        // The piece is opened, and played three seconds later, right hand first.
        let right = Setting {
            hands: Playing::Right,
            step: Some(Step {
                passage: "1-2".into(),
                step: 0,
            }),
            looped: vec![(0, 1)],
            wait: true,
            ..both()
        };
        told.say(1_000, What::Setting(right.clone()));
        told.say(3_000, What::Bar(0));
        told.note(3_000, note(60, 0, Some(Hand::Right), Some(Grade::Perfect)));
        told.say(8_000, What::Bar(1));
        // A pause of two minutes counts for half of one.
        let faster = Setting {
            speed: 75,
            ..both()
        };
        told.say(128_000, What::Setting(faster.clone()));
        told.say(129_000, What::Bar(2));
        told.note(130_000, note(60, 2, Some(Hand::Right), Some(Grade::Late)));
        // Set and not played.
        told.say(
            131_000,
            What::Setting(Setting {
                speed: 100,
                ..both()
            }),
        );
        told.save();
        let glance = past(&store, ID).sessions.remove(0);
        assert_eq!(glance.started, 5 * HOUR + 3_000);
        assert_eq!(glance.ended, 5 * HOUR + 131_000);
        assert_eq!(glance.played, 5_000 + 30_000 + 3_000);
        assert_eq!(glance.hands, [Playing::Right, Playing::Both]);
        assert_eq!(glance.speeds, [50, 75]);
        assert_eq!(glance.bars, ["1", "2"]);
        assert_eq!(glance.file, "aa");
        assert!(glance.judged);
        let settings = only(&store, ID).settings;
        assert_eq!(settings[..2], [(0, right), (125_000, faster)]);
    }

    #[test]
    fn the_notes_are_counted_by_day_bar_and_hand_a_repeated_bar_once() {
        let (_home, store) = store();
        let (right, left) = (Some(Hand::Right), Some(Hand::Left));
        let day = 24 * HOUR;
        let mut told = Told::to(&store, ID, 10 * day);
        // The first bar, then the same one repeated.
        told.note(0, note(60, 0, right, Some(Grade::Perfect)));
        told.note(1, note(62, 0, right, Some(Grade::Good)));
        told.note(2, note(60, 2, right, Some(Grade::Missed)));
        told.note(3, note(40, 2, left, Some(Grade::Late)));
        told.note(4, note(99, 2, None, Some(Grade::Wrong)));
        // A key the game says nothing of.
        told.note(5, note(98, 2, None, None));
        told.note(6, note(64, 4, left, Some(Grade::Missed)));
        told.save();
        session(&store, ID, 11 * day, 3);
        let past = past(&store, ID);
        let first = Bar {
            name: "1".into(),
            right: Counts {
                right: 2,
                missed: 1,
                ..Counts::default()
            },
            left: Counts {
                late: 1,
                ..Counts::default()
            },
            either: Counts {
                wrong: 1,
                ..Counts::default()
            },
            ..Bar::default()
        };
        let last = Bar {
            name: "3".into(),
            first: 4,
            left: Counts {
                missed: 1,
                ..Counts::default()
            },
            ..Bar::default()
        };
        let next = Bar {
            name: "1".into(),
            right: Counts {
                right: 3,
                ..Counts::default()
            },
            ..Bar::default()
        };
        let days = BTreeMap::from([(10, vec![first, last]), (11, vec![next])]);
        assert_eq!(past.days, days);
        // Where in the performance each was is kept.
        let read = store.session(ID, &past.sessions[0].name).unwrap();
        assert_eq!(read.notes[2].measure, 2);
        assert_eq!(read.bar(2), "1");
        // Another version of the file has other bars.
        let other = store.past(ID, Some("bb"), |ms| ms / day).unwrap();
        assert_eq!((other.sessions.len(), other.days.len()), (2, 0));
    }

    #[test]
    fn a_piece_that_prints_no_bar_has_them_counted_from_one() {
        let (_home, store) = store();
        let about = About {
            bars: Vec::new(),
            written: Vec::new(),
            ..about(ID)
        };
        let mut told = Told::to(&store, ID, HOUR);
        told.writer = Writer::new(store.clone(), about, both()).unwrap();
        told.note(0, note(60, 6, Some(Hand::Left), Some(Grade::Late)));
        told.save();
        let past = past(&store, ID);
        assert_eq!(past.sessions[0].bars, ["7"]);
        assert_eq!(past.days[&0][0].name, "7");
    }

    #[test]
    fn two_bars_of_the_same_number_are_not_one() {
        let (_home, store) = store();
        // The numbers start again at the second part, whose first bar is repeated.
        let about = About {
            bars: ["1", "2", "1", "1"].map(String::from).into(),
            written: vec![0, 1, 2, 2],
            ..about(ID)
        };
        let mut told = Told::to(&store, ID, HOUR);
        told.writer = Writer::new(store.clone(), about, both()).unwrap();
        let right = Some(Hand::Right);
        told.note(0, note(60, 0, right, Some(Grade::Perfect)));
        told.note(1, note(60, 2, right, Some(Grade::Late)));
        told.note(2, note(60, 3, right, Some(Grade::Missed)));
        told.save();
        let past = past(&store, ID);
        let bars = past.days[&0].iter();
        let bars: Vec<_> = bars
            .map(|it| {
                (
                    &*it.name,
                    it.first,
                    it.right.right,
                    it.right.late,
                    it.right.missed,
                )
            })
            .collect();
        assert_eq!(bars, [("1", 0, 1, 0, 0), ("1", 2, 0, 1, 1)]);
        assert_eq!(past.sessions[0].bars, ["1", "1"]);
    }

    /// What was played before `erase`, written or not, and what is played after.
    fn erased_while_playing(erase: impl FnOnce(&Store), written: bool) {
        let (_home, store) = store();
        let mut told = Told::to(&store, ID, HOUR);
        let right = |key| note(key, 0, Some(Hand::Right), Some(Grade::Perfect));
        told.note(0, right(60));
        if written {
            told.save();
            told.note(0, right(61));
        }
        let slow = Setting {
            speed: 25,
            ..both()
        };
        told.say(0, What::Setting(slow.clone()));
        erase(&store);
        // Said after, of a note due before.
        told.note(200, note(62, 0, Some(Hand::Right), Some(Grade::Missed)));
        told.save();
        assert_eq!(past(&store, ID).sessions.len(), 0);
        told.note(60_000, right(63));
        told.save();
        let read = only(&store, ID);
        let keys: Vec<_> = read.notes.iter().map(|it| it.key).collect();
        assert_eq!(keys, [63]);
        assert_eq!(read.settings, [(0, slow)]);
    }

    #[test]
    fn what_was_played_and_not_written_when_the_piece_is_erased_never_comes_back() {
        erased_while_playing(|store| store.erase(ID).unwrap(), false);
    }

    #[test]
    fn what_was_played_since_the_last_save_when_all_is_erased_never_comes_back() {
        erased_while_playing(|store| store.erase_all().unwrap(), true);
    }

    #[test]
    fn what_a_recorder_was_told_before_an_erase_never_comes_back() {
        let (_home, store) = store();
        let mut recorder = Recorder::start(store.clone(), about(ID), both()).unwrap();
        let struck = |at| Some((64, at));
        let right = Judgement {
            grade: Grade::Perfect,
            ..missed()
        };
        recorder.judged(&right, None, 0, Some(Hand::Right), struck(Instant::now()));
        let before = Instant::now();
        store.erase(ID).unwrap();
        // Struck before, told after.
        recorder.judged(&right, None, 0, Some(Hand::Right), struck(before));
        std::thread::sleep(Duration::from_millis(20));
        let after = Judgement { key: 72, ..right };
        recorder.judged(&after, None, 0, Some(Hand::Right), struck(Instant::now()));
        recorder.close().recv_blocking().unwrap_err();
        let keys: Vec<_> = only(&store, ID).notes.iter().map(|it| it.key).collect();
        assert_eq!(keys, [72]);
    }

    #[test]
    fn erasing_a_piece_takes_nothing_of_another_nor_of_what_comes_once_the_clock_is_set_back() {
        let (_home, store) = store();
        let right = |key| note(key, 0, Some(Hand::Right), Some(Grade::Perfect));
        let mut told = Told::to(&store, ID, 5 * HOUR);
        let mut other = Told::to(&store, OTHER, 5 * HOUR);
        told.note(0, right(60));
        other.note(0, right(61));
        store.erase(ID).unwrap();
        told.epoch = HOUR;
        told.note(60_000, right(62));
        told.save();
        other.save();
        let keys = |piece| -> Vec<u8> {
            let read = only(&store, piece);
            read.notes.iter().map(|it| it.key).collect()
        };
        assert_eq!((keys(ID), keys(OTHER)), (vec![62], vec![61]));
    }

    #[test]
    fn an_erase_that_cannot_have_its_turn_says_so_and_erases_nothing() {
        let (_home, mut store) = store();
        session(&store, ID, HOUR, 2);
        store.wait = Duration::from_millis(20);
        let turn = store.turn().unwrap();
        let refused = store.erase(ID).map_err(|error| error.kind());
        assert_eq!(refused, Err(io::ErrorKind::TimedOut));
        assert_eq!(past(&store, ID).sessions.len(), 1);
        drop(turn);
        store.erase(ID).unwrap();
        assert_eq!(past(&store, ID).sessions.len(), 0);
    }

    /// A judgement as the game makes it of a note never struck.
    fn missed() -> Judgement {
        Judgement {
            grade: Grade::Missed,
            key: 60,
            note: Some(0),
            measure: 1,
            pass: 0,
            offset_ms: None,
            timed: true,
            speed: 0.5,
            at_ms: 2_000.,
        }
    }

    #[test]
    fn without_a_piano_nothing_is_missed_and_the_session_says_nothing_was_judged() {
        let (_home, store) = store();
        let alone = Setting {
            piano: false,
            ..both()
        };
        let mut recorder = Recorder::start(store.clone(), about(ID), alone.clone()).unwrap();
        recorder.bar(0);
        recorder.bar(1);
        recorder.judged(&missed(), None, 0, Some(Hand::Right), None);
        // The computer played: nor is it a miss with a piano there.
        let listens = Setting {
            hands: Playing::Listen,
            ..both()
        };
        recorder.set(listens.clone());
        recorder.judged(&missed(), None, 0, Some(Hand::Right), None);
        recorder.close().recv_blocking().unwrap_err();
        let past = past(&store, ID);
        let glance = &past.sessions[0];
        assert!(!glance.judged);
        assert_eq!(glance.counts, Counts::default());
        assert_eq!(glance.bars, ["1", "2"]);
        assert!(past.days.is_empty());
        let read = only(&store, ID);
        assert!(read.notes.is_empty());
        let settings: Vec<_> = read.settings.into_iter().map(|it| it.1).collect();
        assert_eq!(settings, [alone, listens]);
    }

    #[test]
    fn a_wrong_key_is_of_the_only_hand_played_and_of_none_when_both_are() {
        let (_home, store) = store();
        let left = Setting {
            hands: Playing::Left,
            ..both()
        };
        let mut recorder = Recorder::start(store.clone(), about(ID), left).unwrap();
        let wrong = Judgement {
            grade: Grade::Wrong,
            note: None,
            ..missed()
        };
        recorder.judged(&wrong, None, 0, None, Some((50, Instant::now())));
        recorder.set(both());
        // Another judge counts its runs from 0: not the same run.
        recorder.judge_anew();
        recorder.judged(&wrong, None, 0, None, Some((50, Instant::now())));
        recorder.unjudged(61, 40, Instant::now(), 1, 2_100.4);
        recorder.close().recv_blocking().unwrap_err();
        let notes = only(&store, ID).notes;
        let said: Vec<_> = notes.iter().map(|it| (it.hand, it.run, it.grade)).collect();
        assert_eq!(
            said,
            [
                (Some(Hand::Left), 0, Some(Grade::Wrong)),
                (None, 1, Some(Grade::Wrong)),
                (None, 1, None),
            ]
        );
        assert_eq!((notes[2].velocity, notes[2].ms), (Some(40), 2_100));
    }

    #[test]
    fn what_was_played_is_on_the_disk_while_the_piece_is_still_open() {
        let (_home, store) = store();
        let every = Duration::from_millis(20);
        let mut recorder = Recorder::saving_every(every, store.clone(), about(ID), both()).unwrap();
        recorder.judged(&missed(), None, 0, Some(Hand::Right), None);
        // Read as another program would after a power cut: the recorder is never closed.
        let until = Instant::now() + Duration::from_secs(10);
        let missed_yet = || {
            let sessions = past(&store, ID).sessions;
            sessions.iter().any(|it| it.counts.missed > 0)
        };
        while !missed_yet() && Instant::now() < until {
            std::thread::sleep(every);
        }
        assert_eq!(only(&store, ID).notes.len(), 1);
        std::mem::forget(recorder);
    }

    #[test]
    fn a_file_cut_in_the_middle_of_a_line_keeps_all_that_comes_before() {
        let (_home, store) = store();
        session(&store, ID, HOUR, 10);
        let file = files(&store, ID).remove(0);
        let bytes = fs::read(&file).unwrap();
        fs::write(&file, &bytes[..bytes.len() - 20]).unwrap();
        let read = only(&store, ID);
        assert_eq!((read.notes.len(), read.unread), (9, 1));
    }

    #[test]
    fn a_line_that_cannot_be_read_costs_that_line_only() {
        let (_home, store) = store();
        session(&store, ID, HOUR, 10);
        let file = files(&store, ID).remove(0);
        let mut bytes = fs::read(&file).unwrap();
        let fifth = bytes.iter().enumerate().filter(|(_, b)| **b == b'\n');
        let fifth = fifth.map(|(at, _)| at).nth(5).unwrap();
        bytes[fifth + 3..fifth + 9].copy_from_slice(&[0, 0xff, 0, 0xff, 0, 0]);
        fs::write(&file, &bytes).unwrap();
        let read = only(&store, ID);
        assert_eq!((read.notes.len(), read.unread), (9, 1));
    }

    #[test]
    fn a_damaged_file_hides_none_of_the_others_and_stays_as_it_is() {
        let (_home, store) = store();
        session(&store, ID, HOUR, 2);
        session(&store, ID, 2 * HOUR, 3);
        let damaged = files(&store, ID).remove(0);
        fs::write(&damaged, b"\0\0\0 not a session").unwrap();
        fs::write(store.root.join(ID).join("7-7-7.jsonl"), b"").unwrap();
        session(&store, ID, 3 * HOUR, 4);
        let past = past(&store, ID);
        let right: Vec<_> = past.sessions.iter().map(|it| it.counts.right).collect();
        assert_eq!((right, past.unread), (vec![3, 4], 2));
        assert_eq!(fs::read(&damaged).unwrap(), b"\0\0\0 not a session");
    }

    #[test]
    fn a_file_of_a_newer_gamme_is_left_as_it_is_even_when_room_is_made() {
        let (_home, mut store) = store();
        session(&store, ID, HOUR, 2);
        let newer = store.root.join(ID).join("1-1-1.jsonl");
        let line = format!(
            "{{\"session\":{{\"version\":2,\"x\":\"{}\"}}}}\n",
            "y".repeat(5_000)
        );
        fs::write(&newer, &line).unwrap();
        store.most = 1;
        session(&store, ID, 2 * HOUR, 3);
        let past = past(&store, ID);
        assert_eq!(past.newer, 1);
        // Ours made the room: the oldest of them went.
        assert_eq!(past.sessions.len(), 1);
        assert_eq!(past.sessions[0].counts.right, 3);
        assert_eq!(fs::read_to_string(&newer).unwrap(), line);
    }

    #[test]
    fn two_windows_on_the_same_piece_lose_nothing() {
        let (_home, store) = store();
        let windows: Vec<_> = (0..2)
            .map(|_| {
                let store = store.clone();
                std::thread::spawn(move || {
                    // Opened at the same moment.
                    let mut told = Told::to(&store, ID, HOUR);
                    for at in 0..200 {
                        let right = note(60, 0, Some(Hand::Right), Some(Grade::Perfect));
                        told.note(at * 100, right);
                        told.save();
                    }
                })
            })
            .collect();
        for window in windows {
            window.join().unwrap();
        }
        let past = past(&store, ID);
        let right: Vec<_> = past.sessions.iter().map(|it| it.counts.right).collect();
        assert_eq!(right, [200, 200]);
        assert_eq!(past.days[&0][0].right.right, 400);
    }

    #[test]
    fn half_an_hour_without_anything_begins_another_session() {
        let (_home, store) = store();
        let mut told = Told::to(&store, ID, HOUR);
        let right = || note(60, 0, Some(Hand::Right), Some(Grade::Perfect));
        told.note(0, right());
        told.note(29 * 60_000, right());
        let slow = Setting {
            speed: 25,
            ..both()
        };
        told.say(29 * 60_000 + 1, What::Setting(slow.clone()));
        told.note(60 * 60_000, right());
        told.save();
        // The computer slept meanwhile: only its clock says so.
        told.epoch += 9 * HOUR;
        told.note(60 * 60_000 + 10, right());
        told.save();
        let past = past(&store, ID);
        let right: Vec<_> = past.sessions.iter().map(|it| it.counts.right).collect();
        assert_eq!(right, [2, 1, 1]);
        assert_eq!(past.sessions[1].started, 2 * HOUR);
        // It goes on as it was set.
        let next = store.session(ID, &past.sessions[1].name).unwrap();
        assert_eq!(next.settings, [(0, slow)]);
        assert_eq!(next.notes[0].at, 0);
    }

    #[test]
    fn a_session_too_long_for_a_file_goes_on_in_another() {
        let (_home, store) = store();
        let mut told = Told::to(&store, ID, HOUR);
        told.writer.largest = 600;
        for at in 0..40 {
            told.note(
                at * 100,
                note(60, 0, Some(Hand::Right), Some(Grade::Perfect)),
            );
            told.save();
        }
        let past = past(&store, ID);
        assert!(past.sessions.len() > 2, "{}", past.sessions.len());
        let right: u32 = past.sessions.iter().map(|it| it.counts.right).sum();
        assert_eq!(right, 40);
    }

    #[test]
    fn the_oldest_sessions_make_room_whatever_their_piece() {
        let (_home, mut store) = store();
        session(&store, OTHER, HOUR, 10);
        session(&store, ID, 2 * HOUR, 10);
        session(&store, OTHER, 3 * HOUR, 10);
        let size = fs::metadata(&files(&store, ID)[0]).unwrap().len();
        // Room for two and a half, and the one that begins is counted by its first lines.
        store.most = size * 5 / 2;
        session(&store, ID, 4 * HOUR, 10);
        let started = |piece: &str| -> Vec<u64> {
            let sessions = past(&store, piece).sessions;
            sessions.iter().map(|it| it.started / HOUR).collect()
        };
        assert_eq!((started(OTHER), started(ID)), (vec![3], vec![2, 4]));
    }

    /// Sessions of ten notes, one after the other, each of a piece at what the clock says (in hours),
    /// then room for all of them but one is made as another begins at `last`: when those left say they
    /// began, sorted.
    fn left_once_room_is_made(played: [(&str, u64); 3], last: u64) -> Vec<u64> {
        let (_home, mut store) = store();
        for (piece, hour) in played {
            session(&store, piece, hour * HOUR, 10);
        }
        // One that begins is counted by its first lines.
        let size = fs::metadata(&files(&store, ID)[0]).unwrap().len();
        store.most = size * 5 / 2;
        session(&store, ID, last * HOUR, 10);
        let left = [ID, OTHER].map(|piece| past(&store, piece).sessions);
        let mut left: Vec<_> = left.iter().flatten().map(|it| it.started / HOUR).collect();
        left.sort_unstable();
        left
    }

    #[test]
    fn an_old_session_dated_in_the_future_goes_before_those_played_since() {
        let left =
            left_once_room_is_made([(OTHER, 900_000), (ID, 500_000), (ID, 500_001)], 500_002);
        assert_eq!(left, [500_000, 500_001, 500_002]);
    }

    #[test]
    fn a_recent_session_dated_in_the_past_stays_when_an_old_one_goes() {
        let left = left_once_room_is_made([(ID, 500_000), (ID, 500_001), (OTHER, 1)], 500_002);
        assert_eq!(left, [1, 500_001, 500_002]);
    }

    #[test]
    fn room_is_made_where_only_a_file_open_to_be_written_is_locked() {
        use std::os::fd::AsRawFd as _;
        let (_home, mut store) = store();
        // As NFS does.
        store.lock = |file| {
            // SAFETY: it only reads how a file that is open was opened.
            let how = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL) };
            match how & libc::O_ACCMODE {
                libc::O_RDONLY => Err(fs::TryLockError::Error(io::Error::from_raw_os_error(
                    libc::EBADF,
                ))),
                _ => file.try_lock(),
            }
        };
        store.most = 1;
        session(&store, ID, HOUR, 2);
        session(&store, ID, 2 * HOUR, 3);
        let left = past(&store, ID).sessions;
        let right: Vec<_> = left.iter().map(|it| it.counts.right).collect();
        assert_eq!(right, [3], "the old one is kept");
    }

    #[test]
    fn no_session_makes_room_where_it_cannot_be_told_whether_it_is_recorded() {
        let (_home, mut store) = store();
        // As some network folders answer.
        store.lock = |_| Err(fs::TryLockError::Error(io::ErrorKind::Unsupported.into()));
        store.most = 1;
        let mut told = Told::to(&store, ID, HOUR);
        told.note(0, note(60, 0, Some(Hand::Right), Some(Grade::Perfect)));
        told.save();
        session(&store, OTHER, 2 * HOUR, 3);
        assert_eq!(
            past(&store, ID).sessions.len(),
            1,
            "one recorded is removed"
        );
    }

    /// What a lock answers when the system has none left to give.
    fn no_lock() -> Result<(), fs::TryLockError> {
        let error = io::Error::from_raw_os_error(libc::ENOLCK);
        Err(fs::TryLockError::Error(error))
    }

    /// Waits until `is_so`: whether it was within 20 s, far more than it takes.
    fn soon(is_so: impl Fn() -> bool) -> bool {
        let until = Instant::now() + Duration::from_secs(20);
        while !is_so() {
            if Instant::now() >= until {
                return false;
            }
            std::thread::sleep(LOOK);
        }
        true
    }

    #[test]
    fn what_is_played_is_saved_though_the_lock_asked_for_again_never_comes() {
        static ASKED: AtomicU64 = AtomicU64::new(0);
        static ANSWERS: AtomicBool = AtomicBool::new(false);
        let (_home, mut store) = store();
        // The folder's comes, that of the file fails as it is made, then nothing answers.
        store.lock = |file| match ASKED.fetch_add(1, Relaxed) {
            0 => file.try_lock(),
            1 => no_lock(),
            _ => {
                while !ANSWERS.load(Relaxed) {
                    std::thread::sleep(LOOK);
                }
                no_lock()
            }
        };
        let every = Duration::from_millis(10);
        let recorder = Recorder::saving_every(every, store.clone(), about(ID), both());
        let mut recorder = recorder.unwrap();
        recorder.bar(0);
        assert!(
            soon(|| ASKED.load(Relaxed) > 2),
            "it is not asked for again"
        );
        for measure in 1..4 {
            recorder.bar(measure);
            let written = recorder.written().recv_timeout(Duration::from_secs(20));
            assert!(written.is_ok(), "what is played waits for the lock");
        }
        assert_eq!(ASKED.load(Relaxed), 3, "several are asked for at a time");
        // As Gamme quits: the lock has not answered yet.
        drop(recorder);
        let is_over = last_writes::wait(Duration::from_secs(20));
        assert!(is_over, "the end of Gamme waits for the lock");
        ANSWERS.store(true, Relaxed);
        let kept = only(&store, ID);
        assert_eq!((kept.measures.len(), kept.end.is_some()), (4, true));
    }

    #[test]
    fn a_lock_that_comes_once_its_file_is_over_is_let_go() {
        static ANSWERS: AtomicBool = AtomicBool::new(false);
        static HAD: AtomicBool = AtomicBool::new(false);
        let (_home, mut store) = store();
        store.lock = |_| no_lock();
        let mut told = Told::to(&store, ID, HOUR);
        told.note(0, note(60, 0, Some(Hand::Right), Some(Grade::Perfect)));
        told.save();
        let open = told.writer.open.as_ref().unwrap();
        open.hold(|file| {
            while !ANSWERS.load(Relaxed) {
                std::thread::sleep(LOOK);
            }
            let had = file.try_lock();
            HAD.store(had.is_ok(), Relaxed);
            had
        });
        // What a program being started has of it: closing the file is not enough to let it go.
        let copy = open.file.try_clone().unwrap();
        drop(told);
        ANSWERS.store(true, Relaxed);
        assert!(soon(|| HAD.load(Relaxed)), "it never comes");
        let file = fs::File::open(&files(&store, ID)[0]).unwrap();
        let is_free = soon(|| file.try_lock().is_ok());
        assert!(is_free, "the file that is over stays locked");
        drop(copy);
    }

    #[test]
    fn a_lock_that_failed_is_not_asked_for_again_once_the_piece_is_left() {
        static ASKED: AtomicU64 = AtomicU64::new(0);
        let (_home, mut store) = store();
        store.lock = |_| {
            ASKED.fetch_add(1, Relaxed);
            no_lock()
        };
        let right = || note(60, 0, Some(Hand::Right), Some(Grade::Perfect));
        let mut told = Told::to(&store, ID, HOUR);
        told.note(0, right());
        told.save();
        // For the folder, then for the file.
        assert_eq!(ASKED.load(Relaxed), 2);
        told.save();
        let open = told.writer.open.as_ref().unwrap();
        assert!(soon(|| *now(&open.hold) == Hold::Free), "it never fails");
        assert_eq!(ASKED.load(Relaxed), 3, "it is not asked for again");
        told.note(100, right());
        told.say(200, What::Left);
        told.save();
        // One asked for on another thread is counted a little later.
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(ASKED.load(Relaxed), 3, "it is asked for as Gamme leaves");
        let kept = only(&store, ID);
        assert_eq!((kept.notes.len(), kept.end.is_some()), (2, true));
    }

    #[test]
    fn a_session_whose_lock_failed_as_its_file_was_made_is_not_removed_while_recorded() {
        static FAILS: AtomicBool = AtomicBool::new(true);
        let (_home, mut store) = store();
        store.lock = |file| match FAILS.load(Relaxed) {
            true => no_lock(),
            false => file.try_lock(),
        };
        store.most = 1;
        let mut told = Told::to(&store, ID, HOUR);
        told.note(0, note(60, 0, Some(Hand::Right), Some(Grade::Perfect)));
        told.save();
        FAILS.store(false, Relaxed);
        // As its thread does every [`SAVE_EVERY`], nothing more played.
        told.save();
        soon(|| told.writer.open.as_ref().is_some_and(Open::is_held));
        // Another window begins one.
        session(&store, OTHER, 2 * HOUR, 3);
        assert_eq!(
            past(&store, ID).sessions.len(),
            1,
            "the one recorded is removed: its lock was not tried again"
        );
    }

    #[test]
    fn a_lock_that_failed_is_tried_again_though_nothing_more_is_played() {
        static FAILS: AtomicBool = AtomicBool::new(true);
        let (_home, mut store) = store();
        store.lock = |file| match FAILS.load(Relaxed) {
            true => no_lock(),
            false => file.try_lock(),
        };
        let every = Duration::from_millis(10);
        let recorder = Recorder::saving_every(every, store.clone(), about(ID), both());
        let mut recorder = recorder.unwrap();
        recorder.bar(0);
        // Once it is named, all that was told is written, and the recorder has nothing more to do.
        let named = recorder.written().recv_timeout(Duration::from_secs(60));
        named.unwrap();
        FAILS.store(false, Relaxed);
        let file = fs::File::open(&files(&store, ID)[0]).unwrap();
        let until = Instant::now() + Duration::from_secs(20);
        let is_held = loop {
            let is_held = matches!(file.try_lock(), Err(fs::TryLockError::WouldBlock));
            if is_held || Instant::now() >= until {
                break is_held;
            }
            file.unlock().unwrap();
            std::thread::sleep(every);
        };
        assert!(is_held, "the file recorded is never locked");
        recorder.close().recv_blocking().unwrap_err();
    }

    #[test]
    fn a_session_that_begins_never_makes_room_of_itself() {
        static ASKED: AtomicU64 = AtomicU64::new(0);
        let (_home, mut store) = store();
        // It fails for the turn to begin a file and for that file, then no more.
        store.lock = |file| match ASKED.fetch_add(1, Relaxed) {
            0 | 1 => no_lock(),
            _ => file.try_lock(),
        };
        store.most = 1;
        session(&store, ID, HOUR, 3);
        assert_eq!(files(&store, ID).len(), 1, "the one that begins is removed");
    }

    #[test]
    fn the_files_made_after_one_of_the_highest_number_are_in_order() {
        let (_home, store) = store();
        session(&store, ID, HOUR, 9);
        let by_hand = format!("{}-0-0.{EXTENSION}", u64::MAX);
        let by_hand = store.root.join(ID).join(by_hand);
        fs::rename(&files(&store, ID)[0], by_hand).unwrap();
        // The clock stands still: their names alone tell which came first.
        for notes in 1..=3 {
            session(&store, ID, HOUR, notes);
        }
        let sessions = past(&store, ID).sessions;
        let right: Vec<_> = sessions.iter().map(|it| it.counts.right).collect();
        assert_eq!(right, [1, 2, 3, 9], "not in the order they were made");
    }

    /// Names the only file of a piece so that it begins with `place`, as by hand.
    fn name_by_hand(store: &Store, piece: &str, place: u64) {
        let file = files(store, piece).remove(0);
        let name = format!("{place}-0-0.{EXTENSION}");
        fs::rename(&file, file.with_file_name(name)).unwrap();
    }

    #[test]
    fn the_files_made_after_one_named_just_below_the_limit_are_in_order() {
        let (_home, store) = store();
        session(&store, OTHER, HOUR, 9);
        name_by_hand(&store, OTHER, BEYOND - 1);
        let mut last = BEYOND - 1;
        // The clock stands still: their names alone tell which came first.
        for notes in 1..=4 {
            session(&store, ID, HOUR, notes);
            let made = files(&store, ID);
            let place = made.iter().filter_map(|file| place(file)).max().unwrap();
            assert!(place > last, "{place} is not after {last}, made before it");
            last = place;
            // An older Gamme reads it as any other: it leaves out a key it does not know.
            let theirs = before::read(&fs::read(made.last().unwrap()).unwrap());
            let read = (theirs.started, theirs.notes.len(), theirs.unread);
            assert_eq!(read, (HOUR, usize::from(notes), 0));
            // Those before it erased, it is followed all the same.
            if notes == 2 {
                fs::remove_dir_all(store.root.join(OTHER)).unwrap();
                fs::remove_file(&made[0]).unwrap();
            }
        }
        let sessions = past(&store, ID).sessions;
        let right: Vec<_> = sessions.iter().map(|it| it.counts.right).collect();
        assert_eq!(right, [2, 3, 4], "not in the order they were made");
        // Any other is as it was.
        fs::remove_dir_all(store.root.join(ID)).unwrap();
        session(&store, ID, HOUR, 1);
        assert!(!lines_of(&store, ID)[0].contains("\"place\""));
    }

    #[test]
    fn a_file_made_past_the_limit_then_named_by_hand_is_not_followed() {
        let (_home, store) = store();
        session(&store, OTHER, HOUR, 9);
        name_by_hand(&store, OTHER, BEYOND - 1);
        session(&store, ID, HOUR, 9);
        name_by_hand(&store, ID, u64::MAX);
        for notes in 1..=3 {
            session(&store, ID, HOUR, notes);
        }
        let sessions = past(&store, ID).sessions;
        let right: Vec<_> = sessions.iter().map(|it| it.counts.right).collect();
        assert_eq!(right, [1, 2, 3, 9], "a name given by hand is followed");
    }

    #[test]
    fn the_files_made_past_the_limit_make_room_in_the_order_they_were_made() {
        let (_home, mut store) = store();
        session(&store, ID, 10 * HOUR, 10);
        name_by_hand(&store, ID, BEYOND - 1);
        // The clock is set back between the two.
        session(&store, OTHER, 5 * HOUR, 10);
        session(&store, OTHER, HOUR, 10);
        // Room for all of them but one: one that begins is counted by its first lines.
        let size = fs::metadata(&files(&store, ID)[0]).unwrap().len();
        store.most = size * 5 / 2;
        session(&store, ID, 6 * HOUR, 10);
        let left = [ID, OTHER].map(|piece| past(&store, piece).sessions);
        let mut left: Vec<_> = left.iter().flatten().map(|it| it.started / HOUR).collect();
        left.sort_unstable();
        assert_eq!(left, [1, 5, 6], "the first one made is not the one removed");
    }

    #[test]
    fn the_sessions_of_the_highest_number_make_room_by_when_they_began() {
        let (_home, mut store) = store();
        session(&store, ID, 3 * HOUR, 10);
        session(&store, OTHER, HOUR, 10);
        session(&store, OTHER, 2 * HOUR, 10);
        for (count, file) in files(&store, OTHER).iter().enumerate() {
            let name = format!("{}-0-{count}.{EXTENSION}", u64::MAX);
            fs::rename(file, file.with_file_name(name)).unwrap();
        }
        // Room for all of them but one: one that begins is counted by its first lines.
        let size = fs::metadata(&files(&store, ID)[0]).unwrap().len();
        store.most = size * 5 / 2;
        session(&store, ID, 4 * HOUR, 10);
        let left = [ID, OTHER].map(|piece| past(&store, piece).sessions);
        let mut left: Vec<_> = left.iter().flatten().map(|it| it.started / HOUR).collect();
        left.sort_unstable();
        assert_eq!(left, [2, 3, 4], "the oldest is not the one removed");
    }

    #[test]
    fn a_session_that_begins_once_another_is_said_over_makes_room_of_it() {
        let (_home, mut store) = store();
        store.most = 1;
        // Its recorder taken away by a panic: no end is told, and its file is open to the last.
        let mut told = Told::to(&store, ID, HOUR);
        told.note(0, note(60, 0, Some(Hand::Right), Some(Grade::Perfect)));
        let (said, heard) = mpsc::channel();
        drop(said);
        told.writer.run(&heard, SAVE_EVERY);
        // What `Recorder::over` waits for: nothing else is done of it.
        session(&store, ID, 2 * HOUR, 3);
        let left = past(&store, ID).sessions;
        let right: Vec<_> = left.iter().map(|it| it.counts.right).collect();
        assert_eq!(right, [3], "the one that is over is still held");
    }

    #[test]
    fn a_session_being_recorded_is_never_the_one_that_makes_room() {
        let (_home, mut store) = store();
        store.most = 1;
        let mut told = Told::to(&store, ID, HOUR);
        told.note(0, note(60, 0, Some(Hand::Right), Some(Grade::Perfect)));
        told.save();
        // Another window begins one on the same piece, later.
        session(&store, ID, 2 * HOUR, 3);
        told.note(100, note(60, 0, Some(Hand::Right), Some(Grade::Perfect)));
        told.save();
        assert_eq!(past(&store, ID).sessions[0].counts.right, 2);
        drop(told);
        // Over, it does.
        session(&store, ID, 3 * HOUR, 4);
        let left = past(&store, ID).sessions;
        assert_eq!((left.len(), left[0].counts.right), (1, 4));
    }

    #[test]
    fn a_session_over_makes_room_while_a_program_being_started_holds_its_file() {
        let (_home, mut store) = store();
        store.most = 1;
        let mut told = Told::to(&store, ID, HOUR);
        told.note(0, note(60, 0, Some(Hand::Right), Some(Grade::Perfect)));
        told.save();
        // What a program being started has of every open file until it runs: the same file, and so
        // the same lock.
        let copy = told.writer.open.as_ref().unwrap().file.try_clone().unwrap();
        // Still recorded, it is kept.
        session(&store, ID, 2 * HOUR, 3);
        assert_eq!(past(&store, ID).sessions[0].counts.right, 1);
        drop(told);
        session(&store, ID, 3 * HOUR, 4);
        let left = past(&store, ID).sessions;
        let right: Vec<_> = left.iter().map(|it| it.counts.right).collect();
        assert_eq!(right, [4], "only the last session is left");
        drop(copy);
    }

    #[test]
    fn a_piece_s_sessions_are_erased_and_nothing_else() {
        let (home, store) = store();
        let progress = crate::progress::Store::at(&home.path().join("state/gamme"));
        progress.pass_step(ID, "1-4", 0).unwrap();
        session(&store, ID, HOUR, 2);
        session(&store, OTHER, HOUR, 3);
        let damaged = store.root.join(ID).join("9999999999999-1-1.jsonl");
        fs::write(damaged, b"not a session").unwrap();
        assert_eq!(past(&store, ID).sessions.len(), 1);
        store.erase(ID).unwrap();
        assert!(!store.root.join(ID).exists());
        assert_eq!(past(&store, ID).sessions.len(), 0);
        assert_eq!(past(&store, OTHER).sessions.len(), 1);
        assert!(progress.has(ID));
        assert!(store.erase("../library").is_err());
    }

    #[test]
    fn all_the_sessions_are_erased_and_the_stars_stay() {
        let (home, store) = store();
        let progress = crate::progress::Store::at(&home.path().join("state/gamme"));
        progress.pass_step(ID, "1-4", 0).unwrap();
        session(&store, ID, HOUR, 2);
        session(&store, OTHER, HOUR, 3);
        assert_eq!(files(&store, OTHER).len(), 1);
        store.erase_all().unwrap();
        assert!(store.pieces().unwrap().is_empty());
        assert!(progress.has(ID));
    }

    #[test]
    fn what_is_played_after_the_sessions_are_erased_is_kept() {
        let (_home, store) = store();
        let mut told = Told::to(&store, ID, HOUR);
        let right = || note(60, 0, Some(Hand::Right), Some(Grade::Perfect));
        told.note(0, right());
        told.note(1_000, right());
        told.save();
        store.erase(ID).unwrap();
        told.note(5_000, right());
        told.save();
        let read = only(&store, ID);
        assert_eq!((read.started, read.notes.len()), (HOUR + 5_000, 1));
    }

    #[test]
    fn what_could_not_be_written_is_once_it_can() {
        let (_home, store) = store();
        fs::create_dir_all(store.root.parent().unwrap()).unwrap();
        // No folder can be made there.
        fs::write(&store.root, b"in the way").unwrap();
        let mut told = Told::to(&store, ID, HOUR);
        told.note(0, note(60, 0, Some(Hand::Right), Some(Grade::Perfect)));
        assert!(told.writer.save().is_err());
        fs::remove_file(&store.root).unwrap();
        told.note(10, note(62, 0, Some(Hand::Right), Some(Grade::Perfect)));
        told.save();
        let keys: Vec<_> = only(&store, ID).notes.iter().map(|it| it.key).collect();
        assert_eq!(keys, [60, 62]);
    }

    #[test]
    fn a_piece_opened_and_not_played_leaves_no_session_and_one_played_is_the_player_s_only() {
        let (_home, store) = store();
        let mut recorder = Recorder::start(store.clone(), about(ID), both()).unwrap();
        recorder.set(Setting {
            speed: 75,
            ..both()
        });
        recorder.close().recv_blocking().unwrap_err();
        assert!(!store.root.exists());
        session(&store, ID, HOUR, 1);
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&store.root), 0o700);
        assert_eq!(mode(&store.root.join(ID)), 0o700);
        assert_eq!(mode(&files(&store, ID)[0]), 0o600);
    }

    #[test]
    fn a_note_due_before_the_piano_is_plugged_in_is_not_missed() {
        let (_home, store) = store();
        let alone = Setting {
            piano: false,
            ..both()
        };
        let mut recorder = Recorder::start(store.clone(), about(ID), alone).unwrap();
        recorder.bar(0);
        recorder.set(both());
        // The game says a miss some 350 ms after its note.
        recorder.judged(&missed(), None, 0, Some(Hand::Right), None);
        std::thread::sleep(Duration::from_millis(500));
        recorder.judged(&missed(), None, 0, Some(Hand::Right), None);
        recorder.close().recv_blocking().unwrap_err();
        assert_eq!(only(&store, ID).notes.len(), 1);
    }

    #[test]
    fn a_file_that_cannot_be_opened_is_not_removed_to_make_room() {
        let (_home, mut store) = store();
        session(&store, ID, HOUR, 2);
        let closed = files(&store, ID).remove(0);
        fs::set_permissions(&closed, fs::Permissions::from_mode(0o000)).unwrap();
        store.most = 1;
        session(&store, ID, 2 * HOUR, 3);
        assert!(closed.exists());
    }

    #[test]
    fn a_file_of_too_many_bars_does_not_keep_the_others_waiting() {
        let (_home, store) = store();
        session(&store, ID, HOUR, 2);
        let file = files(&store, ID).remove(0);
        let mut text = fs::read_to_string(&file).unwrap();
        for measure in 0..60_000 {
            text += &format!("{{\"bar\":{{\"at\":1,\"measure\":{measure}}}}}\n");
        }
        fs::write(&file, text).unwrap();
        let began = Instant::now();
        assert_eq!(past(&store, ID).sessions[0].counts.right, 2);
        assert!(
            began.elapsed() < Duration::from_secs(8),
            "{:?}",
            began.elapsed()
        );
    }

    #[test]
    fn a_piece_left_while_nothing_can_be_written_is_kept_once_it_can() {
        let (_home, store) = store();
        fs::create_dir_all(store.root.parent().unwrap()).unwrap();
        fs::write(&store.root, b"in the way").unwrap();
        let mut recorder = Recorder::start(store.clone(), about(ID), both()).unwrap();
        recorder.judged(&missed(), None, 0, Some(Hand::Right), None);
        let over = recorder.close();
        std::thread::sleep(Duration::from_millis(300));
        fs::remove_file(&store.root).unwrap();
        over.recv_blocking().unwrap_err();
        assert_eq!(only(&store, ID).notes.len(), 1);
    }

    #[test]
    fn a_link_in_the_place_of_a_piece_erases_nothing_where_it_leads() {
        let (home, store) = store();
        let elsewhere = home.path().join("elsewhere");
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(elsewhere.join("mine"), b"mine").unwrap();
        fs::create_dir_all(&store.root).unwrap();
        std::os::unix::fs::symlink(&elsewhere, store.root.join(ID)).unwrap();
        store.erase(ID).ok();
        assert!(elsewhere.join("mine").exists());
    }

    #[test]
    fn a_key_the_game_says_nothing_of_is_of_the_pass_being_played() {
        let (_home, store) = store();
        let mut recorder = Recorder::start(store.clone(), about(ID), both()).unwrap();
        let fourth = Judgement {
            pass: 3,
            ..missed()
        };
        recorder.judged(&fourth, None, 0, Some(Hand::Right), None);
        recorder.unjudged(61, 40, Instant::now(), 1, 2_100.);
        recorder.close().recv_blocking().unwrap_err();
        let passes: Vec<_> = only(&store, ID).notes.iter().map(|it| it.pass).collect();
        assert_eq!(passes, [3, 3]);
    }

    #[test]
    fn a_key_let_go_even_twice_is_nothing_played() {
        let (_home, store) = store();
        let mut recorder = Recorder::start(store.clone(), about(ID), both()).unwrap();
        // Struck on two keyboards, it is let go for each of them.
        for velocity in [40, 0, 0] {
            recorder.unjudged(61, velocity, Instant::now(), 1, 2_100.);
        }
        recorder.close().recv_blocking().unwrap_err();
        let read = only(&store, ID);
        let struck: Vec<_> = read.notes.iter().map(|it| (it.key, it.velocity)).collect();
        assert_eq!((struck, read.unread), (vec![(61, Some(40))], 0));
    }

    #[test]
    fn what_a_write_that_failed_left_is_written_over() {
        let (_home, store) = store();
        let mut told = Told::to(&store, ID, HOUR);
        let right = || note(60, 0, Some(Hand::Right), Some(Grade::Perfect));
        told.note(0, right());
        told.save();
        // Half of the next line, as a full disk leaves it.
        let file = files(&store, ID).remove(0);
        let mut half = fs::OpenOptions::new().append(true).open(file).unwrap();
        half.write_all(b"{\"note\":{\"at\":10,").unwrap();
        told.note(10, right());
        told.save();
        let read = only(&store, ID);
        assert_eq!((read.notes.len(), read.unread), (2, 0));
    }

    /// The lines of the only file of a piece.
    fn lines_of(store: &Store, piece: &str) -> Vec<String> {
        let file = files(store, piece).remove(0);
        let text = fs::read_to_string(file).unwrap();
        text.lines().map(str::to_owned).collect()
    }

    const OVER: Option<bool> = Some(false);

    #[test]
    fn a_session_left_is_marked_as_over_after_all_that_was_played() {
        let (_home, store) = store();
        let mut recorder = Recorder::start(store.clone(), about(ID), both()).unwrap();
        recorder.judged(&missed(), None, 0, Some(Hand::Right), None);
        recorder.close().recv_blocking().unwrap_err();
        let read = only(&store, ID);
        assert_eq!((read.notes.len(), read.unread), (1, 0));
        assert!(read.end.is_some(), "its end is marked");
        assert_eq!(read.was_closed(OVER), Some(true));
        let lines = lines_of(&store, ID);
        assert!(lines.last().unwrap().starts_with("{\"end\""), "{lines:?}");
    }

    #[test]
    fn a_run_says_its_bars_its_hands_and_the_session_it_ended_in() {
        let (_home, store) = store();
        let left = Setting {
            hands: Playing::Left,
            ..both()
        };
        let mut recorder = Recorder::start(store.clone(), about(ID), both()).unwrap();
        // Another run, of both hands, stopped midway.
        let at = |measure: u32| Judgement {
            measure,
            ..missed()
        };
        recorder.judged(&at(4), None, 0, Some(Hand::Right), None);
        recorder.set(left);
        recorder.judge_anew();
        // The second bar, the first one, and that one repeated.
        for measure in [1, 0, 2] {
            recorder.judged(&at(measure), None, 0, Some(Hand::Left), None);
        }
        let over = recorder.run_over();
        // The next one.
        recorder.judged(&at(4), None, 1, Some(Hand::Left), None);
        recorder.close().recv_blocking().unwrap_err();
        let how = over.how.unwrap();
        assert_eq!(how.hands, Playing::Left);
        assert_eq!(how.bars, ["1", "2"]);
        let read = only(&store, ID);
        assert_eq!(read.runs, [(1, over.at)]);
        assert_eq!((read.notes.len(), read.unread), (5, 0));
    }

    #[test]
    fn a_run_nothing_was_the_player_s_in_has_no_hands_nor_bars() {
        let (_home, store) = store();
        let alone = Setting {
            piano: false,
            ..both()
        };
        let mut recorder = Recorder::start(store.clone(), about(ID), both()).unwrap();
        recorder.judged(&missed(), None, 0, Some(Hand::Right), None);
        recorder.set(alone);
        recorder.judge_anew();
        recorder.judged(&missed(), None, 0, Some(Hand::Right), None);
        assert_eq!(recorder.run_over().how, None);
    }

    #[test]
    fn a_session_cut_in_the_middle_has_no_end_and_keeps_what_was_written() {
        let (_home, store) = store();
        session(&store, ID, HOUR, 10);
        let file = files(&store, ID).remove(0);
        let bytes = fs::read(&file).unwrap();
        fs::write(&file, &bytes[..bytes.len() - 20]).unwrap();
        let read = only(&store, ID);
        assert_eq!(read.notes.len(), 9);
        assert_eq!(read.was_closed(OVER), Some(false), "it is said to be cut");
        // It may be the same one still recorded, or not known to be over.
        for recording in [Some(true), None] {
            assert_eq!(read.was_closed(recording), None, "{recording:?}");
        }
        // Its first two lines are written before its notes.
        let begun = bytes.split_inclusive(|byte| *byte == b'\n').take(2);
        fs::write(&file, begun.collect::<Vec<_>>().concat()).unwrap();
        let read = only(&store, ID);
        assert_eq!((read.notes.len(), read.unread), (0, 0));
        assert_eq!(read.was_closed(Some(true)), None);
    }

    #[test]
    fn a_recorder_a_panic_takes_away_marks_no_end() {
        let (_home, store) = store();
        let mut recorder = Recorder::start(store.clone(), about(ID), both()).unwrap();
        recorder.judged(&missed(), None, 0, Some(Hand::Right), None);
        let over = recorder.over();
        let crash = std::thread::spawn(move || {
            let _recorder = recorder;
            panic!("as a crash does");
        });
        crash.join().unwrap_err();
        over.recv_blocking().unwrap_err();
        let read = only(&store, ID);
        assert_eq!(read.notes.len(), 1, "what was played is kept");
        assert_eq!(read.was_closed(OVER), Some(false));
    }

    /// A note played in the middle of the piece, then Gamme quits: the recorder goes as the window
    /// does, and `main.rs` waits. The turn at the folder is another window's; what comes with it is closed
    /// once the recorder's thread has ended.
    fn quits_after_a_note(store: &Store) -> (Turn, async_channel::Receiver<()>) {
        let turn = store.turn().unwrap();
        let mut recorder = Recorder::start(store.clone(), about(ID), both()).unwrap();
        recorder.judged(&missed(), None, 0, Some(Hand::Right), None);
        (turn, recorder.close())
    }

    /// Held for three times what GPUI waits.
    #[test]
    fn a_note_played_as_gamme_quits_is_kept_on_a_slow_disk() {
        let (_home, store) = store();
        let (turn, _) = quits_after_a_note(&store);
        let slow = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(600));
            drop(turn);
        });
        last_writes::wait(Duration::from_secs(60));
        let sessions = past(&store, ID).sessions;
        assert_eq!(sessions.len(), 1, "the note is lost");
        let read = only(&store, ID);
        assert_eq!(read.notes.len(), 1);
        assert_eq!(read.was_closed(OVER), Some(true), "it is said to be cut");
        slow.join().unwrap();
    }

    #[test]
    fn gamme_ends_though_the_disk_never_answers() {
        let (_home, store) = store();
        // It would not give up by itself before the test does.
        let store = store.waiting(Duration::from_secs(3_600));
        let (ended, end) = mpsc::channel();
        let quits = store.clone();
        std::thread::spawn(move || {
            let held = quits_after_a_note(&quits);
            let written = last_writes::wait(Duration::from_millis(300));
            ended.send((written, held)).ok();
        });
        let end = end.recv_timeout(Duration::from_secs(60));
        assert!(end.is_ok(), "Gamme never ends");
        let (written, (turn, over)) = end.unwrap();
        assert!(!written, "the disk did not hang");
        assert!(past(&store, ID).sessions.is_empty());
        // Before its folder goes: it would be made again.
        drop(turn);
        over.recv_blocking().unwrap_err();
    }

    #[test]
    fn a_session_that_another_follows_is_over_and_the_last_one_is_not_yet() {
        let (_home, store) = store();
        let mut told = Told::to(&store, ID, HOUR);
        let right = || note(60, 0, Some(Hand::Right), Some(Grade::Perfect));
        told.note(0, right());
        told.save();
        told.note(HOUR, right());
        told.save();
        let ends = |store: &Store| -> Vec<bool> {
            let each = store.each(ID).unwrap();
            each.map(|(_, read)| read.unwrap().end.is_some()).collect()
        };
        assert_eq!(ends(&store), [true, false]);
        told.say(HOUR, What::Left);
        told.save();
        assert_eq!(ends(&store), [true, true]);
    }

    /// The end of a run is told after a pause of 40 minutes, the speed changed first or not; then
    /// another begins.
    fn a_run_ended_after_a_pause(first: &[What]) {
        const PAUSED: u64 = 40 * 60_000;
        let (_home, store) = store();
        let mut told = Told::to(&store, ID, HOUR);
        let right = |run: u32| Note {
            run,
            ..note(60, 0, Some(Hand::Right), Some(Grade::Perfect))
        };
        told.note(0, right(0));
        told.save();
        for what in first {
            told.say(PAUSED, what.clone());
            told.save();
        }
        let over = What::Run {
            run: 0,
            ended: 6_000,
        };
        told.say(PAUSED + 10, over);
        told.note(PAUSED + 1_000, right(1));
        told.save();
        let each = store.each(ID).unwrap();
        let each: Vec<Session> = each.map(|(_, read)| read.unwrap()).collect();
        assert_eq!(each.len(), 2, "another session begins after the pause");
        assert_eq!(
            each[0].runs,
            [(0, 6_000)],
            "it is of the one it was played in"
        );
        assert_eq!((each[0].notes.len(), each[1].notes.len()), (1, 1));
        assert_eq!(each[0].length, 0, "its last note");
        assert!(each[1].runs.is_empty());
        for what in first {
            if let What::Setting(setting) = what {
                assert_eq!(each[1].settings, [(0, setting.clone())]);
            }
        }
    }

    #[test]
    fn a_run_that_ends_after_a_long_pause_is_of_the_session_of_its_notes() {
        a_run_ended_after_a_pause(&[]);
    }

    #[test]
    fn a_run_that_ends_after_a_long_pause_and_another_speed_is_of_the_session_of_its_notes() {
        let slow = Setting {
            speed: 25,
            ..both()
        };
        a_run_ended_after_a_pause(&[What::Setting(slow)]);
    }

    /// A file nothing can be written in, in the place of the one being written.
    #[test]
    fn what_is_played_next_does_not_wait_for_the_mark_of_what_is_over() {
        let (_home, store) = store();
        let mut told = Told::to(&store, ID, HOUR);
        let right = || note(60, 0, Some(Hand::Right), Some(Grade::Perfect));
        told.note(0, right());
        told.save();
        let path = files(&store, ID).remove(0);
        let open = told.writer.open.as_mut().unwrap();
        let good = std::mem::replace(&mut open.file, fs::File::open(&path).unwrap());
        told.note(HOUR, right());
        told.save();
        let ends = || -> Vec<(usize, bool)> {
            let each = store.each(ID).unwrap().map(|(_, read)| read.unwrap());
            each.map(|it| (it.notes.len(), it.end.is_some())).collect()
        };
        assert_eq!(ends(), [(1, false), (1, false)]);
        // Once it can be, it is marked, with what is written next.
        told.writer.over[0].file = good;
        told.note(HOUR + 10, right());
        told.save();
        assert_eq!(ends(), [(1, true), (2, false)]);
    }

    /// Gamme may be quitting, its disk a slow one: the mark would be put on it before the note.
    #[test]
    fn what_is_played_next_is_on_the_disk_before_what_is_over_is_marked() {
        let (_home, store) = store();
        let mut told = Told::to(&store, ID, HOUR);
        let right = || note(60, 0, Some(Hand::Right), Some(Grade::Perfect));
        told.note(0, right());
        told.save();
        let ends = || -> Vec<(usize, bool)> {
            let each = store.each(ID).unwrap().map(|(_, read)| read.unwrap());
            each.map(|it| (it.notes.len(), it.end.is_some())).collect()
        };
        told.note(HOUR, right());
        told.writer.write().unwrap();
        assert_eq!(ends(), [(1, false), (1, false)], "the note comes first");
        told.save();
        assert_eq!(ends(), [(1, true), (1, false)]);
    }

    #[test]
    fn the_end_of_a_run_is_in_the_file_of_its_notes_though_that_one_is_full() {
        let (_home, store) = store();
        let mut told = Told::to(&store, ID, HOUR);
        told.writer.largest = 1;
        told.note(0, note(60, 0, Some(Hand::Right), Some(Grade::Perfect)));
        told.save();
        told.say(
            10,
            What::Run {
                run: 0,
                ended: 3_600,
            },
        );
        told.save();
        let read = only(&store, ID);
        assert_eq!((read.notes.len(), read.runs), (1, vec![(0, 3_600)]));
        // Erased, a run alone begins no session.
        store.erase(ID).unwrap();
        told.say(
            60_000,
            What::Run {
                run: 1,
                ended: 3_660,
            },
        );
        told.save();
        assert_eq!(files(&store, ID).len(), 0);
    }

    /// A session as Gamme 0.5 wrote it, before the ends were marked.
    fn as_before(piece: &str) -> String {
        let lines = [
            format!(
                "{{\"session\":{{\"version\":1,\"app\":\"0.5.0\",\"piece\":\"{piece}\",\"file\":\"aa\",\
                 \"started\":3600000,\"bars\":[\"1\",\"2\"],\"written\":[]}}}}"
            ),
            r#"{"setting":{"at":0,"hands":"both","speed":50,"wait":false,"piano":true}}"#.into(),
            r#"{"bar":{"at":0,"measure":0}}"#.into(),
            r#"{"note":{"at":9,"key":72,"velocity":80,"measure":0,"ms":5,"hand":"right","grade":"perfect","offset":1}}"#.into(),
            r#"{"note":{"at":20,"key":48,"measure":1,"run":1,"ms":10,"hand":"left","grade":"missed"}}"#.into(),
        ];
        lines.join("\n") + "\n"
    }

    #[test]
    fn a_session_of_before_the_ends_were_marked_is_read_whole_and_never_said_to_be_cut() {
        let (_home, store) = store();
        let folder = store.root.join(ID);
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("3600000-1-0.jsonl"), as_before(ID)).unwrap();
        let read = only(&store, ID);
        for recording in [Some(false), Some(true), None] {
            assert_eq!(read.was_closed(recording), None, "{recording:?}");
        }
        assert_eq!((read.notes.len(), read.unread, read.length), (2, 0, 20));
        assert_eq!((read.settings.len(), read.measures.len()), (1, 1));
        assert_eq!((read.started, read.runs.len()), (HOUR, 0));
    }

    /// The reader of Gamme 0.5, as it was before the ends were marked: not to be changed.
    mod before {
        use serde::Deserialize;
        use serde_json::Value;

        #[derive(Deserialize)]
        #[allow(dead_code)]
        struct Head {
            version: u64,
            #[serde(default)]
            app: String,
            piece: String,
            #[serde(default)]
            file: String,
            started: u64,
            #[serde(default)]
            bars: Vec<String>,
            #[serde(default)]
            written: Vec<u32>,
        }

        #[derive(Deserialize)]
        #[allow(dead_code)]
        pub struct Setting {
            pub hands: String,
            pub speed: u32,
            wait: bool,
            piano: bool,
            #[serde(default, rename = "loop")]
            looped: Vec<(u32, u32)>,
        }

        #[derive(Deserialize)]
        #[allow(dead_code)]
        pub struct Note {
            pub at: u64,
            pub key: u8,
            #[serde(default)]
            velocity: Option<u8>,
            pub measure: u32,
            #[serde(default)]
            pub run: u32,
            #[serde(default)]
            pass: u32,
            ms: u64,
            #[serde(default)]
            hand: Option<String>,
            #[serde(default)]
            pub grade: Option<String>,
            #[serde(default)]
            offset: Option<i32>,
        }

        #[derive(Deserialize)]
        #[serde(rename_all = "lowercase")]
        enum Line {
            Session(Head),
            Setting {
                at: u64,
                #[serde(flatten)]
                setting: Setting,
            },
            Bar {
                at: u64,
                measure: u32,
            },
            Note(Note),
        }

        #[derive(Default)]
        pub struct Session {
            pub started: u64,
            pub bars: Vec<String>,
            pub settings: Vec<(u64, Setting)>,
            pub measures: Vec<(u64, u32)>,
            pub notes: Vec<Note>,
            pub unread: usize,
        }

        pub fn read(bytes: &[u8]) -> Session {
            let mut lines = bytes.split(|byte| *byte == b'\n');
            let head: Value = serde_json::from_slice(lines.next().unwrap()).unwrap();
            assert!(head["session"]["version"].as_u64().unwrap() <= 1);
            let Line::Session(head) = serde_json::from_value(head).unwrap() else {
                panic!("it does not begin with its session");
            };
            let mut session = Session {
                started: head.started,
                bars: head.bars,
                ..Session::default()
            };
            // The last line ends with one more `\n`, after which there is none.
            for line in lines.filter(|line| !line.is_empty()) {
                match serde_json::from_slice(line) {
                    Ok(Line::Setting { at, setting }) => session.settings.push((at, setting)),
                    Ok(Line::Bar { at, measure }) => session.measures.push((at, measure)),
                    Ok(Line::Note(note)) => session.notes.push(note),
                    Ok(Line::Session(_)) | Err(_) => session.unread += 1,
                }
            }
            session
        }
    }

    #[test]
    fn a_session_of_this_version_is_read_whole_by_the_reader_of_before() {
        let (_home, store) = store();
        let mut recorder = Recorder::start(store.clone(), about(ID), both()).unwrap();
        recorder.bar(0);
        recorder.judged(&missed(), None, 0, Some(Hand::Right), None);
        recorder.run_over();
        recorder.set(Setting {
            speed: 75,
            ..both()
        });
        let next = Judgement {
            key: 61,
            ..missed()
        };
        recorder.judged(&next, None, 1, Some(Hand::Left), None);
        recorder.close().recv_blocking().unwrap_err();
        let ours = only(&store, ID);
        let theirs = before::read(&fs::read(files(&store, ID).remove(0)).unwrap());
        assert_eq!(
            (theirs.started, &theirs.bars),
            (ours.started, &ours.about.bars)
        );
        assert_eq!(theirs.measures, ours.measures);
        let speeds: Vec<_> = theirs
            .settings
            .iter()
            .map(|(at, it)| (*at, it.speed))
            .collect();
        let wanted: Vec<_> = ours
            .settings
            .iter()
            .map(|(at, it)| (*at, it.speed))
            .collect();
        assert_eq!(speeds, wanted);
        assert_eq!(theirs.settings[0].1.hands, "both");
        let notes = theirs.notes.iter();
        let notes: Vec<_> = notes
            .map(|it| (it.at, it.key, it.measure, it.run))
            .collect();
        let wanted = ours.notes.iter();
        let wanted: Vec<_> = wanted
            .map(|it| (it.at, it.key, it.measure, it.run))
            .collect();
        assert_eq!((notes.len(), &notes), (2, &wanted));
        assert_eq!(theirs.notes[0].grade.as_deref(), Some("missed"));
        // The two it does not know: the end of the run, and that of the session.
        assert_eq!((ours.runs.len(), ours.end.is_some()), (1, true));
        assert_eq!(theirs.unread, 2, "nothing else is left out");
    }

    #[test]
    fn numbers_beyond_measure_are_read_without_harm() {
        let (_home, store) = store();
        session(&store, ID, HOUR, 2);
        let file = files(&store, ID).remove(0);
        let mut file = fs::OpenOptions::new().append(true).open(file).unwrap();
        let (most, last) = (u64::MAX, u32::MAX);
        for at in [most, 0, most] {
            let note = format!("\"at\":{at},\"key\":255,\"measure\":{last},\"ms\":{most}");
            writeln!(file, "{{\"note\":{{{note},\"grade\":\"late\"}}}}").unwrap();
        }
        let past = past(&store, ID);
        assert_eq!(
            (past.sessions[0].ended, past.sessions[0].counts.late),
            (most, 3)
        );
    }

    #[test]
    fn a_dense_hour_takes_the_room_it_is_counted_for_and_is_told_without_waiting() {
        let (_home, store) = store();
        // Ten notes a second for an hour, on both hands, looped, as long as lines get.
        let mut told = Told::to(&store, ID, 1_767_200_000_000);
        let count = 36_000_u64;
        for at in 0..count {
            let (hand, key) = [(Hand::Right, 100), (Hand::Left, 40)][at as usize % 2];
            let note = Note {
                run: 3,
                pass: at as u32 / 160,
                ms: 100_000 + at % 16_000,
                offset: Some(-48),
                ..note(key, 104, Some(hand), Some(Grade::Perfect))
            };
            told.note(at * 100, note);
        }
        let began = Instant::now();
        // As often as it is saved: every two seconds, twenty notes.
        let said = std::mem::take(&mut told.writer.said);
        let mut slowest = Duration::ZERO;
        for said in said.chunks(20) {
            told.writer.said.extend_from_slice(said);
            let save = Instant::now();
            told.save();
            slowest = slowest.max(save.elapsed());
        }
        let wrote = began.elapsed();
        let size: u64 = files(&store, ID)
            .iter()
            .map(|it| fs::metadata(it).unwrap().len())
            .sum();
        let began = Instant::now();
        let past = past(&store, ID);
        let read = began.elapsed();
        assert_eq!(past.sessions[0].counts.right, count as u32);

        // What the window's thread pays for each note.
        let mut recorder = Recorder::start(store.clone(), about(OTHER), both()).unwrap();
        let mut took = Vec::new();
        for _ in 0..count {
            let began = Instant::now();
            recorder.judged(&missed(), None, 0, Some(Hand::Right), None);
            took.push(began.elapsed());
        }
        took.sort_unstable();
        let told = took.iter().sum::<Duration>() / count as u32;
        let (slow, worst) = (took[took.len() * 99 / 100], took[took.len() - 1]);
        recorder.close().recv_blocking().unwrap_err();

        // Past the harness, which keeps what a test that passes prints.
        writeln!(
            io::stderr(),
            "sessions: {} bytes a note; an hour of {count} notes: {size} bytes, written in {wrote:?} \
             (slowest save {slowest:?}), read in {read:?}; told in {told:?} a note \
             (99 % within {slow:?}, at worst {worst:?})",
            size / count,
        )
        .unwrap();
        assert!(size / count < 160, "{} bytes a note", size / count);
        assert!(told < Duration::from_micros(200), "{told:?} a note");
    }
}
