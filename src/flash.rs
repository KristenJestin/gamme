//! The judgements as they come (design §5.1): each one flashes on its note and its key, in its
//! grade's colour, and its word rises over the keys and fades. Wrong keys flash on the key only:
//! they have no note.
//!
//! The play screen draws them: on the falling notes and the keyboard (`falling.rs`), on the
//! engraved note (`score_view.rs`). Here is what they are, pure, how long they last, and their
//! look: every colour and size they are drawn with, in one place. The colours are the palette's (the hit colour, the done, waiting and failed
//! states), none of their own.
//!
//! A judgement flashes from when it reaches the window: a miss is said some 350 ms after its note
//! (`judge.rs`), so it flashes when the note has gone by.
//!
//! The hit effects (`effects.rs`) are drawn from the flashes too. For them the combo is followed
//! here, for its steps only ([`Flashes::step`]): the run's own count is the tally's (`tally.rs`).

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_design_system::Palette;
use gpui_design_system::color::hex;
use gpui_kit::Hsla;

use crate::judge::{Grade, Judgement};
use crate::theme;

/// How long a judgement shows.
pub const FLASH: Duration = Duration::from_millis(700);
/// How long a number of keys in a row shows once it is reached, and how long the last of a row keeps
/// the edge of the keys lit (`effects.rs`).
pub const ROW: Duration = Duration::from_millis(900);
/// The keys in a row from which the edge of the keys lights up.
pub const ROW_LIT: u32 = 3;
/// How far a word rises while it fades, in pixels.
pub const RISE: f32 = 24.;
/// The size of a word over the keys, in pixels.
pub const WORD_SIZE: f32 = 15.;
/// The room on either side of a word over the keys, on the ground's colour, in pixels.
pub const WORD_SIDE: f32 = 9.;
/// The same, over an engraved note.
pub const WORD_PAD: f32 = 4.;
/// How opaque the ground under a word over the keys is, at its brightest.
pub const WORD_GROUND: f32 = 0.85;
/// The size of a word over an engraved note, in pixels.
pub const SCORE_WORD_SIZE: f32 = 14.;
/// How far a flash spreads around an engraved notehead at its brightest, in pixels.
pub const HALO: f32 = 6.;
/// How much of its grade's colour a key or a note takes at the brightest of a flash.
pub const TINT: f32 = 0.85;
/// How far from the clock, in ms of the piece, a falling note still takes its flash: one the
/// loop brings round again is not the one judged.
pub const NEAR_MS: f64 = 1_000.;
/// Judgements of one grade this close in time are said by one word: a chord.
const TOGETHER: Duration = Duration::from_millis(40);
/// The most kept: more than a frame ever shows.
const KEPT: usize = 64;
/// The steps of the combo that are celebrated, as they are said.
const STEPS: [(u32, &str); 10] = [
    (10, "10 in a row"),
    (25, "25 in a row"),
    (50, "50 in a row"),
    (100, "100 in a row"),
    (200, "200 in a row"),
    (300, "300 in a row"),
    (400, "400 in a row"),
    (500, "500 in a row"),
    (750, "750 in a row"),
    (1000, "1000 in a row"),
];
/// What a right key earns while the music waits, by its place in the row, the tenth and those after it
/// alike (`tally.rs`): there is no timing to say. Made ahead: a frame formats nothing.
const WON: [&str; 10] = [
    "+50", "+100", "+150", "+200", "+250", "+300", "+350", "+400", "+450", "+500",
];
/// A judgement comes at most this long after those that follow it in the piece (a miss is said
/// late), or, when the clock stopped between the two (a pause, the wait), this close before them
/// in it, in ms: one further behind on both counts is another run's.
const BEHIND: Duration = Duration::from_secs(1);
const BEHIND_MS: f64 = 1_000.;
/// A key lights up again for a perfect no sooner than this: fewer than three times a second.
const CALM: Duration = Duration::from_millis(350);
/// The notes struck last that are kept, to count again those that follow a miss said late.
const RECENT: usize = 32;

/// The colour of each grade, from the palette.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inks {
    perfect: Hsla,
    good: Hsla,
    late: Hsla,
    missed: Hsla,
    wrong: Hsla,
}

impl Inks {
    /// Perfect is the hit colour, good the done state's, late the waiting state's, a miss faint
    /// (the note is gone), a wrong key the failed state's.
    pub fn of(p: &Palette) -> Self {
        Self {
            perfect: hex(theme::HIT),
            good: p.ok,
            late: p.wait,
            missed: p.faint,
            wrong: p.fail,
        }
    }

