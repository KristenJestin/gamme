//! The exercises prepared for the player (`exercises.rs`) as the window knows them: one state for it,
//! read off the main thread as it opens, then looked at every [`EVERY`], as the settings are
//! (`settings_watch.rs`). One that a command prepares is there without a restart.
//!
//! What the player does of one is shown at once, then written, one thing after the other. **It wins over
//! a look**: a look made while something is still to be written is forgotten, and the next one finds it in
//! the file. What could not be written is said, and the window shows what is in the file again.

use std::collections::VecDeque;
use std::path::PathBuf;

use gpui_design_system::{Toast, toast};
use gpui_kit::*;

use crate::exercises::{self, Change, Exercise};
use crate::settings_watch::{EVERY, Version, look};

pub struct Offers {
    /// Where they are kept; none without a home folder.
    folder: Option<PathBuf>,
    kept: Vec<Exercise>,
    /// Whether the file was looked at once.
    loaded: bool,
    /// The file last taken.
    seen: Option<Version>,
    /// What the player did, still to be written, the first first.
    to_write: VecDeque<(String, Change)>,
    writing: bool,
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
                    let folder = this.folder.clone().filter(|_| this.to_write.is_empty());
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
                    let taken = this.update(cx, |this, cx| {
                        // Older than what the player did since.
                        if let Some((version, read)) = found.filter(|_| this.done == done) {
                            this.seen = Some(version);
                            this.put(read, cx);
                        }
                    });
                    if taken.is_err() {
                        break;
                    }
                }
                cx.background_executor().timer(EVERY).await;
            }
        });
        // What is still to be written as the window closes.
        cx.on_app_quit(|this, cx| {
            let left = this.folder.clone().zip(Some(this.to_write.clone()));
            let last = cx.background_executor().spawn(async move {
                let (folder, left) = left?;
                for (id, change) in left {
                    exercises::mark(&folder, &id, change).ok();
                }
                Some(())
            });
            async move {
                last.await;
            }
        })
        .detach();
        Self {
            loaded: folder.is_none(),
            folder,
            kept: Vec::new(),
            seen: None,
            to_write: VecDeque::new(),
            writing: false,
            done: 0,
            changes: 0,
            _look: looks,
        }
    }

    /// Takes what the file has. One that cannot be read changes nothing here.
    fn put(&mut self, read: Result<exercises::Kept, String>, cx: &mut Context<Self>) {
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
            exercise.take(change);
        }
        self.done += 1;
        self.changes += 1;
        self.to_write.push_back((id.to_owned(), change));
        self.write(cx);
        cx.notify();
    }

    fn write(&mut self, cx: &mut Context<Self>) {
        let Some(folder) = self.folder.clone().filter(|_| !self.writing) else {
            return;
        };
        self.writing = true;
        cx.spawn(async move |this, cx| {
            loop {
                let next = this.update(cx, |this, _| {
                    let next = this.to_write.front().cloned();
                    this.writing = next.is_some();
                    next
                });
                let Ok(Some((id, change))) = next else {
                    break;
                };
                let folder = folder.clone();
                let written = cx
                    .background_executor()
                    .spawn(async move { exercises::mark(&folder, &id, change) })
                    .await;
                let told = this.update(cx, |this, cx| {
                    this.to_write.pop_front();
                    if let Err(error) = written {
                        // The next look shows what is there.
                        this.seen = None;
                        let said = Toast::failure("This was not kept for the exercise");
                        toast(said.detail(error.to_string()), cx);
                    }
                });
                if told.is_err() {
                    break;
                }
            }
        })
        .detach();
    }
}
