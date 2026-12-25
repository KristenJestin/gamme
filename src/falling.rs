//! The falling notes: each note drops toward the key that plays it, its length how long it is
//! held, and reaches the keyboard at the moment it is due. Drawn at every frame in one canvas, in
//! plain shapes ([`Shape`]) on whole pixels of the window.
//!
//! The keys are never wider than 36 pixels: what is left of the width shows more of the piano around
//! the piece's octaves, and the taller the area, the more of the piece is seen ahead
//! ([`Layout::new`]).
//!
//! The right hand is the accent, the left the second colour; a note on a black key is darker. A
//! note is one rounded shape, a little lighter toward its top. A key sounds in its hand's colour
//! while the piece plays it, and in the hit colour while it is lit from outside ([`Lights`]: the
//! keys the player strikes); a key that sounds is pressed: its front edge is out of sight. The black
//! keys are the night's colour, or a slate where the night would melt into the ground above them.
//!
//! The finger the score writes on a note (§4.3 of `docs/design.md`) is a figure at its foot, the end
//! that reaches the key, in the ink that reads best on the note: larger where the note has room,
//! smaller where it has less. A note too short for it has it in the text's ink, just above itself in
//! its own column; where even that would touch another note, the finger is left to the score
//! ([`Layout::finger`]).
//!
//! A judgement (`flash.rs`) flashes in its grade's colour on the note it judged, while that note
//! is near the keys, and on its key, and its word is on the key and fades: one word for the
//! notes of a chord judged alike.
//!
//! The notes may be weaker than whole ([`faded`], from the ladder's step: `aid.rs`), down to none:
//! fainter, their fingers with them, and shown later, never shorter. One that comes in is seen
//! through until it is there: it hides neither the line nor the note behind it. A note judged is
//! whole again as its judgement flashes. The rest is as it is with whole notes: the keyboard, the keys that
//! sound, the lines of the measures, the judgements.
//!
//! The hit effects (`effects.rs`) are drawn over them while they are on; off, nothing here
//! changes.
//!
//! What leads the player is asked for with a [`Guide`], and drawn only then: the hand the computer
//! plays kept quiet, the names on the white keys, the bars named at the left of their lines, a beam
//! over each key the piece plays, and what is said beside a key in a bubble. Its texts are made
//! ahead, never at a frame: painting one formats nothing. A bubble is as large as its words in every
//! window, over the keys, and goes where it hides no note to be played while it is said
//! ([`Layout::bubble`]): at the other side of its key, or higher.
//!
//! While bars are repeated ([`Guide::spans`]), what comes down is what the clock will play, in its
//! order: the line of time ahead is made of the stretches it goes through ([`unrolled`], the rule of
//! `clock.rs`), and the notes, their fingers and the bars are placed on that line. A note stops at
//! the end of its stretch, as its sound does. Between two stretches is a seam: a line stronger than
//! a bar's, with the name of the bar that follows, on a plate of the ground's colour where a note is
//! under it; a second line over the first, and "Again from" in words, where the repeat starts again.
//!
//! One passage changes into the next ([`Guide::change`], `passage_change.rs`) on that line: past the
//! first seam the notes are fainter and further apart, and once the piece is there they close up and
//! get their colour back ([`Closing`]). Only their distance to the keys is stretched, so that each note
//! still reaches its key when it is due. A passage left before its end goes down and fades.
//!
//! **The hands** ([`Guide::hands`], `hand_view.rs`) lie on the keys, seen through, their palms in a strip kept
//! free under them, with a number on each fingertip; behind the notes, a band says which keys each hand
//! is over as they come down, and a word where it goes elsewhere. The names of the keys are written over
//! the hands, and the numbers are kept clear of them. The hands are filled by the non-zero rule: two
//! fingers on touching keys overlap. With the hands, every note of the player's has its finger: on a white
//! plate when the score writes it, bare when it is a suggestion.
//!
//! **A key struck does not change where the fingers are written**: each place is looked for among all the
//! notes around, so it is kept from a frame to the next ([`Worked`]) while those notes are the same.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};
use std::time::Instant;

use gpui_design_system::color::{TEXT_CONTRAST, contrast, hex, mix, readable};
use gpui_design_system::{Palette, Type as _};
use gpui_kit::*;

use crate::aid::{self, Shows};
use crate::clock::Spans;
use crate::effects::{self, Effects};
use crate::fingering::Finger as Of;
use crate::flash::{self, Flash, Flashes, Inks};
use crate::hand::Board;
use crate::hand_view::{self, Drawn, Move, Pass, Placed, Plan};
use crate::judge::Grade;
use crate::keyboard::{Keyboard, Lights, is_black};
use crate::meter;
use crate::passage_change;
use crate::practice::{EARLY_MS, Playing};
use crate::spelling::{NoteNames, Pitch};
use crate::theme;
use crate::timeline::{Hand, Note, Timeline};

/// How much of the piece the falling area shows ahead of now at least, in ms at its own tempo: what
/// a low one shows. The ladder's weaker notes come late against it at any height (`aid.rs`): how far
/// ahead they are seen is a step of the learning, not a matter of room.
pub const LOOKAHEAD_MS: f64 = 3_000.;

/// The most it shows, in a tall area.
const LOOKAHEAD_MOST_MS: f64 = 10_000.;

/// How many pixels a second of the piece takes, between the two: an eighth note of an easy piece
/// still has the room of its finger.
const SECOND_TALL: f64 = 75.;

/// The widest a white key is, in pixels: those of a whole piano on a wide window. The room left
/// shows more keys, never wider ones.
const WHITE_MOST: f32 = 36.;

/// The narrowest, in pixels.
const WHITE_LEAST: f32 = 4.;

/// How many times as high as wide a white key is, where the canvas has the height.
const KEY_TALL: f32 = 3.5;

/// How many pixels of the piece around the falling area count for where the fingers go: more than
/// a finger's plate and what is kept free around it.
const FINGER_REACH: f32 = 48.;

/// How high a key's front edge is, in pixels; none of it shows while the key is pressed.
pub const LIP: f32 = 4.;

/// What is left free between a note and the one after it on the same key, in pixels.
const APART: f32 = 4.;

/// What is left free on each side of a note over its key, in pixels.
const ASIDE: f32 = 2.;

/// The least height of a note, in pixels, however short it is.
const LEAST: f32 = 8.;

/// How round the corners of a note are, and those of a key's foot, in pixels.
const NOTE_ROUND: f32 = 6.;
const KEY_ROUND: f32 = 5.;

/// How much of its colour a note of the hand the player does not play has, over the ground's.
const QUIET: f32 = 0.26;

/// How much of its hand's colour a key of that hand has as it sounds, over the key's own.
const QUIET_KEY: f32 = 0.4;

/// How strong the light over a key that sounds is where it meets the key.
const BEAM: f32 = 0.3;

/// The names on the white keys: the size of their text, at rest and on a lit key, the height of
/// their line, and what is left under it to the key's foot, in pixels.
const NAME_TEXT: f32 = 12.;
const NAME_LIT: f32 = 14.;
const NAME_TALL: f32 = 14.;
const NAME_UP: f32 = 9.;

/// Where the word of a judgement is: how far under the edge of the keys, for no falling note to be
/// behind it, and how far it rises from there, in pixels.
const WORD_DOWN: f32 = 8.;
const WORD_RISE: f32 = 4.;

/// The narrowest white key that is named. The syllables are wider: on keys narrower than the second,
/// only the Cs have theirs, and a lit key's is larger only from the third on.
const NAME_LEAST: f32 = 16.;
const SYLLABLES_LEAST: f32 = 20.;
const SYLLABLES_LARGE: f32 = 24.;

/// The names of the bars: the size of their text, the height of their line, how far they are from
/// the canvas's left edge and over their bar's line, in pixels.
const LABEL_TEXT: f32 = 12.;
const LABEL_TALL: f32 = 14.;
const LABEL_LEFT: f32 = 14.;
const LABEL_UP: f32 = 5.;

/// What is left free between a bar's name and a note beside it, in pixels.
const LABEL_ASIDE: f32 = 4.;

/// How far from the canvas's left edge a bar's name goes at most: one longer is not written.
const LABELS_MOST: f32 = 120.;

/// How far apart the moments of two names are at least, in pixels, when one is a seam's: a line and
/// what its plate has over and under it, and one more for the rounding.
const LABELS_APART: f32 = LABEL_TALL + 3.;

/// The most stretches of a repeat laid out ahead, and as many behind: more than a tall area shows of
/// any bar that can be played. It only bounds what a bar next to nothing long would ask for.
const STRETCHES_MOST: usize = 128;

/// Two moments nearer than this, in ms, are one: the clock counts whole microseconds.
const HAIR_MS: f64 = 5e-4;

/// How much further than they are the notes of a passage still to come are drawn, and how much of its
/// colour each has.
const APART_TO_COME: f64 = 0.35;
const SHARE_TO_COME: f32 = 0.45;

/// How far the notes of a passage left go down as they fade, by the height of the area.
const LEFT_DOWN: f32 = 0.25;

/// How a bubble is laid out, in pixels.
struct BubbleSize {
    /// Around its text: on each side, at the top, at the foot.
    side: f32,
    top: f32,
    foot: f32,
    /// The size of a text and the height of its line.
    title: (f32, f32),
    line: (f32, f32),
}

/// In a window of any size: the text of a lit key's name, and that of a key at rest.
const BUBBLE: BubbleSize = BubbleSize {
    side: 10.,
    top: 4.,
    foot: 5.,
    title: (NAME_LIT, 18.),
    line: (NAME_TEXT, 15.),
};

/// How round a bubble is, how far from its key and how far over the keys (or over another), in
/// pixels.
const BUBBLE_ROUND: f32 = 8.;
const BUBBLE_AWAY: f32 = 9.;
const BUBBLE_UP: f32 = 5.;

/// The point of a bubble toward its key: how far it goes, which is half its height, and how far its
/// middle is from the bubble's foot.
const POINT: f32 = 7.;
const POINT_UP: f32 = 13.;

/// How much higher than just over the keys a bubble is still by its key, in pixels: over another, and a
/// little more. Further up, nothing would tell what it is about.
const BUBBLE_RAISED: f32 = 64.;

/// The room the name of a passage that comes takes at the top of the notes, in their middle, in
/// pixels: its width and its height (`play_screen.rs` draws it over the canvas).
pub const PASSAGE_ROOM: (f32, f32) = (240., 48.);

/// With the hands, how high the keys are at most against the canvas, and the strip under them for the
/// palms: so many pixels for one of the canvas, less so many, and no more than so many on keys of
/// [`WHITE_MOST`]. The lower the window, the less of the palm.
const HAND_KEYS: f32 = 0.325;
const STRIP: (f32, f32, f32) = (0.425, 78., 128.);

/// In a low window, how high the keys stay on keys of [`WHITE_MOST`], and the strip: on shorter keys the
/// thumb is too near the other fingers for the hand at rest (`hand_view.rs` has none on them). The strip keeps the room of the words under a bracket ([`BRACKET_LINE`]), narrow keys or not.
/// The notes keep the rest: no more than these parts of the canvas are taken.
const HAND_KEYS_LEAST: (f32, f32) = (104., 0.58);
const STRIP_LEAST: (f32, f32) = (36., 0.14);

/// How much of its colour a hand has over the keys; under them it is as it looks on a white one, but solid.
const HAND_OVER: f32 = 0.62;

/// How much white is over a finger on its lit key, for it not to be lost there.
const HAND_LIT: f32 = 0.5;

/// Over how much the hand fades out, and how far under its wrist it is gone, on keys of [`WHITE_MOST`];
/// how much of it is left half way.
const HAND_FADES: (f32, f32) = (70., 16.);
const HAND_HALF: f32 = 0.6;

/// The numbers on the fingertips: the radius of a plate and the size of its figure, at rest then for a
/// finger that plays; the ring around it.
const TIP: (f32, f32) = (9.5, 12.5);
const TIP_PLAYS: (f32, f32) = (11.5, 14.);
const TIP_RING: f32 = 1.8;

/// The bracket under keys too far apart for a hand: how thick, and how far its ends go up; then the size
/// of its words and the height of their lines.
const BRACKET: f32 = 3.;
const BRACKET_UP: f32 = 10.;
const BRACKET_TEXT: f32 = 13.;
const BRACKET_LINE: f32 = 18.;

/// How much of its hand's colour a band has, and its edges; how far before a move it starts to lean.
const BAND: f32 = 0.13;
const BAND_EDGE: f32 = 0.5;
const BAND_LEANS: f32 = 24.;

/// What tells the play screen which keyboard was painted.
pub type OnBoard = std::rc::Rc<dyn Fn(Board, &mut Window, &mut App)>;

/// The hands over the keys, at a frame.
#[derive(Clone)]
pub struct HandsOver {
    /// None while it is made: their room is kept.
    pub plan: Option<Arc<Plan>>,
    /// Whose hands are shown.
    pub playing: Playing,
    pub drawn: Vec<Drawn>,
    /// Where they are laid before anything is played, for the sentence.
    pub laid: Vec<Placed>,
    /// The wrong key struck last, while it is said.
    pub wrong: Option<u8>,
    pub on_board: OnBoard,
}

impl std::fmt::Debug for HandsOver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HandsOver")
            .field("playing", &self.playing)
            .field("drawn", &self.drawn)
            .field("wrong", &self.wrong)
            .finish_non_exhaustive()
    }
}

/// What leads the player over the notes and the keys. The default draws nothing more.
#[derive(Clone, Debug, Default)]
pub struct Guide {
    /// The hand the player does not play: its notes are quiet, with no finger on them, and no beam
    /// is over its keys, which are quiet too as they sound.
    pub quiet: Option<Hand>,
    /// Whether nobody plays the quiet hand: its keys stay up.
    pub silent: bool,
    /// The keys are named: every C, and every white key of the piece's own keyboard (the one given,
    /// before it is widened). None: no name.
    pub names: Option<NoteNames>,
    /// What is written at the left of each bar's line, in the order of play, as it is written
    /// ([`Guide::bar_labels`]); an empty text is not. None: no label. Empty: they are counted from 1.
    pub bars: Option<Arc<[SharedString]>>,
    /// Said beside keys, just over them; the first are the nearest.
    pub bubbles: Arc<[Bubble]>,
    /// From when to when in the piece they are said, in ms: they stay where they hide no note that
    /// comes down in that time. None: only now.
    pub said_ms: Option<(f64, f64)>,
    /// Whether the name of a passage is over the notes now ([`PASSAGE_ROOM`]): no bubble is under it.
    pub passage: bool,
    /// A faint column of light over each key the piece plays, in its hand's colour.
    pub beams: bool,
    /// The bars the clock goes round, as it was given them (`Clock::set_spans`): what comes down is
    /// what it plays. None: the piece as it is written.
    pub spans: Spans,
    /// How the passage played follows the one before. None: the bars repeated are drawn alike, and
    /// nothing moves but as it is played.
    pub change: Option<passage_change::Look>,
    /// The hands on the keys, and the fingers suggested. None: no hand, the score's fingers alone.
    pub hands: Option<HandsOver>,
    /// Where the frame before wrote the fingers.
    pub worked: Worked,
}

/// What a frame worked out and the next one takes again, unless what it is made of has changed: the same
/// one is given to every frame of a screen. A new one only makes that frame work it all out.
#[derive(Clone, Debug, Default)]
pub struct Worked(Rc<RefCell<FingerPlaces>>);

/// Where the fingers of the notes around are written ([`Layout::finger`]), each found when it is asked.
#[derive(Debug, Default)]
struct FingerPlaces {
    /// What they are found from: the layout, then the key, the start and the end of each note.
    layout: Option<Layout>,
    notes: Vec<(u8, f64, f64)>,
    found: Vec<Option<Option<Finger>>>,
}

impl FingerPlaces {
    /// `notes` are those of the frame, on `layout`: nothing found for others is left.
    fn look_at(&mut self, layout: &Layout, notes: &[&Note]) {
        let of = |note: &Note| (note.key, note.on_ms, note.off_ms);
        let same = self.layout == Some(*layout)
            && self.notes.len() == notes.len()
            && self.notes.iter().zip(notes).all(|(was, is)| *was == of(is));
        if same {
            return;
        }
        self.layout = Some(*layout);
        self.notes.clear();
        self.notes.extend(notes.iter().map(|note| of(note)));
        self.found.clear();
        self.found.resize(notes.len(), None);
    }

    /// [`Layout::finger`], of what was looked at last.
    fn at(&mut self, own: usize, layout: &Layout, notes: &[&Note]) -> Option<Finger> {
        *self.found[own].get_or_insert_with(|| {
            #[cfg(test)]
            WORK.with_borrow_mut(|work| work.fingers += 1);
            layout.finger(own, notes)
        })
    }
}

/// `path` without its triangles that are out of `rect`, where alone it is to be seen: each costs, seen or
/// not. It keeps the bounds of the whole: a gradient is laid over them.
fn part_of(path: &Path<Pixels>, rect: Rect, origin: Point<Pixels>) -> Path<Pixels> {
    // For the rounding of what is masked.
    const MORE: f32 = 2.;
    let left = f32::from(origin.x) + rect.x - MORE;
    let top = f32::from(origin.y) + rect.y - MORE;
    let (right, foot) = (left + rect.w + 2. * MORE, top + rect.h + 2. * MORE);
    let mut part = Path::new(origin);
    part.bounds = path.bounds;
    for corners in path.vertices.chunks(3) {
        let all = |out: &dyn Fn(f32, f32) -> bool| {
            let mut at = corners.iter().map(|corner| corner.xy_position);
            at.all(|at| out(f32::from(at.x), f32::from(at.y)))
        };
        let out = all(&|x, _| x < left)
            || all(&|x, _| x > right)
            || all(&|_, y| y < top)
            || all(&|_, y| y > foot);
        if !out {
            part.vertices.extend_from_slice(corners);
        }
    }
    part
}

/// What was worked out and painted since it was last asked, for the tests.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Work {
    /// The frames painted, and the fingers' places looked for.
    pub paints: usize,
    pub fingers: usize,
}

#[cfg(test)]
thread_local! {
    static WORK: RefCell<Work> = RefCell::default();
}

#[cfg(test)]
pub fn work_done() -> Work {
    WORK.take()
}

impl Guide {
    /// The labels of bars the score names `names`, in the order of play: "Bar 4". One without a name
    /// has none.
    pub fn bar_labels(names: &[SharedString]) -> Arc<[SharedString]> {
        let label = |name: &SharedString| match name.is_empty() {
            true => SharedString::default(),
            false => format!("Bar {name}").into(),
        };
        names.iter().map(label).collect()
    }

    /// The label of the bar at `measure` in the order of play.
    fn bar(&self, measure: usize) -> Option<SharedString> {
        let bars = self.bars.as_ref()?;
        if bars.is_empty() {
            return Some(counted(measure));
        }
        bars.get(measure).filter(|bar| !bar.is_empty()).cloned()
    }

    /// What is written at the seam before the bar at `measure`, whether the bars are named or not.
    /// One the score gives no name has none here either: a number would be another bar's.
    fn seam(&self, measure: usize, seam: Seam) -> Option<SharedString> {
        let bar = match self.bars {
            Some(_) => self.bar(measure),
            None => Some(counted(measure)),
        };
        match (seam, bar) {
            (Seam::On, bar) => bar,
            (Seam::Again, Some(bar)) => Some(again_from(&bar)),
            (Seam::Again, None) => Some(SharedString::new_static("Again")),
        }
    }
}

/// The label of the bar at `measure`, counted from 1; each is made once.
fn counted(measure: usize) -> SharedString {
    thread_local! {
        static COUNTED: RefCell<Vec<SharedString>> = const { RefCell::new(Vec::new()) };
    }
    COUNTED.with_borrow_mut(|labels| {
        for number in labels.len() + 1..=measure + 1 {
            labels.push(format!("Bar {number}").into());
        }
        labels[measure].clone()
    })
}

/// What is said where the repeat starts again, from the bar labelled `bar`; each is made once.
fn again_from(bar: &SharedString) -> SharedString {
    thread_local! {
        static AGAIN: RefCell<HashMap<SharedString, SharedString>> = RefCell::new(HashMap::new());
    }
    AGAIN.with_borrow_mut(|known| {
        let said = known.entry(bar.clone()).or_insert_with(|| {
            let said = match bar.strip_prefix("Bar ") {
                Some(name) => format!("Again from bar {name}"),
                None => format!("Again from {bar}"),
            };
            said.into()
        });
        said.clone()
    })
}

/// How a stretch of a repeat is come to: from the one before it, or from the last, all over again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seam {
    On,
    Again,
}

/// A part of the piece the clock plays without a jump, and where it is on the line of time ahead:
/// the piece's own time where the position stands, going on past each seam.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stretch {
    /// Its first bar.
    first: usize,
    /// From when to when in the piece, in ms; without an end on a side where no jump is.
    from: f64,
    to: f64,
    /// What a moment of the piece takes to be on the line.
    shift: f64,
    /// How it is come to, when it is by a jump.
    seam: Seam,
}

impl Stretch {
    /// The piece as it is written.
    const WRITTEN: Stretch = Stretch {
        first: 0,
        from: f64::NEG_INFINITY,
        to: f64::INFINITY,
        shift: 0.,
        seam: Seam::On,
    };

    /// Where `ms` of the piece is on the line, in whole microseconds as the clock's: the end of a
    /// stretch is the start of the next, not a rounding away from it.
    fn at(&self, ms: f64) -> f64 {
        ((ms + self.shift) * 1e3).round() / 1e3
    }
}

/// The stretches the clock plays from `position` on while it goes round `spans`, in order, as far as
/// `ahead` ms, with those `behind`; and the position on their line.
///
/// It is the clock's own rule: on to the end of the first span that ends after the position, even
/// from before its start, then from the start of the next, the first after the last; past the last
/// one, the piece as it is written.
///
/// Standing at the very end of a span, the position is the start of the next: the window holds it
/// there until the sound goes round (`Clock::position_ms`), and what follows the span in the piece is
/// not to come. Inside a span it is taken to have come by the jump, which lets go what was held; the
/// spans before are those of the pass before.
fn unrolled(
    timeline: &Timeline,
    spans: Spans,
    position: f64,
    (behind, ahead): (f64, f64),
) -> (f64, Vec<Stretch>) {
    // Held to the last bar, and those of no length left out, as the clock does.
    let last = timeline.measure_count().saturating_sub(1);
    let held = spans.as_slice().iter();
    let held = Spans::of(held.map(|&(first, end)| (first.min(last), end.min(last))));
    let end_ms = timeline.duration_ms();
    let start_of = |measure: usize| {
        let start = timeline.measure_start_ms(measure);
        start.map_or(end_ms, |ms| ms.min(end_ms))
    };
    let mut round: Vec<Stretch> = held
        .as_slice()
        .iter()
        .map(|&(first, last)| Stretch {
            first,
            from: start_of(first),
            to: start_of(last + 1),
            ..Stretch::WRITTEN
        })
        .filter(|span| span.from < span.to)
        .collect();
    if let Some(first) = round.first_mut() {
        first.seam = Seam::Again;
    }
    let ended = round
        .iter()
        .position(|span| (span.to - position).abs() < HAIR_MS);
    let (turn, position) = match ended {
        Some(ended) => {
            let next = (ended + 1) % round.len();
            (Some(next), round[next].from)
        }
        None => (round.iter().position(|span| position < span.to), position),
    };
    let Some(turn) = turn else {
        return (position, vec![Stretch::WRITTEN]);
    };
    let mut current = round[turn];
    if position < current.from {
        current.from = f64::NEG_INFINITY;
    }

    let mut line = Vec::new();
    let (mut at, mut start) = (turn, current.from);
    while start > position - behind && line.len() < STRETCHES_MOST {
        at = (at + round.len() - 1) % round.len();
        let span = round[at];
        start -= span.to - span.from;
        line.push(Stretch {
            shift: start - span.from,
            ..span
        });
    }
    line.reverse();
    line.push(current);
    let (mut at, mut end) = (turn, current.to);
    for _ in 0..STRETCHES_MOST {
        if end > position + ahead {
            break;
        }
        at = (at + 1) % round.len();
        let span = round[at];
        line.push(Stretch {
            shift: end - span.from,
            ..span
        });
        end += span.to - span.from;
    }
    (position, line)
}

/// The notes struck in `stretches`, on their line, that sound after `from` and start by `until`: each
/// with its place in the timeline, let go at the end of its stretch at the latest.
fn notes_on(
    timeline: &Timeline,
    stretches: &[Stretch],
    from: f64,
    until: f64,
) -> Vec<(usize, Note)> {
    let notes = timeline.notes();
    let mut struck = Vec::new();
    for stretch in stretches {
        let first = notes.partition_point(|note| note.on_ms < stretch.from);
        for (index, note) in notes.iter().enumerate().skip(first) {
            let on_ms = stretch.at(note.on_ms);
            if note.on_ms >= stretch.to || on_ms > until {
                break;
            }
            let off_ms = stretch.at(note.off_ms.min(stretch.to));
            if off_ms > from {
                struck.push((
                    index,
                    Note {
                        on_ms,
                        off_ms,
                        ..*note
                    },
                ));
            }
        }
    }
    struck
}

/// The start of a bar on the line of time ahead.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Bar {
    /// In the order of play.
    measure: usize,
    at: f64,
    /// The jump that leads to it, still to come.
    seam: Option<Seam>,
}

/// The bars of `stretches` that start by `until`, the one the piece stands in first.
fn bars_on(timeline: &Timeline, stretches: &[Stretch], position: f64, until: f64) -> Vec<Bar> {
    let mut bars = Vec::new();
    let to_play = stretches
        .iter()
        .filter(|stretch| stretch.at(stretch.to) > position);
    for stretch in to_play {
        let at = stretch.at(stretch.from);
        if at > until {
            break;
        }
        let mut measure = if at > position {
            bars.push(Bar {
                measure: stretch.first,
                at,
                seam: Some(stretch.seam),
            });
            timeline.measure_at(stretch.from) + 1
        } else {
            timeline.measure_at(position)
        };
        while let Some(start) = timeline.measure_start_ms(measure) {
            let at = stretch.at(start);
            if start >= stretch.to || at > until {
                break;
            }
            bars.push(Bar {
                measure,
                at,
                seam: None,
            });
            measure += 1;
        }
    }
    bars
}

/// Where what is ahead is drawn while passages follow each other: its distance to the keys stretched
/// past the first seam, and before it for as long as the passage closes up.
#[derive(Clone, Copy, Debug)]
struct Closing {
    position: f64,
    /// From the position to the first seam, in ms.
    seam: f64,
    /// How many times as far as it is what is before the seam is drawn, and what is after it.
    here: f64,
    after: f64,
    /// How much of its colour a note has before the seam.
    share: f32,
}

impl Closing {
    fn new(change: Option<passage_change::Look>, bars: &[Bar], position: f64) -> Self {
        let first = bars.iter().find(|bar| bar.seam.is_some());
        let seam = first.map_or(f64::INFINITY, |bar| bar.at - position);
        // As the seam reaches the keys, `here` starts where `after` was.
        let left = change.map_or(0., |change| change.left);
        let still = change.is_none();
        Self {
            position,
            seam,
            here: 1. + APART_TO_COME * f64::from(left),
            after: match still || first.is_none() {
                true => 1.,
                false => 1. + APART_TO_COME,
            },
            share: 1. - (1. - SHARE_TO_COME) * left,
        }
    }

    /// Where the moment `ms` of the line is drawn. What has reached the keys is where it is.
    fn drawn(&self, ms: f64) -> f64 {
        let ahead = ms - self.position;
        if ahead <= 0. || (self.here, self.after) == (1., 1.) {
            return ms;
        }
        let past = (ahead - self.seam).max(0.);
        self.position + (ahead - past) * self.here + past * self.after
    }

    /// Puts `bars` where they are drawn, without those then out of the area, which shows `ahead_ms`.
    fn place(&self, bars: &mut Vec<Bar>, ahead_ms: f64) {
        for bar in bars.iter_mut() {
            bar.at = self.drawn(bar.at);
        }
        bars.retain(|bar| bar.at <= self.position + ahead_ms);
    }

    /// The moment of the line drawn at `drawn`.
    fn moment(&self, drawn: f64) -> f64 {
        let ahead = drawn - self.position;
        if ahead <= 0. || (self.here, self.after) == (1., 1.) {
            return drawn;
        }
        let past = (ahead - self.seam * self.here).max(0.);
        self.position + (ahead - past) / self.here + past / self.after
    }

    /// How much of its colour a note due in `due` ms has.
    fn share(&self, due: f64) -> f32 {
        match due >= self.seam - HAIR_MS && self.after > 1. {
            true => SHARE_TO_COME,
            false => self.share,
        }
    }
}

