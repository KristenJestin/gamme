//! The change from one passage played to the next (#312): when it is one, how long it shows, what it
//! is called. Pure but for the clock it reads; `falling.rs` draws the notes of it, `play_screen.rs` its
//! name.
//!
//! - **What is a change**: the clock goes from the end of a span to the next, or back to the start of
//!   the only one; it is sent to another span; or the guide plays another step. What is played first,
//!   nothing repeated before it, is none; nor is a move inside a span.
//! - **It takes no time of its own.** The clock and the sound know nothing of it: the beat goes on from
//!   one passage to the next. It starts as the clock comes to the new passage, over its first notes,
//!   which are where they must be at the keys all along ([`Look`]).
//! - **How long**: [`MOVE`], a beat at 150 to the minute, for the notes to be in place: long enough to be
//!   seen, short enough to be over by the second note of most bars. The name stays until [`NAMED`],
//!   to be read. Both are real time: a passage slowed down is not changed slowly.
//! - **A key struck while the notes move is never a mistake** ([`Change::moving`]): one for a note
//!   counts for it, and is not late; any other is for nothing.

use std::time::{Duration, Instant};

use gpui_kit::SharedString;

use crate::clock::{Clock, Spans, Wait, one_wrap};
use crate::instruction;
use crate::timeline::Timeline;

/// How long the notes move.
pub const MOVE: Duration = Duration::from_millis(400);

/// How long the passage is named.
pub const NAMED: Duration = Duration::from_millis(800);

/// How long before its end the name starts to fade.
const FADES: Duration = Duration::from_millis(250);

/// The moment of a change the captures hold still, in ms; before it when negative.
pub fn held_ms() -> Option<f64> {
    std::env::var("GAMME_HOLD").ok()?.parse().ok()
}

fn age(since: Instant, now: Instant) -> Duration {
    match held_ms() {
        Some(ms) => Duration::from_secs_f64(ms.max(0.) / 1e3),
        None => now.saturating_duration_since(since),
    }
}

/// How the notes are drawn, as one passage follows another.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    /// How much of the move is left: 1 as the passage comes, 0 once its notes are in place.
    pub left: f32,
    /// The passage left for another place, and where the piece stood in it: its notes go. None where
    /// they went by themselves, played to the end.
    pub from: Option<(Spans, f64)>,
}

/// A passage that has just come.
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    since: Instant,
    /// Where in the piece it started, in ms.
    from_ms: f64,
    left: Option<(Spans, f64)>,
    name: Option<SharedString>,
}

impl Change {
    /// How far the notes are, at `now`: they come fast, and slow down into place.
    pub fn look(&self, now: Instant) -> Look {
        let age = age(self.since, now).as_secs_f32();
        let left = (1. - age / MOVE.as_secs_f32()).max(0.).powi(3);
        Look {
            left,
            from: self.left.filter(|_| left > 0.),
        }
    }

    /// What the passage is called, and how strong its name is at `now`; none once it is gone.
    pub fn name(&self, now: Instant) -> Option<(SharedString, f32)> {
        let age = age(self.since, now);
        let left = NAMED.checked_sub(age).filter(|left| !left.is_zero())?;
        let strength = (left.as_secs_f32() / FADES.as_secs_f32()).min(1.);
        self.name.clone().map(|name| (name, strength))
    }

    /// Whether anything of it shows at `now`: frames are wanted until then.
    pub fn shows(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) < NAMED
    }

    /// Whether the notes moved when a key was struck, `latency_ms` before it arrived at `at`. Never past
    /// what the piece plays of itself in that time, however long the window was not looked at.
    fn moving(&self, at: Instant, latency_ms: f64, clock: &Clock) -> bool {
        let most = MOVE.as_secs_f64() * 1e3;
        let ms = match at.checked_duration_since(self.since) {
            Some(after) => after.as_secs_f64() * 1e3,
            None => -(self.since.duration_since(at).as_secs_f64() * 1e3),
        };
        let speed = clock.speed().factor();
        let played = (clock.placed_at(at).ms - self.from_ms) / speed;
        (0. ..most).contains(&(ms - latency_ms)) && played - latency_ms < most
    }
}

