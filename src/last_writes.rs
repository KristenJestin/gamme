//! What is still being written as Gamme quits (#360): its process stays for it, out of sight.
//!
//! GPUI waits 200 ms for what its quit handlers left (`SHUTDOWN_TIMEOUT`), which a slow disk goes past,
//! and offers no other bound. The order in which Gamme closes is:
//!
//! 1. The window goes.
//! 2. The quit handlers tell what was played last to those who write it (`transport.rs` ends the
//!    recording), and GPUI waits for them for its 200 ms.
//! 3. GPUI returns to `main.rs`, its connection to the desktop closed.
//! 4. [`wait`] waits until nothing is being written, for [`BOUND`] at most, however many writes there are.
//! 5. The process ends, or becomes the build a restart was asked for.
//!
//! Whoever writes holds a [`Writing`] from the moment it has something to write, or may have, until it is
//! on the disk or given up. One taken after step 4 began is not waited for: what a write brings about must
//! be asked for before its own is let go.
//!
//! Taking one and letting it go is adding to a number: it never waits, whatever the thread.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::App;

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
    let write = async move {
        let _writing = writing;
        say.try_send(write.await).ok();
    };
    cx.background_executor().spawn(write).detach();
    said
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
    use gpui_kit::App;

    /// Gamme without a window, on the executor it runs on: it quits once `start` is done, and GPUI's own
    /// wait is over when this returns. The tests' executor would run what is left to write within it.
    pub fn run_then_quit(start: impl FnOnce(&mut App) + 'static) {
        gpui_kit::platform::headless().run(|cx| {
            start(cx);
            // Once the loop runs: asked for before, it is forgotten.
            cx.spawn(async move |cx| cx.update(|cx| cx.quit())).detach();
        });
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui_kit's own `test` attribute would come with it.
    use std::sync::mpsc;
    use std::time::Duration;

    use gpui_kit::App;

    use super::testing::run_then_quit;
    use super::{spawn, wait, writing};

    /// The app quits while `write` is on its way, as the play screen's saves do.
    fn quits_while_writing(write: impl FnOnce() + Send + 'static) {
        run_then_quit(move |cx| {
            let written = spawn(async move { write() }, cx);
            App::on_app_quit(cx, move |_| {
                let written = written.clone();
                async move {
                    written.recv().await.ok();
                }
            })
            .detach();
        });
    }

    #[test]
    fn what_a_slow_disk_has_not_written_as_the_app_goes_is_waited_for() {
        let (disk, answers) = mpsc::channel::<()>();
        let (keep, kept) = mpsc::channel();
        quits_while_writing(move || {
            answers.recv().ok();
            keep.send(()).ok();
        });
        assert!(kept.try_recv().is_err(), "written before the disk answers");
        let slow = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            drop(disk);
        });
        wait(Duration::from_secs(60));
        assert!(kept.try_recv().is_ok(), "what was being written is lost");
        slow.join().unwrap();
    }

    #[test]
    fn the_app_ends_though_the_disk_never_answers() {
        let (disk, answers) = mpsc::channel::<()>();
        let (ended, end) = mpsc::channel();
        std::thread::spawn(move || {
            quits_while_writing(move || {
                answers.recv().ok();
            });
            ended.send(wait(Duration::from_millis(300))).ok();
        });
        let written = end.recv_timeout(Duration::from_secs(60));
        assert!(!written.expect("Gamme never ends"), "the disk did not hang");
        drop(disk);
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

    /// The session, the progress, the day's time, the settings: a disk that hangs keeps them all.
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
