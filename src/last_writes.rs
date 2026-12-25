//! What is still being written as Gamme quits (#360): its process stays for it, out of sight.
//!
//! GPUI waits 200 ms for what its quit handlers left (`SHUTDOWN_TIMEOUT`), which a slow disk goes past,
//! and offers no other bound. The order in which Gamme closes is:
//!
//! 1. The window goes, and the piece with it. When Gamme restarts by itself, step 2 comes first.
//! 2. The quit handlers tell what was played last to those who write it (`transport.rs` ends the
//!    recording), and GPUI waits for them for its 200 ms.
//! 3. GPUI returns, its connection to the desktop closed.
//! 4. [`run`] waits until nothing is being written, for [`BOUND`] at most, however many writes there are.
//! 5. `main.rs` ends the process, or makes it the build a restart was asked for. A disk that hangs may
//!    still hold it there: the system ends no process in the middle of a write.
//!
//! Whoever writes holds a [`Writing`] from the moment it has something to write, or may have, until it is
//! on the disk or given up. Once step 4 found nobody writing, nobody is waited for: what a write brings
//! about must be asked for before its own is let go.
//!
//! Taking one and letting it go is adding to a number: it never waits, whatever the thread.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::{App, Application};

/// How long the process stays for what is being written, at most. A write takes some 10 ms, a second or two
/// on a disk that is busy, and a hard disk asleep takes a few seconds to turn: 5 s covers them. It is also
/// what Gamme waits for another one that writes (`sessions.rs`, `progress.rs`): longer would seldom keep
/// more, and would hold up a restart, or the computer as it shuts down, for a disk that hangs.
pub const BOUND: Duration = Duration::from_secs(5);

/// How often it looks whether all is written.
const LOOK: Duration = Duration::from_millis(2);

/// How many write now.
#[cfg(not(test))]
fn count() -> &'static AtomicUsize {
    static COUNT: AtomicUsize = AtomicUsize::new(0);
    &COUNT
}

/// Each test has its own, for what is taken on its thread: they run together in one process.
#[cfg(test)]
fn count() -> &'static AtomicUsize {
    thread_local! {
        static COUNT: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
    }
    COUNT.with(|count| *count)
}

/// Something is being written, until this goes.
pub struct Writing(&'static AtomicUsize);

/// Taken on the window's thread, before the work is handed to another.
pub fn writing() -> Writing {
    let count = count();
    count.fetch_add(1, Ordering::Relaxed);
    Writing(count)
}

impl Drop for Writing {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Release);
    }
}

/// Runs `write` off the main thread, waited for as Gamme quits: what it says comes on what this gives.
/// Unlike a task of GPUI's, it goes on when nobody listens any more, which is how the app goes.
pub fn spawn<T: Send + 'static>(
    write: impl Future<Output = T> + Send + 'static,
    cx: &App,
) -> async_channel::Receiver<T> {
    let (say, said) = async_channel::bounded(1);
    let writing = writing();
    let executor = cx.background_executor().clone();
    // A task holds its executor weakly: one that waits, woken once the app is gone, would be dropped.
    let alive = executor.clone();
    let write = async move {
        let _held = (writing, alive);
        say.try_send(write.await).ok();
    };
    executor.spawn(write).detach();
    said
}

/// Runs `app` until it quits, then waits for what is being written, for `bound` at most: whether all is
/// written.
pub fn run(app: Application, start: impl FnOnce(&mut App) + 'static, bound: Duration) -> bool {
    app.run(start);
    wait(bound)
}

/// Waits until nothing is being written, for `bound` at most: whether all is. Blocking: only once the
/// window is gone.
pub fn wait(bound: Duration) -> bool {
    // Broken on purpose: far past the bound, though not for ever, or the run would never end.
    let until = Instant::now() + bound + Duration::from_secs(90);
    while count().load(Ordering::Acquire) > 0 {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(LOOK);
    }
    true
}

#[cfg(test)]
pub mod testing {
    use std::time::Duration;

    use gpui_kit::App;