/// What was played at the last look.
#[derive(Clone, Copy, Debug)]
struct Seen {
    spans: Spans,
    /// The span played, by its place.
    span: Option<usize>,
    step: u64,
    seeks: u32,
    ms: f64,
    at: Instant,
}

/// Watches the clock for the changes.
#[derive(Debug, Default)]
pub struct Watch {
    seen: Option<Seen>,
    change: Option<Change>,
}

impl Watch {
    /// The last change, be it over; none once nothing is repeated.
    pub fn change(&self) -> Option<&Change> {
        self.change.as_ref()
    }

    /// Whether a key struck `latency_ms` before it arrived at `at` was while the notes moved.
    pub fn moving(&self, at: Instant, latency_ms: f64, clock: &Clock) -> bool {
        self.change
            .as_ref()
            .is_some_and(|change| change.moving(at, latency_ms, clock))
    }

    /// Looks at where `clock` is, `step` the guide's, another number for another step; the bars called
    /// `names`, or counted without any. Nothing is allocated but at a change, for its name.
    pub fn look(&mut self, clock: &Clock, timeline: &Timeline, names: &[SharedString], step: u64) {
        let now = clock.now();
        let spans = clock.looped();
        let placed = clock.placed_at(now);
        let ends = |last: usize| {
            let next = timeline.measure_start_ms(last + 1);
            next.unwrap_or_else(|| timeline.duration_ms())
        };
        // As the clock plays: on to the end of the first that ends after it.
        let span = spans
            .as_slice()
            .iter()
            .position(|&(_, last)| placed.published_ms < ends(last));
        let seen = Seen {
            spans,
            span,
            step,
            seeks: placed.seeks,
            ms: placed.ms,
            at: now,
        };
        let before = self.seen.replace(seen);
        let Some(span) = span else {
            self.change = None;
            return;
        };
        let Some(before) = before.filter(|before| before.span.is_some()) else {
            return;
        };
        if before.seeks == seen.seeks {
            return;
        }
        let same = before.spans == spans && before.step == step;
        let wrapped = same && one_wrap(before.seeks, seen.seeks);
        if same && !wrapped && before.span == Some(span) {
            return;
        }
        let (first, last) = spans.as_slice()[span];
        let start = timeline.measure_start_ms(first).unwrap_or(0.);
        let (since, from_ms) = match wrapped {
            // Held on a first chord, it does not say since when: since the passage before was to end, as
            // it was last seen.
            true if clock.wait() != Wait::Off && placed.ms <= start => {
                let end = before
                    .span
                    .map_or(before.ms, |span| ends(before.spans.as_slice()[span].1));
                let to_go = (end - before.ms).max(0.) / clock.speed().factor() / 1e3;
                let due = before.at + Duration::from_secs_f64(to_go);
                (due.min(now), start)
            }
            // Seen a little after the clock came round.
            true => {
                let gone = (placed.ms - start).max(0.) / clock.speed().factor() / 1e3;
                let since = now.checked_sub(Duration::from_secs_f64(gone));
                (since.unwrap_or(now), start)
            }
            false => (now, placed.ms),
        };
        self.change = Some(Change {
            since,
            from_ms,
            left: (!wrapped).then_some((before.spans, before.ms)),
            name: called((first, last), names, wrapped && span == 0),
        });
    }
}

