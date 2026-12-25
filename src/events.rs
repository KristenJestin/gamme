//! What happens in a practice, announced to the other programs of the session (`docs/events.md`): the
//! only place that knows the events, their names and their data. The rest of the code says what
//! happened. An event is the ring; the detail is read with the command line (`docs/cli.md`).
//!
//! - **When one leaves** is told by [`Watch`] (the first key, five minutes without one, the end) and
//!   [`Goal`] (once a day), pure, on the moments they are given. [`Announcer`] is one open piece.
//! - **Never waited for**: sending may block for 250 ms, so that one thread does it, in order
//!   ([`Events`]). [`Events::tell`] only puts an event in a bounded queue, and drops it when that is
//!   full. One that failed is not sent again: it may have been heard.
//! - **After the disk**: an event about something saved carries what says that it is ([`Told::saved`]),
//!   and the thread waits for it. Never saved, it never leaves: the command line would not have it.
//! - **Closing** comes once all is written (`last_writes.rs`), so that no event waits for the disk any
//!   more. It waits [`CLOSE_WITHIN`] at most, and never past what the writes left of the quit's one bound:
//!   nothing, when the disk took it all. Nobody listening, or no bus, changes nothing.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use gpui_kit::Global;
use serde::Serialize;
use serde_json::Value;

use crate::daily;
use crate::practice::Playing;

/// Who speaks.
pub const SOURCE: &str = "app.gamme";

/// Raised when a key of the data is renamed, removed or given another meaning.
const VERSION: u32 = 1;

/// How many events wait to be sent: many more than a practice has at once.
const WAITING: usize = 64;

/// How long an event waits for what it is about to be on the disk: longer than the sessions and the
/// progress try to write it.
const SAVED_WITHIN: Duration = Duration::from_secs(10);

/// How long closing Gamme waits for the last events, all being written: a send takes 250 ms at most, and a
/// bus that hangs is worth no more.
const CLOSE_WITHIN: Duration = Duration::from_secs(1);

/// This long without a key, and the practice is over.
const IDLE: Duration = Duration::from_secs(5 * 60);

/// The most a wait between two keys counts as time played, as for the daily goal and the sessions.
const KEEPS_GOING: Duration = Duration::from_secs(30);

/// Why a practice ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Why {
    Left,
    Closed,
    Idle,
}

/// The first and the last bar, as the score prints them; none for one it does not number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Bars {
    pub from_bar: Option<u32>,
    pub to_bar: Option<u32>,
}

impl Bars {
    /// The measures `first` to `last`, from 0 in the order of play. `names` are those the score prints,
    /// in that order; where it has none, the measures are counted from 1.
    pub fn of(names: &[impl AsRef<str>], first: usize, last: usize) -> Self {
        let bar = |measure: usize| match names.get(measure).map(AsRef::as_ref) {
            None | Some("") => u32::try_from(measure + 1).ok(),
            Some(name) => {
                // "12a" is a part of the bar 12.
                let end = name.find(|c: char| !c.is_ascii_digit());
                name[..end.unwrap_or(name.len())].parse().ok()
            }
        };
        Self {
            from_bar: bar(first),
            to_bar: bar(last),
        }
    }
}

/// What happened, and the figures only that event has.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum What {
    PieceOpened {},
    PracticeStarted {},
    RunEnded {
        #[serde(flatten)]
        bars: Bars,
        hands: Playing,
        /// In percent, as the accuracy, which is none when nothing was timed.
        speed: u32,
        accuracy: Option<u32>,
    },
    StepPassed {
        #[serde(flatten)]
        bars: Bars,
        /// Its place in the practice ladder, from 0.
        step: u32,
    },
    GoalReached {
        /// Played today.
        minutes: u64,
        goal: u32,
    },
    PracticeEnded {
        minutes: u64,
        reason: Why,
    },
    /// Of an exercise prepared for the player, by its id (`exercises.rs`).
    ExerciseStarted {
        exercise: String,
    },
    ExerciseFinished {
        exercise: String,
    },
    ExercisePutAside {
        exercise: String,
    },
    ExercisePutBack {
        exercise: String,
    },
}

impl What {
    /// The event's name: one word, or it is not sent.
    fn name(&self) -> &'static str {
        match self {
            What::PieceOpened {} => "PieceOpened",
            What::PracticeStarted {} => "PracticeStarted",
            What::RunEnded { .. } => "RunEnded",
            What::StepPassed { .. } => "StepPassed",
            What::GoalReached { .. } => "GoalReached",
            What::PracticeEnded { .. } => "PracticeEnded",
            What::ExerciseStarted { .. } => "ExerciseStarted",
            What::ExerciseFinished { .. } => "ExerciseFinished",
            What::ExercisePutAside { .. } => "ExercisePutAside",
            What::ExercisePutBack { .. } => "ExercisePutBack",
        }
    }
}

/// Something that happened, handed to the thread that sends.
#[derive(Debug)]
pub struct Told {
    /// In ms since the epoch.
    pub at: u64,
    /// The piece's id in the library; none for a file outside it.
    pub piece: Option<String>,
    /// It is of the practice told last: the piece and the session are that one's.
    pub of_last: bool,
    pub what: What,
    /// Gives the session's id, as the command line takes it, once what was played of it until then is
    /// on the disk. None, or closed without a word, when nothing is recorded.
    pub session: Option<Receiver<String>>,
    /// Says that what the event is about is on the disk; closed without a word when it could not be.
    /// None when it is about nothing saved.
    pub saved: Option<Receiver<()>>,
}