    /// Gamme without a window, on the executor it runs on: it quits once `start` is done, and this returns
    /// as `main.rs` would end. The tests' own executor would run what is left to write within GPUI's wait.
    pub fn run_then_quit(start: impl FnOnce(&mut App) + 'static, bound: Duration) -> bool {
        let start = |cx: &mut App| {
            start(cx);
            // Once the loop runs: asked for before, it is forgotten.
            cx.spawn(async move |cx| cx.update(|cx| cx.quit())).detach();
        };
        super::run(gpui_kit::platform::headless(), start, bound)
    }

    /// `answer` is called once the app has begun to quit, after three times what GPUI waits.
    pub fn after_gpui(answer: impl FnOnce() + Send + 'static, cx: &App) {
        let mut answer = Some(answer);
        cx.on_app_quit(move |_| {
            if let Some(answer) = answer.take() {
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_millis(600));
                    answer();
                });
            }
            async {}
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::testing::{after_gpui, run_then_quit};
    use super::*;

    #[test]
    fn what_is_written_after_gpui_s_own_wait_is_waited_for() {
        let (keep, kept) = mpsc::channel();
        let start = move |cx: &mut App| {
            let last = writing();
            let write = move || {
                keep.send(()).ok();
                drop(last);
            };
            after_gpui(write, cx);
        };
        run_then_quit(start, Duration::from_secs(60));
        assert!(kept.try_recv().is_ok(), "what was being written is lost");
    }

    #[test]
    fn what_is_spawned_goes_on_once_the_app_is_gone() {
        let (disk, answers) = mpsc::channel::<()>();
        let (keep, kept) = mpsc::channel();
        let start = move |cx: &mut App| {
            // Nobody listens to what it says.
            spawn(
                async move {
                    answers.recv().ok();
                    keep.send(()).ok();
                },
                cx,
            );
            after_gpui(move || drop(disk), cx);
        };
        run_then_quit(start, Duration::from_secs(60));
        assert!(kept.try_recv().is_ok(), "what was being written is lost");
    }

    /// As a write that waits for the one before.
    #[test]
    fn what_is_spawned_and_waits_is_woken_once_the_app_is_gone() {
        let (disk, answers) = async_channel::bounded::<()>(1);
        let (keep, kept) = mpsc::channel();
        let start = move |cx: &mut App| {
            spawn(
                async move {
                    answers.recv().await.ok();
                    keep.send(()).ok();
                },
                cx,
            );
            after_gpui(move || drop(disk), cx);
        };
        run_then_quit(start, Duration::from_secs(60));
        assert!(kept.try_recv().is_ok(), "what was being written is lost");
    }

    #[test]
    fn the_app_ends_though_what_is_written_never_is() {
        let (ended, end) = mpsc::channel();
        std::thread::spawn(move || {
            let _never = writing();
            ended
                .send(run_then_quit(|_| {}, Duration::from_millis(300)))
                .ok();
        });
        let written = end.recv_timeout(Duration::from_secs(60));
        assert!(written.is_ok(), "Gamme never ends");
        assert_eq!(written, Ok(false), "nothing hung");
    }

    #[test]
    fn what_is_written_is_waited_for_until_the_last_of_it() {
        assert!(wait(Duration::ZERO), "nothing is written");
        let (first, last) = (writing(), writing());
        assert!(!wait(Duration::ZERO));
        drop(first);
        assert!(!wait(Duration::ZERO), "one is still written");
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            drop(last);
        });
        assert!(wait(Duration::from_secs(60)));
        writer.join().unwrap();
    }

    /// A disk that hangs keeps them all: the session, the progress and the rest.
    #[test]
    fn several_writes_that_hang_are_waited_for_once() {
        let hang: Vec<_> = (0..20).map(|_| writing()).collect();
        let asked = std::time::Instant::now();
        assert!(!wait(Duration::from_secs(1)), "nothing hangs");
        // One after the other, they would take 20 s.
        let took = asked.elapsed();
        assert!(
            took < Duration::from_secs(15),
            "their waits add up: {took:?}"
        );
        drop(hang);
    }

    #[test]
    fn a_writer_a_panic_takes_away_is_not_waited_for() {
        let last = writing();
        let crash = std::thread::spawn(move || {
            let _last = last;
            panic!("as a crash does");
        });
        crash.join().unwrap_err();
        assert!(wait(Duration::ZERO));
    }
}
