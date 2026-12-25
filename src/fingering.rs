//! Which finger plays each note, and where the hand sits (design §4.3), pure: the score's own
//! fingers as they are, and for the notes it leaves without one, a suggestion.
//!
//! - **The cheapest way through the piece**: each hand is taken alone, one moment (the notes struck
//!   together) after the other. A way of playing a moment is a finger for each of its keys and a place
//!   of the hand; it has a price, and so does going from one moment to the next. The fingers are those
//!   of the way through the whole piece that costs least (a Viterbi search: the time grows with the
//!   notes, no faster).
//! - **The prices** of two fingers on two keys are those of Parncutt et al. (*An Ergonomic Model of
//!   Keyboard Fingering for Melodic Fragments*, 1997): how far each pair reaches with ease, and at
//!   all. On top of them, the hand has a **place**: at rest, its fingers lie on five neighbouring
//!   white keys. A finger that leaves its key costs, and so does moving the hand, which is why it stays
//!   while it can and moves whole when it must. How much each weighs ([`price`]) was tuned on a part of
//!   Gamme's own pieces, and measured on the others.
//! - **The left hand is the right one in a mirror**: everything is worked out from the thumb outwards.
//! - **The tempo changes nothing**: a rest, and a key held over the next, are told by their share of the
//!   notes beside them, not by their milliseconds. Only what is quick at any tempo is told by these: the
//!   notes of a chord a hair apart, grace notes, rolled chords.
//! - **A key still held** keeps its finger while the others play, as far as the hand can: a key it
//!   cannot hold while it strikes the next ones, or with the finger written on them, is let go.
//! - **Nothing rather than something wrong**: more keys than fingers, a chord no hand reaches, the
//!   notes beside written fingers that are in no order of a hand, or a hand with more than
//!   [`MOST_NOTES`] notes have no suggestion. The rest of the piece has its own.
//!
//! The same notes always give the same fingers: nothing here depends on anything else.

use crate::timeline::{Hand, Note, Timeline};

/// The most notes of one hand that are worked out: more than ten times the busiest hand of Gamme's
/// pieces.
const MOST_NOTES: usize = 20_000;

/// Notes this near, in ms, are struck together. In ms at any tempo, as are the grace notes and the
/// rolled chords of an engraved piece (some 29 ms from one note to the next), which are not.
pub const TOGETHER_MS: f64 = 15.;

/// A key let go no later than this share of the time to the next strike is not held over it: players
/// overlap the notes of a line.
const OVERLAP: f64 = 0.15;

/// What is shorter than this, in ms, is no key held and no rest, and a note no longer is a grace note.
/// It starts before the end of the note it follows, by as much at any tempo; and an engraved piece lets
/// every note go a little early.
const QUICK_MS: f64 = 40.;

/// The silence before a note from which the hand rests ([`rests`]): as a share of the time since the
/// strike before, or of the note when it is shorter, down to [`REST_AT_LEAST`] of that time. A quarter
/// rest after a dotted half is one, before a note of any length, and the third of a beat in a triplet.
const REST: f64 = 0.24;
const REST_AT_LEAST: f64 = 0.2;

/// How many times longer than the silences beside it a rest is, or the two around a lone note than those
/// beside them: a line of detached notes has none.
const STANDS_OUT: f64 = 1.5;

/// How many times longer than the steps beside them the two around a lone note are, from a strike to the
/// next: rests come on top of the notes, two detached notes in a line take nothing from its beat.
const SPACED_OUT: f64 = 1.2;

/// The widest a chord may be, in white keys from its first to its last: a tenth, and a black key more.
const WIDEST: f64 = 9.5;

/// The widest a hand still holds keys while it strikes others: a ninth.
const WIDEST_HELD: f64 = 8.;

/// How wide, in half steps, a chord moved whole keeps its fingers: a fifth. Thirds in a row take turns.
const WIDE_SHAPE: i32 = 7;

/// How far from its rest a finger may play, in white keys.
const REACH: f64 = 3.;

/// What each thing costs, one against the other: only their ratios count.
mod price {
    /// Each half step two fingers are apart beyond what they do relaxed, closer than it when they do
    /// not cross the thumb and when they do, and beyond what is comfortable.
    pub const STRETCHED: f64 = 1.;
    pub const CRAMPED: f64 = 5.;
    pub const THUMB_CRAMPED: f64 = 1.;
    pub const UNCOMFORTABLE: f64 = 3.5;
    /// Two fingers as far apart as they cannot be: in a line, where the hand may jump, and at once.
    pub const TOO_FAR: f64 = 10.;
    pub const TOO_FAR_AT_ONCE: f64 = 30.;
    /// One finger on two keys in a row, and another finger on a key struck again.
    pub const SAME_FINGER: f64 = 7.5;
    pub const OTHER_FINGER: f64 = 1.;
    /// The third and the fourth finger in a row.
    pub const THREE_FOUR: f64 = 1.;
    /// Two black keys side by side, one after the other, by the thumb and another finger or by one
    /// finger: two of the other four lie on them.
    pub const SIDE_BY_SIDE: f64 = 3.;
    /// The thumb passed under a finger, or a finger over it, from a black key to another.
    pub const CROSSED_ON_BLACK: f64 = 3.;
    /// What two fingers cost: in a line, from a chord to the next, and in one chord.
    pub const IN_LINE: f64 = 0.8;
    pub const FROM_CHORD: f64 = 0.05;
    pub const IN_CHORD: f64 = 5.5;
    /// The weak fingers; the little one is at ease in a chord.
    pub const FOURTH: f64 = 0.45;
    pub const FIFTH: f64 = 0.9;
    pub const FIFTH_IN_CHORD: f64 = 0.35;
    /// The short fingers on a black key, and how much of it is left in a chord.
    pub const THUMB_ON_BLACK: f64 = 2.2;
    pub const FIFTH_ON_BLACK: f64 = 0.2;
    pub const BLACK_IN_CHORD: f64 = 0.35;
    /// Each white key a finger plays away from its rest, how many times more in a chord, and what
    /// comes on top far away.
    pub const AWAY: f64 = 1.7;
    pub const AWAY_IN_CHORD: f64 = 3.25;
    pub const FAR_AWAY: f64 = 10.;
    /// Moving the hand, and each white key it moves by, up to an octave.
    pub const MOVE: f64 = 2.15;
    pub const MOVE_KEY: f64 = 0.5;
    /// What is left of moving the hand after a rest, when how the fingers follow each other costs
    /// nothing.
    pub const MOVE_AFTER_REST: f64 = 0.1;
    /// Other fingers on a chord than on the one before it, of the same shape, over a rest too.
    pub const SAME_SHAPE: f64 = 1.;
    /// A key held that changes finger.
    pub const HELD_CHANGED: f64 = 20.;
}

/// For two fingers (thumb 0), how far the second may be above the first, in half steps: the least it
/// can, is comfortable with and does relaxed, then the most, from relaxed to possible (Parncutt et
/// al., 1997).
const fn span(low: usize, high: usize) -> [i32; 6] {
    match (low, high) {
        (0, 1) => [-5, -3, 1, 5, 8, 10],
        (0, 2) => [-4, -2, 3, 7, 10, 12],
        (0, 3) => [-3, -1, 5, 9, 12, 14],
        (0, _) => [-1, 1, 7, 10, 13, 15],
        (1, 2) => [1, 1, 1, 2, 3, 5],
        (1, 3) => [1, 1, 3, 4, 5, 7],
        (1, _) => [2, 2, 5, 6, 8, 10],
        (2, 3) => [1, 1, 1, 2, 2, 4],
        (2, _) => [1, 1, 3, 4, 5, 7],
        _ => [1, 1, 1, 2, 3, 5],
    }
}

/// The finger of a note, 1 (the thumb) to 5, and where it comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finger {
    /// The score writes it.
    Written(u8),
    /// Gamme's own: always shown as a suggestion.
    Suggested(u8),
}

impl Finger {
    pub fn number(self) -> u8 {
        match self {
            Finger::Written(finger) | Finger::Suggested(finger) => finger,
        }
    }
}

/// Where a hand sits, until its next place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The first note it plays there, in [`Timeline::notes`].
    pub from: usize,
    /// The last note written for the hand before it moves there, one it cannot play included; none
    /// when it plays its first note there.
    pub after: Option<usize>,
    /// The key under each finger, the thumb first, in order and each under one finger: the first one
    /// the finger plays there, or the one it lies on when it plays none, or only keys that another
    /// finger has or that are past it. None where no key is left for it: between two fingers, or past
    /// the end of the keys.
    pub keys: [Option<u8>; 5],
}

/// The fingers of a piece and the places of its hands.
#[derive(Clone, Debug, PartialEq)]
pub struct Fingering {
    /// By note of [`Timeline::notes`].
    fingers: Vec<Option<Finger>>,
    right: Vec<Place>,
    left: Vec<Place>,
}

