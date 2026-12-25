//! What tells `gamme history` and `gamme sessions` (`cli.rs`, `docs/cli.md`) what was played since a
//! moment, when nobody was listening: what was written since, which session a run was of, whether one is
//! still recorded, which runs won something. It only reads.
//!
//! - **Nothing is missed between two answers**: what is played is written a little after it was, longer
//!   when a write fails, so a file written since a moment counts as well as what it says happened since
//!   ([`written`]). An answer says where the next question starts ([`Next`]).
//! - **Nothing is guessed**: a session says the runs that ended in it. One of an older Gamme does not: a
//!   run's time says which it was, when it can be of one alone ([`session_of`]).

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::practice::Playing;
use crate::progress::{HISTORY, Progress};
use crate::sessions::Session;

/// How long before an answer the next question starts, in ms: a file may be put in place a little after
/// it was written.
const BACK: u64 = 60_000;

/// How long after the last thing played of a session, in ms, its last run may end: the piece goes on to
/// the end of its last notes.
const ENDS_WITHIN: u64 = 60_000;

/// How long after its last line was told a session is written, in ms: every two seconds, unless it could
/// not be.
const SAVED_WITHIN: u64 = 10_000;

/// When a file was last written, in ms since the epoch; none when that cannot be said.
pub fn written(path: &Path) -> Option<u64> {
    let at = fs::metadata(path).ok()?.modified().ok()?;
    let since = at.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

/// Where the question after this one starts, in ms since the epoch.
pub struct Next(u64);

impl Next {
    /// To be asked before anything is read.
    pub fn from_now() -> Self {
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |since| since.as_millis() as u64);
        Self(now.saturating_sub(BACK))
    }

    /// A session still recorded is told again until it has ended, though nothing more is written of it.
    pub fn tell_again(&mut self, written: u64) {
        self.0 = self.0.min(written);
    }

    pub fn ms(&self) -> u64 {
        self.0
    }
}

/// The files the processes of this computer hold locked, as the system lists them: no lock is asked for,
/// so none is ever in the way.
pub struct Locks {
    /// By the file's inode and the process that locked it. None when the system does not say.
    held: Option<HashSet<(u64, u32)>>,
    /// Whether every process is seen from here: in a container, only its own are.
    all: bool,
}

impl Locks {
    pub fn now() -> Self {
        // Its number is the same on every Linux.
        let first = Path::new("pid:[4026531836]");
        Self {
            held: fs::read_to_string("/proc/locks").ok().map(|it| parse(&it)),
            all: fs::read_link("/proc/self/ns/pid").is_ok_and(|it| it == first),
        }
    }

    /// Whether the session in `path`, read just before, is still recorded: the window that began it,
    /// whose process its name says, holds it locked. None when that cannot be known.
    pub fn is_recording(&self, path: &Path) -> Option<bool> {
        self.is_recording_by(path, Self::now)
    }

    /// The same, `now` looking at the locks again: the session may have begun since these were.
    fn is_recording_by(&self, path: &Path, now: impl FnOnce() -> Self) -> Option<bool> {
        let process = path.file_name()?.to_str()?.split('-').nth(1)?;
        let process: u32 = process.parse().ok()?;
        let lock = (fs::metadata(path).ok()?.ino(), process);
        let is_held = |locks: &Self| Some(locks.held.as_ref()?.contains(&lock));
        if is_held(self) == Some(true) {
            return Some(true);
        }
        // Before the locks: a window locks its file after it opens it, and closes it after it unlocks it.
        let is_open = is_open(path, process);
        let now = now();
        if is_held(&now)? {
            return Some(true);
        }
        (now.all && !is_open).then_some(false)
    }
}

/// Whether `process` has the file `path` open, as far as the system lets it be seen.
fn is_open(path: &Path, process: u32) -> bool {
    let Ok(path) = path.canonicalize() else {
        return false;
    };
    let open = fs::read_dir(format!("/proc/{process}/fd"));
    let mut open = open.into_iter().flatten().filter_map(Result::ok);
    open.any(|file| fs::read_link(file.path()).is_ok_and(|it| it == path))
}

