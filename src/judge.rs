//! The judge (design §5.1): each note the player owes is judged once, by the timing of the key
//! struck for it; a key struck where no note is owed is wrong.
//!
//! | Judgement | Timing, in real time |
//! |---|---|
//! | perfect | within ±50 ms |
//! | good | within ±120 ms |
//! | late | 120 to 250 ms after |
//! | missed | not struck within 250 ms |
//!
//! - **The notes owed** are those of the hands the player plays ([`expected`]), each judged on its
//!   own: a chord is its notes. A key goes to the earliest note of that key whose window holds it,
//!   unless it is not perfect for it and lands in a later note's perfect window: so a player a
//!   little late on a fast repeated key is late on each note, not early on the next. Notes of one
//!   key within [`UNISON_MS`] of each other (two staves in unison) are one key on the piano: one
//!   strike judges them all.
//! - **Speed**: the windows are real time, as the wait's early tolerance is (`practice.rs`): at
//!   50 % they cover half as much of the piece. Each judgement keeps the speed it was made at.
//! - **Latency** (measured in the settings, `latency.rs`): a key is taken as struck that much real
//!   time before it arrived.
//! - **Wait**: while the clock waits for the player there is no timing: a key of a note owed is
//!   perfect, from as early as the wait takes it ([`EARLY_MS`]); any other is wrong, but for a key
//!   of a note struck already that the wait asks to be struck again (its chord was not all down at
//!   once), which is not judged. The latency is not taken away there, as the wait does not take it
//!   away either. Each judgement says whether it was timed.
//! - **Passes**: the judge follows the clock's counter of seeks. A wrap of the loop goes on along
//!   one line: the next pass's notes come after the last pass's, so a key struck just before the
//!   seam can be early for the first note after it, and one struck just after late for the last
//!   note before it. A loop of several spans (`clock.rs`) wraps at the end of each into the next:
//!   each span played is a pass. Any other change is a seek, and starts a pass afresh from where the clock
//!   stands (a little before, within its measure, for a seek seen a frame late); the notes it left
//!   unjudged are not judged: the player was not given them. Each pass owes its notes again. The
//!   judge's first moment, and a loop changed without a seek, start from where the clock stands:
//!   what is behind was not owed, or was judged already. Each pass of a loop is a [`Lap`], from which the
//!   rounds without a mistake are counted ([`Live::rounds`]); a change of the loop, the speed or the wait
//!   starts them again.
//! - **Missed** is said once a note's late window has closed, and [`GRACE_MS`] more: a key is read
//!   by the window a little after it arrived, and must not find its note missed already. When the
//!   clock has stopped at the end of the piece, what is still owed is missed: a piece that ends
//!   right after its last note (a MIDI file's often does) cuts that note's late window short.
//! - **Between two passages** (`passage_change.rs`): while the notes of the next one move into place, a
//!   key that is for no note is not judged at all; one for a note is, but good where it would be late.
//! - **Early**: a key struck before the windows of the next note of that key, by no more than late is
//!   after them (250 ms before it at most), is wrong as any other, and its note is still owed; the run
//!   says which it was struck too early for ([`Run::early`]), for the practice sessions (`sessions.rs`).
//! - **Runs**: the piece played again after its end starts a new [`Run`]; the one before is kept
//!   ([`Judge::finished`]).
//!
//! The judgements of a run are in the order they were made, not in the order of the piece: a miss
//! is said some 350 ms after its note, after keys struck for later notes. What needs the piece's
//! order (a combo) sorts by pass, then moment.
//!
//! The judge itself ([`Judge`]) is pure: it is told [`Moment`]s read from the clock and the keys
//! struck, and keeps the run's judgements. [`Live`] feeds it from a piece's clock; the audio
//! callback has nothing to do with it.

use std::collections::VecDeque;
use std::time::Instant;

use serde::{Deserialize, Serialize};

use crate::clock::{self, Clock, Spans, Wait};
use crate::midi_in::Played;
use crate::practice::{EARLY_MS, Playing};
use crate::rounds::Rounds;
use crate::timeline::{Hand, Timeline};

/// Notes of one key starting this close, in ms of the piece, are struck as one.
pub const UNISON_MS: f64 = 30.;

/// How long, in real time, a note's late window stays open for a key read late.
pub const GRACE_MS: f64 = 100.;

/// How far before where a seek is first seen its pass starts, in real time: a seek is seen at
/// the next frame or key, the clock moved on meanwhile. Never before the measure it lands in.
const SEEK_SLACK_MS: f64 = 150.;

/// How far from a moment of the piece the clock may stand when it was sent there, in ms: it counts
/// whole microseconds.
const CLOCK_ROUNDING_MS: f64 = 0.001;

/// How far ahead of the clock the notes are made owed, in ms of the piece: more than any early
/// window, the latency taken away included.
const AHEAD_MS: f64 = 2000.;

/// What the game says of a note owed, or of a key struck where none was.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Grade {
    Perfect,
    Good,
    Late,
    Missed,
    Wrong,
}

impl Grade {
    fn index(self) -> usize {
        match self {
            Grade::Perfect => 0,
            Grade::Good => 1,
            Grade::Late => 2,
            Grade::Missed => 3,
            Grade::Wrong => 4,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Grade::Perfect => "Perfect",
            Grade::Good => "Good",
            Grade::Late => "Late",
            Grade::Missed => "Missed",
            Grade::Wrong => "Wrong",
        }
    }
}

/// The windows of the judgements, in ms of real time on either side of a note (design §5.1;
/// §11 lists them as defaults to confirm).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Windows {
    /// Within it, early or late: perfect.
    pub perfect_ms: f64,
    /// Within it, early or late: good. Earlier than it, a key is for no note.
    pub good_ms: f64,
    /// Later than good and within it: late. Later than it: the note is missed.
    pub late_ms: f64,
}

impl Windows {
    pub const DEFAULT: Windows = Windows {
        perfect_ms: 50.,
        good_ms: 120.,
        late_ms: 250.,
    };

    /// The grade of a key struck `offset_ms` of real time after its note (before it when
    /// negative); none outside the windows. Each edge belongs to the better grade.
    pub fn grade(&self, offset_ms: f64) -> Option<Grade> {
        let distance = offset_ms.abs();
        if distance <= self.perfect_ms {
            Some(Grade::Perfect)
        } else if distance <= self.good_ms {
            Some(Grade::Good)
        } else if offset_ms > 0. && offset_ms <= self.late_ms {
            Some(Grade::Late)
        } else {
            None
        }
    }
}

/// A note the player owes: one of his hands'.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Expected {
    /// Its place in [`Timeline::notes`].
    pub note: usize,
    pub key: u8,
    pub on_ms: f64,
    pub measure: u32,
}

/// The notes of `timeline` the player owes when he plays `playing`, by time; none when he
/// listens.
pub fn expected(timeline: &Timeline, playing: Playing) -> Vec<Expected> {
    let plays = |hand: Hand| match playing {
        Playing::Listen => false,
        Playing::Right => hand == Hand::Right,
        Playing::Left => hand == Hand::Left,
        Playing::Both => true,
    };
    timeline
        .notes()
        .iter()
        .enumerate()
        .filter(|(_, note)| plays(note.hand))
        .map(|(note, n)| Expected {
            note,
            key: n.key,
            on_ms: n.on_ms,
            measure: n.measure,
        })
        .collect()
}

/// Where the clock stands when the judge is told something, as read from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moment {
    /// The clock's counter of seeks: one more is a wrap of the loop, any other change a seek.
    pub seeks: u32,
    /// Where the piece stands, in ms of its own tempo.
    pub ms: f64,
    /// The position the clock published last, which `ms` was read from: `ms` may stand at the
    /// end of a span of the loop, held there until the wrap, where the clock still plays that
    /// span. Which span a pass plays, and its measure, are read from it.
    pub published_ms: f64,
    /// The speed's factor, 0.25 to 1.
    pub speed: f64,
    /// Whether the clock waits for the player: no timing.
    pub wait: bool,
    /// Whether the clock plays: stopped at the end of the piece, it has ended.
    pub playing: bool,
}

/// What the judge said of one note owed, or of one key struck for none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Judgement {
    pub grade: Grade,
    pub key: u8,
    /// The note judged, by its place in [`Timeline::notes`]; none for a wrong key.
    pub note: Option<usize>,
    /// The note's measure, or the measure the wrong key was struck in.
    pub measure: u32,
    /// The pass of the run it was made in: 0 the first, one more at each wrap of the loop or seek.
    pub pass: u32,
    /// How far after its note the key was struck, in ms of real time, the latency taken away
    /// (before it when negative); none for a note missed, a wrong key, and untimed.
    pub offset_ms: Option<f64>,
    /// Whether timing applied: false while the clock waited for the player.
    pub timed: bool,
    /// The speed's factor it was made at, 0.25 to 1.
    pub speed: f64,
    /// Where in the piece, in ms: the note's moment, or where the wrong key was struck.
    pub at_ms: f64,
}

/// The note a wrong key was struck too early for ([`Run::early`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Early {
    /// Its place in [`Timeline::notes`], its measure, its pass and its moment, in ms of the piece.
    pub note: usize,
    pub measure: u32,
    pub pass: u32,
    pub at_ms: f64,
    /// How far before it the key was struck, as [`Judgement::offset_ms`]: negative.
    pub offset_ms: f64,
}

/// The judgements of a run, in the order they were made (see the module), and how many of each
/// grade.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    judgements: Vec<Judgement>,
    /// By the place of their judgement, in order.
    early: Vec<(usize, Early)>,
    counts: [usize; 5],
    waited: bool,
    again: bool,
}

impl Run {
    pub fn judgements(&self) -> &[Judgement] {
        &self.judgements
    }

    #[cfg(test)]
    pub fn count(&self, grade: Grade) -> usize {
        self.counts[grade.index()]
    }

    pub fn is_empty(&self) -> bool {
        self.judgements.is_empty()
    }

    /// The note the wrong key of the judgement `at` was struck too early for, if it was. It changes
    /// nothing of what is said, counted or kept of the run: the key is wrong, and its note is owed.
    pub fn early(&self, at: usize) -> Option<&Early> {
        let found = self.early.binary_search_by_key(&at, |(of, _)| *of).ok()?;
        Some(&self.early[found].1)
    }

    /// Whether the clock could wait for the player during it, even for a part of it: the music may
    /// have stood at a chord that was judged once the wait was off.
    pub fn waited(&self) -> bool {
        self.waited
    }

    /// Whether a note was judged more than once: a passage looped, or gone back to.
    pub fn again(&self) -> bool {
        self.again
    }

    fn push(&mut self, judgement: Judgement) {
        self.waited |= !judgement.timed;
        self.counts[judgement.grade.index()] += 1;
        self.judgements.push(judgement);
    }
}

/// A pass of a loop, for the rounds it makes (`rounds.rs`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lap {
    /// As [`Judgement::pass`].
    pub pass: u32,
    /// The span it plays, by its place in the loop.
    pub span: usize,
    /// Whether it plays that span from its start.
    pub whole: bool,
    /// Whether the clock came to it from the end of the span before.
    pub wrapped: bool,
    /// How many notes its span owes.
    pub owed: usize,
}

