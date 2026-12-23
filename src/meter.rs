//! What drawing the falling notes costs, said on the error output with `GAMME_TIMING` (as
//! `tools/capture.sh` sets it), to compare the hit effects (`effects.rs`) on and off. Without it,
//! nothing is measured.
//!
//! Every [`FRAMES`] frames: the time spent painting the falling notes and the keyboard, the time
//! from the start of the screen's render to the end of that paint, and the time from one frame to
//! the next, each as its median, its 95th percentile and its worst. The GPU's own work is in the
//! last one only, and only when it is what holds the frames back.
//!
//! And each time a page of pieces is drawn, what it cost ([`page`]). Its long lists draw their rows
//! in view alone (`long_card.rs`). So is what reading a piece for them takes, off the main thread
//! ([`work`]).

use std::cell::RefCell;
use std::sync::LazyLock;
use std::time::{Duration, Instant};

use gpui_kit::{IntoElement, Styled as _, canvas};

const FRAMES: usize = 300;

/// Frames further apart than this are a pause, not a slow frame.
const PAUSE: Duration = Duration::from_millis(250);

static ON: LazyLock<bool> = LazyLock::new(|| std::env::var_os("GAMME_TIMING").is_some());

#[derive(Default)]
struct Meter {
    paints: Vec<Duration>,
    renders: Vec<Duration>,
    gaps: Vec<Duration>,
    last: Option<Instant>,
}

thread_local! {
    static METER: RefCell<Meter> = RefCell::default();
}

/// The start of a paint, when it is measured.
pub fn start() -> Option<Instant> {
    ON.then(Instant::now)
}

/// The paint begun at `started`, of a frame whose render began at `rendered`, is done.
pub fn painted(started: Option<Instant>, rendered: Instant) {
    let Some(started) = started else {
        return;
    };
    let end = Instant::now();
    METER.with_borrow_mut(|meter| {
        meter.paints.push(end.saturating_duration_since(started));
        meter.renders.push(end.saturating_duration_since(rendered));
        let gap = meter
            .last
            .replace(started)
            .map(|last| started.saturating_duration_since(last));
        meter.gaps.extend(gap.filter(|gap| *gap < PAUSE));
        if meter.paints.len() == FRAMES {
            eprintln!(
                "gamme: {FRAMES} frames, median / 95 % / worst: paint {}, render to paint {}, \
                 frame to frame {}",
                spread(&mut meter.paints),
                spread(&mut meter.renders),
                spread(&mut meter.gaps),
            );
        }
    });
}

/// Says what drawing the page `name` cost, from this call, at the start of its render, to the paint
/// of the element it gives, which the page has as its last: its elements made, laid out and painted.
/// None when nothing is measured.
pub fn page(name: &'static str) -> Option<impl IntoElement> {
    let started = start()?;
    let said = canvas(
        |_, _, _| {},
        move |_, (), _, _| {
            let spent = started.elapsed().as_secs_f64() * 1e3;
            eprintln!("gamme: {name} drawn in {spent:.2} ms");
        },
    );
    Some(said.absolute().size_0())
}

/// Says how long `what` took, begun at `started`.
pub fn work(started: Option<Instant>, what: &str) {
    if let Some(started) = started {
        let spent = started.elapsed().as_secs_f64() * 1e3;
        eprintln!("gamme: {what} in {spent:.2} ms");
    }
}

/// The median, the 95th percentile and the worst of `times`, in ms; they are let go.
fn spread(times: &mut Vec<Duration>) -> String {
    times.sort_unstable();
    let at = |share: usize| {
        let index = (times.len() * share / 100).min(times.len().saturating_sub(1));
        times.get(index).map_or(0., |time| time.as_secs_f64() * 1e3)
    };
    let said = format!("{:.2} / {:.2} / {:.2} ms", at(50), at(95), at(100));
    times.clear();
    said
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spread_is_the_median_the_95th_percentile_and_the_worst() {
        let mut times: Vec<_> = (1..=100).rev().map(Duration::from_millis).collect();
        assert_eq!(spread(&mut times), "51.00 / 96.00 / 100.00 ms");
        assert!(times.is_empty());
        assert_eq!(spread(&mut times), "0.00 / 0.00 / 0.00 ms");
    }
}