/// The judgement that shows at `now` on the note at `index`, due in `due` ms: near the keys only.
/// Where the bars come back (`again`), a short one does within a flash: a note still to come has it
/// only while it may have been struck early, which a miss never was.
fn judged(flashes: &Flashes, index: usize, due: f64, again: bool, now: Instant) -> Option<Flash> {
    if due.abs() > flash::NEAR_MS {
        return None;
    }
    let found = flashes.on_note(index, now)?;
    let early = match found.grade {
        Grade::Missed => 0.,
        _ => (EARLY_MS - f64::from(found.ms(now))).max(0.),
    };
    (!again || due <= early).then_some(found)
}

/// How whole a note shows, at least, while its key is held.
const HELD: f32 = 0.6;

/// How much of white, or of the night, a note held takes.
const HELD_SHARE: f32 = 0.4;

/// The colour of what glows for a key held: its hand's, made lighter, or deeper over a light `ground`, where
/// lighter would fade: whichever stands out more. That of its judgement would put the left hand's out:
/// the two make a grey.
pub fn held_color(hand: Hand, black: bool, ground: Hsla) -> Hsla {
    let color = Look::hand(hand, black);
    let [lighter, deeper] =
        [0xFFFFFF, theme::NIGHT].map(|toward| mix(color, hex(toward), HELD_SHARE));
    // The old colour, over any ground.
    match ground.l >= 0. || contrast(lighter, ground) >= contrast(deeper, ground) {
        true => lighter,
        false => deeper,
    }
}

/// Whether the key of the note at `index`, due in `due` ms, is held (`hold.rs`). Where the bars come back
/// (`again`), the note still to come is not the one held.
fn glowing(flashes: &Flashes, index: usize, due: f64, again: bool) -> bool {
    let held = flashes.held().iter().any(|held| held.note == index);
    held && (!again || due <= EARLY_MS)
}

/// Something said beside a key.
#[derive(Clone, Debug, PartialEq)]
pub struct Bubble {
    pub key: u8,
    pub title: SharedString,
    /// Smaller, under the title.
    pub line: Option<SharedString>,
    pub of: Said,
    /// At the key's left, where the canvas has the room.
    pub before: bool,
}

/// What a bubble is about, which gives its colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Said {
    /// A key that hand plays.
    Hand(Hand),
    /// A key struck that was not to be.
    Wrong,
}

/// The names of an octave's keys, in letters then in syllables; empty for a black one. Made once.
static KEY_NAMES: LazyLock<[[SharedString; 12]; 2]> = LazyLock::new(|| {
    [NoteNames::Letters, NoteNames::Syllables].map(|names| {
        std::array::from_fn(|key| {
            (0..7)
                .find_map(|letter| Pitch::of(letter, 0, key as u8))
                .map(|pitch| SharedString::from(pitch.name(names)))
                .unwrap_or_default()
        })
    })
});

fn key_name(key: u8, names: NoteNames) -> SharedString {
    let of = match names {
        NoteNames::Letters => &KEY_NAMES[0],
        NoteNames::Syllables => &KEY_NAMES[1],
    };
    of[usize::from(key % 12)].clone()
}

/// The colours of the falling notes and the keyboard.
#[derive(Clone, Copy)]
struct Look {
    ground: Hsla,
    line: Hsla,
    now: Hsla,
    white: Hsla,
    black: Hsla,
    /// Around a black key.
    rim: Hsla,
    gap: Hsla,
    /// A finger written on the ground.
    text: Hsla,
    /// A bar's name on the ground.
    faint: Hsla,
    /// The name of a white key at rest.
    name: Hsla,
    inks: Inks,
}

/// The least contrast of a black key with the ground above it, and with the white keys.
const KEY_CONTRAST: f32 = 3.;

impl Look {
    fn of(p: &Palette) -> Self {
        let (paper, night) = (hex(theme::PAPER), hex(theme::NIGHT));
        let gap = mix(night, paper, 0.35);
        let (black, rim) = if contrast(night, p.card) >= KEY_CONTRAST {
            (night, gap)
        } else {
            // Halfway for the eye between a dark ground and the white keys, rimmed by the night.
            (mix(night, paper, 0.46), night)
        };
        Self {
            ground: p.card,
            line: p.line,
            now: p.line2,
            white: paper,
            black,
            rim,
            gap,
            text: p.text,
            faint: readable(p.faint, p.card, TEXT_CONTRAST),
            name: readable(mix(night, paper, 0.46), paper, TEXT_CONTRAST),
            inks: Inks::of(p),
        }
    }

    /// What a bubble is filled with, and the ink that reads on it.
    fn bubble(&self, of: Said) -> (Hsla, Hsla) {
        let fill = match of {
            Said::Hand(hand) => Self::hand(hand, false),
            Said::Wrong => self.inks.get(Grade::Wrong),
        };
        (fill, readable(Self::ink_on(fill), fill, TEXT_CONTRAST))
    }

    fn hand(hand: Hand, black: bool) -> Hsla {
        let color = match hand {
            Hand::Right => hex(theme::ACCENT),
            Hand::Left => hex(theme::SECOND),
        };
        match black {
            true => mix(color, hex(theme::NIGHT), 0.3),
            false => color,
        }
    }

    /// A key that the hand the player does not play sounds.
    fn quiet_key(&self, hand: Hand, black: bool) -> Hsla {
        let rest = if black { self.black } else { self.white };
        mix(rest, Self::hand(hand, false), QUIET_KEY)
    }

    /// The ink that reads best on `color`: the paper, or one darker than the night.
    fn ink_on(color: Hsla) -> Hsla {
        let (light, dark) = (
            hex(theme::PAPER),
            mix(hex(theme::NIGHT), hex(0x000000), 0.8),
        );
        match contrast(light, color) >= contrast(dark, color) {
            true => light,
            false => dark,
        }
    }

    /// A white key at rest: in the shade of what is above it.
    fn at_rest() -> Background {
        let paper = hex(theme::PAPER);
        let shade = mix(paper, hex(theme::NIGHT), 0.12);
        down(linear_color_stop(shade, 0.), linear_color_stop(paper, 0.14))
    }
}

/// A gradient from the top of a shape to its foot.
fn down(top: LinearColorStop, foot: LinearColorStop) -> Background {
    linear_gradient(180., top, foot)
}

/// `color`, with `share` of white at the top.
fn lit_from_above(color: Hsla, share: f32) -> Background {
    let top = mix(color, hex(0xFFFFFF), share);
    down(linear_color_stop(top, 0.), linear_color_stop(color, 1.))
}

/// What a note of `color` is filled with.
pub fn note_fill(color: Hsla) -> Background {
    lit_from_above(color, 0.18)
}

/// What a note of `color` is filled with where it has only `share` of it, over `ground`: as
/// [`note_fill`], seen through.
fn quiet_fill(ground: Hsla, color: Hsla, share: f32) -> Background {
    let top = mix(color, hex(0xFFFFFF), 0.18);
    down(
        linear_color_stop(mix(ground, top, share), 0.),
        linear_color_stop(mix(ground, color, share), 1.),
    )
}

/// The light over a key that sounds in `color`, from the key up.
fn beam_fill(color: Hsla) -> Background {
    down(
        linear_color_stop(color.opacity(0.), 0.),
        linear_color_stop(color.opacity(BEAM), 1.),
    )
}

/// What the top of a key of `color` is filled with, but a white one at rest.
pub fn key_fill(color: Hsla) -> Background {
    lit_from_above(color, 0.22)
}

/// A rectangle in pixels, from the canvas's top left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    fn touches(&self, other: &Rect) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
}

/// A shape of the canvas: where it is, how round its corners are, and what it is filled with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub rect: Rect,
    /// The radius of the corners at its top, and at its foot.
    round: (f32, f32),
    pub fill: Background,
}

impl Shape {
    pub fn plain(rect: Rect, fill: impl Into<Background>) -> Self {
        Self {
            rect,
            round: (0., 0.),
            fill: fill.into(),
        }
    }

    /// Its corners as round as `radius`, or as it has room for.
    pub fn round(rect: Rect, radius: f32, fill: impl Into<Background>) -> Self {
        let radius = radius.min(rect.w / 2.).min(rect.h / 2.);
        Self {
            round: (radius, radius),
            ..Self::plain(rect, fill)
        }
    }

    /// Round at its foot alone, as a key is.
    fn key(rect: Rect, fill: impl Into<Background>) -> Self {
        let (_, foot) = Self::round(rect, KEY_ROUND, transparent_black()).round;
        Self {
            round: (0., foot),
            ..Self::plain(rect, fill)
        }
    }

    fn paint(self, origin: Point<Pixels>, window: &mut Window) {
        let Self { rect, round, fill } = self;
        let at = point(origin.x + px(rect.x), origin.y + px(rect.y));
        let bounds = Bounds::new(at, size(px(rect.w), px(rect.h)));
        let (top, foot) = (px(round.0), px(round.1));
        window.paint_quad(gpui_kit::fill(bounds, fill).corner_radii(Corners {
            top_left: top,
            top_right: top,
            bottom_right: foot,
            bottom_left: foot,
        }));
    }
}

/// The room a finger's figure takes, and the size of its text, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Plate {
    w: f32,
    h: f32,
    text: f32,
}

/// The plates, the most readable first.
const PLATES: [Plate; 3] = [
    Plate {
        w: 16.,
        h: 24.,
        text: 19.,
    },
    Plate {
        w: 12.,
        h: 12.,
        text: 13.,
    },
    Plate {
        w: 8.,
        h: 12.,
        text: 12.,
    },
];

/// The figures of the fingers.
const FINGERS: [&str; 5] = ["1", "2", "3", "4", "5"];

/// Where a note's finger is written.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Finger {
    x: f32,
    plate: Plate,
    /// Just above the note, which is too short to hold it.
    above: bool,
    /// How many pixels of the note show under it.
    lift: f32,
}

/// What a note near the left edge takes from the names of the bars: its sides, in pixels, and from
/// when to when in the piece.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Low {
    left: f32,
    right: f32,
    from: f64,
    to: f64,
}

/// What a note covers of the falling area while something is said.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Swept {
    rect: Rect,
    /// Struck in that time, not before it.
    to_play: bool,
}

/// Where things go in a canvas of `width` by `height`, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub keyboard: Keyboard,
    /// The canvas's width.
    pub wide: f32,
    /// The keyboard's left edge, centred.
    pub left: f32,
    /// A white key's width.
    white: f32,
    /// The falling area's height; the keys are under it.
    pub area: f32,
    keys: f32,
    /// Whether the hands are shown, and the height of the strip under the keys for their palms.
    hands: bool,
    strip: f32,
    /// How much of the piece the falling area shows ahead of now.
    ahead_ms: f64,
}

impl Layout {
    /// `keyboard` is what must be shown; the layout's own has the keys there is room for around it.
    pub fn new(keyboard: Keyboard, width: f32, height: f32) -> Self {
        let (width, height) = (width.floor(), height.floor());
        let needed = keyboard.whites().max(1) as f32;
        let white = (width / needed).floor().clamp(WHITE_LEAST, WHITE_MOST);
        let keyboard = keyboard.widened((width / white) as usize);
        let across = white * keyboard.whites() as f32;
        let keys = (white * KEY_TALL)
            .min(height * 0.25)
            .max(40.)
            .min(height)
            .round();
        let area = (height - keys).max(0.);
        Self {
            keyboard,
            wide: width,
            left: ((width - across) / 2.).floor().max(0.),
            white,
            area,
            keys,
            hands: false,
            strip: 0.,
            ahead_ms: ahead_in(area),
        }
    }

    /// The same with the hands on the keys: higher keys, and a strip under them.
    fn with_hands(self) -> Self {
        let height = self.area + self.keys;
        let unit = self.white / WHITE_MOST;
        let least = (HAND_KEYS_LEAST.0 * unit).min(height * HAND_KEYS_LEAST.1);
        let keys = (self.white * KEY_TALL)
            .min((height * HAND_KEYS).max(least))
            .max(40.)
            .min(height)
            .round();
        let (share, less, most) = STRIP;
        let least = STRIP_LEAST.0.min(height * STRIP_LEAST.1);
        let strip = ((height * share - less).min(most) * unit).max(least);
        let strip = strip.min(height - keys).round();
        let area = height - keys - strip;
        Self {
            area,
            keys,
            hands: true,
            strip,
            ahead_ms: ahead_in(area),
            ..self
        }
    }

    /// The keys as the hands are laid on them.
    fn board(&self) -> Board {
        Board {
            keyboard: self.keyboard,
            left: self.left,
            white: self.white,
            tall: self.keys,
            black_tall: self.black_tall(),
        }
    }

    /// The same with nothing over the keys, which take it all.
    fn alone(self) -> Self {
        Self {
            area: 0.,
            keys: self.area + self.keys,
            ..self
        }
    }

    /// The keyboard's width.
    pub fn across(&self) -> f32 {
        self.white * self.keyboard.whites() as f32
    }

    /// The left edge and the width of `key`.
    pub fn key(&self, key: u8) -> (f32, f32) {
        let (left, width) = self.keyboard.place(key);
        if !is_black(key) {
            return (self.left + left * self.white, self.white);
        }
        // Rounded up: at a white key's widest, a black one's note has the room of a large finger.
        let wide = (width * self.white - 0.01).ceil();
        let middle = (self.left + (left + width / 2.) * self.white).round();
        ((middle - wide / 2.).round(), wide)
    }

    /// The height of `ms` of the piece in the falling area.
    fn per_ms(&self) -> f32 {
        self.area / self.ahead_ms as f32
    }

    /// The left edge and the width of the notes on `key`: apart from their neighbours.
    fn column(&self, key: u8) -> (f32, f32) {
        let (x, w) = self.key(key);
        (x + ASIDE, (w - 2. * ASIDE).max(1.))
    }

    /// The row `ms` is at when the piece is at `position`, which may be out of the area.
    fn row(&self, ms: f64, position: f64) -> f32 {
        (self.area - (ms - position) as f32 * self.per_ms()).round()
    }

    /// Where the finger of `notes[own]` is written, among the `notes` around it, in the piece's
    /// order. It hides no part of another note, and no other note hides a part of it: none when
    /// there is no such place. It does not depend on the moment, so it never jumps as it falls.
    fn finger(&self, own: usize, notes: &[&Note]) -> Option<Finger> {
        let note = notes[own];
        let (x, w) = self.column(note.key);
        let per_ms = self.per_ms();
        if per_ms <= 0. {
            return None;
        }
        let ms = |pixels: f32| f64::from(pixels / per_ms);
        // The least height it is drawn with; the hair is for the division above.
        let tall = ((note.off_ms - note.on_ms) as f32 * per_ms + 1e-3).floor() - APART;
        // The columns to try for a plate `wide`: the middle, then either side.
        let columns = |wide: f32| {
            let slack = w - wide;
            [(slack / 2.).floor(), 0., slack].map(|aside| x + aside)
        };
        // Free of the others from `from` to `to`: of those drawn over the note only when the plate
        // lies on the note itself, of all of them when it does not.
        let free = |left: f32, wide: f32, from: f64, to: f64, on_note: bool| {
            notes.iter().enumerate().all(|(other, near)| {
                let over = (is_black(near.key), other) > (is_black(note.key), own);
                // The plate is within the note, whatever comes once it is over.
                if other == own || (on_note && (!over || near.on_ms >= note.off_ms)) {
                    return true;
                }
                // The shortest still has its least height, from its end down.
                let start = near.on_ms.min(near.off_ms - ms(LEAST));
                let mut end = near.off_ms;
                // The other's finger may be out of it too: above it, or wider than it.
                if !on_note && near.key != note.key {
                    end += ms(PLATES[2].h);
                }
                if start >= to || end <= from {
                    return true;
                }
                let (mut x, mut w) = self.column(near.key);
                let wider = PLATES[2].w - w;
                if !on_note && wider > 0. {
                    (x, w) = (x - wider, w + 2. * wider);
                }
                x >= left + wide || x + w <= left
            })
        };
        for plate in PLATES.into_iter().filter(|plate| plate.h <= tall) {
            // A thin note may be hidden behind its finger, never far to a side.
            let on_note = plate.w <= w;
            if !on_note && (plate != PLATES[2] || w + 4. < plate.w) {
                continue;
            }
            let lift = if tall >= plate.h + 8. { 4. } else { 0. };
            // Two pixels more, for the rounding.
            let to = note.on_ms + ms(plate.h + lift + APART + 2.);
            let found = columns(plate.w)
                .into_iter()
                .find(|&x| free(x, plate.w, note.on_ms, to, on_note));
            if let Some(x) = found {
                return Some(Finger {
                    x,
                    plate,
                    above: false,
                    lift,
                });
            }
        }
        if tall >= PLATES[2].h {
            // It has the room, but others lie over its foot: above it, the figure would be far
            // from where it is played.
            return None;
        }
        let plate = PLATES[2];
        let to = note.off_ms + ms(plate.h + 2.);
        columns(plate.w)
            .into_iter()
            .find(|&x| free(x, plate.w, note.off_ms, to, false))
            .map(|x| Finger {
                x,
                plate,
                above: true,
                lift: 0.,
            })
    }

    /// The plate of `finger`, of `note`, at `position`; none while a part of it is still to come or
    /// once the keys hide it whole.
    fn plate(&self, finger: &Finger, note: &Note, position: f64) -> Option<Rect> {
        let bottom = match finger.above {
            true => self.row(note.off_ms, position),
            false => self.row(note.on_ms, position) - APART - finger.lift,
        };
        let top = bottom - finger.plate.h;
        (top >= 0. && top < self.area)
            .then(|| Rect::new(finger.x, top, finger.plate.w, finger.plate.h))
    }

    /// Where a note from `on_ms` to `off_ms` is drawn at `position`, cut to the falling area;
    /// none when it is not in it.
    fn note(&self, key: u8, on_ms: f64, off_ms: f64, position: f64) -> Option<Rect> {
        if off_ms <= position || on_ms > position + self.ahead_ms || !self.keyboard.shows(key) {
            return None;
        }
        let bottom = self.row(on_ms, position).min(self.area);
        let end = self.row(off_ms, position);
        // Apart from the note after it on the same key. Its height is taken before the cut:
        // one just coming in would be lower than it is, over the finger of a short note under it.
        let foot = end + (bottom - end - APART).max(LEAST);
        let top = end.max(0.);
        let (x, w) = self.column(key);
        (foot > top).then(|| Rect::new(x, top, w, foot - top))
    }

    /// How high the black keys are.
    fn black_tall(&self) -> f32 {
        (self.keys * 0.62).round()
    }

    /// The top of the names on the white keys, under the black ones; none where they have no room.
    fn names_top(&self) -> Option<f32> {
        let foot = self.keys - 1. - LIP;
        let room = foot - self.black_tall() - NAME_TALL;
        (self.white >= NAME_LEAST && room >= 0.).then(|| {
            // At the very foot under a hand, whose thumb is just over them.
            let under = if self.hands { 0. } else { NAME_UP - 1. - LIP };
            let under = under.min(room);
            (self.area + foot - under - NAME_TALL).round()
        })
    }

    /// Whether `key` is named in `names`, `own` the keyboard of the piece.
    fn named(&self, key: u8, names: NoteNames, own: Keyboard) -> bool {
        let room = names == NoteNames::Letters || self.white >= SYLLABLES_LEAST;
        !is_black(key) && (key.is_multiple_of(12) || (room && own.shows(key)))
    }

    /// The size of the name of a key lit.
    fn name_lit(&self, names: NoteNames) -> f32 {
        match names == NoteNames::Letters || self.white >= SYLLABLES_LARGE {
            true => NAME_LIT,
            false => NAME_TEXT,
        }
    }

    /// What `note` takes from the names of the bars, with its finger when it is `fingered`.
    fn low(&self, note: &Note, fingered: bool) -> Low {
        let per_ms = self.per_ms();
        let ms = |pixels: f32| f64::from(pixels / per_ms);
        let tall = (note.off_ms - note.on_ms) as f32 * per_ms - APART;
        let above = match fingered && tall < PLATES[2].h {
            true => PLATES[2].h + 2.,
            false => 0.,
        };
        let (x, w) = self.column(note.key);
        Low {
            left: x,
            right: x + w,
            from: note.on_ms.min(note.off_ms - ms(LEAST)),
            to: note.off_ms + ms(above),
        }
    }

    /// Where the name of the bar that starts at `at_ms`, `wide` pixels, is written at `position`,
    /// just over its line; none out of the area, or where one of `low` would be under it. Those are
    /// compared in the piece's time, so that a name does not come and go as it falls.
    fn label(&self, at_ms: f64, position: f64, wide: f32, low: &[Low]) -> Option<Rect> {
        let per_ms = self.per_ms();
        let foot = self.row(at_ms, position) - LABEL_UP;
        let rect = Rect::new(LABEL_LEFT, foot - LABEL_TALL, wide, LABEL_TALL);
        if per_ms <= 0. || rect.y < 0. || foot > self.area || rect.x + rect.w > LABELS_MOST {
            return None;
        }
        let ms = |pixels: f32| f64::from(pixels / per_ms);
        // A pixel more on each side, for the rounding.
        let from = at_ms + ms(LABEL_UP - 1.);
        let to = at_ms + ms(LABEL_UP + LABEL_TALL + 1.);
        let free = low.iter().all(|note| {
            note.from >= to
                || note.to <= from
                || note.left >= rect.x + rect.w + LABEL_ASIDE
                || note.right <= rect.x - LABEL_ASIDE
        });
        free.then_some(rect)
    }

    /// The lines across at a seam at `at_ms`, cut to the falling area. They are in what is left free
    /// between two notes ([`APART`]), just over the moment: two pixels, and where the repeat starts
    /// again a thin one over them.
    fn seam(&self, at_ms: f64, position: f64, seam: Seam) -> Vec<Rect> {
        let y = self.row(at_ms, position);
        let over = (seam == Seam::Again).then_some((y - APART, y - APART + 1.));
        [Some((y - 2., y)), over]
            .into_iter()
            .flatten()
            .map(|(top, foot)| (top.max(0.), foot))
            .filter(|(top, foot)| foot > top)
            .map(|(top, foot)| Rect::new(self.left, top, self.across(), foot - top))
            .collect()
    }

    /// Where the name at a seam at `at_ms`, `wide` pixels, is written, and the plate it reads on over
    /// a note; none until it is whole in the area.
    fn seam_label(&self, at_ms: f64, position: f64, wide: f32) -> Option<(Rect, Rect)> {
        let top = self.row(at_ms, position) - LABEL_UP - LABEL_TALL;
        let plate = Rect::new(
            LABEL_LEFT - LABEL_ASIDE,
            top - 1.,
            (wide + 2. * LABEL_ASIDE).ceil(),
            LABEL_TALL + 2.,
        );
        let text = Rect::new(LABEL_LEFT, top, wide, LABEL_TALL);
        (plate.y >= 0.).then_some((text, plate))
    }

    /// What `note` covers of the area from when the piece is at `from` until it is at `until`, on
    /// whole pixels; none when it is out of it all that time.
    fn swept(&self, note: &Note, (from, until): (f64, f64)) -> Option<Swept> {
        let high = |ms: f64, at: f64| (ms - at) as f32 * self.per_ms();
        let low = high(note.on_ms, until).max(0.).floor();
        let top = high(note.off_ms, from).max(high(note.on_ms, from) + LEAST);
        let top = top.min(self.area).ceil();
        let (x, w) = self.column(note.key);
        (note.off_ms > from && top > low).then(|| Swept {
            rect: Rect::new(x, self.area - top, w, top - low),
            to_play: note.on_ms > from + HAIR_MS,
        })
    }

    /// Where a bubble `wide` by `tall` goes for `key`, and whether it is at its left: on the side
    /// asked, else on the other, just over the keys, where it hides none of `notes`. Failing that, as
    /// low as it can beside the key without hiding one still to be played, up to [`BUBBLE_RAISED`];
    /// then in the nearest free place along the keys (no side: its words name its key); then as high as
    /// it takes. With no such place, on a side whatever it hides, or over the key (no side) where the
    /// canvas has no room beside it.
    /// Always whole in the canvas, and over those already `placed` that it would touch. None where
    /// there is no such place.
    fn bubble(
        &self,
        key: u8,
        before: bool,
        (wide, tall): (f32, f32),
        placed: &[Rect],
        notes: &[Swept],
    ) -> Option<(Rect, Option<bool>)> {
        let (x, w) = self.key(key);
        let beside = |before: bool| match before {
            true => x - BUBBLE_AWAY - wide,
            false => x + w + BUBBLE_AWAY,
        };
        // The lowest place there, over the notes to be played too when they are to be seen.
        let lowest = |left: f32, seen: bool| {
            if left < 0. || left + wide > self.wide {
                return None;
            }
            let mut rect = Rect::new(left, self.area - BUBBLE_UP - tall, wide, tall);
            // Each turn goes over one of them at least.
            loop {
                let under = placed.iter().filter(|other| {
                    left < other.x + other.w + BUBBLE_AWAY
                        && other.x < left + wide + BUBBLE_AWAY
                        && rect.y < other.y + other.h + BUBBLE_UP
                        && other.y < rect.y + tall + BUBBLE_UP
                });
                let hidden = notes
                    .iter()
                    .filter(|note| seen && note.to_play && note.rect.touches(&rect));
                let higher = under
                    .map(|other| other.y - BUBBLE_UP - tall)
                    .chain(hidden.map(|note| note.rect.y - tall))
                    .reduce(f32::min);
                match higher {
                    Some(top) => rect.y = top,
                    None => break,
                }
            }
            (rect.y >= 0.).then_some(rect)
        };
        let sides = [before, !before];
        let at_the_keys = sides.map(|before| Some((lowest(beside(before), false)?, Some(before))));
        let hides = |rect: &Rect| notes.iter().any(|note| note.rect.touches(rect));
        let clear = at_the_keys
            .into_iter()
            .flatten()
            .find(|(rect, _)| !hides(rect));
        let higher = || {
            sides
                .into_iter()
                .filter_map(|before| Some((lowest(beside(before), true)?, Some(before))))
                .reduce(|asked, other| if other.0.y > asked.0.y { other } else { asked })
        };
        let foot = self.area - BUBBLE_UP - tall;
        // Along the keys, against what is in the way.
        let along = || {
            let by_bubbles = placed
                .iter()
                .flat_map(|it| [it.x - BUBBLE_AWAY - wide, it.x + it.w + BUBBLE_AWAY]);
            let by_notes = notes
                .iter()
                .flat_map(|note| [note.rect.x - wide, note.rect.x + note.rect.w]);
            let far = |rect: &Rect| (rect.x + wide / 2. - x - w / 2.).abs();
            by_bubbles
                .chain(by_notes)
                .filter_map(|left| lowest(left, false))
                .filter(|rect| rect.y == foot && !hides(rect))
                .min_by(|a, b| far(a).total_cmp(&far(b)))
                .map(|rect| (rect, None))
        };
        let over = || {
            let most = (self.wide - wide).max(0.);
            let left = (x + (w - wide) / 2.).round().clamp(0., most);
            Some((lowest(left, false)?, None))
        };
        clear
            .or_else(|| higher().filter(|(rect, _)| foot - rect.y <= BUBBLE_RAISED))
            .or_else(along)
            .or_else(higher)
            .or_else(|| at_the_keys.into_iter().flatten().next())
            .or_else(over)
    }
}

/// How much of the piece an area so high shows ahead.
fn ahead_in(area: f32) -> f64 {
    (f64::from(area) / SECOND_TALL * 1e3).clamp(LOOKAHEAD_MS, LOOKAHEAD_MOST_MS)
}

/// How tall a word's box is.
fn word_tall() -> f32 {
    (flash::WORD_SIZE * 1.4).round()
}

/// Where a word `tall` goes that would be at `over`: there, or a line at a time under the words `said`
/// it would cross, further down the keys and never up over the notes; none past `foot`, where the
/// colour of its key alone says it.
fn word_under(
    said: &[flash::Place],
    over: flash::Place,
    tall: f32,
    foot: f32,
) -> Option<flash::Place> {
    let mut top = over.top;
    let under = |other: &flash::Place, top: f32| {
        let aside = over.left >= other.left + other.wide || other.left >= over.left + over.wide;
        let apart = top >= other.top + tall || other.top >= top + tall;
        (!aside && !apart).then_some(other.top + tall)
    };
    while let Some(next) = said.iter().find_map(|other| under(other, top)) {
        top = next;
    }
    (top == over.top || top + tall <= foot).then_some(flash::Place { top, ..over })
}

