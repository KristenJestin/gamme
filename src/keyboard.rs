//! The on-screen keyboard: which keys it shows, where each one is, and the keys lit from outside
//! the piece, the ones the player strikes (MIDI in, `midi_in.rs`), drawn in the hit colour.
//!
//! [`Lights`] are atomics, so that a thread reading a MIDI keyboard can light and put out keys
//! without waiting for the window; the falling notes (`falling.rs`) draw the keyboard with them
//! at every frame. When each was struck last is kept with it, for the hit effects (`effects.rs`).

use std::ops::RangeInclusive;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::Instant;

use crate::timeline::Timeline;

/// The fewest octaves shown, so that a piece of a few notes still looks like a keyboard.
const MIN_OCTAVES: u8 = 2;

/// The lowest and the highest key of a piano, an A and a C.
const PIANO: RangeInclusive<u8> = 21..=108;

/// How wide a black key is, against a white one.
pub const BLACK_WIDTH: f32 = 0.6;

pub fn is_black(key: u8) -> bool {
    matches!(key % 12, 1 | 3 | 6 | 8 | 10)
}

/// How many white keys are under `key`, from the lowest of MIDI's.
fn whites_under(key: u8) -> u8 {
    const IN_OCTAVE: [u8; 12] = [0, 1, 1, 2, 2, 3, 4, 4, 5, 5, 6, 6];
    key / 12 * 7 + IN_OCTAVE[usize::from(key % 12)]
}

/// The keys shown, from a white key to a white key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Keyboard {
    low: u8,
    high: u8,
}

impl Keyboard {
    /// From the C at or below `low` to the B at or above `high`, at least two octaves around
    /// them, but no further than a piano's keys where the notes are not; within the 128 of MIDI.
    pub fn fit(low: u8, high: u8) -> Self {
        let (low, high) = (low.min(high).min(127), high.max(low).min(127));
        let mut first = low - low % 12;
        let mut last = (high - high % 12).saturating_add(11).min(127);
        while last - first + 1 < 12 * MIN_OCTAVES {
            // Widened toward the middle of the keyboard.
            let middle = (u16::from(first) + u16::from(last)) / 2;
            if middle >= 60 && first >= 12 {
                first -= 12;
            } else if last <= 127 - 12 {
                last += 12;
            } else if first >= 12 {
                first -= 12;
            } else {
                break;
            }
        }
        if low >= *PIANO.start() {
            first = first.max(*PIANO.start());
        }
        if high <= *PIANO.end() {
            last = last.min(*PIANO.end());
        }
        Self {
            low: first,
            high: last,
        }
    }

    /// The same with keys added on both sides alike, up to `whites` white ones: on one side alone
    /// once the other is at the end of a piano, and none past both.
    pub fn widened(self, whites: usize) -> Self {
        let Self { mut low, mut high } = self;
        let mut missing = whites.saturating_sub(self.whites());
        let mut under = true;
        while missing > 0 && (low > *PIANO.start() || high < *PIANO.end()) {
            if under && low > *PIANO.start() {
                low -= if is_black(low - 1) { 2 } else { 1 };
                missing -= 1;
            } else if !under && high < *PIANO.end() {
                high += if is_black(high + 1) { 2 } else { 1 };
                missing -= 1;
            }
            under = !under;
        }
        Self { low, high }
    }

    /// A piece of keyboard from `low` to `high`, both white keys: for a picture (`help.rs`).
    pub fn part(low: u8, high: u8) -> Self {
        Self { low, high }
    }

    /// The keys of `timeline`'s notes; the two octaves around the middle C for a piece with none.
    pub fn for_timeline(timeline: &Timeline) -> Self {
        let keys = timeline.notes().iter().map(|note| note.key);
        match (keys.clone().min(), keys.max()) {
            (Some(low), Some(high)) => Self::fit(low, high),
            _ => Self::fit(48, 71),
        }
    }

    pub fn keys(&self) -> RangeInclusive<u8> {
        self.low..=self.high
    }

    pub fn whites(&self) -> usize {
        usize::from(whites_under(self.high) - whites_under(self.low)) + 1
    }

    /// Where `key` is: its left edge and its width, in widths of a white key from the keyboard's
    /// left edge. A black key sits across the line between the two white keys around it.
    pub fn place(&self, key: u8) -> (f32, f32) {
        let whites_before = f32::from(whites_under(key).saturating_sub(whites_under(self.low)));
        if is_black(key) {
            (whites_before - BLACK_WIDTH / 2., BLACK_WIDTH)
        } else {
            (whites_before, 1.)
        }
    }

    pub fn shows(&self, key: u8) -> bool {
        self.keys().contains(&key)
    }
}

/// The keys lit from outside the piece; clones share them.
#[derive(Clone)]
pub struct Lights(Arc<Lit>);

struct Lit {
    /// What the keys' moments are counted from: an atomic holds no `Instant`.
    since: Instant,
    keys: [Light; 128],
}

#[derive(Default)]
struct Light {
    lit: AtomicBool,
    /// When it was struck last, in µs from [`Lit::since`], and one more; 0: never.
    struck: AtomicU64,
}

impl Default for Lights {
    fn default() -> Self {
        Self(Arc::new(Lit {
            since: Instant::now(),
            keys: std::array::from_fn(|_| Light::default()),
        }))
    }
}

