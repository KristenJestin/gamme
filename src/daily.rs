//! The daily goal and the days played (#28): a few minutes a day, and a streak that forgives. Off
//! until the player sets it; nothing is sent anywhere, and nothing asks to play.
//!
//! - **What counts**: each key struck with a piece open keeps the time going for [`KEEPS_GOING`].
//!   The ladder's waits and a short pause count, listening and a piece left open do not. Nothing is
//!   counted while there is no goal.
//! - **A day** ends at 4:00, local time ([`Day::of`]): playing past midnight is still the evening's.
//!   A day is kept by its date, so that another time zone, or the computer's clock set again, moves
//!   none of those already played.
//! - **The streak** is the days of at least [`COUNTS`] played, goal reached or not. One day off keeps
//!   it, two in a row start a new one; today takes nothing away before it is over. A day after today
//!   (the clock was ahead) waits for its date to come.
//! - **The file** is `daily.json` in the progress folder (`progress.rs`), changed under that folder's
//!   turn and written whole: `{"version": 1, "goal": 10, "refused": false, "recent":
//!   [[1767200000000, 1767200620000]], "days": {"2025-12-31": {"ms": 620000, "goal": 10}}}`. `goal` is in minutes, 0 for none; that of
//!   a day is the one it had, so that a tick stays when the goal changes. `"reached": {"10":
//!   1767200600000}`, in a day, is when each goal it had was reached, in ms since the epoch: the first
//!   time, or when it was chosen, that much being played. One reached without its time being known (by an
//!   older Gamme, which writes this back as it was, or by times saved late) has none, or `null`. `"goal_chosen_at":
//!   1767200000000` is when the goal was: one saved late leaves a later one. What cannot be read is put
//!   aside before it is replaced, the keys not known here are written back, and a file of a newer
//!   format is shown but never written, as for a piece's progress.
//! - **Two windows** hear the same keyboard: `recent`, the times counted in the last day (in ms since
//!   the epoch), keeps the same seconds from counting twice, in whichever order the saves come. Each
//!   window reads the file again every [`SAVE_EVERY`], for the goal and the minutes of the other.
//!   These times are told by the time since the computer started, which nobody sets: by its clock,
//!   set back, seconds never counted would look counted. `"start": {"boot": "…", "at":
//!   1767190000000, "until": 1767200620000}` is when it started, as the first save since then found
//!   it, for every window, and the end of the last time counted since: at the next start, the times
//!   up to there are forgotten. A Gamme older than `start` goes by the computer's clock: open beside
//!   this one while that clock is set again, it counts the same seconds too.
//!
//! [`Daily`] is one for the window, reached by [`current`]: it counts on the main thread, as the keys
//! come out of their channel, and saves off it. What is not saved is kept and tried again, for
//! [`LAST_TRY`] more as the app quits, its window gone (`last_writes.rs`): what is still not saved then
//! is lost.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use std::{fs, io};

use gpui_design_system::{Toast, toast};
use gpui_kit::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::events::{self, Events};
use crate::progress::{self, Store};
use crate::week::{DayMark, WeekDay};
use crate::{config, last_writes, library, run_end};

/// The goals offered, in minutes.
pub const GOALS: [u32; 5] = [5, 10, 15, 20, 30];

/// The one suggested.
pub const SUGGESTED: u32 = 10;

/// How long a key struck keeps the time going.
const KEEPS_GOING: Duration = Duration::from_secs(30);

/// A day played this long counts, in ms.
const COUNTS: u64 = MINUTE;

const MINUTE: u64 = 60_000;

/// When a day ends, in seconds after midnight.
const DAY_ENDS: i64 = 4 * 60 * 60;

/// How often what was played is saved, and tried again when it could not be.
const SAVE_EVERY: Duration = Duration::from_secs(15);

/// How long what was played is tried to be saved as the app quits, within what the process stays for
/// (`last_writes::BOUND`) so that a failure is still said, and how long after a try comes the next.
const LAST_TRY: Duration = Duration::from_secs(4);
const TRY_AGAIN: Duration = Duration::from_millis(10);
const _: () = assert!(LAST_TRY.as_millis() < last_writes::BOUND.as_millis());

/// How often the time is looked at: the day may change, or a keyboard be plugged in.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// How long the computer sleeps, in ms, for a time to be cut there: less is told as no sleep.
const SLEPT: i64 = 1_000;

/// How long the times counted are remembered, in ms: a save may be as late.
const REMEMBERED: i64 = 24 * 60 * 60 * 1_000;

/// The format this version writes.
const FORMAT: u64 = 1;

pub(crate) const FILE: &str = "daily.json";

/// A day, by its date: the days since 1970-01-01.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day(i64);

impl Day {
    /// The day the moment `at` (seconds since the epoch) belongs to, where the clocks are `ahead`
    /// seconds of UTC.
    fn of(at: i64, ahead: i64) -> Self {
        Self((at + ahead - DAY_ENDS).div_euclid(24 * 60 * 60))
    }

    fn before(self, days: i64) -> Self {
        Self(self.0 - days)
    }

    /// When it is over, in seconds since the epoch, where the computer is now.
    fn ended(self) -> i64 {
        let at = (self.0 + 1) * 24 * 60 * 60 + DAY_ENDS;
        at - ahead(at - ahead(at))
    }

    /// The Monday of its week.
    fn monday(self) -> Self {
        // 1970-01-01 was a Thursday.
        self.before((self.0 + 3).rem_euclid(7))
    }

    fn name(self) -> &'static str {
        // 1970-01-01 was a Thursday.
        ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][self.0.rem_euclid(7) as usize]
    }

    /// `2026-12-31`, in the Gregorian calendar, counted from a 1st of March so that the leap day
    /// ends the year.
    fn date(self) -> String {
        let days = self.0 + 719_468;
        let era = days.div_euclid(146_097);
        let of_era = days.rem_euclid(146_097);
        let year = (of_era - of_era / 1_460 + of_era / 36_524 - of_era / 146_096) / 365;
        let of_year = of_era - (365 * year + year / 4 - year / 100);
        let from_march = (5 * of_year + 2) / 153;
        let day = of_year - (153 * from_march + 2) / 5 + 1;
        let month = if from_march < 10 {
            from_march + 3
        } else {
            from_march - 9
        };
        let year = year + era * 400 + i64::from(month <= 2);
        format!("{year:04}-{month:02}-{day:02}")
    }

    /// The day of a date as [`Day::date`] writes it, and of nothing else.
    fn parse(date: &str) -> Option<Self> {
        let mut parts = date.split('-').map(|part| part.parse::<i64>().ok());
        let (year, month, day) = (parts.next()??, parts.next()??, parts.next()??);
        let within = (0..=9_999).contains(&year) && (1..=12).contains(&month);
        if parts.next().is_some() || !within || !(1..=31).contains(&day) {
            return None;
        }
        let year = year - i64::from(month <= 2);
        let era = year.div_euclid(400);
        let of_era = year.rem_euclid(400);
        let from_march = (month + 9) % 12;
        let of_year = (153 * from_march + 2) / 5 + day - 1;
        let days = of_era * 365 + of_era / 4 - of_era / 100 + of_year;
        let found = Self(era * 146_097 + days - 719_468);
        // The 31st of a month of 30 days is the 1st of the next: not what was written.
        (found.date() == date).then_some(found)
    }
}

/// The date of the day that comes `days` after 1970-01-01.
pub(crate) fn date(days: i64) -> String {
    Day(days).date()
}

/// The days from 1970-01-01 to a date written as [`date`] writes it.
pub(crate) fn days_to(date: &str) -> Option<i64> {
    Day::parse(date).map(|day| day.0)
}

/// What was played of a day.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Played {
    ms: u64,
    /// The goal the day had, in minutes.
    #[serde(default)]
    goal: u32,
    /// The keys this version does not know.
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl Played {
    /// How much of its goal was played, up to 1.
    fn share(&self) -> f32 {
        let goal = u64::from(self.goal.max(1)) * MINUTE;
        (self.ms as f32 / goal as f32).min(1.)
    }

    fn reached(&self) -> bool {
        self.goal > 0 && self.ms >= u64::from(self.goal) * MINUTE
    }

    /// When its goal was reached, in ms since the epoch; none when it was not, or that is not known.
    fn reached_at(&self) -> Option<u64> {
        let at = self.extra.get(REACHED)?.get(self.goal.to_string())?;
        at.as_u64().filter(|_| self.reached())
    }

    /// Its goal was reached at `at`, in ms since the epoch, or at a moment not known: the first time is
    /// kept, known or not.
    fn reach(&mut self, at: Option<i64>) {
        let reached = self.extra.entry(REACHED).or_insert_with(|| json!({}));
        // What another version has there stays.
        if let Value::Object(reached) = reached {
            let at = at.and_then(|at| u64::try_from(at).ok());
            reached.entry(self.goal.to_string()).or_insert(at.into());
        }
    }
}

/// The key of a day that says when its goals were reached. It is read from those not known: one that is
/// damaged, or another version's, costs nothing of the day.
const REACHED: &str = "reached";

/// The key of the file that says when the goal was last chosen, in ms since the epoch: read as
/// [`REACHED`] is.
const CHOSEN_AT: &str = "goal_chosen_at";

/// Something to keep.
#[derive(Clone, Debug, PartialEq)]
enum Change {
    /// In minutes, 0 for none; `day` is the one it is chosen on, whose goal it becomes, and `asked` when,
    /// in ms since the epoch: saved late, it leaves a goal chosen since.
    Goal { minutes: u32, day: Day, asked: i64 },
    /// The offer is refused: it is not made again.
    Refuse,
    /// Played from `from` to `to`, in ms since the computer started, all of it on `day`.
    Played {
        day: Day,
        from: i64,
        to: i64,
        goal: u32,
    },
}

/// When the computer started.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Start {
    /// The system's name for that start.
    boot: String,
    /// In ms since the epoch, by the computer's clock when it was first asked.
    at: i64,
    /// The end of the last time counted since, told from `at`; none before one is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    until: Option<i64>,
    /// The keys this version does not know.
    #[serde(flatten)]
    extra: Map<String, Value>,
}

/// The file, as it is read.
#[derive(Clone, Debug, Default, PartialEq)]
struct Record {
    goal: u32,
    refused: bool,
    /// The times counted lately, apart from each other, the first first.
    recent: Vec<(i64, i64)>,
    /// What the times of `recent` are told from.
    start: Option<Start>,
    days: BTreeMap<Day, Played>,
    /// Why this version does not write it, when it does not.
    foreign: Option<io::ErrorKind>,
    /// The keys this version does not know.
    extra: Map<String, Value>,
    /// Whether something in it could not be read.
    lossy: bool,
    /// The days just saved, for the goal to be announced ([`Teller`]).
    saved: Vec<Saved>,
}

/// A day that was saved.
#[derive(Clone, Debug, PartialEq)]
struct Saved {
    day: Day,
    /// Whether a goal of it was reached before, in the file.
    before: bool,
    /// Whether it was played, or its goal chosen.
    played: bool,
}

/// Announces the goal, off the main thread, by the very save that reached it: Gamme may close before
/// the window hears of that save, and the next one finds the goal reached already.
#[derive(Clone)]
struct Teller {
    /// None where nothing is announced.
    events: Option<Events>,
    /// What was announced of it, by any save of the window.
    goal: Arc<Mutex<events::Goal>>,
}

impl Teller {
    /// `record` was just saved.
    fn tell(&self, record: &Record) {
        let Some(events) = &self.events else {
            return;
        };
        let mut goal = self.goal.lock().unwrap_or_else(PoisonError::into_inner);
        for saved in &record.saved {
            let Some(played) = record.days.get(&saved.day) else {
                continue;
            };
            let date = saved.day.date();
            if let Some(what) = goal.saved(&date, saved.before, played.ms, played.goal) {
                let at = played.reached_at().unwrap_or_else(progress::now_ms);
                events.goal_reached(at, what, saved.played);
            }
        }
    }
}