/// Where a word `text` pixels wide goes on the keys whose middle is at `middle`, risen by `rise`
/// (0 to 1, more for what pops), under an area `area` high, in a canvas `width` wide: on whole
/// pixels.
fn word_place(middle: f32, text: f32, rise: f32, area: f32, width: f32) -> flash::Place {
    let wide = (text + 2. * flash::WORD_SIDE).ceil();
    let most = (width - wide).floor().max(0.);
    flash::Place {
        left: (middle - wide / 2.).round().clamp(0., most),
        top: (area + WORD_DOWN - WORD_RISE * rise).round(),
        wide,
    }
}

/// A finger as it was written: a window of the tests does not say its texts.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Written {
    finger: u8,
    plate: Rect,
    ink: Hsla,
}

#[cfg(test)]
thread_local! {
    /// The fingers of the last frame.
    static WRITTEN: std::cell::RefCell<Vec<Written>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A text of the guide as it was written, for the same reason.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
struct Lettered {
    text: SharedString,
    at: Rect,
    size: f32,
    ink: Hsla,
}

#[cfg(test)]
thread_local! {
    /// The guide's texts of the last frame, in the order they were written.
    static LETTERED: RefCell<Vec<Lettered>> = const { RefCell::new(Vec::new()) };
}

/// The names of keys the last frame wrote.
#[cfg(test)]
pub fn key_names_written() -> Vec<SharedString> {
    let names = |text: &SharedString| KEY_NAMES.iter().flatten().any(|name| name == text);
    LETTERED.with_borrow(|written| {
        let texts = written.iter().map(|written| written.text.clone());
        texts.filter(names).collect()
    })
}

/// A text of the guide, ready to be written, as many times as wanted.
struct Lettering {
    line: ShapedLine,
    #[cfg(test)]
    size: f32,
    #[cfg(test)]
    ink: Hsla,
}

impl Lettering {
    /// `text` in the typeface of `style`, `size` pixels large.
    fn new(
        style: &TextStyle,
        text: SharedString,
        size: f32,
        weight: FontWeight,
        ink: Hsla,
        window: &Window,
    ) -> Self {
        let mut run = TextRun {
            color: ink,
            ..style.to_run(text.len())
        };
        run.font.weight = weight;
        Self {
            line: window
                .text_system()
                .shape_line(text, px(size), &[run], None),
            #[cfg(test)]
            size,
            #[cfg(test)]
            ink,
        }
    }

    fn wide(&self) -> f32 {
        f32::from(self.line.width())
    }

    /// Writes it at `x`, in the middle of a line `tall` pixels high from `y` down.
    fn write(
        &self,
        (x, y): (f32, f32),
        tall: f32,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        #[cfg(test)]
        LETTERED.with_borrow_mut(|written| {
            written.push(Lettered {
                text: self.line.text.clone(),
                at: Rect::new(x, y, self.wide(), tall),
                size: self.size,
                ink: self.ink,
            });
        });
        let at = point(origin.x + px(x), origin.y + px(y));
        // A text that cannot be painted is not written; nothing else depends on it.
        let _ = self
            .line
            .paint(at, px(tall), TextAlign::Left, None, window, cx);
    }
}

/// The falling notes of `timeline` at `position`, over its keyboard, filling their parent, with
/// the judgements of `flashes` as they stand at `now`; their words in the kit's typeface.
pub fn falling(
    timeline: Arc<Timeline>,
    keyboard: Keyboard,
    position: f64,
    lights: Lights,
    flashes: Flashes,
    now: Instant,
    p: &Palette,
) -> impl IntoElement {
    faded(
        timeline,
        keyboard,
        position,
        aid::FULL,
        lights,
        flashes,
        now,
        Guide::default(),
        p,
    )
}

/// [`falling`], its notes at `strength` (`aid.rs`), with what `guide` asks for.
#[expect(
    clippy::too_many_arguments,
    reason = "one canvas: what it draws, and how strong"
)]
pub fn faded(
    timeline: Arc<Timeline>,
    keyboard: Keyboard,
    position: f64,
    strength: f32,
    lights: Lights,
    flashes: Flashes,
    now: Instant,
    guide: Guide,
    p: &Palette,
) -> impl IntoElement {
    let look = Look::of(p);
    let notes = canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let shown = Shown {
                strength,
                lights: &lights,
                flashes: &flashes,
                now,
                effects: effects::shown(cx),
                marks: &[],
                guide: &guide,
                alone: false,
            };
            let started = meter::start();
            let own = keyboard;
            let keyboard = paint(
                &timeline, keyboard, position, &shown, look, bounds, window, cx,
            );
            meter::painted(started, now);
            if let Some(hands) = &guide.hands {
                let own = Layout::new(
                    own,
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                );
                (hands.on_board)(own.with_hands().board(), window, cx);
            }
            // The judgements ask for their frames (the play screen); a key struck on a piece
            // paused, for its own. By the time it is, not the frame's: one moment held still (the
            // effects' preview) asks for no more once it is past.
            if effects::moving(shown.effects, keyboard, shown.lights, Instant::now()) {
                window.request_animation_frame();
            }
        },
    )
    .size_full();
    written_in(notes)
}

/// The canvas paints its words and its fingers in the text style around it.
fn written_in(canvas: impl IntoElement) -> impl IntoElement {
    div().size_full().ui_text().semibold().child(canvas)
}

/// A key coloured whatever else it does, and whether it is down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyMark {
    pub key: u8,
    pub ink: Hsla,
    pub down: bool,
}

/// The keyboard alone, no note falling, filling its parent: to learn the notes one by one. The keys
/// struck show as under the notes, but those of `marks`; nothing is judged.
pub fn keys(
    keyboard: Keyboard,
    marks: Vec<KeyMark>,
    lights: Lights,
    names: NoteNames,
    now: Instant,
    p: &Palette,
) -> impl IntoElement {
    let look = Look::of(p);
    let nothing = Timeline::new(Vec::new(), Vec::new(), 0.);
    let flashes = Flashes::default();
    let guide = Guide {
        names: Some(names),
        ..Guide::default()
    };
    let keys = canvas(
        |_, _, _| {},
        move |bounds, (), window, cx| {
            let shown = Shown {
                strength: 0.,
                lights: &lights,
                flashes: &flashes,
                now,
                effects: effects::shown(cx),
                marks: &marks,
                guide: &guide,
                alone: true,
            };
            let keyboard = paint(&nothing, keyboard, 0., &shown, look, bounds, window, cx);
            if effects::moving(shown.effects, keyboard, shown.lights, Instant::now()) {
                window.request_animation_frame();
            }
        },
    )
    .size_full();
    written_in(keys)
}

/// How strong the notes are, and what is lit and judged from outside the piece, at the frame's
/// moment.
struct Shown<'a> {
    strength: f32,
    lights: &'a Lights,
    flashes: &'a Flashes,
    now: Instant,
    effects: Effects,
    marks: &'a [KeyMark],
    guide: &'a Guide,
    /// Whether the keyboard is all there is.
    alone: bool,
}

/// Paints it all, and gives the keys shown: `keyboard`'s and those the room left shows.
#[expect(
    clippy::too_many_arguments,
    reason = "one canvas's paint: what it draws, and where"
)]
fn paint(
    timeline: &Timeline,
    keyboard: Keyboard,
    position: f64,
    shown: &Shown,
    look: Look,
    bounds: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Keyboard {
    #[cfg(test)]
    WORK.with_borrow_mut(|work| work.paints += 1);
    let (now, effects, guide) = (shown.now, shown.effects, shown.guide);
    let own = keyboard;
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    let layout = match shown.alone {
        true => Layout::new(keyboard, width, height).alone(),
        false if guide.hands.is_some() => Layout::new(keyboard, width, height).with_hands(),
        false => Layout::new(keyboard, width, height),
    };
    let plan = guide.hands.as_ref().and_then(|hands| hands.plan.clone());
    // The finger of a note, and whose it is: the score's alone without the hands.
    let finger_of = |index: usize, note: &Note| match &plan {
        Some(plan) => plan.fingering().finger(index),
        None => timeline.finger(note).map(Of::Written),
    };
    let (keyboard, ahead_ms) = (layout.keyboard, layout.ahead_ms);
    // On whole pixels of the window.
    let origin = point(bounds.origin.x.round(), bounds.origin.y.round());
    let put = |shape: Shape, window: &mut Window| shape.paint(origin, window);

    let ground = Rect::new(0., 0., width.ceil(), height.ceil());
    put(Shape::plain(ground, look.ground), window);
    // A line above each C, and across at each measure to come.
    let lines = keyboard.keys().filter(|key| key % 12 == 0 && !shown.alone);
    for key in lines {
        let (x, _) = layout.key(key);
        let line = Rect::new(x, 0., 1., layout.area);
        put(Shape::plain(line, look.line), window);
    }
    // From here on, every moment is on the line of what will be played. The notes around the area
    // count for the fingers: one just gone or just to come leaves their places as they are.
    let around = f64::from(FINGER_REACH / layout.per_ms());
    let reach = (around, ahead_ms + around);
    let held = position;
    let (position, stretches) = unrolled(timeline, guide.spans, position, reach);
    // Held at the end of a passage until the sound goes round, what is shown is the next one already,
    // which is about to come: not in place for a frame.
    let change = guide.change.map(|change| match position == held {
        true => change,
        false => passage_change::Look {
            left: 1.,
            from: None,
        },
    });
    let mut bars = bars_on(timeline, &stretches, position, position + ahead_ms);
    let closing = Closing::new(change, &bars, position);
    closing.place(&mut bars, ahead_ms);
    // Not the one the piece stands in: its line has gone by.
    for bar in bars.iter().skip(1) {
        if let Some(seam) = bar.seam {
            for line in layout.seam(bar.at, position, seam) {
                put(Shape::plain(line, look.faint), window);
            }
            continue;
        }
        let y = layout.row(bar.at, position);
        let line = Rect::new(layout.left, y, layout.across(), 1.);
        put(Shape::plain(line, look.line), window);
    }

    let mut played = notes_on(
        timeline,
        &stretches,
        position - around,
        position + ahead_ms + around,
    );
    played.retain(|(_, note)| keyboard.shows(note.key));
    // What the bubbles are not to hide, where the notes will be once in place: they stay still.
    let said_ms = guide.said_ms.unwrap_or((position, position));
    let said_ms = (said_ms.0.min(position), said_ms.1.max(position));
    let swept: Vec<Swept> = match guide.bubbles.is_empty() || shown.strength <= 0. {
        true => Vec::new(),
        false => {
            let notes = played.iter();
            notes
                .filter_map(|(_, note)| layout.swept(note, said_ms))
                .collect()
        }
    };
    // From here on they are where they are drawn; [`Closing::moment`] says when one is due.
    for (_, note) in &mut played {
        note.on_ms = closing.drawn(note.on_ms);
        note.off_ms = closing.drawn(note.off_ms);
    }
    let due = |note: &Note| closing.moment(note.on_ms) - position;
    let quiet = |note: &Note| guide.quiet == Some(note.hand);
    let mut turns: Vec<Band> = Vec::new();
    let mut sounding: [Option<Hand>; 128] = [None; 128];
    for (_, note) in &played {
        let sounds = !(guide.silent && quiet(note));
        // A key both hands hold is the player's.
        let free = sounding[usize::from(note.key)].is_none() || !quiet(note);
        if sounds && free && note.on_ms <= position && note.off_ms > position {
            sounding[usize::from(note.key)] = Some(note.hand);
        }
    }
    if let (Some(hands), Some(plan)) = (&guide.hands, &plan) {
        let bands = bands(hands.playing, plan, &stretches, &closing, &layout, position);
        for band in &bands {
            band.paint(&layout, shown.strength, origin, window);
        }
        turns = bands;
    }
    // The light over the keys the piece plays, behind the notes; none for the quiet hand's.
    if guide.beams {
        for key in keyboard.keys() {
            let Some(hand) = sounding[usize::from(key)] else {
                continue;
            };
            if guide.quiet != Some(hand) {
                let (x, w) = layout.key(key);
                let light = Rect::new(x, 0., w, layout.area);
                put(
                    Shape::plain(light, beam_fill(Look::hand(hand, false))),
                    window,
                );
            }
        }
    }
    let again = stretches.len() > 1;
    let flash_on = |index: usize, note: &Note| judged(shown.flashes, index, due(note), again, now);
    let glows = |index: usize, note: &Note| {
        effects.glows() && glowing(shown.flashes, index, due(note), again)
    };
    // A note's colour, another while it is held, its judgement flashing on it while it is near the keys.
    let color_of = |index: usize, note: &Note| {
        let color = match glows(index, note) {
            true => held_color(note.hand, is_black(note.key), look.ground),
            false => Look::hand(note.hand, is_black(note.key)),
        };
        match flash_on(index, note) {
            Some(f) => mix(color, look.inks.get(f.grade), flash::TINT * f.strength(now)),
            None => color,
        }
    };
    // How a note shows: whole as its judgement flashes on it, and nearly while it is held.
    let shows = |index: usize, note: &Note| {
        let due = due(note);
        let mut shows = aid::shows(shown.strength, due, LOOKAHEAD_MS);
        shows.color *= closing.share(due);
        if shows.cover > 0. {
            let flash = flash_on(index, note).map_or(0., |f| f.strength(now));
            let strength = flash.max(if glows(index, note) { HELD } else { 0. });
            shows.color = shows.color.max(strength);
            shows.cover = shows.cover.max(strength);
        }
        if quiet(note) {
            shows.color *= QUIET;
        }
        shows
    };
    // Mixed with the ground rather than seen through, so that a note that is there still hides what
    // it lies over; one coming in does not yet.
    let faint = |color: Hsla, shows: Shows| match shows.color < aid::FULL {
        true => mix(look.ground, color, shows.color),
        false => color,
    };
    // The passage left for this one goes, under its notes: it is not to be played any more.
    if let Some(change) = change
        && let Some((spans, stood)) = change.from
    {
        let gone = 1. - change.left;
        let (stood, stretches) = unrolled(timeline, spans, stood, (0., ahead_ms));
        let left = notes_on(timeline, &stretches, stood, stood + ahead_ms);
        for (_, note) in left.iter().filter(|(_, note)| keyboard.shows(note.key)) {
            let Some(rect) = layout.note(note.key, note.on_ms, note.off_ms, stood) else {
                continue;
            };
            let top = rect.y + gone * LEFT_DOWN * layout.area;
            let foot = (top + rect.h).min(layout.area);
            let shows = aid::shows(shown.strength, note.on_ms - stood, LOOKAHEAD_MS);
            if foot <= top || shows.cover <= 0. {
                continue;
            }
            let color = Look::hand(note.hand, is_black(note.key));
            let share = match quiet(note) {
                true => shows.color * QUIET,
                false => shows.color,
            };
            let fill = quiet_fill(look.ground, color, share).opacity(shows.cover * change.left);
            let rect = Rect::new(rect.x, top, rect.w, foot - top);
            put(Shape::round(rect, NOTE_ROUND, fill), window);
        }
    }
    // Those a bar's name could be over.
    let mut low: Vec<Low> = Vec::new();
    // Where the notes are, for what is said over them to hide none.
    let mut fallen: Vec<Rect> = Vec::new();
    let labelled = guide.bars.is_some() && shown.strength > 0.;
    // The notes on white keys first: those on black keys lie over them, as their keys do.
    for black in [false, true] {
        for &(index, ref note) in played
            .iter()
            .filter(|(_, note)| is_black(note.key) == black)
        {
            if let Some(rect) = layout.note(note.key, note.on_ms, note.off_ms, position) {
                if labelled && rect.x < LABELS_MOST {
                    let fingered = !quiet(note) && finger_of(index, note).is_some();
                    low.push(layout.low(note, fingered));
                }
                let shows = shows(index, note);
                if shows.cover <= 0. {
                    continue;
                }
                if guide.hands.is_some() {
                    fallen.push(rect);
                }
                let color = color_of(index, note);
                let fill = match quiet(note) {
                    true => quiet_fill(look.ground, color, shows.color),
                    false => note_fill(faint(color, shows)),
                };
                let fill = fill.opacity(shows.cover);
                put(Shape::round(rect, NOTE_ROUND, fill), window);
            }
        }
    }
    let style = window.text_style();
    // The names at the seams, whatever is under them; one too near the seam before it gives way.
    let mut seams: Vec<f64> = Vec::new();
    let apart = |seams: &[f64], at: f64| {
        let pixels = |other: &f64| (at - other).abs() as f32 * layout.per_ms();
        seams.iter().all(|other| pixels(other) >= LABELS_APART)
    };
    let mut names: Vec<(Rect, Rect, Lettering)> = Vec::new();
    for bar in &bars {
        let Some(seam) = bar.seam.filter(|_| apart(&seams, bar.at)) else {
            continue;
        };
        let Some(text) = guide.seam(bar.measure, seam) else {
            continue;
        };
        seams.push(bar.at);
        let name = Lettering::new(
            &style,
            text,
            LABEL_TEXT,
            FontWeight::MEDIUM,
            look.text,
            window,
        );
        if let Some((text, plate)) = layout.seam_label(bar.at, position, name.wide()) {
            names.push((text, plate, name));
        }
    }
    // Their fingers, over them all; the keys, drawn next, hide them as they hide the notes.
    let near: Vec<&Note> = played.iter().map(|(_, note)| note).collect();
    #[cfg(test)]
    {
        WRITTEN.with_borrow_mut(Vec::clear);
        LETTERED.with_borrow_mut(Vec::clear);
        PLATED.with_borrow_mut(Vec::clear);
        TIPS.with_borrow_mut(Vec::clear);
    }
    let mut places = guide.worked.0.borrow_mut();
    places.look_at(&layout, &near);
    for (own, &(index, ref note)) in played.iter().enumerate() {
        if quiet(note) {
            continue;
        }
        let of = finger_of(index, note);
        let written = of.map(Of::number);
        let figure = written.and_then(|n| FINGERS.get(usize::from(n).checked_sub(1)?).copied());
        // Told from a suggestion, where there may be some.
        let plated = plan.is_some() && matches!(of, Some(Of::Written(_)));
        let Some(figure) = figure else {
            continue;
        };
        let shows = shows(index, note);
        if note.off_ms <= position || shows.cover <= 0. {
            continue;
        }
        let Some(finger) = places.at(own, &layout, &near) else {
            continue;
        };
        let Some(plate) = layout.plate(&finger, note, position) else {
            continue;
        };
        // Whole or not at all: never cut by the name of a seam.
        if names.iter().any(|(_, name, _)| name.touches(&plate)) {
            continue;
        }
        let ink = match finger.above {
            true if plan.is_some() && !plated => faint(look.faint, shows),
            true => faint(look.text, shows),
            false if plated => {
                let (x, wide) = layout.column(note.key);
                let tall = plate.h.min(20.);
                let w = (plate.w + 4.).max(tall).min(wide.max(plate.w));
                let left = (plate.x + (plate.w - w) / 2.).clamp(x, x + (wide - w).max(0.));
                let under = Rect::new(left, plate.y + (plate.h - tall) / 2., w, tall);
                let paper = faint(hex(theme::PAPER), shows).opacity(shows.cover);
                #[cfg(test)]
                PLATED.with_borrow_mut(|plates| plates.push(under));
                put(Shape::round(under, tall / 2., paper), window);
                hex(theme::NIGHT)
            }
            false => {
                let color = faint(color_of(index, note), shows);
                if plate.w > layout.column(note.key).1 {
                    let fill = color.opacity(shows.cover);
                    put(Shape::round(plate, NOTE_ROUND / 2., fill), window);
                }
                let ink = Look::ink_on(color);
                match shows.color < aid::FULL {
                    true => mix(color, ink, shows.color),
                    false => ink,
                }
            }
        };
        let ink = ink.opacity(shows.cover);
        #[cfg(test)]
        WRITTEN.with_borrow_mut(|fingers| {
            fingers.extend(written.map(|finger| Written { finger, plate, ink }));
        });
        let run = TextRun {
            color: ink,
            ..style.to_run(figure.len())
        };
        let text = SharedString::new_static(figure);
        let line = window
            .text_system()
            .shape_line(text, px(finger.plate.text), &[run], None);
        let aside = (plate.w - f32::from(line.width())) / 2.;
        let at = point(origin.x + px(plate.x + aside), origin.y + px(plate.y));
        // A figure that cannot be shaped is not written; the score has it.
        let _ = line.paint(at, px(plate.h), TextAlign::Left, None, window, cx);
    }
    drop(places);
    // The names of the bars, over the lines they start at: the bar the piece stands in has its own
    // while it stands at its start.
    if guide.bars.is_some() {
        for bar in bars.iter().filter(|bar| bar.seam.is_none()) {
            if !apart(&seams, bar.at) {
                continue;
            }
            let Some(text) = guide.bar(bar.measure) else {
                continue;
            };
            let weight = FontWeight::NORMAL;
            let text = Lettering::new(&style, text, LABEL_TEXT, weight, look.faint, window);
            if let Some(rect) = layout.label(bar.at, position, text.wide(), &low) {
                text.write((rect.x, rect.y), rect.h, origin, window, cx);
            }
        }
    }
    for (text, plate, name) in &names {
        put(Shape::round(*plate, LABEL_ASIDE, look.ground), window);
        name.write((text.x, text.y), text.h, origin, window, cx);
    }
    // Now: a line across, where the notes meet the keys.
    let now_line = Rect::new(0., layout.area - 2., width.ceil(), 2.);
    if !shown.alone {
        put(Shape::plain(now_line, look.now), window);
    }

    // The keys: a key struck by the player is the hit colour, one the piece plays its hand's;
    // either is pressed. A key judged takes its grade's colour, fading. With each, how much
    // of its front edge shows (none pressed, but as it bounces).
    let pose = |key: u8, idle: Hsla| {
        if let Some(mark) = shown.marks.iter().find(|mark| mark.key == key) {
            return (mark.ink, if mark.down { 0. } else { LIP });
        }
        let (color, down) = match (shown.lights.lit(key), sounding[usize::from(key)]) {
            (true, _) => (hex(theme::HIT), true),
            (false, Some(hand)) if guide.quiet == Some(hand) => {
                (look.quiet_key(hand, is_black(key)), true)
            }
            (false, Some(hand)) => (Look::hand(hand, is_black(key)), true),
            (false, None) => (idle, false),
        };
        let color = match shown.flashes.on_key(key, now) {
            Some(f) => {
                let color = mix(color, look.inks.get(f.grade), flash::TINT * f.strength(now));
                let heat = effects.heat(&f, now);
                match heat > 0. {
                    true => mix(color, hex(0xFFFFFF), heat),
                    false => color,
                }
            }
            None => color,
        };
        let lip = match down {
            true if shown.lights.lit(key) => effects.bounce(shown.lights.struck_ms(key, now)),
            true => 0.,
            false => LIP,
        };
        (color, lip)
    };
    let (top, keys) = (layout.area, layout.keys);
    let (night, paper) = (hex(theme::NIGHT), hex(theme::PAPER));
    // Between the white keys, and at their foot.
    let behind = Rect::new(layout.left, top, layout.across(), keys);
    put(Shape::plain(behind, look.gap), window);
    let names = guide.names.zip(layout.names_top());
    // The names at rest, by their key in the octave: each is shaped once, for all its keys. All are
    // written once the keys and the hands are there, where they go.
    let mut resting: Vec<((u8, bool), Lettering)> = Vec::new();
    let mut lit_names: Vec<Lettering> = Vec::new();
    let mut written_at: Vec<(f32, f32, bool, usize)> = Vec::new();
    // Under a hand the name of a key is darker, to read through it.
    let covered = |key: u8| {
        let hands = guide.hands.iter().flat_map(|hands| &hands.drawn);
        let mut hands = hands.filter(|hand| hand.frame.hand > 0.);
        hands.any(|hand| {
            let keys = || hand.keys.iter().copied().flatten();
            keys().min().is_some_and(|low| low <= key) && keys().max() >= Some(key)
        })
    };
    for key in keyboard.keys().filter(|&key| !is_black(key)) {
        let (x, w) = layout.key(key);
        let (color, lip) = pose(key, look.white);
        let whole = Rect::new(x + 1., top, w - 1., keys - 1.);
        if lip > 0. {
            let edge = mix(color, night, 0.2);
            put(Shape::key(whole, edge), window);
        }
        let fill = match color == look.white {
            true => Look::at_rest(),
            false => key_fill(color),
        };
        let face = Rect::new(whole.x, top, whole.w, whole.h - lip);
        put(Shape::key(face, fill), window);
        let Some((names, name_top)) = names.filter(|&(names, _)| layout.named(key, names, own))
        else {
            continue;
        };
        let rests = color == look.white;
        let at = if rests {
            let letter = (key % 12, covered(key));
            let known = resting.iter().position(|(of, _)| *of == letter);
            known.unwrap_or_else(|| {
                let (text, weight) = (key_name(key, names), FontWeight::MEDIUM);
                let ink = if letter.1 { night } else { look.name };
                let name = Lettering::new(&style, text, NAME_TEXT, weight, ink, window);
                resting.push((letter, name));
                resting.len() - 1
            })
        } else {
            let (text, size) = (key_name(key, names), layout.name_lit(names));
            let ink = Look::ink_on(color);
            let weight = FontWeight::SEMIBOLD;
            lit_names.push(Lettering::new(&style, text, size, weight, ink, window));
            lit_names.len() - 1
        };
        let name = if rests {
            &resting[at].1
        } else {
            &lit_names[at]
        };
        let name_left = whole.x + (whole.w - name.wide()) / 2.;
        written_at.push((name_left, name_top, rests, at));
    }
    let black_height = layout.black_tall();
    for key in keyboard.keys().filter(|&key| is_black(key)) {
        let (x, w) = layout.key(key);
        let (color, lip) = pose(key, look.black);
        put(
            Shape::key(Rect::new(x, top, w, black_height), look.rim),
            window,
        );
        let whole = Rect::new(x + 1., top, (w - 2.).max(1.), black_height - 1.);
        if lip > 0. {
            let edge = mix(color, paper, 0.22);
            put(Shape::key(whole, edge), window);
        }
        let face = Rect::new(whole.x, top, whole.w, whole.h - lip);
        let fill = match color == look.black {
            true => lit_from_above(color, 0.06),
            false => key_fill(color),
        };
        put(Shape::key(face, fill), window);
    }
    if let Some(hands) = &guide.hands {
        for hand in &hands.drawn {
            let lit = |key: u8| {
                let rests = if is_black(key) {
                    look.black
                } else {
                    look.white
                };
                pose(key, rests).0 != rests
            };
            hand_shape(hand, lit, &layout, origin, window);
        }
        brackets(&hands.drawn, &layout, &look, &style, origin, window, cx);
        for hand in &hands.drawn {
            let other = hands.drawn.iter().find(|other| other.hand != hand.hand);
            hand_numbers(
                (hand, other),
                hands.wrong,
                &layout,
                &look,
                &style,
                origin,
                window,
                cx,
            );
        }
    }
    for (x, y, rests, at) in written_at {
        let name = if rests {
            &resting[at].1
        } else {
            &lit_names[at]
        };
        name.write((x, y), NAME_TALL, origin, window, cx);
    }

    effects::draw(
        effects,
        shown.flashes,
        shown.lights,
        now,
        &layout,
        &look.inks,
        |shape| put(shape, window),
    );

    // The words, on the keys they say, rising as they fade; the newest at their edge, an older one
    // in its way under it.
    let foot = layout.names_top().unwrap_or(layout.area + layout.keys);
    let font_size = px(flash::WORD_SIZE);
    let tall = word_tall();
    let mut said: Vec<flash::Place> = Vec::new();
    for word in shown.flashes.words(now).iter().rev() {
        if !keyboard.shows(word.low) || !keyboard.shows(word.high) {
            continue;
        }
        let (low, _) = layout.key(word.low);
        let (high, high_width) = layout.key(word.high);
        let middle = (low + high + high_width) / 2.;
        // Said better beside the key.
        let of_a_bubble = |bubble: &Bubble| {
            bubble.of == Said::Wrong && (word.low..=word.high).contains(&bubble.key)
        };
        if word.grade == Grade::Wrong && guide.bubbles.iter().any(of_a_bubble) {
            continue;
        }
        let text = SharedString::from(word.flash.says());
        let strength = word.flash.strength(now);
        let ink = readable(look.inks.get(word.grade), look.ground, TEXT_CONTRAST);
        let run = TextRun {
            color: ink.opacity(strength),
            ..style.to_run(text.len())
        };
        let line = window
            .text_system()
            .shape_line(text, font_size, &[run], None);
        let wide = f32::from(line.width());
        let rise = effects.rise(&word.flash, now);
        let over = word_place(middle, wide, rise, layout.area, width);
        let Some(place) = word_under(&said, over, tall, foot) else {
            continue;
        };
        said.push(place);
        // On the ground's colour: a word over its key, tinted alike, still reads.
        let ground = look.ground.opacity(strength);
        let chip = Rect::new(place.left, place.top.max(0.), place.wide, tall);
        put(Shape::round(chip, tall / 2., ground), window);
        let aside = ((chip.w - wide) / 2.).round();
        let at = point(origin.x + px(chip.x + aside), origin.y + px(chip.y));
        // A word that cannot be shaped is not said; the flash on the key still shows.
        let _ = line.paint(at, px(tall), TextAlign::Left, None, window, cx);
    }

    let mut placed = Vec::new();
    if !guide.bubbles.is_empty() {
        placed = bubbles(guide, &swept, &layout, &look, &style, origin, window, cx);
    }
    if let Some(hands) = &guide.hands {
        if guide.passage {
            let (wide, tall) = PASSAGE_ROOM;
            placed.push(Rect::new((layout.wide - wide) / 2., 0., wide, tall));
        }
        placed.extend(fallen);
        if shown.strength > 0. {
            turn_words(
                &turns,
                &mut placed,
                &layout,
                &look,
                &style,
                origin,
                window,
                cx,
            );
        }
        for hand in hands.drawn.iter().filter(|hand| hand.placed) {
            let written = finger_names(hand, &placed, &layout, &look, &style, origin, window, cx);
            placed.extend(written);
        }
    }
    keyboard
}

/// A shape's outline as GPUI builds it.
fn outline(
    points: &[[f32; 2]],
    origin: Point<Pixels>,
    mut path: PathBuilder,
) -> Option<Path<Pixels>> {
    let at = |p: &[f32; 2]| point(origin.x + px(p[0]), origin.y + px(p[1]));
    path.move_to(at(points.first()?));
    for p in &points[1..] {
        path.line_to(at(p));
    }
    path.close();
    path.build().ok()
}

/// `paint` with nothing seen out of `rect`.
fn within(rect: Rect, origin: Point<Pixels>, window: &mut Window, paint: impl FnOnce(&mut Window)) {
    let at = point(origin.x + px(rect.x), origin.y + px(rect.y));
    let bounds = Bounds::new(at, size(px(rect.w.max(0.)), px(rect.h.max(0.))));
    window.with_content_mask(Some(ContentMask { bounds }), paint);
}

/// The keys a hand is over while they come down, as the falling notes do.
struct Band {
    hand: Hand,
    /// Its sides, and from which row to which, the first the nearest to the keys.
    sides: (f32, f32),
    rows: (f32, f32),
    /// The sides it goes on to, when it does at its end.
    next: Option<(f32, f32)>,
    /// How it is come to, when that is to come.
    by: Option<Move>,
}

impl Band {
    fn paint(&self, layout: &Layout, strength: f32, origin: Point<Pixels>, window: &mut Window) {
        if strength <= 0. {
            return;
        }
        let ((left, right), (foot, top)) = (self.sides, self.rows);
        let (to_left, to_right) = self.next.unwrap_or(self.sides);
        let leans = match self.next {
            Some(_) => top + BAND_LEANS.min((foot - top) / 2.),
            None => top,
        };
        let sides = [
            [[left, foot], [left, leans], [to_left, top]],
            [[right, foot], [right, leans], [to_right, top]],
        ];
        let color = Look::hand(self.hand, false);
        let around: Vec<[f32; 2]> = sides[0]
            .into_iter()
            .chain(sides[1].into_iter().rev())
            .collect();
        let area = Rect::new(0., 0., layout.wide, layout.area);
        within(area, origin, window, |window| {
            if let Some(path) = outline(&around, origin, PathBuilder::fill()) {
                window.paint_path(path, color.opacity(BAND * strength));
            }
            for side in &sides {
                let mut line = PathBuilder::stroke(px(1.5));
                let at = |p: &[f32; 2]| point(origin.x + px(p[0]), origin.y + px(p[1]));
                line.move_to(at(&side[0]));
                line.line_to(at(&side[1]));
                line.line_to(at(&side[2]));
                if let Ok(line) = line.build() {
                    window.paint_path(line, color.opacity(BAND_EDGE * strength));
                }
            }
        });
    }
}

/// The bands of the hands of `playing` in the falling area, on the line of what will be played.
fn bands(
    playing: Playing,
    plan: &Plan,
    stretches: &[Stretch],
    closing: &Closing,
    layout: &Layout,
    position: f64,
) -> Vec<Band> {
    let mut bands: Vec<Band> = Vec::new();
    for hand in hand_view::hands(playing) {
        let stays = plan.stays(hand);
        for stretch in stretches {
            let from = stays.partition_point(|stay| stay.to_ms <= stretch.from);
            // Whether the stay before is drawn, for this one to go on from it.
            let mut joined = false;
            for (index, stay) in stays.iter().enumerate().skip(from) {
                if stay.from_ms >= stretch.to {
                    break;
                }
                // Before its first note, the hand is there already.
                let since = match index == from {
                    true => stretch.from,
                    false => stay.from_ms,
                };
                let foot = closing.drawn(stretch.at(since));
                let top = closing.drawn(stretch.at(stay.to_ms.min(stretch.to)));
                let shown = layout.keyboard.shows(stay.low) && layout.keyboard.shows(stay.high);
                if !shown || top <= position || foot > position + layout.ahead_ms {
                    joined = false;
                    continue;
                }
                let was = std::mem::replace(&mut joined, true);
                let (left, _) = layout.key(stay.low);
                let (right, wide) = layout.key(stay.high);
                let sides = (left, right + wide);
                let row = |ms: f64| layout.row(ms, position).min(layout.area);
                if let Some(before) = bands.last_mut().filter(|before| was && before.hand == hand) {
                    before.next = Some(sides);
                }
                bands.push(Band {
                    hand,
                    sides,
                    rows: (row(foot), row(top)),
                    next: None,
                    by: stay.by.filter(|_| index > from && foot > position),
                });
            }
        }
    }
    bands
}

/// Where a hand goes elsewhere, in words beside its new keys, where they hide nothing of `placed`.
#[expect(
    clippy::too_many_arguments,
    reason = "a part of one canvas's paint: what it draws, and where"
)]
fn turn_words(
    bands: &[Band],
    placed: &mut Vec<Rect>,
    layout: &Layout,
    look: &Look,
    style: &TextStyle,
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    for band in bands {
        let Some(by) = band.by else {
            continue;
        };
        let ink = readable(Look::hand(band.hand, false), look.ground, TEXT_CONTRAST);
        let weight = FontWeight::SEMIBOLD;
        let words = Lettering::new(style, turn_said(by), LABEL_TEXT, weight, ink, window);
        let (wide, tall) = ((words.wide() + 14.).ceil(), LABEL_TALL + 6.);
        let y = band.rows.0 - 5. - tall;
        let places = [band.sides.1 + 8., band.sides.0 - 8. - wide];
        let found = places.into_iter().find_map(|x| {
            let rect = Rect::new(x, y, wide, tall);
            let whole = x >= 0. && x + wide <= layout.wide && y >= 0. && y + tall < layout.area;
            (whole && !placed.iter().any(|other| other.touches(&rect))).then_some(rect)
        });
        let Some(rect) = found else {
            continue;
        };
        placed.push(rect);
        Shape::round(rect, 6., Look::hand(band.hand, false)).paint(origin, window);
        let inside = Rect::new(rect.x + 1., rect.y + 1., rect.w - 2., rect.h - 2.);
        Shape::round(inside, 5., look.ground).paint(origin, window);
        words.write((rect.x + 7., rect.y + 3.), LABEL_TALL, origin, window, cx);
    }
}

