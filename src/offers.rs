//! The exercises prepared for the player (`exercises.rs`) as the window knows them: one state for it,
//! read off the main thread as it opens, then looked at every [`EVERY`], as the settings are
//! (`settings_watch.rs`). One that a command prepares is there without a restart.
//!
//! What the player does of one is shown at once, then written, one thing after the other. **It wins over
//! a look**: a look made while something is still to be written is forgotten, and the next one finds it in
//! the file. What could not be written is said, and the window shows what is in the file again.
//!
//! What is still to be written as Gamme quits is waited for with all the rest (`last_writes.rs`), within
//! its one bound.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use gpui_design_system::{Toast, toast};
use gpui_kit::*;

use crate::events::{self, Events, What};
use crate::exercises::{self, Change, Exercise, Kept, Made};
use crate::last_writes;
use crate::settings_watch::{EVERY, Version, look};

/// What the player did, still to be written, in order. One write at a time takes all there is.
#[derive(Default)]
struct ToWrite {
    done: Mutex<Vec<(String, Change)>>,
    turn: Mutex<()>,
}

fn held<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ToWrite {
    fn push(&self, id: &str, change: Change) {
        held(&self.done).push((id.to_owned(), change));
    }

    /// Writes what is left once the write under way ended. It may wait: never on the main thread. `tell` is
    /// given what changed something, whoever asked for it, before the next write: it must not wait.
    fn write(&self, folder: &Path, tell: impl FnMut(Made)) -> io::Result<()> {
        let _turn = held(&self.turn);
        let done = std::mem::take(&mut *held(&self.done));
        if !done.is_empty() {
            exercises::mark(folder, &done)?.into_iter().for_each(tell);
        }
        Ok(())
    }
}

/// Announces what was made of an exercise, now that it is on the disk (`docs/events.md`).
fn announce(events: &Events, made: Made) {
    let Made {
        exercise,
        piece,
        change,
    } = made;
    // A file edited by hand may have anything there.
    if !events::is_id(&exercise) {
        return;
    }
    let (at, what) = match change {
        Change::Started(at) => (at, What::ExerciseStarted { exercise }),
        Change::Finished(at) => (at, What::ExerciseFinished { exercise }),
        Change::PutAside(at) => (at, What::ExercisePutAside { exercise }),
        Change::Offered => (exercises::now(), What::ExercisePutBack { exercise }),
        Change::PlayedIn(_) | Change::Hidden => return,
    };
    events.of_an_exercise(at, piece, what);
}

pub struct Offers {
    /// Where they are kept; none without a home folder.
    folder: Option<PathBuf>,
    kept: Vec<Exercise>,
    /// Whether the file was looked at once.
    loaded: bool,
    /// The file last taken.
    seen: Option<Version>,
    to_write: Arc<ToWrite>,
    /// How many writes did not end yet.
    writing: usize,
    /// How many things he did since the start.
    done: u64,
    /// How many times they became others.
    changes: usize,
    _look: Task<()>,
}

struct Shared(Entity<Offers>);

impl Global for Shared {}

/// The window's, for its pages.
pub fn share(offers: Entity<Offers>, cx: &mut App) {
    cx.set_global(Shared(offers));
}

pub fn current(cx: &App) -> Option<Entity<Offers>> {
    cx.try_global::<Shared>().map(|shared| shared.0.clone())
}

impl Offers {
    pub fn new(folder: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let looks = cx.spawn(async move |this, cx| {
            loop {
                let asked = this.update(cx, |this, _| {
                    let folder = this.folder.clone().filter(|_| this.writing == 0);
                    (folder, this.seen, this.done)
                });
                let Ok((folder, seen, done)) = asked else {
                    break;
                };
                if let Some(folder) = folder {
                    let found = cx
                        .background_executor()
                        .spawn(async move {
                            look(&exercises::file(&folder), seen, || exercises::read(&folder))
                        })
                        .await;
                    if this
                        .update(cx, |this, cx| this.take(done, found, cx))
                        .is_err()
                    {
                        break;
                    }
                }
                cx.background_executor().timer(EVERY).await;
            }
        });
        Self {
            loaded: folder.is_none(),
            folder,
            kept: Vec::new(),
            seen: None,
            to_write: Arc::default(),
            writing: 0,
            done: 0,
            changes: 0,
            _look: looks,
        }
    }