impl Lights {
    pub fn press(&self, key: u8) {
        self.press_at(key, Instant::now());
    }

    /// `key` struck at `at`, which may be to come (a moment the preview of the effects draws).
    pub fn press_at(&self, key: u8, at: Instant) {
        if let Some(light) = self.0.keys.get(usize::from(key)) {
            let since = at.saturating_duration_since(self.0.since).as_micros();
            let struck = u64::try_from(since).unwrap_or(u64::MAX - 1) + 1;
            light.struck.store(struck, Relaxed);
            light.lit.store(true, Relaxed);
        }
    }

    pub fn release(&self, key: u8) {
        if let Some(light) = self.0.keys.get(usize::from(key)) {
            light.lit.store(false, Relaxed);
        }
    }

    pub fn lit(&self, key: u8) -> bool {
        self.0
            .keys
            .get(usize::from(key))
            .is_some_and(|light| light.lit.load(Relaxed))
    }

    /// How long before `now` `key` was struck last, held still or not, in ms; none when it never
    /// was.
    pub fn struck_ms(&self, key: u8, now: Instant) -> Option<f32> {
        let struck = self.0.keys.get(usize::from(key))?.struck.load(Relaxed);
        let at = struck.checked_sub(1)?;
        let now = now.saturating_duration_since(self.0.since).as_micros();
        let now = u64::try_from(now).unwrap_or(u64::MAX);
        Some(now.saturating_sub(at) as f32 / 1e3)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keyboard_holds_whole_octaves_around_the_notes() {
        let keyboard = Keyboard::fit(50, 79);
        assert_eq!(keyboard.keys(), 48..=83);
        assert_eq!(keyboard.whites(), 21);
        // A few notes still show two octaves.
        assert_eq!(Keyboard::fit(60, 64).keys(), 48..=71);
        assert_eq!(Keyboard::fit(120, 127).keys(), 96..=127);
        assert_eq!(Keyboard::fit(0, 3).keys(), 0..=23);
        // No key a piano has not, unless the notes are there.
        assert_eq!(Keyboard::fit(21, 108).keys(), 21..=108);
        assert_eq!(Keyboard::fit(21, 108).whites(), 52);
        assert_eq!(Keyboard::fit(15, 110).keys(), 12..=119);
    }

    #[test]
    fn the_keyboard_is_widened_around_the_notes_up_to_a_whole_piano() {
        let keyboard = Keyboard::fit(60, 83);
        assert_eq!(keyboard.widened(10), keyboard, "never less");
        assert_eq!(keyboard.widened(16).keys(), 59..=84);
        // An octave more on each side.
        assert_eq!(keyboard.widened(28).keys(), 48..=95);
        assert_eq!(keyboard.widened(52).keys(), 21..=108);
        assert_eq!(keyboard.widened(90).keys(), 21..=108);
        // At an end of the piano, the room goes to the other side.
        assert_eq!(Keyboard::fit(21, 40).widened(21).keys(), 21..=55);
        // Every size ends on white keys.
        for whites in 14..=52 {
            let keyboard = keyboard.widened(whites);
            assert_eq!(keyboard.whites(), whites);
            let ends = [*keyboard.keys().start(), *keyboard.keys().end()];
            assert!(ends.iter().all(|&key| !is_black(key)), "{keyboard:?}");
        }
    }

    #[test]
    fn the_white_keys_are_counted() {
        for key in 0..=127 {
            let under = (0..key).filter(|&k| !is_black(k)).count();
            assert_eq!(usize::from(whites_under(key)), under, "{key}");
        }
    }

    #[test]
    fn black_keys_sit_across_their_white_keys() {
        let keyboard = Keyboard::fit(48, 71);
        assert_eq!(keyboard.place(48), (0., 1.));
        assert_eq!(keyboard.place(50), (1., 1.));
        let (left, width) = keyboard.place(49);
        assert_eq!((left + width / 2., width), (1., BLACK_WIDTH));
        assert_eq!(keyboard.place(60).0, 7.);
    }

    #[test]
    fn keys_are_lit_from_another_thread() {
        let lights = Lights::default();
        let shared = lights.clone();
        std::thread::spawn(move || shared.press(61)).join().unwrap();
        assert!(lights.lit(61));
        assert!(!lights.lit(60));
        lights.release(61);
        assert!(!lights.lit(61));
        // Out of MIDI's range: nothing to light.
        lights.press(200);
        assert!(!lights.lit(200));
    }

    #[test]
    fn a_key_says_how_long_ago_it_was_struck_last() {
        let lights = Lights::default();
        let start = Instant::now();
        let after = |ms| start + std::time::Duration::from_millis(ms);
        assert_eq!(lights.struck_ms(60, after(5)), None);
        lights.press_at(60, start);
        let ms = lights.struck_ms(60, after(40)).unwrap();
        assert!((ms - 40.).abs() < 0.01, "{ms}");
        // Let go, it was struck all the same; struck again, from then.
        lights.release(60);
        lights.press_at(60, after(100));
        let ms = lights.struck_ms(60, after(130)).unwrap();
        assert!((ms - 30.).abs() < 0.01, "{ms}");
        // A frame begun before the key came.
        assert_eq!(lights.struck_ms(60, start), Some(0.));
        assert_eq!(lights.struck_ms(200, after(1)), None);
    }
}
