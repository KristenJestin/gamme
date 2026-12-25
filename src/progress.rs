//! The progress of each piece (design §5.4), kept locally, never sent anywhere: the stars it has
//! earned, its best score at each speed, the history of its runs, and the steps of the practice
//! ladder passed (`ladder.rs`).
//!
//! - **Where**: `$XDG_STATE_HOME/gamme/progress/<id>.json`, one file per piece, named by the
//!   piece's id in the library (`library.rs`): a file that cannot be read costs one piece's
//!   progress, not all. The folders are `0700` and the files `0600` (`config::write_private`),
//!   each written beside and renamed over the old one. A removed piece keeps its file: the same
//!   score imported again is the same piece (same id), and gets its stars back.
//! - **What**: `{"version": 1, "stars": 2, "best": {"50": 2300, "75": 4100}, "history": [...],
//!   "ladder": {"1-4": [0, 1, 2, 3], "5-8": [0]}}`.
//!   - `stars` is the best a run ever earned (`stars.rs`) and is never lowered: a worse run does
//!     not take a star away.
//!   - `best` is the highest score at each speed (the run's slowest, in percent), of the runs that
//!     stand for the piece: the whole piece once, both hands, with the wait off. A score from a part of
//!     the piece, from one hand, helped by the wait, or with notes played again (a loop, a way
//!     back), would not compare with another. One kept
//!     before both hands were asked for stays. The only hand of a piece written for one is all of it.
//!   - `one_hand` is the same for one hand of a piece written for two: `{"right left": {"right": {"50":
//!     1900}}}`. The first key is the hand each staff is given to, in order ([`OneHand`]): given to others,
//!     the same hand has other notes, whose score would not compare; given back, its best is there again. It
//!     is apart from `best`, which every version reads as that of all the notes, and what is read of a
//!     progress elsewhere (`cli.rs`, `history.rs`) says nothing of it.
//!   - `history` is every run that ended, oldest first, the last [`HISTORY`] of them: about
//!     150 bytes a run, so 30 KB at most per piece.
//!   - `ladder` is the steps passed of each passage, by its id (`passages.rs`), each step by its
//!     place in the ladder's (`ladder.rs`), from 0; none is ever taken away. One passed over for
//!     want of notes is not among them. The ids are not checked here: one the piece has no passage
//!     for (the cutting changed) stays as it is, for a version that knows it. A version from before the ladder
//!     writes the whole of it back, as any key it does not know: the format is the same.
//!   - `reading` is the best warm-up on each passage's notes (`warm_up.rs`), by the passage's id and
//!     the hand read (`right`, `left`, `both`): `{"1-4": {"right": [7, 8]}}`, 7 notes of 8 right the
//!     first time. Never lowered, and as the ladder for a version that does not know it. It is no run,
//!     and no star. What is there in another shape, a later version's (the whole of it, a passage's
//!     or a hand's), stays as it was: a warm-up whose place it has is not kept
//!     ([`Store::keep_readings_at`]). Two whole numbers that cannot be a result, for one of those
//!     hands, are no other shape but damage: what cannot be read.
//!   - `times` is when each step was passed, `{"steps": {"1-4": {"0": 1767200000000}}}`, and each best
//!     warm-up set, `{"reading": {"1-4": {"right": [7, 8, 1767200000000]}}}`, in ms since the epoch. A
//!     best says its result again: an older version that keeps a better one leaves the time as it was,
//!     which is then not that of the best there is. What was kept without its time has none there.
//!   - `ways` is how the runs were played, each found by its `at`, `speed` and `score`: `{"at":
//!     1767200000, "speed": 50, "score": 2300, "hands": "both", "bars": [[1, 32], "32a"]}`, the bars
//!     something was judged in, as the score prints them, numbers that follow each other by the first
//!     and the last. One goes with its run. Its session is not here: the session says it
//!     (`sessions.rs`), and may be erased.
//!   - The last three are apart from the rest, for a version that does not know them: it writes them back
//!     as they were, where a key added to a run would be lost. In another shape, they say nothing and
//!     stay so: a best of one hand whose place it has is not kept.
//! - **A change** reads the file, applies the run or the steps and writes it again, one at a time
//!   whatever the process (`Store::change`): it holds a lock (`flock`) on the progress folder
//!   itself, so no lock file is ever left, and the system frees it when its process dies. Reading
//!   takes no lock: a file is replaced whole. A lock still held by another process after [`WAIT`]
//!   fails the change, and the file stays as it is. Where folders cannot be locked (some network
//!   file systems), the changes take turns in the process only, and the error output says so.
//! - **Forgetting** ([`Store::forgetting`]) renames the files before it removes them, so that one
//!   that fails, or that a crash interrupts, gives them all back.
//! - **What cannot be read** never loses the piece nor stops a run: a file that is not JSON, or
//!   whose parts are not what they should be, shows what could be read and nothing more. Before
//!   the next change replaces it, its content is kept beside it as
//!   `<id>.json.unreadable-<seconds>` (then `-2`, `-3`… for others of the same second), once
//!   for the same content, however many changes fail after it. Keys this version does not know are written back as they were. A file of a newer format
//!   (`version` above [`FORMAT`]), or damaged there (`version` not written as a whole number), is
//!   read the same way for what is shown, but never written nor copied aside: another version's
//!   meanings are not ours to change. A key written twice in one object, which Gamme never does,
//!   is read as the last one says, unnoticed.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard, Once};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::practice::Playing;
use crate::run_end::Summary;
use crate::timeline::{Hand, PartHand};
use crate::{config, library, paths, stars};

/// The format this version writes.
pub const FORMAT: u64 = 1;

/// How many runs a piece keeps: the latest ones.
pub const HISTORY: usize = 200;

/// How long a change waits for another process's: far more than one takes, unless that process is
/// stuck, and short enough not to hold the background threads the window counts on.
const WAIT: Duration = Duration::from_secs(5);

/// How often it looks whether the other process is done.
const LOOK: Duration = Duration::from_millis(2);

/// One run that ended, as it is kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Run {
    /// When it ended, in seconds since the epoch.
    pub at: u64,
    /// The slowest speed it was played at, in percent.
    pub speed: u32,
    pub score: u64,
    /// The share of its timed notes perfect or good, in percent; none when nothing was timed.
    #[serde(default)]
    pub accuracy: Option<u32>,
    #[serde(default)]
    pub best_combo: u32,
    /// The stars it earned.
    pub stars: u8,
    /// Whether the wait was on while it played, even for a part of it.
    #[serde(default)]
    pub waited: bool,
    /// Whether the falling notes were shown while it played.
    #[serde(default)]
    pub aided: bool,
    /// Whether it went over the whole piece, once: false too when a passage was played again. A run
    /// kept before that was asked may have been.
    #[serde(default)]
    pub whole: bool,
    /// Whether every note of the piece was the player's: both hands. None in a run kept before this
    /// was, and written back so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub both: Option<bool>,
}

impl Run {
    /// The run `summary` is the end of, ended at `at` (seconds since the epoch).
    pub fn of(summary: &Summary, at: u64) -> Self {
        Self {
            at,
            speed: summary.feat.speed,
            score: summary.standing.score,
            accuracy: summary.feat.accuracy,
            best_combo: summary.standing.best_combo,
            stars: summary.stars,
            waited: summary.feat.waited,
            aided: summary.feat.aided,
            whole: summary.feat.whole && !summary.again,
            both: Some(summary.both),
        }
    }

    /// Whether its score is a candidate for the best of its speed (see the module).
    fn counts_for_best(&self) -> bool {
        self.both == Some(true) && self.compares()
    }

    /// Whether its score compares with others of the same notes and speed.
    fn compares(&self) -> bool {
        self.whole && !self.waited && self.score > 0 && self.speed > 0
    }
}

/// One hand of a piece written for two, as its best scores are kept: by the hand each staff is given to,
/// which says what its notes are.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OneHand {
    hand: Hand,
    rows: String,
}

impl OneHand {
    /// None when `playing` is no hand alone. `rows` are the hands of the piece's parts, in order.
    pub fn of(playing: Playing, rows: &[PartHand]) -> Option<Self> {
        let hand = match playing {
            Playing::Right => Hand::Right,
            Playing::Left => Hand::Left,
            Playing::Both | Playing::Listen => return None,
        };
        let rows = rows.iter().map(|row| match row {
            PartHand::Right => "right",
            PartHand::Left => "left",
            PartHand::Split => "split",
        });
        Some(Self {
            hand,
            rows: rows.collect::<Vec<_>>().join(" "),
        })
    }

    fn key(&self) -> &'static str {
        match self.hand {
            Hand::Right => "right",
            Hand::Left => "left",
        }
    }
}

/// How a run was played.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct How {
    pub hands: Playing,
    /// The bars something was judged in, as the player sees them, each once, in the order of the piece.
    pub bars: Vec<String>,
}

/// The most bars a run is read to have: a damaged file may say any number.
const MOST_BARS: usize = 10_000;

impl How {
    fn parse(way: &Value) -> Option<Self> {
        let mut bars = Vec::new();
        for bar in way.get("bars")?.as_array()? {
            if let Some(bar) = bar.as_str() {
                bars.push(bar.to_owned());
                continue;
            }
            let (first, last): (u32, u32) = serde_json::from_value(bar.clone()).ok()?;
            if last < first || (last - first) as usize >= MOST_BARS - bars.len().min(MOST_BARS) {
                return None;
            }
            bars.extend((first..=last).map(|bar| bar.to_string()));
        }
        let hands = serde_json::from_value(way.get("hands")?.clone()).ok()?;
        Some(Self { hands, bars })
    }

    /// The bars as they are kept: a piece may have hundreds, and each of its runs most of them.
    fn packed(&self) -> Vec<Value> {
        let mut packed = Vec::new();
        let mut span: Option<(u32, u32)> = None;
        for bar in &self.bars {
            let number = bar.parse::<u32>().ok();
            let number = number.filter(|number| number.to_string() == *bar);
            if let (Some(number), Some((_, last))) = (number, &mut span)
                && last.checked_add(1) == Some(number)
            {
                *last = number;
                continue;
            }
            packed.extend(span.take().map(|span| json!(span)));
            match number {
                Some(number) => span = Some((number, number)),
                None => packed.push(json!(bar)),
            }
        }
        packed.extend(span.map(|span| json!(span)));
        packed
    }
}

/// Whether `way`, one of `ways`, may be that of `run`.
fn is_of(way: &Value, run: &Run) -> bool {
    let of = [
        ("at", run.at),
        ("speed", run.speed.into()),
        ("score", run.score),
    ];
    of.iter()
        .all(|(key, value)| way.get(key).and_then(Value::as_u64) == Some(*value))
}

/// What a run did to the progress it was added to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// It earned more stars than any run before: the piece's stars are now its.
    pub new_stars: bool,
    /// Its score beat the best kept at its speed (the first score at a speed beats nothing).
    pub new_best: bool,
    /// Whether its score stands for the piece: it could be the best of its speed.
    pub counted: bool,
    /// The best kept at its speed before it.
    pub before: Option<u64>,
    /// The piece's stars, its own among them.
    pub stars: u8,
    /// What it did to the best of the only hand it was played with, in a piece written for two: the three
    /// above are of all the notes.
    pub one_hand: Option<Compared>,
}

/// A score beside the best kept of the same notes at the same speed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Compared {
    /// The hand it was played with, when it is one of two.
    pub hand: Option<Hand>,
    /// The best before it.
    pub before: Option<u64>,
    /// Whether it beat that one: the first beats nothing.
    pub new_best: bool,
}

impl Outcome {
    /// What its score is compared with; none when no best is kept of such a run.
    pub fn compared(&self) -> Option<Compared> {
        let whole = self.counted.then_some(Compared {
            hand: None,
            before: self.before,
            new_best: self.new_best,
        });
        whole.or(self.one_hand)
    }
}

/// A warm-up's result: how many notes were right the first time, of how many.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Best {
    pub right: u32,
    pub of: u32,
}

impl Best {
    fn parse(value: &Value) -> Option<Self> {
        let [right, of] = value.as_array()?.as_slice() else {
            return None;
        };
        // Written with a point (`7.0`), a whole number is the same one.
        let number = |value: &Value| {
            let whole = value.as_f64().filter(|number| number.fract() == 0.)?;
            (0. ..=f64::from(u32::MAX))
                .contains(&whole)
                .then_some(whole as u32)
        };
        let (right, of) = (number(right)?, number(of)?);
        (of > 0 && right <= of).then_some(Self { right, of })
    }

    /// Whether `value`, which is none, is a damaged one of `hand` rather than a later version's: it
    /// is written as one, and says what cannot be.
    fn is_damaged(hand: &str, value: &Value) -> bool {
        let two = value.as_array().filter(|numbers| numbers.len() == 2);
        let whole = |number: &Value| number.is_u64() || number.is_i64();
        ["right", "left", "both"].contains(&hand)
            && two.is_some_and(|numbers| numbers.iter().all(whole))
    }

    /// A greater share of its notes, or the same of more notes.
    pub fn beats(self, other: Self) -> bool {
        let share = |a: Self, b: Self| u64::from(a.right) * u64::from(b.of);
        (share(self, other), self.of) > (share(other, self), other.of)
    }
}

/// Now, in ms since the epoch.
pub fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |since| since.as_millis() as u64)
}