impl Fingering {
    /// The fingers of `timeline`, each hand as its notes are given to it
    /// ([`Timeline::with_hands`]). Off the main thread: a long piece takes a moment.
    pub fn of(timeline: &Timeline) -> Self {
        let notes = timeline.notes();
        let written: Vec<Option<u8>> = notes.iter().map(|note| timeline.finger(note)).collect();
        Self::around(notes, &written)
    }

    /// The fingers of `notes`, sorted by their start, around those `written` on them.
    fn around(notes: &[Note], written: &[Option<u8>]) -> Self {
        let mut fingers = vec![None; notes.len()];
        let right = places(notes, written, Hand::Right, &mut fingers);
        let left = places(notes, written, Hand::Left, &mut fingers);
        for (finger, written) in fingers.iter_mut().zip(written) {
            if let Some(written) = written {
                *finger = Some(Finger::Written(*written));
            }
        }
        Self {
            fingers,
            right,
            left,
        }
    }

    /// The finger of note `index` of [`Timeline::notes`]; none when there is no telling.
    pub fn finger(&self, index: usize) -> Option<Finger> {
        *self.fingers.get(index)?
    }

    /// The places of `hand`, in the order of play: each after the first is a move, or where the hand
    /// settles again after notes no hand plays.
    pub fn places(&self, hand: Hand) -> &[Place] {
        match hand {
            Hand::Right => &self.right,
            Hand::Left => &self.left,
        }
    }
}

/// Where a key is across the keyboard, in white keys: a black one is half way between its neighbours.
fn across(key: u8) -> f64 {
    const STEPS: [f64; 12] = [0., 0.5, 1., 1.5, 2., 3., 3.5, 4., 4.5, 5., 5.5, 6.];
    7. * f64::from(key / 12) + STEPS[usize::from(key % 12)]
}

fn is_black(key: u8) -> bool {
    across(key).fract() != 0.
}

/// A key a hand plays or holds at one moment.
#[derive(Clone, Debug)]
struct Key {
    key: u8,
    /// Its place and its pitch, from the thumb outwards: those of the left hand in a mirror.
    at: f64,
    pitch: i32,
    /// When it is let go.
    off_ms: f64,
    /// Struck now, or held from before.
    struck: bool,
    written: Option<u8>,
    /// The notes struck on it: two voices may share a key.
    notes: Vec<usize>,
}

/// The finger of each key of a moment, thumb 0, in the order of its keys; none on a key whose
/// neighbours' written fingers leave none.
type Fingers = Vec<Option<usize>>;

/// The notes a hand strikes together, with the keys it still holds, and what each way to play them
/// costs from the start: by [`Fingers`], then by place.
struct Moment {
    /// From the thumb outwards.
    keys: Vec<Key>,
    ways: Vec<Fingers>,
    /// The lowest place of the hand looked at (where its thumb rests), and how many.
    lowest: i32,
    places: usize,
    /// By way, then by place; infinite where the hand cannot be.
    costs: Vec<f64>,
    /// The way and the place before each, as an index in the costs of the moment before.
    from: Vec<u16>,
}

/// The places of `hand` in the piece, its suggestions put in `fingers`.
fn places(
    notes: &[Note],
    written: &[Option<u8>],
    hand: Hand,
    fingers: &mut [Option<Finger>],
) -> Vec<Place> {
    let own: Vec<usize> = (0..notes.len())
        .filter(|&index| notes[index].hand == hand)
        .collect();
    if own.len() > MOST_NOTES {
        return Vec::new();
    }
    let mut played = [0_u32; 12];
    for &index in &own {
        played[usize::from(notes[index].key % 12)] += 1;
    }
    let mut places: Vec<Place> = Vec::new();
    // The moments since the last one that could not be played.
    let mut path: Vec<Moment> = Vec::new();
    let mut before = None;
    let mut path_after = None;
    let mut moments: Vec<Vec<usize>> = Vec::new();
    for index in own {
        match moments.last_mut() {
            Some(moment) if notes[index].on_ms - notes[moment[0]].on_ms <= TOGETHER_MS => {
                moment.push(index);
            }
            _ => moments.push(vec![index]),
        }
    }
    let rests = rests(notes, &moments);
    let leads_to = leads_to(notes, &moments);
    for (index, struck) in moments.iter().enumerate() {
        let on_ms = notes[struck[0]].on_ms;
        let next_ms = moments.get(index + 1).map(|next| notes[next[0]].on_ms);
        let rested = rests[index];
        let keys = struck_keys(notes, written, hand, struck, path.last());
        let moment = keys.and_then(|keys| {
            let all = with_held(&keys, path.last(), on_ms, leads_to[index], next_ms);
            let ways = in_order(&all);
            Moment::after(path.last(), all, ways, rested).or_else(|| {
                let mut ways = in_order(&keys);
                if ways.is_empty() {
                    ways.push(as_written(&keys));
                }
                Moment::after(path.last(), keys, ways, rested)
            })
        });
        match moment {
            Some(moment) => {
                if path.is_empty() {
                    path_after = before;
                }
                if let Some(last) = path.last_mut() {
                    last.costs = Vec::new();
                }
                path.push(moment);
            }
            None => {
                settle(&path, hand, path_after, &played, fingers, &mut places);
                path.clear();
            }
        }
        before = struck.last().copied();
    }
    settle(&path, hand, path_after, &played, fingers, &mut places);
    places
}

/// Whether the notes of `moment` are let go as soon as struck, as grace notes are.
fn is_quick(notes: &[Note], moment: &[usize]) -> bool {
    let on_ms = notes[moment[0]].on_ms;
    moment
        .iter()
        .all(|&index| notes[index].off_ms - on_ms < QUICK_MS)
}

/// When each of the `moments` is struck, or, for grace notes, the note they lead to: several start
/// well before the end of the note they follow, which is not held under them for that.
fn leads_to(notes: &[Note], moments: &[Vec<usize>]) -> Vec<f64> {
    let mut times: Vec<f64> = moments
        .iter()
        .map(|moment| notes[moment[0]].on_ms)
        .collect();
    for index in (1..times.len()).rev() {
        if is_quick(notes, &moments[index - 1]) {
            times[index - 1] = times[index];
        }
    }
    times
}

/// Whether a hand rests before each of its `moments`.
fn rests(notes: &[Note], moments: &[Vec<usize>]) -> Vec<bool> {
    let mut released = f64::MAX;
    let mut before = 0.;
    // The silence before each, and whether it is long enough.
    let mut silences: Vec<(f64, bool)> = Vec::with_capacity(moments.len());
    // The time since the strike before each, which says nothing for the first.
    let mut steps = Vec::with_capacity(moments.len());
    for moment in moments {
        let on_ms = notes[moment[0]].on_ms;
        let off_ms = moment
            .iter()
            .map(|&index| notes[index].off_ms)
            .fold(on_ms, f64::max);
        let is_quick = is_quick(notes, moment);
        // A grace note takes its time from what is before it.
        let at_ms = if is_quick { off_ms } else { on_ms };
        let silence = (at_ms - released).max(0.);
        let step = at_ms - before;
        steps.push(step);
        let beside = match is_quick {
            true => step,
            false => (off_ms - on_ms).clamp(step * REST_AT_LEAST / REST, step),
        };
        silences.push((silence, silence > QUICK_MS && silence >= REST * beside));
        released = match silences.len() {
            1 => off_ms,
            _ => released.max(off_ms),
        };
        before = on_ms;
    }
    let silence = |index: usize| silences.get(index).map_or(0., |silence| silence.0);
    // Whether a note is alone between two rests, notes played on before them and after them. Not the
    // second of a hand nor the last but one: nothing tells them from detached notes.
    let is_alone = |index: usize| {
        if index < 2 || index + 2 >= silences.len() {
            return false;
        }
        let around = silence(index).min(silence(index + 1));
        let spaced = f64::min(steps[index], steps[index + 1]);
        silences[index].1
            && silences[index + 1].1
            && around >= STANDS_OUT * silence(index - 1).max(silence(index + 2))
            && spaced >= SPACED_OUT * f64::max(steps[index - 1], steps[index + 2])
    };
    (0..silences.len())
        .map(|index| {
            let (own, long) = silences[index];
            let beside = match index {
                0 => 0.,
                _ => silence(index - 1).max(silence(index + 1)),
            };
            // No silence is before the first.
            long && (own >= STANDS_OUT * beside || is_alone(index) || is_alone(index - 1))
        })
        .collect()
}