/// A note owed in one pass: its place in the judge's notes, and its moment on the judge's line.
#[derive(Clone, Copy, Debug)]
struct Owed {
    index: usize,
    due: f64,
    pass: u32,
    /// Not struck, it is no miss: its bar was taken out of the loop while it was still to be struck.
    forgiven: bool,
}

/// The notes still to be struck as the loop is edited, their moments as the piece counts them, and where
/// it stood ([`Judge::hold_open`]).
#[derive(Clone, Debug, Default)]
struct Held {
    owed: Vec<Owed>,
    ms: f64,
}

/// Where the notes owed are made next: the next of the judge's notes, the shift of its pass's
/// moments onto the line, that pass, the moment of the piece the pass ends at (the end of its
/// span of the loop, when it wraps there), and that span.
#[derive(Clone, Copy, Debug)]
struct Next {
    index: usize,
    shift: f64,
    pass: u32,
    end: f64,
    span: Option<usize>,
}

/// Judges the keys struck against the notes owed (see the module).
///
/// Its line is the piece's time laid end to end across the wraps of the loop: a moment of the
/// clock's current pass is at `ms + shift` on it.
pub struct Judge {
    /// By time.
    expected: Vec<Expected>,
    /// Where each measure starts, in ms; the first is 0.
    measures: Vec<f64>,
    end_ms: f64,
    windows: Windows,
    /// Taken away from each key, in ms of real time.
    latency_ms: f64,
    /// The loop's spans, start and end in ms, sorted; none plays on.
    looped: Vec<(f64, f64)>,
    /// The span of the loop the clock's pass plays on to the end of.
    span: Option<usize>,
    /// What the last wrap added to the shift: a wrong key read after it but struck before it is
    /// put back where it was.
    seam: Option<f64>,
    /// The loop changed since the last moment: a pass starts afresh.
    loop_changed: bool,
    /// The passes of the loop, since it, the speed or the wait last changed, by pass.
    laps: Vec<Lap>,
    /// The speed and the wait of the last moment.
    by: Option<(f64, bool)>,
    /// The clock's counter of seeks last seen; none before the first moment.
    seeks: Option<u32>,
    started: bool,
    /// The clock stopped at the end of the piece: what comes next is another run.
    ended: bool,
    pass: u32,
    /// See [`Judge::played`].
    played: Option<u32>,
    shift: f64,
    /// By moment on the line.
    owed: VecDeque<Owed>,
    /// The notes struck lately, for a key the wait asks to be struck again.
    struck: VecDeque<Owed>,
    /// See [`Judge::hold_open`]; none but between the two moments around an edit.
    held: Held,
    next: Next,
    /// How long before the moment told the piece is still, not started yet, in ms of the piece
    /// ([`Judge::before_it_starts`]).
    lead_ms: f64,
    /// Where the pass under way started, when it was so: a key struck before then is never a mistake.
    led_from: Option<f64>,
    /// Whether each of `expected` was judged in this run.
    said: Vec<bool>,
    run: Run,
    finished: Option<Run>,
    /// How many runs ended: told apart in [`Judge::at`].
    runs: u64,
}

impl Judge {
    /// `measures` the start of each measure in ms, `end_ms` the piece's length, `latency_ms`
    /// what the settings measured.
    pub fn new(
        mut expected: Vec<Expected>,
        mut measures: Vec<f64>,
        end_ms: f64,
        windows: Windows,
        latency_ms: f64,
    ) -> Self {
        expected.sort_by(|a, b| a.on_ms.total_cmp(&b.on_ms));
        measures.sort_by(f64::total_cmp);
        if measures.first().is_none_or(|&first| first > 0.) {
            measures.insert(0, 0.);
        }
        Self {
            said: vec![false; expected.len()],
            expected,
            measures,
            end_ms,
            windows,
            latency_ms: if latency_ms.is_finite() {
                latency_ms
            } else {
                0.
            },
            looped: Vec::new(),
            span: None,
            seam: None,
            loop_changed: false,
            laps: Vec::new(),
            by: None,
            seeks: None,
            started: false,
            ended: false,
            pass: 0,
            played: None,
            shift: 0.,
            owed: VecDeque::new(),
            struck: VecDeque::new(),
            held: Held::default(),
            next: Next {
                index: 0,
                shift: 0.,
                pass: 0,
                end: f64::INFINITY,
                span: None,
            },
            lead_ms: 0.,
            led_from: None,
            run: Run::default(),
            finished: None,
            runs: 0,
        }
    }

    /// The run being played.
    pub fn run(&self) -> &Run {
        &self.run
    }

    /// How many runs ended before it: one more, and [`Judge::run`] is another run.
    pub fn runs(&self) -> u64 {
        self.runs
    }

    /// The run played before this one, to its end.
    #[cfg(test)]
    pub fn finished(&self) -> Option<&Run> {
        self.finished.as_ref()
    }

    /// Whether the run has ended: the clock stopped at the end of the piece. It stays the run
    /// ([`Judge::run`]) until the next moment that is not the end starts another.
    pub fn ended(&self) -> bool {
        self.ended
    }

    /// The last pass of the run that the clock played to the end of the loop, once no key struck
    /// in it is still to be read: the latency and [`GRACE_MS`] after the seam, or at the seam
    /// while the clock waits for the player, which may hold it there. Its last notes may still be
    /// owed. A pass left by a seek is never one.
    pub fn played(&self) -> Option<u32> {
        self.played
    }

    /// The rounds of the loop, counted; those of another loop, speed or wait are not.
    pub fn rounds(&self) -> Rounds {
        Rounds::of(
            &self.laps,
            self.looped.len(),
            self.run.judgements(),
            self.played,
        )
    }

    /// The pass being played.
    pub fn pass(&self) -> u32 {
        self.pass
    }

    /// Whether a pass is one of the rounds counted, the first of them begun at the start of the loop, up
    /// to the pass `last`.
    fn is_in_rounds(&self, last: u32) -> impl Fn(u32) -> bool + use<> {
        let first = self.laps.iter().find(|lap| lap.whole && lap.span == 0);
        let first = first.map(|lap| lap.pass);
        move |pass| first.is_some_and(|first| (first..=last).contains(&pass))
    }

    /// What was judged in the rounds counted, up to the pass `last`.
    pub fn in_rounds(&self, last: u32) -> impl Iterator<Item = &Judgement> {
        let counts = self.is_in_rounds(last);
        let judgements = self.run.judgements.iter();
        judgements.filter(move |one| counts(one.pass))
    }

    /// How many notes of these rounds are still to be struck: the last ones, when the clock stopped as
    /// the last round ended.
    pub fn open_in_rounds(&self, last: u32) -> usize {
        let counts = self.is_in_rounds(last);
        let open = |owed: &&Owed| !owed.forgiven && counts(owed.pass);
        self.owed.iter().filter(open).count()
    }

    /// The pass that starts, or goes on, at `moment` is one of the loop's.
    fn lap(&mut self, moment: &Moment, wrapped: bool) {
        let looped = self
            .span
            .and_then(|span| Some((span, self.looped.get(span)?)));
        let Some((span, &(start, end))) = looped else {
            return;
        };
        // A seek to its start is seen a little later.
        let from = moment.ms - SEEK_SLACK_MS * moment.speed - CLOCK_ROUNDING_MS;
        self.laps.push(Lap {
            pass: self.pass,
            span,
            whole: wrapped || from <= start,
            wrapped,
            owed: self.first_from(end) - self.first_from(start),
        });
    }

    /// The pass before this one is over, when this one came from a wrap of the loop.
    fn close(&mut self) {
        if self.seam.is_some() {
            self.played = self.pass.checked_sub(1);
        }
    }

    /// No key is read any more: a pass the clock played to its end is over at once, without waiting
    /// for one read late. What it still owes stays unjudged: struck by no key, never said struck.
    pub fn leave(&mut self) {
        self.close();
    }

    /// How many notes a pass of the whole piece owes.
    pub fn owed(&self) -> usize {
        self.expected.len()
    }

    /// Whether a note behind was never asked in this run, which started after it or was sent past
    /// it: going on from here, the run is not the whole piece.
    pub fn skipped(&self) -> bool {
        let owes = |index| self.owed.iter().any(|owed| owed.index == index);
        (0..self.next.index).any(|index| !self.said[index] && !owes(index))
    }

    /// The loop's start and end, in ms of the piece, for measures `first` to `last` (both
    /// included), as the clock plays them.
    pub fn loop_ms(&self, first: usize, last: usize) -> Option<(f64, f64)> {
        let start = *self.measures.get(first)?;
        let end = self
            .measures
            .get(last + 1)
            .copied()
            .unwrap_or(self.end_ms)
            .min(self.end_ms);
        (start < end).then_some((start, end))
    }

    /// The loop the clock plays now: its spans, each start and end in ms of the piece, sorted
    /// and apart, as the clock's. A change starts a pass afresh at the next moment.
    pub fn set_loop(&mut self, looped: impl IntoIterator<Item = (f64, f64)>) {
        let looped: Vec<(f64, f64)> = looped
            .into_iter()
            .filter(|(start, end)| start < end)
            .collect();
        if looped != self.looped {
            self.looped = looped;
            self.loop_changed = true;
        }
    }

    /// The rounds of the loop are counted from nothing, from the one under way unless the count starts
    /// `midway` in it. What was judged stays as it is.
    pub fn count_again(&mut self, midway: bool) {
        let under_way = self.laps.pop().filter(|_| !midway);
        self.laps.clear();
        self.laps.extend(under_way);
        self.held = Held::default();
    }

    /// The loop is about to be edited at `moment`, the last one seen, while it plays: a note whose window
    /// is open then stays to be struck, once, wherever the piece goes on from. The wait times nothing,
    /// and asks its chord again by itself.
    pub fn hold_open(&mut self, moment: &Moment) {
        self.held = Held::default();
        if moment.wait || !moment.playing || self.ended {
            return;
        }
        let early = (self.windows.good_ms + self.latency_ms.max(0.)) * moment.speed;
        let open = |owed: &&Owed| owed.due - self.shift <= moment.ms - self.lead_ms + early;
        self.held = Held {
            owed: self.owed.iter().filter(open).copied().collect(),
            ms: moment.ms,
        };
        for owed in &mut self.held.owed {
            owed.due -= self.shift;
        }
    }

    /// The pass under way is the last one: nothing after it is owed.
    fn owe_no_more(&mut self) {
        let pass = self.pass;
        self.owed.retain(|owed| owed.pass <= pass);
        self.next.index = self.expected.len();
        self.next.span = None;
    }