    pub fn get(&self, grade: Grade) -> Hsla {
        match grade {
            Grade::Perfect => self.perfect,
            Grade::Good => self.good,
            Grade::Late => self.late,
            Grade::Missed => self.missed,
            Grade::Wrong => self.wrong,
        }
    }
}

/// One judgement on screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flash {
    pub grade: Grade,
    pub key: u8,
    /// The note judged, by its place in the timeline; none for a wrong key.
    pub note: Option<usize>,
    /// When it reached the window.
    pub at: Instant,
    /// One more at each judgement: two flashes of one key do not throw the same particles.
    pub seed: u32,
    /// Whether a perfect lights its key up (`effects.rs`): not when it did a moment before.
    pub light: bool,
    /// What it earned, when the music waited for it.
    won: Option<&'static str>,
}

impl Flash {
    /// Its word: how well it was timed, or what it earned when the music waited.
    pub fn says(&self) -> &'static str {
        self.won.unwrap_or(self.grade.word())
    }

    /// How long it has shown at `now`, in ms.
    pub fn ms(&self, now: Instant) -> f32 {
        now.saturating_duration_since(self.at).as_secs_f32() * 1e3
    }

    /// How far through its life it is at `now`: 0 when it comes, 1 when it is gone.
    pub fn age(&self, now: Instant) -> f32 {
        (now.saturating_duration_since(self.at).as_secs_f32() / FLASH.as_secs_f32()).min(1.)
    }

    /// How bright it is at `now`: full at first, fading faster toward its end.
    pub fn strength(&self, now: Instant) -> f32 {
        let age = self.age(now);
        1. - age * age
    }

    /// How far its word has risen at `now`, 0 to 1: quickly at first, then slowing.
    pub fn rise(&self, now: Instant) -> f32 {
        let left = 1. - self.age(now);
        1. - left * left
    }

    fn shown(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.at) < FLASH
    }
}

/// A word over the keys: one grade, said for the keys `low` to `high` (a chord's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Word {
    pub grade: Grade,
    pub low: u8,
    pub high: u8,
    /// The first judgement it says: it fades and rises as that one does.
    pub flash: Flash,
}

/// A step of the combo just reached.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Step {
    pub text: &'static str,
    pub at: Instant,
}

/// A judgement of the combo: its place in the piece's order, and when it was said.
#[derive(Clone, Copy, Debug)]
struct Said {
    pass: u32,
    at_ms: f64,
    at: Instant,
}

impl Said {
    fn before(&self, other: &Said) -> bool {
        self.pass
            .cmp(&other.pass)
            .then(self.at_ms.total_cmp(&other.at_ms))
            .is_lt()
    }
}

/// The combo in the piece's order, as the tally counts it, in a room that does not grow: it is
/// copied with the flashes at every frame.
#[derive(Clone, Debug, Default)]
struct Combo {
    count: u32,
    /// The notes struck last, in a ring.
    hits: [Option<Said>; RECENT],
    next: usize,
    /// The miss or wrong key furthest in the piece.
    broken: Option<Said>,
}

impl Combo {
    /// Counts `judgement`, said at `at`; the count it brought the combo to, if it added to it.
    fn add(&mut self, judgement: &Judgement, at: Instant) -> Option<u32> {
        let said = Said {
            pass: judgement.pass,
            at_ms: judgement.at_ms,
            at,
        };
        let another_run = self.hits.iter().flatten().chain(&self.broken).any(|old| {
            let far = said.pass < old.pass || old.at_ms - said.at_ms > BEHIND_MS;
            said.before(old) && far && at.saturating_duration_since(old.at) > BEHIND
        });
        if another_run {
            *self = Self::default();
        }
        if matches!(judgement.grade, Grade::Missed | Grade::Wrong) {
            if self.broken.is_none_or(|broken| !said.before(&broken)) {
                self.broken = Some(said);
                let after = self.hits.iter().flatten().filter(|hit| said.before(hit));
                self.count = u32::try_from(after.count()).unwrap_or(0);
            }
            return None;
        }
        if self.broken.is_some_and(|broken| said.before(&broken)) {
            return None;
        }
        self.hits[self.next] = Some(said);
        self.next = (self.next + 1) % RECENT;
        self.count += 1;
        Some(self.count)
    }
}

/// The judgements on screen, oldest first.
#[derive(Clone, Debug, Default)]
pub struct Flashes {
    shown: VecDeque<Flash>,
    seeds: u32,
    combo: Combo,
    step: Option<Step>,
    /// When the last key of the row came; none once it is broken.
    last: Option<Instant>,
}

