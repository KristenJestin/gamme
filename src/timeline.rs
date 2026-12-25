//! The notes of a piece in time, per hand, each with the measure it starts in and, for an engraved
//! piece, the engraved note it is.
//!
//! Times are milliseconds of the piece **at its own tempo** (speed 100 %): the clock (`clock.rs`)
//! scales real time into them, so nothing here knows the speed.
//!
//! - An engraved piece's timeline ([`Timeline::from_engraved`]) is read from Verovio's MIDI output
//!   (one track per staff, ties joined, repeats played through), and each of its notes is found
//!   again among the notes the timemap starts at the same moment on the same staff: the timemap
//!   names them by their engraved ids (`engraver.rs` maps a repeat's copies back), so a note
//!   played twice by a repeat is the same engraved note twice. Verovio's own
//!   `midi_values_for_element` would say it directly, but renders the whole timemap at each call.
//! - A MIDI file's ([`Timeline::from_smf`]) has its tracks, and the channels of a track, as parts.
//!
//! A note's finger is its engraved note's ([`Timeline::finger`]): written by the score, never
//! computed. A MIDI file writes none.
//!
//! Hands are given by parts: one staff, one hand, the upper staves the right; for a MIDI file, by
//! the names of its parts or their pitch. It is a guess the player can correct
//! ([`Timeline::with_hands`]), kept with the piece in the library.

use std::collections::HashMap;

use midly::{Format, MetaMessage, MidiMessage, Smf, Timing, TrackEventKind};
use serde::{Deserialize, Serialize};

use crate::engraver::Event;

/// The key a single part is split at when it is played by both hands: the middle C goes to the
/// right hand.
const MIDDLE_C: u8 = 60;

/// How far a note of Verovio's MIDI and the timemap's moment it starts at may be apart: both come
/// from the same score times, rounded differently (whole ms, whole MIDI ticks).
const SAME_MOMENT_MS: f64 = 30.;

/// How long before the timemap's start of a measure a note may sound and still be one that starts
/// it. Far less than a grace note before the barline (Verovio's sounds 29 ms before) or the
/// shortest note written.
pub const BARLINE_MS: f64 = 10.;

/// `ms` as the clock holds it, in whole microseconds (`clock.rs`): sent to a barline or stopped on
/// a note, it stands exactly there, neither just before nor just after.
fn on_the_clock(ms: f64) -> f64 {
    (ms * 1e3).round() / 1e3
}

/// Which hand plays a note: the upper staff is the right hand, the lower one the left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hand {
    Right,
    Left,
}

/// Which hand plays a part: one hand, or both, split at the middle C.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PartHand {
    Right,
    Left,
    Split,
}

impl PartHand {
    fn hand(self, key: u8) -> Hand {
        match self {
            PartHand::Right => Hand::Right,
            PartHand::Left => Hand::Left,
            PartHand::Split if key >= MIDDLE_C => Hand::Right,
            PartHand::Split => Hand::Left,
        }
    }
}

/// What the hands are given by: a staff of an engraved piece, a track (or one channel of a track)
/// of a MIDI file.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    /// "Staff 2", or a track's name ("Track 3" when it has none).
    pub name: String,
    pub hand: PartHand,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    /// MIDI key, 0–127 (60 is the middle C).
    pub key: u8,
    pub velocity: u8,
    pub on_ms: f64,
    pub off_ms: f64,
    pub hand: Hand,
    /// Its part, in [`Timeline::parts`].
    pub part: u16,
    /// The measure it starts in, in the order of play (see [`Timeline::measure_at`]).
    pub measure: u32,
    /// The engraved note it is ([`Timeline::element`]); none for a MIDI file.
    pub element: Option<u32>,
}

/// What an engraved note is: its staff (`@n`, from 1) and the key its score has it played on, its
/// accidental and an 8va counted, which is how the notes of a chord are told apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Written {
    pub staff: u16,
    pub key: Option<u8>,
    /// How many keys more an 8va that `key` does not count may move it (fewer when negative); 0 for
    /// none. What is played says whether it does.
    pub octave: i8,
}

impl Written {
    /// The key of `pname` (`c` to `b`) in `oct` (4 holds the middle C), without accidental.
    pub fn key(pname: &str, oct: &str) -> Option<u8> {
        let step = match pname {
            "c" => 0,
            "d" => 2,
            "e" => 4,
            "f" => 5,
            "g" => 7,
            "a" => 9,
            "b" => 11,
            _ => return None,
        };
        let oct: i32 = oct.parse().ok()?;
        u8::try_from(12 * (oct + 1) + step)
            .ok()
            .filter(|&key| key < 128)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    /// Sorted by `on_ms`.
    notes: Vec<Note>,
    /// Start of each measure, in order; never empty, the first is 0.
    measures: Vec<f64>,
    duration_ms: f64,
    parts: Vec<Part>,
    /// The engraved notes' ids, by [`Note::element`].
    elements: Vec<String>,
    /// The engraved notes' fingers, by [`Note::element`]; empty when the score writes none.
    fingers: Vec<Option<u8>>,
    /// From when each length of a beat is, by time, in ms; empty when nothing says one.
    beats: Vec<(f64, f64)>,
}

impl Timeline {
    /// `notes` in any order, `measures` the start of each measure (a measure starting at 0 is
    /// added when none does), `duration_ms` at least as long as the last note. Each note's
    /// measure is found here. Every time is rounded as the clock holds it.
    pub fn new(notes: Vec<Note>, measures: Vec<f64>, duration_ms: f64) -> Self {
        Self::with_parts(notes, measures, duration_ms, Vec::new(), Vec::new())
    }

    fn with_parts(
        mut notes: Vec<Note>,
        mut measures: Vec<f64>,
        duration_ms: f64,
        parts: Vec<Part>,
        elements: Vec<String>,
    ) -> Self {
        for note in &mut notes {
            note.on_ms = on_the_clock(note.on_ms);
            note.off_ms = on_the_clock(note.off_ms);
        }
        for start in &mut measures {
            *start = on_the_clock(*start);
        }
        notes.sort_by(|a, b| a.on_ms.total_cmp(&b.on_ms).then(a.key.cmp(&b.key)));
        measures.sort_by(f64::total_cmp);
        if measures.first().is_none_or(|&first| first > 0.) {
            measures.insert(0, 0.);
        }
        let last = notes.iter().map(|note| note.off_ms).fold(0., f64::max);
        let mut timeline = Self {
            notes,
            measures,
            duration_ms: on_the_clock(duration_ms).max(last),
            parts,
            elements,
            fingers: Vec::new(),
            beats: Vec::new(),
        };
        for index in 0..timeline.notes.len() {
            let measure = timeline.measure_at(timeline.notes[index].on_ms);
            timeline.notes[index].measure = u32::try_from(measure).unwrap_or(u32::MAX);
        }
        timeline
    }

    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    pub fn duration_ms(&self) -> f64 {
        self.duration_ms
    }

    pub fn measure_count(&self) -> usize {
        self.measures.len()
    }

    /// Where measure `index` (0 is the first) starts.
    pub fn measure_start_ms(&self, index: usize) -> Option<f64> {
        self.measures.get(index).copied()
    }

    /// The measure `ms` falls in: the last one starting at or before it.
    pub fn measure_at(&self, ms: f64) -> usize {
        self.measures
            .partition_point(|&start| start <= ms)
            .saturating_sub(1)
    }

    /// How long a beat is at `ms`, in ms, as the bar there is counted; none when nothing says it.
    pub fn beat_ms(&self, ms: f64) -> Option<f64> {
        // A bar may start a little before what it changes.
        let next = self
            .beats
            .partition_point(|&(from, _)| from <= ms + BARLINE_MS);
        let &(_, beat) = self.beats.get(next.saturating_sub(1))?;
        Some(beat)
    }

    /// The same piece, its beats as long as `beats` says, from when.
    pub fn with_beats(mut self, beats: Vec<(f64, f64)>) -> Self {
        self.beats = beats;
        self
    }

    /// The parts the hands are given by, in the order of the score or the file.
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }

    /// The id of the engraved note `note` is, for an engraved piece.
    pub fn element(&self, note: &Note) -> Option<&str> {
        self.elements
            .get(note.element? as usize)
            .map(String::as_str)
    }

    /// The same piece with the fingers its score writes (`Engraved::fingers`), by the ids of its
    /// engraved notes.
    pub fn with_fingers(mut self, fingers: &HashMap<String, u8>) -> Self {
        self.fingers = self
            .elements
            .iter()
            .map(|id| fingers.get(id).copied())
            .collect();
        self
    }

    /// The finger the score writes on `note`, 1 (the thumb) to 5, if it writes one. A note played
    /// again by a repeat has the same; notes tied are one, with the finger of the first.
    pub fn finger(&self, note: &Note) -> Option<u8> {
        *self.fingers.get(note.element? as usize)?
    }

    /// Which hands have notes: the right one, the left one.
    pub fn hands_with_notes(&self) -> [bool; 2] {
        [Hand::Right, Hand::Left].map(|hand| self.notes.iter().any(|note| note.hand == hand))
    }

    /// Each part's hand, in the order of [`Timeline::parts`].
    pub fn hands(&self) -> Vec<PartHand> {
        self.parts.iter().map(|part| part.hand).collect()
    }

    /// The same piece with its parts given to `hands` (one per part, in order); a list that does
    /// not fit the parts (a file changed since it was made) changes nothing.
    pub fn with_hands(&self, hands: &[PartHand]) -> Self {
        let mut timeline = self.clone();
        if hands.len() != timeline.parts.len() {
            return timeline;
        }
        for (part, &hand) in timeline.parts.iter_mut().zip(hands) {
            part.hand = hand;
        }
        for note in &mut timeline.notes {
            if let Some(part) = timeline.parts.get(usize::from(note.part)) {
                note.hand = part.hand.hand(note.key);
            }
        }
        timeline
    }