/// The warm-ups to keep, by the passage's id and the hand read.
#[cfg(test)]
pub type Readings = BTreeMap<(String, &'static str), Best>;

/// What a warm-up did to what was kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BestKept {
    /// It beat the best kept (the first one beats nothing).
    pub new_best: bool,
    /// The best there is now.
    pub best: Best,
}

/// Why a warm-up is not kept where there is something this version does not know.
pub fn unknown_shape() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "a warm-up kept there is of a shape this version does not know: left as it is",
    )
}

/// A format that is not this version's to write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Foreign {
    /// Above [`FORMAT`].
    Newer,
    /// Not a whole number, which no Gamme writes: the file is damaged.
    Unknown,
}

/// What a file held that this version leaves as it was, or could not read.
#[derive(Clone, Debug, Default, PartialEq)]
struct Held {
    /// Why its format is not this version's to write, when it is not.
    foreign: Option<Foreign>,
    /// The keys this version does not know.
    extra: Map<String, Value>,
    /// What `reading` had in a shape this version does not know, at its place there: a hand's in its
    /// passage's object, a passage's, or the whole.
    reading: Option<Value>,
    /// Whether something was left out for want of being readable.
    lossy: bool,
}

/// One piece's progress.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Progress {
    /// The most stars a run earned, 0 to [`stars::MOST`].
    pub stars: u8,
    /// The best score at each speed, in percent.
    pub best: BTreeMap<u32, u64>,
    /// The runs, oldest first.
    pub history: Vec<Run>,
    /// The steps passed of each passage, by [`crate::passages::Passage::id`].
    pub ladder: BTreeMap<String, BTreeSet<u32>>,
    /// The best warm-up on each passage's notes, by [`crate::passages::Passage::id`] and hand.
    pub reading: BTreeMap<String, BTreeMap<String, Best>>,
    held: Held,
}

/// What the home screen shows of a piece's progress.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Glance {
    pub stars: u8,
    /// The best score at the fastest speed that has one: `(speed in percent, score)`.
    pub top: Option<(u32, u64)>,
    /// Whether the piece was ever played to the end of a run.
    pub played: bool,
}

impl Progress {
    /// What a file says, as far as it can be read (see the module).
    pub fn parse(bytes: &[u8]) -> Self {
        let Ok(Value::Object(mut file)) = serde_json::from_slice::<Value>(bytes) else {
            return Self {
                held: Held {
                    lossy: true,
                    ..Held::default()
                },
                ..Self::default()
            };
        };
        let mut lossy = false;
        let foreign = file
            .remove("version")
            .and_then(|value| match value.as_u64() {
                None => Some(Foreign::Unknown),
                Some(version) => (version > FORMAT).then_some(Foreign::Newer),
            });
        let stars = file
            .remove("stars")
            .map_or(0, |value| match value.as_u64() {
                Some(number) => number.min(u64::from(stars::MOST)) as u8,
                None => {
                    lossy = true;
                    0
                }
            });
        let mut best = BTreeMap::new();
        match file.remove("best") {
            None => {}
            Some(Value::Object(entries)) => {
                for (speed, score) in entries {
                    match (speed.parse::<u32>(), score.as_u64()) {
                        (Ok(speed), Some(score)) => {
                            best.insert(speed, score);
                        }
                        _ => lossy = true,
                    }
                }
            }
            Some(_) => lossy = true,
        }
        let mut history = Vec::new();
        match file.remove("history") {
            None => {}
            Some(Value::Array(runs)) => {
                for run in runs {
                    match serde_json::from_value::<Run>(run) {
                        Ok(run) => history.push(Run {
                            stars: run.stars.min(stars::MOST),
                            ..run
                        }),
                        Err(_) => lossy = true,
                    }
                }
            }
            Some(_) => lossy = true,
        }
        history.drain(..history.len().saturating_sub(HISTORY));
        let mut ladder: BTreeMap<String, BTreeSet<u32>> = BTreeMap::new();
        match file.remove("ladder") {
            None => {}
            Some(Value::Object(passages)) => {
                for (passage, steps) in passages {
                    let Value::Array(steps) = steps else {
                        lossy = true;
                        continue;
                    };
                    let passed = ladder.entry(passage).or_default();
                    for step in steps {
                        match step.as_u64().map(u32::try_from) {
                            Some(Ok(step)) => {
                                passed.insert(step);
                            }
                            _ => lossy = true,
                        }
                    }
                }
            }
            Some(_) => lossy = true,
        }
        let mut reading: BTreeMap<String, BTreeMap<String, Best>> = BTreeMap::new();
        let mut unknown = None;
        match file.remove("reading") {
            None => {}
            Some(Value::Object(passages)) => {
                let mut others = Map::new();
                for (passage, hands) in passages {
                    let Value::Object(hands) = hands else {
                        others.insert(passage, hands);
                        continue;
                    };
                    let mut other = Map::new();
                    let kept = reading.entry(passage.clone()).or_default();
                    for (hand, best) in hands {
                        match Best::parse(&best) {
                            Some(best) => {
                                kept.insert(hand, best);
                            }
                            None if Best::is_damaged(&hand, &best) => lossy = true,
                            None => {
                                other.insert(hand, best);
                            }
                        }
                    }
                    if !other.is_empty() {
                        others.insert(passage, Value::Object(other));
                    }
                }
                if !others.is_empty() {
                    unknown = Some(Value::Object(others));
                }
            }
            whole => unknown = whole,
        }
        Self {
            stars,
            best,
            history,
            ladder,
            reading,
            held: Held {
                foreign,
                extra: file,
                reading: unknown,
                lossy,
            },
        }
    }

    /// The file as it is kept: what was not read as it was, what is known as it stands now.
    fn to_json(&self) -> serde_json::Result<Vec<u8>> {
        let mut file = self.held.extra.clone();
        file.insert("version".into(), FORMAT.into());
        file.insert("stars".into(), self.stars.into());
        let best = self
            .best
            .iter()
            .map(|(speed, score)| (speed.to_string(), Value::from(*score)))
            .collect();
        file.insert("best".into(), Value::Object(best));
        file.insert("history".into(), serde_json::to_value(&self.history)?);
        // A piece never practised on the ladder says nothing of it.
        if !self.ladder.is_empty() {
            file.insert("ladder".into(), serde_json::to_value(&self.ladder)?);
        }
        let hands = |hands: &BTreeMap<String, Best>| {
            let hand = |(hand, best): (&String, &Best)| {
                (hand.clone(), Value::from(vec![best.right, best.of]))
            };
            Value::Object(hands.iter().map(hand).collect())
        };
        let passages = self.reading.iter();
        let passages = passages.map(|(passage, of)| (passage.clone(), hands(of)));
        let mut passages: Map<String, Value> = passages.collect();
        let reading = match &self.held.reading {
            None => (!passages.is_empty()).then_some(Value::Object(passages)),
            Some(Value::Object(others)) => {
                for (passage, other) in others {
                    match (passages.get_mut(passage), other) {
                        (Some(Value::Object(hands)), Value::Object(other)) => {
                            hands.extend(other.clone());
                        }
                        _ => {
                            passages.insert(passage.clone(), other.clone());
                        }
                    }
                }
                Some(Value::Object(passages))
            }
            whole => whole.clone(),
        };
        if let Some(reading) = reading {
            file.insert("reading".into(), reading);
        }
        serde_json::to_vec_pretty(&Value::Object(file))
    }

    /// What is kept beside the rest at `path`, in the objects there.
    fn aside(&self, path: [&str; 4]) -> Option<&Value> {
        let [first, path @ ..] = path;
        let first = self.held.extra.get(first)?;
        path.iter().try_fold(first, |place, key| place.get(key))
    }

    /// Puts `value` at `path`, nothing in the place of what is there when there is none. Where another
    /// version has something else on the way, it stays and nothing is kept.
    fn keep_aside(&mut self, path: [&str; 4], value: Option<Value>) {
        if value.is_none() && self.aside(path).is_none() {
            return;
        }
        let [on_the_way @ .., last] = path;
        let mut place = &mut self.held.extra;
        for key in on_the_way {
            let next = place.entry(key).or_insert_with(|| Map::new().into());
            let Value::Object(next) = next else {
                return;
            };
            place = next;
        }
        place.insert(last.to_owned(), value.unwrap_or(Value::Null));
    }

    /// When `step` of `passage` was passed, in ms since the epoch; none when it was not kept.
    pub fn step_at(&self, passage: &str, step: u32) -> Option<u64> {
        self.aside(["times", "steps", passage, &step.to_string()])?
            .as_u64()
    }

    /// When the best warm-up of `passage` with `hand` was set, in ms since the epoch; none when it was not
    /// kept.
    pub fn reading_at(&self, passage: &str, hand: &str) -> Option<u64> {
        let best = self.reading.get(passage)?.get(hand)?;
        let kept = self.aside(["times", "reading", passage, hand])?;
        let (right, of, at): (u32, u32, u64) = serde_json::from_value(kept.clone()).ok()?;
        (Best { right, of } == *best).then_some(at)
    }

    /// How the run at `index` of the history was played; none when it was not kept.
    pub fn how(&self, index: usize) -> Option<How> {
        let run = self.history.get(index)?;
        let is_same =
            |other: &&Run| (other.at, other.speed, other.score) == (run.at, run.speed, run.score);
        let ways = self.held.extra.get("ways")?.as_array()?;
        let ways: Vec<&Value> = ways.iter().filter(|way| is_of(way, run)).collect();
        // Of two runs no one could tell apart, only when each has its own.
        if ways.len() != self.history.iter().filter(is_same).count() {
            return None;
        }
        let before = self.history[..index].iter().filter(is_same).count();
        How::parse(ways[before])
    }

    /// The best score kept of `hand`, or of all the notes without one, at `speed` percent.
    pub fn best_of(&self, hand: Option<&OneHand>, speed: u32) -> Option<u64> {
        match hand {
            Some(hand) => {
                let speed = speed.to_string();
                self.aside(["one_hand", &hand.rows, hand.key(), &speed])?
                    .as_u64()
            }
            None => self.best.get(&speed).copied(),
        }
    }

    /// Those of `hand`, by their speed.
    pub fn bests_of(&self, hand: &OneHand) -> BTreeMap<u32, u64> {
        let kept = self.held.extra.get("one_hand");
        let kept = kept.and_then(|kept| kept.get(&hand.rows)?.get(hand.key())?.as_object());
        let bests = kept.into_iter().flatten();
        bests
            .filter_map(|(speed, best)| Some((speed.parse().ok()?, best.as_u64()?)))
            .collect()
    }

    /// [`Progress::add`], and the best of `hand` when the run was played with it alone.
    pub fn add_with(&mut self, run: Run, hand: Option<&OneHand>) -> Outcome {
        let one_hand = hand.and_then(|hand| self.compare_with(&run, hand));
        Outcome {
            one_hand,
            ..self.add(run)
        }
    }

    /// `run` beside the best of `hand`, which it becomes when it beats it. None when it is no candidate, or
    /// when another version has something else in its place.
    fn compare_with(&mut self, run: &Run, hand: &OneHand) -> Option<Compared> {
        if run.both != Some(false) || !run.compares() {
            return None;
        }
        let speed = run.speed.to_string();
        let path = ["one_hand", &hand.rows, hand.key(), &speed];
        let before = match self.aside(path) {
            Some(kept) => Some(kept.as_u64()?),
            None => None,
        };
        if before.is_none_or(|before| run.score > before) {
            self.keep_aside(path, Some(run.score.into()));
            // Not where something else is on the way.
            self.aside(path)?;
        }
        Some(Compared {
            hand: Some(hand.hand),
            before,
            new_best: before.is_some_and(|before| run.score > before),
        })
    }

    /// [`Progress::add_with`], with how the run was played when that is known.
    fn add_played(&mut self, run: Run, how: Option<&How>, hand: Option<&OneHand>) -> Outcome {
        let way = how.map(|how| {
            json!({
                "at": run.at, "speed": run.speed, "score": run.score,
                "hands": how.hands, "bars": how.packed(),
            })
        });
        let outcome = self.add_with(run, hand);
        if let Some(way) = way {
            let ways = self.held.extra.entry("ways");
            if let Value::Array(ways) = ways.or_insert_with(|| json!([])) {
                ways.push(way);
                // Those of the runs that are gone.
                ways.retain(|way| {
                    way.get("at").is_none() || self.history.iter().any(|run| is_of(way, run))
                });
            }
        }
        outcome
    }

    /// [`Progress::pass_step`], `at` a moment in ms since the epoch when it is known. A step passed
    /// before stays as it was, without a time if it had none.
    fn pass_step_at(&mut self, passage: &str, step: u32, at: Option<u64>) {
        let passed = self.ladder.get(passage);
        if passed.is_none_or(|passed| !passed.contains(&step)) {
            self.pass_step(passage, step);
            let path = ["times", "steps", passage, &step.to_string()];
            self.keep_aside(path, at.map(Value::from));
        }
    }

    /// [`Progress::read`], `at` a moment in ms since the epoch when it is known: that of the best there is
    /// now, when it is this one.
    fn read_at(&mut self, passage: &str, hand: &str, read: Best, at: Option<u64>) -> BestKept {
        let hands = self.reading.get(passage);
        let before = hands.and_then(|hands| hands.get(hand)).copied();
        let kept = self.read(passage, hand, read);
        if before != Some(kept.best) {
            let at = at.map(|at| json!([read.right, read.of, at]));
            self.keep_aside(["times", "reading", passage, hand], at);
        }
        kept
    }