/// The flashes as the transport adds them and the views draw them, on the window's thread.
pub type Shared = Rc<RefCell<Flashes>>;

impl Flashes {
    /// `judgement` reached the window at `at`.
    pub fn add(&mut self, judgement: &Judgement, at: Instant) {
        while self
            .shown
            .front()
            .is_some_and(|flash| !flash.shown(at) || self.shown.len() >= KEPT)
        {
            self.shown.pop_front();
        }
        let light = judgement.grade == Grade::Perfect
            && !self.shown.iter().any(|flash| {
                let lately = at.saturating_duration_since(flash.at) < CALM;
                flash.light && flash.key == judgement.key && lately
            });
        let before = self.combo.count;
        let count = self.combo.add(judgement, at);
        let place = count.filter(|_| !judgement.timed);
        self.shown.push_back(Flash {
            grade: judgement.grade,
            key: judgement.key,
            note: judgement.note,
            at,
            seed: self.seeds,
            light,
            won: place.map(|place| WON[(place.max(1) as usize - 1).min(WON.len() - 1)]),
        });
        self.seeds = self.seeds.wrapping_add(1);
        if self.combo.count < before {
            // Broken: its last step is said no more, and its light goes.
            self.step = None;
            self.last = None;
        }
        if count.is_some() {
            self.last = Some(at);
        }
        if let Some(count) = count
            && let Some((_, text)) = STEPS.iter().find(|(step, _)| *step == count)
        {
            self.step = Some(Step { text, at });
        }
    }

    /// The step of the combo that shows at `now`, for [`ROW`].
    pub fn step(&self, now: Instant) -> Option<Step> {
        self.step
            .filter(|step| now.saturating_duration_since(step.at) < ROW)
    }

    /// The keys in a row that light the edge of the keys at `now`, from [`ROW_LIT`] on, and when the
    /// last of them came: each one lights it again, for [`ROW`].
    pub fn row(&self, now: Instant) -> Option<(u32, Instant)> {
        let at = self.last?;
        let lit = self.combo.count >= ROW_LIT && now.saturating_duration_since(at) < ROW;
        lit.then_some((self.combo.count, at))
    }

    /// Those still showing at `now`, newest first.
    pub fn newest(&self, now: Instant) -> impl Iterator<Item = &Flash> + '_ {
        self.shown
            .iter()
            .rev()
            .filter(move |flash| flash.shown(now))
    }

    /// Those still showing at `now`, oldest first.
    pub fn live(&self, now: Instant) -> impl Iterator<Item = &Flash> + '_ {
        self.shown.iter().filter(move |flash| flash.shown(now))
    }

    /// Whether any shows at `now`, or a row does: frames are wanted until none does.
    pub fn any(&self, now: Instant) -> bool {
        self.live(now).next().is_some() || self.step(now).is_some() || self.row(now).is_some()
    }

    /// The latest flash on `key` at `now`.
    pub fn on_key(&self, key: u8, now: Instant) -> Option<Flash> {
        self.live(now)
            .filter(|flash| flash.key == key)
            .last()
            .copied()
    }

    /// The latest flash on the note at `note` in the timeline at `now`.
    pub fn on_note(&self, note: usize, now: Instant) -> Option<Flash> {
        self.live(now)
            .filter(|flash| flash.note == Some(note))
            .last()
            .copied()
    }

    /// The words to say at `now`: one per judgement, but one for the notes of a chord judged
    /// alike.
    pub fn words(&self, now: Instant) -> Vec<Word> {
        let mut words: Vec<Word> = Vec::new();
        for flash in self.live(now) {
            match words.last_mut() {
                Some(word)
                    if word.flash.says() == flash.says()
                        && flash.at.saturating_duration_since(word.flash.at) <= TOGETHER =>
                {
                    word.low = word.low.min(flash.key);
                    word.high = word.high.max(flash.key);
                }
                _ => words.push(Word {
                    grade: flash.grade,
                    low: flash.key,
                    high: flash.key,
                    flash: *flash,
                }),
            }
        }
        words
    }
}

/// Where a word is drawn: its left edge, its top and its width, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub left: f32,
    pub top: f32,
    pub wide: f32,
}