    /// Reads a Standard MIDI File, a piece of its own.
    ///
    /// - Tempo changes and time signatures of every track count (the measures follow them).
    /// - Each track holding notes is a part, each of its channels one when it has several (a
    ///   piano on one track, its hands on two channels). Their hands are guessed: a track named
    ///   for a hand is that hand; the others are split where their average keys are furthest
    ///   apart, the higher ones the right hand. A file with one part is split at the middle C.
    /// - The pedal and the drums (channel 10) are ignored.
    pub fn from_smf(bytes: &[u8]) -> Result<Self, String> {
        let read = Read::parse(bytes)?;
        let mut keys: Vec<(usize, u8)> = read.notes.iter().map(|n| (n.track, n.channel)).collect();
        keys.sort_unstable();
        keys.dedup();
        let mut tracks: Vec<usize> = keys.iter().map(|&(track, _)| track).collect();
        tracks.dedup();
        let names: Vec<Option<String>> = keys
            .iter()
            .map(|&(track, channel)| {
                let several = keys.iter().filter(|key| key.0 == track).count() > 1;
                let name = read.names.get(&track).cloned();
                match (name, several) {
                    (Some(name), false) => Some(name),
                    (Some(name), true) => Some(format!("{name}, channel {}", channel + 1)),
                    (None, _) => None,
                }
            })
            .collect();
        let part_of = |note: &Raw| {
            keys.binary_search(&(note.track, note.channel))
                .expect("every note's part is listed") as u16
        };
        let means: Vec<f64> = (0..keys.len())
            .map(|part| {
                let (sum, count) = read
                    .notes
                    .iter()
                    .filter(|note| usize::from(part_of(note)) == part)
                    .fold((0., 0.), |(sum, count), note| {
                        (sum + f64::from(note.key), count + 1.)
                    });
                sum / count
            })
            .collect();
        let hands = guess_hands(&names, &means);
        let parts: Vec<Part> = keys
            .iter()
            .zip(names)
            .zip(&hands)
            .map(|((&(track, channel), name), &hand)| Part {
                name: name.unwrap_or_else(|| {
                    let ordinal = tracks.iter().position(|&t| t == track).unwrap_or(0) + 1;
                    let several = keys.iter().filter(|key| key.0 == track).count() > 1;
                    match several {
                        true => format!("Track {ordinal}, channel {}", channel + 1),
                        false => format!("Track {ordinal}"),
                    }
                }),
                hand,
            })
            .collect();

        let notes = read
            .notes
            .iter()
            .map(|note| {
                let part = part_of(note);
                Note {
                    key: note.key,
                    velocity: note.velocity,
                    on_ms: read.tempo.ms(note.start),
                    off_ms: read.tempo.ms(note.end),
                    hand: hands[usize::from(part)].hand(note.key),
                    part,
                    measure: 0,
                    element: None,
                }
            })
            .collect();

        // The piece ends with its last note, not with a track's trailing silence.
        let last_note_tick = read.notes.iter().map(|note| note.end).max().unwrap_or(0);
        let measures = measure_ticks(
            read.ticks_per_beat,
            read.signatures.clone(),
            last_note_tick.max(1),
        )?
        .into_iter()
        .map(|tick| read.tempo.ms(tick))
        .collect();
        Ok(Self::with_parts(
            notes,
            measures,
            read.tempo.ms(read.end_tick),
            parts,
            Vec::new(),
        )
        .with_beats(read.beats()))
    }

    /// The timeline of an engraved piece: `midi` is Verovio's MIDI output for it, `events` its
    /// timemap (ids mapped back to the engraved notes), `written` what each engraved note is
    /// written as. The measures are the timemap's, in the order of play.
    pub fn from_engraved(
        midi: &[u8],
        events: &[Event],
        written: &HashMap<String, Written>,
    ) -> Result<Self, String> {
        let mut read = Read::parse(midi).map_err(|error| format!("Verovio's MIDI: {error}"))?;
        // Verovio writes staff n on track n.
        let mut staves: Vec<usize> = read.notes.iter().map(|note| note.track).collect();
        staves.sort_unstable();
        staves.dedup();
        let mean = {
            let keys: Vec<f64> = read.notes.iter().map(|n| f64::from(n.key)).collect();
            keys.iter().sum::<f64>() / keys.len().max(1) as f64
        };
        let parts: Vec<Part> = staves
            .iter()
            .enumerate()
            .map(|(index, staff)| Part {
                name: format!("Staff {staff}"),
                hand: staff_hand(index, staves.len(), mean),
            })
            .collect();

        // The engraved notes each moment of the timemap starts.
        let mut elements: Vec<String> = Vec::new();
        let mut element_of: HashMap<&str, u32> = HashMap::new();
        let mut onsets: Vec<Onset> = Vec::new();
        // Those an 8va may move, with where to.
        let mut movable: Vec<(usize, Option<u8>)> = Vec::new();
        // The onset each engraved note sounding now came from.
        let mut held: HashMap<&str, usize> = HashMap::new();
        for event in events {
            for id in &event.off {
                if let Some(onset) = held.remove(id.as_str()) {
                    onsets[onset].until = Some(event.tstamp);
                }
            }
            for id in &event.on {
                let Some(found) = written.get(id) else {
                    continue;
                };
                let element = *element_of.entry(id).or_insert_with(|| {
                    elements.push(id.clone());
                    (elements.len() - 1) as u32
                });
                held.insert(id, onsets.len());
                if found.octave != 0 {
                    let moved = found
                        .key
                        .and_then(|key| key.checked_add_signed(found.octave));
                    movable.push((onsets.len(), moved));
                }
                onsets.push(Onset {
                    at: event.tstamp,
                    until: None,
                    staff: usize::from(found.staff),
                    key: found.key,
                    element,
                });
            }
        }

        // Verovio cuts the times of its MIDI to the tick before, but not those of its timemap. A
        // barline may fall between two ticks, past a repeat sign inside a measure (on a 64th note,
        // say): its notes are then up to a tick early, which in a slow piece is more than
        // `BARLINE_MS`. They are put back on it.
        let barlines: Vec<(f64, f64)> = events
            .iter()
            .filter(|event| event.measure_on.is_some())
            .map(|event| (event.qstamp * read.ticks_per_beat as f64, event.tstamp))
            .collect();
        read.tempo = read.tempo.on_barlines(&barlines);
        let struck_at = |note: &Raw| {
            let tick = note.start;
            let on = read.tempo.ms(tick);
            let next = barlines.partition_point(|&(at, _)| at < tick as f64);
            let Some(&(at, barline)) = barlines.get(next) else {
                return on;
            };
            // A whole tick before is another moment: a grace note, in the slowest pieces.
            let cut = at - (tick as f64) < 1. - 1e-6;
            let early = barline - on;
            // No more than a tick and the timemap's rounding is made up for.
            let most = read.tempo.ms(tick + 1) - on + 1.;
            // The shortest notes may be over by then.
            let sounds = barline < read.tempo.ms(note.end);
            match cut && early > BARLINE_MS && early <= most && sounds {
                true => barline,
                false => on,
            }
        };
        let times: Vec<(f64, f64)> = read
            .notes
            .iter()
            .map(|note| (struck_at(note), read.tempo.ms(note.end)))
            .collect();
        let struck = |onset: &Onset, key: Option<u8>| {
            read.notes.iter().zip(&times).any(|(note, &(on, _))| {
                note.track == onset.staff
                    && Some(note.key) == key
                    && (on - onset.at).abs() <= SAME_MOMENT_MS
            })
        };
        // Whether an 8va moves its notes is read from what is struck: those of a moment move
        // together when some are struck where it puts them, and no fewer than are as written.
        let mut votes: HashMap<(u64, usize), (u32, u32)> = HashMap::new();
        for &(index, moved) in &movable {
            let onset = &onsets[index];
            let vote = votes.entry((onset.at.to_bits(), onset.staff)).or_default();
            vote.0 += u32::from(struck(onset, moved));
            vote.1 += u32::from(struck(onset, onset.key));
        }
        for (index, moved) in movable {
            let onset = &mut onsets[index];
            let (there, written) = votes[&(onset.at.to_bits(), onset.staff)];
            if there > 0 && there >= written {
                onset.key = moved;
            }
        }
        onsets.sort_by(|a, b| a.at.total_cmp(&b.at));

        // Every pairing of a MIDI note with an engraved note of its staff starting with it, the
        // nearest in pitch first: a note tied from before starts in the timemap but not in the
        // MIDI, and must not take a chord's other note. Two voices on one key are told apart by how
        // long they hold it.
        let mut pairs: Vec<(u32, u64, u64, usize, usize)> = Vec::new();
        for (index, (note, &(on, off))) in read.notes.iter().zip(&times).enumerate() {
            let from = onsets.partition_point(|onset| onset.at < on - SAME_MOMENT_MS);
            for (at, onset) in onsets.iter().enumerate().skip(from) {
                if onset.at > on + SAME_MOMENT_MS {
                    break;
                }
                if onset.staff != note.track {
                    continue;
                }
                let pitch = onset
                    .key
                    .map_or(u32::from(u8::MAX), |key| u32::from(key.abs_diff(note.key)));
                let apart = ((onset.at - on).abs() * 1e3) as u64;
                let held = onset
                    .until
                    .map_or(u64::MAX, |until| ((until - off).abs() * 1e3) as u64);
                pairs.push((pitch, apart, held, index, at));
            }
        }
        pairs.sort_unstable();
        let mut element_of_note: Vec<Option<u32>> = vec![None; read.notes.len()];
        let mut taken = vec![false; onsets.len()];
        for (_, _, _, note, onset) in pairs {
            if element_of_note[note].is_none() && !taken[onset] {
                element_of_note[note] = Some(onsets[onset].element);
                taken[onset] = true;
            }
        }

        // A measure starts with the first of the notes on its barline: the timemap's moment, rounded
        // apart from theirs, may come just after, and they would be of the measure before.
        let mut struck: Vec<f64> = times.iter().map(|&(on, _)| on).collect();
        struck.sort_by(f64::total_cmp);
        let measures = events
            .iter()
            .filter(|event| event.measure_on.is_some())
            .map(|event| {
                let near = struck.partition_point(|&on| on < event.tstamp - BARLINE_MS);
                struck
                    .get(near)
                    .map_or(event.tstamp, |&on| on.min(event.tstamp))
            })
            .collect();

        let notes = read
            .notes
            .iter()
            .zip(&times)
            .zip(element_of_note)
            .map(|((note, &(on_ms, off_ms)), element)| {
                let part = staves
                    .binary_search(&note.track)
                    .expect("every note's staff is listed");
                Note {
                    key: note.key,
                    velocity: note.velocity,
                    on_ms,
                    off_ms,
                    hand: parts[part].hand.hand(note.key),
                    part: part as u16,
                    measure: 0,
                    element,
                }
            })
            .collect();
        let duration = events.last().map_or(0., |event| event.tstamp);
        let timeline = Self::with_parts(notes, measures, duration, parts, elements);
        Ok(timeline.with_beats(read.beats()))
    }
}