/// An event's data, as `docs/events.md` has it.
#[derive(Serialize)]
struct Data<'a> {
    version: u32,
    at: String,
    piece: Option<&'a str>,
    session: Option<&'a str>,
    #[serde(flatten)]
    what: &'a What,
}

impl Told {
    fn data(&self, session: Option<&str>) -> Value {
        // Whatever it is given, no path leaves: a session's id is its piece's, then its own.
        let is_session = |id: &&str| {
            let parts = id.split_once('/');
            parts.is_some_and(|(piece, session)| is_id(piece) && is_id(session))
        };
        let data = Data {
            version: VERSION,
            at: utc(self.at),
            piece: self.piece.as_deref().filter(|id| is_id(id)),
            session: session.filter(is_session),
            what: &self.what,
        };
        // Its keys are texts: it cannot fail.
        serde_json::to_value(data).unwrap_or_default()
    }
}

/// Whether it can be an id: no path nor file name with its extension.
pub fn is_id(text: &str) -> bool {
    let fits = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    !text.is_empty() && text.bytes().all(fits)
}

/// `2026-01-31T18:05:09Z`, of ms since the epoch.
fn utc(ms: u64) -> String {
    let seconds = ms / 1_000;
    let date = daily::date((seconds / 86_400) as i64);
    let of_day = seconds % 86_400;
    let (hours, minutes) = (of_day / 3_600, of_day / 60 % 60);
    format!("{date}T{hours:02}:{minutes:02}:{:02}Z", of_day % 60)
}

/// What sends the events: one for the process, shared by all that has something to tell.
#[derive(Clone)]
pub struct Events(Arc<Sending>);

impl Global for Events {}

struct Sending {
    /// None once closed, or when nothing is sent.
    queue: Mutex<Option<SyncSender<Told>>>,
    /// Closed once the thread is over.
    over: Mutex<Receiver<()>>,
}

impl Events {
    /// Sends on the bus of the user's session: never in a test, but on a bus of its own.
    pub fn start() -> Self {
        Self::sending(WAITING, SAVED_WITHIN, |name, data| {
            // Most often there is no bus, and nothing to do about it; never again, as it may have left.
            let _ = bugle::emit(SOURCE, name, data);
        })
    }

    /// Hands each event to `emit`, on a thread of its own; `waiting` of them wait at most, and each
    /// waits for the disk as long as `patience`.
    fn sending(
        waiting: usize,
        patience: Duration,
        mut emit: impl FnMut(&'static str, &Value) + Send + 'static,
    ) -> Self {
        let (queue, told) = mpsc::sync_channel::<Told>(waiting);
        let (running, over) = mpsc::channel::<()>();
        let thread = std::thread::Builder::new().name("events".into());
        let started = thread.spawn(move || {
            let _running = running;
            // The piece and the session of the practice told last.
            let mut last = (None, None);
            for mut told in told {
                let until = Instant::now() + patience;
                let saved = told.saved.take();
                if saved.is_some_and(|saved| wait(&saved, until).is_none()) {
                    continue;
                }
                let session = told.session.take();
                let mut session = session.and_then(|session| wait(&session, until));
                if told.what == (What::PracticeStarted {}) {
                    last = (told.piece.clone(), session.clone());
                } else if told.of_last {
                    (told.piece, session) = last.clone();
                }
                emit(told.what.name(), &told.data(session.as_deref()));
            }
        });
        Self(Arc::new(Sending {
            queue: Mutex::new(started.is_ok().then_some(queue)),
            over: Mutex::new(over),
        }))
    }

    /// It waits for nothing: dropped when too many wait already.
    pub fn tell(&self, told: Told) {
        let queue = self.0.queue.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(queue) = &*queue {
            queue.try_send(told).ok();
        }
    }

    /// The goal was reached at `at` (ms since the epoch), as [`Goal::saved`] said, once it was saved:
    /// `played` in the practice told last, or chosen lower than what was played.
    pub fn goal_reached(&self, at: u64, what: What, played: bool) {
        self.tell(Told {
            at,
            piece: None,
            of_last: played,
            what,
            session: None,
            saved: None,
        });
    }

    /// `what` became of an exercise on the piece `piece`, at `at` (ms since the epoch), once it was saved. It
    /// may be of no practice: it has no session.
    pub fn of_an_exercise(&self, at: u64, piece: String, what: What) {
        self.tell(Told {
            at,
            piece: Some(piece),
            of_last: false,
            what,
            session: None,
            saved: None,
        });
    }

    /// Gamme closes, all being written, or waited for long enough: what was told is sent, and nothing is any
    /// more. `left` is how long the quit may still take.
    pub fn close(&self, left: Duration) {
        let queue = self.0.queue.lock();
        drop(queue.unwrap_or_else(PoisonError::into_inner).take());
        self.wait_for_the_end(closing_within(left));
    }

    /// Whether the thread is over within `within`.
    fn wait_for_the_end(&self, within: Duration) -> bool {
        let over = self.0.over.lock().unwrap_or_else(PoisonError::into_inner);
        over.recv_timeout(within) == Err(RecvTimeoutError::Disconnected)
    }
}

/// How long closing waits, when the quit may still take `left`.
fn closing_within(left: Duration) -> Duration {
    left.min(CLOSE_WITHIN)
}

/// What `from` says until `until`; none when it says nothing.
fn wait<T>(from: &Receiver<T>, until: Instant) -> Option<T> {
    let left = until.saturating_duration_since(Instant::now());
    from.recv_timeout(left).ok()
}

/// A moment, by the clocks the rules need.
#[derive(Clone, Copy, Debug)]
pub struct Moment {
    /// By the computer's clock, in ms since the epoch: what an event says.
    pub at: u64,
    /// Since the computer started, its sleep included: what the waits are measured by, as nobody sets it.
    pub up: Duration,
}

impl Moment {
    pub fn now() -> Self {
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        let mut up = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: it writes the `timespec` it is given. Every Linux since 2.6.39 has this clock.
        unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut up) };
        Self {
            at: since.map_or(0, |since| since.as_millis() as u64),
            up: Duration::new(up.tv_sec as u64, up.tv_nsec as u32),
        }
    }
}

