//! The notes of a passage learnt one by one (#27, #241, design §4.5), pure: each asked on the staff, out
//! of order, for the player to strike its key. The code calls it the warm-up, and the player never sees
//! that name.
//!
//! - **What is asked**: each note of the hand chosen once, as it is written: the same key on two
//!   staves, or under two names, is two notes to read. [`SESSION`] at most. Where the passage has a
//!   note several times, one of its places is drawn.
//! - **No clock**: a note waits for as long as it takes. One found after [`SLOW`] is said slow at the
//!   end; the time a keyboard is away is not counted ([`WarmUp::hold`]).
//! - **A wrong key** stays until the note's own is struck. The note comes back [`LATER`] notes later,
//!   or last, and again as often as it is missed; what is counted is the first time.
//! - **Its key shown** ([`WarmUp::show`]) is a note missed, that comes back as well. With no keyboard
//!   every key is shown and the player goes on by himself ([`WarmUp::go_on`]): nothing comes back, and
//!   nothing is counted ([`WarmUp::counted`]). The note a keyboard comes back on is one whose key was
//!   shown ([`WarmUp::plug`]).
//! - It is no run: the judge, the ladder and the stars hear nothing of it.

use std::collections::VecDeque;
use std::ops::Range;
use std::time::{Duration, Instant};

use crate::judge::Grade;
use crate::practice::Playing;
use crate::score::Score;
use crate::spelling::{Accidental, Pitch};
use crate::timeline::{Hand, Timeline};

/// The most notes of a warm-up: a first guess, to be adjusted by playing.
pub const SESSION: usize = 20;

/// A note found after more than this was slow: a first guess too.
pub const SLOW: Duration = Duration::from_secs(4);

/// A note missed is the third to come after it.
const LATER: usize = 3;

/// How long a note found stays lit before the next.
pub const FOUND: Duration = Duration::from_millis(900);

/// A note of the passage, as it is read.
#[derive(Clone, Debug, PartialEq)]
pub struct Read {
    pub key: u8,
    pub hand: Hand,
    /// Its staff, by its part in the timeline.
    pub part: u16,
    /// The engraved note's id.
    pub element: String,
    pub pitch: Pitch,
    pub accidental: Accidental,
    /// Its steps above its staff's bottom line; none when its staff has not five lines.
    pub place: Option<i16>,
}

impl Read {
    /// Whether the two are read the same way: one note to ask.
    fn same(&self, other: &Self) -> bool {
        (self.key, self.part, self.pitch, self.place)
            == (other.key, other.part, other.pitch, other.place)
    }
}

/// The notes of `measures` (in the order of play) that can be asked, in the piece's order. One whose
/// name the score does not say, or that sounds elsewhere than it is written, cannot.
pub fn notes<'a>(
    timeline: &'a Timeline,
    score: &'a Score,
    measures: Range<usize>,
) -> impl Iterator<Item = Read> + 'a {
    timeline
        .notes()
        .iter()
        .filter(move |note| measures.contains(&(note.measure as usize)))
        .filter_map(|note| {
            let element = timeline.element(note)?;
            let written = score.reading(element)?;
            Some(Read {
                key: note.key,
                hand: note.hand,
                part: note.part,
                element: element.to_owned(),
                pitch: Pitch::of(written.letter, written.alter, note.key)?,
                accidental: written.accidental,
                place: written.place,
            })
        })
}

/// Whether `playing` plays the notes of `hand`.
pub fn plays(playing: Playing, hand: Hand) -> bool {
    match playing {
        Playing::Right => hand == Hand::Right,
        Playing::Left => hand == Hand::Left,
        Playing::Both => true,
        Playing::Listen => false,
    }
}

/// How a note went, the first time it was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Right,
    /// Right, after more than [`SLOW`].
    Slow,
    Missed,
    /// Its key was shown, no keyboard being there to find it on.
    Seen,
}

/// Where the note asked stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Asked,
    /// This key was struck for it last.
    Wrong(u8),
    /// Its key is shown, as was asked.
    Shown,
    Right,
}

/// What a warm-up that is over says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// The notes right the first time, slow ones included.
    pub right: u32,
    pub of: u32,
}