/// An engraved note starting at a moment of the timemap.
struct Onset {
    at: f64,
    /// When it stops, if the timemap says.
    until: Option<f64>,
    staff: usize,
    key: Option<u8>,
    element: u32,
}

/// The hand of the staff at `index` of `count`: the upper half of the staves is the right hand
/// (the middle one too, when there is one); a lone staff is the hand its notes lie under.
fn staff_hand(index: usize, count: usize, mean_key: f64) -> PartHand {
    match count {
        1 if mean_key >= f64::from(MIDDLE_C) => PartHand::Right,
        1 => PartHand::Left,
        _ if index < count.div_ceil(2) => PartHand::Right,
        _ => PartHand::Left,
    }
}

/// The hand a part's name says, if it says one ("Piano RH", "Left hand", "Bass").
fn named_hand(name: &str) -> Option<PartHand> {
    let lower = name.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    // "R.H." is two words.
    let pairs: Vec<String> = words.windows(2).map(|pair| pair.concat()).collect();
    let says = |names: &[&str]| {
        words.iter().any(|word| names.contains(word))
            || pairs.iter().any(|pair| names.contains(&pair.as_str()))
    };
    if says(&["right", "rh", "treble"]) {
        Some(PartHand::Right)
    } else if says(&["left", "lh", "bass"]) {
        Some(PartHand::Left)
    } else {
        None
    }
}

/// The hands of a MIDI file's parts, from their names when they say one, from their average
/// keys otherwise (see [`Timeline::from_smf`]).
fn guess_hands(names: &[Option<String>], means: &[f64]) -> Vec<PartHand> {
    if means.len() == 1 {
        return vec![
            names[0]
                .as_deref()
                .and_then(named_hand)
                .unwrap_or(PartHand::Split),
        ];
    }
    let mut order: Vec<usize> = (0..means.len()).collect();
    order.sort_by(|&a, &b| means[a].total_cmp(&means[b]));
    // The rank in `order` the right hand starts at: after the widest gap.
    let split = (1..order.len())
        .max_by(|&a, &b| {
            let gap = |i: usize| means[order[i]] - means[order[i - 1]];
            gap(a).total_cmp(&gap(b))
        })
        .unwrap_or(0);
    (0..means.len())
        .map(|part| {
            let by_pitch = match order.iter().position(|&p| p == part) {
                Some(rank) if rank >= split => PartHand::Right,
                _ => PartHand::Left,
            };
            names[part]
                .as_deref()
                .and_then(named_hand)
                .unwrap_or(by_pitch)
        })
        .collect()
}

/// A Standard MIDI File's notes, by track and channel, with what times them.
struct Read {
    notes: Vec<Raw>,
    tempo: TempoMap,
    ticks_per_beat: u64,
    signatures: Vec<(u64, u32, u32)>,
    end_tick: u64,
    /// Each track's name, by its index in the file.
    names: HashMap<usize, String>,
}

struct Raw {
    /// Its index in the file.
    track: usize,
    channel: u8,
    key: u8,
    velocity: u8,
    start: u64,
    end: u64,
}

impl Read {
    fn parse(bytes: &[u8]) -> Result<Self, String> {
        let smf = Smf::parse(bytes).map_err(|e| format!("not a MIDI file: {e}"))?;
        let Timing::Metrical(ticks_per_beat) = smf.header.timing else {
            return Err("MIDI files timed in SMPTE frames are not supported".into());
        };
        let ticks_per_beat = u64::from(ticks_per_beat.as_int());
        if ticks_per_beat == 0 {
            return Err("MIDI file with no ticks per beat".into());
        }

        // Format 2 holds independent songs: only the first is read.
        let tracks = match smf.header.format {
            Format::Sequential => &smf.tracks[..smf.tracks.len().min(1)],
            _ => &smf.tracks[..],
        };

        let mut tempi: Vec<(u64, u32)> = Vec::new();
        let mut signatures: Vec<(u64, u32, u32)> = Vec::new();
        let mut notes: Vec<Raw> = Vec::new();
        let mut names = HashMap::new();
        let mut end_tick = 0;
        for (index, track) in tracks.iter().enumerate() {
            let mut tick = 0u64;
            let mut open: Vec<(u8, u8, u64, u8)> = Vec::new(); // (channel, key, tick, velocity)
            for event in track {
                tick += u64::from(event.delta.as_int());
                match event.kind {
                    TrackEventKind::Meta(MetaMessage::Tempo(micros)) => {
                        tempi.push((tick, micros.as_int().max(1)));
                    }
                    // A power above 15 would overflow, and no music needs it.
                    TrackEventKind::Meta(MetaMessage::TimeSignature(num, power, _, _))
                        if num > 0 && power <= 15 =>
                    {
                        signatures.push((tick, u32::from(num), 1 << power));
                    }
                    TrackEventKind::Meta(MetaMessage::TrackName(name)) => {
                        let name = String::from_utf8_lossy(name).trim().to_owned();
                        if !name.is_empty() {
                            names.entry(index).or_insert(name);
                        }
                    }
                    TrackEventKind::Midi {
                        channel,
                        message: MidiMessage::NoteOn { key, vel },
                    } if vel.as_int() > 0 && channel.as_int() != 9 => {
                        open.push((channel.as_int(), key.as_int(), tick, vel.as_int()));
                    }
                    TrackEventKind::Midi {
                        channel,
                        message: MidiMessage::NoteOff { key, .. } | MidiMessage::NoteOn { key, .. },
                    } => {
                        // The oldest note still sounding on this key ends.
                        let found = open
                            .iter()
                            .position(|o| o.0 == channel.as_int() && o.1 == key.as_int());
                        if let Some(at) = found {
                            let (channel, key, start, velocity) = open.remove(at);
                            notes.push(Raw {
                                track: index,
                                channel,
                                key,
                                velocity,
                                start,
                                end: tick,
                            });
                        }
                    }
                    _ => {}
                }
            }
            // A note never released ends with its track.
            for (channel, key, start, velocity) in open {
                notes.push(Raw {
                    track: index,
                    channel,
                    key,
                    velocity,
                    start,
                    end: tick,
                });
            }
            end_tick = end_tick.max(tick);
        }
        notes.retain(|note| note.end > note.start);
        Ok(Self {
            notes,
            tempo: TempoMap::new(ticks_per_beat, tempi),
            ticks_per_beat,
            signatures,
            end_tick,
            names,
        })
    }

    /// From when each length of a beat is, in ms: it changes with the tempo and the time signature.
    fn beats(&self) -> Vec<(f64, f64)> {
        let mut signatures = self.signatures.clone();
        signatures.sort_by_key(|&(tick, ..)| tick);
        let changes = self.tempo.segments.iter().map(|&(tick, ..)| tick);
        let mut changes: Vec<u64> = changes
            .chain(signatures.iter().map(|&(tick, ..)| tick))
            .collect();
        changes.sort_unstable();
        changes.dedup();
        let beat = |tick: u64| {
            let signed = signatures.partition_point(|&(at, ..)| at <= tick);
            let signed = signed.checked_sub(1).map(|at| signatures[at]);
            let (num, den) = signed.map_or((4, 4), |(_, num, den)| (num, den));
            (
                self.tempo.ms(tick),
                self.tempo.quarter_ms(tick) * quarters(num, den),
            )
        };
        changes.into_iter().map(beat).collect()
    }
}

/// How many quarter notes a beat of the time signature `num` over `den` is: 6/8, 9/8 and their like are
/// counted by three of their notes.
fn quarters(num: u32, den: u32) -> f64 {
    let by_three = num > 3 && num.is_multiple_of(3) && den >= 8;
    let notes = if by_three { 3. } else { 1. };
    notes * 4. / f64::from(den)
}

/// Ticks to milliseconds, through the tempo changes.
struct TempoMap {
    ticks_per_beat: u64,
    /// `(tick, ms at that tick, microseconds per beat from it)`, by tick; one may be between two
    /// ([`TempoMap::on_barlines`]).
    segments: Vec<(f64, f64, u32)>,
}

impl TempoMap {
    fn new(ticks_per_beat: u64, mut tempi: Vec<(u64, u32)>) -> Self {
        tempi.sort_by_key(|&(tick, _)| tick);
        let tempi = tempi
            .into_iter()
            .map(|(tick, micros)| (tick as f64, micros));
        Self::of(ticks_per_beat, tempi)
    }

    /// `tempi` in order.
    fn of(ticks_per_beat: u64, tempi: impl Iterator<Item = (f64, u32)>) -> Self {
        let mut segments = vec![(0., 0., 500_000)]; // 120 beats a minute until told otherwise
        for (tick, micros) in tempi {
            let &(from, ms, current) = segments.last().expect("one segment at least");
            let at = ms + (tick - from) * f64::from(current) / ticks_per_beat as f64 / 1e3;
            if tick == from {
                segments.pop();
            }
            segments.push((tick, at, micros));
        }
        Self {
            ticks_per_beat,
            segments,
        }
    }