impl Record {
    fn parse(bytes: &[u8]) -> Self {
        let Ok(Value::Object(mut file)) = serde_json::from_slice::<Value>(bytes) else {
            return Self {
                lossy: true,
                ..Self::default()
            };
        };
        let foreign = match file.remove("version").map(|version| version.as_u64()) {
            None => None,
            Some(None) => Some(io::ErrorKind::InvalidData),
            Some(Some(version)) => (version > FORMAT).then_some(io::ErrorKind::Unsupported),
        };
        let mut record = Self {
            foreign,
            ..Self::default()
        };
        if let Some(goal) = file.remove("goal") {
            // A day has 1440 minutes.
            match goal.as_u64().filter(|goal| *goal <= 1_440) {
                Some(goal) => record.goal = goal as u32,
                None => record.lossy = true,
            }
        }
        if let Some(refused) = file.remove("refused") {
            match refused.as_bool() {
                Some(refused) => record.refused = refused,
                None => record.lossy = true,
            }
        }
        if let Some(recent) = file.remove("recent") {
            match serde_json::from_value(recent) {
                Ok(recent) => record.recent = recent,
                Err(_) => record.lossy = true,
            }
        }
        if let Some(start) = file.remove("start") {
            // Far beyond any date, sums stay within an `i64`.
            let possible = |start: &Start| start.at.unsigned_abs() < 1 << 53;
            match serde_json::from_value::<Start>(start) {
                Ok(start) if possible(&start) => record.start = Some(start),
                _ => record.lossy = true,
            }
        }
        match file.remove("days") {
            None => {}
            Some(Value::Object(days)) => {
                for (date, played) in days {
                    match (Day::parse(&date), serde_json::from_value(played)) {
                        (Some(day), Ok(played)) => {
                            record.days.insert(day, played);
                        }
                        _ => record.lossy = true,
                    }
                }
            }
            Some(_) => record.lossy = true,
        }
        record.extra = file;
        record
    }

    fn to_json(&self) -> serde_json::Result<Vec<u8>> {
        let mut file = self.extra.clone();
        file.insert("version".into(), FORMAT.into());
        file.insert("goal".into(), self.goal.into());
        file.insert("refused".into(), self.refused.into());
        file.insert("recent".into(), serde_json::to_value(&self.recent)?);
        if let Some(start) = &self.start {
            file.insert("start".into(), serde_json::to_value(start)?);
        }
        let mut days = Map::new();
        for (day, played) in &self.days {
            days.insert(day.date(), serde_json::to_value(played)?);
        }
        file.insert("days".into(), Value::Object(days));
        serde_json::to_vec_pretty(&Value::Object(file))
    }

    /// When the computer started, in ms since the epoch: what the file says of this start (`boot`),
    /// whatever the clock was set to since, or else what the clock says now.
    fn start(&mut self, boot: Option<&str>, now: Moment) -> i64 {
        let known = self.start.as_ref();
        if let Some(start) = known.filter(|start| Some(start.boot.as_str()) == boot) {
            return start.at;
        }
        let at = now.at - now.up;
        if let Some(boot) = boot {
            // What was counted before this start is none of what is played since, though a clock set
            // back says the same hours again. After `until`, an older Gamme may have counted some since.
            if let Some(until) = known.and_then(|start| start.until) {
                self.recent.retain_mut(|(from, to)| {
                    *from = until.max(*from);
                    *from < *to
                });
            }
            self.start = Some(Start {
                boot: boot.to_owned(),
                at,
                until: None,
                extra: Map::new(),
            });
        }
        at
    }

    /// Makes `changes`, at `now`, the computer's start being `boot`.
    fn apply(&mut self, changes: &[Change], boot: Option<&str>, now: Moment) {
        let start = self.start(boot, now);
        // What the computer's clock was set by since the start was kept: a moment is said by it.
        let set = now.at - now.up - start;
        for change in changes {
            self.make(change, start, start + now.up, set);
        }
        // With no name for this start, the one kept is another.
        if let (Some(_), Some(known)) = (boot, &mut self.start) {
            let ends = changes.iter().filter_map(|change| match change {
                Change::Played { to, .. } => Some(start + to),
                _ => None,
            });
            known.until = known.until.max(ends.max());
        }
    }

    /// Makes `change`, at `now`, the computer having started at `start` (ms since the epoch), and its
    /// clock being `set` ms ahead of these.
    fn make(&mut self, change: &Change, start: i64, now: i64, set: i64) {
        match *change {
            Change::Goal {
                minutes,
                day,
                asked,
            } => {
                // One after now is of a clock set back since.
                let last = self.extra.get(CHOSEN_AT).and_then(Value::as_i64);
                if last.is_some_and(|last| asked < last && last <= set.min(0)) {
                    return;
                }
                self.extra.insert(CHOSEN_AT.into(), asked.into());
                self.goal = minutes;
                if minutes == 0 {
                    // Turned off, it is not offered again.
                    self.refused = true;
                } else if let Some(played) = self.days.get_mut(&day) {
                    let was_reached = played.reached();
                    if was_reached && played.goal != minutes {
                        // Chosen again, it was reached before, though not known when.
                        played.reach(None);
                    }
                    played.goal = minutes;
                    if played.reached() && !was_reached {
                        played.reach(Some(now + set));
                    }
                }
            }
            Change::Refuse => self.refused = true,
            Change::Played {
                day,
                from,
                to,
                goal,
            } => {
                let new = self.remember(start + from, start + to, now);
                if new == 0 {
                    return;
                }
                let played = self.days.entry(day).or_default();
                // Turned off since, the day keeps the goal it had.
                played.goal = if self.goal > 0 { self.goal } else { goal };
                let was_reached = played.reached();
                played.ms = played.ms.saturating_add(new);
                // Saved after times that come later, it does not say which of them reached it.
                let is_last = self.recent.last().is_some_and(|last| last.1 == start + to);
                if played.reached() && !was_reached && is_last {
                    let over = played.ms - u64::from(played.goal) * MINUTE;
                    if let Some(at) = back_from_the_end(&self.recent, over) {
                        played.reach(Some(at + set));
                    }
                }
            }
        }
    }

    /// How much of the time from `from` to `to` was not counted yet, in ms; it is from now on.
    fn remember(&mut self, from: i64, to: i64, now: i64) -> u64 {
        // One that ends after now was told by a clock set back since, before the computer started
        // again or by a Gamme that knew no `start`: it says nothing of the same hours come again.
        self.recent
            .retain(|(_, to)| (now.saturating_sub(REMEMBERED)..=now).contains(to));
        let known = self.recent.iter();
        let known = known.map(|(start, end)| (to.min(*end) - from.max(*start)).max(0));
        let new = (to - from - known.sum::<i64>()).max(0) as u64;
        self.recent.push((from, to));
        self.recent.sort_unstable();
        self.recent.dedup_by(|next, last| {
            let touches = next.0 <= last.1;
            if touches {
                last.1 = last.1.max(next.1);
            }
            touches
        });
        new
    }

    /// The days that count, the first first.
    fn counted(&self) -> impl DoubleEndedIterator<Item = Day> {
        let counts = self.days.iter().filter(|(_, played)| played.ms >= COUNTS);
        counts.map(|(day, _)| *day)
    }

    /// The days of the streak `today` is in, or would go on with.
    fn streak(&self, today: Day) -> usize {
        let mut next = today;
        self.counted()
            .rev()
            .skip_while(|day| *day > today)
            .take_while(|day| {
                // At most one day off between two.
                let follows = next.0 - day.0 <= 2;
                next = *day;
                follows
            })
            .count()
    }

    fn best(&self) -> usize {
        let (mut best, mut streak, mut last) = (0, 0, None);
        for day in self.counted() {
            streak = match last {
                Some(Day(last)) if day.0 - last <= 2 => streak + 1,
                _ => 1,
            };
            best = best.max(streak);
            last = Some(day);
        }
        best
    }
}

/// The moment after which `ms` of these times, apart from each other and the first first, went by.
fn back_from_the_end(times: &[(i64, i64)], ms: u64) -> Option<i64> {
    let mut left = i64::try_from(ms).ok()?;
    for (from, to) in times.iter().rev() {
        if left <= to - from {
            return Some(to - left);
        }
        left -= to - from;
    }
    None
}

/// What is kept. Blocking.
fn load(store: &Store) -> Record {
    match fs::read(store.folder().join(FILE)) {
        Ok(bytes) => Record::parse(&bytes),
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                eprintln!("gamme: the days played cannot be read: {error}");
            }
            Record::default()
        }
    }
}

/// Makes `changes` in the file, read again, one writer at a time whatever the process: what it holds
/// then. `now` is asked for once it is this one's turn, or what another wrote meanwhile would seem
/// of a time to come. Blocking.
fn change(
    store: &Store,
    changes: &[Change],
    boot: Option<&str>,
    now: impl Fn() -> Moment,
) -> io::Result<Record> {
    let _turn = store.turn()?;
    let now = now();
    let folder = store.folder();
    let (mut record, original) = match fs::read(folder.join(FILE)) {
        Ok(bytes) => (Record::parse(&bytes), Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (Record::default(), None),
        Err(error) => return Err(error),
    };
    if let Some(kind) = record.foreign {
        let why = format!("{FILE} is not of the format {FORMAT}: left as it is");
        return Err(io::Error::new(kind, why));
    }
    if let Some(bytes) = original.filter(|_| record.lossy) {
        library::put_aside(folder, FILE, &bytes)?;
        record.lossy = false;
    }
    let mut saved: Vec<Saved> = Vec::new();
    for change in changes {
        let (day, played) = match *change {
            Change::Played { day, .. } => (day, true),
            Change::Goal { day, .. } => (day, false),
            Change::Refuse => continue,
        };
        if let Some(known) = saved.iter_mut().find(|saved| saved.day == day) {
            known.played |= played;
            continue;
        }
        let reached = |it: &Played| it.reached() || it.extra.contains_key(REACHED);
        saved.push(Saved {
            day,
            before: record.days.get(&day).is_some_and(reached),
            played,
        });
    }
    record.apply(changes, boot, now);
    record.saved = saved;
    let json = record.to_json().map_err(io::Error::other)?;
    config::write_private(folder, FILE, &json)?;
    Ok(record)
}

/// Sets the goal kept, or turns it off (0), for who has no window: one that is open sees it at its next look.
/// Blocking.
pub fn keep_goal(store: &Store, clock: &Clock, minutes: u32) -> io::Result<()> {
    let goal = [clock.goal(minutes)];
    change(store, &goal, clock.boot.as_deref(), &*clock.now)?;
    Ok(())
}

/// Makes `changes` as the app quits, tried again for `last_try`, but for a file that is not ours to
/// write: that does not change by itself, and the process would stay for nothing. What was saved, if it
/// was. Blocking.
fn change_at_last(
    store: &Store,
    changes: &[Change],
    last_try: Duration,
    boot: Option<&str>,
    now: impl Fn() -> Moment,
) -> Option<Record> {
    let until = Instant::now() + last_try;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        let store = store.clone().waiting(left);
        let error = match change(&store, changes, boot, &now) {
            Ok(record) => return Some(record),
            Err(error) => error,
        };
        let ours = error.raw_os_error().is_none();
        let kinds = [io::ErrorKind::Unsupported, io::ErrorKind::InvalidData];
        let refused = ours && kinds.contains(&error.kind());
        if refused || Instant::now() + TRY_AGAIN >= until {
            eprintln!("gamme: the days played were not saved: {error}");
            return None;
        }
        std::thread::sleep(TRY_AGAIN);
    }
}

/// What the player can do about what was not saved.
fn why(error: &io::Error) -> &'static str {
    // The system has errors of these kinds too, which say something else.
    let ours = error.raw_os_error().is_none();
    match error.kind() {
        io::ErrorKind::TimedOut if ours => "close the other Gamme window",
        io::ErrorKind::Unsupported if ours => "update Gamme",
        io::ErrorKind::InvalidData if ours => "the file of your days is damaged",
        _ => "check your disk",
    }
}

