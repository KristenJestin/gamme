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

/// Waits until nothing is being written, for `bound` at most: whether all is. Blocking: only once the
/// window is gone.
pub fn wait(bound: Duration) -> bool {
    let until = Instant::now() + bound;
    while count().load(Ordering::Acquire) > 0 {
        if Instant::now() >= until {
            return false;
        }
        std::thread::sleep(LOOK);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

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