/// `1: FLOCK  ADVISORY  WRITE 1234 103:02:5678 0 EOF`: the process, then the device and the inode. One
/// that waits for a lock has an arrow before its kind.
fn parse(locks: &str) -> HashSet<(u64, u32)> {
    let locks = locks.lines().filter_map(|line| {
        let mut words = line.split_whitespace().skip(1);
        words.next().filter(|kind| *kind == "FLOCK")?;
        let process = words.nth(2)?.parse().ok()?;
        let inode = words.next()?.rsplit(':').next()?.parse().ok()?;
        Some((inode, process))
    });
    locks.collect()
}

/// When a session was, in ms since the epoch.
pub struct Span {
    /// The name of its file.
    pub name: String,
    pub from: u64,
    pub to: u64,
    /// The runs it says ended in it, each by when, in seconds since the epoch.
    pub runs: Vec<u64>,
    /// Whether it was closed by a Gamme that says them: no other run ended in it.
    pub says_all: bool,
}

/// The session of a run that ended at `ended` (seconds since the epoch, as it is kept), one of `count`
/// kept that did: none when two may have it.
pub fn session_of(spans: &[Span], ended: u64, count: usize) -> Option<&Span> {
    let said = |it: &Span| it.runs.iter().filter(|run| **run == ended).count();
    // One more kept than was said, any of them may be the one no session has.
    if spans.iter().map(said).sum::<usize>() == count {
        let mut those = spans.iter().filter(|it| said(it) > 0);
        return those.next().filter(|_| those.next().is_none());
    }
    let mut those = spans.iter().filter(|it| {
        let to = it.to.saturating_add(ENDS_WITHIN);
        let is_within = (it.from / 1_000..=to / 1_000).contains(&ended);
        is_within && (!it.says_all || said(it) > 0)
    });
    let first = those.next()?;
    those.next().is_none().then_some(first)
}

/// How a run was played, as its session says.
#[derive(Debug, PartialEq)]
pub struct Way {
    /// Which run of the session it is.
    pub run: u32,
    pub hands: Playing,
    /// The bars something was judged in, as the player sees them, each once, in the order of the piece.
    pub bars: Vec<String>,
}

/// How the run that ended at `ended` (seconds since the epoch) was played; none when the session, last
/// `written` then, does not say which it was.
pub fn way(session: &Session, written: Option<u64>, ended: u64) -> Option<Way> {
    let mut said = session.runs.iter().filter(|(_, at)| *at == ended + 1);
    if let Some((run, _)) = said.next() {
        return played(session, *run).filter(|_| said.next().is_none());
    }
    // Its times leave out those the computer slept, and do not follow a clock that is set: they say
    // nothing of when a run was then, and its last write is not when its last line was told.
    let last = session.started.saturating_add(session.length);
    written.filter(|written| written.abs_diff(last) <= SAVED_WITHIN)?;
    let ended = ended.saturating_mul(1_000).saturating_sub(session.started);
    let judged = || session.notes.iter().filter(|note| note.grade.is_some());
    // It is kept to the second: what was struck within that one may be the next run's.
    let before = judged().filter(|note| note.at <= ended);
    let within = judged().filter(|note| note.at > ended && note.at - ended < 1_000);
    let mut runs: BTreeSet<u32> = within.map(|note| note.run).collect();
    runs.extend(before.map(|note| note.run).max());
    let run = runs.pop_first().filter(|_| runs.is_empty())?;
    played(session, run)
}

/// How the run `run` of a session was played, by its notes: none when nothing was judged in it.
fn played(session: &Session, run: u32) -> Option<Way> {
    let judged = || session.notes.iter().filter(|note| note.grade.is_some());
    let its = || judged().filter(|note| note.run == run);
    // Other hands are another run: those of its first note are its own.
    let first = its().map(|note| note.at).min()?;
    let mut settings = session.settings.iter().filter(|(at, _)| *at <= first);
    let hands = settings.next_back()?.1.hands;
    // A bar that is repeated is the same one each time.
    let written = &session.about.written;
    let first = |measure: u32| {
        let bar = written.get(measure as usize);
        let first = bar.and_then(|bar| written.iter().position(|it| it == bar));
        first.map_or(measure, |first| first as u32)
    };
    let measures: BTreeSet<u32> = its().map(|note| note.measure).collect();
    let bars: BTreeSet<u32> = measures.into_iter().map(first).collect();
    Some(Way {
        run,
        hands,
        bars: bars.into_iter().map(|bar| session.bar(bar)).collect(),
    })
}