    /// The notes held open are owed again, in the pass before the edit. The piece stands in the measure that
    /// starts at `start`, `sent` there or going on. Those still to come, of a bar kept, are owed anew by the
    /// pass that starts, from `from`: never twice.
    fn owe_the_held(&mut self, sent: bool, start: f64, from: f64) {
        let Held { owed, ms } = std::mem::take(&mut self.held);
        for mut owed in owed {
            let on = self.expected[owed.index].on_ms;
            let within = |&(start, end): &(f64, f64)| (start..end).contains(&on);
            let kept = self.looped.iter().any(within);
            if kept && owed.due >= if sent { ms } else { from } {
                continue;
            }
            owed.forgiven = !kept;
            if sent {
                owed.due += start - ms;
            }
            owed.pass = owed.pass.min(self.pass.saturating_sub(1));
            self.owed.push_back(owed);
        }
    }

    /// The span of the loop a pass at `ms` plays on to the end of: the first ending after it,
    /// as the clock's.
    fn span_at(&self, ms: f64) -> Option<usize> {
        self.looped.iter().position(|&(_, end)| ms < end)
    }

    /// The span that goes on from the end of `span`, and what its seam adds to the shift.
    fn after(&self, span: usize) -> Option<(usize, (f64, f64), f64)> {
        let (_, end) = *self.looped.get(span)?;
        let next = (span + 1) % self.looped.len();
        let (start, next_end) = self.looped[next];
        Some((next, (start, next_end), end - start))
    }

    /// The moments told from now on are `lead_ms` before where they stand, in ms of the piece: it is started,
    /// and its first note is still to come ([`Clock::set_lead`]). A key struck before it starts, the latency
    /// taken away, is for a note as early as it was, or for nothing: nothing is played yet, whenever it is
    /// read.
    pub fn before_it_starts(&mut self, lead_ms: f64) {
        self.lead_ms = lead_ms;
    }

    /// Time moves on to `moment`: the clock's pass is followed, the notes coming are owed, those
    /// whose window closed are missed. What it judged (missed notes) is the end of the run.
    pub fn at(&mut self, moment: Moment) -> &[Judgement] {
        let (run, before) = (self.runs, self.run.judgements.len());
        self.observe(&moment);
        // A new run: all of it is new.
        let from = if self.runs == run { before } else { 0 };
        &self.run.judgements[from..]
    }

    /// A key struck at `moment` (the moment it arrived, read from the clock): the judgement of
    /// the note it was for, or wrong; none for a key the wait asks to be struck again. What time
    /// moving on to it judged comes before it in the run.
    #[cfg(test)]
    pub fn strike(&mut self, key: u8, moment: Moment) -> Option<Judgement> {
        self.strike_as(key, moment, false)
    }

    /// [`Judge::strike`]; while one passage changes into the next (`changing`), none for a key that is
    /// for no note either, and a note is never late.
    fn strike_as(&mut self, key: u8, moment: Moment, changing: bool) -> Option<Judgement> {
        self.observe(&moment);
        let line = self.line(&moment);
        let speed = moment.speed;
        let early = if moment.wait {
            EARLY_MS
        } else {
            self.windows.good_ms
        };
        let holds = |ahead: f64| ahead >= -early * speed && ahead <= self.windows.late_ms * speed;
        let candidates: Vec<(usize, f64)> = self
            .owed
            .iter()
            .enumerate()
            .filter(|(_, owed)| self.expected[owed.index].key == key)
            .map(|(at, owed)| (at, line - owed.due))
            .filter(|&(_, ahead)| holds(ahead))
            .collect();
        let perfect = self.windows.perfect_ms * speed;
        let chosen = candidates.first().map(|&first| {
            if first.1.abs() <= perfect {
                return first;
            }
            // A later note's perfect window takes the key from an earlier note it is not perfect
            // for; the nearest of them.
            candidates[1..]
                .iter()
                .filter(|candidate| candidate.1.abs() <= perfect)
                .min_by(|a, b| a.1.abs().total_cmp(&b.1.abs()))
                .copied()
                .unwrap_or(first)
        });
        let Some((at, after)) = chosen else {
            let again = moment.wait
                && self
                    .struck
                    .iter()
                    .any(|owed| self.expected[owed.index].key == key && holds(line - owed.due));
            let soon = self.led_from.is_some_and(|from| line - self.shift < from);
            return (!again && !changing && !soon).then(|| {
                let early = self.early_for(key, line, &moment);
                let wrong = self.wrong(key, line, &moment);
                let at = self.run.judgements.len() - 1;
                self.run.early.extend(early.map(|early| (at, early)));
                wrong
            });
        };
        let owed = self.owed.remove(at)?;
        let offset_ms = (!moment.wait).then(|| after / speed);
        let grade = offset_ms.map_or(Grade::Perfect, |offset| {
            // Out of the windows by a rounding only, at an edge.
            self.windows.grade(offset).unwrap_or(if offset < 0. {
                Grade::Good
            } else {
                Grade::Late
            })
        });
        // Found again among the notes of another passage, it is not late.
        let grade = match grade {
            Grade::Late if changing => Grade::Good,
            grade => grade,
        };
        let judgement = self.judge(owed, grade, offset_ms, &moment);
        self.struck.push_back(owed);
        // Its unisons are the same key: struck with it.
        while let Some(at) = self.owed.iter().position(|other| {
            other.pass == owed.pass
                && self.expected[other.index].key == key
                && (other.due - owed.due).abs() <= UNISON_MS
        }) {
            if let Some(unison) = self.owed.remove(at) {
                self.judge(unison, grade, offset_ms, &moment);
                self.struck.push_back(unison);
            }
        }
        Some(judgement)
    }

    /// Where `moment` is on the line, the latency taken away when it is timed.
    fn line(&self, moment: &Moment) -> f64 {
        let latency = if moment.wait {
            0.
        } else {
            self.latency_ms * moment.speed
        };
        moment.ms + self.shift - latency - self.lead_ms
    }

    fn observe(&mut self, moment: &Moment) {
        self.follow(moment);
        if self.lead_ms > 0. {
            self.led_from = Some(moment.ms);
        }
        let by = (moment.speed, moment.wait);
        if self.by.replace(by).is_some_and(|before| before != by) {
            self.laps.clear();
            self.lap(moment, false);
        }
        self.run.waited |= moment.wait && moment.playing;
        let line = self.line(moment);
        let grace = if moment.wait {
            0.
        } else {
            GRACE_MS * moment.speed
        };
        if let Some(&(start, _)) = self.span.and_then(|span| self.looped.get(span))
            && start + self.shift + grace <= line
        {
            self.close();
        }
        self.make(line + AHEAD_MS);
        // Only a clock stopped there has ended: one that plays a loop ending with the piece
        // reads its end for a buffer before each wrap.
        let ended = !moment.playing && moment.ms >= self.end_ms;
        let close = (self.windows.late_ms + GRACE_MS) * moment.speed;
        // Nothing is played by a wait seen on a pause: it misses no note.
        let paused = moment.wait && !moment.playing;
        while let Some(first) = self.owed.front().copied() {
            if !ended && (paused || first.due + close >= line) {
                break;
            }
            self.owed.pop_front();
            // The loop's next pass, owed ahead: cleared since, it is never played.
            if (ended && first.pass > self.pass) || first.forgiven {
                continue;
            }
            self.judge(first, Grade::Missed, None, moment);
        }
        while self
            .struck
            .front()
            .is_some_and(|owed| owed.due + close < line)
        {
            self.struck.pop_front();
        }
        if ended {
            self.ended = true;
        }
    }

    /// Follows the clock's passes: a wrap goes on along the line, anything else starts afresh.
    fn follow(&mut self, moment: &Moment) {
        let Some(seen) = self.seeks else {
            return self.restart(moment, 0.);
        };
        if seen == moment.seeks {
            if self.loop_changed {
                self.go_on(moment);
            }
            return;
        }
        if !self.loop_changed
            && let Some((span, (start, end), seam)) = self.span.and_then(|span| self.after(span))
            && clock::one_wrap(seen, moment.seeks)
        {
            self.close();
            self.seeks = Some(moment.seeks);
            self.shift += seam;
            self.seam = Some(seam);
            self.led_from = None;
            self.span = Some(span);
            self.pass += 1;
            self.lap(moment, true);
            // Nothing of the new pass was made yet (nothing came near the seam): from its start.
            if self.next.pass < self.pass {
                self.next = Next {
                    index: self.first_from(start),
                    shift: self.shift,
                    pass: self.pass,
                    end,
                    span: Some(span),
                };
            }
            return;
        }
        self.restart(moment, SEEK_SLACK_MS * moment.speed);
    }

    /// The loop changed and the clock went nowhere: a pass from where it stands. The notes ahead of
    /// it struck early already are not owed again.
    fn go_on(&mut self, moment: &Moment) {
        let line = moment.ms + self.shift - CLOCK_ROUNDING_MS;
        let mut struck = std::mem::take(&mut self.struck);
        struck.retain(|owed| owed.pass == self.pass && owed.due >= line);
        self.restart(moment, 0.);
        for owed in &mut struck {
            owed.pass = self.pass;
            owed.due = self.expected[owed.index].on_ms;
        }
        self.struck = struck;
    }

    fn restart(&mut self, moment: &Moment, slack: f64) {
        let sent = self.seeks != Some(moment.seeks);
        self.close();
        if self.ended || self.loop_changed {
            self.laps.clear();
        }
        if self.ended {
            self.played = None;
            self.finished = Some(std::mem::take(&mut self.run));
            self.said.fill(false);
            self.runs += 1;
            self.ended = false;
            self.started = false;
            self.pass = 0;
        }
        self.owed.clear();
        self.struck.clear();
        self.seeks = Some(moment.seeks);
        self.loop_changed = false;
        if self.started {
            self.pass += 1;
        }
        self.started = true;
        self.shift = 0.;
        self.seam = None;
        self.led_from = None;
        // Where the clock stands as it plays: a span's end read from it is still that span.
        let stands = moment.published_ms.min(moment.ms);
        // Sent to a barline, the clock may stand a rounding before or after it.
        let measure = self
            .measures
            .partition_point(|&start| start <= stands + CLOCK_ROUNDING_MS)
            .saturating_sub(1);
        let measure_start = self.measures.get(measure).copied().unwrap_or(0.);
        let from = (moment.ms - slack - CLOCK_ROUNDING_MS).max(measure_start);
        self.span = self.span_at(stands);
        let end = self
            .span
            .and_then(|span| self.looped.get(span))
            .map_or(f64::INFINITY, |&(_, end)| end);
        self.next = Next {
            index: self.first_from(from),
            shift: 0.,
            pass: self.pass,
            end,
            span: self.span,
        };
        self.lap(moment, false);
        self.owe_the_held(sent, measure_start, from);
    }

    fn first_from(&self, ms: f64) -> usize {
        self.expected.partition_point(|note| note.on_ms < ms)
    }