/// The time the keys keep going, not counted yet.
#[derive(Debug, Default)]
struct Going {
    now: Option<Span>,
    /// The times that ended.
    over: Vec<Span>,
}

/// A time that keys kept going.
#[derive(Clone, Copy, Debug)]
struct Span {
    from: Instant,
    /// When it ends if no other key comes.
    until: Instant,
    /// `from` by the computer's clock then, in ms since the epoch: read later, after the computer
    /// slept, it would be another moment.
    at: i64,
    /// `from` in ms since the computer started.
    up: i64,
}

/// A time to count, `ms` long, from a moment by the computer's clock and since it started.
#[derive(Clone, Copy, Debug)]
struct Time {
    at: i64,
    up: i64,
    ms: i64,
}

impl Span {
    fn ms(&self, now: Instant) -> i64 {
        let to = self.until.min(now);
        to.saturating_duration_since(self.from).as_millis() as i64
    }
}

impl Going {
    /// A key was struck now.
    fn key(&mut self, Moment { now, at, up }: Moment) {
        let until = now + KEEPS_GOING;
        match &mut self.now {
            Some(span) if now <= span.until => span.until = until,
            ended => {
                let span = Span {
                    from: now,
                    until,
                    at,
                    up,
                };
                self.over.extend(ended.replace(span));
            }
        }
    }

    /// Ends the time going on if the computer slept since it began, and goes on with another: a
    /// time is told from its beginning, and another window's may have begun after the sleep.
    /// Looked at each [`LOOK_EVERY`], two windows may still differ by as much at each sleep.
    fn wake(&mut self, Moment { now, at, up }: Moment) {
        let Some(span) = self.now else { return };
        let awake = now.saturating_duration_since(span.from).as_millis() as i64;
        if up - span.up - awake < SLEPT {
            return;
        }
        self.over.push(Span {
            until: span.until.min(now),
            ..span
        });
        let left = Span {
            from: now,
            at,
            up,
            ..span
        };
        self.now = (now < span.until).then_some(left);
    }

    /// The times up to now: they are no longer to be counted.
    fn take(&mut self, Moment { now, at, up }: Moment) -> Vec<Time> {
        let mut spans = std::mem::take(&mut self.over);
        if let Some(span) = self.now {
            spans.push(span);
            let left = Span {
                from: now,
                at,
                up,
                ..span
            };
            self.now = (now < span.until).then_some(left);
        }
        let times = spans.iter().map(|span| Time {
            at: span.at,
            up: span.up,
            ms: span.ms(now),
        });
        times.collect()
    }

    fn ms(&self, now: Instant) -> u64 {
        let spans = self.over.iter().chain(&self.now);
        spans.map(|span| span.ms(now) as u64).sum()
    }

    fn is_empty(&self) -> bool {
        self.now.is_none() && self.over.is_empty()
    }
}

/// The time from `from` to `to` (ms since the epoch), cut where a day ends.
fn by_day(from: i64, to: i64, day_of: impl Fn(i64) -> Day) -> Vec<(Day, i64, i64)> {
    let mut parts = Vec::new();
    let mut from = from;
    while from < to {
        let day = day_of(from);
        if day_of(to - 1) == day {
            parts.push((day, from, to));
            break;
        }
        // The last moment known of the day, and one that is of another.
        let (mut within, mut after) = (from, to - 1);
        while after - within > 1 {
            let middle = within + (after - within) / 2;
            match day_of(middle) == day {
                true => within = middle,
                false => after = middle,
            }
        }
        parts.push((day, from, after));
        from = after;
    }
    parts
}

/// A moment, by each of the clocks the days need.
#[derive(Clone, Copy, Debug)]
struct Moment {
    /// What the length of a time is measured by.
    now: Instant,
    /// By the computer's clock, in ms since the epoch: it says the day, and may be set again.
    at: i64,
    /// In ms since the computer started, its sleep included: the same for every window, never set.
    up: i64,
}

/// Asked for off the main thread too.
type Now = Arc<dyn Fn() -> Moment + Send + Sync>;

/// What the days are counted by.
pub struct Clock {
    now: Now,
    /// The day of a moment, in ms since the epoch.
    day_of: Box<dyn Fn(i64) -> Day>,
    /// The system's name for this start of the computer, another at each; none when it says none,
    /// and the times counted are then told by the computer's clock.
    boot: Option<Arc<str>>,
}

impl Clock {
    /// The computer's, where it is.
    pub fn local() -> Self {
        let now = || {
            let since = SystemTime::now().duration_since(UNIX_EPOCH);
            let ms = since.map_or(0, |since| since.as_millis() as i64);
            Moment {
                now: Instant::now(),
                at: ms,
                up: up(),
            }
        };
        let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap_or_default();
        let boot = Some(boot.trim()).filter(|boot| !boot.is_empty());
        Self {
            boot: boot.map(Arc::from),
            now: Arc::new(now),
            day_of: Box::new(|at| Day::of(at.div_euclid(1_000), ahead(at.div_euclid(1_000)))),
        }
    }

    fn today(&self) -> Day {
        (self.day_of)((self.now)().at)
    }

    /// A goal chosen now.
    fn goal(&self, minutes: u32) -> Change {
        let asked = (self.now)().at;
        Change::Goal {
            minutes,
            day: (self.day_of)(asked),
            asked,
        }
    }
}

/// The time since the computer started, its sleep included, in ms.
fn up() -> i64 {
    let mut up = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: it writes the `timespec` it is given. Every Linux since 2.6.39 has this clock.
    unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut up) };
    up.tv_sec * 1_000 + up.tv_nsec / 1_000_000
}

/// How far ahead of UTC the clocks are here at `at`, in seconds.
pub(crate) fn ahead(at: i64) -> i64 {
    unsafe extern "C" {
        fn tzset();
    }
    // SAFETY: a `tm` is numbers and a pointer, for which zero is a value, and `localtime_r` writes
    // the one it is given. The time zone may have changed since the start: `tzset` reads it again.
    unsafe {
        let mut local: libc::tm = std::mem::zeroed();
        tzset();
        match libc::localtime_r(&at, &mut local).is_null() {
            true => 0,
            false => local.tm_gmtoff,
        }
    }
}

/// The goal, today and its week, as the card says them.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// "6 of 10 minutes today".
    pub today: String,
    /// Today's minutes.
    pub minutes: u64,
    /// How much of the goal they are, up to 1.
    pub share: f32,
    /// The sentence under it.
    pub words: String,
    /// The week of today, from its Monday.
    pub week: [WeekDay; 7],
}

/// The goal and the days as they are kept, for who only looks at them (`cli.rs`): what a window counts
/// and has not saved yet is not there.
pub struct Kept {
    /// In minutes, 0 for none.
    pub goal: u32,
    pub look: Look,
    /// The date of today, how long was played, in ms, and whether that reaches the goal.
    pub today: (String, u64, bool),
    /// How many days the streak has, and the longest one.
    pub streak: usize,
    pub best: usize,
    /// The date of each day of [`Look::week`], and how long was played, in ms.
    pub week: [(String, u64); 7],
    /// Every day something was played, the first first.
    pub days: Vec<KeptDay>,
    /// Why the file may hold more, as a phrase that goes after its name.
    pub trouble: Option<&'static str>,
}

/// A day of [`Kept`].
pub struct KeptDay {
    pub date: String,
    /// When it is over, in seconds since the epoch, where the computer is now.
    pub ended: i64,
    /// How long was played, in ms.
    pub ms: u64,
    /// The goal it had, in minutes, 0 for none, and whether it was reached.
    pub goal: u32,
    pub reached: bool,
    /// When, in ms since the epoch; none when it was not, or that is not known.
    pub reached_at: Option<u64>,
}

impl Kept {
    /// It only reads, and is blocking.
    pub fn read(store: &Store, clock: &Clock) -> Self {
        let record = load(store);
        let today = clock.today();
        let ms = |day: Day| record.days.get(&day).map_or(0, |played| played.ms);
        let now = Played {
            ms: ms(today),
            goal: record.goal,
            extra: Map::new(),
        };
        let monday = today.monday();
        Self {
            goal: record.goal,
            look: Look::of(&record, today, true),
            today: (today.date(), now.ms, now.reached()),
            streak: record.streak(today),
            best: record.best(),
            week: std::array::from_fn(|at| {
                let day = Day(monday.0 + at as i64);
                (day.date(), ms(day))
            }),
            days: record
                .days
                .iter()
                .map(|(day, played)| KeptDay {
                    date: day.date(),
                    ended: day.ended(),
                    ms: played.ms,
                    goal: played.goal,
                    reached: played.reached(),
                    reached_at: played.reached_at(),
                })
                .collect(),
            trouble: match record.foreign {
                Some(io::ErrorKind::Unsupported) => Some("is of a newer Gamme"),
                Some(_) => Some("is damaged"),
                None => record.lossy.then_some("is damaged"),
            },
        }
    }
}

/// "1 day", "2 days".
pub fn plural(count: usize, what: &str) -> String {
    match count {
        1 => format!("1 {what}"),
        _ => format!("{count} {what}s"),
    }
}

impl Look {
    fn of(record: &Record, today: Day, keyboard: bool) -> Self {
        let now = record.days.get(&today).cloned().unwrap_or_default();
        let now = Played {
            goal: record.goal,
            ..now
        };
        let counts = |day: Day| record.days.get(&day).is_some_and(|day| day.ms >= COUNTS);
        let monday = today.monday();
        let week = std::array::from_fn(|at| {
            let day = Day(monday.0 + at as i64);
            WeekDay {
                name: day.name(),
                // Today has its tick once its goal is reached, a day before it as it counts.
                mark: match day == today {
                    true if now.reached() => DayMark::Played,
                    true => DayMark::Today,
                    false if day < today && counts(day) => DayMark::Played,
                    false => DayMark::Open,
                },
            }
        });
        let streak = record.streak(today);
        let minutes = now.ms / MINUTE;
        let to_go = u64::from(record.goal).saturating_sub(minutes);
        let plug_in = || "Connect your piano: its keys count the minutes.".to_owned();
        // A streak may hold days off: it is said "in a row" only when it has none.
        let in_a_row = |last: Day, days: usize| {
            (days > 1 && (0..days).all(|before| counts(last.before(before as i64))))
                .then(|| format!("You played {days} days in a row."))
        };
        let words = if now.reached() {
            match in_a_row(today, streak) {
                Some(row) => format!("{row} See you tomorrow."),
                None => "See you tomorrow.".to_owned(),
            }
        } else if now.ms > 0 {
            let before = (monday.0..today.0).filter(|day| counts(Day(*day))).count();
            match (keyboard, before) {
                (false, _) => plug_in(),
                (true, 0) => format!("{} to go.", plural(to_go as usize, "minute")),
                (true, days) => format!("You played on {} this week.", plural(days, "day")),
            }
        } else if record.counted().next().is_none() {
            match keyboard {
                true => "Your first day. Play when you like.".to_owned(),
                false => plug_in(),
            }
        } else if streak == 0 {
            match record.best() {
                0 | 1 => "Good to see you. Play when you like.".to_owned(),
                best => format!("Good to see you. Your best was {best} days: a new start today."),
            }
        } else if !counts(today.before(1)) {
            let days = plural(streak, "day");
            let verb = if streak == 1 { "stays" } else { "stay" };
            format!("Yesterday was a rest day. Your {days} {verb}.")
        } else if keyboard {
            in_a_row(today.before(1), streak).unwrap_or_else(|| "You played yesterday.".to_owned())
        } else {
            plug_in()
        };
        let goal = record.goal;
        Self {
            today: match minutes {
                played if now.reached() => {
                    format!("Done for today: {}", plural(played as usize, "minute"))
                }
                0 => format!("{goal} minutes for today"),
                played => format!("{played} of {goal} minutes today"),
            },
            minutes,
            share: now.share(),
            words,
            week,
        }
    }
}