/// A warm-up, from its first note to its end.
#[derive(Clone, Debug)]
pub struct WarmUp {
    /// The notes, in the order they are asked first.
    asked: Vec<Read>,
    /// How each went; none for those to come.
    marks: Vec<Option<Mark>>,
    /// The note asked now, by its place in `asked`, and those to come after it.
    now: usize,
    next: VecDeque<usize>,
    status: Status,
    /// Whether a wrong key was struck since it was asked.
    missed: bool,
    /// Whether a note was gone on from with no keyboard to find it on.
    passed: bool,
    /// When it was asked; none while no keyboard is there.
    since: Option<Instant>,
    over: bool,
}

/// Numbers that look drawn at random, the same ones for the same seed (SplitMix64).
struct Draw(u64);

impl Draw {
    /// One under `end`.
    fn under(&mut self, end: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % end.max(1) as u64) as usize
    }
}

impl WarmUp {
    /// The warm-up of `playing` on `notes`, in the piece's order; none when that hand has none of
    /// them. `seed` draws the order; the first note is asked at `now`.
    pub fn new(notes: &[Read], playing: Playing, seed: u64, now: Instant) -> Option<Self> {
        let mut draw = Draw(seed);
        // Each note to ask: its place in the piece's order, and all where it is.
        let mut groups: Vec<(usize, Vec<&Read>)> = Vec::new();
        for note in notes.iter().filter(|note| plays(playing, note.hand)) {
            match groups.iter_mut().find(|(_, places)| places[0].same(note)) {
                Some((_, places)) => places.push(note),
                None => groups.push((groups.len(), vec![note])),
            }
        }
        for at in (1..groups.len()).rev() {
            groups.swap(at, draw.under(at + 1));
        }
        groups.truncate(SESSION);
        // Drawn in the piece's own order, the tune would say the notes.
        if groups.len() > 1 && groups.is_sorted_by_key(|(place, _)| *place) {
            groups.rotate_left(1);
        }
        let asked: Vec<Read> = groups
            .iter()
            .map(|(_, places)| places[draw.under(places.len())].clone())
            .collect();
        if asked.is_empty() {
            return None;
        }
        Some(Self {
            marks: vec![None; asked.len()],
            now: 0,
            next: (1..asked.len()).collect(),
            asked,
            status: Status::Asked,
            missed: false,
            passed: false,
            since: Some(now),
            over: false,
        })
    }

    /// The same, on its passage engraved again: the notes `before`, those of the passage in the piece's
    /// order, are now `after`, under other names. None when they are not the same notes.
    pub fn engraved_again(mut self, before: &[Read], after: &[Read]) -> Option<Self> {
        let mut pairs = before.iter().zip(after);
        if before.len() != after.len() || !pairs.all(|(one, other)| one.same(other)) {
            return None;
        }
        for note in &mut self.asked {
            let at = before.iter().position(|it| it.element == note.element)?;
            *note = after[at].clone();
        }
        Some(self)
    }

    /// The note asked now; the last one once it is over.
    pub fn note(&self) -> &Read {
        &self.asked[self.now]
    }

    pub fn status(&self) -> Status {
        self.status
    }

    pub fn over(&self) -> bool {
        self.over
    }

    /// Whether the note asked is one missed that comes back.
    pub fn again(&self) -> bool {
        self.marks[self.now].is_some() && self.status == Status::Asked
    }

    pub fn marks(&self) -> &[Option<Mark>] {
        &self.marks
    }

    /// How many notes were asked so far, the one asked now included.
    pub fn count(&self) -> usize {
        let done = self.marks.iter().flatten().count();
        done + usize::from(self.marks[self.now].is_none())
    }

    /// Those that went `mark`, in the order they were asked.
    pub fn went(&self, mark: Mark) -> impl Iterator<Item = &Read> {
        let asked = self.asked.iter().zip(&self.marks);
        asked
            .filter(move |(_, went)| **went == Some(mark))
            .map(|(note, _)| note)
    }

    pub fn outcome(&self) -> Outcome {
        let not_found = self.went(Mark::Missed).chain(self.went(Mark::Seen)).count();
        Outcome {
            right: (self.asked.len() - not_found) as u32,
            of: self.asked.len() as u32,
        }
    }