    /// Takes what a look `found`, made when the player had done `done` things: nothing when he did
    /// another since, for it is older.
    fn take(
        &mut self,
        done: u64,
        found: Option<(Version, Result<Kept, String>)>,
        cx: &mut Context<Self>,
    ) {
        if let Some((version, read)) = found.filter(|_| self.done == done) {
            self.seen = Some(version);
            self.put(read, cx);
        }
    }

    /// Takes what the file has. One that cannot be read changes nothing here.
    fn put(&mut self, read: Result<Kept, String>, cx: &mut Context<Self>) {
        let first = !std::mem::replace(&mut self.loaded, true);
        let kept: Option<Vec<Exercise>> = match read {
            Ok(kept) => Some(kept.exercises().cloned().collect()),
            Err(why) => {
                eprintln!(
                    "gamme: the exercises cannot be read, and none is taken from there: {why}"
                );
                None
            }
        };
        let other = kept.filter(|kept| *kept != self.kept);
        let is_other = other.is_some();
        if let Some(kept) = other {
            self.kept = kept;
        }
        if first || is_other {
            self.changes += 1;
            cx.notify();
        }
    }

    /// Whether they are known: until then, the home screen waits rather than changes under the pointer.
    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Every one of them, in the order they were prepared.
    pub fn kept(&self) -> &[Exercise] {
        &self.kept
    }

    pub fn changes(&self) -> usize {
        self.changes
    }

    /// The player did this of the exercise `id`.
    pub fn mark(&mut self, id: &str, change: Change, cx: &mut Context<Self>) {
        for exercise in self.kept.iter_mut().filter(|it| it.id == id) {
            exercise.take(&change);
        }
        self.done += 1;
        self.changes += 1;
        self.to_write.push(id, change);
        self.write(cx);
        cx.notify();
    }