    /// The map with the tempi that change on `barlines` (their ticks and their times in the timemap)
    /// put back on them. Verovio cuts them to the tick before, but not those of its timemap: the two
    /// would tell different times from there on. A piece timed again by `engraver.rs` has them cut in
    /// both: the map kept is the one that tells the barlines' times best.
    fn on_barlines(self, barlines: &[(f64, f64)]) -> Self {
        let changes = self.segments.iter().map(|&(tick, _, micros)| {
            let next = barlines.partition_point(|&(at, _)| at < tick);
            let cut = barlines.get(next).filter(|&&(at, _)| at - tick < 1. - 1e-6);
            (cut.map_or(tick, |&(at, _)| at), micros)
        });
        let put_back = Self::of(self.ticks_per_beat, changes);
        let apart = |map: &Self| -> f64 {
            let apart = barlines.iter().map(|&(at, ms)| (map.ms_at(at) - ms).abs());
            apart.sum()
        };
        match apart(&put_back) < apart(&self) {
            true => put_back,
            false => self,
        }
    }

    fn ms(&self, tick: u64) -> f64 {
        self.ms_at(tick as f64)
    }

    /// `tick` may be between two.
    fn ms_at(&self, tick: f64) -> f64 {
        let after = self.segments.partition_point(|s| s.0 <= tick);
        let (from, ms, micros) = self.segments[after.max(1) - 1];
        ms + (tick - from) * f64::from(micros) / self.ticks_per_beat as f64 / 1e3
    }

    /// How long a quarter note is at `tick`.
    fn quarter_ms(&self, tick: u64) -> f64 {
        let at = self.segments.partition_point(|s| s.0 <= tick) - 1;
        f64::from(self.segments[at].2) / 1e3
    }
}

/// More measures than any piece has: a file that asks for more (a tiny measure over a long
/// silence) is refused rather than filling the memory.
const MAX_MEASURES: usize = 100_000;

/// The tick each measure starts at, up to the one holding `end`. A time signature takes effect at
/// the barline that follows it, as scores are written.
fn measure_ticks(
    ticks_per_beat: u64,
    mut signatures: Vec<(u64, u32, u32)>,
    end: u64,
) -> Result<Vec<u64>, String> {
    signatures.sort_by_key(|&(tick, ..)| tick);
    let (mut num, mut den) = (4, 4);
    let mut next_signature = 0;
    let mut starts = vec![0];
    let mut tick = 0;
    loop {
        while let Some(&(at, n, d)) = signatures.get(next_signature)
            && at <= tick
        {
            (num, den) = (n, d);
            next_signature += 1;
        }
        tick += (ticks_per_beat * 4 * u64::from(num) / u64::from(den)).max(1);
        if tick >= end {
            return Ok(starts);
        }
        if starts.len() >= MAX_MEASURES {
            return Err(format!("more than {MAX_MEASURES} measures"));
        }
        starts.push(tick);
    }
}

/// A timeline for the tests of this module and of the ones that read it.
#[cfg(test)]
pub mod testing {
    use super::Timeline;
    use crate::engraver::{Engraved, Engraver};

    /// `round-and-back.musicxml` at 116 quarters a minute: no measure starts on a whole ms, and
    /// Verovio's timemap and its MIDI round apart.
    pub fn engraved_apart() -> Engraved {
        let folder = tempfile::tempdir().unwrap();
        let score = include_str!("../tests/fixtures/round-and-back.musicxml");
        let slower = score.replace("tempo=\"120\"", "tempo=\"116\"");
        assert_ne!(score, slower);
        let piece = folder.path().join("slower.musicxml");
        std::fs::write(&piece, slower).unwrap();
        let engraver = Engraver::start(Some(folder.path().join("gamme")));
        engraver.engrave(&piece).unwrap()
    }

    /// `slow-upbeat.musicxml`: a repeat sign inside a measure, on a very short note of a slow piece.
    pub fn cut_inside_a_measure() -> Timeline {
        timeline_of(include_str!("../tests/fixtures/slow-upbeat.musicxml"))
    }

    /// `tempo-between-ticks.musicxml`: the same measures, the tempo changing on barlines that fall
    /// between two ticks.
    pub fn tempo_between_ticks() -> Timeline {
        timeline_of(include_str!(
            "../tests/fixtures/tempo-between-ticks.musicxml"
        ))
    }

    /// `tempo-between-ticks.musicxml` with a tempo inside its first measure too: `engraver.rs` times it
    /// again, each tempo from the tick before its barline.
    pub fn engraved_timed_again() -> Engraved {
        let score = include_str!("../tests/fixtures/tempo-between-ticks.musicxml");
        let second = "<note><pitch><step>D</step><octave>5</octave></pitch>";
        let slower = r#"<direction><direction-type><words>slower</words></direction-type><sound tempo="30"/></direction>"#;
        assert_eq!(score.matches(second).count(), 1);
        engraved_of(&score.replace(second, &format!("{slower}{second}")))
    }

    fn timeline_of(score: &str) -> Timeline {
        let engraved = engraved_of(score);
        Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap()
    }

    fn engraved_of(score: &str) -> Engraved {
        let folder = tempfile::tempdir().unwrap();
        let piece = folder.path().join("score.musicxml");
        std::fs::write(&piece, score).unwrap();
        let engraver = Engraver::start(Some(folder.path().join("gamme")));
        engraver.engrave(&piece).unwrap()
    }

    /// Measures of 2 s, each hand on a track of its own: its parts can be given to other hands. The right
    /// one plays 73, 74 and 75 on the last three beats of each, the left one two octaves lower.
    pub fn in_parts(measures: usize) -> Timeline {
        // 480 ticks a beat, of 500 ms; each delta on two bytes.
        let delta = |ticks: u16| [0x80 | (ticks >> 7) as u8, (ticks & 0x7f) as u8];
        let mut file = b"MThd\0\0\0\x06\0\x01\0\x02\x01\xe0".to_vec();
        for key in [72, 48] {
            let mut track = Vec::new();
            let mut wait = 0;
            for beat in 0..measures * 4 {
                if beat % 4 == 0 {
                    wait += 480;
                    continue;
                }
                let key = key + (beat % 4) as u8;
                track.extend(delta(wait));
                track.extend([0x90, key, 90]);
                track.extend(delta(384));
                track.extend([0x80, key, 0]);
                wait = 96;
            }
            track.extend(delta(wait));
            track.extend([0xff, 0x2f, 0]);
            file.extend(b"MTrk");
            file.extend((track.len() as u32).to_be_bytes());
            file.extend(track);
        }
        Timeline::from_smf(&file).unwrap()
    }

    pub fn rounded_apart() -> Timeline {
        let engraved = engraved_apart();
        Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap()
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use midly::num::{u4, u7, u15, u24, u28};
    use midly::{Header, TrackEvent};

    use super::*;

    const PPQ: u16 = 480;

    fn meta(delta: u32, message: MetaMessage<'static>) -> TrackEvent<'static> {
        TrackEvent {
            delta: u28::new(delta),
            kind: TrackEventKind::Meta(message),
        }
    }

    fn note(delta: u32, key: u8, on: bool) -> TrackEvent<'static> {
        note_on_channel(delta, key, on, 0)
    }

    fn note_on_channel(delta: u32, key: u8, on: bool, channel: u8) -> TrackEvent<'static> {
        let (key, vel) = (u7::new(key), u7::new(if on { 80 } else { 0 }));
        TrackEvent {
            delta: u28::new(delta),
            kind: TrackEventKind::Midi {
                channel: u4::new(channel),
                message: if on {
                    MidiMessage::NoteOn { key, vel }
                } else {
                    MidiMessage::NoteOff { key, vel }
                },
            },
        }
    }

    fn named(name: &'static str) -> TrackEvent<'static> {
        meta(0, MetaMessage::TrackName(name.as_bytes()))
    }

    fn smf(tracks: Vec<Vec<TrackEvent<'static>>>) -> Vec<u8> {
        let mut smf = Smf::new(Header::new(
            Format::Parallel,
            Timing::Metrical(u15::new(PPQ)),
        ));
        smf.tracks = tracks;
        let mut bytes = Vec::new();
        smf.write_std(&mut bytes).expect("a valid file");
        bytes
    }

    fn tempo(micros: u32) -> MetaMessage<'static> {
        MetaMessage::Tempo(u24::new(micros))
    }