/// A word `wide` and `tall` at `left` and `top`, lifted a line at a time over the words `said`
/// it would cross: drawn newest first, the newest stays by its note and the older rise over it.
pub fn lift(said: &[Place], left: f32, wide: f32, mut top: f32, tall: f32) -> Place {
    let crosses = |other: &&Place, top: f32| {
        left < other.left + other.wide
            && other.left < left + wide
            && top < other.top + tall
            && other.top < top + tall
    };
    while said.iter().any(|other| crosses(&other, top)) {
        top = said
            .iter()
            .filter(|other| crosses(other, top))
            .map(|other| other.top - tall)
            .fold(top, f32::min);
    }
    Place { left, top, wide }
}

/// Where a word `text` pixels wide goes over an engraved note whose middle is at `middle`, its
/// bottom at `bottom`: on whole pixels, where its letters stay sharp, with [`WORD_PAD`] on either
/// side.
pub fn over_note(middle: f32, bottom: f32, text: f32, tall: f32) -> Place {
    let wide = text.ceil() + 2. * WORD_PAD;
    Place {
        left: (middle - wide / 2.).round(),
        top: (bottom - tall).round(),
        wide,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_over_an_engraved_note_is_on_whole_pixels() {
        for step in 0..20 {
            let step = step as f32 * 0.37;
            let place = over_note(100.3 + step, 60.8 - step, 47.2, 22.);
            for value in [place.left, place.top, place.wide] {
                assert_eq!(value.fract(), 0., "{place:?}");
            }
            // Over its note, the text and its room inside.
            assert!((place.left + place.wide / 2. - (100.3 + step)).abs() <= 0.5);
            assert_eq!(place.wide, 48. + 2. * WORD_PAD);
        }
    }

    #[test]
    fn a_word_in_the_way_of_another_is_lifted_over_it() {
        let first = lift(&[], 100., 40., 300., 18.);
        assert_eq!(first.top, 300.);
        // Over the key next to it, a little higher: lifted over the first.
        let second = lift(&[first], 120., 40., 295., 18.);
        assert_eq!(second.top, 282.);
        // Over the first two: over both.
        let third = lift(&[first, second], 110., 40., 300., 18.);
        assert_eq!(third.top, 264.);
        // Apart from them: where it is.
        let apart = lift(&[first, second], 200., 40., 300., 18.);
        assert_eq!(
            apart,
            Place {
                left: 200.,
                top: 300.,
                wide: 40.
            }
        );
    }

    fn judged(grade: Grade, key: u8, note: Option<usize>) -> Judgement {
        Judgement {
            grade,
            key,
            note,
            measure: 0,
            pass: 0,
            offset_ms: None,
            timed: true,
            speed: 1.,
            at_ms: 0.,
        }
    }

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn a_flash_fades_and_rises_over_its_life() {
        let start = Instant::now();
        let flash = Flash {
            grade: Grade::Good,
            key: 60,
            note: Some(0),
            at: start,
            seed: 0,
            light: false,
            won: None,
        };
        assert_eq!(flash.strength(start), 1.);
        assert_eq!(flash.rise(start), 0.);
        let half = start + FLASH / 2;
        assert!((flash.strength(half) - 0.75).abs() < 1e-3);
        assert!((flash.rise(half) - 0.75).abs() < 1e-3);
        let end = start + FLASH;
        assert_eq!((flash.strength(end), flash.rise(end)), (0., 1.));
        assert!(!flash.shown(end));
    }

    #[test]
    fn a_note_and_a_key_show_their_latest_judgement_until_it_fades() {
        let start = Instant::now();
        let mut flashes = Flashes::default();
        flashes.add(&judged(Grade::Late, 60, Some(3)), start);
        flashes.add(&judged(Grade::Wrong, 60, None), start + 100 * MS);
        let now = start + 200 * MS;
        assert_eq!(flashes.on_note(3, now).unwrap().grade, Grade::Late);
        assert_eq!(flashes.on_key(60, now).unwrap().grade, Grade::Wrong);
        assert_eq!(flashes.on_key(62, now), None);
        // The wrong key has no note.
        assert_eq!(flashes.on_note(0, now), None);
        assert!(flashes.any(now));
        let gone = start + 100 * MS + FLASH;
        assert!(!flashes.any(gone));
        assert_eq!(flashes.on_key(60, gone), None);
    }

    #[test]
    fn a_chord_judged_alike_is_one_word() {
        let start = Instant::now();
        let mut flashes = Flashes::default();
        flashes.add(&judged(Grade::Perfect, 64, Some(1)), start);
        flashes.add(&judged(Grade::Perfect, 60, Some(0)), start + 10 * MS);
        flashes.add(&judged(Grade::Good, 67, Some(2)), start + 20 * MS);
        // A second perfect chord, later: a word of its own.
        flashes.add(&judged(Grade::Perfect, 72, Some(3)), start + 300 * MS);
        let words = flashes.words(start + 300 * MS);
        let said: Vec<(Grade, u8, u8)> = words.iter().map(|w| (w.grade, w.low, w.high)).collect();
        assert_eq!(
            said,
            [
                (Grade::Perfect, 60, 64),
                (Grade::Good, 67, 67),
                (Grade::Perfect, 72, 72)
            ]
        );
        assert_eq!(words[0].flash.at, start);
    }

    #[test]
    fn a_right_key_says_what_it_earned_while_the_music_waits() {
        let start = Instant::now();
        let mut flashes = Flashes::default();
        let mut said = Vec::new();
        let mut judgements = Vec::new();
        for n in 0..12u32 {
            let judgement = Judgement {
                timed: false,
                at_ms: f64::from(n) * 500.,
                ..judged(Grade::Perfect, 60, None)
            };
            let at = start + n * 500 * MS;
            flashes.add(&judgement, at);
            judgements.push(judgement);
            said.push(flashes.newest(at).next().unwrap().says());
        }
        assert_eq!(said[..3], ["+50", "+100", "+150"]);
        assert_eq!(said[9..], ["+500"; 3], "ten times at most");
        // They are the points counted.
        let points: u64 = said
            .iter()
            .map(|won| won[1..].parse::<u64>().unwrap())
            .sum();
        let standing = crate::tally::Tally::of(&judgements).standing();
        assert_eq!(points, standing.score);
        // A wrong key and one that is timed say how they were.
        let now = start + 6_000 * MS;
        flashes.add(&judged(Grade::Good, 62, None), now);
        assert_eq!(
            flashes.newest(now).next().unwrap().says(),
            Grade::Good.word()
        );
    }

    #[test]
    fn a_row_keeps_its_light_as_long_as_keys_come_and_loses_it_with_a_mistake() {
        let start = Instant::now();
        let mut flashes = Flashes::default();
        let at = |grade, n: u32| Judgement {
            at_ms: f64::from(n) * 500.,
            ..judged(grade, 60, None)
        };
        for n in 0..5 {
            let now = start + n * 500 * MS;
            flashes.add(&at(Grade::Good, n), now);
            let lit = flashes.row(now).map(|(count, _)| count);
            assert_eq!(lit, (n + 1 >= ROW_LIT).then_some(n + 1));
        }
        let last = start + 2_000 * MS;
        assert!(flashes.row(last + 890 * MS).is_some());
        assert!(flashes.any(last + 890 * MS), "frames are still wanted");
        assert!(flashes.row(last + ROW).is_none() && !flashes.any(last + ROW));
        flashes.add(&at(Grade::Wrong, 5), last + 100 * MS);
        assert_eq!(flashes.row(last + 100 * MS), None);
    }

    /// The steps said for `run`, each judgement its grade, its pass, its moment in the piece and
    /// when it is said, in ms; and that the count is the tally's at the end.
    fn steps(run: &[(Grade, u32, f64, u32)]) -> Vec<&'static str> {
        let start = Instant::now();
        let mut flashes = Flashes::default();
        let mut said = Vec::new();
        let mut judgements = Vec::new();
        for &(grade, pass, at_ms, ms) in run {
            let judgement = Judgement {
                pass,
                at_ms,
                ..judged(grade, 60, None)
            };
            let at = start + ms * MS;
            flashes.add(&judgement, at);
            judgements.push(judgement);
            said.extend(
                flashes
                    .step(at)
                    .filter(|step| step.at == at)
                    .map(|step| step.text),
            );
        }
        let standing = crate::tally::Tally::of(&judgements).standing();
        assert_eq!(flashes.combo.count, standing.combo);
        said
    }

    #[test]
    fn a_combo_says_its_steps_once_each_and_starts_again_after_a_miss() {
        let hit = |n: u32| (Grade::Perfect, 0, f64::from(n) * 200., n * 200);
        let mut run: Vec<_> = (0..30).map(hit).collect();
        assert_eq!(steps(&run), ["10 in a row", "25 in a row"]);
        // The loop came round: the combo goes on.
        run.extend((0..25).map(|n| (Grade::Late, 1, f64::from(n) * 200., 6_000 + n * 200)));
        assert_eq!(steps(&run), ["10 in a row", "25 in a row", "50 in a row"]);
        run.push((Grade::Wrong, 1, 5_100., 11_100));
        run.extend((26..37).map(|n| (Grade::Good, 1, f64::from(n) * 200., 6_000 + n * 200)));
        assert_eq!(
            steps(&run),
            ["10 in a row", "25 in a row", "50 in a row", "10 in a row"]
        );
    }

    #[test]
    fn a_miss_said_late_leaves_the_notes_struck_after_it_in_the_combo() {
        let hit = |n: u32| (Grade::Perfect, 0, f64::from(n) * 100., n * 100);
        // The note at 900 is missed, said after those at 1000 to 1200 were struck.
        let mut run: Vec<_> = (0..13).filter(|n| *n != 9).map(hit).collect();
        assert_eq!(steps(&run), ["10 in a row"]);
        run.push((Grade::Missed, 0, 900., 1_250));
        run.extend((13..20).map(hit));
        assert_eq!(steps(&run), ["10 in a row", "10 in a row"]);
    }

    #[test]
    fn a_combo_goes_on_after_the_clock_stopped() {
        // Two notes 20 ms apart in the piece, the later one struck two seconds before the other: a
        // chord spread under the wait, or a pause between the two.
        let mut run: Vec<_> = (0..8u32)
            .map(|n| (Grade::Perfect, 0, f64::from(n) * 100., n * 100))
            .collect();
        run.push((Grade::Perfect, 0, 920., 900));
        run.push((Grade::Perfect, 0, 900., 2_900));
        assert_eq!(steps(&run), ["10 in a row"]);
    }

    #[test]
    fn a_step_is_said_no_more_once_the_combo_is_broken() {
        let start = Instant::now();
        let mut flashes = Flashes::default();
        let at = |grade, n: u32| Judgement {
            at_ms: f64::from(n) * 50.,
            ..judged(grade, 60, None)
        };
        for n in 0..10 {
            flashes.add(&at(Grade::Perfect, n), start + n * 50 * MS);
        }
        let now = start + 500 * MS;
        assert!(flashes.step(now).is_some());
        flashes.add(&at(Grade::Wrong, 10), now);
        assert_eq!(flashes.step(now), None);
    }

    #[test]
    fn a_key_repeated_fast_does_not_light_up_each_time() {
        let start = Instant::now();
        let mut flashes = Flashes::default();
        let mut lights = 0;
        for n in 0..20 {
            let now = start + n * 100 * MS;
            flashes.add(&judged(Grade::Perfect, 60, None), now);
            lights += u32::from(flashes.newest(now).next().unwrap().light);
        }
        // Every 400 ms of two seconds.
        assert_eq!(lights, 5);
        // Another key has its own.
        let now = start + 1_950 * MS;
        flashes.add(&judged(Grade::Perfect, 62, None), now);
        assert!(flashes.newest(now).next().unwrap().light);
    }

    #[test]
    fn a_piece_played_again_counts_from_nothing() {
        let start = Instant::now();
        let mut flashes = Flashes::default();
        let hit = |n: u32| Judgement {
            at_ms: f64::from(n) * 200.,
            ..judged(Grade::Perfect, 60, None)
        };
        for n in 0..8 {
            flashes.add(&hit(n), start + n * 200 * MS);
        }
        for n in 0..3 {
            flashes.add(&hit(n), start + (5_000 + n * 200) * MS);
        }
        assert_eq!(flashes.combo.count, 3);
    }

    #[test]
    fn what_has_faded_is_let_go_and_never_too_many_are_kept() {
        let start = Instant::now();
        let mut flashes = Flashes::default();
        flashes.add(&judged(Grade::Missed, 50, Some(0)), start);
        flashes.add(&judged(Grade::Perfect, 52, Some(1)), start + FLASH);
        assert_eq!(flashes.shown.len(), 1);
        for n in 0..200 {
            flashes.add(&judged(Grade::Good, 60, Some(n)), start + FLASH);
        }
        assert_eq!(flashes.shown.len(), KEPT);
    }

    #[test]
    fn each_grade_has_a_colour_of_the_palette() {
        let p = crate::theme::nocturne(gpui_design_system::theme::Shade::Dark);
        let inks = Inks::of(&p);
        assert_eq!(inks.get(Grade::Perfect), hex(theme::HIT));
        assert_eq!(inks.get(Grade::Good), p.ok);
        assert_eq!(inks.get(Grade::Late), p.wait);
        assert_eq!(inks.get(Grade::Missed), p.faint);
        assert_eq!(inks.get(Grade::Wrong), p.fail);
    }
}