    /// `key` was struck at `at`: what it was, or none when nothing was asked then.
    pub fn strike(&mut self, key: u8, at: Instant) -> Option<Grade> {
        // One struck before the note was shown was not for it.
        let early = self.since.is_some_and(|since| at < since);
        if self.over || self.status == Status::Right || early {
            return None;
        }
        if self.held() {
            // A keyboard not known yet to be there: the answer was shown.
            self.show();
        }
        if key != self.note().key {
            self.status = Status::Wrong(key);
            self.missed = true;
            self.marks[self.now].get_or_insert(Mark::Missed);
            return Some(Grade::Wrong);
        }
        let slow = self
            .since
            .is_some_and(|since| at.saturating_duration_since(since) > SLOW);
        self.marks[self.now].get_or_insert(if slow { Mark::Slow } else { Mark::Right });
        self.status = Status::Right;
        Some(Grade::Perfect)
    }

    /// Shows the key of the note asked: it is missed, and waits for its key as after a wrong one.
    pub fn show(&mut self) {
        if self.over || self.status != Status::Asked {
            return;
        }
        self.status = Status::Shown;
        self.missed = true;
        self.marks[self.now].get_or_insert(Mark::Missed);
    }

    /// Goes on from a note whose key is shown, without striking it, to the next, asked at `now`.
    pub fn go_on(&mut self, now: Instant) {
        let held = self.held();
        if self.over || self.status == Status::Right || !(held || self.status == Status::Shown) {
            return;
        }
        if held {
            // It could not be found: it does not come back to be.
            self.missed = false;
            self.passed = true;
            self.marks[self.now].get_or_insert(Mark::Seen);
        }
        self.leave(now);
    }

    /// Whether every note was asked on a keyboard: its outcome counts.
    pub fn counted(&self) -> bool {
        !self.passed
    }

    /// The note found gives way to the next, asked at `now`, or the warm-up is over.
    pub fn advance(&mut self, now: Instant) {
        if self.over || self.status != Status::Right {
            return;
        }
        self.leave(now);
    }

    fn leave(&mut self, now: Instant) {
        if std::mem::take(&mut self.missed) {
            let later = (LATER - 1).min(self.next.len());
            self.next.insert(later, self.now);
        }
        match self.next.pop_front() {
            Some(next) => {
                self.now = next;
                self.status = Status::Asked;
                // Still held while no keyboard is there.
                self.since = self.since.map(|_| now);
            }
            None => self.over = true,
        }
    }

    /// When the note asked was, for the tests to count from; none while no keyboard is there.
    #[cfg(test)]
    pub fn asked_at(&self) -> Option<Instant> {
        self.since
    }

    /// Whether the last note is found, and nothing is left to ask: over but for [`FOUND`].
    pub fn all_found(&self) -> bool {
        !self.over && self.status == Status::Right && !self.missed && self.next.is_empty()
    }

    /// Whether the time stands still, no keyboard being there.
    pub fn held(&self) -> bool {
        self.since.is_none()
    }

    /// The keyboard went at `now`, or came back when `there`: the note asked counts from then.
    pub fn hold(&mut self, there: bool, now: Instant) {
        self.since = there.then_some(now);
    }