/// "6 of 10 min today", or "14 min today" once the goal is reached: beside a piece, and at the end of
/// a run.
fn minutes(ms: u64, goal: u32) -> String {
    let played = ms / MINUTE;
    match played >= u64::from(goal) {
        true => format!("{played} min today"),
        false => format!("{played} of {goal} min today"),
    }
}

/// The goal and the days of the window: what is kept, and what is being played.
pub struct Daily {
    store: Option<Store>,
    clock: Clock,
    /// Whether a keyboard is listened to.
    keyboard: Box<dyn Fn() -> bool>,
    /// The file as it was read or written last; none before.
    kept: Option<Record>,
    /// `kept` with the changes not saved yet.
    shown: Record,
    changes: Vec<Change>,
    /// [`LAST_TRY`], but in a test.
    last_try: Duration,
    going: Going,
    /// Whether a save is on its way, and how many were asked for.
    saving: bool,
    saves: u64,
    /// When the file was last written, or read for want of something to write.
    saved_at: Option<Instant>,
    /// What is said while the minutes are not saved.
    unsaved: Option<SharedString>,
    /// Whether a piece is open: its screen says it, a toast does elsewhere.
    playing: bool,
    /// What was announced of the goal.
    told: Arc<Mutex<events::Goal>>,
    /// What was seen at the last look: the day, its minutes, a keyboard.
    seen: Option<(Day, u64, bool)>,
    _look: Task<()>,
}

struct Shared(Entity<Daily>);

impl Global for Shared {}

/// The window's; none in a test that has none.
pub fn current(cx: &App) -> Option<Entity<Daily>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}

/// `daily` is the window's from now on.
pub fn share(daily: Entity<Daily>, cx: &mut App) {
    cx.set_global(Shared(daily));
}