    /// `step` of `passage` is passed, with those that were.
    pub fn pass_step(&mut self, passage: &str, step: u32) {
        self.ladder
            .entry(passage.to_owned())
            .or_default()
            .insert(step);
    }

    /// Whether the place of a warm-up has something this version does not know.
    fn holds_unknown(&self, passage: &str, hand: &str) -> bool {
        match &self.held.reading {
            None => false,
            Some(Value::Object(passages)) => match passages.get(passage) {
                None => false,
                Some(Value::Object(hands)) => hands.contains_key(hand),
                Some(_) => true,
            },
            Some(_) => true,
        }
    }

    /// A warm-up on the notes of `passage` with `hand` is over: its best is never lowered.
    pub fn read(&mut self, passage: &str, hand: &str, read: Best) -> BestKept {
        let hands = self.reading.entry(passage.to_owned()).or_default();
        let kept = hands.get(hand).copied();
        let new_best = kept.is_some_and(|kept| read.beats(kept));
        let best = kept.filter(|_| !new_best).unwrap_or(read);
        hands.insert(hand.to_owned(), best);
        BestKept { new_best, best }
    }

    /// Adds a run that ended: the stars never go down, the best score of its speed goes up when
    /// it is beaten, and the history keeps the last [`HISTORY`] runs.
    pub fn add(&mut self, run: Run) -> Outcome {
        let mut outcome = Outcome {
            new_stars: run.stars > self.stars,
            new_best: false,
            counted: run.counts_for_best(),
            before: self.best.get(&run.speed).copied(),
            stars: self.stars.max(run.stars),
            one_hand: None,
        };
        self.stars = self.stars.max(run.stars);
        if run.counts_for_best() {
            match self.best.get(&run.speed) {
                None => {
                    self.best.insert(run.speed, run.score);
                }
                Some(&kept) if run.score > kept => {
                    self.best.insert(run.speed, run.score);
                    outcome.new_best = true;
                }
                Some(_) => {}
            }
        }
        self.history.push(run);
        self.history
            .drain(..self.history.len().saturating_sub(HISTORY));
        outcome
    }

    /// Why the file may hold more than what was read of it, as a phrase that goes after its name.
    pub fn trouble(&self) -> Option<&'static str> {
        match self.held.foreign {
            Some(Foreign::Newer) => Some("is of a newer Gamme"),
            Some(Foreign::Unknown) => Some("is damaged"),
            None => self.held.lossy.then_some("is damaged"),
        }
    }

    pub fn glance(&self) -> Glance {
        Glance {
            stars: self.stars,
            top: self
                .best
                .iter()
                .next_back()
                .map(|(speed, score)| (*speed, *score)),
            played: !self.history.is_empty(),
        }
    }
}

/// The progress folder; clones are cheap, and nothing is held open.
#[derive(Clone, Debug)]
pub struct Store {
    folder: PathBuf,
    /// [`WAIT`], but for a save as the app quits ([`Store::waiting`]) and in the tests.
    wait: Duration,
    /// [`fs::File::try_lock`], but in the tests: no file system there refuses a lock.
    lock: fn(&fs::File) -> Result<(), fs::TryLockError>,
}

/// The changes of progress files take turns in the process, before the folder's lock is asked for
/// ([`Store::turn`]).
static CHANGES: Mutex<()> = Mutex::new(());

/// The turn of one change, over when it goes.
pub(crate) struct Turn {
    /// The progress folder, locked; none where folders cannot be.
    folder: Option<fs::File>,
    _process: MutexGuard<'static, ()>,
}

impl Drop for Turn {
    fn drop(&mut self) {
        // Not only closed: a program spawned on another thread holds a copy of every open file
        // between its fork and its exec, and the lock is shared by all of the file's copies.
        if let Some(folder) = &self.folder {
            let _ = folder.unlock();
        }
    }
}

/// Progress being forgotten ([`Store::forgetting`]). Each file takes a name nothing reads first,
/// its own and `.forgotten-<process>-<count>`. They are removed for good once it is
/// [`done`](Forgetting::done), and are all back under their names if it is dropped before, or at the
/// next start after a crash ([`Store::put_back`]).
pub struct Forgetting {
    turn: Option<Turn>,
    folder: PathBuf,
    /// The path of each file taken, and the one it has meanwhile.
    aside: Vec<(PathBuf, PathBuf)>,
    /// What a crash left of the same pieces.
    left: Vec<PathBuf>,
}

impl Forgetting {
    /// Takes a piece's progress away, what was set aside of it included.
    pub fn take(&mut self, id: &str) -> io::Result<()> {
        static FORGOTTEN: AtomicU64 = AtomicU64::new(0);
        let name = Store::name(id)?;
        if self.turn.is_none() {
            return Ok(());
        }
        let unreadable = library::unreadable(&name);
        // All of them before any takes another name.
        let files = fs::read_dir(&self.folder)?.collect::<io::Result<Vec<_>>>()?;
        for file in files {
            let (path, file) = (file.path(), file.file_name());
            let file = file.to_string_lossy();
            let (was, left) = match forgotten(&file) {
                Some((was, _)) => (was, true),
                None => (&*file, false),
            };
            if was != name && !was.starts_with(&unreadable) {
                continue;
            }
            if left {
                self.left.push(path);
            } else {
                let aside = self.folder.join(format!(
                    "{file}{MARK}{}-{}",
                    std::process::id(),
                    FORGOTTEN.fetch_add(1, Relaxed)
                ));
                fs::rename(&path, &aside)?;
                self.aside.push((path, aside));
            }
        }
        Ok(())
    }

    /// The progress taken is forgotten for good.
    pub fn done(mut self) {
        let aside = std::mem::take(&mut self.aside).into_iter();
        let aside = aside.map(|(_, aside)| aside);
        for file in aside.chain(std::mem::take(&mut self.left)) {
            if let Err(error) = fs::remove_file(&file) {
                eprintln!("gamme: {} is left behind: {error}", file.display());
            }
        }
    }
}

impl Drop for Forgetting {
    fn drop(&mut self) {
        if self.aside.is_empty() {
            return;
        }
        for (path, aside) in self.aside.drain(..) {
            if let Err(error) = give_back(&aside, &path) {
                eprintln!("gamme: {} is not put back: {error}", aside.display());
            }
        }
        sync(&self.folder);
    }
}

/// What comes after the name of a file being forgotten.
const MARK: &str = ".forgotten-";

/// The name `file` had before it was being forgotten, and the process that forgets it.
pub(crate) fn forgotten(file: &str) -> Option<(&str, u32)> {
    let (was, by) = file.rsplit_once(MARK)?;
    let (process, _) = by.split_once('-')?;
    Some((was, process.parse().ok()?))
}

/// Gives a file its name back. One written there since stays, for nothing old goes over it: the file
/// is then kept beside, as one that could not be read is.
fn give_back(aside: &Path, path: &Path) -> io::Result<()> {
    let mut to = path.to_owned();
    let mut copy = 1;
    while fs::symlink_metadata(&to).is_ok() {
        copy += 1;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        to = path.with_file_name(format!("{name}.unreadable-{copy}"));
    }
    fs::rename(aside, to)
}

/// Puts a folder's names on disk. Best effort: some file systems do not take it.
fn sync(folder: &Path) {
    if let Ok(folder) = fs::File::open(folder) {
        folder.sync_all().ok();
    }
}

/// Whether `folder` is still the one at `path`, not one removed or moved since it was opened.
fn is_at(folder: &fs::File, path: &Path) -> io::Result<bool> {
    let opened = folder.metadata()?;
    Ok(fs::metadata(path).is_ok_and(|now| (now.dev(), now.ino()) == (opened.dev(), opened.ino())))
}

impl Store {
    /// The store of the state folder, `None` when there is no home to keep it in.
    pub fn open() -> Option<Self> {
        Some(Self::at(&paths::state()?))
    }

    /// The store of a state folder: its files are in `progress/` there.
    pub fn at(state: &Path) -> Self {
        Self {
            folder: state.join("progress"),
            wait: WAIT,
            lock: fs::File::try_lock,
        }
    }

    /// The same store, whose changes wait for another process's for `wait` at most.
    pub fn waiting(self, wait: Duration) -> Self {
        Self { wait, ..self }
    }