    fn fixture(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    /// Two measures of 4/4 at 120 beats a minute (2 s each): a quarter-note C on each beat of the
    /// first, and a whole-note A in the second, then a left-hand track with a whole-note C.
    fn two_measures() -> Vec<u8> {
        let beat = u32::from(PPQ);
        let mut right = vec![
            meta(0, tempo(500_000)),
            meta(0, MetaMessage::TimeSignature(4, 2, 24, 8)),
        ];
        for _ in 0..4 {
            right.push(note(0, 72, true));
            right.push(note(beat, 72, false));
        }
        right.push(note(0, 81, true));
        right.push(note(beat * 4, 81, false));
        let left = vec![note(0, 48, true), note(beat * 8, 48, false)];
        smf(vec![right, left])
    }

    fn hands_of(timeline: &Timeline) -> Vec<(u8, Hand)> {
        timeline.notes().iter().map(|n| (n.key, n.hand)).collect()
    }

    #[test]
    fn notes_get_their_time_at_the_pieces_own_tempo() {
        let timeline = Timeline::from_smf(&two_measures()).unwrap();
        let right: Vec<_> = timeline
            .notes()
            .iter()
            .filter(|n| n.hand == Hand::Right)
            .collect();
        assert_eq!(right.len(), 5);
        assert_eq!(right[0].on_ms, 0.);
        assert_eq!(right[0].off_ms, 500.);
        assert_eq!(right[3].on_ms, 1500.);
        assert_eq!(
            (right[4].key, right[4].on_ms, right[4].off_ms),
            (81, 2000., 4000.)
        );
        assert_eq!(timeline.duration_ms(), 4000.);
    }

    #[test]
    fn each_note_knows_its_measure() {
        let timeline = Timeline::from_smf(&two_measures()).unwrap();
        let measures: Vec<_> = timeline
            .notes()
            .iter()
            .map(|n| (n.key, n.measure))
            .collect();
        assert_eq!(
            measures,
            [(48, 0), (72, 0), (72, 0), (72, 0), (72, 0), (81, 1)]
        );
    }

    #[test]
    fn of_two_tracks_the_higher_is_the_right_hand_whatever_their_order() {
        let timeline = Timeline::from_smf(&two_measures()).unwrap();
        assert_eq!(
            timeline.parts(),
            [
                Part {
                    name: "Track 1".into(),
                    hand: PartHand::Right
                },
                Part {
                    name: "Track 2".into(),
                    hand: PartHand::Left
                }
            ]
        );
        // The left hand first in the file.
        let beat = u32::from(PPQ);
        let bytes = smf(vec![
            vec![note(0, 40, true), note(beat, 40, false)],
            vec![note(0, 76, true), note(beat, 76, false)],
        ]);
        let timeline = Timeline::from_smf(&bytes).unwrap();
        assert_eq!(hands_of(&timeline), [(40, Hand::Left), (76, Hand::Right)]);
    }

    /// `three-voices.mid`: a conductor track, then a bass, a melody and an inner voice, none
    /// named: the bass is the left hand, the two others the right.
    #[test]
    fn three_tracks_are_split_where_their_keys_are_furthest_apart() {
        let bytes = std::fs::read(fixture("three-voices.mid")).unwrap();
        let timeline = Timeline::from_smf(&bytes).unwrap();
        let parts: Vec<_> = timeline
            .parts()
            .iter()
            .map(|p| (p.name.as_str(), p.hand))
            .collect();
        assert_eq!(
            parts,
            [
                ("Track 1", PartHand::Left),
                ("Track 2", PartHand::Right),
                ("Track 3", PartHand::Right)
            ]
        );
        for note in timeline.notes() {
            let wanted = if note.part == 0 {
                Hand::Left
            } else {
                Hand::Right
            };
            assert_eq!(note.hand, wanted, "{note:?}");
        }
        assert_eq!(timeline.measure_count(), 2);
    }

    #[test]
    fn a_track_named_for_a_hand_is_that_hand() {
        let beat = u32::from(PPQ);
        // Named against their keys: the names win.
        let bytes = smf(vec![
            vec![
                named("Piano L.H."),
                note(0, 76, true),
                note(beat, 76, false),
            ],
            vec![
                named("Right hand"),
                note(0, 40, true),
                note(beat, 40, false),
            ],
        ]);
        let timeline = Timeline::from_smf(&bytes).unwrap();
        assert_eq!(timeline.hands(), [PartHand::Left, PartHand::Right]);
        assert_eq!(timeline.parts()[1].name, "Right hand");
        assert_eq!(named_hand("Copyright 2024"), None);
        assert_eq!(named_hand("Bass"), Some(PartHand::Left));
        assert_eq!(named_hand("RH"), Some(PartHand::Right));
    }

    #[test]
    fn the_channels_of_one_track_are_parts_of_their_own() {
        let beat = u32::from(PPQ);
        let bytes = smf(vec![vec![
            note_on_channel(0, 74, true, 0),
            note_on_channel(0, 50, true, 1),
            note_on_channel(beat, 74, false, 0),
            note_on_channel(0, 50, false, 1),
        ]]);
        let timeline = Timeline::from_smf(&bytes).unwrap();
        let names: Vec<_> = timeline.parts().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Track 1, channel 1", "Track 1, channel 2"]);
        assert_eq!(hands_of(&timeline), [(50, Hand::Left), (74, Hand::Right)]);
    }

    #[test]
    fn a_single_part_is_split_at_the_middle_c() {
        let bytes = smf(vec![vec![
            note(0, 72, true),
            note(100, 72, false),
            note(0, 40, true),
            note(100, 40, false),
        ]]);
        let timeline = Timeline::from_smf(&bytes).unwrap();
        assert_eq!(timeline.hands(), [PartHand::Split]);
        assert_eq!(hands_of(&timeline), [(72, Hand::Right), (40, Hand::Left)]);
    }

    #[test]
    fn the_player_gives_the_parts_other_hands() {
        let timeline = Timeline::from_smf(&two_measures()).unwrap();
        let swapped = timeline.with_hands(&[PartHand::Left, PartHand::Split]);
        assert_eq!(swapped.hands(), [PartHand::Left, PartHand::Split]);
        for note in swapped.notes() {
            let wanted = match (note.part, note.key) {
                (0, _) => Hand::Left,
                (_, key) if key >= 60 => Hand::Right,
                _ => Hand::Left,
            };
            assert_eq!(note.hand, wanted, "{note:?}");
        }
        // A list that does not fit the parts changes nothing.
        assert_eq!(timeline.with_hands(&[PartHand::Left]), timeline);
    }

    #[test]
    fn measures_follow_the_time_signature() {
        let timeline = Timeline::from_smf(&two_measures()).unwrap();
        assert_eq!(timeline.measure_count(), 2);
        assert_eq!(timeline.measure_start_ms(0), Some(0.));
        assert_eq!(timeline.measure_start_ms(1), Some(2000.));
        assert_eq!(timeline.measure_start_ms(2), None);

        // 3/4 then 6/8 at 120 beats a minute: every measure lasts 1.5 s, and the 6/8 note
        // (six quarters long) covers two of them.
        let beat = u32::from(PPQ);
        let bytes = smf(vec![vec![
            meta(0, MetaMessage::TimeSignature(3, 2, 24, 8)),
            note(0, 60, true),
            note(beat * 3, 60, false),
            meta(0, MetaMessage::TimeSignature(6, 3, 24, 8)),
            note(0, 62, true),
            note(beat * 6, 62, false),
        ]]);
        let timeline = Timeline::from_smf(&bytes).unwrap();
        let starts: Vec<_> = (0..timeline.measure_count())
            .map(|i| timeline.measure_start_ms(i).unwrap())
            .collect();
        assert_eq!(starts, [0., 1500., 3000.]);
    }

    #[test]
    fn a_beat_follows_the_tempo_and_the_time_signature() {
        let beat = u32::from(PPQ);
        let bytes = smf(vec![vec![
            meta(0, tempo(500_000)),
            meta(0, MetaMessage::TimeSignature(3, 2, 24, 8)),
            note(0, 60, true),
            note(beat * 3, 60, false),
            // Six eighths, counted by three.
            meta(0, MetaMessage::TimeSignature(6, 3, 24, 8)),
            note(0, 62, true),
            note(beat * 3, 62, false),
            meta(0, MetaMessage::TimeSignature(3, 3, 24, 8)),
            meta(0, tempo(1_000_000)),
            note(0, 64, true),
            note(beat * 3, 64, false),
        ]]);
        let timeline = Timeline::from_smf(&bytes).unwrap();
        assert_eq!(timeline.measure_start_ms(2), Some(3_000.));
        let beats = [0., 1_500., 3_000., 9_000.].map(|ms| timeline.beat_ms(ms));
        assert_eq!(beats, [500., 750., 500., 500.].map(Some));
        // A file that says nothing is in 4/4 at 120.
        let bytes = smf(vec![vec![note(0, 60, true), note(beat, 60, false)]]);
        let said = Timeline::from_smf(&bytes).unwrap().beat_ms(0.);
        assert_eq!(said, Some(500.));
        assert_eq!(Timeline::new(vec![], vec![], 1.).beat_ms(0.), None);
    }

    /// Verovio's MIDI says both.
    #[test]
    fn a_score_says_how_long_its_beat_is() {
        // 116 quarters a minute.
        let beat = testing::rounded_apart().beat_ms(0.).unwrap();
        assert!((beat - 60_000. / 116.).abs() < 0.1, "{beat}");
    }

    #[test]
    fn a_tempo_change_moves_what_follows_it() {
        let beat = u32::from(PPQ);
        let bytes = smf(vec![vec![
            meta(0, tempo(500_000)),
            note(0, 60, true),
            note(beat * 4, 60, false),
            meta(0, tempo(1_000_000)),
            note(0, 62, true),
            note(beat * 4, 62, false),
        ]]);
        let timeline = Timeline::from_smf(&bytes).unwrap();
        let second = timeline.notes()[1];
        assert_eq!((second.on_ms, second.off_ms), (2000., 6000.));
        assert_eq!(timeline.measure_start_ms(1), Some(2000.));
    }

    #[test]
    fn measure_at_finds_the_measure_holding_a_time() {
        let timeline = Timeline::new(vec![], vec![0., 2000., 4000.], 6000.);
        assert_eq!(timeline.measure_at(0.), 0);
        assert_eq!(timeline.measure_at(1999.9), 0);
        assert_eq!(timeline.measure_at(2000.), 1);
        assert_eq!(timeline.measure_at(1e9), 2);
        assert_eq!(timeline.measure_at(-5.), 0);
    }

    #[test]
    fn a_file_with_a_hostile_number_of_measures_is_refused() {
        // 255/32768 time: a measure of 14 ticks, over two million ticks of one note.
        let bytes = smf(vec![vec![
            meta(0, MetaMessage::TimeSignature(255, 15, 24, 8)),
            note(0, 60, true),
            note(2_000_000, 60, false),
        ]]);
        let error = Timeline::from_smf(&bytes).unwrap_err();
        assert!(error.contains("measures"), "{error}");
    }

    #[test]
    fn what_is_not_a_midi_file_is_refused() {
        assert!(Timeline::from_smf(b"not midi").is_err());
    }

    #[test]
    fn a_written_pitch_is_a_key() {
        assert_eq!(Written::key("c", "4"), Some(60));
        assert_eq!(Written::key("b", "3"), Some(59));
        assert_eq!(Written::key("a", "0"), Some(21));
        assert_eq!(Written::key("h", "4"), None);
        assert_eq!(Written::key("c", "loud"), None);
        assert_eq!(Written::key("g", "10"), None);
    }

    fn event(at: f64, on: &[&str], measure: Option<&str>) -> Event {
        Event {
            tstamp: at,
            qstamp: at / 500.,
            on: on.iter().map(|id| id.to_string()).collect(),
            off: Vec::new(),
            measure_on: measure.map(str::to_owned),
        }
    }

    /// A score as Verovio would give it: a measure played twice, its notes named by their
    /// engraved ids both times; a note tied from before that starts in the timemap but not in
    /// the MIDI; a sharp written F.
    #[test]
    fn each_note_of_the_midi_finds_its_engraved_note() {
        let beat = u32::from(PPQ);
        let conductor = vec![meta(0, tempo(500_000))];
        // Staff 1: the chord C5 E5, then F#5 in the repeat; staff 2: a C3 under both.
        let upper = vec![
            note(0, 72, true),
            note(0, 76, true),
            note(beat, 72, false),
            note(0, 76, false),
            note(beat, 72, true),
            note(0, 78, true),
            note(beat, 72, false),
            note(0, 78, false),
        ];
        let lower = vec![note(0, 48, true), note(beat * 4, 48, false)];
        let midi = smf(vec![conductor, upper, lower]);
        let events = vec![
            event(0., &["c5", "e5", "tied-d5", "c3"], Some("m1")),
            event(1000., &["c5", "f5"], Some("m1")),
            event(2000., &[], None),
        ];
        let written = HashMap::from([
            ("c5".to_owned(), (1, 72)),
            ("e5".to_owned(), (1, 76)),
            ("tied-d5".to_owned(), (1, 74)),
            ("f5".to_owned(), (1, 77)),
            ("c3".to_owned(), (2, 48)),
        ])
        .into_iter()
        .map(|(id, (staff, key))| {
            (
                id,
                Written {
                    staff,
                    key: Some(key),
                    octave: 0,
                },
            )
        })
        .collect();
        let timeline = Timeline::from_engraved(&midi, &events, &written).unwrap();
        let found: Vec<_> = timeline
            .notes()
            .iter()
            .map(|n| (n.key, n.on_ms, timeline.element(n), n.hand, n.measure))
            .collect();
        assert_eq!(
            found,
            [
                (48, 0., Some("c3"), Hand::Left, 0),
                (72, 0., Some("c5"), Hand::Right, 0),
                (76, 0., Some("e5"), Hand::Right, 0),
                (72, 1000., Some("c5"), Hand::Right, 1),
                (78, 1000., Some("f5"), Hand::Right, 1),
            ]
        );
        let names: Vec<_> = timeline.parts().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Staff 1", "Staff 2"]);
        assert_eq!(timeline.measure_count(), 2);
        assert_eq!(timeline.duration_ms(), 2000.);
    }

    /// Notes played neither as written nor where an 8va would put them (a part that sounds a tone
    /// higher, say) stay as written: nothing says the line is theirs.
    #[test]
    fn an_8va_moves_no_note_when_nothing_struck_says_so() {
        let beat = u32::from(PPQ);
        let upper = vec![
            note(0, 74, true),
            note(0, 78, true),
            note(beat, 74, false),
            note(0, 78, false),
        ];
        let midi = smf(vec![vec![meta(0, tempo(500_000))], upper]);
        let events = vec![event(0., &["c", "e"], Some("m1")), event(500., &[], None)];
        let written = [("c", 72), ("e", 76)]
            .map(|(id, key)| {
                let written = Written {
                    staff: 1,
                    key: Some(key),
                    octave: 12,
                };
                (id.to_owned(), written)
            })
            .into_iter()
            .collect();
        let timeline = Timeline::from_engraved(&midi, &events, &written).unwrap();
        let found: Vec<_> = timeline
            .notes()
            .iter()
            .map(|n| (n.key, timeline.element(n)))
            .collect();
        assert_eq!(found, [(74, Some("c")), (78, Some("e"))]);
    }

    /// Under an 8va a grace note before a barline may take the engraved note of the barline, whose
    /// written pitch is nearer: the measure still starts on the barline, and the grace note is of
    /// the measure before.
    #[test]
    fn a_grace_note_before_a_barline_stays_in_the_measure_it_ends() {
        let beat = u32::from(PPQ);
        // Measures of 2 s; the grace note sounds 29 ms before the second.
        let upper = vec![
            note(0, 79, true),
            note(beat, 79, false),
            note(beat * 3 - 28, 84, true),
            note(28, 84, false),
            note(0, 86, true),
            note(beat, 86, false),
        ];
        let midi = smf(vec![vec![meta(0, tempo(500_000))], upper]);
        let events = vec![
            event(0., &["g"], Some("m1")),
            event(1971., &["grace"], None),
            event(2000., &["d"], Some("m2")),
            event(4000., &[], None),
        ];
        let written = [("g", 67), ("grace", 72), ("d", 74)]
            .map(|(id, key)| {
                let written = Written {
                    staff: 1,
                    key: Some(key),
                    octave: 0,
                };
                (id.to_owned(), written)
            })
            .into_iter()
            .collect();
        let timeline = Timeline::from_engraved(&midi, &events, &written).unwrap();
        assert_eq!(timeline.measure_start_ms(1), Some(2000.));
        let found: Vec<_> = timeline
            .notes()
            .iter()
            .map(|n| (n.key, n.measure))
            .collect();
        assert_eq!(found, [(79, 0), (84, 0), (86, 1)]);
    }

    /// At 116 quarters a minute no measure starts on a whole ms: Verovio's timemap and its MIDI
    /// round apart, and the notes on each barline are still of the measure they start.
    #[test]
    fn the_notes_on_a_barline_are_of_the_measure_it_starts() {
        let timeline = testing::rounded_apart();
        // As at 120 (`a_repeat_plays_the_same_engraved_notes_again`).
        let counts: Vec<usize> = (0..5)
            .map(|measure| {
                let of = |note: &&Note| note.measure == measure;
                timeline.notes().iter().filter(of).count()
            })
            .collect();
        assert_eq!(counts, [6, 4, 6, 4, 2]);
    }

    /// The sign falls inside measure 2 of `slow-upbeat.musicxml`: measures 1 and 2 as far as the
    /// sign, both again, the upbeat after the sign, then 3. Each plays the notes written in it.
    #[test]
    fn a_repeat_sign_inside_a_measure_leaves_each_note_in_its_measure() {
        each_note_is_in_its_measure(&testing::cut_inside_a_measure());
    }

    /// The same measures, at 60, 20 and 90 quarters a minute: the tempo changes between two ticks,
    /// at the repeat and at measure 3.
    #[test]
    fn a_tempo_that_changes_between_two_ticks_leaves_each_note_in_its_measure() {
        each_note_is_in_its_measure(&testing::tempo_between_ticks());
    }

    fn each_note_is_in_its_measure(timeline: &Timeline) {
        let played: Vec<Vec<u8>> = (0..timeline.measure_count())
            .map(|measure| {
                let of = |note: &&Note| note.measure as usize == measure;
                let mut keys: Vec<u8> = timeline.notes().iter().filter(of).map(|n| n.key).collect();
                keys.sort_unstable();
                keys
            })
            .collect();
        let (first, second) = (vec![48, 72, 74], vec![50, 52, 76, 77]);
        let wanted = [
            first.clone(),
            second.clone(),
            first,
            second,
            vec![79],
            vec![53, 81],
        ];
        assert_eq!(played, wanted);
    }

    /// Two measures, the second starting 0.92 tick after a tick, where the tempo goes from 10 quarters
    /// a minute (12.5 ms a tick) to 120: a grace note two ticks before the barline, a note on it and
    /// one a quarter later. The MIDI changes its tempo on the tick; `barline` and `later` are when the
    /// timemap has the two last ones. Each note's key, start and measure.
    fn slow_then_fast(barline: f64, later: f64) -> Vec<(u8, f64, u32)> {
        let beat = u32::from(PPQ);
        let conductor = vec![meta(0, tempo(6_000_000)), meta(beat, tempo(500_000))];
        let upper = vec![
            note(0, 72, true),
            note(beat - 2, 72, false),
            note(0, 73, true),
            note(2, 73, false),
            note(0, 74, true),
            note(beat, 74, false),
            note(0, 76, true),
            note(beat, 76, false),
        ];
        let midi = smf(vec![conductor, upper]);
        let place = |quarters: f64, event: Event| Event {
            qstamp: quarters + 0.92 / f64::from(PPQ),
            ..event
        };
        let events = [
            event(0., &[], Some("m1")),
            place(1., event(barline, &[], Some("m2"))),
            place(2., event(later, &[], Some("m3"))),
        ];
        let timeline = Timeline::from_engraved(&midi, &events, &HashMap::new()).unwrap();
        let notes = timeline.notes().iter();
        notes.map(|n| (n.key, n.on_ms, n.measure)).collect()
    }

    /// Verovio's timemap changes the tempo on the barline itself, 11.5 ms after the tick: the
    /// notes follow it, and the grace note stays before.
    #[test]
    fn a_tempo_cut_to_its_tick_is_put_back_on_its_barline() {
        assert_eq!(
            slow_then_fast(6012., 6512.),
            [
                (72, 0., 0),
                (73, 5975., 0),
                (74, 6012., 1),
                (76, 6510.542, 2)
            ]
        );
    }

    /// The timemap of a piece timed again by `engraver.rs` changes the tempo on the tick, as its MIDI
    /// does: the notes are left where they are.
    #[test]
    fn a_tempo_the_timemap_changes_on_the_tick_too_is_left_there() {
        assert_eq!(
            slow_then_fast(6000.958, 6500.958),
            [(72, 0., 0), (73, 5975., 0), (74, 6000., 1), (76, 6500., 2)]
        );
    }

    /// The same of a whole score: each note is where the MIDI has it, or on its barline.
    #[test]
    fn the_tempi_of_a_score_timed_again_are_left_on_their_ticks() {
        let engraved = testing::engraved_timed_again();
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        each_note_is_in_its_measure(&timeline);
        let read = Read::parse(&engraved.midi).unwrap();
        let starts: Vec<f64> = read.notes.iter().map(|n| read.tempo.ms(n.start)).collect();
        for note in timeline.notes() {
            let barline = timeline.measure_start_ms(note.measure as usize);
            let there = starts.contains(&note.on_ms) || barline == Some(note.on_ms);
            assert!(there, "{note:?}");
        }
    }

    /// One barline may be nearer with the tempo put back and the others without: all of them say.
    #[test]
    fn a_tempo_is_put_back_only_when_the_barlines_are_nearer_in_all() {
        // At 10 quarters a minute, then 120 from the tick 480 or from the barline 0.92 tick later.
        let changes_at = |[first, second, third]: [f64; 3]| {
            let map = TempoMap::new(480, vec![(0, 6_000_000), (480, 500_000)]);
            let barlines = [(480.92, first), (960.92, second), (1440.92, third)];
            map.on_barlines(&barlines).segments[1].0
        };
        let (cut, put_back) = ([6000.958, 6500.958, 7000.958], [6011.5, 6511.5, 7011.5]);
        assert_eq!(changes_at([put_back[0], cut[1], cut[2]]), 480.);
        assert_eq!(changes_at([put_back[0], put_back[1], cut[2]]), 480.92);
        assert_eq!(changes_at([cut[0], put_back[1], put_back[2]]), 480.92);
    }

    /// At 10 quarters a minute a tick lasts 12.5 ms: a note of one tick, cut from a barline almost a
    /// tick later, is over when the barline comes.
    #[test]
    fn a_note_put_back_on_its_barline_still_ends_after_it_starts() {
        let beat = u32::from(PPQ);
        let upper = vec![
            note(0, 72, true),
            note(beat, 72, false),
            note(0, 74, true),
            note(1, 74, false),
        ];
        let midi = smf(vec![vec![meta(0, tempo(6_000_000))], upper]);
        let barline = Event {
            qstamp: 1. + 0.99 / f64::from(PPQ),
            ..event(6013., &[], Some("m2"))
        };
        let events = [event(0., &[], Some("m1")), barline];
        let timeline = Timeline::from_engraved(&midi, &events, &HashMap::new()).unwrap();
        assert_eq!(timeline.notes().len(), 2);
        for note in timeline.notes() {
            assert!(note.off_ms > note.on_ms, "{note:?}");
        }
    }

    /// The one published piece whose times moved with its tempi put back on their barlines (#140), by
    /// 1.5 ms at most. What a player had learnt of it is kept by passage and hand, never by a time:
    /// each passage and its notes are those of before, and the steps kept are found.
    #[test]
    fn what_was_learnt_of_a_piece_whose_times_moved_is_still_there() {
        // The passages of before, with the notes of the right hand and of the left.
        let before = [
            ("1-5", 45, 11),
            ("6-9", 42, 16),
            ("10-13", 42, 20),
            ("14-17", 44, 14),
            ("18-21", 45, 16),
            ("22-25", 24, 28),
            ("26-29", 153, 86),
            ("30-33", 53, 45),
            ("34-37", 46, 43),
            ("38-41", 42, 46),
            ("42-45", 60, 56),
            ("46-49", 53, 52),
            ("50-53", 49, 55),
            ("54-57", 60, 39),
            ("58-61", 76, 84),
            ("62-65", 79, 9),
            ("66-69", 54, 31),
            ("70-73", 51, 30),
            ("74-77", 44, 32),
            ("78-80", 29, 21),
            ("81-84", 24, 24),
            ("85-89", 18, 15),
        ];
        let joined = "1-9 10-17 18-25 26-33 34-41 42-49 50-57 58-65 66-73 74-80 81-89 1-17 18-33 \
                      34-49 50-65 66-80 1-33 34-65 66-89 1-65 1-89";

        let folder = tempfile::tempdir().unwrap();
        let name = "liszt-liebestraum-3.mxl";
        let scores = Path::new(env!("CARGO_MANIFEST_DIR")).join("pieces/scores");
        let bytes = std::fs::read(scores.join(name)).unwrap();
        let (read, score) = crate::piece_file::read_untrusted(name, &bytes).unwrap();
        let score = String::from_utf8(score).unwrap();
        let engraver = crate::engraver::Engraver::start(Some(folder.path().join("gamme")));
        let engraved = engraver.engrave_score(read.kind, score).unwrap();
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        let levels = crate::passages::of_engraved(&engraved);
        let now: Vec<_> = levels[0]
            .iter()
            .map(|passage| {
                let of = |hand: Hand| {
                    let its = |note: &&Note| {
                        note.hand == hand && passage.measures.contains(&(note.measure as usize))
                    };
                    timeline.notes().iter().filter(its).count()
                };
                (passage.id(), of(Hand::Right), of(Hand::Left))
            })
            .collect();
        assert_eq!(
            now,
            before.map(|(id, right, left)| (id.into(), right, left))
        );

        let store = crate::progress::Store::at(folder.path());
        let id = "0123456789abcdef01234567";
        let ids = before.iter().map(|(id, ..)| *id);
        let kept = ids.chain(joined.split_whitespace());
        let kept = kept.flat_map(|id| (0..8).map(move |step| (id.to_owned(), step)));
        store.pass_steps(id, &kept.collect()).unwrap();
        let passed = store.load(id).ladder;
        let ladder = crate::ladder::Ladder::new(&levels, &timeline, &passed).unwrap();
        assert!(ladder.learnt(), "left: {:?}", ladder.standing());
    }

    #[test]
    fn the_staves_give_the_hands() {
        assert_eq!(staff_hand(0, 2, 60.), PartHand::Right);
        assert_eq!(staff_hand(1, 2, 60.), PartHand::Left);
        // A voice above the piano: the voice and the upper piano staff are the right hand.
        assert_eq!(staff_hand(1, 3, 60.), PartHand::Right);
        assert_eq!(staff_hand(2, 3, 60.), PartHand::Left);
        assert_eq!(staff_hand(0, 1, 50.), PartHand::Left);
        assert_eq!(staff_hand(0, 1, 67.), PartHand::Right);
    }

    /// Verovio on the score's fixture: 108 measures over three pages, the first eight repeated.
    #[test]
    fn every_note_of_a_long_piece_is_found_engraved() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = crate::engraver::Engraver::start(Some(cache.path().join("gamme")));
        let engraved = engraver
            .engrave(&fixture("exercise-in-c.musicxml"))
            .unwrap();
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();
        assert_eq!(timeline.measure_count(), 116);
        assert!(timeline.notes().len() > 500, "{}", timeline.notes().len());
        let lost: Vec<_> = timeline
            .notes()
            .iter()
            .filter(|n| n.element.is_none())
            .collect();
        assert!(lost.is_empty(), "{lost:?}");
        assert_eq!(timeline.hands(), [PartHand::Right, PartHand::Left]);
    }