/// What a run won.
#[derive(Debug, PartialEq)]
pub enum Won {
    /// `before` is what it beat: none for the first, or when the runs do not tell.
    Best {
        speed: u32,
        score: u64,
        before: Option<u64>,
    },
    Stars {
        stars: u8,
        before: Option<u8>,
    },
}

/// What the runs kept of a piece won, each with its place among them: they are added again one by one, as
/// they were when they ended.
pub fn won(progress: &Progress) -> Vec<(usize, Won)> {
    let runs = &progress.history;
    let mut again = Progress::default();
    let mut won = Vec::new();
    for (at, run) in runs.iter().enumerate() {
        let stars = again.stars;
        let outcome = again.add(run.clone());
        if outcome.new_stars {
            let before = (stars > 0).then_some(stars);
            let stars = outcome.stars;
            won.push((at, Won::Stars { stars, before }));
        }
        let before = outcome.before;
        if outcome.counted && before.is_none_or(|before| run.score > before) {
            let (speed, score) = (run.speed, run.score);
            won.push((
                at,
                Won::Best {
                    speed,
                    score,
                    before,
                },
            ));
        }
    }
    // Runs are gone past the last ones, and older versions kept less of them: which beat what is not known
    // then. The best score there is now is given to the first run kept that has it. Stars are not: many
    // runs earn as many.
    let all = runs.len() < HISTORY
        && progress.trouble().is_none()
        && runs.iter().all(|run| run.both.is_some());
    won.retain_mut(|(_, won)| match won {
        Won::Best {
            speed,
            score,
            before,
        } => {
            let now = progress.best.get(&*speed);
            if all && again.best.get(&*speed) == now {
                return true;
            }
            *before = None;
            now == Some(&*score)
        }
        Won::Stars { .. } => all && again.stars == progress.stars,
    });
    won
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::judge::Grade;
    use crate::sessions::{Note, Setting};

    /// Two runs: bar 1 with the right hand, for a minute, then bar 2 with the left one.
    #[test]
    fn a_run_is_told_by_its_time_unless_the_clock_does_not_say() {
        let note = |at: u64, run: u32| Note {
            at,
            key: 60,
            velocity: None,
            measure: run,
            run,
            pass: 0,
            ms: 0,
            hand: None,
            grade: Some(Grade::Missed),
            offset: None,
        };
        let setting = |hands: Playing| Setting {
            hands,
            speed: 50,
            wait: false,
            piano: true,
            looped: Vec::new(),
            step: None,
        };
        let session = Session {
            started: 1_000_000,
            settings: vec![
                (0, setting(Playing::Right)),
                (60_000, setting(Playing::Left)),
            ],
            notes: vec![note(1_000, 0), note(60_000, 0), note(69_500, 1)],
            length: 69_500,
            ..Session::default()
        };
        let told = |written: u64, ended: u64| {
            let way = way(&session, Some(written), ended)?;
            Some((way.run, way.hands, way.bars.join(" ")))
        };
        let written = 1_072_000;
        let first = (0, Playing::Right, "1".to_owned());
        assert_eq!(told(written, 1_061), Some(first));
        let second = (1, Playing::Left, "2".to_owned());
        assert_eq!(told(written, 1_071), Some(second));
        // The last note of a run and the first one of the next in the same second.
        assert_eq!(told(written, 1_069), None);
        // The computer slept ten minutes meanwhile.
        assert_eq!(told(written + 600_000, 1_061), None);
        assert_eq!(way(&session, None, 1_061), None);
        // It says which run it was, whatever its times: none here that something was judged in.
        let says = |run: u32| Session {
            runs: vec![(run, 1_061)],
            ..session.clone()
        };
        let told = |run: u32| way(&says(run), None, 1_061).map(|way| (way.run, way.hands));
        assert_eq!(told(1), Some((1, Playing::Left)));
        assert_eq!(told(2), None);
    }

    #[test]
    fn only_the_locks_held_on_whole_files_are_read() {
        let locks = "1: FLOCK  ADVISORY  WRITE 1234 103:02:5678 0 EOF\n\
                     1: -> FLOCK  ADVISORY  WRITE 99 103:02:5678 0 EOF\n\
                     2: POSIX  ADVISORY  READ 7 00:1a:8 128 128\n\
                     3: FLOCK  ADVISORY\n";
        assert_eq!(parse(locks), HashSet::from([(5678, 1234)]));
    }

    #[test]
    fn whether_a_session_is_recorded_is_not_told_when_the_locks_are_not_seen() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("1767200000000-77-0.jsonl");
        fs::write(&path, "").unwrap();
        let inode = fs::metadata(&path).unwrap().ino();
        let ours = HashSet::from([(inode, 77)]);
        for (held, all, told) in [
            (None, true, None),
            (Some(HashSet::new()), false, None),
            (Some(HashSet::new()), true, Some(false)),
            (Some(ours.clone()), true, Some(true)),
            (Some(ours), false, Some(true)),
        ] {
            let locks = || Locks {
                held: held.clone(),
                all,
            };
            assert_eq!(locks().is_recording_by(&path, locks), told);
        }
    }

    /// The file of a session this very process records, not locked yet.
    fn begun(folder: &Path) -> (std::path::PathBuf, fs::File) {
        let name = format!("1767200000000-{}-0.jsonl", std::process::id());
        let path = folder.join(name);
        let file = fs::File::create(&path).unwrap();
        (path, file)
    }

    #[test]
    fn a_session_begun_after_the_locks_were_looked_at_is_recorded() {
        let folder = tempfile::tempdir().unwrap();
        let locks = Locks::now();
        let (path, file) = begun(folder.path());
        file.try_lock().unwrap();
        assert_eq!(locks.is_recording(&path), Some(true));
    }

    /// It is about to be locked, or is where files cannot be.
    #[test]
    fn a_session_its_window_holds_open_without_a_lock_is_not_said_to_have_ended() {
        let folder = tempfile::tempdir().unwrap();
        let (path, file) = begun(folder.path());
        let told = Locks::now().is_recording(&path);
        assert_eq!(told, None, "its window has it open");
        drop(file);
    }

    #[test]
    fn a_run_is_of_a_session_only_when_no_other_may_have_it() {
        let span = |name: &str, from: u64, to: u64| Span {
            name: name.to_owned(),
            from: from * 1_000,
            to: to * 1_000,
            runs: Vec::new(),
            says_all: false,
        };
        let spans = [span("a", 100, 200), span("b", 230, 300)];
        let of = |ended: u64| session_of(&spans, ended, 1).map(|it| it.name.as_str());
        assert_eq!(of(99), None);
        assert_eq!(of(100), Some("a"));
        assert_eq!(of(229), Some("a"));
        assert_eq!(of(240), None, "it may be the end of either");
        assert_eq!(of(261), Some("b"));
        assert_eq!(of(361), None);
    }

    #[test]
    fn a_run_a_session_says_is_its_own_whatever_the_others_may_have() {
        let span = |name: &str, runs: &[u64]| Span {
            name: name.to_owned(),
            from: 100_000,
            to: 200_000,
            runs: runs.to_vec(),
            says_all: false,
        };
        let of = |spans: &[Span], count: usize| {
            let it = session_of(spans, 150, count);
            it.map(|it| it.name.clone())
        };
        let (a, b) = ("a".to_owned(), "b".to_owned());
        assert_eq!(of(&[span("a", &[]), span("b", &[150])], 1), Some(b));
        assert_eq!(of(&[span("a", &[150, 150]), span("b", &[])], 2), Some(a));
        // Two windows end a run in the same second: which is which is not said.
        assert_eq!(of(&[span("a", &[150]), span("b", &[150])], 2), None);
        // One of the two runs kept is of neither, perhaps.
        assert_eq!(of(&[span("a", &[150]), span("b", &[])], 2), None);
        // One that says all of its runs, and not this one, has not it.
        let closed = Span {
            says_all: true,
            ..span("a", &[])
        };
        assert_eq!(of(&[closed], 1), None);
    }
}
