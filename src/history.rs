//! What tells `gamme history` and `gamme sessions` (`cli.rs`, `docs/cli.md`) what was played since a
//! moment, when nobody was listening: what was written since, which session a run was of, whether one is
//! still recorded, which runs won something. It only reads.
//!
//! - **Nothing is missed between two answers**: what is played is written a little after it was, longer
//!   when a write fails, so a file written since a moment counts as well as what it says happened since
//!   ([`written`]). An answer says where the next question starts ([`Next`]).
//! - **Nothing is guessed**: a run is kept without its session. Its time says which, when it can be of
//!   one alone ([`session_of`]).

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

    /// Whether the session in `path` is still recorded: the window that began it, whose process its name
    /// says, holds it locked. None when that cannot be known.
    pub fn is_recording(&self, path: &Path) -> Option<bool> {
        let held = self.held.as_ref()?;
        let process = path.file_name()?.to_str()?.split('-').nth(1)?;
        let inode = fs::metadata(path).ok()?.ino();
        let is_held = held.contains(&(inode, process.parse().ok()?));
        (is_held || self.all).then_some(is_held)
    }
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
}

/// The session of a run that ended at `ended` (seconds since the epoch, as it is kept): none when two
/// may have it.
pub fn session_of(spans: &[Span], ended: u64) -> Option<&Span> {
    let mut those = spans.iter().filter(|it| {
        let to = it.to.saturating_add(ENDS_WITHIN);
        (it.from / 1_000..=to / 1_000).contains(&ended)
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

/// How the run that ended at `ended` (seconds since the epoch) was played; none when the session does not
/// say which it was.
pub fn way(session: &Session, ended: u64) -> Option<Way> {
    let ended = ended.saturating_mul(1_000).saturating_sub(session.started);
    let judged = || session.notes.iter().filter(|note| note.grade.is_some());
    // It is kept to the second: what was struck within that one may be the next run's.
    let before = judged().filter(|note| note.at <= ended);
    let within = judged().filter(|note| note.at > ended && note.at - ended < 1_000);
    let mut runs: BTreeSet<u32> = within.map(|note| note.run).collect();
    runs.extend(before.map(|note| note.run).max());
    let run = runs.pop_first().filter(|_| runs.is_empty())?;

    let its = || judged().filter(|note| note.run == run);
    let last = its().map(|note| note.at).max()?;
    let settings = session.settings.iter().filter(|(at, _)| *at <= last);
    let hands = settings.last()?.1.hands;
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
    // then. The best there is now is that of the first run that has it.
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
        Won::Stars { stars, before } => {
            if all && again.stars == progress.stars {
                return true;
            }
            *before = None;
            *stars == progress.stars
        }
    });
    won
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_locks_held_on_whole_files_are_read() {
        let locks = "1: FLOCK  ADVISORY  WRITE 1234 103:02:5678 0 EOF\n\
                     1: -> FLOCK  ADVISORY  WRITE 99 103:02:5678 0 EOF\n\
                     2: POSIX  ADVISORY  READ 7 00:1a:8 128 128\n\
                     3: FLOCK  ADVISORY\n";
        assert_eq!(parse(locks), HashSet::from([(5678, 1234)]));
    }

    #[test]
    fn a_run_is_of_a_session_only_when_no_other_may_have_it() {
        let span = |name: &str, from: u64, to: u64| Span {
            name: name.to_owned(),
            from: from * 1_000,
            to: to * 1_000,
        };
        let spans = [span("a", 100, 200), span("b", 230, 300)];
        let of = |ended: u64| session_of(&spans, ended).map(|it| it.name.as_str());
        assert_eq!(of(99), None);
        assert_eq!(of(100), Some("a"));
        assert_eq!(of(229), Some("a"));
        assert_eq!(of(240), None, "it may be the end of either");
        assert_eq!(of(261), Some("b"));
        assert_eq!(of(361), None);
    }
}