/// Whether a piece open is practised: from its first key to its end, or five minutes without a key. The
/// next key begins another practice. Each answer is what to tell, and when it was.
#[derive(Debug, Default)]
struct Watch(Option<Going>);

#[derive(Debug)]
struct Going {
    /// The last key.
    last: Moment,
    played: Duration,
}

impl Watch {
    /// The player struck a key. A practice may have ended before it, unseen: the computer slept.
    fn key(&mut self, now: Moment) -> [Option<(u64, What)>; 2] {
        let ended = self.look(now);
        let started = match &mut self.0 {
            Some(going) => {
                going.played += now.up.saturating_sub(going.last.up).min(KEEPS_GOING);
                going.last = now;
                None
            }
            None => {
                self.0 = Some(Going {
                    last: now,
                    played: Duration::ZERO,
                });
                Some((now.at, What::PracticeStarted {}))
            }
        };
        [ended, started]
    }

    /// Ends the practice when nothing was played for [`IDLE`], as of then.
    fn look(&mut self, now: Moment) -> Option<(u64, What)> {
        let going = self.0.as_ref()?;
        if now.up.saturating_sub(going.last.up) < IDLE {
            return None;
        }
        let at = going.last.at + IDLE.as_millis() as u64;
        self.end(at, Why::Idle)
    }

    /// The piece is left, or Gamme closes. Nothing to say when nothing was played, or it ended before.
    fn over(&mut self, now: Moment, why: Why) -> Option<(u64, What)> {
        let idle = self.look(now);
        idle.or_else(|| self.end(now.at, why))
    }

    fn end(&mut self, at: u64, reason: Why) -> Option<(u64, What)> {
        let going = self.0.take()?;
        let minutes = going.played.as_secs() / 60;
        Some((at, What::PracticeEnded { minutes, reason }))
    }

    /// Whether a key was played, and the practice is not over: a piece only listened to has no run.
    fn is_going(&self) -> bool {
        self.0.is_some()
    }
}

/// The daily goal is told once a day, whatever the windows, the starts of Gamme and the goals of the day.
#[derive(Clone, Debug, Default)]
pub struct Goal {
    /// The date it was told of.
    told: Option<String>,
}

impl Goal {
    /// The day `date` was saved, `ms` played and `goal` minutes asked. `before` is whether a goal of that
    /// day was reached already in what was saved before, by any window. What to tell, if anything.
    pub fn saved(&mut self, date: &str, before: bool, ms: u64, goal: u32) -> Option<What> {
        let minutes = ms / 60_000;
        let reached = goal > 0 && minutes >= u64::from(goal);
        if before || !reached || self.told.as_deref() == Some(date) {
            return None;
        }
        self.told = Some(date.to_owned());
        Some(What::GoalReached { minutes, goal })
    }
}

/// One piece open: what is told of it. Each call waits for nothing; `session` gives what [`Told::session`]
/// is, and is asked only when there is something to tell, once what was just played was handed to it.
pub struct Announcer {
    events: Events,
    piece: Option<String>,
    watch: Watch,
}

impl Announcer {
    /// The piece of the library `piece` is opened, or a file outside it.
    pub fn opened(events: Events, piece: Option<String>, now: Moment) -> Self {
        let announcer = Self {
            events,
            piece,
            watch: Watch::default(),
        };
        // Nothing is recorded before something is played.
        announcer.tell((now.at, What::PieceOpened {}), None, None);
        announcer
    }

    fn tell(
        &self,
        (at, what): (u64, What),
        session: Option<Receiver<String>>,
        saved: Option<Receiver<()>>,
    ) {
        self.events.tell(Told {
            at,
            piece: self.piece.clone(),
            of_last: false,
            what,
            session,
            saved,
        });
    }

    /// The player struck a key.
    pub fn key(&mut self, now: Moment, session: impl FnOnce() -> Option<Receiver<String>>) {
        let [ended, started] = self.watch.key(now);
        if let Some((at, what)) = ended {
            // This key may have begun another session: the one that ended is the practice's own, written
            // long ago.
            self.events.tell(Told {
                at,
                piece: self.piece.clone(),
                of_last: true,
                what,
                session: None,
                saved: None,
            });
        }
        if let Some(told) = started {
            self.tell(told, session(), None);
        }
    }

    /// To be called now and then: the practice may be over for want of a key.
    pub fn look(&mut self, now: Moment, session: impl FnOnce() -> Option<Receiver<String>>) {
        if let Some(told) = self.watch.look(now) {
            self.tell(told, session(), None);
        }
    }

