//! How long the right keys are held (design §5.2), pure: a note struck right earns a bonus while its key
//! stays down, up to its written length. The transport (`transport.rs`) tells it the keys and the time;
//! what it says goes to the tally (`tally.rs`), which makes points of it.
//!
//! - **The time** is the player's, at the speed chosen: at 50 %, a note is held twice as long. It counts
//!   while the piece plays, and where the music waits for the player too. A pause stops it, and it goes
//!   on with the piece, the key still down.
//! - **A key** holds the notes it was judged for, from the moment it was struck until it is let go.
//!   Pressed again for no note, it holds nothing.
//! - **Too short** to be held ([`LEAST_MS`]), a note earns no bonus.
//! - **The loop's seam** changes nothing: the key is still down, up to its note's length. A seek ends
//!   every hold: the notes are no longer where the piece is. At the piece's
//!   end the time stops: a last note struck late is held a little less than in full.
//! - **The pedal** is not heard here.
//!
//! What is let go early is less of a bonus and nothing else: the judge knows nothing of it.

use std::time::Instant;

use crate::clock::one_wrap;
use crate::judge::Grade;

/// A note held for its written length, in thousandths of it.
pub const FULL: u32 = 1_000;

/// The shortest note that is held, in ms of real time at the speed it is played: under it, the press alone
/// counts. A default, to be judged by playing.
pub const LEAST_MS: f64 = 400.;

/// The clock, as the holds are told it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Now {
    pub at: Instant,
    pub playing: bool,
    /// Where the piece stands, in ms.
    pub ms: f64,
    /// The speed's factor, 0.25 to 1.
    pub speed: f64,
    /// The clock's counter of seeks.
    pub seeks: u32,
}

/// A note struck right.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Struck {
    /// The place of its judgement in the run.
    pub judged: usize,
    pub key: u8,
    /// Its place in the timeline.
    pub note: usize,
    pub grade: Grade,
    /// Its written length, in ms of the piece.
    pub length_ms: f64,
}

/// A note held now, as it is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Held {
    pub note: usize,
    pub key: u8,
    pub grade: Grade,
}

#[derive(Clone, Copy, Debug)]
struct Hold {
    of: Struck,
    /// When its key was struck.
    struck: Instant,
    /// Until when its time is counted, and that time, in ms of the piece.
    until: Instant,
    held_ms: f64,
    over: bool,
}

impl Hold {
    fn share(&self) -> u32 {
        let share = (self.held_ms / self.of.length_ms).clamp(0., 1.);
        (share * f64::from(FULL)) as u32
    }
}

/// The notes held now.
#[derive(Clone, Debug, Default)]
pub struct Holds {
    holds: Vec<Hold>,
    /// The clock as it was last told.
    seen: Option<Now>,
}

impl Holds {
    /// The key of a note was struck at `at`, the clock being as `now` says. A key struck again holds its
    /// notes of before no more; those struck by one press (a unison) are held together.
    pub fn start(&mut self, of: Struck, at: Instant, now: Now) {
        self.look(now);
        for hold in &mut self.holds {
            hold.over |= hold.of.key == of.key && hold.struck != at;
        }
        // Struck once the clock was stopped, it has no time to be held.
        if !now.playing || of.length_ms / now.speed < LEAST_MS {
            return;
        }
        self.holds.push(Hold {
            of,
            struck: at,
            until: at,
            held_ms: 0.,
            over: false,
        });
    }

    /// Time moves on. It counts from one look to the next when the piece played at both; when it stopped
    /// or started between the two, for as long as it moved.
    pub fn look(&mut self, now: Now) {
        let seen = self.seen.replace(now);
        let sent =
            seen.is_some_and(|seen| seen.seeks != now.seeks && !one_wrap(seen.seeks, now.seeks));
        let most = seen.map_or(0., |seen| match (seen.playing, now.playing) {
            (true, true) => f64::INFINITY,
            (false, false) => 0.,
            _ => (now.ms - seen.ms).max(0.),
        });
        for hold in self.holds.iter_mut().filter(|hold| !hold.over) {
            hold.over |= sent;
            if !sent {
                hold.held_ms += (ms_between(hold.until, now.at) * now.speed).min(most);
            }
            hold.until = hold.until.max(now.at);
        }
    }