/// "right hand slides right", or what the thumb does.
fn turn_said(by: Move) -> SharedString {
    SharedString::new_static(match (by.pass, by.hand, by.higher) {
        (Some(Pass::Under(_)), ..) => "pass the thumb under",
        (Some(Pass::Over(_)), ..) => "pass over the thumb",
        (None, Hand::Right, true) => "right hand slides right →",
        (None, Hand::Right, false) => "← right hand slides left",
        (None, Hand::Left, true) => "left hand slides right →",
        (None, Hand::Left, false) => "← left hand slides left",
    })
}

/// How a hand is filled: whole where two fingers overlap.
fn hand_fill() -> PathBuilder {
    PathBuilder::fill().with_style(PathStyle::Fill(FillOptions::non_zero()))
}

/// The numbers of the hands the last frame painted, and how many plates of written fingers.
#[cfg(test)]
pub fn hands_written() -> (Vec<(Hand, u8)>, usize) {
    let tips = TIPS.with_borrow(|tips| tips.iter().map(|tip| (tip.hand, tip.finger)).collect());
    (tips, PLATED.with_borrow(Vec::len))
}

/// The fingers the last frame wrote on the notes.
#[cfg(test)]
pub fn fingers_written() -> usize {
    WRITTEN.with_borrow(Vec::len)
}

/// A slice of the hand as it fades: its top and its foot, and how much of the hand is left at each.
type Fading = [(f32, f32); 2];

/// How much of the hand is left at the ends of the part of `slice` that is between `top` and `foot`: the
/// window lays a gradient over what is painted, not over the whole outline.
fn faded_over([(from, more), (to, less)]: Fading, (top, foot): (f32, f32)) -> (f32, f32) {
    let left = |y: f32| more + (less - more) * ((y - from) / (to - from).max(1.)).clamp(0., 1.);
    (left(from.max(top)), left(to.min(foot)))
}

/// The hand itself, over the keys and fading out under them; `lit` says the keys that are.
fn hand_shape(
    hand: &Drawn,
    lit: impl Fn(u8) -> bool,
    layout: &Layout,
    origin: Point<Pixels>,
    window: &mut Window,
) {
    let frame = &hand.frame;
    if frame.hand <= 0. || frame.line.is_empty() {
        return;
    }
    let line: Vec<[f32; 2]> = frame
        .line
        .iter()
        .map(|&[x, y]| [x, layout.area + y])
        .collect();
    let Some(path) = outline(&line, origin, hand_fill()) else {
        return;
    };
    let unit = layout.white / WHITE_MOST;
    let keys = layout.area + layout.keys;
    let (over, gone) = HAND_FADES;
    let end = (keys + layout.strip).min(layout.area + frame.wrist + gone * unit);
    let start = (end - over * unit).max(keys + 4.).min(end.max(keys));
    let half = (start + end) / 2.;
    let (top, foot) = line.iter().fold((f32::MAX, f32::MIN), |(top, foot), p| {
        (top.min(p[1]), foot.max(p[1]))
    });
    let color = Look::hand(hand.hand, false);
    // As it looks on a white key, so that the edge of the keys does not cut it in two.
    let solid = mix(hex(0xFFFFFF), color, HAND_OVER);
    let fades = |slice: Fading| {
        let (more, less) = faded_over(slice, (top, foot));
        let stop = |share: f32, at| linear_color_stop(solid.opacity(share * frame.hand), at);
        down(stop(more, 0.), stop(less, 1.))
    };
    let slices: [(f32, f32, Background); 4] = [
        (
            layout.area,
            keys,
            color.opacity(HAND_OVER * frame.hand).into(),
        ),
        (keys, start, solid.opacity(frame.hand).into()),
        (start, half, fades([(start, 1.), (half, HAND_HALF)])),
        (half, end, fades([(half, HAND_HALF), (end, 0.)])),
    ];
    for (from, to, fill) in slices {
        if to > from {
            let slice = Rect::new(0., from, layout.wide, to - from);
            let path = part_of(&path, slice, origin);
            if path.vertices.is_empty() {
                continue;
            }
            within(slice, origin, window, |window| {
                window.paint_path(path, fill)
            });
        }
    }
    // A finger on its lit key.
    for number in &frame.numbers {
        let finger = usize::from(number.finger) - 1;
        let Some(key) = hand.keys[finger].filter(|&key| lit(key)) else {
            continue;
        };
        let (x, w) = layout.key(key);
        if !layout.keyboard.shows(key) || (number.at[0] - x - w / 2.).abs() > w / 2. {
            continue;
        }
        let tall = if is_black(key) {
            layout.black_tall()
        } else {
            layout.keys
        };
        let whole = Rect::new(x, layout.area, w, tall);
        let path = part_of(&path, whole, origin);
        if path.vertices.is_empty() {
            continue;
        }
        within(whole, origin, window, |window| {
            window.paint_path(path, hex(0xFFFFFF).opacity(HAND_LIT * frame.hand));
        });
    }
}

/// The brackets under the keys of the hands too wide to be drawn, and why.
fn brackets(
    hands: &[Drawn],
    layout: &Layout,
    look: &Look,
    style: &TextStyle,
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    // Side by side, never one over the other.
    let mut free = 0.;
    for hand in hands.iter().filter(|hand| hand.frame.alone > 0.) {
        let share = hand.frame.alone;
        let [left, right] = hand.frame.bracket;
        let low = layout.strip < BRACKET_UP + BRACKET + 3. * BRACKET_LINE;
        let up = if low { BRACKET_UP / 2. } else { BRACKET_UP };
        let y = layout.area + layout.keys + if low { 3. } else { 8. };
        let color = Look::hand(hand.hand, false).opacity(share);
        for rect in [
            Rect::new(left, y, BRACKET, up),
            Rect::new(left, y + up, right - left, BRACKET),
            Rect::new(right - BRACKET, y, BRACKET, up),
        ] {
            if rect.y + rect.h <= layout.area + layout.keys + layout.strip {
                Shape::round(rect, 1., color).paint(origin, window);
            }
        }
        let ink = readable(Look::hand(hand.hand, false), look.ground, TEXT_CONTRAST);
        let name = match hand.hand {
            Hand::Right => "Right hand: very wide, so only its numbers are shown",
            Hand::Left => "Left hand: very wide, so only its numbers are shown",
        };
        let how = "Too far for you? Play the low note first, then the high one.";
        let lines = [
            (name, FontWeight::SEMIBOLD, ink),
            (how, FontWeight::NORMAL, look.faint),
        ];
        let mut top = y + up + BRACKET + if low { 0. } else { 3. };
        let mut furthest: f32 = free;
        for (words, weight, ink) in lines.into_iter().take(if low { 1 } else { 2 }) {
            let text = SharedString::new_static(words);
            let ink = ink.opacity(share);
            let words = Lettering::new(style, text, BRACKET_TEXT, weight, ink, window);
            let most = (layout.wide - words.wide() - 8.).max(free);
            let x = ((left + right - words.wide()) / 2.)
                .max(8.)
                .clamp(free, most);
            if top + BRACKET_LINE <= layout.area + layout.keys + layout.strip {
                words.write((x, top), BRACKET_LINE, origin, window, cx);
                furthest = furthest.max(x + words.wide() + 24.);
            }
            top += BRACKET_LINE;
        }
        free = furthest;
    }
}

/// A number as it was painted, for the tests.
#[cfg(test)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Tip {
    hand: Hand,
    finger: u8,
    at: Rect,
    plays: bool,
}

#[cfg(test)]
thread_local! {
    /// The numbers of the hands of the last frame, and the plates of the fingers the score writes.
    static TIPS: RefCell<Vec<Tip>> = const { RefCell::new(Vec::new()) };
    static PLATED: RefCell<Vec<Rect>> = const { RefCell::new(Vec::new()) };
}

/// A number on a fingertip: its middle, its radius and the size of its figure.
struct TipAt {
    finger: u8,
    at: (f32, f32),
    r: f32,
    text: f32,
    key: Option<u8>,
    plays: bool,
}

/// How much smaller the numbers are on narrow keys.
fn tip_unit(layout: &Layout) -> f32 {
    (layout.white / WHITE_MOST).clamp(0.6, 1.)
}

/// A number's height in the canvas, clear of the names of the keys and never over the notes.
fn tip_row(layout: &Layout, y: f32, r: f32) -> f32 {
    let names = layout.names_top().unwrap_or(layout.area + layout.keys);
    let most = (names - r - 1.).max(layout.area + r);
    (layout.area + y).clamp(layout.area + r, most)
}

fn tips_of<'a>(hand: &'a Drawn, layout: &'a Layout) -> impl Iterator<Item = TipAt> + 'a {
    let unit = tip_unit(layout);
    hand.frame.numbers.iter().map(move |number| {
        let finger = usize::from(number.finger) - 1;
        let key = hand.keys[finger];
        // The finger of the lit key and no other, before it plays too: he would press where it is.
        let plays = hand.plays[finger];
        let (r, text) = if plays { TIP_PLAYS } else { TIP };
        let r = r * unit;
        TipAt {
            finger: number.finger,
            at: (number.at[0], tip_row(layout, number.at[1], r)),
            r,
            text: text * unit,
            key,
            plays,
        }
    })
}

/// How far `tip` gives way to the numbers of the `other` hand, which gives way as much: both thumbs may
/// be on one key.
fn gives_way(tip: &TipAt, hand: Hand, other: Option<&Drawn>, layout: &Layout) -> f32 {
    let outwards = match hand {
        Hand::Right => 1.,
        Hand::Left => -1.,
    };
    let others = other
        .into_iter()
        .flat_map(|other| tips_of(other, layout))
        .filter_map(|other| {
            let room = tip.r + other.r + 1.;
            let (x, y) = (tip.at.0 - other.at.0, tip.at.1 - other.at.1);
            (x.abs() < room && y.abs() < room).then_some(room - x * outwards)
        });
    outwards * others.fold(0., f32::max) / 2.
}

/// The numbers on the fingertips, and the next place of the hand when it is near.
#[expect(
    clippy::too_many_arguments,
    reason = "a part of one canvas's paint: what it draws, and where"
)]
fn hand_numbers(
    (hand, other): (&Drawn, Option<&Drawn>),
    wrong: Option<u8>,
    layout: &Layout,
    look: &Look,
    style: &TextStyle,
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let unit = tip_unit(layout);
    let color = Look::hand(hand.hand, false);
    let (white, night) = (hex(0xFFFFFF), hex(theme::NIGHT));
    let circle = |x: f32, y: f32, r: f32, fill: Hsla, window: &mut Window| {
        let rect = Rect::new(x - r, y - r, 2. * r, 2. * r);
        Shape::round(rect, r, fill).paint(origin, window);
    };
    let mut figure = |finger: u8, x: f32, y: f32, text: f32, ink: Hsla, window: &mut Window| {
        let Some(&figure) = FINGERS.get(usize::from(finger).wrapping_sub(1)) else {
            return;
        };
        let run = TextRun {
            color: ink,
            ..style.to_run(figure.len())
        };
        let words = SharedString::new_static(figure);
        let line = window
            .text_system()
            .shape_line(words, px(text), &[run], None);
        let tall = text + 4.;
        let left = x - f32::from(line.width()) / 2.;
        let at = point(origin.x + px(left), origin.y + px(y - tall / 2.));
        // As the fingers of the notes: one that cannot be shaped is not written.
        let _ = line.paint(at, px(tall), TextAlign::Left, None, window, cx);
    };
    if let Some(ahead) = hand.ahead {
        let ink = mix(color, night, 0.25);
        let r = TIP_PLAYS.0 * unit;
        let (x, y) = (ahead.at[0], tip_row(layout, ahead.at[1], r));
        let toward = if x > ahead.from[0] { 1. } else { -1. };
        let (from, to) = (ahead.from[0] + toward * 16. * unit, x - toward * (r + 8.));
        if (to - from) * toward > 4. {
            let line = Rect::new(from.min(to), y - 1.3, (to - from).abs(), 2.6);
            Shape::plain(line, ink).paint(origin, window);
            let head = [
                [to + toward * 6., y],
                [to - toward, y - 6.],
                [to - toward, y + 6.],
            ];
            if let Some(head) = outline(&head, origin, PathBuilder::fill()) {
                window.paint_path(head, ink);
            }
        }
        let at = point(origin.x + px(x - r), origin.y + px(y - r));
        let bounds = Bounds::new(at, size(px(2. * r), px(2. * r)));
        let ring = quad(bounds, px(r), white, px(2.), ink, BorderStyle::Dashed);
        window.paint_quad(ring);
        figure(ahead.finger, x, y, TIP.1 * unit, night, window);
    }
    for tip in tips_of(hand, layout) {
        let missed = tip.key.is_some() && tip.key == wrong;
        let (r, plays) = (tip.r, tip.plays);
        let (x, y) = (
            tip.at.0 + gives_way(&tip, hand.hand, other, layout),
            tip.at.1,
        );
        #[cfg(test)]
        TIPS.with_borrow_mut(|tips| {
            tips.push(Tip {
                hand: hand.hand,
                finger: tip.finger,
                at: Rect::new(x - r, y - r, 2. * r, 2. * r),
                plays,
            });
        });
        let (ring, fill) = match (missed, plays) {
            (true, _) => (look.inks.get(Grade::Wrong), white),
            (false, true) => (white, color),
            (false, false) => (color, white),
        };
        circle(x, y, r, ring, window);
        circle(x, y, r - TIP_RING, fill, window);
        let ink = if fill == white {
            night
        } else {
            Look::ink_on(fill)
        };
        figure(tip.finger, x, y, tip.text, ink, window);
    }
}

/// The names of the fingers over their keys, before anything is played, each where it hides nothing of
/// `placed`: its number says it otherwise, as does the sentence. Gives where they are.
#[expect(
    clippy::too_many_arguments,
    reason = "a part of one canvas's paint: what it draws, and where"
)]
fn finger_names(
    hand: &Drawn,
    placed: &[Rect],
    layout: &Layout,
    look: &Look,
    style: &TextStyle,
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<Rect> {
    let mut written = Vec::new();
    const SHORT: [&str; 5] = ["thumb", "index", "middle", "ring", "little"];
    let lowest = hand.keys.iter().copied().flatten().min();
    let accent = readable(Look::hand(hand.hand, false), look.ground, TEXT_CONTRAST);
    for number in &hand.frame.numbers {
        let finger = usize::from(number.finger) - 1;
        let first = hand.keys[finger].is_some() && hand.keys[finger] == lowest;
        let (ink, weight) = match first {
            true => (accent, FontWeight::SEMIBOLD),
            false => (look.text, FontWeight::MEDIUM),
        };
        let text = SharedString::new_static(SHORT[finger]);
        let words = Lettering::new(style, text, NAME_LIT - 1., weight, ink, window);
        // One in two higher: side by side they would touch.
        let up = if finger.is_multiple_of(2) { 16. } else { 40. };
        let x = number.at[0];
        let tall = 17.;
        let top = layout.area - up - 2. - tall;
        let name = Rect::new(x - words.wide() / 2., top, words.wide(), tall);
        let lead = Rect::new((x - 0.75).round(), layout.area - up, 1., up);
        let hides = |rect: &Rect| placed.iter().any(|other| other.touches(rect));
        if top < 0. || name.x < 0. || name.x + name.w > layout.wide || hides(&name) || hides(&lead)
        {
            continue;
        }
        Shape::plain(lead, accent.opacity(0.6)).paint(origin, window);
        words.write((name.x, name.y), tall, origin, window, cx);
        written.extend([name, lead]);
    }
    written
}

/// Paints what is said beside the keys, over everything else, each with its point toward its key, away
/// from the notes where they are `swept`.
#[expect(
    clippy::too_many_arguments,
    reason = "a part of one canvas's paint: what it draws, and where"
)]
fn bubbles(
    guide: &Guide,
    swept: &[Swept],
    layout: &Layout,
    look: &Look,
    style: &TextStyle,
    origin: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Vec<Rect> {
    let of = &BUBBLE;
    let ((title_size, title_tall), (line_size, line_tall)) = (of.title, of.line);
    let mut placed: Vec<Rect> = Vec::new();
    if guide.passage {
        let (wide, tall) = PASSAGE_ROOM;
        placed.push(Rect::new((layout.wide - wide) / 2., 0., wide, tall));
    }
    for bubble in guide.bubbles.iter() {
        if !layout.keyboard.shows(bubble.key) {
            continue;
        }
        let (fill, ink) = look.bubble(bubble.of);
        let (text, weight) = (bubble.title.clone(), FontWeight::SEMIBOLD);
        let title = Lettering::new(style, text, title_size, weight, ink, window);
        let line = bubble
            .line
            .clone()
            .map(|text| Lettering::new(style, text, line_size, FontWeight::NORMAL, ink, window));
        let text = line.as_ref().map_or(0., Lettering::wide).max(title.wide());
        let wide = (text + 2. * of.side).ceil();
        let under = if line.is_some() { line_tall } else { 0. };
        let tall = of.top + title_tall + under + of.foot;
        let found = layout.bubble(bubble.key, bubble.before, (wide, tall), &placed, swept);
        let Some((rect, side)) = found else {
            continue;
        };
        placed.push(rect);
        Shape::round(rect, BUBBLE_ROUND, fill).paint(origin, window);
        if let Some(before) = side {
            // From a pixel inside the bubble, so that no line shows between the two.
            let (base, tip) = match before {
                true => (rect.x + rect.w - 1., rect.x + rect.w + POINT),
                false => (rect.x + 1., rect.x - POINT),
            };
            let middle = rect.y + rect.h - POINT_UP;
            let at = |x: f32, y: f32| point(origin.x + px(x), origin.y + px(y));
            let mut path = PathBuilder::fill();
            path.move_to(at(base, middle - POINT));
            path.line_to(at(tip, middle));
            path.line_to(at(base, middle + POINT));
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, fill);
            }
        }
        let (x, y) = (rect.x + of.side, rect.y + of.top);
        title.write((x, y), title_tall, origin, window, cx);
        if let Some(line) = line {
            line.write((x, y + title_tall), line_tall, origin, window, cx);
        }
    }
    placed
}