/// The keys of the notes `struck` together, from the thumb outwards; none when no hand can strike
/// them.
fn struck_keys(
    notes: &[Note],
    written: &[Option<u8>],
    hand: Hand,
    struck: &[usize],
    before: Option<&Moment>,
) -> Option<Vec<Key>> {
    let side = match hand {
        Hand::Right => 1,
        Hand::Left => -1,
    };
    let mut keys: Vec<Key> = Vec::new();
    for &index in struck {
        let note = &notes[index];
        let at = match keys.iter().position(|key| key.key == note.key) {
            Some(at) => at,
            None => {
                keys.push(Key {
                    key: note.key,
                    at: f64::from(side) * across(note.key),
                    pitch: side * i32::from(note.key),
                    off_ms: note.off_ms,
                    struck: true,
                    written: None,
                    notes: Vec::new(),
                });
                keys.len() - 1
            }
        };
        let key = &mut keys[at];
        key.off_ms = key.off_ms.max(note.off_ms);
        key.written = key.written.or(written[index]);
        key.notes.push(index);
    }
    // One voice may strike a key again that another still holds.
    for held in before.iter().flat_map(|before| &before.keys) {
        if let Some(key) = keys.iter_mut().find(|key| key.key == held.key) {
            key.off_ms = key.off_ms.max(held.off_ms);
        }
    }
    keys.sort_by_key(|key| key.pitch);
    (keys.len() <= 5 && width(&keys) <= WIDEST).then_some(keys)
}

/// The keys `struck` at `on_ms` and those `before` still holds past `leads_to_ms` ([`leads_to`]), from
/// the thumb outwards; the hand strikes again at `next_ms`.
fn with_held(
    struck: &[Key],
    before: Option<&Moment>,
    on_ms: f64,
    leads_to_ms: f64,
    next_ms: Option<f64>,
) -> Vec<Key> {
    let mut keys = struck.to_vec();
    let middle = keys.iter().map(|key| key.at).sum::<f64>() / keys.len() as f64;
    // Until the next strike, or as long as the shortest of the keys when they are let go before it.
    let time = struck
        .iter()
        .map(|key| key.off_ms)
        .chain(next_ms)
        .fold(f64::MAX, f64::min)
        - on_ms;
    let overlap = QUICK_MS.max(OVERLAP * time);
    let mut held: Vec<Key> = before
        .iter()
        .flat_map(|before| &before.keys)
        .filter(|key| key.off_ms > leads_to_ms + overlap)
        .filter(|key| keys.iter().all(|struck| struck.key != key.key))
        .map(|key| Key {
            struck: false,
            written: None,
            notes: Vec::new(),
            ..*key
        })
        .collect();
    // The nearest first: what the hand cannot hold any more is let go (the pedal keeps it).
    held.sort_by(|a, b| {
        let away = |key: &Key| (key.at - middle).abs();
        away(a).total_cmp(&away(b)).then(a.key.cmp(&b.key))
    });
    for key in held {
        keys.push(key);
        if keys.len() > 5 || width(&keys) > WIDEST_HELD {
            keys.pop();
            break;
        }
    }
    keys.sort_by_key(|key| key.pitch);
    keys
}

/// How far apart the outer ones of `keys` are, in white keys.
fn width(keys: &[Key]) -> f64 {
    let ends = keys.iter().fold((f64::MAX, f64::MIN), |(low, high), key| {
        (low.min(key.at), high.max(key.at))
    });
    ends.1 - ends.0
}

/// The ways to put fingers on `keys` in the order of the hand, those written as they are.
fn in_order(keys: &[Key]) -> Vec<Fingers> {
    let kept = |fingers: &Fingers| {
        keys.iter().zip(fingers).all(|(key, finger)| {
            key.written
                .is_none_or(|written| *finger == Some(usize::from(written) - 1))
        })
    };
    (0_u8..32)
        .filter(|hand| hand.count_ones() as usize == keys.len())
        .map(|hand| (0..5).filter(|f| hand & (1 << f) != 0).map(Some).collect())
        .filter(kept)
        .collect()
}

/// The written fingers of `keys` alone, when they are in no order: one finger on two keys, or fingers
/// that cross in a chord. The score's word is taken, and nothing is added to it.
fn as_written(keys: &[Key]) -> Fingers {
    keys.iter()
        .map(|key| key.written.map(|written| usize::from(written) - 1))
        .collect()
}

/// What two fingers cost, the second `above` the first by that many half steps, at once or in a row.
fn pair(first: usize, second: usize, above: i32, at_once: bool) -> f64 {
    if first == second {
        return match above {
            0 => 0.,
            _ => price::SAME_FINGER + (f64::from(above.abs()) / 2.).min(6.),
        };
    }
    if above == 0 && !at_once {
        return price::OTHER_FINGER;
    }
    let (low, high, above) = match first < second {
        true => (first, second, above),
        false => (second, first, -above),
    };
    let [least, near, close, wide, far, most] = span(low, high);
    let over = |by: i32, price: f64| f64::from(by.max(0)) * price;
    let cramped = match low {
        0 => price::THUMB_CRAMPED,
        _ => price::CRAMPED,
    };
    let mut cost = over(above - far, price::UNCOMFORTABLE)
        + over(near - above, price::UNCOMFORTABLE)
        + over(above - wide, price::STRETCHED)
        + over(close - above, cramped);
    if above > most || above < least {
        cost += match at_once {
            true => price::TOO_FAR_AT_ONCE,
            false => price::TOO_FAR,
        };
    }
    if (low, high) == (2, 3) && !at_once {
        cost += price::THREE_FOUR;
    }
    cost
}

/// What it costs on top to go `from` a black key `to` the one beside it with the thumb, or with one
/// finger for both.
fn side_by_side(from: (&Key, usize), to: (&Key, usize)) -> f64 {
    let ((from, first), (to, second)) = (from, to);
    let beside = is_black(from.key) && is_black(to.key) && from.key.abs_diff(to.key) == 2;
    let is_at_ease = first != second && first != 0 && second != 0;
    match beside && !is_at_ease {
        true => price::SIDE_BY_SIDE,
        false => 0.,
    }
}

/// What it costs on top to cross the thumb and another finger `from` a black key `to` another.
fn crossed_on_black(from: (&Key, usize), to: (&Key, usize)) -> f64 {
    let ((from, first), (to, second)) = (from, to);
    let by_thumb = first != second && (first == 0 || second == 0);
    let crossed = from.pitch != to.pitch && (from.pitch < to.pitch) != (first < second);
    match by_thumb && crossed && is_black(from.key) && is_black(to.key) {
        true => price::CROSSED_ON_BLACK,
        false => 0.,
    }
}

impl Moment {
    /// The moment of `keys` played in one of `ways`, after `before`, the hand having `rested` between
    /// the two or not; none when no hand can.
    fn after(
        before: Option<&Moment>,
        keys: Vec<Key>,
        ways: Vec<Fingers>,
        rested: bool,
    ) -> Option<Self> {
        // Every finger may have its key at rest there, or farther than it plays with ease.
        let lowest = keys.first()?.at.floor() as i32 - 5;
        let highest = keys.last()?.at.ceil() as i32 + 2;
        let places = usize::try_from(highest - lowest + 1).ok()?;
        let mut moment = Self {
            costs: vec![f64::INFINITY; ways.len() * places],
            from: vec![0; ways.len() * places],
            keys,
            ways,
            lowest,
            places,
        };
        let come = before.map(|before| Come::new(before, &moment, rested));
        for way in 0..moment.ways.len() {
            let shape = moment.shape(way);
            let steps = come.as_ref().map(|come| come.steps(&moment, way));
            for place in 0..places {
                let Some(away) = moment.away(way, place) else {
                    continue;
                };
                let (cost, from) = match (&come, &steps) {
                    (Some(come), Some(steps)) => come.cheapest(steps, place),
                    _ => (0., 0),
                };
                let at = way * places + place;
                moment.costs[at] = cost + shape + away;
                moment.from[at] = from;
            }
        }
        moment
            .costs
            .iter()
            .any(|cost| cost.is_finite())
            .then_some(moment)
    }

    fn is_chord(&self) -> bool {
        self.keys.iter().filter(|key| key.struck).count() > 1
    }

    /// Whether this chord, a wide one, is the one `before` it moved whole, to a half step: a major
    /// triad, then a minor one.
    fn is_same_shape(&self, before: &Moment) -> bool {
        let apart = |moment: &Moment, index: usize| moment.keys[index].pitch - moment.keys[0].pitch;
        let last = self.keys.len() - 1;
        self.is_chord()
            && before.is_chord()
            && last == before.keys.len() - 1
            && apart(self, last) >= WIDE_SHAPE
            && (1..=last).all(|at| (apart(self, at) - apart(before, at)).abs() <= 1)
    }

    /// What the fingers of `way` cost by themselves, wherever the hand is.
    fn shape(&self, way: usize) -> f64 {
        let chord = self.is_chord();
        let fingers = &self.ways[way];
        let mut cost = 0.;
        for (index, (key, finger)) in self.keys.iter().zip(fingers).enumerate() {
            let Some(finger) = *finger else {
                continue;
            };
            if key.struck {
                cost += match finger {
                    3 => price::FOURTH,
                    4 if chord => price::FIFTH_IN_CHORD,
                    4 => price::FIFTH,
                    _ => 0.,
                };
                let black = match finger {
                    _ if !is_black(key.key) => 0.,
                    0 => price::THUMB_ON_BLACK,
                    4 => price::FIFTH_ON_BLACK,
                    _ => 0.,
                };
                cost += match chord {
                    true => black * price::BLACK_IN_CHORD,
                    false => black,
                };
            }
            for (other, above) in self.keys.iter().zip(fingers).skip(index + 1) {
                if let Some(above) = *above
                    && (key.struck || other.struck)
                {
                    cost += price::IN_CHORD * pair(finger, above, other.pitch - key.pitch, true);
                }
            }
        }
        cost
    }