    /// [`WarmUp::hold`], where the key is shown while no keyboard is there: the note asked as one comes
    /// back is missed, its answer having been read.
    pub fn plug(&mut self, there: bool, now: Instant) {
        if there && self.held() {
            self.show();
        }
        self.hold(there, now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A note of the right hand's staff, `at` its place in the piece.
    fn read(at: usize, key: u8, hand: Hand) -> Read {
        let letters = [0, 0, 1, 2, 2, 3, 3, 4, 4, 5, 6, 6];
        let alters = [0, 1, 0, -1, 0, 0, 1, 0, 1, 0, -1, 0];
        let of = usize::from(key % 12);
        Read {
            key,
            hand,
            part: u16::from(hand == Hand::Left),
            element: format!("n{at}"),
            pitch: Pitch::of(letters[of], alters[of], key).unwrap(),
            accidental: Accidental::Signature,
            place: Some(0),
        }
    }

    fn keys(keys: &[u8]) -> Vec<Read> {
        let notes = keys.iter().enumerate();
        notes.map(|(at, &key)| read(at, key, Hand::Right)).collect()
    }

    fn warm_up(notes: &[Read], seed: u64) -> WarmUp {
        WarmUp::new(notes, Playing::Right, seed, Instant::now()).unwrap()
    }

    /// Strikes the note asked, after `wait`, and goes to the next.
    fn find(warm: &mut WarmUp, wait: Duration) {
        let at = warm.since.unwrap() + wait;
        assert_eq!(warm.strike(warm.note().key, at), Some(Grade::Perfect));
        warm.advance(at + FOUND);
    }

    /// The keys asked from now to the end, each found at once.
    fn rest(warm: &mut WarmUp) -> Vec<u8> {
        let mut asked = Vec::new();
        while !warm.over() {
            asked.push(warm.note().key);
            find(warm, Duration::ZERO);
        }
        asked
    }

    #[test]
    fn each_note_of_the_passage_is_asked_once_out_of_order() {
        let tune = [
            74, 67, 69, 71, 72, 74, 67, 67, 76, 72, 74, 76, 78, 79, 67, 67,
        ];
        for seed in 0..200 {
            let asked = rest(&mut warm_up(&keys(&tune), seed));
            let mut sorted = asked.clone();
            sorted.sort_unstable();
            assert_eq!(sorted, [67, 69, 71, 72, 74, 76, 78, 79], "seed {seed}");
            assert_ne!(asked, [74, 67, 69, 71, 72, 76, 78, 79], "the tune's order");
        }
        // Two notes only: never as they come in the piece.
        for seed in 0..20 {
            assert_eq!(rest(&mut warm_up(&keys(&[60, 62]), seed)), [62, 60]);
        }
    }

    #[test]
    fn a_long_passage_asks_twenty_notes_and_a_short_one_those_it_has() {
        let long: Vec<u8> = (40..80).collect();
        assert_eq!(warm_up(&keys(&long), 7).outcome().of, 20);
        assert_eq!(warm_up(&keys(&[60, 62, 60]), 7).outcome().of, 2);
        assert_eq!(rest(&mut warm_up(&keys(&[60]), 7)), [60]);
    }

    #[test]
    fn only_the_hand_chosen_is_asked_and_one_with_no_note_has_no_warm_up() {
        let mut notes = keys(&[72, 74]);
        assert!(WarmUp::new(&notes, Playing::Left, 1, Instant::now()).is_none());
        assert!(WarmUp::new(&[], Playing::Both, 1, Instant::now()).is_none());
        notes.push(read(2, 48, Hand::Left));
        let of = |playing| {
            let warm = WarmUp::new(&notes, playing, 1, Instant::now()).unwrap();
            warm.outcome().of
        };
        assert_eq!(of(Playing::Right), 2);
        assert_eq!(of(Playing::Left), 1);
        assert_eq!(of(Playing::Both), 3);
    }

    #[test]
    fn a_key_read_two_ways_is_two_notes() {
        let mut notes = keys(&[60]);
        notes.push(read(1, 60, Hand::Left));
        let mut flat = read(2, 61, Hand::Right);
        notes.push(flat.clone());
        flat.pitch = Pitch::of(1, -1, 61).unwrap();
        notes.push(flat);
        let warm = WarmUp::new(&notes, Playing::Both, 3, Instant::now()).unwrap();
        assert_eq!(warm.outcome().of, 4);
    }

    #[test]
    fn a_dense_chord_is_read_note_by_note() {
        let chord = [48, 52, 55, 58, 60, 64, 67, 70];
        let mut warm = warm_up(&keys(&chord), 5);
        let mut asked = rest(&mut warm);
        asked.sort_unstable();
        assert_eq!(asked, chord);
        assert_eq!(warm.outcome(), Outcome { right: 8, of: 8 });
    }

    #[test]
    fn a_note_missed_waits_for_its_key_and_comes_back_three_notes_later() {
        let mut warm = warm_up(&keys(&[60, 62, 64, 65, 67, 69]), 11);
        let missed = warm.note().key;
        let at = warm.since.unwrap();
        assert_eq!(warm.strike(100, at), Some(Grade::Wrong));
        assert_eq!(warm.status(), Status::Wrong(100));
        warm.advance(at);
        assert_eq!(warm.note().key, missed, "it waits");
        assert_eq!(warm.strike(101, at), Some(Grade::Wrong));
        find(&mut warm, Duration::ZERO);
        let after = rest(&mut warm);
        assert_eq!(after.len(), 6);
        assert_eq!(after[2], missed);
        assert_eq!(after.iter().filter(|&&key| key == missed).count(), 1);
        // Counted once.
        assert_eq!(warm.outcome(), Outcome { right: 5, of: 6 });
        let went: Vec<_> = warm.went(Mark::Missed).map(|note| note.key).collect();
        assert_eq!(went, [missed]);
    }

    #[test]
    fn a_note_missed_last_or_again_comes_back_all_the_same() {
        let mut warm = warm_up(&keys(&[60, 62]), 1);
        find(&mut warm, Duration::ZERO);
        for _ in 0..3 {
            let at = warm.since.unwrap();
            warm.strike(100, at);
            find(&mut warm, Duration::ZERO);
            assert!(!warm.over());
            assert!(warm.again());
        }
        find(&mut warm, Duration::ZERO);
        assert!(warm.over());
        assert_eq!(warm.outcome(), Outcome { right: 1, of: 2 });
    }

    #[test]
    fn a_note_found_late_is_slow_and_right_all_the_same() {
        let mut warm = warm_up(&keys(&[60, 62, 64]), 2);
        find(&mut warm, SLOW);
        let slow = warm.note().key;
        find(&mut warm, SLOW + Duration::from_millis(1));
        // However long it takes, nothing else happens.
        find(&mut warm, Duration::ZERO);
        let went: Vec<_> = warm.went(Mark::Slow).map(|note| note.key).collect();
        assert_eq!(went, [slow]);
        assert_eq!(warm.outcome(), Outcome { right: 3, of: 3 });
    }

    #[test]
    fn the_time_without_a_keyboard_is_not_the_note_s() {
        let mut warm = warm_up(&keys(&[60, 62]), 2);
        let start = warm.since.unwrap();
        let minute = Duration::from_secs(60);
        warm.hold(false, start);
        warm.hold(true, start + minute);
        assert_eq!(
            warm.strike(warm.note().key, start + minute + SLOW),
            Some(Grade::Perfect)
        );
        assert_eq!(warm.went(Mark::Slow).count(), 0);
    }

    #[test]
    fn a_key_shown_is_a_note_missed_that_comes_back() {
        let mut warm = warm_up(&keys(&[60, 62, 64, 65]), 4);
        let (shown, at) = (warm.note().key, warm.since.unwrap());
        warm.show();
        assert_eq!(warm.status(), Status::Shown);
        // Its key goes on, as the button does.
        assert_eq!(warm.strike(shown, at), Some(Grade::Perfect));
        warm.advance(at);
        assert_ne!(warm.note().key, shown);
        let second = warm.note().key;
        warm.show();
        warm.go_on(at);
        assert_ne!(warm.note().key, second);
        let after = rest(&mut warm);
        assert_eq!(after.iter().filter(|&&key| key == shown).count(), 1);
        assert_eq!(after.iter().filter(|&&key| key == second).count(), 1);
        assert_eq!(warm.outcome(), Outcome { right: 2, of: 4 });
        assert!(warm.counted());
    }

    #[test]
    fn a_keyboard_that_comes_back_finds_the_note_shown_missed() {
        let mut warm = warm_up(&keys(&[60, 62]), 2);
        let (first, at) = (warm.note().key, warm.since.unwrap());
        // There already: nothing was shown.
        warm.plug(true, at);
        assert_eq!(warm.status(), Status::Asked);
        warm.plug(false, at);
        warm.plug(true, at);
        assert_eq!(warm.status(), Status::Shown);
        find(&mut warm, Duration::ZERO);
        assert_eq!(rest(&mut warm).last(), Some(&first), "it comes back");
        assert_eq!(warm.outcome(), Outcome { right: 1, of: 2 });
        assert!(warm.counted());

        // One found before the keyboard went stays found.
        let mut warm = warm_up(&keys(&[60, 62]), 2);
        let at = warm.since.unwrap();
        warm.strike(warm.note().key, at);
        warm.plug(false, at);
        warm.plug(true, at);
        assert_eq!(warm.status(), Status::Right);
        assert_eq!(warm.went(Mark::Missed).count(), 0);
    }

    /// The first key of a keyboard just plugged in may come before it is known to be there.
    #[test]
    fn a_key_struck_while_the_answer_is_shown_does_not_find_the_note() {
        let mut warm = warm_up(&keys(&[60, 62]), 2);
        let (first, at) = (warm.note().key, warm.since.unwrap());
        warm.plug(false, at);
        assert_eq!(warm.strike(first, at), Some(Grade::Perfect));
        warm.plug(true, at);
        warm.advance(at);
        assert_eq!(rest(&mut warm).last(), Some(&first), "it comes back");
        assert_eq!(warm.outcome(), Outcome { right: 1, of: 2 });
    }

    #[test]
    fn a_note_asked_on_a_keyboard_is_not_passed_over() {
        let mut warm = warm_up(&keys(&[60, 62]), 2);
        let (first, at) = (warm.note().key, warm.since.unwrap());
        warm.go_on(at);
        assert_eq!(warm.note().key, first, "it is asked");
        warm.strike(100, at);
        warm.go_on(at);
        assert_eq!(warm.note().key, first, "it waits for its key");
        warm.strike(first, at);
        warm.go_on(at);
        assert_eq!(warm.note().key, first, "it goes by itself");
    }

    #[test]
    fn without_a_keyboard_each_note_is_seen_once_and_none_is_counted() {
        let mut warm = warm_up(&keys(&[60, 62, 64]), 2);
        let at = warm.since.unwrap();
        warm.hold(false, at);
        let mut seen = Vec::new();
        while !warm.over() {
            seen.push(warm.note().key);
            warm.go_on(at);
            assert!(warm.held(), "still no keyboard");
        }
        seen.sort_unstable();
        assert_eq!(seen, [60, 62, 64]);
        assert_eq!(warm.outcome(), Outcome { right: 0, of: 3 });
        assert!(!warm.counted());
    }

    #[test]
    fn a_note_missed_before_the_keyboard_went_stays_missed() {
        let mut warm = warm_up(&keys(&[60, 62]), 2);
        let at = warm.since.unwrap();
        warm.strike(100, at);
        warm.hold(false, at);
        warm.go_on(at);
        assert_eq!(warm.went(Mark::Missed).count(), 1);
        // The keyboard is back: the next one is asked on it.
        warm.hold(true, at);
        find(&mut warm, Duration::ZERO);
        assert!(warm.over());
        assert_eq!(warm.outcome(), Outcome { right: 1, of: 2 });
        assert!(!warm.counted(), "the first was never found");
    }

    #[test]
    fn a_note_gone_on_to_has_all_its_time() {
        let mut warm = warm_up(&keys(&[60, 62]), 2);
        let later = warm.since.unwrap() + SLOW * 3;
        warm.show();
        warm.go_on(later);
        warm.strike(warm.note().key, later + SLOW);
        assert_eq!(warm.went(Mark::Slow).count(), 0);
        assert_eq!(warm.went(Mark::Right).count(), 1);
    }

    #[test]
    fn a_note_that_follows_one_found_as_the_keyboard_went_is_held_too() {
        let mut warm = warm_up(&keys(&[60, 62]), 2);
        let at = warm.since.unwrap();
        warm.strike(warm.note().key, at);
        warm.hold(false, at);
        warm.advance(at);
        assert!(warm.held());
        warm.go_on(at);
        assert!(warm.over());
    }

    #[test]
    fn a_key_struck_between_two_notes_is_for_none() {
        let mut warm = warm_up(&keys(&[60, 62]), 2);
        let start = warm.since.unwrap();
        warm.strike(warm.note().key, start);
        assert_eq!(warm.strike(100, start), None, "the note is found already");
        warm.advance(start + FOUND);
        // Struck before the note was shown, read after.
        assert_eq!(warm.strike(100, start + FOUND / 2), None);
        assert_eq!(warm.status(), Status::Asked);
        find(&mut warm, Duration::ZERO);
        assert_eq!(warm.strike(100, start + FOUND * 4), None, "it is over");
        assert_eq!(warm.outcome(), Outcome { right: 2, of: 2 });
    }
}