    /// Verovio itself, on `round-and-back.musicxml`: measures 1 and 2 repeated, then 3, at 120
    /// quarters a minute; a chord and a sharp in the right hand, a tie in the left.
    #[test]
    fn a_repeat_plays_the_same_engraved_notes_again() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = crate::engraver::Engraver::start(Some(cache.path().join("gamme")));
        let engraved = engraver
            .engrave(&fixture("round-and-back.musicxml"))
            .unwrap();
        let timeline =
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written).unwrap();

        let starts: Vec<f64> = (0..timeline.measure_count())
            .map(|i| timeline.measure_start_ms(i).unwrap())
            .collect();
        assert_eq!(starts, [0., 2000., 4000., 6000., 8000.]);
        assert_eq!(timeline.duration_ms(), 10_000.);
        // Measure 1 has six notes, measure 2 four, both played twice; measure 3 has two.
        assert_eq!(
            timeline.notes().len(),
            2 * (6 + 4) + 2,
            "{:?}",
            timeline.notes()
        );
        assert!(timeline.notes().iter().all(|n| n.element.is_some()));

        // What a measure plays: its keys, when in it, and which engraved notes.
        let played = |measure: u32| {
            let start = timeline.measure_start_ms(measure as usize).unwrap();
            let mut notes: Vec<(u8, i64, String)> = timeline
                .notes()
                .iter()
                .filter(|n| n.measure == measure)
                .map(|n| {
                    let at = (n.on_ms - start).round() as i64;
                    (n.key, at, timeline.element(n).unwrap().to_owned())
                })
                .collect();
            notes.sort();
            notes
        };
        assert_eq!(played(0), played(2), "the repeat of measure 1");
        assert_eq!(played(1), played(3), "the repeat of measure 2");
        assert_ne!(played(0), played(1));
        let keys = |measure| played(measure).iter().map(|n| n.0).collect::<Vec<_>>();
        // C3 tied: one note; the chord; the sharp.
        assert_eq!(keys(0), [43, 48, 72, 74, 76, 79]);
        assert_eq!(keys(1), [43, 72, 78, 79]);
        assert_eq!(keys(4), [48, 72]);
        let tied = timeline
            .notes()
            .iter()
            .find(|n| n.key == 48 && n.measure == 0)
            .unwrap();
        assert!(
            (tied.off_ms - tied.on_ms - 1500.).abs() < 10.,
            "the tie is one note: {tied:?}"
        );
        // Each engraved note of a measure is a note of its own.
        let elements: std::collections::HashSet<_> = played(0).into_iter().map(|n| n.2).collect();
        assert_eq!(elements.len(), 6);

        // One staff, one hand.
        let names: Vec<_> = timeline.parts().iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Staff 1", "Staff 2"]);
        for note in timeline.notes() {
            let wanted = if note.key >= 72 {
                Hand::Right
            } else {
                Hand::Left
            };
            assert_eq!(note.hand, wanted, "{note:?}");
        }
    }

    /// `five-fingers.musicxml` as Verovio engraves it: measures 1 and 2 repeated, then 3.
    fn five_fingers() -> &'static Timeline {
        static PIECE: std::sync::OnceLock<Timeline> = std::sync::OnceLock::new();
        PIECE.get_or_init(|| {
            let cache = tempfile::tempdir().unwrap();
            let engraver = crate::engraver::Engraver::start(Some(cache.path().join("gamme")));
            let engraved = engraver.engrave(&fixture("five-fingers.musicxml")).unwrap();
            Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)
                .unwrap()
                .with_fingers(&engraved.fingers)
        })
    }

    /// The keys `hand` plays in `measure` between two of its beats (from 0), with their fingers.
    fn fingers(measure: u32, hand: Hand, beats: std::ops::Range<f64>) -> Vec<(u8, Option<u8>)> {
        let timeline = five_fingers();
        let start = timeline.measure_start_ms(measure as usize).unwrap();
        // 500 ms to a beat; Verovio rounds its notes, never by a tenth of one.
        let beat = |note: &Note| (note.on_ms - start) / 500. + 0.1;
        timeline
            .notes()
            .iter()
            .filter(|note| note.measure == measure && note.hand == hand)
            .filter(|note| beats.contains(&beat(note)))
            .map(|note| (note.key, timeline.finger(note)))
            .collect()
    }

    #[test]
    fn a_note_has_the_finger_its_score_writes() {
        let wanted = [(72, Some(1)), (75, Some(2)), (76, Some(3))];
        assert_eq!(fingers(0, Hand::Right, 0. ..2.), wanted);
        // A change of finger on the note ("3-2"): the one that strikes it.
        assert_eq!(fingers(1, Hand::Left, 3. ..4.), [(45, Some(3))]);
    }

    #[test]
    fn each_note_of_a_chord_has_its_own_finger() {
        let wanted = [(72, Some(1)), (76, Some(3)), (79, Some(5))];
        assert_eq!(fingers(0, Hand::Right, 2. ..4.), wanted);
        let wanted = [(74, Some(1)), (78, Some(2)), (81, Some(4))];
        assert_eq!(fingers(1, Hand::Right, 2. ..4.), wanted);
    }

    #[test]
    fn a_note_without_a_finger_has_none() {
        assert_eq!(fingers(1, Hand::Right, 1. ..2.), [(76, None)]);
        assert_eq!(fingers(0, Hand::Left, 3. ..4.), [(55, None)]);
        // Nor has any note of a score that writes none, or of a MIDI file.
        let plain = testing::rounded_apart();
        assert!(
            plain
                .notes()
                .iter()
                .all(|note| plain.finger(note).is_none())
        );
        let midi = std::fs::read(fixture("three-voices.mid")).unwrap();
        let midi = Timeline::from_smf(&midi).unwrap();
        assert!(midi.notes().iter().all(|note| midi.finger(note).is_none()));
    }

    #[test]
    fn each_staff_has_its_own_fingers() {
        // On the first beat of measure 2, a finger to each hand at once.
        assert_eq!(fingers(1, Hand::Right, 0. ..0.2), [(78, Some(2))]);
        let wanted = [(48, Some(5)), (55, Some(1))];
        assert_eq!(fingers(1, Hand::Left, 0. ..0.2), wanted);
        // The hands given to other parts change no finger.
        let timeline = five_fingers();
        let swapped = timeline.with_hands(&[PartHand::Left, PartHand::Right]);
        for (note, other) in timeline.notes().iter().zip(swapped.notes()) {
            assert_ne!(note.hand, other.hand);
            assert_eq!(timeline.finger(note), swapped.finger(other));
        }
    }

    #[test]
    fn a_passage_repeated_has_the_same_fingers_again() {
        for hand in [Hand::Right, Hand::Left] {
            for measure in [0, 1] {
                let once = fingers(measure, hand, 0. ..4.);
                assert!(once.iter().any(|(_, finger)| finger.is_some()));
                assert_eq!(once, fingers(measure + 2, hand, 0. ..4.));
            }
        }
        assert_eq!(fingers(4, Hand::Left, 0. ..4.), [(48, Some(5))]);
    }

    /// `crossed-fingers.musicxml`: what could give a note another's finger.
    #[test]
    fn no_note_takes_the_finger_of_another() {
        let cache = tempfile::tempdir().unwrap();
        let engraver = crate::engraver::Engraver::start(Some(cache.path().join("gamme")));
        let piece = fixture("crossed-fingers.musicxml");
        let engraved = engraver.engrave(&piece).unwrap();
        let timeline = Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)
            .unwrap()
            .with_fingers(&engraved.fingers);
        // The notes on a beat: their keys, how many beats they last, their fingers.
        let on = |beat: f64| {
            let mut notes: Vec<(u8, i64, Option<u8>)> = timeline
                .notes()
                .iter()
                .filter(|note| (note.on_ms / 500. - beat).abs() < 0.1)
                .map(|note| {
                    let beats = ((note.off_ms - note.on_ms) / 500.).round() as i64;
                    (note.key, beats, timeline.finger(note))
                })
                .collect();
            notes.sort();
            notes
        };
        // A chord under an 8va, written an octave lower than it is played.
        let wanted = [(84, 1, Some(1)), (88, 1, Some(3)), (91, 1, Some(5))];
        assert_eq!(on(0.), wanted);
        // E sharp and F sharp; C sharp and D sharp, written from the top; F sharp by the key
        // signature alone, beside G.
        assert_eq!(on(1.), [(65, 1, Some(2)), (66, 1, Some(3))]);
        assert_eq!(on(2.), [(61, 1, Some(2)), (63, 1, Some(4))]);
        assert_eq!(on(3.), [(66, 1, Some(1)), (67, 1, Some(2))]);
        // Two voices on one key: the one held has a finger, the other none.
        assert_eq!(on(4.), [(72, 1, None), (72, 2, Some(1))]);
        // A tie whose second note has a finger too: the first one's strikes.
        assert_eq!(on(6.), [(76, 2, Some(3))]);
    }

    /// A fixture at 120 quarters a minute as Verovio engraves it, with its fingers.
    fn fingered(name: &str) -> Timeline {
        let cache = tempfile::tempdir().unwrap();
        let engraver = crate::engraver::Engraver::start(Some(cache.path().join("gamme")));
        let engraved = engraver.engrave(&fixture(name)).unwrap();
        Timeline::from_engraved(&engraved.midi, &engraved.events, &engraved.written)
            .unwrap()
            .with_fingers(&engraved.fingers)
    }

    /// The keys struck on `beat` (from 0, the whole piece through), with their fingers.
    fn struck_on(timeline: &Timeline, beat: f64) -> Vec<(u8, Option<u8>)> {
        timeline
            .notes()
            .iter()
            .filter(|note| (note.on_ms / 500. - beat).abs() < 0.1)
            .map(|note| (note.key, timeline.finger(note)))
            .collect()
    }

    #[test]
    fn a_finger_in_brackets_is_the_note_s() {
        let timeline = fingered("stacked-fingers.musicxml");
        assert_eq!(struck_on(&timeline, 0.), [(72, Some(3))]);
        let wanted = [(72, Some(1)), (76, Some(3))];
        assert_eq!(struck_on(&timeline, 4.), wanted);
    }

    /// The keys are the file's, whatever accidental was last printed on a note of that name.
    #[test]
    fn a_note_without_a_printed_accidental_is_played_at_its_own_pitch() {
        let timeline = fingered("silent-accidentals.musicxml");
        let mut played: Vec<(f64, f64, u8)> = timeline
            .notes()
            .iter()
            .map(|note| {
                let beat = |ms: f64| (ms / 500.).round();
                (beat(note.on_ms), beat(note.off_ms), note.key)
            })
            .collect();
        played.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let wanted = [
            // C sharp, with the C of the other staff, then the C an octave below.
            (0., 1., 73),
            (0., 2., 48),
            (1., 2., 60),
            (2., 4., 53),
            // The F flat, one note over the bar line.
            (2., 6., 76),
            (4., 8., 48),
            (6., 8., 65),
        ];
        assert_eq!(played, wanted);
    }

    /// The rule of docs/design.md, §4.3.
    #[test]
    fn several_fingers_on_one_note_are_its_own_unless_they_may_be_the_chord_s() {
        let timeline = fingered("stacked-fingers.musicxml");
        // All on the lowest note: the chord's, and nothing says whose each is.
        let wanted = [(72, None), (76, None), (79, None)];
        assert_eq!(struck_on(&timeline, 1.), wanted);
        assert_eq!(struck_on(&timeline, 5.), [(72, None), (76, None)]);
        // The other note has its own: a change of finger, the first strikes. So has a lone note.
        let wanted = [(72, Some(1)), (79, Some(4))];
        assert_eq!(struck_on(&timeline, 2.), wanted);
        assert_eq!(struck_on(&timeline, 3.), [(76, Some(3))]);
    }

    /// `octave-lines.mei`: Verovio plays its notes an octave from where they are written, and
    /// says so nowhere on them (no `@oct.ges`).
    #[test]
    fn under_an_8va_said_by_its_line_alone_each_note_keeps_its_finger() {
        let timeline = fingered("octave-lines.mei");
        // Written C5 E5 G5, then C5 C6: the C6 written is the key the C5 is played on.
        let wanted = [(84, Some(1)), (88, Some(3)), (91, Some(5))];
        assert_eq!(struck_on(&timeline, 0.), wanted);
        assert_eq!(struck_on(&timeline, 1.), [(84, Some(1)), (96, Some(5))]);
        // After the line, in the same measure: played as written.
        assert_eq!(struck_on(&timeline, 2.), [(72, Some(1)), (84, Some(5))]);
        // An 8vb placed by beats, then none.
        let wanted = [(48, Some(1)), (52, Some(2)), (55, Some(4))];
        assert_eq!(struck_on(&timeline, 4.), wanted);
        assert_eq!(struck_on(&timeline, 6.), [(60, Some(2)), (64, Some(3))]);
        // An 8vb over two measures keeps to its voice, though a lower one comes in the second.
        let wanted = [(48, Some(1)), (52, Some(2)), (55, Some(4))];
        assert_eq!(struck_on(&timeline, 8.), wanted);
        assert_eq!(struck_on(&timeline, 12.)[0], (43, None));
        assert_eq!(struck_on(&timeline, 12.)[1..], wanted);
    }

    #[test]
    fn notes_tied_are_one_with_the_finger_of_the_first() {
        assert_eq!(fingers(0, Hand::Left, 0. ..3.), [(48, Some(5))]);
        let timeline = five_fingers();
        let tied = timeline.notes().iter().find(|note| note.key == 48).unwrap();
        assert!((tied.off_ms - tied.on_ms - 1_500.).abs() < 10., "{tied:?}");
    }
}