#[cfg(test)]
mod tests {
    // Not `gpui_kit::*`: its own `test` attribute would come with it.
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use gpui_design_system::appearance::{Appearance, Source, appear};
    use gpui_design_system::color::{contrast, hex, mix};
    use gpui_design_system::omarchy::palette_from_toml;
    use gpui_design_system::theme::Shade;
    use gpui_design_system::{Identity, Theme, palette};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        Background, Bounds, Context, Hsla, IntoElement, ParentElement as _, Path, PathBuilder,
        Pixels, Render, ScaledPixels, Styled as _, TestAppContext, VisualTestContext, Window, div,
        point, px, size,
    };

    use super::{
        APART, APART_TO_COME, BUBBLE_UP, Bar, Bubble, Closing, Fading, FingerPlaces, Guide,
        HandsOver, KEY_CONTRAST, LABEL_LEFT, LETTERED, LOOKAHEAD_MS, Layout, Lettered, Look,
        NAME_LIT, NAME_TEXT, PASSAGE_ROOM, PLATES, QUIET, Rect, SHARE_TO_COME, STRETCHES_MOST,
        Said, Seam, Stretch, TIPS, WRITTEN, Worked, Written, bars_on, beam_fill, faded, faded_over,
        falling, glowing, hand_fill, held_color, judged, key_fill, lit_from_above, note_fill,
        notes_on, outline, part_of, quiet_fill, unrolled, word_place, word_tall, word_under,
        work_done,
    };
    use crate::aid;
    use crate::clock::{Clock, Spans};
    use crate::effects::{Effects, Strength};
    use crate::engraver::Engraver;
    use crate::flash::{self, FLASH, Flashes};
    use crate::hand_view;
    use crate::hold::Held;
    use crate::judge::{Grade, Judgement, Live};
    use crate::keyboard::{Keyboard, Lights, is_black};
    use crate::midi_in::{MidiIn, Played};
    use crate::midi_out::testing::FakePorts;
    use crate::passage_change;
    use crate::play_screen::{Opening, PlayScreen, View};
    use crate::practice::{Chords, Playing};
    use crate::score::Score;
    use crate::spelling::NoteNames;
    use crate::theme;
    use crate::timeline::{Hand, Note, Timeline};

    /// Two octaves from C3, 14 white keys of 20 pixels in 290, a pixel 7.5 ms.
    fn layout() -> Layout {
        by_7_5_ms(Layout::new(Keyboard::fit(48, 71), 290., 500.))
    }

    /// `layout` with three seconds in 400 pixels over the keys.
    fn by_7_5_ms(layout: Layout) -> Layout {
        Layout {
            area: 400.,
            keys: 100.,
            ahead_ms: LOOKAHEAD_MS,
            ..layout
        }
    }

    #[test]
    fn the_keyboard_is_centred_on_whole_pixels() {
        let layout = layout();
        assert_eq!((layout.white, layout.left), (20., 5.));
        let whole = Layout::new(Keyboard::fit(48, 71), 290., 500.);
        assert_eq!((whole.area, whole.keys), (430., 70.));
        assert_eq!(layout.key(48), (5., 20.));
        // C#3 across the line between C3 and D3, at 25.
        assert_eq!(layout.key(49), (19., 12.));
    }

    #[test]
    fn a_note_reaches_the_keys_when_it_is_due() {
        let layout = layout();
        // Due in half the look-ahead: its start is halfway down, it lasts 300 ms (40 pixels).
        let half = LOOKAHEAD_MS / 2.;
        let rect = layout.note(60, half, half + 300., 0.).unwrap();
        assert_eq!(rect, Rect::new(147., 160., 16., 36.));
        // Sounding now: its bottom is on the keys, and what has sounded is gone.
        let now = layout.note(60, 0., 900., 300.).unwrap();
        assert_eq!(now.y + now.h + APART, layout.area);
        assert_eq!(now.h, 76.);
    }

    /// A piece whose tempo changes twice, as Verovio engraves it: the cursor, the falling notes, the
    /// judge and the loop over a change all stand on the same note at the same moment.
    #[test]
    fn a_tempo_change_is_followed_by_all_that_moves_with_the_piece() {
        // Quarter notes at 120, 120, 60 then 150 a minute, a measure each.
        let beats = [500_u32, 500, 1000, 400].map(|beat| [beat; 4]).concat();
        let mut onsets = vec![0];
        for beat in &beats {
            onsets.push(onsets.last().unwrap() + beat);
        }

        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let piece = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/changing-tempo.musicxml");
        let engraved = engraver.engrave(&piece).unwrap();
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        let score = Score::place(engraved).unwrap();
        let notes = timeline.notes();
        let struck: Vec<u32> = notes.iter().map(|n| n.on_ms.round() as u32).collect();
        assert_eq!(struck, onsets[..16]);

        let layout = Layout::new(Keyboard::fit(60, 86), 800., 500.);
        let written = notes.iter().zip(&onsets).zip(&beats);
        for ((note, &onset), &beat) in written.clone() {
            let now = f64::from(onset);
            // The cursor is on the note's head, in its measure.
            let head = score.head(timeline.element(note).unwrap()).unwrap();
            let shown = score.at(now);
            assert_eq!(shown.sounding, [head], "at {now}");
            assert_eq!(shown.cursor.unwrap().x, head.area.left, "at {now}");
            assert_eq!(shown.measure.unwrap().number, note.measure as usize + 1);
            // The falling note reaches the keys, as tall as its beat lasts.
            let rect = layout.note(note.key, note.on_ms, note.off_ms, now).unwrap();
            assert_eq!(rect.y + rect.h + APART, layout.area, "at {now}");
            let lasts = beat as f32 * layout.per_ms();
            assert!((rect.h + APART - lasts).abs() <= 1., "{rect:?} at {now}");
        }

        // Measures 2 and 3 looped, across the change to 60 and up to the change to 150: two passes,
        // each key struck on its beat.
        let marks = Chords::of(&timeline).marks(&timeline);
        let clock = Clock::with_marks(timeline.duration_ms(), &marks);
        clock.set_loop(Some((1, 2)));
        clock.seek_ms(f64::from(onsets[4]));
        let mut live = Live::new(&timeline, Playing::Both, 0., &clock).unwrap();
        clock.play();
        for pass in 0..2 {
            for (index, ((note, &onset), &beat)) in written.clone().enumerate().skip(4).take(8) {
                let snapshot = clock.snapshot();
                assert_eq!(snapshot.position_us, u64::from(onset) * 1000);
                let played = Played {
                    key: note.key,
                    velocity: 80,
                    at: Instant::now(),
                };
                let judged = live.key(played, &clock, false).unwrap();
                assert_eq!(
                    (judged.grade, judged.note, judged.pass),
                    (Grade::Perfect, Some(index), pass),
                    "{judged:?}"
                );
                clock.advance(&snapshot, u64::from(beat) * 1000);
            }
        }
        assert_eq!(live.run().judgements().len(), 16, "nothing missed");
    }

    #[test]
    fn notes_out_of_the_area_or_the_keyboard_are_not_drawn() {
        let layout = layout();
        assert_eq!(layout.note(60, 0., 100., 100.), None, "it has ended");
        assert_eq!(layout.note(60, LOOKAHEAD_MS + 1., 9e3, 0.), None, "not yet");
        assert_eq!(layout.note(90, 0., 100., 0.), None, "off the keyboard");
        // A long note is cut at the top of the area.
        assert_eq!(layout.note(60, 0., 1e6, 0.).unwrap().y, 0.);
    }

    #[test]
    fn a_note_comes_down_a_pixel_at_a_time() {
        let layout = layout();
        let at = |step: u32| {
            let rect = layout.note(60, 1_500., 2_100., f64::from(step) * 7.);
            rect.unwrap()
        };
        for step in 0..150 {
            let (before, after) = (at(step), at(step + 1));
            assert!([0., 1.].contains(&(after.y - before.y)), "{after:?}");
            for value in [after.x, after.y, after.w, after.h] {
                assert_eq!(value.fract(), 0., "{after:?}");
            }
        }
        assert!((0..4).all(|step| at(step + 1) != at(step)), "it moves");
    }

    #[test]
    fn a_word_is_on_whole_pixels_inside_the_canvas_as_it_rises() {
        let width = 290.;
        for step in 0..=20 {
            let rise = step as f32 / 20.;
            for middle in [2., 91.3, 288.] {
                let place = word_place(middle, 47.3, rise, 400., width);
                for value in [place.left, place.top, place.wide, word_tall()] {
                    assert_eq!(value.fract(), 0., "{place:?}");
                }
                assert!(place.left >= 0. && place.left + place.wide <= width);
                assert!(place.wide >= 47.3 + 2. * flash::WORD_SIDE);
            }
        }
        // It is on its key, under the notes, however high the strongest effect has it pop.
        let top = |rise| word_place(91., 47., rise, 400., width).top;
        assert!(top(0.) > 400. && top(2.) >= 400., "no note is behind it");
        assert!(top(1.) < top(0.));
    }

    #[test]
    fn a_word_in_the_way_of_another_goes_down_the_keys_never_up_over_the_notes() {
        let (area, tall, foot) = (400., 21., 480.);
        let mut said = Vec::new();
        for n in 0..3 {
            let over = word_place(91. + n as f32 * 10., 47., 0., area, 290.);
            let place = word_under(&said, over, tall, foot).unwrap();
            assert!(place.top >= area, "a note is behind it: {place:?}");
            assert_eq!(place.top, over.top + n as f32 * tall);
            said.push(place);
        }
        // No room is left on the keys; beside them there is.
        let over = |middle| word_place(middle, 47., 0., area, 290.);
        assert_eq!(word_under(&said, over(100.), tall, foot), None);
        assert_eq!(word_under(&said, over(240.), tall, foot), Some(over(240.)));
        // The newest is said however short the keys are.
        assert!(word_under(&[], over(100.), tall, area + 10.).is_some());
    }

    #[test]
    fn the_black_keys_stand_out_from_the_ground_and_from_the_white_keys() {
        let desktop = |background, foreground| {
            palette_from_toml(&format!(
                "background = \"{background}\"\nforeground = \"{foreground}\"\naccent = \"#7c5cff\"\n"
            ))
            .unwrap()
        };
        for (name, p) in [
            ("Nocturne, dark", theme::nocturne(Shade::Dark)),
            ("Nocturne, light", theme::nocturne(Shade::Light)),
            ("a dark desktop", desktop("#16141f", "#e8e6f0")),
            ("a light desktop", desktop("#f5f5fb", "#1a1830")),
        ] {
            let look = Look::of(&p);
            for (what, behind) in [("the ground", look.ground), ("a white key", look.white)] {
                let ratio = contrast(look.black, behind);
                assert!(ratio >= KEY_CONTRAST, "{name}: {ratio:.2} with {what}");
            }
        }
    }

    /// Two octaves from C3 with room: white keys of 36 pixels, one more at the left.
    fn roomy() -> Layout {
        Layout::new(Keyboard::fit(48, 71), 560., 500.)
    }

    fn note(key: u8, on_ms: f64, off_ms: f64) -> Note {
        Note {
            key,
            velocity: 80,
            on_ms,
            off_ms,
            hand: Hand::Right,
            part: 0,
            measure: 0,
            element: None,
        }
    }

    /// Where the finger of the first of `notes` goes: whether it is the largest, and whether it is
    /// above the note.
    fn first(layout: Layout, notes: &[Note]) -> Option<(bool, bool)> {
        let notes: Vec<&Note> = notes.iter().collect();
        let finger = layout.finger(0, &notes)?;
        Some((finger.plate == PLATES[0], finger.above))
    }

    /// A piece of these keys, struck one after the other.
    fn piece(keys: impl IntoIterator<Item = u8>) -> Timeline {
        let notes = keys.into_iter().enumerate().map(|(n, key)| {
            let on_ms = n as f64 * 500.;
            note(key, on_ms, on_ms + 500.)
        });
        Timeline::new(notes.collect(), vec![0.], 0.)
    }

    /// The pieces the sizes are tried on: two octaves, every key of a piano, its two ends alone.
    fn pieces() -> [(&'static str, Timeline); 3] {
        [
            ("two octaves", piece(60..=83)),
            ("the full range", piece(21..=108)),
            ("both ends", piece([21, 108])),
        ]
    }

    const WIDTHS: [f32; 4] = [900., 1_100., 1_900., 2_560.];

    #[test]
    fn a_white_key_is_neither_huge_nor_tiny_at_every_width() {
        for (name, piece) in pieces() {
            for width in WIDTHS {
                let layout = Layout::new(Keyboard::for_timeline(&piece), width, 800.);
                let white = layout.white;
                assert!(
                    (16. ..=36.).contains(&white),
                    "{name} at {width}: a white key is {white} px wide"
                );
            }
        }
    }

    #[test]
    fn every_note_is_on_the_keyboard_which_fills_the_width_or_is_centred() {
        for (name, piece) in pieces() {
            for width in WIDTHS {
                let layout = Layout::new(Keyboard::for_timeline(&piece), width, 800.);
                let keyboard = layout.keyboard;
                for note in piece.notes() {
                    let (x, w) = layout.key(note.key);
                    assert!(
                        keyboard.shows(note.key) && x >= 0. && x + w <= layout.wide,
                        "{name} at {width}: {} is out",
                        note.key
                    );
                }
                // As much room on either side, less than a key's each, but around a whole piano.
                let right = layout.wide - layout.left - layout.across();
                assert!((right - layout.left).abs() <= 1., "{name} at {width}");
                assert!(
                    keyboard.whites() == 52 || layout.left < layout.white,
                    "{name} at {width}: {} pixels left empty on each side",
                    layout.left
                );
                assert!(
                    *keyboard.keys().start() >= 21 && *keyboard.keys().end() <= 108,
                    "{name} at {width}: {keyboard:?} is more than a piano"
                );
            }
        }
    }

    #[test]
    fn the_keys_stay_in_proportion() {
        for (name, piece) in pieces() {
            for width in WIDTHS {
                let layout = Layout::new(Keyboard::for_timeline(&piece), width, 800.);
                let ratio = layout.keys / layout.white;
                assert!(
                    (3. ..=4.).contains(&ratio),
                    "{name} at {width}: a white key is {ratio:.1} times as high as wide"
                );
            }
        }
    }

    /// Two measures of four at 100 beats a minute last 4.8 s.
    #[test]
    fn several_measures_are_seen_ahead_in_a_tall_window() {
        let layout = Layout::new(Keyboard::fit(60, 83), 1_900., 800.);
        let third = layout.note(60, 4_800., 5_400., 0.);
        assert!(third.is_some(), "the third measure is not in view");
        // Low, as under the score: no less than before.
        let low = Layout::new(Keyboard::fit(60, 83), 1_900., 300.);
        assert!(low.note(60, 2_850., 3_500., 0.).is_some());
    }

    /// The ladder's fading is a time: the room there is changes nothing to it.
    #[gpui_kit::test]
    fn a_weaker_note_comes_as_late_whatever_the_height(cx: &mut TestAppContext) {
        let far = Timeline::new(vec![note(60, 2_450., 2_900.)], vec![0.], 4_000.);
        // At 80 %, notes show 2.4 s ahead.
        let [none, weak, whole] = at_strengths(cx, far, 0., false, [0., 0.8, 1.]);
        assert!(weak == none, "it is still to come");
        assert!(whole.len() > none.len(), "whole, it is there");
    }

    #[gpui_kit::test]
    fn a_key_struck_beside_the_piece_lights_where_it_is(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let lights = Lights::default();
        // An octave under the two of the piece.
        lights.press(40);
        let (_, cx) = cx.add_window_view(|_, _| Struck {
            lights,
            flashes: Flashes::default(),
            now: Instant::now(),
        });
        cx.simulate_resize(size(px(1_900.), px(600.)));
        cx.run_until_parked();
        let quads = painted(cx);
        let struck = key_fill(hex(theme::HIT));
        let lit = quads.iter().find(|quad| quad.1 == struck);
        let lit = lit.expect("the key struck is on the keyboard").0;
        let (x, w) = Layout::new(Keyboard::fit(48, 71), 1_900., 600.).key(40);
        let scale = quads[0].0.size.width.0 / 1_900.;
        let (from, to) = (lit.origin.x.0 / scale, lit.right().0 / scale);
        assert_eq!((from, to), (x + 1., x + w));
    }

    #[test]
    fn a_finger_is_at_the_foot_of_its_note_as_large_as_it_can_be() {
        let layout = by_7_5_ms(roomy());
        assert_eq!(first(layout, &[note(60, 0., 900.)]), Some((true, false)));
        let (long, position) = (note(60, 900., 1_800.), 300.);
        let finger = layout.finger(0, &[&long]).unwrap();
        let plate = layout.plate(&finger, &long, position).unwrap();
        let rect = layout.note(60, 900., 1_800., position).unwrap();
        // In its middle, the note showing under it.
        assert_eq!(
            plate,
            Rect::new(rect.x + 8., rect.y + rect.h - 28., 16., 24.)
        );
        // Less room, a smaller figure; a black key's note has enough for the large one.
        assert_eq!(first(layout, &[note(60, 0., 150.)]), Some((false, false)));
        assert_eq!(first(layout, &[note(61, 0., 900.)]), Some((true, false)));
        // Just long enough, and its key struck again at once: its finger is its own.
        let again = [note(60, 0., 135.), note(60, 135., 900.)];
        assert_eq!(first(layout, &again), Some((false, false)));
        // A keyboard of narrow keys: 16 pixels to a white key's note, 8 to a black one's.
        for (key, large) in [(60, true), (61, false)] {
            let narrow = first(self::layout(), &[note(key, 0., 900.)]);
            assert_eq!(narrow, Some((large, false)), "{key}");
        }
    }

    #[test]
    fn a_note_too_short_has_its_finger_above_it_where_nothing_else_is() {
        let layout = by_7_5_ms(roomy());
        let short = note(60, 0., 60.);
        assert_eq!(first(layout, &[short]), Some((false, true)));
        // Struck again at once: the figure would be on the next note. Later, there is room.
        assert_eq!(first(layout, &[short, note(60, 70., 900.)]), None);
        let later = [short, note(60, 210., 900.)];
        assert_eq!(first(layout, &later), Some((false, true)));
        // The keys around it do not count but where they reach into its column.
        let around = [short, note(59, 0., 900.), note(61, 0., 900.)];
        assert_eq!(first(layout, &around), Some((false, true)));
    }

    #[test]
    fn no_finger_hides_a_note_nor_is_hidden() {
        // Clusters of every length on neighbouring keys, black and white, against each other.
        let mut notes: Vec<Note> = (0..240u32)
            .map(|n| {
                let key = 54 + (n * 7 % 12) as u8;
                let on = f64::from(n / 3) * 90.;
                note(key, on, on + f64::from(40 + n * 53 % 400))
            })
            .collect();
        notes.sort_by(|a, b| a.on_ms.total_cmp(&b.on_ms).then(a.key.cmp(&b.key)));
        let notes: Vec<&Note> = notes.iter().collect();
        let apart = |a: Rect, b: Rect| {
            a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y
        };
        for layout in [layout(), by_7_5_ms(roomy()), roomy()] {
            let places: Vec<_> = (0..notes.len())
                .map(|own| layout.finger(own, &notes))
                .collect();
            assert!(places.iter().flatten().any(|f| f.above));
            assert!(places.iter().flatten().any(|f| !f.above));
            for step in 0..60 {
                let position = f64::from(step) * 47.3;
                let drawn: Vec<(usize, bool, Rect)> = places
                    .iter()
                    .enumerate()
                    .filter(|&(own, _)| notes[own].off_ms > position)
                    .filter_map(|(own, finger)| {
                        let finger = (*finger)?;
                        let plate = layout.plate(&finger, notes[own], position)?;
                        let rect = layout.column(notes[own].key);
                        let on_note = !finger.above && plate.w <= rect.1;
                        Some((own, on_note, plate))
                    })
                    .collect();
                for (at, &(own, on_note, plate)) in drawn.iter().enumerate() {
                    for (other, near) in notes.iter().enumerate() {
                        let over = (is_black(near.key), other) > (is_black(notes[own].key), own);
                        if other == own || (on_note && !over) {
                            continue;
                        }
                        let rect = layout.note(near.key, near.on_ms, near.off_ms, position);
                        assert!(
                            rect.is_none_or(|rect| apart(plate, rect)),
                            "{:?} has its finger on {near:?}",
                            notes[own]
                        );
                    }
                    for &(other, _, second) in &drawn[at + 1..] {
                        assert!(apart(plate, second), "{own} and {other} at {position}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_finger_reads_on_both_hands_and_on_the_ground_in_both_shades() {
        for hand in [Hand::Right, Hand::Left] {
            for black in [false, true] {
                let color = Look::hand(hand, black);
                let ratio = contrast(Look::ink_on(color), color);
                assert!(ratio >= 4.5, "{hand:?}, black key {black}: {ratio:.2}");
            }
        }
        for shade in [Shade::Dark, Shade::Light] {
            let look = Look::of(&theme::nocturne(shade));
            let ratio = contrast(look.text, look.ground);
            assert!(ratio >= 4.5, "{shade:?}: {ratio:.2}");
        }
    }

    #[gpui_kit::test]
    fn the_fingers_of_a_score_are_drawn_and_nothing_else_changes(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let folder = tempfile::tempdir().unwrap();
        let engraver = crate::engraver::Engraver::start(Some(folder.path().join("gamme")));
        let piece = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/five-fingers.musicxml");
        let engraved = engraver.engrave(&piece).unwrap();
        let plain =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        let fingered = plain.clone().with_fingers(&engraved.fingers);
        let mut draw = |timeline: Timeline| {
            let (_, cx) = cx.add_window_view(|_, _| Paused(Arc::new(timeline)));
            cx.simulate_resize(size(px(1_200.), px(600.)));
            cx.run_until_parked();
            (painted(cx), written())
        };
        let ((without, none), (with, fingers)) = (draw(plain), draw(fingered));
        assert!(none.is_empty() && !fingers.is_empty());
        // The figures lie on their notes, which they leave as they are.
        assert!(with == without);
    }

    /// The way of a piece the player opens, from its file to the falling notes. It is the play
    /// screen's own, which reads the settings and unpacks Verovio in the user's folders: the test runs
    /// again in a process of its own, whose folders are temporary.
    #[gpui_kit::test]
    fn a_score_opened_has_its_fingers_on_its_falling_notes(cx: &mut TestAppContext) {
        const INSIDE: &str = "GAMME_TEST_OPENS_A_SCORE";
        if std::env::var_os(INSIDE).is_none() {
            let home = tempfile::tempdir().unwrap();
            // The score's own fingers alone: those suggested go with the hand, which changes here.
            let config = home.path().join("config/gamme");
            std::fs::create_dir_all(&config).unwrap();
            std::fs::write(config.join("settings.json"), r#"{"hands": false}"#).unwrap();
            let name = "falling::tests::a_score_opened_has_its_fingers_on_its_falling_notes";
            let mut test = std::process::Command::new(std::env::current_exe().unwrap());
            test.args(["--exact", name]).env(INSIDE, "1");
            for (variable, folder) in [
                ("HOME", "home"),
                ("XDG_STATE_HOME", "state"),
                ("XDG_CONFIG_HOME", "config"),
                ("XDG_DATA_HOME", "data"),
                ("XDG_CACHE_HOME", "cache"),
            ] {
                test.env(variable, home.path().join(folder));
            }
            let run = test.output().unwrap();
            let said = String::from_utf8_lossy(&run.stdout);
            let ran = run.status.success() && said.contains("1 passed");
            assert!(ran, "{said}{}", String::from_utf8_lossy(&run.stderr));
            return;
        }
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let piece = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/five-fingers.musicxml");
        let opening = Opening {
            view: View::Falling,
            ..Opening::file(piece)
        };
        let (_, cx) = cx.add_window_view(move |window, cx| {
            let ports = Arc::new(FakePorts::new(&[], &[]));
            let midi_in = MidiIn::start(ports.clone(), || None);
            PlayScreen::new(opening, ports, &midi_in, window, cx)
        });
        cx.simulate_resize(size(px(1_200.), px(900.)));
        cx.run_until_parked();
        let places = || -> Vec<(u8, Rect)> {
            let written = written();
            written.iter().map(|w| (w.finger, w.plate)).collect()
        };
        let fingers = places();
        assert!(fingers.len() >= 3, "{fingers:?}");

        // The upper staff given to the left hand: its notes change colour, and keep their fingers.
        let click = |cx: &mut VisualTestContext, id: &'static str| {
            cx.update(|window, cx| window.click(id, cx));
            cx.run_until_parked();
        };
        click(cx, "play-more");
        click(cx, "play-hands");
        let (before, fingers) = (painted(cx), places());
        click(cx, "play-hand-0-left");
        let after = painted(cx);
        let left = |quads: &[(Bounds<ScaledPixels>, Background)]| {
            let second = note_fill(hex(theme::SECOND));
            quads.iter().filter(|(_, fill)| *fill == second).count()
        };
        assert!(left(&after) > left(&before), "the staff changed hands");
        assert!(!fingers.is_empty());
        assert_eq!(places(), fingers);
    }

    /// A piece paused at its start, drawn as the play screen draws it: nothing asks for a frame.
    struct Paused(Arc<Timeline>);

    impl Render for Paused {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let p = palette(cx);
            div().size_full().child(falling(
                self.0.clone(),
                Keyboard::fit(48, 71),
                0.,
                Lights::default(),
                Flashes::default(),
                Instant::now(),
                &p,
            ))
        }
    }

    /// What the last frame painted, in order.
    fn painted(cx: &mut VisualTestContext) -> Vec<(Bounds<ScaledPixels>, Background)> {
        cx.update(|window, _| window.painted_quads())
            .iter()
            .map(|quad| (quad.bounds, quad.background))
            .collect()
    }

    /// The fingers the last frame wrote, in the order of the piece.
    fn written() -> Vec<Written> {
        WRITTEN.with_borrow(Vec::clone)
    }

    /// What a frame painted, and the fingers it wrote.
    type Frame = (Vec<(Bounds<ScaledPixels>, Background)>, Vec<Written>);

    /// A piece held at a moment, its notes at a strength of their own.
    struct Weaker {
        piece: Arc<Timeline>,
        position: f64,
        strength: f32,
        lights: Lights,
        flashes: Flashes,
        now: Instant,
    }

    impl Render for Weaker {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let p = palette(cx);
            div().size_full().child(faded(
                self.piece.clone(),
                Keyboard::fit(48, 71),
                self.position,
                self.strength,
                self.lights.clone(),
                self.flashes.clone(),
                self.now,
                Guide::default(),
                &p,
            ))
        }
    }

    #[gpui_kit::test]
    fn a_note_glows_while_its_key_is_held_and_not_with_the_effects_off(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let notes = vec![note(60, 0., 2_000.), note(64, 0., 2_000.)];
        let (view, cx) = cx.add_window_view(|_, _| Weaker {
            piece: Arc::new(Timeline::new(notes, vec![0.], 2_000.)),
            position: 1_000.,
            strength: aid::FULL,
            lights: Lights::default(),
            flashes: Flashes::default(),
            now: Instant::now(),
        });
        cx.simulate_resize(size(px(580.), px(400.)));
        let mut glows = |strength, held: Vec<Held>| {
            cx.update(|_, cx| cx.set_global(Effects::new(strength)));
            view.update(cx, |view, cx| {
                view.flashes.hold(held);
                cx.notify();
            });
            cx.run_until_parked();
            let ground = cx.update(|_, cx| palette(cx).card);
            let lit = note_fill(held_color(Hand::Right, false, ground));
            painted(cx).iter().filter(|(_, fill)| *fill == lit).count()
        };
        let held = Held {
            note: 0,
            key: 60,
            hand: Hand::Right,
        };
        assert_eq!(glows(Strength::Medium, Vec::new()), 0);
        assert_eq!(glows(Strength::Medium, vec![held]), 1, "it alone");
        assert_eq!(glows(Strength::Off, vec![held]), 0);
        assert_eq!(glows(Strength::Medium, Vec::new()), 0, "let go");
    }

    #[gpui_kit::test]
    fn a_note_held_stands_out_more_and_is_still_of_its_hand_in_both_themes(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
            cx.set_global(Effects::new(Strength::Medium));
        });
        // A white key and a black one in each hand.
        let of = |hand, key| Note {
            hand,
            ..note(key, 0., 2_000.)
        };
        let notes = [
            (Hand::Left, 48),
            (Hand::Left, 49),
            (Hand::Right, 64),
            (Hand::Right, 66),
        ];
        let notes = notes.map(|(hand, key)| of(hand, key)).to_vec();
        let piece = Arc::new(Timeline::new(notes, vec![0.], 2_000.));
        let (view, cx) = cx.add_window_view(|_, _| Weaker {
            piece: piece.clone(),
            position: 1_000.,
            strength: aid::FULL,
            lights: Lights::default(),
            flashes: Flashes::default(),
            now: Instant::now(),
        });
        cx.simulate_resize(size(px(580.), px(400.)));
        let white = hex(0xFFFFFF);
        // Every case that is wrong, said at once.
        let mut wrong: Vec<String> = Vec::new();
        for shade in [Shade::Dark, Shade::Light] {
            let ground = Look::of(&theme::nocturne(shade)).ground;
            cx.update(|_, cx| {
                let source = Source::Theme(theme::ID.into());
                appear(Appearance { source, shade }, cx);
            });
            // The kit's cross-fade, to its end.
            for _ in 0..60 {
                cx.executor().advance_clock(Duration::from_millis(16));
                cx.run_until_parked();
            }
            for (index, note) in piece.notes().iter().enumerate() {
                let (hand, black) = (note.hand, is_black(note.key));
                let mut fills = |held: Vec<Held>| -> Vec<Background> {
                    view.update(cx, |view, cx| {
                        view.flashes.hold(held);
                        cx.notify();
                    });
                    cx.run_until_parked();
                    painted(cx).into_iter().map(|quad| quad.1).collect()
                };
                let count = |fills: &[Background], fill: Background| {
                    fills.iter().filter(|it| **it == fill).count()
                };
                let held = Held {
                    note: index,
                    key: note.key,
                    hand,
                };
                let (rests, glows) = (Look::hand(hand, black), held_color(hand, black, ground));
                let at = format!("{shade:?}, the {hand:?} hand's key {}", note.key);
                let mut check = |right: bool, what: String| {
                    if !right {
                        wrong.push(format!("{at}: {what}"));
                    }
                };
                let (free, lit) = (fills(Vec::new()), fills(vec![held]));
                check(free[0] == ground.into(), "another ground".into());
                for (when, fills, counts) in [("let go", &free, [1, 0]), ("held", &lit, [0, 1])] {
                    let found = [rests, glows].map(|color| count(fills, note_fill(color)));
                    check(found == counts, format!("{when}, painted {found:?}"));
                }
                // The light over its key, as strong as a beam at this strength of the effects.
                let light = beam_fill(held_color(hand, false, ground));
                check(count(&lit, light) == 1, "no light of its colour".into());
                // At the foot of the note, and at its top, which is lighter.
                for (end, share) in [("foot", 0.), ("top", 0.18)] {
                    let [rest, held] =
                        [rests, glows].map(|color| contrast(mix(color, white, share), ground));
                    check(
                        held > 1.2 * rest,
                        format!("its {end} has a contrast of {held:.2} held, {rest:.2} let go"),
                    );
                }
                check((glows.h - rests.h).abs() < 0.02, "another hue".into());
                check(glows.s > 0.33, "grey".into());
                if shade == Shade::Dark {
                    check(glows == mix(rests, white, 0.4), "not as it was".into());
                }
            }
        }
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[gpui_kit::test]
    fn a_note_that_glows_has_no_finger_s_place_looked_for_again(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
            cx.set_global(Effects::new(Strength::Medium));
        });
        let (piece, keyboard, canvas) = (two_hands(), Keyboard::fit(48, 83), CANVASES[1]);
        let (key, position) = (piece.notes()[0].key, 500.);
        let guide = with_hands(&piece, keyboard, canvas, Playing::Both, position, false);
        let (view, cx) = cx.add_window_view(|_, _| Guided {
            piece: Arc::new(piece),
            keyboard,
            position,
            lights: Lights::default(),
            flashes: Flashes::default(),
            guide,
        });
        cx.simulate_resize(size(px(canvas.0), px(canvas.1)));
        assert!(work_done().fingers > 0);
        let before = painted(cx);
        view.update(cx, |view, cx| {
            view.flashes.hold(vec![Held {
                note: 0,
                key,
                hand: Hand::Left,
            }]);
            cx.notify();
        });
        cx.run_until_parked();
        assert!(painted(cx) != before, "it glows");
        let work = work_done();
        assert!(work.paints > 0);
        assert_eq!(work.fingers, 0);
    }

    #[test]
    fn a_note_that_comes_back_does_not_glow_for_the_one_held() {
        let mut flashes = Flashes::default();
        flashes.hold(vec![Held {
            note: 3,
            key: 60,
            hand: Hand::Right,
        }]);
        let glows = |index, due, again| glowing(&flashes, index, due, again);
        assert!(glows(3, -900., true) && glows(3, 40., true));
        assert!(!glows(3, 1_500., true) && !glows(4, 0., true));
    }

    /// A piece held at a moment, with a guide.
    struct Guided {
        piece: Arc<Timeline>,
        keyboard: Keyboard,
        position: f64,
        lights: Lights,
        flashes: Flashes,
        guide: Guide,
    }

    impl Render for Guided {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let p = palette(cx);
            div().size_full().child(faded(
                self.piece.clone(),
                self.keyboard,
                self.position,
                aid::FULL,
                self.lights.clone(),
                self.flashes.clone(),
                Instant::now(),
                self.guide.clone(),
                &p,
            ))
        }
    }

    /// What a frame of a guide painted, the fingers and the texts it wrote.
    struct Drawn {
        quads: Vec<(Bounds<ScaledPixels>, Background)>,
        fingers: Vec<Written>,
        texts: Vec<Lettered>,
        /// How many pixels of the screen one of the window takes.
        scale: f32,
    }

    impl Drawn {
        fn says(&self) -> Vec<&str> {
            self.texts.iter().map(|text| text.text.as_ref()).collect()
        }

        fn filled(&self, fill: Background) -> usize {
            self.quads.iter().filter(|quad| quad.1 == fill).count()
        }

        /// Where what has `fill` is, in the window's pixels, from the top down.
        fn rects(&self, fill: Background) -> Vec<Rect> {
            let of = self.quads.iter().filter(|quad| quad.1 == fill);
            let mut rects: Vec<Rect> = of
                .map(|(bounds, _)| {
                    let (at, size) = (bounds.origin, bounds.size);
                    let [x, y, w, h] = [at.x.0, at.y.0, size.width.0, size.height.0];
                    let scale = self.scale;
                    Rect::new(x / scale, y / scale, w / scale, h / scale)
                })
                .collect();
            rects.sort_by(|a, b| a.y.total_cmp(&b.y));
            rects
        }
    }

    /// `piece` at `position` over `keyboard`, `struck` held down, in a window of `wide` by `tall`,
    /// with each of `guides`.
    fn guided<const N: usize>(
        cx: &mut TestAppContext,
        (piece, keyboard, position): (Timeline, Keyboard, f64),
        struck: Option<u8>,
        (wide, tall): (f32, f32),
        guides: [Guide; N],
    ) -> [Drawn; N] {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let lights = Lights::default();
        if let Some(key) = struck {
            lights.press(key);
        }
        let (view, cx) = cx.add_window_view(|_, _| Guided {
            piece: Arc::new(piece),
            keyboard,
            position,
            lights,
            flashes: Flashes::default(),
            guide: Guide::default(),
        });
        cx.simulate_resize(size(px(wide), px(tall)));
        guides.map(|guide| {
            view.update(cx, |view, cx| {
                view.guide = guide;
                cx.notify();
            });
            cx.run_until_parked();
            let quads = painted(cx);
            Drawn {
                scale: quads[0].0.size.width.0 / wide,
                quads,
                fingers: written(),
                texts: LETTERED.with_borrow(Vec::clone),
            }
        })
    }

    /// Five neighbours of the right hand, then five an octave higher, a beat of 500 ms each; the left hand
    /// holds a chord a bar under the first.
    fn two_places() -> Timeline {
        let keys = [60, 62, 64, 65, 67, 65, 64, 62, 72, 74, 76, 77];
        let right = (0_u8..).zip(keys).map(|(beat, key)| {
            let on_ms = f64::from(beat) * 500.;
            note(key, on_ms, on_ms + 480.)
        });
        let left = [0., 2_000., 4_000.].into_iter().flat_map(|on_ms| {
            [48, 52, 55].map(|key| Note {
                hand: Hand::Left,
                ..note(key, on_ms, on_ms + 1_900.)
            })
        });
        let bars = vec![0., 2_000., 4_000.];
        Timeline::new(left.chain(right).collect(), bars, 6_000.)
    }

    /// What the play screen asks for with the hands of `playing`, in a canvas of that size.
    fn with_hands(
        piece: &Timeline,
        own: Keyboard,
        (wide, tall): (f32, f32),
        playing: Playing,
        at_ms: f64,
        placed: bool,
    ) -> Guide {
        let board = Layout::new(own, wide, tall).with_hands().board();
        let (plan, drawn) = hand_view::testing::at(piece, board, playing, at_ms, placed);
        assert!(!drawn.is_empty());
        Guide {
            names: Some(NoteNames::Letters),
            bars: Some(Arc::default()),
            hands: Some(HandsOver {
                plan: Some(plan),
                playing,
                drawn,
                laid: Vec::new(),
                wrong: None,
                on_board: std::rc::Rc::new(|_, _, _| {}),
            }),
            ..Guide::default()
        }
    }

    /// The sizes of the falling notes in the windows of the captures.
    const CANVASES: [(f32, f32); 4] =
        [(1_920., 590.), (1_100., 386.), (1_100., 306.), (900., 250.)];

    #[test]
    fn a_lower_window_has_less_of_the_palm_and_keeps_the_keys() {
        let own = Keyboard::fit(48, 83);
        let layouts = CANVASES.map(|(w, h)| Layout::new(own, w, h).with_hands());
        assert_eq!(layouts.map(|it| it.keys), [126., 125., 104., 104.]);
        assert_eq!(layouts.map(|it| it.strip), [128., 86., 52., 35.]);
        // Under the guide's lines in the lowest window: high enough still for the hand at rest.
        let guided = Layout::new(own, 900., 210.).with_hands();
        assert_eq!((guided.keys, guided.strip, guided.area), (104., 29., 77.));
        // The hand on five neighbours is then the same at every size, its thumb well under the others.
        for layout in layouts.into_iter().chain([guided]) {
            let board = layout.board();
            let piece = two_places();
            let (_, drawn) = hand_view::testing::at(&piece, board, Playing::Right, 0., true);
            let row = |finger: u8| {
                let numbers = drawn[0].frame.numbers.iter();
                let mut own = numbers.filter(|number| number.finger == finger);
                own.next().expect("on its key").at[1]
            };
            assert!(row(1) - row(3) > 60., "{}: {drawn:?}", layout.keys);
            assert!(row(2) > row(3) && row(4) > row(3), "{}", layout.keys);
        }
        for (layout, (_, tall)) in layouts.iter().zip(CANVASES) {
            assert_eq!(layout.area + layout.keys + layout.strip, tall);
            assert!(layout.area > tall * 0.4);
        }
        // However low, some is left to the notes.
        let lowest = Layout::new(own, 900., 120.).with_hands();
        assert_eq!((lowest.keys, lowest.strip), (70., 17.));
        // Nothing is moved where the hands are hidden.
        let hidden = Layout::new(own, 1_100., 386.);
        assert_eq!((hidden.strip, hidden.hands), (0., false));
    }

    /// 102 px on white keys of 36: as `hand.rs` has its hand at rest.
    #[test]
    fn a_resting_hand_is_drawn_only_on_keys_high_enough_for_it() {
        let own = Keyboard::fit(48, 83);
        let (mut with, mut without) = (0, 0);
        for wide in [1_100., 700.] {
            for tall in (80..400).step_by(16) {
                let layout = Layout::new(own, wide, tall as f32).with_hands();
                let board = layout.board();
                let piece = two_places();
                let (_, drawn) = hand_view::testing::at(&piece, board, Playing::Right, 0., true);
                let frame = &drawn[0].frame;
                assert!(frame.numbers.len() >= 2, "{wide}x{tall}: {frame:?}");
                assert_eq!(frame.alone, 0., "{wide}x{tall}: it is not too wide");
                if frame.hand > 0. {
                    with += 1;
                    let needs = 102. * layout.white / 36.;
                    assert!(layout.keys >= needs, "{wide}x{tall}: {} keys", layout.keys);
                } else {
                    without += 1;
                }
            }
        }
        assert!(with > 10 && without > 5, "{with} with, {without} without");
    }

    #[test]
    fn the_hand_fades_without_a_step_from_a_slice_to_the_next() {
        let slices: [Fading; 2] = [[(100., 1.), (130., 0.6)], [(130., 0.6), (160., 0.)]];
        let whole = (0., 400.);
        assert_eq!(
            slices.map(|it| faded_over(it, whole)),
            [(1., 0.6), (0.6, 0.)]
        );
        // Only what is painted of a slice has the gradient.
        assert_eq!(faded_over(slices[1], (0., 145.)), (0.6, 0.3));
    }

    #[gpui_kit::test]
    fn the_numbers_of_the_hands_hide_no_name_and_no_note(cx: &mut TestAppContext) {
        let own = Keyboard::fit(48, 83);
        for size in CANVASES {
            for (at_ms, placed) in [(0., true), (0., false), (1_000., false), (4_000., false)] {
                let piece = two_places();
                let guide = with_hands(&piece, own, size, Playing::Both, at_ms, placed);
                let [drawn] = guided(cx, (piece, own, at_ms), None, size, [guide]);
                let layout = Layout::new(own, size.0, size.1).with_hands();
                let tips = TIPS.with_borrow(Vec::clone);
                assert!(tips.len() >= 6, "{size:?}: {tips:?}");
                for tip in &tips {
                    // Below the notes and the bubbles, which stay over the keys.
                    assert!(tip.at.y >= layout.area, "{size:?}: {tip:?}");
                }
                let on_keys = drawn.texts.iter().filter(|text| text.at.y >= layout.area);
                let names: Vec<_> = on_keys.collect();
                assert!(names.len() >= 14, "{}", names.len());
                for name in names {
                    let hidden = tips.iter().find(|tip| tip.at.touches(&name.at));
                    assert_eq!(hidden, None, "{size:?}: over {}", name.text);
                }
            }
        }
    }

    #[gpui_kit::test]
    fn two_hands_with_their_thumbs_on_one_key_hide_nothing_of_each_other(cx: &mut TestAppContext) {
        let own = Keyboard::fit(48, 83);
        let hand = |hand, keys: [u8; 5]| {
            (0..).zip(keys).map(move |(beat, key)| {
                let on_ms = f64::from(beat) * 500.;
                Note {
                    hand,
                    ..note(key, on_ms, on_ms + 500.)
                }
            })
        };
        let left = hand(Hand::Left, [60, 59, 57, 55, 53]);
        let right = hand(Hand::Right, [60, 62, 64, 65, 67]);
        let piece = Timeline::new(left.chain(right).collect(), vec![0., 2_000.], 2_500.);
        for size in CANVASES {
            for placed in [true, false] {
                let guide = with_hands(&piece, own, size, Playing::Both, 0., placed);
                let [drawn] = guided(cx, (piece.clone(), own, 0.), None, size, [guide]);
                let tips = TIPS.with_borrow(Vec::clone);
                let of = |hand| tips.iter().filter(move |tip| tip.hand == hand);
                assert_eq!(tips.iter().filter(|tip| tip.finger == 1).count(), 2);
                for (left, right) in
                    of(Hand::Left).flat_map(|l| of(Hand::Right).map(move |r| (l, r)))
                {
                    assert!(!left.at.touches(&right.at), "{size:?}: {left:?}, {right:?}");
                }
                let thumbs = drawn.texts.iter().filter(|text| &*text.text == "thumb");
                assert!(thumbs.count() <= 1, "{size:?}: one over the other");
            }
        }
    }

    #[gpui_kit::test]
    fn the_finger_that_plays_is_told_from_those_that_rest(cx: &mut TestAppContext) {
        let (own, size) = (Keyboard::fit(48, 83), (1_100., 386.));
        let piece = two_places();
        let guide = with_hands(&piece, own, size, Playing::Right, 1_000., false);
        guided(cx, (piece, own, 1_000.), None, size, [guide]);
        let tips = TIPS.with_borrow(Vec::clone);
        let playing: Vec<_> = tips.iter().filter(|tip| tip.plays).collect();
        assert_eq!((playing.len(), playing[0].finger), (1, 3));
        let resting = tips.iter().find(|tip| !tip.plays).unwrap();
        assert!(playing[0].at.w > resting.at.w);
        assert!(tips.iter().all(|tip| tip.hand == Hand::Right));
    }

    /// The left hand starts on the key next to its lowest one, by which the sentence lays it; the right
    /// hand comes in a bar later.
    #[gpui_kit::test]
    fn before_playing_only_the_finger_of_the_lit_key_is_told_from_the_others(
        cx: &mut TestAppContext,
    ) {
        let own = Keyboard::fit(48, 83);
        let hand = |hand, from: f64, keys: [u8; 8]| {
            (0_u8..).zip(keys).map(move |(beat, key)| {
                let on_ms = from + f64::from(beat) * 500.;
                Note {
                    hand,
                    ..note(key, on_ms, on_ms + 500.)
                }
            })
        };
        let left = hand(Hand::Left, 0., [53, 55, 57, 59, 57, 55, 53, 52]);
        let right = hand(Hand::Right, 2_000., [60, 62, 64, 65, 67, 65, 64, 62]);
        let bars = vec![0., 2_000., 4_000.];
        let piece = Timeline::new(left.chain(right).collect(), bars, 6_000.);
        for size in CANVASES {
            let guide = with_hands(&piece, own, size, Playing::Both, 0., true);
            let keys = guide.hands.as_ref().unwrap().drawn[0].keys;
            assert_eq!(keys[4], Some(52), "its little finger lies lower: {keys:?}");
            guided(cx, (piece.clone(), own, 0.), None, size, [guide]);
            let tips = TIPS.with_borrow(Vec::clone);
            assert!(tips.iter().any(|tip| tip.hand == Hand::Right));
            let told = tips.iter().filter(|tip| tip.plays);
            let told: Vec<_> = told.map(|tip| (tip.hand, tip.finger)).collect();
            assert_eq!(told, [(Hand::Left, 4)], "{size:?}: {keys:?}");
        }
    }

    #[gpui_kit::test]
    fn the_names_of_the_fingers_and_a_move_said_hide_no_note(cx: &mut TestAppContext) {
        let own = Keyboard::fit(48, 83);
        const WORDS: [&str; 6] = [
            "thumb",
            "index",
            "middle",
            "ring",
            "little",
            "right hand slides right →",
        ];
        let (mut fingers, mut moves) = (0, 0);
        for size in CANVASES {
            for (at_ms, placed) in [(0., true), (2_500., false), (3_000., false)] {
                let piece = two_places();
                let guide = with_hands(&piece, own, size, Playing::Right, at_ms, placed);
                let [drawn] = guided(cx, (piece, own, at_ms), None, size, [guide]);
                let notes = [Hand::Right, Hand::Left].map(|hand| Look::hand(hand, false));
                let notes = notes.map(|color| drawn.rects(note_fill(color))).concat();
                assert!(!notes.is_empty());
                for text in &drawn.texts {
                    let Some(word) = WORDS.iter().position(|word| *word == &*text.text) else {
                        continue;
                    };
                    match word {
                        5 => moves += 1,
                        _ => fingers += 1,
                    }
                    let hidden = notes.iter().find(|note| note.touches(&text.at));
                    assert_eq!(hidden, None, "{size:?}, {at_ms}: {}", text.text);
                }
            }
        }
        assert!(fingers >= 8 && moves >= 2, "{fingers}, {moves}");
    }

    #[gpui_kit::test]
    fn a_hand_too_wide_says_why_under_its_keys(cx: &mut TestAppContext) {
        let own = Keyboard::fit(36, 83);
        for (size, lines) in CANVASES.into_iter().zip([2, 2, 1, 1]) {
            let tenth = [43, 59].map(|key| Note {
                hand: Hand::Left,
                ..note(key, 0., 1_900.)
            });
            let piece = Timeline::new(tenth.to_vec(), vec![0.], 2_000.);
            let guide = with_hands(&piece, own, size, Playing::Left, 0., false);
            let [drawn] = guided(cx, (piece, own, 0.), None, size, [guide]);
            let layout = Layout::new(own, size.0, size.1).with_hands();
            let under = layout.area + layout.keys;
            let said: Vec<_> = drawn.texts.iter().filter(|it| it.at.y >= under).collect();
            assert_eq!(said.len(), lines, "{size:?}");
            assert!(said[0].text.starts_with("Left hand: very wide"));
            for line in said {
                assert!(
                    line.at.y + line.at.h <= size.1 && line.at.x >= 0.,
                    "{line:?}"
                );
            }
            let tips =
                TIPS.with_borrow(|tips| tips.iter().map(|tip| tip.finger).collect::<Vec<_>>());
            assert_eq!(tips, [1, 5], "its numbers stay");
        }
    }

    #[test]
    fn the_hand_is_filled_where_its_fingers_overlap() {
        // Two squares that overlap, drawn in one line: even-odd leaves a hole where they do.
        let line = [
            [0., 0.],
            [20., 0.],
            [20., 20.],
            [0., 20.],
            [0., 0.],
            [10., 0.],
            [30., 0.],
            [30., 20.],
            [10., 20.],
            [10., 0.],
        ];
        let area = |fill: PathBuilder| {
            let path = outline(&line, point(px(0.), px(0.)), fill).unwrap();
            let corners = path.vertices.chunks(3).map(|corners| {
                let [a, b, c] = [0, 1, 2].map(|at| corners[at].xy_position);
                let across = f32::from(b.x - a.x) * f32::from(c.y - a.y);
                let along = f32::from(c.x - a.x) * f32::from(b.y - a.y);
                (across - along).abs() / 2.
            });
            corners.sum::<f32>()
        };
        assert!((area(hand_fill()) - 600.).abs() < 1.);
        assert!(area(PathBuilder::fill()) < 500.);
    }

    #[test]
    fn the_fingers_kept_are_those_of_these_notes_on_this_layout() {
        let close = [note(60, 0., 400.), note(62, 0., 400.), note(61, 200., 300.)];
        let mut later = close;
        later[2].on_ms = 0.;
        let mut shorter = close;
        shorter[0].off_ms = 30.;
        let mut elsewhere = close;
        elsewhere[1].key = 65;
        let lower = Layout {
            area: layout().area / 4.,
            ..layout()
        };
        let aside = Layout {
            left: layout().left + 8.,
            ..layout()
        };
        let mut kept = FingerPlaces::default();
        // From each to the next, one thing alone changes.
        let frames: [(Layout, &[Note]); 10] = [
            (layout(), &close),
            (layout(), &later),
            (layout(), &close),
            (layout(), &shorter),
            (layout(), &close),
            (layout(), &elsewhere),
            (layout(), &elsewhere[..2]),
            (lower, &elsewhere[..2]),
            (aside, &elsewhere[..2]),
            (layout(), &close),
        ];
        for (at, (layout, notes)) in frames.into_iter().enumerate() {
            let notes: Vec<&Note> = notes.iter().collect();
            // The second time as the first, which it is taken from.
            for _ in 0..2 {
                kept.look_at(&layout, &notes);
                for own in 0..notes.len() {
                    let (found, anew) = (kept.at(own, &layout, &notes), layout.finger(own, &notes));
                    assert_eq!(found, anew, "the note {own} of the frame {at}");
                }
            }
        }
    }

    #[test]
    fn a_part_of_a_hand_has_all_that_is_seen_there_and_the_bounds_of_the_whole() {
        // A comb: teeth of 10 pixels side by side, on a back 10 pixels high.
        let mut line = vec![[0., 90.]];
        for tooth in 0_u8..6 {
            let x = f32::from(tooth) * 20.;
            line.extend([[x, 50.], [x + 10., 50.], [x + 10., 80.], [x + 20., 80.]]);
        }
        line.push([120., 90.]);
        let origin = point(px(3.), px(4.));
        let whole = outline(&line, origin, hand_fill()).unwrap();
        // Whether a triangle covers the point, on the canvas.
        let covers = |path: &Path<Pixels>, x: f32, y: f32| {
            let (x, y) = (x + 3., y + 4.);
            path.vertices.chunks(3).any(|of| {
                let side = |from: usize, to: usize| {
                    let (a, b) = (of[from].xy_position, of[to].xy_position);
                    f32::from(b.x - a.x) * (y - f32::from(a.y))
                        - f32::from(b.y - a.y) * (x - f32::from(a.x))
                };
                let sides = [side(0, 1), side(1, 2), side(2, 0)];
                sides.iter().all(|side| *side >= 0.) || sides.iter().all(|side| *side <= 0.)
            })
        };
        for rect in [
            Rect::new(0., 50., 130., 12.),
            Rect::new(0., 84., 130., 20.),
            Rect::new(41., 50., 12., 25.),
        ] {
            let part = part_of(&whole, rect, origin);
            assert_eq!(part.bounds, whole.bounds);
            assert!(
                part.vertices.len() < whole.vertices.len(),
                "every triangle of {rect:?}"
            );
            let mut seen = 0;
            for (across, down) in (0_u8..40).flat_map(|x| (0_u8..40).map(move |y| (x, y))) {
                let x = rect.x + (f32::from(across) + 0.37) * rect.w / 40.;
                let y = rect.y + (f32::from(down) + 0.41) * rect.h / 40.;
                let there = covers(&whole, x, y);
                assert_eq!(covers(&part, x, y), there, "{x} {y} of {rect:?}");
                seen += usize::from(there);
            }
            assert!(seen > 0, "{rect:?}");
        }
        // What is just out of it stays: the edge of what is masked is rounded.
        let from = |y| part_of(&whole, Rect::new(0., y, 130., 20.), origin);
        let [near, far] = [81., 84.].map(|y| from(y).vertices.len());
        assert!(near > far, "{near} triangles just out of it, {far} further");
    }

    #[gpui_kit::test]
    fn what_is_painted_does_not_depend_on_the_frames_before(cx: &mut TestAppContext) {
        let own = Keyboard::fit(48, 83);
        let worked = Worked::default();
        let (wide, low) = (CANVASES[1], CANVASES[3]);
        for (size, at_ms, playing) in [
            (wide, 0., Playing::Both),
            (wide, 2_000., Playing::Both),
            (wide, 4_000., Playing::Right),
            (low, 4_000., Playing::Right),
            (wide, 0., Playing::Both),
        ] {
            let piece = two_places();
            let anew = with_hands(&piece, own, size, playing, at_ms, false);
            let kept = Guide {
                worked: worked.clone(),
                ..anew.clone()
            };
            let [kept, anew] = guided(cx, (piece, own, at_ms), None, size, [kept, anew]);
            assert!(!anew.fingers.is_empty());
            assert_eq!(kept.fingers, anew.fingers, "{size:?} at {at_ms}");
            assert_eq!(kept.quads, anew.quads, "{size:?} at {at_ms}");
        }
    }

    /// Two octaves with one note in each hand, both sounding at 500 ms, the second bar at 2 s.
    fn two_hands() -> Timeline {
        let left = Note {
            hand: Hand::Left,
            ..note(50, 400., 1_500.)
        };
        Timeline::new(vec![left, note(64, 400., 1_500.)], vec![0., 2_000.], 9_000.)
    }

    #[gpui_kit::test]
    fn a_guide_that_asks_for_nothing_writes_nothing_and_texts_add_no_shape(
        cx: &mut TestAppContext,
    ) {
        let texts = Guide {
            names: Some(NoteNames::Letters),
            bars: Some(Arc::default()),
            ..Guide::default()
        };
        let piece = (two_hands(), Keyboard::fit(48, 71), 500.);
        let [plain, named] = guided(cx, piece, None, (560., 500.), [Guide::default(), texts]);
        assert!(plain.texts.is_empty() && !named.texts.is_empty());
        // One for one, in any order: a window sorts its quads by what they lie over.
        let mut left = plain.quads.clone();
        for quad in &named.quads {
            let same = left.iter().position(|other| other == quad);
            left.swap_remove(same.unwrap_or_else(|| panic!("{quad:?} is new")));
        }
        assert!(left.is_empty());
        for color in [theme::ACCENT, theme::SECOND] {
            assert_eq!(plain.filled(note_fill(hex(color))), 1, "both hands whole");
        }
    }

    #[gpui_kit::test]
    fn the_quiet_hand_is_faint_and_the_other_whole(cx: &mut TestAppContext) {
        let quiet = Guide {
            quiet: Some(Hand::Left),
            ..Guide::default()
        };
        let piece = (two_hands(), Keyboard::fit(48, 71), 0.);
        let [drawn] = guided(cx, piece, None, (560., 500.), [quiet]);
        let (right, left) = (hex(theme::ACCENT), hex(theme::SECOND));
        let ground = Look::of(&theme::nocturne(Shade::Dark)).ground;
        assert_eq!(drawn.filled(note_fill(right)), 1);
        assert_eq!(drawn.filled(note_fill(left)), 0);
        assert_eq!(drawn.filled(quiet_fill(ground, left, QUIET)), 1);
    }

    #[gpui_kit::test]
    fn the_quiet_hand_has_no_finger_and_the_other_keeps_its_own(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let engraver = crate::engraver::Engraver::start(Some(folder.path().join("gamme")));
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/five-fingers.musicxml");
        let engraved = engraver.engrave(&file).unwrap();
        let piece = Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)
            .unwrap()
            .with_fingers(&engraved.fingers);
        let keyboard = Keyboard::for_timeline(&piece);
        let guides = [None, Some(Hand::Left), Some(Hand::Right)].map(|quiet| Guide {
            quiet,
            ..Guide::default()
        });
        let [both, right, left] =
            guided(cx, (piece, keyboard, 0.), None, (1_200., 600.), guides).map(|d| d.fingers);
        assert!(!right.is_empty() && !left.is_empty());
        assert_eq!(right.len() + left.len(), both.len());
        let mut apart = right.iter().chain(&left);
        assert!(apart.all(|finger| both.contains(finger)));
    }

    #[gpui_kit::test]
    fn the_white_keys_of_the_piece_are_named_and_only_the_cs_around_them(cx: &mut TestAppContext) {
        let names = |names| Guide {
            names: Some(names),
            ..Guide::default()
        };
        let own = Keyboard::fit(48, 71);
        let guides = [names(NoteNames::Letters), names(NoteNames::Syllables)];
        let size = (1_900., 600.);
        let [letters, syllables] = guided(cx, (piece([60]), own, -1.), None, size, guides);
        let layout = Layout::new(own, size.0, size.1);
        let octave = [0, 2, 4, 5, 7, 9, 11];
        let named: Vec<u8> = layout
            .keyboard
            .keys()
            .filter(|key| match own.shows(*key) {
                true => !is_black(*key),
                false => key % 12 == 0,
            })
            .collect();
        assert_eq!(named.len(), 20, "14 and the 6 other Cs of a piano");
        for (drawn, said) in [
            (letters, ["C", "D", "E", "F", "G", "A", "B"]),
            (syllables, ["do", "ré", "mi", "fa", "sol", "la", "si"]),
        ] {
            let wanted: Vec<&str> = named
                .iter()
                .map(|key| said[octave.iter().position(|of| *of == key % 12).unwrap()])
                .collect();
            assert_eq!(drawn.says(), wanted);
            // Each on its own key, under the black ones.
            for (text, &key) in drawn.texts.iter().zip(&named) {
                let (x, w) = layout.key(key);
                assert!(text.at.x >= x && text.at.x + text.at.w <= x + w, "{text:?}");
                assert!(text.at.y >= layout.area + layout.black_tall(), "{text:?}");
                assert!(text.at.y + text.at.h < size.1, "{text:?}");
                assert_eq!(text.size, NAME_TEXT);
            }
        }
    }

    #[test]
    fn narrow_or_low_keys_have_no_name() {
        let piano = Keyboard::fit(21, 108);
        // 15 pixels to a white key, then 17.
        assert_eq!(Layout::new(piano, 800., 600.).names_top(), None);
        let narrow = Layout::new(piano, 900., 600.);
        assert!(narrow.names_top().is_some());
        assert_eq!(Layout::new(piano, 900., 120.).names_top(), None, "too low");
        // A syllable is wider than such a key: the Cs alone have theirs.
        assert!(narrow.named(62, NoteNames::Letters, piano));
        assert!(!narrow.named(62, NoteNames::Syllables, piano));
        assert!(narrow.named(60, NoteNames::Syllables, piano));
    }

    #[gpui_kit::test]
    fn the_name_of_a_lit_key_is_larger_in_the_ink_that_reads_on_it(cx: &mut TestAppContext) {
        let named = Guide {
            names: Some(NoteNames::Letters),
            ..Guide::default()
        };
        let piece = (piece([60]), Keyboard::fit(48, 71), -1.);
        let [drawn] = guided(cx, piece, Some(64), (560., 500.), [named]);
        let lit: Vec<&Lettered> = drawn.texts.iter().filter(|t| t.size != NAME_TEXT).collect();
        assert_eq!(lit.len(), 1);
        assert_eq!((lit[0].text.as_ref(), lit[0].size), ("E", NAME_LIT));
        assert_eq!(lit[0].ink, Look::ink_on(hex(theme::HIT)));
    }

    #[test]
    fn the_texts_of_the_guide_read_in_both_shades() {
        for shade in [Shade::Dark, Shade::Light] {
            let look = Look::of(&theme::nocturne(shade));
            let bubble = |of| look.bubble(of);
            for (what, (on, ink)) in [
                ("a bar", (look.ground, look.faint)),
                ("a key", (look.white, look.name)),
                ("the right hand", bubble(Said::Hand(Hand::Right))),
                ("the left hand", bubble(Said::Hand(Hand::Left))),
                ("a wrong key", bubble(Said::Wrong)),
            ] {
                let ratio = contrast(ink, on);
                assert!(ratio >= 4.5, "{shade:?}: {what} is {ratio:.2}");
            }
        }
    }

    #[gpui_kit::test]
    fn the_bars_are_named_over_their_lines(cx: &mut TestAppContext) {
        let names = ["12", ""].map(gpui_kit::SharedString::from);
        let guides = [Arc::default(), Guide::bar_labels(&names)].map(|bars| Guide {
            bars: Some(bars),
            ..Guide::default()
        });
        let piece = (two_hands(), Keyboard::fit(48, 71), 0.);
        let [counted, printed] = guided(cx, piece, None, (560., 500.), guides);
        assert_eq!(counted.says(), ["Bar 1", "Bar 2"]);
        assert_eq!(printed.says(), ["Bar 12"], "the second has no name");
        let layout = roomy();
        for (text, at) in counted.texts.iter().zip([0., 2_000.]) {
            assert_eq!(text.at.x, LABEL_LEFT);
            assert_eq!(text.at.y + text.at.h + 5., layout.row(at, 0.));
        }
    }

    #[test]
    fn a_bar_is_named_until_its_line_is_on_the_keys() {
        let layout = by_7_5_ms(roomy());
        let label = |position| layout.label(1_000., position, 36., &[]);
        assert!(label(0.).is_some());
        assert!(label(1_000.).is_some(), "at its start");
        assert_eq!(label(1_100.), None, "its line has gone by");
        // Whole or not at all, at the top as on the keys.
        assert_eq!(layout.label(3_000., 0., 36., &[]), None);
        assert_eq!(layout.label(0., 0., 200., &[]), None, "too long");
    }

    #[test]
    fn no_bar_is_named_over_a_note() {
        let layout = by_7_5_ms(roomy());
        // The lowest key is under the names, at 10; the one an octave up is not.
        let label = |note: Note, fingered| {
            let low = [layout.low(&note, fingered)];
            layout.label(1_000., 0., 36., &low).is_some()
        };
        assert!(!label(note(47, 1_000., 1_500.), false));
        assert!(label(note(60, 1_000., 1_500.), false));
        // One that ends at the line leaves the room, but for a finger above it.
        assert!(label(note(47, 500., 1_000.), false));
        assert!(label(note(47, 950., 1_000.), false));
        assert!(!label(note(47, 950., 1_000.), true));
        assert!(label(note(47, 1_500., 2_000.), false));
    }

    #[gpui_kit::test]
    fn a_note_at_the_left_hides_the_name_of_its_bar_alone(cx: &mut TestAppContext) {
        let notes = vec![note(47, 2_000., 2_500.)];
        let timeline = Timeline::new(notes, vec![0., 2_000.], 9_000.);
        let guide = Guide {
            bars: Some(Arc::default()),
            ..Guide::default()
        };
        let piece = (timeline, Keyboard::fit(48, 71), 0.);
        let [drawn] = guided(cx, piece, None, (560., 500.), [guide]);
        assert_eq!(drawn.says(), ["Bar 1"]);
    }

    /// Bars as long as `lengths`, in ms: in each, a short note at its start, and one struck in its
    /// middle and held into the bar after it.
    fn bars_of(lengths: &[f64]) -> Timeline {
        let mut starts = vec![0_f64];
        for length in lengths {
            starts.push(starts.last().unwrap() + length);
        }
        let end = starts.pop().unwrap();
        let mut notes = Vec::new();
        for (bar, (&start, length)) in starts.iter().zip(lengths).enumerate() {
            let (key, middle) = (50 + bar as u8, start + length / 2.);
            notes.push(note(key, start, start + length / 4.));
            notes.push(note(key + 1, middle, (middle + length).min(end)));
        }
        Timeline::new(notes, starts, end)
    }

    /// A note of a piece: its place, how long until it is struck and until it is let go, in µs.
    type Heard = (usize, u64, u64);

    fn micros(ms: f64) -> u64 {
        (ms * 1e3).round() as u64
    }

    /// A clock that plays `piece` from `position`, going round `spans`.
    fn clock_at(piece: &Timeline, spans: Spans, position: f64) -> Clock {
        let clock = Clock::with_marks(piece.duration_ms(), &Chords::of(piece).marks(piece));
        clock.set_spans(spans);
        clock.seek_ms(position);
        clock.play();
        clock
    }

    /// The notes `clock` strikes and lets go within `ahead_ms`, moved a few ms at a time; those that
    /// sound at a seam are let go there, as `piano.rs` does.
    fn heard(piece: &Timeline, clock: &Clock, ahead_ms: f64) -> Vec<Heard> {
        let (mut now, mut held, mut heard) = (0, Vec::<(usize, u64)>::new(), Vec::new());
        while now < micros(ahead_ms) {
            let before = clock.snapshot();
            let step = clock.step(&before, 7_000);
            if step.moved_us == 0 {
                break;
            }
            let mut parts = vec![(step.from_us, step.to_us, step.wrapped.is_some())];
            parts.extend(step.wrapped.map(|(from, to)| (from, to, false)));
            for (from, to, seam) in parts {
                for (index, note) in piece.notes().iter().enumerate() {
                    let on = micros(note.on_ms);
                    if (from..to).contains(&on) {
                        held.push((index, now + on - from));
                    }
                }
                held.retain(|&(index, on)| {
                    let off = micros(piece.notes()[index].off_ms);
                    let let_go = seam || off <= to;
                    if let_go {
                        heard.push((index, on, now + off.min(to) - from));
                    }
                    !let_go
                });
                now += to - from;
            }
            assert!(clock.commit(&before, &step));
        }
        heard.retain(|&(_, _, off)| off <= micros(ahead_ms));
        heard.sort_by_key(|&(index, on, _)| (on, index));
        heard
    }

    /// The same of what is drawn over the keys.
    fn coming(piece: &Timeline, spans: Spans, position: f64, ahead_ms: f64) -> Vec<Heard> {
        let (position, stretches) = unrolled(piece, spans, position, (500., ahead_ms));
        let until = position + ahead_ms;
        let mut coming: Vec<Heard> = notes_on(piece, &stretches, position, until)
            .into_iter()
            .filter(|(_, note)| note.on_ms >= position && note.off_ms <= until)
            .map(|(index, note)| {
                let after = |ms: f64| micros(ms - position);
                (index, after(note.on_ms), after(note.off_ms))
            })
            .collect();
        coming.sort_by_key(|&(index, on, _)| (on, index));
        coming
    }

    /// The bars that come from `position` on, the one it is in aside: which, when, and by what jump.
    fn bars_after(
        piece: &Timeline,
        spans: Spans,
        position: f64,
        ahead_ms: f64,
    ) -> Vec<(usize, f64, Option<Seam>)> {
        let (position, stretches) = unrolled(piece, spans, position, (0., ahead_ms));
        bars_on(piece, &stretches, position, position + ahead_ms)
            .into_iter()
            .skip(1)
            .map(|bar| (bar.measure, bar.at, bar.seam))
            .collect()
    }

    #[test]
    fn what_comes_down_is_what_the_clock_plays() {
        let even = bars_of(&[500.; 16]);
        let changing = bars_of(&[1_000., 500., 750., 2_000., 400., 600., 1_200.]);
        let three = Spans::of([(1, 1), (5, 5), (12, 12)]);
        for (what, piece, spans, position) in [
            ("three bars, from the first", &even, three, 500.),
            ("in the middle of one", &even, three, 700.),
            ("in the second", &even, three, 2_620.),
            ("in the last", &even, three, 6_499.),
            ("before the first", &even, three, 0.),
            ("between two", &even, three, 1_600.),
            ("past the last", &even, three, 6_800.),
            ("one passage", &even, Spans::of([(3, 4)]), 1_750.),
            ("up to the last bar", &even, Spans::of([(14, 15)]), 7_100.),
            ("past the last bar", &even, Spans::of([(14, 40)]), 7_100.),
            ("changing tempos", &changing, Spans::of([(1, 3)]), 1_100.),
            ("two tempos", &changing, Spans::of([(1, 2), (4, 4)]), 1_600.),
            ("one short bar", &changing, Spans::of([(4, 4)]), 4_250.),
            ("no repeat", &even, Spans::NONE, 700.),
        ] {
            let coming = coming(piece, spans, position, 9_000.);
            let clock = clock_at(piece, spans, position);
            assert!(coming.len() >= 4, "{what}: {coming:?}");
            assert_eq!(coming, heard(piece, &clock, 9_000.), "{what}");
        }
    }

    #[test]
    fn the_bars_repeated_follow_each_other_and_the_first_comes_again() {
        let piece = bars_of(&[500.; 16]);
        let (on, again) = (Some(Seam::On), Some(Seam::Again));
        let three = Spans::of([(1, 1), (5, 5), (12, 12)]);
        assert_eq!(
            bars_after(&piece, three, 600., 2_000.),
            [
                (5, 1_000., on),
                (12, 1_500., on),
                (1, 2_000., again),
                (5, 2_500., on)
            ]
        );
        // From before them, the piece as it is written up to the end of the first.
        assert_eq!(
            bars_after(&piece, three, 100., 1_400.),
            [(1, 500., None), (5, 1_000., on), (12, 1_500., on)]
        );
        // Alone, a passage starts again at each seam; its own bars are in it.
        assert_eq!(
            bars_after(&piece, Spans::of([(3, 4)]), 1_600., 1_900.),
            [
                (4, 2_000., None),
                (3, 2_500., again),
                (4, 3_000., None),
                (3, 3_500., again)
            ]
        );
        // Past the last, nothing is repeated.
        assert_eq!(
            bars_after(&piece, three, 6_600., 1_000.),
            [(14, 7_000., None), (15, 7_500., None)]
        );
        // Bars of other lengths, each as long as it is.
        let changing = bars_of(&[1_000., 500., 750., 2_000.]);
        assert_eq!(
            bars_after(&changing, Spans::of([(1, 2)]), 1_000., 2_000.),
            [(2, 1_500., None), (1, 2_250., again), (2, 2_750., None)]
        );
    }

    #[test]
    fn a_repeat_stopped_while_it_plays_gives_the_piece_back_as_written() {
        let piece = bars_of(&[500.; 16]);
        let spans = Spans::of([(1, 1), (5, 5)]);
        let clock = clock_at(&piece, spans, 900.);
        clock.advance(&clock.snapshot(), 200_000);
        let position = clock.snapshot().position_us as f64 / 1e3;
        assert_eq!(position, 2_600., "it went on to bar 6");
        let repeated = coming(&piece, spans, position, 3_000.);
        assert_eq!(
            unrolled(&piece, Spans::NONE, position, (500., 3_000.)),
            (position, vec![Stretch::WRITTEN])
        );
        clock.set_spans(Spans::NONE);
        let written = coming(&piece, Spans::NONE, position, 3_000.);
        assert_ne!(written, repeated);
        assert_eq!(written, heard(&piece, &clock, 3_000.));
    }

    /// The window holds the position at the end of a span until the sound goes round: what follows in
    /// the piece never shows meanwhile.
    #[test]
    fn at_the_end_of_a_span_the_next_one_is_there_already() {
        let piece = bars_of(&[500.; 16]);
        let spans = Spans::of([(1, 1), (5, 5), (14, 15)]);
        for (end, start) in [(1_000., 2_500.), (3_000., 7_000.), (8_000., 500.)] {
            let held = unrolled(&piece, spans, end, (500., 3_000.));
            assert_eq!(held.0, start);
            assert_eq!(held, unrolled(&piece, spans, start, (500., 3_000.)));
        }
    }

    #[test]
    fn a_bar_next_to_nothing_long_is_laid_out_a_bounded_number_of_times() {
        let tiny = Timeline::new(vec![], vec![0., 1_000., 1_000.002, 2_000.], 2_000.);
        let (_, line) = unrolled(&tiny, Spans::of([(1, 1)]), 1_000., (1_000., 1e4));
        assert_eq!(line.len(), 2 * STRETCHES_MOST + 1);
        // One of no length is not repeated: the clock leaves it out.
        let none = Timeline::new(vec![], vec![0., 1_000., 1_000., 2_000.], 2_000.);
        let line = unrolled(&none, Spans::of([(1, 1)]), 500., (1_000., 1e4));
        assert_eq!(line, (500., vec![Stretch::WRITTEN]));
    }

    #[gpui_kit::test]
    fn a_note_held_over_a_seam_stops_there_and_a_short_bar_shows_each_time(
        cx: &mut TestAppContext,
    ) {
        // The second bar alone, with a note held into the third.
        let notes = vec![note(60, 1_500., 2_600.), note(64, 2_100., 2_400.)];
        let piece = Timeline::new(notes, vec![0., 1_000., 2_000.], 9_000.);
        let guide = Guide {
            spans: Spans::of([(1, 1)]),
            ..Guide::default()
        };
        let piece = (piece, Keyboard::fit(48, 71), 1_000.);
        let [drawn] = guided(cx, piece, None, (560., 500.), [guide]);
        let layout = roomy();
        let mut wanted: Vec<Rect> = (0..5)
            .map(|pass| 1_500. + f64::from(pass) * 1_000.)
            .map(|on| layout.note(60, on, on + 500., 1_000.).unwrap())
            .collect();
        wanted.reverse();
        assert_eq!(drawn.rects(note_fill(hex(theme::ACCENT))), wanted);
        // Its end is the seam's row, under the line.
        assert_eq!(wanted[4].y, layout.row(2_000., 1_000.));
    }

    #[gpui_kit::test]
    fn a_note_begun_before_the_jump_lights_no_key_after_it(cx: &mut TestAppContext) {
        let notes = vec![note(64, 700., 1_800.), note(60, 1_000., 1_900.)];
        let piece = Timeline::new(notes, vec![0., 1_000., 2_000.], 9_000.);
        let guides = [Spans::NONE, Spans::of([(1, 1)])].map(|spans| Guide {
            beams: true,
            spans,
            ..Guide::default()
        });
        let piece = (piece, Keyboard::fit(48, 71), 1_200.);
        let [written, repeated] = guided(cx, piece, None, (560., 500.), guides);
        let accent = hex(theme::ACCENT);
        for fill in [key_fill(accent), beam_fill(accent)] {
            assert_eq!(written.filled(fill), 2);
            assert_eq!(repeated.filled(fill), 1);
        }
        let (x, w) = roomy().key(60);
        let beam = repeated.rects(beam_fill(accent))[0];
        assert_eq!((beam.x, beam.w), (x, w), "the one struck since");
    }

    #[gpui_kit::test]
    fn a_seam_is_named_after_the_bar_that_follows_and_says_where_it_starts_again(
        cx: &mut TestAppContext,
    ) {
        // The sixth bar starts with a low note, which lies under the names.
        let low = note(47, 5_000., 5_900.);
        let starts = (0..16).map(|bar| f64::from(bar) * 1_000.).collect();
        let piece = Timeline::new(vec![low], starts, 16_000.);
        let spans = Spans::of([(1, 1), (5, 5), (12, 12)]);
        let guides = [None, Some(Arc::default())].map(|bars| Guide {
            bars,
            spans,
            ..Guide::default()
        });
        let piece = (piece, Keyboard::fit(48, 71), 1_000.);
        let [unnamed, named] = guided(cx, piece, None, (560., 500.), guides);
        let said = ["Bar 6", "Bar 13", "Again from bar 2", "Bar 6"];
        assert_eq!(unnamed.says(), said);
        assert_eq!(named.says()[0], "Bar 2", "where the piece stands");
        assert_eq!(named.says()[1..], said);

        let look = Look::of(&theme::nocturne(Shade::Dark));
        let layout = roomy();
        let rows = [2_000., 3_000., 4_000., 5_000.].map(|at| layout.row(at, 1_000.));
        for (text, row) in unnamed.texts.iter().zip(rows) {
            assert_eq!(text.at.x, LABEL_LEFT);
            assert_eq!(text.at.y + text.at.h + 5., row);
            assert_eq!(text.ink, look.text);
        }
        // Under each its plate, on the canvas's ground.
        assert_eq!(unnamed.filled(look.ground.into()), 1 + said.len());
        // A line at each, and a second one where it starts again; none of a bar's own.
        let across = |row: f32, tall| Rect::new(layout.left, row, layout.across(), tall);
        let wanted = [
            across(rows[3] - 2., 2.),
            across(rows[2] - 4., 1.),
            across(rows[2] - 2., 2.),
            across(rows[1] - 2., 2.),
            across(rows[0] - 2., 2.),
        ];
        assert_eq!(unnamed.rects(look.faint.into()), wanted);
        let lines = unnamed.rects(look.line.into());
        assert!(lines.iter().all(|line| line.w == 1.), "{lines:?}");
    }

    #[gpui_kit::test]
    fn the_name_of_a_seam_wins_over_that_of_a_bar_too_near(cx: &mut TestAppContext) {
        // The bar after the seam lasts 11 pixels.
        let piece = Timeline::new(vec![], vec![0., 1_000., 1_150., 2_150.], 4_000.);
        let guide = Guide {
            bars: Some(Arc::default()),
            spans: Spans::of([(1, 2)]),
            ..Guide::default()
        };
        let piece = (piece, Keyboard::fit(48, 71), 1_300.);
        let [drawn] = guided(cx, piece, None, (560., 500.), [guide]);
        assert_eq!(drawn.says(), ["Again from bar 2"; 4]);
    }

    /// How much of the move is `left`, the passage before played to its end.
    fn moving(left: f32) -> Option<passage_change::Look> {
        Some(passage_change::Look { left, from: None })
    }

    #[test]
    fn the_notes_to_come_go_on_from_where_they_were_as_the_piece_reaches_them() {
        let seam = |at| Bar {
            measure: 5,
            at,
            seam: Some(Seam::On),
        };
        let before = Closing::new(moving(0.), &[seam(2_000.)], 1_999.999);
        let after = Closing::new(moving(1.), &[seam(3_000.)], 2_000.);
        for ms in [2_000., 2_400., 3_000., 3_700.] {
            let apart = (before.drawn(ms) - 1_999.999) - (after.drawn(ms) - 2_000.);
            assert!(apart.abs() < 0.01, "{ms}: {apart}");
            assert!((after.moment(after.drawn(ms)) - ms).abs() < 1e-6);
            assert!(before.share(ms - 1_999.999) == SHARE_TO_COME);
            assert_eq!(after.share(ms - 2_000.), SHARE_TO_COME);
        }
        // Each at its key when it is due, however much of the move is left.
        for left in [1., 0.5, 0.] {
            let closing = Closing::new(moving(left), &[seam(3_000.)], 2_000.);
            assert_eq!(closing.drawn(2_000.), 2_000.);
            assert_eq!(closing.drawn(1_800.), 1_800.);
        }
    }

    /// The second bar then the sixth, over and over, a note on the first beat of each; the piece at the
    /// start of the second.
    fn two_passages(bars: u32) -> (Timeline, Keyboard, f64) {
        let notes = vec![note(60, 1_000., 1_400.), note(64, 5_100., 5_400.)];
        let starts = (0..bars).map(|bar| f64::from(bar) * 1_000.).collect();
        let piece = Timeline::new(notes, starts, f64::from(bars) * 1_000.);
        (piece, Keyboard::fit(48, 71), 1_000.)
    }

    fn changing(change: Option<passage_change::Look>) -> Guide {
        Guide {
            spans: Spans::of([(1, 1), (5, 5)]),
            change,
            ..Guide::default()
        }
    }

    #[gpui_kit::test]
    fn the_passage_to_come_is_fainter_and_further_and_closes_up_once_it_is_there(
        cx: &mut TestAppContext,
    ) {
        let guides = [None, moving(0.), moving(1.)].map(changing);
        let [still, before, comes] = guided(cx, two_passages(16), None, (560., 500.), guides);
        let (accent, layout) = (hex(theme::ACCENT), roomy());
        let whole = note_fill(accent);
        let ground = Look::of(&theme::nocturne(Shade::Dark)).ground;
        let faint = note_fill(mix(ground, accent, SHARE_TO_COME));
        // The passage played is as it is, the next one drawn further.
        let last = |rects: Vec<Rect>| *rects.last().expect("a note");
        let played = last(still.rects(whole));
        assert_eq!(before.rects(whole), [played]);
        let far = |ms: f64| 2_000. + ms * (1. + APART_TO_COME);
        let next = layout.note(64, far(100.), far(400.), 1_000.).unwrap();
        assert_eq!(last(before.rects(faint)), next);
        // As it comes all of it is faint, and its first note at its key all the same.
        assert!(comes.rects(whole).is_empty());
        let first = last(comes.rects(faint));
        assert_eq!(first.y + first.h, played.y + played.h);
        assert!(first.y < played.y);
    }

    #[gpui_kit::test]
    fn a_passage_left_for_another_goes_down_and_fades(cx: &mut TestAppContext) {
        let left = |left| passage_change::Look {
            left,
            from: Some((Spans::of([(5, 5)]), 5_000.)),
        };
        let guides = [moving(0.5), Some(left(0.5)), Some(left(0.1))].map(changing);
        let [none, half, late] = guided(cx, two_passages(16), None, (560., 500.), guides);
        let gone = |drawn: &Drawn, left: f32| {
            let ground = Look::of(&theme::nocturne(Shade::Dark)).ground;
            let fill = quiet_fill(ground, hex(theme::ACCENT), aid::FULL);
            drawn.rects(fill.opacity(left))
        };
        assert!(gone(&none, 0.5).is_empty());
        let (half, late) = (gone(&half, 0.5), gone(&late, 0.1));
        assert!(!half.is_empty() && !late.is_empty());
        assert!(late[0].y > half[0].y, "{half:?} {late:?}");
        let area = roomy().area;
        assert!(half.iter().chain(&late).all(|rect| rect.y + rect.h <= area));
    }

    #[gpui_kit::test]
    fn held_at_the_end_of_a_passage_the_next_is_not_in_place_for_a_frame(cx: &mut TestAppContext) {
        let (piece, keyboard, _) = two_passages(16);
        let size = (560., 500.);
        let held = (piece.clone(), keyboard, 2_000.);
        let [held] = guided(cx, held, None, size, [changing(moving(0.))]);
        let comes = (piece, keyboard, 5_000.);
        let [comes] = guided(cx, comes, None, size, [changing(moving(1.))]);
        assert_eq!(held.quads, comes.quads);
    }

    #[test]
    fn no_bar_of_the_passage_to_come_is_drawn_over_the_area() {
        let bar = |at, seam| Bar {
            measure: 0,
            at,
            seam,
        };
        let mut bars = vec![
            bar(1_000., None),
            bar(2_000., Some(Seam::On)),
            bar(3_000., None),
            bar(4_000., None),
        ];
        let closing = Closing::new(moving(0.), &bars, 1_000.);
        closing.place(&mut bars, 3_000.);
        assert_eq!(bars.len(), 3, "the last is drawn past the 3 s shown");
        assert!(bars.iter().all(|bar| bar.at <= 4_000.));
        assert!(bars[2].at > 3_000., "further than it is");
    }

    #[gpui_kit::test]
    fn a_change_costs_no_more_in_a_long_piece(cx: &mut TestAppContext) {
        let look = passage_change::Look {
            left: 0.5,
            from: Some((Spans::of([(5, 5)]), 5_000.)),
        };
        let guide = || [changing(Some(look))];
        let [short] = guided(cx, two_passages(16), None, (560., 500.), guide());
        let [long] = guided(cx, two_passages(800), None, (560., 500.), guide());
        assert_eq!(short.quads.len(), long.quads.len());
    }

    #[test]
    fn a_seam_says_no_number_the_score_does_not_give() {
        let names = ["4", ""].map(gpui_kit::SharedString::from);
        let printed = Guide {
            bars: Some(Guide::bar_labels(&names)),
            ..Guide::default()
        };
        let said = |guide: &Guide, bar, seam| guide.seam(bar, seam).map(|text| text.to_string());
        assert_eq!(said(&printed, 0, Seam::On).as_deref(), Some("Bar 4"));
        let again = said(&printed, 0, Seam::Again);
        assert_eq!(again.as_deref(), Some("Again from bar 4"));
        assert_eq!(said(&printed, 1, Seam::On), None);
        assert_eq!(said(&printed, 1, Seam::Again).as_deref(), Some("Again"));
        let counted = said(&Guide::default(), 1, Seam::On);
        assert_eq!(counted.as_deref(), Some("Bar 2"));
    }

    #[test]
    fn a_finger_is_placed_among_the_notes_of_the_next_passage() {
        // A short note ends the second bar; its key starts the sixth.
        let notes = vec![note(60, 1_940., 2_000.), note(60, 5_000., 5_800.)];
        let starts = (0..8).map(|bar| f64::from(bar) * 1_000.).collect();
        let piece = Timeline::new(notes, starts, 8_000.);
        let layout = by_7_5_ms(roomy());
        let spans = Spans::of([(1, 1), (5, 5)]);
        let finger = |spans, position: f64, index: usize| {
            let (position, line) = unrolled(&piece, spans, position, (400., 3_400.));
            let notes = notes_on(&piece, &line, position - 400., position + 3_400.);
            let own = notes.iter().position(|(of, _)| *of == index).unwrap();
            let near: Vec<&Note> = notes.iter().map(|(_, note)| note).collect();
            layout.finger(own, &near)
        };
        let alone = finger(Spans::NONE, 1_100., 0).unwrap();
        assert!(alone.above, "as written, nothing follows it");
        assert_eq!(finger(spans, 1_100., 0), None);
        // The other's stays where it is as the piece jumps to it.
        let before = finger(spans, 1_100., 1);
        assert!(before.is_some());
        for position in [1_500., 1_990., 2_000., 5_000., 5_300.] {
            assert_eq!(finger(spans, position, 1), before, "at {position}");
        }
    }

    #[test]
    fn a_judgement_stays_on_the_note_struck_not_on_the_same_one_coming_again() {
        let start = Instant::now();
        let of = |grade| {
            let mut flashes = Flashes::default();
            let judgement = Judgement {
                grade,
                key: 60,
                note: Some(0),
                measure: 0,
                pass: 0,
                offset_ms: Some(0.),
                timed: true,
                speed: 1.,
                at_ms: 0.,
            };
            flashes.add(&judgement, start);
            flashes
        };
        let shows = |flashes: &Flashes, due, again, ms| {
            let now = start + Duration::from_millis(ms);
            judged(flashes, 0, due, again, now).is_some()
        };
        let perfect = of(Grade::Perfect);
        // A bar of 600 ms, 450 ms after its first note was struck.
        assert!(shows(&perfect, -450., true, 450));
        assert!(!shows(&perfect, 150., true, 450));
        assert!(shows(&perfect, 150., true, 0), "struck early");
        assert!(!shows(&of(Grade::Missed), 150., true, 0));
        // As written, it comes once.
        assert!(shows(&perfect, 150., false, 450));
        assert!(!shows(&perfect, 1_100., false, 0));
    }

    #[test]
    fn bubbles_are_inside_the_canvas_and_apart_at_every_width() {
        for width in [900., 1_100., 1_900.] {
            for own in [Keyboard::fit(60, 83), Keyboard::fit(21, 108)] {
                let layout = Layout::new(own, width, 300.);
                let keys = || layout.keyboard.keys();
                for (asked, struck) in keys().flat_map(|a| keys().map(move |b| (a, b))) {
                    let before = struck > asked;
                    let (first, side) =
                        layout.bubble(asked, before, (180., 51.), &[], &[]).unwrap();
                    let (second, _) = layout
                        .bubble(struck, !before, (141., 34.), &[first], &[])
                        .unwrap();
                    assert!(side.is_some(), "beside its key");
                    for rect in [first, second] {
                        assert!(rect.x >= 0. && rect.x + rect.w <= width, "{rect:?}");
                        assert!(rect.y >= 0. && rect.y + rect.h < layout.area, "{rect:?}");
                    }
                    let beside = first.x + first.w < second.x || second.x + second.w < first.x;
                    let over = second.y + second.h + BUBBLE_UP <= first.y;
                    assert!(beside || over, "{asked}, {struck} at {width}");
                }
            }
        }
    }

    #[test]
    fn a_bubble_goes_to_the_other_side_at_an_edge_and_over_one_in_its_way() {
        let layout = Layout::new(Keyboard::fit(48, 71), 1_100., 300.);
        let low = *layout.keyboard.keys().start();
        let (rect, side) = layout.bubble(low, true, (180., 51.), &[], &[]).unwrap();
        assert_eq!(side, Some(false));
        let (x, w) = layout.key(low);
        assert_eq!(rect.x, x + w + 9.);
        // Two that say something of keys side by side, on the same side.
        let (near, _) = layout.bubble(60, false, (180., 51.), &[], &[]).unwrap();
        assert_eq!(near.y + near.h + BUBBLE_UP, layout.area);
        let (over, side) = layout.bubble(62, false, (141., 34.), &[near], &[]).unwrap();
        assert_eq!(side, Some(false));
        assert_eq!(over.y + over.h + BUBBLE_UP, near.y);
        // No room over it: nothing rather than half of it.
        let flat = Layout::new(Keyboard::fit(48, 71), 1_100., 80.);
        assert_eq!(flat.bubble(60, false, (180., 51.), &[], &[]), None);
    }

    /// "D is here" of the right hand beside `key`, said until the piece is at `until`.
    fn said_of(key: u8, before: bool, until: f64) -> Guide {
        let of = Said::Hand(Hand::Right);
        Guide {
            bubbles: Arc::from([Bubble {
                key,
                title: "Right hand, lower".into(),
                line: None,
                of,
                before,
            }]),
            said_ms: Some((0., until)),
            ..Guide::default()
        }
    }

    /// The only bubble drawn of the right hand.
    fn bubble_in(drawn: &Drawn) -> Rect {
        let look = Look::of(&theme::nocturne(Shade::Dark));
        let (fill, _) = look.bubble(Said::Hand(Hand::Right));
        let found = drawn.rects(fill.into());
        assert_eq!(found.len(), 1, "{found:?}");
        found[0]
    }

    #[gpui_kit::test]
    fn a_bubble_is_as_large_as_its_words_in_a_window_of_any_size(cx: &mut TestAppContext) {
        for size in [(1_100., 250.), (1_100., 500.), (1_920., 900.)] {
            let piece = (piece([72]), Keyboard::fit(48, 71), -1.);
            let [drawn] = guided(cx, piece, None, size, [said_of(60, false, 0.)]);
            let (rect, text) = (bubble_in(&drawn), drawn.texts[0].at);
            assert!(rect.h <= 28., "{} high in {size:?}", rect.h);
            assert!(rect.w <= text.w + 21., "{} wide in {size:?}", rect.w);
            assert!(text.x > rect.x && text.x + text.w < rect.x + rect.w);
        }
    }

    #[gpui_kit::test]
    fn a_bubble_hides_no_note_to_be_played_and_stays_where_it_is(cx: &mut TestAppContext) {
        // Asked at 1 s: the notes beside it at the left come before, those at its right just after.
        let left = || [50, 52, 53, 55, 57].map(|key| note(key, 600., 900.));
        let right = || [62, 64, 65, 67, 69].map(|key| note(key, 1_100., 1_400.));
        let asked = note(60, 1_000., 1_500.);
        let cases = [
            ("at its left", left().to_vec(), true),
            ("at its right", right().to_vec(), false),
            ("on both sides", [left(), right()].concat(), true),
        ];
        for (what, notes, before) in cases {
            let notes = || notes.iter().copied().chain([asked]).collect();
            let mut places = Vec::new();
            for position in [0., 400., 700., 1_000.] {
                let piece = Timeline::new(notes(), vec![0.], 9_000.);
                let piece = (piece, Keyboard::fit(48, 71), position);
                let said = said_of(60, before, 1_000.);
                let [drawn] = guided(cx, piece, None, (1_100., 500.), [said]);
                let rect = bubble_in(&drawn);
                let notes = drawn.rects(note_fill(hex(theme::ACCENT)));
                assert!(!notes.is_empty());
                for note in notes {
                    assert!(
                        !note.touches(&rect),
                        "{what}, {position}: {note:?}, {rect:?}"
                    );
                }
                places.push(rect);
            }
            let still = places.iter().all(|place| *place == places[0]);
            assert!(still, "{what}: {places:?}");
        }
    }

    #[gpui_kit::test]
    fn a_wrong_key_is_said_near_the_keys_whatever_falls_over_them(cx: &mut TestAppContext) {
        // D4 asked beside a chord, E4 struck, and a melody that comes down over the bubbles.
        let bar = |from: f64| [55, 59, 60].map(|key| note(key, from, from + 1_900.));
        let melody = [(62, 3_500.), (67, 4_500.), (71, 5_000.), (72, 5_500.)];
        let melody = melody.map(|(key, on_ms)| note(key, on_ms, on_ms + 450.));
        let notes = [&bar(2_000.)[..], &bar(4_000.), &melody].concat();
        let bubble = |key, title: &'static str, of, before| Bubble {
            key,
            title: title.into(),
            line: (of != Said::Wrong).then(|| "Right hand, lower".into()),
            of,
            before,
        };
        let said = Guide {
            bubbles: Arc::from([
                bubble(62, "D is here", Said::Hand(Hand::Right), true),
                bubble(64, "You pressed E", Said::Wrong, false),
            ]),
            said_ms: Some((3_000., 3_500.)),
            ..Guide::default()
        };
        for size in [(1_920., 571.), (1_100., 317.)] {
            let piece = Timeline::new(notes.clone(), vec![0., 2_000., 4_000.], 9_000.);
            let own = Keyboard::fit(48, 83);
            let guides = [said.clone()];
            let [drawn] = guided(cx, (piece, own, 3_500.), None, size, guides);
            let look = Look::of(&theme::nocturne(Shade::Dark));
            let (wrong, _) = look.bubble(Said::Wrong);
            let (rects, asked) = (drawn.rects(wrong.into()), bubble_in(&drawn));
            let [rect] = rects[..] else {
                panic!("{rects:?}");
            };
            let up = Layout::new(own, size.0, size.1).area - rect.y - rect.h;
            assert!(up <= 80., "{up} over the keys in {size:?}");
            assert!(!rect.touches(&asked));
            for note in drawn.rects(note_fill(hex(theme::ACCENT))) {
                assert!(!note.touches(&rect), "{note:?}, {rect:?}");
            }
        }
    }

    #[gpui_kit::test]
    fn a_bubble_is_whole_at_both_edges_of_the_window(cx: &mut TestAppContext) {
        for (wide, tall) in [(1_100., 250.), (1_100., 500.), (1_920., 900.)] {
            let own = Keyboard::fit(48, 71);
            let shown = Layout::new(own, wide, tall).keyboard.keys();
            for (key, before) in [(*shown.start(), true), (*shown.end(), false)] {
                let piece = (piece([60]), own, -1.);
                let [drawn] = guided(cx, piece, None, (wide, tall), [said_of(key, before, 0.)]);
                let (rect, text) = (bubble_in(&drawn), drawn.texts[0].at);
                let whole = rect.x >= 0. && rect.x + rect.w <= wide && rect.y >= 0.;
                assert!(whole, "{key} in {wide}: {rect:?}");
                assert!(text.x > rect.x && text.x + text.w < rect.x + rect.w);
                // Over the keys, not on them.
                assert!(rect.y + rect.h <= Layout::new(own, wide, tall).area);
            }
        }
    }

    #[gpui_kit::test]
    fn no_bubble_is_under_the_name_of_a_passage(cx: &mut TestAppContext) {
        // Low enough for a bubble over another to be at the top, where the name is.
        let (wide, tall) = (1_100., 120.);
        let bubble = |key, before| Bubble {
            key,
            title: "Right hand, lower".into(),
            line: Some("right ring finger (4)".into()),
            of: Said::Hand(Hand::Right),
            before,
        };
        let said = |passage| Guide {
            bubbles: Arc::from([bubble(60, false), bubble(62, false)]),
            passage,
            ..Guide::default()
        };
        let own = Keyboard::fit(48, 71);
        let piece = (piece([48]), own, -1.);
        let guides = [said(true), said(false)];
        let [named, plain] = guided(cx, piece, None, (wide, tall), guides);
        let name = Rect::new(
            (wide - PASSAGE_ROOM.0) / 2.,
            0.,
            PASSAGE_ROOM.0,
            PASSAGE_ROOM.1,
        );
        let look = Look::of(&theme::nocturne(Shade::Dark));
        let (fill, _) = look.bubble(Said::Hand(Hand::Right));
        assert!(!plain.rects(fill.into()).is_empty(), "once it is gone");
        for rect in named.rects(fill.into()) {
            assert!(!rect.touches(&name), "{rect:?}");
        }
    }

    #[gpui_kit::test]
    fn what_is_said_of_a_key_is_written_in_its_bubble(cx: &mut TestAppContext) {
        let bubble = |key, title: &'static str, line: Option<&'static str>, of, before| Bubble {
            key,
            title: title.into(),
            line: line.map(Into::into),
            of,
            before,
        };
        let right = Said::Hand(Hand::Right);
        let said = Guide {
            bubbles: Arc::from([
                bubble(65, "F is here", Some("right ring finger (4)"), right, true),
                bubble(69, "You pressed A", None, Said::Wrong, false),
                bubble(10, "Out of the keys", None, Said::Wrong, false),
            ]),
            ..Guide::default()
        };
        let piece = (piece([60]), Keyboard::fit(48, 71), -1.);
        let [plain, drawn] = guided(cx, piece, None, (1_100., 300.), [Guide::default(), said]);
        let texts = ["F is here", "right ring finger (4)", "You pressed A"];
        assert_eq!(drawn.says(), texts);
        assert_eq!(drawn.quads.len(), plain.quads.len() + 2);
        let look = Look::of(&theme::nocturne(Shade::Dark));
        let of = [(right, &drawn.texts[..2]), (Said::Wrong, &drawn.texts[2..])];
        for (said, texts) in of {
            let (fill, ink) = look.bubble(said);
            let quad = drawn.quads.iter().rfind(|quad| quad.1 == fill.into());
            let quad = quad.expect("the bubble is filled").0;
            for text in texts {
                assert_eq!(text.ink, ink);
                assert!(quad.origin.x.0 / drawn.scale < text.at.x);
                assert!(text.at.x + text.at.w < quad.right().0 / drawn.scale);
            }
        }
    }

    /// How far apart two colours are, 0 to about 1.7.
    fn far(a: Hsla, b: Hsla) -> f32 {
        let (a, b) = (a.to_rgb(), b.to_rgb());
        let square = |x: f32| x * x;
        (square(a.r - b.r) + square(a.g - b.g) + square(a.b - b.b)).sqrt()
    }

    #[test]
    fn the_keys_of_the_quiet_hand_are_quieter_than_the_wanted_ones_in_both_shades() {
        for shade in [Shade::Dark, Shade::Light] {
            let look = Look::of(&theme::nocturne(shade));
            for (black, rest) in [(false, look.white), (true, look.black)] {
                for (wanted, quiet) in [(Hand::Right, Hand::Left), (Hand::Left, Hand::Right)] {
                    let full = far(Look::hand(wanted, black), rest);
                    let faint = far(look.quiet_key(quiet, black), rest);
                    let what = format!("{shade:?}, {quiet:?}, black {black}: {faint} by {full}");
                    assert!(faint < full * 0.7, "{what}");
                    assert!(faint > 0.1, "it is not gone: {what}");
                }
            }
        }
    }

    #[gpui_kit::test]
    fn only_the_hand_he_does_not_play_has_quiet_keys(cx: &mut TestAppContext) {
        let quiet = |quiet| Guide {
            quiet,
            ..Guide::default()
        };
        let piece = (two_hands(), Keyboard::fit(48, 71), 500.);
        let guides = [quiet(Some(Hand::Left)), quiet(None)];
        let [right, both] = guided(cx, piece, None, (560., 500.), guides);
        let look = Look::of(&theme::nocturne(Shade::Dark));
        let keys = |drawn: &Drawn, hand: Hand| {
            let whole = drawn.filled(key_fill(Look::hand(hand, false)));
            (whole, drawn.filled(key_fill(look.quiet_key(hand, false))))
        };
        assert_eq!(keys(&right, Hand::Left), (0, 1), "quiet, and not gone");
        assert_eq!(keys(&right, Hand::Right), (1, 0));
        // He plays both: nothing is quiet, neither key nor note.
        for hand in [Hand::Right, Hand::Left] {
            assert_eq!(keys(&both, hand), (1, 0), "{hand:?}");
            assert_eq!(both.filled(note_fill(Look::hand(hand, false))), 1);
        }
    }

    #[gpui_kit::test]
    fn a_key_both_hands_hold_is_the_player_s(cx: &mut TestAppContext) {
        for quiet in [Hand::Right, Hand::Left] {
            let hands = [Hand::Right, Hand::Left].map(|hand| Note {
                hand,
                ..note(60, 0., 900.)
            });
            let piece = Timeline::new(hands.to_vec(), vec![0.], 9_000.);
            let guide = Guide {
                quiet: Some(quiet),
                ..Guide::default()
            };
            let piece = (piece, Keyboard::fit(48, 71), 500.);
            let [drawn] = guided(cx, piece, None, (560., 500.), [guide]);
            let his = match quiet {
                Hand::Right => Hand::Left,
                Hand::Left => Hand::Right,
            };
            assert_eq!(drawn.filled(key_fill(Look::hand(his, false))), 1);
        }
    }

    #[gpui_kit::test]
    fn a_silent_hand_lights_none_of_its_keys(cx: &mut TestAppContext) {
        let quiet = |silent| Guide {
            quiet: Some(Hand::Left),
            silent,
            ..Guide::default()
        };
        let piece = (two_hands(), Keyboard::fit(48, 71), 500.);
        let guides = [quiet(false), quiet(true)];
        let [heard, silent] = guided(cx, piece, None, (560., 500.), guides);
        let lit = |drawn: &Drawn| {
            [theme::ACCENT, theme::SECOND].map(|color| drawn.filled(key_fill(hex(color))) > 0)
        };
        let quiet = key_fill(Look::of(&theme::nocturne(Shade::Dark)).quiet_key(Hand::Left, false));
        assert_eq!((lit(&heard)[0], heard.filled(quiet)), (true, 1));
        assert_eq!(lit(&silent), [true, false]);
        assert_eq!(silent.filled(quiet), 0);
    }

    #[gpui_kit::test]
    fn a_light_is_over_each_key_that_sounds_but_the_quiet_hand_s(cx: &mut TestAppContext) {
        let beams = |quiet| Guide {
            beams: true,
            quiet,
            ..Guide::default()
        };
        let piece = (two_hands(), Keyboard::fit(48, 71), 500.);
        let guides = [Guide::default(), beams(None), beams(Some(Hand::Left))];
        let [none, both, right] = guided(cx, piece, None, (560., 500.), guides);
        let lights = |drawn: &Drawn| {
            [theme::ACCENT, theme::SECOND].map(|color| drawn.filled(beam_fill(hex(color))))
        };
        assert_eq!(lights(&none), [0, 0]);
        assert_eq!(lights(&both), [1, 1]);
        assert_eq!(lights(&right), [1, 0]);
        // As wide as its key, down to it.
        let fill = beam_fill(hex(theme::ACCENT));
        let light = both.quads.iter().find(|quad| quad.1 == fill).unwrap().0;
        let (layout, scale) = (roomy(), both.scale);
        let (from, to) = (light.origin.x.0 / scale, light.right().0 / scale);
        let (x, w) = layout.key(64);
        assert_eq!((from, to), (x, x + w));
        assert_eq!(light.bottom().0 / scale, layout.area);
    }

    /// What is painted of `piece` at `position` for each of `strengths`, in the window of [`roomy`];
    /// `judged`: its first note struck there, perfect.
    fn at_strengths<const N: usize>(
        cx: &mut TestAppContext,
        piece: Timeline,
        position: f64,
        judged: bool,
        strengths: [f32; N],
    ) -> [Vec<(Bounds<ScaledPixels>, Background)>; N] {
        frames(cx, piece, position, judged, strengths).map(|frame| frame.0)
    }

    /// The same, with the fingers written.
    fn frames<const N: usize>(
        cx: &mut TestAppContext,
        piece: Timeline,
        position: f64,
        judged: bool,
        strengths: [f32; N],
    ) -> [Frame; N] {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let (lights, mut flashes, now) = (Lights::default(), Flashes::default(), Instant::now());
        if judged {
            let key = piece.notes()[0].key;
            lights.press_at(key, now);
            let judgement = Judgement {
                grade: Grade::Perfect,
                key,
                note: Some(0),
                measure: 0,
                pass: 0,
                offset_ms: Some(0.),
                timed: true,
                speed: 1.,
                at_ms: position,
            };
            flashes.add(&judgement, now);
        }
        let (view, cx) = cx.add_window_view(|_, _| Weaker {
            piece: Arc::new(piece),
            position,
            strength: 1.,
            lights,
            flashes,
            now,
        });
        cx.simulate_resize(size(px(560.), px(500.)));
        strengths.map(|strength| {
            view.update(cx, |view, cx| {
                view.strength = strength;
                cx.notify();
            });
            cx.run_until_parked();
            (painted(cx), written())
        })
    }

    #[gpui_kit::test]
    fn weaker_notes_are_fainter_and_come_later_never_shorter(cx: &mut TestAppContext) {
        let (near, far) = (note(60, 500., 1_700.), note(64, 2_500., 2_900.));
        let piece = Timeline::new(vec![near, far], vec![0.], 4_000.);
        let [whole, weak] = at_strengths(cx, piece, 0., false, [1., 0.6]);
        // The note three seconds ahead is still to come; everything else is where it was.
        assert_eq!(whole.len() - weak.len(), 1);
        let mut places = whole.iter().map(|quad| quad.0);
        assert!(weak.iter().all(|quad| places.any(|place| place == quad.0)));
        // The one near the keys is as long as before, in less of its colour.
        let ground = Look::of(&theme::nocturne(Shade::Dark)).ground;
        let body = |quads: &[(Bounds<ScaledPixels>, Background)], color| {
            let fill = note_fill(color);
            quads.iter().find(|quad| quad.1 == fill).map(|quad| quad.0)
        };
        let accent = hex(theme::ACCENT);
        assert_eq!(body(&weak, accent), None);
        let faint = body(&weak, mix(ground, accent, 0.6));
        assert!(faint.is_some());
        assert_eq!(faint, body(&whole, accent));
    }

    /// A black key's note over a white one's and over a measure's line: seen through as it comes
    /// in, it hides them once it is there.
    #[gpui_kit::test]
    fn a_note_coming_in_hides_neither_the_line_nor_the_note_behind_it(cx: &mut TestAppContext) {
        let (behind, over) = (note(60, 300., 2_300.), note(61, 1_700., 2_600.));
        let layout = roomy();
        let place = |note: &Note| layout.note(note.key, note.on_ms, note.off_ms, 0.).unwrap();
        let (under, rect) = (place(&behind), place(&over));
        assert!(under.x + under.w > rect.x && under.x + under.w < rect.x + rect.w);
        assert!((rect.y..rect.y + rect.h).contains(&layout.row(2_000., 0.)));
        let piece = Timeline::new(vec![behind, over], vec![0., 2_000.], 4_000.);
        let ground = Look::of(&theme::nocturne(Shade::Dark)).ground;
        let due = 1_700.;
        // Weaker, it is still coming at this moment; a little less so, it is there.
        for (strength, there) in [(0.6, false), (0.8, true)] {
            let [quads] = at_strengths(cx, piece.clone(), 0., false, [strength]);
            let shows = aid::shows(strength, due, LOOKAHEAD_MS);
            assert_eq!(shows.cover >= 1., there);
            assert!(shows.cover > 0.);
            // One shape, so nothing of it is seen twice where it is seen through.
            let color = mix(ground, Look::hand(Hand::Right, true), strength);
            let fill = note_fill(color).opacity(shows.cover);
            let drawn = quads.iter().filter(|quad| quad.1 == fill);
            assert_eq!(drawn.count(), 1, "at {strength}");
        }
    }

    #[gpui_kit::test]
    fn without_its_notes_the_keyboard_its_lit_keys_and_the_judgements_stay(
        cx: &mut TestAppContext,
    ) {
        // The first sounds, struck and judged; the piece plays the second.
        let notes = vec![note(64, 400., 1_400.), note(60, 500., 1_700.)];
        let count = notes.len();
        let piece = Timeline::new(notes, vec![0.], 4_000.);
        let [whole, gone] = at_strengths(cx, piece, 500., true, [1., 0.]);
        // One for one, in any order: a window sorts its quads by what they lie over.
        let mut left = whole;
        for quad in &gone {
            let same = left.iter().position(|other| other == quad);
            left.swap_remove(
                same.unwrap_or_else(|| panic!("{quad:?} is not there with the notes")),
            );
        }
        assert_eq!(left.len(), count, "only the notes are gone");
        // The key the piece plays is still in its hand's colour.
        let played = key_fill(hex(theme::ACCENT));
        assert!(gone.iter().any(|quad| quad.1 == played));
    }

    #[gpui_kit::test]
    fn a_weaker_note_is_whole_as_it_is_judged(cx: &mut TestAppContext) {
        let piece = Timeline::new(vec![note(60, 500., 1_700.)], vec![0.], 4_000.);
        let [whole, weak] = at_strengths(cx, piece, 500., true, [1., 0.3]);
        assert!(weak == whole);
    }

    #[gpui_kit::test]
    fn the_fingers_fade_with_their_notes(cx: &mut TestAppContext) {
        let folder = tempfile::tempdir().unwrap();
        let engraver = crate::engraver::Engraver::start(Some(folder.path().join("gamme")));
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/five-fingers.musicxml");
        let engraved = engraver.engrave(&file).unwrap();
        let piece = Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)
            .unwrap()
            .with_fingers(&engraved.fingers);
        let [whole, weak, gone] = frames(cx, piece, 0., false, [1., 0.6, 0.]).map(|frame| frame.1);
        let ground = Look::of(&theme::nocturne(Shade::Dark)).ground;
        let inks = |strength: f32| {
            [Hand::Right, Hand::Left].map(|hand| {
                let color = mix(ground, Look::hand(hand, false), strength);
                mix(color, Look::ink_on(color), strength)
            })
        };
        let wrote = |fingers: &[Written], inks: &[_]| fingers.iter().any(|w| inks.contains(&w.ink));
        let own = [Hand::Right, Hand::Left].map(|hand| Look::ink_on(Look::hand(hand, false)));
        assert!(wrote(&whole, &own));
        assert!(!wrote(&weak, &own) && wrote(&weak, &inks(0.6)));
        assert!(gone.is_empty());
    }

    /// Two keys struck and judged, seen at a moment of its own.
    struct Struck {
        lights: Lights,
        flashes: Flashes,
        now: Instant,
    }

    impl Render for Struck {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let p = palette(cx);
            div().size_full().child(falling(
                Arc::new(Timeline::new(Vec::new(), vec![0.], 2_000.)),
                Keyboard::fit(48, 71),
                0.,
                self.lights.clone(),
                self.flashes.clone(),
                self.now,
                &p,
            ))
        }
    }

    #[gpui_kit::test]
    fn the_effects_are_drawn_once_chosen_and_leave_nothing_behind(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            gpui_design_system::init(Identity::new("Gamme").themes([nocturne]), cx);
        });
        let lights = Lights::default();
        let start = Instant::now();
        let mut flashes = Flashes::default();
        for (grade, key) in [(Grade::Perfect, 60), (Grade::Wrong, 66)] {
            lights.press_at(key, start);
            let judgement = Judgement {
                grade,
                key,
                note: None,
                measure: 0,
                pass: 0,
                offset_ms: None,
                timed: true,
                speed: 1.,
                at_ms: 0.,
            };
            flashes.add(&judgement, start);
        }
        let (view, cx) = cx.add_window_view(|_, _| Struck {
            lights,
            flashes,
            now: start,
        });
        cx.simulate_resize(size(px(580.), px(400.)));
        let at = |cx: &mut VisualTestContext, effects: Option<Effects>, ms: u64| {
            if let Some(effects) = effects {
                cx.update(|_, cx| cx.set_global(effects));
            }
            view.update(cx, |view, cx| {
                view.now = start + Duration::from_millis(ms);
                cx.notify();
            });
            cx.run_until_parked();
            painted(cx)
        };
        let over = FLASH.as_millis() as u64;
        // Not known yet, then off: the same quads, at the start and once all is over.
        let moments = [0, 50, 100, 200, over];
        let plain = moments.map(|ms| at(cx, None, ms));
        let off = Some(Effects::new(Strength::Off));
        assert!(moments.map(|ms| at(cx, off, ms)) == plain);
        for strength in [Strength::Light, Strength::Medium, Strength::Strong] {
            let on = Some(Effects::new(strength));
            let drawn = moments.map(|ms| at(cx, on, ms));
            assert!(drawn[1].len() > plain[1].len(), "{strength:?}");
            assert!(drawn[4] == plain[4], "{strength:?}: nothing is left");
        }
        assert!(
            moments.map(|ms| at(cx, off, ms)) == plain,
            "switched off again"
        );
    }

    #[gpui_kit::test]
    fn the_keys_and_the_notes_stay_when_the_shade_changes_on_a_piece_paused(
        cx: &mut TestAppContext,
    ) {
        cx.update(|cx| {
            let nocturne = Theme::new(theme::ID, "Gamme", theme::nocturne);
            let identity = Identity::new("Gamme").themes([nocturne]);
            gpui_design_system::init(identity, cx);
        });
        let note = |key, hand| Note {
            key,
            velocity: 80,
            on_ms: 500.,
            off_ms: 1_500.,
            hand,
            part: 0,
            measure: 0,
            element: None,
        };
        let notes = vec![note(50, Hand::Left), note(64, Hand::Right)];
        let piece = Arc::new(Timeline::new(notes, vec![0.], 2_000.));
        let (_, cx) = cx.add_window_view(|_, _| Paused(piece));
        cx.simulate_resize(size(px(580.), px(400.)));
        cx.run_until_parked();

        // The ground is the palette's, the black keys follow it; the white keys and the notes keep
        // their colours in both shades.
        let ground = |shade| theme::nocturne(shade).card;
        let kept = [
            Look::at_rest(),
            note_fill(hex(theme::ACCENT)),
            note_fill(hex(theme::SECOND)),
        ];
        let of = |quads: &[(Bounds<ScaledPixels>, Background)], fill: Background| {
            quads.iter().filter(|(_, f)| *f == fill).count()
        };
        let count = |quads: &[_]| kept.map(|fill| of(quads, fill));
        let black = |shade| lit_from_above(Look::of(&theme::nocturne(shade)).black, 0.06);
        let dark = painted(cx);
        assert_eq!(dark[0].1, ground(Shade::Dark).into());
        // Two octaves at rest and a white key on each side, 16 with 10 black ones; a note in each
        // hand.
        assert_eq!(count(&dark), [16, 1, 1]);
        assert_eq!(of(&dark, black(Shade::Dark)), 10);
        cx.update(|_, cx| {
            let light = Appearance {
                source: Source::Theme(theme::ID.into()),
                shade: Shade::Light,
            };
            appear(light, cx);
        });
        // At every frame of the kit's cross-fade, and once it is over.
        for frame in 0..60 {
            cx.executor().advance_clock(Duration::from_millis(16));
            cx.run_until_parked();
            let quads = painted(cx);
            assert_eq!(count(&quads), count(&dark), "frame {frame}");
            assert!(
                quads.iter().map(|q| q.0).eq(dark.iter().map(|q| q.0)),
                "frame {frame}: everything stays where it was"
            );
        }
        let light = painted(cx);
        assert_eq!(light[0].1, ground(Shade::Light).into(), "it was repainted");
        assert_eq!(of(&light, black(Shade::Light)), 10);
    }
}