    fn write(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        self.writing += 1;
        let to_write = self.to_write.clone();
        let events = cx.try_global::<Events>().cloned();
        // The quit waits for all of it: the events close after the last write.
        let write = async move {
            let tell = |made| {
                if let Some(events) = &events {
                    announce(events, made);
                }
            };
            to_write.write(&folder, tell).inspect_err(|error| {
                // The window may be gone, and nobody told.
                eprintln!("gamme: what was done of an exercise was not kept: {error}");
            })
        };
        let written = last_writes::spawn(write, cx);
        cx.spawn(async move |this, cx| {
            let Ok(written) = written.recv().await else {
                return;
            };
            this.update(cx, |this, cx| {
                this.writing -= 1;
                if let Err(error) = written {
                    // The next look shows what is there, if it can be read.
                    this.seen = None;
                    let said = Toast::failure("This was not kept for the exercise");
                    toast(said.detail(error.to_string()), cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Notes of the exercise `id` are in the session that `named` gives, once it is on the disk: kept by a
    /// thread of its own, which waits for it. The next look finds it.
    pub fn played_in(&self, id: &str, named: Receiver<String>) {
        let Some(folder) = self.folder.clone() else {
            return;
        };
        let (id, writing) = (id.to_owned(), last_writes::writing());
        let keep = move || {
            let _writing = writing;
            if let Ok(session) = named.recv()
                && let Err(error) = exercises::mark(&folder, &[(id, Change::PlayedIn(session))])
            {
                eprintln!("gamme: the session of an exercise was not kept: {error}");
            }
        };
        if let Err(error) = std::thread::Builder::new().spawn(keep) {
            eprintln!("gamme: the session of an exercise is not kept: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::time::Duration;

    use gpui_kit::{App, AppContext as _, Entity, TestAppContext};

    use super::Offers;
    use crate::events::testing::Heard;
    use crate::exercises::testing::{exercise, piece};
    use crate::exercises::{self, Change, State};
    use crate::last_writes::testing::{after_gpui, run_then_quit};
    use crate::settings_watch::look;

    /// A window that knows the one exercise kept in `folder`.
    fn window(folder: &std::path::Path, cx: &mut TestAppContext) -> Entity<Offers> {
        exercises::add(folder, exercise(&piece(), 1)).unwrap();
        let folder = folder.to_owned();
        let offers = cx.new(|cx| Offers::new(Some(folder), cx));
        cx.run_until_parked();
        offers
    }

    #[gpui_kit::test]
    fn what_the_player_does_wins_over_a_look_made_before(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let folder = folder.path();
        let offers = window(folder, cx);
        let state = |cx: &mut TestAppContext| offers.read_with(cx, |it, _| it.kept()[0].state());
        let done = offers.read_with(cx, |offers, _| offers.done);
        let found = look(&exercises::file(folder), None, || exercises::read(folder));
        assert!(found.is_some());
        offers.update(cx, |offers, cx| {
            offers.mark("1", Change::PutAside(5), cx);
            offers.take(done, found, cx);
        });
        assert_eq!(state(cx), State::PutAside, "an older look undid it");
        cx.run_until_parked();
        assert_eq!(state(cx), State::PutAside);
        let kept = exercises::read(folder).unwrap();
        assert_eq!(kept.find("1").unwrap().state(), State::PutAside);
    }

    /// Another Gamme holds the folder for longer than GPUI waits for a quit.
    #[test]
    fn what_was_done_just_before_quitting_is_kept_in_order_though_another_gamme_writes() {
        let folder = tempfile::tempdir().unwrap();
        exercises::add(folder.path(), exercise(&piece(), 1)).unwrap();
        let other = std::fs::File::open(folder.path()).unwrap();
        other.lock().unwrap();
        let its = folder.path().to_owned();
        let heard = Heard::new();
        let events = heard.events.clone();
        let start = move |cx: &mut App| {
            cx.set_global(events);
            let offers = cx.new(|cx| Offers::new(Some(its), cx));
            offers.update(cx, |offers, cx| {
                for change in [
                    Change::Started(2),
                    Change::PutAside(3),
                    Change::Offered,
                    Change::Hidden,
                ] {
                    offers.mark("1", change, cx);
                }
            });
            after_gpui(move || drop(other), cx);
        };
        assert!(run_then_quit(start, Duration::from_secs(60)));
        let kept = exercises::read(folder.path()).unwrap();
        let one = kept.find("1").unwrap();
        assert_eq!((one.state(), one.hidden), (State::Started, true));
        let told = ["ExerciseStarted", "ExercisePutAside", "ExercisePutBack"];
        assert_eq!(heard.names(), told);
    }

    #[gpui_kit::test]
    fn each_thing_done_is_announced_once(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let offers = window(folder.path(), cx);
        let heard = Heard::new();
        cx.update(|cx| cx.set_global(heard.events.clone()));
        for change in [
            Change::Started(2_000),
            Change::Started(3_000),
            Change::Finished(4_000),
            Change::Finished(5_000),
            Change::Hidden,
        ] {
            offers.update(cx, |offers, cx| offers.mark("1", change, cx));
            cx.run_until_parked();
        }
        let told = heard.finish();
        let told = told
            .iter()
            .map(|(name, data)| (*name, &data["at"], &data["exercise"]));
        let told: Vec<String> = told
            .map(|(name, at, exercise)| format!("{name} {at} {exercise}"))
            .collect();
        let expected = [
            r#"ExerciseStarted "1970-01-01T00:00:02Z" "1""#,
            r#"ExerciseFinished "1970-01-01T00:00:04Z" "1""#,
        ];
        assert_eq!(told, expected);
    }

    #[gpui_kit::test]
    fn what_cannot_be_kept_is_not_announced(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let offers = window(folder.path(), cx);
        let heard = Heard::new();
        cx.update(|cx| cx.set_global(heard.events.clone()));
        std::fs::write(exercises::file(folder.path()), "{ damaged").unwrap();
        offers.update(cx, |offers, cx| {
            offers.mark("1", Change::PutAside(3), cx);
        });
        cx.run_until_parked();
        assert!(heard.names().is_empty());
    }
}