    fn name(id: &str) -> io::Result<String> {
        if !library::is_id(id) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{id:?} is not a piece's id"),
            ));
        }
        Ok(format!("{id}.json"))
    }

    /// A piece's progress: nothing yet when there is no file, and what could be read when there
    /// is one that could not be read whole. Blocking.
    pub fn load(&self, id: &str) -> Progress {
        let Ok(name) = Self::name(id) else {
            return Progress::default();
        };
        match fs::read(self.folder.join(&name)) {
            Ok(bytes) => Progress::parse(&bytes),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Progress::default(),
            Err(error) => {
                eprintln!("gamme: the progress {name} cannot be read: {error}");
                Progress::default()
            }
        }
    }

    /// The progress of each of `ids`, for the home screen. Blocking.
    pub fn glances<'a>(&self, ids: impl IntoIterator<Item = &'a str>) -> HashMap<String, Glance> {
        ids.into_iter()
            .map(|id| (id.to_owned(), self.load(id).glance()))
            .collect()
    }

    /// [`Store::record_played`], how it was played being unknown.
    #[cfg(test)]
    pub fn record(&self, id: &str, run: Run) -> io::Result<Outcome> {
        self.record_played(id, run, None, None)
    }

    /// Adds a run to a piece's progress and keeps it, with how it was played when that is known, and `hand`
    /// when it was played with one alone: what it did to the progress as the file had it then, whichever
    /// process wrote it. Blocking.
    pub fn record_played(
        &self,
        id: &str,
        run: Run,
        how: Option<&How>,
        hand: Option<&OneHand>,
    ) -> io::Result<Outcome> {
        self.change(id, |progress| progress.add_played(run, how, hand))
    }

    /// [`Store::pass_steps_at`], no time being known.
    #[cfg(test)]
    pub fn pass_steps(&self, id: &str, steps: &BTreeSet<(String, u32)>) -> io::Result<()> {
        self.pass_steps_at(id, steps.iter().map(|step| (step, None)))
    }

    /// Keeps that these steps, each of its passage, are passed, with those kept before, and when (ms
    /// since the epoch) if that is known. Blocking.
    pub fn pass_steps_at<'a>(
        &self,
        id: &str,
        steps: impl IntoIterator<Item = (&'a (String, u32), Option<u64>)>,
    ) -> io::Result<()> {
        self.change(id, |progress| {
            for ((passage, step), at) in steps {
                progress.pass_step_at(passage, *step, at);
            }
        })
    }

    /// [`Store::keep_readings_at`], no time being known.
    #[cfg(test)]
    pub fn keep_readings(
        &self,
        id: &str,
        readings: &Readings,
    ) -> io::Result<BTreeMap<(String, &'static str), BestKept>> {
        let readings = readings.iter().map(|(of, best)| (of, *best, None));
        self.keep_readings_at(id, readings.collect())
    }

    /// Keeps these warm-ups, each with when it was read (ms since the epoch) if that is known, unless
    /// better ones are: what each did to what was kept. One whose place has what this version does not
    /// know is not among them; none kept is an error. Not one left out beside others: it would be said
    /// of those kept, for it comes back with each of them. Who asks says it of the one that just ended.
    /// Blocking.
    pub fn keep_readings_at(
        &self,
        id: &str,
        readings: Vec<(&(String, &'static str), Best, Option<u64>)>,
    ) -> io::Result<BTreeMap<(String, &'static str), BestKept>> {
        let is_none = readings.is_empty();
        let kept: BTreeMap<_, _> = self.change(id, |progress| {
            let keep =
                |((passage, hand), best, at): (&(String, &'static str), Best, Option<u64>)| {
                    if progress.holds_unknown(passage, hand) {
                        return None;
                    }
                    let kept = progress.read_at(passage, hand, best, at);
                    Some(((passage.clone(), *hand), kept))
                };
            readings.into_iter().filter_map(keep).collect()
        })?;
        if kept.is_empty() && !is_none {
            return Err(unknown_shape());
        }
        Ok(kept)
    }

    /// [`Store::pass_steps`], of one.
    #[cfg(test)]
    pub fn pass_step(&self, id: &str, passage: &str, step: u32) -> io::Result<()> {
        self.pass_steps(id, &BTreeSet::from([(passage.to_owned(), step)]))
    }

    /// When a progress, or the days played (`daily.rs`, in the same folder), was last written, by any window:
    /// each one is renamed into the folder. `None` while there is no folder.
    pub fn changed_at(&self) -> Option<SystemTime> {
        fs::metadata(&self.folder).ok()?.modified().ok()
    }

    /// Whether something is kept of this piece.
    pub fn has(&self, id: &str) -> bool {
        Self::name(id).is_ok_and(|name| self.folder.join(name).is_file())
    }

    /// [`Store::forgetting`], of one piece.
    #[cfg(test)]
    pub fn forget(&self, id: &str) -> io::Result<()> {
        let mut forgetting = self.forgetting()?;
        forgetting.take(id)?;
        forgetting.done();
        Ok(())
    }

    /// Forgets the progress of pieces together, all of it or none: only when the player asks for it.
    /// It has the store's turn until it is over: nothing is forgotten yet when that turn does not
    /// come. Blocking.
    pub fn forgetting(&self) -> io::Result<Forgetting> {
        // Nothing was ever kept: no folder is made for it.
        let turn = self.folder.is_dir().then(|| self.turn()).transpose()?;
        Ok(Forgetting {
            turn,
            folder: self.folder.clone(),
            aside: Vec::new(),
            left: Vec::new(),
        })
    }

    /// Gives back their names to the files a crash left while they were being forgotten: whether
    /// there was any. For the window's start. Blocking.
    pub fn put_back(&self) -> bool {
        let interrupted = || {
            let entries = fs::read_dir(&self.folder).into_iter().flatten();
            entries.filter_map(Result::ok).filter_map(|entry| {
                let name = entry.file_name();
                let (was, process) = forgotten(name.to_str()?)?;
                config::is_gone(process).then(|| (entry.path(), self.folder.join(was)))
            })
        };
        if interrupted().next().is_none() {
            return false;
        }
        // One under way has its turn: those seen in ours are of none.
        let Ok(_turn) = self.turn() else {
            return false;
        };
        let mut any = false;
        for (aside, path) in interrupted().collect::<Vec<_>>() {
            any |= give_back(&aside, &path).is_ok();
        }
        if any {
            sync(&self.folder);
        }
        any
    }

    /// Where the files are, `daily.rs`'s among them.
    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    /// Waits until no other change is under way: as long as it takes in this process, where each
    /// one ends, then for [`WAIT`] at most in another, which may be stuck.
    pub(crate) fn turn(&self) -> io::Result<Turn> {
        let process = CHANGES
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Ok(Turn {
            folder: self.lock_folder()?,
            _process: process,
        })
    }

    /// The progress folder, locked against the other processes; none when it cannot be.
    fn lock_folder(&self) -> io::Result<Option<fs::File>> {
        let until = Instant::now() + self.wait;
        loop {
            config::private_folder(&self.folder)?;
            // Opened again at each look: a lock on a folder since replaced keeps no one out.
            let folder = fs::File::open(&self.folder)?;
            match (self.lock)(&folder) {
                Ok(()) if is_at(&folder, &self.folder)? => return Ok(Some(folder)),
                Ok(()) | Err(fs::TryLockError::WouldBlock) => {}
                // Not a lock held but a folder that cannot have one: the progress is kept all
                // the same.
                Err(fs::TryLockError::Error(error)) => {
                    static SAID: Once = Once::new();
                    SAID.call_once(|| {
                        eprintln!(
                            "gamme: the progress folder cannot be locked, another Gamme writing \
                             the same piece may undo a change: {error}"
                        );
                    });
                    return Ok(None);
                }
            }
            if Instant::now() >= until {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "another Gamme does not finish writing the progress",
                ));
            }
            std::thread::sleep(LOOK);
        }
    }

    /// Changes a piece's progress and keeps it: one change at a time ([`Store::turn`]), the file
    /// read again each time. A file that was not read whole is kept aside first, and one of a
    /// newer format, or whose version is damaged, is refused (see the module).
    fn change<T>(&self, id: &str, change: impl FnOnce(&mut Progress) -> T) -> io::Result<T> {
        let name = Self::name(id)?;
        let _turn = self.turn()?;
        let path = self.folder.join(&name);
        let (mut progress, original) = match fs::read(&path) {
            Ok(bytes) => (Progress::parse(&bytes), Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Progress::default(), None),
            Err(error) => return Err(error),
        };
        if let Some(foreign) = progress.held.foreign {
            let (kind, why) = match foreign {
                Foreign::Newer => (io::ErrorKind::Unsupported, "newer than this version's"),
                Foreign::Unknown => (io::ErrorKind::InvalidData, "not one Gamme writes"),
            };
            return Err(io::Error::new(
                kind,
                format!("{name} is of a format {why} ({FORMAT}): left as it is"),
            ));
        }
        if let Some(bytes) = original.filter(|_| progress.held.lossy) {
            library::put_aside(&self.folder, &name, &bytes)?;
        }
        let outcome = change(&mut progress);
        let json = progress.to_json().map_err(io::Error::other)?;
        config::write_private(&self.folder, &name, &json)?;
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt as _;

    use super::*;
    use crate::judge::{Grade, Judgement};

    const ID: &str = "0123456789abcdef01234567";
    const OTHER: &str = "fedcba9876543210fedcba98";

    fn run(speed: u32, score: u64, stars: u8) -> Run {
        Run {
            at: 1_700_000_000,
            speed,
            score,
            accuracy: Some(95),
            best_combo: 12,
            stars,
            waited: false,
            aided: true,
            whole: true,
            both: Some(true),
        }
    }

    /// A state folder of its own in a temporary one, never the real home's.
    fn state() -> (tempfile::TempDir, Store) {
        let home = tempfile::tempdir().unwrap();
        let store = Store::at(&home.path().join("state/gamme"));
        (home, store)
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    fn file(store: &Store, id: &str) -> PathBuf {
        store.folder.join(format!("{id}.json"))
    }

    #[test]
    fn a_star_earned_is_there_after_a_restart() {
        let (home, store) = state();
        assert_eq!(store.load(ID), Progress::default());
        let outcome = store.record(ID, run(50, 2_300, 1)).unwrap();
        assert_eq!(
            outcome,
            Outcome {
                new_stars: true,
                new_best: false,
                counted: true,
                before: None,
                stars: 1,
                one_hand: None,
            }
        );
        // A restart: a store opened again on the same folder.
        let again = Store::at(&home.path().join("state/gamme"));
        let progress = again.load(ID);
        assert_eq!(progress.stars, 1);
        assert_eq!(progress.best.get(&50), Some(&2_300));
        assert_eq!(progress.history, [run(50, 2_300, 1)]);
        assert_eq!(
            progress.glance(),
            Glance {
                stars: 1,
                top: Some((50, 2_300)),
                played: true
            }
        );
        // Another piece has its own.
        assert_eq!(again.load(OTHER), Progress::default());
    }

    /// 2026-01-01T00:00:00Z, in ms.
    const NEW_YEAR: u64 = 1_767_225_600_000;

    fn how(hands: Playing, bars: &[&str]) -> How {
        How {
            hands,
            bars: bars.iter().map(|bar| (*bar).to_owned()).collect(),
        }
    }

    fn step(passage: &str, step: u32) -> (String, u32) {
        (passage.to_owned(), step)
    }

    #[test]
    fn when_a_step_was_passed_is_there_after_a_restart_and_never_moves() {
        let (home, store) = state();
        let (first, second) = (step("1-4", 0), step("1-4", 1));
        store
            .pass_steps(ID, &BTreeSet::from([second.clone()]))
            .unwrap();
        store.pass_steps_at(ID, [(&first, Some(NEW_YEAR))]).unwrap();
        // Both are passed again, a day later.
        let later = Some(NEW_YEAR + 86_400_000);
        store
            .pass_steps_at(ID, [(&first, later), (&second, later)])
            .unwrap();
        let progress = Store::at(&home.path().join("state/gamme")).load(ID);
        assert_eq!(progress.ladder["1-4"], BTreeSet::from([0, 1]));
        assert_eq!(progress.step_at("1-4", 0), Some(NEW_YEAR));
        assert_eq!(progress.step_at("1-4", 1), None, "no time is made up");
        assert_eq!(progress.trouble(), None);
    }

    #[test]
    fn when_a_best_result_on_the_notes_was_set_is_that_of_the_best_there_is() {
        let (home, store) = state();
        let of = ("1-4".to_owned(), "right");
        let read = |right: u32, at: Option<u64>| {
            let best = Best { right, of: 8 };
            store.keep_readings_at(ID, vec![(&of, best, at)]).unwrap();
            let progress = Store::at(&home.path().join("state/gamme")).load(ID);
            assert_eq!(progress.trouble(), None);
            let best = progress.reading["1-4"]["right"].right;
            (best, progress.reading_at("1-4", "right"))
        };
        assert_eq!(read(6, Some(NEW_YEAR)), (6, Some(NEW_YEAR)));
        // As good, or worse, later.
        assert_eq!(read(6, Some(NEW_YEAR + 1)), (6, Some(NEW_YEAR)));
        assert_eq!(read(5, Some(NEW_YEAR + 2)), (6, Some(NEW_YEAR)));
        assert_eq!(read(7, Some(NEW_YEAR + 3)), (7, Some(NEW_YEAR + 3)));
        // A better one whose time is not known has not that of the one before.
        assert_eq!(read(8, None), (8, None));
    }

    #[test]
    fn how_a_run_was_played_is_there_after_a_restart_and_goes_with_it() {
        let (home, store) = state();
        let printed = ["0", "1", "2", "3", "3a", "4", "5", "1", "007", "9"];
        let left = how(Playing::Left, &printed);
        store
            .record_played(ID, run(50, 2_300, 1), Some(&left), None)
            .unwrap();
        store.record(ID, run(50, 2_400, 1)).unwrap();
        let both = how(Playing::Both, &["1"]);
        store
            .record_played(ID, run(75, 900, 1), Some(&both), None)
            .unwrap();
        let load = || Store::at(&home.path().join("state/gamme")).load(ID);
        let progress = load();
        assert_eq!(progress.how(0), Some(left));
        assert_eq!(progress.how(1), None, "it was not kept");
        assert_eq!(progress.how(2), Some(both.clone()));
        assert_eq!(progress.history.len(), 3);
        for score in 0..HISTORY as u64 {
            store
                .record_played(ID, run(100, score, 1), Some(&both), None)
                .unwrap();
        }
        let ways = load().held.extra["ways"].as_array().unwrap().len();
        assert_eq!(ways, HISTORY, "those of the runs that are gone go too");
    }

    #[test]
    fn two_runs_no_one_can_tell_apart_have_how_they_were_played_only_when_both_do() {
        let (_home, store) = state();
        let ways = [how(Playing::Left, &["1"]), how(Playing::Right, &["2"])];
        for way in &ways {
            store
                .record_played(ID, run(50, 100, 1), Some(way), None)
                .unwrap();
        }
        let progress = store.load(ID);
        assert_eq!([0, 1].map(|at| progress.how(at).unwrap()), ways);
        store.record(ID, run(50, 100, 1)).unwrap();
        let progress = store.load(ID);
        assert_eq!([0, 1, 2].map(|at| progress.how(at)), [None, None, None]);
    }

    /// A progress as Gamme 0.5 wrote it, before the times were kept.
    fn as_before() -> Value {
        json!({
            "version": 1, "stars": 2, "best": {"50": 2_300},
            "history": [{
                "at": 1_700_000_000, "speed": 50, "score": 2_300, "accuracy": 95, "best_combo": 12,
                "stars": 2, "waited": false, "aided": true, "whole": true, "both": true,
            }],
            "ladder": {"1-4": [0, 1]}, "reading": {"1-4": {"right": [7, 8]}},
        })
    }

    fn put(store: &Store, holds: &Value) {
        config::private_folder(&store.folder).unwrap();
        fs::write(file(store, ID), holds.to_string()).unwrap();
    }

    fn held(store: &Store) -> Value {
        serde_json::from_slice(&fs::read(file(store, ID)).unwrap()).unwrap()
    }

    #[test]
    fn a_progress_of_before_the_times_loses_nothing_and_is_given_none() {
        let (_home, store) = state();
        put(&store, &as_before());
        let progress = store.load(ID);
        assert_eq!(progress.trouble(), None);
        assert_eq!((progress.stars, progress.history.len()), (2, 1));
        assert_eq!(progress.step_at("1-4", 1), None);
        assert_eq!(progress.reading_at("1-4", "right"), None);
        assert_eq!(progress.how(0), None);
        // Something new is kept beside it.
        let new = step("1-4", 2);
        store.pass_steps_at(ID, [(&new, Some(NEW_YEAR))]).unwrap();
        let mut wanted = as_before();
        wanted["ladder"]["1-4"] = json!([0, 1, 2]);
        wanted["times"] = json!({"steps": {"1-4": {"2": NEW_YEAR}}});
        assert_eq!(held(&store), wanted);
    }

    /// What Gamme 0.5 writes of a file it changes: a run as it knows it, and at the top the keys it does
    /// not know as they were. Not to be changed.
    fn written_by_the_one_before(mut holds: Value) -> Value {
        let known = [
            "at",
            "speed",
            "score",
            "accuracy",
            "best_combo",
            "stars",
            "waited",
            "aided",
            "whole",
            "both",
        ];
        for run in holds["history"].as_array_mut().unwrap() {
            let run = run.as_object_mut().unwrap();
            run.retain(|key, _| known.contains(&key.as_str()));
        }
        holds
    }

    #[test]
    fn an_older_gamme_that_writes_the_file_loses_no_time_and_makes_none_up() {
        let (_home, store) = state();
        let of = ("1-4".to_owned(), "right");
        let passed = step("1-4", 0);
        let left = how(Playing::Left, &["1", "2"]);
        store
            .pass_steps_at(ID, [(&passed, Some(NEW_YEAR))])
            .unwrap();
        let best = Best { right: 6, of: 8 };
        store
            .keep_readings_at(ID, vec![(&of, best, Some(NEW_YEAR))])
            .unwrap();
        store
            .record_played(ID, run(50, 2_300, 1), Some(&left), None)
            .unwrap();
        let mut written = written_by_the_one_before(held(&store));
        put(&store, &written);
        let progress = store.load(ID);
        assert_eq!(progress.step_at("1-4", 0), Some(NEW_YEAR));
        assert_eq!(progress.reading_at("1-4", "right"), Some(NEW_YEAR));
        assert_eq!(progress.how(0), Some(left));
        // It keeps a step and a better result of its own.
        written["ladder"]["1-4"] = json!([0, 1]);
        written["reading"]["1-4"]["right"] = json!([7, 8]);
        put(&store, &written);
        let progress = store.load(ID);
        assert_eq!(progress.step_at("1-4", 1), None);
        assert_eq!(
            progress.reading_at("1-4", "right"),
            None,
            "it is that of another"
        );
    }

    #[test]
    fn times_of_another_shape_say_nothing_and_stay_as_they_were() {
        let (_home, store) = state();
        let mut kept = as_before();
        kept["times"] = json!({"steps": 5, "x": [1]});
        kept["ways"] = json!({"x": 1});
        put(&store, &kept);
        let new = step("5-8", 0);
        store.pass_steps_at(ID, [(&new, Some(NEW_YEAR))]).unwrap();
        let both = how(Playing::Both, &["1"]);
        store
            .record_played(ID, run(50, 10, 0), Some(&both), None)
            .unwrap();
        let now = held(&store);
        assert_eq!(
            (&now["times"], &now["ways"]),
            (&kept["times"], &kept["ways"])
        );
        let progress = store.load(ID);
        assert_eq!((progress.step_at("5-8", 0), progress.how(1)), (None, None));
        assert!(progress.ladder["5-8"].contains(&0));
        // Bars beyond any piece.
        kept["ways"] = json!([{
            "at": 1_700_000_000, "speed": 50, "score": 2_300, "hands": "both",
            "bars": [[0, 9_000], [0, u32::MAX]],
        }]);
        put(&store, &kept);
        assert_eq!(store.load(ID).how(0), None);
    }

    #[test]
    fn a_forgotten_piece_leaves_nothing_and_the_others_stay() {
        let (_home, store) = state();
        // Nothing was ever kept: nothing to forget, and no folder made for it.
        store.forget(ID).unwrap();
        assert!(!store.folder.exists());
        store.record(ID, run(50, 2_300, 1)).unwrap();
        store.record(OTHER, run(50, 100, 1)).unwrap();
        fs::write(file(&store, ID), "not json").unwrap();
        // The next change sets the unreadable file aside.
        store.record(ID, run(50, 2_300, 1)).unwrap();
        assert!(store.has(ID));
        store.forget(ID).unwrap();
        assert!(!store.has(ID));
        assert_eq!(fs::read_dir(&store.folder).unwrap().count(), 1);
        assert_eq!(store.load(OTHER).stars, 1);
        assert!(store.forget("../x").is_err());
    }

    #[test]
    fn stars_are_never_lowered_and_the_best_score_is_per_speed() {
        let (_home, store) = state();
        store.record(ID, run(75, 4_000, 2)).unwrap();
        // A worse run: fewer stars, a lower score at the same speed.
        let worse = store.record(ID, run(75, 3_000, 0)).unwrap();
        assert_eq!((worse.new_stars, worse.new_best), (false, false));
        assert_eq!((worse.before, worse.stars), (Some(4_000), 2));
        // The same stars again are no new best, a higher score is.
        let same = store.record(ID, run(75, 4_500, 2)).unwrap();
        assert_eq!(
            same,
            Outcome {
                new_stars: false,
                new_best: true,
                counted: true,
                before: Some(4_000),
                stars: 2,
                one_hand: None,
            }
        );
        // Another speed has its own best, and a first score beats nothing.
        let slower = store.record(ID, run(50, 100, 1)).unwrap();
        assert_eq!((slower.new_stars, slower.new_best), (false, false));
        assert_eq!((slower.before, slower.stars), (None, 2));
        let progress = store.load(ID);
        assert_eq!(progress.stars, 2);
        assert_eq!(progress.best, BTreeMap::from([(50, 100), (75, 4_500)]));
        assert_eq!(progress.history.len(), 4);
        assert_eq!(
            progress.glance().top,
            Some((75, 4_500)),
            "the fastest speed"
        );
    }

    #[test]
    fn only_a_whole_run_of_both_hands_with_the_wait_off_sets_a_best_score() {
        let mut progress = Progress::default();
        let one_hand = Run {
            both: Some(false),
            ..run(100, 900, 0)
        };
        let part = Run {
            whole: false,
            ..run(100, 900, 0)
        };
        let waited = Run {
            waited: true,
            ..run(100, 900, 0)
        };
        let nothing = run(100, 0, 0);
        for skipped in [part, waited, nothing, one_hand] {
            progress.add(skipped);
        }
        assert_eq!(progress.best, BTreeMap::new());
        assert_eq!(progress.history.len(), 4, "all of them are in the history");
        assert!(progress.glance().played);
        assert_eq!(progress.glance().top, None);
        progress.add(run(100, 900, 0));
        assert_eq!(progress.best, BTreeMap::from([(100, 900)]));
    }

    /// The hand of a piece on two staves, given as they are written.
    fn hand(playing: Playing) -> OneHand {
        OneHand::of(playing, &[PartHand::Right, PartHand::Left]).unwrap()
    }

    /// A run of one hand of two.
    fn alone(speed: u32, score: u64) -> Run {
        Run {
            both: Some(false),
            ..run(speed, score, 0)
        }
    }

    /// A file of before them loses nothing, and what `best` means does not change.
    #[test]
    fn the_best_of_one_hand_is_kept_beside_those_of_a_progress_of_before() {
        let (_home, store) = state();
        put(&store, &as_before());
        let right = hand(Playing::Right);
        assert_eq!(store.load(ID).best_of(Some(&right), 50), None);
        let record = |run: Run, playing: Playing| {
            let hand = hand(playing);
            store.record_played(ID, run, None, Some(&hand)).unwrap()
        };
        let first = record(alone(50, 1_900), Playing::Right);
        assert!(
            !first.counted && !first.new_best,
            "it is not of all the notes"
        );
        let compared = |before, new_best, hand| {
            Some(Compared {
                hand: Some(hand),
                before,
                new_best,
            })
        };
        assert_eq!(first.compared(), compared(None, false, Hand::Right));
        // Each hand and each speed has its own.
        record(alone(75, 700), Playing::Right);
        record(alone(50, 300), Playing::Left);
        let mut wanted = as_before();
        wanted["one_hand"] =
            json!({"right left": {"right": {"50": 1_900, "75": 700}, "left": {"50": 300}}});
        let mut now = held(&store);
        let history = now["history"].as_array_mut().unwrap();
        assert_eq!(history.len(), 4);
        history.truncate(1);
        assert_eq!(now, wanted);

        // Never lowered, and beaten by more alone.
        let worse = record(alone(50, 1_900), Playing::Right).compared();
        assert_eq!(worse, compared(Some(1_900), false, Hand::Right));
        let better = record(alone(50, 2_000), Playing::Right).compared();
        assert_eq!(better, compared(Some(1_900), true, Hand::Right));
        let progress = store.load(ID);
        assert_eq!(progress.trouble(), None);
        let bests = progress.bests_of(&right);
        assert_eq!(bests, BTreeMap::from([(50, 2_000), (75, 700)]));
        assert_eq!(progress.best_of(Some(&right), 50), Some(2_000));
        assert_eq!(progress.best_of(None, 50), Some(2_300));
        assert_eq!(progress.best, BTreeMap::from([(50, 2_300)]));
        assert_eq!(progress.glance().top, Some((50, 2_300)));
    }

    #[test]
    fn no_other_run_sets_the_best_of_one_hand() {
        let mut progress = Progress::default();
        let right = hand(Playing::Right);
        let part = Run {
            whole: false,
            ..alone(50, 900)
        };
        let waited = Run {
            waited: true,
            ..alone(50, 900)
        };
        // The last has every note of the piece: it is written for that hand alone.
        for other in [part, waited, alone(50, 0), run(50, 900, 1)] {
            assert_eq!(progress.add_with(other, Some(&right)).one_hand, None);
        }
        assert_eq!(progress.bests_of(&right), BTreeMap::new());
        assert_eq!(progress.best_of(None, 50), Some(900));
        assert_eq!(progress.add_with(alone(50, 900), None).one_hand, None);
    }

    #[test]
    fn a_hand_given_other_staves_has_other_notes_and_its_best_is_back_with_them() {
        use PartHand::{Left, Right, Split};
        let mut progress = Progress::default();
        let of = |rows: &[PartHand]| OneHand::of(Playing::Right, rows).unwrap();
        let (before, after) = (of(&[Right, Left]), of(&[Split, Left]));
        progress.add_with(alone(50, 900), Some(&before));
        assert_eq!(progress.best_of(Some(&after), 50), None);
        progress.add_with(alone(50, 100), Some(&after));
        assert_eq!(progress.best_of(Some(&after), 50), Some(100));
        assert_eq!(progress.best_of(Some(&before), 50), Some(900));
        assert_eq!(OneHand::of(Playing::Both, &[Right]), None);
    }

    #[test]
    fn an_older_gamme_and_a_later_one_keep_the_best_of_one_hand_as_it_was() {
        let (_home, store) = state();
        let right = hand(Playing::Right);
        store
            .record_played(ID, alone(50, 1_900), None, Some(&right))
            .unwrap();
        let written = written_by_the_one_before(held(&store));
        put(&store, &written);
        assert_eq!(store.load(ID).best_of(Some(&right), 50), Some(1_900));
        // What a later one put there is not known here, and is not written over.
        for later in [
            json!({"right left": {"right": {"50": [1_900, "gold"]}}}),
            json!({"right left": "none"}),
            json!([1, 2]),
        ] {
            let mut holds = written.clone();
            holds["one_hand"] = later.clone();
            put(&store, &holds);
            let outcome = store.record_played(ID, alone(50, 9_000), None, Some(&right));
            assert_eq!(outcome.unwrap().one_hand, None, "{later}");
            assert_eq!(held(&store)["one_hand"], later);
            let progress = store.load(ID);
            assert_eq!(progress.bests_of(&right), BTreeMap::new());
            assert_eq!(progress.trouble(), None);
        }
    }

    /// The run of these judgements (the grade, whether it was timed), a note each but for a wrong
    /// key, over a piece of `owed` notes.
    fn played(judged: &[(Grade, bool)], owed: usize, both: bool) -> Run {
        let judgements: Vec<Judgement> = (0..)
            .zip(judged)
            .map(|(at, &(grade, timed))| Judgement {
                grade,
                key: 60,
                note: (grade != Grade::Wrong).then_some(at),
                measure: 0,
                pass: 0,
                offset_ms: None,
                timed,
                speed: 1.,
                at_ms: at as f64 * 500.,
            })
            .collect();
        let summary = Summary::of(&judgements, owed, both, true, true, &[50, 100]);
        Run::of(&summary, 1_700_000_000)
    }

    #[test]
    fn a_run_of_one_hand_is_kept_as_such_and_sets_no_best_score() {
        let (_home, store) = state();
        let notes = [(Grade::Perfect, true); 4];
        store.record(ID, played(&notes, 4, false)).unwrap();
        let kept = store.load(ID);
        assert_eq!(
            (kept.history[0].both, kept.history[0].score),
            (Some(false), 1_000)
        );
        assert_eq!(kept.best, BTreeMap::new());
        store.record(ID, played(&notes, 4, true)).unwrap();
        let kept = store.load(ID);
        assert_eq!(kept.history[1].both, Some(true));
        assert_eq!(kept.best, BTreeMap::from([(100, 1_000)]));
    }

    #[test]
    fn the_wait_used_in_a_part_of_the_run_leaves_its_points_and_no_best_score() {
        let mut progress = Progress::default();
        // Off, on, off: 100, 50 twice, 100 three times.
        let run = played(
            &[
                (Grade::Perfect, true),
                (Grade::Perfect, false),
                (Grade::Perfect, true),
            ],
            3,
            true,
        );
        assert_eq!((run.score, run.whole, run.waited), (500, true, true));
        progress.add(run);
        assert_eq!(progress.best, BTreeMap::new());
    }

    #[test]
    fn a_run_with_nothing_struck_earns_no_point_and_no_best_score() {
        let mut progress = Progress::default();
        let run = played(&[(Grade::Missed, true); 4], 4, true);
        assert_eq!((run.score, run.best_combo, run.stars), (0, 0, 0));
        assert!(run.whole);
        progress.add(run);
        assert_eq!(progress.best, BTreeMap::new());
    }

    /// A file as an earlier beta wrote it: its runs say nothing of the hands.
    const EARLIER: &str = r#"{"version":1,"stars":2,"best":{"50":2300,"75":4100},"history":[
        {"at":5,"speed":50,"score":2300,"accuracy":92,"best_combo":9,"stars":1,
         "waited":false,"aided":true,"whole":true},
        {"at":6,"speed":75,"score":4100,"accuracy":95,"best_combo":14,"stars":2,
         "waited":false,"aided":true,"whole":true}]}"#;

    #[test]
    fn a_file_of_an_earlier_beta_is_read_whole_and_its_runs_written_back_as_they_were() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        fs::write(file(&store, ID), EARLIER).unwrap();
        let progress = store.load(ID);
        assert!(!progress.held.lossy);
        assert_eq!(progress.best, BTreeMap::from([(50, 2_300), (75, 4_100)]));
        let hands: Vec<_> = progress.history.iter().map(|run| run.both).collect();
        assert_eq!(hands, [None, None]);
        store.record(ID, run(75, 10, 0)).unwrap();
        // Nothing was set aside as unreadable.
        assert_eq!(fs::read_dir(&store.folder).unwrap().count(), 1);
        let runs = |bytes: &[u8]| {
            let file: Value = serde_json::from_slice(bytes).unwrap();
            file["history"].as_array().unwrap().clone()
        };
        let after = runs(&fs::read(file(&store, ID)).unwrap());
        assert_eq!(after[..2], runs(EARLIER.as_bytes())[..]);
        assert_eq!(after[2]["both"], true);
    }

    #[test]
    fn a_best_score_saved_is_never_erased_nor_lowered() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        fs::write(file(&store, ID), EARLIER).unwrap();
        let saved = BTreeMap::from([(50, 2_300), (75, 4_100)]);
        let one_hand = Run {
            both: Some(false),
            ..run(75, 9_000, 0)
        };
        let unsaid = Run {
            both: None,
            ..run(75, 9_000, 0)
        };
        let waited = Run {
            waited: true,
            ..run(75, 9_000, 0)
        };
        for other in [run(75, 10, 0), run(50, 0, 0), one_hand, unsaid, waited] {
            let outcome = store.record(ID, other.clone()).unwrap();
            assert_eq!(store.load(ID).best, saved, "{other:?}");
            assert!(!outcome.new_best, "{other:?}");
        }
        // Beaten by a run that counts, it goes up.
        assert!(store.record(ID, run(75, 4_200, 0)).unwrap().new_best);
        assert_eq!(
            store.load(ID).best,
            BTreeMap::from([(50, 2_300), (75, 4_200)])
        );
    }

    #[test]
    fn the_history_keeps_the_last_runs() {
        let (_home, store) = state();
        for n in 0..HISTORY as u64 + 5 {
            store.record(ID, run(100, n + 1, 0)).unwrap();
        }
        let history = store.load(ID).history;
        assert_eq!(history.len(), HISTORY);
        assert_eq!(
            history.first().unwrap().score,
            6,
            "the oldest five are gone"
        );
        assert_eq!(history.last().unwrap().score, HISTORY as u64 + 5);
    }

    #[test]
    fn the_folders_are_0700_and_the_file_0600_and_no_temporary_file_is_left() {
        let (home, store) = state();
        store.record(ID, run(50, 1, 0)).unwrap();
        store.record(ID, run(50, 2, 0)).unwrap();
        assert_eq!(mode(&home.path().join("state/gamme")), 0o700);
        assert_eq!(mode(&store.folder), 0o700);
        assert_eq!(mode(&file(&store, ID)), 0o600);
        let names: Vec<_> = fs::read_dir(&store.folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, [format!("{ID}.json").as_str()]);
    }

    #[test]
    fn a_folder_that_was_there_with_another_mode_is_made_0700() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        fs::set_permissions(&store.folder, fs::Permissions::from_mode(0o755)).unwrap();
        store.record(ID, run(50, 1, 0)).unwrap();
        assert_eq!(mode(&store.folder), 0o700);
    }

    #[test]
    fn a_file_that_is_not_progress_is_nothing_and_is_kept_aside_when_replaced() {
        for text in [
            "not json",
            "[1, 2]",
            "\"text\"",
            "",
            "{\"stars\": \"three\"}",
        ] {
            let (_home, store) = state();
            fs::create_dir_all(&store.folder).unwrap();
            fs::write(file(&store, ID), text).unwrap();
            let progress = store.load(ID);
            assert_eq!((progress.stars, progress.history.len()), (0, 0), "{text}");
            store.record(ID, run(50, 700, 1)).unwrap();
            // Replaced, with the old content kept beside it.
            assert_eq!(store.load(ID).stars, 1, "{text}");
            let aside: Vec<_> = fs::read_dir(&store.folder)
                .unwrap()
                .map(|entry| entry.unwrap())
                .filter(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with(&format!("{ID}.json.unreadable-"))
                })
                .collect();
            assert_eq!(aside.len(), 1, "{text}");
            assert_eq!(fs::read_to_string(aside[0].path()).unwrap(), text);
            assert_eq!(mode(&aside[0].path()), 0o600);
            // A second run finds a file that reads: nothing more is put aside.
            store.record(ID, run(50, 800, 1)).unwrap();
            assert_eq!(fs::read_dir(&store.folder).unwrap().count(), 2, "{text}");
        }
    }

    #[test]
    fn what_can_be_read_is_read_and_the_rest_is_kept_aside() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        let text = r#"{"version":1,"stars":2,"best":{"75":4100,"fast":9,"50":"x"},
            "history":[{"at":5,"speed":75,"score":4100,"stars":2},{"at":"then"},7]}"#;
        fs::write(file(&store, ID), text).unwrap();
        let progress = store.load(ID);
        assert_eq!(progress.stars, 2);
        assert_eq!(progress.best, BTreeMap::from([(75, 4_100)]));
        assert_eq!(progress.history.len(), 1, "a run that reads is kept");
        assert_eq!(
            progress.history[0].best_combo, 0,
            "a missing key is its default"
        );
        assert!(progress.held.lossy);
        store.record(ID, run(75, 100, 1)).unwrap();
        let after = store.load(ID);
        assert_eq!(after.stars, 2);
        assert_eq!(after.history.len(), 2);
        assert!(!after.held.lossy);
        let kept = fs::read_dir(&store.folder)
            .unwrap()
            .filter(|entry| {
                let name = entry.as_ref().unwrap().file_name();
                name.to_string_lossy().contains(".unreadable-")
            })
            .count();
        assert_eq!(kept, 1);
    }

    #[test]
    fn keys_this_version_does_not_know_are_written_back() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        fs::write(
            file(&store, ID),
            r#"{"version":1,"stars":1,"streak":{"days":3,"of":[60,75]},"note":"hi"}"#,
        )
        .unwrap();
        store.record(ID, run(50, 10, 1)).unwrap();
        let after: Value = serde_json::from_slice(&fs::read(file(&store, ID)).unwrap()).unwrap();
        assert_eq!(
            after["streak"],
            serde_json::json!({"days": 3, "of": [60, 75]})
        );
        assert_eq!(after["note"], "hi");
        assert_eq!(after["stars"], 1);
        assert_eq!(after["version"], FORMAT);
        assert_eq!(after["history"].as_array().unwrap().len(), 1);
        // Nothing was lost, so nothing was put aside.
        assert_eq!(fs::read_dir(&store.folder).unwrap().count(), 1);
    }

    #[test]
    fn the_steps_passed_are_there_after_a_restart_and_never_taken_away() {
        let (home, store) = state();
        for (passage, step) in [("1-4", 0), ("1-4", 2), ("5-7,9", 0), ("1-4", 1), ("1-4", 0)] {
            store.pass_step(ID, passage, step).unwrap();
        }
        let again = Store::at(&home.path().join("state/gamme"));
        let ladder = again.load(ID).ladder;
        let wanted = [
            ("1-4".to_owned(), BTreeSet::from([0, 1, 2])),
            ("5-7,9".to_owned(), BTreeSet::from([0])),
        ];
        assert_eq!(ladder, BTreeMap::from(wanted));
        assert!(again.load(OTHER).ladder.is_empty(), "another piece's own");
        assert_eq!(mode(&file(&store, ID)), 0o600);
    }

    #[test]
    fn the_ladder_and_the_runs_of_a_piece_do_not_touch_each_other() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        // As the version before the ladder wrote it.
        let text = r#"{"version":1,"stars":2,"best":{"75":4100},
            "history":[{"at":5,"speed":75,"score":4100,"stars":2,"whole":true}],"note":"hi"}"#;
        fs::write(file(&store, ID), text).unwrap();
        let before = store.load(ID);
        assert!(before.ladder.is_empty());
        store.pass_step(ID, "1-4", 3).unwrap();
        let after = store.load(ID);
        assert_eq!(
            (after.stars, &after.best, &after.history),
            (before.stars, &before.best, &before.history)
        );
        assert_eq!(after.held.extra, before.held.extra);
        store.record(ID, run(100, 9_000, 3)).unwrap();
        assert_eq!(store.load(ID).ladder, after.ladder);
        // Nothing was lost, so nothing was put aside.
        assert_eq!(fs::read_dir(&store.folder).unwrap().count(), 1);
    }

    fn reading(passage: &str, right: u32, of: u32) -> Readings {
        Readings::from([((passage.to_owned(), "right"), Best { right, of })])
    }

    #[test]
    fn the_best_warm_up_is_kept_and_never_lowered() {
        let (_home, store) = state();
        let keep = |right, of| {
            let kept = store.keep_readings(ID, &reading("1-4", right, of)).unwrap();
            let kept = kept.into_values().next().unwrap();
            (kept.new_best, kept.best.right, kept.best.of)
        };
        assert_eq!(keep(6, 8), (false, 6, 8), "the first beats nothing");
        assert_eq!(keep(5, 8), (false, 6, 8));
        assert_eq!(keep(6, 8), (false, 6, 8), "the same is no new best");
        assert_eq!(keep(7, 8), (true, 7, 8));
        // The parts' hands changed: another number of notes, compared by their share.
        assert_eq!(keep(9, 12), (false, 7, 8));
        assert_eq!(keep(14, 16), (true, 14, 16));
        // No run, no star, no step.
        let kept = store.load(ID);
        assert_eq!(
            (kept.stars, kept.history.len(), kept.ladder.len()),
            (0, 0, 0)
        );
        assert!(!kept.glance().played);
    }

    /// Each window read the piece before the other kept anything.
    #[test]
    fn two_windows_keep_both_their_warm_ups_and_what_the_other_did() {
        let (home, first) = state();
        let second = Store::at(&home.path().join("state/gamme"));
        let mut steps = BTreeSet::new();
        steps.insert(("1-4".to_owned(), 0));
        first.keep_readings(ID, &reading("1-4", 8, 8)).unwrap();
        second.pass_steps(ID, &steps).unwrap();
        second.keep_readings(ID, &reading("5-8", 3, 5)).unwrap();
        // A worse one of the same passage, by the window that has not seen the better.
        second.keep_readings(ID, &reading("1-4", 2, 8)).unwrap();
        first.record(ID, run(50, 10, 1)).unwrap();
        let kept = second.load(ID);
        assert_eq!(kept.reading["1-4"]["right"], Best { right: 8, of: 8 });
        assert_eq!(kept.reading["5-8"]["right"], Best { right: 3, of: 5 });
        assert!(kept.ladder["1-4"].contains(&0));
        assert_eq!(kept.stars, 1);
    }

    #[test]
    fn the_warm_ups_and_the_file_of_another_version_do_not_undo_each_other() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        // As the version before the warm-up wrote it, and hands a later one may read.
        let text = r#"{"version":1,"stars":2,"best":{"75":4100},"ladder":{"1-4":[0]},"note":"hi",
            "history":[{"at":5,"speed":75,"score":4100,"stars":2}],
            "reading":{"cut otherwise":{"thumbs":[1,2]}}}"#;
        fs::write(file(&store, ID), text).unwrap();
        let before = store.load(ID);
        store.keep_readings(ID, &reading("1-4", 7, 8)).unwrap();
        let after: Value = serde_json::from_slice(&fs::read(file(&store, ID)).unwrap()).unwrap();
        assert_eq!(
            after["reading"],
            serde_json::json!({"1-4": {"right": [7, 8]}, "cut otherwise": {"thumbs": [1, 2]}})
        );
        assert_eq!(
            (&after["note"], &after["version"]),
            (&"hi".into(), &FORMAT.into())
        );
        let kept = store.load(ID);
        assert_eq!(
            (kept.stars, &kept.best, &kept.history, &kept.ladder),
            (before.stars, &before.best, &before.history, &before.ladder)
        );
        assert_eq!(
            fs::read_dir(&store.folder).unwrap().count(),
            1,
            "nothing lost"
        );

        // One of a newer format is not written.
        let newer = r#"{"version":2,"reading":{"1-4":"well"}}"#;
        fs::write(file(&store, ID), newer).unwrap();
        let refused = store.keep_readings(ID, &reading("1-4", 7, 8)).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::Unsupported);
        assert_eq!(fs::read_to_string(file(&store, ID)).unwrap(), newer);
    }

    #[test]
    fn a_warm_up_that_cannot_be_read_costs_nothing_else() {
        let text = r#"{"version":1,"stars":1,"reading":{"1-4":{"right":[9,8],"left":[0,0],
            "both":[3,4]},"5-8":7}}"#;
        let read = Progress::parse(text.as_bytes());
        assert_eq!(read.stars, 1);
        assert_eq!(read.reading["1-4"].len(), 1);
        assert_eq!(read.reading["1-4"]["both"], Best { right: 3, of: 4 });
        assert!(read.held.lossy);
        for damaged in ["[9,8]", "[0,0]", "[-1,8]"] {
            let text = format!(r#"{{"version":1,"reading":{{"1-4":{{"left":{damaged}}}}}}}"#);
            let held = Progress::parse(text.as_bytes()).held;
            assert!(held.lossy && held.reading.is_none(), "{damaged}");
        }
    }

    #[test]
    fn warm_ups_of_a_shape_not_known_here_stay_as_they_were() {
        for reading in [
            r#""well""#,
            "[7,8]",
            "null",
            r#"{"1-4":"well"}"#,
            r#"{"1-4":[7,8],"5-8":{"right":[3,4]}}"#,
            r#"{"1-4":{"right":{"first":7,"of":8},"left":[3,4]}}"#,
            r#"{"1-4":{"right":[7,8,2],"left":[7.5,8],"both":null}}"#,
            r#"{"1-4":{"right":[7,8],"tempo":[120,90]}}"#,
        ] {
            let (_home, store) = state();
            fs::create_dir_all(&store.folder).unwrap();
            let text = format!(r#"{{"version":1,"stars":2,"reading":{reading}}}"#);
            fs::write(file(&store, ID), text).unwrap();
            store.record(ID, run(50, 10, 1)).unwrap();
            store.pass_step(ID, "1-4", 0).unwrap();
            let after: Value =
                serde_json::from_slice(&fs::read(file(&store, ID)).unwrap()).unwrap();
            let before: Value = serde_json::from_str(reading).unwrap();
            assert_eq!(after.get("reading"), Some(&before), "{reading}");
            assert_eq!(after["stars"], 2, "{reading}");
            assert_eq!(
                fs::read_dir(&store.folder).unwrap().count(),
                1,
                "{reading}: nothing lost, nothing put aside"
            );
        }
    }

    /// As a program that writes every number with a point does.
    #[test]
    fn a_warm_up_written_with_a_point_is_read_and_beaten() {
        for written in ["[7.0,8]", "[7,8.0]", "[7.0,8.0]"] {
            let (_home, store) = state();
            fs::create_dir_all(&store.folder).unwrap();
            let text = format!(r#"{{"version":1,"reading":{{"1-4":{{"right":{written}}}}}}}"#);
            fs::write(file(&store, ID), text).unwrap();
            let read = store.load(ID).reading;
            let read = read.get("1-4").and_then(|hands| hands.get("right"));
            assert_eq!(read, Some(&Best { right: 7, of: 8 }), "{written}");
            let kept = store.keep_readings(ID, &reading("1-4", 8, 8)).unwrap();
            assert!(kept.values().all(|kept| kept.new_best), "{written}");
            let best = Best { right: 8, of: 8 };
            assert_eq!(store.load(ID).reading["1-4"]["right"], best, "{written}");
        }
    }

    #[test]
    fn warm_ups_known_here_are_kept_beside_those_that_are_not() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        let text = r#"{"version":1,"reading":{"5-8":"well",
            "1-4":{"right":{"first":7,"of":8},"left":[3,4]}}}"#;
        fs::write(file(&store, ID), text).unwrap();
        let keep = |of: &[(&str, &'static str, u32)]| {
            let of = of.iter();
            let of = of
                .map(|&(passage, hand, right)| ((passage.to_owned(), hand), Best { right, of: 4 }));
            store.keep_readings(ID, &of.collect())
        };
        let kept = keep(&[("1-4", "left", 4)]).unwrap();
        assert!(kept.values().all(|kept| kept.new_best));
        keep(&[("1-4", "left", 2)]).unwrap();
        // One in the place of what is not known is not kept, and that is said; beside it, another
        // is, and is not said to have failed.
        for (right, (passage, hand)) in [(1, ("1-4", "right")), (2, ("5-8", "left"))] {
            let refused = keep(&[(passage, hand, 4)]).unwrap_err();
            assert_eq!(refused.kind(), io::ErrorKind::Unsupported);
            let kept = keep(&[(passage, hand, 4), ("9-12", "both", right)]).unwrap();
            let best = Best { right, of: 4 };
            let new_best = right == 2;
            let wanted = (("9-12".to_owned(), "both"), BestKept { new_best, best });
            assert_eq!(kept, BTreeMap::from([wanted]));
        }
        let after: Value = serde_json::from_slice(&fs::read(file(&store, ID)).unwrap()).unwrap();
        assert_eq!(
            after["reading"],
            serde_json::json!({
                "1-4": {"right": {"first": 7, "of": 8}, "left": [4, 4]},
                "5-8": "well",
                "9-12": {"both": [2, 4]},
            })
        );

        // The whole of it is not known: there is no place for any.
        let text = r#"{"version":1,"reading":[7,8]}"#;
        fs::write(file(&store, ID), text).unwrap();
        let refused = keep(&[("1-4", "left", 4)]).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::Unsupported);
        let after: Value = serde_json::from_slice(&fs::read(file(&store, ID)).unwrap()).unwrap();
        assert_eq!(after["reading"], serde_json::json!([7, 8]));
    }

    #[test]
    fn a_piece_never_on_the_ladder_has_no_ladder_in_its_file() {
        let (_home, store) = state();
        store.record(ID, run(50, 10, 1)).unwrap();
        let file: Value = serde_json::from_slice(&fs::read(file(&store, ID)).unwrap()).unwrap();
        assert_eq!(file.get("ladder"), None);
    }

    #[test]
    fn the_steps_of_a_passage_not_known_here_are_written_back() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        fs::write(
            file(&store, ID),
            r#"{"version":1,"ladder":{"1-5":[0,1],"cut otherwise":[12]}}"#,
        )
        .unwrap();
        store.pass_step(ID, "1-4", 0).unwrap();
        store.record(ID, run(50, 10, 1)).unwrap();
        let after: Value = serde_json::from_slice(&fs::read(file(&store, ID)).unwrap()).unwrap();
        assert_eq!(
            after["ladder"],
            serde_json::json!({"1-4": [0], "1-5": [0, 1], "cut otherwise": [12]})
        );
        assert_eq!(fs::read_dir(&store.folder).unwrap().count(), 1);
    }

    #[test]
    fn a_ladder_that_cannot_be_read_costs_only_what_cannot_and_is_kept_aside() {
        let some = BTreeSet::from([0, 2]);
        for (ladder, wanted) in [
            (r#"[8, 3]"#, None),
            (r#""high""#, None),
            // One thing wrong in each: none is hidden by another.
            (r#"{"1-4":[0,"x",2]}"#, Some(&some)),
            (r#"{"1-4":[0,-1,2]}"#, Some(&some)),
            (r#"{"1-4":[0,99999999999,2]}"#, Some(&some)),
            (r#"{"1-4":[0,2],"5-8":"x"}"#, Some(&some)),
            (r#"{"1-4":[0,2],"9-12":3}"#, Some(&some)),
        ] {
            let (_home, store) = state();
            fs::create_dir_all(&store.folder).unwrap();
            let text = format!(r#"{{"version":1,"stars":2,"ladder":{ladder}}}"#);
            fs::write(file(&store, ID), &text).unwrap();
            let progress = store.load(ID);
            assert_eq!(progress.stars, 2, "{ladder}");
            assert_eq!(progress.ladder.get("1-4"), wanted, "{ladder}");
            assert_eq!(progress.ladder.len(), usize::from(wanted.is_some()));
            store.pass_step(ID, "1-4", 6).unwrap();
            let mut after = wanted.cloned().unwrap_or_default();
            after.insert(6);
            assert_eq!(store.load(ID).ladder["1-4"], after);
            assert_eq!(store.load(ID).stars, 2);
            let aside = fs::read_dir(&store.folder)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| path.to_string_lossy().contains(".unreadable-"))
                .unwrap();
            assert_eq!(fs::read_to_string(aside).unwrap(), text);
        }
    }

    #[test]
    fn steps_twice_or_out_of_order_and_no_step_at_all_are_no_loss() {
        for (ladder, wanted) in [
            (r#"{"1-4":[2,0,0,2]}"#, BTreeSet::from([0, 1, 2])),
            (r#"{"1-4":[]}"#, BTreeSet::from([1])),
            ("{}", BTreeSet::from([1])),
        ] {
            let (_home, store) = state();
            fs::create_dir_all(&store.folder).unwrap();
            let text = format!(r#"{{"version":1,"ladder":{ladder}}}"#);
            fs::write(file(&store, ID), text).unwrap();
            store.pass_step(ID, "1-4", 1).unwrap();
            assert_eq!(store.load(ID).ladder["1-4"], wanted, "{ladder}");
            assert_eq!(
                fs::read_dir(&store.folder).unwrap().count(),
                1,
                "{ladder}: nothing put aside"
            );
        }
    }

    #[test]
    fn a_write_interrupted_or_that_fails_leaves_the_progress_as_it_was() {
        // Read whole: its own write fails. Read in part: only the copy put aside first does, and
        // without it the file is not written.
        for (text, aside) in [
            (r#"{"version":1,"stars":2,"ladder":{"1-4":[0,1]}}"#, false),
            (
                r#"{"version":1,"stars":2,"ladder":{"1-4":[0,1],"5-8":"x"}}"#,
                true,
            ),
        ] {
            let (_home, store) = state();
            fs::create_dir_all(&store.folder).unwrap();
            fs::write(file(&store, ID), text).unwrap();
            // Cut short in another process: the temporary file is all it left.
            let cut = store.folder.join(format!("{ID}.json.0.tmp"));
            fs::write(&cut, r#"{"version":1,"st"#).unwrap();
            let passed = BTreeSet::from([0, 1]);
            assert_eq!(store.load(ID).ladder["1-4"], passed, "{text}");
            // A folder where the temporary file goes: it cannot be written.
            let pid = std::process::id();
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs();
            let names: Vec<String> = match aside {
                true => (now..now + 60)
                    .map(|at| format!("{ID}.json.unreadable-{at}"))
                    .collect(),
                false => vec![format!("{ID}.json")],
            };
            for name in names {
                fs::create_dir(store.folder.join(format!("{name}.{pid}.tmp"))).unwrap();
            }
            assert!(store.pass_step(ID, "1-4", 2).is_err(), "{text}");
            assert_eq!(fs::read_to_string(file(&store, ID)).unwrap(), text);
        }
    }

    #[test]
    fn steps_are_not_kept_in_a_file_of_a_newer_format() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        let text = r#"{"version":2,"ladder":{"1-4":[0]}}"#;
        fs::write(file(&store, ID), text).unwrap();
        assert_eq!(store.load(ID).ladder["1-4"], BTreeSet::from([0]), "shown");
        assert!(store.pass_step(ID, "1-4", 1).is_err());
        assert_eq!(fs::read_to_string(file(&store, ID)).unwrap(), text);
    }

    #[test]
    fn a_file_of_a_newer_format_is_read_and_never_written() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        let text = r#"{"version":2,"stars":3,"best":{"100":9000},"history":[],"ladder":[1]}"#;
        fs::write(file(&store, ID), text).unwrap();
        let progress = store.load(ID);
        assert_eq!(progress.held.foreign, Some(Foreign::Newer));
        assert_eq!(progress.stars, 3);
        assert_eq!(progress.best.get(&100), Some(&9_000));
        let error = store.record(ID, run(100, 1, 3)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Unsupported);
        assert!(error.to_string().contains("newer"), "{error}");
        assert_eq!(fs::read_to_string(file(&store, ID)).unwrap(), text);
        assert_eq!(fs::read_dir(&store.folder).unwrap().count(), 1);
    }

    #[test]
    fn an_unreadable_path_is_an_error_and_an_id_that_is_not_one_is_refused() {
        let (_home, store) = state();
        // The file is a folder: it cannot be read, so it is not replaced.
        fs::create_dir_all(file(&store, ID)).unwrap();
        assert!(store.record(ID, run(50, 1, 1)).is_err());
        assert_eq!(store.load(ID), Progress::default());
        for bad in ["../keep", "", "short", "zzzzzzzzzzzzzzzzzzzzzzzz"] {
            assert!(store.record(bad, run(50, 1, 1)).is_err(), "{bad}");
            assert_eq!(store.load(bad), Progress::default(), "{bad}");
        }
    }

    #[test]
    fn the_home_reads_the_glance_of_each_piece() {
        let (_home, store) = state();
        store.record(ID, run(100, 5_000, 3)).unwrap();
        let glances = store.glances([ID, OTHER]);
        assert_eq!(glances[ID].stars, 3);
        assert_eq!(glances[ID].top, Some((100, 5_000)));
        assert_eq!(glances[OTHER], Glance::default());
    }

    #[test]
    fn runs_recorded_together_are_all_kept() {
        let (_home, store) = state();
        let threads: Vec<_> = (0..8)
            .map(|n| {
                let store = store.clone();
                std::thread::spawn(move || store.record(ID, run(100, n + 1, 0)).unwrap())
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        assert_eq!(store.load(ID).history.len(), 8);
    }

    #[test]
    fn a_version_that_is_not_a_number_is_left_as_a_newer_format_is() {
        for version in [
            r#""2""#,
            r#""next""#,
            "null",
            "[1]",
            "1.5",
            "-1",
            // Numbers, but not as Gamme writes one: what wrote them is not known here.
            "1.0",
            "99999999999999999999",
        ] {
            let (_home, store) = state();
            fs::create_dir_all(&store.folder).unwrap();
            let text = format!(
                r#"{{"version":{version},"stars":2,"best":{{"75":4100}},"ladder":{{"1-4":[0]}}}}"#
            );
            fs::write(file(&store, ID), &text).unwrap();
            // What the piece opens with, and what the home screen shows of it.
            let progress = store.load(ID);
            assert_eq!(progress.stars, 2, "{version}");
            assert_eq!(progress.ladder["1-4"], BTreeSet::from([0]), "{version}");
            assert_eq!(store.glances([ID])[ID].top, Some((75, 4_100)), "{version}");
            assert!(store.record(ID, run(100, 1, 3)).is_err(), "{version}");
            assert!(store.pass_step(ID, "1-4", 1).is_err(), "{version}");
            assert_eq!(fs::read_to_string(file(&store, ID)).unwrap(), text);
            assert_eq!(
                fs::read_dir(&store.folder).unwrap().count(),
                1,
                "{version}: nothing put aside"
            );
        }
    }

    /// How many changes each of two processes makes: both histories fit in [`HISTORY`].
    const CHANGES_EACH: u32 = 60;

    /// What the other process does, and where: given to it in its environment.
    const ROLE: &str = "GAMME_TEST_PROGRESS_ROLE";
    const HOME: &str = "GAMME_TEST_PROGRESS_HOME";

    /// Another process on the same state folder, killed when it goes: this very test binary, on
    /// [`another_process`] alone.
    struct Other(std::process::Child);

    impl Other {
        fn start(home: &Path, role: &str) -> Self {
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "progress::tests::another_process", "--nocapture"])
                .env(ROLE, role)
                .env(HOME, home)
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let other = Self(child);
            wait_for(&home.join(format!("{role}.ready")));
            other
        }
    }

    impl Drop for Other {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn wait_for(path: &Path) {
        let since = std::time::Instant::now();
        while !path.exists() {
            assert!(since.elapsed().as_secs() < 60, "{path:?} never came");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    /// Not a test of its own: what [`Other`] runs. With the other tests, it does nothing.
    #[test]
    fn another_process() {
        let (Ok(role), Some(home)) = (std::env::var(ROLE), std::env::var_os(HOME)) else {
            return;
        };
        let home = PathBuf::from(home);
        let store = Store::at(&home.join("state/gamme"));
        let ready = || fs::write(home.join(format!("{role}.ready")), "").unwrap();
        if role == "holder" {
            // In the middle of a change, for longer than any test: it is killed there.
            let folder = fs::File::open(&store.folder).unwrap();
            folder.lock().unwrap();
            ready();
            std::thread::sleep(std::time::Duration::from_secs(120));
            return;
        }
        ready();
        wait_for(&home.join("go"));
        for n in 0..CHANGES_EACH {
            match role.as_str() {
                "runs" => {
                    store.record(ID, run(50, u64::from(n) + 1, 0)).unwrap();
                }
                "steps" => store.pass_step(ID, "1-4", n).unwrap(),
                _ => panic!("{role}?"),
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    #[test]
    fn two_processes_changing_the_same_piece_lose_nothing() {
        let (home, store) = state();
        let mut others = ["runs", "steps"].map(|role| Other::start(home.path(), role));
        // Both are waiting: they start together.
        fs::write(home.path().join("go"), "").unwrap();
        for other in &mut others {
            assert!(other.0.wait().unwrap().success());
        }
        let progress = store.load(ID);
        let scores: Vec<u64> = progress.history.iter().map(|run| run.score).collect();
        let wanted: Vec<u64> = (1..=u64::from(CHANGES_EACH)).collect();
        assert_eq!(scores, wanted, "every run");
        assert_eq!(
            progress.ladder.get("1-4"),
            Some(&(0..CHANGES_EACH).collect::<BTreeSet<_>>()),
            "every step"
        );
        // The file alone: no lock, no temporary file, nothing put aside.
        assert_eq!(fs::read_dir(&store.folder).unwrap().count(), 1);
    }

    #[test]
    fn a_process_killed_in_the_middle_of_a_change_leaves_the_piece_free() {
        let (home, store) = state();
        store.record(ID, run(50, 1, 1)).unwrap();
        let mut holder = Other::start(home.path(), "holder");
        let waiting = {
            let store = store.clone();
            std::thread::spawn(move || store.record(ID, run(50, 2, 1)))
        };
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert!(!waiting.is_finished(), "it waits for the other's change");
        assert_eq!(store.load(ID).history.len(), 1, "reading does not wait");
        holder.0.kill().unwrap();
        holder.0.wait().unwrap();
        waiting.join().unwrap().unwrap();
        store.record(ID, run(50, 3, 1)).unwrap();
        assert_eq!(store.load(ID).history.len(), 3);
    }

    #[test]
    fn a_lock_never_let_go_of_fails_the_change_and_leaves_the_file() {
        let (_home, mut store) = state();
        store.record(ID, run(50, 1, 1)).unwrap();
        let before = fs::read(file(&store, ID)).unwrap();
        // Another process, as far as the lock can tell: its own open folder.
        let other = fs::File::open(&store.folder).unwrap();
        other.lock().unwrap();
        store.wait = Duration::from_millis(50);
        let error = store.record(ID, run(50, 2, 1)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert_eq!(fs::read(file(&store, ID)).unwrap(), before);
        assert_eq!(store.load(ID).stars, 1, "still read");
        other.unlock().unwrap();
        store.wait = WAIT;
        store.record(ID, run(50, 2, 1)).unwrap();
        assert_eq!(store.load(ID).history.len(), 2);
    }

    #[test]
    fn where_the_folder_cannot_be_locked_the_changes_take_turns_in_the_process() {
        let (_home, mut store) = state();
        store.lock = |_| Err(fs::TryLockError::Error(io::ErrorKind::Unsupported.into()));
        store.record(ID, run(50, 1, 1)).unwrap();
        assert!(store.turn().unwrap().folder.is_none(), "no lock");
        let threads: Vec<_> = (0..8)
            .map(|step| {
                let store = store.clone();
                std::thread::spawn(move || {
                    store.record(ID, run(100, 10, 0)).unwrap();
                    store.pass_step(ID, "1-4", step).unwrap();
                })
            })
            .collect();
        for thread in threads {
            thread.join().unwrap();
        }
        let progress = store.load(ID);
        assert_eq!((progress.stars, progress.history.len()), (1, 9));
        assert_eq!(progress.ladder["1-4"], (0..8).collect::<BTreeSet<_>>());
        store.forget(ID).unwrap();
        assert_eq!(fs::read_dir(&store.folder).unwrap().count(), 0);
    }

    #[test]
    fn copies_put_aside_in_the_same_second_are_all_kept() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        // More of them than the seconds they take.
        let mut texts: Vec<String> = (0..8).map(|n| format!("not json {n}")).collect();
        for text in &texts {
            fs::write(file(&store, ID), text).unwrap();
            store.record(ID, run(50, 1, 1)).unwrap();
        }
        let mut aside: Vec<String> = fs::read_dir(&store.folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.to_string_lossy().contains(".unreadable-"))
            .map(|path| fs::read_to_string(path).unwrap())
            .collect();
        aside.sort();
        texts.sort();
        assert_eq!(aside, texts);
        // Forgotten with the piece.
        store.forget(ID).unwrap();
        assert_eq!(fs::read_dir(&store.folder).unwrap().count(), 0);
    }

    /// A change puts the file aside before it writes over it: when that write fails, the file is
    /// there as it was for the next change.
    #[test]
    fn saves_that_fail_on_a_damaged_file_keep_one_copy_of_it() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        // A folder where the temporary file goes: the progress cannot be written, a copy can.
        let blocked = format!("{ID}.json.{}.tmp", std::process::id());
        fs::create_dir(store.folder.join(&blocked)).unwrap();
        let copies = || {
            let paths = fs::read_dir(&store.folder)
                .unwrap()
                .map(|entry| entry.unwrap().path());
            paths
                .filter(|path| path.to_string_lossy().contains(".unreadable-"))
                .map(|path| (path.clone(), fs::read_to_string(path).unwrap()))
                .collect::<BTreeMap<_, _>>()
        };
        let save_three_times = |id: &str, text: &str| {
            fs::write(file(&store, id), text).unwrap();
            for _ in 0..3 {
                assert!(store.record(id, run(50, 1, 1)).is_err());
                assert_eq!(fs::read_to_string(file(&store, id)).unwrap(), text);
            }
        };
        save_three_times(ID, "not json 1");
        let first = copies();
        let texts: Vec<_> = first.values().collect();
        assert_eq!(texts, ["not json 1"]);

        // Another damage, of the same length, is another copy, and the first stays.
        save_three_times(ID, "not json 2");
        let both = copies();
        assert_eq!(both.len(), 2, "{both:?}");
        assert!(
            first
                .iter()
                .all(|(path, text)| both.get(path) == Some(text))
        );
        assert!(both.values().any(|text| text == "not json 2"));
        save_three_times(ID, "not json 1");
        assert_eq!(copies(), both, "kept already");

        // Another piece's copy is not this one's.
        fs::write(file(&store, OTHER), "not json 1").unwrap();
        store.record(OTHER, run(50, 1, 1)).unwrap();
        assert_eq!(copies().len(), 3);

        fs::remove_dir(store.folder.join(blocked)).unwrap();
        store.record(ID, run(50, 1, 1)).unwrap();
        assert_eq!(store.load(ID).stars, 1);
        assert_eq!(copies().len(), 3);
    }

    /// A crash left a copy before it had its name: it goes a day later, and keeps nothing.
    #[test]
    fn a_copy_a_crash_left_unfinished_is_not_one() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        ended.wait().unwrap();
        let name = format!("{ID}.json.unreadable-1.{}.tmp", ended.id());
        fs::write(store.folder.join(name), "not json").unwrap();
        fs::write(file(&store, ID), "not json").unwrap();
        store.record(ID, run(50, 1, 1)).unwrap();
        let kept = fs::read_dir(&store.folder).unwrap().any(|entry| {
            let path = entry.unwrap().path();
            let name = path.to_string_lossy();
            name.contains(".unreadable-")
                && !name.ends_with(".tmp")
                && fs::read(&path).unwrap() == b"not json"
        });
        assert!(kept, "it is kept under a name of its own");
    }

    #[test]
    fn progress_whose_forgetting_is_given_up_is_all_back() {
        let (_home, store) = state();
        fs::create_dir_all(&store.folder).unwrap();
        fs::write(file(&store, ID), "not json").unwrap();
        for id in [ID, OTHER] {
            store.record(id, run(50, 1, 1)).unwrap();
        }
        let names = || {
            let entries = fs::read_dir(&store.folder).unwrap();
            entries
                .map(|entry| entry.unwrap().file_name())
                .collect::<BTreeSet<_>>()
        };
        let before = names();
        assert_eq!(before.len(), 3, "one put aside");
        let mut forgetting = store.forgetting().unwrap();
        for id in [ID, OTHER] {
            forgetting.take(id).unwrap();
            assert!(!store.has(id));
        }
        drop(forgetting);
        assert_eq!(names(), before);
        assert_eq!(store.load(ID).stars, 1);

        // A crash in the middle: the next start gives them back, over nothing written since.
        let mut ended = std::process::Command::new("true").spawn().unwrap();
        ended.wait().unwrap();
        let crash = |id: &str, n: u32| {
            let aside = format!("{id}.json.forgotten-{}-{n}", ended.id());
            fs::rename(file(&store, id), store.folder.join(aside)).unwrap();
        };
        crash(ID, 0);
        crash(OTHER, 1);
        store.record(OTHER, run(50, 1, 3)).unwrap();
        let back = store.put_back();
        let stars = (store.load(ID).stars, store.load(OTHER).stars);
        assert_eq!(stars, (1, 3), "the stars a crash took are back");
        assert!(back);
        assert_eq!(names().len(), before.len() + 1, "the older one is beside");
        assert!(!store.put_back(), "once");
        store.forget(OTHER).unwrap();
        store.record(OTHER, run(50, 1, 1)).unwrap();

        // One still there goes with the rest of its piece.
        let left = store.folder.join(format!("{ID}.json.forgotten-1-0"));
        fs::write(&left, "{}").unwrap();
        store.forget(ID).unwrap();
        assert!(!left.exists() && !store.has(ID) && store.has(OTHER));
        assert_eq!(names().len(), 1);
    }

    #[test]
    fn a_folder_moved_away_or_replaced_is_not_the_one_opened() {
        let (home, store) = state();
        store.record(ID, run(50, 1, 1)).unwrap();
        let opened = fs::File::open(&store.folder).unwrap();
        assert!(is_at(&opened, &store.folder).unwrap());
        fs::rename(&store.folder, home.path().join("moved")).unwrap();
        assert!(!is_at(&opened, &store.folder).unwrap(), "moved away");
        fs::create_dir(&store.folder).unwrap();
        assert!(!is_at(&opened, &store.folder).unwrap(), "replaced");
        // Its lock keeps no one out of the new one.
        opened.lock().unwrap();
        store.record(ID, run(50, 2, 1)).unwrap();
        opened.unlock().unwrap();
    }

    #[test]
    fn a_folder_that_cannot_be_made_is_an_error_and_one_read_only_is_made_private() {
        let home = tempfile::tempdir().unwrap();
        // A file where the state folder goes.
        fs::write(home.path().join("state"), "").unwrap();
        let store = Store::at(&home.path().join("state"));
        assert!(store.record(ID, run(50, 1, 1)).is_err());
        assert_eq!(store.load(ID), Progress::default());

        let (_home, store) = state();
        store.record(ID, run(50, 1, 1)).unwrap();
        fs::set_permissions(&store.folder, fs::Permissions::from_mode(0o500)).unwrap();
        store.record(ID, run(50, 2, 1)).unwrap();
        assert_eq!(mode(&store.folder), 0o700);
        assert_eq!(store.load(ID).history.len(), 2);
    }
}