/// What bars `first` to `last` are called as they come, in the words of the seams of `falling.rs`: "Bar
/// 6", "Bars 6 and 7", or "Again from bar 2" where the repeat starts `again`. None for one the score
/// gives no name: a number would be another bar's.
fn called(
    (first, last): (usize, usize),
    names: &[SharedString],
    again: bool,
) -> Option<SharedString> {
    let name = |at: usize| match names.get(at) {
        Some(name) => Some(name.to_string()).filter(|name| !name.is_empty()),
        None => Some((at + 1).to_string()),
    };
    match (again, name(first), name(last)) {
        (true, Some(first), _) => Some(format!("Again from bar {first}").into()),
        (true, None, _) => Some(SharedString::new_static("Again")),
        (false, Some(first_name), Some(last_name)) => {
            let bars = instruction::bars(&first_name, &last_name, last + 1 - first);
            Some(bars.replacen('b', "B", 1).into())
        }
        (false, ..) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::{Marks, Speed};

    /// Sixteen bars of 2 s.
    fn piece() -> Timeline {
        let starts = (0..16).map(|bar| f64::from(bar) * 2_000.).collect();
        Timeline::new(Vec::new(), starts, 32_000.)
    }

    /// The clock of [`piece`] playing `spans` from the start of the first, in no time.
    fn clock(spans: Spans) -> Clock {
        let piece = piece();
        let measures_ms = (0..16).filter_map(|bar| piece.measure_start_ms(bar));
        let marks = Marks {
            measures_ms: measures_ms.collect(),
            ..Marks::default()
        };
        let clock = Clock::with_marks(piece.duration_ms(), &marks);
        clock.hold_time();
        clock.set_spans(spans);
        clock.seek_measure(&piece, spans.as_slice()[0].0);
        clock.play();
        clock
    }

    /// The piece plays on by `ms`, and is looked at.
    fn play(watch: &mut Watch, clock: &Clock, ms: u64) {
        assert!(clock.advance(&clock.snapshot(), ms * 1_000));
        watch.look(clock, &piece(), &[], 0);
    }

    fn said(watch: &Watch, clock: &Clock) -> Option<String> {
        let (name, _) = watch.change()?.name(clock.now())?;
        Some(name.to_string())
    }

    #[test]
    fn each_passage_is_named_as_it_comes_and_the_first_when_it_starts_again() {
        let clock = clock(Spans::of([(1, 1), (5, 6), (12, 12)]));
        let mut watch = Watch::default();
        play(&mut watch, &clock, 0);
        assert_eq!(said(&watch, &clock), None, "what is played first");
        play(&mut watch, &clock, 1_990);
        assert_eq!(said(&watch, &clock), None, "not before it is over");
        for (ms, name) in [
            (20, "Bars 6 and 7"),
            (4_000, "Bar 13"),
            (2_000, "Again from bar 2"),
        ] {
            play(&mut watch, &clock, ms);
            assert_eq!(said(&watch, &clock).as_deref(), Some(name));
        }
    }

    #[test]
    fn one_passage_alone_is_said_to_start_again_each_time() {
        let clock = clock(Spans::of([(1, 1)]));
        let mut watch = Watch::default();
        play(&mut watch, &clock, 0);
        for _ in 0..3 {
            play(&mut watch, &clock, 1_000);
            let before = watch.change().cloned();
            play(&mut watch, &clock, 0);
            assert_eq!(watch.change().cloned(), before, "once");
            play(&mut watch, &clock, 1_000);
            assert_eq!(said(&watch, &clock).as_deref(), Some("Again from bar 2"));
        }
    }

    #[test]
    fn sent_to_another_passage_or_step_the_one_left_goes_and_a_move_inside_one_is_none() {
        let spans = Spans::of([(1, 2), (5, 5)]);
        let clock = clock(spans);
        let mut watch = Watch::default();
        play(&mut watch, &clock, 500);
        clock.seek_measure(&piece(), 2);
        play(&mut watch, &clock, 0);
        assert_eq!(watch.change(), None, "inside it");
        clock.seek_measure(&piece(), 5);
        play(&mut watch, &clock, 0);
        assert_eq!(said(&watch, &clock).as_deref(), Some("Bar 6"));
        let look = watch.change().unwrap().look(clock.now());
        assert_eq!(look.from, Some((spans, 4_000.)));
        // The same bars, at another step of the guide.
        clock.seek_measure(&piece(), 5);
        watch.look(&clock, &piece(), &[], 1);
        let look = watch.change().unwrap().look(clock.now());
        assert_eq!(look.from, Some((spans, 10_000.)));
        clock.set_spans(Spans::NONE);
        watch.look(&clock, &piece(), &[], 1);
        assert_eq!(watch.change(), None, "nothing is repeated any more");
    }

    #[test]
    fn it_is_well_under_a_second_whatever_the_speed_and_slows_into_place() {
        for percent in [100, 50] {
            let clock = clock(Spans::of([(1, 1)]));
            clock.set_speed(Speed::new(percent));
            let mut watch = Watch::default();
            play(&mut watch, &clock, 0);
            play(&mut watch, &clock, 2_000);
            let change = watch.change().unwrap();
            let at = |ms| clock.now() + Duration::from_millis(ms);
            let left = [0, 100, 200, 300, 400].map(|ms| change.look(at(ms)).left);
            assert_eq!((left[0], left[4]), (1., 0.));
            let steps: Vec<f32> = left.windows(2).map(|two| two[0] - two[1]).collect();
            assert!(steps.windows(2).all(|two| two[0] > two[1]), "{steps:?}");
            assert!(change.name(at(799)).is_some() && change.shows(at(799)));
            assert!(change.name(at(800)).is_none() && !change.shows(at(800)));
        }
    }

    /// Seen 60 ms of the piece after it came, at half speed: 120 ms ago.
    #[test]
    fn it_starts_when_the_clock_came_to_the_passage_not_when_it_is_seen() {
        let clock = clock(Spans::of([(1, 1), (5, 5)]));
        clock.set_speed(Speed::new(50));
        let mut watch = Watch::default();
        play(&mut watch, &clock, 0);
        play(&mut watch, &clock, 2_060);
        let (now, ms) = (clock.now(), Duration::from_millis);
        assert!(
            !watch.moving(now - ms(121), 0., &clock),
            "the passage before"
        );
        assert!(watch.moving(now - ms(119), 0., &clock));
        assert!(watch.moving(now, 0., &clock));
        assert!(!watch.moving(now + ms(281), 0., &clock), "in place");
        // The latency is taken away from the key.
        assert!(!watch.moving(now, 121., &clock));
        assert!(watch.moving(now + ms(281), 100., &clock));
    }

    /// The clock stands on the first chord of the passage, at its start.
    #[test]
    fn held_on_the_first_chord_it_started_before_it_was_seen() {
        let piece = piece();
        let measures_ms = (0..16).filter_map(|bar| piece.measure_start_ms(bar));
        let marks = Marks {
            measures_ms: measures_ms.collect(),
            gates_ms: [vec![10_000.], vec![], vec![10_000.]],
            onsets_ms: vec![10_000.],
        };
        // Time goes by here: what is struck before the look is what this is about.
        let clock = Clock::with_marks(piece.duration_ms(), &marks);
        clock.set_spans(Spans::of([(1, 1), (5, 5)]));
        clock.set_wait(Wait::Right);
        clock.seek_ms(3_995.);
        clock.play();
        let mut watch = Watch::default();
        watch.look(&clock, &piece, &[], 0);
        std::thread::sleep(Duration::from_millis(20));
        assert!(clock.advance(&clock.snapshot(), 20_000));
        assert_eq!(clock.snapshot().position_us, 10_000_000);
        let struck = Instant::now();
        std::thread::sleep(Duration::from_millis(20));
        watch.look(&clock, &piece, &[], 0);
        assert!(watch.moving(struck, 0., &clock));
    }

    #[test]
    fn a_bar_without_a_name_has_none_here() {
        let names = ["4", "", "6"].map(SharedString::from);
        let called = |bars, again| called(bars, &names, again).map(|name| name.to_string());
        assert_eq!(called((0, 0), false).as_deref(), Some("Bar 4"));
        assert_eq!(called((0, 2), false).as_deref(), Some("Bars 4 to 6"));
        assert_eq!(called((1, 1), false), None);
        assert_eq!(called((1, 1), true).as_deref(), Some("Again"));
    }
}