    /// `what` was done of the piece, a run or a step, which `saved` says to be kept, if it is. Nothing is
    /// told of a run nobody played.
    pub fn done(
        &self,
        now: Moment,
        what: What,
        session: impl FnOnce() -> Option<Receiver<String>>,
        saved: Option<Receiver<()>>,
    ) {
        if !matches!(what, What::RunEnded { .. }) || self.watch.is_going() {
            self.tell((now.at, what), session(), saved);
        }
    }

    /// The piece is left, or Gamme closes: said once, the first time.
    pub fn over(
        &mut self,
        now: Moment,
        why: Why,
        session: impl FnOnce() -> Option<Receiver<String>>,
    ) {
        if let Some(told) = self.watch.over(now, why) {
            self.tell(told, session(), None);
        }
    }
}

#[cfg(test)]
pub mod testing {
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use serde_json::Value;

    use super::{Events, WAITING};

    /// Far longer than anything a test does takes: only what never comes lasts as long.
    pub const NEVER: Duration = Duration::from_secs(120);

    /// Events sent to nobody but the test.
    pub struct Heard {
        pub events: Events,
        all: Arc<Mutex<Vec<(&'static str, Value)>>>,
    }

    impl Heard {
        pub fn new() -> Self {
            let all = Arc::new(Mutex::new(Vec::new()));
            let heard = all.clone();
            let events = Events::sending(WAITING, NEVER, move |name, data| {
                heard.lock().unwrap().push((name, data.clone()));
            });
            Self { events, all }
        }

        /// All that was sent, once everything told is, however long the disk takes: closing would give
        /// up on a slow machine.
        pub fn finish(self) -> Vec<(&'static str, Value)> {
            drop(self.events.0.queue.lock().unwrap().take());
            assert!(self.events.wait_for_the_end(NEVER), "the thread goes on");
            std::mem::take(&mut *self.all.lock().unwrap())
        }

        pub fn so_far(&self) -> Vec<&'static str> {
            let all = self.all.lock().unwrap();
            all.iter().map(|(name, _)| *name).collect()
        }

        pub fn names(self) -> Vec<&'static str> {
            self.finish().into_iter().map(|(name, _)| name).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::os::unix::net::UnixListener;
    use std::path::Path;
    use std::process::{Child, Command};
    use std::sync::mpsc::{self, Receiver};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};

    use super::testing::{Heard, NEVER};
    use super::{
        Announcer, Bars, CLOSE_WITHIN, Events, Goal, Moment, SOURCE, Told, WAITING, What, Why,
    };
    use crate::last_writes::{
        self,
        testing::{after_gpui, run_then_quit},
    };
    use crate::practice::Playing;

    /// 2027-01-05T18:42:10Z.
    const EVENING: u64 = 1_799_174_530_000;

    const PIECE: &str = "example-minuet";
    const SESSION: &str = "example-minuet/example-session";

    /// `seconds` into the evening, by every clock.
    fn at(seconds: u64) -> Moment {
        Moment {
            at: EVENING + seconds * 1_000,
            up: Duration::from_secs(7_200 + seconds),
        }
    }

    impl Heard {
        fn open(&self) -> Announcer {
            Announcer::opened(self.events.clone(), Some(PIECE.into()), at(0))
        }
    }

    /// A session written already.
    fn session() -> Option<Receiver<String>> {
        let (written, session) = mpsc::channel();
        written.send(SESSION.into()).unwrap();
        Some(session)
    }

    fn run() -> What {
        What::RunEnded {
            bars: Bars::of(&["1", "2", "3"], 0, 2),
            hands: Playing::Both,
            speed: 60,
            accuracy: Some(92),
        }
    }

    fn step() -> What {
        What::StepPassed {
            bars: Bars::of(&["5", "6", "7", "8"], 0, 3),
            step: 2,
        }
    }

    fn told(what: What) -> Told {
        Told {
            at: EVENING,
            piece: Some(PIECE.into()),
            of_last: false,
            what,
            session: None,
            saved: None,
        }
    }

    /// One of each.
    fn all() -> [What; 10] {
        let exercise = || "1767200000000".to_owned();
        [
            What::PieceOpened {},
            What::PracticeStarted {},
            run(),
            step(),
            What::GoalReached {
                minutes: 10,
                goal: 10,
            },
            What::PracticeEnded {
                minutes: 12,
                reason: Why::Left,
            },
            What::ExerciseStarted {
                exercise: exercise(),
            },
            What::ExerciseFinished {
                exercise: exercise(),
            },
            What::ExercisePutAside {
                exercise: exercise(),
            },
            What::ExercisePutBack {
                exercise: exercise(),
            },
        ]
    }

    #[test]
    fn an_exercise_is_told_by_its_id_and_its_piece() {
        let heard = Heard::new();
        let what = What::ExercisePutBack {
            exercise: "1767200000000".to_owned(),
        };
        heard.events.of_an_exercise(EVENING, PIECE.into(), what);
        let data = json!({
            "version": 1, "at": "2027-01-05T18:42:10Z", "piece": PIECE, "session": null,
            "exercise": "1767200000000",
        });
        assert_eq!(heard.finish(), [("ExercisePutBack", data)]);
    }

    #[test]
    fn closing_ends_though_a_sender_hangs() {
        // Kept until the test ends: the sender hangs until then.
        let (_never, hangs) = mpsc::channel::<()>();
        let events = Events::sending(WAITING, NEVER, move |_, _| {
            hangs.recv().ok();
        });
        events.tell(told(What::PieceOpened {}));
        let (closed, end) = mpsc::channel();
        std::thread::spawn(move || {
            events.close(Duration::from_millis(300));
            closed.send(()).ok();
        });
        let soon = Duration::from_secs(30);
        assert!(
            end.recv_timeout(soon).is_ok(),
            "closing waits for the sender"
        );
    }