    /// Owes the notes up to `until` on the line, round the loop's spans as it wraps.
    fn make(&mut self, until: f64) {
        loop {
            while let Some(note) = self.expected.get(self.next.index) {
                if note.on_ms >= self.next.end {
                    break;
                }
                let due = note.on_ms + self.next.shift;
                if due > until {
                    return;
                }
                let (index, pass) = (self.next.index, self.next.pass);
                self.next.index += 1;
                // Only once the loop changed ([`Judge::go_on`]).
                let struck = |owed: &Owed| owed.index == index && owed.pass == pass;
                if !self.struck.iter().any(struck) {
                    self.owed.push_back(Owed {
                        index,
                        due,
                        pass,
                        forgiven: false,
                    });
                }
            }
            let Some((span, (start, end), seam)) = self.next.span.and_then(|span| self.after(span))
            else {
                return;
            };
            let shift = self.next.shift + seam;
            if start + shift > until {
                return;
            }
            self.next = Next {
                index: self.first_from(start),
                shift,
                pass: self.next.pass + 1,
                end,
                span: Some(span),
            };
        }
    }

    fn judge(
        &mut self,
        owed: Owed,
        grade: Grade,
        offset_ms: Option<f64>,
        moment: &Moment,
    ) -> Judgement {
        let note = self.expected[owed.index];
        self.run.again |= std::mem::replace(&mut self.said[owed.index], true);
        let judgement = Judgement {
            grade,
            key: note.key,
            note: Some(note.note),
            measure: note.measure,
            pass: owed.pass,
            offset_ms,
            timed: !moment.wait,
            speed: moment.speed,
            at_ms: note.on_ms,
        };
        self.run.push(judgement);
        judgement
    }

    /// The next note of `key`, when it is struck before its windows by no more than late is after
    /// them; none while the clock waits: there is no timing.
    fn early_for(&self, key: u8, line: f64, moment: &Moment) -> Option<Early> {
        let owed = self.owed.iter();
        let mut owed = owed.filter(|owed| self.expected[owed.index].key == key && owed.due > line);
        let next = owed.next().filter(|_| !moment.wait)?;
        let offset_ms = (line - next.due) / moment.speed;
        let note = self.expected[next.index];
        (offset_ms >= -self.windows.late_ms).then_some(Early {
            note: note.note,
            measure: note.measure,
            pass: next.pass,
            at_ms: note.on_ms,
            offset_ms,
        })
    }

    fn wrong(&mut self, key: u8, line: f64, moment: &Moment) -> Judgement {
        let mut at_ms = line - self.shift;
        let mut pass = self.pass;
        // Struck before the seam, read after it: where it was, in the pass before.
        if let Some(seam) = self.seam
            && let Some(&(start, _)) = self.span.and_then(|span| self.looped.get(span))
            && at_ms < start
        {
            at_ms += seam;
            pass = pass.saturating_sub(1);
        }
        let at_ms = at_ms.max(0.);
        let measure = self
            .measures
            .partition_point(|&start| start <= at_ms)
            .saturating_sub(1);
        let judgement = Judgement {
            grade: Grade::Wrong,
            key,
            note: None,
            measure: u32::try_from(measure).unwrap_or(u32::MAX),
            pass,
            offset_ms: None,
            timed: !moment.wait,
            speed: moment.speed,
            at_ms,
        };
        self.run.push(judgement);
        judgement
    }
}

/// What of the clock's settings a note is judged by.
#[derive(Clone, Copy)]
pub struct PlayedBy {
    speed: f64,
    wait: bool,
}

impl PlayedBy {
    pub fn now(clock: &Clock) -> Self {
        Self {
            speed: clock.speed().factor(),
            wait: clock.wait() != Wait::Off,
        }
    }
}

/// The judge of a piece being played, fed from its clock: the play screen's, on the window's
/// thread. None judges while the player listens.
pub struct Live {
    judge: Judge,
    /// The clock's loop, as last seen.
    looped: Spans,
    /// See [`Live::both`].
    both: bool,
    /// See [`Live::playing`].
    playing: Playing,
}

impl Live {
    /// The judge of `playing` on `timeline`, `latency_ms` taken away from each key, from where
    /// `clock` stands now (what is behind is not owed); none when the player listens.
    pub fn new(
        timeline: &Timeline,
        playing: Playing,
        latency_ms: f64,
        clock: &Clock,
    ) -> Option<Self> {
        if playing == Playing::Listen {
            return None;
        }
        let measures = (0..timeline.measure_count())
            .filter_map(|index| timeline.measure_start_ms(index))
            .collect();
        let expected = expected(timeline, playing);
        let mut live = Self {
            both: expected.len() == timeline.notes().len(),
            judge: Judge::new(
                expected,
                measures,
                timeline.duration_ms(),
                Windows::DEFAULT,
                latency_ms,
            ),
            looped: Spans::NONE,
            playing,
        };
        live.tick(clock);
        Some(live)
    }

    pub fn run(&self) -> &Run {
        self.judge.run()
    }

    /// Whether the run has ended at the end of the piece ([`Judge::ended`]).
    pub fn ended(&self) -> bool {
        self.judge.ended()
    }

    /// How many notes a pass of the whole piece owes.
    pub fn owed(&self) -> usize {
        self.judge.owed()
    }

    /// See [`Judge::skipped`].
    pub fn skipped(&self) -> bool {
        self.judge.skipped()
    }

    /// Whether the player owes every note of the piece: both hands, or the only one that plays.
    pub fn both(&self) -> bool {
        self.both
    }

    /// The hands it judges, whatever was chosen since.
    pub fn playing(&self) -> Playing {
        self.playing
    }

    /// How many runs ended before the one being played.
    pub fn runs(&self) -> u64 {
        self.judge.runs()
    }

    /// The pass being played, as of the last tick.
    pub fn pass(&self) -> u32 {
        self.judge.pass()
    }

    /// See [`Judge::in_rounds`].
    pub fn in_rounds(&self, last: u32) -> impl Iterator<Item = &Judgement> {
        self.judge.in_rounds(last)
    }

    /// See [`Judge::open_in_rounds`].
    pub fn open_in_rounds(&self, last: u32) -> usize {
        self.judge.open_in_rounds(last)
    }

    /// The pass of the run last played to the end of the loop ([`Judge::played`]).
    pub fn played(&self) -> Option<u32> {
        self.judge.played()
    }

    /// See [`Judge::rounds`].
    pub fn rounds(&self) -> Rounds {
        self.judge.rounds()
    }

    /// See [`Judge::count_again`].
    pub fn count_again(&mut self, midway: bool) {
        self.judge.count_again(midway);
    }

    /// The loop is about to be edited ([`Judge::hold_open`]).
    pub fn hold_open(&mut self, clock: &Clock) {
        self.follow_loop(clock);
        let moment = self.moment(clock, clock.now());
        self.judge.at(moment);
        self.judge.hold_open(&moment);
    }

    /// See [`Judge::leave`].
    pub fn leave(&mut self) {
        self.judge.leave();
    }

    /// Where the piece stood at `at`, as the judge is told it next.
    fn moment(&mut self, clock: &Clock, at: Instant) -> Moment {
        let placed = clock.placed_at(at);
        self.judge.before_it_starts(placed.lead_ms);
        let PlayedBy { speed, wait } = PlayedBy::now(clock);
        Moment {
            seeks: placed.seeks,
            ms: placed.ms,
            published_ms: placed.published_ms,
            speed,
            wait,
            playing: clock.playing(),
        }
    }

    fn follow_loop(&mut self, clock: &Clock) {
        let looped = clock.looped();
        if looped != self.looped {
            self.looped = looped;
            let spans: Vec<(f64, f64)> = looped
                .as_slice()
                .iter()
                .filter_map(|&(first, last)| self.judge.loop_ms(first, last))
                .collect();
            self.judge.set_loop(spans);
        }
    }

    /// Time moves on (a frame, a tick of the transport): the notes whose window closed are
    /// missed, and returned.
    pub fn tick(&mut self, clock: &Clock) -> &[Judgement] {
        self.follow_loop(clock);
        let moment = self.moment(clock, clock.now());
        self.judge.at(moment)
    }

    /// The end of the piece the clock came to since the last tick, be it sent away from there since:
    /// that run is over, not left, and judged by what it was played by, which may have changed right
    /// after. A tick, which sees where the clock is now, comes after.
    pub fn tick_end(&mut self, clock: &Clock, by: PlayedBy) {
        // The end left comes first: where the clock stands since is another pass.
        let here = || clock.ended().then(|| clock.snapshot().seeks);
        let Some(seeks) = clock.take_end_left().or_else(here) else {
            return;
        };
        if self.judge.ended() {
            return;
        }
        self.judge.before_it_starts(0.);
        // By the loop last seen: the one the clock has now may have come after the end.
        self.judge.at(Moment {
            seeks,
            ms: self.judge.end_ms,
            published_ms: self.judge.end_ms,
            speed: by.speed,
            wait: by.wait,
            playing: false,
        });
    }

    /// A key struck after the last round was stopped at `stopped`, a little before its end: for a note still
    /// open then, timed as if the piece had gone on; any other is for nothing.
    pub fn key_after(
        &mut self,
        played: Played,
        clock: &Clock,
        stopped: Instant,
    ) -> Option<Judgement> {
        if played.velocity == 0 {
            return None;
        }
        self.judge.owe_no_more();
        let mut moment = self.moment(clock, played.at.min(stopped));
        let after = played.at.saturating_duration_since(stopped);
        moment.ms += after.as_secs_f64() * 1e3 * moment.speed;
        moment.playing = true;
        self.judge.strike_as(played.key, moment, true)
    }