impl Daily {
    pub fn new(
        store: Option<Store>,
        clock: Clock,
        keyboard: impl Fn() -> bool + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let look = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(LOOK_EVERY).await;
                if this.update(cx, |this, cx| this.look_around(cx)).is_err() {
                    break;
                }
            }
        });
        // Off the main thread, which would otherwise wait for it however long it takes.
        cx.on_app_quit(|this, cx| {
            this.count();
            let store = this.store.clone().filter(|_| !this.changes.is_empty());
            let last = store.map(|store| {
                let changes = this.changes.clone();
                let (now, boot) = (this.clock.now.clone(), this.clock.boot.clone());
                let (teller, last_try) = (this.teller(cx), this.last_try);
                let write = async move {
                    let boot = boot.as_deref();
                    let saved = change_at_last(&store, &changes, last_try, boot, &*now);
                    // Before the write is let go: once nothing is written, the events are closed.
                    if let Some(record) = saved {
                        teller.tell(&record);
                    }
                };
                last_writes::spawn(write, cx)
            });
            async move {
                if let Some(last) = last {
                    last.recv().await.ok();
                }
            }
        })
        .detach();
        let mut daily = Self {
            store,
            clock,
            keyboard: Box::new(keyboard),
            kept: None,
            shown: Record::default(),
            changes: Vec::new(),
            last_try: LAST_TRY,
            going: Going::default(),
            saving: false,
            saves: 0,
            saved_at: None,
            unsaved: None,
            playing: false,
            told: Arc::default(),
            seen: None,
            _look: look,
        };
        daily.refresh(cx);
        daily
    }

    /// Reads the file again, off the main thread: another window may have played.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(store) = self.store.clone() else {
            self.kept.get_or_insert_default();
            return;
        };
        let saves = self.saves;
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move { load(&store) })
                .await;
            this.update(cx, |this, cx| {
                // What was saved since is newer.
                let news = this.kept.as_ref() != Some(&read);
                if news && this.saves == saves && !this.saving {
                    this.kept = Some(read);
                    this.show(cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn show(&mut self, cx: &mut Context<Self>) {
        let now = (self.clock.now)();
        self.shown = self.kept.clone().unwrap_or_default();
        self.shown
            .apply(&self.changes, self.clock.boot.as_deref(), now);
        // Turned off in another window too: the last key keeps nothing going.
        if self.goal() == 0 {
            self.going = Going::default();
        }
        cx.notify();
    }

    /// The goal, in minutes, 0 for none.
    pub fn goal(&self) -> u32 {
        self.shown.goal
    }

    /// Whether the file was read: nothing is said before.
    pub fn is_read(&self) -> bool {
        self.kept.is_some()
    }

    /// Whether a goal may be offered: none is set, and it was never refused nor turned off.
    pub fn offers(&self) -> bool {
        self.is_read() && self.goal() == 0 && !self.shown.refused
    }

    /// What is said of minutes that are not saved.
    pub fn unsaved(&self) -> Option<&SharedString> {
        self.unsaved.as_ref()
    }

    /// Today, with what is not counted yet.
    fn today_ms(&self) -> u64 {
        let kept = self.shown.days.get(&self.clock.today());
        kept.map_or(0, |played| played.ms) + self.going.ms((self.clock.now)().now)
    }

    /// Today's minutes in a few words, and whether the goal is reached; none without a goal.
    pub fn today(&self) -> Option<(String, bool)> {
        let goal = self.goal();
        let ms = self.today_ms();
        let reached = ms >= u64::from(goal) * MINUTE;
        (goal > 0).then(|| (minutes(ms, goal), reached))
    }

    /// Whether the moment `at` (seconds since the epoch) is of a day before today.
    pub fn before_today(&self, at: u64) -> bool {
        (self.clock.day_of)(at as i64 * 1_000) < self.clock.today()
    }

    /// What the card says; none without a goal.
    pub fn look(&self) -> Option<Look> {
        if self.goal() == 0 {
            return None;
        }
        let (today, ms) = (self.clock.today(), self.today_ms());
        let mut record = self.shown.clone();
        if ms > 0 {
            record.days.entry(today).or_default().ms = ms;
        }
        Some(Look::of(&record, today, (self.keyboard)()))
    }

    /// The player struck a key, a piece open.
    pub fn key(&mut self) {
        if self.goal() > 0 {
            self.going.key((self.clock.now)());
        }
    }

    /// Sets the goal, or turns it off (0): the one shown too, which another window may have changed.
    pub fn set_goal(&mut self, minutes: u32, cx: &mut Context<Self>) {
        // What was played before is the old one's.
        self.count();
        self.make(self.clock.goal(minutes), cx);
    }

    /// The goal is not offered again.
    pub fn refuse(&mut self, cx: &mut Context<Self>) {
        self.make(Change::Refuse, cx);
    }

    fn make(&mut self, change: Change, cx: &mut Context<Self>) {
        self.changes.push(change);
        self.show(cx);
        self.save(cx);
    }

    /// A piece is open: its keys count for the goal as it is now.
    pub fn open(&mut self, cx: &mut Context<Self>) {
        self.playing = true;
        self.refresh(cx);
    }

    /// The piece is left: what was played is saved, then what others played is read.
    pub fn leave(&mut self, cx: &mut Context<Self>) {
        self.playing = false;
        self.count();
        // The last key keeps nothing going once the piece is away.
        self.going = Going::default();
        self.show(cx);
        match self.changes.is_empty() && !self.saving {
            true => self.refresh(cx),
            false => self.save(cx),
        }
    }

    /// The time that went by becomes changes to save.
    fn count(&mut self) {
        let goal = self.goal();
        for Time { at, up, ms } in self.going.take((self.clock.now)()) {
            for (day, from, to) in by_day(at, at + ms, &self.clock.day_of) {
                self.changes.push(Change::Played {
                    day,
                    from: up + (from - at),
                    to: up + (to - at),
                    goal,
                });
            }
        }
    }

    fn look_around(&mut self, cx: &mut Context<Self>) {
        let moment = (self.clock.now)();
        self.going.wake(moment);
        let now = moment.now;
        let due = self.saved_at.is_none_or(|at| now >= at + SAVE_EVERY);
        if due {
            self.saved_at = Some(now);
            match self.going.is_empty() && self.changes.is_empty() {
                true => self.refresh(cx),
                false => {
                    self.count();
                    self.show(cx);
                    self.save(cx);
                }
            }
        }
        let seen = (
            self.clock.today(),
            self.today_ms() / MINUTE,
            (self.keyboard)(),
        );
        if self.seen.replace(seen) != Some(seen) {
            cx.notify();
        }
    }

    fn teller(&self, cx: &App) -> Teller {
        Teller {
            events: cx.try_global::<Events>().cloned(),
            goal: self.told.clone(),
        }
    }

    /// Saves the changes, off the main thread, one save at a time.
    fn save(&mut self, cx: &mut Context<Self>) {
        if self.saving || self.changes.is_empty() {
            return;
        }
        self.saved_at = Some((self.clock.now)().now);
        let Some(store) = self.store.clone() else {
            let error = io::Error::other("no home folder");
            let sent = self.changes.len();
            self.saved(sent, Err(error), cx);
            return;
        };
        self.saving = true;
        self.saves += 1;
        let changes = self.changes.clone();
        let (now, boot) = (self.clock.now.clone(), self.clock.boot.clone());
        let teller = self.teller(cx);
        cx.spawn(async move |this, cx| {
            let sent = changes.len();
            let saved = cx
                .background_executor()
                .spawn(async move {
                    let saved = change(&store, &changes, boot.as_deref(), &*now);
                    if let Ok(record) = &saved {
                        teller.tell(record);
                    }
                    saved
                })
                .await;
            this.update(cx, |this, cx| {
                this.saving = false;
                this.saved(sent, saved, cx);
            })
            .ok();
        })
        .detach();
    }

    /// What came of the save of the first `sent` changes. The minutes that were not saved are tried
    /// again; a goal is not: it goes back to what is kept, and a toast says so.
    fn saved(&mut self, sent: usize, saved: io::Result<Record>, cx: &mut Context<Self>) {
        let sent = self.changes.drain(..sent).collect::<Vec<_>>();
        match saved {
            Ok(mut record) => {
                // Told by the save.
                record.saved.clear();
                self.kept = Some(record);
                self.unsaved = None;
                self.show(cx);
                self.save(cx);
            }
            Err(error) => {
                eprintln!("gamme: the days played are not saved: {error}");
                let why = why(&error);
                let count = sent.len();
                let mut left: Vec<_> = sent
                    .into_iter()
                    .filter(|change| matches!(change, Change::Played { .. }))
                    .collect();
                if left.len() < count {
                    let detail = format!("{}.", run_end::capitalised(why));
                    toast(Toast::failure("The goal was not saved").detail(detail), cx);
                }
                if !left.is_empty() {
                    let said = format!("Your minutes are not saved yet: {why}.");
                    if !self.playing && self.unsaved.is_none() {
                        let detail = format!("{}.", run_end::capitalised(why));
                        let failure = Toast::failure("Your minutes are not saved yet");
                        toast(failure.detail(detail), cx);
                    }
                    self.unsaved = Some(said.into());
                }
                left.append(&mut self.changes);
                self.changes = left;
                self.show(cx);
            }
        }
    }
}

#[cfg(test)]
pub mod testing {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use super::{Clock, Day, Moment};

    /// A clock the test moves, and the time zone it is in.
    #[derive(Clone)]
    pub struct FakeClock {
        now: Arc<Mutex<Moment>>,
        /// How many times the computer started again.
        starts: u32,
        /// Hours ahead of UTC.
        ahead: Rc<Cell<i64>>,
    }

    impl FakeClock {
        /// 2026-03-02, a Monday, at `hour` UTC.
        pub fn at(hour: i64) -> Self {
            let day = Day::parse("2026-03-02").unwrap().0;
            let now = Moment {
                now: Instant::now(),
                at: (day * 24 + hour) * 3_600_000,
                up: 7_200_000,
            };
            Self {
                now: Arc::new(Mutex::new(now)),
                starts: 0,
                ahead: Rc::default(),
            }
        }

        /// The clock once the computer has started again, right after.
        pub fn started_again(&self) -> Self {
            let now = Moment {
                up: 0,
                ..*self.now.lock().unwrap()
            };
            Self {
                now: Arc::new(Mutex::new(now)),
                starts: self.starts + 1,
                ahead: self.ahead.clone(),
            }
        }

        pub fn clock(&self) -> Clock {
            let (now, ahead) = (self.now.clone(), self.ahead.clone());
            Clock {
                now: Arc::new(move || *now.lock().unwrap()),
                day_of: Box::new(move |at| Day::of(at.div_euclid(1_000), ahead.get() * 3_600)),
                boot: Some(format!("start {}", self.starts).into()),
            }
        }

        /// Time goes by.
        pub fn pass(&self, seconds: u64) {
            let mut now = self.now.lock().unwrap();
            now.now += Duration::from_secs(seconds);
            now.at += seconds as i64 * 1_000;
            now.up += seconds as i64 * 1_000;
        }

        /// The computer's clock is set `hours` later, or earlier: no time goes by.
        pub fn set(&self, hours: i64) {
            self.now.lock().unwrap().at += hours * 3_600_000;
        }

        /// The computer sleeps: only the clocks that count its sleep go on.
        pub fn sleep(&self, hours: i64) {
            let mut now = self.now.lock().unwrap();
            now.at += hours * 3_600_000;
            now.up += hours * 3_600_000;
        }

        /// The computer's clock is set `seconds` earlier.
        pub fn set_back(&self, seconds: i64) {
            self.now.lock().unwrap().at -= seconds * 1_000;
        }

        pub fn travel(&self, ahead: i64) {
            self.ahead.set(ahead);
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::time::{Duration, Instant};
    use std::{fs, io};

    use gpui_design_system::ToastStack;
    use gpui_kit::{App, AppContext as _, Entity, TestAppContext};
    use serde_json::{Value, json};

    use super::testing::FakeClock;
    use super::{Change, Daily, Day, FILE, Look, Moment, Played, Record, ahead, load, up};
    use crate::events::testing::Heard;
    use crate::last_writes::testing::{after_gpui, run_then_quit};
    use crate::progress::Store;
    use crate::week::DayMark::{self, Open, Played as Ticked, Today};

    /// Makes `changes`, at `now` by every clock.
    fn change(store: &Store, changes: &[Change], now: impl Fn() -> i64) -> std::io::Result<Record> {
        super::change(store, changes, None, || Moment {
            now: Instant::now(),
            at: now(),
            up: now(),
        })
    }

    fn day(date: &str) -> Day {
        Day::parse(date).unwrap()
    }

    /// Days up to today, the last, by the minutes played on each.
    fn days(minutes: &[u64]) -> (Record, Day) {
        let today = day("2026-03-31");
        let mut record = Record {
            goal: 10,
            ..Record::default()
        };
        for (before, minutes) in minutes.iter().rev().enumerate() {
            if *minutes > 0 {
                let played = Played {
                    ms: minutes * 60_000,
                    goal: 10,
                    ..Played::default()
                };
                record.days.insert(today.before(before as i64), played);
            }
        }
        (record, today)
    }

    fn streak(minutes: &[u64]) -> usize {
        let (record, today) = days(minutes);
        record.streak(today)
    }

    fn week(record: &Record, today: Day) -> [DayMark; 7] {
        Look::of(record, today, true).week.map(|day| day.mark)
    }

    fn words(minutes: &[u64]) -> String {
        let (record, today) = days(minutes);
        Look::of(&record, today, true).words
    }

    #[test]
    fn a_day_is_named_by_its_date() {
        assert_eq!(day("1970-01-01").0, 0);
        assert_eq!(day("2000-03-01").0, 11_017);
        assert_eq!(day("2026-03-02").name(), "Mon");
        for days in (-200_000..200_000).step_by(37) {
            assert_eq!(Day::parse(&Day(days).date()), Some(Day(days)));
        }
        for date in [
            "2026-02-29",
            "2026-13-01",
            "2026-1-1",
            "2026-01-01-1",
            "2026-01-9223372036854775807",
            "x",
        ] {
            assert_eq!(Day::parse(date), None, "{date}");
        }
    }

    #[test]
    fn a_day_ends_at_four_in_the_morning() {
        let midnight = day("2026-03-03").0 * 86_400;
        let of = |hour: i64, minute: i64| Day::of(midnight + hour * 3_600 + minute * 60, 0).date();
        assert_eq!(of(-1, 0), "2026-03-02");
        assert_eq!(of(1, 30), "2026-03-02", "past midnight");
        assert_eq!(of(3, 59), "2026-03-02");
        assert_eq!(of(4, 0), "2026-03-03");
        // Local time: 3:00 UTC is 5:00 two hours ahead.
        assert_eq!(Day::of(midnight + 3 * 3_600, 7_200).date(), "2026-03-03");
    }

    #[test]
    fn the_time_zone_is_the_computer_s() {
        const ASKED: &str = "GAMME_TEST_AHEAD";
        // In January, then in July.
        let found = [1_768_000_000, 1_784_000_000].map(ahead);
        if let Ok(expected) = std::env::var(ASKED) {
            assert_eq!(format!("{found:?}"), expected);
            return;
        }
        // A zone is a process's: this test again, in one of each.
        for (zone, expected) in [
            ("UTC0", "[0, 0]"),
            ("EAST-9", "[32400, 32400]"),
            ("WEST5", "[-18000, -18000]"),
            ("WIN-1SUM,M3.5.0,M10.5.0/3", "[3600, 7200]"),
        ] {
            let test = "daily::tests::the_time_zone_is_the_computer_s";
            let again = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", test])
                .env("TZ", zone)
                .env(ASKED, expected)
                .output()
                .unwrap();
            let said = String::from_utf8_lossy(&again.stdout);
            assert!(said.contains("1 passed"), "{zone}: {said}");
        }
    }

    #[test]
    fn one_day_off_keeps_the_streak() {
        assert_eq!(streak(&[10, 10, 10, 0]), 3, "today is not over");
        assert_eq!(streak(&[10, 10, 0, 10]), 3);
        assert_eq!(streak(&[10, 0, 10, 0, 10]), 3);
        assert_eq!(streak(&[10, 10, 0, 0]), 2, "yesterday off, today not over");
    }

    #[test]
    fn two_days_off_in_a_row_start_a_new_streak_and_the_best_stays() {
        assert_eq!(streak(&[10, 10, 10, 0, 0, 10]), 1);
        assert_eq!(streak(&[10, 10, 10, 0, 0, 0]), 0);
        let (record, today) = days(&[10, 10, 10, 0, 0, 10]);
        assert_eq!((record.streak(today), record.best()), (1, 3));
    }

    #[test]
    fn a_day_counts_from_one_minute_goal_reached_or_not() {
        let (mut record, today) = days(&[10, 1, 10]);
        assert_eq!(record.streak(today), 3);
        // Today is a Tuesday.
        assert_eq!(week(&record, today)[..2], [Ticked, Ticked]);
        let yesterday = record.days.get_mut(&today.before(1)).unwrap();
        yesterday.ms = 59_999;
        assert_eq!(record.streak(today), 2, "a day off");
        assert_eq!(week(&record, today)[..2], [Open, Ticked]);
        assert_eq!(Record::default().streak(today), 0);
    }

    #[test]
    fn a_day_after_today_waits_for_its_date() {
        let (record, today) = days(&[10, 10, 10]);
        assert_eq!(record.streak(today.before(1)), 2);
        assert_eq!(record.streak(today.before(30)), 0);
        assert_eq!(record.best(), 3);
    }

    #[test]
    fn the_card_never_blames() {
        assert_eq!(words(&[0]), "Your first day. Play when you like.");
        assert_eq!(words(&[10, 0]), "You played yesterday.");
        assert_eq!(words(&[10, 10, 0]), "You played 2 days in a row.");
        assert_eq!(words(&[10, 0, 10, 0]), "You played yesterday.");
        assert_eq!(words(&[9]), "1 minute to go.");
        assert_eq!(words(&[10, 9]), "You played on 1 day this week.");
        assert_eq!(words(&[14]), "See you tomorrow.");
        let row = "You played 2 days in a row. See you tomorrow.";
        assert_eq!(words(&[10, 14]), row);
        let rest = "Yesterday was a rest day. Your 2 days stay.";
        assert_eq!(words(&[10, 10, 0, 0]), rest);
        let one = "Yesterday was a rest day. Your 1 day stays.";
        assert_eq!(words(&[10, 0, 0]), one);
        let back = "Good to see you. Your best was 2 days: a new start today.";
        assert_eq!(words(&[10, 10, 0, 0, 0]), back);
        let once = "Good to see you. Play when you like.";
        assert_eq!(words(&[10, 0, 0, 0]), once);
    }

    #[test]
    fn the_card_says_what_is_left_then_what_was_done() {
        let said = |minutes: &[u64]| {
            let (record, today) = days(minutes);
            Look::of(&record, today, true).today
        };
        assert_eq!(said(&[10, 0]), "10 minutes for today");
        assert_eq!(said(&[10, 6]), "6 of 10 minutes today");
        assert_eq!(said(&[10, 12]), "Done for today: 12 minutes");
    }

    #[test]
    fn with_no_keyboard_the_card_says_what_counts_the_minutes() {
        let said = |minutes: &[u64]| {
            let (record, today) = days(minutes);
            Look::of(&record, today, false).words
        };
        let plug_in = "Connect your piano: its keys count the minutes.";
        assert_eq!(said(&[0]), plug_in);
        assert_eq!(said(&[10, 6]), plug_in);
        assert_eq!(said(&[10, 0]), plug_in);
        let done = "You played 2 days in a row. See you tomorrow.";
        assert_eq!(said(&[10, 10]), done);
    }

    #[test]
    fn the_week_goes_from_monday_to_sunday_and_marks_no_miss() {
        // A Tuesday, its goal half reached; Monday off, Sunday of the week before.
        let (record, today) = days(&[10, 0, 5]);
        let look = Look::of(&record, today, true);
        let names = look.week.map(|day| day.name);
        assert_eq!(names, ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]);
        let marks = [Open, Today, Open, Open, Open, Open, Open];
        assert_eq!(week(&record, today), marks);
        // The Sunday after: the days to come are none.
        let sunday = Day(today.0 + 5);
        let marks = [Open, Ticked, Open, Open, Open, Open, Today];
        assert_eq!(week(&record, sunday), marks);
    }

    #[test]
    fn a_goal_changed_leaves_the_days_before_as_they_were() {
        let (mut record, today) = days(&[10, 10]);
        let goal = Change::Goal {
            minutes: 20,
            day: today,
            asked: 0,
        };
        record.make(&goal, 0, 0, 0);
        assert_eq!(week(&record, today)[..2], [Ticked, Today]);
        let look = Look::of(&record, today, true);
        assert_eq!(look.today, "10 of 20 minutes today");
        assert_eq!(record.streak(today), 2);
    }

    /// The days of a window, on a folder and a clock of the test's.
    struct Window {
        daily: Entity<Daily>,
        keyboard: Rc<Cell<bool>>,
    }

    fn state() -> (tempfile::TempDir, Store) {
        let home = tempfile::tempdir().unwrap();
        let store = Store::at(home.path());
        (home, store)
    }

    fn file(store: &Store) -> PathBuf {
        store.folder().join(FILE)
    }

    fn read(store: &Store) -> Value {
        serde_json::from_slice(&fs::read(file(store)).unwrap()).unwrap()
    }

    fn open(store: &Store, clock: &FakeClock, cx: &mut TestAppContext) -> Window {
        let keyboard = Rc::new(Cell::new(true));
        let (heard, store, clock) = (keyboard.clone(), store.clone(), clock.clock());
        let daily = cx.new(|cx| Daily::new(Some(store), clock, move || heard.get(), cx));
        cx.run_until_parked();
        Window { daily, keyboard }
    }

    impl Window {
        fn goal(&self, minutes: u32, cx: &mut TestAppContext) {
            self.daily
                .update(cx, |daily, cx| daily.set_goal(minutes, cx));
            cx.run_until_parked();
        }

        /// A key every `every` seconds, for as long as `seconds`, from now.
        fn play(&self, clock: &FakeClock, seconds: u64, every: u64, cx: &mut TestAppContext) {
            for _ in 0..seconds / every {
                self.key(cx);
                clock.pass(every);
            }
        }

        fn key(&self, cx: &mut TestAppContext) {
            self.daily.update(cx, |daily, _| daily.key());
        }

        /// The second goes by after which the time is looked at.
        fn look_again(&self, cx: &mut TestAppContext) {
            cx.executor().advance_clock(super::LOOK_EVERY);
            cx.run_until_parked();
        }

        fn leave(&self, cx: &mut TestAppContext) {
            self.daily.update(cx, |daily, cx| daily.leave(cx));
            cx.run_until_parked();
        }

        fn look(&self, cx: &mut TestAppContext) -> Look {
            self.daily.read_with(cx, |daily, _| daily.look().unwrap())
        }

        fn today(&self, cx: &mut TestAppContext) -> Day {
            self.daily.read_with(cx, |daily, _| daily.clock.today())
        }

        fn streak(&self, cx: &mut TestAppContext) -> usize {
            self.daily
                .read_with(cx, |daily, _| daily.shown.streak(daily.clock.today()))
        }
    }

    /// The seconds kept of each day.
    fn kept(store: &Store) -> Vec<(String, u64)> {
        let days = load(store).days.into_iter();
        days.map(|(day, played)| (day.date(), played.ms / 1_000))
            .collect()
    }

    fn on(date: &str, seconds: u64) -> (String, u64) {
        (date.to_owned(), seconds)
    }

    #[gpui_kit::test]
    fn a_key_keeps_the_time_going_for_thirty_seconds(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(10, cx);
        // A piece left open.
        clock.pass(600);
        // One key, then a wait of the ladder, shorter than it keeps going.
        window.key(cx);
        clock.pass(29);
        window.key(cx);
        // Then nothing: 30 s more, and no more.
        clock.pass(600);
        window.leave(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 59)]);
        // Another key, long after, starts again from nothing.
        window.key(cx);
        clock.pass(10);
        window.leave(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 69)]);
    }

    #[gpui_kit::test]
    fn the_goal_is_announced_once_whatever_the_windows_and_the_goals(cx: &mut TestAppContext) {
        let heard = Heard::new();
        cx.update(|cx| cx.set_global(heard.events.clone()));
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(5, cx);
        window.play(&clock, 240, 10, cx);
        window.leave(cx);
        assert_eq!(read(&store)["days"]["2026-03-02"]["ms"], 240_000);
        window.play(&clock, 120, 10, cx);
        window.leave(cx);
        // Played on, then a greater goal, reached the same day.
        window.play(&clock, 120, 10, cx);
        window.leave(cx);
        window.goal(10, cx);
        window.play(&clock, 300, 10, cx);
        window.leave(cx);
        // Another window, which knew nothing of it.
        let other = open(&store, &clock, cx);
        other.play(&clock, 60, 10, cx);
        other.leave(cx);
        let told = heard.finish();
        assert_eq!(told.len(), 1, "{told:?}");
        let (name, data) = &told[0];
        assert_eq!((*name, &data["minutes"]), ("GoalReached", &json!(6)));
        assert_eq!(
            (&data["goal"], &data["at"]),
            (&json!(5), &json!("2026-03-02T18:05:00Z"))
        );
    }

    #[gpui_kit::test]
    fn the_goal_reached_by_a_save_the_app_quits_during_is_announced(cx: &mut TestAppContext) {
        let heard = Heard::new();
        cx.update(|cx| cx.set_global(heard.events.clone()));
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(5, cx);
        window.play(&clock, 300, 10, cx);
        window.daily.update(cx, |daily, cx| daily.leave(cx));
        // Saved, and the window has not heard of it yet.
        while kept(&store) != [on("2026-03-02", 300)] {
            assert!(cx.executor().tick(), "nothing is saved");
        }
        assert!(window.daily.read_with(cx, |daily, _| daily.saving));
        quit(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 300)]);
        assert_eq!(heard.names(), ["GoalReached"]);
    }

    /// When the goal of the first day kept was reached, in seconds after 18:00 on 2026-03-02.
    fn reached(store: &Store, clock: &FakeClock) -> Option<i64> {
        let kept = super::Kept::read(store, &clock.clock());
        let at = i64::try_from(kept.days[0].reached_at?).unwrap();
        let from = (day("2026-03-02").0 * 24 + 18) * 3_600_000;
        assert_eq!((at - from) % 1_000, 0);
        Some((at - from) / 1_000)
    }

    #[gpui_kit::test]
    fn the_moment_the_goal_is_reached_is_kept_with_its_day(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(5, cx);
        window.play(&clock, 240, 10, cx);
        window.leave(cx);
        assert_eq!(reached(&store, &clock), None, "a minute is left");
        // An hour later, the minute left and twenty seconds more, saved at once.
        clock.pass(3_600 - 240);
        window.play(&clock, 80, 10, cx);
        window.leave(cx);
        assert_eq!(reached(&store, &clock), Some(3_600 + 60));
        // It does not move with what is played next.
        window.play(&clock, 60, 10, cx);
        window.leave(cx);
        assert_eq!(reached(&store, &clock), Some(3_600 + 60));
    }

    #[gpui_kit::test]
    fn the_moment_the_goal_is_reached_is_of_the_computer_s_clock_as_it_is(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(5, cx);
        window.play(&clock, 60, 10, cx);
        window.leave(cx);
        // It was two hours late.
        clock.set(2);
        window.play(&clock, 240, 10, cx);
        window.leave(cx);
        assert_eq!(reached(&store, &clock), Some(2 * 3_600 + 300));
    }

    #[gpui_kit::test]
    fn another_goal_the_same_day_has_a_moment_of_its_own(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(5, cx);
        window.play(&clock, 360, 10, cx);
        window.leave(cx);
        assert_eq!(reached(&store, &clock), Some(300));
        window.goal(10, cx);
        assert_eq!(reached(&store, &clock), None, "not that one");
        window.goal(5, cx);
        assert_eq!(reached(&store, &clock), Some(300));
        // Lowered to what was played already, it is reached there and then.
        window.goal(20, cx);
        clock.pass(40);
        window.goal(6, cx);
        assert_eq!(reached(&store, &clock), Some(400));
    }

    #[test]
    fn a_goal_reached_by_minutes_saved_late_has_no_moment() {
        let (_home, store) = state();
        let minute = 60_000;
        let today = day("2026-03-02");
        let from = (today.0 * 24 + 18) * 60 * minute;
        let played = |minutes: std::ops::Range<i64>| Change::Played {
            day: today,
            from: from + minutes.start * minute,
            to: from + minutes.end * minute,
            goal: 5,
        };
        let now = || from + 60 * minute;
        change(&store, &[played(20..24)], now).unwrap();
        let record = change(&store, &[played(0..2)], now).unwrap();
        assert!(record.days[&today].reached());
        assert_eq!(record.days[&today].reached_at(), None);
        // Nor does it get one from a goal set higher, then back.
        let goal = |minutes| Change::Goal {
            minutes,
            day: today,
            asked: now(),
        };
        let record = change(&store, &[goal(5)], now).unwrap();
        assert_eq!(record.days[&today].reached_at(), None);
        change(&store, &[goal(20)], now).unwrap();
        let record = change(&store, &[goal(5)], now).unwrap();
        assert!(record.days[&today].reached());
        assert_eq!(
            record.days[&today].reached_at(),
            None,
            "it was reached before"
        );
    }

    #[test]
    fn a_day_of_before_the_moments_keeps_all_it_had_and_is_given_none() {
        let (_home, store) = state();
        fs::create_dir_all(store.folder()).unwrap();
        let first = json!({"ms": 600_000, "goal": 10});
        let other = json!({"ms": 600_000, "goal": 10, "reached": 5, "x": 1});
        let before = json!({
            "version": 1, "goal": 10, "refused": false, "recent": [],
            "days": {"2026-03-01": first, "2026-03-02": other},
        });
        fs::write(file(&store), before.to_string()).unwrap();
        let today = day("2026-03-02");
        let now = (today.0 * 24 + 18) * 3_600_000;
        let played = Change::Played {
            day: today,
            from: now - 60_000,
            to: now,
            goal: 10,
        };
        let record = change(&store, &[played], || now).unwrap();
        for day in [today, today.before(1)] {
            assert!(record.days[&day].reached());
            assert_eq!(record.days[&day].reached_at(), None, "no moment is made up");
        }
        let days = &read(&store)["days"];
        assert_eq!(days["2026-03-01"], first);
        let wanted = json!({"ms": 660_000, "goal": 10, "reached": 5, "x": 1});
        assert_eq!(days["2026-03-02"], wanted);
    }

    #[gpui_kit::test]
    fn nothing_is_counted_and_nothing_kept_without_a_goal(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        assert_eq!(window.daily.read_with(cx, |daily, _| daily.goal()), 0);
        window.play(&clock, 300, 10, cx);
        window.leave(cx);
        assert!(!file(&store).exists());
        assert!(window.daily.read_with(cx, |daily, _| daily.offers()));
    }

    #[gpui_kit::test]
    fn a_goal_turned_off_hides_the_days_keeps_them_and_is_not_offered(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(10, cx);
        window.play(&clock, 120, 10, cx);
        window.goal(0, cx);
        window.play(&clock, 120, 10, cx);
        window.leave(cx);
        window.daily.read_with(cx, |daily, _| {
            assert!(daily.look().is_none() && daily.today().is_none());
            assert!(!daily.offers());
        });
        assert_eq!(kept(&store), [on("2026-03-02", 120)]);
        window.goal(5, cx);
        assert_eq!(window.look(cx).today, "2 of 5 minutes today");
    }

    #[gpui_kit::test]
    fn an_offer_refused_is_not_made_again(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.daily.update(cx, |daily, cx| daily.refuse(cx));
        cx.run_until_parked();
        let again = open(&store, &clock, cx);
        assert!(!again.daily.read_with(cx, |daily, _| daily.offers()));
        again.goal(10, cx);
        assert_eq!(again.look(cx).words, "Your first day. Play when you like.");
    }

    #[gpui_kit::test]
    fn an_evening_past_midnight_is_one_day_until_four(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(23);
        let window = open(&store, &clock, cx);
        window.goal(10, cx);
        // From 23:00 to 23:02, from 1:02 to 1:04.
        window.play(&clock, 120, 10, cx);
        clock.pass(2 * 3_600);
        window.play(&clock, 120, 10, cx);
        // The last key, at 1:03:50, kept it going up to 1:04:20.
        clock.pass(3_600);
        window.leave(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 2 * 120 + 2 * 20)]);
        // From 3:58 to 4:03, saved once: cut at 4:00.
        clock.pass(114 * 60);
        assert_eq!(window.today(cx).date(), "2026-03-02");
        window.play(&clock, 300, 10, cx);
        window.leave(cx);
        assert_eq!(
            kept(&store),
            [on("2026-03-02", 280 + 120), on("2026-03-03", 180)]
        );
        assert_eq!(window.look(cx).today, "3 of 10 minutes today");
        assert_eq!(window.streak(cx), 2);
    }

    #[gpui_kit::test]
    fn another_time_zone_moves_no_day_already_played(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(10, cx);
        window.play(&clock, 120, 10, cx);
        window.leave(cx);
        // Nine hours ahead, it is tomorrow, past 3:00 then past 4:00.
        clock.travel(9);
        assert_eq!(window.today(cx), day("2026-03-02"));
        clock.pass(3_600);
        assert_eq!(window.today(cx), day("2026-03-03"));
        window.play(&clock, 120, 10, cx);
        window.leave(cx);
        let both = [on("2026-03-02", 120), on("2026-03-03", 120)];
        assert_eq!(kept(&store), both);
        assert_eq!(window.streak(cx), 2);
        // Back: it is the day before again, and what is ahead waits.
        clock.travel(0);
        assert_eq!(window.look(cx).today, "2 of 10 minutes today");
        assert_eq!(window.streak(cx), 1);
        clock.pass(24 * 3_600);
        assert_eq!(window.streak(cx), 2);
    }

    #[gpui_kit::test]
    fn the_computer_s_clock_set_again_adds_and_loses_nothing(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(10, cx);
        // Set a day later in the middle of the playing: the time is the time played, on the day it
        // began, then on the new one.
        window.play(&clock, 60, 10, cx);
        clock.set(24);
        window.play(&clock, 20, 10, cx);
        window.look_again(cx);
        window.play(&clock, 60, 10, cx);
        window.leave(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 80), on("2026-03-03", 60)]);
        clock.pass(60);
        // Set right: the day goes on, though times to come were counted.
        clock.set(-24);
        window.play(&clock, 120, 10, cx);
        window.leave(cx);
        assert_eq!(kept(&store)[0], on("2026-03-02", 200));
        assert_eq!(window.streak(cx), 1);
        // Two hours back, then the same hours again.
        clock.set(-2);
        window.play(&clock, 60, 10, cx);
        window.leave(cx);
        clock.pass(2 * 3_600 - 120);
        window.play(&clock, 60, 10, cx);
        window.leave(cx);
        assert_eq!(kept(&store)[0], on("2026-03-02", 320));
    }

    #[gpui_kit::test]
    fn the_clock_set_back_a_few_seconds_loses_none_of_what_is_played(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(10, cx);
        // In the middle of the playing, saved as it goes.
        window.play(&clock, 60, 10, cx);
        window.look_again(cx);
        clock.set_back(5);
        window.play(&clock, 60, 10, cx);
        window.look_again(cx);
        window.play(&clock, 60, 10, cx);
        window.leave(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 180)]);
        // Between two pieces.
        clock.set_back(5);
        window.play(&clock, 60, 10, cx);
        window.leave(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 240)]);
    }

    #[gpui_kit::test]
    fn keys_two_windows_hear_count_once_though_the_clock_is_set_back(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let one = open(&store, &clock, cx);
        one.goal(10, cx);
        let other = open(&store, &clock, cx);
        for _ in 0..6 {
            one.key(cx);
            other.key(cx);
            clock.pass(10);
        }
        one.leave(cx);
        clock.set_back(5);
        other.leave(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 60)]);
    }

    #[gpui_kit::test]
    fn the_computer_started_again_loses_and_doubles_nothing(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(10, cx);
        window.play(&clock, 60, 10, cx);
        window.leave(cx);
        // Its clock is an hour behind when it starts.
        let clock = clock.started_again();
        clock.set(-1);
        let one = open(&store, &clock, cx);
        let other = open(&store, &clock, cx);
        for _ in 0..6 {
            one.key(cx);
            other.key(cx);
            clock.pass(10);
        }
        one.leave(cx);
        clock.set(1);
        other.leave(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 120)]);
    }

    #[gpui_kit::test]
    fn keys_counted_by_an_older_gamme_are_not_counted_again(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let start = day("2026-03-02").0 * 86_400_000 + 18 * 3_600_000;
        fs::create_dir_all(store.folder()).unwrap();
        // It said nothing of when the computer started.
        let older = json!({
            "version": 1, "goal": 10, "refused": false,
            "recent": [[start, start + 60_000]],
            "days": {"2026-03-02": {"ms": 60_000, "goal": 10}},
        });
        fs::write(file(&store), older.to_string()).unwrap();
        let window = open(&store, &clock, cx);
        window.play(&clock, 80, 10, cx);
        window.leave(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 80)]);
    }

    /// What a Gamme that knows no `start` does of a time it heard, told by the computer's clock.
    fn an_older_gamme_counts(store: &Store, from: i64, to: i64) {
        let mut file = read(store);
        file["recent"]
            .as_array_mut()
            .unwrap()
            .push(json!([from, to]));
        let ms = &mut file["days"]["2026-03-02"]["ms"];
        *ms = (ms.as_i64().unwrap_or(0) + to - from).into();
        fs::write(self::file(store), file.to_string()).unwrap();
    }

    #[gpui_kit::test]
    fn keys_an_older_gamme_counted_since_the_start_count_once(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(10, cx);
        window.play(&clock, 60, 10, cx);
        window.leave(cx);
        // It saves first once the computer has started again.
        let clock = clock.started_again();
        let window = open(&store, &clock, cx);
        clock.pass(60);
        let from = (clock.clock().now)().at;
        window.play(&clock, 60, 10, cx);
        an_older_gamme_counts(&store, from, from + 60_000);
        window.leave(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 120)]);
    }

    #[gpui_kit::test]
    fn the_clock_set_back_before_the_computer_starts_again_loses_nothing(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(10, cx);
        // From 18:00:00 to 18:01:00.
        window.play(&clock, 60, 10, cx);
        window.leave(cx);
        clock.set_back(90);
        // It starts at 17:59:30.
        let clock = clock.started_again();
        let window = open(&store, &clock, cx);
        clock.pass(75);
        window.look_again(cx);
        // From 18:00:45 to 18:01:00 again, saved as it goes.
        window.play(&clock, 15, 5, cx);
        window.look_again(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 75)]);
    }

    #[gpui_kit::test]
    fn keys_two_windows_hear_count_once_though_the_computer_sleeps(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let one = open(&store, &clock, cx);
        one.goal(10, cx);
        let other = open(&store, &clock, cx);
        // One saves at 0, 15 and 30 s, the other at 8 and 23.
        clock.pass(8);
        one.look_again(cx);
        let both_play = |seconds: u64, cx: &mut TestAppContext| {
            one.key(cx);
            other.key(cx);
            clock.pass(seconds);
        };
        both_play(7, cx);
        one.look_again(cx);
        both_play(2, cx);
        clock.sleep(1);
        one.look_again(cx);
        both_play(6, cx);
        one.look_again(cx);
        both_play(7, cx);
        one.look_again(cx);
        one.leave(cx);
        other.leave(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 22)]);
    }

    #[test]
    fn the_start_of_the_computer_is_kept_with_what_is_not_known_of_it() {
        let (_home, store) = state();
        fs::create_dir_all(store.folder()).unwrap();
        let now = Moment {
            now: Instant::now(),
            at: 9_000,
            up: 1_000,
        };
        let refuse = |boot| super::change(&store, &[Change::Refuse], Some(boot), || now);
        let start = json!({"boot": "one", "at": 7_000, "until": 7_500, "by": "x"});
        let known = json!({"version": 1, "start": start});
        fs::write(file(&store), known.to_string()).unwrap();
        refuse("one").unwrap();
        assert_eq!(read(&store)["start"], known["start"]);
        refuse("two").unwrap();
        let again = json!({"boot": "two", "at": 8_000});
        assert_eq!(read(&store)["start"], again);
        // One that cannot be is put aside with its file, and found again.
        for damaged in [json!("x"), json!({"boot": "two", "at": i64::MAX})] {
            let damaged = json!({"version": 1, "goal": 5, "start": damaged});
            fs::write(file(&store), damaged.to_string()).unwrap();
            refuse("two").unwrap();
            assert_eq!(read(&store)["start"], again);
            assert_eq!(read(&store)["goal"], 5);
        }
        let aside = fs::read_dir(store.folder()).unwrap().filter(|entry| {
            let name = entry.as_ref().unwrap().file_name();
            name.to_string_lossy().contains("unreadable")
        });
        assert_eq!(aside.count(), 2);
    }

    #[test]
    fn a_time_of_a_start_not_known_is_not_of_the_one_kept() {
        let (_home, store) = state();
        let played = |boot: Option<&str>, to: i64| {
            let played = Change::Played {
                day: day("2026-03-02"),
                from: to - 10_000,
                to,
                goal: 10,
            };
            let now = Moment {
                now: Instant::now(),
                at: 1_000_000 + to,
                up: to,
            };
            super::change(&store, &[played], boot, || now).unwrap();
            read(&store)["start"]["until"].clone()
        };
        assert_eq!(played(Some("one"), 20_000), 1_020_000);
        assert_eq!(played(None, 40_000), 1_020_000);
        assert_eq!(played(Some("one"), 60_000), 1_060_000);
    }

    #[test]
    fn the_time_since_the_computer_started_is_the_system_s() {
        let said = fs::read_to_string("/proc/uptime").unwrap();
        let seconds: f64 = said.split(' ').next().unwrap().parse().unwrap();
        let found = up() as f64 / 1_000.;
        assert!(
            (0. ..60.).contains(&(found - seconds + 1.)),
            "{found} {seconds}"
        );
        assert!(super::Clock::local().boot.is_some());
    }

    #[gpui_kit::test]
    fn what_is_played_before_the_computer_sleeps_is_of_that_evening(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(23);
        let window = open(&store, &clock, cx);
        window.goal(10, cx);
        window.play(&clock, 60, 10, cx);
        clock.sleep(9);
        clock.pass(1);
        window.leave(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 61)]);
    }

    #[gpui_kit::test]
    fn two_windows_add_up_and_the_keys_both_hear_count_once(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let one = open(&store, &clock, cx);
        one.goal(10, cx);
        let other = open(&store, &clock, cx);
        // The same keyboard, a piece open in each.
        for _ in 0..12 {
            one.key(cx);
            other.key(cx);
            clock.pass(10);
        }
        one.leave(cx);
        other.leave(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 120)]);
        // One plays, the other changes the goal: neither undoes the other.
        clock.pass(60);
        one.play(&clock, 60, 10, cx);
        other.goal(20, cx);
        one.leave(cx);
        let record = load(&store);
        assert_eq!(record.goal, 20);
        assert_eq!(one.look(cx).today, "3 of 20 minutes today");
        other.leave(cx);
        assert_eq!(other.look(cx).today, "3 of 20 minutes today");
    }

    #[gpui_kit::test]
    fn a_goal_changed_in_another_window_is_seen_while_a_piece_is_open(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let one = open(&store, &clock, cx);
        one.daily.update(cx, |daily, cx| daily.open(cx));
        let other = open(&store, &clock, cx);
        other.goal(10, cx);
        clock.pass(15);
        one.look_again(cx);
        one.play(&clock, 60, 10, cx);
        // Turned off there, what was played before is kept with its goal, and nothing goes on.
        other.goal(0, cx);
        one.look_again(cx);
        clock.pass(20);
        one.leave(cx);
        let days = load(&store).days;
        let played = &days[&day("2026-03-02")];
        assert_eq!((played.ms, played.goal), (60_000, 10));
        // The goal this window still shows can be chosen again.
        one.goal(10, cx);
        other.look_again(cx);
        other.goal(20, cx);
        one.goal(10, cx);
        assert_eq!(load(&store).goal, 10);
    }

    #[gpui_kit::test]
    fn a_goal_saved_as_the_app_quits_leaves_one_chosen_since(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        // Its save has not begun yet when a command, or another window, chooses another.
        window.daily.update(cx, |daily, cx| daily.set_goal(10, cx));
        clock.pass(1);
        super::keep_goal(&store, &clock.clock(), 20).unwrap();
        quit(cx);
        assert_eq!(
            load(&store).goal,
            20,
            "an older goal took the place of a later one"
        );
        // Chosen by a clock since set back, a goal can still be changed.
        clock.set(-3);
        super::keep_goal(&store, &clock.clock(), 15).unwrap();
        assert_eq!(load(&store).goal, 15, "a clock set back holds it");
    }

    #[test]
    fn times_saved_late_or_twice_count_once_each_in_any_order() {
        let (_home, store) = state();
        let today = day("2026-03-02");
        let start = today.0 * 86_400_000 + 18 * 3_600_000;
        let played = |from: i64, to: i64| Change::Played {
            day: today,
            from: start + from * 1_000,
            to: start + to * 1_000,
            goal: 10,
        };
        let now = || start + 3_600_000;
        let mut total = Vec::new();
        for (from, to) in [(600, 1_200), (0, 600), (300, 900), (1_190, 1_210), (0, 600)] {
            change(&store, &[played(from, to)], now).unwrap();
            total.push(kept(&store)[0].1);
        }
        assert_eq!(total, [600, 1_200, 1_200, 1_210, 1_210]);
        assert_eq!(load(&store).recent, [(start, start + 1_210_000)]);
        // A day later, they are forgotten.
        let later = || start + 48 * 3_600_000;
        change(&store, &[played(170_000, 170_010)], later).unwrap();
        assert_eq!(load(&store).recent.len(), 1);
    }

    #[gpui_kit::test]
    fn what_is_played_is_saved_as_it_goes(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(10, cx);
        window.play(&clock, 60, 10, cx);
        cx.executor().advance_clock(super::LOOK_EVERY);
        cx.run_until_parked();
        assert_eq!(kept(&store), [on("2026-03-02", 60)]);
        // And so is what goes with the app.
        window.play(&clock, 10, 10, cx);
        quit(cx);
        assert_eq!(kept(&store), [on("2026-03-02", 70)]);
    }

    fn quit(cx: &mut TestAppContext) {
        // Its bounded wait is a number of steps here: enough for a save.
        cx.executor().set_block_on_ticks(1000..=1000);
        cx.update(|cx| cx.shutdown());
    }

    #[gpui_kit::test]
    fn minutes_not_saved_yet_are_tried_again_as_the_app_quits(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(
            &store.clone().waiting(Duration::from_millis(10)),
            &clock,
            cx,
        );
        window.goal(10, cx);
        window.play(&clock, 60, 10, cx);
        window.look_again(cx);
        // Nothing can be saved, up to a moment after the app began to quit: another Gamme has the folder.
        let other = fs::File::open(store.folder()).unwrap();
        other.lock().unwrap();
        window.play(&clock, 60, 10, cx);
        window.look_again(cx);
        assert!(
            window
                .daily
                .read_with(cx, |daily, _| daily.unsaved().is_some())
        );
        let done = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            other.unlock().unwrap();
        });
        quit(cx);
        done.join().unwrap();
        assert_eq!(kept(&store), [on("2026-03-02", 120)]);
    }

    /// Ten seconds played, saved as the app quits: how many times it was tried. `before` is told of each
    /// try, from 1, before it reads the file.
    fn tries_at_last(store: &Store, before: impl Fn(usize)) -> usize {
        let played = Change::Played {
            day: day("2026-03-02"),
            from: 0,
            to: 10_000,
            goal: 10,
        };
        let tries = Cell::new(0);
        // Far more than the turn of another test may take.
        let last_try = Duration::from_secs(60);
        super::change_at_last(store, &[played], last_try, None, || {
            tries.set(tries.get() + 1);
            before(tries.get());
            Moment {
                now: Instant::now(),
                at: 20_000,
                up: 20_000,
            }
        });
        tries.get()
    }

    #[test]
    fn a_save_the_disk_refuses_once_is_tried_again_at_last() {
        let (_home, store) = state();
        let place = file(&store);
        // It cannot be read at the first try: a folder has its place.
        fs::create_dir_all(&place).unwrap();
        let tries = tries_at_last(&store, |nth| {
            if nth == 2 {
                fs::remove_dir(&place).unwrap();
            }
        });
        assert_eq!(tries, 2);
        assert_eq!(kept(&store), [on("2026-03-02", 10)]);
    }

    #[test]
    fn a_file_that_is_not_ours_to_write_is_tried_once_at_last() {
        for holds in [r#"{"version":2,"goal":10}"#, r#"{"version":"x","goal":10}"#] {
            let (_home, store) = state();
            fs::create_dir_all(store.folder()).unwrap();
            fs::write(file(&store), holds).unwrap();
            assert_eq!(tries_at_last(&store, |_| {}), 1, "{holds}");
            assert_eq!(fs::read_to_string(file(&store)).unwrap(), holds);
        }
    }

    #[gpui_kit::test]
    fn a_save_that_keeps_failing_does_not_hold_up_the_close(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(10, cx);
        window.play(&clock, 60, 10, cx);
        let before = read(&store);
        // The other tests that save wait for this one's turn meanwhile.
        let last_try = Duration::from_millis(100);
        let daily = &window.daily;
        daily.update(cx, |daily, _| daily.last_try = last_try);
        // Another Gamme, stuck, has the folder for good.
        let stuck = fs::File::open(store.folder()).unwrap();
        stuck.lock().unwrap();
        let asked = Instant::now();
        quit(cx);
        let held = asked.elapsed();
        // Here GPUI's wait runs the last try to its end. Far more than it takes: the tests that save
        // take turns.
        assert!(held < Duration::from_secs(60), "held up for {held:?}");
        assert_eq!(read(&store), before);
    }

    #[test]
    fn minutes_played_as_the_app_quits_are_kept_on_a_slow_disk() {
        let (_home, store) = state();
        crate::config::private_folder(store.folder()).unwrap();
        // Another Gamme has the folder for longer than GPUI waits.
        let slow = fs::File::open(store.folder()).unwrap();
        slow.lock().unwrap();
        let (clock, to) = (FakeClock::at(18), store.clone());
        let start = move |cx: &mut App| {
            let daily = cx.new(|cx| Daily::new(Some(to), clock.clock(), || true, cx));
            daily.update(cx, |daily, cx| {
                daily.set_goal(10, cx);
                daily.key();
                clock.pass(10);
            });
            super::share(daily, cx);
            after_gpui(move || slow.unlock().unwrap(), cx);
        };
        run_then_quit(start, Duration::from_secs(60));
        assert_eq!(kept(&store), [on("2026-03-02", 10)], "the minutes are lost");
    }

    /// The event comes after the write, which GPUI no longer waits for.
    #[test]
    fn the_goal_reached_as_the_app_quits_is_announced_on_a_slow_disk() {
        let (_home, store) = state();
        crate::config::private_folder(store.folder()).unwrap();
        let slow = fs::File::open(store.folder()).unwrap();
        slow.lock().unwrap();
        let heard = Heard::new();
        let (clock, to, events) = (FakeClock::at(18), store.clone(), heard.events.clone());
        let start = move |cx: &mut App| {
            cx.set_global(events);
            let daily = cx.new(|cx| Daily::new(Some(to), clock.clock(), || true, cx));
            daily.update(cx, |daily, cx| {
                daily.set_goal(5, cx);
                daily.key();
                for _ in 0..30 {
                    clock.pass(10);
                    daily.key();
                }
            });
            super::share(daily, cx);
            after_gpui(move || slow.unlock().unwrap(), cx);
        };
        run_then_quit(start, Duration::from_secs(60));
        assert_eq!(kept(&store), [on("2026-03-02", 300)]);
        assert_eq!(heard.names(), ["GoalReached"]);
    }

    #[gpui_kit::test]
    fn the_day_and_the_keyboard_are_seen_to_change(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(10, cx);
        let told = Rc::new(Cell::new(0));
        let heard = told.clone();
        cx.update(|cx| {
            cx.observe(&window.daily, move |_, _| heard.set(heard.get() + 1))
                .detach();
        });
        let look = |cx: &mut TestAppContext| {
            cx.executor().advance_clock(super::LOOK_EVERY);
            cx.run_until_parked();
            told.replace(0)
        };
        look(cx);
        assert_eq!(look(cx), 0, "nothing changed: nothing is drawn");
        window.keyboard.set(false);
        assert_eq!(look(cx), 1);
        clock.pass(12 * 3_600);
        assert_eq!(look(cx), 1);
    }

    #[gpui_kit::test]
    fn minutes_not_saved_are_said_kept_and_saved_once_they_can_be(cx: &mut TestAppContext) {
        let (_home, store) = state();
        let clock = FakeClock::at(18);
        let window = open(&store, &clock, cx);
        window.goal(10, cx);
        let before = fs::read(file(&store)).unwrap();
        fs::write(file(&store), r#"{"version":2,"goal":10}"#).unwrap();
        window.daily.update(cx, |daily, cx| daily.open(cx));
        window.play(&clock, 120, 10, cx);
        cx.executor().advance_clock(super::LOOK_EVERY);
        cx.run_until_parked();
        let said = |cx: &mut TestAppContext| {
            window
                .daily
                .read_with(cx, |daily, _| daily.unsaved().map(ToString::to_string))
        };
        let newer = "Your minutes are not saved yet: update Gamme.";
        assert_eq!(said(cx).as_deref(), Some(newer));
        assert_eq!(
            window.look(cx).today,
            "2 of 10 minutes today",
            "still shown"
        );
        assert_eq!(read(&store), json!({"version": 2, "goal": 10}));

        fs::write(file(&store), before).unwrap();
        clock.pass(60);
        cx.executor().advance_clock(super::LOOK_EVERY);
        cx.run_until_parked();
        assert_eq!(said(cx), None);
        assert_eq!(kept(&store)[0].1, 120 + 20);
    }

    #[gpui_kit::test]
    fn a_goal_not_saved_is_said_and_is_what_it_was(cx: &mut TestAppContext) {
        let home = tempfile::tempdir().unwrap();
        // The folder's place is a file's: nothing can be written.
        let place = home.path().join("not-a-folder");
        fs::write(&place, "").unwrap();
        let store = Store::at(&place);
        let toasts = cx.new(ToastStack::new);
        let window = open(&store, &FakeClock::at(18), cx);
        window.goal(10, cx);
        assert_eq!(window.daily.read_with(cx, |daily, _| daily.goal()), 0);
        let said = toasts.read_with(cx, |toasts, _| {
            let toast = toasts.toasts().next().expect("a toast");
            format!("{}: {:?}", toast.title(), toast.second_line())
        });
        assert!(said.starts_with("The goal was not saved"), "{said}");
        assert!(said.contains("Check your disk."), "{said}");
    }

    #[test]
    fn a_file_of_an_older_or_a_newer_gamme_is_not_lost() {
        let (_home, store) = state();
        let today = day("2026-03-02");
        let goal = Change::Goal {
            minutes: 15,
            day: today,
            asked: 0,
        };
        change(&store, std::slice::from_ref(&goal), || 0).unwrap();
        // An older one: what it did not write has its default.
        let older = json!({"version": 1, "goal": 5, "days": {"2026-03-01": {"ms": 90_000}}});
        fs::write(file(&store), older.to_string()).unwrap();
        change(&store, &[Change::Refuse], || 0).unwrap();
        assert_eq!(read(&store)["days"]["2026-03-01"]["ms"], 90_000);
        assert_eq!(read(&store)["goal"], 5);
        // What the same format does not know here is written back.
        let more = json!({
            "version": 1, "theme": "x",
            "days": {"2026-03-01": {"ms": 90_000, "pieces": 3}},
        });
        fs::write(file(&store), more.to_string()).unwrap();
        change(&store, std::slice::from_ref(&goal), || 0).unwrap();
        assert_eq!(read(&store)["theme"], "x");
        assert_eq!(read(&store)["days"]["2026-03-01"]["pieces"], 3);
        // A newer format is shown, and left as it is.
        let newer = json!({"version": 2, "goal": 20}).to_string();
        fs::write(file(&store), &newer).unwrap();
        assert_eq!(load(&store).goal, 20);
        let refused = change(&store, &[goal], || 0).unwrap_err();
        assert_eq!(refused.kind(), io::ErrorKind::Unsupported);
        assert_eq!(fs::read_to_string(file(&store)).unwrap(), newer);
    }

    #[test]
    fn what_cannot_be_read_is_put_aside_and_the_rest_stays() {
        let (_home, store) = state();
        fs::create_dir_all(store.folder()).unwrap();
        let damaged = r#"{"version":1,"goal":"ten","days":{"2026-03-01":{"ms":90000},"x":1}}"#;
        fs::write(file(&store), damaged).unwrap();
        change(&store, &[Change::Refuse], || 0).unwrap();
        assert_eq!(kept(&store), [on("2026-03-01", 90)]);
        let aside = fs::read_dir(store.folder()).unwrap().filter_map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            name.contains("unreadable")
                .then(|| fs::read_to_string(entry.path()).unwrap())
        });
        assert_eq!(aside.collect::<Vec<_>>(), [damaged]);
    }
}