    #[test]
    fn a_piece_opened_is_told_with_nothing_more() {
        let heard = Heard::new();
        heard.open();
        let data = json!({
            "version": 1, "at": "2027-01-05T18:42:10Z", "piece": PIECE, "session": null,
        });
        assert_eq!(heard.finish(), [("PieceOpened", data)]);
    }

    #[test]
    fn a_practice_starts_at_the_first_key_and_not_at_the_next() {
        let heard = Heard::new();
        let mut piece = heard.open();
        for second in [5, 6, 7] {
            piece.key(at(second), session);
        }
        let data = json!({
            "version": 1, "at": "2027-01-05T18:42:15Z", "piece": PIECE, "session": SESSION,
        });
        assert_eq!(heard.finish()[1..], [("PracticeStarted", data)]);
    }

    #[test]
    fn a_run_that_ends_is_told_with_its_figures() {
        let heard = Heard::new();
        let mut piece = heard.open();
        piece.key(at(5), session);
        piece.done(at(65), run(), session, None);
        let data = json!({
            "version": 1, "at": "2027-01-05T18:43:15Z", "piece": PIECE, "session": SESSION,
            "from_bar": 1, "to_bar": 3, "hands": "both", "speed": 60, "accuracy": 92,
        });
        assert_eq!(heard.finish()[2..], [("RunEnded", data)]);
    }

    #[test]
    fn a_step_passed_is_told_with_its_bars() {
        let heard = Heard::new();
        let mut piece = heard.open();
        piece.key(at(5), session);
        piece.done(at(65), step(), session, None);
        let data = json!({
            "version": 1, "at": "2027-01-05T18:43:15Z", "piece": PIECE, "session": SESSION,
            "from_bar": 5, "to_bar": 8, "step": 2,
        });
        assert_eq!(heard.finish()[2..], [("StepPassed", data)]);
    }

    #[test]
    fn the_goal_is_told_once_a_day() {
        let mut goal = Goal::default();
        let minute = 60_000;
        assert_eq!(goal.saved("2027-01-05", false, 9 * minute, 10), None);
        let reached = What::GoalReached {
            minutes: 10,
            goal: 10,
        };
        let told = goal.saved("2027-01-05", false, 10 * minute, 10);
        assert_eq!(told, Some(reached.clone()));
        // Played on, or a greater goal reached the same day.
        assert_eq!(goal.saved("2027-01-05", true, 11 * minute, 10), None);
        assert_eq!(goal.saved("2027-01-05", false, 20 * minute, 20), None);
        // Another day.
        let told = goal.saved("2027-01-06", false, 10 * minute, 10);
        assert_eq!(told, Some(reached));
        // Another window told it, or this one before it was started again.
        let mut other = Goal::default();
        assert_eq!(other.saved("2027-01-06", true, 11 * minute, 10), None);
        // No goal is none to reach.
        assert_eq!(other.saved("2027-01-07", false, 11 * minute, 0), None);
    }

    #[test]
    fn the_goal_is_told_with_its_minutes_and_the_practice_it_was_reached_in() {
        let heard = Heard::new();
        let goal = Goal::default().saved("2027-01-05", false, 620_000, 10);
        let goal = goal.unwrap();
        let mut piece = heard.open();
        piece.key(at(1), session);
        // Saved once the piece was left.
        piece.over(at(2), Why::Left, session);
        heard.events.goal_reached(EVENING, goal.clone(), true);
        // Chosen lower, with no piece open.
        heard.events.goal_reached(EVENING, goal, false);
        let data = |piece: Option<&str>, session: Option<&str>| {
            json!({
                "version": 1, "at": "2027-01-05T18:42:10Z", "piece": piece, "session": session,
                "minutes": 10, "goal": 10,
            })
        };
        let expected = [
            ("GoalReached", data(Some(PIECE), Some(SESSION))),
            ("GoalReached", data(None, None)),
        ];
        assert_eq!(heard.finish()[3..], expected);
    }

    #[test]
    fn a_practice_left_or_closed_ends_once_with_the_minutes_played() {
        for (why, reason) in [(Why::Left, "left"), (Why::Closed, "closed")] {
            let heard = Heard::new();
            let mut piece = heard.open();
            // Two minutes of keys, a wait of four minutes of which half a one counts, then one key.
            for second in (0..=120).step_by(10).chain([360]) {
                piece.key(at(second), session);
            }
            piece.over(at(370), why, session);
            piece.over(at(371), Why::Left, session);
            let data = json!({
                "version": 1, "at": "2027-01-05T18:48:20Z", "piece": PIECE, "session": SESSION,
                "minutes": 2, "reason": reason,
            });
            assert_eq!(heard.finish()[2..], [("PracticeEnded", data)]);
        }
    }