    /// A key from MIDI in: its judgement when it is struck while the piece plays; `changing` whether one
    /// passage was changing into the next.
    pub fn key(&mut self, played: Played, clock: &Clock, changing: bool) -> Option<Judgement> {
        if played.velocity == 0 || !clock.playing() {
            return None;
        }
        self.follow_loop(clock);
        let moment = self.moment(clock, played.at);
        self.judge.strike_as(played.key, moment, changing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Marks;
    use crate::timeline::Note;

    const W: Windows = Windows::DEFAULT;

    fn note(note: usize, key: u8, on_ms: f64) -> Expected {
        Expected {
            note,
            key,
            on_ms,
            measure: 0,
        }
    }

    /// A judge of `notes` (key, moment), measures of 2 s, a piece of 20 s.
    fn judge_of(notes: &[(u8, f64)], latency_ms: f64) -> Judge {
        let expected = notes
            .iter()
            .enumerate()
            .map(|(at, &(key, on))| Expected {
                measure: (on / 2000.) as u32,
                ..note(at, key, on)
            })
            .collect();
        let measures = (0..10).map(|m| f64::from(m) * 2000.).collect();
        Judge::new(expected, measures, 20_000., W, latency_ms)
    }

    fn at(ms: f64) -> Moment {
        Moment {
            seeks: 0,
            ms,
            published_ms: ms,
            speed: 1.,
            wait: false,
            playing: true,
        }
    }

    /// A key struck that is judged.
    fn hit(judge: &mut Judge, key: u8, moment: Moment) -> Judgement {
        judge.strike(key, moment).expect("a judgement")
    }

    fn grades(run: &Run) -> Vec<(Grade, Option<usize>)> {
        run.judgements()
            .iter()
            .map(|judgement| (judgement.grade, judgement.note))
            .collect()
    }

    #[test]
    fn the_windows_grade_each_side_of_each_edge() {
        let cases = [
            (0., Some(Grade::Perfect)),
            (50., Some(Grade::Perfect)),
            (-50., Some(Grade::Perfect)),
            (50.001, Some(Grade::Good)),
            (-50.001, Some(Grade::Good)),
            (120., Some(Grade::Good)),
            (-120., Some(Grade::Good)),
            (120.001, Some(Grade::Late)),
            (-120.001, None),
            (250., Some(Grade::Late)),
            (250.001, None),
        ];
        for (offset, grade) in cases {
            assert_eq!(W.grade(offset), grade, "{offset}");
        }
    }

    #[test]
    fn a_key_struck_for_its_note_is_judged_by_its_timing_at_each_edge() {
        let cases = [
            (1000., Grade::Perfect),
            (1050., Grade::Perfect),
            (950., Grade::Perfect),
            (1051., Grade::Good),
            (949., Grade::Good),
            (1120., Grade::Good),
            (880., Grade::Good),
            (1121., Grade::Late),
            (1250., Grade::Late),
        ];
        for (struck, grade) in cases {
            let mut judge = judge_of(&[(60, 1000.)], 0.);
            judge.at(at(0.));
            let judgement = hit(&mut judge, 60, at(struck));
            assert_eq!(judgement.grade, grade, "{struck}");
            assert_eq!(judgement.note, Some(0));
            assert_eq!(judgement.offset_ms, Some(struck - 1000.));
            assert_eq!(judgement.at_ms, 1000.);
            assert!(judgement.timed);
            assert_eq!(judgement.speed, 1.);
            // Judged once: nothing more comes of it.
            judge.at(at(5000.));
            assert_eq!(judge.run().judgements().len(), 1, "{struck}");
        }
    }

    #[test]
    fn a_key_at_the_early_edge_is_good_whatever_the_rounding() {
        // At 30 %, 120 ms of real time are 36 ms of the piece, give or take a rounding.
        let slow = |ms| Moment {
            speed: 0.3,
            ..at(ms)
        };
        let mut judge = judge_of(&[(60, 1000.)], 0.);
        judge.at(slow(0.));
        assert_eq!(
            hit(&mut judge, 60, slow(1000. - 120. * 0.3)).grade,
            Grade::Good
        );
    }

    #[test]
    fn a_wrong_key_says_the_note_it_was_too_early_for() {
        let mut judge = judge_of(&[(60, 1000.), (64, 2000.), (62, 3000.)], 0.);
        let mut early = |key, moment: Moment| {
            let grade = hit(&mut judge, key, moment).grade;
            let at = judge.run().judgements().len() - 1;
            let early = judge.run().early(at).copied();
            (grade, early.map(|it| (it.note, it.measure, it.offset_ms)))
        };
        // Too far from its note, then not; and a key of no note near.
        assert_eq!(early(60, at(740.)), (Grade::Wrong, None));
        assert_eq!(early(60, at(800.)), (Grade::Wrong, Some((0, 0, -200.))));
        assert_eq!(early(61, at(810.)), (Grade::Wrong, None));
        // The note is still owed, and one struck in its windows is not early.
        assert_eq!(early(60, at(950.)), (Grade::Perfect, None));
        // At half the speed, 100 ms of the piece are 200 of the player's.
        let slow = |ms| Moment {
            speed: 0.5,
            ..at(ms)
        };
        assert_eq!(early(64, slow(1900.)), (Grade::Wrong, Some((1, 1, -200.))));
        // No timing while the clock waits.
        let wait = Moment {
            wait: true,
            ..at(2780.)
        };
        assert_eq!(early(62, wait), (Grade::Wrong, None));
    }

    #[test]
    fn a_key_too_early_or_too_late_or_of_another_note_is_wrong() {
        for (key, struck) in [(60, 879.), (60, 1251.), (62, 1000.)] {
            let mut judge = judge_of(&[(60, 1000.)], 0.);
            judge.at(at(0.));
            let judgement = hit(&mut judge, key, at(struck));
            assert_eq!(judgement.grade, Grade::Wrong, "{key} at {struck}");
            assert_eq!(judgement.note, None);
            assert_eq!(judgement.key, key);
            assert_eq!(judgement.at_ms, struck);
        }
        // Nothing owed at all.
        let mut judge = judge_of(&[], 0.);
        assert_eq!(hit(&mut judge, 60, at(500.)).grade, Grade::Wrong);
    }

    #[test]
    fn a_note_not_struck_is_missed_once_its_window_and_the_grace_have_passed() {
        let mut judge = judge_of(&[(60, 1000.)], 0.);
        assert!(judge.at(at(0.)).is_empty());
        // 250 ms late, and the grace for a key read late.
        assert!(judge.at(at(1000. + 250. + GRACE_MS)).is_empty());
        let missed = judge.at(at(1000. + 250. + GRACE_MS + 1.)).to_vec();
        assert_eq!(missed.len(), 1);
        assert_eq!(missed[0].grade, Grade::Missed);
        assert_eq!(missed[0].note, Some(0));
        assert_eq!(missed[0].offset_ms, None);
        assert!(missed[0].timed);
        // A key read late, struck within the window, still finds its note.
        let mut judge = judge_one();
        judge.at(at(1000. + 250. + GRACE_MS));
        assert_eq!(hit(&mut judge, 60, at(1249.)).grade, Grade::Late);
    }

    fn judge_one() -> Judge {
        let mut judge = judge_of(&[(60, 1000.)], 0.);
        judge.at(at(0.));
        judge
    }

    #[test]
    fn each_note_of_a_chord_is_judged_on_its_own() {
        let mut judge = judge_of(&[(60, 1000.), (64, 1005.), (67, 1010.)], 0.);
        judge.at(at(0.));
        assert_eq!(hit(&mut judge, 64, at(1000.)).grade, Grade::Perfect);
        assert_eq!(hit(&mut judge, 60, at(1100.)).grade, Grade::Good);
        judge.at(at(3000.));
        assert_eq!(
            grades(judge.run()),
            [
                (Grade::Perfect, Some(1)),
                (Grade::Good, Some(0)),
                (Grade::Missed, Some(2))
            ]
        );
        assert_eq!(judge.run().count(Grade::Missed), 1);
        assert_eq!(judge.run().count(Grade::Perfect), 1);
    }

    #[test]
    fn a_key_repeated_fast_goes_to_each_of_its_notes_in_turn() {
        let mut judge = judge_of(&[(60, 1000.), (60, 1150.), (60, 1300.)], 0.);
        judge.at(at(0.));
        for (struck, note) in [(1010., 0), (1140., 1), (1320., 2)] {
            let judgement = hit(&mut judge, 60, at(struck));
            assert_eq!(
                (judgement.grade, judgement.note),
                (Grade::Perfect, Some(note))
            );
        }
        // One strike in a later note's perfect window, not perfect for the earlier one: the later
        // note's, and the other is missed.
        let mut judge = judge_of(&[(60, 1000.), (60, 1150.)], 0.);
        judge.at(at(0.));
        assert_eq!(hit(&mut judge, 60, at(1110.)).note, Some(1));
        judge.at(at(3000.));
        assert_eq!(
            grades(judge.run()),
            [(Grade::Perfect, Some(1)), (Grade::Missed, Some(0))]
        );
        // A second strike of a note judged already is wrong.
        let mut judge = judge_one();
        hit(&mut judge, 60, at(1000.));
        assert_eq!(hit(&mut judge, 60, at(1010.)).grade, Grade::Wrong);
    }

    #[test]
    fn a_player_steadily_late_on_a_fast_repeated_key_is_late_on_each_note() {
        let notes: Vec<(u8, f64)> = (0..6).map(|n| (60, 1000. + f64::from(n) * 150.)).collect();
        let mut judge = judge_of(&notes, 0.);
        judge.at(at(0.));
        for (n, &(_, on)) in notes.iter().enumerate() {
            // 90 ms late: nearer the next note (60 ms early) than its own.
            let judgement = hit(&mut judge, 60, at(on + 90.));
            assert_eq!(
                (judgement.grade, judgement.note, judgement.offset_ms),
                (Grade::Good, Some(n), Some(90.))
            );
        }
        judge.at(at(5000.));
        assert_eq!(judge.run().count(Grade::Missed), 0);
    }

    #[test]
    fn notes_in_unison_are_struck_as_one_key() {
        let mut judge = judge_of(&[(60, 1000.), (60, 1010.), (60, 1300.)], 0.);
        judge.at(at(0.));
        assert_eq!(hit(&mut judge, 60, at(1020.)).grade, Grade::Perfect);
        assert_eq!(
            grades(judge.run()),
            [(Grade::Perfect, Some(0)), (Grade::Perfect, Some(1))]
        );
        assert_eq!(hit(&mut judge, 60, at(1300.)).note, Some(2));
    }

    #[test]
    fn at_a_slower_speed_the_windows_cover_less_of_the_piece() {
        let half = |ms| Moment {
            speed: 0.5,
            ..at(ms)
        };
        // At 50 %, 25 ms of the piece are 50 ms of real time.
        for (struck, grade, offset) in [
            (1025., Grade::Perfect, 50.),
            (1026., Grade::Good, 52.),
            (940., Grade::Good, -120.),
            (1125., Grade::Late, 250.),
            (939., Grade::Wrong, 0.),
            (1126., Grade::Wrong, 0.),
        ] {
            let mut judge = judge_of(&[(60, 1000.)], 0.);
            judge.at(half(0.));
            let judgement = hit(&mut judge, 60, half(struck));
            assert_eq!(judgement.grade, grade, "{struck}");
            assert_eq!(judgement.speed, 0.5);
            if grade != Grade::Wrong {
                assert_eq!(judgement.offset_ms, Some(offset), "{struck}");
            }
        }
        // Missed after 250 ms of real time and the grace: 175 ms of the piece.
        let mut judge = judge_of(&[(60, 1000.)], 0.);
        judge.at(half(0.));
        assert!(judge.at(half(1175.)).is_empty());
        assert_eq!(judge.at(half(1176.))[0].grade, Grade::Missed);
    }

    #[test]
    fn the_latency_is_taken_away_from_each_key() {
        // Keys that arrive 40 ms late: struck on time.
        let mut judge = judge_of(&[(60, 1000.), (62, 2000.)], 40.);
        judge.at(at(0.));
        let judgement = hit(&mut judge, 60, at(1040.));
        assert_eq!(judgement.grade, Grade::Perfect);
        assert_eq!(judgement.offset_ms, Some(0.));
        // Without it, the same key is good, not perfect.
        let mut plain = judge_one();
        assert_eq!(hit(&mut plain, 60, at(1080.)).grade, Grade::Good);
        let mut judge_80 = judge_of(&[(60, 1000.)], 40.);
        judge_80.at(at(0.));
        assert_eq!(hit(&mut judge_80, 60, at(1080.)).grade, Grade::Perfect);
        // At half speed, 40 ms of real time are 20 ms of the piece.
        let half = |ms| Moment {
            speed: 0.5,
            ..at(ms)
        };
        let mut judge = judge_of(&[(60, 1000.)], 40.);
        judge.at(half(0.));
        assert_eq!(hit(&mut judge, 60, half(1020.)).offset_ms, Some(0.));
        // A note is missed that much later too.
        let mut judge = judge_of(&[(60, 1000.)], 40.);
        judge.at(at(0.));
        assert!(judge.at(at(1000. + 250. + GRACE_MS + 40.)).is_empty());
        assert_eq!(judge.at(at(1000. + 250. + GRACE_MS + 41.)).len(), 1);
    }

    fn wait(ms: f64) -> Moment {
        Moment {
            wait: true,
            ..at(ms)
        }
    }

    #[test]
    fn under_the_wait_a_key_of_a_note_owed_is_perfect_and_any_other_wrong() {
        let mut judge = judge_of(&[(60, 1000.), (64, 1000.)], 80.);
        judge.at(wait(0.));
        // The clock stands on the chord, the player takes his time.
        let judgement = hit(&mut judge, 60, wait(1000.));
        assert_eq!(
            (judgement.grade, judgement.offset_ms, judgement.timed),
            (Grade::Perfect, None, false)
        );
        assert_eq!(hit(&mut judge, 62, wait(1000.)).grade, Grade::Wrong);
        // As early as the wait takes a key, and no earlier.
        assert_eq!(
            hit(&mut judge, 64, wait(1000. - EARLY_MS)).grade,
            Grade::Perfect
        );
        let mut judge = judge_of(&[(60, 1000.)], 0.);
        judge.at(wait(0.));
        assert_eq!(
            hit(&mut judge, 60, wait(1000. - EARLY_MS - 1.)).grade,
            Grade::Wrong
        );
    }

    #[test]
    fn under_the_wait_a_key_struck_again_for_its_chord_is_not_judged() {
        // C, let go, E: the chord is not all down; C again releases it.
        let mut judge = judge_of(&[(60, 1000.), (64, 1000.)], 0.);
        judge.at(wait(0.));
        assert_eq!(hit(&mut judge, 60, wait(1000.)).grade, Grade::Perfect);
        assert_eq!(hit(&mut judge, 64, wait(1000.)).grade, Grade::Perfect);
        assert_eq!(judge.strike(60, wait(1000.)), None);
        assert_eq!(judge.run().judgements().len(), 2);
        // Timed, a key struck twice is wrong the second time.
        let mut judge = judge_one();
        hit(&mut judge, 60, at(1000.));
        assert_eq!(hit(&mut judge, 60, at(1000.)).grade, Grade::Wrong);
    }

    /// The loop of measures 1 and 2: 2 s to 6 s.
    fn looping(notes: &[(u8, f64)]) -> Judge {
        let mut judge = judge_of(notes, 0.);
        let looped = judge.loop_ms(1, 2);
        assert_eq!(looped, Some((2000., 6000.)));
        judge.set_loop(looped);
        judge
    }

    fn pass(seeks: u32, ms: f64) -> Moment {
        Moment { seeks, ..at(ms) }
    }

    #[test]
    fn each_pass_of_the_loop_owes_its_notes_again() {
        let mut judge = looping(&[(60, 2000.), (62, 5000.), (64, 7000.)]);
        judge.at(pass(0, 1900.));
        assert_eq!(hit(&mut judge, 60, pass(0, 2000.)).grade, Grade::Perfect);
        assert_eq!(hit(&mut judge, 62, pass(0, 5010.)).grade, Grade::Perfect);
        // The wrap: one more on the counter.
        judge.at(pass(1, 2100.));
        let again = hit(&mut judge, 60, pass(1, 2030.));
        assert_eq!(
            (again.grade, again.note, again.pass),
            (Grade::Perfect, Some(0), 1)
        );
        // Not struck this time: missed in the second pass, and the note after the loop is never
        // owed.
        judge.at(pass(1, 5900.));
        let run = judge.run().judgements();
        let last = run.last().unwrap();
        assert_eq!(
            (last.grade, last.note, last.pass),
            (Grade::Missed, Some(1), 1)
        );
        assert!(run.iter().all(|judgement| judgement.note != Some(2)));
    }

    /// Two hands together at 2.1 s and 3.9 s, one note at 4 s; the loop of measure 1, 2 s to 4 s, played to
    /// 3.95 s with nothing struck at 3.9 s.
    fn before_an_edit() -> Judge {
        let notes = [
            (60, 2_100.),
            (48, 2_100.),
            (64, 3_900.),
            (52, 3_900.),
            (67, 4_000.),
        ];
        let mut judge = judge_of(&notes, 0.);
        judge.set_loop(judge.loop_ms(1, 1));
        judge.at(at(2_000.));
        hit(&mut judge, 60, at(2_100.));
        hit(&mut judge, 48, at(2_100.));
        judge.at(at(3_950.));
        judge.hold_open(&at(3_950.));
        judge
    }

    #[test]
    fn a_key_struck_just_after_its_bar_is_kept_by_an_edit_is_for_its_note_once() {
        let mut judge = before_an_edit();
        // The bar after it is added.
        judge.set_loop(judge.loop_ms(1, 2));
        judge.at(at(3_955.));
        for (key, note) in [(64, 2), (52, 3)] {
            let struck = hit(&mut judge, key, at(3_960.));
            assert_eq!((struck.grade, struck.note), (Grade::Good, Some(note)));
            assert_eq!(struck.offset_ms, Some(60.));
        }
        // The next one is owed as before, and the same key again is for nothing.
        assert_eq!(hit(&mut judge, 67, at(4_000.)).grade, Grade::Perfect);
        assert_eq!(hit(&mut judge, 64, at(4_010.)).grade, Grade::Wrong);
        judge.at(at(5_900.));
        assert_eq!(judge.run().count(Grade::Missed), 0);
        // The next time round it is asked again, once.
        judge.at(pass(1, 2_050.));
        judge.at(pass(1, 5_900.));
        assert_eq!(judge.run().count(Grade::Missed), 5);
    }

    #[test]
    fn a_note_of_a_bar_kept_by_an_edit_and_not_struck_is_missed_once() {
        let mut judge = before_an_edit();
        judge.set_loop(judge.loop_ms(1, 2));
        judge.at(at(3_955.));
        judge.at(at(4_800.));
        let missed = |note| {
            let run = judge.run().judgements().iter();
            run.filter(|it| (it.grade, it.note) == (Grade::Missed, Some(note)))
                .count()
        };
        assert_eq!([missed(2), missed(3), missed(4)], [1, 1, 1]);
    }

    #[test]
    fn a_note_still_owed_of_a_bar_taken_out_is_no_miss_and_struck_in_time_it_counts() {
        for struck in [false, true] {
            let mut judge = before_an_edit();
            // Sent to measure 4, 8 s, its bar gone.
            judge.set_loop(judge.loop_ms(4, 4));
            judge.at(pass(2, 8_000.));
            if struck {
                let hit = hit(&mut judge, 64, pass(2, 8_010.));
                assert_eq!((hit.grade, hit.note), (Grade::Good, Some(2)));
            }
            judge.at(pass(2, 9_500.));
            assert_eq!(judge.run().count(Grade::Missed), 0, "struck: {struck}");
            assert_eq!(judge.run().judgements().len(), 2 + usize::from(struck));
        }
    }

    #[test]
    fn the_first_note_of_the_passage_sent_to_is_owed_once() {
        // Measure 1 taken out right before its end, the first note of measure 4 owed ahead already.
        let mut judge = judge_of(&[(60, 2_100.), (72, 8_000.)], 0.);
        let spans = |judge: &Judge, of: &[usize]| -> Vec<(f64, f64)> {
            of.iter().filter_map(|&at| judge.loop_ms(at, at)).collect()
        };
        judge.set_loop(spans(&judge, &[1, 4, 6]));
        judge.at(at(2_000.));
        hit(&mut judge, 60, at(2_100.));
        judge.at(at(3_950.));
        judge.hold_open(&at(3_950.));
        judge.set_loop(spans(&judge, &[4, 6]));
        judge.at(pass(2, 8_000.));
        assert_eq!(hit(&mut judge, 72, pass(2, 8_000.)).grade, Grade::Perfect);
        judge.at(pass(2, 9_000.));
        assert_eq!(judge.run().count(Grade::Missed), 0);
    }

    #[test]
    fn a_key_struck_early_for_a_passage_just_taken_out_is_not_wrong() {
        let mut judge = judge_of(&[(60, 2_100.), (72, 8_000.)], 0.);
        let spans = |judge: &Judge, of: &[usize]| -> Vec<(f64, f64)> {
            of.iter().filter_map(|&at| judge.loop_ms(at, at)).collect()
        };
        judge.set_loop(spans(&judge, &[1, 4, 6]));
        judge.at(at(2_000.));
        hit(&mut judge, 60, at(2_100.));
        judge.at(at(3_950.));
        judge.hold_open(&at(3_950.));
        judge.set_loop(spans(&judge, &[1, 6]));
        judge.at(at(3_955.));
        let early = hit(&mut judge, 72, at(3_960.));
        assert_eq!((early.grade, early.note), (Grade::Perfect, Some(1)));
    }

    #[test]
    fn the_count_of_the_rounds_starts_again_and_what_was_judged_stays() {
        let mut judge = looping(&[(60, 2_000.), (62, 5_000.)]);
        judge.at(at(2_000.));
        let round = |judge: &mut Judge, seeks| {
            hit(judge, 60, pass(seeks, 2_000.));
            hit(judge, 62, pass(seeks, 5_000.));
            judge.at(pass(seeks, 5_990.));
            judge.at(pass(seeks + 1, 2_000. + GRACE_MS + 1.));
        };
        round(&mut judge, 0);
        round(&mut judge, 1);
        assert_eq!(judge.rounds().clean, 2);
        let before = judge.run().judgements().to_vec();
        judge.count_again(true);
        assert_eq!(judge.rounds(), Rounds::default());
        assert_eq!(judge.run().judgements(), before);
        // The one under way is none; the next one is.
        hit(&mut judge, 60, pass(2, 2_050.));
        hit(&mut judge, 62, pass(2, 5_000.));
        judge.at(pass(2, 5_990.));
        judge.at(pass(3, 2_000. + GRACE_MS + 1.));
        assert_eq!(judge.rounds().clean, 0);
        round(&mut judge, 3);
        assert_eq!(judge.rounds().clean, 1);
    }

    #[test]
    fn a_loop_that_ends_with_the_piece_goes_round_without_ending_it() {
        // Measures 8 and 9: 16 s to the end, 20 s.
        let mut judge = judge_of(&[(60, 16_000.), (62, 19_800.)], 0.);
        let looped = judge.loop_ms(8, 9);
        assert_eq!(looped, Some((16_000., 20_000.)));
        judge.set_loop(looped);
        judge.at(pass(0, 15_900.));
        hit(&mut judge, 60, pass(0, 16_000.));
        // The clock reads the end for a buffer before it wraps, playing.
        assert!(judge.at(pass(0, 20_000.)).is_empty());
        // The last note, late, and the first of the next pass, early: both before the seam.
        let late = hit(&mut judge, 62, pass(0, 20_000.));
        assert_eq!((late.grade, late.pass), (Grade::Late, 0));
        let early = hit(&mut judge, 60, pass(0, 20_000.));
        assert_eq!((early.grade, early.pass), (Grade::Perfect, 1));
        judge.at(pass(1, 16_020.));
        assert_eq!(judge.run().count(Grade::Missed), 0);
        assert_eq!(judge.run().count(Grade::Wrong), 0);
    }

    /// Left within the grace: the pass is over, and its last note, which a key could still be read
    /// for, is not said struck.
    #[test]
    fn a_pass_left_right_after_its_end_is_over_and_what_it_owes_is_not_struck() {
        let mut judge = judge_of(&[(60, 16_000.), (62, 19_800.)], 0.);
        let looped = judge.loop_ms(8, 9);
        judge.set_loop(looped);
        judge.at(pass(0, 15_900.));
        hit(&mut judge, 60, pass(0, 16_000.));
        judge.at(pass(0, 20_000.));
        judge.at(pass(1, 16_020.));
        assert_eq!(judge.played(), None, "a key may still be read");
        judge.leave();
        assert_eq!(judge.played(), Some(0));
        let struck = [(Grade::Perfect, Some(0))];
        assert_eq!(grades(judge.run()), struck, "the last note is said struck");
    }

    #[test]
    fn a_pass_is_over_once_no_key_of_it_is_still_to_be_read() {
        let on = |seeks, ms| Moment { seeks, ..at(ms) };
        let looping = || {
            let mut judge = judge_of(&[(60, 5000.)], 80.);
            judge.set_loop([(4000., 8000.)]);
            judge.at(on(0, 4000.));
            judge.at(on(0, 7999.));
            assert_eq!(judge.played(), None);
            judge
        };
        // The latency, then the grace.
        let mut judge = looping();
        judge.at(on(1, 4179.));
        assert_eq!(judge.played(), None);
        judge.at(on(1, 4180.));
        assert_eq!(judge.played(), Some(0));
        // A seek leaves the second pass: it is not over, then or later.
        judge.at(on(3, 5000.));
        judge.at(on(3, 7000.));
        assert_eq!(judge.played(), Some(0));
        judge.at(on(4, 4200.));
        assert_eq!(judge.played(), Some(2));
        // A seek right after the seam: the pass before it was played.
        let mut judge = looping();
        judge.at(on(1, 4010.));
        judge.at(on(3, 5000.));
        assert_eq!(judge.played(), Some(0));
        // The clock held at the seam by the wait.
        let mut judge = looping();
        judge.at(Moment {
            wait: true,
            ..on(1, 4000.)
        });
        assert_eq!(judge.played(), Some(0));
    }

    #[test]
    fn a_key_near_the_seam_belongs_to_the_pass_it_is_nearest() {
        // Early for the first note of the next pass: struck before the seam, read before it.
        let mut judge = looping(&[(60, 2000.), (62, 5980.)]);
        judge.at(pass(0, 2000.));
        hit(&mut judge, 60, pass(0, 2000.));
        let early = hit(&mut judge, 60, pass(0, 5920.));
        assert_eq!(
            (early.grade, early.note, early.pass, early.offset_ms),
            (Grade::Good, Some(0), 1, Some(-80.))
        );
        // Read after the seam, the clock's position lies before the loop's start: the same.
        let mut judge = looping(&[(60, 2000.)]);
        judge.at(pass(0, 5900.));
        judge.at(pass(1, 2010.));
        let early = hit(&mut judge, 60, pass(1, 1960.));
        assert_eq!((early.grade, early.pass), (Grade::Perfect, 1));
        // A wrong key there is where it was struck, in the pass before.
        let wrong = hit(&mut judge, 62, pass(1, 1970.));
        assert_eq!(
            (wrong.grade, wrong.at_ms, wrong.pass, wrong.measure),
            (Grade::Wrong, 5970., 0, 2)
        );
        // Late for the last note of the pass before, struck after the seam.
        let mut judge = looping(&[(60, 2000.), (62, 5900.)]);
        judge.at(pass(0, 5000.));
        judge.at(pass(1, 2050.));
        let late = hit(&mut judge, 62, pass(1, 2050.));
        assert_eq!(
            (late.grade, late.note, late.pass, late.offset_ms),
            (Grade::Late, Some(1), 0, Some(150.))
        );
    }

    /// Rework's loop: measures 2 and 6 apart, 4 s to 6 s then 12 s to 14 s.
    fn two_spans(notes: &[(u8, f64)]) -> Judge {
        let mut judge = judge_of(notes, 0.);
        let spans: Vec<(f64, f64)> = [(2, 2), (6, 6)]
            .iter()
            .filter_map(|&(first, last)| judge.loop_ms(first, last))
            .collect();
        assert_eq!(spans, [(4000., 6000.), (12_000., 14_000.)]);
        judge.set_loop(spans);
        judge
    }

    #[test]
    fn each_span_of_a_loop_is_a_pass_and_what_it_leaves_out_is_never_owed() {
        let mut judge = two_spans(&[
            (60, 4000.),
            (62, 5900.),
            (64, 8000.),
            (65, 12_000.),
            (67, 13_900.),
        ]);
        judge.at(pass(0, 3900.));
        hit(&mut judge, 60, pass(0, 4000.));
        // The seam into measure 6: one wrap.
        let first = hit(&mut judge, 65, pass(1, 12_000.));
        assert_eq!(
            (first.grade, first.pass, first.measure, first.offset_ms),
            (Grade::Perfect, 1, 6, Some(0.))
        );
        judge.at(pass(1, 13_999.));
        // Back to measure 2: its note owed again.
        let again = hit(&mut judge, 60, pass(2, 4010.));
        assert_eq!((again.grade, again.pass), (Grade::Perfect, 2));
        judge.at(pass(2, 4500.));
        let said: Vec<(Grade, Option<usize>, u32)> = judge
            .run()
            .judgements()
            .iter()
            .map(|j| (j.grade, j.note, j.pass))
            .collect();
        assert_eq!(
            said,
            [
                (Grade::Perfect, Some(0), 0),
                (Grade::Perfect, Some(3), 1),
                (Grade::Missed, Some(1), 0),
                (Grade::Perfect, Some(0), 2),
                (Grade::Missed, Some(4), 1),
            ]
        );
    }

    #[test]
    fn a_key_near_a_seam_between_two_spans_belongs_to_the_pass_it_is_nearest() {
        // Early for the first note of the next span, struck before the seam.
        let mut judge = two_spans(&[(60, 4000.), (65, 12_000.)]);
        judge.at(pass(0, 4000.));
        hit(&mut judge, 60, pass(0, 4000.));
        let early = hit(&mut judge, 65, pass(0, 5950.));
        assert_eq!(
            (early.grade, early.note, early.pass, early.offset_ms),
            (Grade::Perfect, Some(1), 1, Some(-50.))
        );
        // A wrong key read after the seam: where it was struck, in the span before.
        let mut judge = two_spans(&[(60, 4000.), (65, 12_000.)]);
        judge.at(pass(0, 5900.));
        judge.at(pass(1, 12_010.));
        let wrong = hit(&mut judge, 70, pass(1, 11_980.));
        assert_eq!(
            (wrong.grade, wrong.at_ms, wrong.pass, wrong.measure),
            (Grade::Wrong, 5980., 0, 2)
        );
    }

    #[test]
    fn a_pass_first_read_at_the_end_of_an_inner_span_plays_that_span() {
        let mut judge = two_spans(&[(60, 5980.), (65, 12_000.)]);
        judge.at(at(0.));
        // A seek near the first span's end, first seen with the position held at that end (the
        // clock waits for its next buffer to wrap): the clock still plays the first span.
        judge.at(Moment {
            seeks: 2,
            ms: 6000.,
            published_ms: 5950.,
            ..at(0.)
        });
        // So the wrap goes into measure 6, not back to measure 2.
        let first = hit(&mut judge, 65, pass(3, 12_000.));
        assert_eq!(
            (first.grade, first.offset_ms, first.measure),
            (Grade::Perfect, Some(0.), 6)
        );
        judge.at(pass(3, 12_500.));
        assert_eq!(
            grades(judge.run()),
            [(Grade::Perfect, Some(1)), (Grade::Missed, Some(0))]
        );
    }

    #[test]
    fn a_loop_whose_last_span_ends_with_the_piece_goes_round_without_ending_the_run() {
        // Measures 2 and 9: 4 s to 6 s, then 18 s to the end, 20 s.
        let mut judge = judge_of(&[(60, 4000.), (62, 18_000.)], 0.);
        let spans: Vec<(f64, f64)> = [(2, 2), (9, 9)]
            .iter()
            .filter_map(|&(first, last)| judge.loop_ms(first, last))
            .collect();
        assert_eq!(spans, [(4000., 6000.), (18_000., 20_000.)]);
        judge.set_loop(spans);
        judge.at(pass(0, 3900.));
        hit(&mut judge, 60, pass(0, 4000.));
        hit(&mut judge, 62, pass(1, 18_000.));
        // The clock reads the piece's end for a buffer before it wraps, playing.
        assert!(judge.at(pass(1, 20_000.)).is_empty());
        assert!(!judge.ended());
        let again = hit(&mut judge, 60, pass(2, 4000.));
        assert_eq!((again.grade, again.pass), (Grade::Perfect, 2));
        assert!(!judge.ended());
        assert_eq!(judge.runs(), 0, "the same run");
        assert_eq!(judge.run().count(Grade::Missed), 0);
    }

    #[test]
    fn a_loop_made_while_playing_outside_it_owes_its_first_note() {
        let mut judge = judge_of(&[(60, 2000.)], 0.);
        judge.at(at(500.));
        // The loop is made, and the clock seeks to A; seen a little after.
        judge.set_loop(judge.loop_ms(1, 2));
        judge.at(pass(2, 2030.));
        assert_eq!(hit(&mut judge, 60, pass(2, 2030.)).grade, Grade::Perfect);
        // Made while the clock is inside it: what is behind is not owed again.
        let mut judge = judge_of(&[(60, 2000.), (62, 2100.)], 0.);
        judge.at(at(1900.));
        hit(&mut judge, 60, at(2000.));
        judge.set_loop(judge.loop_ms(1, 2));
        judge.at(at(2050.));
        judge.at(at(3000.));
        assert_eq!(
            grades(judge.run()),
            [(Grade::Perfect, Some(0)), (Grade::Missed, Some(1))]
        );
    }

    #[test]
    fn a_note_struck_early_is_not_owed_again_by_a_loop_made_or_cleared_before_it() {
        let mut judge = judge_of(&[(60, 2000.), (64, 2000.)], 0.);
        judge.at(at(1900.));
        hit(&mut judge, 60, at(1950.));
        judge.set_loop(judge.loop_ms(0, 1));
        judge.at(at(1960.));
        judge.set_loop([]);
        judge.at(at(1970.));
        // The other key of the chord is still to be struck.
        hit(&mut judge, 64, at(2000.));
        judge.at(at(5000.));
        assert_eq!(
            grades(judge.run()),
            [(Grade::Perfect, Some(0)), (Grade::Perfect, Some(1))]
        );
    }

    #[test]
    fn a_seek_starts_a_pass_afresh_and_drops_what_it_left_unjudged() {
        let mut judge = judge_of(&[(60, 1000.), (62, 4000.), (64, 4100.), (65, 6000.)], 0.);
        judge.at(at(900.));
        // Seeks add two to the counter. Back to measure 2 (4 s), seen 80 ms after it landed.
        judge.at(pass(2, 4080.));
        let struck = hit(&mut judge, 62, pass(2, 4090.));
        assert_eq!((struck.grade, struck.pass), (Grade::Good, 1));
        // The note at 1 s was left: never judged.
        judge.at(pass(2, 7000.));
        assert_eq!(
            grades(judge.run()),
            [
                (Grade::Good, Some(1)),
                (Grade::Missed, Some(2)),
                (Grade::Missed, Some(3))
            ]
        );
        // Back to the start: the first note is owed again.
        judge.at(pass(4, 0.));
        assert_eq!(hit(&mut judge, 60, pass(4, 1000.)).grade, Grade::Perfect);
        // Seen late, a seek never reaches into the measure before.
        let mut judge = judge_of(&[(60, 1950.), (62, 2000.)], 0.);
        judge.at(at(0.));
        judge.at(pass(2, 2050.));
        assert_eq!(hit(&mut judge, 60, pass(2, 2050.)).grade, Grade::Wrong);
        assert_eq!(hit(&mut judge, 62, pass(2, 2050.)).grade, Grade::Perfect);
    }

    #[test]
    fn a_seek_to_a_barline_owes_its_measure_whole_however_the_clock_rounds_it() {
        // Measures that start at 1333.33… and 1666.66… ms: the clock stands before one, after the
        // other. The note before each barline is not owed, the one on it is.
        for start in [4000. / 3., 5000. / 3.] {
            let notes = vec![note(0, 60, start - 40.), note(1, 62, start)];
            let stands = (start * 1e3).round() / 1e3;
            let judge = || Judge::new(notes.clone(), vec![0., start], 4000., W, 0.);
            // Made there, and sent there.
            let mut made = judge();
            made.at(at(stands));
            let mut sent = judge();
            sent.at(at(3000.));
            sent.at(pass(2, stands));
            for (mut judge, seeks) in [(made, 0), (sent, 2)] {
                assert_eq!(
                    hit(&mut judge, 62, pass(seeks, stands)).grade,
                    Grade::Perfect
                );
                judge.at(pass(seeks, 3000.));
                assert_eq!(judge.run().judgements().len(), 1, "{start}");
            }
        }
    }

    #[test]
    fn a_judge_made_in_the_middle_owes_nothing_behind() {
        let mut judge = judge_of(&[(60, 1000.), (62, 1200.)], 0.);
        // Its first moment: the hands changed while the piece played.
        judge.at(at(1100.));
        assert_eq!(hit(&mut judge, 60, at(1100.)).grade, Grade::Wrong);
        judge.at(at(5000.));
        assert_eq!(
            grades(judge.run()),
            [(Grade::Wrong, None), (Grade::Missed, Some(1))]
        );
    }

    #[test]
    fn what_is_owed_when_the_piece_has_ended_is_missed_and_a_new_run_follows() {
        let mut judge = judge_of(&[(60, 1000.), (62, 19_900.)], 0.);
        judge.at(at(900.));
        hit(&mut judge, 60, at(1000.));
        judge.at(at(19_000.));
        // Stopped at the end.
        let ended = Moment {
            playing: false,
            ..at(20_000.)
        };
        let missed = judge.at(ended).to_vec();
        assert_eq!(missed.len(), 1);
        assert_eq!(missed[0].grade, Grade::Missed);
        assert!(judge.finished().is_none());
        // Play again: from the start, another run.
        judge.at(pass(2, 0.));
        assert!(judge.run().is_empty());
        assert_eq!(judge.finished().map(|run| run.judgements().len()), Some(2));
        let again = hit(&mut judge, 60, pass(2, 1000.));
        assert_eq!((again.grade, again.pass), (Grade::Perfect, 0));
    }

    #[test]
    fn the_notes_owed_are_those_of_the_hands_played() {
        let n = |key, on_ms, hand| Note {
            key,
            velocity: 80,
            on_ms,
            off_ms: on_ms + 100.,
            hand,
            part: 0,
            measure: 0,
            element: None,
        };
        let timeline = Timeline::new(
            vec![
                n(48, 0., Hand::Left),
                n(72, 0., Hand::Right),
                n(50, 500., Hand::Left),
            ],
            vec![0.],
            1000.,
        );
        let keys = |playing| -> Vec<u8> {
            expected(&timeline, playing)
                .iter()
                .map(|note| note.key)
                .collect()
        };
        assert_eq!(keys(Playing::Right), [72]);
        assert_eq!(keys(Playing::Left), [48, 50]);
        assert_eq!(keys(Playing::Both), [48, 72, 50]);
        assert!(keys(Playing::Listen).is_empty());
        let clock = Clock::with_marks(1000., &Marks::default());
        assert!(Live::new(&timeline, Playing::Listen, 0., &clock).is_none());
        let both = |timeline: &Timeline, playing| {
            Live::new(timeline, playing, 0., &clock).map(|live| live.both())
        };
        assert_eq!(both(&timeline, Playing::Both), Some(true));
        assert_eq!(both(&timeline, Playing::Right), Some(false));
        assert_eq!(both(&timeline, Playing::Left), Some(false));
        // A piece for one hand is played whole by that hand.
        let alone = Timeline::new(vec![n(72, 0., Hand::Right)], vec![0.], 1000.);
        assert_eq!(both(&alone, Playing::Right), Some(true));
        // The places are the timeline's.
        let left = expected(&timeline, Playing::Left);
        assert_eq!(timeline.notes()[left[1].note].key, 50);
    }

    /// The second bar, that long a rest then a note each second, started a second before it: its judge
    /// for that latency, and its clock, which moves as it is told.
    fn before_the_second_bar(latency_ms: f64, rest: f64) -> (Live, Clock) {
        let n = |key, on_ms| Note {
            key,
            velocity: 80,
            on_ms,
            off_ms: on_ms + 100.,
            hand: Hand::Right,
            part: 0,
            measure: 0,
            element: None,
        };
        let notes = vec![n(59, 1_900.), n(60, 2_000. + rest), n(62, 3_000. + rest)];
        let timeline = Timeline::new(notes, vec![0., 2_000.], 5_000.);
        let marks = Marks {
            measures_ms: vec![0., 2_000.],
            ..Marks::default()
        };
        let clock = Clock::with_marks(5_000., &marks);
        clock.hold_time();
        clock.seek_ms(2_000.);
        let mut live = Live::new(&timeline, Playing::Right, latency_ms, &clock).unwrap();
        clock.set_lead(1_000.);
        clock.play();
        live.tick(&clock);
        (live, clock)
    }

    /// `key` arrives `ms` later.
    fn arrives(live: &mut Live, clock: &Clock, ms: u64, key: u8) -> Option<Judgement> {
        assert!(clock.advance(&clock.snapshot(), ms * 1_000));
        let (velocity, at) = (90, clock.now());
        live.key(Played { key, velocity, at }, clock, false)
    }

    #[test]
    fn a_key_struck_before_the_start_is_for_its_note_or_for_nothing() {
        let (mut live, clock) = before_the_second_bar(0., 0.);
        // Too soon, the right one or not; then another one, as early as the right one can be.
        for (ms, key) in [(0, 60), (0, 64), (880, 59), (10, 64)] {
            assert_eq!(arrives(&mut live, &clock, ms, key), None, "{key}");
        }
        let right = arrives(&mut live, &clock, 10, 60).unwrap();
        assert_eq!((right.grade, right.note), (Grade::Good, Some(1)));
        assert_eq!((right.offset_ms, right.at_ms), (Some(-100.), 2_000.));
        // Struck, it is not missed; and once it plays, another one is a mistake.
        let wrong = arrives(&mut live, &clock, 1_000, 64).unwrap();
        assert_eq!((wrong.grade, wrong.measure), (Grade::Wrong, 1));
        assert_eq!((live.run().judgements().len(), live.pass()), (2, 0));
    }

    /// 200 ms to come from the piano: struck before the start, a key arrives once the piece plays.
    #[test]
    fn a_key_struck_before_the_start_is_no_mistake_however_late_it_arrives() {
        let (mut live, clock) = before_the_second_bar(200., 0.);
        // Struck 150 ms before, then 60: for nothing. The right one at 40.
        for (ms, key) in [(1_050, 60), (90, 64)] {
            assert_eq!(arrives(&mut live, &clock, ms, key), None, "{key}");
        }
        let right = arrives(&mut live, &clock, 20, 60).unwrap();
        assert_eq!((right.grade, right.offset_ms), (Grade::Perfect, Some(-40.)));
        // Struck 10 ms after.
        let wrong = arrives(&mut live, &clock, 50, 64).unwrap();
        assert_eq!(wrong.grade, Grade::Wrong);
    }

    #[test]
    fn a_key_struck_before_a_start_on_a_rest_is_for_nothing() {
        let (mut live, clock) = before_the_second_bar(0., 500.);
        for (ms, key) in [(950, 60), (0, 64)] {
            assert_eq!(arrives(&mut live, &clock, ms, key), None, "{key}");
        }
        // The rest is played: a key struck in it is one too many.
        let wrong = arrives(&mut live, &clock, 100, 64).unwrap();
        assert_eq!(wrong.grade, Grade::Wrong);
    }

    #[test]
    fn the_live_judge_reads_keys_on_the_clock_only_while_it_plays() {
        let n = |key, on_ms| Note {
            key,
            velocity: 80,
            on_ms,
            off_ms: on_ms + 100.,
            hand: Hand::Right,
            part: 0,
            measure: 0,
            element: None,
        };
        let timeline = Timeline::new(vec![n(60, 0.), n(62, 1000.)], vec![0.], 2000.);
        let clock = Clock::with_marks(2000., &Marks::default());
        let mut live = Live::new(&timeline, Playing::Right, 0., &clock).unwrap();
        let key = |key, velocity| Played {
            key,
            velocity,
            at: Instant::now(),
        };
        // Paused: not judged.
        assert_eq!(live.key(key(60, 90), &clock, false), None);
        clock.play();
        // Playing at 0, standing there: the first note, perfect; let go: nothing.
        let judgement = live.key(key(60, 90), &clock, false).unwrap();
        assert_eq!(judgement.grade, Grade::Perfect);
        assert_eq!(live.key(key(60, 0), &clock, false), None);
        // At the end (the clock stops there), the note left is missed.
        let snapshot = clock.snapshot();
        clock.advance(&snapshot, 2_000_000);
        assert!(!clock.playing());
        let missed = live.tick(&clock).to_vec();
        assert_eq!(missed.len(), 1);
        assert_eq!(missed[0].note, Some(1));
        assert_eq!(live.run().count(Grade::Perfect), 1);
    }
}