    /// What the fingers of `way` cost for being away from their rest, the hand at `place`; none when
    /// one of them does not reach its key.
    fn away(&self, way: usize, place: usize) -> Option<f64> {
        let each = match self.is_chord() {
            true => price::AWAY * price::AWAY_IN_CHORD,
            false => price::AWAY,
        };
        let thumb = f64::from(self.lowest) + place as f64;
        let mut cost = 0.;
        for (key, finger) in self.keys.iter().zip(&self.ways[way]) {
            let Some(finger) = *finger else {
                continue;
            };
            let away = (key.at - thumb - finger as f64).abs();
            if away > REACH {
                return None;
            }
            if key.struck {
                // Half a key is the way to a black one.
                cost += each * (away - 0.5).max(0.) + price::FAR_AWAY * (away - 1.5).max(0.);
            }
        }
        Some(cost)
    }
}

/// How a moment is come to from the one before.
struct Come<'a> {
    before: &'a Moment,
    /// Whether the hand rested between the two.
    rested: bool,
    same_shape: bool,
    /// For each way before, then each place now: the least it costs to have the hand there, and from
    /// where.
    into: Vec<(f64, u16)>,
    places: usize,
}

impl<'a> Come<'a> {
    fn new(before: &'a Moment, now: &Moment, rested: bool) -> Self {
        let moving = match rested {
            true => price::MOVE_AFTER_REST,
            false => 1.,
        };
        let mut into = Vec::with_capacity(before.ways.len() * now.places);
        for costs in before.costs.chunks(before.places).enumerate() {
            let (way, costs) = costs;
            for place in 0..now.places {
                let mut best = (f64::INFINITY, 0);
                for (from, cost) in costs.iter().enumerate() {
                    let by = (now.lowest + place as i32 - before.lowest - from as i32).abs();
                    let moved = match by {
                        0 => 0.,
                        _ => (price::MOVE + price::MOVE_KEY * f64::from(by.min(7))) * moving,
                    };
                    if cost + moved < best.0 {
                        best = (cost + moved, (way * before.places + from) as u16);
                    }
                }
                into.push(best);
            }
        }
        Self {
            before,
            rested,
            same_shape: now.is_same_shape(before),
            into,
            places: now.places,
        }
    }

    /// What going from each way before to `way` of `now` costs, the hand apart.
    fn steps(&self, now: &Moment, way: usize) -> Vec<f64> {
        let step = |fingers: &Fingers| {
            let reshaped = match self.same_shape && *fingers != now.ways[way] {
                true => price::SAME_SHAPE,
                false => 0.,
            };
            // Nothing is held over a rest either.
            if self.rested {
                return reshaped;
            }
            let (mut cost, mut pairs, mut changed) = (0., 0_u32, 0.);
            for (from, first) in self.before.keys.iter().zip(fingers) {
                for (to, second) in now.keys.iter().zip(&now.ways[way]) {
                    let (Some(first), Some(second)) = (*first, *second) else {
                        continue;
                    };
                    if to.struck {
                        cost += pair(first, second, to.pitch - from.pitch, false);
                        cost += side_by_side((from, first), (to, second));
                        cost += crossed_on_black((from, first), (to, second));
                        pairs += 1;
                    } else if from.key == to.key && first != second {
                        changed += price::HELD_CHANGED;
                    }
                }
            }
            let each = match pairs {
                0 | 1 => price::IN_LINE,
                _ => price::FROM_CHORD,
            };
            each * cost / f64::from(pairs.max(1)).sqrt() + changed + reshaped
        };
        self.before.ways.iter().map(step).collect()
    }

    /// The cheapest of the `steps` that end at `place`, and where it starts.
    fn cheapest(&self, steps: &[f64], place: usize) -> (f64, u16) {
        let mut best = (f64::INFINITY, 0);
        for (into, step) in self.into.chunks(self.places).zip(steps) {
            let (cost, from) = into[place];
            if cost + step < best.0 {
                best = (cost + step, from);
            }
        }
        best
    }
}

/// Puts the fingers of the cheapest way through `path` in `fingers`, and the places of the hand it
/// goes by in `places`; `after` is the last note before the path.
fn settle(
    path: &[Moment],
    hand: Hand,
    after: Option<usize>,
    played: &[u32; 12],
    fingers: &mut [Option<Finger>],
    places: &mut Vec<Place>,
) {
    let Some(last) = path.last() else {
        return;
    };
    let mut at = 0;
    for (index, cost) in last.costs.iter().enumerate() {
        if *cost < last.costs[at] {
            at = index;
        }
    }
    let mut chosen = Vec::with_capacity(path.len());
    for moment in path.iter().rev() {
        chosen.push((moment, at));
        at = usize::from(moment.from[at]);
    }
    chosen.reverse();
    let place = |&(moment, at): &(&Moment, usize)| moment.lowest + (at % moment.places) as i32;
    let mut after = after;
    for stay in chosen.chunk_by(|a, b| place(a) == place(b)) {
        // The first key each finger plays there, in order: a finger may play one another has too, or
        // pass over it.
        let mut keys = [None; 5];
        let mut struck: Vec<usize> = Vec::new();
        for &(moment, at) in stay {
            for (key, finger) in moment.keys.iter().zip(&moment.ways[at / moment.places]) {
                struck.extend(&key.notes);
                let Some(finger) = *finger else {
                    continue;
                };
                for &note in &key.notes {
                    fingers[note] = Some(Finger::Suggested(finger as u8 + 1));
                }
                if keys[finger].is_none() && is_free(&keys, finger, key.key, hand) {
                    keys[finger] = Some(key.key);
                }
            }
        }
        lie(&mut keys, place(&stay[0]), hand, played);
        // Every moment strikes a note.
        if let Some(&from) = struck.iter().min() {
            places.push(Place { from, after, keys });
        }
        after = struck.iter().max().copied();
    }
}

/// Whether `finger` may have `key` in the order of `hand`, the other fingers on theirs.
fn is_free(keys: &[Option<u8>; 5], finger: usize, key: u8, hand: Hand) -> bool {
    let past = |a: u8, b: u8| match hand {
        Hand::Right => a > b,
        Hand::Left => a < b,
    };
    let mut below = keys[..finger].iter().flatten();
    let mut above = keys[finger + 1..].iter().flatten();
    below.all(|&other| past(key, other)) && above.all(|&other| past(other, key))
}