    #[test]
    fn five_minutes_without_a_key_end_the_practice_and_the_next_key_begins_another() {
        let heard = Heard::new();
        let mut piece = heard.open();
        piece.key(at(0), session);
        piece.look(at(299), session);
        // The last key counts, not the first.
        piece.key(at(299), session);
        piece.look(at(598), session);
        // Seen late: it is told as of the five minutes.
        piece.look(at(610), session);
        piece.look(at(620), session);
        piece.key(at(700), session);
        // Not looked at meanwhile: the computer slept.
        piece.key(at(4_000), session);
        piece.over(at(4_001), Why::Left, session);
        let told = heard.finish();
        let told: Vec<_> = told
            .iter()
            .map(|(name, data)| (*name, data["at"].as_str().unwrap(), data["reason"].as_str()))
            .collect();
        let expected = [
            ("PieceOpened", "2027-01-05T18:42:10Z", None),
            ("PracticeStarted", "2027-01-05T18:42:10Z", None),
            ("PracticeEnded", "2027-01-05T18:52:09Z", Some("idle")),
            ("PracticeStarted", "2027-01-05T18:53:50Z", None),
            ("PracticeEnded", "2027-01-05T18:58:50Z", Some("idle")),
            ("PracticeStarted", "2027-01-05T19:48:50Z", None),
            ("PracticeEnded", "2027-01-05T19:48:51Z", Some("left")),
        ];
        assert_eq!(told, expected);
    }

    #[test]
    fn a_practice_ended_by_the_next_key_keeps_its_own_session() {
        let written = |id: &str| {
            let (written, session) = mpsc::channel();
            written.send(format!("{PIECE}/{id}")).unwrap();
            Some(session)
        };
        let heard = Heard::new();
        let mut piece = heard.open();
        piece.key(at(0), || written("evening"));
        // The computer slept: the key begins another session before anything looked.
        piece.key(at(4_000), || written("night"));
        let told = heard.finish();
        let sessions: Vec<_> = told[1..]
            .iter()
            .map(|(name, data)| (*name, data["session"].as_str()))
            .collect();
        let expected = [
            ("PracticeStarted", Some("example-minuet/evening")),
            ("PracticeEnded", Some("example-minuet/evening")),
            ("PracticeStarted", Some("example-minuet/night")),
        ];
        assert_eq!(sessions, expected);
    }

    #[test]
    fn a_piece_only_listened_to_is_only_opened() {
        let heard = Heard::new();
        let mut piece = heard.open();
        piece.look(at(400), session);
        piece.done(at(500), run(), session, None);
        piece.over(at(600), Why::Left, session);
        assert_eq!(heard.names(), ["PieceOpened"]);
    }

    #[test]
    fn events_leave_in_the_order_they_happened() {
        let heard = Heard::new();
        let mut piece = heard.open();
        piece.key(at(1), session);
        piece.done(at(60), step(), session, None);
        // Written after what comes next was told.
        let (disk, saved) = mpsc::channel();
        piece.done(at(120), run(), session, Some(saved));
        piece.over(at(130), Why::Left, session);
        std::thread::sleep(Duration::from_millis(200));
        disk.send(()).ok();
        let names = [
            "PieceOpened",
            "PracticeStarted",
            "StepPassed",
            "RunEnded",
            "PracticeEnded",
        ];
        assert_eq!(heard.names(), names);
    }

    #[test]
    fn what_is_saved_is_told_once_on_the_disk() {
        // The run is written last, then the session is: each is waited for.
        for last in ["the run", "the session"] {
            let on_disk = Arc::new(Mutex::new(false));
            let (looked, seen) = mpsc::channel();
            let disk = on_disk.clone();
            let events = Events::sending(WAITING, NEVER, move |_, data| {
                let session = data["session"].as_str().map(str::to_owned);
                looked.send((*disk.lock().unwrap(), session)).ok();
            });
            let (run_saved, saved) = mpsc::channel();
            let (session_written, session) = mpsc::channel();
            events.tell(Told {
                session: Some(session),
                saved: Some(saved),
                ..told(run())
            });
            // Nobody hears the word of an event that left without it: what was sent tells.
            let write_run = || run_saved.send(()).ok();
            let write_session = || session_written.send(SESSION.to_owned()).ok();
            if last == "the run" {
                write_session();
            } else {
                write_run();
            }
            // Time enough for one that does not wait to be sent.
            std::thread::sleep(Duration::from_millis(200));
            *on_disk.lock().unwrap() = true;
            if last == "the run" {
                write_run();
            } else {
                write_session();
            }
            let seen = seen.recv_timeout(NEVER);
            assert_eq!(seen, Ok((true, Some(SESSION.to_owned()))), "{last}");
        }
    }

    #[test]
    fn what_could_not_be_saved_is_not_told_and_the_rest_is() {
        let heard = Heard::new();
        let mut piece = heard.open();
        let unwritten = || Some(mpsc::channel().1);
        piece.key(at(1), unwritten);
        piece.done(at(60), run(), session, Some(mpsc::channel().1));
        piece.over(at(70), Why::Left, unwritten);
        let told = heard.finish();
        let sessions: Vec<_> = told
            .iter()
            .map(|(name, it)| (*name, &it["session"]))
            .collect();
        let names = ["PieceOpened", "PracticeStarted", "PracticeEnded"];
        assert_eq!(sessions, names.map(|name| (name, &Value::Null)));
    }

    /// Sends one event at a time, each once told to; says when one is on its way.
    fn hangs() -> (Events, Receiver<&'static str>, mpsc::Sender<()>) {
        let (sending, sent) = mpsc::channel();
        let (go, wait) = mpsc::channel();
        let events = Events::sending(WAITING, NEVER, move |name, _| {
            sending.send(name).ok();
            // Until the test lets it go, or is over.
            wait.recv().ok();
        });
        (events, sent, go)
    }