    /// `key` was let go at `at`, the clock just looked at: the share goes back to what it was then. Not once
    /// the note was held in full and forgotten, nor once the piece stopped: a tick at most, unless the
    /// window was late.
    pub fn let_go(&mut self, key: u8, at: Instant) {
        let Some(seen) = self.seen else {
            return;
        };
        let mine = |hold: &&mut Hold| hold.of.key == key && !hold.over;
        for hold in self.holds.iter_mut().filter(mine) {
            if seen.playing {
                let ms = ms_between(hold.until, at) - ms_between(at, hold.until);
                hold.held_ms = (hold.held_ms + ms * seen.speed).max(0.);
            }
            hold.over = true;
        }
    }

    /// How much of its length each note was held, in thousandths ([`FULL`]), by the place of its
    /// judgement. Those let go, or held in full, are said once and forgotten.
    pub fn tell(&mut self) -> Vec<(usize, u32)> {
        let holds = self.holds.iter();
        let told = holds.map(|hold| (hold.of.judged, hold.share())).collect();
        self.holds.retain(|hold| !hold.over && hold.share() < FULL);
        told
    }

    /// The notes still held.
    pub fn held(&self) -> impl Iterator<Item = Held> + '_ {
        let held = self.holds.iter().filter(|hold| !hold.over);
        held.map(|hold| Held {
            note: hold.of.note,
            key: hold.of.key,
            grade: hold.of.grade,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.holds.is_empty()
    }
}

/// How long after `from` is `to`, in ms; 0 when it is before.
fn ms_between(from: Instant, to: Instant) -> f64 {
    to.saturating_duration_since(from).as_secs_f64() * 1e3
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// Its quarters are whole in binary: no share is a rounding away.
    const LONG_MS: f64 = 1_000.;

    /// The keys and the clock told to the holds, by ms since the start.
    struct Played {
        start: Instant,
        now: Now,
        holds: Holds,
        struck: usize,
        /// The last share said of each judgement.
        shares: Vec<u32>,
    }

    impl Played {
        fn new() -> Self {
            let start = Instant::now();
            Self {
                start,
                now: Now {
                    at: start,
                    playing: true,
                    ms: 0.,
                    speed: 1.,
                    seeks: 0,
                },
                holds: Holds::default(),
                struck: 0,
                shares: Vec::new(),
            }
        }

        fn at(&self, ms: u64) -> Instant {
            self.start + Duration::from_millis(ms)
        }

        fn strike(&mut self, key: u8, length_ms: f64, ms: u64) {
            self.now.at = self.at(ms);
            let of = Struck {
                judged: self.struck,
                key,
                note: 10 + self.struck,
                grade: Grade::Good,
                length_ms,
            };
            self.struck += 1;
            self.shares.push(0);
            self.holds.start(of, self.now.at, self.now);
        }

        fn look(&mut self, ms: u64) {
            self.now.at = self.at(ms);
            self.holds.look(self.now);
            self.tell();
        }

        fn let_go(&mut self, key: u8, ms: u64) {
            self.look(ms);
            self.holds.let_go(key, self.now.at);
            self.tell();
        }

        fn tell(&mut self) {
            for (judged, share) in self.holds.tell() {
                self.shares[judged] = share;
            }
        }

        fn held(&self) -> Vec<(usize, u8)> {
            self.holds.held().map(|it| (it.note, it.key)).collect()
        }
    }

    #[test]
    fn a_key_held_counts_up_to_its_note_s_length_and_no_further() {
        let mut it = Played::new();
        it.strike(60, LONG_MS, 0);
        let mut said = Vec::new();
        for ms in [250, 500, 750, 1_000, 5_000] {
            it.look(ms);
            said.push((it.shares[0], it.held().len()));
        }
        assert_eq!(
            said,
            [(250, 1), (500, 1), (750, 1), (FULL, 0), (FULL, 0)],
            "it glows until its length is held"
        );
        it.let_go(60, 6_000);
        assert_eq!(it.shares, [FULL]);
    }

    #[test]
    fn a_key_let_go_early_keeps_the_share_it_was_held() {
        let mut it = Played::new();
        it.strike(60, LONG_MS, 0);
        it.look(250);
        it.let_go(60, 500);
        assert_eq!((it.shares[0], it.held()), (500, vec![]));
        it.look(1_000);
        assert_eq!(it.shares, [500], "nothing more once it is up");
    }

    #[test]
    fn a_release_read_late_counts_from_when_it_came() {
        let mut it = Played::new();
        it.strike(60, LONG_MS, 0);
        it.look(750);
        it.holds.let_go(60, it.at(500));
        it.tell();
        assert_eq!(it.shares, [500]);
    }

    #[test]
    fn a_note_too_short_is_not_held_at_the_speed_it_is_played() {
        let (short, speeds) = (LEAST_MS - 1., [1., 0.5]);
        let held = speeds.map(|speed| {
            let mut it = Played::new();
            it.now.speed = speed;
            it.strike(60, short, 0);
            it.look(5_000);
            it.shares[0]
        });
        assert_eq!(held, [0, FULL]);
        let mut it = Played::new();
        it.strike(60, LEAST_MS, 0);
        assert_eq!(it.held().len(), 1, "the shortest there is");
    }

    #[test]
    fn slower_a_note_is_held_longer() {
        let mut it = Played::new();
        it.now.speed = 0.5;
        it.strike(60, LONG_MS, 0);
        it.look(1_000);
        assert_eq!(it.shares, [500]);
        it.look(2_000);
        assert_eq!(it.shares, [FULL]);
    }

    #[test]
    fn a_key_pressed_again_for_no_note_holds_nothing() {
        let mut it = Played::new();
        it.strike(60, LONG_MS, 0);
        it.let_go(60, 250);
        // Down again at 300, which no judgement says: only the clock goes on.
        it.look(900);
        it.let_go(60, 1_000);
        assert_eq!(it.shares, [250]);
    }

    #[test]
    fn two_notes_of_a_key_in_a_row_are_held_each_on_its_own() {
        for let_go_between in [true, false] {
            let mut it = Played::new();
            it.strike(60, LONG_MS, 0);
            it.look(500);
            if let_go_between {
                it.let_go(60, 500);
            }
            it.strike(60, LONG_MS, 500);
            it.look(750);
            assert_eq!(it.shares, [500, 250], "let go between: {let_go_between}");
            assert_eq!(it.held(), [(11, 60)]);
        }
    }

    #[test]
    fn one_press_for_two_notes_holds_both() {
        let mut it = Played::new();
        it.strike(60, LONG_MS, 0);
        it.strike(60, 2. * LONG_MS, 0);
        it.look(500);
        assert_eq!(it.shares, [500, 250]);
        it.let_go(60, 1_000);
        assert_eq!(it.shares, [FULL, 500]);
    }

    #[test]
    fn the_keys_of_a_chord_are_let_go_one_by_one() {
        let mut it = Played::new();
        it.strike(60, LONG_MS, 0);
        it.strike(64, LONG_MS, 0);
        it.let_go(60, 250);
        assert_eq!(it.held(), [(11, 64)]);
        it.look(1_000);
        assert_eq!(it.shares, [250, FULL]);
    }

    #[test]
    fn the_seam_of_a_repeat_changes_nothing_and_a_seek_ends_the_hold() {
        for (seeks, share) in [(1, 750), (2, 500)] {
            let mut it = Played::new();
            it.strike(60, LONG_MS, 0);
            it.look(500);
            it.now.seeks = seeks;
            it.look(750);
            assert_eq!(it.shares, [share], "{seeks} seeks");
            assert_eq!(it.held().is_empty(), seeks == 2);
        }
    }

    #[test]
    fn a_pause_counts_nothing_and_the_key_still_down_goes_on_after_it() {
        let mut it = Played::new();
        it.strike(60, LONG_MS, 0);
        it.look(250);
        it.now.playing = false;
        it.look(500);
        it.look(10_000);
        assert_eq!((it.shares[0], it.held().len()), (250, 1));
        it.now.playing = true;
        it.look(10_010);
        assert_eq!(it.shares, [250], "it has not moved yet");
        it.look(10_260);
        assert_eq!(it.shares, [500]);
    }

    #[test]
    fn the_piece_stopped_between_two_looks_counts_for_as_long_as_it_moved() {
        let mut it = Played::new();
        it.strike(60, LONG_MS, 0);
        it.look(500);
        it.now.ms = 250.;
        it.now.playing = false;
        it.look(1_000);
        assert_eq!(it.shares, [750], "as at the end of the piece");
    }

    #[test]
    fn a_key_struck_once_the_piece_is_stopped_is_not_held() {
        let mut it = Played::new();
        it.now.playing = false;
        it.strike(60, LONG_MS, 0);
        assert!(it.holds.is_empty());
    }

    #[test]
    fn a_key_let_go_on_a_pause_earns_no_more() {
        let mut it = Played::new();
        it.strike(60, LONG_MS, 0);
        it.look(250);
        it.now.playing = false;
        it.let_go(60, 5_000);
        it.now.playing = true;
        it.look(6_000);
        it.look(7_000);
        assert_eq!((it.shares[0], it.held().len()), (250, 0));
    }
}