/// Lays the fingers that have no key on the `keys` left by the others, the thumb's rest at `place`: each
/// on the key nearest to its own rest, the one of the two the hand plays more often in the piece
/// (`played`, by note of the octave) when a black one is as near as makes no difference.
fn lie(keys: &mut [Option<u8>; 5], place: i32, hand: Hand, played: &[u32; 12]) {
    let side = match hand {
        Hand::Right => 1.,
        Hand::Left => -1.,
    };
    for finger in 0..5 {
        if keys[finger].is_some() {
            continue;
        }
        let rest = f64::from(place) + finger as f64;
        let away = |key: u8| (side * across(key) - rest).abs();
        keys[finger] = (0..128_u8)
            .filter(|&key| is_free(keys, finger, key, hand))
            .filter(|&key| away(key) <= REACH)
            .min_by(|&a, &b| {
                let near = |key: u8| (away(key) - 0.5).max(0.);
                let often = |key: u8| played[usize::from(key % 12)];
                near(a)
                    .total_cmp(&near(b))
                    .then(often(b).cmp(&often(a)))
                    .then(is_black(a).cmp(&is_black(b)))
                    .then(a.cmp(&b))
            });
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::path::{Path, PathBuf};
    use std::time::Instant;

    use super::*;
    use crate::engraver::Engraver;
    use crate::piece_file::Kind;
    use crate::timeline::PartHand;

    /// Moments half a second apart, each held until the next, played by `hand`.
    fn line(hand: Hand, moments: &[&[u8]]) -> Vec<Note> {
        let mut notes = Vec::new();
        for (index, keys) in moments.iter().enumerate() {
            for &key in *keys {
                notes.push(Note {
                    key,
                    velocity: 80,
                    on_ms: index as f64 * 500.,
                    off_ms: (index + 1) as f64 * 500.,
                    hand,
                    part: 0,
                    measure: 0,
                    element: None,
                });
            }
        }
        notes
    }

    fn melody(hand: Hand, keys: &[u8]) -> Vec<Note> {
        let moments: Vec<&[u8]> = keys.chunks(1).collect();
        line(hand, &moments)
    }

    fn suggested(notes: &[Note]) -> Fingering {
        Fingering::around(notes, &vec![None; notes.len()])
    }

    /// The fingers one after the other, `-` for a note without one.
    fn said(fingering: &Fingering) -> String {
        let number = |finger: &Option<Finger>| finger.map(|finger| finger.number().to_string());
        let fingers = fingering.fingers.iter();
        fingers
            .map(|finger| number(finger).unwrap_or("-".into()))
            .collect()
    }

    /// The notes the hand moves for, each with the note it moves after.
    fn moves(places: &[Place]) -> Vec<(usize, Option<usize>)> {
        let moves = places.iter().skip(1);
        moves.map(|place| (place.from, place.after)).collect()
    }

    /// The keys under each hand go up or down with its fingers, none under two.
    fn assert_in_order(fingering: &Fingering) {
        for hand in [Hand::Right, Hand::Left] {
            for place in fingering.places(hand) {
                let mut keys: Vec<u8> = place.keys.into_iter().flatten().collect();
                if hand == Hand::Left {
                    keys.reverse();
                }
                assert!(keys.is_sorted_by(|a, b| a < b), "{hand:?}: {place:?}");
            }
        }
    }

    const UP_AND_DOWN: [u8; 9] = [60, 62, 64, 65, 67, 65, 64, 62, 60];

    #[test]
    fn five_neighbours_are_played_by_a_still_hand() {
        let right = suggested(&melody(Hand::Right, &UP_AND_DOWN));
        assert_eq!(said(&right), "123454321");
        let still = Place {
            from: 0,
            after: None,
            keys: [Some(60), Some(62), Some(64), Some(65), Some(67)],
        };
        assert_eq!(right.places(Hand::Right), [still]);
        assert_eq!(right.places(Hand::Left), []);

        let left = suggested(&melody(Hand::Left, &UP_AND_DOWN));
        assert_eq!(said(&left), "543212345");
        let still = Place {
            from: 0,
            after: None,
            keys: [Some(67), Some(65), Some(64), Some(62), Some(60)],
        };
        assert_eq!(left.places(Hand::Left), [still]);
    }

    /// The Ode to Joy, the hand on G to D, and its one low D.
    #[test]
    fn a_note_below_the_hand_moves_it_there_and_back() {
        let ode = [
            71, 69, 67, 69, 71, 67, 69, 62, 71, 71, 72, 74, 74, 72, 71, 69, 67,
        ];
        let fingering = suggested(&melody(Hand::Right, &ode));
        assert_eq!(said(&fingering), "32123121334554321");
        let places = fingering.places(Hand::Right);
        assert_eq!(moves(places), [(7, Some(6)), (8, Some(7))]);
        assert_eq!(places[0].keys, places[2].keys);
        assert_eq!(places[1].keys[0], Some(62), "the thumb, under the hand");
    }

    #[test]
    fn a_scale_passes_the_thumb_under_after_the_third_finger() {
        let scale = [60, 62, 64, 65, 67, 69, 71, 72, 71, 69, 67, 65, 64, 62, 60];
        let right = suggested(&melody(Hand::Right, &scale));
        assert_eq!(said(&right), "123123454321321");
        assert_eq!(
            moves(right.places(Hand::Right)),
            [(3, Some(2)), (12, Some(11))]
        );
        let left = suggested(&melody(Hand::Left, &scale));
        assert_eq!(said(&left), "543213212312345");
        assert_eq!(
            moves(left.places(Hand::Left)),
            [(5, Some(4)), (10, Some(9))]
        );
    }

    #[test]
    fn the_neighbours_of_a_written_finger_follow_it() {
        let notes = melody(Hand::Right, &UP_AND_DOWN[..5]);
        let fingering = Fingering::around(&notes, &[None, None, Some(1), None, None]);
        assert_eq!(said(&fingering), "12123");
        assert_eq!(fingering.finger(3), Some(Finger::Suggested(2)));
    }

    #[test]
    fn a_written_finger_is_never_changed() {
        let notes = melody(Hand::Right, &UP_AND_DOWN[..5]);
        let fingering = Fingering::around(&notes, &[None, None, Some(1), None, None]);
        assert_eq!(fingering.finger(2), Some(Finger::Written(1)));

        // Fingers no hand would choose: they stay, and no other is made up beside them.
        let chord = line(Hand::Right, &[&[60, 64, 67], &[60]]);
        let crossed = Fingering::around(&chord, &[Some(5), None, Some(1), None]);
        assert_eq!(crossed.finger(0), Some(Finger::Written(5)));
        assert_eq!(crossed.finger(1), None);
        assert_eq!(crossed.finger(2), Some(Finger::Written(1)));
        let thumb = line(Hand::Right, &[&[60, 62, 67], &[60]]);
        let on_two = Fingering::around(&thumb, &[Some(1), Some(1), Some(5), None]);
        assert_eq!(said(&on_two)[..3], *"115");
    }

    #[test]
    fn a_key_held_keeps_its_finger() {
        // Let go, the thumb of the C passes under; held, it cannot.
        let mut notes = melody(Hand::Right, &[60, 62, 64, 65, 67, 69]);
        assert_eq!(said(&suggested(&notes)), "121234");
        notes[0].off_ms = 3000.;
        let held = said(&suggested(&notes));
        assert_eq!(held.rfind('1'), Some(0), "{held}");
    }

    /// A key held from one note to another further on, the others each let go as the next is struck.
    fn holding(keys: &[u8], held: usize, until: usize) -> Vec<Note> {
        let mut notes = melody(Hand::Right, keys);
        notes[held].off_ms = until as f64 * 500.;
        notes
    }

    #[test]
    fn a_key_struck_again_by_another_voice_is_held_as_long_as_the_first() {
        let keys = [60, 60, 62, 64, 65, 67, 69];
        assert_eq!(said(&suggested(&melody(Hand::Right, &keys))), "1121234");
        assert_eq!(said(&suggested(&holding(&keys, 0, 8))), "1123455");
    }

    #[test]
    fn a_key_the_hand_cannot_hold_any_more_is_let_go() {
        // From the held C, no hand has its second finger on the D an octave above.
        let far = holding(&[60, 67, 74, 76], 0, 8);
        let fingering = Fingering::around(&far, &[None, None, Some(2), None]);
        assert_eq!(said(&fingering), "1423");
        assert_eq!(fingering.places(Hand::Right).len(), 2);
        // The thumb is written on the chord over it.
        let mut chord = line(Hand::Right, &[&[60], &[62, 65, 69]]);
        chord[0].off_ms = 4000.;
        let fingering = Fingering::around(&chord, &[None, Some(1), None, None]);
        assert_eq!(said(&fingering), "1135");
    }

    #[test]
    fn notes_that_overlap_a_little_are_a_line_not_keys_held() {
        let mut notes = melody(Hand::Right, &[60, 62, 64, 65, 67, 69]);
        for note in &mut notes {
            note.off_ms += 30.;
        }
        assert_eq!(said(&suggested(&notes)), "121234");
        for note in &mut notes {
            note.off_ms += 170.;
        }
        assert_eq!(said(&suggested(&notes)), "122345");
    }

    #[test]
    fn notes_a_hair_apart_are_a_chord() {
        // Six keys: one chord too many for a hand, or a line.
        let apart = |ms: f64| {
            let mut notes = line(Hand::Right, &[&[60, 62, 64, 65, 67, 69]]);
            for (index, note) in notes.iter_mut().enumerate() {
                note.on_ms = index as f64 * ms;
            }
            said(&suggested(&notes))
        };
        assert_eq!(apart(2.), "------");
        assert_eq!(apart(20.), "123455");
    }

    #[test]
    fn a_chord_is_a_tenth_at_most() {
        assert_eq!(said(&suggested(&line(Hand::Right, &[&[60, 76]]))), "15");
        assert_eq!(said(&suggested(&line(Hand::Right, &[&[60, 77]]))), "--");
    }

    #[test]
    fn the_same_notes_always_have_the_same_fingers() {
        let notes = line(
            Hand::Left,
            &[&[48], &[52, 55], &[50], &[53, 57], &[47], &[48, 64]],
        );
        let first = suggested(&notes);
        for _ in 0..10 {
            assert_eq!(suggested(&notes), first);
        }
    }

    #[test]
    fn the_keys_under_the_hand_are_in_its_order() {
        // Four fingers on one key, then a finger past the next one.
        let same = melody(Hand::Right, &[64, 64, 64, 64]);
        assert_in_order(&Fingering::around(
            &same,
            &[Some(4), Some(3), Some(2), Some(1)],
        ));
        for (hand, keys) in [(Hand::Right, [60, 64, 62]), (Hand::Left, [64, 60, 62])] {
            let passed = Fingering::around(&melody(hand, &keys), &[Some(1), Some(2), Some(3)]);
            assert_in_order(&passed);
            let under = passed.places(hand)[0].keys;
            assert_eq!(under[..2], [Some(keys[0]), Some(keys[1])]);
        }
    }

    #[test]
    fn what_no_hand_plays_has_no_finger_and_stops_nothing() {
        let six = [60, 62, 64, 65, 67, 69];
        let wide = [48, 60, 72];
        let notes = line(
            Hand::Right,
            &[&[60], &[62], &six, &[60], &wide, &[60], &[62]],
        );
        let fingering = suggested(&notes);
        assert_eq!(said(&fingering), "12------1---12");
        let places = fingering.places(Hand::Right);
        assert_eq!(moves(places), [(8, Some(7)), (12, Some(11))]);
        // Before the first place too.
        let first = suggested(&line(Hand::Right, &[&wide, &[60], &[62]]));
        let places = first.places(Hand::Right);
        assert_eq!((places[0].from, places[0].after), (3, Some(2)));
        // A finger the score writes there is still its own.
        let mut written = vec![None; notes.len()];
        written[2] = Some(1);
        let fingering = Fingering::around(&notes, &written);
        assert_eq!(fingering.finger(2), Some(Finger::Written(1)));
        assert_eq!(fingering.finger(3), None);
    }

    #[test]
    fn a_hand_too_heavy_has_no_suggestion() {
        let mut notes = melody(Hand::Right, &[60; MOST_NOTES + 1]);
        notes.extend(melody(Hand::Left, &[48, 50, 52]));
        notes.sort_by(|a, b| a.on_ms.total_cmp(&b.on_ms).then(a.key.cmp(&b.key)));
        let mut written = vec![None; notes.len()];
        written[1] = Some(2);
        let fingering = Fingering::around(&notes, &written);
        assert_eq!(fingering.finger(1), Some(Finger::Written(2)));
        assert_eq!(fingering.finger(3), None);
        assert_eq!(fingering.places(Hand::Right), []);
        assert_eq!(fingering.finger(0), Some(Finger::Suggested(3)));
        assert_eq!(fingering.places(Hand::Left).len(), 1);
        assert_eq!(suggested(&[]).places(Hand::Right), []);
    }

    /// The keys under the fingers that play nothing, in a piece in D: F sharp, not F.
    #[test]
    fn the_fingers_that_wait_lie_on_the_keys_the_hand_plays() {
        // The F sharp is played later, in another place.
        let notes = line(Hand::Right, &[&[62, 69], &[74, 78, 81]]);
        let fingering = suggested(&notes);
        assert_eq!(said(&fingering), "15135");
        let keys = fingering.places(Hand::Right)[0].keys;
        assert_eq!(keys, [Some(62), Some(64), Some(66), Some(67), Some(69)]);
        // A wide chord leaves the fingers between its keys where they fall.
        let octave = suggested(&line(Hand::Left, &[&[48, 60]]));
        let keys = octave.places(Hand::Left)[0].keys;
        assert_eq!((keys[0], keys[4]), (Some(60), Some(48)));
        assert!(keys.is_sorted_by(|a, b| a > b), "{keys:?}");
    }

    /// The same notes, `times` as slow.
    fn slower(notes: &[Note], times: f64) -> Vec<Note> {
        let slower = |note: &Note| Note {
            on_ms: note.on_ms * times,
            off_ms: note.off_ms * times,
            ..*note
        };
        notes.iter().map(slower).collect()
    }

    #[test]
    fn notes_that_overlap_a_little_are_a_line_at_any_tempo() {
        let mut notes = melody(Hand::Right, &[60, 62, 64, 65, 67, 69]);
        for note in &mut notes {
            note.off_ms += 30.;
        }
        for times in [0.5, 1., 2., 4.] {
            let fingers = said(&suggested(&slower(&notes, times)));
            assert_eq!(fingers, "121234", "{times} as slow");
        }
    }

    /// Three notes, a rest of `share` of the last one's time, then three far above.
    fn with_a_rest(share: f64) -> Vec<Note> {
        let mut notes = melody(Hand::Right, &[60, 62, 64, 72, 74, 76]);
        notes[2].off_ms -= share * 500.;
        notes
    }

    #[test]
    fn a_rest_lets_the_hand_start_afresh_at_any_tempo() {
        for times in [0.25, 0.5, 1., 2., 4.] {
            let after = |share: f64| said(&suggested(&slower(&with_a_rest(share), times)));
            assert_eq!(after(0.), "121345", "no rest, {times} as slow");
            // Let go early, as a note played short is.
            assert_eq!(after(0.2), "121345", "a short note, {times} as slow");
            assert_eq!(after(1. / 3.), "123123", "a triplet's, {times} as slow");
            assert_eq!(after(0.75), "123123", "a long rest, {times} as slow");
        }
    }

    #[test]
    fn the_hand_moves_at_ease_over_a_rest() {
        let mut notes = melody(Hand::Right, &[60, 64, 67, 67, 71, 74]);
        assert_eq!(said(&suggested(&notes)), "124135", "no rest");
        notes[2].off_ms -= 250.;
        assert_eq!(said(&suggested(&notes)), "135135", "a rest");
    }

    #[test]
    fn a_rest_is_told_beside_a_long_note_too() {
        // A quarter rest after a dotted half.
        let mut notes = melody(Hand::Right, &[60, 62, 64, 72, 74, 76]);
        notes[2].off_ms += 1000.;
        for note in &mut notes[3..] {
            note.on_ms += 1500.;
            note.off_ms += 1500.;
        }
        assert_eq!(said(&suggested(&notes)), "123123");
        // A whole note let go a little early, before a short one, is no rest.
        let mut notes = melody(Hand::Right, &[60, 62, 64, 72, 74, 76]);
        notes[2].off_ms += 1400.;
        for (index, note) in notes[3..].iter_mut().enumerate() {
            note.on_ms = 3000. + index as f64 * 125.;
            note.off_ms = note.on_ms + 125.;
        }
        assert_eq!(said(&suggested(&notes)), "121345");
    }

    /// Notes held for so many beats of half a second, each after a silence of so many.
    fn with_silences(keys: &[u8], beats: &[(f64, f64)]) -> Vec<Note> {
        let mut notes = melody(Hand::Right, keys);
        let mut at = 0.;
        for (note, (silent, held)) in notes.iter_mut().zip(beats) {
            note.on_ms = at + silent * 500.;
            note.off_ms = note.on_ms + held * 500.;
            at = note.off_ms;
        }
        notes
    }

    #[test]
    fn a_quarter_rest_after_a_dotted_half_is_one_before_a_whole_note() {
        let beats = [(0., 1.), (0., 1.), (0., 3.), (1., 4.), (0., 1.), (0., 1.)];
        let notes = with_silences(&[60, 62, 64, 72, 74, 76], &beats);
        for times in [0.5, 1., 2.] {
            let fingers = said(&suggested(&slower(&notes, times)));
            assert_eq!(fingers, "123123", "{times} as slow");
        }
    }

    #[test]
    fn a_hand_rests_on_either_side_of_a_lone_note() {
        let mut beats = [(0., 1.); 7];
        (beats[3].0, beats[4].0) = (1., 1.);
        let notes = with_silences(&[60, 62, 64, 72, 60, 62, 64], &beats);
        for times in [0.5, 1., 2.] {
            let fingers = said(&suggested(&slower(&notes, times)));
            // 1, 2, 1, 5 when the hand cannot leave the E freely.
            assert_eq!(fingers, "1233123", "{times} as slow");
        }
    }

    #[test]
    fn two_detached_notes_in_a_line_are_no_rests() {
        let mut beats = [(0., 1.); 9];
        (beats[2], beats[3], beats[4]) = ((0., 0.5), (0.5, 0.5), (0.5, 1.));
        let notes = with_silences(&[67, 65, 64, 62, 60, 62, 64, 65, 67], &beats);
        assert_eq!(said(&suggested(&notes)), "543212345");
    }

    #[test]
    fn detached_notes_have_the_fingers_of_a_line() {
        for share in [0.4, 0.5, 0.75] {
            let mut notes = melody(Hand::Right, &UP_AND_DOWN);
            for note in &mut notes {
                note.off_ms -= share * 500.;
            }
            assert_eq!(said(&suggested(&notes)), "123454321", "{share} silent");
        }
    }

    #[test]
    fn a_grace_note_changes_nothing_with_the_tempo() {
        // 60, 60, the grace note 62, then 65: a grace note is as quick at any tempo, and every note is
        // let go a 120th of a beat early.
        let played = |beat: f64, rest: f64| {
            let mut notes = melody(Hand::Right, &[60, 60, 62, 65]);
            let times = [(0., 1.), (1., 2. - rest), (2. - 29. / beat, 2.), (2., 3.)];
            for (note, (on, off)) in notes.iter_mut().zip(times) {
                note.on_ms = on * beat;
                note.off_ms = off * beat - beat / 120.;
            }
            said(&suggested(&notes))
        };
        for beat in [300., 400., 500., 800., 1200., 2400.] {
            assert_eq!(played(beat, 0.), "1124", "no rest, a beat of {beat} ms");
            assert_eq!(played(beat, 1. / 3.), "1113", "a rest, a beat of {beat} ms");
        }
    }

    /// Two grace notes start well before the end of the note they follow.
    #[test]
    fn a_note_is_not_held_under_the_grace_notes_after_it() {
        for beat in [300., 500., 800., 1200., 2400.] {
            let mut notes = melody(Hand::Right, &[58, 60, 62, 63, 64]);
            let end = 2. * beat;
            let times = [
                (0., beat),
                (beat, end),
                (end - 59., end - 29.),
                (end - 29., end),
                (end, 3. * beat),
            ];
            for (note, (on, off)) in notes.iter_mut().zip(times) {
                note.on_ms = on;
                note.off_ms = off - beat / 120.;
            }
            let fingers = said(&suggested(&notes));
            assert_eq!(fingers, "12345", "a beat of {beat} ms");
        }
    }

    #[test]
    fn a_key_held_past_the_next_strikes_is_held_under_a_long_chord() {
        let mut notes = line(Hand::Right, &[&[62], &[60, 69], &[64]]);
        for (note, (on, off)) in
            notes
                .iter_mut()
                .zip([(0., 2246.), (2000., 3996.), (2000., 3996.), (2250., 3996.)])
        {
            (note.on_ms, note.off_ms) = (on, off);
        }
        // The thumb is for the lowest key, so not on the one held.
        assert_eq!(said(&suggested(&notes)), "2152");
    }

    #[test]
    fn a_grace_note_is_not_struck_over_the_note_it_follows() {
        let mut notes = melody(Hand::Right, &[72, 71, 69, 67]);
        // As Verovio plays it: near the end of the B, let go with it.
        (notes[2].on_ms, notes[2].off_ms) = (971., 996.);
        (notes[1].off_ms, notes[3].on_ms, notes[3].off_ms) = (996., 1000., 1500.);
        assert_eq!(said(&suggested(&notes)), "4321");
    }

    #[test]
    fn a_chord_moved_whole_keeps_its_fingers() {
        let fifths: [&[u8]; 3] = [&[60, 67], &[62, 69], &[64, 71]];
        assert_eq!(said(&suggested(&line(Hand::Right, &fifths))), "151515");
        let fifths: [&[u8]; 2] = [&[48, 55], &[50, 57]];
        assert_eq!(said(&suggested(&line(Hand::Left, &fifths))), "5151");
        // A major triad, then a minor one.
        let triads: [&[u8]; 2] = [&[48, 52, 55], &[50, 53, 57]];
        assert_eq!(said(&suggested(&line(Hand::Right, &triads))), "135135");
        // Triads farther apart, the hand moved for each.
        let row: [&[u8]; 4] = [&[48, 52, 55], &[53, 57, 60], &[55, 59, 62], &[48, 52, 55]];
        let left = suggested(&line(Hand::Left, &row));
        assert_eq!(said(&left), "531531531531");
        let placed = [(3, Some(2)), (6, Some(5)), (9, Some(8))];
        assert_eq!(moves(left.places(Hand::Left)), placed);
        let right = suggested(&line(Hand::Right, &row));
        assert_eq!(said(&right), "135135135135");
    }

    #[test]
    fn thirds_in_a_row_take_turns() {
        let thirds: [&[u8]; 5] = [&[60, 64], &[62, 65], &[64, 67], &[65, 69], &[67, 71]];
        assert_eq!(said(&suggested(&line(Hand::Right, &thirds))), "1324132435");
    }

    /// Those every method teaches, on each of the twelve keys, major then minor: the right hand's and
    /// the left hand's, from the lowest key up.
    #[test]
    fn plain_chords_have_the_fingers_the_methods_teach() {
        let chords: [(&[u8], &str, &str); 9] = [
            (&[0, 4, 7], "135", "531"),
            (&[0, 3, 7], "135", "531"),
            (&[4, 7, 12], "125", "531"),
            (&[3, 7, 12], "125", "531"),
            (&[7, 12, 16], "135", "521"),
            (&[7, 12, 15], "135", "521"),
            (&[4, 7, 12, 16], "1245", "5421"),
            (&[3, 7, 12, 15], "1245", "5421"),
            (&[0, 12], "15", "51"),
        ];
        for (steps, right, left) in chords {
            for root in 48..60 {
                let keys: Vec<u8> = steps.iter().map(|step| root + step).collect();
                for (hand, taught) in [(Hand::Right, right), (Hand::Left, left)] {
                    let fingers = said(&suggested(&line(hand, &[&keys])));
                    assert_eq!(fingers, taught, "{keys:?}, {hand:?}");
                }
            }
        }
    }

    #[test]
    fn the_thumb_keeps_off_the_black_keys() {
        assert_eq!(said(&suggested(&melody(Hand::Right, &[61, 63, 65]))), "234");
        // In a chord too.
        let chord = suggested(&line(Hand::Right, &[&[61, 63]]));
        assert_eq!(said(&chord), "23", "two black keys at once");
    }

    /// F sharp, G sharp and A sharp: the thumb stays out while a long finger can play them.
    #[test]
    fn three_black_keys_in_a_row_are_for_the_long_fingers() {
        let lines: [(Hand, &[u8], &str); 6] = [
            (Hand::Right, &[66, 68, 70], "234"),
            (Hand::Left, &[66, 68, 70], "432"),
            (Hand::Right, &[70, 68, 66, 68, 70], "43234"),
            (Hand::Left, &[66, 68, 70, 68, 66], "43234"),
            // Among others: 2, 1, 2 without the price of keys side by side.
            (Hand::Right, &[58, 66, 68, 70, 75], "12345"),
            (Hand::Left, &[61, 63, 66, 68, 70], "54321"),
        ];
        for (hand, keys, fingers) in lines {
            let found = said(&suggested(&melody(hand, keys)));
            assert_eq!(found, fingers, "{keys:?}, {hand:?}");
        }
    }

    #[test]
    fn no_finger_slides_from_a_black_key_to_the_one_beside_it() {
        let fingering = suggested(&melody(Hand::Left, &[61, 66, 68, 70, 77]));
        assert_eq!(said(&fingering), "54321");
    }

    /// The three neighbours of C sharp, F sharp, G sharp, A sharp, D sharp, and of B, F sharp, G sharp,
    /// A sharp: which finger takes the leap beside them is not held here.
    #[test]
    fn the_thumb_keeps_off_three_black_keys_beside_a_wide_leap() {
        let right = said(&suggested(&melody(Hand::Right, &[61, 66, 68, 70, 75])));
        assert_eq!(&right[1..4], "234", "the right hand's {right}");
    }

    #[test]
    fn the_left_thumb_keeps_off_three_black_keys_after_a_wide_leap() {
        let left = said(&suggested(&melody(Hand::Left, &[59, 66, 68, 70])));
        assert_eq!(&left[1..], "432", "the left hand's {left}");
    }

    /// E flat, B flat, G, B flat, twice: both are played. Without the price of the little finger on a
    /// black key, the thumb leaves the E flat: 2, 5, 3, 5.
    #[test]
    fn a_broken_chord_from_a_black_key_starts_with_the_thumb() {
        let broken = [63, 70, 67, 70, 63, 70, 67, 70];
        let found = said(&suggested(&melody(Hand::Right, &broken)));
        assert!(["14241424", "15351535"].contains(&&*found), "{found}");
    }

    /// E minor with its octave: from B to E, the fourth and the fifth finger are stretched.
    #[test]
    fn a_chord_takes_the_fingers_at_ease() {
        let chord = suggested(&line(Hand::Right, &[&[64, 67, 71, 76]]));
        assert_eq!(said(&chord), "1235");
    }

    /// F, G, C, G: from C to G, the fourth and the fifth finger do not reach.
    #[test]
    fn a_chord_takes_no_fingers_that_do_not_reach() {
        let chord = suggested(&line(Hand::Right, &[&[65, 67, 72, 79]]));
        assert_eq!(said(&chord), "1235");
    }

    /// C and G, F and A, then C: from the fifth finger on the C, the third does not reach the A.
    #[test]
    fn a_chord_is_taken_within_reach_of_the_one_before() {
        let row: [&[u8]; 3] = [&[60, 67], &[65, 69], &[72]];
        assert_eq!(said(&suggested(&line(Hand::Left, &row))), "51421");
    }

    #[test]
    fn a_key_struck_again_keeps_its_finger() {
        assert_eq!(said(&suggested(&melody(Hand::Right, &[60, 61, 61]))), "122");
    }

    #[test]
    fn the_little_finger_is_at_ease_in_a_chord_only() {
        assert_eq!(said(&suggested(&melody(Hand::Right, &[60, 65]))), "14");
        let chord = suggested(&line(Hand::Right, &[&[60, 65]]));
        assert_eq!(said(&chord), "25", "the same keys at once");
    }

    #[test]
    fn a_note_after_a_chord_has_a_finger_of_its_own() {
        let fingering = suggested(&line(Hand::Right, &[&[60, 62], &[63]]));
        assert_eq!(said(&fingering), "123");
    }

    #[test]
    fn a_key_held_gives_its_finger_to_no_other() {
        // The thumb is left to the lowest key, struck last, while the first is held.
        let fingering = suggested(&holding(&[62, 69, 60], 0, 4));
        assert_eq!(said(&fingering), "251");
    }

    fn here(path: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(path)
    }

    #[test]
    fn a_midi_file_has_fingers_once_its_hands_are_known() {
        let bytes = std::fs::read(here("tests/fixtures/three-voices.mid")).unwrap();
        let timeline = Timeline::from_smf(&bytes).unwrap();
        for hand in [PartHand::Right, PartHand::Left] {
            let given = timeline.with_hands(&vec![hand; timeline.parts().len()]);
            let fingering = Fingering::of(&given);
            let (plays, rests) = match hand {
                PartHand::Left => (Hand::Left, Hand::Right),
                _ => (Hand::Right, Hand::Left),
            };
            assert!(!fingering.places(plays).is_empty(), "{hand:?}");
            assert!(fingering.places(rests).is_empty(), "{hand:?}");
            let suggestions = fingering.fingers.iter().flatten();
            assert!(
                suggestions
                    .clone()
                    .all(|finger| matches!(finger, Finger::Suggested(1..=5)))
            );
            assert!(suggestions.count() > 0, "{hand:?}");
        }
    }

    /// The published piece that writes the most notes.
    const HEAVIEST: &str = "scriabin-op-8-12.mxl";

    /// The published pieces with fingers the prices were tuned on, which say less than the others.
    const TUNED_ON: [&str; 12] = [
        "beethoven-anh-5-1.mxl",
        "burgmuller-arabesque.mxl",
        "czerny-recreation-3.mxl",
        "diabelli-op-168-1.mxl",
        "duvernoy-op-176-1.mxl",
        "five-notes.musicxml",
        "hands-in-turn.musicxml",
        "handel-sarabande.mxl",
        "krieger-menuett-a-minor.mxl",
        "schumann-little-piece.mxl",
        "schumann-short-study.mxl",
        "tchaikovsky-italian-song.mxl",
    ];

    /// Those with fingers it was only measured on. A piece added since goes here, whose shares then say
    /// the change of the pieces too: never tune on it.
    const KEPT_APART: [&str; 9] = [
        "brahms-op-39-15.mxl",
        "czerny-recreation-1.mxl",
        "duvernoy-op-176-3.mxl",
        "joplin-magnetic-rag.mxl",
        "kuhlau-op-55-1.mxl",
        "lemoine-op-37-4.mxl",
        "scarlatti-k-32.mxl",
        "schumann-melody.mxl",
        "steps-and-chords.musicxml",
    ];

    /// The score of a published piece, as text.
    fn published_score(name: &str) -> String {
        let bytes = std::fs::read(here("pieces/scores").join(name)).unwrap();
        let (_, score) = crate::piece_file::read_untrusted(name, &bytes).unwrap();
        String::from_utf8(score).unwrap()
    }

    /// The notes of a published piece, as Verovio plays them.
    fn published(engraver: &Engraver, name: &str) -> Timeline {
        played(engraver, published_score(name))
    }

    fn played(engraver: &Engraver, score: String) -> Timeline {
        let engraved = engraver.engrave_score(Kind::MusicXml, score).unwrap();
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        timeline.with_fingers(&engraved.fingers)
    }

    /// How many of the fingers `timeline` writes are found again with none of them told, and of how
    /// many: of its single notes, then of its chords; once each, however often a repeat plays them.
    fn found_again(timeline: &Timeline) -> [[u32; 2]; 2] {
        let notes = timeline.notes();
        let hidden = suggested(notes);
        let shown = Fingering::of(timeline);
        let mut found = [[0; 2]; 2];
        let mut seen = std::collections::HashSet::new();
        for (index, note) in notes.iter().enumerate() {
            let Some(written) = timeline.finger(note) else {
                continue;
            };
            assert_eq!(shown.finger(index), Some(Finger::Written(written)));
            if !seen.insert(note.element) {
                continue;
            }
            let chord = notes.iter().enumerate().any(|(other, it)| {
                other != index
                    && it.hand == note.hand
                    && (it.on_ms - note.on_ms).abs() <= TOGETHER_MS
            });
            let [same, all] = &mut found[usize::from(chord)];
            *same += u32::from(hidden.finger(index).map(Finger::number) == Some(written));
            *all += 1;
        }
        for fingering in [hidden, shown] {
            assert_in_order(&fingering);
        }
        found
    }

    #[test]
    fn every_published_piece_with_fingers_is_measured() {
        let mut missing = Vec::new();
        for entry in std::fs::read_dir(here("pieces/scores")).unwrap() {
            let name = entry.unwrap().file_name().into_string().unwrap();
            let measured = TUNED_ON.contains(&&*name) || KEPT_APART.contains(&&*name);
            // `<fingering>` in MusicXML, `<fing>` in MEI.
            if !measured && published_score(&name).contains("<fing") {
                missing.push(name);
            }
        }
        assert!(missing.is_empty(), "to add to KEPT_APART: {missing:?}");
    }

    /// `score` with every tempo it says `times` as fast.
    fn at_tempo(score: &str, times: f64) -> String {
        let mut parts = score.split("tempo=\"");
        let mut faster = parts.next().unwrap().to_owned();
        assert!(score.contains("tempo=\""), "the score says no tempo");
        for part in parts {
            let (tempo, rest) = part.split_once('"').unwrap();
            let tempo = tempo.parse::<f64>().unwrap() * times;
            faster += &format!("tempo=\"{tempo}\"{rest}");
        }
        faster
    }

    /// The player's speed changes no time of the piece (`timeline.rs`); the tempo its score says does.
    /// Its grace notes and its rolled chords are as quick at any.
    #[test]
    fn a_piece_has_the_same_fingers_at_any_tempo() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        let mut changed = Vec::new();
        for name in [
            "beethoven-anh-5-1.mxl",
            "burgmuller-arabesque.mxl",
            "diabelli-op-168-1.mxl",
            "handel-sarabande.mxl",
            "schumann-short-study.mxl",
            "tchaikovsky-italian-song.mxl",
        ] {
            let score = published_score(name);
            let own = played(&engraver, score.clone());
            // With none of its own told.
            let fingers = |notes: &[Note]| suggested(notes).fingers;
            let wanted = fingers(own.notes());
            for times in [0.5, 0.8, 1.5, 2.] {
                let other = played(&engraver, at_tempo(&score, times));
                let last = |timeline: &Timeline| timeline.notes().last().unwrap().on_ms;
                let slower = last(&own) / last(&other);
                assert!(
                    (slower - times).abs() < 0.01,
                    "{name}: {slower}, not {times}"
                );
                let keys = |timeline: &Timeline| -> Vec<u8> {
                    timeline.notes().iter().map(|note| note.key).collect()
                };
                assert_eq!(keys(&own), keys(&other), "{name}, {times} as fast");
                let found = fingers(other.notes());
                let count = found.iter().zip(&wanted).filter(|(a, b)| a != b).count();
                if count > 0 {
                    changed.push(format!("{name}, {times} as fast: {count}"));
                }
            }
            // Each note let go a little earlier.
            let mut shorter = own.notes().to_vec();
            for note in &mut shorter {
                note.off_ms -= 0.05 * (note.off_ms - note.on_ms);
            }
            let found = fingers(&shorter);
            let count = found.iter().zip(&wanted).filter(|(a, b)| a != b).count();
            if count > 0 {
                changed.push(format!("{name}, let go early: {count}"));
            }
        }
        assert!(changed.is_empty(), "fingers changed: {changed:#?}");
    }

    #[test]
    fn the_fingers_the_published_pieces_write_are_found_as_often_as_before() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = Engraver::start(Some(cache.path().join("gamme")));
        // Said even when all is well: what the test captures is not shown.
        let mut out = std::io::stderr();
        let mut percents = Vec::new();
        for (names, what) in [(&TUNED_ON[..], "tuned on"), (&KEPT_APART[..], "kept apart")] {
            let mut sum = [[0; 2]; 2];
            for name in names {
                let found = found_again(&published(&engraver, name));
                writeln!(out, "{name}: single notes, chords: {found:?}").unwrap();
                for (sum, found) in sum.iter_mut().flatten().zip(found.iter().flatten()) {
                    *sum += found;
                }
            }
            writeln!(out, "{what}: single notes, chords: {sum:?}").unwrap();
            percents.extend(sum.map(|[same, all]| 100. * f64::from(same) / f64::from(all)));
        }
        let heavy = published(&engraver, HEAVIEST);
        let start = Instant::now();
        let fingering = Fingering::of(&heavy);
        let (took, count) = (start.elapsed(), heavy.notes().len());
        writeln!(out, "{HEAVIEST}: {count} notes in {took:?}").unwrap();
        assert_in_order(&fingering);

        // Tuned on, then kept apart; single notes, then chords.
        let least = [73.7, 81.6, 59.8, 68.];
        assert!(
            percents
                .iter()
                .zip(least)
                .all(|(found, least)| *found >= least),
            "at least {least:?} %, found {percents:?}"
        );
    }
}