    /// What `work` gives, if it ends though nothing else moves meanwhile.
    fn ends<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
        let (done, over) = mpsc::channel();
        std::thread::spawn(move || done.send(work()).ok());
        over.recv_timeout(NEVER / 4).ok()
    }

    #[test]
    fn a_sender_that_hangs_holds_up_neither_the_keys_nor_the_closing() {
        let (events, sent, _go) = hangs();
        let telling = events.clone();
        let keys = ends(move || {
            let mut piece = Announcer::opened(telling, Some(PIECE.into()), at(0));
            // Each begins a practice, and ends the one before.
            for key in 0..WAITING as u64 {
                piece.key(at(key * 1_000), || None);
            }
        });
        assert!(keys.is_some(), "a key waited for the sender");
        assert_eq!(sent.recv_timeout(NEVER), Ok("PieceOpened"));
        let closed = ends(move || events.close(NEVER));
        assert!(closed.is_some(), "closing waited for ever");
        assert!(sent.try_recv().is_err(), "the sender did not hang");
    }

    #[test]
    fn a_full_queue_drops_what_comes_next() {
        let (events, sent, go) = hangs();
        events.tell(told(What::PieceOpened {}));
        assert_eq!(sent.recv_timeout(NEVER), Ok("PieceOpened"));
        for _ in 0..WAITING {
            events.tell(told(run()));
        }
        let telling = events.clone();
        let dropped = ends(move || telling.tell(told(step())));
        assert!(dropped.is_some(), "it waited for room");
        drop(go);
        events.close(NEVER);
        assert!(events.wait_for_the_end(NEVER));
        assert_eq!(sent.try_iter().collect::<Vec<_>>(), ["RunEnded"; WAITING]);
    }

    #[test]
    fn closing_takes_no_more_than_the_quit_has_left() {
        let short = CLOSE_WITHIN / 2;
        assert_eq!(super::closing_within(short), short, "past the quit's bound");
        assert_eq!(super::closing_within(Duration::ZERO), Duration::ZERO);
        assert_eq!(super::closing_within(last_writes::BOUND), CLOSE_WITHIN);
    }

    /// As `main.rs` closes, on a disk slower than GPUI's wait: the run is written first, then told.
    #[test]
    fn a_run_written_as_gamme_quits_is_told_once_on_the_disk() {
        let on_disk = Arc::new(Mutex::new(false));
        let (looked, seen) = mpsc::channel();
        let disk = on_disk.clone();
        let events = Events::sending(WAITING, NEVER, move |name, _| {
            looked.send((name, *disk.lock().unwrap())).ok();
        });
        let telling = events.clone();
        let start = move |cx: &mut gpui_kit::App| {
            let (written, saved) = mpsc::channel();
            telling.tell(Told {
                saved: Some(saved),
                ..told(run())
            });
            let writing = last_writes::writing();
            let write = move || {
                *on_disk.lock().unwrap() = true;
                written.send(()).ok();
                drop(writing);
            };
            after_gpui(write, cx);
        };
        assert!(run_then_quit(start, NEVER), "it is written");
        events.close(NEVER);
        assert_eq!(seen.recv_timeout(NEVER), Ok(("RunEnded", true)));
    }

    #[test]
    fn nothing_told_once_closed_is_sent_nor_waited_for() {
        let heard = Heard::new();
        let events = heard.events.clone();
        events.close(NEVER);
        assert!(heard.finish().is_empty());
        events.tell(told(run()));
        events.close(NEVER);
    }

    #[test]
    fn no_path_nor_file_name_is_in_any_data() {
        for path in [
            "/tmp/example/minuet.mxl",
            "example/minuet.mxl",
            "minuet.mxl",
            "../minuet",
            "",
        ] {
            for what in all() {
                let told = Told {
                    piece: Some(path.into()),
                    ..told(what)
                };
                for session in [path.to_owned(), format!("{PIECE}/{path}")] {
                    let data = told.data(Some(&session));
                    assert_eq!(data["piece"], Value::Null, "{path}");
                    assert_eq!(data["session"], Value::Null, "{session}");
                    let text = data.to_string();
                    assert!(!text.contains("minuet"), "{text}");
                }
            }
        }
        // The ids themselves stay.
        let data = told(run()).data(Some(SESSION));
        assert_eq!(
            (&data["piece"], &data["session"]),
            (&PIECE.into(), &SESSION.into())
        );
    }

    #[test]
    fn a_file_outside_the_library_is_told_with_no_piece() {
        let heard = Heard::new();
        Announcer::opened(heard.events.clone(), None, at(0));
        let told = heard.finish();
        assert_eq!(told[0].1.get("piece"), Some(&Value::Null));
    }

    /// bugle looks at the names, then at the size, before it goes to the bus: data too large says that the
    /// names are good, and nothing is sent.
    #[test]
    fn every_name_is_one_bugle_takes() {
        let large = "x".repeat(bugle::MAX_DATA + 1);
        for what in all() {
            let error = bugle::emit(SOURCE, what.name(), &large);
            let taken = matches!(error, Some(bugle::Error::TooLarge(_)));
            assert!(taken, "{}: {error:?}", what.name());
        }
    }

    #[test]
    fn every_event_and_key_is_described() {
        let page = include_str!("../docs/events.md");
        for what in all() {
            assert!(page.contains(&format!("| `{}` |", what.name())), "{what:?}");
            let data = told(what).data(None);
            for key in data.as_object().unwrap().keys() {
                assert!(page.contains(&format!("`{key}`")), "{key}");
            }
        }
    }

    #[test]
    fn the_bars_are_numbered_as_on_the_score() {
        let bars = |names: &[&str], first, last| {
            let Bars { from_bar, to_bar } = Bars::of(names, first, last);
            (from_bar, to_bar)
        };
        assert_eq!(bars(&["0", "1", "2", "1", "2"], 0, 4), (Some(0), Some(2)));
        assert_eq!(bars(&["12a", "X1"], 0, 1), (Some(12), None));
        // None is printed: they are counted.
        assert_eq!(bars(&[], 0, 7), (Some(1), Some(8)));
        assert_eq!(bars(&["", "2"], 0, 1), (Some(1), Some(2)));
    }

    // What follows is on a bus of the test's own. The bus is named to a program by its environment, so
    // that what sends is another process: this very binary, running one of the `child_` tests.

    /// Names the test's own bus to a `child_` test: run in any other way, it has none, and stops before
    /// it sends or listens.
    const OWN_BUS: &str = "GAMME_TEST_OWN_BUS";

    /// Never the user's bus: only the one the parent test names.
    fn on_its_own_bus() {
        let own = std::env::var(OWN_BUS).expect("run by another test, on a bus of its own");
        assert_eq!(std::env::var("DBUS_SESSION_BUS_ADDRESS"), Ok(own));
    }

    struct Killed(Child);

    impl Drop for Killed {
        fn drop(&mut self) {
            self.0.kill().ok();
            self.0.wait().ok();
        }
    }

    /// `program`, whose session has the bus `bus` and nothing of the user's.
    fn on_the_bus(program: impl AsRef<std::ffi::OsStr>, folder: &Path) -> Command {
        let mut command = Command::new(program);
        let bus = format!("unix:path={}", folder.join("bus").display());
        command
            .env("DBUS_SESSION_BUS_ADDRESS", &bus)
            .env(OWN_BUS, &bus)
            .env("XDG_RUNTIME_DIR", folder)
            .env("HOME", folder);
        command
    }

    fn child_test(folder: &Path, name: &str) {
        let output = on_the_bus(std::env::current_exe().unwrap(), folder)
            .args(["--exact", "--ignored", "--nocapture"])
            .arg(format!("events::tests::{name}"))
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        let failed = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{said}{failed}");
        assert!(said.contains("1 passed"), "{said}");
    }

    /// Practises a little, and closes.
    fn practise() {
        on_its_own_bus();
        let events = Events::start();
        let mut piece = Announcer::opened(events.clone(), Some(PIECE.into()), Moment::now());
        piece.key(Moment::now(), session);
        piece.over(Moment::now(), Why::Closed, session);
        events.close(last_writes::BOUND);
    }

    #[test]
    fn a_program_that_listens_hears_a_practice() {
        let folder = tempfile::tempdir().unwrap();
        let bus = folder.path().join("bus");
        let daemon = on_the_bus("dbus-daemon", folder.path())
            .args(["--session", "--nofork", "--address"])
            .arg(format!("unix:path={}", bus.display()))
            .spawn();
        let _daemon = Killed(daemon.expect("dbus-daemon is needed"));
        let started = Instant::now();
        while std::os::unix::net::UnixStream::connect(&bus).is_err() {
            assert!(started.elapsed() < NEVER, "the bus does not start");
            std::thread::sleep(Duration::from_millis(20));
        }
        child_test(folder.path(), "child_practises_and_listens");
    }

    #[test]
    #[ignore = "run by a_program_that_listens_hears_a_practice, on a bus of its own"]
    fn child_practises_and_listens() {
        on_its_own_bus();
        let listening = within(NEVER, bugle::listen(SOURCE));
        let mut heard = listening.expect("the bus answers").unwrap();
        let started = Instant::now();
        loop {
            practise();
            let mut told = Vec::new();
            while let Some(event) = within(Duration::from_secs(1), heard.next()) {
                let event = event.unwrap();
                told.push((event.name, event.data["piece"].clone()));
            }
            let names = ["PieceOpened", "PracticeStarted", "PracticeEnded"];
            if told == names.map(|name| (name.to_owned(), Value::from(PIECE))) {
                return;
            }
            // On a machine that stalls, bugle gives up after 250 ms, then for 5 seconds.
            assert!(started.elapsed() < NEVER, "last heard: {told:?}");
            std::thread::sleep(Duration::from_secs(6));
        }
    }

    #[test]
    fn no_bus_or_one_that_hangs_changes_nothing() {
        let folder = tempfile::tempdir().unwrap();
        child_test(folder.path(), "child_practises");
        // It takes the connections, and never answers.
        let _deaf = UnixListener::bind(folder.path().join("bus")).unwrap();
        child_test(folder.path(), "child_practises");
    }

    #[test]
    #[ignore = "run by no_bus_or_one_that_hangs_changes_nothing, on a bus of its own"]
    fn child_practises() {
        assert!(ends(practise).is_some(), "closing waited for ever");
    }

    /// What a future gives within `most`, looked at now and then.
    fn within<T>(most: Duration, future: impl Future<Output = T>) -> Option<T> {
        let mut future = std::pin::pin!(future);
        let mut context = std::task::Context::from_waker(std::task::Waker::noop());
        let started = Instant::now();
        loop {
            if let std::task::Poll::Ready(done) = future.as_mut().poll(&mut context) {
                return Some(done);
            }
            if started.elapsed() >= most {
                return None;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
